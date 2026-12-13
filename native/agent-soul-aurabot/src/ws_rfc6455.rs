//! 零外部 WebSocket crate 依赖的 RFC 6455 客户端。
//!
//! 特性：
//! - 支持 `ws://`（`tokio::net::TcpStream`）与 `wss://`（`tokio-rustls` + `webpki-roots`）；
//! - 完整 HTTP/1.1 Upgrade 握手（支持 `Authorization: Bearer <token>` 与 `?access_token=`）；
//! - 内联 RFC 3174 SHA-1 校验 `Sec-WebSocket-Accept`；
//! - 客户端 4 字节随机 Masking、126/127 扩展长度、分片重组（Continuation）、控制帧穿插；
//! - 收到 Ping 自动回 Pong、优雅 Close 握手；
//! - 指数退避重连循环框架（`ReconnectPolicy` + `run_reconnect_loop`）。

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsConnector;
use url::Url;

/// RFC 6455 规定的握手 GUID。
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// 默认单消息最大 16 MiB。
pub const DEFAULT_MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum WsError {
    #[error("无效的 WebSocket URL: {0}")]
    InvalidUrl(String),
    #[error("不支持的协议 scheme: {0}")]
    UnsupportedScheme(String),
    #[error("TLS 初始化或握手失败: {0}")]
    Tls(String),
    #[error("握手超时")]
    HandshakeTimeout,
    #[error("HTTP Upgrade 握手失败: {0}")]
    HandshakeFailed(String),
    #[error("协议违规: {0}")]
    Protocol(String),
    #[error("消息超出大小上限 ({size} > {limit})")]
    MessageTooLarge { size: usize, limit: usize },
    #[error("UTF-8 解码失败: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error("连接已关闭")]
    Closed,
    #[error("I/O 错误: {0}")]
    Io(#[from] std::io::Error),
}

/// 鉴权传递模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsAuthMode {
    /// 通过 `Authorization: Bearer <token>` 请求头携带。
    BearerHeader,
    /// 通过 `?access_token=<token>` 查询参数携带。
    QueryParam,
    /// 同时通过 Header 与 Query 携带（兼容老旧 OneBot 实现）。
    Both,
}

/// 客户端连接选项。
#[derive(Debug, Clone)]
pub struct WsClientOptions {
    pub access_token: Option<String>,
    pub auth_mode: WsAuthMode,
    pub extra_headers: HashMap<String, String>,
    pub connect_timeout: Duration,
    pub handshake_timeout: Duration,
    pub max_message_bytes: usize,
    pub auto_pong: bool,
}

impl Default for WsClientOptions {
    fn default() -> Self {
        Self {
            access_token: None,
            auth_mode: WsAuthMode::BearerHeader,
            extra_headers: HashMap::new(),
            connect_timeout: Duration::from_secs(10),
            handshake_timeout: Duration::from_secs(10),
            max_message_bytes: DEFAULT_MAX_MESSAGE_BYTES,
            auto_pong: true,
        }
    }
}

/// Close 帧携带的状态码与原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseFrame {
    pub code: u16,
    pub reason: String,
}

/// 高层 WebSocket 消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close(Option<CloseFrame>),
}

/// 底层可切换明文/TLS 流。
enum WsTransport {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<TcpStream>>),
}

