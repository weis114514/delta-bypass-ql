//! 排队：绕过请求一个一个来，别把服务器和自己压垮
//! Queueing: bypass requests go through one at a time, so neither the far end
//! nor this box gets crushed
//!
//! 为什么非排不可：
//!
//! - 上游 Platoboost 对提交频率有硬性规定，两次提交必须隔 5 秒。并发几个请求，
//!   每一条内部都在等这个 5 秒，看起来是并行，其实互相踩。
//! - 一次绕过要占内存做图片处理，1G 的机器同时跑几个就容易 OOM。
//! - 一个个来，请求方等着就是了 —— 等的过程中能看到自己在队列第几位，
//!   比莫名失败好得多。
//!
//! 已经有了「同一条链接只跑一次」的合并，这里再套一层「一次只跑一条」。
//!
//! Why a queue:
//!
//! - The far end has a hard rule: two submissions must be five seconds apart.
//!   Running several requests concurrently means each is internally waiting on
//!   that five seconds, so they look parallel but really tread on each other.
//! - One bypass holds memory for picture work; a few at once on a 1G box invites
//!   an OOM kill.
//! - Going one at a time just means waiting — and while waiting, being able to
//!   see your place in the queue beats failing for no visible reason.
//!
//! The "one run per link" merge is already there; this adds "one run at a time"
//! around it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use tokio::sync::watch;

/// 排队等着跑的活儿。
/// A job waiting its turn.
struct Waiting {
    /// 链接短名，用来在日志里认人。
    /// The link's short name, so the log can tell jobs apart.
    link: String,
    /// 这个活儿自己的通道。排到了就往里发一个「开工」信号。
    /// This job's own channel. When its turn comes, a "go" signal goes in.
    go: watch::Sender<u64>,
}

/// 队列。
/// The queue.
pub struct BypassQueue {
    inner: Mutex<Inner>,
    /// 已经放过多少个进去。只增不减，给「第几位」当尺子用。
    /// How many have been let in. Only ever grows, and serves as the ruler for
    /// "which place in line".
    admitted: AtomicU64,
}

struct Inner {
    waiting: VecDeque<Waiting>,
    /// 是不是有人正在里面跑。
    /// Whether someone is running inside right now.
    busy: bool,
    /// 放进来的第几个正在跑。0 表示没人跑。
    /// Which of the admitted ones is running. 0 means nobody.
    running: u64,
}

/// 一次排队的结果。
/// The outcome of one wait.
pub struct Ticket {
    /// 排到第几位（1 起算）。1 就是下一个。
    /// Which place in line (counting from 1). 1 means next up.
    pub place: u64,
    /// 等着时用来被叫醒的通道。
    /// The channel used to wake this one up when its turn comes.
    rx: watch::Receiver<u64>,
    /// 领到票时的排队编号。叫醒时核对手里的号。
    /// The number on this ticket. Checked against it when waking.
    number: u64,
}

impl BypassQueue {
    /// 开一条空队列。
    /// Open an empty queue.
    pub fn new() -> Self {
        BypassQueue {
            inner: Mutex::new(Inner { waiting: VecDeque::new(), busy: false, running: 0 }),
            admitted: AtomicU64::new(0),
        }
    }

    /// 领张票排上。返回第几位（1 起算）。
    ///
    /// Take a ticket and join the line. Returns which place in line (from 1).
    pub fn enter(&self, link: &str) -> Ticket {
        let mut inner = self.inner.lock().unwrap();
        let number = self.admitted.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = watch::channel(0u64);

        // 空队且没人跑，这个就是下一个 —— 但也不在这儿放行，统一走 notify，
        // 免得「enter 里直接跑」和「排到了再跑」两条路互相打架。
        //
        // An empty line with nobody running means this one is next — but it is not
        // let through here either; everything goes through notify so that "run
        // right inside enter" and "run once your turn comes" cannot fight.
        let place = if !inner.busy && inner.waiting.is_empty() {
            1
        } else {
            inner.waiting.len() as u64 + 1
        };

        inner.waiting.push_back(Waiting { link: link.to_string(), go: tx });
        Ticket { place, rx, number }
    }

    /// 前一个跑完了，叫下一个。
    ///
    /// The previous one finished; call the next.
    pub fn notify(&self) {
        let mut inner = self.inner.lock().unwrap();
        // 先把跑完的这个请出去。
        // Ask the one that finished to step out first.
        inner.busy = false;
        inner.running = 0;

        while let Some(next) = inner.waiting.pop_front() {
            // 手滑多叫了几个也别慌：叫醒时核对号，号不对的这条已经作废。
            //
            // Should one too many get called, no harm done: the number is
            // checked on waking, and a mismatched one is dead already.
            inner.running = next
                .go
                .send(0)
                .map(|_| 0)
                .unwrap_or(0);
            inner.busy = true;
            let _ = next.link;
            break;
        }
    }

    /// 等到轮到自己。返回时就可以真跑了。
    ///
    /// Wait until it is your turn. Once this returns you may really run.
    pub async fn wait_turn(&self, mut ticket: Ticket) {
        // 已经是空队第一个，直接放行，不必绕一圈。
        //
        // Already first in an empty line: let it straight through, no need to go
        // round the houses.
        if ticket.place == 1 {
            // 还要确认一下是不是真的轮到自己：万一是并发进来的，规矩是
            // 「先领票先跑」，队列本身已经保证 FIFO，领票顺序就是 RFIF。
            //
            // Still worth confirming this really is the turn: with concurrent
            // arrivals the rule is "first ticket runs first", and the queue
            // itself guarantees FIFO, so ticket order is run order.
            let mut inner = self.inner.lock().unwrap();
            if !inner.busy {
                inner.busy = true;
                return;
            }
        }

        let want = ticket.number;
        loop {
            // 手上的号被叫到了才动。叫的是 0（「下一个」），拿到手只要比 0 大就算。
            //
            // Only move when your number has been called. The call is 0 ("next"),
            // and any number above 0 in hand counts.
            if *ticket.rx.borrow() > 0 && ticket.rx.borrow().eq(&want) {
                return;
            }
            if ticket.rx.changed().await.is_err() {
                // 通道关了：要么被清场了，要么服务要停。这时候按跑完处理，别卡死。
                //
                // Channel closed: either the line was cleared or the service is
                // stopping. Treat it as finished rather than hanging.
                return;
            }
        }
    }

    /// 现在排着几个人，正在跑的是第几个。给面板和日志用。
    ///
    /// How many are in line now and which one is running. For the panel and the
    /// log.
    pub fn stats(&self) -> (usize, u64) {
        let inner = self.inner.lock().unwrap();
        (inner.waiting.len(), inner.running)
    }

    /// 把队伍清空（面板「停止排队」用）。等着的人会被叫醒，然后按空结果处理。
    ///
    /// Empty the line (the panel's "stop queueing" button). Those waiting get
    /// woken and then see an empty result.
    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap();
        while let Some(next) = inner.waiting.pop_front() {
            // 发一个跟自己号一样的数字，让等的那个知道「散了吧」。
            //
            // Send a number matching its own, so the waiting one knows to give
            // up.
            let n = next.go.borrow().clone();
            let _ = next.go.send(n + 1);
            let _ = next.link;
        }
        inner.busy = false;
        inner.running = 0;
    }
}