//! ACP 客户端：一条连接上的 JSON-RPC 对等端。
//!
//! - 我们发请求：id 用递增整数；等响应时可超时、可取消。超时或取消都会给对方发 `$/cancel_request`，
//!   这个请求的结果之后再来也不要了。
//! - 回合：`prompt` 一直等到 `stopReason`。要停下一轮，调 [`AcpConnection::cancel_turn`]（发 `session/cancel`），
//!   然后照旧等 `prompt` 返回 `cancelled`。规范要求发 `session/cancel` 的同时把这个会话挂着的审批都答成
//!   `cancelled`，这里自动做。
//! - agent 发来的东西变成 [`AcpEvent`]：流式更新、审批、提问、扩展请求 / 通知。审批和提问带一个答复句柄，
//!   **先答者生效**：句柄丢了没答，自动按默认值答（审批 = cancelled、提问 = cancel、扩展请求 = -32601）；
//!   已经被 `cancel_turn` 或对方的 `$/cancel_request` 答掉的，再答返回 `false`。
//! - 我们不声明 `fs` / `terminal` 能力，agent 发来这类请求一律回 -32601。
//! - 事件通道要有人一直读：读的人不读，响应也会被堵住。

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::ext;
use super::rpc::{Message, RequestId, RpcError};
use super::transport::{AcpStream, StreamStatus};
use super::types::{
    CancelRequestNotification, CompleteElicitationNotification, CreateElicitationRequest, InitializeRequest, InitializeResponse, ListSessionsRequest,
    ListSessionsResponse, LoadSessionRequest, LoadSessionResponse, NewSessionRequest, NewSessionResponse, PROTOCOL_VERSION, PermissionOptionKind, PromptRequest,
    PromptResponse, RequestPermissionRequest, SessionNotification, method,
};

#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// 普通请求（握手、新建、列表、扩展）的超时。
    pub request_timeout: Duration,
    /// `session/load`：要先把历史整个回放一遍，给长一点。
    pub load_timeout: Duration,
    /// `session/prompt`：`None` 表示不限。回合可能跑很久（电脑上的工具、审批等人点），停下靠 `cancel_turn`。
    pub prompt_timeout: Option<Duration>,
    /// 事件通道的容量。
    pub event_capacity: usize,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self { request_timeout: Duration::from_secs(30), load_timeout: Duration::from_secs(120), prompt_timeout: None, event_capacity: 256 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AcpError {
    /// 对方回了错误。
    Rpc { method: String, error: RpcError },
    Timeout { method: String },
    /// 我们这边取消了（已发 `$/cancel_request`）。
    Cancelled { method: String },
    /// 连接断了。`reason` 为空表示对方正常关闭。
    Closed { reason: Option<String> },
    /// 对方回的结果和规范对不上。
    Decode { method: String, detail: String },
    /// 对方只支持别的协议版本。
    Version { agent: u16 },
    /// 调用参数不对（扩展方法名不带 `_` 之类）。
    Invalid(String),
}

impl AcpError {
    /// 给上层映射错误码用。
    pub fn code(&self) -> &'static str {
        match self {
            AcpError::Rpc { .. } => "ACP_RPC",
            AcpError::Timeout { .. } => "ACP_TIMEOUT",
            AcpError::Cancelled { .. } => "ACP_CANCELLED",
            AcpError::Closed { .. } => "ACP_CLOSED",
            AcpError::Decode { .. } => "ACP_DECODE",
            AcpError::Version { .. } => "ACP_VERSION",
            AcpError::Invalid(_) => "ACP_INVALID",
        }
    }
}

impl fmt::Display for AcpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AcpError::Rpc { method, error } => write!(f, "{method} 失败：{error}"),
            AcpError::Timeout { method } => write!(f, "{method} 超时"),
            AcpError::Cancelled { method } => write!(f, "{method} 已取消"),
            AcpError::Closed { reason: Some(r) } => write!(f, "连接断了：{r}"),
            AcpError::Closed { reason: None } => f.write_str("连接已关闭"),
            AcpError::Decode { method, detail } => write!(f, "{method} 的结果看不懂：{detail}"),
            AcpError::Version { agent } => write!(f, "对方只支持 ACP 协议版本 {agent}，手机端是 {PROTOCOL_VERSION}"),
            AcpError::Invalid(d) => write!(f, "参数不对：{d}"),
        }
    }
}

impl std::error::Error for AcpError {}

