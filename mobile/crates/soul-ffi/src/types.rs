//! 跨语言的数据类型（DESIGN.md §5.4）。P0 先定义回调接口要用到的全部类型，避免后续阶段改接口。

// —— 引擎 ——

#[derive(Debug, Clone, uniffi::Record)]
pub struct EngineConfig {
    /// 数据根，Android 上是 `filesDir/agentsoul`。
    pub data_root: String,
    /// 缓存根，Android 上是 `cacheDir/agentsoul`。
    pub cache_dir: String,
    pub app_version: String,
    pub device_model: String,
    pub android_api: u32,
    pub locale: String,
    /// 只有 debug 构建为 true；为 false 时所有 `debug_*` 接口都拒绝执行。
    pub debug_tools: bool,
}

/// 某个槽位当前实际由谁实现（SANDBOX 判据「验身份」）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ComponentIdentity {
    pub slot: String,
    pub implementation: String,
    pub version: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct EngineInfo {
    pub core_version: String,
    pub ffi_api_version: u32,
    pub uniffi_version: String,
    pub git_rev: String,
    pub build_profile: String,
    pub components: Vec<ComponentIdentity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReadOnlyLevel {
    /// 只拒绝写账本（存储不足、账本校验失败）。
    LedgerOnly,
    /// 整体只读（拿不到单写锁）。
    Whole,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadOnlyState {
    pub level: ReadOnlyLevel,
    pub code: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EngineStatus {
    pub read_only: Option<ReadOnlyState>,
    pub ledger_rows: u64,
    pub current_lead: Option<LedgerEntryView>,
    /// 首启向导是否已完成（P5 落地，之前恒为 false）。
    pub onboarding_done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BootstrapReport {
    pub created: Vec<String>,
    pub skipped: Vec<String>,
    pub seeded_rows: Vec<u64>,
    pub seed_error: Option<String>,
}

// —— 账本 ——

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LedgerEntryView {
    pub row_id: u64,
    pub t: String,
    pub entry_type: String,
    pub text: String,
    pub by: String,
    pub actor_session: Option<String>,
    pub ledger_ref: Option<String>,
    pub feel: Option<String>,
    pub by_user: bool,
    pub audience: String,
    pub scene: String,
    pub imported: bool,
    pub legacy_line: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LedgerQuery {
    /// 从这一行之后开始（0 表示从头）。
    pub after_row: u64,
    /// 最多 500。
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LedgerPage {
    pub entries: Vec<LedgerEntryView>,
    pub total: u64,
    pub has_more: bool,
}

/// 界面上写一条账本。通过 UniFFI 进来的调用都算用户本人的操作（§5.1「入口即身份」），
/// 所以 promise 的人签由引擎置位；模型写 promise 走工具注册表和审批票据（P3）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LedgerDraft {
    pub entry_type: String,
    pub text: String,
    pub ledger_ref: Option<String>,
    pub feel: Option<String>,
    /// 写入者身份：规范 UUID（P3 起改为按会话解析出它的 actorSession）。
    pub actor_uuid: String,
    pub audience: Option<String>,
    pub scene: Option<String>,
}

// —— 回合 ——

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TurnState {
    Queued,
    Requesting { step: u32 },
    Streaming { step: u32 },
    RunningTool { step: u32, tool: String },
    WaitingUser { ask_id: String },
    WaitingApproval { request_id: String },
    Finishing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TurnOutcome {
    Completed,
    Cancelled,
    Failed,
    Interrupted,
    Unconfirmed,
    StepLimit,
    LoopFused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TurnOrigin {
    User,
    Resume,
    Autonomy,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TurnBrief {
    pub turn_id: String,
    pub session_id: String,
    pub origin: TurnOrigin,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TextChunk {
    pub seq: u64,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CapabilityLevel {
    L1,
    L2,
    L3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ToolPhase {
    Started,
    Succeeded,
    Failed,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolEvent {
    pub call_id: String,
    pub name: String,
    pub level: CapabilityLevel,
    pub phase: ToolPhase,
    pub args_preview: String,
    pub result_preview: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AskUserRequest {
    pub ask_id: String,
    pub question: String,
    pub options: Vec<String>,
    pub allow_free_text: bool,
    pub ptr: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AskAnswer {
    Choice { index: u32 },
    Text { text: String },
    Dismissed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ApprovalRequest {
    pub request_id: String,
    pub tool: String,
    pub level: CapabilityLevel,
    pub args_preview: String,
    pub scope_hash: String,
    pub expires_in_sec: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ApprovalDecision {
    Approve,
    Deny,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct UsageView {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
    pub reasoning_tokens: u64,
    pub calls: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ErrorView {
    pub code: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TurnSummary {
    pub turn_id: String,
    pub outcome: TurnOutcome,
    pub steps: u32,
    pub usage: UsageView,
    pub error: Option<ErrorView>,
    pub last_ptr: Option<String>,
}

// —— 自检、心跳、提醒 ——

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DoctorMode {
    Fast,
    Deep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CheckStatus {
    Ok,
    Warn,
    Error,
    Pending,
    Info,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct CheckCounts {
    pub ok: u32,
    pub warn: u32,
    pub error: u32,
    pub pending: u32,
    pub info: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CheckItem {
    pub id: String,
    pub label: String,
    pub status: CheckStatus,
    pub detail: String,
    pub evidence: Vec<String>,
    pub deep: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DoctorReport {
    pub at: String,
    pub mode: DoctorMode,
    pub overall: CheckStatus,
    pub counts: CheckCounts,
    pub ms: u64,
    pub checks: Vec<CheckItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StepResult {
    pub step: String,
    pub status: CheckStatus,
    pub ms: u64,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AutonomyOutcome {
    pub acted: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HeartbeatOutcome {
    pub run_id: Option<String>,
    pub ran: bool,
    pub skipped: Option<String>,
    pub resumed: bool,
    pub steps: Vec<StepResult>,
    pub autonomy: Option<AutonomyOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AttentionKind {
    AskUser,
    Approval,
    InboxOverdue,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AttentionItem {
    pub kind: AttentionKind,
    pub turn_id: Option<String>,
    pub session_id: Option<String>,
    pub title: String,
    pub body: String,
}
