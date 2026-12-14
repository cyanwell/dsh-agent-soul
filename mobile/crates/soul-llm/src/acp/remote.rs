//! 远程灵魂的连接管理：连上、握手，断线后自动重连，重连后接回会话。
//!
//! - [`RemoteClient::connect`]：第一次连接，连上并 `initialize` 成功才返回；失败直接报错（界面当场看到原因），
//!   不进入自动重连。
//! - 之后连接一断（对端关闭、心跳超时、网络断开），就按 [`Backoff`] 退避重连：每次重连都是 [`AcpLink::connect`] 的一条
//!   新连接，重新 `initialize`。升级被拒（401 / 403 / 404 / 421）、TLS（证书不认、钉不符）、协议版本不符这类
//!   重试也没用的错误，直接放弃（[`RemoteEvent::GaveUp`]）。
//! - 接回会话（[`Reattach`]）：
//!   - `Resume`（默认）：对这条客户端挂着的每个会话发 `session/resume`，**不回放**；对方没声明 resume、或者报错，
//!     发 [`RemoteEvent::ResumeFailed`]，交给上层决定要不要 `session/load`（会回放）。
//!   - `Manual`：什么都不发，上层收到 `Connected { generation > 1 }` 后自己接（比如 `load(afterSeq)` 补拉断线期间漏掉的）。
//!   - 注意：v1 不重放断线期间的消息（RFD），`resume` 只是接上之后的；要补拉得 `load(afterSeq)`。
//! - 「挂着的会话」：经这个客户端 new / load / resume 过、还没 close / detach 的。
//! - 断线时还在等结果的请求（含 `session/prompt`）报 `Closed`：**结果不明，绝不自动重发**，上层靠 load 补拉看结果。
//! - 屏障（[`RemoteClient::mark`]）：事件比响应多转了一手，请求返回时前面的更新可能还没进事件流。上层要「这次请求的
//!   更新都到齐了再收尾」（load 回放完、回合的流式更新完）时，请求返回后 `mark(n)`，读到 `Mark { token: n }` 就是到齐了。
//! - [`RemoteClient::shutdown`]（或丢掉最后一个句柄）：不再重连，关掉当前连接，事件通道随后结束。切后台时用它，
//!   回前台重新 `connect`。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

use super::client::{AcpConnection, AcpError, AcpEvent, ClientOptions};
use super::transport::{AcpLink, TransportError};
use super::types::{InitializeRequest, InitializeResponse, LoadSessionRequest, LoadSessionResponse, NewSessionRequest, NewSessionResponse, ResumeSessionRequest, ResumeSessionResponse};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// 重连的退避：第 n 次等 `initial * 2^(n-1)`，封顶 `max`。默认 1、2、4、8、16、30 秒……
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    pub initial: Duration,
    pub max: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self { initial: Duration::from_secs(1), max: Duration::from_secs(30) }
    }
}

impl Backoff {
    /// 第 `attempt` 次（从 1 数）重连前要等多久。
    pub fn delay(&self, attempt: u32) -> Duration {
        let factor = 1u32.checked_shl(attempt.saturating_sub(1)).unwrap_or(u32::MAX);
        self.initial.checked_mul(factor).unwrap_or(self.max).min(self.max)
    }
}

/// 重连后怎么接回会话。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reattach {
    /// 逐个 `session/resume`，不回放。
    #[default]
    Resume,
    /// 不自动接，上层自己做。
    Manual,
}

#[derive(Debug, Clone)]
pub struct RemoteOptions {
    pub client: ClientOptions,
    /// 每次连接（含重连）的握手。
    pub init: InitializeRequest,
    pub backoff: Backoff,
    /// 连续重连失败多少次后放弃；`None` 表示一直试，直到 [`RemoteClient::shutdown`]。
    pub max_attempts: Option<u32>,
    pub reattach: Reattach,
}

impl RemoteOptions {
    pub fn new(init: InitializeRequest) -> Self {
        Self { client: ClientOptions::default(), init, backoff: Backoff::default(), max_attempts: None, reattach: Reattach::default() }
    }
}