/// agent 发来的东西。
#[derive(Debug)]
pub enum AcpEvent {
    Update(SessionNotification),
    Permission(PermissionRequest),
    Elicitation(ElicitationRequest),
    /// URL 模式的提问在别处完成了。
    ElicitationComplete(CompleteElicitationNotification),
    /// 扩展通知（`_` 开头），原样转交；不认识的由上层忽略。
    ExtNotification { method: String, params: Value },
    ExtRequest(ExtRequest),
    /// agent 撤回了它发来的某个请求（`$/cancel_request`），已按默认答复；界面收起对应的卡片。
    RequestWithdrawn { id: RequestId },
    /// 收到一条看不懂的消息（已按规范回错误，或忽略）。
    Malformed { method: String, detail: String },
    /// 连接断了。之后不会再有事件。
    Closed { reason: Option<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IncomingKind {
    Permission,
    Elicitation,
    Ext,
}

impl IncomingKind {
    fn default_reply(self) -> Result<Value, RpcError> {
        match self {
            IncomingKind::Permission => Ok(json!({"outcome": {"outcome": "cancelled"}})),
            IncomingKind::Elicitation => Ok(json!({"action": "cancel"})),
            IncomingKind::Ext => Err(RpcError::method_not_found()),
        }
    }
    /// 对方 `$/cancel_request` 时的答复：审批 / 提问给合法的「取消」结果，扩展请求回 -32800。
    fn withdrawn_reply(self) -> Result<Value, RpcError> {
        match self {
            IncomingKind::Ext => Err(RpcError::cancelled()),
            k => k.default_reply(),
        }
    }
}

struct Incoming {
    kind: IncomingKind,
    session_id: Option<String>,
}

struct Inner {
    tx: Mutex<Option<mpsc::Sender<String>>>,
    next_id: AtomicI64,
    pending: Mutex<HashMap<RequestId, oneshot::Sender<Result<Value, RpcError>>>>,
    incoming: Mutex<HashMap<RequestId, Incoming>>,
    closed: CancellationToken,
    close_reason: Mutex<Option<String>>,
    opts: ClientOptions,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Inner {
    fn closed_err(&self) -> AcpError {
        AcpError::Closed { reason: lock(&self.close_reason).clone() }
    }

    fn sender(&self) -> Option<mpsc::Sender<String>> {
        lock(&self.tx).clone()
    }

    async fn send(&self, msg: Message) -> Result<(), AcpError> {
        let Some(tx) = self.sender() else { return Err(self.closed_err()) };
        tx.send(msg.encode()).await.map_err(|_| self.closed_err())
    }

    /// 在同步上下文里尽力发出（答复句柄的 Drop 里用）。
    fn send_now(&self, msg: Message) {
        let Some(tx) = self.sender() else { return };
        let frame = msg.encode();
        if let Err(mpsc::error::TrySendError::Full(frame)) = tx.try_send(frame) {
            if let Ok(h) = tokio::runtime::Handle::try_current() {
                h.spawn(async move {
                    let _ = tx.send(frame).await;
                });
            } else {
                log::warn!("acp: 发送缓冲满、又不在运行时里，一条答复没发出去");
            }
        }
    }

    /// 答复 agent 的某个请求。已经答过（或不认识这个 id）返回 false。
    fn answer(&self, id: &RequestId, result: Result<Value, RpcError>) -> bool {
        if lock(&self.incoming).remove(id).is_none() {
            return false;
        }
        self.send_now(Message::Response { id: id.clone(), result });
        true
    }

    fn shut(&self, reason: Option<String>) {
        {
            let mut r = lock(&self.close_reason);
            if r.is_none() {
                *r = reason;
            }
        }
        lock(&self.tx).take();
        // 丢掉等待中的 oneshot：等的人收到 RecvError，映射成 Closed
        lock(&self.pending).clear();
        lock(&self.incoming).clear();
        self.closed.cancel();
    }
}

/// agent 请求的答复句柄。只能答一次；丢了没答就按默认值答。
pub struct Responder {
    inner: Weak<Inner>,
    id: RequestId,
    kind: IncomingKind,
    done: bool,
}

impl fmt::Debug for Responder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Responder({}, {:?})", self.id, self.kind)
    }
}

impl Responder {
    fn answer(&mut self, result: Result<Value, RpcError>) -> bool {
        self.done = true;
        match self.inner.upgrade() {
            Some(i) => i.answer(&self.id, result),
            None => false,
        }
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        if !self.done {
            let r = self.kind.default_reply();
            let _ = self.answer(r);
        }
    }
}

/// 一次审批。
#[derive(Debug)]
pub struct PermissionRequest {
    pub request: RequestPermissionRequest,
    responder: Responder,
}

impl PermissionRequest {
    pub fn id(&self) -> &RequestId {
        &self.responder.id
    }
    /// 能力等级（`_meta["dev.agentsoul/level"]`）：L3 在手机上批准前要过本机生物识别（由上层做）。
    pub fn level(&self) -> Option<&str> {
        self.request.meta.as_ref()?.get(ext::meta::LEVEL)?.as_str()
    }
    /// 选一个选项。返回 false 表示没送出去：选项不存在；是「总是允许」（会改电脑端的策略，只能在电脑上点）；
    /// 或者这个请求已经答过了（回合取消、对方撤回）。没送出去的句柄照常在 Drop 时按 cancelled 答。
    pub fn select(mut self, option_id: &str) -> bool {
        let Some(opt) = self.request.options.iter().find(|o| o.option_id == option_id) else { return false };
        if opt.kind == PermissionOptionKind::AllowAlways {
            return false;
        }
        self.responder.answer(Ok(json!({"outcome": {"outcome": "selected", "optionId": option_id}})))
    }
    pub fn cancel(mut self) -> bool {
        self.responder.answer(IncomingKind::Permission.default_reply())
    }
}

/// 一次提问。
#[derive(Debug)]
pub struct ElicitationRequest {
    pub request: CreateElicitationRequest,
    responder: Responder,
}

impl ElicitationRequest {
    pub fn id(&self) -> &RequestId {
        &self.responder.id
    }
    /// 交表单。值只能是字符串 / 数字 / 布尔 / 字符串数组（schema `ElicitationContentValue`），由上层按表单校验。
    pub fn accept(mut self, content: Map<String, Value>) -> bool {
        self.responder.answer(Ok(json!({"action": "accept", "content": content})))
    }
    pub fn decline(mut self) -> bool {
        self.responder.answer(Ok(json!({"action": "decline"})))
    }
    pub fn cancel(mut self) -> bool {
        self.responder.answer(Ok(json!({"action": "cancel"})))
    }
}

/// 一次扩展请求（`_` 开头）。
#[derive(Debug)]
pub struct ExtRequest {
    pub method: String,
    pub params: Value,
    responder: Responder,
}

impl ExtRequest {
    pub fn id(&self) -> &RequestId {
        &self.responder.id
    }
    pub fn respond(mut self, result: Value) -> bool {
        self.responder.answer(Ok(result))
    }
    pub fn fail(mut self, error: RpcError) -> bool {
        self.responder.answer(Err(error))
    }
}

/// 一条 ACP 连接。可以克隆，各处共用；全部丢掉就关闭连接。
#[derive(Clone)]
pub struct AcpConnection {
    inner: Arc<Inner>,
}

impl fmt::Debug for AcpConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcpConnection").field("closed", &self.is_closed()).finish()
    }
}

