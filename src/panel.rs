//! 管理面板：发 key、看用量、停排队
//! The admin panel: hand out keys, watch usage, stop the queue
//!
//! 面板挂在 `/admin`，跟 API 各走各的路径。安防是三件事叠起来的：
//!
//! - **口令。** 登录一次，换一个盖了时间戳的 Cookie。
//! - **盖戳。** Cookie 里是 `口令 + 过期时间` 的 SHA-256，改一个字就对不上。
//! - **时间。** Cookie 本身带过期时间，过期作废。
//!
//! 这不是银行级安防，是「别让路过的人随手把你家钥匙全改了」。口令明文写在
//! `config::PANEL_PASSWORD`，谁拿到源码谁就知道，所以：
//!
//! - 上线前**务必改掉默认口令**；
//! - nginx 上再给 `/admin` 加一层 IP 白名单或 Basic Auth，双保险。
//!
//! The panel hangs off `/admin`, a path of its own. Security is three things
//! stacked:
//!
//! - **A password.** Sign in once, get a cookie stamped with a timestamp.
//! - **A stamp.** The cookie holds the SHA-256 of the password plus the expiry;
//!   change one character and it no longer matches.
//! - **Time.** The cookie carries its own expiry and dies on schedule.
//!
//! This is not bank-grade security; it is "do not let a passer-by hand out all
//! your keys by accident". The password sits in plain text in
//! `config::PANEL_PASSWORD`, so anyone with the source knows it, which means:
//!
//! - **Change the default password before going live.**
//! - Add an IP allow-list or Basic Auth on `/admin` in nginx, for a second layer.

use std::sync::Arc;

use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::apikey::Keys;
use crate::config;
use crate::quota::Quota;

// ---------------------------------------------------------------------------
// 页面 / The pages
//
// 三个页面都以 base64 塞进来，用的时候再解。这样源码里没有一行 HTML，
// 改样式要动 `build_html.py` 重新生成，别在这里手改。
//
// The three pages come in as base64 and are decoded on use. That way there is
// not one line of HTML in the source; to restyle them, run `build_html.py`
// again rather than editing anything here.
// ---------------------------------------------------------------------------

