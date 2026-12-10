//! 连接电脑（FFI 13）：电脑端「手机通道」的客户端传输层。
//!
//! 协议照电脑端 2.5.0 `src/chat/mobile.mjs`、`pairing.mjs`、`README.md`（dev 上同名文件逐字节相同）：
//! - `POST /api/pair` body `{code, label}` → 200 `{ok, device}`，**凭证只在 `Set-Cookie: as_chat=…` 里**，body 不带；
//!   失败一律 403 `PAIRING_FAILED`（不透露是码错、过期还是试太多）；
//! - `GET /api/recent?limit=&after=&before=` → `{ok, session, items, hasMore, tail:{truncatedHead}}`，未配对 401 `PAIRING_REQUIRED`；
//! - `POST /api/send` body `{text}` → `{ok, stored, turned, turn, seq, session, pending}`；409 `NO_SESSION`、429 `QUEUE_FULL`、413；
//! - `GET /api/status` → 未配对 `{service, auth:{paired:false}}`，已配对多带统计；
//! - Host 不在白名单（防 DNS 重绑定）→ 421。
//!
//! 记忆同步（FFI 15，`MEMSYNC-PROTOCOL.md` 第 5 节）挂在同一条通道上，同样要配对凭证：
//! - `GET /api/memory/status?instance=<手机实例 ID>` → `{ok, format, instanceId, label, accept, firstRowHash, received}`；
//! - `GET /api/memory/export?after=&limit=` → 一页（原始字节原样交给调用方：接收方按它算整页幂等的 sha256）；
//! - `POST /api/memory/import` body 一页 → `{ok, imported, skipped, lastRow, replayed}`；
//! - 403 `MEMSYNC_DISABLED`（电脑端 `memorySync.accept` 不含这个方向）、403 `MEMSYNC_INSTANCE_MISMATCH`、
//!   409 `MEMSYNC_SELF_LOOP` / `MEMSYNC_ORIGIN_CHANGED`、400 `MEMSYNC_BAD_PAGE`、413 超过 64 KB。
//!
//! 客户端照 README 的「脚本调用」：凭证放 `X-Chat-Token` 头、不带 `Origin`（CSRF 检查只拦带 Origin 的跨站请求）。
//! 地址只收 IP 字面量（不做 DNS，没有重绑定可言），Host 头就是这个 `IP:端口`。
//!
//! 传输抽象成 [`DesktopLink`]：这一期只有 [`LanLink`]；远程（中继 / 隧道）以后再实现同一个 trait。

use std::net::{IpAddr, SocketAddr};

use bytes::Bytes;
use std::future::Future;
use std::pin::Pin;
use http::header::{CONTENT_TYPE, HeaderName, HeaderValue, SET_COOKIE};
use http::Method;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::error::{LlmError, safe_error_text};
use crate::http::{Http, Resolver, Timeouts};

/// 不另引 futures-util：手写同样的装箱 future。
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// 电脑端下发凭证的 Cookie 名（`pairing.mjs` 的 `CHAT_COOKIE`）。
pub const CHAT_COOKIE: &str = "as_chat";
/// 脚本调用时放凭证的请求头。
pub const TOKEN_HEADER: &str = "x-chat-token";
/// 单条消息的上限（字符）。电脑端按请求体 64KB 限，这里先在手机上挡住明显过长的。
pub const MAX_SEND_CHARS: usize = 8000;
/// 响应体上限。
const MAX_BODY: usize = 4 * 1024 * 1024;

/// 连接这一层的错误：调用方（soul-ffi）按 `code` 映射成界面看到的异常。
#[derive(Debug)]
pub enum LinkError {
    /// 参数不对（地址、配对码、消息）。
    Invalid { code: &'static str, field: &'static str, detail: String },
    /// 电脑端明确拒绝（配对失败、被撤销、Host 不认、没有会话、排队满……）。
    Gate { code: &'static str, detail: String },
    /// 其他非 2xx。
    Http { status: u16, detail: String },
    /// 网络 / TLS / 解析（沿用 LLM 客户端的分类：发出前 / 发出后）。
    Transport(LlmError),
}

impl From<LlmError> for LinkError {
    fn from(e: LlmError) -> Self {
        LinkError::Transport(e)
    }
}

fn invalid(code: &'static str, field: &'static str, detail: impl Into<String>) -> LinkError {
    LinkError::Invalid { code, field, detail: detail.into() }
}

/// 局域网私有地址：10/8、172.16/12、192.168/16、IPv6 ULA fc00::/7；`allow_loopback`（只在 debug 构建打开）再加回环。
pub fn is_lan_ip(ip: &IpAddr, allow_loopback: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168) || (allow_loopback && v4.is_loopback())
        }
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00 || (allow_loopback && v6.is_loopback()),
    }
}