/// 客户端发给上层的事件。接收端返回 `None` 表示彻底结束（shutdown 或放弃重连）。
///
/// 绝大多数事件是 `Acp`（流式更新），它本来就最大；装箱只会让每条更新多一次分配，所以不装。
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum RemoteEvent {
    /// 连上并握手完成。`generation` 从 1 数，大于 1 就是重连。
    Connected { generation: u64, info: Box<InitializeResponse> },
    /// 这一代连接断了。之后会自动重连（除非已经 shutdown）。`reason` 为空表示对方正常关闭。
    Disconnected { generation: u64, reason: Option<String> },
    /// 第 `attempt` 次重连，`delay` 是这次真要等的时间（等完才连）。
    Reconnecting { attempt: u32, delay: Duration },
    /// 这次重连失败了（还会再试）。
    ReconnectFailed { attempt: u32, error: AcpError },
    /// 重连后 `session/resume` 接回了这个会话（`Reattach::Resume`）。
    Resumed { session_id: String },
    /// 接不回：对方没声明 resume（`Unsupported`），或者 resume 报错（会话已经不在了之类，这种不再自动接）。
    ResumeFailed { session_id: String, error: AcpError },
    /// 不再重连：重试也没用的错误（见 [`is_fatal`]），或者达到 `max_attempts`。之后事件通道结束。
    GaveUp { error: AcpError },
    /// 连接上的普通事件（更新、审批、提问……），带它来自哪一代连接。
    Acp { generation: u64, event: AcpEvent },
    /// 屏障（[`RemoteClient::mark`]）：调 `mark` 那一刻连接已经收到的事件，都排在它前面。
    Mark { token: u64 },
}

/// 重试也没用的错误：升级被拒（401 / 403 / 404 / 421）、TLS（证书不认、钉不符）、协议版本不符。
pub fn is_fatal(e: &AcpError) -> bool {
    matches!(
        e,
        AcpError::Version { .. } | AcpError::Transport(TransportError::Tls(_)) | AcpError::Transport(TransportError::Http { status: 401 | 403 | 404 | 421, .. })
    )
}

#[derive(Debug, Clone)]
struct Attached {
    cwd: String,
    mcp_servers: Vec<Value>,
}

struct Shared {
    link: Arc<dyn AcpLink>,
    opts: RemoteOptions,
    /// 当前这一代连接（正在重连时是 None）。
    current: Mutex<Option<(u64, AcpConnection)>>,
    attached: Mutex<BTreeMap<String, Attached>>,
    info: Mutex<Option<InitializeResponse>>,
    /// 为什么不再连了（放弃或 shutdown）。
    ended: Mutex<Option<String>>,
    stop: CancellationToken,
    /// 连接换代、结束时通知等着的人。
    changed: Notify,
    /// 屏障请求，由 supervise 按顺序插进事件流。
    marks: mpsc::UnboundedSender<u64>,
}

impl Shared {
    fn set_current(&self, cur: Option<(u64, AcpConnection)>) {
        *lock(&self.current) = cur;
        self.changed.notify_waiters();
    }

    fn generation_now(&self) -> Option<u64> {
        lock(&self.current).as_ref().map(|(g, _)| *g)
    }

    fn end(&self, why: String) {
        lock(&self.ended).get_or_insert(why);
        self.stop.cancel();
        if let Some((_, c)) = lock(&self.current).take() {
            c.close();
        }
        self.changed.notify_waiters();
    }
}

/// 最后一个句柄丢掉时停掉。
struct StopOnDrop(Arc<Shared>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.end("客户端已释放".into());
    }
}

/// 一个远程灵魂的连接（自动重连）。可以克隆；全部丢掉等于 [`Self::shutdown`]。
#[derive(Clone)]
pub struct RemoteClient {
    shared: Arc<Shared>,
    _guard: Arc<StopOnDrop>,
}

impl std::fmt::Debug for RemoteClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteClient").field("link", &self.shared.link.kind()).field("generation", &self.generation()).finish()
    }
}

/// 连一次并握手。握手失败就关掉这条连接。
async fn open(link: &dyn AcpLink, opts: &RemoteOptions, cancel: &CancellationToken) -> Result<(AcpConnection, mpsc::Receiver<AcpEvent>, InitializeResponse), AcpError> {
    let stream = link.connect(cancel).await.map_err(AcpError::Transport)?;
    let (conn, ev) = AcpConnection::start(stream, opts.client.clone());
    match conn.initialize(&opts.init, cancel).await {
        Ok(info) => Ok((conn, ev, info)),
        Err(e) => {
            conn.close();
            Err(e)
        }
    }
}

