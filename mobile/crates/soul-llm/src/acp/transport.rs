//! 流式会话的传输：一条双向的帧流，每帧一条 JSON-RPC 消息（不含换行）。
//!
//! 和 [`crate::link::DesktopLink`]（请求 / 应答式的「手机通道」）并列，不塞进它：ACP 是长连接上的双向消息，
//! agent 会主动推更新、主动发审批请求。上层（[`super::client::AcpConnection`]）只认 [`AcpStream`]，
//! 传输换成局域网 WebSocket、用户隧道还是以后的 Streamable HTTP，都只是 [`AcpLink`] 的另一个实现。
//!
//! 这一期的实现：
//! - [`memory_pair`] / [`MemoryLink`]：进程内的一对通道，测试用；
//! - [`StdioLink`]：拉起子进程，按行读写 stdin / stdout（ACP v1 唯一的标准传输）。只给主机测试和桌面调试用，
//!   手机上不会拉进程；
//! - [`record`]：给任意一条流录像（双向逐帧）；[`ReplayLink`]：按录像回放，客户端发出的每一帧都要和录像对上；
//! - WebSocket（局域网 `ws://`、隧道 `wss://`）在 [`super::ws::WsLink`]。以后的 Streamable HTTP 也是这里的又一个实现。

use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::link::BoxFuture;

/// 单帧上限：带图片的 prompt（base64）也够用。
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
/// 每个方向的帧缓冲。
pub(super) const CHANNEL: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub enum TransportError {
    /// 连不上 / 拉不起来（解析、TCP、超时、握手应答不对）。
    Connect(String),
    /// 读写出错（含心跳超时、对端异常关闭）。
    Io(String),
    /// 对端发来的一帧超过上限。
    FrameTooLarge(usize),
    /// 回放时客户端发的和录像对不上。
    Replay(String),
    /// WebSocket 升级被对方拒绝（应答不是 101）。`code` 是应答 JSON 里的 `code`（只留 `[A-Z0-9_]`，最多 64 字），
    /// 例如电脑端的 `PAIRING_REQUIRED`。
    Http { status: u16, code: Option<String> },
    /// TLS 握手失败：证书不认（没钉时按 webpki-roots 和主机名校验）、证书钉对不上。
    Tls(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransportError::Connect(d) => write!(f, "连接失败：{d}"),
            TransportError::Io(d) => write!(f, "读写出错：{d}"),
            TransportError::FrameTooLarge(n) => write!(f, "对端发来的一条消息有 {n} 字节，超过上限 {MAX_FRAME_BYTES}"),
            TransportError::Replay(d) => write!(f, "回放对不上：{d}"),
            TransportError::Http { status, code } => {
                let c = code.as_deref().map(|c| format!("，{c}")).unwrap_or_default();
                match status {
                    401 | 403 => write!(f, "对方拒绝了连接（HTTP {status}{c}）：凭证不对或已失效，请重新配对"),
                    404 => write!(f, "对方没有这个 ACP 端点（HTTP 404{c}）：地址的路径一般是 /acp，或者电脑端没开 ACP"),
                    421 => write!(f, "对方不认这个地址（HTTP 421{c}）：请用电脑端显示的地址连接"),
                    _ => write!(f, "对方拒绝了 WebSocket 升级（HTTP {status}{c}）"),
                }
            }
            TransportError::Tls(d) => write!(f, "TLS：{d}"),
        }
    }
}

impl std::error::Error for TransportError {}

/// 流为什么结束：没有错误就是对端正常关闭。第一次记下的原因为准。
#[derive(Debug, Clone, Default)]
pub struct StreamStatus(Arc<Mutex<Option<TransportError>>>);

