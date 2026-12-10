//! 测试用的 WebSocket 服务端（只在测试里用，不是产品代码）。
//!
//! - HTTP 升级手写：认 `/api/acp/ws` 和 `/acp`，别的路径回 404 `{"code":"NOT_FOUND"}`；要了凭证就查 `Authorization: Bearer`，
//!   不对回 401 `{"code":"PAIRING_REQUIRED"}`；101 应答带 `Acp-Connection-Id: conn-<第几条>`，可选 `Set-Cookie`。
//!   每次升级请求的路径和头都记下来，测试据此检查客户端发了什么（凭证、cookie、没带 Origin……）。
//! - 升级后用 tokio-websockets 的 server 分帧，把这条连接接到一个 [`AcpLink`] 的 agent 那一头（回放夹具、脚本 agent）。
//!   agent 那头结束时：正常结束回关闭帧 1000；带了错误（比如回放对不上）回 1011 + 原因，客户端能看到。
//! - [`WsServer::kill_connections`]：把当前所有连接直接断掉（不发关闭帧），模拟断网。

#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use soul_llm::acp::AcpLink;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tokio_websockets::{CloseCode, Message, ServerBuilder};

/// 测试凭证（带 test / EXAMPLE 字样，不是真凭证）。
pub const TOKEN: &str = "test-token-EXAMPLE";
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

#[derive(Clone, Default)]
pub struct ServerOpts {
    /// 要求 `Authorization: Bearer <token>`。
    pub token: Option<String>,
    /// 101 应答里带的 `Set-Cookie`。
    pub set_cookie: Option<String>,
    /// 升级后不读不写（测心跳：客户端的 Ping 没人回）。
    pub mute: bool,
    /// 从第 n 条连接（从 1 数）起回 401。
    pub reject_from: Option<usize>,
    /// 从第 n 条连接起，TCP 一连上就关。
    pub refuse_from: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct SeenUpgrade {
    pub index: usize,
    pub path: String,
    pub headers: Vec<(String, String)>,
}

impl SeenUpgrade {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

pub struct WsServer {
    pub addr: SocketAddr,
    upgrades: Arc<Mutex<Vec<SeenUpgrade>>>,
    kill: Arc<Notify>,
    stop: CancellationToken,
    secure: bool,
}

impl WsServer {
    pub fn url(&self) -> String {
        format!("{}://{}/api/acp/ws", if self.secure { "wss" } else { "ws" }, self.addr)
    }

    /// 收到过的升级请求。
    pub fn upgrades(&self) -> Vec<SeenUpgrade> {
        self.upgrades.lock().unwrap().clone()
    }

    /// 把当前所有连接直接断掉（不发关闭帧）。之后的新连接不受影响。
    pub fn kill_connections(&self) {
        self.kill.notify_waiters();
    }
}

impl Drop for WsServer {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

pub async fn start(link: Arc<dyn AcpLink>, opts: ServerOpts) -> WsServer {
    start_with(link, opts, None).await
}

pub async fn start_tls(link: Arc<dyn AcpLink>, opts: ServerOpts, acceptor: tokio_rustls::TlsAcceptor) -> WsServer {
    start_with(link, opts, Some(acceptor)).await
}

async fn start_with(link: Arc<dyn AcpLink>, opts: ServerOpts, tls: Option<tokio_rustls::TlsAcceptor>) -> WsServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let upgrades = Arc::new(Mutex::new(Vec::new()));
    let kill = Arc::new(Notify::new());
    let stop = CancellationToken::new();
    let secure = tls.is_some();
    let (u, k, s) = (upgrades.clone(), kill.clone(), stop.clone());
    tokio::spawn(async move {
        let mut n = 0usize;
        loop {
            let tcp = tokio::select! {
                _ = s.cancelled() => return,
                r = listener.accept() => match r { Ok((tcp, _)) => tcp, Err(_) => return },
            };
            n += 1;
            if opts.refuse_from.is_some_and(|from| n >= from) {
                drop(tcp);
                continue;
            }
            let (link, opts, u, k, tls) = (link.clone(), opts.clone(), u.clone(), k.clone(), tls.clone());
            tokio::spawn(async move {
                match tls {
                    None => serve(tcp, n, link, opts, u, k).await,
                    Some(acc) => {
                        if let Ok(s) = acc.accept(tcp).await {
                            serve(s, n, link, opts, u, k).await
                        }
                    }
                }
            });
        }
    });
    WsServer { addr, upgrades, kill, stop, secure }
}

fn http_reply(status: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

async fn serve<S>(mut io: S, n: usize, link: Arc<dyn AcpLink>, opts: ServerOpts, upgrades: Arc<Mutex<Vec<SeenUpgrade>>>, kill: Arc<Notify>)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    // 读请求头（客户端在 101 之前不会发帧，所以头后面不会有多余的字节）
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match io.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(k) => buf.extend_from_slice(&chunk[..k]),
        }
        if buf.len() > 64 * 1024 {
            return;
        }
    }
    let head = String::from_utf8_lossy(&buf).to_string();
    let mut lines = head.split("\r\n");
    let path = lines.next().and_then(|l| l.split(' ').nth(1)).unwrap_or("").to_string();
    let headers: Vec<(String, String)> =
        lines.take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let seen = SeenUpgrade { index: n, path: path.clone(), headers };
    upgrades.lock().unwrap().push(seen.clone());