impl AsyncRead for WsTransport {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            WsTransport::Plain(s) => Pin::new(s).poll_read(cx, buf),
            WsTransport::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for WsTransport {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            WsTransport::Plain(s) => Pin::new(s).poll_write(cx, buf),
            WsTransport::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            WsTransport::Plain(s) => Pin::new(s).poll_flush(cx),
            WsTransport::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            WsTransport::Plain(s) => Pin::new(s).poll_shutdown(cx),
            WsTransport::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

/// 原始单帧。
#[derive(Debug, Clone)]
struct RawFrame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

/// RFC 6455 WebSocket 客户端连接。
pub struct WsClient {
    stream: WsTransport,
    /// 握手响应之后残留的未消费字节缓冲区。
    read_buf: Vec<u8>,
    max_message_bytes: usize,
    auto_pong: bool,
    closed: bool,
    rng: SystemRandom,
    /// 握手响应头（小写 key）。
    pub response_headers: HashMap<String, String>,
}

impl WsClient {
    /// 连接到 `ws://` 或 `wss://` 服务器并完成 RFC 6455 Upgrade 握手。
    pub async fn connect(raw_url: &str, opts: WsClientOptions) -> Result<Self, WsError> {
        let mut parsed = Url::parse(raw_url).map_err(|e| WsError::InvalidUrl(e.to_string()))?;
        let use_tls = match parsed.scheme() {
            "ws" => false,
            "wss" => true,
            other => return Err(WsError::UnsupportedScheme(other.to_string())),
        };

        let host = parsed
            .host_str()
            .ok_or_else(|| WsError::InvalidUrl("缺少 host".into()))?
            .to_string();
        let port = parsed
            .port_or_known_default()
            .ok_or_else(|| WsError::InvalidUrl("无法确定端口".into()))?;

        // 若采用 QueryParam / Both，且 URL 未含 access_token，则追加查询参数。
        let token = opts
            .access_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(tok) = token {
            if matches!(opts.auth_mode, WsAuthMode::QueryParam | WsAuthMode::Both) {
                let already_has = parsed.query_pairs().any(|(k, _)| k == "access_token");
                if !already_has {
                    parsed.query_pairs_mut().append_pair("access_token", tok);
                }
            }
        }

        let addr = format!("{host}:{port}");
        let tcp = timeout(opts.connect_timeout, TcpStream::connect(&addr))
            .await
            .map_err(|_| WsError::HandshakeTimeout)?
            .map_err(WsError::Io)?;
        let _ = tcp.set_nodelay(true);

        let mut stream = if use_tls {
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| WsError::Tls(e.to_string()))?
                .with_root_certificates(roots)
                .with_no_client_auth();
            let connector = TlsConnector::from(Arc::new(config));
            let server_name = ServerName::try_from(host.clone())
                .map_err(|e| WsError::Tls(format!("非法 TLS 主机名 {host}: {e}")))?;
            let tls = timeout(opts.handshake_timeout, connector.connect(server_name, tcp))
                .await
                .map_err(|_| WsError::HandshakeTimeout)?
                .map_err(|e| WsError::Tls(e.to_string()))?;
            WsTransport::Tls(Box::new(tls))
        } else {
            WsTransport::Plain(tcp)
        };

        let rng = SystemRandom::new();
        let mut key_bytes = [0u8; 16];
        rng.fill(&mut key_bytes)
            .map_err(|_| WsError::HandshakeFailed("随机数生成失败".into()))?;
        let sec_key = B64.encode(key_bytes);
        let expected_accept = compute_accept_key(&sec_key);

        let mut path_and_query = parsed.path().to_string();
        if path_and_query.is_empty() {
            path_and_query.push('/');
        }
        if let Some(q) = parsed.query() {
            path_and_query.push('?');
            path_and_query.push_str(q);
        }

        let host_header = if parsed.port().is_some() {
            format!("{host}:{port}")
        } else {
            host.clone()
        };

        let mut req = format!(
            "GET {path_and_query} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {sec_key}\r\n\
             Sec-WebSocket-Version: 13\r\n"
        );
        if let Some(tok) = token {
            if matches!(opts.auth_mode, WsAuthMode::BearerHeader | WsAuthMode::Both) {
                req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
            }
        }
        for (k, v) in &opts.extra_headers {
            if !k.contains('\r') && !k.contains('\n') && !v.contains('\r') && !v.contains('\n') {
                req.push_str(&format!("{k}: {v}\r\n"));
            }
        }
        req.push_str("\r\n");

        timeout(opts.handshake_timeout, async {
            stream.write_all(req.as_bytes()).await?;
            stream.flush().await?;
            Ok::<_, std::io::Error>(())
        })
        .await
        .map_err(|_| WsError::HandshakeTimeout)??;

        let (response_headers, leftover) =
            timeout(opts.handshake_timeout, read_handshake_response(&mut stream))
                .await
                .map_err(|_| WsError::HandshakeTimeout)??;

        let accept = response_headers
            .get("sec-websocket-accept")
            .map(String::as_str)
            .unwrap_or("");
        if accept != expected_accept {
            return Err(WsError::HandshakeFailed(format!(
                "Sec-WebSocket-Accept 校验失败: got={accept}, expected={expected_accept}"
            )));
        }

        Ok(Self {
            stream,
            read_buf: leftover,
            max_message_bytes: opts.max_message_bytes.max(1024),
            auto_pong: opts.auto_pong,
            closed: false,
            rng,
            response_headers,
        })
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub async fn send_text(&mut self, text: impl AsRef<str>) -> Result<(), WsError> {
        self.write_frame(true, 0x1, text.as_ref().as_bytes()).await
    }

    pub async fn send_binary(&mut self, data: &[u8]) -> Result<(), WsError> {
        self.write_frame(true, 0x2, data).await
    }

    pub async fn send_ping(&mut self, payload: &[u8]) -> Result<(), WsError> {
        if payload.len() > 125 {
            return Err(WsError::Protocol("Ping 载荷不能超过 125 字节".into()));
        }
        self.write_frame(true, 0x9, payload).await
    }

    pub async fn send_pong(&mut self, payload: &[u8]) -> Result<(), WsError> {
        if payload.len() > 125 {
            return Err(WsError::Protocol("Pong 载荷不能超过 125 字节".into()));
        }
        self.write_frame(true, 0xA, payload).await
    }

    /// 发送优雅关闭帧并刷新连接。
    pub async fn close(&mut self, code: u16, reason: &str) -> Result<(), WsError> {
        if self.closed {
            return Ok(());
        }
        let mut payload = Vec::with_capacity(2 + reason.len().min(123));
        payload.extend_from_slice(&code.to_be_bytes());
        let reason_bytes = reason.as_bytes();
        let cap = reason_bytes.len().min(123);
        payload.extend_from_slice(&reason_bytes[..cap]);
        let res = self.write_frame(true, 0x8, &payload).await;
        self.closed = true;
        let _ = self.stream.shutdown().await;
        res
    }

    /// 读取下一条完整 WebSocket 消息（自动处理分片重组与 Ping 自动回 Pong）。
    ///
    /// 返回 `Ok(None)` 表示对端已正常关闭连接或流结束。
    pub async fn recv_message(&mut self) -> Result<Option<WsMessage>, WsError> {
        let mut frag_opcode: Option<u8> = None;
        let mut frag_buf: Vec<u8> = Vec::new();

        loop {
            let frame = match self.read_frame().await {
                Ok(f) => f,
                Err(WsError::Closed) => {
                    self.closed = true;
                    return Ok(None);
                }
                Err(e) => return Err(e),
            };

            match frame.opcode {
                // Control frames (0x8..=0xF) may be interleaved between fragmented data frames.
                0x8 => {
                    let close_info = parse_close_payload(&frame.payload);
                    if !self.closed {
                        // 回显 Close 帧完成优雅关闭。
                        let reply = if frame.payload.len() >= 2 {
                            frame.payload[..2].to_vec()
                        } else {
                            1000u16.to_be_bytes().to_vec()
                        };
                        let _ = self.write_frame(true, 0x8, &reply).await;
                        self.closed = true;
                    }
                    return Ok(Some(WsMessage::Close(close_info)));
                }
                0x9 => {
                    if self.auto_pong && !self.closed {
                        let _ = self.send_pong(&frame.payload).await;
                    }
                    // 若不在分片中，把 Ping 也向上暴露，方便监控或测试断言；在分片中继续等待后续分片。
                    if frag_opcode.is_none() {
                        return Ok(Some(WsMessage::Ping(frame.payload)));
                    }
                }
                0xA => {
                    if frag_opcode.is_none() {
                        return Ok(Some(WsMessage::Pong(frame.payload)));
                    }
                }
                // Data frames: Text (0x1) or Binary (0x2)
                0x1 | 0x2 => {
                    if frag_opcode.is_some() {
                        return Err(WsError::Protocol("未完成上一分片即收到新的数据帧".into()));
                    }
                    if frame.fin {
                        return if frame.opcode == 0x1 {
                            Ok(Some(WsMessage::Text(String::from_utf8(frame.payload)?)))
                        } else {
                            Ok(Some(WsMessage::Binary(frame.payload)))
                        };
                    }
                    frag_opcode = Some(frame.opcode);
                    frag_buf = frame.payload;
                }
                // Continuation frame (0x0)
                0x0 => {
                    let Some(op) = frag_opcode else {
                        return Err(WsError::Protocol("收到孤立的 Continuation 帧".into()));
                    };
                    if frag_buf.len() + frame.payload.len() > self.max_message_bytes {
                        return Err(WsError::MessageTooLarge {
                            size: frag_buf.len() + frame.payload.len(),
                            limit: self.max_message_bytes,
                        });
                    }
                    frag_buf.extend_from_slice(&frame.payload);
                    if frame.fin {
                        let data = std::mem::take(&mut frag_buf);
                        return if op == 0x1 {
                            Ok(Some(WsMessage::Text(String::from_utf8(data)?)))
                        } else {
                            Ok(Some(WsMessage::Binary(data)))
                        };
                    }
                }
                other => {
                    return Err(WsError::Protocol(format!("不支持的 opcode: 0x{other:X}")));
                }
            }
        }
    }

    async fn read_exact_buffered(&mut self, dst: &mut [u8]) -> Result<(), WsError> {
        let mut filled = 0;
        if !self.read_buf.is_empty() {
            let take = dst.len().min(self.read_buf.len());
            dst[..take].copy_from_slice(&self.read_buf[..take]);
            self.read_buf.drain(..take);
            filled += take;
        }
        while filled < dst.len() {
            let n = self.stream.read(&mut dst[filled..]).await?;
            if n == 0 {
                return Err(WsError::Closed);
            }
            filled += n;
        }
        Ok(())
    }

    async fn read_frame(&mut self) -> Result<RawFrame, WsError> {
        let mut head = [0u8; 2];
        self.read_exact_buffered(&mut head).await?;
        let fin = (head[0] & 0x80) != 0;
        let rsv = head[0] & 0x70;
        if rsv != 0 {
            return Err(WsError::Protocol(format!("非零 RSV 位: 0x{rsv:X}")));
        }
        let opcode = head[0] & 0x0F;
        let masked = (head[1] & 0x80) != 0;
        let len7 = head[1] & 0x7F;

        let payload_len: usize = match len7 {
            0..=125 => len7 as usize,
            126 => {
                let mut ext = [0u8; 2];
                self.read_exact_buffered(&mut ext).await?;
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                self.read_exact_buffered(&mut ext).await?;
                let v = u64::from_be_bytes(ext);
                usize::try_from(v).map_err(|_| WsError::MessageTooLarge {
                    size: usize::MAX,
                    limit: self.max_message_bytes,
                })?
            }
            _ => unreachable!(),
        };

        if opcode >= 0x8 {
            if !fin {
                return Err(WsError::Protocol("控制帧不允许分片".into()));
            }
            if payload_len > 125 {
                return Err(WsError::Protocol("控制帧载荷不能超过 125 字节".into()));
            }
        }
        if payload_len > self.max_message_bytes {
            return Err(WsError::MessageTooLarge {
                size: payload_len,
                limit: self.max_message_bytes,
            });
        }

        let mask_key = if masked {
            let mut mk = [0u8; 4];
            self.read_exact_buffered(&mut mk).await?;
            Some(mk)
        } else {
            None
        };

        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            self.read_exact_buffered(&mut payload).await?;
        }
        if let Some(mk) = mask_key {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= mk[i & 3];
            }
        }

        Ok(RawFrame {
            fin,
            opcode,
            payload,
        })
    }