impl StreamStatus {
    pub fn set(&self, e: TransportError) {
        let mut g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if g.is_none() {
            *g = Some(e);
        }
    }
    pub fn get(&self) -> Option<TransportError> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// 一条连好的双向帧流。`tx` 全部丢掉就是关闭；`rx` 返回 `None` 表示对端关了，原因看 `status`。
pub struct AcpStream {
    pub tx: mpsc::Sender<String>,
    pub rx: mpsc::Receiver<String>,
    pub status: StreamStatus,
}

/// 流式会话的传输（和 `DesktopLink` 并列）。
pub trait AcpLink: Send + Sync {
    /// 给日志和界面看：`memory`、`stdio`、`replay`，以后有 `lan-ws`、`tunnel` …
    fn kind(&self) -> &'static str;
    fn connect<'a>(&'a self, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<AcpStream, TransportError>>;
}

// —— 内存 ——

/// 一对接好的内存流：左边发的右边收，反之亦然。
pub fn memory_pair() -> (AcpStream, AcpStream) {
    let (a_tx, b_rx) = mpsc::channel(CHANNEL);
    let (b_tx, a_rx) = mpsc::channel(CHANNEL);
    (
        AcpStream { tx: a_tx, rx: a_rx, status: StreamStatus::default() },
        AcpStream { tx: b_tx, rx: b_rx, status: StreamStatus::default() },
    )
}

/// 每次 connect 新建一对内存流，把 agent 那一头交给 `serve`（测试里在这里起一个假 agent）。
pub struct MemoryLink {
    serve: Box<dyn Fn(AcpStream) + Send + Sync>,
}

impl MemoryLink {
    pub fn new(serve: impl Fn(AcpStream) + Send + Sync + 'static) -> Self {
        Self { serve: Box::new(serve) }
    }
}

impl AcpLink for MemoryLink {
    fn kind(&self) -> &'static str {
        "memory"
    }
    fn connect<'a>(&'a self, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<AcpStream, TransportError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(TransportError::Connect("已取消".into()));
            }
            let (client, agent) = memory_pair();
            (self.serve)(agent);
            Ok(client)
        })
    }
}

// —— stdio ——

/// 拉起一个 ACP agent 子进程，按行读写。只给主机测试和桌面调试用。
#[derive(Debug, Clone)]
pub struct StdioLink {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

impl StdioLink {
    pub fn new(program: impl Into<PathBuf>, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self { program: program.into(), args: args.into_iter().map(Into::into).collect(), cwd: None }
    }
}

impl AcpLink for StdioLink {
    fn kind(&self) -> &'static str {
        "stdio"
    }
    fn connect<'a>(&'a self, cancel: &'a CancellationToken) -> BoxFuture<'a, Result<AcpStream, TransportError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(TransportError::Connect("已取消".into()));
            }
            spawn_stdio(self)
        })
    }
}

fn spawn_stdio(link: &StdioLink) -> Result<AcpStream, TransportError> {
    let mut cmd = Command::new(&link.program);
    cmd.args(&link.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(d) = &link.cwd {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn().map_err(|e| TransportError::Connect(format!("拉不起 {}：{e}", link.program.display())))?;
    let mut stdin = child.stdin.take().ok_or_else(|| TransportError::Connect("拿不到子进程的 stdin".into()))?;
    let stdout = child.stdout.take().ok_or_else(|| TransportError::Connect("拿不到子进程的 stdout".into()))?;
    let stderr = child.stderr.take();
    let child = Arc::new(Mutex::new(child));
    let status = StreamStatus::default();
    let (out_tx, mut out_rx) = mpsc::channel::<String>(CHANNEL);
    let (in_tx, in_rx) = mpsc::channel::<String>(CHANNEL);

    // 写：客户端发的每一帧加换行写进 stdin。客户端关了就关 stdin（agent 收到 EOF 自己退），等一会儿还不退就杀掉。
    let (st, ch) = (status.clone(), child.clone());
    std::thread::Builder::new()
        .name("acp-stdio-write".into())
        .spawn(move || {
            while let Some(frame) = out_rx.blocking_recv() {
                if frame.contains('\n') {
                    st.set(TransportError::Io("要发的消息里有换行（stdio 一行一条）".into()));
                    break;
                }
                let ok = stdin.write_all(frame.as_bytes()).and_then(|_| stdin.write_all(b"\n")).and_then(|_| stdin.flush());
                if let Err(e) = ok {
                    st.set(TransportError::Io(format!("写 stdin：{e}")));
                    break;
                }
            }
            drop(stdin);
            reap(&ch, Duration::from_secs(2));
        })
        .map_err(|e| TransportError::Connect(format!("起写线程：{e}")))?;

    // 读：stdout 一行一帧。
    let st = status.clone();
    std::thread::Builder::new()
        .name("acp-stdio-read".into())
        .spawn(move || {
            let mut r = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match (&mut r).take(MAX_FRAME_BYTES as u64 + 1).read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(n) if n > MAX_FRAME_BYTES => {
                        st.set(TransportError::FrameTooLarge(n));
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        st.set(TransportError::Io(format!("读 stdout：{e}")));
                        break;
                    }
                }
                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                    buf.pop();
                }
                if buf.is_empty() {
                    continue;
                }
                let line = match String::from_utf8(std::mem::take(&mut buf)) {
                    Ok(s) => s,
                    Err(_) => {
                        st.set(TransportError::Io("stdout 不是 UTF-8".into()));
                        break;
                    }
                };
                if in_tx.blocking_send(line).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| TransportError::Connect(format!("起读线程：{e}")))?;

    // stderr：agent 的日志，只进调试日志。
    if let Some(err) = stderr {
        let _ = std::thread::Builder::new().name("acp-stdio-log".into()).spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                log::debug!("acp agent: {line}");
            }
        });
    }
    Ok(AcpStream { tx: out_tx, rx: in_rx, status })
}

