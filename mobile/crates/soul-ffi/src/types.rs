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
    /// 账本在界面上的名字（展示名，默认「记忆账本」）。底层文件、门牌 `墨:<行号>`、体检项 id `mo` 不随它变。
    pub ledger_name: String,
    /// 当前供应商能不能用（P2 起）。
    pub llm: LlmReadiness,
    /// 正在跑的回合数（P3 起）。
    pub active_turns: u32,
    /// 待处理的「续跑 / 放弃」数（P3 起）。
    pub pending_resolutions: u32,
    /// 收件箱未读数（P4 起）。
    pub unread_inbox: u32,
}

// —— 能力、续接、收件箱、诊断、心跳、自主（P4）——

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Capability {
    pub id: String,
    pub name: String,
    pub needs: String,
    pub available: bool,
    /// 不可用的原因；可用时为空。
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CapabilityReport {
    pub items: Vec<Capability>,
    pub llm: LlmReadiness,
}

/// App 层探测到的平台事实（引擎自己看不到），Kotlin 在启动和权限变化时报上来。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct PlatformStatus {
    pub notifications_granted: bool,
    pub foreground_service_ok: bool,
    pub periodic_scheduled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ContinuityMode {
    /// 最近主会话的尾部。
    RecentTail,
    Session { session_id: String },
    /// 认识卡（P7，暂不可用）。
    Card,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContinuityArm {
    pub mode: ContinuityMode,
    /// 1–8，0 表示默认 4。
    pub rounds: u32,
    /// 800–4500，0 表示默认 2400。
    pub max_chars: u32,
    /// 0 表示不过期；其余夹到 5–720。
    pub ttl_minutes: u32,
    pub custom_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContinuityStatus {
    pub armed: bool,
    pub mode: Option<String>,
    pub source_summary: Option<String>,
    pub chars: u32,
    pub armed_at: Option<String>,
    pub expires_at: Option<String>,
    pub remaining_sec: Option<u64>,
    /// 装填正文的前 200 字（预览）。
    pub preview: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct InboxFilter {
    /// 带上已读和已回复的。
    pub include_done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum InboxStatus {
    Pending,
    Seen,
    Replied,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InboxItem {
    pub id: String,
    pub at: String,
    pub tier: String,
    pub title: String,
    pub facts: String,
    pub why: String,
    pub status: InboxStatus,
    pub audit_deadline: Option<String>,
    pub overdue: bool,
    /// pass / ask / unchecked / block。
    pub charter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Diagnosis {
    pub check_id: String,
    pub says: String,
    pub means: String,
    pub locations: Vec<String>,
    pub fix: String,
    pub look_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HeartbeatTrigger {
    ColdStart,
    Foreground,
    Periodic,
    AutonomyPeriodic,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct HeartbeatPolicy {
    pub periodic_minutes: u32,
    pub flex_minutes: u32,
    pub autonomy_enabled: bool,
    pub autonomy_periodic_minutes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct QuietHours {
    pub start: u8,
    pub end: u8,
}

// —— 会话管理、首启、导出（P5）——

/// 删除会话的确认：必须把会话 id 原样再给一遍（界面上是「输入会话名确认」之后由 App 填）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeleteConfirm {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OnboardingAnswers {
    /// 填进 `{助手名称}`。
    pub assistant_name: String,
    /// 填进 `{用户称呼}`。
    pub user_call: String,
    /// 账本的展示名；不填（或空串）就叫「记忆账本」。
    pub ledger_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SecretFinding {
    pub location: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ExportReport {
    /// 导出包的路径（缓存目录里，App 用 SAF 复制走后删掉）；被拦下时为空。
    pub path: String,
    pub files: u32,
    pub bytes: u64,
    pub excluded: Vec<String>,
    /// 命中的密钥位置；非空表示导出被中止，一个字节都没写。
    pub blocked: Vec<SecretFinding>,
    /// 包里 `manifest.json` 的 sha256（小写十六进制，FFI 17）；被拦下时为空。
    #[uniffi(default = "")]
    pub manifest_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AutonomySettings {
    pub enabled: bool,
    pub idle_threshold_minutes: u32,
    pub warmup_minutes: u32,
    pub max_runs_per_day: u32,
    pub quiet_hours: Option<QuietHours>,
    pub target_session: Option<String>,
}

// —— 会话与帧（P3）——

/// 会话列表的筛选。`archived = true` 列归档的会话（归档在 P5 落地，之前为空）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct SessionFilter {
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SessionSummary {
    /// `s_` 加 16 位十六进制。
    pub session_id: String,
    /// 这个会话写账本用的身份（规范 UUID）。
    pub actor_uuid: String,
    pub title: Option<String>,
    /// 毫秒时间戳。
    pub created_at: u64,
    pub updated_at: u64,
    /// 帧数（含会话头）。
    pub frames: u64,
    pub archived: bool,
    /// 这个会话的写入者是当前主导（lead）。
    pub is_lead: bool,
    /// 正在跑的回合 id。
    pub active_turn: Option<String>,
    /// 会话级模型（FFI 17 `setSessionModel`）；None 表示跟随全局。
    #[uniffi(default = None)]
    pub model: Option<ModelSelection>,
}

/// 一帧的轻量视图：翻页只读索引和需要的帧，绝不碰图片原文（§5.2）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FrameView {
    pub seq: u64,
    /// 帧类型：`user`、`assistant`、`tool_call`、`tool_result`、`system`、`error`、`event`、`summary`、`session`。
    pub kind: String,
    /// system / summary / event 帧的 `kind`。
    pub sub_kind: Option<String>,
    /// 毫秒时间戳。
    pub t: u64,
    /// 预览文字，最多 4000 字。
    pub text: String,
    pub ptr: Option<String>,
    pub images: u32,
    pub transient: bool,
    /// 工具帧的工具名。
    pub tool_name: Option<String>,
    /// 用户帧是插话纠偏。
    pub steer: bool,
    /// assistant 帧里存的思考内容（FFI 17）；没有就是 None。最多 16000 字，超出截断并以「…」结尾。
    #[uniffi(default = None)]
    pub reasoning: Option<String>,
    /// 回溯以后被跳过的帧（FFI 19）：还在盘上，模型看不见，界面可以画灰。
    #[uniffi(default = false)]
    pub rewound_away: bool,
    /// 回溯控制帧（`kind = "rewind"`）的说明（FFI 19），界面据此画分隔线。
    #[uniffi(default = None)]
    pub rewind: Option<crate::timetravel::RewindMark>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FramePage {
    /// 按 seq 升序。
    pub frames: Vec<FrameView>,
    /// 前面还有更早的帧。
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageInput {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UserInput {
    pub text: String,
    /// P5 之前必须为空。
    pub images: Vec<ImageInput>,
    /// 本回合的步数上限（FFI 17）：0 = 不封顶（安全上限 500），1..=500 照用，大于 500 报 `Invalid(field = maxSteps)`；
    /// None 用换气设置里的 `maxSteps`。
    #[uniffi(default = None)]
    pub max_steps: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FrameImage {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// 上下文统计。没采样到的一律 `None`（界面显示「未采样」，不显示 0）。
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct ContextStats {
    pub body_tokens: Option<u64>,
    pub tail_tokens: Option<u64>,
    pub trimmed_material: Option<u32>,
    pub trimmed_rounds: Option<u32>,
    pub cache_hit_ratio: Option<f64>,
    /// 和上一次请求的公共前缀占比（本地指纹）。
    pub prefix_ratio: Option<f64>,
    /// 六槽位里另外四项的估算（FFI 17）：① persona ② manual ③ index，以及工具表。
    #[uniffi(default = None)]
    pub persona_tokens: Option<u64>,
    #[uniffi(default = None)]
    pub manual_tokens: Option<u64>,
    #[uniffi(default = None)]
    pub index_tokens: Option<u64>,
    #[uniffi(default = None)]
    pub tools_tokens: Option<u64>,
    /// 服务端报的缓存读 / 写 token（最近一步；FFI 17）。没报用量就是 `None`。
    #[uniffi(default = None)]
    pub cache_read_tokens: Option<u64>,
    #[uniffi(default = None)]
    pub cache_write_tokens: Option<u64>,
    /// 前缀缓存断开的原因（FFI 17）：`model-switch`、`tools-changed`、`compact`、`persona-changed`、`manual-changed`、
    /// `index-changed`、`window-slide`、`trimmed`、`turn-fold`。没断开、第一次请求或判断不了都是 `None`。
    #[uniffi(default = None)]
    pub break_reason: Option<String>,
    /// 前缀缓存锁死到第几条消息（FFI 19）：开头的 system 加检查点块。
    #[uniffi(default = None)]
    pub prefix_cache_boundary: Option<u32>,
    /// 最近一次请求里步级遮蔽的工具结果条数、省下的 token（FFI 19，K-02）。
    #[uniffi(default = 0)]
    pub step_masked_results: u32,
    #[uniffi(default = 0)]
    pub step_mask_saved_tokens: u64,
    /// 行为监督（FFI 19，H-01）：最近一个回合的。
    #[uniffi(default = None)]
    pub watchdog: Option<WatchdogVitals>,
}

/// 行为监督的体征（FFI 19 §1.19 C）。
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct WatchdogVitals {
    pub enabled: bool,
    pub nudge_count: u32,
    pub max_nudges: u32,
    pub no_progress_steps: u32,
    /// `error_loop` / `no_progress`。
    pub last_signal: Option<String>,
    pub last_summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum InterruptKind {
    /// 回合中断（进程被杀之类）。
    Interrupted,
    /// 请求发出后结果不明。
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InterruptedTurn {
    pub session_id: String,
    /// 帧里不记回合 id，这里给 `<会话>#<seq>`。
    pub turn_id: String,
    pub kind: InterruptKind,
    pub last_seq: u64,
    /// 毫秒时间戳。
    pub at: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum InterruptAction {
    /// 续跑（仓库的 allow-retry）。
    Resume,
    /// 放弃（仓库的 discarded）。
    Abandon,
}

// —— 供应商与密钥（P2）——

/// 一个供应商的密钥状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KeyState {
    /// 还没存 key。
    Missing,
    /// 存了，并且最近一次核对能解开。
    Stored,
    /// 存了但解不开（换机、恢复出厂、Keystore 被清空）：需要重新输入。
    NeedsReentry,
    /// 本机或局域网服务，免 key。
    NotNeeded,
}

/// 当前供应商能不能用（DESIGN.md §5.4 `LlmReadiness`）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LlmReadiness {
    pub ready: bool,
    pub keyless: bool,
    /// `keystore`、`keyless` 或 `none`。
    pub key_source: String,
    pub provider: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    /// 不能用的原因，比如「还没有填 API Key」「密钥需要重新输入」。
    pub reason: Option<String>,
}

/// 供应商列表里的一项（绝不含密钥原文）。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ProviderView {
    pub id: String,
    pub name: String,
    pub protocol: String,
    /// 手机端已经实现了这个协议（P2 只有 openai）。
    pub protocol_supported: bool,
    pub base_url: String,
    pub default_model: String,
    pub models: Vec<String>,
    pub configured: bool,
    pub keyless: bool,
    pub key_state: KeyState,
    pub active: bool,
    pub preset: bool,
    pub custom: bool,
    pub created_at: u64,
    /// 这个供应商配的温度（FFI 17）；None 表示没配，请求里用 0.7。
    #[uniffi(default = None)]
    pub temperature: Option<f64>,
    /// 配的鉴权写法（FFI 17）：`auto`（按协议默认）/ `bearer` / `x-api-key` / `both` / `api-key` / `query` / `none`。
    #[uniffi(default = "auto")]
    pub auth_style: String,
    /// 供应商级默认窗口（FFI 19 §1.19 F）：这个供应商下没有更具体覆写的模型都用它；None 表示没设。
    #[uniffi(default = None)]
    pub context_window: Option<u64>,
}

/// 保存自定义供应商（预设不能用它改；给预设存 key 用 `set_api_key`）。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ProviderInput {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub model: Option<String>,
    pub models: Option<Vec<String>>,
    /// 明文只在这一次调用里经过，进 Keystore 加密后就丢掉。不填表示不改 key。
    pub api_key: Option<String>,
    /// 温度 0..=2（FFI 17）；不填用 0.7。
    #[uniffi(default = None)]
    pub temperature: Option<f64>,
    /// 鉴权写法（FFI 17）：`auto` / `bearer` / `x-api-key` / `both` / `api-key` / `query` / `none`；不填按协议默认。
    #[uniffi(default = None)]
    pub auth_style: Option<String>,
    /// 供应商级默认窗口（FFI 19 §1.19 F），范围同模型覆写的窗口；不填表示不设（改的时候不填就清掉）。
    #[uniffi(default = None)]
    pub context_window: Option<u64>,
}

/// 选定默认供应商和模型（P2 新增，§5.3 里没有的接口）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ModelSelection {
    pub provider: String,
    pub model: String,
    /// `off` / `low` / `medium` / `high` / `max`；不填表示不发思考参数。
    pub reasoning_effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProbeInput {
    pub protocol: String,
    pub base_url: String,
    /// 这次自带的 key；不填时只有已保存供应商同源才用它存的 key。
    pub api_key: Option<String>,
    pub provider: Option<String>,
}

/// 探测结果。连不上、鉴权没过之类在这里报（ok = false），参数不对才是错误。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProbeResult {
    pub ok: bool,
    pub models: Vec<String>,
    pub endpoint: String,
    pub error: Option<String>,
    pub detail: Option<String>,
    pub hint: Option<String>,
    /// 上游模型列表顺带给了窗口的模型（FFI 19 §1.19 F，来源 Upstream）。探测成功会记下来，之后算窗口时用。
    #[uniffi(default = [])]
    pub context_windows: Vec<ProbedWindow>,
}

/// 探测到的一个模型的上游窗口。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProbedWindow {
    pub model: String,
    pub context_window: u64,
}

/// 「测试连接」成功的结果。失败一律是 `SoulError`（网络失败带 `SendPhase`）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProviderCheck {
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    /// 回复的前 80 个字。
    pub reply_preview: String,
    pub reasoning_chars: u32,
    pub usage: UsageView,
}

/// `shutdown` 的结果（FFI 17）。第二次及以后调用全是零值。
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ShutdownReport {
    /// 关的时候在跑、被取消的回合数（用户回合和自主回合都算）。
    pub cancelled_turns: u32,
    /// 有任务在时限内没收尾、被强行放下：没写完的那一步按「中断」处理，下次打开会出现在待续跑里。
    pub forced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BootstrapReport {
    pub created: Vec<String>,
    pub skipped: Vec<String>,
    pub seeded_rows: Vec<u64>,
    pub seed_error: Option<String>,
    /// 这次打开时换上暂存还原（`arkRestore`）的结果，一句给人看的话：换好了、接着换完了、暂缓、失败已退回（FFI 17）。
    /// 没有待换的还原时为空。
    #[uniffi(default = None)]
    pub restore_note: Option<String>,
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
    /// 记忆同步进来的行：「来自 <电脑名>」（取不到电脑名时是「来自 sync:<实例 ID 前 8 位>」）；其余为 `None`（FFI 15）。
    pub origin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LedgerQuery {
    /// 从这一行之后开始（0 表示从头）。
    pub after_row: u64,
    /// 最多 500。
    pub limit: u32,
    /// 只要这一种类型（FFI 17）。空串或 null 不筛。
    /// 筛选时 `after_row` 仍是账本行号、`limit` 按符合条件的行数算；`LedgerPage.total` 照旧是整本账的行数。
    #[uniffi(default = None)]
    pub entry_type: Option<String>,
    /// 关键字（FFI 17）：不分大小写，匹配正文、感受、引用和写入者。空串或 null 不筛。
    #[uniffi(default = None)]
    pub keyword: Option<String>,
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
    /// 并发批次号（FFI 17）：同一批并发执行的只读工具共用一个非零批次号（每回合内递增）；0 表示单独执行。
    #[uniffi(default = 0)]
    pub batch: u32,
}

/// 主动想起放进包尾的一条旧记忆（FFI 17，`TurnObserver.on_memory_recall`）。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MemoryRecall {
    /// 门牌：`v4log:<会话>#seq=<n>`、`墨:<行>`、`file:soul/<路径>:<行>`。
    pub ptr: String,
    /// 命中处前后截出来，不超过 200 字。
    pub snippet: String,
    pub score: f64,
    /// 检索面，和 `echoSearch` 的命中用同一个枚举。
    pub surface: crate::echo_ffi::EchoSurface,
    /// 记忆同步进来的账本行：「来自 <电脑名>」；别的为 `None`。
    pub origin: Option<String>,
    /// 命中会话帧时：那个会话的 id 和标题（对话页显示线索用）；别的为 `None`。
    pub session_id: Option<String>,
    pub session_title: Option<String>,
    /// 那一条的时间（本地时区 RFC 3339）；书房条目为 `None`。
    pub t: Option<String>,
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
    /// 能不能「本会话允许同类」（FFI 19 E）：交互回合里的 L2 才是 true；L3 要每次人签，不给。
    #[uniffi(default = false)]
    pub session_grantable: bool,
    /// `edit` / `execute`，界面据此写「本会话允许改动」。
    #[uniffi(default = None)]
    pub category: Option<String>,
    /// 为什么要问（FFI 21，dshgo H-08）：这一版只有 `EXEC_DUPLICATE_SUSPECT`（续跑时同工具同参数的写操作上次结果不明）。
    /// 有值时 `session_grantable` 恒为 false。
    #[uniffi(default = None)]
    pub reason_code: Option<String>,
    /// 给人看的说明，内核写好，界面原样显示在审批卡标题下面。
    #[uniffi(default = None)]
    pub reason: Option<String>,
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
    /// 缓存写入（FFI 17）。
    #[uniffi(default = 0)]
    pub cache_write_tokens: u64,
    /// 缓存未命中（FFI 17）：openai / gemini 口径是输入 − 命中（DeepSeek 用它自己报的数），anthropic 口径是未缓存 + 写入。
    #[uniffi(default = 0)]
    pub cache_miss_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ErrorView {
    pub code: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TurnSummary {
    pub turn_id: String,
    pub outcome: TurnOutcome,
    pub steps: u32,
    pub usage: UsageView,
    pub error: Option<ErrorView>,
    pub last_ptr: Option<String>,
    /// 用户回合结束时演化后的情绪（FFI 21 B）；自主、续跑回合为 null。
    #[uniffi(default = None)]
    pub emotion: Option<crate::emotion_ffi::EmotionStateView>,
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
    /// disabled / unknown / idle / autonomous（界面要把 UNKNOWN 和 IDLE 分开显示）。
    pub phase: String,
    /// 目标会话确实收到了这次 followup。
    pub delivered: bool,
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
