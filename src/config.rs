//! 所有可以调的数字都放在这里
//! Every number you might want to change lives here
//!
//! 把这些散在代码各处很容易改漏，所以集中一处。
//! Scattering these through the code makes it easy to miss one, so they are all
//! in a single place.

use std::time::Duration;

// ---------------------------------------------------------------------------
// 网址 / Web addresses
// ---------------------------------------------------------------------------

/// 登录服务器的接口前缀。
/// The address prefix for the login server.
pub const AUTH_API: &str = "https://auth.platorelay.com/api";

/// 用来生成测试链接的接口。
/// The address used to make test links.
pub const LINK_API: &str = "https://api.platoboost.net";

/// 生成测试链接时用的浏览器名字。
/// The browser name we send when making test links.
pub const LINK_AGENT: &str = "Platoboost Python Client/1.0";

// ---------------------------------------------------------------------------
// 步骤之间的等待 / Waiting between steps
// ---------------------------------------------------------------------------

/// 两次提交之间必须隔这么久。
///
/// 这是对面服务器的规定，不是我们随便定的。间隔不够它会回
/// "finishing checkpoints too fast" 并让你白等更久，所以别往下调。
///
/// Two submissions must be this far apart.
///
/// This is the far end's rule, not ours. Too close together and it replies
/// "finishing checkpoints too fast", which costs more time than it saves, so do
/// not lower it.
pub const MIN_STEP_GAP: Duration = Duration::from_millis(5000);

/// 在上面那个间隔之外，一开始多留的一点余量。
///
/// 我们只知道自己什么时候把请求发出去，对面看的是它什么时候收到。网络快慢
/// 有波动，所以刚好 5 秒发出去，可能 4.98 秒就到了。这点余量把波动吃掉，
/// 而且会自己变：一直顺就慢慢减少，被拒一次就立刻加回去。
///
/// A little extra on top of the gap above, to start with.
///
/// We only know when we sent a request; the far end goes by when it arrived.
/// Network speed wobbles, so sending at exactly 5 seconds can arrive at 4.98.
/// This extra bit absorbs the wobble, and it tunes itself: it shrinks while
/// things go well and jumps back up the moment we get refused.
pub const GAP_MARGIN_START: Duration = Duration::from_millis(250);

/// 余量最小值，再顺也不会低于这个。
/// The smallest the extra bit ever gets, no matter how well things go.
pub const GAP_MARGIN_MIN: Duration = Duration::from_millis(60);

/// 余量最大值，被拒很多次也不会超过这个。
/// The largest the extra bit ever gets, even after many refusals.
pub const GAP_MARGIN_MAX: Duration = Duration::from_millis(1500);

/// 顺利一次就减少这么多。
/// How much the extra bit shrinks after a good run.
pub const GAP_MARGIN_STEP_DOWN: Duration = Duration::from_millis(40);

/// 被拒一次就增加这么多。
/// How much the extra bit grows after a refusal.
pub const GAP_MARGIN_STEP_UP: Duration = Duration::from_millis(300);

/// 连续顺利几次才减少余量。太急着减会来回抖。
/// How many good runs in a row before shrinking. Shrinking too eagerly makes it
/// bounce up and down.
pub const CLEAN_STEPS_TO_RELAX: u64 = 3;

// ---------------------------------------------------------------------------
// 查钥匙 / Checking for the key
// ---------------------------------------------------------------------------

/// 最多查几次钥匙。
/// How many times at most we check whether the key is ready.
pub const POLL_MAX_ATTEMPTS: usize = 10;

/// 两次查询之间隔多久。
/// How long between checks.
pub const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 提交发出后等多久开始查钥匙。
///
/// 不等提交回话就先去查，两件事一起做，省掉一趟来回的时间。稍微等一下是为了
/// 不做明显太早的无用查询。
///
/// How long after sending a submission we start checking for the key.
///
/// We start checking without waiting for the submission to reply, so both happen
/// at once and we save one round of waiting. The small delay avoids an obviously
/// pointless early check.
pub const POLL_OVERLAP_DELAY: Duration = Duration::from_millis(50);

// ---------------------------------------------------------------------------
// 出错重试 / Retrying after problems
// ---------------------------------------------------------------------------

/// 被对面拦下时重试几次。
/// How many times we retry when the far end holds us back.
pub const STEP_THROTTLE_RETRIES: usize = 2;

/// 被拦下后先歇多久再试。
/// How long we rest after being held back, before trying again.
pub const STEP_THROTTLE_SLEEP: Duration = Duration::from_millis(2000);

