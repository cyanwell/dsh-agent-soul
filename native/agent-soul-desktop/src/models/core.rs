// Auto-split domain module from models.rs — core
#![allow(unused_imports, dead_code)]
use super::*;
use super::team::*;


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
    #[serde(rename = "lastPingMs", default)]
    pub last_ping_ms: Option<f64>,
    #[serde(default)]
    pub last_error: Option<String>,
}


/// Wave 9：输入框意图预测响应 (`POST /api/composer/predict`)。
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerPredictResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub suggestion: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub took_ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}


/// Wave 9：输入框提示词增强响应 (`POST /api/composer/enhance`)。
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerEnhanceResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub original: String,
    #[serde(default)]
    pub enhanced: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub took_ms: Option<u64>,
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
pub struct PluginRouteItem {
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub pattern: String,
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
    #[serde(default)]
    pub routes: Vec<PluginRouteItem>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub mcp_tools: Vec<String>,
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


impl EchoSearchItem {
    /// 统一提取通道归因条目 `(通道名, 贡献分值, 通道排名)`，兼容后端数组 `["fts", "vector"]` 与对象 `{"fts": 0.4}` 两种形态。
    pub fn channel_entries(&self) -> Vec<(String, Option<f64>, Option<u64>)> {
        let lookup_rank = |name: &str| -> Option<u64> {
            self.ranks
                .as_ref()
                .and_then(Value::as_object)
                .and_then(|m| m.get(name))
                .and_then(Value::as_u64)
        };
        let Some(ch) = self.channels.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(obj) = ch.as_object() {
            let preferred = [
                "fts", "vector", "vec", "dense", "ledger", "graph", "hopfield", "session", "l0",
            ];
            let mut seen = Vec::new();
            for key in preferred {
                if let Some(v) = obj.get(key) {
                    let score = v.as_f64();
                    out.push((key.to_string(), score, lookup_rank(key)));
                    seen.push(key);
                }
            }
            for (k, v) in obj {
                if !seen.iter().any(|s| *s == k.as_str()) {
                    out.push((k.clone(), v.as_f64(), lookup_rank(k)));
                }
            }
        } else if let Some(arr) = ch.as_array() {
            for item in arr {
                if let Some(name) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let score = match name {
                        "vector" | "vec" | "dense" => self.vector_score,
                        "hopfield" => self.hopfield_score,
                        "l0" => self.l0_boost,
                        _ => None,
                    };
                    out.push((name.to_string(), score, lookup_rank(name)));
                }
            }
        } else if let Some(name) = ch.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            out.push((name.to_string(), None, lookup_rank(name)));
        }
        out
    }

    /// 将 `temporalBoost`（兼容数字 `0.15`、对象 `{"recent": 0.1}` 与字符串）格式化为紧凑中文标签。
    pub fn temporal_boost_label(&self) -> Option<String> {
        let v = self.temporal_boost.as_ref()?;
        match v {
            Value::Null => None,
            Value::Number(n) => {
                let f = n.as_f64()?;
                if f.abs() < 1e-9 {
                    None
                } else {
                    Some(format!("时序加成 {f:+.3}"))
                }
            }
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(format!("时序加成 {t}"))
                }
            }
            Value::Object(map) => {
                let parts: Vec<String> = map
                    .iter()
                    .filter_map(|(k, val)| match val {
                        Value::Number(n) => n.as_f64().map(|f| format!("{k}:{f:.2}")),
                        Value::String(s) if !s.trim().is_empty() => {
                            Some(format!("{k}:{}", s.trim()))
                        }
                        Value::Bool(b) => Some(format!("{k}:{b}")),
                        _ => None,
                    })
                    .collect();
                if parts.is_empty() {
                    None
                } else {
                    Some(format!("时序加成 {}", parts.join(" · ")))
                }
            }
            Value::Array(arr) => {
                let parts: Vec<String> = arr
                    .iter()
                    .filter_map(|x| match x {
                        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                    .collect();
                if parts.is_empty() {
                    None
                } else {
                    Some(format!("时序加成 {}", parts.join(", ")))
                }
            }
            Value::Bool(b) => {
                if *b {
                    Some("时序加成 启用".to_string())
                } else {
                    None
                }
            }
        }
    }

    /// 将 `suppressedBy`（兼容字符串、数组、对象与 null）格式化为紧凑中文标签；空数组或 null 返回 None。
    pub fn suppressed_by_label(&self) -> Option<String> {
        let v = self.suppressed_by.as_ref()?;
        match v {
            Value::Null => None,
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(format!("被抑制: {t}"))
                }
            }
            Value::Array(arr) => {
                let parts: Vec<String> = arr
                    .iter()
                    .filter_map(|x| match x {
                        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                        Value::Number(n) => Some(n.to_string()),
                        Value::Object(m) => m
                            .get("ptr")
                            .or_else(|| m.get("id"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        _ => None,
                    })
                    .collect();
                if parts.is_empty() {
                    None
                } else {
                    Some(format!("被抑制: {}", parts.join(", ")))
                }
            }
            Value::Object(map) => {
                let label = map
                    .get("ptr")
                    .or_else(|| map.get("id"))
                    .or_else(|| map.get("reason"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| Value::Object(map.clone()).to_string());
                Some(format!("被抑制: {label}"))
            }
            Value::Number(n) => Some(format!("被抑制: {n}")),
            Value::Bool(b) => {
                if *b {
                    Some("已被有向边抑制".to_string())
                } else {
                    None
                }
            }
        }
    }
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


impl LedgerAppendResponse {
    pub fn effective_row_id(&self) -> Option<i64> {
        self.row_id.or_else(|| self.row.as_ref().map(|r| r.row_id))
    }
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


// ── 11. v1.6.0 真 SSE 流式对话 / 会话管理 / Harness Steer & Abort / Prompt ───

/// v3.2.0 按需增强版 PTC（Programmatic Tool Calling）单条阶段检查点。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtcCheckpointItem {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub data_summary: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub at: Option<String>,
}


/// v3.2.0 Harness 原生运行预设中的按需 PTC 配置段。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessPresetPtc {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub max_tool_calls: u32,
    #[serde(default)]
    pub allow_write: bool,
}


/// v3.2.0 Harness 原生运行预设中的工具策略段。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessPresetToolPolicy {
    #[serde(default)]
    pub allow: Option<Vec<String>>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deny: Vec<String>,
    #[serde(default)]
    pub readonly: Option<bool>,
}


/// v3.2.0 单个 Harness 运行预设条目（内置 5 套 + 自定义）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessPresetItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub badge: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub ptc: HarnessPresetPtc,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tool_policy: HarnessPresetToolPolicy,
}


impl HarnessPresetItem {
    /// 结合顶层 `readonly` 与 `toolPolicy.readonly` 判断该预设是否为只读安全模式。
    pub fn is_readonly(&self) -> bool {
        self.readonly || self.tool_policy.readonly.unwrap_or(false)
    }
}


/// `GET /api/harness/presets` 响应体。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessPresetsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub presets: Vec<HarnessPresetItem>,
    #[serde(default)]
    pub error: Option<String>,
}


/// `GET/POST /api/harness/session/preset` 响应体。
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPresetResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub preset_id: String,
    #[serde(default)]
    pub ptc_enabled: bool,
    #[serde(default)]
    pub ptc_override: Option<bool>,
    #[serde(default)]
    pub readonly: bool,
    #[serde(default)]
    pub preset: Option<HarnessPresetItem>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


