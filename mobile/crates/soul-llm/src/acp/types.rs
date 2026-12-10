//! 方法的参数和结果：握手、会话（新建 / 列表 / 载入）、回合、取消、审批、提问。
//!
//! 字段照 schema v1（`schema/v1/schema.json`），只收这一期用到的子集；没收的可选字段收到时忽略。
//! 我们（客户端）发出去的东西只填规范定义过的字段，自家信息一律放 `_meta`（带 `dev.agentsoul/` 前缀）。

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use super::config::{ConfigOption, SessionModeState};
use super::content::{ContentBlock, SessionUpdate, ToolCallUpdate};
use super::de::{Meta, lenient, lenient_opt_vec, lenient_vec, str_enum, tag_of, tagged};
use super::rpc::RequestId;

/// ACP 稳定版的协议版本。只在破坏性变化时加 1。
pub const PROTOCOL_VERSION: u16 = 1;

/// 方法名（`schema/v1/meta.json`）。
pub mod method {
    // 客户端 → agent
    pub const INITIALIZE: &str = "initialize";
    pub const SESSION_NEW: &str = "session/new";
    pub const SESSION_LOAD: &str = "session/load";
    pub const SESSION_LIST: &str = "session/list";
    pub const SESSION_PROMPT: &str = "session/prompt";
    /// 恢复会话：不回放历史（agent 要声明 `sessionCapabilities.resume`）。
    pub const SESSION_RESUME: &str = "session/resume";
    /// 关会话（agent 要声明 `sessionCapabilities.close`）。
    pub const SESSION_CLOSE: &str = "session/close";
    pub const SESSION_SET_MODE: &str = "session/set_mode";
    pub const SESSION_SET_CONFIG_OPTION: &str = "session/set_config_option";
    /// 通知。
    pub const SESSION_CANCEL: &str = "session/cancel";
    // agent → 客户端
    /// 通知。
    pub const SESSION_UPDATE: &str = "session/update";
    pub const SESSION_REQUEST_PERMISSION: &str = "session/request_permission";
    pub const ELICITATION_CREATE: &str = "elicitation/create";
    /// 通知：URL 模式的提问在别处完成了。
    pub const ELICITATION_COMPLETE: &str = "elicitation/complete";
    // 双向
    /// 通知：取消对方的某个请求。
    pub const CANCEL_REQUEST: &str = "$/cancel_request";
}

