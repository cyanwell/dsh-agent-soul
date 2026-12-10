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
//! - 配置状态：新建 / 载入 / 恢复 / 设值的结果和 `config_option_update` / `current_mode_update` 推送，都在读线程里按线上
//!   顺序合进每个会话的 [`SessionConfigState`]（推送比 session/new 的结果先到也接得住，谁后到听谁的）。
//!   设值前按这份校验，绝不发列表外的值。
//! - 握手后，对方没声明的方法（list / load / resume / close）不发，报 `Unsupported`；能力字段为 null 也算没声明。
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

use super::config::{self, ConfigCategory, ConfigKind, ConfigOption, ConfigValue, SessionModeState, SetSessionConfigOptionRequest, SetSessionConfigOptionResponse};
use super::content::SessionUpdate;
use super::ext;
use super::rpc::{Message, RequestId, RpcError, code};
use super::transport::{AcpStream, StreamStatus, TransportError};
use super::types::{
    AgentCapabilities, CloseSessionRequest, EmptyResponse, ResumeSessionRequest, ResumeSessionResponse, SetSessionModeRequest,
    CancelRequestNotification, CompleteElicitationNotification, CreateElicitationRequest, InitializeRequest, InitializeResponse, ListSessionsRequest,
    ListSessionsResponse, LoadSessionRequest, LoadSessionResponse, NewSessionRequest, NewSessionResponse, PROTOCOL_VERSION, PromptRequest,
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
    /// 对方握手时没声明支持这个方法（能力字段缺或为 null），没发出去。
    Unsupported { method: String },
    /// 调用参数不对（扩展方法名不带 `_`、配置值不在列表里之类），没发出去。
    Invalid(String),
    /// 建连接时传输层出错（连不上、升级被拒、证书不对）。只有 [`super::remote::RemoteClient`] 连接 / 重连时会报。
    Transport(TransportError),
}

impl AcpError {
    /// 给上层映射错误码用。`Transport` 统一是 `ACP_CONNECT`，细分（401、404、421、TLS……）看里面的 [`TransportError`]。
    pub fn code(&self) -> &'static str {
        match self {
            AcpError::Transport(_) => "ACP_CONNECT",
            AcpError::Rpc { .. } => "ACP_RPC",
            AcpError::Timeout { .. } => "ACP_TIMEOUT",
            AcpError::Cancelled { .. } => "ACP_CANCELLED",
            AcpError::Closed { .. } => "ACP_CLOSED",
            AcpError::Decode { .. } => "ACP_DECODE",
            AcpError::Version { .. } => "ACP_VERSION",
            AcpError::Unsupported { .. } => "ACP_UNSUPPORTED",
            AcpError::Invalid(_) => "ACP_INVALID",
        }
    }

    /// 对方要求先登录（-32000）：界面单独提示「去电脑上登录这个后端」，别当成一般失败。
    pub fn is_auth_required(&self) -> bool {
        matches!(self, AcpError::Rpc { error, .. } if error.code == code::AUTH_REQUIRED)
    }
}

/// 一个会话的配置状态：最新一份配置项和模式。按线上收到的先后更新（结果和推送谁后到听谁的）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionConfigState {
    pub options: Vec<ConfigOption>,
    pub modes: Option<SessionModeState>,
}

