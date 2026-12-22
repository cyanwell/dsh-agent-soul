//! 远程灵魂（FFI 18）的记录和枚举。契约见 `UI-CONTRACT.md` §1.18。
//!
//! 这些都是 Rust 造、界面读的「输出」记录，只有 [`RemoteAuth`] 由界面构造，所以只有它的字段带默认值。

use crate::types::ErrorView;

/// 鉴权：凭证放在 WebSocket 升级请求的哪个头里、加什么前缀、从哪来（§1.18 A）。
/// 电脑端 ACP 适配器的方向是 Bearer Token，细节还可能变，所以三样都可配；手机通道的做法是 `X-Chat-Token`、无前缀。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteAuth {
    #[uniffi(default = "Authorization")]
    pub header: String,
    #[uniffi(default = "Bearer ")]
    pub prefix: String,
    /// `device-token`（`linkPair` 换来的设备凭证）/ `acp-token`（`remoteSetToken` 存的）/ `none`（只限 debug 构建）。
    #[uniffi(default = "device-token")]
    pub source: String,
}

impl Default for RemoteAuth {
    fn default() -> Self {
        Self { header: "Authorization".into(), prefix: "Bearer ".into(), source: SOURCE_DEVICE.into() }
    }
}

pub const SOURCE_DEVICE: &str = "device-token";
pub const SOURCE_ACP: &str = "acp-token";
pub const SOURCE_NONE: &str = "none";

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RemoteState {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
    /// 切到后台断开了，回前台会自动重连。
    Paused,
}

/// 连接的保护等级，界面常驻显示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RemoteProtection {
    /// ws：只限局域网，明文。
    Plaintext,
    /// wss，公共证书。
    PublicCa,
    /// wss，已钉证书。
    Pinned,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteExt {
    pub version: u32,
    pub methods: Vec<String>,
    pub notifications: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteInfo {
    pub agent_name: String,
    pub agent_title: Option<String>,
    pub agent_version: String,
    pub protocol_version: u16,
    pub load_session: bool,
    pub list_sessions: bool,
    pub resume: bool,
    pub images: bool,
    pub ext: Option<RemoteExt>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteStatus {
    pub state: RemoteState,
    pub url: Option<String>,
    pub plaintext: bool,
    pub protection: Option<RemoteProtection>,
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
    pub last_ok_at: Option<String>,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
    pub retry_in_ms: Option<u64>,
    pub current_session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteSessionInfo {
    pub session_id: String,
    pub cwd: String,
    pub title: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteSessionPage {
    pub items: Vec<RemoteSessionInfo>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteLoadResult {
    /// 这次发过 `onReset`。
    pub reset: bool,
    /// 这次回放触到的时间线项数。
    pub items: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteTurnEnd {
    pub session_id: String,
    pub request_id: String,
    pub stop_reason: Option<String>,
    pub error: Option<ErrorView>,
    /// 请求已经发出，但连接断了或超时：结果不明，回合可能还在电脑上跑。
    pub unconfirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteChoice {
    pub value: String,
    pub name: String,
    pub description: Option<String>,
    pub group: Option<String>,
    /// 手机上能不能选（§1.19 D）：远程模式里的 `auto` 是 false，只能在电脑上切。
    #[uniffi(default = true)]
    pub selectable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteConfigOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub category: Option<String>,
    /// `select` / `boolean`。
    pub kind: String,
    pub current: String,
    pub choices: Vec<RemoteChoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteConfig {
    pub options: Vec<RemoteConfigOption>,
    pub model_option_id: Option<String>,
    pub thought_level_option_id: Option<String>,
    /// 电脑端会话的当前模式（只显示，给的是名字）。
    pub mode: Option<String>,
    /// 当前模式的 id（§1.19 D，`remoteSetMode` 用）。
    #[uniffi(default = None)]
    pub mode_id: Option<String>,
    /// 电脑端声明的全部模式；`auto` 的 `selectable` 是 false。
    #[uniffi(default = [])]
    pub modes: Vec<RemoteChoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemotePermission {
    pub request_key: String,
    pub title: String,
    pub tool_kind: Option<String>,
    pub tool_key: Option<String>,
    pub level: Option<String>,
    pub can_allow: bool,
    pub can_reject: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteElicitation {
    pub request_key: String,
    pub message: String,
    /// `form` / `url`。
    pub mode: String,
    pub schema_json: Option<String>,
    pub url: Option<String>,
    pub tool_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ElicitationAction {
    Accept,
    Decline,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RemoteItemKind {
    User,
    Agent,
    Thought,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteItem {
    /// 在一个会话里唯一，界面不要解析。
    pub key: String,
    pub kind: RemoteItemKind,
    pub text: String,
    pub seq: Option<u64>,
    pub attachments: u32,
    pub pointers: Vec<String>,
    pub tool_title: Option<String>,
    pub tool_kind: Option<String>,
    pub tool_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemotePlanEntry {
    pub content: String,
    pub priority: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RemoteUsage {
    pub used: u64,
    pub size: u64,
    pub cost_amount: Option<f64>,
    pub cost_currency: Option<String>,
}