impl SessionPresetResponse {
    /// 返回有效只读标志（综合顶层 `readonly` 与内嵌 `preset` 字段）。
    pub fn effective_readonly(&self) -> bool {
        self.readonly
            || self
                .preset
                .as_ref()
                .is_some_and(HarnessPresetItem::is_readonly)
    }
}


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
        duration_ms: Option<u64>,
        truncated: bool,
        full_length: Option<usize>,
        output_ref: Option<String>,
        context_folded: Option<bool>,
        pinned: Option<bool>,
        preview_truncated: Option<bool>,
    },
    /// v2.2 上下文压缩/换气整理完成事件
    ContextCompacted {
        session_id: Option<String>,
        before_chars: Option<usize>,
        after_chars: Option<usize>,
        saved_chars: Option<usize>,
        reason: Option<String>,
        summary: Option<String>,
    },
    /// v2.2 任务焦点更新事件（供 Antigravity 任务进度条 / 焦点条展示）
    FocusUpdate {
        session_id: Option<String>,
        focus: String,
        stage: Option<String>,
        detail: Option<String>,
    },
    /// v2.2 计划步骤清单更新事件
    StepsUpdate {
        session_id: Option<String>,
        steps: Vec<PlanStepItem>,
        current_step: Option<usize>,
    },
    /// v2.2 产物事件（创建/更新/待审/批准）
    ArtifactEvent {
        session_id: Option<String>,
        artifact_id: String,
        action: String,
        kind: Option<String>,
        title: Option<String>,
        status: Option<String>,
        rel_path: Option<String>,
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
    /// v3.0.2 Harness 自动起标题实时推送事件
    SessionTitle {
        session_id: Option<String>,
        title: String,
        auto_titled: bool,
    },
    /// v3.2.0 按需增强版 PTC 脚本检查点实时进度事件（kind/type == "ptc_checkpoint"）
    PtcCheckpoint {
        session_id: Option<String>,
        turn_id: Option<String>,
        description: String,
        checkpoint: PtcCheckpointItem,
    },
    /// v2.0.0 每步 Prompt Prefix Cache 稳定性 + 服务端缓存命中率 + 六槽位分布遥测事件
    CacheTelemetry(CacheTelemetrySnapshot),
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
    /// 返回事件自带的 `session_id`（若后端在该事件体中携带了会话 ID）。
    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::Start { session_id, .. } if !session_id.is_empty() => Some(session_id.as_str()),
            Self::ContextCompacted { session_id, .. }
            | Self::FocusUpdate { session_id, .. }
            | Self::StepsUpdate { session_id, .. }
            | Self::ArtifactEvent { session_id, .. }
            | Self::SessionTitle { session_id, .. }
            | Self::PtcCheckpoint { session_id, .. }
            | Self::End { session_id, .. } => session_id.as_deref().filter(|s| !s.is_empty()),
            _ => None,
        }
    }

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
            "session_title" => {
                let title = obj
                    .get("title")
                    .and_then(|x| x.as_str())
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_string();
                if title.is_empty() {
                    return None;
                }
                Some(Self::SessionTitle {
                    session_id: obj
                        .get("sessionId")
                        .or_else(|| obj.get("session_id"))
                        .and_then(|x| x.as_str())
                        .map(str::to_string),
                    title,
                    auto_titled: obj
                        .get("autoTitled")
                        .or_else(|| obj.get("auto_titled"))
                        .and_then(|x| x.as_bool())
                        .unwrap_or(true),
                })
            }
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
                duration_ms: obj
                    .get("durationMs")
                    .or_else(|| obj.get("duration_ms"))
                    .and_then(|x| x.as_u64()),
                truncated: obj
                    .get("truncated")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
                full_length: obj
                    .get("fullLength")
                    .or_else(|| obj.get("full_length"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as usize),
                output_ref: obj
                    .get("outputRef")
                    .or_else(|| obj.get("output_ref"))
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(String::from),
                context_folded: obj
                    .get("contextFolded")
                    .or_else(|| obj.get("context_folded"))
                    .and_then(|x| x.as_bool()),
                pinned: obj.get("pinned").and_then(|x| x.as_bool()),
                preview_truncated: obj
                    .get("previewTruncated")
                    .or_else(|| obj.get("preview_truncated"))
                    .and_then(|x| x.as_bool()),
            }),
            "context_compacted" | "context-compacted" => Some(Self::ContextCompacted {
                session_id: obj
                    .get("sessionId")
                    .or_else(|| obj.get("session_id"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
                before_chars: obj
                    .get("beforeChars")
                    .or_else(|| obj.get("before_chars"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as usize),
                after_chars: obj
                    .get("afterChars")
                    .or_else(|| obj.get("after_chars"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as usize),
                saved_chars: obj
                    .get("savedChars")
                    .or_else(|| obj.get("saved_chars"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as usize),
                reason: obj
                    .get("reason")
                    .or_else(|| obj.get("trigger"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
                summary: obj
                    .get("summary")
                    .or_else(|| obj.get("note"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
            }),
            "focus_update" | "focus-update" => Some(Self::FocusUpdate {
                session_id: obj
                    .get("sessionId")
                    .or_else(|| obj.get("session_id"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
                focus: obj
                    .get("focus")
                    .or_else(|| obj.get("title"))
                    .or_else(|| obj.get("label"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string(),
                stage: obj
                    .get("stage")
                    .or_else(|| obj.get("phase"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
                detail: obj
                    .get("detail")
                    .or_else(|| obj.get("summary"))
                    .and_then(|x| x.as_str())
                    .map(String::from),
            }),
            "steps_update" | "steps-update" => {
                let steps: Vec<PlanStepItem> = obj
                    .get("steps")
                    .and_then(|x| x.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| {
                                serde_json::from_value::<PlanStepItem>(item.clone()).ok()
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let current_step = obj
                    .get("currentStep")
                    .or_else(|| obj.get("current_step"))
                    .and_then(|x| x.as_u64())
                    .map(|n| n as usize);
                Some(Self::StepsUpdate {
                    session_id: obj
                        .get("sessionId")
                        .or_else(|| obj.get("session_id"))
                        .and_then(|x| x.as_str())
                        .map(String::from),
                    steps,
                    current_step,
                })
            }
            "artifact_event" | "artifact-event" | "artifact_created" | "artifact_updated"
            | "artifact" => {
                let src = obj
                    .get("artifact")
                    .and_then(|x| x.as_object())
                    .unwrap_or(obj);
                let artifact_id = src
                    .get("artifactId")
                    .or_else(|| src.get("artifact_id"))
                    .or_else(|| src.get("id"))
                    .and_then(|x| x.as_str())
                    .unwrap_or_default()
                    .to_string();
                let action = obj
                    .get("action")
                    .and_then(|x| x.as_str())
                    .unwrap_or(tag)
                    .to_string();
                Some(Self::ArtifactEvent {
                    session_id: obj
                        .get("sessionId")
                        .or_else(|| obj.get("session_id"))
                        .and_then(|x| x.as_str())
                        .map(String::from),
                    artifact_id,
                    action,
                    kind: src.get("kind").and_then(|x| x.as_str()).map(String::from),
                    title: src.get("title").and_then(|x| x.as_str()).map(String::from),
                    status: src.get("status").and_then(|x| x.as_str()).map(String::from),
                    rel_path: src
                        .get("relPath")
                        .or_else(|| src.get("rel_path"))
                        .and_then(|x| x.as_str())
                        .map(String::from),
                })
            }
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
                let src = obj.get("pushed").and_then(|x| x.as_object()).unwrap_or(obj);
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
            "ptc_checkpoint" | "ptc-checkpoint" => {
                let cp_obj = obj
                    .get("checkpoint")
                    .and_then(|x| x.as_object())
                    .unwrap_or(obj);
                let index = cp_obj.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                let label = cp_obj
                    .get("label")
                    .and_then(|x| x.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("阶段检查点")
                    .to_string();
                let data_summary = cp_obj
                    .get("data")
                    .map(|d| {
                        let raw = match d {
                            Value::Null => String::new(),
                            Value::String(s) => s.trim().to_string(),
                            other => other.to_string(),
                        };
                        let mut out: String = raw.chars().take(160).collect();
                        if raw.chars().count() > 160 {
                            out.push_str("...");
                        }
                        out
                    })
                    .unwrap_or_default();
                let truncated = cp_obj
                    .get("truncated")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false);
                let at = cp_obj.get("at").and_then(|x| {
                    x.as_str()
                        .map(str::to_string)
                        .or_else(|| x.as_u64().map(|ms| ms.to_string()))
                });
                Some(Self::PtcCheckpoint {
                    session_id: obj
                        .get("sessionId")
                        .or_else(|| obj.get("session_id"))
                        .and_then(|x| x.as_str())
                        .map(str::to_string),
                    turn_id: obj
                        .get("turnId")
                        .or_else(|| obj.get("turn_id"))
                        .and_then(|x| x.as_str())
                        .map(str::to_string),
                    description: obj
                        .get("description")
                        .and_then(|x| x.as_str())
                        .map(str::trim)
                        .unwrap_or_default()
                        .to_string(),
                    checkpoint: PtcCheckpointItem {
                        index,
                        label,
                        data_summary,
                        truncated,
                        at,
                    },
                })
            }
            "cache_telemetry" => Some(Self::CacheTelemetry(
                CacheTelemetrySnapshot::from_json_value(v),
            )),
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
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub is_native: Option<bool>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub auto_titled: bool,
    #[serde(default)]
    pub title_locked: bool,
    #[serde(default)]
    pub updated_at: Option<f64>,
    #[serde(default)]
    pub message_count: Option<u64>,
}


#[allow(dead_code)]
impl SessionMeta {
    /// 识别会话是否为 AgentSoul 原生会话（优先读后端 `isNative`，缺失时按统一前缀规则向后兼容旧 Core）。
    pub fn resolved_is_native(&self) -> bool {
        if let Some(native) = self.is_native {
            return native;
        }
        if let Some(src) = self
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let low = src.to_ascii_lowercase();
            if !matches!(
                low.as_str(),
                "native" | "soul" | "desktop" | "web" | "v4" | "agentsoul"
            ) {
                return false;
            }
        }
        Self::infer_external_source_from_id(&self.id).is_none()
    }

    pub fn infer_external_source_from_id(id: &str) -> Option<&'static str> {
        let low = id.trim().to_ascii_lowercase();
        let has_prefix = |p: &str| {
            low.strip_prefix(p).is_some_and(|rest| {
                rest.starts_with('-')
                    || rest.starts_with('_')
                    || rest.starts_with(':')
                    || rest.starts_with('.')
            })
        };
        if has_prefix("agy") || has_prefix("antigravity") {
            Some("agy")
        } else if has_prefix("ab") || has_prefix("aurabot") || has_prefix("qq") {
            Some("aurabot")
        } else if has_prefix("dsh") {
            Some("dsh")
        } else if has_prefix("wb") || has_prefix("workbuddy") {
            Some("wb")
        } else if has_prefix("claude") || has_prefix("cc") {
            Some("claude")
        } else if has_prefix("codex") {
            Some("codex")
        } else if has_prefix("cursor") {
            Some("cursor")
        } else if has_prefix("gemini") {
            Some("gemini")
        } else if has_prefix("windsurf") {
            Some("windsurf")
        } else if has_prefix("cline") {
            Some("cline")
        } else if has_prefix("opencode") {
            Some("opencode")
        } else if has_prefix("ext")
            || has_prefix("external")
            || has_prefix("mirror")
            || has_prefix("sync")
        {
            Some("external")
        } else {
            None
        }
    }

    /// 外部平台紧凑展示标签（原生会话返回 `None`）。
    pub fn resolved_source_tag(&self) -> Option<&'static str> {
        if self.resolved_is_native() {
            return None;
        }
        let key = self
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("native"))
            .map(|s| s.to_ascii_lowercase())
            .or_else(|| Self::infer_external_source_from_id(&self.id).map(str::to_string))
            .unwrap_or_else(|| "external".to_string());
        Some(match key.as_str() {
            "agy" | "antigravity" => "AGY",
            "aurabot" | "ab" | "qq" => "AuraBot",
            "dsh" => "DSH",
            "wb" | "workbuddy" => "WB",
            "claude" | "cc" => "Claude",
            "codex" => "Codex",
            "cursor" => "Cursor",
            "gemini" => "Gemini",
            "windsurf" => "Windsurf",
            "cline" => "Cline",
            "opencode" => "OpenCode",
            _ => "外部",
        })
    }

    /// 统一活跃时间戳（毫秒）。
    pub fn activity_ts_ms(&self) -> Option<f64> {
        if let Some(u) = self.updated_at.filter(|v| v.is_finite() && *v > 0.0) {
            return Some(u);
        }
        if let Some(m) = self.mtime.filter(|v| v.is_finite() && *v > 0.0) {
            return Some(m);
        }
        if let Some(v) = self.created_at.as_ref() {
            if let Some(n) = v.as_f64().filter(|x| x.is_finite() && *x > 0.0) {
                return Some(n);
            }
        }
        None
    }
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
    pub native_count: Option<usize>,
    #[serde(default)]
    pub external_count: Option<usize>,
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
    pub title: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub auto_titled: Option<bool>,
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
    #[serde(default)]
    pub steer: Option<bool>,
    #[serde(default)]
    pub continue_turn: Option<bool>,
    /// v2.2 历史 tool_result 帧的真实执行成败标志（避免前端硬编码 Some(true)）
    #[serde(default)]
    pub ok: Option<bool>,
    #[serde(default, alias = "is_error", alias = "isError")]
    pub is_error: Option<bool>,
    #[serde(default, alias = "duration_ms", alias = "durationMs")]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub truncated: Option<bool>,
    #[serde(default, alias = "full_length", alias = "fullLength")]
    pub full_length: Option<usize>,
    #[serde(default, alias = "output_ref", alias = "outputRef")]
    pub output_ref: Option<String>,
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
    #[serde(default, deserialize_with = "de_opt_error_text")]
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
    #[serde(default)]
    pub presence_lease: Option<Value>,
}


impl OutboxRecentItem {
    /// 诚实解析出站投递终态（Wave 8 P1-15）：
    /// - 显式状态严格映射 `queued` / `sent` / `unconfirmed` / `failed` / `deduped`；
    /// - 任何未识别的显式状态一律返回 `"unconfirmed"`，绝不靠 `ok: true` 推断为 `"sent"`；
    /// - 无显式状态时，仅当 `ok == true` 且存在网关回执证据（`retcode == Some(0)` 或 `message_id.is_some()`）才标记 `"sent"`，
    ///   否则无法证实送达时一律诚实返回 `"unconfirmed"`。
    pub fn honest_delivery_state(&self) -> &'static str {
        let explicit = self
            .delivery_state
            .as_deref()
            .or(self.delivery_status.as_deref())
            .or(self.state.as_deref())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        if self.unconfirmed
            || self.unconfirmed_id.is_some()
            || matches!(explicit.as_deref(), Some("unconfirmed"))
        {
            return "unconfirmed";
        }
        if let Some(ref st) = explicit {
            return match st.as_str() {
                "queued" | "pending" | "enqueued" => "queued",
                "sent" | "delivered" | "confirmed" => "sent",
                "failed" | "error" | "rejected" | "discarded" => "failed",
                "deduped" | "deduplicated" => "deduped",
                _ => "unconfirmed",
            };
        }
        if self.deduped {
            "deduped"
        } else if !self.ok {
            "failed"
        } else if self.retcode == Some(0) || self.message_id.is_some() {
            "sent"
        } else {
            "unconfirmed"
        }
    }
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
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub tier: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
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


/// 当前 UTC Unix 毫秒时间戳（零外部依赖）。
pub fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}


/// 零依赖纯 Rust RFC3339 时间戳解析（支持 `YYYY-MM-DDTHH:MM:SS(.sss)?(Z|+HH:MM|-HH:MM)`），
/// 返回 UTC 毫秒时间戳，格式非法时安全返回 `None`。
pub fn parse_rfc3339_utc_ms(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b't' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    let min: u32 = s.get(14..16)?.parse().ok()?;
    let sec: u32 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let mut idx = 19usize;
    let mut millis: i64 = 0;
    if b.get(idx) == Some(&b'.') {
        idx += 1;
        let start = idx;
        while idx < b.len() && b[idx].is_ascii_digit() {
            idx += 1;
        }
        let frac = s.get(start..idx)?;
        if frac.is_empty() {
            return None;
        }
        let mut mul = 100_i64;
        for ch in frac.bytes().take(3) {
            millis += i64::from(ch - b'0') * mul;
            mul /= 10;
        }
    }
    let tz = s.get(idx..)?;
    let offset_sec: i64 = if tz == "Z" || tz == "z" {
        0
    } else if tz.len() == 6
        && (tz.starts_with('+') || tz.starts_with('-'))
        && tz.as_bytes()[3] == b':'
    {
        let sign = if tz.starts_with('+') { 1_i64 } else { -1_i64 };
        let th: i64 = tz.get(1..3)?.parse().ok()?;
        let tm: i64 = tz.get(4..6)?.parse().ok()?;
        if th > 23 || tm > 59 {
            return None;
        }
        sign * (th * 3600 + tm * 60)
    } else {
        return None;
    };

    // Howard Hinnant civil-from-days 逆变换：精确计算自 1970-01-01 起的天数
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + i64::from(doe) - 719_468;
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3600 + i64::from(min) * 60 + i64::from(sec.min(59)))?
        .checked_sub(offset_sec)?;
    secs.checked_mul(1000)?.checked_add(millis)
}


impl PresenceLeaseItem {
    pub fn effective_owner(&self) -> &str {
        self.owner
            .as_deref()
            .or(self.runtime.as_deref())
            .or(self.instance_id.as_deref())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("unassigned")
    }

    pub fn effective_epoch(&self) -> u64 {
        self.epoch.unwrap_or(self.lease_epoch)
    }

    /// 按当前 UTC 毫秒时间戳检查租约是否已经超过 `expiresAt` / `expiresAtMs`（实时降级，绝不保留过期绿灯）。
    pub fn is_expired_at(&self, now_ms: i64) -> bool {
        if let Some(exp_ms) = self.expires_at_ms {
            if exp_ms > 0 && now_ms >= exp_ms {
                return true;
            }
        }
        if let Some(ref raw) = self.expires_at {
            if let Some(ts_ms) = parse_rfc3339_utc_ms(raw) {
                if now_ms >= ts_ms {
                    return true;
                }
            }
        }
        false
    }

    pub fn is_stale_at(&self, now_ms: i64) -> bool {
        self.stale == Some(true)
            || self.state.eq_ignore_ascii_case("stale")
            || self.is_expired_at(now_ms)
    }

    pub fn is_active_at(&self, now_ms: i64) -> bool {
        if self.is_stale_at(now_ms) {
            return false;
        }
        self.active == Some(true) || self.state.eq_ignore_ascii_case("active")
    }

    #[allow(dead_code)]
    pub fn is_stale(&self) -> bool {
        self.is_stale_at(unix_now_ms())
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.is_active_at(unix_now_ms())
    }
}


impl PresenceStatusResponse {
    /// 检查 `checkedAt` 是否已超过容忍陈旧阈值（毫秒），用于 UI 实时提示快照过期并降级绿灯。
    pub fn is_stale_snapshot_at(&self, now_ms: i64, max_age_ms: i64) -> bool {
        let Some(ref raw) = self.checked_at else {
            return false;
        };
        if let Some(ts_ms) = parse_rfc3339_utc_ms(raw) {
            return now_ms.saturating_sub(ts_ms) > max_age_ms;
        }
        false
    }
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
    pub hot_reload: Option<bool>,
    #[serde(default)]
    pub description: Option<String>,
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


/// 逐模型能力与用户覆写元数据（`GET /api/llm/providers` & `POST /api/llm/probe-models`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelProfile {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub input_modalities: Vec<String>,
    #[serde(default)]
    pub supports_vision: bool,
    #[serde(default)]
    pub context_window: u64,
    #[serde(default)]
    pub context_window_source: String,
    #[serde(default)]
    pub max_tokens: u64,
    #[serde(default)]
    pub supports_reasoning: bool,
    #[serde(default)]
    pub reasoning_efforts: Vec<String>,
    #[serde(default)]
    pub default_reasoning_effort: String,
    #[serde(default)]
    pub disable_thinking_compat: bool,
    #[serde(default)]
    pub has_custom_override: bool,
}


impl ProviderModelProfile {
    #[allow(dead_code)]
    pub fn effective_supports_vision(&self) -> bool {
        self.supports_vision
            || self
                .input_modalities
                .iter()
                .any(|m| m.eq_ignore_ascii_case("image"))
    }
}


/// 逐模型精细覆写提交载荷（`POST /api/llm/provider-models`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOverridePayload {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub input_modalities: Vec<String>,
    #[serde(default)]
    pub supports_vision: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    #[serde(default)]
    pub supports_reasoning: bool,
    #[serde(default)]
    pub reasoning_efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reasoning_effort: Option<String>,
    #[serde(default)]
    pub disable_thinking_compat: bool,
}


/// 端点草稿/已存探测响应（`POST /api/llm/probe-models`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeModelsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub model_profiles: Vec<ProviderModelProfile>,
    #[serde(default)]
    pub count: usize,
    #[serde(default)]
    pub endpoint: Option<String>,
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
    pub model_profiles: Vec<ProviderModelProfile>,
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
pub struct RemoteAcpStatus {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub ws_path: String,
    #[serde(default)]
    pub protocol_version: u32,
    #[serde(default)]
    pub active_connections: u64,
    #[serde(default)]
    pub active_sessions: u64,
    #[serde(default)]
    pub pending_approvals: u64,
    #[serde(default)]
    pub lan_urls: Vec<String>,
    #[serde(default)]
    pub memsync_enabled: bool,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCheckpoint {
    #[serde(default)]
    pub checkpoint_id: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub frame_count: u64,
    #[serde(default)]
    pub estimated_tokens: u64,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub is_auto_safety_snapshot: bool,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCheckpoints {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub current_frame_count: u64,
    #[serde(default)]
    pub current_estimated_tokens: u64,
    #[serde(default)]
    pub checkpoints: Vec<SessionCheckpoint>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointCreateResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub checkpoint: SessionCheckpoint,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointPreview {
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub preview: String,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointDiffEndpoint {
    #[serde(default)]
    pub checkpoint_id: String,
    #[serde(default)]
    pub frame_count: u64,
    #[serde(default)]
    pub estimated_tokens: u64,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointDiffData {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub from: CheckpointDiffEndpoint,
    #[serde(default)]
    pub to: CheckpointDiffEndpoint,
    #[serde(default)]
    pub delta_frames: i64,
    #[serde(default)]
    pub delta_tokens: i64,
    #[serde(default)]
    pub added_kinds: std::collections::BTreeMap<String, u64>,
    #[serde(default)]
    pub removed_kinds: std::collections::BTreeMap<String, u64>,
    #[serde(default)]
    pub added_previews: Vec<CheckpointPreview>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointDiff {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub diff: CheckpointDiffData,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindResult {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub rewound_to: String,
    #[serde(default)]
    pub safety_checkpoint_id: String,
    #[serde(default)]
    pub active_frame_count: u64,
    #[serde(default)]
    pub preserved_original_frames: bool,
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
    #[serde(default)]
    pub six_slots: Option<SixSlotsTelemetry>,
    #[serde(default)]
    pub dsb_decision_summary: Option<DsbDecisionSummary>,
    #[serde(default)]
    pub watchdog: Option<WatchdogTelemetry>,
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
    #[serde(default)]
    pub six_slots: Option<SixSlotsTelemetry>,
    #[serde(default)]
    pub dsb_decision_summary: Option<DsbDecisionSummary>,
    #[serde(default)]
    pub watchdog: Option<WatchdogTelemetry>,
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


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FidelityBlockDetails {
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub reasons: Vec<String>,
    #[serde(default)]
    pub retention: Option<f64>,
    #[serde(default)]
    pub pre_retention: Option<f64>,
    #[serde(default)]
    pub critical_retention: Option<f64>,
    #[serde(default)]
    pub conflict_count: usize,
    #[serde(default)]
    pub missing_critical_count: usize,
    #[serde(default)]
    pub restored_anchors: usize,
    #[serde(default)]
    pub restore_budget: usize,
    #[serde(default)]
    pub restore_budget_remaining: usize,
    #[serde(default)]
    pub obligation_count: usize,
    #[serde(default)]
    pub missing_obligation_count: usize,
    #[serde(default)]
    pub missing_obligation_seqs: Vec<i64>,
    #[serde(default)]
    pub proposed_compact_frames: usize,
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
    pub would_commit: Option<bool>,
    #[serde(default)]
    pub skipped: bool,
    #[serde(default)]
    pub skipped_reason: Option<String>,
    #[serde(default)]
    pub fidelity_block_details: Option<FidelityBlockDetails>,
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
    pub message: Option<String>,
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
    #[serde(default)]
    pub supports_vision: bool,
    #[serde(default)]
    pub context_window_source: String,
    #[serde(default)]
    pub default_reasoning_effort: String,
    #[serde(default)]
    pub disable_thinking_compat: bool,
}


impl SelectableModelItem {
    /// 当前模型是否支持图片/视觉多模态输入。
    #[allow(dead_code)]
    pub fn supports_image_input(&self) -> bool {
        self.supports_vision
            || self
                .input_modalities
                .iter()
                .any(|m| m.eq_ignore_ascii_case("image"))
    }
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
        let picked = models
            .iter()
            .find(|m| m.active)
            .or_else(|| models.first())?;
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

                if let Some(arr) = map
                    .get("reasoningLevels")
                    .or_else(|| map.get("reasoning_levels"))
                    .and_then(|x| x.as_array())
                {
                    resp.reasoning_levels = arr
                        .iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect();
                }

                if let Some(arr) = map.get("models").and_then(|x| x.as_array()) {
                    resp.models = arr
                        .iter()
                        .filter_map(|x| {
                            serde_json::from_value::<SelectableModelItem>(x.clone()).ok()
                        })
                        .collect();
                }

                // 兼容 `{ ok: true, ...array }` 展开形态（键为 "0", "1", ...）
                if resp.models.is_empty() {
                    let mut indexed: Vec<(usize, SelectableModelItem)> = Vec::new();
                    for (k, val) in &map {
                        if let Ok(idx) = k.parse::<usize>() {
                            if let Ok(item) =
                                serde_json::from_value::<SelectableModelItem>(val.clone())
                            {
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
                        .filter_map(|x| {
                            serde_json::from_value::<SelectableProviderGroup>(x.clone()).ok()
                        })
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
                    model_config =
                        serde_json::from_value::<SessionModelConfig>(inner_mc.clone()).ok();
                } else {
                    model_config =
                        serde_json::from_value::<SessionModelConfig>(mc_val.clone()).ok();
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
    /// 随消息一并发送的图片（base64 内嵌，空数组时不序列化以兼容历史请求体）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageView>,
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
            images: Vec::new(),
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

        let input_tokens =
            pick_u64(obj, &["inputTokens", "input_tokens", "promptTokens"]).or_else(|| {
                usage.and_then(|u| pick_u64(u, &["inputTokens", "input_tokens", "promptTokens"]))
            });
        let output_tokens = pick_u64(obj, &["outputTokens", "output_tokens", "completionTokens"])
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
            system_prefix_hash: pick_nonempty_str(obj, &["systemPrefixHash", "system_prefix_hash"]),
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
    pub preset: Option<Value>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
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
            cross_platform_edges: pick_u64(obj, &["crossPlatformEdges", "cross_platform_edges"])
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
                manifest_obj
                    .and_then(|m| pick_nonempty_str(m, &["manifestSha256", "manifest_sha256"]))
            });

        let valid = pick_bool(obj, &["valid"])
            .or_else(|| verify_obj.and_then(|m| pick_bool(m, &["valid"])))
            .or_else(|| if exported && ok { Some(true) } else { None });

        let credential_leak_count =
            pick_u64(obj, &["credentialLeakCount", "credential_leak_count"])
                .map(|n| n as usize)
                .or_else(|| {
                    verify_obj
                        .and_then(|m| {
                            pick_u64(m, &["credentialLeakCount", "credential_leak_count"])
                        })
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

pub(super) fn de_null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}


/// 宽容字符串/结构化错误对象数组反序列化器：
/// 兼容 `null` -> 空列表；数组元素支持纯字符串或 `{ side, index, rolePreset|role, code, error|message }` 对象。
fn de_error_strings_vec<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    fn format_err_item(v: &Value) -> Option<String> {
        match v {
            Value::Null => None,
            Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }
            Value::Object(map) => {
                let side = map
                    .get("side")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let role = map
                    .get("rolePreset")
                    .or_else(|| map.get("role"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        map.get("index")
                            .and_then(Value::as_u64)
                            .map(|i| format!("#{i}"))
                    });
                let detail = map
                    .get("error")
                    .or_else(|| map.get("message"))
                    .or_else(|| map.get("code"))
                    .and_then(|x| match x {
                        Value::String(s) => Some(s.trim().to_string()),
                        Value::Null => None,
                        other => Some(other.to_string()),
                    })
                    .filter(|s| !s.is_empty());
                let prefix = match (side, role.as_deref()) {
                    (Some(s), Some(r)) => Some(format!("[{s}/{r}]")),
                    (Some(s), None) => Some(format!("[{s}]")),
                    (None, Some(r)) => Some(format!("[{r}]")),
                    (None, None) => None,
                };
                match (prefix, detail) {
                    (Some(p), Some(msg)) => Some(format!("{p} {msg}")),
                    (Some(p), None) => Some(p),
                    (None, Some(msg)) => Some(msg),
                    (None, None) => Some(Value::Object(map.clone()).to_string()),
                }
            }
            other => Some(other.to_string()),
        }
    }

    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => Ok(arr.iter().filter_map(format_err_item).collect()),
        Some(other) => Ok(format_err_item(&other).into_iter().collect()),
    }
}


pub(super) fn de_string_or_num<'de, D>(d: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s),
        Some(other) => Ok(other.to_string()),
    }
}


/// 宽容品牌名反序列化：兼容 `null` / JSON String / Core `PRESENCE_BRAND` JSON Object（提取 `name`）。
pub(super) fn de_opt_brand_name<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(Value::Object(map)) => {
            for key in ["name", "title", "label", "module", "id"] {
                if let Some(s) = map.get(key).and_then(Value::as_str) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return Ok(Some(trimmed.to_string()));
                    }
                }
            }
            Ok(None)
        }
        Some(other) => Ok(Some(other.to_string())),
    }
}


/// 宽容错误字段反序列化：兼容 `null` / String / Core 结构化错误对象（如 `{"code":"RECONNECT_GAVE_UP","detail":"...","at":"..."}`）。
pub(super) fn de_opt_error_text<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(Value::Object(map)) => {
            let code = map
                .get("code")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let detail = map
                .get("detail")
                .or_else(|| map.get("message"))
                .or_else(|| map.get("error"))
                .or_else(|| map.get("reason"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match (code, detail) {
                (Some(c), Some(d)) => Ok(Some(format!("[{c}] {d}"))),
                (Some(c), None) => Ok(Some(format!("[{c}]"))),
                (None, Some(d)) => Ok(Some(d.to_string())),
                (None, None) => {
                    if map.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some(Value::Object(map).to_string()))
                    }
                }
            }
        }
        Some(other) => Ok(Some(other.to_string())),
    }
}


/// 宽容可选字符串反序列化：兼容 `string` / `integer` / `float` / `bool` / `null`（防后端数字 `tier: 2` 等触发反序列化崩溃）。
pub(super) fn de_opt_string_or_num<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            if s.is_empty() {
                Ok(None)
            } else {
                Ok(Some(s))
            }
        }
        Some(other) => Ok(Some(other.to_string())),
    }
}


/// 宽容 `u8` 反序列化：兼容整数、数字字符串与 `null`。
pub(super) fn de_u8_or_string<'de, D>(d: D) -> Result<u8, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(0),
        Some(Value::Number(n)) => Ok(n.as_u64().unwrap_or(0).min(u8::MAX as u64) as u8),
        Some(Value::String(s)) => Ok(s.trim().parse::<u8>().unwrap_or(0)),
        Some(_) => Ok(0),
    }
}


pub(super) fn de_dag_waves<'de, D>(d: D) -> Result<Vec<CommitteeDagWave>, D::Error>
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


// ── 16. v2.2 Antigravity 工作台：计划步骤 / ToolOutput 展开 / Artifact 审批 / Swarm 指挥台 / Core 重启 ──

#[allow(dead_code)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStepItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(
        default,
        deserialize_with = "de_null_default",
        alias = "label",
        alias = "text"
    )]
    pub title: String,
    /// `"pending"` | `"running"` | `"done"` | `"failed"` | `"skipped"`
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default)]
    pub detail: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutputResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(default, alias = "call_id")]
    pub call_id: Option<String>,
    #[serde(default, alias = "output_ref")]
    pub output_ref: Option<String>,
    #[serde(default, alias = "tool", deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default)]
    pub args: Value,
    #[serde(default, alias = "ok_result")]
    pub ok_result: Option<bool>,
    #[serde(default, alias = "duration_ms")]
    pub duration_ms: Option<u64>,
    #[serde(default, deserialize_with = "de_null_default", alias = "output")]
    pub content: String,
    #[serde(default, alias = "full_length")]
    pub full_length: Option<usize>,
    #[serde(default, alias = "total_bytes")]
    pub total_bytes: Option<usize>,
    #[serde(default, alias = "returned_bytes")]
    pub returned_bytes: Option<usize>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub truncated: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactComment {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default)]
    pub line: Option<usize>,
    #[serde(default)]
    pub quote: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub author: String,
    #[serde(default, alias = "created_at")]
    pub created_at: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactItem {
    #[serde(
        default,
        deserialize_with = "de_null_default",
        alias = "artifact_id",
        alias = "id"
    )]
    pub artifact_id: String,
    #[serde(default, deserialize_with = "de_null_default", alias = "source_id")]
    pub source_id: String,
    #[serde(default, deserialize_with = "de_null_default", alias = "rel_path")]
    pub rel_path: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default", alias = "review_status")]
    pub review_status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub comments: Vec<ArtifactComment>,
    #[serde(
        default,
        deserialize_with = "de_null_default",
        alias = "comments_count"
    )]
    pub comments_count: usize,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default, alias = "producer_session", alias = "sessionId")]
    pub producer_session: Option<String>,
    #[serde(default, alias = "producer_task")]
    pub producer_task: Option<String>,
    #[serde(default, alias = "created_at")]
    pub created_at: Option<String>,
    #[serde(default, alias = "updated_at")]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub metadata: Value,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactEventEntry {
    #[serde(default, alias = "event_id")]
    pub event_id: i64,
    #[serde(default, deserialize_with = "de_null_default", alias = "artifact_id")]
    pub artifact_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub action: String,
    #[serde(default, alias = "from_status")]
    pub from_status: Option<String>,
    #[serde(default, alias = "to_status")]
    pub to_status: Option<String>,
    #[serde(default, alias = "created_at")]
    pub created_at: Option<String>,
    #[serde(default)]
    pub detail: Value,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactListResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total: usize,
    #[serde(default, deserialize_with = "de_null_default", alias = "items")]
    pub artifacts: Vec<ArtifactItem>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactDetailResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub artifact: Option<ArtifactItem>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default, alias = "content_encoding")]
    pub content_encoding: Option<String>,
    #[serde(
        default,
        deserialize_with = "de_null_default",
        alias = "content_truncated"
    )]
    pub content_truncated: bool,
    #[serde(default, alias = "mime_type")]
    pub mime_type: Option<String>,
    #[serde(default, alias = "content_error")]
    pub content_error: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub comments: Vec<ArtifactComment>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub events: Vec<ArtifactEventEntry>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactReviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub artifact: Option<ArtifactItem>,
    #[serde(default, alias = "artifact_id")]
    pub artifact_id: Option<String>,
    #[serde(default)]
    pub decision: Option<String>,
    #[serde(default, alias = "review_status")]
    pub review_status: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, alias = "feedback_text")]
    pub feedback_text: Option<String>,
    #[serde(default, alias = "session_feedback")]
    pub session_feedback: Value,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreRestartResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub restarting: bool,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


