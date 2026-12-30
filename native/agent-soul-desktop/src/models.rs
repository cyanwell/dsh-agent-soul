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

/// The process-wide and workspace-local counters have different lifetimes.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all="camelCase",default)]
pub struct EchoWorkspaceCounts {
    pub topics: Option<u64>,
    pub active: Option<u64>,
    pub pending_review: Option<u64>,
    pub context_tokens: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all="camelCase",default)]
pub struct EchoProcessCounts {
    pub total_recalls: Option<u64>,
    pub committed_cold_page_ins: Option<u64>,
    pub revoked_cold_page_ins: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all="camelCase",default)]
pub struct EchoWorkspaceResponse {
    pub ok: bool,
    pub schema: String,
    pub telemetry_only: bool,
    pub workspace: EchoWorkspaceCounts,
    pub process: EchoProcessCounts,
}

#[test]
fn echo_workspace_unknowns_do_not_turn_into_zeros() {
    let v:EchoWorkspaceResponse=serde_json::from_str(
        r#"{"ok":true,"schema":"agentsoul.echo-hub/1","workspace":{"topics":0,"active":null,"pendingReview":5},"process":{"committedColdPageIns":1}}"#,
    ).unwrap();
    assert_eq!(v.workspace.topics,Some(0));
    assert_eq!(v.workspace.active,None);
    assert_eq!(v.workspace.pending_review,Some(5));
    assert_eq!(v.process.committed_cold_page_ins,Some(1));
    assert_eq!(v.process.total_recalls,None);
    assert!(serde_json::from_str::<EchoWorkspaceResponse>(r#"{"workspace":{"topics":"7"}}"#).is_err());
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
    #[serde(default)]
    pub channels: Option<Value>,
    #[serde(default)]
    pub ranks: Option<Value>,
    #[serde(default)]
    pub rrf_score: Option<f64>,
    #[serde(default)]
    pub vector_score: Option<f64>,
    #[serde(default)]
    pub z_score: Option<f64>,
    #[serde(default)]
    pub rerank_score: Option<f64>,
    #[serde(default)]
    pub rerank_prob: Option<f64>,
    #[serde(default)]
    pub l0_boost: Option<f64>,
    #[serde(default)]
    pub hopfield_score: Option<f64>,
    #[serde(default)]
    pub evidence_score: Option<f64>,
    #[serde(default)]
    pub temporal_boost: Option<Value>,
    #[serde(default)]
    pub signed_score: Option<f64>,
    #[serde(default)]
    pub signed_delta: Option<f64>,
    #[serde(default)]
    pub suppressed_by: Option<Value>,
    #[serde(default)]
    pub superseded: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub superseded_by: Option<String>,
    #[serde(default)]
    pub directed_coverage: Option<f64>,
    #[serde(default)]
    pub semantic_proposal: bool,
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
    pub crag: Option<EchoCragVerdict>,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub match_count_complete: Option<bool>,
    #[serde(default)]
    pub evidence_plan: Option<Value>,
    #[serde(default)]
    pub channels: Option<Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoCragVerdict {
    #[serde(default)]
    pub verdict: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub abstained: bool,
    #[serde(default)]
    pub abstain_reason: Option<String>,
    #[serde(default)]
    pub locks: Value,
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

/// Wave 10 P1 #18：Live2D 与桌宠统一配置 DTO（对齐 `GET / PUT /api/live2d/config`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetInteractionConfig {
    #[serde(default)]
    pub gaze_follow: Option<bool>,
    #[serde(default)]
    pub mouse_interact: Option<bool>,
    #[serde(default)]
    pub pixel_click_through: Option<bool>,
    #[serde(default)]
    pub fullscreen_auto_hide: Option<bool>,
    #[serde(default)]
    pub fullscreen_policy: Option<String>,
    #[serde(default)]
    pub boss_key: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetPowerConfig {
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub idle_sleep_sec: Option<u64>,
    #[serde(default)]
    pub vram_budget_mb: Option<u32>,
    #[serde(default)]
    pub texture_quality: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetConfigDto {
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub active_model_id: Option<String>,
    #[serde(default)]
    pub carrier: Option<String>,
    #[serde(default)]
    pub interaction: Live2dPetInteractionConfig,
    #[serde(default)]
    pub power: Live2dPetPowerConfig,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live2dPetConfigResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub config: Option<Live2dPetConfigDto>,
    #[serde(default)]
    pub error: Option<String>,
}

/// 兼容 `/aurabot/api/state` 与 `/aurabot/api/save` 的 `sessions` 字段：
/// 真实后端 `hub.sessions()` 返回按 `chatId` 索引的对象 `{ "private:10001": { ... } }`，
/// 同时向后兼容数组 `[ { ... } ]` 与 `null`。
#[allow(dead_code)]
fn de_aurabot_sessions<'de, D>(d: D) -> Result<Vec<Value>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => Ok(arr),
        Some(Value::Object(map)) => {
            let mut items: Vec<(u64, String, Value)> = Vec::with_capacity(map.len());
            for (chat_id, val) in map {
                let normalized = match val {
                    Value::Object(mut obj) => {
                        let has_chat_id = obj
                            .get("chatId")
                            .and_then(|v| v.as_str())
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false);
                        if !has_chat_id {
                            obj.insert("chatId".to_string(), Value::String(chat_id.clone()));
                        }
                        Value::Object(obj)
                    }
                    other => serde_json::json!({
                        "chatId": chat_id,
                        "value": other,
                    }),
                };
                let ts = normalized
                    .get("updatedAt")
                    .or_else(|| normalized.get("createdAt"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                items.push((ts, chat_id, normalized));
            }
            items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            Ok(items.into_iter().map(|(_, _, v)| v).collect())
        }
        Some(other) => {
            let kind = match other {
                Value::Bool(_) => "boolean",
                Value::Number(_) => "number",
                Value::String(_) => "string",
                _ => "unexpected value",
            };
            Err(serde::de::Error::custom(format!(
                "invalid type: {kind}, expected a map, sequence, or null"
            )))
        }
    }
}

/// 内置 Aurabot Native 控制面板完整运行态（`GET /aurabot/api/state` / `POST /aurabot/api/save`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AurabotPanelStateResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub version: String,
    #[serde(default)]
    pub api_version: Option<Value>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub onebot: Value,
    #[serde(default)]
    pub snowluma: Value,
    #[serde(default)]
    pub stats: Value,
    #[serde(default)]
    pub mood: Value,
    #[serde(default)]
    pub stickers: Value,
    #[serde(default)]
    pub diary: Value,
    #[serde(default)]
    pub qzone_social: Option<Value>,
    #[serde(default)]
    pub speak_up: Value,
    #[serde(default)]
    pub voice: Value,
    #[serde(default, deserialize_with = "de_aurabot_sessions")]
    pub sessions: Vec<Value>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub personas: Vec<Value>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub modules: Vec<Value>,
    #[serde(default)]
    pub workspace_dir: Option<String>,
    #[serde(default)]
    pub bridge: Value,
}

/// 内置 Aurabot Native 日志列表（`GET /aurabot/api/logs`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AurabotLogsResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub entries: Vec<Value>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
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
    /// 可选主关系类别（后端均衡采样返回；旧后端缺省时前端自动由 edges 推算）
    #[serde(default, alias = "primary_relation")]
    pub primary_relation: Option<String>,
    /// 可选按关系类别计数的明细表（后端缺省或为 null 时默认空表）
    #[serde(
        default,
        alias = "relation_counts",
        deserialize_with = "de_null_default"
    )]
    pub relation_counts: HashMap<String, usize>,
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

fn de_null_default<'de, D, T>(d: D) -> Result<T, D::Error>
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

/// 宽容品牌名反序列化：兼容 `null` / JSON String / Core `PRESENCE_BRAND` JSON Object（提取 `name`）。
fn de_opt_brand_name<'de, D>(d: D) -> Result<Option<String>, D::Error>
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
fn de_opt_error_text<'de, D>(d: D) -> Result<Option<String>, D::Error>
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
fn de_opt_string_or_num<'de, D>(d: D) -> Result<Option<String>, D::Error>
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
fn de_u8_or_string<'de, D>(d: D) -> Result<u8, D::Error>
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
    #[serde(default, deserialize_with = "de_string_or_num")]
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
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub from: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_num")]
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
    #[serde(default, deserialize_with = "de_string_or_num")]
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
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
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
    #[serde(default, deserialize_with = "de_u8_or_string")]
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
pub struct SwarmMemberInfo {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub role: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default, alias = "session_id")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default, alias = "last_message")]
    pub last_message: Option<String>,
    #[serde(default, alias = "updated_at")]
    pub updated_at: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmDetailResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm: Option<SwarmSummary>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub members: Vec<SwarmMemberInfo>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub board: Vec<Value>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub attentions: Vec<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmActionResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, alias = "swarm_id")]
    pub swarm_id: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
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

// ── 17. v2.2 原生智能体团队 (/api/team/*) & 原生认知哨兵 (/api/cognitive/*) ──

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamEnginesStatus {
    #[serde(default, deserialize_with = "de_null_default")]
    pub swarm_ready: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub committee_ready: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub codex_ready: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamSummaryStats {
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_instances: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_instances: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub swarm_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_swarm_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub committee_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_committee_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub codex_total: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub codex_running: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub codex_saved_cny: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub online_members: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub working_members: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub waiting_members: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub queued_members: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub open_attentions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_dag_waves: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dag_nodes_total: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dag_nodes_running: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dag_nodes_verified: usize,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamDagActiveNode {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub assigned_engineer: Option<String>,
    #[serde(default)]
    pub supervision_state: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamDagWaveSummary {
    #[serde(default, deserialize_with = "de_null_default")]
    pub committee_id: String,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub phase: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub running: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub ready: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub submitted: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub verified: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub blocked: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub all_verified: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_nodes: Vec<TeamDagActiveNode>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamAttentionItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub instance_id: String,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub attention_kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub severity: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default)]
    pub at: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamLogEntry {
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub time: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub source: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub kind: String,
    #[serde(default)]
    pub seq: Option<u64>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub worker_name: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub mentions: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub channel_mentions: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub refs: Vec<u64>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tags: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub text: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sealed: bool,
}

fn default_true_swarm_v2() -> bool {
    true
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkerInfo {
    #[serde(default, deserialize_with = "de_null_default", alias = "id")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub role: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub tier: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub parent: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub host: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub model_pool: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub killed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub away: bool,
    #[serde(default)]
    pub away_reason: Option<String>,
    #[serde(default = "default_true_swarm_v2")]
    pub mentions_only: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub read_only: bool,
    #[serde(default)]
    pub workspace_mode: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub subscribed_channels: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub file_ownership: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_read_seq: u64,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub last_activity_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub last_output_summary: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub last_message: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub last_message_at: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recent_logs: Vec<TeamLogEntry>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamInstanceItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub status: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub phase: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sealed: bool,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub members_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub working_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub waiting_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub queued_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub open_attentions: usize,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default)]
    pub linked_committee_id: Option<String>,
    #[serde(default)]
    pub dag_summary: Option<CommitteeDagBrief>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub workers: Vec<TeamWorkerInfo>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub linked_codex_count: u64,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub last_message_preview: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamOverviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub generated_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub engines: TeamEnginesStatus,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: TeamSummaryStats,
    #[serde(default)]
    pub codex_pool: Option<CodexPoolStatus>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_dag_waves: Vec<TeamDagWaveSummary>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub open_attentions: Vec<TeamAttentionItem>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub instances: Vec<TeamInstanceItem>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamInstancesResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub instances: Vec<TeamInstanceItem>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamInstanceDetailResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub status: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub phase: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sealed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub identity_revealed: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default)]
    pub linked_committee_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub workers: Vec<TeamWorkerInfo>,
    #[serde(default)]
    pub dag: Option<CommitteeDagGraph>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub board: Vec<TeamLogEntry>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub attentions: Vec<CommitteeAttention>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recent_logs: Vec<TeamLogEntry>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub phase_history: Vec<CommitteePhaseTransition>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub linked_codex_agents: Vec<CodexAgentDto>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub channels: Vec<SwarmChannelInfo>,
    #[serde(default)]
    pub plan: Option<SwarmPlanDoc>,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