async fn sleep_opt(d: Option<Duration>) {
    match d {
        Some(d) => tokio::time::sleep(d).await,
        None => std::future::pending().await,
    }
}

impl AcpConnection {
    /// 在一条连好的流上起客户端。要在 tokio 运行时里调用。返回连接和事件通道。
    pub fn start(stream: AcpStream, opts: ClientOptions) -> (Self, mpsc::Receiver<AcpEvent>) {
        let (ev_tx, ev_rx) = mpsc::channel(opts.event_capacity.max(1));
        let AcpStream { tx, rx, status } = stream;
        let inner = Arc::new(Inner {
            tx: Mutex::new(Some(tx)),
            next_id: AtomicI64::new(1),
            pending: Mutex::new(HashMap::new()),
            incoming: Mutex::new(HashMap::new()),
            closed: CancellationToken::new(),
            close_reason: Mutex::new(None),
            opts,
        });
        tokio::spawn(reader(Arc::downgrade(&inner), rx, status, ev_tx));
        (Self { inner }, ev_rx)
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.is_cancelled()
    }

    /// 连接断了时取消（给上层的 select 用）。
    pub fn closed(&self) -> CancellationToken {
        self.inner.closed.clone()
    }

    pub fn close_reason(&self) -> Option<String> {
        lock(&self.inner.close_reason).clone()
    }

    /// 主动关闭：不再发任何东西，对方收到 EOF。
    pub fn close(&self) {
        lock(&self.inner.tx).take();
    }

    /// 还在等响应的请求数。
    pub fn pending_requests(&self) -> usize {
        lock(&self.inner.pending).len()
    }