/// 等子进程退出，超时就杀。
fn reap(child: &Arc<Mutex<Child>>, grace: Duration) {
    let deadline = Instant::now() + grace;
    loop {
        let mut c = child.lock().unwrap_or_else(|p| p.into_inner());
        match c.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => {}
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return;
            }
        }
        drop(c);
        std::thread::sleep(Duration::from_millis(20));
    }
}

// —— 录像 / 回放 ——

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    /// 客户端发出。
    Out,
    /// 客户端收到。
    In,
}

/// 录像里的一帧。`msg` 是解析后的 JSON（解析不了就存原文字符串）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedFrame {
    pub dir: Dir,
    pub msg: Value,
}

fn parse_frame(line: &str) -> Value {
    serde_json::from_str(line).unwrap_or_else(|_| Value::String(line.to_string()))
}

/// 一份录像：按发生顺序的帧。可以存成 JSONL（每行一帧）当测试夹具。
#[derive(Debug, Clone, Default)]
pub struct Recording(Arc<Mutex<Vec<RecordedFrame>>>);

impl Recording {
    fn push(&self, dir: Dir, line: &str) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).push(RecordedFrame { dir, msg: parse_frame(line) });
    }
    pub fn frames(&self) -> Vec<RecordedFrame> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
    pub fn to_jsonl(&self) -> String {
        frames_to_jsonl(&self.frames())
    }
}

pub fn frames_to_jsonl(frames: &[RecordedFrame]) -> String {
    let mut s = String::new();
    for f in frames {
        s.push_str(&serde_json::to_string(f).unwrap_or_default());
        s.push('\n');
    }
    s
}

pub fn frames_from_jsonl(text: &str) -> Result<Vec<RecordedFrame>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("第 {} 行：{e}", i + 1)))
        .collect()
}

/// 给一条流录像：返回包了一层的流（交给客户端用）和录像本身。要在 tokio 运行时里调用。
///
/// 顺序：帧在转发之前记下，所以有因果关系的帧（请求和它引起的回应）在录像里先后不会颠倒。
pub fn record(inner: AcpStream) -> (AcpStream, Recording) {
    let rec = Recording::default();
    let (outer_tx, mut from_client) = mpsc::channel::<String>(CHANNEL);
    let (to_client, outer_rx) = mpsc::channel::<String>(CHANNEL);
    let AcpStream { tx: inner_tx, rx: mut inner_rx, status } = inner;
    let r = rec.clone();
    tokio::spawn(async move {
        while let Some(f) = from_client.recv().await {
            r.push(Dir::Out, &f);
            if inner_tx.send(f).await.is_err() {
                break;
            }
        }
    });
    let r = rec.clone();
    tokio::spawn(async move {
        while let Some(f) = inner_rx.recv().await {
            r.push(Dir::In, &f);
            if to_client.send(f).await.is_err() {
                break;
            }
        }
    });
    (AcpStream { tx: outer_tx, rx: outer_rx, status }, rec)
}

/// 按录像回放：录像里「收到」的帧照发给客户端；轮到「发出」的帧时，等客户端发一帧并逐字段比对（JSON 相等）。
/// 对不上、客户端提前关、放完后客户端还发，都记进流的 `status` 并关流。
pub struct ReplayLink {
    frames: Vec<RecordedFrame>,
}

impl ReplayLink {
    pub fn new(frames: Vec<RecordedFrame>) -> Self {
        Self { frames }
    }
    pub fn from_jsonl(text: &str) -> Result<Self, String> {
        Ok(Self::new(frames_from_jsonl(text)?))
    }
}