impl SessionConfigState {
    pub fn option(&self, id: &str) -> Option<&ConfigOption> {
        self.options.iter().find(|o| o.id == id)
    }
    /// 第一个单选的思考档位项（规范：同类有多个时，排前面的优先）。
    pub fn thought_level(&self) -> Option<&ConfigOption> {
        self.options.iter().find(|o| o.is_thought_level() && matches!(o.kind, ConfigKind::Select { .. }))
    }
    /// 第一个单选的模型项。
    pub fn model(&self) -> Option<&ConfigOption> {
        self.options.iter().find(|o| o.category == Some(ConfigCategory::Model) && matches!(o.kind, ConfigKind::Select { .. }))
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
            AcpError::Unsupported { method } => write!(f, "对方没声明支持 {method}"),
            AcpError::Invalid(d) => write!(f, "参数不对：{d}"),
            AcpError::Transport(e) => write!(f, "{e}"),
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

/// 一个在等响应的请求。方法名和参数里的会话 / 模式记下来，响应到达时（在读线程里、按线上顺序）更新配置状态。
struct Pending {
    tx: oneshot::Sender<Result<Value, RpcError>>,
    method: String,
    session: Option<String>,
    mode: Option<String>,
}

struct Inner {
    tx: Mutex<Option<mpsc::Sender<String>>>,
    next_id: AtomicI64,
    pending: Mutex<HashMap<RequestId, Pending>>,
    incoming: Mutex<HashMap<RequestId, Incoming>>,
    closed: CancellationToken,
    close_reason: Mutex<Option<String>>,
    /// 握手时对方声明的能力（没握手前是 None，这时不拦）。
    agent_caps: Mutex<Option<AgentCapabilities>>,
    /// 每个会话的配置状态。推送可能比 session/new 的结果先到，所以按 sessionId 记，不要求先认识这个会话。
    configs: Mutex<HashMap<String, SessionConfigState>>,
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

    /// 结果到达时更新配置状态（在读线程里，按线上顺序）。
    fn apply_result(&self, p: &Pending, v: &Value) {
        let sid = match p.method.as_str() {
            method::SESSION_NEW => v.get("sessionId").and_then(Value::as_str).map(str::to_string),
            method::SESSION_LOAD | method::SESSION_RESUME | method::SESSION_SET_CONFIG_OPTION | method::SESSION_SET_MODE | method::SESSION_CLOSE => p.session.clone(),
            _ => None,
        };
        let Some(sid) = sid else { return };
        let mut configs = lock(&self.configs);
        if p.method == method::SESSION_CLOSE {
            configs.remove(&sid);
            return;
        }
        let st = configs.entry(sid).or_default();
        if p.method == method::SESSION_SET_MODE {
            if let (Some(mode), Some(modes)) = (&p.mode, st.modes.as_mut()) {
                modes.current_mode_id = mode.clone();
            }
            return;
        }
        // 结果里没带的就不动（可能是更早的推送给的）
        if let Some(items) = v.get("configOptions").and_then(Value::as_array) {
            st.options = items.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect();
        }
        if let Some(modes) = v.get("modes").and_then(|x| serde_json::from_value::<SessionModeState>(x.clone()).ok()) {
            st.modes = Some(modes);
        }
    }

    /// 推送到达时更新配置状态。
    fn apply_update(&self, session_id: &str, u: &SessionUpdate) {
        let mut configs = lock(&self.configs);
        match u {
            SessionUpdate::ConfigOptionUpdate(c) => configs.entry(session_id.to_string()).or_default().options = c.config_options.clone(),
            SessionUpdate::CurrentModeUpdate(c) => {
                let st = configs.entry(session_id.to_string()).or_default();
                match st.modes.as_mut() {
                    Some(m) => m.current_mode_id = c.current_mode_id.clone(),
                    None => st.modes = Some(SessionModeState { current_mode_id: c.current_mode_id.clone(), available_modes: vec![], meta: None }),
                }
            }
            _ => {}
        }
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
    /// 选一个选项。返回 false 表示没送出去：选项不存在；是「总是允许」「总是拒绝」或不认识的种类（会改电脑端的策略，
    /// 只能在电脑上点，见 [`PermissionOptionKind::allowed_on_phone`]）；或者这个请求已经答过了（回合取消、对方撤回）。
    /// 没送出去的句柄照常在 Drop 时按 cancelled 答。
    pub fn select(mut self, option_id: &str) -> bool {
        let Some(opt) = self.request.options.iter().find(|o| o.option_id == option_id) else { return false };
        if !opt.kind.allowed_on_phone() {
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
            agent_caps: Mutex::new(None),
            configs: Mutex::new(HashMap::new()),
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
        let field = |k: &str| params.get(k).and_then(Value::as_str).map(str::to_string);
        let mode = if method == method::SESSION_SET_MODE { field("modeId") } else { None };
        lock(&self.inner.pending).insert(id.clone(), Pending { tx: otx, method: method.to_string(), session: field("sessionId"), mode });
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
        *lock(&self.inner.agent_caps) = Some(r.agent_capabilities.clone());
        Ok(r)
    }

    /// 握手时对方声明的能力。
    pub fn agent_capabilities(&self) -> Option<AgentCapabilities> {
        lock(&self.inner.agent_caps).clone()
    }

    /// 某个会话最新的配置项和模式（新建 / 载入 / 恢复的结果和 `config_option_update` 推送，按线上顺序合并）。
    pub fn session_config(&self, session_id: &str) -> Option<SessionConfigState> {
        lock(&self.inner.configs).get(session_id).cloned()
    }

    /// 握手过、对方又没声明支持：不发，报 `Unsupported`（能力字段缺和 null 都算没声明）。没握手时不拦。
    fn require(&self, method: &str, declared: impl Fn(&AgentCapabilities) -> bool) -> Result<(), AcpError> {
        match lock(&self.inner.agent_caps).as_ref() {
            Some(c) if !declared(c) => Err(AcpError::Unsupported { method: method.into() }),
            _ => Ok(()),
        }
    }

    pub async fn new_session(&self, req: &NewSessionRequest, cancel: &CancellationToken) -> Result<NewSessionResponse, AcpError> {
        self.request(method::SESSION_NEW, req, Some(self.inner.opts.request_timeout), cancel).await
    }

    pub async fn list_sessions(&self, req: &ListSessionsRequest, cancel: &CancellationToken) -> Result<ListSessionsResponse, AcpError> {
        self.require(method::SESSION_LIST, |c| c.session_capabilities.list.is_some())?;
        self.request(method::SESSION_LIST, req, Some(self.inner.opts.request_timeout), cancel).await
    }

    /// 载入会话。回放的历史先以 `Update` 事件到达，最后才返回。
    pub async fn load_session(&self, req: &LoadSessionRequest, cancel: &CancellationToken) -> Result<LoadSessionResponse, AcpError> {
        self.require(method::SESSION_LOAD, |c| c.load_session)?;
        self.request(method::SESSION_LOAD, req, Some(self.inner.opts.load_timeout), cancel).await
    }

    /// 恢复会话：接着用，不回放历史。
    pub async fn resume_session(&self, req: &ResumeSessionRequest, cancel: &CancellationToken) -> Result<ResumeSessionResponse, AcpError> {
        self.require(method::SESSION_RESUME, |c| c.session_capabilities.resume.is_some())?;
        self.request(method::SESSION_RESUME, req, Some(self.inner.opts.load_timeout), cancel).await
    }

    /// 关会话：对方释放资源；这里也丢掉它的配置状态。
    pub async fn close_session(&self, session_id: &str, cancel: &CancellationToken) -> Result<(), AcpError> {
        self.require(method::SESSION_CLOSE, |c| c.session_capabilities.close.is_some())?;
        let req = CloseSessionRequest { session_id: session_id.into(), meta: None };
        let _: EmptyResponse = self.request(method::SESSION_CLOSE, &req, Some(self.inner.opts.request_timeout), cancel).await?;
        Ok(())
    }

    /// 切会话模式（旧接口）。`mode_id` 必须是对方给的 `availableModes` 里的，否则不发。
    pub async fn set_mode(&self, session_id: &str, mode_id: &str, cancel: &CancellationToken) -> Result<(), AcpError> {
        let known = self.session_config(session_id).and_then(|s| s.modes).ok_or_else(|| AcpError::Invalid(format!("会话 {session_id} 没有模式列表")))?;
        if !known.available_modes.iter().any(|m| m.id == mode_id) {
            return Err(AcpError::Invalid(format!("{mode_id} 不在会话 {session_id} 的可选模式里")));
        }
        let req = SetSessionModeRequest { session_id: session_id.into(), mode_id: mode_id.into(), meta: None };
        let _: EmptyResponse = self.request(method::SESSION_SET_MODE, &req, Some(self.inner.opts.request_timeout), cancel).await?;
        Ok(())
    }

    /// 设一个配置项。**绝不发列表外的值**：单选的值不在 `options` 里、类型对不上、不认识这个配置项，都不发、报 `Invalid`。
    /// 结果里是设完以后的整份配置，会话的配置状态随之更新。
    pub async fn set_config_option(&self, session_id: &str, config_id: &str, value: ConfigValue, cancel: &CancellationToken) -> Result<SetSessionConfigOptionResponse, AcpError> {
        let st = self.session_config(session_id).ok_or_else(|| AcpError::Invalid(format!("还不知道会话 {session_id} 的配置项")))?;
        let opt = st.option(config_id).ok_or_else(|| AcpError::Invalid(format!("会话 {session_id} 没有配置项 {config_id}")))?;
        match (&opt.kind, &value) {
            (ConfigKind::Select { options, .. }, ConfigValue::Choice(v)) if !options.contains(v) => {
                return Err(AcpError::Invalid(format!("{v} 不在配置项 {config_id} 的可选值里")));
            }
            (ConfigKind::Select { .. }, ConfigValue::Choice(_)) | (ConfigKind::Boolean { .. }, ConfigValue::Bool(_)) => {}
            _ => return Err(AcpError::Invalid(format!("配置项 {config_id} 的类型和要设的值对不上"))),
        }
        let req = SetSessionConfigOptionRequest { session_id: session_id.into(), config_id: config_id.into(), value, meta: None };
        self.request(method::SESSION_SET_CONFIG_OPTION, &req, Some(self.inner.opts.request_timeout), cancel).await
    }

    /// 设思考档位：在会话的思考档位项里挑最接近 `want` 的值（[`config::resolve_choice`]：同名、max ↔ xhigh、再往低取最近的）。
    /// 返回实际生效的值；没有档位项、挑不出来时返回 `None`，什么都不发（保持对方的当前值）。和当前值相同也不发。
    pub async fn set_thought_level(&self, session_id: &str, want: &str, cancel: &CancellationToken) -> Result<Option<String>, AcpError> {
        let Some(st) = self.session_config(session_id) else { return Ok(None) };
        let Some(opt) = st.thought_level() else { return Ok(None) };
        let ConfigKind::Select { current_value, options } = &opt.kind else { return Ok(None) };
        let Some(v) = config::resolve_choice(options, want) else { return Ok(None) };
        if &v != current_value {
            self.set_config_option(session_id, &opt.id, ConfigValue::Choice(v.clone()), cancel).await?;
        }
        Ok(Some(v))
    }

    /// 设模型：只认列表里同名的值（不分大小写），没有就返回 `None`、不发。
    pub async fn set_model(&self, session_id: &str, want: &str, cancel: &CancellationToken) -> Result<Option<String>, AcpError> {
        let Some(st) = self.session_config(session_id) else { return Ok(None) };
        let Some(opt) = st.model() else { return Ok(None) };
        let ConfigKind::Select { current_value, options } = &opt.kind else { return Ok(None) };
        let w = want.trim().to_lowercase();
        let Some(v) = options.choices().iter().find(|c| c.value.to_lowercase() == w).map(|c| c.value.clone()) else { return Ok(None) };
        if &v != current_value {
            self.set_config_option(session_id, &opt.id, ConfigValue::Choice(v.clone()), cancel).await?;
        }
        Ok(Some(v))
    }

    /// 先设模型、再设思考档位：换了模型，可选的档位常常跟着变，所以档位按换完以后的那份配置挑（照电脑端插件的顺序）。
    pub async fn set_model_and_level(
        &self,
        session_id: &str,
        model: Option<&str>,
        level: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<(Option<String>, Option<String>), AcpError> {
        let m = match model {
            Some(m) => self.set_model(session_id, m, cancel).await?,
            None => None,
        };
        let l = match level {
            Some(l) => self.set_thought_level(session_id, l, cancel).await?,
            None => None,
        };
        Ok((m, l))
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
        Message::Response { id, result } => {
            let pending = lock(&inner.pending).remove(&id);
            match pending {
                Some(p) => {
                    // 先记配置状态（按线上顺序），再交给等的人：它拿到结果时状态已经是新的
                    if let Ok(v) = &result {
                        inner.apply_result(&p, v);
                    }
                    let _ = p.tx.send(result);
                }
                None => log::debug!("acp: 没人等的响应 {id}（可能已超时或取消）"),
            }
        }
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
            Ok(n) => {
                inner.apply_update(&n.session_id, &n.update);
                emit(events, AcpEvent::Update(n)).await
            }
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

    /// 一份配置：思考档位（给定可选值和当前值）、模型（m1 / M2）、一个开关。
    fn cfg(levels: &[&str], level: &str, model: &str) -> Value {
        json!([
            {"id": "effort", "name": "思考", "category": "thought_level", "type": "select", "currentValue": level,
             "options": levels.iter().map(|v| json!({"value": v, "name": v})).collect::<Vec<_>>()},
            {"id": "model", "name": "模型", "category": "model", "type": "select", "currentValue": model,
             "options": [{"value": "m1", "name": "一"}, {"value": "M2", "name": "二"}]},
            {"id": "brave", "name": "大胆", "type": "boolean", "currentValue": false}
        ])
    }

    fn level_of(c: &AcpConnection, sid: &str) -> Option<String> {
        c.session_config(sid)?.thought_level()?.current_choice().map(str::to_string)
    }

    #[tokio::test]
    async fn config_state_follows_wire_order_and_never_sends_values_outside_list() {
        let (c, mut ev, mut p) = setup(ClientOptions::default());
        let cancel = CancellationToken::new();
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.new_session(&NewSessionRequest { cwd: "/".into(), mcp_servers: vec![], meta: None }, &CancellationToken::new()).await }
        });
        let Message::Request { id, .. } = p.recv().await else { panic!() };
        // 推送比结果先到（这时客户端还不知道 s1）：照样记下；随后到的结果更新，按线上顺序以它为准
        p.send(Message::notification("session/update", Some(json!({"sessionId": "s1", "update": {"sessionUpdate": "config_option_update", "configOptions": cfg(&["low", "high"], "low", "m1")}})))).await;
        p.send(Message::ok(id, json!({"sessionId": "s1", "configOptions": cfg(&["low", "medium", "high"], "medium", "m1")}))).await;
        assert_eq!(task.await.unwrap().unwrap().config_options.unwrap().len(), 3);
        assert!(matches!(next_event(&mut ev).await, AcpEvent::Update(_)));
        assert_eq!(level_of(&c, "s1").as_deref(), Some("medium"), "结果后到，听结果的");
        // 结果之后的推送（比如对方马上推一份原始配置）：再覆盖
        p.send(Message::notification("session/update", Some(json!({"sessionId": "s1", "update": {"sessionUpdate": "config_option_update", "configOptions": cfg(&["low", "high", "xhigh"], "high", "m1")}})))).await;
        assert!(matches!(next_event(&mut ev).await, AcpEvent::Update(_)));
        assert_eq!(level_of(&c, "s1").as_deref(), Some("high"));

        // 设档位：max 不在列表里，用 xhigh 替补；对方回整份配置，状态跟着更新
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.set_thought_level("s1", "max", &CancellationToken::new()).await }
        });
        let Message::Request { id, method, params } = p.recv().await else { panic!() };
        assert_eq!((method.as_str(), params.unwrap()), ("session/set_config_option", json!({"sessionId": "s1", "configId": "effort", "value": "xhigh"})));
        p.send(Message::ok(id, json!({"configOptions": cfg(&["low", "high", "xhigh"], "xhigh", "m1")}))).await;
        assert_eq!(task.await.unwrap().unwrap().as_deref(), Some("xhigh"));
        assert_eq!(level_of(&c, "s1").as_deref(), Some("xhigh"));

        // 下面这些都不发：和当前值相同、挑不出来、列表外的值、类型不对、不认识的项或会话
        assert_eq!(c.set_thought_level("s1", "xhigh", &cancel).await.unwrap().as_deref(), Some("xhigh"));
        assert_eq!(c.set_thought_level("s1", "banana", &cancel).await.unwrap(), None);
        for (sid, id, v) in [
            ("s1", "effort", ConfigValue::Choice("max".into())),
            ("s1", "effort", ConfigValue::Bool(true)),
            ("s1", "brave", ConfigValue::Choice("on".into())),
            ("s1", "nope", ConfigValue::Choice("x".into())),
            ("s404", "effort", ConfigValue::Choice("low".into())),
        ] {
            assert!(matches!(c.set_config_option(sid, id, v, &cancel).await, Err(AcpError::Invalid(_))), "{sid}/{id}");
        }
        assert!(p.0.rx.try_recv().is_err(), "上面那些一帧都没发");

        // 开关：带 type: boolean
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.set_config_option("s1", "brave", ConfigValue::Bool(true), &CancellationToken::new()).await }
        });
        let Message::Request { id, params, .. } = p.recv().await else { panic!() };
        assert_eq!(params.unwrap(), json!({"sessionId": "s1", "configId": "brave", "type": "boolean", "value": true}));
        p.send(Message::ok(id, json!({"configOptions": cfg(&["low", "high", "xhigh"], "xhigh", "m1")}))).await;
        task.await.unwrap().unwrap();

        // 先设模型、再按新配置设档位：模型同名不分大小写；换完模型档位只剩 low / high，max 退到 high
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.set_model_and_level("s1", Some("m2"), Some("max"), &CancellationToken::new()).await }
        });
        let Message::Request { id, params, .. } = p.recv().await else { panic!() };
        assert_eq!(params.unwrap()["value"], json!("M2"));
        p.send(Message::ok(id, json!({"configOptions": cfg(&["low", "high"], "low", "M2")}))).await;
        let Message::Request { id, params, .. } = p.recv().await else { panic!() };
        assert_eq!(params.unwrap()["value"], json!("high"), "档位按换完模型以后的那份挑");
        p.send(Message::ok(id, json!({"configOptions": cfg(&["low", "high"], "high", "M2")}))).await;
        assert_eq!(task.await.unwrap().unwrap(), (Some("M2".into()), Some("high".into())));
        assert_eq!(c.set_model("s1", "m3", &cancel).await.unwrap(), None, "列表里没有的模型不发");

        // 关会话：丢掉它的配置状态（没握手时不按能力拦）
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.close_session("s1", &CancellationToken::new()).await }
        });
        let Message::Request { id, method, .. } = p.recv().await else { panic!() };
        assert_eq!(method, "session/close");
        p.send(Message::ok(id, json!({}))).await;
        task.await.unwrap().unwrap();
        assert!(c.session_config("s1").is_none());
    }

    #[tokio::test]
    async fn modes_capability_gates_and_auth_hint() {
        let (c, mut ev, mut p) = setup(ClientOptions::default());
        let cancel = CancellationToken::new();
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.initialize(&InitializeRequest::agentsoul("0"), &CancellationToken::new()).await }
        });
        let Message::Request { id, .. } = p.recv().await else { panic!() };
        // list 给了 null、close 没给、loadSession false：都算没声明；resume 声明了
        p.send(Message::ok(id, json!({"protocolVersion": 1, "agentCapabilities": {"loadSession": false, "sessionCapabilities": {"list": null, "resume": {}}}}))).await;
        task.await.unwrap().unwrap();
        assert!(c.agent_capabilities().unwrap().session_capabilities.resume.is_some());
        let load = LoadSessionRequest { session_id: "s9".into(), cwd: "/".into(), mcp_servers: vec![], meta: None };
        assert_eq!(c.list_sessions(&ListSessionsRequest::default(), &cancel).await.unwrap_err().code(), "ACP_UNSUPPORTED");
        assert_eq!(c.load_session(&load, &cancel).await.unwrap_err().code(), "ACP_UNSUPPORTED");
        assert_eq!(c.close_session("s9", &cancel).await.unwrap_err().code(), "ACP_UNSUPPORTED");
        assert!(p.0.rx.try_recv().is_err(), "没声明的一帧都没发");

        // resume：发出去；结果里的模式记下
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.resume_session(&ResumeSessionRequest { session_id: "s9".into(), cwd: "/".into(), mcp_servers: vec![], meta: None }, &CancellationToken::new()).await }
        });
        let Message::Request { id, method, params } = p.recv().await else { panic!() };
        assert_eq!((method.as_str(), params.unwrap()), ("session/resume", json!({"sessionId": "s9", "cwd": "/", "mcpServers": []})));
        p.send(Message::ok(id, json!({"modes": {"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "先问"}, {"id": "code", "name": "直接改"}]}}))).await;
        task.await.unwrap().unwrap();
        // 列表外的模式不发
        assert!(matches!(c.set_mode("s9", "yolo", &cancel).await, Err(AcpError::Invalid(_))));
        assert!(matches!(c.set_mode("s-unknown", "ask", &cancel).await, Err(AcpError::Invalid(_))));
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.set_mode("s9", "code", &CancellationToken::new()).await }
        });
        let Message::Request { id, params, .. } = p.recv().await else { panic!() };
        assert_eq!(params.unwrap(), json!({"sessionId": "s9", "modeId": "code"}));
        p.send(Message::ok(id, json!({}))).await;
        task.await.unwrap().unwrap();
        assert_eq!(c.session_config("s9").unwrap().modes.unwrap().current_mode_id, "code");
        // 对方推 current_mode_update
        p.send(Message::notification("session/update", Some(json!({"sessionId": "s9", "update": {"sessionUpdate": "current_mode_update", "currentModeId": "ask"}})))).await;
        assert!(matches!(next_event(&mut ev).await, AcpEvent::Update(_)));
        assert_eq!(c.session_config("s9").unwrap().modes.unwrap().current_mode_id, "ask");

        // -32000：要登录，单独认出来
        let task = tokio::spawn({
            let c = c.clone();
            async move { c.ext_request("_x/y", json!({}), &CancellationToken::new()).await }
        });
        let Message::Request { id, .. } = p.recv().await else { panic!() };
        p.send(Message::err(id, RpcError::new(code::AUTH_REQUIRED, "Authentication required"))).await;
        let e = task.await.unwrap().unwrap_err();
        assert!(e.is_auth_required(), "{e:?}");
        assert!(!AcpError::Timeout { method: "x".into() }.is_auth_required());
    }

    #[tokio::test]
    async fn dropping_connection_closes_stream() {
        let (c, _ev, mut p) = setup(ClientOptions::default());
        drop(c);
        let r = tokio::time::timeout(Duration::from_secs(5), p.0.rx.recv()).await.unwrap();
        assert_eq!(r, None, "连接全部丢掉 → 对端收到 EOF");
    }
}
