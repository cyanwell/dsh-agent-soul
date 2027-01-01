// Auto-split domain module from models.rs — presence
#![allow(unused_imports, dead_code)]
use super::*;
use super::core::*;
use super::team::*;


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxStats {
    #[serde(default)]
    pub queued: u64,
    #[serde(default)]
    pub sent: u64,
    #[serde(default)]
    pub deduped: u64,
    #[serde(default)]
    pub unconfirmed: u64,
    #[serde(default)]
    pub unconfirmed_blocked: u64,
    #[serde(default)]
    pub failed: u64,
    #[serde(default)]
    pub duplicate_event_parts: u64,
    #[serde(default)]
    pub last_at: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxDedupe {
    #[serde(default)]
    pub ttl_ms: u64,
    #[serde(default)]
    pub entries: usize,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxRecentItem {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub chat_id: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub retcode: Option<i64>,
    #[serde(default)]
    pub message_id: Option<Value>,
    #[serde(default)]
    pub deduped: bool,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub delivery_state: Option<String>,
    #[serde(default)]
    pub delivery_status: Option<String>,
    #[serde(default)]
    pub unconfirmed: bool,
    #[serde(default)]
    pub unconfirmed_id: Option<String>,
    #[serde(default)]
    pub len: Option<usize>,
    #[serde(default)]
    pub preview: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxResponse {
    #[serde(default)]
    pub port: Option<String>,
    #[serde(default)]
    pub v: Option<u32>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub egress_mode: Option<String>,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub token_set: bool,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub stats: Option<OutboxStats>,
    #[serde(default)]
    pub dedupe: Option<OutboxDedupe>,
    #[serde(default)]
    pub recent: Vec<OutboxRecentItem>,
    #[serde(default)]
    pub correlation: Option<Value>,
    #[serde(default)]
    pub presence_lease: Option<Value>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}


/// Wave 8-B 灵犀（Lingxi）单通道入站租约公开条目（对齐 `GET /api/presence/status`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceLeaseItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub channel_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub state: String,
    #[serde(default)]
    pub runtime: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub instance_id: Option<String>,
    #[serde(default)]
    pub lease_epoch: u64,
    #[serde(default)]
    pub epoch: Option<u64>,
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub stale: Option<bool>,
    #[serde(default)]
    pub transport_connected: Option<bool>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
    #[serde(default)]
    pub last_heartbeat_at: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceLeasesSummary {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub stale: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub items: Vec<PresenceLeaseItem>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceOutboxCounts {
    #[serde(default)]
    pub queued: u64,
    #[serde(default)]
    pub sent: u64,
    #[serde(default)]
    pub unconfirmed: u64,
    #[serde(default)]
    pub failed: u64,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceOutboxSummary {
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub counts: PresenceOutboxCounts,
}


/// Wave 8-B 灵犀单租约状态快照（`GET /api/presence/status`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default, deserialize_with = "de_opt_brand_name")]
    pub brand: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub state: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub config_exists: bool,
    #[serde(default)]
    pub config_version: Option<u64>,
    #[serde(default)]
    pub leases: Option<PresenceLeasesSummary>,
    #[serde(default)]
    pub presence_lease: Option<PresenceLeaseItem>,
    #[serde(default)]
    pub outbox: Option<PresenceOutboxSummary>,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}
