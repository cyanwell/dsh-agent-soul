use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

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
    #[serde(default)]
    pub ui: Option<PluginUiMeta>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUiMeta {
    #[serde(default)]
    pub native_panel: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    #[serde(default)]
    pub nav_label: Option<String>,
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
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
    /// v2.0.0 每步 Prompt Prefix Cache 稳定性 + 服务端缓存命中率 + 六槽位分布遥测事件
    CacheTelemetry(CacheTelemetrySnapshot),
    /// 独立常驻桌宠流式动作反应事件（首字 [act:xxx] 拦截或兜底动作）
    CompanionAction {
        action: String,
        shy: bool,
        source: String,
    },
    /// Phase 1：路线 A 前台轻伴随模型通过 `delegate_to_backend` 开启/排队后台任务事件
    DelegatedTaskOpened {
        session_id: String,
        task_id: String,
        worker_sid: String,
        emotion: String,
        reply_to_user: String,
        queue_status: String,
    },
    /// 统一权限审批请求事件（原生工具或外部 TurnBackend 经 QuestionStore 发起）
    ApprovalRequest {
        question_id: String,
        question: String,
        detail: String,
        options: Vec<String>,
    },
    /// 统一权限审批处理完成事件
    ApprovalResolved {
        question_id: String,
        decision: String,
        answer: String,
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
            "approval_request" => {
                let options = obj
                    .get("options")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                Some(Self::ApprovalRequest {
                    question_id: obj
                        .get("questionId")
                        .or_else(|| obj.get("question_id"))
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    question: obj
                        .get("question")
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    detail: obj
                        .get("detail")
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    options,
                })
            }
            "approval_resolved" => Some(Self::ApprovalResolved {
                question_id: obj
                    .get("questionId")
                    .or_else(|| obj.get("question_id"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                decision: obj
                    .get("decision")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                answer: obj
                    .get("answer")
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
            }),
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
            "cache_telemetry" => Some(Self::CacheTelemetry(
                CacheTelemetrySnapshot::from_json_value(v),
            )),
            "companion_action" => Some(Self::CompanionAction {
                action: obj
                    .get("action")
                    .and_then(|x| x.as_str())
                    .unwrap_or("idle")
                    .to_string(),
                shy: obj.get("shy").and_then(|x| x.as_bool()).unwrap_or(false),
                source: obj
                    .get("source")
                    .and_then(|x| x.as_str())
                    .unwrap_or("tag")
                    .to_string(),
            }),
            "delegated_task_opened" => Some(Self::DelegatedTaskOpened {
                session_id: obj
                    .get("sessionId")
                    .or_else(|| obj.get("session_id"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                task_id: obj
                    .get("taskId")
                    .or_else(|| obj.get("task_id"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                worker_sid: obj
                    .get("workerSid")
                    .or_else(|| obj.get("worker_sid"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                emotion: obj
                    .get("emotion")
                    .and_then(|x| x.as_str())
                    .unwrap_or("neutral")
                    .to_string(),
                reply_to_user: obj
                    .get("replyToUser")
                    .or_else(|| obj.get("reply_to_user"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                queue_status: obj
                    .get("queueStatus")
                    .or_else(|| obj.get("queue_status"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("running")
                    .to_string(),
            }),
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
    pub role: Option<String>,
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
    /// 该帧附带的用户图片（base64 内嵌视图）
    #[serde(default)]
    pub images: Vec<ImageView>,
    #[serde(default, alias = "event_type")]
    pub event_type: Option<String>,
    #[serde(default, alias = "projected_note")]
    pub projected_note: Option<String>,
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
    /// 是否用户自定义供应商（内置预设为 false）
    #[serde(default)]
    pub custom: bool,
    /// 自定义供应商创建时间（毫秒，内置预设为 0）
    #[serde(default)]
    pub created_at: i64,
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
impl LlmProviderInfo {
    /// 依据服务端返回的 `custom` / `preset` 标志判定是否为自定义供应商，避免前端硬编码内置 ID 表。
    pub fn is_custom_provider(&self) -> bool {
        self.custom || !self.preset
    }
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

/// Phase 3：Live2D Cubism / 2.5D 角色自定义多边形或矩形热区 DTO（对齐后端 `GET /api/avatars`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarHitAreaDto {
    #[serde(default, alias = "Id", deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, alias = "Name", deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, alias = "zone_kind", deserialize_with = "de_null_default")]
    pub zone_kind: String,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub polygon: Vec<[f32; 2]>,
    #[serde(default)]
    pub rect: Option<[f32; 4]>,
    #[serde(default, alias = "action_cue")]
    pub action_cue: Option<String>,
}

/// Phase 3：双脑模式显式切换时可由角色包覆盖的绑骨仪式感动作 Cue。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarCeremonyCuesDto {
    #[serde(default, alias = "enter_focus")]
    pub enter_focus: Option<String>,
    #[serde(default, alias = "leave_focus")]
    pub leave_focus: Option<String>,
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
    #[serde(default, alias = "hit_areas", deserialize_with = "de_null_default")]
    pub hit_areas: Vec<AvatarHitAreaDto>,
    #[serde(default, alias = "ceremony_cues")]
    pub ceremony_cues: Option<AvatarCeremonyCuesDto>,
}

/// Phase 3 类型别名：对齐后端 `/api/avatars` 列表条目命名（与 `AvatarInfo` 完全等价）。
#[allow(dead_code)]
pub type AvatarItem = AvatarInfo;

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

// ── 17. v2.0.0 模型目录 / 思考强度 / Harness 六槽位与前缀缓存遥测 / 3D 星图 / 候选《墨》 / 四域存储 / Soul Ark ──

const DEFAULT_REASONING_LEVELS: [&str; 5] = ["off", "low", "medium", "high", "max"];

#[allow(dead_code)]
fn pick_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(|v| v.as_str()) {
            return Some(s.to_string());
        }
    }
    None
}

#[allow(dead_code)]
fn pick_nonempty_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[allow(dead_code)]
fn pick_bool(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<bool> {
    for k in keys {
        if let Some(b) = obj.get(*k).and_then(|v| v.as_bool()) {
            return Some(b);
        }
    }
    None
}

#[allow(dead_code)]
fn pick_u64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u64> {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(u) = v.as_u64() {
                return Some(u);
            }
            if let Some(i) = v.as_i64() {
                if i >= 0 {
                    return Some(i as u64);
                }
            }
            if let Some(f) = v.as_f64() {
                if f.is_finite() && f >= 0.0 {
                    return Some(f as u64);
                }
            }
        }
    }
    None
}

#[allow(dead_code)]
fn pick_f64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for k in keys {
        if let Some(f) = obj.get(*k).and_then(|v| v.as_f64()) {
            if f.is_finite() {
                return Some(f);
            }
        }
    }
    None
}

/// 17.1 可选模型目录单条元数据（`GET /api/models`，绝不含凭据）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectableModelItem {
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
    pub active: bool,
    #[serde(default)]
    pub supports_reasoning: bool,
    #[serde(default)]
    pub reasoning_efforts: Vec<String>,
    #[serde(default)]
    pub supports_cache: bool,
    #[serde(default)]
    pub context_window: u64,
    #[serde(default)]
    pub max_tokens: u64,
    #[serde(default)]
    pub input_modalities: Vec<String>,
}

/// 17.2 按供应商归类的模型分组（供 UI 下拉选择器分组展示）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectableProviderGroup {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub models: Vec<SelectableModelItem>,
}

/// 17.3 会话级生效模型与 5 档思考强度配置。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionModelConfig {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub reasoning_effort: String,
    #[serde(default)]
    pub permission_mode: String,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// 17.4 `GET /api/models` 响应（同时兼容标准结构对象、数组展开对象与纯数组三种后端形态）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectableModelsResponse {
    pub ok: bool,
    pub active: Option<SessionModelConfig>,
    pub reasoning_levels: Vec<String>,
    pub default_permission_mode: String,
    pub providers: Vec<SelectableProviderGroup>,
    pub models: Vec<SelectableModelItem>,
    pub error: Option<String>,
}

#[allow(dead_code)]
impl SelectableModelsResponse {
    fn group_providers_from_models(models: &[SelectableModelItem]) -> Vec<SelectableProviderGroup> {
        let mut groups: Vec<SelectableProviderGroup> = Vec::new();
        let mut idx_map: HashMap<String, usize> = HashMap::new();
        for item in models {
            let pid = if item.provider.is_empty() {
                "default".to_string()
            } else {
                item.provider.clone()
            };
            if let Some(&pos) = idx_map.get(&pid) {
                if let Some(g) = groups.get_mut(pos) {
                    if item.configured {
                        g.configured = true;
                    }
                    if item.active {
                        g.active = true;
                    }
                    g.models.push(item.clone());
                }
            } else {
                let pos = groups.len();
                idx_map.insert(pid.clone(), pos);
                groups.push(SelectableProviderGroup {
                    id: pid.clone(),
                    name: if item.provider_name.is_empty() {
                        pid
                    } else {
                        item.provider_name.clone()
                    },
                    protocol: item.protocol.clone(),
                    configured: item.configured,
                    active: item.active,
                    models: vec![item.clone()],
                });
            }
        }
        groups
    }

    fn derive_active_from_models(models: &[SelectableModelItem]) -> Option<SessionModelConfig> {
        let picked = models.iter().find(|m| m.active).or_else(|| models.first())?;
        Some(SessionModelConfig {
            provider: picked.provider.clone(),
            provider_name: if picked.provider_name.is_empty() {
                None
            } else {
                Some(picked.provider_name.clone())
            },
            protocol: picked.protocol.clone(),
            model: picked.model.clone(),
            reasoning_effort: if picked.supports_reasoning {
                "medium".to_string()
            } else {
                "off".to_string()
            },
            permission_mode: String::new(),
            updated_at: None,
        })
    }

    fn parse_active_value(v: &Value, models: &[SelectableModelItem]) -> Option<SessionModelConfig> {
        if v.is_null() {
            return None;
        }
        if v.is_object() {
            if let Ok(cfg) = serde_json::from_value::<SessionModelConfig>(v.clone()) {
                if !cfg.model.is_empty() || !cfg.provider.is_empty() {
                    return Some(cfg);
                }
            }
        }
        if let Some(id_str) = v.as_str() {
            if let Some(hit) = models.iter().find(|m| m.id == id_str || m.model == id_str) {
                return Some(SessionModelConfig {
                    provider: hit.provider.clone(),
                    provider_name: if hit.provider_name.is_empty() {
                        None
                    } else {
                        Some(hit.provider_name.clone())
                    },
                    protocol: hit.protocol.clone(),
                    model: hit.model.clone(),
                    reasoning_effort: "off".to_string(),
                    permission_mode: String::new(),
                    updated_at: None,
                });
            }
        }
        None
    }

    fn from_value(v: Value) -> Self {
        let mut resp = Self::default();
        match v {
            Value::Array(arr) => {
                resp.ok = true;
                resp.models = arr
                    .into_iter()
                    .filter_map(|item| serde_json::from_value::<SelectableModelItem>(item).ok())
                    .collect();
            }
            Value::Object(map) => {
                resp.error = pick_nonempty_str(&map, &["error", "message"]);
                resp.ok = pick_bool(&map, &["ok"]).unwrap_or(resp.error.is_none());

                if let Some(arr) = map.get("reasoningLevels").or_else(|| map.get("reasoning_levels")).and_then(|x| x.as_array()) {
                    resp.reasoning_levels = arr
                        .iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect();
                }

                if let Some(dpm) =
                    pick_nonempty_str(&map, &["defaultPermissionMode", "default_permission_mode"])
                {
                    resp.default_permission_mode = dpm;
                }

                if let Some(arr) = map.get("models").and_then(|x| x.as_array()) {
                    resp.models = arr
                        .iter()
                        .filter_map(|x| serde_json::from_value::<SelectableModelItem>(x.clone()).ok())
                        .collect();
                }

                // 兼容 `{ ok: true, ...array }` 展开形态（键为 "0", "1", ...）
                if resp.models.is_empty() {
                    let mut indexed: Vec<(usize, SelectableModelItem)> = Vec::new();
                    for (k, val) in &map {
                        if let Ok(idx) = k.parse::<usize>() {
                            if let Ok(item) = serde_json::from_value::<SelectableModelItem>(val.clone()) {
                                if !item.model.is_empty() || !item.id.is_empty() {
                                    indexed.push((idx, item));
                                }
                            }
                        }
                    }
                    indexed.sort_by_key(|(idx, _)| *idx);
                    resp.models = indexed.into_iter().map(|(_, item)| item).collect();
                }

                if let Some(arr) = map.get("providers").and_then(|x| x.as_array()) {
                    resp.providers = arr
                        .iter()
                        .filter_map(|x| serde_json::from_value::<SelectableProviderGroup>(x.clone()).ok())
                        .collect();
                }

                // 若服务端只按 providers 分组给而未平铺 models，则反向补平
                if resp.models.is_empty() && !resp.providers.is_empty() {
                    for g in &resp.providers {
                        resp.models.extend(g.models.iter().cloned());
                    }
                }

                if let Some(act_val) = map.get("active") {
                    resp.active = Self::parse_active_value(act_val, &resp.models);
                }
            }
            _ => {}
        }

        if resp.reasoning_levels.is_empty() {
            resp.reasoning_levels = DEFAULT_REASONING_LEVELS
                .iter()
                .map(|s| (*s).to_string())
                .collect();
        }
        if resp.providers.is_empty() && !resp.models.is_empty() {
            resp.providers = Self::group_providers_from_models(&resp.models);
        }
        if resp.active.is_none() && !resp.models.is_empty() {
            resp.active = Self::derive_active_from_models(&resp.models);
        }
        resp
    }
}

impl<'de> Deserialize<'de> for SelectableModelsResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(deserializer)?;
        Ok(Self::from_value(v))
    }
}

/// 17.5 `POST /api/harness/model` 请求体。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSessionModelRequest {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
}

/// 17.6 `POST /api/harness/model` 响应（兼容单层与嵌套 `modelConfig.modelConfig` 两种形态）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSessionModelResponse {
    pub ok: bool,
    pub session_id: Option<String>,
    pub model_config: Option<SessionModelConfig>,
    pub code: Option<String>,
    pub reason: Option<String>,
    pub error: Option<String>,
}

impl<'de> Deserialize<'de> for SetSessionModelResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(deserializer)?;
        let Some(map) = v.as_object() else {
            return Ok(Self::default());
        };
        let mut ok = pick_bool(map, &["ok"]).unwrap_or(false);
        let session_id = pick_nonempty_str(map, &["sessionId", "session_id"]);
        let mut error = pick_nonempty_str(map, &["error", "message"]);
        let code = pick_nonempty_str(map, &["code"]);
        let reason = pick_nonempty_str(map, &["reason"]);

        let mut model_config: Option<SessionModelConfig> = None;
        if let Some(mc_val) = map.get("modelConfig").or_else(|| map.get("model_config")) {
            if let Some(mc_obj) = mc_val.as_object() {
                if let Some(inner_ok) = pick_bool(mc_obj, &["ok"]) {
                    if !inner_ok {
                        ok = false;
                        if error.is_none() {
                            error = pick_nonempty_str(mc_obj, &["error", "message"]);
                        }
                    }
                }
                if let Some(inner_mc) = mc_obj
                    .get("modelConfig")
                    .or_else(|| mc_obj.get("model_config"))
                {
                    model_config = serde_json::from_value::<SessionModelConfig>(inner_mc.clone()).ok();
                } else {
                    model_config = serde_json::from_value::<SessionModelConfig>(mc_val.clone()).ok();
                }
            }
        }

        Ok(Self {
            ok,
            session_id,
            model_config,
            code,
            reason,
            error,
        })
    }
}

