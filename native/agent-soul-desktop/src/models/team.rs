// Auto-split domain module from models.rs — team
#![allow(unused_imports, dead_code)]
use super::*;
use super::core::*;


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


pub(super) fn swarm_member_str_field<'a>(member: &'a Option<Value>, key: &str) -> Option<&'a str> {
    member
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|map| map.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}


pub(super) fn swarm_member_name_of(member: &Option<Value>) -> Option<&str> {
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