impl SwarmMemberSeatState {
    pub fn from_worker(worker: &TeamWorkerInfo) -> Self {
        if worker.killed {
            return Self::Killed;
        }
        Self::from_status_str(&worker.status)
    }

    pub fn from_status_str(status: &str) -> Self {
        match status.trim().to_ascii_lowercase().as_str() {
            "killed" | "aborted" | "terminated" => Self::Killed,
            "stopped" | "paused" | "offline" | "exited" | "done" | "completed" => Self::Stopped,
            "working" | "running" | "active" | "spawning" | "executing" => Self::Working,
            _ => Self::Waiting,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Working => "工作中",
            Self::Waiting => "休眠待命",
            Self::Stopped => "已停驻",
            Self::Killed => "已终止",
        }
    }

    #[allow(dead_code)]
    pub fn code_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Stopped => "stopped",
            Self::Killed => "killed",
        }
    }
}


impl SwarmPlanThread {
    /// 返回 `(已完成任务数, 总任务数)`。
    pub fn progress_counts(&self) -> (usize, usize) {
        let total = self.tasks.len();
        let done = self
            .tasks
            .iter()
            .filter(|t| {
                matches!(
                    t.status.trim().to_ascii_lowercase().as_str(),
                    "done" | "skipped" | "completed"
                )
            })
            .count();
        (done, total)
    }
}


