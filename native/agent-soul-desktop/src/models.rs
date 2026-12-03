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

// ── 8. v1.5.0 ECHO 真索引检索 / 图记忆联想 / 原文回取 ───────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoSearchCounts {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub words: usize,
    #[serde(default)]
    pub summaries: usize,
    #[serde(default)]
    pub candidates: Option<u64>,
    #[serde(default)]
    pub scanned: Option<u64>,
    #[serde(default)]
    pub batches: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoSearchItem {
    #[serde(default)]
    pub surface: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub echo_source_id: Option<String>,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default, alias = "sessionId")]
    pub session: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub word_ord: Option<i64>,
    #[serde(default)]
    pub cmp_id: Option<String>,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, alias = "text")]
    pub snippet: Option<String>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub match_mode: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoSearchResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub surface: Option<String>,
    #[serde(default)]
    pub scan_path: Option<String>,
    #[serde(default)]
    pub match_mode: Option<String>,
    #[serde(default)]
    pub exhausted: Option<bool>,
    #[serde(default)]
    pub aligned: Option<bool>,
    #[serde(default)]
    pub counts: Option<EchoSearchCounts>,
    #[serde(default)]
    pub results: Vec<EchoSearchItem>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub worker_offloaded: Option<bool>,
    #[serde(default)]
    pub degraded: Option<bool>,
    #[serde(default)]
    pub timeout: Option<bool>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoGraphItem {
    #[serde(default)]
    pub node_id: String,
    #[serde(default, alias = "sid")]
    pub echo_source_id: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub calls: Option<u64>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub base_score: Option<f64>,
    #[serde(default)]
    pub ephemeral_weight: Option<f64>,
    #[serde(default)]
    pub from_seed: Option<bool>,
    #[serde(default)]
    pub edge_weight: Option<f64>,
    #[serde(default)]
    pub edge_kind: Option<String>,
    #[serde(default)]
    pub from_node_id: Option<String>,
    #[serde(default)]
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoGraphResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub hmm_active_nodes: Option<usize>,
    #[serde(default)]
    pub graph_ready: bool,
    #[serde(default)]
    pub graph_nodes: u64,
    #[serde(default)]
    pub candidates: Option<u64>,
    #[serde(default)]
    pub results: Vec<EchoGraphItem>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub degraded: Option<bool>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoOpenWord {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub word_ord: Option<i64>,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoOpenSummary {
    #[serde(default, alias = "text")]
    pub summary: String,
    #[serde(default)]
    pub cmp_id: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoNeighborItem {
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub word_ord: Option<i64>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default, alias = "text")]
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoOpenContext {
    #[serde(default)]
    pub before: Vec<EchoNeighborItem>,
    #[serde(default)]
    pub after: Vec<EchoNeighborItem>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoOpenResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub word: Option<EchoOpenWord>,
    #[serde(default)]
    pub summary: Option<EchoOpenSummary>,
    #[serde(default)]
    pub context: Option<EchoOpenContext>,
    #[serde(default)]
    pub src_seqs: Vec<Value>,
    #[serde(default)]
    pub acknowledged: Option<bool>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

// ── 9. v1.5.0 SQLite《墨》主动记忆账本 (/api/ledger/*) ───────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerStatsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub backend: Option<String>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub live_count: u64,
    #[serde(default)]
    pub imported_count: u64,
    #[serde(default)]
    pub by_type: BTreeMap<String, u64>,
    #[serde(default)]
    pub lead: Option<String>,
    #[serde(default)]
    pub lead_norm: Option<String>,
    #[serde(default)]
    pub first: Option<String>,
    #[serde(default)]
    pub last: Option<String>,
    #[serde(default)]
    pub batches: u64,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerItem {
    #[serde(default, alias = "row_id")]
    pub row_id: i64,
    #[serde(default, rename = "type")]
    pub r#type: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default, alias = "actor_session")]
    pub actor_session: Option<String>,
    #[serde(default, rename = "ref")]
    pub r#ref: Option<String>,
    #[serde(default)]
    pub feel: Option<String>,
    #[serde(default, alias = "by_user")]
    pub by_user: bool,
    #[serde(default)]
    pub imported: bool,
    #[serde(default)]
    pub source: Option<String>,
}

impl LedgerItem {
    pub fn source_label(&self) -> &str {
        if let Some(src) = self.source.as_deref().filter(|s| !s.trim().is_empty()) {
            src
        } else if self.imported {
            "历史导入"
        } else {
            "本机实时"
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerListResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub backend: Option<String>,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default, alias = "rows")]
    pub items: Vec<LedgerItem>,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub stats: Option<LedgerStatsResponse>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerAppendRequest {
    #[serde(rename = "type")]
    pub r#type: String,
    pub text: String,
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub by_user: bool,
    pub allow_promise: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerAppendResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub backend: Option<String>,
    #[serde(default, alias = "row_id")]
    pub row_id: Option<i64>,
    #[serde(default)]
    pub row: Option<LedgerItem>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub sqlite_code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

impl LedgerAppendResponse {
    pub fn effective_row_id(&self) -> Option<i64> {
        self.row_id.or_else(|| self.row.as_ref().map(|r| r.row_id))
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerTraceResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub traced: bool,
    #[serde(default)]
    pub target_kind: Option<String>,
    #[serde(default, rename = "ref")]
    pub r#ref: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub row: Option<LedgerItem>,
    #[serde(default)]
    pub target: Option<Value>,
    #[serde(default)]
    pub target_row: Option<LedgerItem>,
    #[serde(default)]
    pub word: Option<EchoOpenWord>,
    #[serde(default)]
    pub summary: Option<EchoOpenSummary>,
    #[serde(default, alias = "text")]
    pub snippet: Option<String>,
    #[serde(default)]
    pub context_before: Vec<EchoNeighborItem>,
    #[serde(default)]
    pub context_after: Vec<EchoNeighborItem>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default, alias = "code")]
    pub error_code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

impl LedgerTraceResponse {
    pub fn best_text(&self) -> Option<&str> {
        self.snippet
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.word
                    .as_ref()
                    .map(|w| w.text.as_str())
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                self.summary
                    .as_ref()
                    .map(|s| s.summary.as_str())
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                self.target_row
                    .as_ref()
                    .map(|r| r.text.as_str())
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                self.target
                    .as_ref()
                    .and_then(|v| {
                        v.get("text")
                            .or_else(|| v.get("summary"))
                            .or_else(|| v.get("snippet"))
                            .and_then(|x| x.as_str())
                    })
                    .filter(|s| !s.trim().is_empty())
            })
    }
}

// ── 10. v1.5.0 HMM 图脉冲 · Top-1 主动推送 (/api/echo/hmm/*) ──────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmConfig {
    #[serde(default)]
    pub topic_shift_threshold: Option<f64>,
    #[serde(default)]
    pub push_threshold: Option<f64>,
    #[serde(default)]
    pub min_turns_for_push: Option<u32>,
    #[serde(default)]
    pub cooldown_turns: Option<u32>,
    #[serde(default)]
    pub max_weight: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmSessionSummary {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub turn: u32,
    #[serde(default)]
    pub topic_epoch: u32,
    #[serde(default)]
    pub topic_shifts: u32,
    #[serde(default)]
    pub total_pushes: u32,
    #[serde(default)]
    pub total_acks: u32,
    #[serde(default)]
    pub total_reclaimed_nodes: u32,
    #[serde(default)]
    pub active_node_count: usize,
    #[serde(default)]
    pub active_topic_terms: Vec<String>,
    #[serde(default)]
    pub last_pushed_ptr: Option<String>,
    #[serde(default)]
    pub last_active_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmTraceStep {
    #[serde(default)]
    pub turn: u32,
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub from_node_id: Option<String>,
    #[serde(default)]
    pub from_ptr: Option<String>,
    #[serde(default)]
    pub via_edge: Option<String>,
    #[serde(default)]
    pub edge_weight: Option<f64>,
    #[serde(default)]
    pub delta: Option<f64>,
    #[serde(default)]
    pub terms: Vec<String>,
    #[serde(default)]
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmPushedItem {
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub sid: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub ephemeral_weight: f64,
    #[serde(default)]
    pub base_score: Option<f64>,
    #[serde(default)]
    pub total_score: Option<f64>,
    #[serde(default)]
    pub turns_accumulated: u32,
    #[serde(default)]
    pub snippet: Option<String>,
    #[serde(default)]
    pub reasoning_trace: Vec<HmmTraceStep>,
    #[serde(default)]
    pub pushed_at: Option<String>,
    #[serde(default)]
    pub turn: Option<u32>,
    #[serde(default)]
    pub acknowledged: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmCandidate {
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub sid: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub ephemeral_weight: f64,
    #[serde(default)]
    pub base_score: Option<f64>,
    #[serde(default)]
    pub total_score: Option<f64>,
    #[serde(default)]
    pub turns_accumulated: u32,
    #[serde(default)]
    pub cooled_down: bool,
    #[serde(default)]
    pub shifted_out: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmStateResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub max_sessions: Option<usize>,
    #[serde(default)]
    pub sessions: Vec<HmmSessionSummary>,
    #[serde(default)]
    pub exists: Option<bool>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub turn: Option<u32>,
    #[serde(default)]
    pub active_topic_terms: Vec<String>,
    #[serde(default)]
    pub hot_nodes: Vec<HmmCandidate>,
    #[serde(default)]
    pub last_pushed: Option<HmmPushedItem>,
    #[serde(default)]
    pub config: Option<HmmConfig>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmObserveResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub turn: u32,
    #[serde(default)]
    pub terms: Vec<String>,
    #[serde(default)]
    pub topic_epoch: u32,
    #[serde(default)]
    pub topic_shifted: bool,
    #[serde(default, alias = "topicSimilarity")]
    pub continuity: f64,
    #[serde(default)]
    pub subgraph_overlap: Option<f64>,
    #[serde(default, alias = "reclaimedCount")]
    pub reclaimed: u32,
    #[serde(default)]
    pub active_node_count: usize,
    #[serde(default)]
    pub graph_ready: bool,
    #[serde(default)]
    pub degraded: Option<String>,
    #[serde(default)]
    pub pushed: Option<HmmPushedItem>,
    #[serde(default)]
    pub top_candidates: Vec<HmmCandidate>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmActionResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub acknowledged: Option<bool>,
    #[serde(default)]
    pub updated: Option<u64>,
    #[serde(default)]
    pub reclaimed_count: Option<u64>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

// ── 11. v1.6.0 真 SSE 流式对话 / 会话管理 / Harness Steer & Abort / Prompt ───

/// `/api/turn` 真 SSE 流式事件（严格对齐 `src/web/server.mjs` 与 `src/agent/loop.mjs`）。
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum TurnStreamEvent {
    Start {
        session_id: String,
        max_steps: Option<u32>,
        continue_turn: bool,
    },
    Step {
        step: u32,
        max_steps: u32,
        unlimited: bool,
        safety_cap: Option<u32>,
    },
    Delta {
        /// `"text"` 或 `"reasoning"`
        delta_type: String,
        delta: String,
    },
    Text {
        text: String,
    },
    Tool {
        call_id: Option<String>,
        name: String,
        args: Value,
        parallel: bool,
    },
    ToolResult {
        call_id: Option<String>,
        name: String,
        ok: bool,
        content: String,
        parallel: bool,
    },
    SteerApplied {
        count: usize,
        texts: Vec<String>,
        step: Option<u32>,
    },
    StepWarning {
        step: u32,
        max_steps: Option<u32>,
        remaining: u32,
        message: Option<String>,
    },
    StepLimit {
        step: u32,
        max_steps: u32,
        can_continue: bool,
        message: Option<String>,
    },
    HmmPush {
        ptr: String,
        snippet: String,
        weight: f64,
        node_id: Option<String>,
        topic_shifted: bool,
    },
    HuanqiBreak {
        reason: String,
        chars: Option<usize>,
    },
    LoopGuard {
        step: Option<u32>,
        repeat_count: u32,
        tools: Vec<String>,
        message: String,
        is_break: bool,
    },
    Aborted {
        step: Option<u32>,
        stage: Option<String>,
        reason: String,
    },
    Error {
        message: String,
    },
    End {
        session_id: Option<String>,
        steps: Option<u32>,
        max_steps: Option<u32>,
        max_steps_reached: bool,
        can_continue: bool,
        aborted: bool,
        loop_guard_triggered: bool,
    },
}

#[allow(dead_code)]
impl TurnStreamEvent {
    /// 将单条 SSE `data: {...}` JSON 对象解析为强类型 `TurnStreamEvent`。
    /// 宽容兼容 `kind` 与 `type` 两种判别键（如 `echo_proactive_push` 使用 `type`）。
    pub fn parse_sse_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let tag = obj
            .get("kind")
            .and_then(|x| x.as_str())
            .or_else(|| obj.get("type").and_then(|x| x.as_str()))?;

        match tag {
            "start" => Some(Self::Start {
                session_id: obj
                    .get("sessionId")
                    .or_else(|| obj.get("session_id"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                max_steps: obj
                    .get("maxSteps")
                    .or_else(|| obj.get("max_steps"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as u32),
                continue_turn: obj
                    .get("continueTurn")
                    .or_else(|| obj.get("continue_turn"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
            }),
            "step" => Some(Self::Step {
                step: obj.get("step").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                max_steps: obj
                    .get("maxSteps")
                    .or_else(|| obj.get("max_steps"))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0) as u32,
                unlimited: obj
                    .get("unlimited")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
                safety_cap: obj
                    .get("safetyCap")
                    .or_else(|| obj.get("safety_cap"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as u32),
            }),
            "delta" => {
                let delta_type = obj
                    .get("type")
                    .or_else(|| obj.get("deltaType"))
                    .or_else(|| obj.get("delta_type"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("text")
                    .to_string();
                let delta = obj
                    .get("delta")
                    .or_else(|| obj.get("text"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                Some(Self::Delta { delta_type, delta })
            }
            "text" => Some(Self::Text {
                text: obj
                    .get("text")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
            }),
            "tool" => Some(Self::Tool {
                call_id: obj
                    .get("callId")
                    .or_else(|| obj.get("call_id"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
                name: obj
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                args: obj.get("args").cloned().unwrap_or(Value::Null),
                parallel: obj
                    .get("parallel")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
            }),
            "tool_result" => Some(Self::ToolResult {
                call_id: obj
                    .get("callId")
                    .or_else(|| obj.get("call_id"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
                name: obj
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                ok: obj.get("ok").and_then(|x| x.as_bool()).unwrap_or(false),
                content: obj
                    .get("content")
                    .map(|x| {
                        if let Some(s) = x.as_str() {
                            s.to_string()
                        } else {
                            x.to_string()
                        }
                    })
                    .unwrap_or_default(),
                parallel: obj
                    .get("parallel")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
            }),
            "steer_applied" => {
                let texts: Vec<String> = obj
                    .get("texts")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let count = obj
                    .get("count")
                    .and_then(|x| x.as_u64())
                    .map(|n| n as usize)
                    .unwrap_or(texts.len());
                Some(Self::SteerApplied {
                    count,
                    texts,
                    step: obj.get("step").and_then(|x| x.as_u64()).map(|n| n as u32),
                })
            }
            "step_warning" => Some(Self::StepWarning {
                step: obj.get("step").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                max_steps: obj
                    .get("maxSteps")
                    .or_else(|| obj.get("max_steps"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as u32),
                remaining: obj.get("remaining").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                message: obj
                    .get("message")
                    .and_then(|x| x.as_str())
                    .map(String::from),
            }),
            "step_limit" => Some(Self::StepLimit {
                step: obj.get("step").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                max_steps: obj
                    .get("maxSteps")
                    .or_else(|| obj.get("max_steps"))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0) as u32,
                can_continue: obj
                    .get("canContinue")
                    .or_else(|| obj.get("can_continue"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(true),
                message: obj
                    .get("message")
                    .and_then(|x| x.as_str())
                    .map(String::from),
            }),
            "echo_proactive_push" | "hmm_push" => {
                // `loop.mjs` 发送 `{ type: 'echo_proactive_push', sessionId, pushed: {...}, topicShifted }`
                // 同时兼容扁平形态 `{ kind: 'hmm_push', ptr, snippet, weight }`
                let src = obj
                    .get("pushed")
                    .and_then(|x| x.as_object())
                    .unwrap_or(obj);
                let node_id = src
                    .get("nodeId")
                    .or_else(|| src.get("node_id"))
                    .and_then(|x| x.as_str())
                    .map(String::from);
                let ptr = src
                    .get("ptr")
                    .and_then(|x| x.as_str())
                    .map(String::from)
                    .or_else(|| node_id.clone())
                    .unwrap_or_default();
                let snippet = src
                    .get("snippet")
                    .or_else(|| src.get("text"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                let weight = src
                    .get("ephemeralWeight")
                    .or_else(|| src.get("weight"))
                    .or_else(|| src.get("totalScore"))
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0);
                let topic_shifted = obj
                    .get("topicShifted")
                    .or_else(|| obj.get("topic_shifted"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false);
                Some(Self::HmmPush {
                    ptr,
                    snippet,
                    weight,
                    node_id,
                    topic_shifted,
                })
            }
            "huanqi-break" | "huanqi_break" | "void" => {
                let reason = obj
                    .get("reason")
                    .or_else(|| obj.get("message"))
                    .and_then(|x| x.as_str())
                    .unwrap_or(tag)
                    .to_string();
                let chars = obj
                    .get("chars")
                    .and_then(|x| x.as_u64())
                    .map(|n| n as usize);
                Some(Self::HuanqiBreak { reason, chars })
            }
            "huanqi-decl-warn" | "huanqi-decl-intervene" | "huanqi-intervene-result" => {
                let reason = obj
                    .get("reason")
                    .or_else(|| obj.get("stage"))
                    .and_then(|x| x.as_str())
                    .map(|s| format!("{tag}: {s}"))
                    .unwrap_or_else(|| {
                        if let Some(med) = obj.get("median").and_then(|x| x.as_f64()) {
                            format!("{tag} (median={med:.3})")
                        } else {
                            tag.to_string()
                        }
                    });
                Some(Self::HuanqiBreak {
                    reason,
                    chars: obj
                        .get("chars")
                        .and_then(|x| x.as_u64())
                        .map(|n| n as usize),
                })
            }
            "loop_guard" | "loop_repeat_warn" => {
                let tools: Vec<String> = obj
                    .get("tools")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                Some(Self::LoopGuard {
                    step: obj.get("step").and_then(|x| x.as_u64()).map(|n| n as u32),
                    repeat_count: obj
                        .get("repeatCount")
                        .or_else(|| obj.get("repeat_count"))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0) as u32,
                    tools,
                    message: obj
                        .get("message")
                        .or_else(|| obj.get("reason"))
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    is_break: tag == "loop_guard",
                })
            }
            "aborted" => Some(Self::Aborted {
                step: obj.get("step").and_then(|x| x.as_u64()).map(|n| n as u32),
                stage: obj.get("stage").and_then(|x| x.as_str()).map(String::from),
                reason: obj
                    .get("reason")
                    .and_then(|x| x.as_str())
                    .unwrap_or("aborted")
                    .to_string(),
            }),
            "error" => Some(Self::Error {
                message: obj
                    .get("message")
                    .or_else(|| obj.get("error"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("未知流式错误")
                    .to_string(),
            }),
            "end" => Some(Self::End {
                session_id: obj
                    .get("sessionId")
                    .or_else(|| obj.get("session_id"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
                steps: obj.get("steps").and_then(|x| x.as_u64()).map(|n| n as u32),
                max_steps: obj
                    .get("maxSteps")
                    .or_else(|| obj.get("max_steps"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as u32),
                max_steps_reached: obj
                    .get("maxStepsReached")
                    .or_else(|| obj.get("max_steps_reached"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
                can_continue: obj
                    .get("canContinue")
                    .or_else(|| obj.get("can_continue"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
                aborted: obj
                    .get("aborted")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
                loop_guard_triggered: obj
                    .get("loopGuardTriggered")
                    .or_else(|| obj.get("loop_guard_triggered"))
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
            }),
            _ => None,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessSteerResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub steer_id: Option<String>,
    #[serde(default)]
    pub queue_depth: Option<usize>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessAbortResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub aborted: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub cascaded: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub persona: Option<Value>,
    #[serde(default)]
    pub created_at: Option<Value>,
    #[serde(default)]
    pub mtime: Option<f64>,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub frames: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsListResponse {
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub sessions: Vec<SessionMeta>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHeader {
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub t: Option<Value>,
    #[serde(default, rename = "type")]
    pub frame_type: Option<String>,
    #[serde(default)]
    pub v: Option<u32>,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub persona: Option<Value>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCreateResponse {
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub session: Option<SessionHeader>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFrame {
    #[serde(default)]
    pub seq: i64,
    #[serde(default)]
    pub t: Value,
    #[serde(default, rename = "type")]
    pub frame_type: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub reasoning: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, alias = "call_id")]
    pub call_id: Option<String>,
    #[serde(default)]
    pub args: Option<Value>,
    #[serde(default)]
    pub content: Option<Value>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub steer: Option<bool>,
    #[serde(default)]
    pub continue_turn: Option<bool>,
}

#[allow(dead_code)]
impl SessionFrame {
    pub fn content_text(&self) -> String {
        if let Some(t) = self.text.as_deref().filter(|s| !s.is_empty()) {
            return t.to_string();
        }
        if let Some(c) = &self.content {
            if let Some(s) = c.as_str() {
                return s.to_string();
            }
            if !c.is_null() {
                return c.to_string();
            }
        }
        if let Some(m) = self.message.as_deref().filter(|s| !s.is_empty()) {
            return m.to_string();
        }
        String::new()
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFramesResponse {
    #[serde(default)]
    pub header: Option<SessionHeader>,
    #[serde(default)]
    pub frames: Vec<SessionFrame>,
    #[serde(default)]
    pub tail: Option<usize>,
    #[serde(default)]
    pub truncated: Option<bool>,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptPreviewResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub chars: usize,
    #[serde(default)]
    pub head: String,
    #[serde(default)]
    pub error: Option<String>,
}

// ── 12. v1.6.0 事件总线 / 出站 / 拍板问答 / 唤醒台账 / Aurabot ──────────────

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventIngressItem {
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default, alias = "event_id")]
    pub event_id: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default, rename = "type")]
    pub event_type: Option<String>,
    #[serde(default, alias = "chat_id")]
    pub chat_id: Option<String>,
    #[serde(default, alias = "user_id")]
    pub user_id: Option<Value>,
    #[serde(default, alias = "message_id")]
    pub message_id: Option<Value>,
    #[serde(default, alias = "created_at")]
    pub created_at: Option<Value>,
    #[serde(default, alias = "received_at")]
    pub received_at: Option<Value>,
    #[serde(default, alias = "payload_hash")]
    pub payload_hash: Option<String>,
    #[serde(default, alias = "raw_ptr")]
    pub raw_ptr: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventsIngressBucket {
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub items: Vec<EventIngressItem>,
    #[serde(default)]
    pub note: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventsIngressView {
    #[serde(default)]
    pub port: Option<String>,
    #[serde(default)]
    pub v: Option<u32>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub last_event_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub dedup_count: u64,
    #[serde(default)]
    pub last_source: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub events: Option<EventsIngressBucket>,
    #[serde(default)]
    pub persisted: Option<Value>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventsResponse {
    #[serde(default)]
    pub bus: Option<Value>,
    #[serde(default)]
    pub scheduler: Option<Value>,
    #[serde(default)]
    pub recent: Vec<Value>,
    #[serde(default)]
    pub ingress: Option<EventsIngressView>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxStats {
    #[serde(default)]
    pub sent: u64,
    #[serde(default)]
    pub deduped: u64,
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
    pub reason: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub urgency: String,
    #[serde(default)]
    pub asked_at: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub answered_at: Option<String>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub delivered: bool,
    #[serde(default)]
    pub stage: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub open: Vec<QuestionItem>,
    #[serde(default)]
    pub answered: Vec<QuestionItem>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerQuestionResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub question_id: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub recorded_at: Option<String>,
    #[serde(default)]
    pub answered_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakerItem {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub t: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub decision: Option<String>,
    #[serde(default)]
    pub charter: Option<String>,
    #[serde(default)]
    pub charter_note: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakerCounts {
    #[serde(default)]
    pub act: usize,
    #[serde(default)]
    pub done: usize,
    #[serde(default)]
    pub audit: usize,
    #[serde(default)]
    pub auto: usize,
    #[serde(default)]
    pub blocked: usize,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakerViews {
    #[serde(default)]
    pub act: Vec<WakerItem>,
    #[serde(default)]
    pub done: Vec<WakerItem>,
    #[serde(default)]
    pub audit: Vec<WakerItem>,
    #[serde(default)]
    pub auto: Vec<WakerItem>,
    #[serde(default)]
    pub blocked: Vec<WakerItem>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakerResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub badge: Value,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub counts: WakerCounts,
    #[serde(default)]
    pub views: WakerViews,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakerDecideRequest {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charter_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakerDecideResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub event: Option<Value>,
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
}

// ── 13. v1.6.0 配置 / LLM 供应商与模型 / 首启向导 / 手机配对 ──────────────

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigField {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub restart: bool,
    #[serde(default)]
    pub restart_why: Option<String>,
    #[serde(default)]
    pub wired: Option<bool>,
    #[serde(default)]
    pub env_var: Option<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub allow_null: bool,
    #[serde(default)]
    pub path_kind: Option<String>,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub file_value: Value,
    #[serde(default)]
    pub has_file_value: bool,
    #[serde(default)]
    pub default_value: Value,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub changed: bool,
    #[serde(default)]
    pub display: Option<String>,
    #[serde(default)]
    pub default_display: Option<String>,
    #[serde(default)]
    pub has_key: Option<bool>,
    #[serde(default)]
    pub key_source: Option<String>,
    #[serde(default)]
    pub key_ref: Option<String>,
    #[serde(default)]
    pub key_ref_kind: Option<String>,
    #[serde(default)]
    pub key_ref_valid: Option<bool>,
    #[serde(default)]
    pub ref_error: Option<String>,
    #[serde(default)]
    pub ref_kind: Option<String>,
    #[serde(default)]
    pub ref_valid: Option<bool>,
    #[serde(default)]
    pub resolved: Option<String>,
    #[serde(default)]
    pub path_type: Option<String>,
    #[serde(default)]
    pub exists: Option<bool>,
    #[serde(default)]
    pub items: Vec<Value>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigGroup {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub restart_why: Option<String>,
    #[serde(default)]
    pub fields: Vec<ConfigField>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigStats {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub changed: usize,
    #[serde(default)]
    pub env: usize,
    #[serde(default)]
    pub restart: usize,
    #[serde(default)]
    pub unwired: usize,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigViewResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub mtime: Option<String>,
    #[serde(default)]
    pub file_error: Option<String>,
    #[serde(default)]
    pub config_error: Option<String>,
    #[serde(default)]
    pub groups: Vec<ConfigGroup>,
    #[serde(default)]
    pub stats: Option<ConfigStats>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigChangeItem {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub restart: bool,
    #[serde(default)]
    pub sensitive: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigValidationError {
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub message: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigReadBack {
    #[serde(default)]
    pub checked: usize,
    #[serde(default, rename = "match")]
    pub matched: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSaveResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub written: bool,
    #[serde(default)]
    pub wrote: Option<bool>,
    #[serde(default)]
    pub took_ms: Option<u64>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub exists: Option<bool>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub mtime: Option<String>,
    #[serde(default)]
    pub changed: Vec<ConfigChangeItem>,
    #[serde(default)]
    pub restart_required: Vec<ConfigChangeItem>,
    #[serde(default)]
    pub restart_note: Option<String>,
    #[serde(default)]
    pub read_back: Option<ConfigReadBack>,
    #[serde(default)]
    pub errors: Vec<ConfigValidationError>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub groups: Vec<ConfigGroup>,
    #[serde(default)]
    pub stats: Option<ConfigStats>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub default_model: String,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub keyless: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub api_key_source: Option<String>,
    #[serde(default)]
    pub preset: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProvidersResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub active_provider: Option<String>,
    #[serde(default)]
    pub active_model: Option<String>,
    #[serde(default)]
    pub providers: Vec<LlmProviderInfo>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub provider_name: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub input_modalities: Vec<String>,
    #[serde(default)]
    pub reasoning: Value,
    #[serde(default)]
    pub context_window: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub active_provider: Option<String>,
    #[serde(default)]
    pub active_model: Option<String>,
    #[serde(default)]
    pub models: Vec<LlmModelInfo>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupLlmSummary {
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub keyless: bool,
    #[serde(default)]
    pub has_key: bool,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub auth_style: Option<String>,
    #[serde(default)]
    pub api_key_ref: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupSoulView {
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub self_file: Option<String>,
    #[serde(default)]
    pub diary_dir: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupHostEntry {
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub caps: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupHostView {
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub hosts: Vec<SetupHostEntry>,
    #[serde(default)]
    pub supported: Vec<Value>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupPluginsView {
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub readme: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDshCandidate {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub sessions: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDshView {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub configured: Option<String>,
    #[serde(default)]
    pub source_root: Option<String>,
    #[serde(default)]
    pub via: Option<String>,
    #[serde(default)]
    pub candidates: Vec<SetupDshCandidate>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub llm: Option<SetupLlmSummary>,
    #[serde(default)]
    pub soul: Option<SetupSoulView>,
    #[serde(default)]
    pub hosts_config: Option<Value>,
    #[serde(default)]
    pub running: Option<Value>,
    #[serde(default)]
    pub restart_required: bool,
    #[serde(default)]
    pub saved_error: Option<String>,
    #[serde(default)]
    pub v4_sessions: u64,
    #[serde(default)]
    pub host: Option<SetupHostView>,
    #[serde(default)]
    pub plugins: Option<SetupPluginsView>,
    #[serde(default)]
    pub dsh: Option<SetupDshView>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupSaveResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub updated: Vec<String>,
    #[serde(default)]
    pub llm: Option<SetupLlmSummary>,
    #[serde(default)]
    pub soul: Option<Value>,
    #[serde(default)]
    pub sync: Option<Value>,
    #[serde(default)]
    pub hosts: Option<Value>,
    #[serde(default)]
    pub restart_required: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupCompleteResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub saved: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}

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

// ── 14. v1.6.0 ECHO 权威视图 / 增量 / 索引同步 / 体检 / 哨兵 / 日记 ─────────

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoAuthoritySourceCounts {
    #[serde(default)]
    pub words: Option<u64>,
    #[serde(default)]
    pub words_fts: Option<u64>,
    #[serde(default)]
    pub summaries: Option<u64>,
    #[serde(default)]
    pub summaries_fts: Option<u64>,
    #[serde(default)]
    pub src_seqs: Option<u64>,
    #[serde(default)]
    pub declared_src_seqs: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoAuthoritySourceRow {
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub source_version: Option<String>,
    #[serde(default)]
    pub generation: Option<u64>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub cursor_seq: Option<i64>,
    #[serde(default)]
    pub counts: Option<EchoAuthoritySourceCounts>,
    #[serde(default)]
    pub built_at: Option<String>,
    #[serde(default)]
    pub imported_at: Option<String>,
    #[serde(default)]
    pub aligned: Option<bool>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoAuthoritySources {
    #[serde(default)]
    pub available: Option<bool>,
    #[serde(default)]
    pub aligned: Option<bool>,
    #[serde(default)]
    pub truncated: Option<bool>,
    #[serde(default)]
    pub rows: Option<Vec<EchoAuthoritySourceRow>>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoAuthoritySyncStats {
    #[serde(default)]
    pub rounds: Option<u64>,
    #[serde(default)]
    pub imported: Option<u64>,
    #[serde(default)]
    pub unchanged: Option<u64>,
    #[serde(default)]
    pub failed: Option<u64>,
    #[serde(default)]
    pub last_code: Option<String>,
    #[serde(default)]
    pub last_at: Option<String>,
    #[serde(default)]
    pub last_ms: Option<u64>,
    #[serde(default)]
    pub last_words: Option<u64>,
    #[serde(default)]
    pub last_generation: Option<u64>,
    #[serde(default)]
    pub consecutive_failures: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoAuthoritySync {
    #[serde(default)]
    pub configured: Option<bool>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub running: Option<bool>,
    #[serde(default)]
    pub last: Option<Value>,
    #[serde(default)]
    pub stats: Option<EchoAuthoritySyncStats>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoAuthorityViewResponse {
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub sync: Option<EchoAuthoritySync>,
    #[serde(default)]
    pub sources: Option<EchoAuthoritySources>,
    #[serde(default)]
    pub freshness: Option<Value>,
    #[serde(default)]
    pub query: Option<Value>,
    #[serde(default)]
    pub issue: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoLiveResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub running: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub db_path: Option<String>,
    #[serde(default)]
    pub source_root: Option<String>,
    #[serde(default)]
    pub last: Option<Value>,
    #[serde(default)]
    pub stats: Option<EchoAuthoritySyncStats>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexWriteLockHolder {
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexWriteLock {
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub holder: Option<IndexWriteLockHolder>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSyncStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub interval_min: Option<u64>,
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub db_path: Option<String>,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub runs: u64,
    #[serde(default)]
    pub last_reason: Option<String>,
    #[serde(default)]
    pub last_started_at: Option<String>,
    #[serde(default)]
    pub last_finished_at: Option<String>,
    #[serde(default)]
    pub last_exit_code: Option<i32>,
    #[serde(default)]
    pub last_duration_ms: Option<u64>,
    #[serde(default)]
    pub last_summary: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_timed_out: bool,
    #[serde(default)]
    pub scheduled: bool,
    #[serde(default)]
    pub schedule_off_reason: Option<String>,
    #[serde(default)]
    pub db_exists: bool,
    #[serde(default)]
    pub db_bytes: u64,
    #[serde(default)]
    pub write_lock: Option<IndexWriteLock>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSyncTriggerResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoDoctorCheck {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub detail: Option<Value>,
    #[serde(default)]
    pub ms: Option<u64>,
}

/// 对应后端 `GET /api/echo`（`src/adapters/echo-http.mjs`，封装 `echo-doctor.mjs` 15 项体检）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoDoctorResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub age_ms: Option<u64>,
    #[serde(default)]
    pub overall: Option<String>,
    #[serde(default)]
    pub unconfigured: Option<bool>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub checks: Vec<EchoDoctorCheck>,
    #[serde(default)]
    pub summary: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoSentinelResponse {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub result_at: Option<String>,
    #[serde(default)]
    pub age_ms: Option<u64>,
    #[serde(default)]
    pub stale: Option<bool>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub ttl_ms: Option<u64>,
    #[serde(default)]
    pub doctor_path: Option<String>,
    #[serde(default)]
    pub probing: bool,
    #[serde(default)]
    pub record: Option<Value>,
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

// ── 15. v1.6.0 体征 / 器官 / 自主 / 换气诊断与实控 / Live2D / MCP Hub ───────

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VitalsSyncBrief {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub files: Option<u64>,
    #[serde(default)]
    pub frames: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VitalsPersonaBrief {
    #[serde(default)]
    pub chars: u64,
    #[serde(default)]
    pub budget: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VitalsContextBrief {
    #[serde(default)]
    pub kept: Option<u64>,
    #[serde(default)]
    pub folded: Option<u64>,
    #[serde(default)]
    pub kept_tokens: Option<u64>,
    #[serde(default)]
    pub folded_tokens: Option<u64>,
    #[serde(default)]
    pub span: Option<Value>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VitalsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub uptime_sec: u64,
    #[serde(default, alias = "memMB")]
    pub mem_mb: Option<f64>,
    #[serde(default, alias = "heapMB")]
    pub heap_mb: Option<f64>,
    #[serde(default, alias = "kernelRssMB")]
    pub kernel_rss_mb: Option<f64>,
    #[serde(default)]
    pub kernel_ready: bool,
    #[serde(default)]
    pub sessions: u64,
    #[serde(default)]
    pub open_questions: usize,
    #[serde(default)]
    pub sync: Option<VitalsSyncBrief>,
    #[serde(default)]
    pub persona: Option<VitalsPersonaBrief>,
    #[serde(default)]
    pub context: Option<VitalsContextBrief>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganCard {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
impl OrganCard {
    pub fn display_value(&self) -> String {
        match &self.value {
            Value::Null => "—".to_string(),
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => if *b { "是" } else { "否" }.to_string(),
            other => other.to_string(),
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgansResponse {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub organs: Vec<OrganCard>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomyResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub lead: Option<Value>,
    #[serde(default)]
    pub lead_err: Option<String>,
    #[serde(default)]
    pub verdict: Option<Value>,
    #[serde(default)]
    pub verdict_err: Option<String>,
    #[serde(default)]
    pub lead_source: Option<String>,
    #[serde(default)]
    pub resolved: bool,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub idle_minutes: Option<f64>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub target_session: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnoseItem {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub from: Option<i64>,
    #[serde(default)]
    pub to: Option<i64>,
    #[serde(default)]
    pub door: Vec<String>,
    #[serde(default)]
    pub count: Option<u64>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub sample: Option<String>,
    #[serde(default)]
    pub alive: Option<bool>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnoseResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub frames: Option<u64>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub by_kind: BTreeMap<String, u64>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub items: Vec<DiagnoseItem>,
    #[serde(default)]
    pub took_ms: Option<u64>,
    #[serde(default)]
    pub pending: Option<bool>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupResponse {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub last: Option<Value>,
    #[serde(default)]
    pub latest: Option<Value>,
    #[serde(default)]
    pub history: Vec<Value>,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HuanqiPanelSession {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub level: Option<String>,
    #[serde(default)]
    pub median: Option<f64>,
    #[serde(default)]
    pub window: Vec<Value>,
    #[serde(default)]
    pub long_turns: u32,
    #[serde(default)]
    pub total_turns: u32,
    #[serde(default)]
    pub age_minutes: Option<f64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HuanqiPurgedEntry {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub seq: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HuanqiThresholds {
    #[serde(default)]
    pub watch: Option<f64>,
    #[serde(default)]
    pub warn: Option<f64>,
    #[serde(default)]
    pub intervene: Option<f64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HuanqiRecentRuns {
    #[serde(default)]
    pub runs: Vec<Value>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub total: Option<usize>,
    #[serde(default)]
    pub interval_minutes: Option<u32>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HuanqiPanelResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub active_minutes: Option<u32>,
    #[serde(default)]
    pub scanned: usize,
    #[serde(default)]
    pub via_bridge: bool,
    #[serde(default)]
    pub judged: usize,
    #[serde(default)]
    pub by_level: BTreeMap<String, u64>,
    #[serde(default)]
    pub sessions: Vec<HuanqiPanelSession>,
    #[serde(default)]
    pub purged: Vec<HuanqiPurgedEntry>,
    #[serde(default)]
    pub purged_count: usize,
    #[serde(default)]
    pub thresholds: Option<HuanqiThresholds>,
    #[serde(default)]
    pub recent_runs: Option<HuanqiRecentRuns>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HuanqiAutoResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub active_minutes: Option<u32>,
    #[serde(default)]
    pub scanned: usize,
    #[serde(default)]
    pub hot: usize,
    #[serde(default)]
    pub acted_count: usize,
    #[serde(default)]
    pub cleaned_count: usize,
    #[serde(default)]
    pub cooled_count: usize,
    #[serde(default)]
    pub no_action: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HuanqiInterveneResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub dry_run: Option<bool>,
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub ranges: Vec<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub preview_url: Option<String>,
    #[serde(default)]
    pub model3_url: Option<String>,
    #[serde(default)]
    pub layers: BTreeMap<String, String>,
    #[serde(default)]
    pub rig: Option<Value>,
    #[serde(default)]
    pub palette: Option<Value>,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarsListResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub active_id: String,
    #[serde(default)]
    pub stage_mode: String,
    #[serde(default)]
    pub avatars: Vec<AvatarInfo>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolBrief {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub registered_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerView {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub tool_count: usize,
    #[serde(default)]
    pub tools: Vec<McpToolBrief>,
    #[serde(default)]
    pub server_info: Option<Value>,
    #[serde(default)]
    pub protocol_version: Option<String>,
    #[serde(default)]
    pub session_id_present: bool,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub last_error_at: Option<String>,
    #[serde(default)]
    pub connected_at: Option<String>,
    #[serde(default)]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub header_keys: Vec<String>,
}

/// 对应 `GET /api/harness/mcp-servers`（注意成功时 `error` 为错误服务计数 usize，503 时为错误字符串）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpHubStatusResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub connected: usize,
    #[serde(default)]
    pub error: Value,
    #[serde(default)]
    pub disconnected: usize,
    #[serde(default)]
    pub total_tools: usize,
    #[serde(default)]
    pub servers: Vec<McpServerView>,
}

#[allow(dead_code)]
impl McpHubStatusResponse {
    pub fn error_count(&self) -> usize {
        self.error.as_u64().unwrap_or(0) as usize
    }

    pub fn error_message(&self) -> Option<&str> {
        self.error.as_str()
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpHubActionResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub server: Option<Value>,
    #[serde(default)]
    pub connect: Option<Value>,
    #[serde(default)]
    pub removed: Option<Value>,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub hub: Option<McpHubStatusResponse>,
    #[serde(default)]
    pub error: Option<String>,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessCompactResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub compacted: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub summary_seq: Option<i64>,
    #[serde(default)]
    pub event_seq: Option<i64>,
    #[serde(default)]
    pub covered_from_seq: Option<i64>,
    #[serde(default)]
    pub covered_to_seq: Option<i64>,
    #[serde(default)]
    pub tail_start_seq: Option<i64>,
    #[serde(default)]
    pub compacted_frames: usize,
    #[serde(default)]
    pub kept_tail_frames: usize,
    #[serde(default)]
    pub before_tokens: u64,
    #[serde(default)]
    pub after_tokens: u64,
    #[serde(default)]
    pub saved_tokens: u64,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationHostWorkspace {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub workspace_id: String,
    #[serde(default)]
    pub default_session_id: String,
    #[serde(default)]
    pub auto_heal: bool,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub live_host_id: Option<String>,
    #[serde(default)]
    pub live_session_id: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationRouteMapping {
    #[serde(default)]
    pub route_key: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub workspace_id: String,
    #[serde(default)]
    pub last_resolved_session_id: String,
    #[serde(default)]
    pub last_original_session_id: Option<String>,
    #[serde(default)]
    pub healed_count: u64,
    #[serde(default)]
    pub last_healed_at: Option<String>,
    #[serde(default)]
    pub last_delivered_at: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationDeliverStats {
    #[serde(default)]
    pub total_deliveries: u64,
    #[serde(default)]
    pub succeeded: u64,
    #[serde(default)]
    pub healed: u64,
    #[serde(default)]
    pub queued_offline: u64,
    #[serde(default)]
    pub failed: u64,
    #[serde(default)]
    pub rejected_readonly: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationWorkspacesResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub host_workspaces: BTreeMap<String, FederationHostWorkspace>,
    #[serde(default)]
    pub routes: Vec<FederationRouteMapping>,
    #[serde(default)]
    pub recent_deliveries: Vec<Value>,
    #[serde(default)]
    pub stats: Option<FederationDeliverStats>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenericActionResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub updated: Option<Value>,
    #[serde(default)]
    pub config: Option<Value>,
    #[serde(default)]
    pub host_workspaces: Option<BTreeMap<String, FederationHostWorkspace>>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationDeliverResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub delivered: bool,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub host_id: Option<String>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub healed: bool,
    #[serde(default)]
    pub heal_action: Option<String>,
    #[serde(default)]
    pub heal_reason: Option<String>,
    #[serde(default)]
    pub queued_to_inbox: bool,
    #[serde(default)]
    pub inbox_message_id: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub original_session_id: Option<String>,
    #[serde(default)]
    pub requested_session_id: Option<String>,
    #[serde(default)]
    pub resolved_session_id: Option<String>,
    #[serde(default)]
    pub steered: bool,
    #[serde(default)]
    pub turn_triggered: bool,
    #[serde(default)]
    pub redacted: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod v160_model_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_turn_stream_event_parse_all_variants() {
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "start",
                "sessionId": "s_abc",
                "maxSteps": 120,
                "continueTurn": false
            })),
            Some(TurnStreamEvent::Start {
                session_id: "s_abc".into(),
                max_steps: Some(120),
                continue_turn: false,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "step",
                "step": 2,
                "maxSteps": 0,
                "unlimited": true,
                "safetyCap": 500
            })),
            Some(TurnStreamEvent::Step {
                step: 2,
                max_steps: 0,
                unlimited: true,
                safety_cap: Some(500),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "delta",
                "type": "reasoning",
                "delta": "先分析上下文"
            })),
            Some(TurnStreamEvent::Delta {
                delta_type: "reasoning".into(),
                delta: "先分析上下文".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "delta",
                "type": "text",
                "delta": "你好"
            })),
            Some(TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "你好".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({"kind": "text", "text": "完整回答"})),
            Some(TurnStreamEvent::Text {
                text: "完整回答".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "tool",
                "callId": "call_1",
                "name": "soul_echo_search",
                "args": {"q": "星系"},
                "parallel": true
            })),
            Some(TurnStreamEvent::Tool {
                call_id: Some("call_1".into()),
                name: "soul_echo_search".into(),
                args: json!({"q": "星系"}),
                parallel: true,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "tool_result",
                "callId": "call_1",
                "name": "soul_echo_search",
                "ok": true,
                "content": "命中 3 条",
                "parallel": true
            })),
            Some(TurnStreamEvent::ToolResult {
                call_id: Some("call_1".into()),
                name: "soul_echo_search".into(),
                ok: true,
                content: "命中 3 条".into(),
                parallel: true,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "steer_applied",
                "step": 3,
                "count": 2,
                "texts": ["改用只读检索", "简短回答"]
            })),
            Some(TurnStreamEvent::SteerApplied {
                count: 2,
                texts: vec!["改用只读检索".into(), "简短回答".into()],
                step: Some(3),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "step_warning",
                "step": 117,
                "maxSteps": 120,
                "remaining": 3,
                "message": "剩余 3 步"
            })),
            Some(TurnStreamEvent::StepWarning {
                step: 117,
                max_steps: Some(120),
                remaining: 3,
                message: Some("剩余 3 步".into()),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "step_limit",
                "step": 120,
                "maxSteps": 120,
                "canContinue": true,
                "message": "已到步数上限"
            })),
            Some(TurnStreamEvent::StepLimit {
                step: 120,
                max_steps: 120,
                can_continue: true,
                message: Some("已到步数上限".into()),
            })
        );
        // 真实后端 loop.mjs 的 echo_proactive_push（使用 type 而非 kind）
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "type": "echo_proactive_push",
                "sessionId": "s_abc",
                "topicShifted": false,
                "pushed": {
                    "nodeId": "w:101",
                    "ptr": "log:s_abc#seq=9",
                    "snippet": "主动联想原文",
                    "ephemeralWeight": 0.88
                }
            })),
            Some(TurnStreamEvent::HmmPush {
                ptr: "log:s_abc#seq=9".into(),
                snippet: "主动联想原文".into(),
                weight: 0.88,
                node_id: Some("w:101".into()),
                topic_shifted: false,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "huanqi-break",
                "reason": "推理收敛重复",
                "chars": 2400
            })),
            Some(TurnStreamEvent::HuanqiBreak {
                reason: "推理收敛重复".into(),
                chars: Some(2400),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({"kind": "error", "message": "HTTP 402"})),
            Some(TurnStreamEvent::Error {
                message: "HTTP 402".into(),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "end",
                "sessionId": "s_abc",
                "steps": 4,
                "maxSteps": 120,
                "maxStepsReached": false,
                "canContinue": false,
                "aborted": false,
                "loopGuardTriggered": false
            })),
            Some(TurnStreamEvent::End {
                session_id: Some("s_abc".into()),
                steps: Some(4),
                max_steps: Some(120),
                max_steps_reached: false,
                can_continue: false,
                aborted: false,
                loop_guard_triggered: false,
            })
        );
    }

    #[test]
    fn test_v160_all_backend_contracts_deserialize() {
        // 1. Sessions & Frames & Prompt & Steer & Abort
        let sess: SessionsListResponse = serde_json::from_str(
            r#"{"sessions":[{"id":"s_1234","cwd":"workspace","createdAt":1764720000123,"mtime":1764720000456.75,"bytes":4096}]}"#,
        )
        .unwrap();
        assert_eq!(sess.sessions.len(), 1);
        assert_eq!(sess.sessions[0].id, "s_1234");

        let frames: SessionFramesResponse = serde_json::from_str(
            r#"{"header":{"id":"s_1234","type":"session","seq":0},"frames":[{"seq":1,"t":1764720001000,"type":"user","text":"你好"},{"seq":2,"t":1764720002000,"type":"assistant","text":"收到","reasoning":"思考"}],"tail":50,"engine":"rust"}"#,
        )
        .unwrap();
        assert_eq!(frames.frames.len(), 2);
        assert_eq!(frames.frames[0].content_text(), "你好");

        let prompt: PromptPreviewResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_1234","chars":3200,"head":"你是一个持续存在的 agent。"}"#,
        )
        .unwrap();
        assert!(prompt.ok && prompt.chars == 3200);

        let steer: HarnessSteerResponse = serde_json::from_str(
            r#"{"ok":true,"mode":"injected","sessionId":"s_1234","steerId":"steer_1","queueDepth":1}"#,
        )
        .unwrap();
        assert!(steer.ok && steer.mode.as_deref() == Some("injected"));

        let abort: HarnessAbortResponse = serde_json::from_str(
            r#"{"ok":true,"active":true,"aborted":true,"sessionId":"s_1234","reason":"user_aborted"}"#,
        )
        .unwrap();
        assert!(abort.ok && abort.aborted);

        // 2. Events / Outbox / Questions / Waker / Aurabot
        let events: EventsResponse = serde_json::from_str(
            r#"{"bus":{"emitted":10},"scheduler":{"ticks":5},"recent":[],"ingress":{"port":"events-ingress-core","v":1,"mode":"off","ready":false,"enabled":false,"connected":false,"dedupCount":0,"events":{"count":1,"total":1,"items":[{"seq":1,"event_id":"ev_123","source":"onebot","type":"message","chatId":"group:100","raw_ptr":"onebot:ws#1"}]}}}"#,
        )
        .unwrap();
        assert_eq!(
            events
                .ingress
                .as_ref()
                .unwrap()
                .events
                .as_ref()
                .unwrap()
                .items
                .len(),
            1
        );

        let outbox: OutboxResponse = serde_json::from_str(
            r#"{"port":"outbox-core","v":1,"mode":"off","egressMode":"off","configured":false,"closed":false,"tokenSet":false,"actions":["send_group_msg"],"stats":{"sent":0,"deduped":0,"failed":0},"recent":[]}"#,
        )
        .unwrap();
        assert_eq!(outbox.actions.len(), 1);

        let qs: QuestionsResponse = serde_json::from_str(
            r#"{"ok":true,"open":[{"id":"q-1","sessionId":"s_1","question":"继续吗？","options":["是","否"],"urgency":"block","status":"open","delivered":true}],"answered":[]}"#,
        )
        .unwrap();
        assert!(qs.ok && qs.open.len() == 1 && qs.open[0].urgency == "block");

        let waker: WakerResponse = serde_json::from_str(
            r#"{"ok":true,"badge":1,"total":2,"counts":{"act":1,"done":1,"audit":0,"auto":0,"blocked":0},"views":{"act":[{"key":"k1","title":"待拍板","tier":"decide","stage":"pending"}],"done":[],"audit":[],"auto":[],"blocked":[]}}"#,
        )
        .unwrap();
        assert!(waker.ok && waker.views.act.len() == 1);

        let ab: AurabotStatusResponse = serde_json::from_str(
            r#"{"ok":true,"builtin":true,"state":"mounted","ready":true,"mode":"native","reason":"Aurabot 已挂载并运行中","error":""}"#,
        )
        .unwrap();
        assert!(ab.ok && ab.ready && ab.mode.as_deref() == Some("native"));

        // 3. Config / LLM / Setup / Pairing
        let cfg_view: ConfigViewResponse = serde_json::from_str(
            r#"{"ok":true,"exists":true,"groups":[{"id":"llm","name":"模型接入","fields":[{"key":"llm.apiKey","label":"API Key","type":"secret","hasKey":true,"keySource":"dpapi:deepseek-official","display":"已配置"}]}],"stats":{"total":1,"changed":0,"env":0,"restart":1,"unwired":0}}"#,
        )
        .unwrap();
        assert!(cfg_view.ok && cfg_view.groups[0].fields[0].has_key == Some(true));

        let cfg_save: ConfigSaveResponse = serde_json::from_str(
            r#"{"ok":true,"written":true,"changed":[{"key":"llm.model","label":"模型名","before":"a","after":"b","restart":true}],"restartRequired":[],"readBack":{"checked":1,"match":true}}"#,
        )
        .unwrap();
        assert!(cfg_save.ok && cfg_save.written && cfg_save.read_back.unwrap().matched);

        let provs: LlmProvidersResponse = serde_json::from_str(
            r#"{"ok":true,"activeProvider":"deepseek-official","activeModel":"deepseek-chat","providers":[{"id":"deepseek-official","name":"DeepSeek 官方","protocol":"openai","baseUrl":"https://api.deepseek.com","defaultModel":"deepseek-chat","models":["deepseek-chat","deepseek-reasoner"],"configured":true,"keyless":false,"active":true,"preset":true}]}"#,
        )
        .unwrap();
        assert!(provs.ok && provs.providers.len() == 1);

        let models: LlmModelsResponse = serde_json::from_str(
            r#"{"ok":true,"models":[{"id":"deepseek-chat","provider":"deepseek-official","protocol":"openai","model":"deepseek-chat","name":"DeepSeek Chat","configured":true,"inputModalities":["text"],"contextWindow":131072}]}"#,
        )
        .unwrap();
        assert!(models.ok && models.models[0].context_window == Some(131072));

        let setup: SetupStatusResponse = serde_json::from_str(
            r#"{"ok":true,"completed":true,"llm":{"configured":true,"keyless":false,"hasKey":true,"protocol":"openai"},"restartRequired":false,"v4Sessions":12,"host":{"connected":true,"hosts":[{"host":"dsh","caps":["agent"]}],"supported":[]},"dsh":{"enabled":true,"candidates":[]}}"#,
        )
        .unwrap();
        assert!(setup.ok && setup.completed && setup.v4_sessions == 12);

        let pairing: PairingStatusResponse = serde_json::from_str(
            r#"{"ok":true,"enabled":true,"started":true,"auth":"pair","port":7311,"urls":["http://127.0.0.1:7311"],"devices":[{"id":"dev1","label":"Phone","createdAt":"2026-12-03T00:00:00Z"}],"pendingCode":{"expiresAt":"2026-12-03T00:10:00Z","attemptsLeft":30}}"#,
        )
        .unwrap();
        assert!(pairing.ok && pairing.started && pairing.devices.len() == 1);

        let pair_code: PairingCodeResponse = serde_json::from_str(
            r#"{"ok":true,"code":"482910","expiresAt":"2026-12-03T00:10:00Z","ttlSec":600,"urls":["http://127.0.0.1:7311"]}"#,
        )
        .unwrap();
        assert!(pair_code.ok && pair_code.code.as_deref() == Some("482910"));

        // 4. ECHO Authority / Live / IndexSync / Doctor / Sentinel / Diary
        let auth_v: EchoAuthorityViewResponse = serde_json::from_str(
            r#"{"sync":{"configured":true,"enabled":true,"running":false,"stats":{"rounds":3,"imported":2}},"sources":{"available":true,"aligned":true,"rows":[{"sourceId":"s1","namespace":"main","state":"active","counts":{"words":1000,"summaries":20},"aligned":true}]},"issue":null}"#,
        )
        .unwrap();
        assert_eq!(auth_v.sources.as_ref().unwrap().aligned, Some(true));

        let idx_st: IndexSyncStatusResponse = serde_json::from_str(
            r#"{"ok":true,"enabled":true,"intervalMin":10,"running":false,"runs":2,"dbExists":true,"dbBytes":1048576,"writeLock":{"locked":false,"holder":null}}"#,
        )
        .unwrap();
        assert!(idx_st.ok && idx_st.db_exists);

        let doc: EchoDoctorResponse = serde_json::from_str(
            r#"{"ok":true,"cached":true,"ageMs":1200,"overall":"healthy","checks":[{"id":"c1","name":"FTS5","status":"ok","ok":true}]}"#,
        )
        .unwrap();
        assert!(doc.ok && doc.checks.len() == 1);

        let diary_list: DiaryListResponse = serde_json::from_str(
            r#"{"at":"2026-12-03T00:00:00Z","state":{"ok":true,"code":"OK"},"entries":[{"name":"2026-12-03.md","title":"今日记事","size":512,"mtime":1764720000123.5}]}"#,
        )
        .unwrap();
        assert!(diary_list.state.ok && diary_list.entries.len() == 1);

        // 5. Vitals / Organs / Autonomy / Diagnose / Cleanup / HuanqiPanel / Avatars / McpHub
        let vitals: VitalsResponse = serde_json::from_str(
            r#"{"ok":true,"uptimeSec":420,"memMB":96,"heapMB":42,"kernelRssMB":15.4,"kernelReady":true,"sessions":18,"openQuestions":1,"persona":{"chars":12000,"budget":80000}}"#,
        )
        .unwrap();
        assert!(vitals.ok && vitals.kernel_ready && vitals.open_questions == 1);

        let organs: OrgansResponse = serde_json::from_str(
            r#"{"at":"2026-12-03T00:00:00Z","organs":[{"name":"换气","key":"huanqi","value":"0 / 3","note":"平稳","level":"ok"}]}"#,
        )
        .unwrap();
        assert_eq!(organs.organs[0].display_value(), "0 / 3");

        let auto_st: AutonomyResponse = serde_json::from_str(
            r#"{"ok":true,"resolved":true,"phase":"idle","idleMinutes":4.5,"leadSource":"ledger:last-lead","targetSession":"s_1234"}"#,
        )
        .unwrap();
        assert!(auto_st.ok && auto_st.resolved);

        let diag_r: DiagnoseResponse = serde_json::from_str(
            r#"{"ok":true,"session":"s_1234","frames":120,"total":1,"byKind":{"spin":1},"items":[{"kind":"spin","from":10,"to":14,"door":["log:s_1234#seq=10"],"count":3,"why":"绕圈"}]}"#,
        )
        .unwrap();
        assert!(diag_r.ok && diag_r.items.len() == 1);

        let avatars: AvatarsListResponse = serde_json::from_str(
            r#"{"ok":true,"activeId":"default","stageMode":"live2d","avatars":[{"id":"default","name":"默认","kind":"layered-2d","builtin":true,"layers":{"base":"/api/avatars/asset/default/base.png"}}]}"#,
        )
        .unwrap();
        assert!(avatars.ok && avatars.avatars.len() == 1);

        // McpHub 同时测试成功(数字 error)与 503 失败(字符串 error)
        let mcp_ok: McpHubStatusResponse = serde_json::from_str(
            r#"{"ok":true,"total":2,"connected":1,"error":1,"disconnected":0,"totalTools":6,"servers":[{"id":"fs","name":"FS","transport":"stdio","enabled":true,"status":"connected","toolCount":6,"tools":[{"name":"read","registeredName":"mcp_fs__read"}]}]}"#,
        )
        .unwrap();
        assert!(mcp_ok.ok && mcp_ok.error_count() == 1 && mcp_ok.error_message().is_none());

        let mcp_err: McpHubStatusResponse = serde_json::from_str(
            r#"{"ok":false,"error":"MCP Client Hub 未挂载"}"#,
        )
        .unwrap();
        assert!(!mcp_err.ok && mcp_err.error_message() == Some("MCP Client Hub 未挂载"));
    }

    #[test]
    fn test_v160_qq_compact_and_federation_workspace_models() {
        let probe: QqProbeResponse = serde_json::from_str(
            r#"{"ok":true,"status":"ready","http":{"url":"http://127.0.0.1:3000","reachable":true,"statusCode":200,"latencyMs":12},"ws":{"url":"ws://127.0.0.1:3001","reachable":true,"latencyMs":4},"login":{"loggedIn":true,"userId":"10001","nickname":"DemoBot"},"hasToken":true,"tokenEnv":"AGENT_SOUL_ONEBOT_TOKEN","tokenSource":"config-env","configSource":"config.json","hint":"QQ 网关已完全就绪","nextAction":"ready"}"#,
        )
        .unwrap();
        assert!(probe.ok && probe.status == "ready");
        assert!(probe.login.as_ref().unwrap().logged_in);

        let conn: QqConnectResponse = serde_json::from_str(
            r#"{"ok":true,"connected":true,"status":"ready","steps":[{"id":"probe_gateway","ok":true,"status":"ready","detail":"探测通过"},{"id":"reconnect_ingress","ok":true,"reconnected":true,"detail":"已重连"}],"config":{"ingressMode":"direct-ws","wsUrl":"ws://127.0.0.1:3001","egressMode":"onebot-http","httpUrl":"http://127.0.0.1:3000","tokenEnv":"AGENT_SOUL_ONEBOT_TOKEN","hasToken":true,"aurabotEnabled":true,"aurabotRuntime":"native"},"nextAction":"connected","hint":"已打通"}"#,
        )
        .unwrap();
        assert!(conn.ok && conn.connected && conn.steps.len() == 2);

        let compact: HarnessCompactResponse = serde_json::from_str(
            r#"{"ok":true,"mode":"native","sessionId":"s_1","compacted":true,"summarySeq":20,"compactedFrames":16,"keptTailFrames":8,"beforeTokens":14000,"afterTokens":4200,"savedTokens":9800,"ptr":"log:s_1#seq=1..16"}"#,
        )
        .unwrap();
        assert!(compact.ok && compact.compacted && compact.saved_tokens == 9800);

        let ws: FederationWorkspacesResponse = serde_json::from_str(
            r#"{"ok":true,"hostWorkspaces":{"antigravity":{"host":"antigravity","workspace":"workspace/demo","projectId":"proj-1","defaultSessionId":"sess-1","autoHeal":true,"online":true}},"routes":[{"routeKey":"antigravity::workspace/demo","host":"antigravity","workspace":"workspace/demo","lastResolvedSessionId":"sess-1","healedCount":1}],"stats":{"totalDeliveries":3,"succeeded":2,"healed":1,"queuedOffline":1,"failed":0}}"#,
        )
        .unwrap();
        assert!(ws.ok && ws.host_workspaces.contains_key("antigravity") && ws.routes.len() == 1);

        let generic: GenericActionResponse = serde_json::from_str(
            r#"{"ok":true,"host":"antigravity","message":"已保存"}"#,
        )
        .unwrap();
        assert!(generic.ok && generic.host.as_deref() == Some("antigravity"));

        let deliver: FederationDeliverResponse = serde_json::from_str(
            r#"{"ok":true,"delivered":true,"host":"dsh","channel":"chat/send","healed":true,"healAction":"spawned-dsh-session","resolvedSessionId":"session-new-1","redacted":false}"#,
        )
        .unwrap();
        assert!(deliver.ok && deliver.delivered && deliver.healed);
    }
}