/// 17.7 `/api/turn` 请求体（支持透传可选 `provider` / `model` / `reasoningEffort`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionTurnOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_action_tag: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_mood: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionAsrPrefsDto {
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub model: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionAsrCapabilitiesDto {
    #[serde(default)]
    pub windows_sapi: bool,
    #[serde(default)]
    pub local_hook_exists: bool,
    #[serde(default)]
    pub local_hook_file: String,
    #[serde(default)]
    pub openai_configured: bool,
    #[serde(default)]
    pub has_api_key: bool,
    #[serde(default)]
    pub key_source: String,
    #[serde(default)]
    pub effective_engine: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionAsrResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub empty: bool,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionDesktopWatchPrefsDto {
    #[serde(default = "default_watch_true")]
    pub enabled: bool,
    #[serde(default = "default_watch_true")]
    pub chatter_enabled: bool,
    #[serde(default = "default_desktop_pace")]
    pub pace: String,
    #[serde(default = "default_watch_true")]
    pub bili_enrich: bool,
    #[serde(default = "default_watch_true")]
    pub media_probe: bool,
    #[serde(default = "default_desktop_host_grace_sec")]
    pub host_idle_grace_sec: u32,
    #[serde(default = "default_desktop_min_stable_sec")]
    pub min_stable_sec: u32,
}

fn default_desktop_pace() -> String {
    "normal".to_string()
}
fn default_desktop_host_grace_sec() -> u32 {
    30
}
fn default_desktop_min_stable_sec() -> u32 {
    120
}

impl Default for CompanionDesktopWatchPrefsDto {
    fn default() -> Self {
        Self {
            enabled: true,
            chatter_enabled: true,
            pace: default_desktop_pace(),
            bili_enrich: true,
            media_probe: true,
            host_idle_grace_sec: default_desktop_host_grace_sec(),
            min_stable_sec: default_desktop_min_stable_sec(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionDesktopReportAckDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub host_idle: bool,
    #[serde(default)]
    pub stability: String,
    #[serde(default)]
    pub scene_key: String,
    #[serde(default)]
    pub scene_label: String,
    #[serde(default)]
    pub remaining_sec: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionWatchPrefsDto {
    #[serde(default = "default_watch_true")]
    pub enabled: bool,
    #[serde(default = "default_watch_llm_mode")]
    pub llm_mode: String,
    #[serde(default = "default_watch_min_turn_sec")]
    pub min_turn_sec: u32,
    #[serde(default = "default_watch_deep_think_sec")]
    pub deep_think_sec: u32,
    #[serde(default = "default_watch_high_freq_tools")]
    pub high_freq_tools: u32,
    #[serde(default = "default_watch_cooldown_sec")]
    pub cooldown_sec: u32,
    #[serde(default = "default_watch_true")]
    pub include_federation: bool,
    #[serde(default)]
    pub include_subtask: bool,
    #[serde(default)]
    pub desktop: CompanionDesktopWatchPrefsDto,
}

fn default_watch_true() -> bool {
    true
}
fn default_watch_llm_mode() -> String {
    "low".to_string()
}
fn default_watch_min_turn_sec() -> u32 {
    10
}
fn default_watch_deep_think_sec() -> u32 {
    15
}
fn default_watch_high_freq_tools() -> u32 {
    5
}
fn default_watch_cooldown_sec() -> u32 {
    60
}

impl Default for CompanionWatchPrefsDto {
    fn default() -> Self {
        Self {
            enabled: true,
            llm_mode: default_watch_llm_mode(),
            min_turn_sec: default_watch_min_turn_sec(),
            deep_think_sec: default_watch_deep_think_sec(),
            high_freq_tools: default_watch_high_freq_tools(),
            cooldown_sec: default_watch_cooldown_sec(),
            include_federation: true,
            include_subtask: false,
            desktop: CompanionDesktopWatchPrefsDto::default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionWatchSessionDto {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub phase_label: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub elapsed_sec: u32,
    #[serde(default)]
    pub step: u32,
    #[serde(default)]
    pub max_steps: u32,
    #[serde(default)]
    pub recent_tools: u32,
    #[serde(default)]
    pub total_tools: u32,
    #[serde(default)]
    pub consecutive_tool_errors: u32,
    #[serde(default)]
    pub expires_at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionWatchReminderSessionDto {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub event_type: String,
    #[serde(default)]
    pub priority: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionWatchReminderDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub ts: u64,
    #[serde(default)]
    pub priority: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub shy: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub via: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub badge: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speak: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_open_main: Option<bool>,
    #[serde(default)]
    pub focus_session_id: String,
    #[serde(default)]
    pub focus_title: String,
    #[serde(default)]
    pub sessions: Vec<CompanionWatchReminderSessionDto>,
    #[serde(default)]
    pub concurrent_active: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionWatchSnapshotDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub ts: u64,
    #[serde(default = "default_watch_true")]
    pub enabled: bool,
    #[serde(default = "default_watch_llm_mode")]
    pub llm_mode: String,
    #[serde(default)]
    pub active_count: u32,
    #[serde(default)]
    pub other_active_count: u32,
    #[serde(default)]
    pub focus: Option<CompanionWatchSessionDto>,
    #[serde(default)]
    pub sessions: Vec<CompanionWatchSessionDto>,
    #[serde(default)]
    pub recent_reminders: Vec<CompanionWatchReminderDto>,
}

fn default_companion_brain_mode() -> String {
    "route_a".to_string()
}

fn default_bus_emit_cooldown() -> u32 {
    10
}

fn default_bus_ask_cooldown() -> u32 {
    60
}

fn default_bus_global_ask_cooldown() -> u32 {
    15
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionBusPrefsDto {
    #[serde(default = "default_watch_true")]
    pub enabled: bool,
    #[serde(default = "default_watch_true")]
    pub allow_llm: bool,
    #[serde(default)]
    pub allow_delegate: bool,
    #[serde(default = "default_bus_emit_cooldown")]
    pub emit_cooldown_sec: u32,
    #[serde(default = "default_bus_ask_cooldown")]
    pub ask_cooldown_sec: u32,
    #[serde(default = "default_bus_global_ask_cooldown")]
    pub global_ask_cooldown_sec: u32,
    #[serde(default)]
    pub muted_sources: Vec<String>,
}

impl Default for CompanionBusPrefsDto {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_llm: true,
            allow_delegate: false,
            emit_cooldown_sec: default_bus_emit_cooldown(),
            ask_cooldown_sec: default_bus_ask_cooldown(),
            global_ask_cooldown_sec: default_bus_global_ask_cooldown(),
            muted_sources: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionPrefsDto {
    #[serde(default)]
    pub persona_mode: String,
    #[serde(default)]
    pub length_preset: String,
    #[serde(default)]
    pub tool_policy: String,
    #[serde(default, alias = "tool_policy_explicit")]
    pub tool_policy_explicit: bool,
    #[serde(default)]
    pub enable_action_tag: bool,
    #[serde(default)]
    pub enable_mood: bool,
    #[serde(default)]
    pub asr: CompanionAsrPrefsDto,
    #[serde(default)]
    pub watch: CompanionWatchPrefsDto,
    #[serde(default)]
    pub bus: CompanionBusPrefsDto,
    #[serde(default = "default_companion_brain_mode", alias = "brain_mode")]
    pub brain_mode: String,
    #[serde(
        default,
        alias = "bound_session_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub bound_session_id: Option<String>,
}

impl Default for CompanionPrefsDto {
    fn default() -> Self {
        Self {
            persona_mode: String::new(),
            length_preset: String::new(),
            tool_policy: String::new(),
            tool_policy_explicit: false,
            enable_action_tag: false,
            enable_mood: false,
            asr: CompanionAsrPrefsDto::default(),
            watch: CompanionWatchPrefsDto::default(),
            bus: CompanionBusPrefsDto::default(),
            brain_mode: default_companion_brain_mode(),
            bound_session_id: None,
        }
    }
}

fn deserialize_string_or_null<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Option::<Value>::deserialize(deserializer)?;
    Ok(match v {
        Some(Value::String(s)) => s,
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    })
}

fn deserialize_opt_string_or_number<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Option::<Value>::deserialize(deserializer)?;
    Ok(match v {
        Some(Value::String(s)) if !s.is_empty() => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

/// Phase 1：后台委派单条任务摘要 DTO（对齐 `GET /api/companion/delegation/status` 与 `delegation-worker.mjs`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedTaskSummaryDto {
    #[serde(default, deserialize_with = "deserialize_string_or_null")]
    pub id: String,
    #[serde(
        default,
        alias = "foreground_sid",
        deserialize_with = "deserialize_string_or_null"
    )]
    pub foreground_sid: String,
    #[serde(
        default,
        alias = "worker_sid",
        deserialize_with = "deserialize_string_or_null"
    )]
    pub worker_sid: String,
    #[serde(default, deserialize_with = "deserialize_string_or_null")]
    pub status: String,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub emotion: Option<String>,
    #[serde(
        default,
        alias = "rawUserInput",
        alias = "raw_user_input",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub preview: Option<String>,
    #[serde(
        default,
        alias = "result_preview",
        alias = "resultText",
        alias = "result_text",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub result_preview: Option<String>,
    #[serde(
        default,
        alias = "summary_note",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub summary_note: Option<String>,
    #[serde(
        default,
        alias = "created_at",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub created_at: Option<String>,
    #[serde(
        default,
        alias = "finished_at",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub finished_at: Option<String>,
    #[serde(
        default,
        alias = "closed_at",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub closed_at: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub error: Option<String>,
}

impl DelegatedTaskSummaryDto {
    /// 优先返回非空的 `result_preview`（来自 `resultText`/`resultPreview`），否则回退到 `summary_note`。
    pub fn effective_result_preview(&self) -> Option<&str> {
        self.result_preview
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.summary_note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    }
}

/// Phase 1：桌宠双脑与后台委派队列全量状态 DTO（对齐 `/api/companion/delegation/status` 与 `/api/companion/state.delegation`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegationStatusDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, alias = "brain_mode")]
    pub brain_mode: Option<String>,
    #[serde(default, alias = "bound_session_id")]
    pub bound_session_id: Option<String>,
    #[serde(default, alias = "worker_sid")]
    pub worker_sid: Option<String>,
    #[serde(default, alias = "modal_expanded")]
    pub modal_expanded: bool,
    #[serde(default, alias = "running_task")]
    pub running_task: Option<DelegatedTaskSummaryDto>,
    #[serde(default, alias = "queued_task")]
    pub queued_task: Option<DelegatedTaskSummaryDto>,
    #[serde(default, alias = "recent_tasks")]
    pub recent_tasks: Vec<DelegatedTaskSummaryDto>,
    #[serde(default, alias = "closed_tasks_since_compact")]
    pub closed_tasks_since_compact: u32,
    #[serde(default, alias = "queue_limit")]
    pub queue_limit: u32,
    #[serde(default)]
    pub error: Option<String>,
}

/// Phase 1：双脑切换 / 委派中止 / 排队替换控制接口通用响应 DTO（兼容扁平 workerStatus 与 403 `status: "rejected"`）。
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegationActionResponseDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, alias = "brain_mode")]
    pub brain_mode: Option<String>,
    #[serde(default, alias = "bound_session_id")]
    pub bound_session_id: Option<String>,
    #[serde(default, alias = "modal_expanded")]
    pub modal_expanded: Option<bool>,
    #[serde(default)]
    pub aborted: Option<bool>,
    #[serde(default)]
    pub replaced: Option<bool>,
    #[serde(default)]
    pub accepted: Option<bool>,
    #[serde(default, alias = "task_id")]
    pub task_id: Option<String>,
    #[serde(default, alias = "worker_sid")]
    pub worker_sid: Option<String>,
    #[serde(default, alias = "queue_status")]
    pub queue_status: Option<String>,
    #[serde(default, alias = "running_task")]
    pub running_task: Option<DelegatedTaskSummaryDto>,
    #[serde(default, alias = "queued_task")]
    pub queued_task: Option<DelegatedTaskSummaryDto>,
    #[serde(default, alias = "recent_tasks")]
    pub recent_tasks: Vec<DelegatedTaskSummaryDto>,
    #[serde(default, alias = "closed_tasks_since_compact")]
    pub closed_tasks_since_compact: Option<u32>,
    #[serde(default, alias = "queue_limit")]
    pub queue_limit: Option<u32>,
    #[serde(default)]
    pub delegation: Option<DelegationStatusDto>,
    #[serde(default)]
    pub status: Option<Value>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl DelegationActionResponseDto {
    /// 统一提取嵌套或扁平返回的委派状态快照，避免误将 `"status": "rejected"` 字符串当成对象解析失败。
    pub fn extract_delegation_status(&self) -> Option<DelegationStatusDto> {
        if let Some(d) = &self.delegation {
            return Some(d.clone());
        }
        if let Some(v) = &self.status {
            if v.is_object() {
                if let Ok(parsed) = serde_json::from_value::<DelegationStatusDto>(v.clone()) {
                    return Some(parsed);
                }
            }
        }
        if self.running_task.is_some()
            || self.queued_task.is_some()
            || !self.recent_tasks.is_empty()
            || self.queue_limit.is_some()
        {
            return Some(DelegationStatusDto {
                ok: self.ok,
                brain_mode: self.brain_mode.clone(),
                bound_session_id: self.bound_session_id.clone(),
                worker_sid: self.worker_sid.clone(),
                modal_expanded: self.modal_expanded.unwrap_or(false),
                running_task: self.running_task.clone(),
                queued_task: self.queued_task.clone(),
                recent_tasks: self.recent_tasks.clone(),
                closed_tasks_since_compact: self.closed_tasks_since_compact.unwrap_or(0),
                queue_limit: self.queue_limit.unwrap_or(2),
                error: self.error.clone(),
            });
        }
        None
    }
}

/// Phase 1：柔接管面板关闭与 0-LLM 回灌接口响应 DTO（`POST /api/companion/delegation/close-modal`）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseModalResponseDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub closed: bool,
    #[serde(default, alias = "task_id")]
    pub task_id: Option<String>,
    #[serde(default, alias = "foreground_sid")]
    pub foreground_sid: Option<String>,
    #[serde(default, alias = "worker_sid")]
    pub worker_sid: Option<String>,
    #[serde(default, alias = "event_seq")]
    pub event_seq: Option<i64>,
    #[serde(default, alias = "injected_summary", alias = "projectedNote")]
    pub injected_summary: Option<String>,
    #[serde(default)]
    pub compacted: bool,
    #[serde(default, alias = "compact_suggested")]
    pub compact_suggested: bool,
    #[serde(default, alias = "closed_tasks_since_compact")]
    pub closed_tasks_since_compact: u32,
    #[serde(default)]
    pub delegation: Option<DelegationStatusDto>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionPersonaResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub has_custom: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub effective_text: String,
    #[serde(default)]
    pub default_fallback: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionBusCommandDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub plugin_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default)]
    pub badge: String,
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionBusStatusDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub command_count: usize,
    #[serde(default)]
    pub commands: Vec<CompanionBusCommandDto>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionBusCommandsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default = "default_watch_true")]
    pub enabled: bool,
    #[serde(default)]
    pub commands: Vec<CompanionBusCommandDto>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionBusInvokeResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub delivered: bool,
    #[serde(default)]
    pub tokens_used: u64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub shy: bool,
    #[serde(default)]
    pub badge: String,
    #[serde(default)]
    pub reminder_id: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub context_recorded: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionStateResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub prefs: CompanionPrefsDto,
    #[serde(default)]
    pub asr_capabilities: CompanionAsrCapabilitiesDto,
    #[serde(default)]
    pub watch_snapshot: Option<CompanionWatchSnapshotDto>,
    #[serde(default)]
    pub delegation: Option<DelegationStatusDto>,
    #[serde(default)]
    pub bus: Option<CompanionBusStatusDto>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Phase 0 跨端共享轻量附件引用 DTO（与 Node Core `AttachmentRef` 逐字节对齐；严禁含 `stagedPath`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRefDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