impl SwarmChannelInfo {
    pub fn effective_name(&self) -> &str {
        if !self.channel.trim().is_empty() {
            self.channel.trim()
        } else if !self.name.trim().is_empty() {
            self.name.trim()
        } else {
            "main"
        }
    }
}


#[allow(dead_code)]
impl SwarmMemberModelSwitchResponse {
    pub fn effective_member_name(&self) -> Option<&str> {
        swarm_member_name_of(&self.member)
    }

    pub fn effective_model(&self) -> Option<&str> {
        self.current_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.model.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .or_else(|| swarm_member_str_field(&self.member, "model"))
            .or_else(|| self.model_pool.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .or_else(|| swarm_member_str_field(&self.member, "modelPool"))
    }

    pub fn effective_preserved_context(&self) -> bool {
        self.preserved_context || self.context_preserved.unwrap_or(false)
    }
}


#[allow(dead_code)]
impl SwarmMemberSeatResponse {
    pub fn effective_member_name(&self) -> Option<&str> {
        swarm_member_name_of(&self.member)
    }

    pub fn effective_status(&self) -> Option<&str> {
        self.status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| swarm_member_str_field(&self.member, "status"))
    }

    pub fn effective_away(&self) -> bool {
        self.away
            || self
                .member
                .as_ref()
                .and_then(Value::as_object)
                .and_then(|m| m.get("away"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
    }
}


#[allow(dead_code)]
impl SwarmStallCheckResponse {
    pub fn effective_idle_ms(&self) -> u64 {
        self.idle_ms.or(self.board_silent_ms).unwrap_or(0)
    }

    pub fn effective_message(&self) -> Option<&str> {
        self.message
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.reason.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .or_else(|| self.text.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    }

    pub fn is_alerted(&self) -> bool {
        self.alerted
            || self
                .emitted
                .as_ref()
                .is_some_and(|v| !v.is_null() && *v != Value::Bool(false))
    }
}


// ── 17b. Codex 专家台 v3.0 (/api/team/codex/*) ─────────────────────────────

/// 宽容卡顿告警反序列化：兼容 `null` / `false` / `true` / 非空字符串。
pub(super) fn de_opt_stall_warning<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some("长时间无新输出，建议一键升 GPT 接管".to_string())),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(other) => Ok(Some(other.to_string())),
    }
}