impl RemoteClient {
    /// 第一次连接：连上并握手成功才返回（客户端、事件通道、握手结果）；失败直接报错，不进入自动重连。
    /// 要在 tokio 运行时里调用。事件通道要有人一直读（同 [`AcpConnection`]）。
    pub async fn connect(link: Arc<dyn AcpLink>, opts: RemoteOptions, cancel: &CancellationToken) -> Result<(Self, mpsc::Receiver<RemoteEvent>, InitializeResponse), AcpError> {
        let (conn, ev, info) = open(&*link, &opts, cancel).await?;
        let (tx, rx) = mpsc::channel(opts.client.event_capacity.max(1));
        let _ = tx.try_send(RemoteEvent::Connected { generation: 1, info: Box::new(info.clone()) });
        let (marks, mark_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            link,
            opts,
            current: Mutex::new(Some((1, conn.clone()))),
            attached: Mutex::new(BTreeMap::new()),
            info: Mutex::new(Some(info.clone())),
            ended: Mutex::new(None),
            stop: CancellationToken::new(),
            changed: Notify::new(),
            marks,
        });
        tokio::spawn(supervise(shared.clone(), conn, ev, tx, mark_rx));
        let guard = Arc::new(StopOnDrop(shared.clone()));
        Ok((Self { shared, _guard: guard }, rx, info))
    }

    /// 当前连接。正在重连时报 `Closed`（原因「正在重连」），已经结束时报结束原因。
    pub fn connection(&self) -> Result<AcpConnection, AcpError> {
        if let Some((_, c)) = lock(&self.shared.current).as_ref()
            && !c.is_closed()
        {
            return Ok(c.clone());
        }
        let why = lock(&self.shared.ended).clone().unwrap_or_else(|| "正在重连".into());
        Err(AcpError::Closed { reason: Some(why) })
    }

    /// 等到连上（或者已经连着）。超时报 `Timeout`，已经结束（放弃 / shutdown）报 `Closed`。
    pub async fn wait_connected(&self, timeout: Duration) -> Result<AcpConnection, AcpError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.shared.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            match self.connection() {
                Ok(c) => return Ok(c),
                Err(e) if self.shared.stop.is_cancelled() => return Err(e),
                Err(_) => {}
            }
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep_until(deadline) => return Err(AcpError::Timeout { method: "reconnect".into() }),
            }
        }
    }

    /// 当前是第几代连接；正在重连时是 `None`。
    pub fn generation(&self) -> Option<u64> {
        self.shared.generation_now()
    }

    /// 最近一次握手的结果。
    pub fn agent_info(&self) -> Option<InitializeResponse> {
        lock(&self.shared.info).clone()
    }

    pub fn link_kind(&self) -> &'static str {
        self.shared.link.kind()
    }

    /// 挂着的会话（重连后会接回的），按 id 排序。
    pub fn attached_sessions(&self) -> Vec<String> {
        lock(&self.shared.attached).keys().cloned().collect()
    }

    fn attach(&self, session_id: &str, cwd: &str, mcp_servers: &[Value]) {
        lock(&self.shared.attached).insert(session_id.to_string(), Attached { cwd: cwd.to_string(), mcp_servers: mcp_servers.to_vec() });
    }

    /// 不再在重连后接回这个会话。
    pub fn detach(&self, session_id: &str) {
        lock(&self.shared.attached).remove(session_id);
    }

    /// 新建会话，并记为挂着的。
    pub async fn new_session(&self, req: &NewSessionRequest, cancel: &CancellationToken) -> Result<NewSessionResponse, AcpError> {
        let r = self.connection()?.new_session(req, cancel).await?;
        self.attach(&r.session_id, &req.cwd, &req.mcp_servers);
        Ok(r)
    }

    /// 载入会话（回放历史），并记为挂着的。
    pub async fn load_session(&self, req: &LoadSessionRequest, cancel: &CancellationToken) -> Result<LoadSessionResponse, AcpError> {
        let r = self.connection()?.load_session(req, cancel).await?;
        self.attach(&req.session_id, &req.cwd, &req.mcp_servers);
        Ok(r)
    }

    /// 恢复会话（不回放），并记为挂着的。
    pub async fn resume_session(&self, req: &ResumeSessionRequest, cancel: &CancellationToken) -> Result<ResumeSessionResponse, AcpError> {
        let r = self.connection()?.resume_session(req, cancel).await?;
        self.attach(&req.session_id, &req.cwd, &req.mcp_servers);
        Ok(r)
    }

    /// 关会话，不再挂着。
    pub async fn close_session(&self, session_id: &str, cancel: &CancellationToken) -> Result<(), AcpError> {
        self.connection()?.close_session(session_id, cancel).await?;
        self.detach(session_id);
        Ok(())
    }

    /// 在事件流里插一个屏障 [`RemoteEvent::Mark`]：此刻连接已经收到的事件（比如刚返回的 `session/load` 回放的那些更新、
    /// 刚结束的 prompt 的流式更新）都排在它前面。用法：请求返回 → `mark(n)` → 事件流里读到 `Mark { token: n }` 再收尾。
    /// 正在重连（没有连接在转发）时马上发出；已经结束时什么也不做（等的人请带超时）。
    pub fn mark(&self, token: u64) {
        let _ = self.shared.marks.send(token);
    }

    /// 不再重连，关掉当前连接。事件通道随后发一个 `Disconnected` 并结束。
    pub fn shutdown(&self) {
        self.shared.end("已断开".into());
    }

    pub fn is_shut_down(&self) -> bool {
        self.shared.stop.is_cancelled()
    }
}