/// `POST /api/attachments/stage` 响应 DTO（兼容 403 `SOUL_READONLY` 返回的 `why` 字段）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentStageResponseDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<AttachmentRefDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Phase 2：外部非图文件单条只读放行条目 DTO（`POST /api/companion/grant-read-paths`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantedReadPathEntryDto {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default, alias = "display_name")]
    pub display_name: String,
}

/// Phase 2：外部非图文件单条安全拒收条目 DTO（`POST /api/companion/grant-read-paths`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectedReadPathEntryDto {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub code: String,
}

/// Phase 2：`POST /api/companion/grant-read-paths` 响应 DTO（兼容 403 `code: "SOUL_READONLY"`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantReadPathsResponseDto {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub granted: Vec<GrantedReadPathEntryDto>,
    #[serde(default)]
    pub rejected: Vec<RejectedReadPathEntryDto>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRequest {
    #[serde(default)]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    #[serde(default)]
    pub continue_turn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(
        default,
        rename = "reasoningEffort",
        skip_serializing_if = "Option::is_none"
    )]
    pub reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    /// 随消息一并发送的图片（base64 内嵌，空数组时不序列化以兼容历史请求体）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_policy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion_options: Option<CompanionTurnOptions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<AttachmentRefDto>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_read_paths: Vec<String>,
}

/// 一张对话图片：媒体类型 + 纯 base64 数据（不含 data: 前缀）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageView {
    #[serde(default)]
    pub media_type: String,
    #[serde(default)]
    pub data: String,
}

#[allow(dead_code)]
impl TurnRequest {
    pub fn new(
        session_id: String,
        text: Option<String>,
        max_steps: Option<u32>,
        continue_turn: bool,
    ) -> Self {
        Self {
            session_id,
            text,
            max_steps,
            continue_turn,
            provider: None,
            model: None,
            reasoning_effort: None,
            permission_mode: None,
            images: Vec::new(),
            profile: None,
            max_output_tokens: None,
            tool_policy: None,
            companion_options: None,
            attachments: None,
            granted_read_paths: Vec::new(),
        }
    }

    pub fn with_model_override(
        mut self,
        provider: Option<String>,
        model: Option<String>,
        reasoning_effort: Option<String>,
    ) -> Self {
        self.provider = provider;
        self.model = model;
        self.reasoning_effort = reasoning_effort;
        self
    }

    pub fn with_permission_mode(mut self, permission_mode: Option<String>) -> Self {
        self.permission_mode = permission_mode;
        self
    }

    pub fn with_companion(
        mut self,
        tool_policy: Option<String>,
        options: CompanionTurnOptions,
    ) -> Self {
        self.profile = Some("companion".to_string());
        self.tool_policy = tool_policy;
        self.companion_options = Some(options);
        self
    }

    pub fn with_attachments(mut self, attachments: Vec<AttachmentRefDto>) -> Self {
        if attachments.is_empty() {
            self.attachments = None;
        } else {
            self.attachments = Some(attachments);
        }
        self
    }

    pub fn with_attachments_and_grants(
        mut self,
        attachments: Vec<AttachmentRefDto>,
        granted_read_paths: Vec<String>,
    ) -> Self {
        self = self.with_attachments(attachments);
        self.granted_read_paths = granted_read_paths
            .into_iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        self
    }
}

/// 17.8 六槽位实时 Token 分布（① persona / ② manual / ③ index / ④ history / ⑤ material / ⑥ input）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SixSlotBreakdown {
    #[serde(default)]
    pub persona: u64,
    #[serde(default)]
    pub manual: u64,
    #[serde(default)]
    pub index: u64,
    #[serde(default)]
    pub history: u64,
    #[serde(default)]
    pub material: u64,
    #[serde(default)]
    pub input: u64,
}

#[allow(dead_code)]
impl SixSlotBreakdown {
    pub fn total_tokens(&self) -> u64 {
        self.persona
            .saturating_add(self.manual)
            .saturating_add(self.index)
            .saturating_add(self.history)
            .saturating_add(self.material)
            .saturating_add(self.input)
    }
}

/// 17.9 99% Prompt Prefix Cache 遥测快照（同时适配 SSE `cache_telemetry` 与 `GET /api/harness/engine`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheTelemetrySnapshot {
    pub step: u32,
    pub prefix_stable: bool,
    pub prefix_match_tokens: u64,
    pub prefix_match_ratio: f64,
    pub curr_prefix_ratio: f64,
    pub break_reason: Option<String>,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cache_miss_tokens: Option<u64>,
    pub cache_hit_ratio: Option<f64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub six_slot_breakdown: Option<SixSlotBreakdown>,
    pub prefix_cache_mode: Option<String>,
    pub is_first_request: Option<bool>,
    pub prefix_hash: Option<String>,
    pub system_prefix_hash: Option<String>,
    pub tools_hash: Option<String>,
    pub total_context_tokens: u64,
    pub budget_tokens: u64,
    pub watermark_ratio: f64,
    pub provider: Option<String>,
    pub protocol: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub at: Option<String>,
}

#[allow(dead_code)]
impl CacheTelemetrySnapshot {
    /// 优先返回服务端实测缓存命中率，缺失时回退为本地逐字节前缀匹配率。
    pub fn effective_cache_ratio(&self) -> f64 {
        self.cache_hit_ratio.unwrap_or(self.prefix_match_ratio)
    }

    pub fn from_json_value(v: &Value) -> Self {
        let Some(obj) = v.as_object() else {
            return Self::default();
        };
        let usage = obj.get("usage").and_then(|u| u.as_object());

        let input_tokens = pick_u64(obj, &["inputTokens", "input_tokens", "promptTokens"])
            .or_else(|| {
                usage.and_then(|u| pick_u64(u, &["inputTokens", "input_tokens", "promptTokens"]))
            });
        let output_tokens = pick_u64(
            obj,
            &["outputTokens", "output_tokens", "completionTokens"],
        )
        .or_else(|| {
            usage.and_then(|u| {
                pick_u64(u, &["outputTokens", "output_tokens", "completionTokens"])
            })
        });
        let cache_read_tokens = pick_u64(obj, &["cacheReadTokens", "cache_read_tokens"])
            .or_else(|| usage.and_then(|u| pick_u64(u, &["cacheReadTokens", "cache_read_tokens"])))
            .unwrap_or(0);
        let cache_write_tokens = pick_u64(obj, &["cacheWriteTokens", "cache_write_tokens"])
            .or_else(|| {
                usage.and_then(|u| pick_u64(u, &["cacheWriteTokens", "cache_write_tokens"]))
            })
            .unwrap_or(0);
        let cache_miss_tokens = pick_u64(obj, &["cacheMissTokens", "cache_miss_tokens"])
            .or_else(|| usage.and_then(|u| pick_u64(u, &["cacheMissTokens", "cache_miss_tokens"])));
        let cache_hit_ratio = pick_f64(obj, &["cacheHitRatio", "cache_hit_ratio"])
            .or_else(|| usage.and_then(|u| pick_f64(u, &["cacheHitRatio", "cache_hit_ratio"])));

        let six_slot_breakdown = obj
            .get("sixSlotBreakdown")
            .or_else(|| obj.get("six_slot_breakdown"))
            .and_then(|b| {
                if b.is_null() {
                    None
                } else {
                    serde_json::from_value::<SixSlotBreakdown>(b.clone()).ok()
                }
            });

        Self {
            step: pick_u64(obj, &["step"]).unwrap_or(0) as u32,
            prefix_stable: pick_bool(obj, &["prefixStable", "prefix_stable"]).unwrap_or(false),
            prefix_match_tokens: pick_u64(obj, &["prefixMatchTokens", "prefix_match_tokens"])
                .unwrap_or(0),
            prefix_match_ratio: pick_f64(obj, &["prefixMatchRatio", "prefix_match_ratio"])
                .unwrap_or(0.0),
            curr_prefix_ratio: pick_f64(obj, &["currPrefixRatio", "curr_prefix_ratio"])
                .unwrap_or(0.0),
            break_reason: pick_nonempty_str(obj, &["breakReason", "break_reason"]),
            cache_read_tokens,
            cache_write_tokens,
            cache_miss_tokens,
            cache_hit_ratio,
            input_tokens,
            output_tokens,
            six_slot_breakdown,
            prefix_cache_mode: pick_nonempty_str(obj, &["prefixCacheMode", "prefix_cache_mode"]),
            is_first_request: pick_bool(obj, &["isFirstRequest", "is_first_request"]),
            prefix_hash: pick_nonempty_str(obj, &["prefixHash", "prefix_hash"]),
            system_prefix_hash: pick_nonempty_str(
                obj,
                &["systemPrefixHash", "system_prefix_hash"],
            ),
            tools_hash: pick_nonempty_str(obj, &["toolsHash", "tools_hash"]),
            total_context_tokens: pick_u64(obj, &["totalContextTokens", "total_context_tokens"])
                .unwrap_or(0),
            budget_tokens: pick_u64(obj, &["budgetTokens", "budget_tokens"]).unwrap_or(0),
            watermark_ratio: pick_f64(obj, &["watermarkRatio", "watermark_ratio"]).unwrap_or(0.0),
            provider: pick_nonempty_str(obj, &["provider"]),
            protocol: pick_nonempty_str(obj, &["protocol"])
                .or_else(|| usage.and_then(|u| pick_nonempty_str(u, &["protocol"]))),
            model: pick_nonempty_str(obj, &["model"]),
            reasoning_effort: pick_nonempty_str(obj, &["reasoningEffort", "reasoning_effort"]),
            at: pick_nonempty_str(obj, &["at", "updatedAt"]),
        }
    }
}

impl<'de> Deserialize<'de> for CacheTelemetrySnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(deserializer)?;
        Ok(Self::from_json_value(&v))
    }
}

/// 17.10 活跃回合简报（`SessionEngineSnapshot.turn`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessActiveTurnBrief {
    #[serde(default)]
    pub turn_id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub step: u32,
    #[serde(default)]
    pub steps: u32,
    #[serde(default)]
    pub max_steps: u32,
    #[serde(default)]
    pub elapsed_ms: u64,
}

/// 17.11 子会话委派树节点（同时兼容 `label`/`task` 与 `endedAt`/`finishedAt`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessSubtaskItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub parent_session_id: Option<String>,
    #[serde(default)]
    pub depth: u32,
    #[serde(default, alias = "task")]
    pub label: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub steps: u32,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default, alias = "finishedAt")]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub abort_reason: Option<String>,
    #[serde(default)]
    pub children: Vec<HarnessSubtaskItem>,
}

