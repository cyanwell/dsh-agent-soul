// Auto-split domain module from models.rs — aurabot
#![allow(unused_imports, dead_code)]
use super::*;
use super::core::*;
use super::team::*;


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AurabotHealth {
    #[serde(default)]
    pub builtin: Option<bool>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub ready: Option<bool>,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AurabotStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub builtin: Option<bool>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub unconfigured: Option<bool>,
    #[serde(default)]
    pub counts: Option<Value>,
    #[serde(default)]
    pub mood: Option<Value>,
    #[serde(default)]
    pub chats: Option<Value>,
    #[serde(default)]
    pub presence_lease: Option<Value>,
}


/// 内置 Aurabot Native 通用动作回执（人格切换 / 模块重载 / SnowLuma 启停 / 自测发送）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AurabotActionResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub list: Option<Vec<Value>>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryState {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime: Option<f64>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryListResponse {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub state: DiaryState,
    #[serde(default)]
    pub entries: Vec<DiaryEntry>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryDocResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub mtime: Option<f64>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}


// ── 16. v1.6.0 Aurabot QQ 一键打通 / Harness 换气整理 / 联邦宿主工作区与投递 ──

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QqProbeEndpointHttp {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub reachable: bool,
    #[serde(default)]
    pub status_code: u16,
    #[serde(default)]
    pub latency_ms: u64,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QqProbeEndpointWs {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub reachable: bool,
    #[serde(default)]
    pub latency_ms: u64,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QqProbeLogin {
    #[serde(default)]
    pub logged_in: bool,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub nickname: String,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QqProbeResponse {
    #[serde(default)]
    pub ok: bool,
    /// `ready` | `auth_failed` | `not_logged_in` | `gateway_offline`
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub substatus: Option<String>,
    #[serde(default)]
    pub http: Option<QqProbeEndpointHttp>,
    #[serde(default)]
    pub ws: Option<QqProbeEndpointWs>,
    #[serde(default)]
    pub login: Option<QqProbeLogin>,
    #[serde(default)]
    pub has_token: bool,
    #[serde(default)]
    pub token_env: String,
    #[serde(default)]
    pub token_source: String,
    #[serde(default)]
    pub config_source: String,
    #[serde(default)]
    pub onebot_config_loaded: bool,
    #[serde(default)]
    pub candidates_tried: Option<Value>,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub next_action: String,
    #[serde(default)]
    pub probed_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QqConnectStep {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub refreshed: Option<bool>,
    #[serde(default)]
    pub reconnected: Option<bool>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QqConnectConfig {
    #[serde(default)]
    pub ingress_mode: String,
    #[serde(default)]
    pub ws_url: String,
    #[serde(default)]
    pub egress_mode: String,
    #[serde(default)]
    pub http_url: String,
    #[serde(default)]
    pub token_env: String,
    #[serde(default)]
    pub has_token: bool,
    #[serde(default)]
    pub self_id: String,
    #[serde(default)]
    pub aurabot_enabled: bool,
    #[serde(default)]
    pub aurabot_runtime: String,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QqConnectResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub substatus: Option<String>,
    #[serde(default)]
    pub steps: Vec<QqConnectStep>,
    #[serde(default)]
    pub config: Option<QqConnectConfig>,
    #[serde(default)]
    pub probe: Option<QqProbeResponse>,
    #[serde(default)]
    pub next_action: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}
