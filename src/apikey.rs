//! API Key：带 key 的按各自的额度，不带 key 的按全局额度
//! API keys: a request with a key draws on that key's own allowance, one without
//! draws on the global allowance
//!
//! 一把 key 记四样：密钥本身、今天能放几条、备注、以及 disabled 开关。
//! 想知道是谁在用，就翻 `usage` —— 每次真跑都记一行，按 UTC 天归档。
//!
//! 存放：一个 JSON 文件，改完立刻落盘。这机器上量不大（一天 20 条），
//! 没必要上数据库。文件结构：
//!
//! ```json
//! {
//!   "keys": {
//!     "ak_xxx": { "daily_limit": 50, "note": "给群友", "disabled": false }
//!   },
//!   "usage": {
//!     "ak_xxx": { "2026-11-28": 7, "2026-11-27": 12 }
//!   }
//! }
//! ```
//!
//! Each key records four things: the key itself, how many it may run today, a
//! note, and a disabled switch. To see who is using it, look at `usage` — one
//! entry per real run, filed by UTC day.
//!
//! Storage: one JSON file, written out the moment it changes. The volume here is
//! small (20 links a day) and does not warrant a database. The file shape is as
//! above.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use rand::Rng;
use serde_json::{json, Value};

use crate::auth;
use crate::config;

/// 一把 key。
/// One key.
#[derive(Clone)]
pub struct Key {
    /// 今天能放几条不同的链接。
    /// How many distinct links it may run today.
    pub daily_limit: u64,
    /// 备注，面板上显示，方便认人。
    /// A note, shown on the panel, so a key can be told apart.
    pub note: String,
    /// 停了就一律挡掉。
    /// When stopped, it is turned away regardless.
    pub disabled: bool,
    /// 什么时候建的（秒）。面板上显示。
    /// When it was made (seconds). Shown on the panel.
    pub made_at: u64,
}

/// 全体 key 加上一天的用量。
/// All keys plus one day's usage.
pub struct Keys {
    inner: Mutex<Inner>,
}

struct Inner {
    keys: HashMap<String, Key>,
    /// key 用量，一个 key 一张「日 -> 次数」的表。
    /// Usage: for each key, a table of day to count.
    usage: HashMap<String, HashMap<String, u64>>,
    dirty: bool,
}

impl Keys {
    /// 从文件读。读不动就当一把都没有。
    ///
    /// Read from file. An unreadable file counts as no keys at all.
    pub fn new() -> Self {
        let (keys, usage) = load();
        Keys { inner: Mutex::new(Inner { keys, usage, dirty: false }) }
    }

    /// 认一把 key。停用或不存在都回 None。
    ///
    /// Recognise one key. Disabled or unknown both give None.
    pub fn lookup(&self, given: &str) -> Option<Key> {
        let inner = self.inner.lock().unwrap();
        let name = given.trim();
        if name.is_empty() {
            return None;
        }
        inner.keys.get(name).and_then(|k| {
            if k.disabled {
                None
            } else {
                Some(k.clone())
            }
        })
    }

    /// 一把 key 今天已经跑了几条。
    ///
    /// How many links one key has run today.
    pub fn used_today(&self, key: &str) -> u64 {
        let inner = self.inner.lock().unwrap();
        let today = today();
        inner.usage.get(key).and_then(|d| d.get(&today)).copied().unwrap_or(0)
    }

    /// 某把 key 在指定的一天跑了几条。
    ///
    /// How many links one key ran on a given day.
    pub fn used_on(&self, key: &str, day: &str) -> u64 {
        let inner = self.inner.lock().unwrap();
        inner.usage.get(key).and_then(|d| d.get(day)).copied().unwrap_or(0)
    }