/// 17.12 `GET /api/harness/engine?sessionId=...` 会话引擎全量快照。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEngineSnapshot {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub turn: Option<HarnessActiveTurnBrief>,
    #[serde(default)]
    pub model_config: Option<SessionModelConfig>,
    #[serde(default)]
    pub cache: Option<CacheTelemetrySnapshot>,
    #[serde(default)]
    pub six_slot_breakdown: Option<SixSlotBreakdown>,
    #[serde(default)]
    pub subtasks: Vec<HarnessSubtaskItem>,
    #[serde(default)]
    pub subtask_counts: Option<HarnessSubtasks>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// 17.13 图记忆 3D 星图拓扑节点（`GET /api/echo/graph/topology`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphTopologyNode {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sid: Option<String>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
    #[serde(default)]
    pub t_ms: Option<i64>,
    #[serde(default)]
    pub calls: u64,
    #[serde(default)]
    pub damping: f64,
    #[serde(default)]
    pub degree: usize,
    #[serde(default)]
    pub weight: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub ptr: String,
    #[serde(default)]
    pub active_pulse: f64,
    #[serde(default)]
    pub is_primary_chain: bool,
}

/// 17.14 图记忆 3D 星图拓扑边（无悬空边，标明跨会话/跨平台属性）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphTopologyEdge {
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    pub dst: String,
    #[serde(default)]
    pub src_sid: Option<String>,
    #[serde(default)]
    pub src_node_id: Option<String>,
    #[serde(default)]
    pub dst_sid: Option<String>,
    #[serde(default)]
    pub dst_node_id: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub weight: f64,
    #[serde(default)]
    pub cross_session: bool,
    #[serde(default)]
    pub cross_platform: bool,
}

/// 17.15 单类边详细统计（`stats.edgesByKind.<kind>`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdgeKindStat {
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub ratio: f64,
    #[serde(default)]
    pub cross_platform: usize,
}

/// 17.16 图记忆 3D 星图全局统计（同时填充 `edges_by_kind` 与扁平 `edge_counts`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphTopologyStats {
    pub total_nodes: usize,
    pub total_edges: usize,
    pub sampled_nodes: usize,
    pub sampled_edges: usize,
    pub cross_platform_edges: usize,
    pub sampled_cross_platform_edges: usize,
    pub active_session_id: Option<String>,
    pub active_pulse_nodes: usize,
    pub damped_nodes: usize,
    pub nodes_by_kind: HashMap<String, usize>,
    pub nodes_by_source: HashMap<String, usize>,
    pub edges_by_kind: HashMap<String, GraphEdgeKindStat>,
    pub edge_counts: HashMap<String, usize>,
}

impl<'de> Deserialize<'de> for GraphTopologyStats {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(deserializer)?;
        let Some(obj) = v.as_object() else {
            return Ok(Self::default());
        };

        let parse_usize_map = |field: &str| -> HashMap<String, usize> {
            let mut out = HashMap::new();
            if let Some(m) = obj.get(field).and_then(|x| x.as_object()) {
                for (k, val) in m {
                    if let Some(n) = val.as_u64() {
                        out.insert(k.clone(), n as usize);
                    }
                }
            }
            out
        };

        let mut edges_by_kind: HashMap<String, GraphEdgeKindStat> = HashMap::new();
        if let Some(m) = obj
            .get("edgesByKind")
            .or_else(|| obj.get("edges_by_kind"))
            .and_then(|x| x.as_object())
        {
            for (k, val) in m {
                if let Some(n) = val.as_u64() {
                    edges_by_kind.insert(
                        k.clone(),
                        GraphEdgeKindStat {
                            count: n as usize,
                            ratio: 0.0,
                            cross_platform: 0,
                        },
                    );
                } else if let Ok(st) = serde_json::from_value::<GraphEdgeKindStat>(val.clone()) {
                    edges_by_kind.insert(k.clone(), st);
                }
            }
        }

        let mut edge_counts = parse_usize_map("edgeCounts");
        if edge_counts.is_empty() {
            edge_counts = parse_usize_map("edge_counts");
        }
        if edge_counts.is_empty() && !edges_by_kind.is_empty() {
            for (k, st) in &edges_by_kind {
                edge_counts.insert(k.clone(), st.count);
            }
        }

        Ok(Self {
            total_nodes: pick_u64(obj, &["totalNodes", "total_nodes"]).unwrap_or(0) as usize,
            total_edges: pick_u64(obj, &["totalEdges", "total_edges"]).unwrap_or(0) as usize,
            sampled_nodes: pick_u64(obj, &["sampledNodes", "sampled_nodes"]).unwrap_or(0) as usize,
            sampled_edges: pick_u64(obj, &["sampledEdges", "sampled_edges"]).unwrap_or(0) as usize,
            cross_platform_edges: pick_u64(
                obj,
                &["crossPlatformEdges", "cross_platform_edges"],
            )
            .unwrap_or(0) as usize,
            sampled_cross_platform_edges: pick_u64(
                obj,
                &["sampledCrossPlatformEdges", "sampled_cross_platform_edges"],
            )
            .unwrap_or(0) as usize,
            active_session_id: pick_nonempty_str(obj, &["activeSessionId", "active_session_id"]),
            active_pulse_nodes: pick_u64(obj, &["activePulseNodes", "active_pulse_nodes"])
                .unwrap_or(0) as usize,
            damped_nodes: pick_u64(obj, &["dampedNodes", "damped_nodes"]).unwrap_or(0) as usize,
            nodes_by_kind: parse_usize_map("nodesByKind"),
            nodes_by_source: parse_usize_map("nodesBySource"),
            edges_by_kind,
            edge_counts,
        })
    }
}

/// 17.17 `GET /api/echo/graph/topology` 响应。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphTopologyResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub graph_ready: bool,
    #[serde(default)]
    pub degraded: bool,
    #[serde(default)]
    pub nodes: Vec<GraphTopologyNode>,
    #[serde(default)]
    pub edges: Vec<GraphTopologyEdge>,
    #[serde(default)]
    pub stats: GraphTopologyStats,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// 17.18 `POST /api/echo/graph/enrich` 汇总计数。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEnrichTotals {
    #[serde(default)]
    pub nodes_upserted: usize,
    #[serde(default)]
    pub edges_upserted: usize,
    #[serde(default)]
    pub cross_platform_edges: usize,
}

/// 17.19 `POST /api/echo/graph/enrich` 跨平台织网构建响应。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEnrichResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub written: bool,
    #[serde(default)]
    pub interrupted: bool,
    #[serde(default)]
    pub mo_anchor: Option<Value>,
    #[serde(default)]
    pub semantic_bridge: Option<Value>,
    #[serde(default)]
    pub co_entity: Option<Value>,
    #[serde(default)]
    pub totals: Option<GraphEnrichTotals>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// 17.20 HMM 候选《墨》条目（`GET /api/echo/hmm/candidates`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmCandidateItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default, rename = "type")]
    pub r#type: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, rename = "ref")]
    pub r#ref: Option<String>,
    #[serde(default)]
    pub feel: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub decided_at: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub chain_id: Option<String>,
    #[serde(default)]
    pub stage_version: Option<u32>,
    #[serde(default)]
    pub primary_ptr: Option<String>,
    #[serde(default)]
    pub cross_platform: bool,
    #[serde(default)]
    pub source_terms: Vec<String>,
    #[serde(default)]
    pub ledger_row_id: Option<i64>,
}

/// 17.21 `GET /api/echo/hmm/candidates` 响应。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmCandidatesResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub total_matched: usize,
    #[serde(default)]
    pub pending_count: usize,
    #[serde(default)]
    pub candidates: Vec<HmmCandidateItem>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// 17.22 `POST /api/echo/hmm/candidates/decide` 响应。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HmmCandidateDecideResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<String>,
    #[serde(default)]
    pub decision: Option<String>,
    #[serde(default)]
    pub candidate: Option<HmmCandidateItem>,
    #[serde(default)]
    pub ledger_row: Option<LedgerItem>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub ms: Option<u64>,
}