/// 提交遇到网络抖动时当场重试几次。
/// How many times we retry a submission when the network hiccups.
pub const STEP_HTTP_RETRIES: usize = 3;

/// 每次网络重试之前歇多久。
/// How long we rest before each network retry.
pub const STEP_RETRY_SLEEP: Duration = Duration::from_millis(500);

// ---------------------------------------------------------------------------
// 走几轮 / How many rounds
// ---------------------------------------------------------------------------

/// 默认走几轮。实际轮数由服务器给的关卡数决定，这只是起点。
/// Default number of rounds. The real number comes from how many checkpoints the
/// server reports; this is only a starting point.
pub const DEFAULT_MAX_ROUNDS: usize = 3;

/// 硬上限，防止万一转不出来一直转。
/// A hard ceiling, so a stuck link cannot loop forever.
pub const MAX_ROUNDS_HARD_CAP: usize = 12;

// ---------------------------------------------------------------------------
// 网络连接 / Network connections
// ---------------------------------------------------------------------------

/// 建立连接最多等多久。
/// How long we wait at most to open a connection.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// 一个请求整体最多等多久。
/// How long we wait at most for one whole request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);

/// 连接闲着多久还留着不关。
///
/// 留着很重要：走已经开好的连接发一次请求，比新开一条快一倍。
///
/// How long an idle connection is kept open.
///
/// Keeping them matters: a request over an already-open connection is about
/// twice as fast as over a fresh one.
pub const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------
// 网页接口 / Web interface
// ---------------------------------------------------------------------------

/// 默认端口。
/// Default port.
pub const DEFAULT_PORT: u16 = 2233;

/// 默认监听地址。只想本机访问就用 127.0.0.1。
/// Default listen address. Use 127.0.0.1 if you only want local access.
pub const DEFAULT_HOST: &str = "0.0.0.0";

/// 钥匙记多久。跟钥匙本身的有效期一样长。
/// How long we remember a key. Same as how long the key itself lasts.
pub const CACHE_TTL: Duration = Duration::from_secs(24 * 3600);

/// 记钥匙的文件名。
/// The file we write remembered keys into.
pub const CACHE_FILE: &str = ".key_cache.json";

// ---------------------------------------------------------------------------
// 显示用的固定文字 / Fixed text shown to callers
// ---------------------------------------------------------------------------

/// 接口返回里的制作者。
/// The maker name in the reply.
pub const MADE_BY: &str = "Shuang";

/// 接口返回里的群号。
/// The group number in the reply.
pub const QQ_GROUP: &str = "172622971";
// ---------------------------------------------------------------------------
// 每日配额 / Daily quota
// ---------------------------------------------------------------------------

/// 没带 apikey 的请求，每天最多放行多少条不同的链接。
///
/// 只数**不同的链接**：同一条链接问多少次都不占额度（有缓存挡着，本来也
/// 不花服务器）。
///
/// 带 apikey 的走 apikey 自己的额度，见 [`apikey`]。
///
/// How many distinct links a request without an apikey may run per day.
///
/// Only **distinct links** count: asking about one link any number of times
/// takes no allowance (the cache stops it, costing nothing anyway).
///
/// A request with an apikey draws on that key's own allowance; see [`apikey`].
pub const DEFAULT_DAILY_QUOTA: u64 = 20;

/// 配额账本的文件名。
/// The file the quota ledger lives in.
pub const QUOTA_FILE: &str = ".quota.json";

/// apikey 的文件名。
/// The file the api keys live in.
pub const KEYS_FILE: &str = ".keys.json";
// ---------------------------------------------------------------------------
// 管理面板 / Admin panel
// ---------------------------------------------------------------------------

/// 面板的登录口令。**改这一行，别用默认的。**
///
/// 留空字符串表示不要口令 —— 那就真别开面板了。口令是明文写在这里的，
/// 谁拿到源码谁就知道，所以上线前务必改掉。
///
/// The panel's password. **Change this; do not ship the default.**
///
/// An empty string means no password — and in that case do not enable the panel
/// at all. The password sits here in plain text, so anyone with the source
/// knows it; change it before going live.
pub const PANEL_PASSWORD: &str = "Shuang_Admin_2026";

/// 面板的 Cookie 名字。改一下也无妨，只是个代号。
/// The name of the panel's cookie. Renaming it is fine; it is only a label.
pub const PANEL_COOKIE: &str = "shuang_panel_auth";

/// Cookie 多久过期（秒）。
/// How long the cookie lasts (seconds).
pub const PANEL_COOKIE_TTL: u64 = 12 * 3600;