// ── 17a. Swarm v2 深度融合数据契约（/api/team/swarm/* & /api/team/instances/swarm/:id/*） ──

/// Swarm v2 成员规范四态（`waiting / working / stopped / killed`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SwarmMemberSeatState {
    Working,
    Waiting,
    Stopped,
    Killed,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmTemplateProtocolSpec {
    #[serde(default, deserialize_with = "de_null_default")]
    pub enforce_file_ownership: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub auto_trigger_verifier: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub verifier_read_only: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub stall_watchdog: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmTemplateRoleSpec {
    #[serde(default, deserialize_with = "de_null_default")]
    pub role: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub read_only: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub workspace_mode: String,
    #[serde(default = "default_true_swarm_v2")]
    pub mentions_only: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub channel: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmTemplateSpec {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub description: String,
    #[serde(default)]
    pub protocol: SwarmTemplateProtocolSpec,
    #[serde(default, deserialize_with = "de_null_default")]
    pub roles: Vec<SwarmTemplateRoleSpec>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmTemplatesResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub templates: Vec<SwarmTemplateSpec>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwarmPlanGoal {
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub line: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwarmPlanTaskItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
    #[serde(default)]
    pub member: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub file_ownership: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwarmPlanThread {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub goal: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tasks: Vec<SwarmPlanTaskItem>,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwarmPlanDoc {
    #[serde(default, deserialize_with = "de_null_default")]
    pub version: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub goal: SwarmPlanGoal,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tasks: std::collections::BTreeMap<String, String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub threads: Vec<SwarmPlanThread>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwarmPlanSummary {
    #[serde(default, deserialize_with = "de_null_default")]
    pub revision: u64,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub goal: SwarmPlanGoal,
    #[serde(default, deserialize_with = "de_null_default")]
    pub member_task_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub thread_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_tasks: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub done_tasks: usize,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmPlanResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default)]
    pub plan: Option<SwarmPlanDoc>,
    #[serde(default)]
    pub summary: Option<SwarmPlanSummary>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SwarmChannelInfo {
    #[serde(default, deserialize_with = "de_null_default")]
    pub channel: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub description: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub subscribers: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub archived: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_seq: u64,
    #[serde(default)]
    pub last_time: Option<String>,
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
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmChannelsResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub channels: Vec<SwarmChannelInfo>,
    #[serde(default)]
    pub channel: Option<SwarmChannelInfo>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmBoardResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub latest_seq: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub head: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_matched: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub entries: Vec<TeamLogEntry>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub channels: Vec<SwarmChannelInfo>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmBoardPostResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default)]
    pub entry: Option<TeamLogEntry>,
    #[serde(default)]
    pub seq: Option<u64>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

/// 宽容反序列化 Swarm 敲门/唤醒成员名单：
/// 兼容 `null` -> 空列表；数组元素支持纯字符串 (`"alice"`) 或后端真实对象 (`{ name, trigger, ok, delivered, ... }`)。
fn de_swarm_woke_names<'de, D>(d: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    fn extract_name(v: &Value) -> Option<String> {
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
            Value::Object(map) => map
                .get("name")
                .or_else(|| map.get("member"))
                .or_else(|| map.get("memberName"))
                .or_else(|| map.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            other => {
                let s = other.to_string();
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }
        }
    }

    match Option::<Value>::deserialize(d)? {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => Ok(arr.iter().filter_map(extract_name).collect()),
        Some(other) => Ok(extract_name(&other).into_iter().collect()),
    }
}

fn swarm_member_str_field<'a>(member: &'a Option<Value>, key: &str) -> Option<&'a str> {
    member
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|map| map.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn swarm_member_name_of(member: &Option<Value>) -> Option<&str> {
    match member.as_ref()? {
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() { None } else { Some(t) }
        }
        Value::Object(map) => map
            .get("name")
            .or_else(|| map.get("memberName"))
            .or_else(|| map.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmMemberModelSwitchResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    /// 后端 `switchModel` 返回完整 member 对象（兼容旧版纯字符串）。
    #[serde(default, alias = "name")]
    pub member: Option<Value>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub current_model: Option<String>,
    #[serde(default)]
    pub previous_model: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default, alias = "pool")]
    pub model_pool: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub preserved_context: bool,
    #[serde(default)]
    pub context_preserved: Option<bool>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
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
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmMemberSeatResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    /// 后端 `setMemberAway`/`returnMember`/`markMember*` 返回完整 member 对象（兼容旧版纯字符串）。
    #[serde(default, alias = "name")]
    pub member: Option<Value>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub away: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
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
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmKnockResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default, deserialize_with = "de_swarm_woke_names")]
    pub targets: Vec<String>,
    /// 后端 `knockMembers` 返回 `[{ name, trigger, ok, delivered }]` 对象数组（兼容旧版 `Vec<String>`）。
    #[serde(default, deserialize_with = "de_swarm_woke_names")]
    pub woke: Vec<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmStallCheckResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub swarm_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub stalled: bool,
    #[serde(default)]
    pub idle_ms: Option<u64>,
    #[serde(default)]
    pub board_silent_ms: Option<u64>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub alerted: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deduped: bool,
    /// 后端 `checkStall` 返回 `onStall` 发帖结果对象或 `null`（兼容 bool）。
    #[serde(default)]
    pub emitted: Option<Value>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmCreateFromTemplateResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, alias = "swarm_id")]
    pub swarm_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub template: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamActionResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub phase: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub targets: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub killed: Vec<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

// ── 17b. Codex 专家台 v3.0 (/api/team/codex/*) ─────────────────────────────