/// 解码一段 base64 成字符串。坏了就回空串，别让面板整个崩了。
///
/// Decode a base64 run into a string. Broken means an empty string rather than
/// taking the whole panel down.
pub fn unbase64(runs: &[&str]) -> String {
    let joined = runs.concat();
    match base64::engine::general_purpose::STANDARD.decode(joined.as_bytes()) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// 主页面的 base64。原文件在 `panel_src` 之外，见 build_html.py。
pub const HOME_B64: &[&str] = &[
    "PCFET0NUWVBFIGh0bWw+CjxodG1sIGxhbmc9InpoLUNOIj4KPGhlYWQ+CjxtZXRhIGNoYXJzZXQ9IlVURi04Ij4K",
    "PG1ldGEgbmFtZT0idmlld3BvcnQiIGNvbnRlbnQ9IndpZHRoPWRldmljZS13aWR0aCwgaW5pdGlhbC1zY2FsZT0x",
    "LjAiPgo8dGl0bGU+U2h1YW5nIEFQSTwvdGl0bGU+CjxsaW5rIHJlbD0iaWNvbiIgaHJlZj0iZGF0YTppbWFnZS9w",
    "bmc7YmFzZTY0LElDT04iPgo8c3R5bGU+Cip7bWFyZ2luOjA7cGFkZGluZzowO2JveC1zaXppbmc6Ym9yZGVyLWJv",
    "eH0KaHRtbCxib2R5e2hlaWdodDoxMDAlfQpib2R5ewogIGZvbnQtZmFtaWx5OiJHZW9yZ2lhIiwiU29uZ3RpIFND",
    "IiwiU1RTb25nIiwiU2ltU3VuIixzZXJpZjsKICBmb250LXdlaWdodDozMDA7CiAgYmFja2dyb3VuZDojZjdmNGYw",
    "OwogIGNvbG9yOiMzYTNhM2E7CiAgb3ZlcmZsb3c6aGlkZGVuOwogIGRpc3BsYXk6ZmxleDtmbGV4LWRpcmVjdGlv",
    "bjpjb2x1bW47Cn0KLndyYXB7ZmxleDoxO2Rpc3BsYXk6ZmxleDtmbGV4LWRpcmVjdGlvbjpjb2x1bW47YWxpZ24t",
    "aXRlbXM6Y2VudGVyO2p1c3RpZnktY29udGVudDpjZW50ZXI7cG9zaXRpb246cmVsYXRpdmU7ei1pbmRleDoyO3Bh",
    "ZGRpbmc6MjBweH0KLmF2YXRhcnsKICB3aWR0aDoxMzJweDtoZWlnaHQ6MTMycHg7Ym9yZGVyLXJhZGl1czo1MCU7",
    "CiAgYm9yZGVyOjJweCBzb2xpZCByZ2JhKDIxNCwxNjAsMTc4LC40NSk7CiAgYm94LXNoYWRvdzowIDZweCAyMnB4",
    "IHJnYmEoMTgwLDEyMCwxNDAsLjIwKTsKICBvYmplY3QtZml0OmNvdmVyO21hcmdpbi1ib3R0b206MjZweDsKICBh",
    "bmltYXRpb246YnJlYXRoZSA1cyBlYXNlLWluLW91dCBpbmZpbml0ZTsKfQpAa2V5ZnJhbWVzIGJyZWF0aGV7MCUs",
    "MTAwJXt0cmFuc2Zvcm06c2NhbGUoMSl9NTAle3RyYW5zZm9ybTpzY2FsZSgxLjAzNSl9fQpoMXsKICBmb250LXNp",
    "emU6MzBweDtmb250LXdlaWdodDozMDA7bGV0dGVyLXNwYWNpbmc6LjIyZW07CiAgY29sb3I6IzRhM2Y0MjttYXJn",
    "aW4tYm90dG9tOjZweDsKfQouc3Vie2ZvbnQtc2l6ZToxMnB4O2ZvbnQtd2VpZ2h0OjMwMDtsZXR0ZXItc3BhY2lu",
    "ZzouM2VtO2NvbG9yOiNhODlhYTA7bWFyZ2luLWJvdHRvbToyNnB4fQoubGluZXsKICBmb250LXNpemU6MTdweDtm",
    "b250LXdlaWdodDozMDA7Y29sb3I6IzVjNTE1NTttaW4taGVpZ2h0OjI2cHg7CiAgbGV0dGVyLXNwYWNpbmc6LjA2",
    "ZW07cGFkZGluZzowIDEycHg7CiAgdGV4dC1hbGlnbjpjZW50ZXI7bWF4LXdpZHRoOjg4dnc7CiAgd2hpdGUtc3Bh",
    "Y2U6bm93cmFwO292ZXJmbG93OmhpZGRlbjt0ZXh0LW92ZXJmbG93OmVsbGlwc2lzOwp9Ci5jdXJzb3J7CiAgZGlz",
    "cGxheTppbmxpbmUtYmxvY2s7d2lkdGg6MXB4O2hlaWdodDoxN3B4OwogIGJhY2tncm91bmQ6I2M5OGZhNDttYXJn",
    "aW4tbGVmdDoycHg7CiAgdmVydGljYWwtYWxpZ246LTJweDsKICBhbmltYXRpb246YmxpbmsgMS4wNXMgc3RlcC1l",
    "bmQgaW5maW5pdGU7Cn0KQGtleWZyYW1lcyBibGlua3swJSwxMDAle29wYWNpdHk6MX01MCV7b3BhY2l0eTowfX0K",
    "Y2FudmFzI2NhbnZhc19zYWt1cmF7cG9zaXRpb246Zml4ZWQ7bGVmdDowO3RvcDowO3BvaW50ZXItZXZlbnRzOm5v",
    "bmU7ei1pbmRleDoxfQpAbWVkaWEobWF4LXdpZHRoOjUyMHB4KXsKICBoMXtmb250LXNpemU6MjNweH0KICAuYXZh",
    "dGFye3dpZHRoOjEwNHB4O2hlaWdodDoxMDRweH0KICAubGluZXtmb250LXNpemU6MTVweH0KfQo8L3N0eWxlPgo8",
    "L2hlYWQ+Cjxib2R5PgoKPGRpdiBjbGFzcz0id3JhcCI+CiAgPGltZyBjbGFzcz0iYXZhdGFyIiBzcmM9ImRhdGE6",
    "aW1hZ2UvcG5nO2Jhc2U2NCxBVkFUQVIiIGFsdD0iU2h1YW5nIj4KICA8aDE+U2h1YW5nIEFQSTwvaDE+CiAgPGRp",
    "diBjbGFzcz0ic3ViIj5EIEUgTCBUIEEgICBCIFkgUCBBIFMgUzwvZGl2PgogIDxkaXYgY2xhc3M9ImxpbmUiPjxz",
    "cGFuIGlkPSJ0eXBlZCI+PC9zcGFuPjxzcGFuIGNsYXNzPSJjdXJzb3IiPjwvc3Bhbj48L2Rpdj4KPC9kaXY+Cgo8",
    "c2NyaXB0PgovKiAtLS0tLS0tLS0tIFNha3VyYSBRdWFpbnQgbW9kaWZpZWQgLS0tLS0tLS0tLSAqLwp2YXIgc3Rv",
    "cCwgc3RhdGljeDsKdmFyIGltZyA9IG5ldyBJbWFnZSgpOwppbWcuc3JjID0gImRhdGE6aW1hZ2UvcG5nO2Jhc2U2",
    "NCxTQUtVUkEiOwoKdmFyIHNha3VyYU51bSA9IDIxOwp2YXIgbGltaXRUaW1lcyA9IC0xOwoKdmFyIGxpbWl0QXJy",
    "YXkgPSBuZXcgQXJyYXkoc2FrdXJhTnVtKTsKZm9yKHZhciBpbmRleCA9IDA7aW5kZXggPCBzYWt1cmFOdW07aW5k",
    "ZXgrKyl7CiAgICBsaW1pdEFycmF5W2luZGV4XSA9IGxpbWl0VGltZXM7Cn0KCmZ1bmN0aW9uIFNha3VyYSh4LCB5",
    "LCBzLCByLCBmbiwgaWR4KSB7CiAgICB0aGlzLnggPSB4OwogICAgdGhpcy55ID0geTsKICAgIHRoaXMucyA9IHM7",
    "CiAgICB0aGlzLnIgPSByOwogICAgdGhpcy5mbiA9IGZuOwogICAgdGhpcy5pZHggPSBpZHg7Cn0KClNha3VyYS5w",
    "cm90b3R5cGUuZHJhdyA9IGZ1bmN0aW9uKGN4dCkgewogICAgY3h0LnNhdmUoKTsKICAgIHZhciB4YyA9IDQwICog",
    "dGhpcy5zIC8gNDsKICAgIGN4dC50cmFuc2xhdGUodGhpcy54LCB0aGlzLnkpOwogICAgY3h0LnJvdGF0ZSh0aGlz",
    "LnIpOwogICAgY3h0LmRyYXdJbWFnZShpbWcsIDAsIDAsIDQwICogdGhpcy5zLCA0MCAqIHRoaXMucykKICAgIGN4",
    "dC5yZXN0b3JlKCk7Cn0KClNha3VyYS5wcm90b3R5cGUudXBkYXRlID0gZnVuY3Rpb24oKSB7CiAgICB0aGlzLngg",
    "PSB0aGlzLmZuLngodGhpcy54LCB0aGlzLnkpOwogICAgdGhpcy55ID0gdGhpcy5mbi55KHRoaXMueSwgdGhpcy55",
    "KTsKICAgIHRoaXMuciA9IHRoaXMuZm4ucih0aGlzLnIpOwoKICAgIGlmKHRoaXMueCA+IHdpbmRvdy5pbm5lcldp",
    "ZHRoIHx8IHRoaXMueCA8IDAgfHwKICAgICAgICB0aGlzLnkgPiB3aW5kb3cuaW5uZXJIZWlnaHQgfHwgdGhpcy55",
    "IDwgMCkgewoKICAgICAgICBpZiAobGltaXRBcnJheVt0aGlzLmlkeF0gPT0gLTEpIHsKICAgICAgICAgICAgdGhp",
    "cy5yID0gZ2V0UmFuZG9tKCdmbnInKTsKICAgICAgICAgICAgaWYoTWF0aC5yYW5kb20oKSA+IDAuNCkgewogICAg",
    "ICAgICAgICAgICAgdGhpcy54ID0gZ2V0UmFuZG9tKCd4Jyk7CiAgICAgICAgICAgICAgICB0aGlzLnkgPSAwOwog",
    "ICAgICAgICAgICAgICAgdGhpcy5zID0gZ2V0UmFuZG9tKCdzJyk7CiAgICAgICAgICAgICAgICB0aGlzLnIgPSBn",
    "ZXRSYW5kb20oJ3InKTsKICAgICAgICAgICAgfSBlbHNlIHsKICAgICAgICAgICAgICAgIHRoaXMueCA9IHdpbmRv",
    "dy5pbm5lcldpZHRoOwogICAgICAgICAgICAgICAgdGhpcy55ID0gZ2V0UmFuZG9tKCd5Jyk7CiAgICAgICAgICAg",
    "ICAgICB0aGlzLnMgPSBnZXRSYW5kb20oJ3MnKTsKICAgICAgICAgICAgICAgIHRoaXMuciA9IGdldFJhbmRvbSgn",
    "cicpOwogICAgICAgICAgICB9CiAgICAgICAgfQogICAgICAgIGVsc2UgewogICAgICAgICAgICBpZiAobGltaXRB",
    "cnJheVt0aGlzLmlkeF0gPiAwKSB7CiAgICAgICAgICAgICAgICB0aGlzLnIgPSBnZXRSYW5kb20oJ2ZucicpOwog",
    "ICAgICAgICAgICAgICAgaWYoTWF0aC5yYW5kb20oKSA+IDAuNCkgewogICAgICAgICAgICAgICAgICAgIHRoaXMu",
    "eCA9IGdldFJhbmRvbSgneCcpOwogICAgICAgICAgICAgICAgICAgIHRoaXMueSA9IDA7CiAgICAgICAgICAgICAg",
    "ICAgICAgdGhpcy5zID0gZ2V0UmFuZG9tKCdzJyk7CiAgICAgICAgICAgICAgICAgICAgdGhpcy5yID0gZ2V0UmFu",
    "ZG9tKCdyJyk7CiAgICAgICAgICAgICAgICB9IGVsc2UgewogICAgICAgICAgICAgICAgICAgIHRoaXMueCA9IHdp",
    "bmRvdy5pbm5lcldpZHRoOwogICAgICAgICAgICAgICAgICAgIHRoaXMueSA9IGdldFJhbmRvbSgneScpOwogICAg",
    "ICAgICAgICAgICAgICAgIHRoaXMucyA9IGdldFJhbmRvbSgncycpOwogICAgICAgICAgICAgICAgICAgIHRoaXMu",
    "ciA9IGdldFJhbmRvbSgncicpOwogICAgICAgICAgICAgICAgfQogICAgICAgICAgICAgICAgbGltaXRBcnJheVt0",
    "aGlzLmlkeF0tLTsKICAgICAgICAgICAgfQogICAgICAgIH0KICAgIH0KfQoKU2FrdXJhTGlzdCA9IGZ1bmN0aW9u",
    "KCkgewogICAgdGhpcy5saXN0ID0gW107Cn0KU2FrdXJhTGlzdC5wcm90b3R5cGUucHVzaCA9IGZ1bmN0aW9uKHNh",
    "a3VyYSkgewogICAgdGhpcy5saXN0LnB1c2goc2FrdXJhKTsKfQpTYWt1cmFMaXN0LnByb3RvdHlwZS51cGRhdGUg",
    "PSBmdW5jdGlvbigpIHsKICAgIGZvcih2YXIgaSA9IDAsIGxlbiA9IHRoaXMubGlzdC5sZW5ndGg7IGkgPCBsZW47",
    "IGkrKykgewogICAgICAgIHRoaXMubGlzdFtpXS51cGRhdGUoKTsKICAgIH0KfQpTYWt1cmFMaXN0LnByb3RvdHlw",
    "ZS5kcmF3ID0gZnVuY3Rpb24oY3h0KSB7CiAgICBmb3IodmFyIGkgPSAwLCBsZW4gPSB0aGlzLmxpc3QubGVuZ3Ro",
    "OyBpIDwgbGVuOyBpKyspIHsKICAgICAgICB0aGlzLmxpc3RbaV0uZHJhdyhjeHQpOwogICAgfQp9ClNha3VyYUxp",
    "c3QucHJvdG90eXBlLmdldCA9IGZ1bmN0aW9uKGkpIHsKICAgIHJldHVybiB0aGlzLmxpc3RbaV07Cn0KU2FrdXJh",
    "TGlzdC5wcm90b3R5cGUuc2l6ZSA9IGZ1bmN0aW9uKCkgewogICAgcmV0dXJuIHRoaXMubGlzdC5sZW5ndGg7Cn0K",
    "CmZ1bmN0aW9uIGdldFJhbmRvbShvcHRpb24pIHsKICAgIHZhciByZXQsIHJhbmRvbTsKICAgIHN3aXRjaChvcHRp",
    "b24pIHsKICAgICAgICBjYXNlICd4JzoKICAgICAgICAgICAgcmV0ID0gTWF0aC5yYW5kb20oKSAqIHdpbmRvdy5p",
    "bm5lcldpZHRoOwogICAgICAgICAgICBicmVhazsKICAgICAgICBjYXNlICd5JzoKICAgICAgICAgICAgcmV0ID0g",
    "TWF0aC5yYW5kb20oKSAqIHdpbmRvdy5pbm5lckhlaWdodDsKICAgICAgICAgICAgYnJlYWs7CiAgICAgICAgY2Fz",
    "ZSAncyc6CiAgICAgICAgICAgIHJldCA9IE1hdGgucmFuZG9tKCk7CiAgICAgICAgICAgIGJyZWFrOwogICAgICAg",
    "IGNhc2UgJ3InOgogICAgICAgICAgICByZXQgPSBNYXRoLnJhbmRvbSgpICogNjsKICAgICAgICAgICAgYnJlYWs7",
    "CiAgICAgICAgY2FzZSAnZm54JzoKICAgICAgICAgICAgcmFuZG9tID0gLTAuNSArIE1hdGgucmFuZG9tKCkgKiAx",
    "OwogICAgICAgICAgICByZXQgPSBmdW5jdGlvbih4LCB5KSB7CiAgICAgICAgICAgICAgICByZXR1cm4geCArIDAu",
    "NSAqIHJhbmRvbSAtIDEuNzsKICAgICAgICAgICAgfTsKICAgICAgICAgICAgYnJlYWs7CiAgICAgICAgY2FzZSAn",
    "Zm55JzoKICAgICAgICAgICAgcmFuZG9tID0gMS41ICsgTWF0aC5yYW5kb20oKSAqIDAuNwogICAgICAgICAgICBy",
    "ZXQgPSBmdW5jdGlvbih4LCB5KSB7CiAgICAgICAgICAgICAgICByZXR1cm4geSArIHJhbmRvbTsKICAgICAgICAg",
    "ICAgfTsKICAgICAgICAgICAgYnJlYWs7CiAgICAgICAgY2FzZSAnZm5yJzoKICAgICAgICAgICAgcmFuZG9tID0g",
    "TWF0aC5yYW5kb20oKSAqIDAuMDM7CiAgICAgICAgICAgIHJldCA9IGZ1bmN0aW9uKHIpIHsKICAgICAgICAgICAg",
    "ICAgIHJldHVybiByICsgcmFuZG9tOwogICAgICAgICAgICB9OwogICAgICAgICAgICBicmVhazsKICAgIH0KICAg",
    "IHJldHVybiByZXQ7Cn0KCmZ1bmN0aW9uIHN0YXJ0U2FrdXJhKCkgewogICAgcmVxdWVzdEFuaW1hdGlvbkZyYW1l",
    "ID0gd2luZG93LnJlcXVlc3RBbmltYXRpb25GcmFtZSB8fAogICAgICAgIHdpbmRvdy5tb3pSZXF1ZXN0QW5pbWF0",
    "aW9uRnJhbWUgfHwKICAgICAgICB3aW5kb3cud2Via2l0UmVxdWVzdEFuaW1hdGlvbkZyYW1lIHx8CiAgICAgICAg",
    "d2luZG93Lm1zUmVxdWVzdEFuaW1hdGlvbkZyYW1lIHx8CiAgICAgICAgd2luZG93Lm9SZXF1ZXN0QW5pbWF0aW9u",
    "RnJhbWU7CiAgICB2YXIgY2FudmFzID0gZG9jdW1lbnQuY3JlYXRlRWxlbWVudCgnY2FudmFzJyksCiAgICAgICAg",
    "Y3h0OwogICAgc3RhdGljeCA9IHRydWU7CiAgICBjYW52YXMuaGVpZ2h0ID0gd2luZG93LmlubmVySGVpZ2h0Owog",
    "ICAgY2FudmFzLndpZHRoID0gd2luZG93LmlubmVyV2lkdGg7CiAgICBjYW52YXMuc2V0QXR0cmlidXRlKCdzdHls",
    "ZScsICdwb3NpdGlvbjogZml4ZWQ7bGVmdDogMDt0b3A6IDA7cG9pbnRlci1ldmVudHM6IG5vbmU7ei1pbmRleDox",
    "OycpOwogICAgY2FudmFzLnNldEF0dHJpYnV0ZSgnaWQnLCAnY2FudmFzX3Nha3VyYScpOwogICAgZG9jdW1lbnQu",
    "Z2V0RWxlbWVudHNCeVRhZ05hbWUoJ2JvZHknKVswXS5hcHBlbmRDaGlsZChjYW52YXMpOwogICAgY3h0ID0gY2Fu",
    "dmFzLmdldENvbnRleHQoJzJkJyk7CiAgICB2YXIgc2FrdXJhTGlzdCA9IG5ldyBTYWt1cmFMaXN0KCk7CiAgICBm",
    "b3IodmFyIGkgPSAwOyBpIDwgc2FrdXJhTnVtOyBpKyspIHsKICAgICAgICB2YXIgc2FrdXJhLCByYW5kb21YLCBy",
    "YW5kb21ZLCByYW5kb21TLCByYW5kb21SLCByYW5kb21GbngsIHJhbmRvbUZueSwgcmFuZG9tRm5SOwogICAgICAg",
    "IHJhbmRvbVggPSBnZXRSYW5kb20oJ3gnKTsKICAgICAgICByYW5kb21ZID0gZ2V0UmFuZG9tKCd5Jyk7CiAgICAg",
    "ICAgcmFuZG9tUyA9IGdldFJhbmRvbSgncycpOwogICAgICAgIHJhbmRvbVIgPSBnZXRSYW5kb20oJ3InKTsKICAg",
    "ICAgICByYW5kb21GbnggPSBnZXRSYW5kb20oJ2ZueCcpOwogICAgICAgIHJhbmRvbUZueSA9IGdldFJhbmRvbSgn",
    "Zm55Jyk7CiAgICAgICAgcmFuZG9tRm5SID0gZ2V0UmFuZG9tKCdmbnInKTsKICAgICAgICBzYWt1cmEgPSBuZXcg",
    "U2FrdXJhKHJhbmRvbVgsIHJhbmRvbVksIHJhbmRvbVMsIHJhbmRvbVIsIHsKICAgICAgICAgICAgeDogcmFuZG9t",
    "Rm54LAogICAgICAgICAgICB5OiByYW5kb21GbnksCiAgICAgICAgICAgIHI6IHJhbmRvbUZuUgogICAgICAgIH0s",
    "IGkpOwogICAgICAgIHNha3VyYS5kcmF3KGN4dCk7CiAgICAgICAgc2FrdXJhTGlzdC5wdXNoKHNha3VyYSk7CiAg",
    "ICB9CgogICAgc3RvcCA9IHJlcXVlc3RBbmltYXRpb25GcmFtZShmdW5jdGlvbigpIHsKICAgICAgICBjeHQuY2xl",
    "YXJSZWN0KDAsIDAsIGNhbnZhcy53aWR0aCwgY2FudmFzLmhlaWdodCk7CiAgICAgICAgc2FrdXJhTGlzdC51cGRh",
    "dGUoKTsKICAgICAgICBzYWt1cmFMaXN0LmRyYXcoY3h0KTsKICAgICAgICBzdG9wID0gcmVxdWVzdEFuaW1hdGlv",
    "bkZyYW1lKGFyZ3VtZW50cy5jYWxsZWUpOwogICAgfSkKfQoKd2luZG93Lm9ucmVzaXplID0gZnVuY3Rpb24oKSB7",
    "CiAgICB2YXIgY2FudmFzU25vdyA9IGRvY3VtZW50LmdldEVsZW1lbnRCeUlkKCdjYW52YXNfc2FrdXJhJyk7CiAg",
    "ICBpZiAoY2FudmFzU25vdykgewogICAgICAgIGNhbnZhc1Nub3cud2lkdGggPSB3aW5kb3cuaW5uZXJXaWR0aDsK",
    "ICAgICAgICBjYW52YXNTbm93LmhlaWdodCA9IHdpbmRvdy5pbm5lckhlaWdodDsKICAgIH0KfQoKaW1nLm9ubG9h",
    "ZCA9IGZ1bmN0aW9uKCkgewogICAgc3RhcnRTYWt1cmEoKTsKfQoKZnVuY3Rpb24gc3RvcHAoKSB7CiAgICBpZihz",
    "dGF0aWN4KSB7CiAgICAgICAgdmFyIGNoaWxkID0gZG9jdW1lbnQuZ2V0RWxlbWVudEJ5SWQoImNhbnZhc19zYWt1",
    "cmEiKTsKICAgICAgICBjaGlsZC5wYXJlbnROb2RlLnJlbW92ZUNoaWxkKGNoaWxkKTsKICAgICAgICB3aW5kb3cu",
    "Y2FuY2VsQW5pbWF0aW9uRnJhbWUoc3RvcCk7CiAgICAgICAgc3RhdGljeCA9IGZhbHNlOwogICAgfSBlbHNlIHsK",
    "ICAgICAgICBzdGFydFNha3VyYSgpOwogICAgfQp9Ci8qIC0tLS0tLS0tLS0gU2FrdXJhIGVuZCAtLS0tLS0tLS0t",
    "ICovCgovKiAtLS0tLS0tLS0tIFR5cGV3cml0ZXIgLS0tLS0tLS0tLSAqLwooZnVuY3Rpb24oKXsKICB2YXIgdGV4",
    "dCA9ICJIZWxsbyBteSBmcmllbmQhIjsKICB2YXIgZWwgPSBkb2N1bWVudC5nZXRFbGVtZW50QnlJZCgndHlwZWQn",
    "KTsKICB2YXIgaSA9IDA7CiAgZnVuY3Rpb24gdHlwZSgpewogICAgaWYgKGkgPD0gdGV4dC5sZW5ndGgpIHsKICAg",
    "ICAgZWwudGV4dENvbnRlbnQgPSB0ZXh0LnNsaWNlKDAsIGkpOwogICAgICBpKys7CiAgICAgIHNldFRpbWVvdXQo",
    "dHlwZSwgMTMwICsgTWF0aC5yYW5kb20oKSo5MCk7CiAgICB9IGVsc2UgewogICAgICBzZXRUaW1lb3V0KGVyYXNl",
    "LCAyNDAwKTsKICAgIH0KICB9CiAgZnVuY3Rpb24gZXJhc2UoKXsKICAgIGlmIChpID49IDApIHsKICAgICAgZWwu",
    "dGV4dENvbnRlbnQgPSB0ZXh0LnNsaWNlKDAsIGkpOwogICAgICBpLS07CiAgICAgIHNldFRpbWVvdXQoZXJhc2Us",
    "IDU1KTsKICAgIH0gZWxzZSB7CiAgICAgIGkgPSAwOwogICAgICBzZXRUaW1lb3V0KHR5cGUsIDcwMCk7CiAgICB9",
    "CiAgfQogIHR5cGUoKTsKfSkoKTsKPC9zY3JpcHQ+Cgo8L2JvZHk+CjwvaHRtbD4="
];

/// 面板页面的 base64。
const PANEL_B64: &[&str] = &[
    "PCFET0NUWVBFIGh0bWw+CjxodG1sIGxhbmc9InpoLUNOIj4KPGhlYWQ+CjxtZXRhIGNoYXJzZXQ9IlVURi04Ij4K",
    "PG1ldGEgbmFtZT0idmlld3BvcnQiIGNvbnRlbnQ9IndpZHRoPWRldmljZS13aWR0aCwgaW5pdGlhbC1zY2FsZT0x",
    "LjAiPgo8dGl0bGU+U2h1YW5nIEFQSSAtIGFkbWluPC90aXRsZT4KPHN0eWxlPgoqe21hcmdpbjowO3BhZGRpbmc6",
    "MDtib3gtc2l6aW5nOmJvcmRlci1ib3h9CmJvZHl7Zm9udC1mYW1pbHk6LWFwcGxlLXN5c3RlbSxCbGlua01hY1N5",
    "c3RlbUZvbnQsIlNlZ29lIFVJIixSb2JvdG8sIlBpbmdGYW5nIFNDIiwiTWljcm9zb2Z0IFlhSGVpIixzYW5zLXNl",
    "cmlmO2JhY2tncm91bmQ6I2Y1ZjZmODtjb2xvcjojMmMzMDM4O2xpbmUtaGVpZ2h0OjEuNTstd2Via2l0LWZvbnQt",
    "c21vb3RoaW5nOmFudGlhbGlhc2VkfQoudG9we2JhY2tncm91bmQ6I2ZmZjtib3JkZXItYm90dG9tOjFweCBzb2xp",
    "ZCAjZTRlN2VjO3BhZGRpbmc6MTRweCAyMnB4O2Rpc3BsYXk6ZmxleDthbGlnbi1pdGVtczpjZW50ZXI7Z2FwOjEy",
    "cHg7cG9zaXRpb246c3RpY2t5O3RvcDowO3otaW5kZXg6MTB9Ci50b3AgaDF7Zm9udC1zaXplOjE1cHg7Zm9udC13",
    "ZWlnaHQ6NjAwfQoudG9wIC50YWd7Zm9udC1zaXplOjExcHg7Y29sb3I6IzhhOTA5OTtiYWNrZ3JvdW5kOiNmMGYy",
    "ZjU7cGFkZGluZzoycHggOHB4O2JvcmRlci1yYWRpdXM6MTBweH0KLndyYXB7bWF4LXdpZHRoOjEwODBweDttYXJn",
    "aW46MCBhdXRvO3BhZGRpbmc6MjJweH0KLmdyaWR7ZGlzcGxheTpncmlkO2dyaWQtdGVtcGxhdGUtY29sdW1uczpy",
    "ZXBlYXQoYXV0by1maXQsbWlubWF4KDE4MHB4LDFmcikpO2dhcDoxMnB4O21hcmdpbi1ib3R0b206MjBweH0KLmNh",
    "cmR7YmFja2dyb3VuZDojZmZmO2JvcmRlcjoxcHggc29saWQgI2U0ZTdlYztib3JkZXItcmFkaXVzOjEwcHg7cGFk",
    "ZGluZzoxNnB4fQouY2FyZCAua3tmb250LXNpemU6MTJweDtjb2xvcjojOGE5MDk5O21hcmdpbi1ib3R0b206NnB4",
    "fQouY2FyZCAudntmb250LXNpemU6MjRweDtmb250LXdlaWdodDo2MDA7Zm9udC12YXJpYW50LW51bWVyaWM6dGFi",
    "dWxhci1udW1zfQouY2FyZCAuc3tmb250LXNpemU6MTFweDtjb2xvcjojYTZhZGI2O21hcmdpbi10b3A6NHB4fQpo",
    "Mntmb250LXNpemU6MTNweDtmb250LXdlaWdodDo2MDA7Y29sb3I6IzRhNTE2MDttYXJnaW46MjJweCAwIDEwcHg7",
    "ZGlzcGxheTpmbGV4O2FsaWduLWl0ZW1zOmNlbnRlcjtnYXA6OHB4fQpoMjo6YWZ0ZXJ7Y29udGVudDoiIjtmbGV4",
    "OjE7aGVpZ2h0OjFweDtiYWNrZ3JvdW5kOiNlNGU3ZWN9CnRhYmxle3dpZHRoOjEwMCU7Ym9yZGVyLWNvbGxhcHNl",
    "OmNvbGxhcHNlO2JhY2tncm91bmQ6I2ZmZjtib3JkZXI6MXB4IHNvbGlkICNlNGU3ZWM7Ym9yZGVyLXJhZGl1czox",
    "MHB4O292ZXJmbG93OmhpZGRlbjtmb250LXNpemU6MTNweH0KdGh7dGV4dC1hbGlnbjpsZWZ0O3BhZGRpbmc6MTBw",
    "eCAxNHB4O2JhY2tncm91bmQ6I2ZhZmJmYztib3JkZXItYm90dG9tOjFweCBzb2xpZCAjZTRlN2VjO2ZvbnQtd2Vp",
    "Z2h0OjYwMDtmb250LXNpemU6MTJweDtjb2xvcjojNWE2MTcyO3doaXRlLXNwYWNlOm5vd3JhcH0KdGR7cGFkZGlu",
    "ZzoxMHB4IDE0cHg7Ym9yZGVyLWJvdHRvbToxcHggc29saWQgI2YwZjJmNTt2ZXJ0aWNhbC1hbGlnbjptaWRkbGV9",
    "CnRyOmxhc3QtY2hpbGQgdGR7Ym9yZGVyLWJvdHRvbTpub25lfQp0cjpob3ZlciB0ZHtiYWNrZ3JvdW5kOiNmYWZi",
    "ZmN9Ci5tb25ve2ZvbnQtZmFtaWx5OnVpLW1vbm9zcGFjZSxTRk1vbm8tUmVndWxhcixNZW5sbyxDb25zb2xhcyxt",
    "b25vc3BhY2U7Zm9udC1zaXplOjEycHh9Ci5rZXktY2VsbHttYXgtd2lkdGg6MzAwcHg7b3ZlcmZsb3c6aGlkZGVu",
    "O3RleHQtb3ZlcmZsb3c6ZWxsaXBzaXM7d2hpdGUtc3BhY2U6bm93cmFwfQoucGlsbHtkaXNwbGF5OmlubGluZS1i",
    "bG9jaztwYWRkaW5nOjFweCA4cHg7Ym9yZGVyLXJhZGl1czoxMHB4O2ZvbnQtc2l6ZToxMXB4O2ZvbnQtd2VpZ2h0",
    "OjUwMH0KLnBpbGwub257YmFja2dyb3VuZDojZThmNWVjO2NvbG9yOiMxZjdhM2R9Ci5waWxsLm9mZntiYWNrZ3Jv",
    "dW5kOiNmZGVjZWM7Y29sb3I6I2IzMjYxZX0KLnBpbGwuemVyb3tiYWNrZ3JvdW5kOiNmZmY0ZTA7Y29sb3I6Izlh",
    "NjIwMH0KYnV0dG9ue2ZvbnQ6aW5oZXJpdDtmb250LXNpemU6MTJweDtwYWRkaW5nOjVweCAxMnB4O2JvcmRlcjox",
    "cHggc29saWQgI2Q1ZGFlMTtiYWNrZ3JvdW5kOiNmZmY7Ym9yZGVyLXJhZGl1czo2cHg7Y3Vyc29yOnBvaW50ZXI7",
    "Y29sb3I6IzNhNDE1MH0KYnV0dG9uOmhvdmVye2JhY2tncm91bmQ6I2Y1ZjZmODtib3JkZXItY29sb3I6I2JjYzNj",
    "Y30KYnV0dG9uLnByaW1hcnl7YmFja2dyb3VuZDojMmMzMDM4O2NvbG9yOiNmZmY7Ym9yZGVyLWNvbG9yOiMyYzMw",
    "Mzh9CmJ1dHRvbi5wcmltYXJ5OmhvdmVye2JhY2tncm91bmQ6IzNkNDM0Zn0KYnV0dG9uLmRhbmdlcntjb2xvcjoj",
    "YjMyNjFlO2JvcmRlci1jb2xvcjojZjBjOGM4fQpidXR0b24uZGFuZ2VyOmhvdmVye2JhY2tncm91bmQ6I2ZkZWNl",
    "Y30KaW5wdXR7Zm9udDppbmhlcml0O2ZvbnQtc2l6ZToxM3B4O3BhZGRpbmc6NnB4IDEwcHg7Ym9yZGVyOjFweCBz",
    "b2xpZCAjZDVkYWUxO2JvcmRlci1yYWRpdXM6NnB4O2JhY2tncm91bmQ6I2ZmZjtjb2xvcjojMmMzMDM4fQppbnB1",
    "dDpmb2N1c3tvdXRsaW5lOm5vbmU7Ym9yZGVyLWNvbG9yOiM4YTkwOTl9Ci5yb3d7ZGlzcGxheTpmbGV4O2dhcDo4",
    "cHg7YWxpZ24taXRlbXM6Y2VudGVyO2ZsZXgtd3JhcDp3cmFwfQouYmFye2hlaWdodDo1cHg7YmFja2dyb3VuZDoj",
    "ZWVmMGYzO2JvcmRlci1yYWRpdXM6M3B4O292ZXJmbG93OmhpZGRlbjttYXJnaW4tdG9wOjZweH0KLmJhciBpe2Rp",
    "c3BsYXk6YmxvY2s7aGVpZ2h0OjEwMCU7YmFja2dyb3VuZDojNGE4ZjVmO2JvcmRlci1yYWRpdXM6M3B4O3RyYW5z",
    "aXRpb246d2lkdGggLjNzfQoubm90ZXtmb250LXNpemU6MTJweDtjb2xvcjojOGE5MDk5O21hcmdpbi10b3A6NnB4",
    "fQouZW1wdHl7cGFkZGluZzoyOHB4O3RleHQtYWxpZ246Y2VudGVyO2NvbG9yOiNhNmFkYjY7Zm9udC1zaXplOjEz",
    "cHh9Ci50b2FzdHtwb3NpdGlvbjpmaXhlZDtsZWZ0OjUwJTtib3R0b206MjhweDt0cmFuc2Zvcm06dHJhbnNsYXRl",
    "WCgtNTAlKTtiYWNrZ3JvdW5kOiMyYzMwMzg7Y29sb3I6I2ZmZjtwYWRkaW5nOjlweCAxOHB4O2JvcmRlci1yYWRp",
    "dXM6OHB4O2ZvbnQtc2l6ZToxM3B4O29wYWNpdHk6MDt0cmFuc2l0aW9uOm9wYWNpdHkgLjI1cztwb2ludGVyLWV2",
    "ZW50czpub25lO3otaW5kZXg6MTAwfQoudG9hc3Quc2hvd3tvcGFjaXR5OjF9CkBtZWRpYShtYXgtd2lkdGg6NjQw",
    "cHgpey5rZXktY2VsbHttYXgtd2lkdGg6MTQwcHh9dGg6bnRoLWNoaWxkKDUpLHRkOm50aC1jaGlsZCg1KXtkaXNw",
    "bGF5Om5vbmV9fQo8L3N0eWxlPgo8L2hlYWQ+Cjxib2R5Pgo8ZGl2IGNsYXNzPSJ0b3AiPgogIDxoMT5TaHVhbmcg",
    "QVBJPC9oMT4KICA8c3BhbiBjbGFzcz0idGFnIj5hZG1pbjwvc3Bhbj4KICA8c3BhbiBzdHlsZT0iZmxleDoxIj48",
    "L3NwYW4+CiAgPGJ1dHRvbiBvbmNsaWNrPSJsb2dvdXQoKSI+ZXhpdDwvYnV0dG9uPgo8L2Rpdj4KCjxkaXYgY2xh",
    "c3M9IndyYXAiPgogIDxkaXYgY2xhc3M9ImdyaWQiIGlkPSJzdGF0cyI+PC9kaXY+CgogIDxoMj5uZXcga2V5PC9o",
    "Mj4KICA8ZGl2IGNsYXNzPSJjYXJkIj4KICAgIDxkaXYgY2xhc3M9InJvdyI+CiAgICAgIDxpbnB1dCBpZD0ibmV3",
    "TGltaXQiIHR5cGU9Im51bWJlciIgbWluPSIxIiB2YWx1ZT0iMjAiIHN0eWxlPSJ3aWR0aDoxMTBweCI+CiAgICAg",
    "IDxzcGFuIGNsYXNzPSJub3RlIiBzdHlsZT0ibWFyZ2luOjAiPnBlciBkYXk8L3NwYW4+CiAgICAgIDxpbnB1dCBp",
    "ZD0ibmV3Tm90ZSIgdHlwZT0idGV4dCIgcGxhY2Vob2xkZXI9Im5vdGUiIHN0eWxlPSJmbGV4OjE7bWluLXdpZHRo",
    "OjIwMHB4Ij4KICAgICAgPGJ1dHRvbiBjbGFzcz0icHJpbWFyeSIgb25jbGljaz0iY3JlYXRlS2V5KCkiPmNyZWF0",
    "ZTwvYnV0dG9uPgogICAgPC9kaXY+CiAgICA8ZGl2IGNsYXNzPSJub3RlIj5kaXN0aW5jdCBsaW5rcyBvbmx5LiB0",
    "aGUgc2FtZSBsaW5rIGFza2VkIGFueSBudW1iZXIgb2YgdGltZXMgdGFrZXMgbm90aGluZy4gZGF5cyBhcmUgVVRD",
    "LCByZXNldCBhdCBtaWRuaWdodC48L2Rpdj4KICA8L2Rpdj4KCiAgPGgyPmFsbCBrZXlzPC9oMj4KICA8ZGl2IGlk",
    "PSJrZXlzQm94Ij48L2Rpdj4KCiAgPGgyPnF1ZXVlPC9oMj4KICA8ZGl2IGNsYXNzPSJjYXJkIj4KICAgIDxkaXYg",
    "Y2xhc3M9InJvdyI+CiAgICAgIDxzcGFuIGNsYXNzPSJub3RlIiBpZD0icXN0YXQiIHN0eWxlPSJtYXJnaW46MCI+",
    "bG9hZGluZzwvc3Bhbj4KICAgICAgPHNwYW4gc3R5bGU9ImZsZXg6MSI+PC9zcGFuPgogICAgICA8YnV0dG9uIGNs",
    "YXNzPSJkYW5nZXIiIG9uY2xpY2s9ImNsZWFyUXVldWUoKSI+Y2xlYXIgcXVldWU8L2J1dHRvbj4KICAgIDwvZGl2",
    "PgogICAgPGRpdiBjbGFzcz0ibm90ZSI+YnlwYXNzIHJlcXVlc3RzIHJ1biBvbmUgYXQgYSB0aW1lLCBzbyB0aGUg",
    "dXBzdHJlYW0gNXMgZ2FwIGlzIG5vdCBzdGVwcGVkIG9uIGFuZCB0aGlzIDFHIGJveCBpcyBub3QgY3J1c2hlZC48",
    "L2Rpdj4KICA8L2Rpdj4KPC9kaXY+Cgo8ZGl2IGNsYXNzPSJ0b2FzdCIgaWQ9InRvYXN0Ij48L2Rpdj4KCjxzY3Jp",
    "cHQ+CnZhciB0b2FzdFRpbWVyOwpmdW5jdGlvbiB0b2FzdCh0KXt2YXIgZWw9ZG9jdW1lbnQuZ2V0RWxlbWVudEJ5",
    "SWQoJ3RvYXN0Jyk7ZWwudGV4dENvbnRlbnQ9dDtlbC5jbGFzc0xpc3QuYWRkKCdzaG93Jyk7Y2xlYXJUaW1lb3V0",
    "KHRvYXN0VGltZXIpO3RvYXN0VGltZXI9c2V0VGltZW91dChmdW5jdGlvbigpe2VsLmNsYXNzTGlzdC5yZW1vdmUo",
    "J3Nob3cnKX0sMjIwMCl9CnZhciBFTlRJVFk9eycmJzonJicsJzwnOic8JywnPic6Jz4nLCciJzonIicsIiciOicn",
    "J307CmZ1bmN0aW9uIGVzYyhzKXtyZXR1cm4gU3RyaW5nKHM9PW51bGw/Jyc6cykucmVwbGFjZSgvWyY8PiInXS9n",
    "LGZ1bmN0aW9uKGMpe3JldHVybiBFTlRJVFlbY119KX0KZnVuY3Rpb24gY29weSh0KXtpZihuYXZpZ2F0b3IuY2xp",
    "cGJvYXJkJiZuYXZpZ2F0b3IuY2xpcGJvYXJkLndyaXRlVGV4dCl7bmF2aWdhdG9yLmNsaXBib2FyZC53cml0ZVRl",
    "eHQodCkudGhlbihmdW5jdGlvbigpe3RvYXN0KCdjb3BpZWQnKX0pfWVsc2V7dmFyIGk9ZG9jdW1lbnQuY3JlYXRl",
    "RWxlbWVudCgnaW5wdXQnKTtpLnZhbHVlPXQ7ZG9jdW1lbnQuYm9keS5hcHBlbmRDaGlsZChpKTtpLnNlbGVjdCgp",
    "O2RvY3VtZW50LmV4ZWNDb21tYW5kKCdjb3B5Jyk7ZG9jdW1lbnQuYm9keS5yZW1vdmVDaGlsZChpKTt0b2FzdCgn",
    "Y29waWVkJyl9fQoKZnVuY3Rpb24gbG9hZCgpe2ZldGNoKCcvYWRtaW4vYXBpL3N0YXRzJyx7Y3JlZGVudGlhbHM6",
    "J3NhbWUtb3JpZ2luJ30pLnRoZW4oZnVuY3Rpb24ocil7aWYoci5zdGF0dXM9PT00MDEpe2xvY2F0aW9uLmhyZWY9",
    "Jy9hZG1pbi9sb2dpbic7cmV0dXJufXJldHVybiByLmpzb24oKX0pLnRoZW4oZnVuY3Rpb24oZCl7aWYoIWQpcmV0",
    "dXJuO3JlbmRlclN0YXRzKGQpO3JlbmRlcktleXMoZCl9KS5jYXRjaChmdW5jdGlvbigpe3RvYXN0KCdsb2FkIGZh",
    "aWxlZCcpfSl9CgpmdW5jdGlvbiBwY3QoYSxiKXtyZXR1cm4gYj4wP01hdGgubWluKDEwMCxNYXRoLnJvdW5kKGEq",
    "MTAwL2IpKTowfQoKZnVuY3Rpb24gcmVuZGVyU3RhdHMoZCl7CiAgdmFyIHVzZWQ9ZC5xdW90YS50b3RhbF91c2Vk",
    "fHwwLHJlZnVzZWQ9ZC5xdW90YS50b3RhbF9yZWZ1c2VkfHwwLHE9ZC5xdWV1ZXx8e307CiAgZG9jdW1lbnQuZ2V0",
    "RWxlbWVudEJ5SWQoJ3N0YXRzJykuaW5uZXJIVE1MPQogICAgJzxkaXYgY2xhc3M9ImNhcmQiPjxkaXYgY2xhc3M9",
    "ImsiPnVzZWQgdG9kYXk8L2Rpdj48ZGl2IGNsYXNzPSJ2Ij4nK3VzZWQrJzwvZGl2PjxkaXYgY2xhc3M9ImJhciI+",
    "PGkgc3R5bGU9IndpZHRoOicrcGN0KHVzZWQsZC5nbG9iYWxfbGltaXQpKyclIj48L2k+PC9kaXY+PGRpdiBjbGFz",
    "cz0icyI+Y2FwICcrZC5nbG9iYWxfbGltaXQrJyBkaXN0aW5jdCBsaW5rczwvZGl2PjwvZGl2PicrCiAgICAnPGRp",
    "diBjbGFzcz0iY2FyZCI+PGRpdiBjbGFzcz0iayI+dHVybmVkIGF3YXk8L2Rpdj48ZGl2IGNsYXNzPSJ2Ij4nK3Jl",
    "ZnVzZWQrJzwvZGl2PjxkaXYgY2xhc3M9InMiPnBhc3QgdGhlIGNhcDwvZGl2PjwvZGl2PicrCiAgICAnPGRpdiBj",
    "bGFzcz0iY2FyZCI+PGRpdiBjbGFzcz0iayI+a2V5czwvZGl2PjxkaXYgY2xhc3M9InYiPicrZC5rZXlzLmNvdW50",
    "Kyc8L2Rpdj48ZGl2IGNsYXNzPSJzIj5lYWNoIHdpdGggaXRzIG93biBjYXA8L2Rpdj48L2Rpdj4nKwogICAgJzxk",
    "aXYgY2xhc3M9ImNhcmQiPjxkaXYgY2xhc3M9ImsiPnF1ZXVlPC9kaXY+PGRpdiBjbGFzcz0idiI+JysocS53YWl0",
    "aW5nfHwwKSsnPC9kaXY+PGRpdiBjbGFzcz0icyI+JysocS5ydW5uaW5nPydydW5uaW5nIDEnOidpZGxlJykrJzwv",
    "ZGl2PjwvZGl2Pic7CiAgZG9jdW1lbnQuZ2V0RWxlbWVudEJ5SWQoJ3FzdGF0JykuaW5uZXJIVE1MPShxLndhaXRp",
    "bmd8fDApPjA/cS53YWl0aW5nKycgd2FpdGluZyc6J2VtcHR5JzsKfQoKZnVuY3Rpb24gcmVuZGVyS2V5cyhkKXsK",
    "ICB2YXIgYm94PWRvY3VtZW50LmdldEVsZW1lbnRCeUlkKCdrZXlzQm94JyksbGlzdD1kLmtleXMua2V5c3x8W107",
    "CiAgaWYoIWxpc3QubGVuZ3RoKXtib3guaW5uZXJIVE1MPSc8ZGl2IGNsYXNzPSJlbXB0eSI+bm8ga2V5cyB5ZXQ8",
    "L2Rpdj4nO3JldHVybn0KICB2YXIgaD0nPHRhYmxlPjx0aGVhZD48dHI+PHRoPktleTwvdGg+PHRoPmNhcC9kYXk8",
    "L3RoPjx0aD50b2RheTwvdGg+PHRoPnN0YXRlPC90aD48dGg+bm90ZTwvdGg+PHRoPm9wczwvdGg+PC90cj48L3Ro",
    "ZWFkPjx0Ym9keT4nOwogIGxpc3QuZm9yRWFjaChmdW5jdGlvbihrKXsKICAgIHZhciBsZWZ0PWsubGVmdF90b2Rh",
    "eTsKICAgIHZhciBwaWxsPWsuZGlzYWJsZWQ/JzxzcGFuIGNsYXNzPSJwaWxsIG9mZiI+c3RvcHBlZDwvc3Bhbj4n",
    "OihsZWZ0PD0wPyc8c3BhbiBjbGFzcz0icGlsbCB6ZXJvIj5mdWxsPC9zcGFuPic6JzxzcGFuIGNsYXNzPSJwaWxs",
    "IG9uIj5saXZlPC9zcGFuPicpOwogICAgdmFyIHVwPWsuZGFpbHlfbGltaXQ+MD9NYXRoLm1pbigxMDAsTWF0aC5y",
    "b3VuZChrLnVzZWRfdG9kYXkqMTAwL2suZGFpbHlfbGltaXQpKTowOwogICAgaCs9Jzx0cj48dGQgY2xhc3M9Imtl",
    "eS1jZWxsIG1vbm8iIHRpdGxlPSInK2VzYyhrLmtleSkrJyI+Jytlc2Moay5rZXkpKyc8L3RkPicrCiAgICAgICc8",
    "dGQ+PGlucHV0IHR5cGU9Im51bWJlciIgbWluPSIxIiB2YWx1ZT0iJytrLmRhaWx5X2xpbWl0KyciIHN0eWxlPSJ3",
    "aWR0aDo3MHB4IiBvbmNoYW5nZT0ic2V0TGltaXQoXCcnK2VzYyhrLmtleSkrJ1wnLHRoaXMudmFsdWUpIj48L3Rk",
    "PicrCiAgICAgICc8dGQ+PGRpdiBzdHlsZT0iZm9udC12YXJpYW50LW51bWVyaWM6dGFidWxhci1udW1zIj4nK2su",
    "dXNlZF90b2RheSsnIC8gJytrLmRhaWx5X2xpbWl0Kyc8L2Rpdj48ZGl2IGNsYXNzPSJiYXIiPjxpIHN0eWxlPSJ3",
    "aWR0aDonK3VwKyclO2JhY2tncm91bmQ6JysobGVmdDw9MD8nI2M5OGEyZSc6JyM0YThmNWYnKSsnIj48L2k+PC9k",
    "aXY+PC90ZD4nKwogICAgICAnPHRkPicrcGlsbCsnPC90ZD48dGQgY2xhc3M9Im5vdGUiIHN0eWxlPSJtYXJnaW46",
    "MCI+Jytlc2Moay5ub3RlfHwnLScpKyc8L3RkPicrCiAgICAgICc8dGQ+PGRpdiBjbGFzcz0icm93Ij48YnV0dG9u",
    "IG9uY2xpY2s9ImNvcHkoXCcnK2VzYyhrLmtleSkrJ1wnKSI+Y29weTwvYnV0dG9uPicrCiAgICAgICc8YnV0dG9u",
    "IG9uY2xpY2s9InRvZ2dsZShcJycrZXNjKGsua2V5KSsnXCcsJytrLmRpc2FibGVkKycpIj4nKyhrLmRpc2FibGVk",
    "PydlbmFibGUnOidzdG9wJykrJzwvYnV0dG9uPicrCiAgICAgICc8YnV0dG9uIGNsYXNzPSJkYW5nZXIiIG9uY2xp",
    "Y2s9ImRlbChcJycrZXNjKGsua2V5KSsnXCcpIj5kZWw8L2J1dHRvbj48L2Rpdj48L3RkPjwvdHI+JzsKICB9KTsK",
    "ICBoKz0nPC90Ym9keT48L3RhYmxlPic7Ym94LmlubmVySFRNTD1oOwp9CgpmdW5jdGlvbiBib2R5KGYpe3JldHVy",
    "biB7bWV0aG9kOidQT1NUJyxjcmVkZW50aWFsczonc2FtZS1vcmlnaW4nLGhlYWRlcnM6eydDb250ZW50LVR5cGUn",
    "OidhcHBsaWNhdGlvbi9qc29uJ30sYm9keTpKU09OLnN0cmluZ2lmeShmKX19CmZ1bmN0aW9uIGNyZWF0ZUtleSgp",
    "e3ZhciBsaW1pdD1wYXJzZUludChkb2N1bWVudC5nZXRFbGVtZW50QnlJZCgnbmV3TGltaXQnKS52YWx1ZXx8JzIw",
    "JywxMCksbm90ZT1kb2N1bWVudC5nZXRFbGVtZW50QnlJZCgnbmV3Tm90ZScpLnZhbHVlfHwnJztmZXRjaCgnL2Fk",
    "bWluL2FwaS9rZXlzJyxib2R5KHthY3Rpb246J2NyZWF0ZScsZGFpbHlfbGltaXQ6bGltaXQsbm90ZTpub3RlfSkp",
    "LnRoZW4oZnVuY3Rpb24ocil7cmV0dXJuIHIuanNvbigpfSkudGhlbihmdW5jdGlvbihkKXtpZihkLmVycm9yKXt0",
    "b2FzdChkLmVycm9yKTtyZXR1cm59dG9hc3QoJ2NyZWF0ZWQnKTtjb3B5KGQua2V5KTtkb2N1bWVudC5nZXRFbGVt",
    "ZW50QnlJZCgnbmV3Tm90ZScpLnZhbHVlPScnO2xvYWQoKX0pfQpmdW5jdGlvbiBzZXRMaW1pdChrLHYpe2ZldGNo",
    "KCcvYWRtaW4vYXBpL2tleXMnLGJvZHkoe2FjdGlvbjondXBkYXRlJyxrZXk6ayxkYWlseV9saW1pdDpwYXJzZUlu",
    "dCh2fHwnMScsMTApfSkpLnRoZW4oZnVuY3Rpb24ocil7cmV0dXJuIHIuanNvbigpfSkudGhlbihmdW5jdGlvbihk",
    "KXt0b2FzdChkLmVycm9yfHwnc2F2ZWQnKTtsb2FkKCl9KX0KZnVuY3Rpb24gdG9nZ2xlKGssZGlzYWJsZWQpe2Zl",
    "dGNoKCcvYWRtaW4vYXBpL2tleXMnLGJvZHkoe2FjdGlvbjondXBkYXRlJyxrZXk6ayxkaXNhYmxlZDohZGlzYWJs",
    "ZWR9KSkudGhlbihmdW5jdGlvbihyKXtyZXR1cm4gci5qc29uKCl9KS50aGVuKGZ1bmN0aW9uKGQpe3RvYXN0KGQu",
    "ZXJyb3J8fCdkb25lJyk7bG9hZCgpfSl9CmZ1bmN0aW9uIGRlbChrKXtpZighY29uZmlybSgnZGVsZXRlIHRoaXMg",
    "a2V5PycpKXJldHVybjtmZXRjaCgnL2FkbWluL2FwaS9rZXlzJyxib2R5KHthY3Rpb246J2RlbGV0ZScsa2V5Omt9",
    "KSkudGhlbihmdW5jdGlvbihyKXtyZXR1cm4gci5qc29uKCl9KS50aGVuKGZ1bmN0aW9uKGQpe3RvYXN0KGQuZXJy",
    "b3J8fCdkZWxldGVkJyk7bG9hZCgpfSl9CmZ1bmN0aW9uIGNsZWFyUXVldWUoKXtpZighY29uZmlybSgnY2xlYXIg",
    "dGhlIHF1ZXVlPyBldmVyeW9uZSB3YWl0aW5nIGdldHMgYW4gZW1wdHkgcmVzdWx0LicpKXJldHVybjtmZXRjaCgn",
    "L2FkbWluL2FwaS9xdWV1ZScsYm9keSh7YWN0aW9uOidjbGVhcid9KSkudGhlbihmdW5jdGlvbihyKXtyZXR1cm4g",
    "ci5qc29uKCl9KS50aGVuKGZ1bmN0aW9uKGQpe3RvYXN0KGQuZXJyb3J8fCdjbGVhcmVkJyk7bG9hZCgpfSl9CmZ1",
    "bmN0aW9uIGxvZ291dCgpe2RvY3VtZW50LmNvb2tpZT1DT09LSUUrJz07IHBhdGg9LzsgZXhwaXJlcz1UaHUsIDAx",
    "IEphbiAxOTcwIDAwOjAwOjAwIEdNVCc7bG9jYXRpb24uaHJlZj0nL2FkbWluL2xvZ2luJ30KbG9hZCgpO3NldElu",
    "dGVydmFsKGxvYWQsNTAwMCk7Cjwvc2NyaXB0Pgo8L2JvZHk+CjwvaHRtbD4="
];

/// 登录页的 base64。
const LOGIN_B64: &[&str] = &[
    "PCFET0NUWVBFIGh0bWw+CjxodG1sIGxhbmc9InpoLUNOIj48aGVhZD48bWV0YSBjaGFyc2V0PSJVVEYtOCI+Cjxt",
    "ZXRhIG5hbWU9InZpZXdwb3J0IiBjb250ZW50PSJ3aWR0aD1kZXZpY2Utd2lkdGgsIGluaXRpYWwtc2NhbGU9MS4w",
    "Ij4KPHRpdGxlPlNodWFuZyBBUEkgLSBzaWduIGluPC90aXRsZT4KPHN0eWxlPgoqe21hcmdpbjowO3BhZGRpbmc6",
    "MDtib3gtc2l6aW5nOmJvcmRlci1ib3h9CmJvZHl7Zm9udC1mYW1pbHk6LWFwcGxlLXN5c3RlbSxCbGlua01hY1N5",
    "c3RlbUZvbnQsIlNlZ29lIFVJIixSb2JvdG8sIlBpbmdGYW5nIFNDIiwiTWljcm9zb2Z0IFlhSGVpIixzYW5zLXNl",
    "cmlmO2JhY2tncm91bmQ6I2Y1ZjZmODtkaXNwbGF5OmZsZXg7YWxpZ24taXRlbXM6Y2VudGVyO2p1c3RpZnktY29u",
    "dGVudDpjZW50ZXI7bWluLWhlaWdodDoxMDB2aDtwYWRkaW5nOjIwcHh9CmZvcm17YmFja2dyb3VuZDojZmZmO2Jv",
    "cmRlcjoxcHggc29saWQgI2U0ZTdlYztib3JkZXItcmFkaXVzOjEycHg7cGFkZGluZzoyOHB4O3dpZHRoOjEwMCU7",
    "bWF4LXdpZHRoOjMyMHB4fQpoMXtmb250LXNpemU6MTZweDtmb250LXdlaWdodDo2MDA7bWFyZ2luLWJvdHRvbTo0",
    "cHh9CnB7Zm9udC1zaXplOjEycHg7Y29sb3I6IzhhOTA5OTttYXJnaW4tYm90dG9tOjE4cHh9CmlucHV0e3dpZHRo",
    "OjEwMCU7Zm9udDppbmhlcml0O2ZvbnQtc2l6ZToxNHB4O3BhZGRpbmc6OXB4IDEycHg7Ym9yZGVyOjFweCBzb2xp",
    "ZCAjZDVkYWUxO2JvcmRlci1yYWRpdXM6OHB4O21hcmdpbi1ib3R0b206MTJweH0KaW5wdXQ6Zm9jdXN7b3V0bGlu",
    "ZTpub25lO2JvcmRlci1jb2xvcjojOGE5MDk5fQpidXR0b257d2lkdGg6MTAwJTtmb250OmluaGVyaXQ7Zm9udC1z",
    "aXplOjE0cHg7cGFkZGluZzo5cHg7Ym9yZGVyOm5vbmU7Ym9yZGVyLXJhZGl1czo4cHg7YmFja2dyb3VuZDojMmMz",
    "MDM4O2NvbG9yOiNmZmY7Y3Vyc29yOnBvaW50ZXJ9CmJ1dHRvbjpob3ZlcntiYWNrZ3JvdW5kOiMzZDQzNGZ9Cjwv",
    "c3R5bGU+PC9oZWFkPjxib2R5Pgo8Zm9ybSBtZXRob2Q9InBvc3QiIGFjdGlvbj0iL2FkbWluL2xvZ2luIj4KICA8",
    "aDE+U2h1YW5nIEFQSTwvaDE+CiAgPHA+YWRtaW4gcGFuZWw8L3A+CiAgPGlucHV0IHR5cGU9InBhc3N3b3JkIiBu",
    "YW1lPSJwYXNzd29yZCIgcGxhY2Vob2xkZXI9InBhc3N3b3JkIiBhdXRvZm9jdXM+CiAgPGJ1dHRvbiB0eXBlPSJz",
    "dWJtaXQiPnNpZ24gaW48L2J1dHRvbj4KPC9mb3JtPgo8L2JvZHk+PC9odG1sPg=="
];

/// 面板要用的全部家当。
/// Everything the panel needs.
pub struct PanelShared {
    pub keys: Arc<Keys>,
    pub quota: Arc<Quota>,
    /// 用来清队伍的把手。清掉之后等着的人会拿到空结果。
    /// The handle for emptying the queue. Those waiting then see an empty result.
    pub clear_queue: Arc<dyn Fn() + Send + Sync>,
}

/// 盖个邮戳：口令加过期时间的 SHA-256。
///
/// Stamp an envelope: the SHA-256 of the password plus the expiry.
fn stamp(expiry: u64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(config::PANEL_PASSWORD.as_bytes());
    hasher.update(b"|");
    hasher.update(expiry.to_string().as_bytes());
    hex::encode(hasher.finalize())
}

/// 检一个 Cookie 值还算不算数。
///
/// Check whether a cookie value still counts.
fn cookie_ok(value: &str) -> bool {
    // 形状是 `过期时间.邮戳`。
    // The shape is `expiry.stamp`.
    let Some((expiry_text, given_stamp)) = value.split_once('.') else {
        return false;
    };
    let Ok(expiry) = expiry_text.parse::<u64>() else {
        return false;
    };
    // 过期了就不算。
    // Expired means it does not count.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if expiry < now {
        return false;
    }
    // 邮戳对不上就不算。
    // A mismatched stamp does not count.
    given_stamp == stamp(expiry)
}