    /// 发一个请求，等结果。`timeout` 为 `None` 表示不限。超时 / 取消时给对方发 `$/cancel_request`。
    pub async fn request_raw(&self, method: &str, params: Value, timeout: Option<Duration>, cancel: &CancellationToken) -> Result<Value, AcpError> {
        if cancel.is_cancelled() {
            return Err(AcpError::Cancelled { method: method.into() });
        }
        let id = RequestId::Number(self.inner.next_id.fetch_add(1, Ordering::SeqCst));
        let (otx, orx) = oneshot::channel();
        lock(&self.inner.pending).insert(id.clone(), otx);
        if let Err(e) = self.inner.send(Message::request(id.clone(), method, Some(params))).await {
            lock(&self.inner.pending).remove(&id);
            return Err(e);
        }
        tokio::select! {
            biased;
            r = orx => match r {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(error)) => Err(AcpError::Rpc { method: method.into(), error }),
                Err(_) => Err(self.inner.closed_err()),
            },
            _ = cancel.cancelled() => {
                self.abandon(&id).await;
                Err(AcpError::Cancelled { method: method.into() })
            }
            _ = sleep_opt(timeout) => {
                self.abandon(&id).await;
                Err(AcpError::Timeout { method: method.into() })
            }
        }
    }

    async fn abandon(&self, id: &RequestId) {
        lock(&self.inner.pending).remove(id);
        let _ = self.inner.send(Message::notification(method::CANCEL_REQUEST, Some(json!({"requestId": id.to_value()})))).await;
    }

    /// 带类型的请求。
    pub async fn request<P: Serialize, R: DeserializeOwned>(&self, method: &str, params: &P, timeout: Option<Duration>, cancel: &CancellationToken) -> Result<R, AcpError> {
        let p = serde_json::to_value(params).map_err(|e| AcpError::Invalid(e.to_string()))?;
        let v = self.request_raw(method, p, timeout, cancel).await?;
        serde_json::from_value(v).map_err(|e| AcpError::Decode { method: method.into(), detail: e.to_string() })
    }

    /// 发一个通知。
    pub async fn notify(&self, method: &str, params: Value) -> Result<(), AcpError> {
        self.inner.send(Message::notification(method, Some(params))).await
    }

    /// 握手。对方回的协议版本不是 1 就报 `Version`（规范：客户端不支持时应断开）。
    pub async fn initialize(&self, req: &InitializeRequest, cancel: &CancellationToken) -> Result<InitializeResponse, AcpError> {
        let r: InitializeResponse = self.request(method::INITIALIZE, req, Some(self.inner.opts.request_timeout), cancel).await?;
        if r.protocol_version != PROTOCOL_VERSION {
            return Err(AcpError::Version { agent: r.protocol_version });
        }
        Ok(r)
    }

    pub async fn new_session(&self, req: &NewSessionRequest, cancel: &CancellationToken) -> Result<NewSessionResponse, AcpError> {
        self.request(method::SESSION_NEW, req, Some(self.inner.opts.request_timeout), cancel).await
    }

    pub async fn list_sessions(&self, req: &ListSessionsRequest, cancel: &CancellationToken) -> Result<ListSessionsResponse, AcpError> {
        self.request(method::SESSION_LIST, req, Some(self.inner.opts.request_timeout), cancel).await
    }

    /// 载入会话。回放的历史先以 `Update` 事件到达，最后才返回。
    pub async fn load_session(&self, req: &LoadSessionRequest, cancel: &CancellationToken) -> Result<LoadSessionResponse, AcpError> {
        self.request(method::SESSION_LOAD, req, Some(self.inner.opts.load_timeout), cancel).await
    }

    /// 发一轮，等它停。过程中的更新、审批、提问以事件到达。`cancel` 是硬取消（放弃这个请求）；
    /// 正常停下一轮请用 [`Self::cancel_turn`]，再等这里返回 `cancelled`。
    pub async fn prompt(&self, req: &PromptRequest, cancel: &CancellationToken) -> Result<PromptResponse, AcpError> {
        self.request(method::SESSION_PROMPT, req, self.inner.opts.prompt_timeout, cancel).await
    }

    /// 停下某个会话的这一轮：发 `session/cancel`，并把这个会话挂着的审批、提问都答成取消（规范要求）。
    pub async fn cancel_turn(&self, session_id: &str) -> Result<(), AcpError> {
        self.notify(method::SESSION_CANCEL, json!({"sessionId": session_id})).await?;
        let ids: Vec<(RequestId, IncomingKind)> = lock(&self.inner.incoming)
            .iter()
            .filter(|(_, i)| i.kind != IncomingKind::Ext && i.session_id.as_deref() == Some(session_id))
            .map(|(id, i)| (id.clone(), i.kind))
            .collect();
        for (id, kind) in ids {
            self.inner.answer(&id, kind.default_reply());
        }
        Ok(())
    }

    /// 扩展请求（方法名必须以 `_` 开头）。
    pub async fn ext_request(&self, method: &str, params: Value, cancel: &CancellationToken) -> Result<Value, AcpError> {
        if !ext::is_ext_method(method) {
            return Err(AcpError::Invalid(format!("扩展方法名要以 _ 开头：{method}")));
        }
        self.request_raw(method, params, Some(self.inner.opts.request_timeout), cancel).await
    }

    /// 扩展通知（方法名必须以 `_` 开头）。
    pub async fn ext_notify(&self, method: &str, params: Value) -> Result<(), AcpError> {
        if !ext::is_ext_method(method) {
            return Err(AcpError::Invalid(format!("扩展方法名要以 _ 开头：{method}")));
        }
        self.notify(method, params).await
    }
}