    /// 真跑完了一次，记一笔。
    ///
    /// One real run finished; record it.
    pub fn count(&self, key: &str) {
        let mut inner = self.inner.lock().unwrap();
        let today = today();
        let slot = inner.usage.entry(key.to_string()).or_default();
        *slot.entry(today).or_insert(0) += 1;
        inner.dirty = true;
        drop(inner);
        self.save();
    }

    /// 新建一把 key，返回密钥字符串。
    ///
    /// Make a new key and return the key string.
    pub fn create(&self, daily_limit: u64, note: &str) -> String {
        let mut inner = self.inner.lock().unwrap();
        let name = fresh_name(&inner.keys);
        inner.keys.insert(
            name.clone(),
            Key {
                daily_limit,
                note: note.to_string(),
                disabled: false,
                made_at: auth::now_ms() / 1000,
            },
        );
        inner.dirty = true;
        drop(inner);
        self.save();
        name
    }

    /// 改额度或备注。
    ///
    /// Change the allowance or the note.
    pub fn update(&self, name: &str, daily_limit: Option<u64>, note: Option<String>, disabled: Option<bool>) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let Some(key) = inner.keys.get_mut(name) else {
            return false;
        };
        if let Some(v) = daily_limit {
            key.daily_limit = v;
        }
        if let Some(v) = note {
            key.note = v;
        }
        if let Some(v) = disabled {
            key.disabled = v;
        }
        inner.dirty = true;
        drop(inner);
        self.save();
        true
    }

    /// 删掉一把 key。
    ///
    /// Delete one key.
    pub fn delete(&self, name: &str) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let gone = inner.keys.remove(name).is_some();
        if gone {
            inner.dirty = true;
        }
        drop(inner);
        if gone {
            self.save();
        }
        gone
    }

    /// 面板要看的所有 key 和它们今天的用量。
    ///
    /// Every key the panel needs, with today's usage.
    pub fn snapshot(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        let today = today();
        let mut list = Vec::new();
        for (name, key) in &inner.keys {
            let used = inner
                .usage
                .get(name)
                .and_then(|d| d.get(&today))
                .copied()
                .unwrap_or(0);
            list.push(json!({
                "key": name,
                "daily_limit": key.daily_limit,
                "used_today": used,
                "left_today": key.daily_limit.saturating_sub(used),
                "note": key.note,
                "disabled": key.disabled,
                "made_at": key.made_at,
            }));
        }
        // 名字排序，面板顺序稳定，不会每次刷新都换位置。
        // Sorted by name so the panel's order is stable instead of shuffling on
        // every refresh.
        list.sort_by(|a, b| {
            a.get("key").and_then(Value::as_str).unwrap_or("")
                .cmp(b.get("key").and_then(Value::as_str).unwrap_or(""))
        });

        json!({
            "today": today,
            "count": inner.keys.len(),
            "keys": Value::Array(list),
        })
    }

    /// 落盘。
    ///
    /// Write out.
    fn save(&self) {
        let mut inner = self.inner.lock().unwrap();
        if !inner.dirty {
            return;
        }
        let mut keys = serde_json::Map::new();
        for (name, key) in &inner.keys {
            keys.insert(
                name.clone(),
                json!({
                    "daily_limit": key.daily_limit,
                    "note": key.note,
                    "disabled": key.disabled,
                    "made_at": key.made_at,
                }),
            );
        }
        let mut usage = serde_json::Map::new();
        for (name, days) in &inner.usage {
            usage.insert(name.clone(), json!(days));
        }

        let out = json!({ "keys": Value::Object(keys), "usage": Value::Object(usage) });
        if let Ok(text) = serde_json::to_string(&out) {
            let path = Path::new(config::KEYS_FILE);
            let temp = path.with_extension("json.tmp");
            if std::fs::write(&temp, text).is_ok() {
                let _ = std::fs::rename(&temp, path);
            }
        }
        inner.dirty = false;
    }
}