/// 从请求头里把 Cookie 抠出来。
///
/// Pull the cookie out of the request headers.
fn cookie_from(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix(&format!("{}=", name)) {
            return Some(v.to_string());
        }
    }
    None
}

/// 看看这个请求登过没。
///
/// See whether this request is signed in.
fn signed_in(headers: &HeaderMap) -> bool {
    // 空口令等于没安防，那索性当所有人都登过了 —— 但也别开面板。
    //
    // An empty password means no security, so treat everyone as signed in — but
    // do not enable the panel either.
    if config::PANEL_PASSWORD.is_empty() {
        return true;
    }
    cookie_from(headers, config::PANEL_COOKIE)
        .map(|v| cookie_ok(&v))
        .unwrap_or(false)
}

/// 面板页面本体。
///
/// The panel page itself.
fn page() -> Html<String> {
    Html(unbase64(&PANEL_B64))
}

/// 登录页。
///
/// The login page.
fn login_page() -> Html<String> {
    Html(unbase64(&LOGIN_B64))
}

// ---------------------------------------------------------------------------
// 处理器 / Handlers
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct LoginForm {
    password: Option<String>,
}

/// 登录提交。
///
/// The login submission.
pub async fn login_submit(
    axum::extract::State(_shared): axum::extract::State<Arc<PanelShared>>,
    axum::extract::Form(form): axum::extract::Form<LoginForm>,
) -> Response {
    let given = form.password.unwrap_or_default();

    // 口令对不上就当没登，打回去重来。
    //
    // A password that does not match means not signed in; back you go.
    if given != config::PANEL_PASSWORD {
        return (StatusCode::SEE_OTHER, [(header::LOCATION, "/admin/login")]).into_response();
    }

    let expiry = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        + config::PANEL_COOKIE_TTL;

    let cookie = format!(
        "{}={}.{}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}",
        config::PANEL_COOKIE,
        expiry,
        stamp(expiry),
        config::PANEL_COOKIE_TTL,
    );

    let mut out = (StatusCode::SEE_OTHER, [(header::LOCATION, "/admin")]).into_response();
    out.headers_mut().insert(
        header::SET_COOKIE,
        cookie.parse().expect("cookie value built by hand"),
    );
    out
}