/// 空的能力对象（`{}`，只可能带 `_meta`）。出现即表示支持。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EmptyCapability {
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Implementation {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub title: Option<String>,
    pub version: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— initialize ——

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSystemCapabilities {
    #[serde(default, deserialize_with = "lenient")]
    pub read_text_file: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub write_text_file: bool,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub form: Option<EmptyCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub url: Option<EmptyCapability>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 配置项能力：`select` 默认支持，`boolean` 要声明。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOptionsCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub boolean: Option<EmptyCapability>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 客户端的会话能力。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSessionCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub config_options: Option<ConfigOptionsCapabilities>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 客户端能力。手机端不开文件系统和终端（只开会话面，见调研报告 §6 的审批规则）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCapabilities {
    #[serde(default, deserialize_with = "lenient")]
    pub fs: FileSystemCapabilities,
    #[serde(default, deserialize_with = "lenient")]
    pub terminal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub session: Option<ClientSessionCapabilities>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub elicitation: Option<ElicitationCapabilities>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeRequest {
    pub protocol_version: u16,
    #[serde(default, deserialize_with = "lenient")]
    pub client_capabilities: ClientCapabilities,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub client_info: Option<Implementation>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

impl InitializeRequest {
    /// 手机端的标准握手：v1，不开 fs / terminal，支持表单式提问，配置项单选和开关都支持。
    pub fn agentsoul(client_version: &str) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            client_capabilities: ClientCapabilities {
                session: Some(ClientSessionCapabilities {
                    config_options: Some(ConfigOptionsCapabilities { boolean: Some(EmptyCapability::default()), meta: None }),
                    meta: None,
                }),
                elicitation: Some(ElicitationCapabilities { form: Some(EmptyCapability::default()), ..Default::default() }),
                ..Default::default()
            },
            client_info: Some(Implementation { name: "agentsoul-mobile".into(), title: Some("AgentSoul 手机端".into()), version: client_version.into(), meta: None }),
            meta: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptCapabilities {
    #[serde(default, deserialize_with = "lenient")]
    pub image: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub audio: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub embedded_context: bool,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpCapabilities {
    #[serde(default, deserialize_with = "lenient")]
    pub http: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub sse: bool,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub list: Option<EmptyCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub resume: Option<EmptyCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub close: Option<EmptyCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub delete: Option<EmptyCapability>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCapabilities {
    #[serde(default, deserialize_with = "lenient")]
    pub load_session: bool,
    #[serde(default, deserialize_with = "lenient")]
    pub prompt_capabilities: PromptCapabilities,
    #[serde(default, deserialize_with = "lenient")]
    pub mcp_capabilities: McpCapabilities,
    #[serde(default, deserialize_with = "lenient")]
    pub session_capabilities: SessionCapabilities,
    /// 自家扩展的能力声明在这里：`_meta["dev.agentsoul/ext"]`（见 [`super::ext`]）。
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResponse {
    pub protocol_version: u16,
    #[serde(default, deserialize_with = "lenient")]
    pub agent_capabilities: AgentCapabilities,
    /// 这一期不做 `authenticate`，鉴权方法原样保留给上层看。
    #[serde(default, deserialize_with = "lenient_vec")]
    pub auth_methods: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub agent_info: Option<Implementation>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— 会话 ——

/// 新建会话。`mcpServers` 是必填字段，手机端不往电脑上的 agent 塞 MCP 服务，一律给空数组。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionRequest {
    pub cwd: String,
    #[serde(default)]
    pub mcp_servers: Vec<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionResponse {
    pub session_id: String,
    /// 会话模式（旧接口）。
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub modes: Option<SessionModeState>,
    /// 配置项（模型、思考档位……）。连接会按会话记下，见 `AcpConnection::session_config`。
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_opt_vec")]
    pub config_options: Option<Vec<ConfigOption>>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 载入会话：agent 先用 `session/update` 把历史整个回放一遍，再回结果。
/// 只要某一帧之后的：`_meta["dev.agentsoul/afterSeq"]`（自家扩展，第三方 agent 会忽略、照样全量回放）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadSessionRequest {
    pub session_id: String,
    pub cwd: String,
    #[serde(default)]
    pub mcp_servers: Vec<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadSessionResponse {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub modes: Option<SessionModeState>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_opt_vec")]
    pub config_options: Option<Vec<ConfigOption>>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 恢复会话：和载入不同，**不回放历史**（v2 的做法；断线补拉配合 `_meta["dev.agentsoul/afterSeq"]` 用 load）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeSessionRequest {
    pub session_id: String,
    pub cwd: String,
    /// 可选字段；照新建会话的写法给空数组，兼容把它当必填的 agent。
    #[serde(default)]
    pub mcp_servers: Vec<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 恢复会话的结果，形状同 [`LoadSessionResponse`]。
pub type ResumeSessionResponse = LoadSessionResponse;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseSessionRequest {
    pub session_id: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 只带 `_meta` 的空结果（close、set_mode）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EmptyResponse {
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 切会话模式。`modeId` 必须是 `availableModes` 里的。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSessionModeRequest {
    pub session_id: String,
    pub mode_id: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSessionsRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// 上一页给的 `nextCursor`，不透明。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub session_id: String,
    pub cwd: String,
    #[serde(default, deserialize_with = "lenient")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub updated_at: Option<String>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSessionsResponse {
    #[serde(default, deserialize_with = "lenient_vec")]
    pub sessions: Vec<SessionInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub next_cursor: Option<String>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— 回合 ——

/// 发一轮。去重用 `_meta["dev.agentsoul/requestId"]`（v1 没有 v2 的 `idempotencyKey`）：结果不明时绝不自动重发。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptRequest {
    pub session_id: String,
    pub prompt: Vec<ContentBlock>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

str_enum!(
    /// 回合为什么停。
    StopReason {
        EndTurn = "end_turn",
        MaxTokens = "max_tokens",
        MaxTurnRequests = "max_turn_requests",
        Refusal = "refusal",
        Cancelled = "cancelled",
    }
);

/// 回合结果。`stopReason` 是必填字段，但有的后端不回（电脑端插件也照这样容忍），缺了用 [`Self::stop`] 按正常结束处理。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptResponse {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub stop_reason: Option<StopReason>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

impl PromptResponse {
    /// 为什么停；对方没给就当正常结束（`end_turn`）。
    pub fn stop(&self) -> StopReason {
        self.stop_reason.clone().unwrap_or(StopReason::EndTurn)
    }
}

/// `session/cancel`（通知）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelNotification {
    pub session_id: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// `$/cancel_request`（通知）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelRequestNotification {
    pub request_id: RequestId,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// `session/update`（通知）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNotification {
    pub session_id: String,
    pub update: SessionUpdate,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— 审批 ——

str_enum!(PermissionOptionKind { AllowOnce = "allow_once", AllowAlways = "allow_always", RejectOnce = "reject_once", RejectAlways = "reject_always" });

impl PermissionOptionKind {
    /// 手机上只给「允许一次 / 拒绝一次」：「总是允许」「总是拒绝」都会改电脑端的策略，只能在电脑上点，
    /// 手机既不发送也不拿来代选（调研报告 §6 规则 1，UI-CONTRACT §1.18 E）。
    pub fn allowed_on_phone(&self) -> bool {
        matches!(self, PermissionOptionKind::AllowOnce | PermissionOptionKind::RejectOnce)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: PermissionOptionKind,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// `session/request_permission` 的参数。能力等级在 `_meta["dev.agentsoul/level"]`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionRequest {
    pub session_id: String,
    pub tool_call: ToolCallUpdate,
    pub options: Vec<PermissionOption>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 审批结果（判别字段 `outcome`）。
#[derive(Debug, Clone, PartialEq)]
pub enum RequestPermissionOutcome {
    /// 回合被取消（客户端发 `session/cancel` 时必须把挂着的审批都答成这个）。
    Cancelled,
    Selected { option_id: String, meta: Option<Meta> },
    Other { kind: String, raw: Value },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SelectedBody {
    option_id: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    meta: Option<Meta>,
}

impl Serialize for RequestPermissionOutcome {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = match self {
            RequestPermissionOutcome::Cancelled => tagged("outcome", "cancelled", &Map::new()),
            RequestPermissionOutcome::Selected { option_id, meta } => tagged("outcome", "selected", &SelectedBody { option_id: option_id.clone(), meta: meta.clone() }),
            RequestPermissionOutcome::Other { raw, .. } => Ok(raw.clone()),
        }
        .map_err(S::Error::custom)?;
        v.serialize(s)
    }
}

impl<'de> Deserialize<'de> for RequestPermissionOutcome {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let kind = tag_of(&v, "outcome").ok_or_else(|| D::Error::custom("审批结果缺 outcome"))?.to_string();
        Ok(match kind.as_str() {
            "cancelled" => RequestPermissionOutcome::Cancelled,
            "selected" => {
                let b: SelectedBody = serde_json::from_value(v).map_err(D::Error::custom)?;
                RequestPermissionOutcome::Selected { option_id: b.option_id, meta: b.meta }
            }
            _ => RequestPermissionOutcome::Other { kind, raw: v },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionResponse {
    pub outcome: RequestPermissionOutcome,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— 提问（elicitation） ——

/// 提问挂在哪：某个会话（可再细到某次工具调用），或者某个请求。
#[derive(Debug, Clone, PartialEq)]
pub enum ElicitationScope {
    Session { session_id: String, tool_call_id: Option<String> },
    Request { request_id: RequestId },
}

/// 提问的形式。
#[derive(Debug, Clone, PartialEq)]
pub enum ElicitationMode {
    /// 表单：`requestedSchema` 是受限的 JSON Schema（平铺的字符串 / 数字 / 布尔 / 多选），原样交给界面画表单。
    Form { requested_schema: Value },
    /// 打开一个网址，在别处完成；完成后 agent 发 `elicitation/complete`。
    Url { elicitation_id: String, url: String },
    Other { mode: String },
}

/// `elicitation/create` 的参数。字段平铺在一个对象里，这里拆成形式和归属两块；`raw` 保留原文。
#[derive(Debug, Clone, PartialEq)]
pub struct CreateElicitationRequest {
    pub message: String,
    pub mode: ElicitationMode,
    pub scope: Option<ElicitationScope>,
    pub meta: Option<Meta>,
    pub raw: Value,
}

impl CreateElicitationRequest {
    pub fn session_id(&self) -> Option<&str> {
        match &self.scope {
            Some(ElicitationScope::Session { session_id, .. }) => Some(session_id),
            _ => None,
        }
    }
}

impl Serialize for CreateElicitationRequest {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.raw.serialize(s)
    }
}

impl<'de> Deserialize<'de> for CreateElicitationRequest {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        let message = raw.get("message").and_then(Value::as_str).ok_or_else(|| D::Error::custom("提问缺 message"))?.to_string();
        let mode_name = tag_of(&raw, "mode").ok_or_else(|| D::Error::custom("提问缺 mode"))?.to_string();
        let mode = match mode_name.as_str() {
            "form" => ElicitationMode::Form { requested_schema: raw.get("requestedSchema").cloned().ok_or_else(|| D::Error::custom("表单提问缺 requestedSchema"))? },
            "url" => ElicitationMode::Url {
                elicitation_id: raw.get("elicitationId").and_then(Value::as_str).ok_or_else(|| D::Error::custom("网址提问缺 elicitationId"))?.to_string(),
                url: raw.get("url").and_then(Value::as_str).ok_or_else(|| D::Error::custom("网址提问缺 url"))?.to_string(),
            },
            _ => ElicitationMode::Other { mode: mode_name },
        };
        let scope = match (raw.get("sessionId").and_then(Value::as_str), raw.get("requestId")) {
            (Some(sid), _) => Some(ElicitationScope::Session { session_id: sid.to_string(), tool_call_id: raw.get("toolCallId").and_then(Value::as_str).map(str::to_string) }),
            (None, Some(rid)) => RequestId::from_value(rid).map(|request_id| ElicitationScope::Request { request_id }),
            (None, None) => None,
        };
        let meta = raw.get("_meta").and_then(Value::as_object).cloned();
        Ok(Self { message, mode, scope, meta, raw })
    }
}

/// 提问的回答（判别字段 `action`）。
#[derive(Debug, Clone, PartialEq)]
pub enum ElicitationAction {
    /// 表单的值：字符串 / 整数 / 小数 / 布尔 / 字符串数组。
    Accept { content: Option<Map<String, Value>> },
    Decline,
    Cancel,
    Other { action: String, raw: Value },
}

#[derive(Debug, Clone, PartialEq)]
pub struct CreateElicitationResponse {
    pub action: ElicitationAction,
    pub meta: Option<Meta>,
}

impl Serialize for CreateElicitationResponse {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = match &self.action {
            ElicitationAction::Other { raw: Value::Object(o), .. } => o.clone(),
            _ => Map::new(),
        };
        let action = match &self.action {
            ElicitationAction::Accept { content } => {
                if let Some(c) = content {
                    m.insert("content".into(), Value::Object(c.clone()));
                }
                "accept"
            }
            ElicitationAction::Decline => "decline",
            ElicitationAction::Cancel => "cancel",
            ElicitationAction::Other { action, .. } => action,
        };
        m.insert("action".into(), Value::String(action.to_string()));
        if let Some(meta) = &self.meta {
            m.insert("_meta".into(), Value::Object(meta.clone()));
        }
        Value::Object(m).serialize(s)
    }
}

impl<'de> Deserialize<'de> for CreateElicitationResponse {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let action = tag_of(&v, "action").ok_or_else(|| D::Error::custom("回答缺 action"))?.to_string();
        let meta = v.get("_meta").and_then(Value::as_object).cloned();
        let action = match action.as_str() {
            "accept" => ElicitationAction::Accept { content: v.get("content").and_then(Value::as_object).cloned() },
            "decline" => ElicitationAction::Decline,
            "cancel" => ElicitationAction::Cancel,
            _ => ElicitationAction::Other { action, raw: v },
        };
        Ok(Self { action, meta })
    }
}

/// `elicitation/complete`（通知）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteElicitationNotification {
    pub elicitation_id: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn initialize_shape_matches_spec() {
        let v = serde_json::to_value(InitializeRequest::agentsoul("0.3.0")).unwrap();
        assert_eq!(
            v,
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false,
                    "session": {"configOptions": {"boolean": {}}}, "elicitation": {"form": {}}
                },
                "clientInfo": {"name": "agentsoul-mobile", "title": "AgentSoul 手机端", "version": "0.3.0"}
            })
        );
        // agent 回的能力：缺的取默认，类型不对也不让整条失败
        let r: InitializeResponse = serde_json::from_value(json!({
            "protocolVersion": 1,
            "agentCapabilities": {"loadSession": true, "promptCapabilities": "bad", "sessionCapabilities": {"list": {}}, "_meta": {"dev.agentsoul/ext": {"version": 1}}},
            "authMethods": [{"id": "x", "name": "y"}, 3]
        }))
        .unwrap();
        assert!(r.agent_capabilities.load_session && r.agent_capabilities.session_capabilities.list.is_some());
        assert_eq!(r.agent_capabilities.prompt_capabilities, PromptCapabilities::default());
        assert_eq!(r.auth_methods.len(), 2, "鉴权方法原样保留（不按类型过滤）");
        let r: InitializeResponse = serde_json::from_value(json!({"protocolVersion": 1})).unwrap();
        assert!(!r.agent_capabilities.load_session);
    }

    #[test]
    fn session_requests_serialize_required_fields() {
        assert_eq!(
            serde_json::to_value(NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }).unwrap(),
            json!({"cwd": "/soul", "mcpServers": []})
        );
        assert_eq!(serde_json::to_value(ListSessionsRequest::default()).unwrap(), json!({}));
        let l: ListSessionsResponse = serde_json::from_value(json!({
            "sessions": [{"sessionId": "s1", "cwd": "/", "title": null, "updatedAt": "2026-12-10T00:00:00Z"}, {"cwd": "缺 id"}],
            "nextCursor": "page:2"
        }))
        .unwrap();
        assert_eq!(l.sessions.len(), 1);
        assert_eq!(l.next_cursor.as_deref(), Some("page:2"));
        let p = PromptRequest { session_id: "s1".into(), prompt: vec![ContentBlock::text("你好")], meta: None };
        assert_eq!(serde_json::to_value(&p).unwrap(), json!({"sessionId": "s1", "prompt": [{"type": "text", "text": "你好"}]}));
        let r: PromptResponse = serde_json::from_value(json!({"stopReason": "paused_for_review"})).unwrap();
        assert_eq!(r.stop(), StopReason::Unknown("paused_for_review".into()));
        // 有的后端不回 stopReason：按正常结束处理，不让整条结果失败
        for v in [json!({}), json!({"stopReason": null}), json!({"stopReason": 3})] {
            let r: PromptResponse = serde_json::from_value(v.clone()).unwrap();
            assert_eq!((r.stop_reason.clone(), r.stop()), (None, StopReason::EndTurn), "{v}");
        }
        // 新建会话的结果：模式和配置项都解析出来，坏的配置项跳过
        let n: NewSessionResponse = serde_json::from_value(json!({
            "sessionId": "s1",
            "modes": {"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "先问"}, {"id": "code", "name": "直接改"}]},
            "configOptions": [{"id": "effort", "name": "思考", "category": "thought_level", "type": "select", "currentValue": "high",
                               "options": [{"value": "low", "name": "低"}, {"value": "high", "name": "高"}]}, {"oops": 1}]
        }))
        .unwrap();
        assert_eq!(n.modes.unwrap().available_modes.len(), 2);
        assert_eq!(n.config_options.unwrap().len(), 1);
    }

    #[test]
    fn resume_close_and_mode_requests() {
        let r = ResumeSessionRequest { session_id: "s".into(), cwd: "/soul".into(), mcp_servers: vec![], meta: None };
        assert_eq!(serde_json::to_value(&r).unwrap(), json!({"sessionId": "s", "cwd": "/soul", "mcpServers": []}));
        assert_eq!(serde_json::to_value(CloseSessionRequest { session_id: "s".into(), meta: None }).unwrap(), json!({"sessionId": "s"}));
        let m = SetSessionModeRequest { session_id: "s".into(), mode_id: "ask".into(), meta: None };
        assert_eq!(serde_json::to_value(&m).unwrap(), json!({"sessionId": "s", "modeId": "ask"}));
        let e: EmptyResponse = serde_json::from_value(json!({})).unwrap();
        assert_eq!(e, EmptyResponse::default());
        let r: ResumeSessionResponse = serde_json::from_value(json!({"configOptions": null})).unwrap();
        assert_eq!(r.config_options, None);
    }

    #[test]
    fn permission_round_trip() {
        let req: RequestPermissionRequest = serde_json::from_value(json!({
            "sessionId": "s1",
            "toolCall": {"toolCallId": "c1", "title": "读账本", "kind": "read", "status": "pending"},
            "options": [{"optionId": "allow", "name": "允许一次", "kind": "allow_once"}, {"optionId": "always", "name": "总是允许", "kind": "allow_always"},
                        {"optionId": "never", "name": "总是拒绝", "kind": "reject_always"}],
            "_meta": {"dev.agentsoul/level": "L1"}
        }))
        .unwrap();
        assert_eq!(req.options.iter().filter(|o| o.kind.allowed_on_phone()).count(), 1, "总是允许、总是拒绝只能在电脑上点");
        let sel = RequestPermissionResponse { outcome: RequestPermissionOutcome::Selected { option_id: "allow".into(), meta: None }, meta: None };
        assert_eq!(serde_json::to_value(&sel).unwrap(), json!({"outcome": {"outcome": "selected", "optionId": "allow"}}));
        let can = RequestPermissionResponse { outcome: RequestPermissionOutcome::Cancelled, meta: None };
        assert_eq!(serde_json::to_value(&can).unwrap(), json!({"outcome": {"outcome": "cancelled"}}));
        let back: RequestPermissionResponse = serde_json::from_value(json!({"outcome": {"outcome": "selected", "optionId": "x"}})).unwrap();
        assert!(matches!(back.outcome, RequestPermissionOutcome::Selected { ref option_id, .. } if option_id == "x"));
    }

    #[test]
    fn elicitation_parses_flattened_fields() {
        let raw = json!({
            "sessionId": "s1", "mode": "form", "message": "想叫你什么？",
            "requestedSchema": {"type": "object", "properties": {"name": {"type": "string", "title": "称呼"}}, "required": ["name"]}
        });
        let e: CreateElicitationRequest = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(e.session_id(), Some("s1"));
        assert!(matches!(e.mode, ElicitationMode::Form { .. }));
        assert_eq!(serde_json::to_value(&e).unwrap(), raw, "原样保留");
        let u: CreateElicitationRequest = serde_json::from_value(json!({"requestId": 4, "mode": "url", "message": "登录", "elicitationId": "e1", "url": "https://example.com"})).unwrap();
        assert_eq!(u.scope, Some(ElicitationScope::Request { request_id: RequestId::Number(4) }));
        assert!(serde_json::from_value::<CreateElicitationRequest>(json!({"mode": "form", "message": "缺表单"})).is_err());

        let mut c = Map::new();
        c.insert("name".into(), json!("小墨"));
        let a = CreateElicitationResponse { action: ElicitationAction::Accept { content: Some(c) }, meta: None };
        assert_eq!(serde_json::to_value(&a).unwrap(), json!({"action": "accept", "content": {"name": "小墨"}}));
        assert_eq!(serde_json::to_value(CreateElicitationResponse { action: ElicitationAction::Cancel, meta: None }).unwrap(), json!({"action": "cancel"}));
        let back: CreateElicitationResponse = serde_json::from_value(json!({"action": "decline"})).unwrap();
        assert_eq!(back.action, ElicitationAction::Decline);
    }
}