/// 解析 `IP:端口`（IPv6 写成 `[地址]:端口`）。只收 IP 字面量、端口非 0、局域网私有地址。
pub fn parse_lan_address(raw: &str, allow_loopback: bool) -> Result<SocketAddr, LinkError> {
    let s = raw.trim();
    let addr: SocketAddr = s
        .parse()
        .map_err(|_| invalid("LINK_ADDRESS_INVALID", "address", "地址要写成「IP:端口」，例如 192.168.1.20:8898；IPv6 写成 [地址]:端口。不收主机名"))?;
    if addr.port() == 0 {
        return Err(invalid("LINK_ADDRESS_INVALID", "address", "端口不能是 0"));
    }
    if !is_lan_ip(&addr.ip(), allow_loopback) {
        return Err(invalid(
            "LINK_ADDRESS_NOT_LAN",
            "address",
            "只收局域网私有地址（10.x、172.16–31.x、192.168.x、IPv6 fc00::/7）。外网连接要等以后的远程通道",
        ));
    }
    Ok(addr)
}

/// 配对码：6 位数字。
pub fn check_pair_code(code: &str) -> Result<String, LinkError> {
    let c = code.trim();
    if c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit()) {
        Ok(c.to_string())
    } else {
        Err(invalid("INVALID_INPUT", "code", "配对码是电脑上显示的 6 位数字"))
    }
}

/// 配对成功：凭证（只在内存里、用完清零）和电脑端给这台设备记的信息。
pub struct Paired {
    pub token: Zeroizing<String>,
    pub device_id: Option<String>,
    pub device_label: Option<String>,
}

/// 电脑端 `/api/status` 的要点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkHealth {
    pub service: Option<String>,
    pub paired: bool,
}

/// 传输层接口：界面和 FFI 只认它，以后加远程通道不用改上层。
pub trait DesktopLink: Send + Sync {
    fn pair<'a>(&'a self, code: &'a str, label: &'a str, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Paired, LinkError>>;
    fn health<'a>(&'a self, token: Option<&'a str>, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<LinkHealth, LinkError>>;
    fn recent<'a>(
        &'a self,
        token: &'a str,
        after: Option<u64>,
        before: Option<u64>,
        limit: u32,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<Value, LinkError>>;
    fn send<'a>(&'a self, token: &'a str, text: &'a str, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Value, LinkError>>;
    /// 记忆同步：电脑端的实例 ID、允许的方向、首行指纹，以及它从这台手机（`self_instance`）收到的进度。
    fn memory_status<'a>(&'a self, token: &'a str, self_instance: &'a str, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Value, LinkError>>;
    /// 记忆同步：拉电脑端的一页。返回响应体的原始字节。
    fn memory_export<'a>(&'a self, token: &'a str, after: u64, limit: u32, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Vec<u8>, LinkError>>;
    /// 记忆同步：把本机的一页（序列化好的字节）推给电脑端。
    fn memory_import<'a>(&'a self, token: &'a str, body: Vec<u8>, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Value, LinkError>>;
}

/// 局域网明文 http 通道。
pub struct LanLink {
    http: Http,
    base: String,
}

impl LanLink {
    pub fn new(addr: SocketAddr) -> Result<Self, LlmError> {
        Ok(Self::with_http(addr, Http::new(crate::tls_client_config()?, Resolver::system(), Timeouts::default())))
    }