impl CodexDeepSeekPricing {
    pub fn is_offpeak(&self) -> bool {
        let t = self.tier.trim().to_ascii_lowercase();
        let w = self.window.trim().to_ascii_lowercase();
        t == "offpeak" || w == "offpeak" || (self.multiplier > 0.0 && self.multiplier < 0.9)
    }

    pub fn display_label(&self) -> String {
        if !self.label.trim().is_empty() {
            return self.label.trim().to_string();
        }
        if !self.short_label.trim().is_empty() {
            return self.short_label.trim().to_string();
        }
        if self.is_offpeak() {
            "闲时 0.5x".to_string()
        } else {
            "高峰 1x".to_string()
        }
    }

    pub fn switch_hint(&self) -> &str {
        if !self.next_switch_text.trim().is_empty() {
            self.next_switch_text.trim()
        } else {
            self.next_change_hint.trim()
        }
    }
}


impl CodexPoolStatus {
    pub fn effective_routing_mode(&self) -> &str {
        if !self.routing_mode.trim().is_empty() {
            self.routing_mode.trim()
        } else if let Some(ref rm) = self.route_mode {
            if !rm.trim().is_empty() {
                rm.trim()
            } else {
                "smart"
            }
        } else {
            "smart"
        }
    }

    pub fn is_official_cooling_down(&self) -> bool {
        self.official_cooling_down
            || self.official_quota.cooling_down
            || self.providers.official.cooling_down
            || self
                .official_quota
                .cooling_until
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty() && s.trim() != "0")
    }

    pub fn cooling_reason_text(&self) -> Option<&str> {
        self.official_exhausted_reason
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.providers
                    .official
                    .cooldown_reason
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                self.official_quota
                    .cooling_reason
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }
}


impl CodexAgentDto {
    pub fn is_running(&self) -> bool {
        matches!(
            self.status.trim().to_ascii_lowercase().as_str(),
            "running" | "working" | "thinking" | "active" | "starting" | "queued"
        )
    }

    pub fn is_active(&self) -> bool {
        self.is_running()
    }

    pub fn display_name(&self) -> &str {
        if !self.name.trim().is_empty() {
            self.name.trim()
        } else if !self.id.trim().is_empty() {
            self.id.trim()
        } else {
            "Codex 专家"
        }
    }
}


impl CodexPipelineDto {
    pub fn is_active(&self) -> bool {
        matches!(
            self.status.trim().to_ascii_lowercase().as_str(),
            "running" | "active" | "pending" | "starting"
        )
    }
}


/// 容忍 JSON Array / Object Map / null：后端 `pipelines` 字段返回 `PIPELINE_PRESETS` Map 时
/// 绝不触发 `invalid type: map, expected a sequence` 崩溃，真实活跃流水线由 `activePipelines` 提供。
pub(super) fn de_vec_or_ignore_map<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    match val {
        serde_json::Value::Array(arr) => Ok(arr
            .into_iter()
            .filter_map(|item| serde_json::from_value::<T>(item).ok())
            .collect()),
        _ => Ok(Vec::new()),
    }
}


impl CodexDeckOverviewResponse {
    pub fn effective_pipelines(&self) -> &[CodexPipelineDto] {
        if !self.active_pipelines.is_empty() {
            &self.active_pipelines
        } else {
            &self.pipelines
        }
    }
}


impl CodexDiffResponse {
    pub fn effective_files(&self) -> &[CodexDiffFileDto] {
        if !self.files.is_empty() {
            &self.files
        } else if let Some(ref s) = self.summary {
            &s.files
        } else {
            &[]
        }
    }

    pub fn effective_diff_text(&self) -> &str {
        if let Some(ref fd) = self.file_diff {
            if !fd.diff.is_empty() {
                return fd.diff.as_str();
            }
        }
        self.diff.as_str()
    }

    #[allow(dead_code)]
    pub fn effective_truncated(&self) -> bool {
        self.truncated || self.file_diff.as_ref().is_some_and(|fd| fd.truncated)
    }

    pub fn effective_totals(&self) -> (usize, usize, usize) {
        if let Some(ref s) = self.summary {
            let cf = self.changed_files.max(s.changed_files).max(s.files.len());
            let ins = self.insertions.max(s.insertions);
            let del = self.deletions.max(s.deletions);
            (cf, ins, del)
        } else {
            (
                self.changed_files.max(self.files.len()),
                self.insertions,
                self.deletions,
            )
        }
    }
}