impl AcpLink for ReplayLink {
    fn kind(&self) -> &'static str {
        "replay"
    }
    fn connect<'a>(&'a self, _cancel: &'a CancellationToken) -> BoxFuture<'a, Result<AcpStream, TransportError>> {
        Box::pin(async move {
            let (client, mut agent) = memory_pair();
            let status = client.status.clone();
            let frames = self.frames.clone();
            tokio::spawn(async move {
                for (i, f) in frames.into_iter().enumerate() {
                    match f.dir {
                        Dir::In => {
                            if agent.tx.send(f.msg.to_string()).await.is_err() {
                                return;
                            }
                        }
                        Dir::Out => match agent.rx.recv().await {
                            None => {
                                status.set(TransportError::Replay(format!("第 {} 帧：等客户端发 {}，客户端先关了", i + 1, f.msg)));
                                return;
                            }
                            Some(line) => {
                                let got = parse_frame(&line);
                                if got != f.msg {
                                    status.set(TransportError::Replay(format!("第 {} 帧：期望 {}，实际 {}", i + 1, f.msg, got)));
                                    return;
                                }
                            }
                        },
                    }
                }
                if let Some(extra) = agent.rx.recv().await {
                    status.set(TransportError::Replay(format!("录像放完了，客户端又发了：{extra}")));
                }
            });
            Ok(client)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn memory_pair_is_duplex_and_closes() {
        let (mut a, mut b) = memory_pair();
        a.tx.send("ping".into()).await.unwrap();
        assert_eq!(b.rx.recv().await.as_deref(), Some("ping"));
        b.tx.send("pong".into()).await.unwrap();
        assert_eq!(a.rx.recv().await.as_deref(), Some("pong"));
        drop(b.tx);
        assert_eq!(a.rx.recv().await, None, "对端丢掉发送端就是关闭");
        assert_eq!(a.status.get(), None);
    }

    #[tokio::test]
    async fn record_keeps_causal_order() {
        let link = MemoryLink::new(|mut agent: AcpStream| {
            tokio::spawn(async move {
                while let Some(f) = agent.rx.recv().await {
                    let _ = agent.tx.send(format!("{{\"echo\":{f}}}")).await;
                }
            });
        });
        let cancel = CancellationToken::new();
        let (mut s, rec) = record(link.connect(&cancel).await.unwrap());
        for i in 0..3 {
            s.tx.send(json!({"n": i}).to_string()).await.unwrap();
            s.rx.recv().await.unwrap();
        }
        let f = rec.frames();
        assert_eq!(f.len(), 6);
        for (i, pair) in f.chunks(2).enumerate() {
            assert_eq!(pair[0], RecordedFrame { dir: Dir::Out, msg: json!({"n": i}) });
            assert_eq!(pair[1], RecordedFrame { dir: Dir::In, msg: json!({"echo": {"n": i}}) });
        }
        let back = frames_from_jsonl(&rec.to_jsonl()).unwrap();
        assert_eq!(back, f, "JSONL 往返");
    }

    #[tokio::test]
    async fn replay_checks_every_outgoing_frame() {
        let frames = vec![
            RecordedFrame { dir: Dir::In, msg: json!({"hello": 1}) },
            RecordedFrame { dir: Dir::Out, msg: json!({"a": 1, "b": [1, 2]}) },
            RecordedFrame { dir: Dir::In, msg: json!({"bye": 1}) },
        ];
        let cancel = CancellationToken::new();
        // 对得上：键顺序不同也算相等
        let link = ReplayLink::new(frames.clone());
        let mut s = link.connect(&cancel).await.unwrap();
        assert_eq!(parse_frame(&s.rx.recv().await.unwrap()), json!({"hello": 1}));
        s.tx.send(r#"{"b":[1,2],"a":1}"#.into()).await.unwrap();
        assert_eq!(parse_frame(&s.rx.recv().await.unwrap()), json!({"bye": 1}));
        drop(s.tx);
        assert_eq!(s.rx.recv().await, None);
        assert_eq!(s.status.get(), None);
        // 对不上：记原因并关流
        let mut s = ReplayLink::new(frames).connect(&cancel).await.unwrap();
        s.rx.recv().await.unwrap();
        s.tx.send(r#"{"a":2}"#.into()).await.unwrap();
        assert_eq!(s.rx.recv().await, None);
        assert!(matches!(s.status.get(), Some(TransportError::Replay(ref d)) if d.contains("第 2 帧")), "{:?}", s.status.get());
    }

    #[tokio::test]
    async fn replay_flags_extra_frames() {
        let cancel = CancellationToken::new();
        let mut s = ReplayLink::new(vec![]).connect(&cancel).await.unwrap();
        s.tx.send("{}".into()).await.unwrap();
        assert_eq!(s.rx.recv().await, None);
        assert!(matches!(s.status.get(), Some(TransportError::Replay(ref d)) if d.contains("放完了")));
    }

    #[tokio::test]
    async fn stdio_reports_spawn_failure() {
        let cancel = CancellationToken::new();
        let link = StdioLink::new("definitely-not-a-real-acp-agent-binary", Vec::<String>::new());
        assert!(matches!(link.connect(&cancel).await, Err(TransportError::Connect(_))));
    }
}