    /// 测试用：换超时等。
    pub fn with_http(addr: SocketAddr, http: Http) -> Self {
        let base = match addr.ip() {
            IpAddr::V4(v4) => format!("http://{v4}:{}", addr.port()),
            IpAddr::V6(v6) => format!("http://[{v6}]:{}", addr.port()),
        };
        Self { http, base }
    }

    fn headers(token: Option<&str>, json_body: bool) -> Result<Vec<(HeaderName, HeaderValue)>, LinkError> {
        let mut h = Vec::new();
        if json_body {
            h.push((CONTENT_TYPE, HeaderValue::from_static("application/json")));
        }
        if let Some(t) = token {
            let mut v = HeaderValue::from_str(t).map_err(|_| LinkError::Gate { code: "LINK_UNPAIRED", detail: "本地保存的凭证格式不对，请重新配对".into() })?;
            v.set_sensitive(true);
            h.push((HeaderName::from_static(TOKEN_HEADER), v));
        }
        Ok(h)
    }

    /// 发一次请求，读回 JSON。非 2xx 按电脑端的错误码映射；错误文本脱敏，并抹掉凭证原文。
    async fn call(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>, cancel: &CancellationToken) -> Result<(Value, http::HeaderMap), LinkError> {
        let bytes = body.as_ref().map(serde_json::to_vec).transpose().map_err(|e| LlmError::Decode(e.to_string()))?.map(Bytes::from);
        let (raw, headers) = self.call_raw(method, path, token, bytes, cancel).await?;
        Ok((serde_json::from_slice(&raw).unwrap_or(Value::Null), headers))
    }

    /// 同 [`Self::call`]，但请求体和 2xx 的响应体都是原始字节。
    async fn call_raw(&self, method: Method, path: &str, token: Option<&str>, body: Option<Bytes>, cancel: &CancellationToken) -> Result<(Vec<u8>, http::HeaderMap), LinkError> {
        let url = format!("{}{path}", self.base);
        let json_body = body.is_some();
        let sent = self.http.send(method, &url, Self::headers(token, json_body)?, body.unwrap_or_default(), cancel).await.map_err(|e| redact(e.into(), token))?;
        let status = sent.status;
        let headers = sent.headers.clone();
        let raw = match sent.read_limited(MAX_BODY, cancel).await.map_err(|e| redact(e.into(), token))? {
            Ok(b) => b,
            Err(_) => return Err(LinkError::Transport(LlmError::Decode("电脑端的响应超过 4MB".into()))),
        };
        if (200..300).contains(&status) {
            return Ok((raw, headers));
        }
        let v: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
        Err(redact(map_status(status, &v), token))
    }
}

