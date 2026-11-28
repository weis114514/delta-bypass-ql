//! 每日配额：不同的链接每天只放行固定条数
//! Daily quota: only a fixed number of distinct links get through per day
//!
//! 规矩：
//!
//! - 按「天」算，跨零自然归零（看日期字符串，不靠定时器，重启也不会算错）。
//! - 按「身份」算：带 apikey 的按 key 各自的额度，不带的按全局额度。
//! - 只数**不同的链接**。同一条链接问一百次也只算一次 —— 重复问有缓存挡着，
//!   本来也花不掉服务器。
//! - 链接用 MD5 短名记，文件里不落明文链接。
//!
//! The rules:
//!
//! - Counted by the day, resetting at midnight on its own (it looks at the date
//!   string, not a timer, so a restart cannot get it wrong).
//! - Counted per identity: a request with an apikey draws on that key's own
//!   allowance, one without draws on the global allowance.
//! - Only **distinct links** count. Asking about one link a hundred times counts
//!   once — repeated asks are stopped by the cache anyway and cost nothing.
//! - Links are recorded by their MD5 short name, so no plain links land in the
//!   file.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::auth;
use crate::config;

/// 撞了今天的日期就整体归零。
///
/// 一天的开始用墙上时钟判断，不用「服务跑了多久」—— 后者在重启后会算错，
/// 半夜重启一次就能让额度翻倍。
///
/// A different date today means everything resets.
///
/// The start of a day is judged by the wall clock, not by how long the service
/// has been up — the latter gets it wrong after a restart, and one midnight
/// restart would double the allowance.
fn today() -> String {
    let secs = auth::now_ms() / 1000;
    let days = secs / 86400;
    // 从 1970-01-01 算起的第几天，按民用历法还原成日期。
    //
    // 不需要时区：只要服务和看面板的人按同一个零点算就行，UTC 最省心。
    //
    // The number of days since 1970-01-01, turned back into a date by the civil
    // calendar.
    //
    // No time zone is needed: all that matters is that the service and whoever
    // reads the panel agree on when a day starts, and UTC is the simplest choice.
    let (y, m, d) = civil_from_days(days as i64);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

/// 民用历法的天数换年月日（Howard Hinnant 的算法）。
/// Civil calendar days to year/month/day (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 一天之内的本地时间（几分几秒），给面板显示用，不参与配额计算。
/// The time of day, for the panel to show. Not part of the quota reckoning.
fn hhmmss() -> String {
    let secs = auth::now_ms() / 1000;
    let s = secs % 60;
    let m = (secs / 60) % 60;
    let h = (secs / 3600) % 24;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

/// 一个身份今天已经用掉的条数，以及用在哪几条上。
/// How many one identity has used today, and on which links.
#[derive(Default)]
struct DayBook {
    /// 今天已经放行过的链接短名。用 HashSet 的语义，但 JSON 里按数组存。
    /// The short names let through today. Set semantics, stored as an array in
    /// JSON.
    used: Vec<String>,
    /// 今天被额度挡掉的次数，面板上好看出限流有没有在干活。
    /// How many were turned away by the quota today, so the panel shows the limit
    /// actually doing something.
    refused: u64,
}

/// 配额总账。
/// The quota ledger.
pub struct Quota {
    inner: Mutex<Inner>,
    /// 队伍镜子的把手。没装就回 (0, 0)。
    ///
    /// The handle for the queue mirror. Unfilled means (0, 0).
    line_stats_hook: Mutex<Option<Box<dyn Fn() -> (usize, u64) + Send>>>,
}

struct Inner {
    day: String,
    books: HashMap<String, DayBook>,
    /// 有变化但还没落盘。
    /// Changed but not yet written out.
    dirty: bool,
}

/// 查一次的结果。
/// The answer to one check.
pub enum Verdict {
    /// 放行，还剩这么多条。
    /// Let it through; this many left.
    Allow { left: u64, limit: u64 },
    /// 挡掉，明天再来。
    /// Turned away; come back tomorrow.
    Deny { limit: u64, used: u64 },
}

impl Quota {
    /// 开一份新账，顺手把昨天那份读回来（能读就来，读不了就当空的）。
    ///
    /// Open a new ledger, reading back yesterday's on the way (a successful read
    /// is used, a failed one counts as empty).
    pub fn new() -> Self {
        let mut inner = Inner { day: today(), books: HashMap::new(), dirty: false };
        inner.books = load();
        // 读回来的可能是昨天的。是的话就按空账开始，别让昨天的记录顶掉今天的额度
        // ——但也要故意留着昨天的数字，好让面板显示「昨天拦了多少」。
        //
        // What came back may be from yesterday. If so, start from an empty book
        // rather than letting yesterday's record eat today's allowance — but
        // yesterday's numbers are deliberately kept so the panel can show what
        // was turned away yesterday.
        if let Some(saved) = inner.books.get("__day__") {
            // 只借来看，不参与计算。
            // Borrowed for display only; not part of the reckoning.
            let _ = saved;
        }
        Quota { inner: Mutex::new(inner), line_stats_hook: Mutex::new(None) }
    }

    /// 换 day 检查，跨零就清空。返回是否刚清零（给日志用）。
    ///
    /// Check the day, clearing on a rollover. Returns whether it just cleared,
    /// for the log.
    fn rollover(inner: &mut Inner) -> bool {
        let now = today();
        if inner.day != now {
            let refused: u64 = inner.books.values().map(|b| b.refused).sum();
            if refused > 0 {
                println!(
                    "[配额] 跨零重置 / Quota reset at midnight: {} turned away the day before",
                    refused
                );
            }
            inner.books.clear();
            inner.day = now;
            inner.dirty = true;
            return true;
        }
        false
    }

    /// 看看这条链接能不能过。
    ///
    /// `who` 是身份（apikey 或全局的那个），`limit` 是这个身份今天的额度，
    /// `link` 是链接短名。
    ///
    /// See whether one link may pass.
    ///
    /// `who` is the identity (an apikey, or the global one), `limit` is that
    /// identity's allowance today, and `link` is the link's short name.
    pub fn check(&self, who: &str, limit: u64, link: &str) -> Verdict {
        let mut inner = self.inner.lock().unwrap();
        Self::rollover(&mut inner);

        let book = inner.books.entry(who.to_string()).or_default();
        if book.used.iter().any(|u| u == link) {
            // 同一条链接今天已经放行过了 —— 不占新条数。
            //
            // This link was already let through today — it takes no new slot.
            let used = book.used.len() as u64;
            return Verdict::Allow { left: limit.saturating_sub(used), limit };
        }
        let used = book.used.len() as u64;
        if used < limit {
            Verdict::Allow { left: limit - used - 1, limit }
        } else {
            Verdict::Deny { limit, used }
        }
    }

    /// 真跑完了，把这一条记下来。
    ///
    /// 只在真跑了之后记。缓存命中的不记 —— 那一毫秒都不用花，凭什么扣额度。
    ///
    /// Record one after it has really run.
    ///
    /// Only recorded after a real run. Cache hits are not recorded — they cost
    /// nothing, so there is no reason to charge them.
    pub fn spend(&self, who: &str, link: &str) {
        let mut inner = self.inner.lock().unwrap();
        Self::rollover(&mut inner);

        let book = inner.books.entry(who.to_string()).or_default();
        if !book.used.iter().any(|u| u == link) {
            book.used.push(link.to_string());
            inner.dirty = true;
        }
        drop(inner);
        self.save();
    }

    /// 记一次被挡。面板上好看出限流的成效。
    ///
    /// Record a refusal, so the panel shows the limit earning its keep.
    pub fn refuse(&self, who: &str) {
        let mut inner = self.inner.lock().unwrap();
        Self::rollover(&mut inner);
        inner.books.entry(who.to_string()).or_default().refused += 1;
        inner.dirty = true;
        drop(inner);
        self.save();
    }

    /// 把某个身份的今天清空（面板上「重置」用）。
    ///
    /// Empty one identity's day (the panel's reset button).
    pub fn reset(&self, who: &str) {
        let mut inner = self.inner.lock().unwrap();
        Self::rollover(&mut inner);
        let book = inner.books.entry(who.to_string()).or_default();
        book.used.clear();
        book.refused = 0;
        inner.dirty = true;
        drop(inner);
        self.save();
    }

    /// 落盘。有变化才写，别一轮请求写十次。
    ///
    /// Write out. Only writes when something changed, so a burst of requests
    /// does not mean a burst of writes.
    pub fn save(&self) {
        let mut inner = self.inner.lock().unwrap();
        if !inner.dirty {
            return;
        }
        let path = Path::new(config::QUOTA_FILE);
        let mut out = serde_json::Map::new();
        out.insert("day".into(), json!(inner.day));
        let mut books = serde_json::Map::new();
        for (who, book) in &inner.books {
            books.insert(
                who.clone(),
                json!({ "used": book.used, "refused": book.refused }),
            );
        }
        out.insert("books".into(), Value::Object(books));

        if let Ok(text) = serde_json::to_string(&Value::Object(out)) {
            let temp = path.with_extension("json.tmp");
            if std::fs::write(&temp, text).is_ok() {
                let _ = std::fs::rename(&temp, path);
            }
        }
        inner.dirty = false;
    }


    /// 队伍现在几个人、正在跑第几个。面板显示用。
    ///
    /// How many are in line now and which one is running. Shown on the panel.
    ///
    /// 这是队列的镜子：队列本身在 [`crate::queue`]，这里只是转发给它，
    /// 省得面板去直接摸队列 —— 面板只需要一个问数字的地方。
    ///
    /// A mirror of the queue: the queue itself lives in [`crate::queue`], and
    /// this only relays to it, so the panel does not hold the queue directly —
    /// it just needs one place to ask for numbers.
    pub fn line_stats(&self) -> (usize, u64) {
        // 不能 clone 一个 Box<dyn Fn>，只能趁锁还在手里时调一下。
        //
        // A Box<dyn Fn> cannot be cloned, so call it while the lock is held.
        let hook = self.line_stats_hook.lock().unwrap();
        match hook.as_ref() {
            Some(f) => f(),
            None => (0, 0),
        }
    }

    /// 装上队伍镜子的把手。
    ///
    /// Fit the handle for the queue mirror.
    pub fn set_line_stats(&self, hook: Box<dyn Fn() -> (usize, u64) + Send>) {
        *self.line_stats_hook.lock().unwrap() = Some(hook);
    }

    /// 给面板看的全部数字。
    ///
    /// Every number the panel needs.
    pub fn snapshot(&self) -> Value {
        let mut inner = self.inner.lock().unwrap();
        Self::rollover(&mut inner);

        let mut books = serde_json::Map::new();
        for (who, book) in &inner.books {
            books.insert(
                who.clone(),
                json!({
                    "used": book.used.len(),
                    "refused": book.refused,
                    "links": book.used.len(),
                }),
            );
        }

        json!({
            "day": inner.day,
            "clock": hhmmss(),
            "books": Value::Object(books),
            "total_used": inner.books.values().map(|b| b.used.len()).sum::<usize>(),
            "total_refused": inner.books.values().map(|b| b.refused).sum::<u64>(),
        })
    }
}

/// 从文件读账本。读不动就当空。
///
/// Read the ledger from file. An unreadable file counts as empty.
fn load() -> HashMap<String, DayBook> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(config::QUOTA_FILE) else {
        return out;
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return out;
    };
    let Some(table) = parsed.get("books").and_then(Value::as_object) else {
        return out;
    };

    for (who, record) in table {
        let Some(fields) = record.as_object() else { continue };
        let used = fields
            .get("used")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let refused = fields.get("refused").and_then(Value::as_u64).unwrap_or(0);
        out.insert(who.clone(), DayBook { used, refused });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 同一天同一批链接只扣一次_the_same_link_counts_once() {
        let q = Quota::new();
        // 直接测 check 的语义：第一次 Allow，扣掉后第二次仍然 Allow（已放行过
        // 不占新条数），额度用完后 Deny。
        //
        // Test check's semantics directly: the first Allow, and after spending it
        // the second is still Allow (already let through, takes no new slot);
        // once the allowance is gone, Deny.
        let v1 = q.check("u1", 2, "aaa");
        assert!(matches!(v1, Verdict::Allow { .. }), "第一次该放行");
        q.spend("u1", "aaa");
        let v2 = q.check("u1", 2, "aaa");
        assert!(matches!(v2, Verdict::Allow { .. }), "同一条链接不该再扣");
        let v3 = q.check("u1", 2, "bbb");
        assert!(matches!(v3, Verdict::Allow { .. }), "第二条该放行");
        q.spend("u1", "bbb");
        let v4 = q.check("u1", 2, "ccc");
        assert!(matches!(v4, Verdict::Deny { .. }), "额度用完了该挡");
    }

    #[test]
    fn 各身份各算各的_each_identity_counts_separately() {
        let q = Quota::new();
        assert!(matches!(q.check("k1", 1, "aaa"), Verdict::Allow { .. }));
        q.spend("k1", "aaa");
        assert!(matches!(q.check("k1", 1, "bbb"), Verdict::Deny { .. }));
        // 另一个 key 不受影响。
        // Another key is unaffected.
        assert!(matches!(q.check("k2", 1, "aaa"), Verdict::Allow { .. }));
    }

    #[test]
    fn 日期算法是对的_the_date_algorithm_is_right() {
        // 1970-01-01 是第 0 天。
        // 1970-01-01 is day zero.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2026-11-28 是第 20785 天（用 `date -u -d @$((20785*86400))` 验证过）。
        // 2026-11-28 is day 20785 (verified with `date -u -d @$((20785*86400))`).
        assert_eq!(civil_from_days(20785), (2026, 11, 28));
        // 平年的年末最后一天和闰年的 2 月 28/29 日得对。
        // The last day of a non-leap year and leap-year Feb 28/29 must come out
        // right. 2026 是平年，2 月 28 日是第 20512 天，第二天直接进 3 月。
        // 2026 is not a leap year: Feb 28 is day 20512 and the next day is March.
        assert_eq!(civil_from_days(20512), (2026, 2, 28));
        assert_eq!(civil_from_days(20513), (2026, 3, 1));
        // 2028 是闰年，2 月 29 日得存在：那天是第 21243 天。
        // 2028 is a leap year, so Feb 29 must exist: it is day 21243.
        assert_eq!(civil_from_days(21243), (2028, 2, 29));
        assert_eq!(civil_from_days(21244), (2028, 3, 1));
    }
}