    if path != "/api/acp/ws" && path != "/acp" {
        let _ = io.write_all(http_reply("404 Not Found", r#"{"code":"NOT_FOUND"}"#).as_bytes()).await;
        return;
    }
    let authed = match &opts.token {
        None => true,
        Some(t) => seen.header("authorization") == Some(format!("Bearer {t}").as_str()),
    };
    if !authed || opts.reject_from.is_some_and(|from| n >= from) {
        let _ = io.write_all(http_reply("401 Unauthorized", r#"{"code":"PAIRING_REQUIRED"}"#).as_bytes()).await;
        return;
    }
    let key = seen.header("sec-websocket-key").unwrap_or("");
    let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}{WS_GUID}").as_bytes());
    let accept = base64::engine::general_purpose::STANDARD.encode(digest.as_ref());
    let mut resp = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\nAcp-Connection-Id: conn-{n}\r\n");
    if let Some(c) = &opts.set_cookie {
        resp.push_str(&format!("Set-Cookie: {c}\r\n"));
    }
    resp.push_str("\r\n");
    if io.write_all(resp.as_bytes()).await.is_err() || io.flush().await.is_err() {
        return;
    }
    let mut ws = ServerBuilder::new().serve(io);
    let killed = kill.notified();
    tokio::pin!(killed);

    if opts.mute {
        tokio::select! {
            _ = &mut killed => {}
            _ = tokio::time::sleep(Duration::from_secs(30)) => {}
        }
        return;
    }

    let cancel = CancellationToken::new();
    let Ok(mut agent) = link.connect(&cancel).await else { return };
    loop {
        tokio::select! {
            _ = &mut killed => return, // 不发关闭帧，直接断
            m = ws.next() => match m {
                Some(Ok(msg)) => {
                    if let Some(t) = msg.as_text()
                        && agent.tx.send(t.to_string()).await.is_err()
                    {
                        break;
                    }
                }
                _ => return, // 客户端关了（或出错）
            },
            f = agent.rx.recv() => match f {
                Some(t) => {
                    if ws.send(Message::text(t)).await.is_err() {
                        return;
                    }
                }
                None => break,
            },
        }
    }
    // agent 那头结束了：带错误就回 1011 + 原因，否则 1000
    let msg = match agent.status.get() {
        Some(e) => {
            // 关闭原因最多 123 字节
            let mut reason = String::new();
            for c in e.to_string().chars() {
                if reason.len() + c.len_utf8() > 120 {
                    break;
                }
                reason.push(c);
            }
            Message::close(Some(CloseCode::INTERNAL_SERVER_ERROR), &reason)
        }
        None => Message::close(Some(CloseCode::NORMAL_CLOSURE), ""),
    };
    let _ = ws.send(msg).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), async { while ws.next().await.is_some() {} }).await;
}