/// 把一代连接的事件转给上层，直到它断开。返回断开原因；`None` 表示是 shutdown。
///
/// 屏障：`biased` 下 `ev` 排在 `marks` 前面，轮到 `marks` 时 `ev` 一定是空的。连接的读线程在把响应交给等的人之前，
/// 已经把前面的通知送进了 `ev`，所以请求返回后再 `mark`，`Mark` 一定排在这些通知之后。
async fn forward(
    generation: u64,
    ev: &mut mpsc::Receiver<AcpEvent>,
    marks: &mut mpsc::UnboundedReceiver<u64>,
    out: &mpsc::Sender<RemoteEvent>,
    stop: &CancellationToken,
) -> Option<Option<String>> {
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => return None,
            e = ev.recv() => match e {
                None => return Some(None),
                Some(AcpEvent::Closed { reason }) => return Some(reason),
                // 上层不收了也继续读：不读会把响应堵住；事件里的答复句柄丢掉时按默认值答
                Some(event) => { let _ = out.send(RemoteEvent::Acp { generation, event }).await; }
            },
            Some(token) = marks.recv() => { let _ = out.send(RemoteEvent::Mark { token }).await; }
        }
    }
}

/// 没有连接在转发时（退避等待、重连握手中）等 `fut`，期间的屏障马上发出。
async fn while_marking<T>(fut: impl std::future::Future<Output = T>, marks: &mut mpsc::UnboundedReceiver<u64>, out: &mpsc::Sender<RemoteEvent>) -> T {
    tokio::pin!(fut);
    loop {
        tokio::select! {
            biased;
            r = &mut fut => return r,
            Some(token) = marks.recv() => { let _ = out.send(RemoteEvent::Mark { token }).await; }
        }
    }
}