/// 造个没见过的名字。格式 `ak_` 加 24 位十六进制。
///
/// Make a name not already taken. The shape is `ak_` plus 24 hex digits.
fn fresh_name(taken: &HashMap<String, Key>) -> String {
    // 128 位的随机数，碰撞概率可以忽略；真撞了就再来一次。
    //
    // 128 bits of randomness, so collisions can be ignored; on a real clash just
    // go again.
    let mut rng = rand::thread_rng();
    for _ in 0..8 {
        let bytes: [u8; 16] = rng.gen();
        let name = format!("ak_{}", hex::encode(bytes));
        if !taken.contains_key(&name) {
            return name;
        }
    }
    // 八次都撞，基本不可能；兜底用时间戳，至少不会重复。
    //
    // Eight clashes in a row is practically impossible; fall back to the clock,
    // which at least will not repeat.
    format!("ak_{:016x}", auth::now_ms())
}

/// 今天几号（UTC），跟 quota 用同一个算法，两处必须一致。
///
/// Which day it is (UTC). Same algorithm as quota; the two must agree.
fn today() -> String {
    let secs = auth::now_ms() / 1000;
    let (y, m, d) = civil_from_days((secs / 86400) as i64);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

/// 民用历法天数换年月日，跟 quota.rs 里那份一样。
///
/// Civil days to year/month/day, the same as in quota.rs.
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

/// 从文件读。读不动就当空。
///
/// Read from file. An unreadable file counts as empty.
fn load() -> (HashMap<String, Key>, HashMap<String, HashMap<String, u64>>) {
    let mut keys = HashMap::new();
    let mut usage = HashMap::new();

    let Ok(text) = std::fs::read_to_string(config::KEYS_FILE) else {
        return (keys, usage);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
        return (keys, usage);
    };

    if let Some(table) = parsed.get("keys").and_then(Value::as_object) {
        for (name, record) in table {
            let Some(fields) = record.as_object() else { continue };
            keys.insert(
                name.clone(),
                Key {
                    daily_limit: fields
                        .get("daily_limit")
                        .and_then(Value::as_u64)
                        .unwrap_or(config::DEFAULT_DAILY_QUOTA),
                    note: fields.get("note").and_then(Value::as_str).unwrap_or("").to_string(),
                    disabled: fields.get("disabled").and_then(Value::as_bool).unwrap_or(false),
                    made_at: fields.get("made_at").and_then(Value::as_u64).unwrap_or(0),
                },
            );
        }
    }

    if let Some(table) = parsed.get("usage").and_then(Value::as_object) {
        for (name, days) in table {
            let Some(days) = days.as_object() else { continue };
            let mut per_day = HashMap::new();
            for (day, n) in days {
                if let Some(n) = n.as_u64() {
                    per_day.insert(day.clone(), n);
                }
            }
            usage.insert(name.clone(), per_day);
        }
    }

    (keys, usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 造出来的名字不撞且长得对_fresh_names_do_not_collide_and_look_right() {
        let empty: HashMap<String, Key> = HashMap::new();
        let a = fresh_name(&empty);
        assert!(a.starts_with("ak_"), "该有 ak_ 前缀 / should have the ak_ prefix");
        assert_eq!(a.len(), 3 + 32, "该是 3 加 32 个十六进制位 / should be 3 plus 32 hex digits");

        // 已经有的不能再给。
        // One already taken must not be given again.
        let mut taken = HashMap::new();
        taken.insert(
            a.clone(),
            Key { daily_limit: 1, note: String::new(), disabled: false, made_at: 0 },
        );
        let b = fresh_name(&taken);
        assert_ne!(a, b, "不该把已有的名字再发一次 / must not hand out a taken name");
    }

    #[test]
    fn 日期跟quota那边是一致的_the_date_matches_quota() {
        // 1970-01-01 是第 0 天；与 quota 用同一份算法，这里只防手滑改坏。
        // 1970-01-01 is day zero; the same algorithm as quota, checked here only
        // against a careless edit.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }
}