/// 非 2xx → 错误（电脑端 `mobile.mjs` 的错误码）。
fn map_status(status: u16, v: &Value) -> LinkError {
    let code = v.get("error").and_then(Value::as_str).unwrap_or("");
    let hint = v.get("hint").and_then(Value::as_str).unwrap_or("");
    let detail = |fallback: &str| safe_error_text(if hint.is_empty() { fallback } else { hint });
    match (status, code) {
        // 记忆同步（MEMSYNC-PROTOCOL.md 第 5 节）
        (403, "MEMSYNC_DISABLED") => LinkError::Gate {
            code: "MEMSYNC_DESKTOP_DISABLED",
            detail: detail("电脑端没有打开记忆同步，或不允许这个方向：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开（桌面版的设置里没有这个开关）"),
        },
        (403, "MEMSYNC_INSTANCE_MISMATCH") => LinkError::Gate { code: "MEMSYNC_INSTANCE_MISMATCH", detail: detail("电脑端发现这台手机换了实例 ID，拒绝同步") },
        (409, "MEMSYNC_SELF_LOOP") => LinkError::Gate { code: "MEMSYNC_SELF_LOOP", detail: detail("电脑端收到的是它自己发出的页") },
        (409, "MEMSYNC_ORIGIN_CHANGED") => LinkError::Gate {
            code: "MEMSYNC_ORIGIN_CHANGED",
            detail: detail("电脑端认为这台手机的账本换了：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里点「重置这台手机的同步纪元」"),
        },
        (400, "MEMSYNC_BAD_PAGE") => LinkError::Gate { code: "MEMSYNC_BAD_PAGE", detail: detail("电脑端说这一页的格式不对") },
        (403, "MEMSYNC_READONLY") => LinkError::Gate { code: "MEMSYNC_READONLY", detail: detail("电脑端是只读部署，不收推送") },
        (503, "MEMSYNC_NO_INSTANCE") => LinkError::Gate { code: "MEMSYNC_NO_INSTANCE", detail: detail("电脑端还没有实例 ID（数据目录写不进去？）") },
        (503, "MEMSYNC_BUSY") => LinkError::Gate { code: "MEMSYNC_BUSY", detail: detail("电脑端正忙，稍后再试") },
        (403, "PAIRING_FAILED") => LinkError::Gate { code: "PAIRING_FAILED", detail: detail("配对失败：配对码不对、已过期或已用过。请在电脑上重新生成后再试") },
        (401, _) => LinkError::Gate { code: "LINK_UNPAIRED", detail: detail("电脑端不认这台设备了（可能被撤销），请重新配对") },
        (421, _) => LinkError::Gate { code: "LINK_HOST_REJECTED", detail: "电脑端拒绝了这个地址：要用电脑本机网卡上的局域网 IP".into() },
        (409, "NO_SESSION") => LinkError::Gate { code: "LINK_NO_SESSION", detail: detail("电脑上还没有会话") },
        (429, _) => LinkError::Gate { code: "LINK_QUEUE_FULL", detail: detail("电脑上这个会话排队满了，这条没有存，等一会儿再发") },
        (500, "PERSIST_FAILED") => LinkError::Gate { code: "LINK_PERSIST_FAILED", detail: detail("电脑端设备文件写不进去，稍后再试") },
        (413, _) => invalid("BODY_TOO_LARGE", "text", detail("消息太长")),
        _ => LinkError::Http { status, detail: safe_error_text(format!("{code} {hint}").trim()) },
    }
}

/// 错误文本里如果出现凭证原文，换成 `***`。
fn redact(e: LinkError, token: Option<&str>) -> LinkError {
    let Some(t) = token.filter(|t| t.len() >= 8) else { return e };
    let r = |s: String| s.replace(t, "***");
    match e {
        LinkError::Invalid { code, field, detail } => LinkError::Invalid { code, field, detail: r(detail) },
        LinkError::Gate { code, detail } => LinkError::Gate { code, detail: r(detail) },
        LinkError::Http { status, detail } => LinkError::Http { status, detail: r(detail) },
        LinkError::Transport(LlmError::Network { phase, detail }) => LinkError::Transport(LlmError::Network { phase, detail: r(detail) }),
        LinkError::Transport(LlmError::Decode(d)) => LinkError::Transport(LlmError::Decode(r(d))),
        other => other,
    }
}

