// Auto-split domain module from models.rs — onechat
#![allow(unused_imports, dead_code)]
use super::*;
use super::core::*;
use super::team::*;


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingDevice {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub last_seen_at: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingPendingCode {
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub attempts_left: Option<u32>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub auth: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub devices: Vec<PairingDevice>,
    #[serde(default)]
    pub pending_code: Option<PairingPendingCode>,
    #[serde(default)]
    pub last_burned_at: Option<String>,
    #[serde(default)]
    pub load_error: Option<String>,
    #[serde(default)]
    pub remote_acp: Option<RemoteAcpStatus>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCodeResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub ttl_sec: Option<u64>,
    #[serde(default)]
    pub max_attempts_per_device: Option<u32>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRevokeResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub revoked: Option<usize>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}