/// 17.23 四域分层存储健康域指标结构体组（`GET /api/storage/health`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageHotMetaDomain {
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub wal_bytes: u64,
    #[serde(default)]
    pub shm_bytes: u64,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub page_size: u64,
    #[serde(default)]
    pub page_count: u64,
    #[serde(default)]
    pub freelist_count: u64,
    #[serde(default)]
    pub freelist_bytes: u64,
    #[serde(default)]
    pub journal_mode: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageVectorsDomain {
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub wal_bytes: u64,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub isolated: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageGraphDomain {
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub wal_bytes: u64,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub external_present: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageArchiveShardInfo {
    #[serde(default)]
    pub quarter: String,
    #[serde(default)]
    pub shard_id: String,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub words_count: u64,
    #[serde(default)]
    pub frames_count: u64,
    #[serde(default)]
    pub min_t: Option<String>,
    #[serde(default)]
    pub max_t: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageArchivesDomain {
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub shard_count: usize,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub shards: Vec<StorageArchiveShardInfo>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageDomainsBreakdown {
    #[serde(default)]
    pub hot_meta: StorageHotMetaDomain,
    #[serde(default)]
    pub vectors: StorageVectorsDomain,
    #[serde(default)]
    pub graph: StorageGraphDomain,
    #[serde(default)]
    pub archives: StorageArchivesDomain,
    #[serde(default)]
    pub total_library_bytes: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageDeprecatedModelInfo {
    #[serde(default)]
    pub model_key: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub granularity: Option<String>,
    #[serde(default)]
    pub window_rows: u64,
    #[serde(default)]
    pub word_rows: u64,
    #[serde(default)]
    pub total_rows: u64,
    #[serde(default)]
    pub estimated_bytes: u64,
    #[serde(default)]
    pub reason: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageVectorsHealth {
    #[serde(default)]
    pub embedded_vectors_in_meta: bool,
    #[serde(default)]
    pub meta_window_rows: u64,
    #[serde(default)]
    pub meta_word_rows: u64,
    #[serde(default)]
    pub active_model_keys: Vec<String>,
    #[serde(default)]
    pub deprecated_models_count: usize,
    #[serde(default)]
    pub deprecated_rows_in_meta: u64,
    #[serde(default)]
    pub deprecated_models: Vec<StorageDeprecatedModelInfo>,
    #[serde(default)]
    pub external_vectors: Option<Value>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageLegacyGraphHealth {
    #[serde(default)]
    pub has_legacy_graph_tables: bool,
    #[serde(default)]
    pub tables: Option<Value>,
    #[serde(default)]
    pub word_rowid_cursor: Option<i64>,
    #[serde(default)]
    pub meta_words_max_rowid: u64,
    #[serde(default)]
    pub lag_rows: u64,
    #[serde(default)]
    pub external_graph_present: bool,
    #[serde(default)]
    pub can_safely_retire: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageAnalyzeHealth {
    #[serde(default)]
    pub analyzed: bool,
    #[serde(default)]
    pub has_stat1_table: bool,
    #[serde(default)]
    pub stat1_rows: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageReclaimEstimate {
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub deprecated_vectors_bytes: u64,
    #[serde(default)]
    pub extracted_active_vectors_bytes: u64,
    #[serde(default)]
    pub legacy_embedded_graph_bytes: u64,
    #[serde(default)]
    pub fts_external_content_savings_bytes: u64,
    #[serde(default)]
    pub cold_archive_moved_from_hot_bytes: u64,
    #[serde(default)]
    pub freelist_bytes: u64,
    #[serde(default)]
    pub estimated_hot_meta_shrink_bytes: u64,
    #[serde(default)]
    pub estimated_hot_meta_after_bytes: u64,
    #[serde(default)]
    pub estimated_net_disk_savings_bytes: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageRecommendation {
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
}

/// 17.24 `GET /api/storage/health` 四域分层存储健康体检响应（带 `extra` 宽容兜底不崩）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TieredStorageHealthResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub tier_status: Option<String>,
    #[serde(default)]
    pub domains: Option<StorageDomainsBreakdown>,
    #[serde(default)]
    pub vectors_health: Option<StorageVectorsHealth>,
    #[serde(default)]
    pub legacy_graph_health: Option<StorageLegacyGraphHealth>,
    #[serde(default)]
    pub fts_health: Option<Value>,
    #[serde(default)]
    pub analyze_health: Option<StorageAnalyzeHealth>,
    #[serde(default)]
    pub tier_distribution: Option<Value>,
    #[serde(default)]
    pub reclaim_estimate: Option<StorageReclaimEstimate>,
    #[serde(default)]
    pub recommendations: Vec<StorageRecommendation>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// 17.25 `POST /api/storage/maintain` 响应（`ANALYZE` + `PRAGMA optimize`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageMaintainResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub skipped: bool,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub stat1_rows: u64,
    #[serde(default)]
    pub page_size: u64,
    #[serde(default)]
    pub page_count: u64,
    #[serde(default)]
    pub freelist_count: u64,
    #[serde(default)]
    pub db_bytes: u64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// 17.26 Soul Ark 灵魂方舟统一响应（适配 `export` / `verify` / `import` 三路由）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoulArkResponse {
    pub ok: bool,
    pub exported: bool,
    pub imported: bool,
    pub dry_run: bool,
    pub blocked: bool,
    pub ark_id: Option<String>,
    pub ark_path: Option<String>,
    pub target_dir: Option<String>,
    pub manifest_path: Option<String>,
    pub receipt_path: Option<String>,
    pub manifest_sha256: Option<String>,
    pub valid: Option<bool>,
    pub credential_leak_count: Option<usize>,
    pub files_checked: Option<usize>,
    pub counts: Option<Value>,
    pub manifest: Option<Value>,
    pub verification: Option<Value>,
    pub errors: Vec<String>,
    pub error: Option<String>,
    pub code: Option<String>,
    pub reason: Option<String>,
}

impl<'de> Deserialize<'de> for SoulArkResponse {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = Value::deserialize(deserializer)?;
        let Some(obj) = v.as_object() else {
            return Ok(Self::default());
        };

        let ok = pick_bool(obj, &["ok"]).unwrap_or(false);
        let exported = pick_bool(obj, &["exported"]).unwrap_or(false);
        let imported = pick_bool(obj, &["imported"]).unwrap_or(false);
        let dry_run = pick_bool(obj, &["dryRun", "dry_run"]).unwrap_or(false);
        let blocked = pick_bool(obj, &["blocked"]).unwrap_or(false);
        let manifest = obj.get("manifest").filter(|x| !x.is_null()).cloned();
        let verification = obj.get("verification").filter(|x| !x.is_null()).cloned();
        let manifest_obj = manifest.as_ref().and_then(|x| x.as_object());
        let verify_obj = verification.as_ref().and_then(|x| x.as_object());

        let ark_id = pick_nonempty_str(obj, &["arkId", "ark_id"])
            .or_else(|| manifest_obj.and_then(|m| pick_nonempty_str(m, &["arkId", "ark_id"])))
            .or_else(|| verify_obj.and_then(|m| pick_nonempty_str(m, &["arkId", "ark_id"])));
        let ark_path = pick_nonempty_str(obj, &["arkPath", "ark_path"])
            .or_else(|| verify_obj.and_then(|m| pick_nonempty_str(m, &["arkPath", "ark_path"])));
        let target_dir = pick_nonempty_str(obj, &["targetDir", "target_dir"]);
        let manifest_path = pick_nonempty_str(obj, &["manifestPath", "manifest_path"]);
        let receipt_path = pick_nonempty_str(obj, &["receiptPath", "receipt_path"]);

        let manifest_sha256 = pick_nonempty_str(obj, &["manifestSha256", "manifest_sha256"])
            .or_else(|| {
                manifest_obj.and_then(|m| pick_nonempty_str(m, &["manifestSha256", "manifest_sha256"]))
            });

        let valid = pick_bool(obj, &["valid"])
            .or_else(|| verify_obj.and_then(|m| pick_bool(m, &["valid"])))
            .or_else(|| if exported && ok { Some(true) } else { None });

        let credential_leak_count =
            pick_u64(obj, &["credentialLeakCount", "credential_leak_count"])
                .map(|n| n as usize)
                .or_else(|| {
                    verify_obj
                        .and_then(|m| pick_u64(m, &["credentialLeakCount", "credential_leak_count"]))
                        .map(|n| n as usize)
                })
                .or_else(|| {
                    manifest_obj
                        .and_then(|m| m.get("credentialScan"))
                        .and_then(|cs| cs.as_object())
                        .and_then(|cs| pick_u64(cs, &["findings"]))
                        .map(|n| n as usize)
                })
                .or_else(|| {
                    obj.get("findings")
                        .and_then(|f| f.as_array())
                        .map(|arr| arr.len())
                });

        let files_checked = pick_u64(obj, &["filesChecked", "files_checked"])
            .map(|n| n as usize)
            .or_else(|| {
                verify_obj
                    .and_then(|m| pick_u64(m, &["filesChecked", "files_checked"]))
                    .map(|n| n as usize)
            });

        let counts = obj
            .get("counts")
            .filter(|x| !x.is_null())
            .cloned()
            .or_else(|| {
                manifest_obj
                    .and_then(|m| m.get("counts"))
                    .filter(|x| !x.is_null())
                    .cloned()
            })
            .or_else(|| {
                verify_obj
                    .and_then(|m| m.get("counts"))
                    .filter(|x| !x.is_null())
                    .cloned()
            });

        let errors: Vec<String> = obj
            .get("errors")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let error = pick_nonempty_str(obj, &["error", "message"]).or_else(|| {
            if errors.is_empty() {
                None
            } else {
                Some(errors.join("；"))
            }
        });
        let code = pick_nonempty_str(obj, &["code"]);
        let reason = pick_nonempty_str(obj, &["reason"]);

        Ok(Self {
            ok,
            exported,
            imported,
            dry_run,
            blocked,
            ark_id,
            ark_path,
            target_dir,
            manifest_path,
            receipt_path,
            manifest_sha256,
            valid,
            credential_leak_count,
            files_checked,
            counts,
            manifest,
            verification,
            errors,
            error,
            code,
            reason,
        })
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 8. 插件扩展工作台数据契约：既视感 3.0 (DejaVu) 与 智能体委员会 (Committee / Swarm)
// ════════════════════════════════════════════════════════════════════════════

fn de_null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn de_string_or_num<'de, D>(d: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s),
        Some(other) => Ok(other.to_string()),
    }
}

fn de_dag_waves<'de, D>(d: D) -> Result<Vec<CommitteeDagWave>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum WaveItem {
        Obj(CommitteeDagWave),
        Arr(Vec<String>),
    }
    let items = Option::<Vec<WaveItem>>::deserialize(d)?.unwrap_or_default();
    Ok(items
        .into_iter()
        .enumerate()
        .map(|(idx, item)| match item {
            WaveItem::Obj(w) => w,
            WaveItem::Arr(nodes) => CommitteeDagWave { wave: idx, nodes },
        })
        .collect())
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuStatusResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub engine: Option<DejaVuEngineStatus>,
    #[serde(default)]
    pub worker: Option<DejaVuWorkerStatus>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub counts: DejaVuCounts,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuEngineStatus {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ready: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub device: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_cards_loaded: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub stats: DejaVuEngineStats,
    #[serde(default, deserialize_with = "de_null_default")]
    pub params: DejaVuEngineParams,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuEngineStats {
    #[serde(default)]
    pub total_queries: u64,
    #[serde(default)]
    pub total_hits: u64,
    #[serde(default)]
    pub total_filtered: u64,
    #[serde(default)]
    pub total_cooled: u64,
    #[serde(default)]
    pub last_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuEngineParams {
    #[serde(default)]
    pub s1_min: f64,
    #[serde(default)]
    pub short_s1_min: f64,
    #[serde(default)]
    pub z_min: f64,
    #[serde(default)]
    pub t_max_status: f64,
    #[serde(default)]
    pub t_max_belief: f64,
    #[serde(default)]
    pub half_life_days: f64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuWorkerStatus {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub llm_ready: bool,
    #[serde(default)]
    pub interval_sec: u64,
    #[serde(default)]
    pub idle_minutes: u64,
    #[serde(default)]
    pub stats: DejaVuWorkerStats,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuWorkerStats {
    #[serde(default)]
    pub rounds: u64,
    #[serde(default)]
    pub episodes_processed: u64,
    #[serde(default)]
    pub cards_updated: u64,
    #[serde(default)]
    pub cards_flipped: u64,
    #[serde(default)]
    pub seeds_added: u64,
    #[serde(default)]
    pub seeds_incubated: u64,
    #[serde(default)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub last_code: Option<String>,
    #[serde(default)]
    pub watermark_rowid: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuCounts {
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub archived: usize,
    #[serde(default)]
    pub seeds: usize,
    #[serde(default)]
    pub events: usize,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuCardsResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cards: Vec<DejaVuCard>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuCard {
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scope: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub current_text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub updated_at: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub confirm_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub conflict_score: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub threshold: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub pending_text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub pending_ptr: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub evidence_ptrs: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub history: Vec<DejaVuCardHistory>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuCardHistory {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub valid_from: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub valid_until: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub reason: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub trigger_ptr: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuRecallResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hit: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub card_id: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub score: Option<f64>,
    #[serde(default)]
    pub z: Option<f64>,
    #[serde(default)]
    pub gap12: Option<f64>,
    #[serde(default)]
    pub top: Option<DejaVuRecallTop>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuRecallTop {
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub s1: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub z: f64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuSeedsResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub seeds: Vec<DejaVuSeed>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuSeed {
    #[serde(default, deserialize_with = "de_null_default")]
    pub seed_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub seed_topic: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub note: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub session_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub created_at: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub trigger_ptr: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuEventsResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub events: Vec<DejaVuEvent>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuEvent {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub at: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub session_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub raw_relation: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub eff_relation: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hardness: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub delta_score: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub score_after: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub threshold: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub action: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub candidate: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub trigger_ptr: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuContinuityStatusResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub arm: DejaVuContinuityArm,
    #[serde(default)]
    pub remaining_sec: Option<u64>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub main_sessions: Vec<DejaVuMainSession>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub logs: Vec<DejaVuContinuityLog>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuContinuityArm {
    #[serde(default, deserialize_with = "de_null_default")]
    pub armed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub mode: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub target_host: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub source_summary: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub payload_text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub est_tokens: u64,
    #[serde(default)]
    pub armed_at: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuMainSession {
    #[serde(default, deserialize_with = "de_null_default")]
    pub session_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub host: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub clean_turns: usize,
    #[serde(default)]
    pub last_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_user_preview: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuContinuityLog {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub at: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub host: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub session_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub mode: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub source_summary: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub chars: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub est_tokens: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub first_user_preview: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuContinuityPreviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub mode: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub source_summary: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub chars: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub est_tokens: u64,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuActionResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
    #[serde(default)]
    pub deleted: Option<String>,
    #[serde(default)]
    pub result: Option<Value>,
}

// ── 智能体委员会 (Agent Committee) 与 Soul Swarm ─────────────────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeOverviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hosts: HashMap<String, CommitteeHostInfo>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub committees: Vec<CommitteeSummary>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeHostInfo {
    #[serde(default, deserialize_with = "de_null_default")]
    pub online: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeSummary {
    #[serde(default, deserialize_with = "de_null_default")]
    pub committee_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub swarm_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub phase: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deliberation_mode: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub acceptance_profile: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic: String,
    #[serde(default)]
    pub chair: Option<CommitteeChair>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub member_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deliberation_round: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub discussion_round: usize,
    #[serde(default)]
    pub deliberation_outcome: Option<String>,
    #[serde(default)]
    pub audit_verdict: Option<String>,
    #[serde(default)]
    pub dag: Option<CommitteeDagBrief>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeChair {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub host: String,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDagBrief {
    #[serde(default, deserialize_with = "de_null_default")]
    pub dag_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub counts: HashMap<String, usize>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeGraphResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub rev: String,
    #[serde(default)]
    pub generated_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub state_machine: CommitteeStateMachine,
    #[serde(default, deserialize_with = "de_null_default")]
    pub committee: CommitteeGraphMeta,
    #[serde(default)]
    pub discussion: Option<CommitteeDiscussionView>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sessions: Vec<CommitteeSessionNode>,
    #[serde(default)]
    pub dag: Option<CommitteeDagGraph>,
    #[serde(default)]
    pub forensic: Option<CommitteeForensicReport>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub board: Vec<CommitteeBoardEntry>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub attentions: Vec<CommitteeAttention>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hosts: HashMap<String, CommitteeHostInfo>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeStateMachine {
    #[serde(default, deserialize_with = "de_null_default")]
    pub states: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub current_phase: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub phase_history: Vec<CommitteePhaseTransition>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteePhaseTransition {
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub to: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub reason: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeGraphMeta {
    #[serde(default, deserialize_with = "de_null_default")]
    pub committee_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub swarm_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub phase: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sealed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub identity_revealed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub question: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deliberation_mode: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub acceptance_profile: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub member_count: usize,
    #[serde(default)]
    pub chair: Option<CommitteeChair>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDiscussionView {
    #[serde(default, deserialize_with = "de_null_default")]
    pub sealed: bool,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default, alias = "round", deserialize_with = "de_null_default")]
    pub active_round: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub max_rounds: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub claims: Vec<Value>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub warnings: Vec<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeSessionNode {
    #[serde(default, deserialize_with = "de_null_default")]
    pub key: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub role: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tier: u8,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub killed: bool,
    #[serde(default)]
    pub budget: Option<CommitteeSessionBudget>,
    #[serde(default)]
    pub placement: Option<CommitteeSessionPlacement>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeSessionBudget {
    #[serde(default, deserialize_with = "de_null_default")]
    pub used_turns: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub max_turns: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeSessionPlacement {
    #[serde(default)]
    pub main_node: Option<String>,
    #[serde(default)]
    pub dag_node_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDagWave {
    #[serde(default, deserialize_with = "de_null_default")]
    pub wave: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub nodes: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDagWaitingLock {
    #[serde(default, deserialize_with = "de_null_default")]
    pub node_id: String,
    #[serde(default)]
    pub owner_member: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub write_scope: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub blocked_by: Vec<String>,
    #[serde(default)]
    pub since: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDagGraph {
    #[serde(default, deserialize_with = "de_null_default")]
    pub dag_id: String,
    #[serde(default, deserialize_with = "de_dag_waves")]
    pub waves: Vec<CommitteeDagWave>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub nodes: Vec<CommitteeDagNode>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_locks: Vec<CommitteeDagLock>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub waiting_lock: Vec<CommitteeDagWaitingLock>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDagNode {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub owner_member: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub depends_on: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub read_only: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub write_scope: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub attempts: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub rework_count: u64,
    #[serde(default)]
    pub assigned_engineer: Option<String>,
    #[serde(default)]
    pub report: Option<CommitteeDagNodeReport>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDagNodeReport {
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
    #[serde(default)]
    pub handoff_conclusion: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeDagLock {
    #[serde(default, deserialize_with = "de_null_default")]
    pub node_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scopes: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scope: String,
    #[serde(default)]
    pub owner_member: Option<String>,
    #[serde(default)]
    pub leased_at: Option<String>,
    #[serde(default)]
    pub age_ms: Option<u64>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub stale: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub is_wildcard: bool,
}

impl CommitteeDagLock {
    pub fn display_scope(&self) -> String {
        if !self.scopes.is_empty() {
            self.scopes.join(", ")
        } else if !self.scope.is_empty() {
            self.scope.clone()
        } else {
            "*".to_string()
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeForensicReport {
    #[serde(default, deserialize_with = "de_null_default")]
    pub passed: bool,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub git_available: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub changed_files: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scope_violations: Vec<Value>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cheat_signals: Vec<Value>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub command_results: Vec<CommitteeForensicCmd>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeForensicCmd {
    #[serde(default, deserialize_with = "de_null_default")]
    pub command: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub exit_code: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeBoardEntry {
    #[serde(default, deserialize_with = "de_null_default")]
    pub seq: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub channel: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub kind: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub text: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitteeAttention {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub severity: String,
    #[serde(default, alias = "agent")]
    pub member: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub acked: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmOverviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hosts: HashMap<String, CommitteeHostInfo>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub swarms: Vec<SwarmSummary>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmSummary {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub members_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub working_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub queued_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub board_seq: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub open_attentions: usize,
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

#[cfg(test)]
mod v200_model_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_v200_selectable_models_all_shapes_and_set_session_model() {
        // 1. 标准 v2.0.0 对象形态
        let std_resp: SelectableModelsResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "active": {"provider": "anthropic", "protocol": "anthropic", "model": "claude-sonnet-4-5", "reasoningEffort": "high"},
                "reasoningLevels": ["off", "low", "medium", "high", "max"],
                "providers": [{
                    "id": "anthropic",
                    "name": "Anthropic Claude",
                    "protocol": "anthropic",
                    "configured": true,
                    "active": true,
                    "models": [{
                        "id": "anthropic/claude-sonnet-4-5",
                        "provider": "anthropic",
                        "providerName": "Anthropic Claude",
                        "protocol": "anthropic",
                        "model": "claude-sonnet-4-5",
                        "name": "Claude Sonnet 4.5",
                        "configured": true,
                        "active": true,
                        "supportsReasoning": true,
                        "reasoningEfforts": ["off", "low", "medium", "high", "max"],
                        "supportsCache": true,
                        "contextWindow": 200000,
                        "maxTokens": 16384,
                        "inputModalities": ["text", "image"]
                    }]
                }],
                "models": [{
                    "id": "anthropic/claude-sonnet-4-5",
                    "provider": "anthropic",
                    "providerName": "Anthropic Claude",
                    "protocol": "anthropic",
                    "model": "claude-sonnet-4-5",
                    "name": "Claude Sonnet 4.5",
                    "configured": true,
                    "active": true,
                    "supportsReasoning": true,
                    "reasoningEfforts": ["off", "low", "medium", "high", "max"],
                    "supportsCache": true,
                    "contextWindow": 200000,
                    "maxTokens": 16384,
                    "inputModalities": ["text", "image"]
                }]
            }"#,
        )
        .unwrap();
        assert!(std_resp.ok);
        assert_eq!(std_resp.reasoning_levels.len(), 5);
        assert_eq!(std_resp.providers.len(), 1);
        assert_eq!(std_resp.models.len(), 1);
        assert_eq!(
            std_resp.active.as_ref().unwrap().reasoning_effort,
            "high"
        );

        // 2. 兼容数组 spread 展开形态 `{ "0": {...}, "1": {...}, "ok": true }`
        let spread_resp: SelectableModelsResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "0": {
                    "id": "deepseek-official/deepseek-chat",
                    "provider": "deepseek-official",
                    "providerName": "DeepSeek 官方",
                    "protocol": "openai",
                    "model": "deepseek-chat",
                    "name": "DeepSeek Chat (V3)",
                    "configured": true,
                    "active": true,
                    "supportsReasoning": true,
                    "reasoningEfforts": ["off", "low", "medium", "high", "max"],
                    "supportsCache": true,
                    "contextWindow": 131072,
                    "maxTokens": 8192,
                    "inputModalities": ["text"]
                },
                "1": {
                    "id": "openai/gpt-4.1",
                    "provider": "openai",
                    "providerName": "OpenAI 官方",
                    "protocol": "openai",
                    "model": "gpt-4.1",
                    "name": "GPT-4.1",
                    "configured": false,
                    "active": false,
                    "supportsReasoning": false,
                    "reasoningEfforts": ["off"],
                    "supportsCache": true,
                    "contextWindow": 1047576,
                    "maxTokens": 32768,
                    "inputModalities": ["text", "image"]
                }
            }"#,
        )
        .unwrap();
        assert!(spread_resp.ok);
        assert_eq!(spread_resp.models.len(), 2);
        assert_eq!(spread_resp.models[0].model, "deepseek-chat");
        assert_eq!(spread_resp.providers.len(), 2);
        assert_eq!(spread_resp.reasoning_levels.len(), 5);
        assert_eq!(
            spread_resp.active.as_ref().unwrap().model,
            "deepseek-chat"
        );

        // 3. SetSessionModelRequest 序列化 & SetSessionModelResponse 单层/双层解包
        let set_req = SetSessionModelRequest {
            session_id: "s_v20".into(),
            provider: Some("anthropic".into()),
            model: Some("claude-sonnet-4-5".into()),
            reasoning_effort: Some("max".into()),
            permission_mode: Some("accept-edits".into()),
        };
        let req_val = serde_json::to_value(&set_req).unwrap();
        assert_eq!(req_val["sessionId"], "s_v20");
        assert_eq!(req_val["reasoningEffort"], "max");
        assert_eq!(req_val["permissionMode"], "accept-edits");

        let flat_res: SetSessionModelResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_v20","modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"max"}}"#,
        )
        .unwrap();
        assert!(flat_res.ok);
        assert_eq!(
            flat_res.model_config.as_ref().unwrap().reasoning_effort,
            "max"
        );

        let nested_res: SetSessionModelResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_v20","modelConfig":{"ok":true,"sessionId":"s_v20","modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"high"}}}"#,
        )
        .unwrap();
        assert!(nested_res.ok);
        assert_eq!(
            nested_res.model_config.as_ref().unwrap().reasoning_effort,
            "high"
        );

        let inner_err: SetSessionModelResponse = serde_json::from_str(
            r#"{"ok":true,"sessionId":"s_v20","modelConfig":{"ok":false,"error":"无效的 reasoningEffort"}}"#,
        )
        .unwrap();
        assert!(!inner_err.ok);
        assert!(inner_err.error.as_deref().unwrap_or_default().contains("reasoningEffort"));
    }

    #[test]
    fn test_v200_turn_request_and_cache_telemetry_and_engine_snapshot() {
        // TurnRequest 省略 None 字段，且精确序列化 reasoningEffort
        let base_req = TurnRequest::new("s_1".into(), Some("你好".into()), Some(60), false);
        let base_json = serde_json::to_value(&base_req).unwrap();
        assert!(base_json.get("provider").is_none());
        assert!(base_json.get("model").is_none());
        assert!(base_json.get("reasoningEffort").is_none());

        let ext_req = base_req.with_model_override(
            Some("deepseek-official".into()),
            Some("deepseek-reasoner".into()),
            Some("high".into()),
        );
        let ext_json = serde_json::to_value(&ext_req).unwrap();
        assert_eq!(ext_json["provider"], "deepseek-official");
        assert_eq!(ext_json["model"], "deepseek-reasoner");
        assert_eq!(ext_json["reasoningEffort"], "high");

        // SSE cache_telemetry：同时测试 kind 与 type 判别键 + usage 嵌套提取
        let sse_ev = TurnStreamEvent::parse_sse_json(&json!({
            "type": "cache_telemetry",
            "sessionId": "s_1",
            "step": 3,
            "provider": "anthropic",
            "protocol": "anthropic",
            "model": "claude-sonnet-4-5",
            "reasoningEffort": "high",
            "prefixCacheMode": "sticky-epoch",
            "prefixStable": true,
            "prefixMatchTokens": 4800,
            "prefixMatchRatio": 0.992,
            "currPrefixRatio": 0.96,
            "breakReason": null,
            "sixSlotBreakdown": {
                "persona": 1200,
                "manual": 400,
                "index": 300,
                "history": 2600,
                "material": 200,
                "input": 300
            },
            "usage": {
                "inputTokens": 5000,
                "outputTokens": 180,
                "cacheReadTokens": 4800,
                "cacheWriteTokens": 0,
                "cacheMissTokens": 200,
                "cacheHitRatio": 0.96
            },
            "cacheReadTokens": 4800,
            "cacheWriteTokens": 0,
            "cacheMissTokens": 200,
            "cacheHitRatio": 0.96
        }))
        .unwrap();

        match sse_ev {
            TurnStreamEvent::CacheTelemetry(snap) => {
                assert_eq!(snap.step, 3);
                assert!(snap.prefix_stable);
                assert_eq!(snap.prefix_match_tokens, 4800);
                assert!((snap.prefix_match_ratio - 0.992).abs() < 1e-6);
                assert_eq!(snap.cache_read_tokens, 4800);
                assert_eq!(snap.cache_miss_tokens, Some(200));
                assert_eq!(snap.input_tokens, Some(5000));
                assert_eq!(snap.output_tokens, Some(180));
                assert_eq!(snap.cache_hit_ratio, Some(0.96));
                let slots = snap.six_slot_breakdown.as_ref().unwrap();
                assert_eq!(slots.total_tokens(), 5000);
                assert_eq!(slots.persona, 1200);
            }
            other => panic!("expected CacheTelemetry, got {other:?}"),
        }

        // kind == "cache_telemetry" 单独形态
        let by_kind = TurnStreamEvent::parse_sse_json(&json!({
            "kind": "cache_telemetry",
            "step": 1,
            "prefixStable": false,
            "breakReason": "tools-changed"
        }));
        assert!(matches!(
            by_kind,
            Some(TurnStreamEvent::CacheTelemetry(ref s))
                if s.step == 1 && !s.prefix_stable && s.break_reason.as_deref() == Some("tools-changed")
        ));

        // SessionEngineSnapshot（验证 task/label 与 finishedAt/endedAt 别名兼容）
        let engine: SessionEngineSnapshot = serde_json::from_str(
            r#"{
                "ok": true,
                "sessionId": "s_v20",
                "active": true,
                "turn": {"turnId": "turn_1", "status": "running", "step": 2, "steps": 2, "maxSteps": 120, "elapsedMs": 1450},
                "modelConfig": {"provider": "anthropic", "protocol": "anthropic", "model": "claude-sonnet-4-5", "reasoningEffort": "high"},
                "sixSlotBreakdown": {"persona": 1000, "manual": 500, "index": 200, "history": 2800, "material": 150, "input": 350},
                "cache": {
                    "prefixCacheMode": "sticky-epoch",
                    "prefixStable": true,
                    "prefixMatchTokens": 4500,
                    "prefixMatchRatio": 0.99,
                    "currPrefixRatio": 0.95,
                    "cacheReadTokens": 4700,
                    "cacheWriteTokens": 0,
                    "cacheMissTokens": 300,
                    "cacheHitRatio": 0.94,
                    "inputTokens": 5000,
                    "outputTokens": 120
                },
                "subtasks": [{
                    "id": "subtask_1",
                    "parentSessionId": "s_v20",
                    "sessionId": "sub_1",
                    "depth": 1,
                    "task": "子调研任务",
                    "status": "done",
                    "startedAt": "2026-12-03T00:00:00Z",
                    "finishedAt": "2026-12-03T00:00:03Z",
                    "steps": 3,
                    "children": []
                }],
                "subtaskCounts": {"total": 1, "running": 0, "done": 1, "failed": 0}
            }"#,
        )
        .unwrap();
        assert!(engine.ok && engine.active);
        assert_eq!(engine.subtasks.len(), 1);
        assert_eq!(engine.subtasks[0].label, "子调研任务");
        assert_eq!(
            engine.subtasks[0].ended_at.as_deref(),
            Some("2026-12-03T00:00:03Z")
        );
        assert_eq!(engine.cache.as_ref().unwrap().cache_read_tokens, 4700);
        assert_eq!(engine.six_slot_breakdown.as_ref().unwrap().total_tokens(), 5000);
    }

    #[test]
    fn test_v200_graph_topology_enrich_and_hmm_candidates() {
        let topo: GraphTopologyResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "engine": "echo-graph-v2",
                "graphReady": true,
                "nodes": [
                    {
                        "id": "mo::mo:1",
                        "sid": "mo",
                        "nodeId": "mo:1",
                        "kind": "mo",
                        "source": "mo",
                        "calls": 5,
                        "damping": 1.0,
                        "degree": 3,
                        "weight": 1.55,
                        "label": "[gain] 星图拓扑联通",
                        "ptr": "墨:1",
                        "activePulse": 0.88,
                        "isPrimaryChain": true
                    }
                ],
                "edges": [
                    {
                        "src": "mo::mo:1",
                        "dst": "dsh::w:10",
                        "kind": "mo_anchor",
                        "weight": 0.9,
                        "crossSession": true,
                        "crossPlatform": true
                    }
                ],
                "stats": {
                    "totalNodes": 120,
                    "totalEdges": 340,
                    "sampledNodes": 1,
                    "sampledEdges": 1,
                    "nodesByKind": {"mo": 10, "word": 110},
                    "nodesBySource": {"mo": 10, "dsh": 60, "antigravity": 50},
                    "edgesByKind": {
                        "mo_anchor": {"count": 18, "ratio": 0.0529, "crossPlatform": 18},
                        "semantic_bridge": {"count": 42, "ratio": 0.1235, "crossPlatform": 24}
                    },
                    "crossPlatformEdges": 42,
                    "sampledCrossPlatformEdges": 1,
                    "activeSessionId": "s_1",
                    "activePulseNodes": 4,
                    "dampedNodes": 2
                },
                "ms": 14
            }"#,
        )
        .unwrap();
        assert!(topo.ok && topo.graph_ready);
        assert_eq!(topo.nodes.len(), 1);
        assert!(topo.nodes[0].is_primary_chain);
        assert_eq!(topo.edges[0].kind, "mo_anchor");
        assert!(topo.edges[0].cross_platform);
        assert_eq!(topo.stats.cross_platform_edges, 42);
        assert_eq!(topo.stats.active_pulse_nodes, 4);
        assert_eq!(topo.stats.damped_nodes, 2);
        assert_eq!(topo.stats.edge_counts.get("mo_anchor"), Some(&18));
        assert_eq!(topo.stats.edge_counts.get("semantic_bridge"), Some(&42));

        let enrich: GraphEnrichResponse = serde_json::from_str(
            r#"{"ok":true,"engine":"echo-graph-v2","dryRun":true,"readonly":false,"written":false,"interrupted":false,"totals":{"nodesUpserted":2,"edgesUpserted":16,"crossPlatformEdges":12},"ms":32}"#,
        )
        .unwrap();
        assert!(enrich.ok && enrich.dry_run && !enrich.written);
        assert_eq!(enrich.totals.as_ref().unwrap().cross_platform_edges, 12);

        let cands: HmmCandidatesResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "engine": "echo-graph-hmm",
                "count": 1,
                "totalMatched": 1,
                "pendingCount": 1,
                "candidates": [{
                    "id": "cand-1",
                    "sessionId": "s_1",
                    "type": "gain",
                    "text": "完成 3D 星图拓扑 API 对接",
                    "ref": "log:s_1#seq=12",
                    "feel": "顺利",
                    "status": "pending",
                    "createdAt": "2026-12-03T00:00:00Z",
                    "confidence": 0.91
                }]
            }"#,
        )
        .unwrap();
        assert!(cands.ok && cands.pending_count == 1);
        assert_eq!(cands.candidates[0].r#type, "gain");
        assert_eq!(cands.candidates[0].r#ref.as_deref(), Some("log:s_1#seq=12"));
        assert_eq!(cands.candidates[0].confidence, Some(0.91));

        let decide_ok: HmmCandidateDecideResponse = serde_json::from_str(
            r#"{"ok":true,"decision":"accept","candidate":{"id":"cand-1","status":"accepted","ledgerRowId":88},"ledgerRow":{"rowId":88,"type":"gain","text":"完成 3D 星图拓扑 API 对接"}}"#,
        )
        .unwrap();
        assert!(decide_ok.ok && decide_ok.decision.as_deref() == Some("accept"));
        assert_eq!(decide_ok.ledger_row.as_ref().unwrap().row_id, 88);

        let decide_promise: HmmCandidateDecideResponse = serde_json::from_str(
            r#"{"ok":false,"code":"PROMISE_HUMAN_REQUIRED","error":"候选《墨》决策接口硬拒 promise"}"#,
        )
        .unwrap();
        assert!(!decide_promise.ok);
        assert_eq!(decide_promise.code.as_deref(), Some("PROMISE_HUMAN_REQUIRED"));
    }

    #[test]
    fn test_v200_storage_health_maintain_and_soul_ark() {
        let storage: TieredStorageHealthResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "readonly": true,
                "tierStatus": "partially-tiered",
                "domains": {
                    "hotMeta": {"bytes": 104857600, "walBytes": 4096, "shmBytes": 32768, "totalBytes": 104894464, "pageSize": 4096, "pageCount": 25600, "freelistCount": 120, "freelistBytes": 491520, "journalMode": "wal"},
                    "vectors": {"exists": true, "bytes": 52428800, "walBytes": 0, "totalBytes": 52428800, "isolated": true},
                    "graph": {"exists": true, "bytes": 16777216, "walBytes": 0, "totalBytes": 16777216, "externalPresent": true},
                    "archives": {"exists": true, "shardCount": 1, "totalBytes": 8388608, "shards": [{"quarter": "2026Q1", "shardId": "echo-2026Q1", "fileName": "echo-2026Q1.sqlite", "bytes": 8388608, "wordsCount": 20000, "framesCount": 500}]},
                    "totalLibraryBytes": 182489088
                },
                "vectorsHealth": {"embeddedVectorsInMeta": true, "deprecatedModelsCount": 2, "deprecatedRowsInMeta": 15000, "activeModelKeys": ["bge-m3"]},
                "legacyGraphHealth": {"hasLegacyGraphTables": true, "lagRows": 500, "externalGraphPresent": true, "canSafelyRetire": true},
                "analyzeHealth": {"analyzed": false, "hasStat1Table": false, "stat1Rows": 0},
                "reclaimEstimate": {"method": "row-metrics-estimate", "estimatedHotMetaShrinkBytes": 64000000, "estimatedNetDiskSavingsBytes": 42000000},
                "recommendations": [{"severity": "high", "code": "DEPRECATED_VECTOR_MODELS", "message": "存在 2 个废弃向量模型"}],
                "futureBackendMetric": {"note": "tolerate unknown fields"}
            }"#,
        )
        .unwrap();
        assert!(storage.ok && storage.readonly);
        assert_eq!(storage.domains.as_ref().unwrap().archives.shard_count, 1);
        assert_eq!(
            storage.vectors_health.as_ref().unwrap().deprecated_models_count,
            2
        );
        assert!(storage.legacy_graph_health.as_ref().unwrap().has_legacy_graph_tables);
        assert!(!storage.analyze_health.as_ref().unwrap().analyzed);
        assert_eq!(
            storage
                .reclaim_estimate
                .as_ref()
                .unwrap()
                .estimated_net_disk_savings_bytes,
            42_000_000
        );
        assert!(storage.extra.contains_key("futureBackendMetric"));

        let maint: StorageMaintainResponse = serde_json::from_str(
            r#"{"ok":true,"readonly":false,"skipped":false,"actions":["ANALYZE","PRAGMA optimize"],"stat1Rows":24,"pageSize":4096,"pageCount":1000,"freelistCount":0,"dbBytes":4096000}"#,
        )
        .unwrap();
        assert!(maint.ok && maint.actions.len() == 2 && maint.stat1_rows == 24);

        // Soul Ark export（从 manifest 提升 manifestSha256 / counts / credentialLeakCount）
        let ark_exp: SoulArkResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "exported": true,
                "arkId": "soul-ark-2026-12-03-demo-abc123",
                "arkPath": "ark/soul-ark-2026-12-03-demo-abc123",
                "manifest": {
                    "format": "agent-soul-ark/v1",
                    "arkId": "soul-ark-2026-12-03-demo-abc123",
                    "counts": {"ledgerRows": 42, "charterFiles": 6, "graphBridgeEdges": 120},
                    "credentialScan": {"passed": true, "findings": 0},
                    "manifestSha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            }"#,
        )
        .unwrap();
        assert!(ark_exp.ok && ark_exp.exported);
        assert_eq!(ark_exp.valid, Some(true));
        assert_eq!(ark_exp.credential_leak_count, Some(0));
        assert_eq!(
            ark_exp.manifest_sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(ark_exp.counts.as_ref().unwrap()["ledgerRows"], 42);

        // Soul Ark verify
        let ark_ver: SoulArkResponse = serde_json::from_str(
            r#"{"ok":true,"valid":true,"code":"OK","arkId":"soul-ark-1","arkPath":"ark/soul-ark-1","filesChecked":4,"credentialLeakCount":0,"counts":{"verifiedLedgerRows":42},"errors":[]}"#,
        )
        .unwrap();
        assert!(ark_ver.ok && ark_ver.valid == Some(true) && ark_ver.credential_leak_count == Some(0));

        // Soul Ark verify 失败（自动归并 errors -> error）
        let ark_bad: SoulArkResponse = serde_json::from_str(
            r#"{"ok":false,"valid":false,"code":"ARK_CREDENTIAL_LEAK","credentialLeakCount":2,"errors":["检测到潜在凭据泄露"]}"#,
        )
        .unwrap();
        assert!(!ark_bad.ok && ark_bad.valid == Some(false) && ark_bad.credential_leak_count == Some(2));
        assert!(ark_bad.error.as_deref().unwrap_or_default().contains("凭据泄露"));
    }

    #[test]
    fn test_phase0_attachment_ref_dto_and_turn_request_serialization() {
        let base_req = TurnRequest::new("s_att".into(), Some("看看这张截图".into()), None, false);
        let base_val = serde_json::to_value(&base_req).unwrap();
        assert!(base_val.get("attachments").is_none());

        let empty_req = base_req.clone().with_attachments(Vec::new());
        let empty_val = serde_json::to_value(&empty_req).unwrap();
        assert!(empty_val.get("attachments").is_none());

        let att_with_name = AttachmentRefDto {
            id: "att_001".into(),
            sha256: "deadbeef".repeat(8),
            mime: "image/png".into(),
            bytes: 12_345,
            kind: "image".into(),
            filename: Some("capture.png".into()),
        };
        let att_no_name = AttachmentRefDto {
            id: "att_002".into(),
            sha256: "cafebabe".repeat(8),
            mime: "image/webp".into(),
            bytes: 4_096,
            kind: "image".into(),
            filename: None,
        };
        let with_att = base_req.with_attachments(vec![att_with_name.clone(), att_no_name]);
        let json_str = serde_json::to_string(&with_att).unwrap();
        assert!(
            !json_str.contains("stagedPath"),
            "AttachmentRefDto 严禁序列化 stagedPath: {json_str}"
        );
        let val: Value = serde_json::from_str(&json_str).unwrap();
        let arr = val["attachments"].as_array().expect("attachments array");
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["id"], "att_001");
        assert_eq!(arr[0]["mime"], "image/png");
        assert_eq!(arr[0]["bytes"], 12_345);
        assert_eq!(arr[0]["kind"], "image");
        assert_eq!(arr[0]["filename"], "capture.png");
        assert!(arr[1].get("filename").is_none());

        // 解析 /api/attachments/stage 响应（含容忍后端忽略的多余字段，但不落入 DTO）
        let stage_ok: AttachmentStageResponseDto = serde_json::from_str(
            r#"{"ok":true,"attachment":{"id":"att_001","sha256":"0123456789abcdef","mime":"image/png","bytes":2048,"kind":"image","filename":"demo.png"}}"#,
        )
        .unwrap();
        assert!(stage_ok.ok);
        let parsed_att = stage_ok.attachment.unwrap();
        assert_eq!(parsed_att.id, "att_001");
        assert_eq!(parsed_att.bytes, 2048);
        assert_eq!(parsed_att.filename.as_deref(), Some("demo.png"));

        let stage_err: AttachmentStageResponseDto = serde_json::from_str(
            r#"{"ok":false,"code":"PAYLOAD_TOO_LARGE","error":"超过 8MB 暂存上限"}"#,
        )
        .unwrap();
        assert!(!stage_err.ok);
        assert!(stage_err.attachment.is_none());
        assert_eq!(stage_err.code.as_deref(), Some("PAYLOAD_TOO_LARGE"));
        assert_eq!(stage_err.error.as_deref(), Some("超过 8MB 暂存上限"));

        let stage_ro: AttachmentStageResponseDto = serde_json::from_str(
            r#"{"ok":false,"code":"SOUL_READONLY","why":"当前处于只读模式，禁止写入暂存附件"}"#,
        )
        .unwrap();
        assert!(!stage_ro.ok);
        assert_eq!(stage_ro.code.as_deref(), Some("SOUL_READONLY"));
        assert_eq!(
            stage_ro.why.as_deref(),
            Some("当前处于只读模式，禁止写入暂存附件")
        );
    }

    #[test]
    fn phase1_delegation_dtos_and_sse_delegated_task_opened_roundtrip() {
        // 1. CompanionPrefsDto 向后兼容旧版 JSON（缺失 brainMode / boundSessionId 时自动回退 route_a / None）
        let legacy_prefs: CompanionPrefsDto =
            serde_json::from_str(r#"{"personaMode":"custom","toolPolicy":"delegate-only"}"#)
                .expect("legacy CompanionPrefsDto should deserialize");
        assert_eq!(legacy_prefs.brain_mode, "route_a");
        assert!(legacy_prefs.bound_session_id.is_none());

        let modern_prefs: CompanionPrefsDto = serde_json::from_str(
            r#"{"brainMode":"route_b","boundSessionId":"sess_main_7","toolPolicy":"delegate-only"}"#,
        )
        .expect("modern CompanionPrefsDto should deserialize");
        assert_eq!(modern_prefs.brain_mode, "route_b");
        assert_eq!(modern_prefs.bound_session_id.as_deref(), Some("sess_main_7"));

        // 2. DelegationStatusDto（含驼峰与蛇形别名、缺省字段容错）及嵌套在 CompanionStateResponse 中
        let state_json = r#"{
            "ok": true,
            "prefs": {"brainMode": "route_a", "toolPolicy": "delegate-only"},
            "delegation": {
                "ok": true,
                "brainMode": "route_a",
                "boundSessionId": null,
                "workerSid": "worker_01",
                "modalExpanded": true,
                "runningTask": {
                    "id": "task_1",
                    "foregroundSid": "fg_1",
                    "workerSid": "worker_01",
                    "status": "running",
                    "emotion": "think",
                    "preview": "帮我查一下最近提交",
                    "createdAt": "2026-12-06T02:00:00Z"
                },
                "queuedTask": {
                    "id": "task_2",
                    "foreground_sid": "fg_1",
                    "worker_sid": "worker_01",
                    "status": "queued",
                    "preview": "顺便整理变更日志"
                },
                "recentTasks": [
                    {
                        "id": "task_0",
                        "foregroundSid": "fg_1",
                        "workerSid": "worker_01",
                        "status": "completed",
                        "resultPreview": "已完成 3 项检查",
                        "finishedAt": "2026-12-06T01:58:00Z"
                    }
                ],
                "closedTasksSinceCompact": 2,
                "queueLimit": 1
            }
        }"#;
        let state: CompanionStateResponse =
            serde_json::from_str(state_json).expect("CompanionStateResponse with delegation");
        assert!(state.ok);
        let del = state.delegation.expect("delegation snapshot");
        assert!(del.ok);
        assert!(del.modal_expanded);
        assert_eq!(del.worker_sid.as_deref(), Some("worker_01"));
        assert_eq!(del.closed_tasks_since_compact, 2);
        assert_eq!(del.queue_limit, 1);
        assert_eq!(del.running_task.as_ref().unwrap().id, "task_1");
        assert_eq!(del.running_task.as_ref().unwrap().emotion.as_deref(), Some("think"));
        assert_eq!(del.queued_task.as_ref().unwrap().foreground_sid, "fg_1");
        assert_eq!(del.recent_tasks.len(), 1);
        assert_eq!(
            del.recent_tasks[0].result_preview.as_deref(),
            Some("已完成 3 项检查")
        );

        // 3. TurnStreamEvent::DelegatedTaskOpened（同时兼容 camelCase 与 snake_case 键名）
        let ev_camel = TurnStreamEvent::parse_sse_json(&json!({
            "kind": "delegated_task_opened",
            "sessionId": "fg_1",
            "taskId": "task_9",
            "workerSid": "worker_01",
            "emotion": "curious",
            "replyToUser": "好呀，我先让后台帮你查着~",
            "queueStatus": "running"
        }))
        .expect("parse camelCase delegated_task_opened");
        assert_eq!(
            ev_camel,
            TurnStreamEvent::DelegatedTaskOpened {
                session_id: "fg_1".into(),
                task_id: "task_9".into(),
                worker_sid: "worker_01".into(),
                emotion: "curious".into(),
                reply_to_user: "好呀，我先让后台帮你查着~".into(),
                queue_status: "running".into(),
            }
        );

        let ev_snake = TurnStreamEvent::parse_sse_json(&json!({
            "kind": "delegated_task_opened",
            "session_id": "fg_2",
            "task_id": "task_10",
            "worker_sid": "worker_02",
            "emotion": "happy",
            "reply_to_user": "已排队等待上一个跑完",
            "queue_status": "queued"
        }))
        .expect("parse snake_case delegated_task_opened");
        assert_eq!(
            ev_snake,
            TurnStreamEvent::DelegatedTaskOpened {
                session_id: "fg_2".into(),
                task_id: "task_10".into(),
                worker_sid: "worker_02".into(),
                emotion: "happy".into(),
                reply_to_user: "已排队等待上一个跑完".into(),
                queue_status: "queued".into(),
            }
        );

        // 4. Node 实线载荷边界：整数 epoch 时间戳、workerSid=null、rawUserInput/resultText、403 status="rejected" 字符串
        let node_wire_status: DelegationStatusDto = serde_json::from_str(
            r#"{
                "ok": true,
                "workerSid": "wk_live",
                "modalExpanded": false,
                "runningTask": {
                    "id": "dt_live_1",
                    "foregroundSid": "fg_live",
                    "workerSid": null,
                    "rawUserInput": "检查 Node 实线格式",
                    "resultText": "",
                    "status": "running",
                    "createdAt": 1765000000000,
                    "finishedAt": null
                },
                "queuedTask": null,
                "recentTasks": [{
                    "id": "dt_live_0",
                    "foregroundSid": "fg_live",
                    "workerSid": "wk_live",
                    "rawUserInput": "历史任务",
                    "resultText": "全部检查通过",
                    "summaryNote": "结案摘要：已完成历史巡检",
                    "status": "completed",
                    "createdAt": 1764999900000,
                    "finishedAt": 1764999950000,
                    "closedAt": 1764999960000
                }],
                "closedTasksSinceCompact": 1,
                "queueLimit": 2
            }"#,
        )
        .expect("Node real wire DelegationStatusDto must deserialize");
        let rt = node_wire_status.running_task.unwrap();
        assert_eq!(rt.worker_sid, "");
        assert_eq!(rt.preview.as_deref(), Some("检查 Node 实线格式"));
        assert_eq!(rt.created_at.as_deref(), Some("1765000000000"));
        assert!(rt.finished_at.is_none());
        assert_eq!(
            node_wire_status.recent_tasks[0].result_preview.as_deref(),
            Some("全部检查通过")
        );
        assert_eq!(
            node_wire_status.recent_tasks[0].summary_note.as_deref(),
            Some("结案摘要：已完成历史巡检")
        );
        assert_eq!(
            node_wire_status.recent_tasks[0].closed_at.as_deref(),
            Some("1764999960000")
        );
        assert_eq!(
            node_wire_status.recent_tasks[0].effective_result_preview(),
            Some("全部检查通过")
        );

        let ro_reject: DelegationActionResponseDto = serde_json::from_str(
            r#"{"ok":false,"status":"rejected","reason":"UNAVAILABLE","code":"SOUL_READONLY","error":"只读模式禁止操作"}"#,
        )
        .expect("403 readonly status='rejected' string must deserialize");
        assert!(!ro_reject.ok);
        assert!(ro_reject.extract_delegation_status().is_none());
        assert_eq!(ro_reject.code.as_deref(), Some("SOUL_READONLY"));

        let close_wire: CloseModalResponseDto = serde_json::from_str(
            r#"{"ok":true,"taskId":"dt_live_0","foregroundSid":"fg_live","workerSid":"wk_live","eventSeq":42,"projectedNote":"[后台任务已结案：全部检查通过]","compacted":true,"closedTasksSinceCompact":0,"modalExpanded":false}"#,
        )
        .expect("Node close-modal wire response must deserialize");
        assert!(close_wire.ok && close_wire.compacted);
        assert_eq!(close_wire.event_seq, Some(42));
        assert_eq!(
            close_wire.injected_summary.as_deref(),
            Some("[后台任务已结案：全部检查通过]")
        );
    }

    #[test]
    fn phase2_grant_read_paths_dto_and_turn_request_granted_read_paths_roundtrip() {
        // 1. 空 granted_read_paths 序列化时必须跳过，不污染无附件请求
        let plain = TurnRequest::new("s_p2".into(), Some("你好".into()), None, false);
        let plain_val = serde_json::to_value(&plain).unwrap();
        assert!(plain_val.get("grantedReadPaths").is_none());

        // 2. with_attachments_and_grants 同时携带附件与外部只读路径（camelCase: grantedReadPaths）
        let att = AttachmentRefDto {
            id: "att_p2_1".into(),
            sha256: "b".repeat(64),
            mime: "image/png".into(),
            bytes: 4096,
            kind: "image".into(),
            filename: Some("capture.png".into()),
        };
        let req = plain.with_attachments_and_grants(
            vec![att],
            vec![
                r"  D:\Logs\app.log  ".into(),
                "".into(),
                r"D:\Docs\spec.md".into(),
            ],
        );
        let val = serde_json::to_value(&req).unwrap();
        let granted = val["grantedReadPaths"]
            .as_array()
            .expect("grantedReadPaths must serialize as camelCase array");
        assert_eq!(granted.len(), 2);
        assert_eq!(granted[0], r"D:\Logs\app.log");
        assert_eq!(granted[1], r"D:\Docs\spec.md");
        assert_eq!(val["attachments"].as_array().unwrap().len(), 1);

        // 反序列化兼容回读
        let back: TurnRequest = serde_json::from_value(val).unwrap();
        assert_eq!(
            back.granted_read_paths,
            vec![r"D:\Logs\app.log".to_string(), r"D:\Docs\spec.md".to_string()]
        );

        // 3. GrantReadPathsResponseDto 200 OK（含 granted + rejected）与 403 SOUL_READONLY
        let ok_resp: GrantReadPathsResponseDto = serde_json::from_str(
            r#"{
                "ok": true,
                "sessionId": "s_p2",
                "granted": [
                    {"path": "D:\\Logs\\app.log", "kind": "file", "displayName": "app.log"},
                    {"path": "D:\\Work\\notes", "kind": "dir", "displayName": "notes"}
                ],
                "rejected": [
                    {"path": "C:\\Users\\admin\\.ssh\\id_rsa", "reason": "命中敏感路径保护", "code": "SENSITIVE_PATH"}
                ]
            }"#,
        )
        .unwrap();
        assert!(ok_resp.ok);
        assert_eq!(ok_resp.session_id.as_deref(), Some("s_p2"));
        assert_eq!(ok_resp.granted.len(), 2);
        assert_eq!(ok_resp.granted[0].kind, "file");
        assert_eq!(ok_resp.granted[0].display_name, "app.log");
        assert_eq!(ok_resp.granted[1].kind, "dir");
        assert_eq!(ok_resp.rejected.len(), 1);
        assert_eq!(ok_resp.rejected[0].code, "SENSITIVE_PATH");

        let ro_resp: GrantReadPathsResponseDto = serde_json::from_str(
            r#"{"ok":false,"code":"SOUL_READONLY","why":"只读模式禁止修改会话白名单"}"#,
        )
        .unwrap();
        assert!(!ro_resp.ok);
        assert_eq!(ro_resp.code.as_deref(), Some("SOUL_READONLY"));
        assert_eq!(
            ro_resp.why.as_deref(),
            Some("只读模式禁止修改会话白名单")
        );
    }

    #[test]
    fn test_phase3_avatar_hit_areas_and_ceremony_cues_deserialization() {
        // 1. 旧版 /api/avatars 载荷（不含 hitAreas / ceremonyCues）必须 100% 向后兼容
        let legacy: AvatarItem = serde_json::from_str(
            r#"{
                "id": "yanqing-obsidian",
                "name": "墨曜蝶影",
                "kind": "layered-2d",
                "builtin": true,
                "layers": {"base": "/api/avatars/asset/yanqing-obsidian/base.png"}
            }"#,
        )
        .unwrap();
        assert_eq!(legacy.id, "yanqing-obsidian");
        assert!(legacy.hit_areas.is_empty());
        assert!(legacy.ceremony_cues.is_none());

        // 2. Phase 3 载荷（含多边形/矩形 hitAreas + ceremonyCues）完整解析并保留 camelCase 往返
        let phase3_list: AvatarsListResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "activeId": "custom-rig-v1",
                "stageMode": "live2d",
                "avatars": [
                    {
                        "id": "custom-rig-v1",
                        "name": "自定义绑骨测试版",
                        "kind": "cubism-model3",
                        "builtin": false,
                        "model3Url": "/api/avatars/asset/custom-rig-v1/character.model3.json",
                        "hitAreas": [
                            {
                                "id": "HitAreaHairpin",
                                "name": "晶蝶发饰",
                                "zoneKind": "hairpin",
                                "priority": 30,
                                "polygon": [[0.58, 0.06], [0.74, 0.08], [0.72, 0.22], [0.56, 0.20]],
                                "actionCue": "butterfly"
                            },
                            {
                                "id": "HitAreaHead",
                                "name": "Head",
                                "zoneKind": "head",
                                "priority": 10,
                                "rect": [0.26, 0.03, 0.74, 0.28]
                            },
                            {
                                "id": "HitAreaBody",
                                "name": "Body",
                                "zoneKind": "body",
                                "rect": [0.28, 0.30, 0.72, 0.65]
                            }
                        ],
                        "ceremonyCues": {
                            "enterFocus": "rig_enter_focus_v1",
                            "leaveFocus": "rig_leave_focus_v1"
                        }
                    }
                ]
            }"#,
        )
        .unwrap();
        assert!(phase3_list.ok);
        assert_eq!(phase3_list.avatars.len(), 1);
        let av = &phase3_list.avatars[0];
        assert_eq!(av.hit_areas.len(), 3);
        assert_eq!(av.hit_areas[0].id, "HitAreaHairpin");
        assert_eq!(av.hit_areas[0].zone_kind, "hairpin");
        assert_eq!(av.hit_areas[0].priority, Some(30));
        assert_eq!(av.hit_areas[0].polygon.len(), 4);
        assert!(av.hit_areas[0].rect.is_none());
        assert_eq!(av.hit_areas[0].action_cue.as_deref(), Some("butterfly"));

        assert_eq!(av.hit_areas[1].id, "HitAreaHead");
        assert_eq!(av.hit_areas[1].zone_kind, "head");
        assert_eq!(av.hit_areas[1].priority, Some(10));
        assert!(av.hit_areas[1].polygon.is_empty());
        assert_eq!(av.hit_areas[1].rect, Some([0.26, 0.03, 0.74, 0.28]));

        assert_eq!(av.hit_areas[2].id, "HitAreaBody");
        assert_eq!(av.hit_areas[2].priority, None);

        let cues = av
            .ceremony_cues
            .as_ref()
            .expect("ceremonyCues should deserialize");
        assert_eq!(cues.enter_focus.as_deref(), Some("rig_enter_focus_v1"));
        assert_eq!(cues.leave_focus.as_deref(), Some("rig_leave_focus_v1"));

        // 序列化 camelCase 字段名校验
        let val = serde_json::to_value(av).unwrap();
        assert!(val["hitAreas"].is_array());
        assert_eq!(val["hitAreas"][0]["zoneKind"], "hairpin");
        assert_eq!(val["hitAreas"][0]["actionCue"], "butterfly");
        assert_eq!(val["ceremonyCues"]["enterFocus"], "rig_enter_focus_v1");
        assert_eq!(val["ceremonyCues"]["leaveFocus"], "rig_leave_focus_v1");
    }

    #[test]
    fn companion_bus_prefs_and_reminder_deserialize_cleanly() {
        let legacy: CompanionPrefsDto = serde_json::from_str(r#"{"personaMode":"custom"}"#)
            .expect("legacy CompanionPrefsDto missing bus should still deserialize");
        assert!(legacy.bus.enabled);
        assert!(legacy.bus.allow_llm);
        assert!(!legacy.bus.allow_delegate);
        assert_eq!(legacy.bus.emit_cooldown_sec, 10);
        assert!(legacy.bus.muted_sources.is_empty());

        let modern: CompanionPrefsDto = serde_json::from_str(
            r#"{"bus":{"enabled":true,"allowLlm":false,"allowDelegate":false,"mutedSources":["noisy-bot"]}}"#,
        )
        .expect("modern CompanionPrefsDto with bus should deserialize");
        assert!(modern.bus.enabled);
        assert!(!modern.bus.allow_llm);
        assert_eq!(modern.bus.muted_sources, vec!["noisy-bot".to_string()]);

        let rem: CompanionWatchReminderDto = serde_json::from_str(
            r#"{"id":"rem-bus-1","priority":"P2","action":"happy","shy":true,"text":"测试推送","via":"bus_direct","source":"bili-live","badge":"B站开播","speak":false,"showOpenMain":false}"#,
        )
        .expect("bus reminder should deserialize");
        assert_eq!(rem.via, "bus_direct");
        assert_eq!(rem.source, "bili-live");
        assert_eq!(rem.badge, "B站开播");
        assert!(rem.shy);
        assert_eq!(rem.speak, Some(false));
        assert_eq!(rem.show_open_main, Some(false));
    }
}