async fn reader(inner: Weak<Inner>, mut rx: mpsc::Receiver<String>, status: StreamStatus, events: mpsc::Sender<AcpEvent>) {
    while let Some(line) = rx.recv().await {
        let Some(i) = inner.upgrade() else { return };
        dispatch(&i, &inner, &line, &events).await;
    }
    let reason = status.get().map(|e| e.to_string());
    if let Some(i) = inner.upgrade() {
        i.shut(reason.clone());
    }
    let _ = events.send(AcpEvent::Closed { reason }).await;
}

/// 发给上层；没人收时，事件里的答复句柄随之丢掉，按默认值答。
async fn emit(events: &mpsc::Sender<AcpEvent>, ev: AcpEvent) {
    let _ = events.send(ev).await;
}

async fn dispatch(inner: &Arc<Inner>, weak: &Weak<Inner>, line: &str, events: &mpsc::Sender<AcpEvent>) {
    let msg = match Message::decode(line) {
        Ok(m) => m,
        Err(e) => {
            log::warn!("acp: {e}");
            inner.send_now(e.to_response());
            emit(events, AcpEvent::Malformed { method: String::new(), detail: e.to_string() }).await;
            return;
        }
    };
    match msg {
        Message::Response { id, result } => match lock(&inner.pending).remove(&id) {
            Some(tx) => {
                let _ = tx.send(result);
            }
            None => log::debug!("acp: 没人等的响应 {id}（可能已超时或取消）"),
        },
        Message::Request { id, method: m, params } => on_request(inner, weak, id, m, params.unwrap_or(Value::Null), events).await,
        Message::Notification { method: m, params } => on_notification(inner, m, params.unwrap_or(Value::Null), events).await,
    }
}

fn responder(inner: &Arc<Inner>, weak: &Weak<Inner>, id: &RequestId, kind: IncomingKind, session_id: Option<String>) -> Responder {
    lock(&inner.incoming).insert(id.clone(), Incoming { kind, session_id });
    Responder { inner: weak.clone(), id: id.clone(), kind, done: false }
}

async fn on_request(inner: &Arc<Inner>, weak: &Weak<Inner>, id: RequestId, m: String, params: Value, events: &mpsc::Sender<AcpEvent>) {
    match m.as_str() {
        method::SESSION_REQUEST_PERMISSION => match serde_json::from_value::<RequestPermissionRequest>(params) {
            Ok(request) => {
                let r = responder(inner, weak, &id, IncomingKind::Permission, Some(request.session_id.clone()));
                emit(events, AcpEvent::Permission(PermissionRequest { request, responder: r })).await;
            }
            Err(e) => bad_params(inner, id, &m, e, events).await,
        },
        method::ELICITATION_CREATE => match serde_json::from_value::<CreateElicitationRequest>(params) {
            Ok(request) => {
                let r = responder(inner, weak, &id, IncomingKind::Elicitation, request.session_id().map(str::to_string));
                emit(events, AcpEvent::Elicitation(ElicitationRequest { request, responder: r })).await;
            }
            Err(e) => bad_params(inner, id, &m, e, events).await,
        },
        _ if ext::is_ext_method(&m) => {
            let r = responder(inner, weak, &id, IncomingKind::Ext, None);
            emit(events, AcpEvent::ExtRequest(ExtRequest { method: m, params, responder: r })).await;
        }
        // fs/*、terminal/* 等：握手时声明了不支持
        _ => inner.send_now(Message::err(id, RpcError::method_not_found())),
    }
}

async fn bad_params(inner: &Arc<Inner>, id: RequestId, m: &str, e: serde_json::Error, events: &mpsc::Sender<AcpEvent>) {
    inner.send_now(Message::err(id, RpcError::invalid_params(e.to_string())));
    emit(events, AcpEvent::Malformed { method: m.into(), detail: e.to_string() }).await;
}