#[derive(Deserialize)]
pub struct KeyForm {
    action: String,
    key: Option<String>,
    daily_limit: Option<u64>,
    note: Option<String>,
    disabled: Option<bool>,
}

/// 面板的 JSON 接口。所有写操作都要先过登录。
///
/// The panel's JSON endpoint. Every write goes through the login check first.
pub async fn api(
    axum::extract::State(shared): axum::extract::State<Arc<PanelShared>>,
    headers: HeaderMap,
    axum::extract::Form(form): axum::extract::Form<KeyForm>,
) -> Response {
    if !signed_in(&headers) {
        return as_json(StatusCode::UNAUTHORIZED, json!({ "error": "未登录 / not signed in" }));
    }

    match form.action.as_str() {
        "create" => {
            let limit = form.daily_limit.unwrap_or(config::DEFAULT_DAILY_QUOTA).max(1);
            let note = form.note.unwrap_or_default();
            let name = shared.keys.create(limit, &note);
            as_json(StatusCode::OK, json!({ "key": name }))
        }
        "update" => {
            let Some(name) = form.key else {
                return as_json(StatusCode::BAD_REQUEST, json!({ "error": "缺 key / missing key" }));
            };
            let done = shared
                .keys
                .update(&name, form.daily_limit, form.note, form.disabled);
            if done {
                as_json(StatusCode::OK, json!({ "ok": true }))
            } else {
                as_json(StatusCode::NOT_FOUND, json!({ "error": "没这把 key / no such key" }))
            }
        }
        "delete" => {
            let Some(name) = form.key else {
                return as_json(StatusCode::BAD_REQUEST, json!({ "error": "缺 key / missing key" }));
            };
            if shared.keys.delete(&name) {
                as_json(StatusCode::OK, json!({ "ok": true }))
            } else {
                as_json(StatusCode::NOT_FOUND, json!({ "error": "没这把 key / no such key" }))
            }
        }
        _ => as_json(StatusCode::BAD_REQUEST, json!({ "error": "不认识的action / unknown action" })),
    }
}