/// 从 `Set-Cookie` 里取 `as_chat=` 的值（电脑端写的是 encodeURIComponent 过的 base64url）。
fn token_from_set_cookie(headers: &http::HeaderMap) -> Option<Zeroizing<String>> {
    for v in headers.get_all(SET_COOKIE) {
        let Ok(s) = v.to_str() else { continue };
        let first = s.split(';').next().unwrap_or("");
        if let Some((k, val)) = first.split_once('=')
            && k.trim() == CHAT_COOKIE
        {
            let decoded = percent_decode(val.trim());
            if !decoded.is_empty() {
                return Some(Zeroizing::new(decoded));
            }
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        // 按字节判断十六进制，不按字符切片（% 后面跟着多字节字符时切片会越过字符边界）
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl DesktopLink for LanLink {
    fn pair<'a>(&'a self, code: &'a str, label: &'a str, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Paired, LinkError>> {
        Box::pin(async move {
            let code = check_pair_code(code)?;
            let (v, headers) = self.call(Method::POST, "/api/pair", None, Some(json!({"code": code, "label": label})), cancel).await?;
            let Some(token) = token_from_set_cookie(&headers) else {
                return Err(LinkError::Gate { code: "PAIRING_FAILED", detail: "电脑端说配对成功，但没有下发设备凭证（版本不对？）".into() });
            };
            let dev = v.get("device");
            Ok(Paired {
                token,
                device_id: dev.and_then(|d| d.get("id")).and_then(Value::as_str).map(str::to_string),
                device_label: dev.and_then(|d| d.get("label")).and_then(Value::as_str).map(str::to_string),
            })
        })
    }

    fn health<'a>(&'a self, token: Option<&'a str>, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<LinkHealth, LinkError>> {
        Box::pin(async move {
            let (v, _) = self.call(Method::GET, "/api/status", token, None, cancel).await?;
            Ok(LinkHealth {
                service: v.get("service").and_then(Value::as_str).map(str::to_string),
                paired: v.pointer("/auth/paired").and_then(Value::as_bool).unwrap_or(false),
            })
        })
    }

    fn recent<'a>(
        &'a self,
        token: &'a str,
        after: Option<u64>,
        before: Option<u64>,
        limit: u32,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<Value, LinkError>> {
        Box::pin(async move {
            let mut q = format!("/api/recent?limit={}", limit.clamp(1, 200));
            if let Some(a) = after {
                q.push_str(&format!("&after={a}"));
            }
            if let Some(b) = before {
                q.push_str(&format!("&before={b}"));
            }
            Ok(self.call(Method::GET, &q, Some(token), None, cancel).await?.0)
        })
    }

    fn send<'a>(&'a self, token: &'a str, text: &'a str, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Value, LinkError>> {
        Box::pin(async move {
            let t = text.trim();
            if t.is_empty() {
                return Err(invalid("EMPTY_TEXT", "text", "消息不能为空"));
            }
            if t.chars().count() > MAX_SEND_CHARS {
                return Err(invalid("BODY_TOO_LARGE", "text", format!("一条最多 {MAX_SEND_CHARS} 字")));
            }
            Ok(self.call(Method::POST, "/api/send", Some(token), Some(json!({"text": t})), cancel).await?.0)
        })
    }

    fn memory_status<'a>(&'a self, token: &'a str, self_instance: &'a str, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Value, LinkError>> {
        Box::pin(async move {
            // 实例 ID 只有十六进制字符，拼进查询串不用转义；不合法的在发出前就挡住
            if self_instance.is_empty() || !self_instance.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("INVALID_INPUT", "instance", "本机实例 ID 不合法"));
            }
            Ok(self.call(Method::GET, &format!("/api/memory/status?instance={self_instance}"), Some(token), None, cancel).await?.0)
        })
    }

    fn memory_export<'a>(&'a self, token: &'a str, after: u64, limit: u32, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Vec<u8>, LinkError>> {
        Box::pin(async move {
            let q = format!("/api/memory/export?after={after}&limit={}", limit.clamp(1, 500));
            Ok(self.call_raw(Method::GET, &q, Some(token), None, cancel).await?.0)
        })
    }

    fn memory_import<'a>(&'a self, token: &'a str, body: Vec<u8>, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<Value, LinkError>> {
        Box::pin(async move {
            let (raw, _) = self.call_raw(Method::POST, "/api/memory/import", Some(token), Some(Bytes::from(body)), cancel).await?;
            Ok(serde_json::from_slice(&raw).unwrap_or(Value::Null))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_address_rules() {
        for ok in ["10.0.0.5:8898", "172.16.1.1:1", "172.31.255.255:65535", "192.168.1.20:8898", "[fd12:3456::1]:8898", " 192.168.0.2:80 "] {
            assert!(parse_lan_address(ok, false).is_ok(), "{ok}");
        }
        let code = |s: &str, lb: bool| match parse_lan_address(s, lb) {
            Err(LinkError::Invalid { code, .. }) => code,
            other => panic!("{s}: {:?}", other.map(|a| a.to_string())),
        };
        for not_lan in ["8.8.8.8:80", "172.32.0.1:80", "169.254.1.1:80", "[2001:db8::1]:80", "127.0.0.1:8898", "[::1]:80", "0.0.0.0:80"] {
            assert_eq!(code(not_lan, false), "LINK_ADDRESS_NOT_LAN", "{not_lan}");
        }
        for bad in ["", "192.168.1.20", "pc.local:8898", "http://192.168.1.20:8898", "192.168.1.20:0", "192.168.1.20:99999"] {
            assert_eq!(code(bad, false), "LINK_ADDRESS_INVALID", "{bad}");
        }
        assert!(parse_lan_address("127.0.0.1:8898", true).is_ok() && parse_lan_address("[::1]:1", true).is_ok(), "debug 构建允许回环");
    }

    #[test]
    fn pair_code_and_cookie() {
        assert_eq!(check_pair_code(" 012345 ").unwrap(), "012345");
        for bad in ["12345", "1234567", "12a456", "", "１２３４５６"] {
            assert!(check_pair_code(bad).is_err(), "{bad}");
        }
        let mut h = http::HeaderMap::new();
        h.append(SET_COOKIE, HeaderValue::from_static("other=1; Path=/"));
        h.append(SET_COOKIE, HeaderValue::from_static("as_chat=abc%2Ddef_FAKE-test-token; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000"));
        assert_eq!(token_from_set_cookie(&h).unwrap().as_str(), "abc-def_FAKE-test-token");
        assert!(token_from_set_cookie(&http::HeaderMap::new()).is_none());
        assert_eq!(percent_decode("a%2"), "a%2", "残缺的转义原样保留");
        assert_eq!(percent_decode("%语言"), "%语言", "% 后面是多字节字符也不切坏");
    }

    #[test]
    fn errors_map_and_never_carry_token() {
        let g = |s, v: Value| match map_status(s, &v) {
            LinkError::Gate { code, .. } => code,
            other => panic!("{other:?}"),
        };
        assert_eq!(g(403, json!({"error": "PAIRING_FAILED"})), "PAIRING_FAILED");
        assert_eq!(g(401, json!({"error": "PAIRING_REQUIRED"})), "LINK_UNPAIRED");
        assert_eq!(g(421, Value::Null), "LINK_HOST_REJECTED");
        assert_eq!(g(409, json!({"error": "NO_SESSION"})), "LINK_NO_SESSION");
        assert_eq!(g(429, json!({"error": "QUEUE_FULL"})), "LINK_QUEUE_FULL");
        assert_eq!(g(500, json!({"error": "PERSIST_FAILED"})), "LINK_PERSIST_FAILED");
        assert!(matches!(map_status(418, &json!({"error": "TEAPOT"})), LinkError::Http { status: 418, .. }));
        // 记忆同步的错误码（MEMSYNC-PROTOCOL.md 第 5 节）
        assert_eq!(g(403, json!({"error": "MEMSYNC_DISABLED"})), "MEMSYNC_DESKTOP_DISABLED");
        assert_eq!(g(403, json!({"error": "MEMSYNC_INSTANCE_MISMATCH"})), "MEMSYNC_INSTANCE_MISMATCH");
        assert_eq!(g(409, json!({"error": "MEMSYNC_SELF_LOOP"})), "MEMSYNC_SELF_LOOP");
        assert_eq!(g(409, json!({"error": "MEMSYNC_ORIGIN_CHANGED"})), "MEMSYNC_ORIGIN_CHANGED");
        assert_eq!(g(400, json!({"error": "MEMSYNC_BAD_PAGE"})), "MEMSYNC_BAD_PAGE");
        assert_eq!(g(403, json!({"error": "MEMSYNC_READONLY"})), "MEMSYNC_READONLY");
        assert_eq!(g(503, json!({"error": "MEMSYNC_NO_INSTANCE"})), "MEMSYNC_NO_INSTANCE");
        assert_eq!(g(503, json!({"error": "MEMSYNC_BUSY"})), "MEMSYNC_BUSY");
        assert!(matches!(map_status(413, &json!({"error": "BODY_TOO_LARGE"})), LinkError::Invalid { code: "BODY_TOO_LARGE", .. }));
        assert!(matches!(map_status(403, &json!({"error": "FORBIDDEN"})), LinkError::Http { status: 403, .. }), "别的 403 不冒充同步错误");
        let tok = "FAKE-test-token-123456";
        let e = redact(LinkError::Http { status: 500, detail: format!("echo {tok}") }, Some(tok));
        assert!(matches!(e, LinkError::Http { status: 500, ref detail } if detail == "echo ***"), "{e:?}");
    }
}