async fn supervise(sh: Arc<Shared>, mut conn: AcpConnection, mut ev: mpsc::Receiver<AcpEvent>, out: mpsc::Sender<RemoteEvent>, mut marks: mpsc::UnboundedReceiver<u64>) {
    let mut generation = 1u64;
    loop {
        let reason = forward(generation, &mut ev, &mut marks, &out, &sh.stop).await;
        conn.close();
        if lock(&sh.current).as_ref().is_some_and(|(g, _)| *g == generation) {
            sh.set_current(None);
        }
        let reason = match reason {
            Some(r) if !sh.stop.is_cancelled() => r,
            _ => {
                let _ = out.send(RemoteEvent::Disconnected { generation, reason: None }).await;
                return;
            }
        };
        log::info!("acp remote: 第 {generation} 代连接断了：{}", reason.as_deref().unwrap_or("对方正常关闭"));
        let _ = out.send(RemoteEvent::Disconnected { generation, reason }).await;

        // 退避重连
        let mut attempt = 0u32;
        let (c, e, info) = loop {
            attempt += 1;
            if let Some(max) = sh.opts.max_attempts
                && attempt > max
            {
                let error = AcpError::Closed { reason: Some(format!("重连 {max} 次都没连上")) };
                sh.end(error.to_string());
                let _ = out.send(RemoteEvent::GaveUp { error }).await;
                return;
            }
            let delay = sh.opts.backoff.delay(attempt);
            let _ = out.send(RemoteEvent::Reconnecting { attempt, delay }).await;
            let stopped = while_marking(
                async {
                    tokio::select! {
                        _ = sh.stop.cancelled() => true,
                        _ = tokio::time::sleep(delay) => false,
                    }
                },
                &mut marks,
                &out,
            )
            .await;
            if stopped {
                return;
            }
            match while_marking(open(&*sh.link, &sh.opts, &sh.stop), &mut marks, &out).await {
                Ok(x) => break x,
                Err(_) if sh.stop.is_cancelled() => return,
                Err(error) if is_fatal(&error) => {
                    log::warn!("acp remote: 不再重连：{error}");
                    sh.end(error.to_string());
                    let _ = out.send(RemoteEvent::GaveUp { error }).await;
                    return;
                }
                Err(error) => {
                    log::info!("acp remote: 第 {attempt} 次重连失败：{error}");
                    let _ = out.send(RemoteEvent::ReconnectFailed { attempt, error }).await;
                }
            }
        };
        generation += 1;
        conn = c;
        ev = e;
        *lock(&sh.info) = Some(info.clone());
        sh.set_current(Some((generation, conn.clone())));
        if sh.stop.is_cancelled() {
            // 刚连上就被 shutdown：set_current 之后才看，免得漏关
            conn.close();
            sh.set_current(None);
            let _ = out.send(RemoteEvent::Disconnected { generation, reason: None }).await;
            return;
        }
        let _ = out.send(RemoteEvent::Connected { generation, info: Box::new(info) }).await;
        if sh.opts.reattach == Reattach::Resume {
            // 在单独的任务里接：接的同时这里要继续转发这条连接的事件
            tokio::spawn(resume_all(sh.clone(), conn.clone(), generation, out.clone()));
        }
    }
}

async fn resume_all(sh: Arc<Shared>, conn: AcpConnection, generation: u64, out: mpsc::Sender<RemoteEvent>) {
    let list: Vec<(String, Attached)> = lock(&sh.attached).iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for (session_id, a) in list {
        if conn.is_closed() || sh.generation_now() != Some(generation) {
            return;
        }
        let req = ResumeSessionRequest { session_id: session_id.clone(), cwd: a.cwd, mcp_servers: a.mcp_servers, meta: None };
        match conn.resume_session(&req, &sh.stop).await {
            Ok(_) => {
                let _ = out.send(RemoteEvent::Resumed { session_id }).await;
            }
            Err(error) => {
                if matches!(error, AcpError::Closed { .. } | AcpError::Cancelled { .. }) {
                    return; // 连接又断了 / shutdown：下一代再接
                }
                if matches!(error, AcpError::Rpc { .. }) {
                    // 对方明确不认（会话不在了之类）：不再自动接
                    lock(&sh.attached).remove(&session_id);
                }
                let _ = out.send(RemoteEvent::ResumeFailed { session_id, error }).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_caps() {
        let b = Backoff::default();
        let got: Vec<u64> = (1..=8).map(|n| b.delay(n).as_secs()).collect();
        assert_eq!(got, vec![1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(b.delay(0), Duration::from_secs(1));
        assert_eq!(b.delay(200), Duration::from_secs(30), "移位溢出也封顶");
        let fast = Backoff { initial: Duration::from_millis(20), max: Duration::from_millis(50) };
        assert_eq!((fast.delay(1), fast.delay(2), fast.delay(3)), (Duration::from_millis(20), Duration::from_millis(40), Duration::from_millis(50)));
    }

    #[test]
    fn fatal_errors_are_the_ones_retry_cannot_fix() {
        let http = |status| AcpError::Transport(TransportError::Http { status, code: None });
        for s in [401, 403, 404, 421] {
            assert!(is_fatal(&http(s)), "{s}");
        }
        assert!(!is_fatal(&http(502)) && !is_fatal(&http(503)));
        assert!(is_fatal(&AcpError::Transport(TransportError::Tls("钉不符".into()))));
        assert!(is_fatal(&AcpError::Version { agent: 2 }));
        assert!(!is_fatal(&AcpError::Transport(TransportError::Connect("超时".into()))));
        assert!(!is_fatal(&AcpError::Closed { reason: None }));
        assert!(!is_fatal(&AcpError::Timeout { method: "initialize".into() }));
    }
}
