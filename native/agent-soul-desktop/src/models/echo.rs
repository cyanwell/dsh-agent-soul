// Auto-split domain module from models.rs — echo
#![allow(unused_imports, dead_code)]
use super::*;
use super::core::*;
use super::team::*;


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