impl CodexReportResponse {
    pub fn effective_markdown(&self) -> &str {
        if !self.markdown.trim().is_empty() {
            &self.markdown
        } else {
            &self.report
        }
    }
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DualBatchSpawnResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub swarm_id: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cli_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub soul_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub codex_agents: Vec<CodexAgentDto>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub soul_members: Vec<serde_json::Value>,
    #[serde(default, deserialize_with = "de_error_strings_vec")]
    pub errors: Vec<String>,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub message: String,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveStateDistribution {
    #[serde(default, deserialize_with = "de_null_default")]
    pub idle: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub exploring: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub focused: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub transitioning: f64,
    #[serde(
        default,
        deserialize_with = "de_null_default",
        alias = "recallReady",
        alias = "recall_ready"
    )]
    pub recall_ready: f64,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveDejaVuCounts {
    #[serde(default, deserialize_with = "de_null_default")]
    pub active: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub archived: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub seeds: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub events: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub feedbacks: usize,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveDejaVuSnapshot {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ready: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub shared_with_plugin_host: bool,
    #[serde(default)]
    pub counts: CognitiveDejaVuCounts,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recent_cards: Vec<DejaVuCard>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveFeedbackStats {
    #[serde(default, deserialize_with = "de_null_default")]
    pub adopted: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dismissed: usize,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveFusionMeta {
    #[serde(default, deserialize_with = "de_null_default")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scoring_mode: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub max_context_boost: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_fusion_queries: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_boosted_hits: usize,
    #[serde(default)]
    pub feedback_stats: CognitiveFeedbackStats,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveOverviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub generated_at: Option<String>,
    #[serde(default)]
    pub hmm: CognitiveHmmSnapshot,
    #[serde(default)]
    pub dejavu: CognitiveDejaVuSnapshot,
    #[serde(default)]
    pub fusion: CognitiveFusionMeta,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveMatchItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scope: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub current_text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub pending_text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub conflict_score: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub threshold: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub confirm_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub evidence_ptrs: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub base_score: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hmm_context_boost: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub final_score: f64,
    #[serde(default)]
    pub matched_state: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub matched_terms: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub boost_reasons: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub is_risk: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hint: String,
    #[serde(default)]
    pub updated_at: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveRiskHint {
    #[serde(default, deserialize_with = "de_null_default")]
    pub card_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub severity: String,
    #[serde(default)]
    pub matched_state: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hint: String,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveQueryResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub query: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scoring_mode: String,
    #[serde(default)]
    pub hmm_context: CognitiveHmmSnapshot,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_candidates: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub matches: Vec<CognitiveMatchItem>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub risk_hints: Vec<CognitiveRiskHint>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub ms: u64,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveTimelineEvent {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub source: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub event_type: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub from_state: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
    #[serde(default)]
    pub card_id: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub metadata: Value,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveTimelineResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub events: Vec<CognitiveTimelineEvent>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveFeedbackResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub action: String,
    #[serde(default)]
    pub card_id: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub matched_state: Option<String>,
    #[serde(
        default,
        deserialize_with = "de_null_default",
        alias = "persistedDejaVuEvent",
        alias = "persisted_dejavu_event"
    )]
    pub persisted_dejavu_event: bool,
    #[serde(default)]
    pub feedback_stats: CognitiveFeedbackStats,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


fn sanitize_p3r_wallpaper_slug_remote(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .map(str::to_string)
}


pub(super) fn deserialize_opt_u8_lossy<'de, D>(deserializer: D) -> Result<Option<u8>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(v) = opt else {
        return Ok(None);
    };
    if let Some(u) = v.as_u64() {
        return Ok(Some(u.min(u8::MAX as u64) as u8));
    }
    if let Some(i) = v.as_i64() {
        return Ok(Some(i.clamp(0, u8::MAX as i64) as u8));
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() {
            return Ok(Some(f.round().clamp(0.0, u8::MAX as f64) as u8));
        }
    }
    Ok(None)
}


impl ThemeOverridesRemoteDto {
    pub fn apply_to_local(
        &self,
        base: &crate::theme::ThemeOverrides,
    ) -> crate::theme::ThemeOverrides {
        let mut out = base.clone();
        out.palette_theme_id = self
            .palette_theme_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(crate::theme::ThemeId::from_str_id);
        if let Some(bm) = self.backdrop_mode.as_deref() {
            out.backdrop_mode = match bm.trim().to_ascii_lowercase().as_str() {
                "image" => crate::theme::BackdropMode::Image,
                "ambient" => crate::theme::BackdropMode::Ambient,
                "minimal" => crate::theme::BackdropMode::Minimal,
                "none" | "off" => crate::theme::BackdropMode::None,
                _ => out.backdrop_mode,
            };
        }
        if let Some(op) = self.backdrop_opacity {
            if op.is_finite() {
                out.backdrop_opacity = op;
            }
        }
        out.surface_style = self.surface_style.as_deref().and_then(|s| {
            match s.trim().to_ascii_lowercase().as_str() {
                "glass" => Some(crate::theme::SurfaceStyleOverride::Glass),
                "liquid-glass" | "liquid_glass" | "liquidglass" => {
                    Some(crate::theme::SurfaceStyleOverride::LiquidGlass)
                }
                "paper" => Some(crate::theme::SurfaceStyleOverride::Paper),
                "chamfer" => Some(crate::theme::SurfaceStyleOverride::Chamfer),
                "bookmark" => Some(crate::theme::SurfaceStyleOverride::Bookmark),
                "double-rim" | "double_rim" | "doublerim" => {
                    Some(crate::theme::SurfaceStyleOverride::DoubleRim)
                }
                "solid" => Some(crate::theme::SurfaceStyleOverride::Solid),
                "tactical-hud" | "tactical_hud" | "tacticalhud" => {
                    Some(crate::theme::SurfaceStyleOverride::TacticalHud)
                }
                _ => None,
            }
        });
        out.glass_blur_px = self.glass_blur_px;
        if let Some(mm) = self.motion_mode.as_deref() {
            out.motion_mode = match mm.trim().to_ascii_lowercase().as_str() {
                "full" | "rich" | "normal" => crate::theme::MotionMode::Full,
                "reduced" => crate::theme::MotionMode::Reduced,
                "off" | "zen" => crate::theme::MotionMode::Off,
                _ => out.motion_mode,
            };
        }
        if let Some(fs) = self.font_scale {
            if fs.is_finite() {
                out.font_scale = fs;
            }
        }
        out.sync_avatar_on_theme_change = self.sync_avatar_on_theme_change;
        if let Some(cast) = self
            .p3r_cast_id
            .as_deref()
            .and_then(crate::theme::normalize_p3r_cast_id)
        {
            out.p3r_cast_id = Some(cast.to_string());
        }
        if let Some(slug) = sanitize_p3r_wallpaper_slug_remote(self.p3r_wallpaper_slug.as_deref()) {
            out.p3r_wallpaper_slug = Some(slug);
        }
        out.sanitized()
    }

    #[allow(dead_code)]
    pub fn from_local(ov: &crate::theme::ThemeOverrides) -> Self {
        let clean = ov.clone().sanitized();
        let backdrop_mode = match clean.backdrop_mode {
            crate::theme::BackdropMode::Image => "image",
            crate::theme::BackdropMode::Ambient => "ambient",
            crate::theme::BackdropMode::Minimal => "minimal",
            crate::theme::BackdropMode::None => "none",
        };
        let surface_style = clean.surface_style.map(|s| match s {
            crate::theme::SurfaceStyleOverride::Glass => "glass".to_string(),
            crate::theme::SurfaceStyleOverride::LiquidGlass => "liquid-glass".to_string(),
            crate::theme::SurfaceStyleOverride::Paper => "paper".to_string(),
            crate::theme::SurfaceStyleOverride::Chamfer => "chamfer".to_string(),
            crate::theme::SurfaceStyleOverride::Bookmark => "bookmark".to_string(),
            crate::theme::SurfaceStyleOverride::DoubleRim => "double-rim".to_string(),
            crate::theme::SurfaceStyleOverride::Solid => "solid".to_string(),
            crate::theme::SurfaceStyleOverride::TacticalHud => "tactical-hud".to_string(),
        });
        let motion_mode = match clean.motion_mode {
            crate::theme::MotionMode::Full => "full",
            crate::theme::MotionMode::Reduced => "reduced",
            crate::theme::MotionMode::Off => "off",
        };
        Self {
            palette_theme_id: clean.palette_theme_id.map(|t| t.as_str().to_string()),
            backdrop_mode: Some(backdrop_mode.to_string()),
            backdrop_opacity: Some(clean.backdrop_opacity),
            surface_style,
            glass_blur_px: clean.glass_blur_px,
            motion_mode: Some(motion_mode.to_string()),
            font_scale: Some(clean.font_scale),
            sync_avatar_on_theme_change: clean.sync_avatar_on_theme_change,
            p3r_cast_id: clean.p3r_cast_id,
            p3r_wallpaper_slug: clean.p3r_wallpaper_slug,
        }
    }
}


impl ExplicitUserThemeOverrides {
    /// 对比基线与编辑后覆写，仅提取用户显式改动的字段（未改动项严格保持 `None`）。
    pub fn record_diff_from(
        &mut self,
        prev_effective: &crate::theme::ThemeOverrides,
        next_edited: &crate::theme::ThemeOverrides,
    ) {
        let a = prev_effective.clone().sanitized();
        let b = next_edited.clone().sanitized();
        if a.palette_theme_id != b.palette_theme_id {
            self.palette_theme_id = b.palette_theme_id;
        }
        if a.backdrop_mode != b.backdrop_mode {
            self.backdrop_mode = Some(b.backdrop_mode);
        }
        if (a.backdrop_opacity - b.backdrop_opacity).abs() > 1e-3 {
            self.backdrop_opacity = Some(b.backdrop_opacity);
        }
        if a.surface_style != b.surface_style {
            self.surface_style = b.surface_style;
        }
        if a.glass_blur_px != b.glass_blur_px {
            self.glass_blur_px = b.glass_blur_px;
        }
        if a.motion_mode != b.motion_mode {
            self.motion_mode = Some(b.motion_mode);
        }
        if (a.font_scale - b.font_scale).abs() > 1e-3 {
            self.font_scale = Some(b.font_scale);
        }
        if a.sync_avatar_on_theme_change != b.sync_avatar_on_theme_change {
            self.sync_avatar_on_theme_change = Some(b.sync_avatar_on_theme_change);
        }
        if a.p3r_cast_id != b.p3r_cast_id {
            self.p3r_cast_id = b.p3r_cast_id;
        }
        if a.p3r_wallpaper_slug != b.p3r_wallpaper_slug {
            self.p3r_wallpaper_slug = b.p3r_wallpaper_slug;
        }
    }

    /// 构造严格稀疏的远端同步 DTO：仅包含用户明确指定过的字段，未显式修改的字段严格为 `None`。
    pub fn to_remote_dto(&self, default_sync_avatar: bool) -> ThemeOverridesRemoteDto {
        ThemeOverridesRemoteDto::from_explicit(self, default_sync_avatar)
    }

    /// 将显式用户覆盖与目标主题 manifest 默认值合成最终本地 `ThemeOverrides`，
    /// 绝不读取上一主题的有效渲染值作为基底。
    pub fn resolve_for_manifest(
        &self,
        manifest_font_scale: f32,
        manifest_motion: crate::theme::MotionMode,
    ) -> crate::theme::ThemeOverrides {
        let mut out = crate::theme::ThemeOverrides::default();
        out.font_scale = self
            .font_scale
            .unwrap_or_else(|| crate::theme_runtime_v11::clamp_font_scale(manifest_font_scale));
        out.motion_mode = self.motion_mode.unwrap_or(manifest_motion);
        if let Some(p) = self.palette_theme_id {
            out.palette_theme_id = Some(p);
        }
        if let Some(bm) = self.backdrop_mode {
            out.backdrop_mode = bm;
        }
        if let Some(op) = self.backdrop_opacity {
            out.backdrop_opacity = op;
        }
        if let Some(ss) = self.surface_style {
            out.surface_style = Some(ss);
        }
        if let Some(gb) = self.glass_blur_px {
            out.glass_blur_px = Some(gb);
        }
        if let Some(sa) = self.sync_avatar_on_theme_change {
            out.sync_avatar_on_theme_change = sa;
        }
        if let Some(cast) = self
            .p3r_cast_id
            .as_deref()
            .and_then(crate::theme::normalize_p3r_cast_id)
        {
            out.p3r_cast_id = Some(cast.to_string());
        }
        if let Some(slug) = sanitize_p3r_wallpaper_slug_remote(self.p3r_wallpaper_slug.as_deref()) {
            out.p3r_wallpaper_slug = Some(slug);
        }
        out.sanitized()
    }
}


impl ThemeOverridesRemoteDto {
    /// 仅发送用户显式设置过的字段（Wave 9 P1-19：未修改字段严格为 `None`，不将默认 1.0/Full 显式化）。
    pub fn from_explicit(explicit: &ExplicitUserThemeOverrides, default_sync_avatar: bool) -> Self {
        let backdrop_mode = explicit.backdrop_mode.map(|m| match m {
            crate::theme::BackdropMode::Image => "image".to_string(),
            crate::theme::BackdropMode::Ambient => "ambient".to_string(),
            crate::theme::BackdropMode::Minimal => "minimal".to_string(),
            crate::theme::BackdropMode::None => "none".to_string(),
        });
        let surface_style = explicit.surface_style.map(|s| match s {
            crate::theme::SurfaceStyleOverride::Glass => "glass".to_string(),
            crate::theme::SurfaceStyleOverride::LiquidGlass => "liquid-glass".to_string(),
            crate::theme::SurfaceStyleOverride::Paper => "paper".to_string(),
            crate::theme::SurfaceStyleOverride::Chamfer => "chamfer".to_string(),
            crate::theme::SurfaceStyleOverride::Bookmark => "bookmark".to_string(),
            crate::theme::SurfaceStyleOverride::DoubleRim => "double-rim".to_string(),
            crate::theme::SurfaceStyleOverride::Solid => "solid".to_string(),
            crate::theme::SurfaceStyleOverride::TacticalHud => "tactical-hud".to_string(),
        });
        let motion_mode = explicit.motion_mode.map(|m| match m {
            crate::theme::MotionMode::Full => "full".to_string(),
            crate::theme::MotionMode::Reduced => "reduced".to_string(),
            crate::theme::MotionMode::Off => "off".to_string(),
        });
        Self {
            palette_theme_id: explicit.palette_theme_id.map(|t| t.as_str().to_string()),
            backdrop_mode,
            backdrop_opacity: explicit.backdrop_opacity,
            surface_style,
            glass_blur_px: explicit.glass_blur_px,
            motion_mode,
            font_scale: explicit
                .font_scale
                .map(crate::theme_runtime_v11::clamp_font_scale),
            sync_avatar_on_theme_change: explicit
                .sync_avatar_on_theme_change
                .unwrap_or(default_sync_avatar),
            p3r_cast_id: explicit
                .p3r_cast_id
                .as_deref()
                .and_then(crate::theme::normalize_p3r_cast_id)
                .map(str::to_string),
            p3r_wallpaper_slug: sanitize_p3r_wallpaper_slug_remote(
                explicit.p3r_wallpaper_slug.as_deref(),
            ),
        }
    }

    /// 稀疏转换本地 `ThemeOverrides`：与默认值一致的 `fontScale(1.0)`、`motionMode(Full)`、`backdropMode(Image)`、
    /// `backdropOpacity(1.0)` 一律置为 `None`，防止覆盖目标主题 manifest 自身声明。
    pub fn from_local_sparse(ov: &crate::theme::ThemeOverrides) -> Self {
        let clean = ov.clone().sanitized();
        let def = crate::theme::ThemeOverrides::default();
        let mut explicit = ExplicitUserThemeOverrides::default();
        explicit.record_diff_from(&def, &clean);
        Self::from_explicit(&explicit, clean.sync_avatar_on_theme_change)
    }
}


// ── 11b. v2.5 提案 C（肺活量与一键换气）& Wave 4 主题工坊 / 社区投稿 / MicroRig 校验 ──

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextWatermarkSpec {
    #[serde(default)]
    pub warn: f64,
    #[serde(default)]
    pub alert: f64,
    #[serde(default)]
    pub emergency: f64,
    #[serde(default)]
    pub compact: f64,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingSetLayers {
    #[serde(default)]
    pub prefix_locked_tokens: u64,
    #[serde(default)]
    pub hot_working_tokens: u64,
    #[serde(default)]
    pub warm_pointer_tokens: u64,
    #[serde(default)]
    pub prefix_ratio: f64,
    #[serde(default)]
    pub hot_ratio: f64,
    #[serde(default)]
    pub warm_ratio: f64,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingSetPointers {
    #[serde(default)]
    pub total_folded_count: usize,
    #[serde(default)]
    pub step_masked_count: usize,
    #[serde(default)]
    pub saved_tokens: u64,
    #[serde(default)]
    pub step_masked_saved_tokens: u64,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingSetCacheShield {
    #[serde(default)]
    pub hit_ratio: Option<f64>,
    #[serde(default)]
    pub status: String,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingSetBreakdown {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub layers: WorkingSetLayers,
    #[serde(default)]
    pub pointers: WorkingSetPointers,
    #[serde(default)]
    pub cache_shield: WorkingSetCacheShield,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextVitalsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub context_window_source: String,
    #[serde(default)]
    pub estimated_tokens: u64,
    #[serde(default)]
    pub window_tokens: u64,
    #[serde(default)]
    pub frame_count: usize,
    #[serde(default)]
    pub max_frames: usize,
    #[serde(default)]
    pub usage_ratio: f64,
    #[serde(default)]
    pub watermark: ContextWatermarkSpec,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub working_set: Option<WorkingSetBreakdown>,
    #[serde(default)]
    pub six_slots: Option<SixSlotsTelemetry>,
    #[serde(default)]
    pub dsb_decision_summary: Option<DsbDecisionSummary>,
    #[serde(default)]
    pub watchdog: Option<WatchdogTelemetry>,
    #[serde(default)]
    pub cache_hit_ratio: Option<f64>,
    #[serde(default)]
    pub paged_out_count: usize,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


fn de_slot_tokens<'de, D>(d: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(d)?;
    let Some(v) = val else {
        return Ok(0);
    };
    match v {
        Value::Null => Ok(0),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Ok(u)
            } else if let Some(i) = n.as_i64() {
                Ok(i.max(0) as u64)
            } else if let Some(f) = n.as_f64() {
                Ok(if f.is_finite() && f > 0.0 {
                    f.round() as u64
                } else {
                    0
                })
            } else {
                Ok(0)
            }
        }
        Value::Object(map) => {
            let tok = map.get("tokens").or_else(|| map.get("value"));
            match tok {
                Some(Value::Number(n)) => {
                    if let Some(u) = n.as_u64() {
                        Ok(u)
                    } else if let Some(i) = n.as_i64() {
                        Ok(i.max(0) as u64)
                    } else if let Some(f) = n.as_f64() {
                        Ok(if f.is_finite() && f > 0.0 {
                            f.round() as u64
                        } else {
                            0
                        })
                    } else {
                        Ok(0)
                    }
                }
                _ => Ok(0),
            }
        }
        Value::String(s) => Ok(s.trim().parse::<u64>().unwrap_or(0)),
        _ => Ok(0),
    }
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefixCacheBoundary {
    #[serde(default, deserialize_with = "de_null_default")]
    pub locked_prefix_tokens: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub locked_prefix_ratio: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub locked_budget_ratio: f64,
    #[serde(default)]
    pub boundary_slot: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dynamic_tail_excluded_from_prefix: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub prefix_stable: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub prefix_match_ratio: f64,
    #[serde(default)]
    pub prefix_cache_mode: Option<String>,
}


#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SixSlots {
    #[serde(default, deserialize_with = "de_slot_tokens")]
    pub system: u64,
    #[serde(default, deserialize_with = "de_slot_tokens")]
    pub tools: u64,
    #[serde(default, deserialize_with = "de_slot_tokens")]
    pub static_skeleton: u64,
    #[serde(default, deserialize_with = "de_slot_tokens")]
    pub history: u64,
    #[serde(default, deserialize_with = "de_slot_tokens")]
    pub dynamic_tail: u64,
    #[serde(default, deserialize_with = "de_slot_tokens")]
    pub memory: u64,
}


impl SixSlots {
    pub fn merge_prefer_non_zero(&self, fallback: &Self) -> Self {
        Self {
            system: if self.system > 0 {
                self.system
            } else {
                fallback.system
            },
            tools: if self.tools > 0 {
                self.tools
            } else {
                fallback.tools
            },
            static_skeleton: if self.static_skeleton > 0 {
                self.static_skeleton
            } else {
                fallback.static_skeleton
            },
            history: if self.history > 0 {
                self.history
            } else {
                fallback.history
            },
            dynamic_tail: if self.dynamic_tail > 0 {
                self.dynamic_tail
            } else {
                fallback.dynamic_tail
            },
            memory: if self.memory > 0 {
                self.memory
            } else {
                fallback.memory
            },
        }
    }
}


#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SixSlotsTelemetryRaw {
    #[serde(default, deserialize_with = "de_null_default")]
    sampled: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    budget_tokens: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    total_tokens: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    watermark_ratio: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    prefix_cache_boundary: PrefixCacheBoundary,
    #[serde(default, deserialize_with = "de_null_default")]
    slots: SixSlots,
    #[serde(default)]
    tokens: Option<SixSlots>,
    #[serde(default)]
    ratios: Option<Value>,
    #[serde(default)]
    vctx_arbitration: Option<Value>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(from = "SixSlotsTelemetryRaw", rename_all = "camelCase")]
pub struct SixSlotsTelemetry {
    pub sampled: bool,
    pub budget_tokens: u64,
    pub total_tokens: u64,
    pub watermark_ratio: f64,
    pub prefix_cache_boundary: PrefixCacheBoundary,
    pub slots: SixSlots,
    pub tokens: Option<SixSlots>,
    pub ratios: Option<Value>,
    pub vctx_arbitration: Option<Value>,
}


impl From<SixSlotsTelemetryRaw> for SixSlotsTelemetry {
    fn from(raw: SixSlotsTelemetryRaw) -> Self {
        let merged = match &raw.tokens {
            Some(tok) => tok.merge_prefer_non_zero(&raw.slots),
            None => raw.slots.clone(),
        };
        Self {
            sampled: raw.sampled,
            budget_tokens: raw.budget_tokens,
            total_tokens: raw.total_tokens,
            watermark_ratio: raw.watermark_ratio,
            prefix_cache_boundary: raw.prefix_cache_boundary,
            slots: merged,
            tokens: raw.tokens,
            ratios: raw.ratios,
            vctx_arbitration: raw.vctx_arbitration,
        }
    }
}


impl SixSlotsTelemetry {
    /// 返回统一六槽令牌数（优先 `tokens`，回退 `slots.*.tokens` 或直接数字形态）。
    pub fn effective_slots(&self) -> SixSlots {
        match &self.tokens {
            Some(tok) => tok.merge_prefer_non_zero(&self.slots),
            None => self.slots.clone(),
        }
    }
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DsbDecisionCounts {
    #[serde(default, deserialize_with = "de_null_default")]
    pub full: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub pointer: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub omitted: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub conflict_warning: u64,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DsbDecision {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub state: Value,
    #[serde(default, deserialize_with = "de_null_default")]
    pub label: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub token_cost: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub score: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub is_hard_constraint: bool,
    #[serde(default)]
    pub warning_line: Option<String>,
}


impl DsbDecision {
    /// 识别 dSB 三态编码（兼容后端整数 `1/0/-1` 与字符串 `"full"/"pointer"/"conflict_warning"`）。
    pub fn state_code(&self) -> Option<i8> {
        match &self.state {
            Value::Number(n) => {
                let i = n
                    .as_i64()
                    .or_else(|| n.as_f64().map(|f| f.round() as i64))?;
                match i {
                    1 => Some(1),
                    0 => Some(0),
                    -1 => Some(-1),
                    _ => None,
                }
            }
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "1" | "+1" | "full" => Some(1),
                "0" | "pointer" | "pointer_omitted" | "folded" => Some(0),
                "-1" | "conflict_warning" | "conflict" | "warning" => Some(-1),
                _ => None,
            },
            _ => None,
        }
    }

    /// 渲染友好的中文三态标签，兼容数字与字符串形态。
    pub fn display_state(&self) -> String {
        match self.state_code() {
            Some(1) => "+1 全文".to_string(),
            Some(0) => "0 门牌指针".to_string(),
            Some(-1) => "-1 冲突警示".to_string(),
            _ => match &self.state {
                Value::String(s) if !s.trim().is_empty() => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                _ if !self.label.trim().is_empty() => self.label.trim().to_string(),
                _ => "-".to_string(),
            },
        }
    }
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DsbDecisionSummary {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub used_tokens: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub budget_tokens: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub counts: DsbDecisionCounts,
    #[serde(default)]
    pub tri_state_counts: Value,
    #[serde(default, deserialize_with = "de_null_default")]
    pub decisions: Vec<DsbDecision>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub objective_value: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub budget_compliant: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub zero_silent_drop: bool,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchdogTelemetry {
    #[serde(default, deserialize_with = "de_null_default")]
    pub nudge_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub max_nudges: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub write_calls_in_window: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub test_calls_in_window: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_write_step_bonus: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub effective_no_progress_step_limit: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub behavior_broken: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_signals: Vec<Value>,
    #[serde(default)]
    pub last_behavior_signal: Option<Value>,
}


impl EchoV4GovernanceBundle {
    pub fn active_epoch(&self) -> u64 {
        self.vault_status
            .as_ref()
            .and_then(|st| {
                st.snapshot
                    .as_ref()
                    .map(|s| s.activation_epoch)
                    .filter(|&e| e >= 1)
                    .or_else(|| {
                        st.audit
                            .as_ref()
                            .map(|a| a.activation_epoch)
                            .filter(|&e| e >= 1)
                    })
            })
            .unwrap_or(1)
    }

    pub fn active_version_id(&self) -> Option<&str> {
        self.vault_status.as_ref().and_then(|st| {
            st.snapshot
                .as_ref()
                .map(|s| s.version_id.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    st.audit
                        .as_ref()
                        .and_then(|a| a.active_version_id.as_deref())
                        .filter(|s| !s.is_empty())
                })
        })
    }

    pub fn merged_versions(&self) -> Vec<EchoVaultVersionItem> {
        let mut list = self
            .vault_history
            .as_ref()
            .map(|h| h.versions.clone())
            .unwrap_or_default();
        if let Some(st) = &self.vault_status {
            for fb in &st.compatible_fallbacks {
                if !list.iter().any(|v| v.version_id == fb.version_id) {
                    list.push(fb.clone());
                }
            }
        }
        list
    }
}


// ── v4.2.0-preview Harness v4 工程驾驶舱 (/api/coding/*) DTO ────────────────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingRunStep {
    #[serde(default, deserialize_with = "de_null_default")]
    pub step_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub owner_agent_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub depends_on: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub evidence_refs: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub updated_seq: u64,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingRunItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub branch: String,
    #[serde(default)]
    pub worktree_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_agents: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub max_agents: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub context_pct: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub checkpoint_seq: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub checkpoints_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub latest_event_seq: u64,
    #[serde(default)]
    pub revision: Option<u64>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub locks_count: u64,
    #[serde(default)]
    pub persistence: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub steps: Vec<CodingRunStep>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub created_at: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub updated_at: u64,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingRunsResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default)]
    pub persistence: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub runs: Vec<CodingRunItem>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingWorktreeItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub branch: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub base_ref: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub workspace_rel: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dirty: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub locked: bool,
    #[serde(default)]
    pub lock_reason: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub disk_bytes: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub created_at: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub updated_at: u64,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingWorktreesResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub worktrees: Vec<CodingWorktreeItem>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CodingReviewCounts {
    #[serde(
        default,
        rename = "P0",
        alias = "p0",
        deserialize_with = "de_null_default"
    )]
    pub p0: u64,
    #[serde(
        default,
        rename = "P1",
        alias = "p1",
        deserialize_with = "de_null_default"
    )]
    pub p1: u64,
    #[serde(
        default,
        rename = "P2",
        alias = "p2",
        deserialize_with = "de_null_default"
    )]
    pub p2: u64,
    #[serde(
        default,
        rename = "P3",
        alias = "p3",
        deserialize_with = "de_null_default"
    )]
    pub p3: u64,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingReviewFinding {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub severity: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub file: String,
    #[serde(default)]
    pub line: Option<u64>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingReviewReceipt {
    #[serde(default, deserialize_with = "de_null_default")]
    pub receipt_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub snapshot_hash: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub passed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub digest: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub issued_at: String,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingReviewRunItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub trigger: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub preset: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub model: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub target_ref: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub round: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub max_rounds: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub review_until_clean: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub counts: CodingReviewCounts,
    #[serde(default, deserialize_with = "de_null_default")]
    pub blocking: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub findings_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub findings: Vec<CodingReviewFinding>,
    #[serde(default)]
    pub snapshot_hash: Option<String>,
    #[serde(default)]
    pub termination_reason: Option<String>,
    #[serde(default)]
    pub receipt: Option<CodingReviewReceipt>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub started_at: u64,
    #[serde(default)]
    pub finished_at: Option<u64>,
}


impl CodingReviewRunItem {
    pub fn is_passed(&self) -> bool {
        if let Some(rec) = &self.receipt {
            rec.passed
        } else {
            !self.blocking && matches!(self.status.as_str(), "clean" | "passed" | "completed")
        }
    }

    pub fn effective_snapshot_hash(&self) -> Option<&str> {
        self.snapshot_hash
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.receipt
                    .as_ref()
                    .map(|r| r.snapshot_hash.as_str())
                    .filter(|s| !s.is_empty())
            })
    }
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingReviewRunsResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub runs: Vec<CodingReviewRunItem>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingHookItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub lifecycle: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub trusted: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub timeout_ms: u64,
    #[serde(default)]
    pub last_run_at: Option<u64>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingHooksResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hooks: Vec<CodingHookItem>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingCockpitSnapshot {
    #[serde(default)]
    pub persistence: Option<String>,
    #[serde(default)]
    pub runs: Vec<CodingRunItem>,
    #[serde(default)]
    pub worktrees: Vec<CodingWorktreeItem>,
    #[serde(default)]
    pub review_runs: Vec<CodingReviewRunItem>,
    #[serde(default)]
    pub hooks: Vec<CodingHookItem>,
    #[serde(default)]
    pub errors: Vec<String>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingRunActionResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub run: Option<CodingRunItem>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingReviewTriggerResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub idempotent: bool,
    #[serde(default)]
    pub run: Option<CodingReviewRunItem>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingHookTestResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hook_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub lifecycle: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dry_run: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub passed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub duration_ms: u64,
    #[serde(default)]
    pub checked_files: Option<u64>,
    #[serde(default)]
    pub scanner: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextHuanqiResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub compacted: bool,
    #[serde(default)]
    pub would_commit: Option<bool>,
    #[serde(default)]
    pub skipped: bool,
    #[serde(default)]
    pub skipped_reason: Option<String>,
    #[serde(default)]
    pub fidelity_block_details: Option<FidelityBlockDetails>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub dropped_frames: usize,
    #[serde(default)]
    pub kept_frames: usize,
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
    pub reason: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


// ── 12. v2.5 无痛检测更新 (/api/update/*) ──────────────────────────────────

fn de_update_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAssetInfo {
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub url: String,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub size: u64,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub recommended: bool,
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResponse {
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub has_update: bool,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub current_version: String,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub latest_version: String,
    #[serde(default)]
    pub tag_name: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub release_url: Option<String>,
    #[serde(default)]
    pub release_name: Option<String>,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub assets: Vec<UpdateAssetInfo>,
    #[serde(default)]
    pub recommended_asset_kind: Option<String>,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub cached: bool,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default = "default_stable_update_channel")]
    pub update_channel: String,
    #[serde(default)]
    pub error: Option<String>,
}