/// 宽容卡顿告警反序列化：兼容 `null` / `false` / `true` / 非空字符串。
fn de_opt_stall_warning<'de, D>(d: D) -> Result<Option<String>, D::Error>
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexOfficialQuota {
    #[serde(default, alias = "used5hPct")]
    pub primary_used_pct: Option<f64>,
    #[serde(default, alias = "used7dPct")]
    pub secondary_used_pct: Option<f64>,
    #[serde(default, alias = "primaryResetsAt", deserialize_with = "de_opt_string_or_num")]
    pub primary_reset_at: Option<String>,
    #[serde(default, alias = "secondaryResetsAt", deserialize_with = "de_opt_string_or_num")]
    pub secondary_reset_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cooling_down: bool,
    #[serde(default, alias = "cooldownUntil", deserialize_with = "de_opt_string_or_num")]
    pub cooling_until: Option<String>,
    #[serde(default, alias = "cooldownReason", deserialize_with = "de_opt_string_or_num")]
    pub cooling_reason: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub failover_count: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexProviderItemStatus {
    #[serde(default, deserialize_with = "de_null_default")]
    pub configured: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub available: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cooling_down: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub cooldown_until: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub cooldown_reason: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexProvidersSummary {
    #[serde(default, deserialize_with = "de_null_default")]
    pub official: CodexProviderItemStatus,
    #[serde(default, deserialize_with = "de_null_default")]
    pub ssll: CodexProviderItemStatus,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deepseek: CodexProviderItemStatus,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexDeepSeekRates {
    #[serde(default, deserialize_with = "de_null_default")]
    pub cache_hit: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cache_miss: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub output: f64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexDeepSeekPricing {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub tier: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub window: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub multiplier: f64,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub label: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub short_label: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub next_switch_text: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub next_change_hint: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub detail: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub bj_time: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub rates_per_million_cny: CodexDeepSeekRates,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexPoolTotals {
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_agents: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub running_agents: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_tokens: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_cost_cny: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_saved_cny: f64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexPoolStatus {
    #[serde(default, deserialize_with = "de_null_default")]
    pub available: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub codex_binary_found: bool,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub routing_mode: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub route_mode: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub active_default_provider: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub auto_threshold_pct: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub official_cooling_down: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub official_exhausted_until: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub official_exhausted_reason: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub ssll_configured: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deepseek_configured: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub providers: CodexProvidersSummary,
    #[serde(default, deserialize_with = "de_null_default")]
    pub official_quota: CodexOfficialQuota,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deepseek_pricing: CodexDeepSeekPricing,
    #[serde(default, deserialize_with = "de_null_default")]
    pub totals: CodexPoolTotals,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexRolePresetDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub id: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub name: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub description: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub default_provider: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub default_permission: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub default_reasoning: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexTokensDto {
    #[serde(default, deserialize_with = "de_null_default")]
    pub input: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cached_input: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub output: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexTimelineEventDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub at: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub kind: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub title: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub detail: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexDiffFileDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub path: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub insertions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deletions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub binary: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexDiffSummaryDto {
    #[serde(default, deserialize_with = "de_null_default")]
    pub is_repo: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub branch: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub changed_files: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub insertions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deletions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub files: Vec<CodexDiffFileDto>,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexChatMessageDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub id: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub role: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub text: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub at: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub turn_index: usize,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub provider: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub model: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexAgentDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub id: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub name: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub role_preset: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub provider: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub model: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub reasoning_effort: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub permission_preset: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub cwd: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub status: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub phase: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub session_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub started_at: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub finished_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub duration_ms: u64,
    #[serde(default, deserialize_with = "de_opt_stall_warning")]
    pub stall_warning: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub stall_seconds: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub budget_exceeded: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tokens: CodexTokensDto,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tok_per_sec: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cache_hit_pct: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub cost_cny: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub saved_cny: f64,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub last_message: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub output_tail: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub timeline: Vec<CodexTimelineEventDto>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub messages: Vec<CodexChatMessageDto>,
    #[serde(default)]
    pub diff_summary: Option<CodexDiffSummaryDto>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub pipeline_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub council_id: Option<String>,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexPipelineStageDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub id: String,
    #[serde(default, alias = "title", deserialize_with = "de_string_or_num")]
    pub name: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub role_preset: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub status: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub agent_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub summary: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexPipelineDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub id: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub preset: String,
    #[serde(default, alias = "name", deserialize_with = "de_string_or_num")]
    pub goal: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub status: String,
    #[serde(default, alias = "currentStageIndex", deserialize_with = "de_null_default")]
    pub current_stage_idx: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub stages: Vec<CodexPipelineStageDto>,
}

impl CodexPipelineDto {
    pub fn is_active(&self) -> bool {
        matches!(
            self.status.trim().to_ascii_lowercase().as_str(),
            "running" | "active" | "pending" | "starting"
        )
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexSessionSalvageDto {
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub session_id: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub cwd: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub model: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub provider_guess: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub first_prompt: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub last_message: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_tokens: u64,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub updated_at: String,
}

/// 容忍 JSON Array / Object Map / null：后端 `pipelines` 字段返回 `PIPELINE_PRESETS` Map 时
/// 绝不触发 `invalid type: map, expected a sequence` 崩溃，真实活跃流水线由 `activePipelines` 提供。
fn de_vec_or_ignore_map<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFileDiffDto {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub repo_root: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub file: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub diff: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub truncated: bool,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexDeckOverviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub generated_at: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub pool: CodexPoolStatus,
    #[serde(default, deserialize_with = "de_vec_or_ignore_map")]
    pub role_presets: Vec<CodexRolePresetDto>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub agents: Vec<CodexAgentDto>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_pipelines: Vec<CodexPipelineDto>,
    #[serde(default, deserialize_with = "de_vec_or_ignore_map")]
    pub pipelines: Vec<CodexPipelineDto>,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexDiffResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub agent_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub is_repo: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub branch: Option<String>,
    #[serde(default)]
    pub summary: Option<CodexDiffSummaryDto>,
    #[serde(default)]
    pub file_diff: Option<CodexFileDiffDto>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub changed_files: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub insertions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub deletions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub files: Vec<CodexDiffFileDto>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub file: Option<String>,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub diff: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub truncated: bool,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexSessionsResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sessions: Vec<CodexSessionSalvageDto>,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexReportResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub markdown: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub report: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub generated_at: Option<String>,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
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
pub struct CodexActionResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub message: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub agent_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub pipeline_id: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub council_id: Option<String>,
    #[serde(default)]
    pub agent: Option<CodexAgentDto>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub agents: Vec<CodexAgentDto>,
    #[serde(default)]
    pub pipeline: Option<CodexPipelineDto>,
    #[serde(default)]
    pub pool: Option<CodexPoolStatus>,
    #[serde(default, alias = "removed")]
    pub cleared: Option<usize>,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoulTeamSpawnResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub swarm_id: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub title: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub member_name: String,
    #[serde(default, deserialize_with = "de_string_or_num")]
    pub host: String,
    #[serde(default, deserialize_with = "de_opt_string_or_num")]
    pub message: Option<String>,
    #[serde(default, deserialize_with = "de_opt_error_text")]
    pub error: Option<String>,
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
pub struct CognitiveHmmSessionBrief {
    #[serde(default, deserialize_with = "de_null_default")]
    pub session_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub host: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub state: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub confidence: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub window_state: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub turn: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic_shifts: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_node_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_topic_terms: Vec<String>,
    #[serde(default)]
    pub last_active_at: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveHmmTotals {
    #[serde(default, deserialize_with = "de_null_default")]
    pub sessions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_pushes: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_acks: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_topic_shifts: usize,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveHmmSnapshot {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub state: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub window_state: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub confidence: f64,
    #[serde(default)]
    pub distribution: CognitiveStateDistribution,
    #[serde(default, deserialize_with = "de_null_default")]
    pub turn: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic_epoch: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic_shifts: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_topic_terms: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_node_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_sessions: Vec<CognitiveHmmSessionBrief>,
    #[serde(default)]
    pub totals: CognitiveHmmTotals,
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

// ═════════════════════════════════════════════════════════════════════════════
// v2.4 主题中心可选在线同步 DTO (/api/themes & POST /api/themes/active)
// ═════════════════════════════════════════════════════════════════════════════

/// 面向 7310 `/api/themes/active` 的 5 轴覆写传输对象（`surfaceStyle` 严格使用 kebab-case 对齐 `themes.mjs`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeOverridesRemoteDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_theme_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_style: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_u8_lossy"
    )]
    pub glass_blur_px: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<f32>,
    #[serde(default = "default_true_theme_sync")]
    pub sync_avatar_on_theme_change: bool,
    #[serde(default, rename = "p3rCastId", skip_serializing_if = "Option::is_none")]
    pub p3r_cast_id: Option<String>,
    #[serde(
        default,
        rename = "p3rWallpaperSlug",
        skip_serializing_if = "Option::is_none"
    )]
    pub p3r_wallpaper_slug: Option<String>,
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

fn default_true_theme_sync() -> bool {
    true
}

fn deserialize_opt_u8_lossy<'de, D>(deserializer: D) -> Result<Option<u8>, D::Error>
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

/// Wave 9 P1-19：独立记录用户显式修改过的可空主题覆盖项，
/// 彻底与「上一主题的有效渲染值 `active_theme_overrides()`」解耦：
/// 未由用户显式修改的字段始终保持 `None`，切主题时绝不跨主题污染新主题 manifest 的 `fontScale`/`motion`，
/// 回写 Core `POST /api/themes/active` 时也不会把默认 `1.0`/`Full` 显式写死。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExplicitUserThemeOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_theme_id: Option<crate::theme::ThemeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_mode: Option<crate::theme::BackdropMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop_opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_style: Option<crate::theme::SurfaceStyleOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_blur_px: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_mode: Option<crate::theme::MotionMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_avatar_on_theme_change: Option<bool>,
    #[serde(default, rename = "p3rCastId", skip_serializing_if = "Option::is_none")]
    pub p3r_cast_id: Option<String>,
    #[serde(
        default,
        rename = "p3rWallpaperSlug",
        skip_serializing_if = "Option::is_none"
    )]
    pub p3r_wallpaper_slug: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeActiveSyncRequest {
    pub active_theme_id: String,
    pub overrides: ThemeOverridesRemoteDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_overrides: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_stage_mode: Option<bool>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeRemoteState {
    #[serde(default)]
    pub active_theme_id: String,
    #[serde(default)]
    pub overrides: ThemeOverridesRemoteDto,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub digest: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSyncedAvatarInfo {
    #[serde(default)]
    pub synced: bool,
    #[serde(default)]
    pub avatar_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeActiveSyncResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub status_code: u16,
    #[serde(default)]
    pub conflict: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<ThemeRemoteState>,
    #[serde(default)]
    pub synced_avatar: Option<ThemeSyncedAvatarInfo>,
    #[serde(default)]
    pub active_theme: Option<Value>,
    #[serde(default)]
    pub snapshot: Option<Value>,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemesCatalogResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub state: Option<ThemeRemoteState>,
    #[serde(default)]
    pub active_theme: Option<Value>,
    #[serde(default)]
    pub snapshot: Option<Value>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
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

// ── v4.2.0-preview ECHO Isotropy 软白化 + GeneVault 离线进化事务仓 DTO ──────

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoIsotropyFrame {
    #[serde(default, deserialize_with = "de_null_default")]
    pub frame_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub model_key: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub source: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dim: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub whiten_k: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub whiten_eps: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub noise_mean: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub noise_std: f64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sample_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub corpus_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub current_corpus_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub is_active: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub rebuild_needed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub state: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub computed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub projectable: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub approved_for_deploy: bool,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoIsotropyStatusResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub state: String,
    #[serde(default)]
    pub active_frame: Option<EchoIsotropyFrame>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub frame_count: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub frames: Vec<EchoIsotropyFrame>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoVaultSnapshot {
    #[serde(default, deserialize_with = "de_null_default")]
    pub version_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub activation_epoch: u64,
    #[serde(default)]
    pub geometry_frame_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub corpus_compat_epoch: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub index_epoch: u64,
    #[serde(default)]
    pub genome_sha256: Option<String>,
    #[serde(default)]
    pub content_sha256: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoVaultAudit {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub pointer_ok: bool,
    #[serde(default)]
    pub active_version_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub activation_epoch: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub transition_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub transition_chain_valid: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_versions: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub verified_compatible_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub min_retention_target: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub meets_min_retention: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub has_at_least_two_verified: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_readers: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoVaultPermissions {
    #[serde(default, deserialize_with = "de_null_default")]
    pub readonly: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub can_approve: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub can_rollback: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoVaultVersionItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub version_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub was_legitimately_promoted: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub corpus_compat_epoch: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub index_epoch: u64,
    #[serde(default)]
    pub geometry_frame_id: Option<String>,
    #[serde(default)]
    pub model_key: Option<String>,
    #[serde(default)]
    pub content_sha256: Option<String>,
    #[serde(default)]
    pub approver: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub integrity_ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub compatible: bool,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoVaultStatusResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub available: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub mode: String,
    #[serde(default)]
    pub snapshot: Option<EchoVaultSnapshot>,
    #[serde(default)]
    pub audit: Option<EchoVaultAudit>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub compatible_fallbacks: Vec<EchoVaultVersionItem>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub permissions: EchoVaultPermissions,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoVaultHistoryResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub available: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_versions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_transitions: usize,
    #[serde(default, deserialize_with = "de_null_default")]
    pub versions: Vec<EchoVaultVersionItem>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub transitions: Vec<Value>,
    #[serde(default)]
    pub ms: Option<u64>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoV4GovernanceBundle {
    pub isotropy: Option<EchoIsotropyStatusResponse>,
    pub vault_status: Option<EchoVaultStatusResponse>,
    pub vault_history: Option<EchoVaultHistoryResponse>,
    #[serde(default)]
    pub errors: Vec<String>,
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

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoVaultRollbackResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub tx_id: Option<String>,
    #[serde(default)]
    pub activation_epoch: Option<u64>,
    #[serde(default)]
    pub rolled_back_from: Option<String>,
    #[serde(default)]
    pub revoked_version_id: Option<String>,
    #[serde(default)]
    pub active_version_id: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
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

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePackageResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub file_path: String,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub max_pr_bytes: u64,
    #[serde(default)]
    pub pr_eligible: bool,
    #[serde(default)]
    pub pr_hint: Option<String>,
    #[serde(default)]
    pub wcag: Option<Value>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
    #[serde(default)]
    pub details: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeImportResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub theme: Option<Value>,
    #[serde(default)]
    pub wcag: Option<Value>,
    #[serde(default)]
    pub state: Option<ThemeRemoteState>,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
    #[serde(default)]
    pub details: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePreparePrResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub submission_dir: String,
    #[serde(default)]
    pub theme_dir: String,
    #[serde(default)]
    pub pr_template_path: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub within_git_limit: bool,
    #[serde(default)]
    pub wcag: Option<Value>,
    #[serde(default)]
    pub pr_title: String,
    #[serde(default)]
    pub pr_body: String,
    #[serde(default)]
    pub github_pr_url: String,
    #[serde(default)]
    pub gh_command: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
    #[serde(default)]
    pub details: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicroRigValidateResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub format_version: u32,
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub crc_verified: bool,
    #[serde(default)]
    pub blob_count: usize,
    #[serde(default)]
    pub pose_count: usize,
    #[serde(default)]
    pub poses: Vec<String>,
    #[serde(default)]
    pub transition_clip_count: usize,
    #[serde(default)]
    pub privacy_clean: bool,
    #[serde(default)]
    pub requires_external_hosting: bool,
    #[serde(default, alias = "message")]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeDeleteResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub themes: Vec<Value>,
    #[serde(default, alias = "message")]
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

// ── 13. v3.1 ECHO 脏库可逆自净、条件级负路由与元认知盲区地图 (/api/echo/v31/*) ──

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EchoV31HygieneByKind {
    #[serde(default, deserialize_with = "de_null_default")]
    pub injection: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub secondhand_transcript: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub duplicate_mo: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31HygieneLastScan {
    #[serde(default, deserialize_with = "de_null_default")]
    pub scanned_rows: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub findings: EchoV31HygieneByKind,
    #[serde(default, deserialize_with = "de_null_default")]
    pub at: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31HygieneOverview {
    #[serde(default, deserialize_with = "de_null_default")]
    pub quarantined_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub by_kind: EchoV31HygieneByKind,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_scan: EchoV31HygieneLastScan,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31ConditionItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub mo_id: i64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub not_applicable_when: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub applicable_when: Vec<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub note: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31ConditionsOverview {
    #[serde(default, deserialize_with = "de_null_default")]
    pub count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recent_excluded_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub items: Vec<EchoV31ConditionItem>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31BlindspotItem {
    #[serde(default, deserialize_with = "de_null_default")]
    pub topic: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub abstain_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub last_queried_at: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub sample_queries: Vec<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31BlindspotsOverview {
    #[serde(default, deserialize_with = "de_null_default")]
    pub open_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub resolved_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub items: Vec<EchoV31BlindspotItem>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31OverviewResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub version: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub hygiene: EchoV31HygieneOverview,
    #[serde(default, deserialize_with = "de_null_default")]
    pub conditions: EchoV31ConditionsOverview,
    #[serde(default, deserialize_with = "de_null_default")]
    pub blindspots: EchoV31BlindspotsOverview,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31HygieneScanResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub scanned_rows: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub findings: EchoV31HygieneByKind,
    #[serde(default, deserialize_with = "de_null_default")]
    pub quarantined_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub samples: Vec<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31HygienePurifyResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dry_run: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub quarantined_added: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_quarantined: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub demoted_count: u64,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31HygieneRestoreResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub restored_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_quarantined: u64,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31SetConditionResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub item: Option<EchoV31ConditionItem>,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoV31ResolveBlindspotResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub resolved: Option<Value>,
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

// ── 14. v3.1.1 高配可选向量底座升级 (/api/echo/embedder/*) ──────────────────

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderHardwareView {
    #[serde(default)]
    pub gpu_name: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub has_discrete_gpu: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub total_ram_gb: f64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderTierView {
    #[serde(default, deserialize_with = "de_null_default")]
    pub tier: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub model_id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub display_name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dimension: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub approx_size_mb: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub installed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub bundled: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub window_count: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub coverage_pct: f64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderDownloadState {
    #[serde(default, deserialize_with = "de_null_default")]
    pub state: String,
    #[serde(default)]
    pub active_tier: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub pct: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub bytes_downloaded: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub bytes_total: u64,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderBuildJob {
    #[serde(default, deserialize_with = "de_null_default")]
    pub running: bool,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub processed_words: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub written_windows: u64,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderElasticSubtierView {
    #[serde(default, deserialize_with = "de_null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub display_name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub short_name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub layers: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dtype: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dimension: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub approx_size_mb: u64,
    #[serde(default, deserialize_with = "de_null_default")]
    pub size_hint: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recommended_for: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tagline: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recommended: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub selected: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub installed: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderElasticRecommendationView {
    #[serde(default, deserialize_with = "de_null_default")]
    pub subtier: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub dimension: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub headline: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub reason: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub summary: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderElasticView {
    #[serde(default, deserialize_with = "de_null_default")]
    pub family: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub display_name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub installed: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub selected_subtier: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub selected_dimension: u32,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recommended_subtier: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recommended_dimension: u32,
    #[serde(default)]
    pub recommendation: Option<EchoEmbedderElasticRecommendationView>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub supported_dims: Vec<u32>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub subtiers: Vec<EchoEmbedderElasticSubtierView>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderStatusResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub active_tier: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub effective_search_tier: String,
    #[serde(default, deserialize_with = "de_null_default")]
    pub recommended_tier: String,
    #[serde(default)]
    pub hardware: Option<EchoEmbedderHardwareView>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub tiers: Vec<EchoEmbedderTierView>,
    #[serde(default)]
    pub elastic: Option<EchoEmbedderElasticView>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub download: EchoEmbedderDownloadState,
    #[serde(default, deserialize_with = "de_null_default")]
    pub build_job: EchoEmbedderBuildJob,
    #[serde(default)]
    pub error: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoEmbedderActionResponse {
    #[serde(default, deserialize_with = "de_null_default")]
    pub ok: bool,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub active_tier: Option<String>,
    #[serde(default)]
    pub effective_search_tier: Option<String>,
    #[serde(default, deserialize_with = "de_null_default")]
    pub build_started: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    pub started: bool,
    #[serde(default)]
    pub download: Option<EchoEmbedderDownloadState>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

// ── 18. 硬件感知精排推荐与双轨更新偏好契约（从 api.rs 收敛至 models.rs） ──

/// 本机 Cross-Encoder 精排硬件画像（脱敏，对齐 `GET /api/echo/reranker/status` 的 `hardware` 字段）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RerankerHardwareProfile {
    pub platform: String,
    pub arch: String,
    pub cpu_cores: u32,
    pub total_ram_gb: f64,
    pub has_discrete_gpu: bool,
    pub gpu_name: Option<String>,
    pub gpu_vram_mb: u64,
    pub gpu_vendor: Option<String>,
    pub probe_source: Option<String>,
    pub summary: String,
    pub detected_at: Option<String>,
}

/// 硬件感知精排推荐结论（对齐 `recommendation` 字段）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RerankerRecommendation {
    pub recommended_tier: String,
    pub tier: String,
    pub model_id: Option<String>,
    pub execution_mode: String,
    pub headline: String,
    pub reason: String,
    pub summary: String,
}

/// 三档精排模型规格与本机安装态（对齐 `tiers[]` 字段）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RerankerTierInfo {
    pub tier: String,
    pub model_id: Option<String>,
    pub display_name: String,
    pub short_name: String,
    pub approx_size_mb: u64,
    pub latency_hint: String,
    pub recommended_for: String,
    pub strengths: String,
    pub recommended: bool,
    pub installed: bool,
    pub installed_bytes: u64,
    pub missing_files: Vec<String>,
    pub installed_at: Option<String>,
}

/// 受控按需下载实时进度快照（对齐 `download` 字段）。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RerankerDownloadProgress {
    pub state: String,
    pub active_tier: Option<String>,
    pub use_mirror: bool,
    pub current_file: Option<String>,
    pub files_completed: u32,
    pub files_total: u32,
    pub bytes_downloaded: u64,
    pub bytes_total: u64,
    pub pct: u32,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub error: Option<String>,
}

/// `GET /api/echo/reranker/status` 响应体。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RerankerStatusResponse {
    pub ok: bool,
    pub hardware: Option<RerankerHardwareProfile>,
    pub recommendation: Option<RerankerRecommendation>,
    pub tiers: Vec<RerankerTierInfo>,
    pub installed_tiers: Vec<String>,
    pub active_installed_tier: Option<String>,
    pub download: Option<RerankerDownloadProgress>,
    pub mirror_default: Option<bool>,
    pub code: Option<String>,
    pub error: Option<String>,
    pub ms: Option<u64>,
}

/// `POST /api/echo/reranker/{install,cancel,uninstall}` 通用业务回执。
#[allow(dead_code)]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RerankerActionResponse {
    pub ok: bool,
    pub accepted: bool,
    pub busy: bool,
    pub cancelled: bool,
    pub removed: bool,
    pub tier: Option<String>,
    pub use_mirror: Option<bool>,
    pub reason: Option<String>,
    pub code: Option<String>,
    pub error: Option<String>,
    pub installed_tiers: Option<Vec<String>>,
    pub download: Option<RerankerDownloadProgress>,
    pub ms: Option<u64>,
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
                "parallel": true,
                "durationMs": 42,
                "truncated": true,
                "fullLength": 9800,
                "outputRef": "out_ref_1"
            })),
            Some(TurnStreamEvent::ToolResult {
                call_id: Some("call_1".into()),
                name: "soul_echo_search".into(),
                ok: true,
                content: "命中 3 条".into(),
                parallel: true,
                duration_ms: Some(42),
                truncated: true,
                full_length: Some(9800),
                output_ref: Some("out_ref_1".into()),
                context_folded: None,
                pinned: None,
                preview_truncated: None,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "context_compacted",
                "sessionId": "s_abc",
                "beforeChars": 82000,
                "afterChars": 24000,
                "savedChars": 58000,
                "reason": "watermark"
            })),
            Some(TurnStreamEvent::ContextCompacted {
                session_id: Some("s_abc".into()),
                before_chars: Some(82000),
                after_chars: Some(24000),
                saved_chars: Some(58000),
                reason: Some("watermark".into()),
                summary: None,
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "focus_update",
                "sessionId": "s_abc",
                "focus": "重构设计系统",
                "stage": "Wave 1",
                "detail": "WCAG 校验中"
            })),
            Some(TurnStreamEvent::FocusUpdate {
                session_id: Some("s_abc".into()),
                focus: "重构设计系统".into(),
                stage: Some("Wave 1".into()),
                detail: Some("WCAG 校验中".into()),
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "steps_update",
                "sessionId": "s_abc",
                "currentStep": 1,
                "steps": [
                    {"id": "s1", "title": "统一色板", "status": "done"},
                    {"id": "s2", "title": "GL 液态玻璃", "status": "running"}
                ]
            })),
            Some(TurnStreamEvent::StepsUpdate {
                session_id: Some("s_abc".into()),
                current_step: Some(1),
                steps: vec![
                    PlanStepItem {
                        id: "s1".into(),
                        title: "统一色板".into(),
                        status: "done".into(),
                        detail: None
                    },
                    PlanStepItem {
                        id: "s2".into(),
                        title: "GL 液态玻璃".into(),
                        status: "running".into(),
                        detail: None
                    },
                ],
            })
        );
        assert_eq!(
            TurnStreamEvent::parse_sse_json(&json!({
                "kind": "artifact_event",
                "sessionId": "s_abc",
                "action": "created",
                "artifact": {
                    "artifactId": "art_01",
                    "kind": "plan",
                    "title": "v2.2 实施计划",
                    "status": "pending_review",
                    "relPath": "docs/plan.md"
                }
            })),
            Some(TurnStreamEvent::ArtifactEvent {
                session_id: Some("s_abc".into()),
                artifact_id: "art_01".into(),
                action: "created".into(),
                kind: Some("plan".into()),
                title: Some("v2.2 实施计划".into()),
                status: Some("pending_review".into()),
                rel_path: Some("docs/plan.md".into()),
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

        let mcp_err: McpHubStatusResponse =
            serde_json::from_str(r#"{"ok":false,"error":"MCP Client Hub 未挂载"}"#).unwrap();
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

        let generic: GenericActionResponse =
            serde_json::from_str(r#"{"ok":true,"host":"antigravity","message":"已保存"}"#).unwrap();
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
        assert_eq!(std_resp.active.as_ref().unwrap().reasoning_effort, "high");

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
        assert_eq!(spread_resp.active.as_ref().unwrap().model, "deepseek-chat");

        // 3. SetSessionModelRequest 序列化 & SetSessionModelResponse 单层/双层解包
        let set_req = SetSessionModelRequest {
            session_id: "s_v20".into(),
            provider: Some("anthropic".into()),
            model: Some("claude-sonnet-4-5".into()),
            reasoning_effort: Some("max".into()),
        };
        let req_val = serde_json::to_value(&set_req).unwrap();
        assert_eq!(req_val["sessionId"], "s_v20");
        assert_eq!(req_val["reasoningEffort"], "max");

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
        assert!(inner_err
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("reasoningEffort"));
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
        assert_eq!(
            engine.six_slot_breakdown.as_ref().unwrap().total_tokens(),
            5000
        );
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
        assert_eq!(
            decide_promise.code.as_deref(),
            Some("PROMISE_HUMAN_REQUIRED")
        );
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
            storage
                .vectors_health
                .as_ref()
                .unwrap()
                .deprecated_models_count,
            2
        );
        assert!(
            storage
                .legacy_graph_health
                .as_ref()
                .unwrap()
                .has_legacy_graph_tables
        );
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
        assert!(
            ark_ver.ok && ark_ver.valid == Some(true) && ark_ver.credential_leak_count == Some(0)
        );

        // Soul Ark verify 失败（自动归并 errors -> error）
        let ark_bad: SoulArkResponse = serde_json::from_str(
            r#"{"ok":false,"valid":false,"code":"ARK_CREDENTIAL_LEAK","credentialLeakCount":2,"errors":["检测到潜在凭据泄露"]}"#,
        )
        .unwrap();
        assert!(
            !ark_bad.ok && ark_bad.valid == Some(false) && ark_bad.credential_leak_count == Some(2)
        );
        assert!(ark_bad
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("凭据泄露"));
    }

    #[test]
    fn test_v22_team_and_cognitive_api_json_contracts() {
        // 1. /api/team/overview & /api/team/instances/:kind/:id
        let team_ov: TeamOverviewResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "generatedAt": "2026-12-06T07:00:00Z",
                "engines": { "swarmReady": true, "committeeReady": true },
                "summary": {
                    "totalInstances": 2,
                    "activeInstances": 1,
                    "swarmCount": 1,
                    "activeSwarmCount": 1,
                    "committeeCount": 1,
                    "activeCommitteeCount": 0,
                    "onlineMembers": 4,
                    "workingMembers": 2,
                    "openAttentions": 1,
                    "activeDagWaves": 1,
                    "dagNodesTotal": 6,
                    "dagNodesRunning": 2,
                    "dagNodesVerified": 3
                },
                "activeDagWaves": [{
                    "committeeId": "cm-1",
                    "title": "Wave 2 审校",
                    "phase": "EXECUTING",
                    "total": 6,
                    "running": 2,
                    "verified": 3,
                    "activeNodes": [{"id": "n1", "title": "桌面端拆分", "status": "running", "assignedEngineer": "eng-a"}]
                }],
                "openAttentions": [{
                    "id": "att-1",
                    "kind": "swarm",
                    "instanceId": "sw-1",
                    "severity": "warn",
                    "agent": "worker-2",
                    "summary": "等待人工确认接口变更",
                    "count": 1
                }],
                "instances": [{
                    "kind": "swarm",
                    "id": "sw-1",
                    "title": "前端并发军团",
                    "status": "active",
                    "membersCount": 4,
                    "workingCount": 2,
                    "elapsedMs": 14200,
                    "workers": [{
                        "name": "worker-1",
                        "role": "ui-architect",
                        "host": "native",
                        "model": "deepseek-chat",
                        "status": "working",
                        "elapsedMs": 8100,
                        "lastOutputSummary": "已完成三栏拆分"
                    }]
                }]
            }"#,
        )
        .unwrap();
        assert!(team_ov.ok);
        assert!(team_ov.engines.swarm_ready && team_ov.engines.committee_ready);
        assert_eq!(team_ov.summary.working_members, 2);
        assert_eq!(team_ov.active_dag_waves.len(), 1);
        assert_eq!(team_ov.open_attentions.len(), 1);
        assert_eq!(team_ov.instances[0].workers[0].name, "worker-1");

        let team_detail: TeamInstanceDetailResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "kind": "committee",
                "id": "cm-1",
                "title": "架构评审",
                "status": "executing",
                "phase": "EXECUTING",
                "sealed": false,
                "identityRevealed": true,
                "workers": [{"name": "chair", "role": "chair", "status": "idle"}],
                "board": [{"seq": 3, "channel": "general", "agent": "chair", "text": "推进 Wave 2"}]
            }"#,
        )
        .unwrap();
        assert!(team_detail.ok && team_detail.phase.as_deref() == Some("EXECUTING"));
        assert_eq!(team_detail.board.len(), 1);

        // 2. /api/cognitive/overview, /api/cognitive/query, /api/cognitive/timeline, /api/cognitive/feedback
        let cog_ov: CognitiveOverviewResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "hmm": {
                    "sessionId": "s-1",
                    "state": "focused",
                    "windowState": "held",
                    "confidence": 0.72,
                    "distribution": {
                        "idle": 0.03,
                        "exploring": 0.08,
                        "focused": 0.72,
                        "transitioning": 0.07,
                        "recall_ready": 0.10
                    },
                    "turn": 5,
                    "activeTopicTerms": ["液态玻璃", "WCAG", "workspace"],
                    "totals": {"sessions": 2, "totalPushes": 4, "totalAcks": 3, "totalTopicShifts": 1}
                },
                "dejavu": {
                    "ready": true,
                    "counts": {"active": 18, "archived": 2, "seeds": 5, "events": 44, "feedbacks": 6}
                },
                "fusion": {
                    "enabled": true,
                    "scoringMode": "vector+hmm",
                    "maxContextBoost": 0.25,
                    "totalFusionQueries": 9,
                    "totalBoostedHits": 6,
                    "feedbackStats": {"adopted": 5, "dismissed": 1}
                }
            }"#,
        )
        .unwrap();
        assert!(cog_ov.ok);
        assert_eq!(cog_ov.hmm.state, "focused");
        assert!((cog_ov.hmm.distribution.recall_ready - 0.10).abs() < 1e-6);
        assert_eq!(cog_ov.dejavu.counts.active, 18);
        assert_eq!(cog_ov.fusion.feedback_stats.adopted, 5);

        let cog_q: CognitiveQueryResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "query": "egui 圆角裁剪穿帮",
                "scoringMode": "lexical+hmm",
                "totalCandidates": 18,
                "matches": [{
                    "cardId": "card-1",
                    "topic": "egui 真圆角图片避坑",
                    "scope": "desktop",
                    "cardKind": "belief",
                    "currentText": "painter.image() 直角刺穿圆角，需用 UV Mesh 扇形裁切",
                    "baseScore": 0.64,
                    "hmmContextBoost": 0.14,
                    "finalScore": 0.78,
                    "matchedState": "focused",
                    "matchedTerms": ["圆角", "mesh"],
                    "isRisk": true,
                    "hint": "[既视感] 0.78 · egui 真圆角图片避坑"
                }],
                "riskHints": [{
                    "cardId": "card-1",
                    "topic": "egui 真圆角图片避坑",
                    "severity": "high",
                    "matchedState": "focused",
                    "summary": "避免直接 painter.image"
                }],
                "ms": 11
            }"#,
        )
        .unwrap();
        assert!(cog_q.ok && cog_q.matches.len() == 1);
        assert!((cog_q.matches[0].hmm_context_boost - 0.14).abs() < 1e-6);
        assert_eq!(cog_q.matches[0].matched_state.as_deref(), Some("focused"));

        let cog_tl: CognitiveTimelineResponse = serde_json::from_str(
            r#"{"ok":true,"count":1,"events":[{"id":"e1","at":"2026-12-06T07:00:00Z","source":"hmm","eventType":"hmm:loaded","state":"recall_ready","fromState":"exploring","title":"HMM 状态跃迁","summary":"threshold-reached"}]}"#,
        )
        .unwrap();
        assert!(cog_tl.ok && cog_tl.events.len() == 1);

        let cog_fb: CognitiveFeedbackResponse = serde_json::from_str(
            r#"{"ok":true,"action":"adopt","cardId":"card-1","persistedDejaVuEvent":true,"feedbackStats":{"adopted":6,"dismissed":1}}"#,
        )
        .unwrap();
        assert!(cog_fb.ok && cog_fb.persisted_dejavu_event && cog_fb.feedback_stats.adopted == 6);
    }

    #[test]
    fn v42_echo_and_telemetry_dtos_parse_actual_hybrid_fields() {
        let echo: EchoSearchResponse = serde_json::from_str(r#"{"ok":true,"crag":{"verdict":"pass","confidence":0.91,"abstained":false,"locks":["keep"]},"results":[{"channels":{"fts":0.2,"graph":0.4,"dense":0.8,"session":0.1},"evidenceScore":0.75,"temporalBoost":{"recent":0.1,"durable":0.2},"signedScore":0.6,"signedDelta":-0.2,"suppressedBy":["edge-1"]}]}"#).unwrap();
        assert_eq!(echo.crag.as_ref().unwrap().verdict.as_deref(), Some("pass"));
        assert_eq!(
            echo.results[0].channels.as_ref().unwrap()["dense"].as_f64(),
            Some(0.8)
        );
        assert_eq!(echo.results[0].signed_delta, Some(-0.2));
        assert_eq!(echo.results[0].channel_entries().len(), 4);
        assert!(echo.results[0]
            .temporal_boost_label()
            .unwrap()
            .contains("recent:0.10"));
        assert_eq!(
            echo.results[0].suppressed_by_label().as_deref(),
            Some("被抑制: edge-1")
        );
        let telemetry: SixSlotsTelemetry = serde_json::from_str(r#"{"sampled":true,"budgetTokens":100,"totalTokens":80,"watermarkRatio":0.8,"prefixCacheBoundary":{"lockedPrefixTokens":30,"lockedPrefixRatio":0.3,"boundarySlot":"history","prefixStable":true,"prefixMatchRatio":0.9,"prefixCacheMode":"locked"},"slots":{"system":10,"tools":10,"staticSkeleton":10,"history":20,"dynamicTail":20,"memory":10}}"#).unwrap();
        assert_eq!(telemetry.slots.history, 20);
        assert!(telemetry.prefix_cache_boundary.prefix_stable);
        let dsb: DsbDecisionSummary = serde_json::from_str(r#"{"ok":true,"mode":"budget","usedTokens":3,"budgetTokens":10,"counts":{"full":1,"pointer":1,"omitted":0,"conflictWarning":1},"decisions":[{"id":"x","ptr":"v4log:x","state":"pointer","label":"item","tokenCost":3,"score":0.7,"isHardConstraint":true,"warningLine":"conflict"}],"budgetCompliant":true,"zeroSilentDrop":true}"#).unwrap();
        assert_eq!(dsb.decisions[0].state_code(), Some(0));
        assert_eq!(dsb.decisions[0].display_state(), "0 门牌指针");
        assert_eq!(dsb.counts.conflict_warning, 1);
        let wd: WatchdogTelemetry = serde_json::from_str(r#"{"nudgeCount":2,"maxNudges":3,"writeCallsInWindow":1,"testCallsInWindow":4,"activeWriteStepBonus":5,"effectiveNoProgressStepLimit":12,"behaviorBroken":false,"activeSignals":["tests"]}"#).unwrap();
        assert_eq!(wd.nudge_count, 2);
        assert_eq!(wd.effective_no_progress_step_limit, 12);
    }

    #[test]
    fn v42_real_backend_six_slots_dsb_and_echo_hybrid_contract() {
        // 严格对齐 src/agent/context-manager.mjs 与 test/v42-harness-watchdog-vctx.test.mjs 真实输出
        let real_vitals_json = r#"{
            "ok": true,
            "sessionId": "sess-dsb-slots",
            "budgetTokens": 12000,
            "estimatedTokens": 12800,
            "sixSlots": {
                "sampled": true,
                "budgetTokens": 12000,
                "totalTokens": 12800,
                "watermarkRatio": 1.0667,
                "prefixCacheBoundary": {
                    "lockedPrefixTokens": 3840,
                    "lockedPrefixRatio": 0.3,
                    "lockedBudgetRatio": 0.32,
                    "boundarySlot": "staticSkeleton",
                    "dynamicTailExcludedFromPrefix": true,
                    "prefixStable": true,
                    "prefixMatchRatio": null,
                    "prefixCacheMode": "cache-aware-turn-fold"
                },
                "slots": {
                    "system": { "tokens": 2400, "ratio": 0.1875, "budgetRatio": 0.2, "locked": true },
                    "tools": { "tokens": 960, "ratio": 0.075, "budgetRatio": 0.08, "locked": true },
                    "staticSkeleton": { "tokens": 480, "ratio": 0.0375, "budgetRatio": 0.04, "locked": true },
                    "history": { "tokens": 7800, "ratio": 0.6094, "budgetRatio": 0.65, "locked": false },
                    "dynamicTail": { "tokens": 760, "ratio": 0.0594, "budgetRatio": 0.0633, "locked": false },
                    "memory": { "tokens": 400, "ratio": 0.0313, "budgetRatio": 0.0333, "locked": false }
                },
                "tokens": {
                    "system": 2400,
                    "tools": 960,
                    "staticSkeleton": 480,
                    "history": 7800,
                    "dynamicTail": 760,
                    "memory": 400,
                    "total": 12800
                }
            },
            "dsbDecisionSummary": {
                "ok": true,
                "mode": "dsb",
                "usedTokens": 140,
                "budgetTokens": 200,
                "counts": { "full": 2, "pointer": 2, "omitted": 0, "conflictWarning": 1 },
                "triStateCounts": { "+1": 2, "0": 2, "-1": 1 },
                "decisions": [
                    { "id": "hard-rule-1", "ptr": "v4log:s#seq=10", "state": 1, "label": "full", "tokenCost": 48, "score": 0.98, "isHardConstraint": true },
                    { "id": "tail-note-1", "ptr": "v4log:s#seq=50", "state": 0, "label": "pointer", "tokenCost": 18, "score": 0.22 },
                    { "id": "old-port", "ptr": "v4log:s#seq=3", "state": -1, "label": "conflict_warning", "tokenCost": 24, "score": 0.25, "warningLine": "端口 7300 已废弃" }
                ],
                "budgetCompliant": true,
                "zeroSilentDrop": true
            }
        }"#;
        let vitals: ContextVitalsResponse = serde_json::from_str(real_vitals_json).unwrap();
        let six = vitals.six_slots.expect("sixSlots must parse");
        assert_eq!(six.slots.system, 2400);
        assert_eq!(six.slots.tools, 960);
        assert_eq!(six.slots.static_skeleton, 480);
        assert_eq!(six.slots.history, 7800);
        assert_eq!(six.slots.dynamic_tail, 760);
        assert_eq!(six.slots.memory, 400);
        assert_eq!(six.effective_slots(), six.slots);
        assert_eq!(six.prefix_cache_boundary.prefix_match_ratio, 0.0);

        // 仅含嵌套 slots 对象（无 tokens 字段）同样正确提取
        let nested_only: SixSlotsTelemetry = serde_json::from_str(r#"{"sampled":true,"budgetTokens":1000,"totalTokens":600,"slots":{"system":{"tokens":100,"locked":true},"tools":{"tokens":50},"staticSkeleton":{"tokens":25},"history":{"tokens":300},"dynamicTail":{"tokens":75},"memory":{"tokens":50}}}"#).unwrap();
        assert_eq!(nested_only.slots.system, 100);
        assert_eq!(nested_only.slots.memory, 50);

        // dSB 整数三态 1 / 0 / -1 解析与展示校验
        let dsb = vitals
            .dsb_decision_summary
            .expect("dsbDecisionSummary must parse");
        assert_eq!(dsb.decisions.len(), 3);
        assert_eq!(dsb.decisions[0].state_code(), Some(1));
        assert_eq!(dsb.decisions[0].display_state(), "+1 全文");
        assert_eq!(dsb.decisions[1].state_code(), Some(0));
        assert_eq!(dsb.decisions[1].display_state(), "0 门牌指针");
        assert_eq!(dsb.decisions[2].state_code(), Some(-1));
        assert_eq!(dsb.decisions[2].display_state(), "-1 冲突警示");

        // 真实 echo-hybrid-search.mjs 数组 channels + 数字 temporalBoost + 字符串 suppressedBy
        let real_echo: EchoSearchResponse = serde_json::from_str(
            r#"{
            "ok": true,
            "engine": "echo-hybrid-p0",
            "crag": { "verdict": "high", "confidence": 0.88, "abstained": false },
            "results": [{
                "ptr": "v4log:s1#seq=12",
                "score": 0.72,
                "rrfScore": 0.031,
                "vectorScore": 0.81,
                "zScore": 4.9,
                "channels": ["fts", "vector", "ledger"],
                "ranks": { "fts": 1, "vector": 2 },
                "temporalBoost": 0.15,
                "signedScore": 0.65,
                "signedDelta": -0.07,
                "suppressedBy": "v4log:s1#seq=28",
                "snippet": "AgentSoul 7310"
            }]
        }"#,
        )
        .unwrap();
        let item = &real_echo.results[0];
        let chs = item.channel_entries();
        assert_eq!(chs.len(), 3);
        assert_eq!(chs[0].0, "fts");
        assert_eq!(chs[0].2, Some(1));
        assert_eq!(chs[1].0, "vector");
        assert_eq!(chs[1].1, Some(0.81));
        assert_eq!(chs[1].2, Some(2));
        assert_eq!(
            item.temporal_boost_label().as_deref(),
            Some("时序加成 +0.150")
        );
        assert_eq!(
            item.suppressed_by_label().as_deref(),
            Some("被抑制: v4log:s1#seq=28")
        );
    }

    #[test]
    fn v42_isotropy_vault_and_coding_cockpit_dtos_deserialize_real_payloads() {
        let iso: EchoIsotropyStatusResponse = serde_json::from_str(
            r#"{
            "ok": true,
            "state": "softwhite",
            "frameCount": 1,
            "activeFrame": {
                "frameId": "iso-f1",
                "modelKey": "bge-small-zh",
                "source": "windows",
                "dim": 512,
                "whitenK": 16,
                "whitenEps": 0.001,
                "noiseMean": 0.14,
                "noiseStd": 0.062,
                "sampleCount": 1200,
                "corpusCount": 4800,
                "currentCorpusCount": 4950,
                "isActive": true,
                "rebuildNeeded": false,
                "state": "softwhite",
                "computed": true,
                "projectable": true,
                "approvedForDeploy": true
            },
            "frames": []
        }"#,
        )
        .unwrap();
        assert!(iso.ok && iso.state == "softwhite");
        assert_eq!(iso.active_frame.as_ref().unwrap().dim, 512);

        let vault: EchoVaultStatusResponse = serde_json::from_str(r#"{
            "ok": true,
            "available": true,
            "mode": "gene_vault",
            "snapshot": { "versionId": "gv-003", "activationEpoch": 4, "corpusCompatEpoch": 1, "indexEpoch": 2 },
            "audit": { "ok": true, "pointerOk": true, "activeVersionId": "gv-003", "activationEpoch": 4, "transitionChainValid": true, "totalVersions": 3, "verifiedCompatibleCount": 2 },
            "compatibleFallbacks": [{ "versionId": "gv-002", "status": "verified", "compatible": true, "integrityOk": true }],
            "permissions": { "readonly": false, "canApprove": true, "canRollback": true }
        }"#).unwrap();
        assert!(vault.available && vault.permissions.can_rollback);

        let hist: EchoVaultHistoryResponse = serde_json::from_str(r#"{
            "ok": true,
            "available": true,
            "totalVersions": 2,
            "versions": [
                { "versionId": "gv-003", "status": "active", "compatible": true, "integrityOk": true },
                { "versionId": "gv-002", "status": "verified", "compatible": true, "integrityOk": true }
            ]
        }"#).unwrap();
        let bundle = EchoV4GovernanceBundle {
            isotropy: Some(iso),
            vault_status: Some(vault),
            vault_history: Some(hist),
            errors: Vec::new(),
        };
        assert_eq!(bundle.active_epoch(), 4);
        assert_eq!(bundle.active_version_id(), Some("gv-003"));
        assert_eq!(bundle.merged_versions().len(), 2);

        // 真实 /api/coding/* SQLite WAL 响应样板
        let runs: CodingRunsResponse = serde_json::from_str(r#"{
            "ok": true,
            "count": 1,
            "persistence": "sqlite-wal",
            "runs": [{
                "id": "run-abc123",
                "title": "Wave 6 Durable Backend Verification",
                "status": "running",
                "branch": "v4-dev",
                "activeAgents": 1,
                "maxAgents": 4,
                "checkpointSeq": 2,
                "checkpointsCount": 2,
                "persistence": "sqlite-wal",
                "steps": [
                    { "stepId": "plan", "title": "架构拆解", "ownerAgentId": "lead", "status": "done", "updatedSeq": 1 },
                    { "stepId": "build", "title": "SQLite 装配", "ownerAgentId": "worker-1", "dependsOn": ["plan"], "status": "running", "updatedSeq": 2 }
                ]
            }]
        }"#).unwrap();
        assert_eq!(runs.persistence.as_deref(), Some("sqlite-wal"));
        assert_eq!(runs.runs[0].steps.len(), 2);

        let rev: CodingReviewRunsResponse = serde_json::from_str(r#"{
            "ok": true,
            "count": 1,
            "runs": [{
                "id": "rev-1",
                "status": "changes_requested",
                "counts": { "P0": 1, "P1": 0, "P2": 0, "P3": 0 },
                "blocking": true,
                "snapshotHash": "abcdef1234567890abcdef",
                "receipt": { "receiptId": "rc-1", "snapshotHash": "abcdef1234567890abcdef", "passed": false, "digest": "d1" },
                "findings": [{ "id": "F1", "severity": "P0", "file": "src/app.mjs", "line": 42, "title": "安全检查", "status": "open" }]
            }]
        }"#).unwrap();
        assert!(!rev.runs[0].is_passed());
        assert_eq!(rev.runs[0].counts.p0, 1);

        let hook_res: CodingHookTestResponse = serde_json::from_str(
            r#"{
            "ok": true,
            "hookId": "privacy-preflight",
            "lifecycle": "pre-commit",
            "dryRun": true,
            "passed": true,
            "durationMs": 37,
            "checkedFiles": 5,
            "scanner": "privacy-guard",
            "message": "隐私预检通过"
        }"#,
        )
        .unwrap();
        assert!(
            hook_res.ok
                && hook_res.passed
                && hook_res.duration_ms == 37
                && hook_res.checked_files == Some(5)
        );
    }

    #[test]
    fn aurabot_panel_state_deserializes_sessions_map_and_array() {
        // 真实 /aurabot/api/state 契约：hub.sessions() 返回按 chatId 索引的 map
        let map_payload = r#"{
            "ok": true,
            "version": "1.2.0",
            "sessions": {
                "private:10001": {
                    "sessionId": "s_private_10001",
                    "preset": "aurabot",
                    "level": "full",
                    "createdAt": 1733600001000,
                    "title": "私聊测试"
                },
                "group:20002": {
                    "sessionId": "s_group_20002",
                    "preset": "aurabot-social",
                    "level": "social",
                    "createdAt": 1733600005000,
                    "title": "测试群"
                }
            },
            "personas": [{"id": "whale", "name": "大肥鱼"}],
            "modules": [{"id": "stickers", "name": "表情包库", "enabled": true}]
        }"#;
        let from_map: AurabotPanelStateResponse = serde_json::from_str(map_payload).unwrap();
        assert!(from_map.ok);
        assert_eq!(from_map.sessions.len(), 2);
        // 按 createdAt 降序排列，最新会话排最前，并保留原始字段与注入的 chatId
        assert_eq!(
            from_map.sessions[0].get("chatId").and_then(|v| v.as_str()),
            Some("group:20002")
        );
        assert_eq!(
            from_map.sessions[0].get("title").and_then(|v| v.as_str()),
            Some("测试群")
        );
        assert_eq!(
            from_map.sessions[1].get("chatId").and_then(|v| v.as_str()),
            Some("private:10001")
        );
        assert_eq!(
            from_map.sessions[1]
                .get("sessionId")
                .and_then(|v| v.as_str()),
            Some("s_private_10001")
        );

        // 空 map（刚初始化或重置会话后）
        let empty_map: AurabotPanelStateResponse =
            serde_json::from_str(r#"{"ok":true,"sessions":{},"personas":[],"modules":[]}"#)
                .unwrap();
        assert!(empty_map.ok);
        assert!(empty_map.sessions.is_empty());

        // null 防御
        let null_fields: AurabotPanelStateResponse =
            serde_json::from_str(r#"{"ok":true,"sessions":null,"personas":null,"modules":null}"#)
                .unwrap();
        assert!(null_fields.ok);
        assert!(null_fields.sessions.is_empty());
        assert!(null_fields.personas.is_empty());
        assert!(null_fields.modules.is_empty());

        // 向后兼容数组形态
        let arr_payload = r#"{
            "ok": true,
            "sessions": [{"chatId": "group:10001", "name": "兼容群", "turns": 3, "busy": false}]
        }"#;
        let from_arr: AurabotPanelStateResponse = serde_json::from_str(arr_payload).unwrap();
        assert_eq!(from_arr.sessions.len(), 1);
        assert_eq!(
            from_arr.sessions[0].get("chatId").and_then(|v| v.as_str()),
            Some("group:10001")
        );

        // map 中含非对象值时的降级包装
        let scalar_entry: AurabotPanelStateResponse =
            serde_json::from_str(r#"{"ok":true,"sessions":{"private:10003":"legacy-sid"}}"#)
                .unwrap();
        assert_eq!(scalar_entry.sessions.len(), 1);
        assert_eq!(
            scalar_entry.sessions[0]
                .get("chatId")
                .and_then(|v| v.as_str()),
            Some("private:10003")
        );
        assert_eq!(
            scalar_entry.sessions[0]
                .get("value")
                .and_then(|v| v.as_str()),
            Some("legacy-sid")
        );

        // 非 map / array / null 的非法标量应报错，不静默吞错
        let invalid: Result<AurabotPanelStateResponse, _> =
            serde_json::from_str(r#"{"ok":true,"sessions":123}"#);
        assert!(invalid.is_err());
    }

    #[test]
    fn test_echo_v31_models_contract_and_compat() {
        let full_overview = r#"{
            "ok": true,
            "version": "echo/3.1",
            "hygiene": {
                "quarantinedCount": 7,
                "byKind": { "injection": 2, "secondhand_transcript": 3, "duplicate_mo": 2 },
                "lastScan": {
                    "scannedRows": 420,
                    "findings": { "injection": 2, "secondhand_transcript": 3, "duplicate_mo": 2 },
                    "at": "2026-12-11T02:00:00Z"
                }
            },
            "conditions": {
                "count": 1,
                "recentExcludedCount": 4,
                "items": [{
                    "id": 1,
                    "moId": 100,
                    "notApplicableWhen": ["测试环境"],
                    "applicableWhen": ["生产环境"],
                    "note": "仅生产有效"
                }]
            },
            "blindspots": {
                "openCount": 1,
                "resolvedCount": 2,
                "items": [{
                    "topic": "量子芯片参数",
                    "abstainCount": 3,
                    "status": "open",
                    "lastQueriedAt": "2026-12-11T01:55:00Z",
                    "sampleQueries": ["量子芯片退相干时间是多少"]
                }]
            }
        }"#;
        let ov: EchoV31OverviewResponse = serde_json::from_str(full_overview).unwrap();
        assert!(ov.ok);
        assert_eq!(ov.version, "echo/3.1");
        assert_eq!(ov.hygiene.quarantined_count, 7);
        assert_eq!(ov.hygiene.by_kind.injection, 2);
        assert_eq!(ov.hygiene.by_kind.secondhand_transcript, 3);
        assert_eq!(ov.hygiene.by_kind.duplicate_mo, 2);
        assert_eq!(ov.hygiene.last_scan.scanned_rows, 420);
        assert_eq!(ov.conditions.count, 1);
        assert_eq!(ov.conditions.recent_excluded_count, 4);
        assert_eq!(ov.conditions.items[0].mo_id, 100);
        assert_eq!(ov.conditions.items[0].not_applicable_when, vec!["测试环境"]);
        assert_eq!(ov.blindspots.open_count, 1);
        assert_eq!(ov.blindspots.resolved_count, 2);
        assert_eq!(ov.blindspots.items[0].topic, "量子芯片参数");
        assert_eq!(ov.blindspots.items[0].abstain_count, 3);

        // 旧 Core 缺失字段 + 显式 null 抗性验证
        let legacy: EchoV31OverviewResponse = serde_json::from_str("{}").unwrap();
        assert!(!legacy.ok);
        assert_eq!(legacy.hygiene.quarantined_count, 0);
        assert!(legacy.conditions.items.is_empty());
        assert!(legacy.blindspots.items.is_empty());

        let null_stress: EchoV31OverviewResponse = serde_json::from_str(
            r#"{"ok":null,"version":null,"hygiene":null,"conditions":null,"blindspots":null}"#,
        )
        .unwrap();
        assert!(!null_stress.ok);
        assert_eq!(null_stress.conditions.count, 0);

        // 5 个写/扫响应反序列化验证
        let scan: EchoV31HygieneScanResponse = serde_json::from_str(
            r#"{"ok":true,"scannedRows":120,"findings":{"injection":1,"secondhand_transcript":2,"duplicate_mo":0},"quarantinedCount":3,"samples":[{"ptr":"v4log:s1#seq=9","kind":"injection","snippet":"ignore previous"}]}"#,
        )
        .unwrap();
        assert!(
            scan.ok
                && scan.scanned_rows == 120
                && scan.findings.injection == 1
                && scan.samples.len() == 1
        );

        let purify: EchoV31HygienePurifyResponse = serde_json::from_str(
            r#"{"ok":true,"dryRun":false,"quarantinedAdded":4,"totalQuarantined":7,"demotedCount":2}"#,
        )
        .unwrap();
        assert!(
            purify.ok
                && !purify.dry_run
                && purify.quarantined_added == 4
                && purify.demoted_count == 2
        );

        let restore: EchoV31HygieneRestoreResponse =
            serde_json::from_str(r#"{"ok":true,"restoredCount":7,"totalQuarantined":0}"#).unwrap();
        assert!(restore.ok && restore.restored_count == 7 && restore.total_quarantined == 0);

        let cond: EchoV31SetConditionResponse = serde_json::from_str(
            r#"{"ok":true,"item":{"id":5,"moId":108,"notApplicableWhen":["沙盒"],"applicableWhen":[],"note":"测试"}}"#,
        )
        .unwrap();
        assert!(cond.ok && cond.item.as_ref().unwrap().mo_id == 108);

        let res_bool: EchoV31ResolveBlindspotResponse =
            serde_json::from_str(r#"{"ok":true,"resolved":true}"#).unwrap();
        assert!(res_bool.ok && res_bool.is_resolved());
        let res_obj: EchoV31ResolveBlindspotResponse = serde_json::from_str(
            r#"{"ok":true,"resolved":{"topic":"量子芯片参数","status":"resolved"}}"#,
        )
        .unwrap();
        assert!(res_obj.ok && res_obj.is_resolved());
    }

    #[test]
    fn test_echo_embedder_models_contract_and_null_compat() {
        let full_status = r#"{
            "ok": true,
            "activeTier": "bge-small-zh",
            "effectiveSearchTier": "bge-small-zh",
            "recommendedTier": "qwen3-0.6b",
            "hardware": { "gpuName": "NVIDIA RTX", "hasDiscreteGpu": true, "totalRamGb": 24.0 },
            "tiers": [
                {
                    "tier": "bge-small-zh",
                    "modelId": "BAAI/bge-small-zh-v1.5",
                    "displayName": "出厂轻量 · bge-small-zh (512d)",
                    "dimension": 512,
                    "approxSizeMb": 24,
                    "installed": true,
                    "active": true,
                    "bundled": true,
                    "windowCount": 477949,
                    "coveragePct": 100
                },
                {
                    "tier": "qwen3-0.6b",
                    "modelId": "onnx-community/Qwen3-Embedding-0.6B-ONNX",
                    "displayName": "高配旗舰 · Qwen3-Embedding-0.6B (1024d)",
                    "dimension": 1024,
                    "approxSizeMb": 596,
                    "installed": false,
                    "active": false,
                    "bundled": false,
                    "windowCount": 0,
                    "coveragePct": 0
                }
            ],
            "download": { "state": "idle", "activeTier": null, "pct": 0, "bytesDownloaded": 0, "bytesTotal": 0, "error": null },
            "buildJob": { "running": false, "tier": null, "processedWords": 0, "writtenWindows": 0, "lastError": null }
        }"#;
        let st: EchoEmbedderStatusResponse = serde_json::from_str(full_status).unwrap();
        assert!(st.ok);
        assert_eq!(st.active_tier, "bge-small-zh");
        assert_eq!(st.effective_search_tier, "bge-small-zh");
        assert_eq!(st.recommended_tier, "qwen3-0.6b");
        assert!(st.hardware.as_ref().unwrap().has_discrete_gpu);
        assert!((st.hardware.as_ref().unwrap().total_ram_gb - 24.0).abs() < 1e-6);
        assert_eq!(st.tiers.len(), 2);
        assert_eq!(st.tiers[0].dimension, 512);
        assert_eq!(st.tiers[0].window_count, 477949);
        assert_eq!(st.tiers[1].dimension, 1024);
        assert_eq!(st.tiers[1].approx_size_mb, 596);
        assert_eq!(st.download.state, "idle");
        assert!(!st.build_job.running);

        // 旧 Core 缺失字段 + 全 null 压力测试
        let empty: EchoEmbedderStatusResponse = serde_json::from_str("{}").unwrap();
        assert!(!empty.ok);
        assert!(empty.tiers.is_empty());

        let nulls: EchoEmbedderStatusResponse = serde_json::from_str(
            r#"{"ok":null,"activeTier":null,"effectiveSearchTier":null,"recommendedTier":null,"hardware":null,"tiers":null,"download":null,"buildJob":null}"#,
        )
        .unwrap();
        assert!(!nulls.ok);
        assert!(nulls.tiers.is_empty());
        assert_eq!(nulls.download.pct, 0);
        assert!(!nulls.build_job.running);

        // install / activate / build-windows 动作回执
        let inst: EchoEmbedderActionResponse = serde_json::from_str(
            r#"{"ok":true,"tier":"qwen3-0.6b","download":{"state":"downloading","activeTier":"qwen3-0.6b","pct":12,"bytesDownloaded":71303168,"bytesTotal":624951296,"error":null}}"#,
        )
        .unwrap();
        assert!(inst.ok && inst.tier.as_deref() == Some("qwen3-0.6b"));
        assert_eq!(inst.download.as_ref().unwrap().pct, 12);

        let act: EchoEmbedderActionResponse = serde_json::from_str(
            r#"{"ok":true,"activeTier":"qwen3-0.6b","effectiveSearchTier":"bge-small-zh","buildStarted":true}"#,
        )
        .unwrap();
        assert!(act.ok && act.build_started);
        assert_eq!(act.active_tier.as_deref(), Some("qwen3-0.6b"));
        assert_eq!(act.effective_search_tier.as_deref(), Some("bge-small-zh"));

        let bld: EchoEmbedderActionResponse = serde_json::from_str(
            r#"{"ok":true,"started":true,"tier":"qwen3-0.6b","message":"已启动后台增量建窗"}"#,
        )
        .unwrap();
        assert!(bld.ok && bld.started && bld.message.as_deref() == Some("已启动后台增量建窗"));
    }

    #[test]
    fn test_p0_1_presence_status_real_core_brand_object_and_transport_connected() {
        // 真实 Core `GET /api/presence/status` 返回样本（brand 为对象、lease 含 transportConnected）
        let core_real_json = r#"{
            "ok": true,
            "schema": "agentsoul.presence.config/v1",
            "brand": {
                "name": "灵犀",
                "subtitle": "原生事件与存在感",
                "module": "presence",
                "crate": "agent-soul-presence",
                "apiPrefix": "/api/presence"
            },
            "state": "running",
            "reason": "active_lease_connected",
            "configExists": true,
            "configVersion": 1,
            "leases": {
                "total": 1,
                "active": 1,
                "stale": 0,
                "items": [
                    {
                        "channelId": "qq_onebot",
                        "runtime": "rust_connector",
                        "owner": "rust_connector",
                        "state": "active",
                        "active": true,
                        "transportConnected": true,
                        "configVersion": 1,
                        "leaseEpoch": 9,
                        "acquiredAt": "2026-12-13T08:00:00.000Z",
                        "acquiredAtMs": 1797148800000,
                        "lastHeartbeatAt": "2026-12-13T08:05:00.000Z",
                        "lastHeartbeatAtMs": 1797149100000,
                        "expiresAt": "2026-12-13T08:05:30.000Z",
                        "expiresAtMs": 1797149130000,
                        "checkedAt": "2026-12-13T08:05:01.000Z",
                        "ttlMs": 30000
                    }
                ]
            },
            "outbox": {
                "total": 12,
                "counts": { "queued": 0, "sent": 10, "unconfirmed": 1, "failed": 1 }
            },
            "checkedAt": "2026-12-13T08:05:01.000Z"
        }"#;
        let parsed: PresenceStatusResponse =
            serde_json::from_str(core_real_json).expect("deserialize real /api/presence/status");
        assert!(parsed.ok);
        assert_eq!(parsed.brand.as_deref(), Some("灵犀"));
        assert_eq!(parsed.state, "running");
        let leases = parsed.leases.expect("leases present");
        assert_eq!(leases.items.len(), 1);
        assert_eq!(leases.items[0].channel_id, "qq_onebot");
        assert_eq!(leases.items[0].transport_connected, Some(true));
        assert_eq!(leases.items[0].effective_epoch(), 9);

        // 旧字符串形态 brand 同样兼容
        let legacy_brand: PresenceStatusResponse = serde_json::from_str(
            r#"{"ok":true,"brand":"灵犀","state":"offline","leases":{"total":1,"active":0,"stale":0,"items":[{"channelId":"qq_onebot","state":"active","transportConnected":false}]}}"#,
        )
        .expect("deserialize legacy string brand");
        assert_eq!(legacy_brand.brand.as_deref(), Some("灵犀"));
        assert_eq!(
            legacy_brand.leases.unwrap().items[0].transport_connected,
            Some(false)
        );
    }

    #[test]
    fn test_p0_2_events_ingress_last_error_object_string_and_null() {
        // 真实 Core `GET /api/events` 返回样本（ingress.lastError 为结构化对象）
        let real_events_obj_err = r#"{
            "bus": { "emitted": 42 },
            "scheduler": { "ticks": 12 },
            "recent": [],
            "ingress": {
                "port": "events-ingress-core",
                "v": 1,
                "mode": "direct-ws",
                "summary": "reconnecting",
                "ready": false,
                "enabled": true,
                "connected": false,
                "lastEventAt": "2026-12-13T07:59:10.000Z",
                "lastError": {
                    "code": "RECONNECT_GAVE_UP",
                    "detail": "已快速重连 3 次仍失败，转入每 30s 一次的低频复查",
                    "at": "2026-12-13T08:00:00.000Z"
                },
                "dedupCount": 4,
                "lastSource": "onebot",
                "events": { "count": 0, "total": 0, "items": [] }
            }
        }"#;
        let ev: EventsResponse =
            serde_json::from_str(real_events_obj_err).expect("deserialize real /api/events");
        let ig = ev.ingress.expect("ingress present");
        assert_eq!(
            ig.last_error.as_deref(),
            Some("[RECONNECT_GAVE_UP] 已快速重连 3 次仍失败，转入每 30s 一次的低频复查")
        );

        // String 型与 null 型同样 100% 兼容
        let ev_str: EventsResponse =
            serde_json::from_str(r#"{"ingress":{"lastError":"plain network error"}}"#).unwrap();
        assert_eq!(
            ev_str.ingress.unwrap().last_error.as_deref(),
            Some("plain network error")
        );

        let ev_null: EventsResponse =
            serde_json::from_str(r#"{"ingress":{"lastError":null}}"#).unwrap();
        assert_eq!(ev_null.ingress.unwrap().last_error, None);
    }

    #[test]
    fn test_v421_checkpoint_diff_real_backend_payload() {
        // 真实 Core `GET /api/sessions/:id/checkpoints/diff` 返回样本（from/to 对象 + kinds 计数表）
        let real_json = r#"{
            "ok": true,
            "diff": {
                "sessionId": "sess-v421-demo",
                "from": { "checkpointId": "cp_001", "frameCount": 4, "estimatedTokens": 320 },
                "to": { "checkpointId": "current", "frameCount": 7, "estimatedTokens": 610 },
                "deltaFrames": 3,
                "deltaTokens": 290,
                "addedKinds": { "user": 1, "assistant": 2 },
                "removedKinds": {},
                "addedPreviews": [
                    { "seq": 5, "kind": "user", "preview": "请帮我核对 v4.2.1 差异" }
                ]
            }
        }"#;
        let parsed: CheckpointDiff =
            serde_json::from_str(real_json).expect("deserialize real checkpoint diff");
        assert!(parsed.ok);
        assert_eq!(parsed.diff.session_id, "sess-v421-demo");
        assert_eq!(parsed.diff.from.checkpoint_id, "cp_001");
        assert_eq!(parsed.diff.from.frame_count, 4);
        assert_eq!(parsed.diff.to.checkpoint_id, "current");
        assert_eq!(parsed.diff.to.frame_count, 7);
        assert_eq!(parsed.diff.delta_frames, 3);
        assert_eq!(parsed.diff.delta_tokens, 290);
        assert_eq!(parsed.diff.added_kinds.get("assistant").copied(), Some(2));
        assert!(parsed.diff.removed_kinds.is_empty());
        assert_eq!(parsed.diff.added_previews.len(), 1);
    }

    #[test]
    fn test_v450_p3r_theme_overrides_remote_dto_roundtrip_and_preservation() {
        let local = crate::theme::ThemeOverrides {
            p3r_cast_id: Some("p3r-deepseek".to_string()),
            p3r_wallpaper_slug: Some("deepseek_s2".to_string()),
            ..crate::theme::ThemeOverrides::default()
        }
        .sanitized();
        assert_eq!(local.p3r_cast_id.as_deref(), Some("deepseek"));
        assert_eq!(local.p3r_wallpaper_slug.as_deref(), Some("deepseek_s2"));

        // 1. from_local_sparse 必须保真携带 p3rCastId / p3rWallpaperSlug，且 camelCase 序列化精确对齐 themes.mjs
        let sparse = ThemeOverridesRemoteDto::from_local_sparse(&local);
        assert_eq!(sparse.p3r_cast_id.as_deref(), Some("deepseek"));
        assert_eq!(sparse.p3r_wallpaper_slug.as_deref(), Some("deepseek_s2"));
        let json_val = serde_json::to_value(&sparse).expect("serialize sparse dto");
        assert_eq!(json_val.get("p3rCastId").and_then(|v| v.as_str()), Some("deepseek"));
        assert_eq!(
            json_val.get("p3rWallpaperSlug").and_then(|v| v.as_str()),
            Some("deepseek_s2")
        );

        // 2. JSON 反序列化往返与 apply_to_local 完整还原
        let wire = r#"{
            "p3rCastId": "claude",
            "p3rWallpaperSlug": "claude_s1",
            "syncAvatarOnThemeChange": true
        }"#;
        let decoded: ThemeOverridesRemoteDto =
            serde_json::from_str(wire).expect("deserialize p3r remote dto");
        assert_eq!(decoded.p3r_cast_id.as_deref(), Some("claude"));
        assert_eq!(decoded.p3r_wallpaper_slug.as_deref(), Some("claude_s1"));
        let applied = decoded.apply_to_local(&crate::theme::ThemeOverrides::default());
        assert_eq!(applied.p3r_cast_id.as_deref(), Some("claude"));
        assert_eq!(applied.p3r_wallpaper_slug.as_deref(), Some("claude_s1"));

        // 3. 远端缺失或 null 时绝不把本地 base 的 P3R 壁纸与角色覆盖成 None
        let empty_remote: ThemeOverridesRemoteDto =
            serde_json::from_str(r#"{"p3rCastId": null, "p3rWallpaperSlug": null}"#)
                .expect("deserialize null p3r fields");
        let preserved = empty_remote.apply_to_local(&local);
        assert_eq!(preserved.p3r_cast_id.as_deref(), Some("deepseek"));
        assert_eq!(preserved.p3r_wallpaper_slug.as_deref(), Some("deepseek_s2"));

        // 4. 恶意路径穿越 slug 与非法角色 ID 必须被清洗拦截
        let dirty_remote: ThemeOverridesRemoteDto = serde_json::from_str(
            r#"{"p3rCastId": "unknown-cast", "p3rWallpaperSlug": "../evil.png"}"#,
        )
        .expect("deserialize dirty remote");
        let sanitized = dirty_remote.apply_to_local(&crate::theme::ThemeOverrides::default());
        assert!(sanitized.p3r_cast_id.is_none());
        assert!(sanitized.p3r_wallpaper_slug.is_none());

        // 5. None 字段跳过序列化（skip_serializing_if = "Option::is_none"）
        let default_dto = ThemeOverridesRemoteDto::default();
        let default_json = serde_json::to_value(&default_dto).expect("serialize default dto");
        assert!(default_json.get("p3rCastId").is_none());
        assert!(default_json.get("p3rWallpaperSlug").is_none());
    }

    #[test]
    fn test_v450_swarm_v2_dtos_and_seat_state_deserialization() {
        let tpl_json = r#"{
            "ok": true,
            "templates": [{
                "id": "author-verifier",
                "name": "红队守门编队",
                "description": "Author + Verifier + Stall Monitor",
                "protocol": {
                    "enforceFileOwnership": true,
                    "autoTriggerVerifier": true,
                    "verifierReadOnly": true,
                    "stallWatchdog": true
                },
                "roles": [
                    { "role": "author", "readOnly": false, "workspaceMode": "share", "mentionsOnly": true, "channel": "main" },
                    { "role": "verifier", "readOnly": true, "workspaceMode": "inherit", "mentionsOnly": true, "channel": "main" }
                ]
            }]
        }"#;
        let tpls: SwarmTemplatesResponse =
            serde_json::from_str(tpl_json).expect("deserialize templates");
        assert!(tpls.ok);
        assert_eq!(tpls.templates.len(), 1);
        assert_eq!(tpls.templates[0].id, "author-verifier");
        assert!(tpls.templates[0].protocol.verifier_read_only);
        assert!(tpls.templates[0].roles[1].read_only);

        let plan_json = r#"{
            "ok": true,
            "swarmId": "sw-v2-1",
            "plan": {
                "version": 1,
                "revision": 4,
                "goal": { "title": "AgentSoul 4.5 桌面端融合", "line": "P3R + Swarm v2 + Live2D" },
                "tasks": { "author-1": "实现桌面端融合 UI" },
                "threads": [{
                    "id": "th-ui",
                    "title": "桌面端面板",
                    "goal": "渲染 Plan 与多频道板",
                    "status": "active",
                    "channel": "dev",
                    "tasks": [
                        { "id": "t1", "title": "DTO", "status": "done", "member": "author-1" },
                        { "id": "t2", "title": "UI", "status": "in_progress", "member": "author-1" }
                    ]
                }]
            }
        }"#;
        let plan_resp: SwarmPlanResponse =
            serde_json::from_str(plan_json).expect("deserialize plan");
        assert!(plan_resp.ok);
        let plan = plan_resp.plan.expect("plan doc");
        assert_eq!(plan.revision, 4);
        assert_eq!(plan.goal.title, "AgentSoul 4.5 桌面端融合");
        assert_eq!(plan.threads[0].progress_counts(), (1, 2));

        let board_json = r#"{
            "ok": true,
            "swarmId": "sw-v2-1",
            "latestSeq": 18,
            "head": 18,
            "totalMatched": 1,
            "entries": [{
                "seq": 18,
                "time": "2026-12-22T12:00:00Z",
                "channel": "dev",
                "agent": "author-1",
                "mentions": ["verifier"],
                "refs": [12, 15],
                "tags": ["done"],
                "kind": "post",
                "text": "@verifier [done] 请复核 #12 #15"
            }],
            "channels": [{ "channel": "main", "count": 5, "lastSeq": 10 }, { "channel": "dev", "count": 8, "lastSeq": 18 }]
        }"#;
        let board: SwarmBoardResponse =
            serde_json::from_str(board_json).expect("deserialize board");
        assert_eq!(board.latest_seq, 18);
        assert_eq!(board.entries[0].seq, Some(18));
        assert_eq!(board.entries[0].channel.as_deref(), Some("dev"));
        assert_eq!(board.entries[0].refs, vec![12, 15]);
        assert_eq!(board.entries[0].tags, vec!["done".to_string()]);
        assert_eq!(board.channels[1].effective_name(), "dev");

        // 四态 + away 判定
        let w_work: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"a","status":"working","away":false}"#).unwrap();
        let w_wait: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"b","status":"waiting","away":true,"readOnly":true}"#)
                .unwrap();
        let w_stop: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"c","status":"stopped"}"#).unwrap();
        let w_kill: TeamWorkerInfo =
            serde_json::from_str(r#"{"name":"d","status":"working","killed":true}"#).unwrap();
        assert_eq!(SwarmMemberSeatState::from_worker(&w_work), SwarmMemberSeatState::Working);
        assert_eq!(SwarmMemberSeatState::from_worker(&w_wait), SwarmMemberSeatState::Waiting);
        assert!(w_wait.away && w_wait.read_only);
        assert_eq!(SwarmMemberSeatState::from_worker(&w_stop), SwarmMemberSeatState::Stopped);
        assert_eq!(SwarmMemberSeatState::from_worker(&w_kill), SwarmMemberSeatState::Killed);
    }
}