async fn on_notification(inner: &Arc<Inner>, m: String, params: Value, events: &mpsc::Sender<AcpEvent>) {
    match m.as_str() {
        method::SESSION_UPDATE => match serde_json::from_value::<SessionNotification>(params) {
            Ok(n) => emit(events, AcpEvent::Update(n)).await,
            Err(e) => emit(events, AcpEvent::Malformed { method: m, detail: e.to_string() }).await,
        },
        method::ELICITATION_COMPLETE => match serde_json::from_value::<CompleteElicitationNotification>(params) {
            Ok(n) => emit(events, AcpEvent::ElicitationComplete(n)).await,
            Err(e) => emit(events, AcpEvent::Malformed { method: m, detail: e.to_string() }).await,
        },
        method::CANCEL_REQUEST => {
            let Ok(n) = serde_json::from_value::<CancelRequestNotification>(params) else { return };
            let kind = lock(&inner.incoming).get(&n.request_id).map(|i| i.kind);
            if let Some(kind) = kind
                && inner.answer(&n.request_id, kind.withdrawn_reply())
            {
                emit(events, AcpEvent::RequestWithdrawn { id: n.request_id }).await;
            }
        }
        _ if ext::is_ext_method(&m) => emit(events, AcpEvent::ExtNotification { method: m, params }).await,
        _ => log::debug!("acp: 忽略不认识的通知 {m}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::content::ContentBlock;
    use crate::acp::rpc::code;
    use crate::acp::transport::{StreamStatus, TransportError, memory_pair};

    /// 测试里的「agent 那一头」：直接读写帧。
    struct Peer(AcpStream);

    impl Peer {
        async fn recv(&mut self) -> Message {
            let line = tokio::time::timeout(Duration::from_secs(5), self.0.rx.recv()).await.expect("等帧超时").expect("对端关了");
            Message::decode(&line).unwrap()
        }
        async fn send(&self, m: Message) {
            self.0.tx.send(m.encode()).await.unwrap();
        }
    }

    fn setup(opts: ClientOptions) -> (AcpConnection, mpsc::Receiver<AcpEvent>, Peer) {
        let (client, agent) = memory_pair();
        let (c, ev) = AcpConnection::start(client, opts);
        (c, ev, Peer(agent))
    }

    async fn next_event(ev: &mut mpsc::Receiver<AcpEvent>) -> AcpEvent {
        tokio::time::timeout(Duration::from_secs(5), ev.recv()).await.expect("等事件超时").expect("事件通道关了")
    }

    #[tokio::test]
    async fn request_response_and_rpc_errors() {
        let (c, _ev, mut p) = setup(ClientOptions::default());
        let cancel = CancellationToken::new();
        let task = tokio::spawn({
            let c = c.clone();
            let cancel = cancel.clone();
            async move { c.initialize(&InitializeRequest::agentsoul("0.0.0"), &cancel).await }
        });
        let Message::Request { id, method, params } = p.recv().await else { panic!() };
        assert_eq!((id.clone(), method.as_str()), (RequestId::Number(1), "initialize"));
        assert_eq!(params.unwrap()["protocolVersion"], json!(1));
        p.send(Message::ok(id, json!({"protocolVersion": 1, "agentCapabilities": {"loadSession": true}}))).await;
        assert!(task.await.unwrap().unwrap().agent_capabilities.load_session);

        // 对方回错误
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.ext_request("_x/y", json!({}), &CancellationToken::new()).await }
        });
        let Message::Request { id, .. } = p.recv().await else { panic!() };
        assert_eq!(id, RequestId::Number(2), "id 递增");
        p.send(Message::err(id, RpcError::method_not_found())).await;
        let e = task.await.unwrap().unwrap_err();
        assert!(matches!(e, AcpError::Rpc { ref error, .. } if error.code == code::METHOD_NOT_FOUND), "{e:?}");
        assert_eq!(c.pending_requests(), 0);
        assert!(matches!(c.ext_request("no-underscore", json!({}), &cancel).await, Err(AcpError::Invalid(_))));
    }

    #[tokio::test]
    async fn version_mismatch_is_reported() {
        let (c, _ev, mut p) = setup(ClientOptions::default());
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.initialize(&InitializeRequest::agentsoul("0"), &CancellationToken::new()).await }
        });
        let Message::Request { id, .. } = p.recv().await else { panic!() };
        p.send(Message::ok(id, json!({"protocolVersion": 2}))).await;
        assert_eq!(task.await.unwrap().unwrap_err(), AcpError::Version { agent: 2 });
    }

    #[tokio::test]
    async fn timeout_and_cancel_send_cancel_request() {
        let opts = ClientOptions { request_timeout: Duration::from_millis(50), ..Default::default() };
        let (c, _ev, mut p) = setup(opts);
        let cancel = CancellationToken::new();
        let r = c.new_session(&NewSessionRequest { cwd: "/".into(), mcp_servers: vec![], meta: None }, &cancel).await;
        assert_eq!(r.unwrap_err(), AcpError::Timeout { method: "session/new".into() });
        let Message::Request { id, .. } = p.recv().await else { panic!() };
        assert_eq!(p.recv().await, Message::notification("$/cancel_request", Some(json!({"requestId": id.to_value()}))));
        // 迟到的响应没人要，不出错
        p.send(Message::ok(id, json!({"sessionId": "late"}))).await;

        let task = tokio::spawn({
            let c = c.clone();
            let cancel = cancel.clone();
            async move { c.prompt(&PromptRequest { session_id: "s".into(), prompt: vec![ContentBlock::text("x")], meta: None }, &cancel).await }
        });
        let Message::Request { id, .. } = p.recv().await else { panic!() };
        cancel.cancel();
        assert_eq!(task.await.unwrap().unwrap_err(), AcpError::Cancelled { method: "session/prompt".into() });
        assert_eq!(p.recv().await, Message::notification("$/cancel_request", Some(json!({"requestId": id.to_value()}))));
        assert_eq!(c.pending_requests(), 0);
        // 已经取消的令牌：不发请求
        assert!(matches!(c.list_sessions(&ListSessionsRequest::default(), &cancel).await, Err(AcpError::Cancelled { .. })));
    }

    #[tokio::test]
    async fn permission_answer_and_default_on_drop() {
        let (_c, mut ev, mut p) = setup(ClientOptions::default());
        let perm = |id: &str, opts: Value| {
            Message::request(
                RequestId::Str(id.into()),
                "session/request_permission",
                Some(json!({"sessionId": "s1", "toolCall": {"toolCallId": "c1"}, "options": opts, "_meta": {"dev.agentsoul/level": "L3"}})),
            )
        };
        let opts = json!([{"optionId": "ok", "name": "允许一次", "kind": "allow_once"}, {"optionId": "always", "name": "总是允许", "kind": "allow_always"}]);
        p.send(perm("a1", opts.clone())).await;
        let AcpEvent::Permission(req) = next_event(&mut ev).await else { panic!() };
        assert_eq!(req.level(), Some("L3"));
        assert!(req.select("ok"));
        assert_eq!(p.recv().await, Message::ok(RequestId::Str("a1".into()), json!({"outcome": {"outcome": "selected", "optionId": "ok"}})));

        // 「总是允许」手机上不送出；句柄丢掉后按 cancelled 答
        p.send(perm("a2", opts.clone())).await;
        let AcpEvent::Permission(req) = next_event(&mut ev).await else { panic!() };
        assert!(!req.select("always"));
        assert_eq!(p.recv().await, Message::ok(RequestId::Str("a2".into()), json!({"outcome": {"outcome": "cancelled"}})));

        // 参数不对：回 -32602，并报 Malformed
        p.send(Message::request(RequestId::Number(9), "session/request_permission", Some(json!({"sessionId": "s1"})))).await;
        let Message::Response { id, result: Err(e) } = p.recv().await else { panic!() };
        assert_eq!((id, e.code), (RequestId::Number(9), code::INVALID_PARAMS));
        assert!(matches!(next_event(&mut ev).await, AcpEvent::Malformed { .. }));
    }

    #[tokio::test]
    async fn cancel_turn_answers_pending_requests_of_that_session_only() {
        let (c, mut ev, mut p) = setup(ClientOptions::default());
        let perm = |id: &str, sid: &str| {
            Message::request(
                RequestId::Str(id.into()),
                "session/request_permission",
                Some(json!({"sessionId": sid, "toolCall": {"toolCallId": "c"}, "options": [{"optionId": "ok", "name": "允许", "kind": "allow_once"}]})),
            )
        };
        p.send(perm("a1", "s1")).await;
        p.send(perm("a2", "s2")).await;
        p.send(Message::request(RequestId::Str("a3".into()), "elicitation/create", Some(json!({"sessionId": "s1", "mode": "form", "message": "?", "requestedSchema": {}})))).await;
        let AcpEvent::Permission(r1) = next_event(&mut ev).await else { panic!() };
        let AcpEvent::Permission(r2) = next_event(&mut ev).await else { panic!() };
        let AcpEvent::Elicitation(e3) = next_event(&mut ev).await else { panic!() };
        c.cancel_turn("s1").await.unwrap();
        assert_eq!(p.recv().await, Message::notification("session/cancel", Some(json!({"sessionId": "s1"}))));
        let mut answered = vec![p.recv().await, p.recv().await];
        answered.sort_by_key(|m| format!("{m:?}"));
        assert_eq!(
            answered,
            vec![
                Message::ok(RequestId::Str("a1".into()), json!({"outcome": {"outcome": "cancelled"}})),
                Message::ok(RequestId::Str("a3".into()), json!({"action": "cancel"})),
            ]
        );
        assert!(!r1.select("ok"), "已经答过，先答者生效");
        assert!(!e3.decline());
        assert!(r2.select("ok"), "别的会话不受影响");
        assert_eq!(p.recv().await, Message::ok(RequestId::Str("a2".into()), json!({"outcome": {"outcome": "selected", "optionId": "ok"}})));
    }

    #[tokio::test]
    async fn agent_withdraws_and_unsupported_requests() {
        let (_c, mut ev, mut p) = setup(ClientOptions::default());
        // fs/* 没声明支持：-32601
        p.send(Message::request(RequestId::Number(1), "fs/read_text_file", Some(json!({"sessionId": "s", "path": "/etc/passwd"})))).await;
        assert_eq!(p.recv().await, Message::err(RequestId::Number(1), RpcError::method_not_found()));
        // 扩展请求：交给上层；对方撤回 → 回 -32800，并通知界面
        p.send(Message::request(RequestId::Number(2), "_dev.agentsoul/x", Some(json!({"a": 1})))).await;
        let AcpEvent::ExtRequest(x) = next_event(&mut ev).await else { panic!() };
        assert_eq!((x.method.as_str(), &x.params), ("_dev.agentsoul/x", &json!({"a": 1})));
        p.send(Message::notification("$/cancel_request", Some(json!({"requestId": 2})))).await;
        assert_eq!(p.recv().await, Message::err(RequestId::Number(2), RpcError::cancelled()));
        assert!(matches!(next_event(&mut ev).await, AcpEvent::RequestWithdrawn { id: RequestId::Number(2) }));
        assert!(!x.respond(json!({})));
        // 扩展通知原样转交；不认识的标准通知忽略
        p.send(Message::notification("future/thing", None)).await;
        p.send(Message::notification("_dev.agentsoul/affect", Some(json!({"mood": "calm"})))).await;
        assert!(matches!(next_event(&mut ev).await, AcpEvent::ExtNotification { ref method, .. } if method == "_dev.agentsoul/affect"));
        // 坏帧：按 JSON-RPC 回 -32700
        p.0.tx.send("{oops".into()).await.unwrap();
        let Message::Response { id: RequestId::Null, result: Err(e) } = p.recv().await else { panic!() };
        assert_eq!(e.code, code::PARSE_ERROR);
        assert!(matches!(next_event(&mut ev).await, AcpEvent::Malformed { .. }));
        // 看不懂的更新不吞掉
        p.send(Message::notification("session/update", Some(json!({"sessionId": "s", "update": {"sessionUpdate": "tool_call"}})))).await;
        assert!(matches!(next_event(&mut ev).await, AcpEvent::Malformed { ref method, .. } if method == "session/update"));
    }

    #[tokio::test]
    async fn close_fails_pending_and_reports_reason() {
        let (client, agent) = memory_pair();
        let status: StreamStatus = client.status.clone();
        let (c, mut ev) = AcpConnection::start(client, ClientOptions::default());
        let mut p = Peer(agent);
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.list_sessions(&ListSessionsRequest::default(), &CancellationToken::new()).await }
        });
        p.recv().await;
        // 传输层记下断线原因后关流（真实传输里由读写线程做）
        status.set(TransportError::Io("测试断线".into()));
        drop(p);
        let e = task.await.unwrap().unwrap_err();
        assert!(matches!(e, AcpError::Closed { reason: Some(ref r) } if r.contains("测试断线")), "{e:?}");
        assert!(matches!(next_event(&mut ev).await, AcpEvent::Closed { reason: Some(ref r) } if r.contains("测试断线")));
        assert!(c.is_closed());
        assert_eq!(c.close_reason().as_deref(), Some("读写出错：测试断线"));
        assert!(matches!(c.notify("x", json!({})).await, Err(AcpError::Closed { .. })));
    }

    #[tokio::test]
    async fn dropping_connection_closes_stream() {
        let (c, _ev, mut p) = setup(ClientOptions::default());
        drop(c);
        let r = tokio::time::timeout(Duration::from_secs(5), p.0.rx.recv()).await.unwrap();
        assert_eq!(r, None, "连接全部丢掉 → 对端收到 EOF");
    }
}