/// 队伍的接口。
///
/// The queue's endpoint.
pub async fn queue_api(
    axum::extract::State(shared): axum::extract::State<Arc<PanelShared>>,
    headers: HeaderMap,
    axum::extract::Form(form): axum::extract::Form<KeyForm>,
) -> Response {
    if !signed_in(&headers) {
        return as_json(StatusCode::UNAUTHORIZED, json!({ "error": "未登录 / not signed in" }));
    }
    if form.action == "clear" {
        (shared.clear_queue)();
        return as_json(StatusCode::OK, json!({ "ok": true }));
    }
    as_json(StatusCode::BAD_REQUEST, json!({ "error": "不认识的action / unknown action" }))
}

/// 面板首页。没登过就送去登录页。
///
/// The panel's front page. Not signed in means off to the login page.
pub async fn index(headers: HeaderMap) -> Response {
    if !signed_in(&headers) {
        return (StatusCode::SEE_OTHER, [(header::LOCATION, "/admin/login")]).into_response();
    }
    page().into_response()
}

/// 登录页。已经登过就直接送面板。
///
/// The login page. Already signed in means straight to the panel.
pub async fn login_screen(headers: HeaderMap) -> Response {
    if signed_in(&headers) {
        return (StatusCode::SEE_OTHER, [(header::LOCATION, "/admin")]).into_response();
    }
    login_page().into_response()
}

/// 面板要显示的数字。
///
/// The numbers the panel shows.
pub async fn stats(
    axum::extract::State(shared): axum::extract::State<Arc<PanelShared>>,
    headers: HeaderMap,
) -> Response {
    if !signed_in(&headers) {
        return as_json(StatusCode::UNAUTHORIZED, json!({ "error": "未登录 / not signed in" }));
    }
    let (waiting, running) = shared.quota.line_stats();
    as_json(
        StatusCode::OK,
        json!({
            "global_limit": config::DEFAULT_DAILY_QUOTA,
            "quota": shared.quota.snapshot(),
            "keys": shared.keys.snapshot(),
            "queue": { "waiting": waiting, "running": running > 0 },
        }),
    )
}

/// 拼一个带 utf-8 声明的 JSON 回话。
///
/// Build a JSON reply stating utf-8.
fn as_json(code: StatusCode, body: Value) -> Response {
    let mut out = (code, axum::Json(body)).into_response();
    out.headers_mut().insert(
        "content-type",
        "application/json; charset=utf-8".parse().unwrap(),
    );
    out
}

// ---------------------------------------------------------------------------
// 挂路由 / Wiring the routes
// ---------------------------------------------------------------------------