    /// 构造并写出客户端 Masked 帧（RFC 6455 §5.1 客户端必须设 MASK=1）。
    async fn write_frame(&mut self, fin: bool, opcode: u8, payload: &[u8]) -> Result<(), WsError> {
        if self.closed && opcode != 0x8 {
            return Err(WsError::Closed);
        }
        let mut mask = [0u8; 4];
        self.rng
            .fill(&mut mask)
            .map_err(|_| WsError::Protocol("Mask 随机数生成失败".into()))?;

        let frame = encode_client_frame(fin, opcode, payload, mask);
        self.stream.write_all(&frame).await?;
        self.stream.flush().await?;
        Ok(())
    }
}

/// 编码单个客户端 Masked RFC 6455 帧（纯函数，便于单测验证 7/16/64 位长度编码与 Masking）。
pub fn encode_client_frame(fin: bool, opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let b0 = (if fin { 0x80 } else { 0 }) | (opcode & 0x0F);
    let len = payload.len();
    let mut out = Vec::with_capacity(14 + len);
    out.push(b0);
    if len <= 125 {
        out.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() {
        out.push(b ^ mask[i & 3]);
    }
    out
}

/// 编码服务端 Unmasked RFC 6455 帧（用于回环测试与 Mock Server）。
pub fn encode_server_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let b0 = (if fin { 0x80 } else { 0 }) | (opcode & 0x0F);
    let len = payload.len();
    let mut out = Vec::with_capacity(10 + len);
    out.push(b0);
    if len <= 125 {
        out.push(len as u8);
    } else if len <= u16::MAX as usize {
        out.push(126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(payload);
    out
}

fn parse_close_payload(payload: &[u8]) -> Option<CloseFrame> {
    if payload.len() < 2 {
        return None;
    }
    let code = u16::from_be_bytes([payload[0], payload[1]]);
    let reason = String::from_utf8_lossy(&payload[2..]).into_owned();
    Some(CloseFrame { code, reason })
}

async fn read_handshake_response(
    stream: &mut WsTransport,
) -> Result<(HashMap<String, String>, Vec<u8>), WsError> {
    const MAX_HEADER_BYTES: usize = 16 * 1024;
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];

    let header_end = loop {
        if let Some(pos) = find_crlf_crlf(&buf) {
            break pos;
        }
        if buf.len() >= MAX_HEADER_BYTES {
            return Err(WsError::HandshakeFailed("HTTP 响应头超出 16KB 限制".into()));
        }
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(WsError::HandshakeFailed("握手期间对端提前关闭连接".into()));
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let head_bytes = &buf[..header_end];
    let leftover = buf[header_end + 4..].to_vec();
    let head_str = String::from_utf8_lossy(head_bytes);
    let mut lines = head_str.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| WsError::HandshakeFailed("空 HTTP 响应".into()))?;

    let mut parts = status_line.split_whitespace();
    let _http_ver = parts.next().unwrap_or("");
    let status_code = parts.next().unwrap_or("");
    if status_code != "101" {
        return Err(WsError::HandshakeFailed(format!(
            "期望 HTTP 101 Switching Protocols，实际收到: {status_line}"
        )));
    }

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let upgrade_ok = headers
        .get("upgrade")
        .map(|v| v.eq_ignore_ascii_case("websocket"))
        .unwrap_or(false);
    if !upgrade_ok {
        return Err(WsError::HandshakeFailed(
            "响应缺少 Upgrade: websocket".into(),
        ));
    }

    let conn_ok = headers
        .get("connection")
        .map(|v| {
            v.split(',')
                .any(|item| item.trim().eq_ignore_ascii_case("upgrade"))
        })
        .unwrap_or(false);
    if !conn_ok {
        return Err(WsError::HandshakeFailed(
            "响应缺少 Connection: Upgrade".into(),
        ));
    }

    Ok((headers, leftover))
}

fn find_crlf_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// 根据 RFC 6455 §1.3 计算 `Sec-WebSocket-Accept`。
pub fn compute_accept_key(sec_websocket_key: &str) -> String {
    let mut input = Vec::with_capacity(sec_websocket_key.len() + WS_GUID.len());
    input.extend_from_slice(sec_websocket_key.trim().as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    let digest = sha1_rfc3174(&input);
    B64.encode(digest)
}

/// 纯 Rust 内联 RFC 3174 SHA-1 实现（零额外 crypto crate 依赖，专供 RFC 6455 握手校验）。
pub fn sha1_rfc3174(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let j = i * 4;
            *word = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC_u32),
                _ => (b ^ c ^ d, 0xCA62_C1D6_u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

/// 指数退避重连策略。
#[derive(Debug, Clone)]
pub struct ReconnectPolicy {
    pub initial_delay: Duration,
    pub max_delay: Duration,
    pub multiplier: f64,
    /// `None` 表示无限重连；`Some(n)` 表示连续失败达到 `n` 次后退出循环。
    pub max_consecutive_failures: Option<u32>,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            initial_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(60),
            multiplier: 2.0,
            max_consecutive_failures: None,
        }
    }
}

impl ReconnectPolicy {
    /// 计算第 `attempt`（从 1 开始）次失败后的退避时长。
    pub fn backoff_for(&self, attempt: u32) -> Duration {
        let exp = attempt.saturating_sub(1).min(20) as i32;
        let factor = self.multiplier.max(1.0).powi(exp);
        let secs = (self.initial_delay.as_secs_f64() * factor)
            .min(self.max_delay.as_secs_f64())
            .max(0.05);
        Duration::from_secs_f64(secs)
    }
}

/// 指数退避重连循环框架：断线后按退避策略重连，直到收到 `shutdown` 信号或超过上限。
pub async fn run_reconnect_loop<F, Fut>(
    url: String,
    opts: WsClientOptions,
    policy: ReconnectPolicy,
    mut shutdown: watch::Receiver<bool>,
    mut on_message: F,
) where
    F: FnMut(WsMessage) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let mut consecutive_failures: u32 = 0;

    loop {
        if *shutdown.borrow() {
            break;
        }

        match WsClient::connect(&url, opts.clone()).await {
            Ok(mut client) => {
                consecutive_failures = 0;
                loop {
                    tokio::select! {
                        changed = shutdown.changed() => {
                            if changed.is_err() || *shutdown.borrow() {
                                let _ = client.close(1000, "shutdown").await;
                                return;
                            }
                        }
                        msg = client.recv_message() => {
                            match msg {
                                Ok(Some(WsMessage::Close(_))) | Ok(None) | Err(_) => break,
                                Ok(Some(m)) => on_message(m).await,
                            }
                        }
                    }
                }
            }
            Err(_) => {
                consecutive_failures = consecutive_failures.saturating_add(1);
                if let Some(max_f) = policy.max_consecutive_failures {
                    if consecutive_failures >= max_f {
                        break;
                    }
                }
            }
        }

        let delay = policy.backoff_for(consecutive_failures.max(1));
        tokio::select! {
            _ = sleep(delay) => {}
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_key_vector() {
        // RFC 6455 §1.3 官方测试向量
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        assert_eq!(compute_accept_key(key), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn backoff_is_capped() {
        let p = ReconnectPolicy {
            initial_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(10),
            multiplier: 2.0,
            max_consecutive_failures: None,
        };
        assert_eq!(p.backoff_for(1), Duration::from_millis(500));
        assert_eq!(p.backoff_for(2), Duration::from_secs(1));
        assert_eq!(p.backoff_for(3), Duration::from_secs(2));
        assert_eq!(p.backoff_for(10), Duration::from_secs(10));
    }
}
