use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 严格区分宿主连接态：已接入控制通道 (`connected`) vs 本地已安装 (`installed`) vs 未安装。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostLinkState {
    Connected,
    InstalledOnly,
    NotInstalled,
}

impl HostLinkState {
    pub fn classify(connected: bool, installed: bool) -> Self {
        if connected {
            Self::Connected
        } else if installed {
            Self::InstalledOnly
        } else {
            Self::NotInstalled
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Connected => "已接入控制通道 (connected)",
            Self::InstalledOnly => "本地已安装 (installed)",
            Self::NotInstalled => "未安装",
        }
    }
}

// ── 1. /api/health ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub kernel: Option<KernelHealth>,
    #[serde(default)]
    pub aurabot: Option<AurabotHealth>,
    #[serde(default)]
    pub plugins: Option<Value>,
    #[serde(default)]
    pub federation: Option<FederationBrief>,
    #[serde(default)]
    pub dsh_turbo: Option<DshTurboBrief>,
    #[serde(default)]
    pub llm_ready: Option<bool>,
    #[serde(default)]
    pub llm_usable: Option<bool>,
    #[serde(default)]
    pub llm_last_error: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub key_source: Option<String>,
    #[serde(default)]
    pub api_key_ref: Option<String>,
    #[serde(default)]
    pub sessions: Option<u64>,
    #[serde(default)]
    pub control: Option<ControlHealth>,
    #[serde(default)]
    pub data_dir_tail: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelHealth {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default, alias = "rssMB")]
    pub rss_mb: Option<f64>,
    #[serde(default)]
    pub sessions: Option<u64>,
    #[serde(default)]
    pub rows: Option<u64>,
    #[serde(default)]
    pub built: Option<bool>,
    #[serde(default)]
    pub building: Option<bool>,
    #[serde(default)]
    pub last_error: Option<String>,
}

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

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationBrief {
    #[serde(default)]
    pub peers: u64,
    #[serde(default)]
    pub online: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DshTurboBrief {
    #[serde(default)]
    pub kernel_ready: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlHealth {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub host_count: usize,
    #[serde(default)]
    pub hosts: Vec<ControlHostDetail>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlHostDetail {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub caps: Vec<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub connected_at: Option<String>,
    #[serde(default)]
    pub last_session_id: Option<String>,
}

// ── 2. /api/status ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResponse {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub took_ms: Option<u64>,
    #[serde(default)]
    pub core: Option<StatusCore>,
    #[serde(default)]
    pub watermarks: Option<StatusWatermarks>,
    #[serde(default)]
    pub layers: BTreeMap<String, StatusLayer>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusCore {
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub uptime_sec: Option<u64>,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default, alias = "rssMB")]
    pub rss_mb: Option<f64>,
    #[serde(default)]
    pub config_newer_than_boot: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusWatermarks {
    #[serde(default)]
    pub lead: Option<WatermarkReading>,
    #[serde(default)]
    pub active: Option<ActiveWatermark>,
    #[serde(default)]
    pub mirror: Option<WatermarkReading>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatermarkReading {
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub pct: Option<f64>,
    #[serde(default)]
    pub used: Option<f64>,
    #[serde(default)]
    pub window: Option<f64>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveWatermark {
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub count: Option<u64>,
    #[serde(default)]
    pub scanned: Option<u64>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub top: Option<ActiveTop>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTop {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub pct: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusLayer {
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub items: Vec<StatusLayerItem>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusLayerItem {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub na: bool,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub sub: Option<String>,
}

impl StatusLayerItem {
    pub fn display_value(&self) -> String {
        if self.na || self.value.is_null() {
            return "无读数".to_string();
        }
        let core = match &self.value {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => if *b { "是" } else { "否" }.to_string(),
            other => other.to_string(),
        };
        if self.unit.is_empty() {
            core
        } else {
            format!("{core} {}", self.unit)
        }
    }
}

// ── 3. /api/harnesses ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessesResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub installed_count: usize,
    #[serde(default)]
    pub connected_count: usize,
    #[serde(default)]
    pub harnesses: Vec<HarnessHostItem>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessHostItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub vendor: Option<String>,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub detected_paths: Vec<String>,
    #[serde(default)]
    pub connections: Vec<Value>,
}

impl HarnessHostItem {
    pub fn link_state(&self) -> HostLinkState {
        HostLinkState::classify(self.connected, self.installed)
    }
}

// ── 4. ECHO / Kernel Search ─────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default, alias = "took_ms")]
    pub took_ms: Option<u64>,
    #[serde(default)]
    pub cached: Option<bool>,
    #[serde(default)]
    pub hits: Vec<SearchHit>,
    #[serde(default)]
    pub counts: Option<SearchCounts>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchCounts {
    #[serde(default)]
    pub hits: usize,
    #[serde(default)]
    pub candidates: Option<u64>,
    #[serde(default)]
    pub scanned: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default, alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default, alias = "text")]
    pub snippet: Option<String>,
    #[serde(default, alias = "source_id")]
    pub source_id: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub t: Option<String>,
}

// ── 5. /api/plugins & snapshots ─────────────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginsViewResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub disabled: usize,
    #[serde(default)]
    pub faulted: usize,
    #[serde(default)]
    pub dynamic_tools: usize,
    #[serde(default)]
    pub dynamic_mcp_tools: usize,
    #[serde(default)]
    pub dynamic_routes: usize,
    #[serde(default)]
    pub plugins: Vec<PluginItem>,
    #[serde(default)]
    pub snapshots: Vec<PluginSnapshot>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub reload_count: u64,
    #[serde(default)]
    pub hot_reloadable: bool,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub counts: PluginCounts,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCounts {
    #[serde(default)]
    pub tools: usize,
    #[serde(default)]
    pub mcp_tools: usize,
    #[serde(default)]
    pub routes: usize,
    #[serde(default)]
    pub services: usize,
    #[serde(default)]
    pub timers: usize,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSnapshotsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub snapshots: Vec<PluginSnapshot>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSnapshot {
    #[serde(default, alias = "snapshotId")]
    pub id: String,
    #[serde(default, alias = "createdAt")]
    pub at: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub plugin_count: Option<usize>,
    #[serde(default)]
    pub active_count: Option<usize>,
}

// ── 6. /api/harness/status & /api/dsh-turbo/status & /api/dualcore/status ──

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub active_count: usize,
    #[serde(default)]
    pub tool_count: usize,
    #[serde(default)]
    pub active_turns: Vec<Value>,
    #[serde(default)]
    pub subtasks: Option<HarnessSubtasks>,
    #[serde(default)]
    pub stats: Option<HarnessStats>,
    #[serde(default)]
    pub mcp_hub: Option<HarnessMcpHub>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessSubtasks {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub running: usize,
    #[serde(default)]
    pub done: usize,
    #[serde(default)]
    pub failed: usize,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessStats {
    #[serde(default)]
    pub total_turns: u64,
    #[serde(default)]
    pub completed_turns: u64,
    #[serde(default)]
    pub aborted_turns: u64,
    #[serde(default)]
    pub failed_turns: u64,
    #[serde(default)]
    pub total_steers: u64,
    #[serde(default)]
    pub total_subtasks: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessMcpHub {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub connected: usize,
    #[serde(default)]
    pub error: usize,
    #[serde(default)]
    pub total_tools: usize,
    #[serde(default)]
    pub servers: Vec<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DshTurboStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub kernel_ready: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub listen_port: u16,
    #[serde(default)]
    pub upstream_url: Option<String>,
    #[serde(default)]
    pub upstream_online: Option<bool>,
    #[serde(default)]
    pub proxy_url: Option<String>,
    #[serde(default)]
    pub cache_entries: u64,
    #[serde(default)]
    pub cache_bytes: u64,
    #[serde(default)]
    pub cache_hits: u64,
    #[serde(default)]
    pub proxied_requests: u64,
    #[serde(default)]
    pub cold_start_served: u64,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DualCoreStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub plugin: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub host_mutation_policy: Option<String>,
    #[serde(default)]
    pub source_code_modified: Option<bool>,
    #[serde(default)]
    pub peers: Value,
    #[serde(default)]
    pub recent_incidents: Vec<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DualCorePeer {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub rescue_needed: bool,
    #[serde(default)]
    pub auto_heal: bool,
    #[serde(default)]
    pub fail_threshold: u32,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub total_probes: u64,
    #[serde(default)]
    pub total_failures: u64,
    #[serde(default)]
    pub total_heals: u64,
    #[serde(default)]
    pub heals_in_window: u32,
    #[serde(default)]
    pub max_heals_in_window: u32,
    #[serde(default)]
    pub last_latency_ms: Option<u64>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_probe_at: Option<String>,
    #[serde(default)]
    pub last_ws_connected: Option<bool>,
}

impl DualCoreStatusResponse {
    /// 统一提取对端列表（兼容后端 peers 为 Object Map 或 Array 两种形态）。
    pub fn peer_list(&self) -> Vec<DualCorePeer> {
        if let Some(map) = self.peers.as_object() {
            let mut out = Vec::with_capacity(map.len());
            for (k, v) in map {
                if let Ok(mut p) = serde_json::from_value::<DualCorePeer>(v.clone()) {
                    if p.id.is_empty() {
                        p.id = k.clone();
                    }
                    if p.name.is_empty() {
                        p.name = k.clone();
                    }
                    out.push(p);
                }
            }
            out
        } else if let Some(arr) = self.peers.as_array() {
            arr.iter()
                .filter_map(|v| serde_json::from_value::<DualCorePeer>(v.clone()).ok())
                .collect()
        } else {
            Vec::new()
        }
    }
}

// ── 7. /api/federation/* ────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationPeersResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub peers: Vec<FederationPeer>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationPeer {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub status: String, // online | standby | offline
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub installed: Option<bool>,
    #[serde(default)]
    pub unread_count: usize,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationMessagesResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub messages: Vec<FederationMessage>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationMessage {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub from_peer: String,
    #[serde(default)]
    pub to_peer: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub priority: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub redacted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationSendRequest {
    pub from_peer: String,
    pub to_peer: String,
    pub kind: String,
    pub priority: String,
    pub title: String,
    pub body: String,
}