fn default_stable_update_channel() -> String {
    "stable".to_string()
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadStatus {
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub state: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub asset_kind: Option<String>,
    #[serde(default)]
    pub asset_name: Option<String>,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub downloaded_bytes: u64,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub total_bytes: u64,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub progress_pct: f32,
    #[serde(default)]
    pub sha256_verified: Option<bool>,
    #[serde(default)]
    pub sha256_expected: Option<String>,
    #[serde(default)]
    pub sha256_actual: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


impl UpdateDownloadStatus {
    pub fn effective_pct(&self) -> f32 {
        if self.state.eq_ignore_ascii_case("ready") {
            return 100.0;
        }
        if self.progress_pct.is_finite() && self.progress_pct > 0.0 {
            return self.progress_pct.clamp(0.0, 100.0);
        }
        if self.total_bytes > 0 {
            return ((self.downloaded_bytes as f64 / self.total_bytes as f64) * 100.0)
                .clamp(0.0, 100.0) as f32;
        }
        0.0
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.state.to_ascii_lowercase().as_str(),
            "downloading" | "verifying" | "applying"
        )
    }

    pub fn is_ready(&self) -> bool {
        self.state.eq_ignore_ascii_case("ready")
    }
}


#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateApplyResponse {
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub mode: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub launched: bool,
    #[serde(default, deserialize_with = "de_update_null_default")]
    pub should_exit_desktop: bool,
    #[serde(default)]
    pub target_path: Option<String>,
    #[serde(default, alias = "filePath")]
    pub file_path: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}


impl EchoV31ResolveBlindspotResponse {
    #[allow(dead_code)]
    pub fn is_resolved(&self) -> bool {
        match &self.resolved {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_u64().unwrap_or(0) > 0,
            Some(Value::Object(_)) => true,
            Some(Value::String(s)) => !s.is_empty() && s != "false",
            _ => self.ok,
        }
    }
}


/// `GET/POST /api/update/prefs` 双轨更新偏好响应包络。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefsEnvelope {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub prefs: Option<crate::updater_ui::DualChannelUpdatePrefs>,
    #[serde(default)]
    pub error: Option<String>,
}
