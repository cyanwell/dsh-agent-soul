//! 回合循环 `AgentLoop`（移植仓库 `src/agent/loop.mjs` 的 `turn()` 主干）。
//!
//! 每一步：取插话纠偏（落成 `steer:true` 的 user 帧）→ 第 1 步收集包尾提供者 → 帧 → 正文 → 六槽位拼装与预算 →
//! 调 LLM（包尾随请求走，永不落盘）→ 落 assistant 帧 → 有工具调用就过守卫、执行、按调用顺序落结果 → 死循环守卫。
//! 没有工具调用、也没有迟到的纠偏，回合结束。
//!
//! 与仓库一致：默认 120 步（0 表示不限，安全上限 500）；同参重复 4 次提醒、6 次熔断；只读工具同批并发；
//! 中止时有半截输出就先落 assistant 帧，再落 `turn-aborted` 事件。
//! 手机端：请求发出后结果不明（[`LlmFailure::Unconfirmed`]）落 `code = UNCONFIRMED` 的 error 帧，回合结束，**不重试**。
//!
//! 2.5.0 起：装配前把过往回合的工具结果折成「摘要 + 门牌」（[`super::fold`]）；流式推理过换气过程熔断
//! （[`super::guard`]），判到复读就掐断请求、落 `huanqi-break` 事件、按设置压缩一次，回合以 `LoopFused` 结束。
//! 回合配置可热更新（[`AgentLoop::set_config`]），每个回合开头取一次快照。
//!
//! FFI 17：
//! - 插话不丢（H-04）：回合以步数上限、熔断、失败、结果不明结束时，剩下的插话落成 `steer:true` 的 user 帧留在会话里
//!   （[`TurnIo::drain_steers`] 原子地取走并关门），下一回合自然进上下文；取消照旧丢弃；
//! - 换气停滞检测（H-14，[`super::stall`]）：连续停滞到阈值以 `LoopFused` 中断，落 `huanqi-stall` 事件；
//!   要自然结束时这一步仍停滞判「废轮」，提示经包尾进下一步、自动再走一步（每回合最多 1 次），落 `huanqi-stall-retry` 事件；
//! - 主动想起（R-27，[`super::recall`]）：用户回合第 1 步按这句话查 2-gram 索引，够格就把一条旧记忆带门牌放进包尾的
//!   hmm-chain 段，整轮冻结（同电脑端 `frozenProactiveMemoryBlock`），并经 [`TurnIo::memory_recall`] 告诉界面；
//! - 长会话按索引读（S-03 / K-20）：每一步按索引偏移读活跃窗口（从最后一个压缩检查点起，至多 [`CONTEXT_MAX_FRAMES`] 帧），
//!   图片只原样读最新一条带图的 user 帧；
//! - 六槽位与缓存遥测：[`ContextSample`] 多了 persona / manual / index / tools 的估算、服务端缓存读写和前缀断开的原因；
//! - 设置里的 `budgetRatio`、`checkpointModelFill`、`checkpointKeepRelational` 接进预算与回合内压缩。

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use futures_util::FutureExt;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::backend::BackendFiller;
use super::exec_journal;
use super::backend::{LlmBackend, LlmDelta, LlmFailure, LlmRequest, LlmUsage, ToolCallReq};
use super::budget::{MIN_BUDGET, SlotInputs, assemble};
use super::context::{
    Fingerprint, canonical_json, drop_orphan_tool_results, estimate_tokens, frames_to_dialog_with, prefix_break_at, prefix_fingerprint, prefix_match,
    select_active_window, sha256_hex,
};
use super::fold::{TOOL_LOG_READ, TOOL_LOG_READ_MANUAL_NOTE, folded_arg_guard, project_turn_fold_stats};
use super::guard::{GuardVerdict, ProcessGuard};
use super::io::{ApprovalAsk, ApprovalReply, Phase, REASON_EXEC_DUPLICATE_SUSPECT, REASON_EXEC_DUPLICATE_SUSPECT_TEXT, ToolNote, ToolPhase, TurnIo};
use super::recall::{self, Recaller};
use super::runtime_tail::{TailSection, js_trim};
use super::stall::{StallDetector, StallVerdict};
use super::tail::{NoteSink, StepSections, TailProvider, TailQuery, collect_sections};
use super::turn::{self, Resolution};
use super::watchdog::{ToolObservation, Watchdog, WatchdogConfig, WatchdogStats, WatchdogVerdict};
use super::window::{DEFAULT_MAX_OUTPUT, DEFAULT_WINDOW, Watermarks, effective_budget_with};
use crate::capability::{Level, Origin, TicketGate, Verdict, scope_hash};
use crate::permission::{ActionCategory, PermissionMode, evaluate_mode};
use crate::compact::{CompactOptions, TokenCalibrator, compact_session, compact_session_rules, is_context_overflow};
use crate::session::store::ImagePolicy;
use crate::session::{Frame, FrameType, IndexLine, SessionStore, frame::now_ms};
use crate::tools::{ToolCtx, ToolEnv, ToolOutput, ToolRegistry, args_preview};

pub const DEFAULT_MAX_STEPS: u32 = 120;
pub const HARD_SAFETY_CAP: u32 = 500;
pub const DEFAULT_REPEAT_LIMIT: u32 = 4;
/// 审批弹窗的有效期（同票据默认 60 秒）。
pub const APPROVAL_EXPIRES_SEC: u32 = 60;
/// 判中断、定锚时读的尾部帧数（S-03）。组上下文不再用它截断，见 [`CONTEXT_MAX_FRAMES`]。
pub const CONTEXT_TAIL_FRAMES: usize = 160;
/// 组上下文时活跃窗口（从最后一个压缩检查点起）最多读多少帧（K-20）。
/// 电脑端 v4.1 去掉了固定 160 帧的硬滑窗（`fetchLimit` 不再截断活跃历史，否则前缀每回合都滑）；
/// 手机照做，但留一道内存保险：活跃窗口超过这么多帧（长期不换气）时才退回按对齐起点截断。
pub const CONTEXT_MAX_FRAMES: usize = 1200;
/// 截断时起点按多少帧对齐：起点每长这么多帧才往后挪一次，中间各步的正文前缀不变，前缀缓存不至于每一步都断。
pub const CONTEXT_TAIL_ALIGN: u64 = 40;
/// 废轮（要自然结束时这一步仍停滞）每回合最多自动补走几次，防止死循环。
pub const STALL_RETRY_MAX: u32 = 1;

/// 水位压缩的防空压门槛（电脑端 v2.6.1 `context-manager.mjs` / `loop.mjs`，数值照抄）。
/// 只管回合里的水位压缩；换模型缩窗、超长自愈、手动换气都不受它约束。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AntiEmptyCompaction {
    /// ① 要压掉的那一段至少这么多 token（`DEFAULT_MIN_COMPACT_TOKENS` 2000；预算 < 16000 时取预算的 30% 和 2000 的较小值）。
    pub min_compact: u64,
    /// ② 提交前算出的净省至少这么多 token（`DEFAULT_MIN_SAVED_TOKENS` 1000；预算 < 16000 时取预算的 15% 和 1000 的较小值）。
    pub min_net_saving: u64,
    /// ③ 历史至少这么多 token 才触发：min(预算×45%, max(4000, 预算×15%))。
    pub min_history: u64,
}

impl AntiEmptyCompaction {
    /// ④ 同一回合两次水位压缩至少隔几步……
    pub const MIN_STEP_GAP: u32 = 3;
    /// ……或者这期间历史至少又涨了这么多 token。
    pub const REGROW_TOKENS: u64 = 8000;

    pub fn for_budget(budget: u64) -> Self {
        let tiny = budget > 0 && budget < 16_000;
        Self {
            min_compact: if tiny { 2000.min(budget * 30 / 100) } else { 2000 },
            min_net_saving: if tiny { 1000.min(budget * 15 / 100) } else { 1000 },
            min_history: (budget * 45 / 100).min(4000.max(budget * 15 / 100)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoopConfig {
    /// 0 表示不限（只受安全上限约束）。
    pub max_steps: u32,
    pub hard_safety_cap: u32,
    /// 0 关闭死循环守卫。
    pub repeat_limit: u32,
    pub parallel_readonly: bool,
    /// 上下文上限（电脑端 `context.maxTokens`）。后端报得出当前模型时，每一步的预算是
    /// `min(这个上限, 按模型窗口算的预算)`，见 [`effective_budget_with`]；报不出就直接用它（为 0 时按默认窗口算）。
    pub max_tokens: u64,
    /// 回合开始时消费既视感续接装填。
    pub continuity: bool,
    /// 水位到了自动压缩、上下文超长 400 自愈（FFI 10）。
    pub auto_compact: bool,
    /// 压缩时原样保留的热尾帧数（电脑端 `context.keepTailFrames`）。
    pub keep_tail_frames: usize,
    /// 自动压缩的水位线（电脑端 `context.compactWatermarkRatio`，不做 clamp）。
    pub compact_watermark: f64,
    /// 水位自动压缩与过程熔断后压缩的比例（电脑端 `context.compactRatio`）。超长 400 自愈固定 0.65，不用它。
    pub compact_ratio: f64,
    /// 过往回合的工具结果折成「摘要 + 门牌」（电脑端 `prefixCacheMode: 'turn-fold'`）。
    pub turn_fold: bool,
    /// 换气过程熔断：流式推理复读时掐断请求（电脑端 `huanqi.processGuard`）。
    pub process_guard: bool,
    /// 三档水位线（回合本身不用，给 FFI 的水位与设置读写）。
    pub watermarks: Watermarks,
    /// 每一步预算的窗口比例：窗口 × 它 − 输出预留 − 安全余量（电脑端 `context.budgetRatio`，FFI 17）。
    pub budget_ratio: f64,
    /// 回合内自动压缩时让模型提炼检查点（电脑端 `context.checkpointModelFill`，FFI 17）。
    pub checkpoint_model_fill: bool,
    /// 检查点保留陪伴 / 情绪事件（电脑端 `context.checkpointKeepRelational`，FFI 17）。
    pub checkpoint_keep_relational: bool,
    /// 换气停滞检测（电脑端 HuanqiDetector，FFI 17）。
    pub stall: StallConfig,
    /// 主动想起（电脑端 HMM 主动联想的 2-gram 降级版，FFI 17）。
    pub recall: RecallConfig,
    /// 行为监督：模糊错误循环、无进展，轻推加冷却（电脑端 watchdog.mjs，差距清单 H-01）。
    pub watchdog: WatchdogConfig,
    /// 没单独设过档位的会话用这一档（H-02，见 [`crate::permission`]）。
    pub permission_mode: PermissionMode,
}

/// 换气停滞检测的参数（UI-CONTRACT §1.17 B）。
#[derive(Debug, Clone, PartialEq)]
pub struct StallConfig {
    pub enabled: bool,
    /// 连续停滞几次就中断回合。
    pub threshold: u32,
    /// 推理复述上一步材料的 4-gram 包含度阈值。
    pub containment_min: f64,
}

impl Default for StallConfig {
    fn default() -> Self {
        Self { enabled: true, threshold: 3, containment_min: 0.85 }
    }
}

/// 主动想起的参数（UI-CONTRACT §1.17 B）。
#[derive(Debug, Clone, PartialEq)]
pub struct RecallConfig {
    pub enabled: bool,
    /// 最好的一条分数够这个才放进包尾。
    pub min_score: f64,
    /// 话题连续停留几轮才放。
    pub dwell_turns: u32,
    /// 同一条记忆放过以后，几轮之内不再放。
    pub cooldown_turns: u32,
}

impl Default for RecallConfig {
    fn default() -> Self {
        Self { enabled: true, min_score: 0.60, dwell_turns: 2, cooldown_turns: 4 }
    }
}

impl Default for LoopConfig {
    fn default() -> Self {
        Self {
            max_steps: DEFAULT_MAX_STEPS,
            hard_safety_cap: HARD_SAFETY_CAP,
            repeat_limit: DEFAULT_REPEAT_LIMIT,
            parallel_readonly: true,
            max_tokens: super::budget::DEFAULT_MAX_TOKENS,
            continuity: true,
            auto_compact: true,
            keep_tail_frames: 12,
            compact_watermark: 0.72,
            compact_ratio: 0.5,
            turn_fold: true,
            process_guard: true,
            watermarks: Watermarks::default(),
            // 电脑端 v2.6.1 起 0.90（以前 0.80）；老配置的迁移在 soul-ffi harness.rs
            budget_ratio: crate::agent::window::BUDGET_RATIO,
            checkpoint_model_fill: true,
            checkpoint_keep_relational: true,
            stall: StallConfig::default(),
            recall: RecallConfig::default(),
            watchdog: WatchdogConfig::default(),
            permission_mode: crate::permission::DEFAULT_MOBILE_MODE,
        }
    }
}

/// 本进程里的回合统计（原子计数，只在内存里）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoopStats {
    /// 回合中自动压缩成功的次数（水位 / 换模型 / 超长 400）。
    pub auto_compactions: u64,
    /// 换气过程熔断的次数。
    pub guard_breaks: u64,
    /// 换气停滞检测中断回合的次数（FFI 17，给 `VitalsView.stallBreaks`）。
    pub stall_breaks: u64,
    /// 主动想起放进包尾的次数（FFI 17，给 `VitalsView.recallPushes`）。
    pub recall_pushes: u64,
}

/// 系统提示里稳定的部分（① persona、③ index）。② manual 由工具表生成。
#[derive(Debug, Clone, Default)]
pub struct SystemPrompt {
    pub persona: String,
    pub index: String,
}

#[derive(Debug, Clone)]
pub struct TurnInput {
    pub session_id: String,
    /// 本轮的用户消息；续跑时为 `None`。
    pub user_text: Option<String>,
    /// `[{mediaType, data}]`，照仓库原样存进 user 帧。
    pub images: Vec<Value>,
    pub origin: Origin,
    /// 调用方的「本轮运行时上下文」（进包尾，不参与裁剪）。
    pub runtime_context: Option<String>,
    /// 取消算不算「放弃」：用户主动取消算（不再弹续跑）；自主回合到截止时间被停下不算，记为中断。
    pub cancel_is_abandon: bool,
    /// 本回合的步数上限，覆盖设置里的 `max_steps`（0 = 不封顶，安全上限照旧）；None 用设置值（FFI 17）。
    pub max_steps: Option<u32>,
}

impl TurnInput {
    pub fn user(session_id: &str, text: &str) -> Self {
        Self {
            session_id: session_id.into(),
            user_text: Some(text.into()),
            images: vec![],
            origin: Origin::User,
            runtime_context: None,
            cancel_is_abandon: true,
            max_steps: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Cancelled,
    Failed { code: String, detail: String },
    /// 请求发出后结果不明：不重试，交给用户。
    Unconfirmed { detail: String },
    StepLimit,
    LoopFused { reason: String },
}

/// 一次请求的上下文统计（给 `ContextStats`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContextSample {
    pub body_tokens: u64,
    pub tail_tokens: u64,
    pub trimmed_material: u32,
    pub trimmed_rounds: u32,
    /// 和上一次请求的公共前缀占上一次的比例（本地指纹）。第一次请求没有。
    pub prefix_ratio: Option<f64>,
    /// 服务端报的缓存命中（cached / prompt）；没报用量就没有。
    pub cache_hit_ratio: Option<f64>,
    /// 这一步实际用的预算（按当前模型窗口算过）。
    pub budget_tokens: u64,
    /// 六槽位里正文、包尾以外的几项（FFI 17）：① persona ② manual ③ index 的估算（同电脑端 `sixSlotBreakdown`，
    /// UTF-16 长度 / 2.2），以及工具表（规范化 JSON）的估算。
    pub persona_tokens: u64,
    pub manual_tokens: u64,
    pub index_tokens: u64,
    pub tools_tokens: u64,
    /// 服务端报的缓存读 / 写 token（这一步）；没报用量就没有。
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    /// 和上一次请求相比，正文前缀断开的原因（能可靠判断的才给）：`model-switch`（换了供应商 / 模型 / 思考挡位）、
    /// `tools-changed`、`compact`（换了压缩检查点）、`persona-changed` / `manual-changed` / `index-changed`、
    /// `window-slide`（长会话尾读的起点往后挪了）、`trimmed`（预算裁掉的老轮数变了）、`turn-fold`（新回合把上一回合的工具结果折叠了）。
    /// 没断开、第一次请求、判断不了都是 `None`。
    pub break_reason: Option<String>,
    /// 前缀缓存锁死到第几条消息（FFI 19）：开头的 system，加上历史开头的检查点块（K-01 以后是 user 消息）。
    pub prefix_cache_boundary: Option<u32>,
    /// 这一次请求里步级遮蔽了几条工具结果、省了多少 token（K-02，FFI 19）。
    pub step_masked_results: u32,
    pub step_mask_saved_tokens: u64,
    /// 包尾里 FocusState 那一段的估算（K-04；算在 `tail_tokens` 里）。
    pub focus_tokens: u64,
}

/// 前缀缓存锁死区有几条消息：开头的 system，加上紧跟的检查点（老格式的 system，或 K-01 以后以标签开头的 user）。
fn prefix_cache_boundary(messages: &[Value]) -> u32 {
    let mut n = messages.iter().take_while(|m| m["role"] == "system").count();
    if let Some(m) = messages.get(n)
        && m["role"] == "user"
    {
        let text = m["content"].as_str().or_else(|| m["content"][0]["text"].as_str()).unwrap_or("");
        if text.starts_with(super::context::CHECKPOINT_CONTEXT_TAG) {
            n += 1;
        }
    }
    n as u32
}

/// 某个会话上一次请求的前缀记录（只在内存里）：指纹，加上判断前缀为什么断开要用的几样。
#[derive(Debug, Clone)]
struct PrefixMemo {
    fp: Fingerprint,
    profile_key: String,
    persona: String,
    manual: String,
    index: String,
    /// 活跃窗口开头的压缩检查点。
    checkpoint_seq: Option<u64>,
    /// 尾读的起点（没截断时为 None）。
    tail_start: Option<u64>,
    /// 本回合的锚点 user 帧。
    anchor: Option<u64>,
    dropped_turns: usize,
}

/// 前缀断开的原因，见 [`ContextSample::break_reason`]。换了模型一律算断（服务端的前缀缓存按模型分开，
/// 正文一字不差也用不上）；别的情况前缀完整保留时为 None。
fn prefix_break_reason(prev: &PrefixMemo, cur: &PrefixMemo, turn_fold: bool) -> Option<&'static str> {
    if prev.profile_key != cur.profile_key {
        return Some("model-switch");
    }
    let (_, role) = prefix_break_at(&prev.fp, &cur.fp)?;
    if prev.fp.tools_hash != cur.fp.tools_hash {
        Some("tools-changed")
    } else if prev.checkpoint_seq != cur.checkpoint_seq {
        Some("compact")
    } else if prev.persona != cur.persona {
        Some("persona-changed")
    } else if prev.manual != cur.manual {
        Some("manual-changed")
    } else if prev.index != cur.index {
        Some("index-changed")
    } else if prev.tail_start != cur.tail_start {
        Some("window-slide")
    } else if prev.dropped_turns != cur.dropped_turns {
        Some("trimmed")
    } else if turn_fold && prev.anchor != cur.anchor && role == "tool" {
        // 新回合开头，上一回合的工具结果被折成「摘要 + 门牌」：唯一会改写过往工具结果的投影
        Some("turn-fold")
    } else {
        None
    }
}

/// 从索引末尾挑出这一步要读的帧（S-03）。`tail` 是索引的最后至多 `n` 行。返回挑中的行和尾读起点（没截断时为 None）。
/// - 整个会话都在 `n` 帧以内：全要；
/// - 超出时起点按 `align` 帧对齐（向后取整），读 (n − align, n] 帧：起点每长 `align` 帧才挪一次，中间各步的正文前缀不变；
/// - 本回合的锚点 user 帧落在范围外（一个回合就超过了尾读范围）时钉在最前，占掉一个名额，总数仍不超过 `n`：
///   模型不会看不到这一轮要做什么。电脑端没有这一条（它直接丢）。
fn pick_context_lines(tail: Vec<IndexLine>, anchor: Option<&IndexLine>, n: usize, align: u64) -> (Vec<IndexLine>, Option<u64>) {
    let n = n.max(2);
    let truncated = tail.len() >= n && tail.first().is_some_and(|l| l.seq > 0);
    let Some(last) = tail.last().map(|l| l.seq).filter(|_| truncated) else { return (tail, None) };
    let align = align.max(1);
    let start_for = |room: usize| (last + 1).saturating_sub(room as u64).div_ceil(align) * align;
    let mut start = start_for(n);
    let pin = anchor.filter(|a| a.seq < start).cloned();
    if pin.is_some() {
        start = start_for(n - 1);
    }
    let mut out: Vec<IndexLine> = pin.into_iter().collect();
    out.extend(tail.into_iter().filter(|l| l.seq >= start));
    (out, Some(start))
}

#[derive(Debug, Clone)]
pub struct TurnResult {
    pub outcome: Outcome,
    pub steps: u32,
    pub usage: LlmUsage,
    pub calls: u32,
    pub last_text: String,
    pub sample: Option<ContextSample>,
}

pub struct AgentLoop {
    pub sessions: Arc<SessionStore>,
    pub llm: Arc<dyn LlmBackend>,
    pub tools: Arc<ToolRegistry>,
    pub env: Arc<ToolEnv>,
    pub providers: Vec<Arc<dyn TailProvider>>,
    pub tickets: Arc<Mutex<TicketGate>>,
    /// 首启做完、SELF 重装配之后要换掉 persona，所以可以改；每个回合开头取一次快照，回合中途不变。
    prompt: RwLock<SystemPrompt>,
    /// 回合配置，可热更新（[`AgentLoop::set_config`]）；每个回合开头取一次快照，回合中途不变。
    config: RwLock<LoopConfig>,
    /// 每个会话上一次请求的前缀记录（只在内存里）。
    prefixes: Mutex<HashMap<String, PrefixMemo>>,
    /// 估算的 EMA 校准器（只在内存里，同电脑端每个 loop 一份）。
    calibrator: Mutex<TokenCalibrator>,
    /// 主动想起的话题驻留与冷却（只在内存里，按会话）。
    recaller: Recaller,
    auto_compactions: AtomicU64,
    guard_breaks: AtomicU64,
    stall_breaks: AtomicU64,
    recall_pushes: AtomicU64,
    /// 情绪状态（K-21）：引擎里一份，整体只读时只在内存里演化。
    emotion: Mutex<crate::emotion::State>,
    /// 会话的权限档位（H-02）：只在内存里，持久化归调用方（FFI 开会话时设回来）。没设过的用 `LoopConfig::permission_mode`。
    perm_modes: Mutex<HashMap<String, PermissionMode>>,
    /// 「本会话允许同类」（H-02）：只在内存里；换档、清空或重开引擎就没了。
    perm_grants: Mutex<HashMap<String, HashSet<ActionCategory>>>,
    /// 每个会话最近一个回合的行为监督数字（H-01 体征；只在内存里）。
    watchdog_last: Mutex<HashMap<String, WatchdogStats>>,
}

/// 怎么取排队的插话。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SteerTake {
    /// 每步开头：取走。
    Take,
    /// 回合要自然收尾：取走，一条都没有就关门（[`TurnIo::close_steers`]）。
    Close,
    /// 回合以非取消的方式结束：取走全部并关门（[`TurnIo::drain_steers`]，H-04）。
    Drain,
}

/// 仓库的基础行为协议（② manual）。
pub const MANUAL_BASE: &str = "你是一个持续存在的 agent。你拥有长期会话记忆，每一步都会被记录。需要调用工具时直接调用；不需要时直接用中文回答。";

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn short_hash(s: &str) -> String {
    sha256_hex(s)[..16].to_string()
}

fn call_signature(calls: &[ToolCallReq]) -> String {
    calls.iter().map(|c| format!("{}:{}", c.name, short_hash(&canonical_json(&c.args)))).collect::<Vec<_>>().join("|")
}

fn result_signature(outs: &[ToolOutput]) -> String {
    short_hash(&outs.iter().map(|o| format!("{}:{}", if o.ok { 1 } else { 0 }, o.content)).collect::<Vec<_>>().join("\u{1}"))
}

struct Acc {
    steps: u32,
    usage: LlmUsage,
    calls: u32,
    last_text: String,
    sample: Option<ContextSample>,
}

impl AgentLoop {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sessions: Arc<SessionStore>,
        llm: Arc<dyn LlmBackend>,
        tools: Arc<ToolRegistry>,
        env: Arc<ToolEnv>,
        providers: Vec<Arc<dyn TailProvider>>,
        tickets: Arc<Mutex<TicketGate>>,
        prompt: SystemPrompt,
        config: LoopConfig,
    ) -> Self {
        Self {
            sessions,
            llm,
            tools,
            providers,
            tickets,
            prompt: RwLock::new(prompt),
            config: RwLock::new(config),
            prefixes: Mutex::new(HashMap::new()),
            calibrator: Mutex::new(TokenCalibrator::new()),
            recaller: Recaller::new(),
            auto_compactions: AtomicU64::new(0),
            guard_breaks: AtomicU64::new(0),
            stall_breaks: AtomicU64::new(0),
            recall_pushes: AtomicU64::new(0),
            perm_modes: Mutex::new(HashMap::new()),
            perm_grants: Mutex::new(HashMap::new()),
            watchdog_last: Mutex::new(HashMap::new()),
            emotion: Mutex::new(crate::emotion::load(&env.paths)),
            env,
        }
    }

    /// 当前情绪（K-21），按时间衰减到此刻。
    pub fn emotion_state(&self) -> crate::emotion::State {
        self.emotion.lock().unwrap_or_else(|p| p.into_inner()).decayed(crate::session::frame::now_ms())
    }

    /// 换气质预设（K-21）；不认识的代码返回 false。整体只读时只改内存。
    pub fn set_emotion_preset(&self, code: &str) -> bool {
        if crate::emotion::preset(code).is_none() {
            return false;
        }
        let mut e = self.emotion.lock().unwrap_or_else(|p| p.into_inner());
        e.preset = code.to_string();
        self.save_emotion(&e);
        true
    }

    /// 情绪进提示词的开关（K-21，默认开）。整体只读时只改内存。
    pub fn set_emotion_inject(&self, enabled: bool) {
        let mut e = self.emotion.lock().unwrap_or_else(|p| p.into_inner());
        e.inject = enabled;
        self.save_emotion(&e);
    }

    /// 情绪的后台余韵（Echo Tick，MORPH Affect V4）：心跳时调，把衰减落实到状态里。
    pub fn emotion_echo_tick(&self) {
        let mut e = self.emotion.lock().unwrap_or_else(|p| p.into_inner());
        if e.echo_tick(crate::session::frame::now_ms()) {
            self.save_emotion(&e);
        }
    }

    /// 公开场景标志（Safe-Projection）：打开时 Desire 置 0、对外的 Affection 降级。手机本机默认关（私密受控场景）。
    pub fn set_emotion_public_scene(&self, public: bool) {
        let mut e = self.emotion.lock().unwrap_or_else(|p| p.into_inner());
        e.public_scene = public;
        if public {
            e.desire = 0.0;
        }
        self.save_emotion(&e);
    }

    fn save_emotion(&self, e: &crate::emotion::State) {
        if !self.env.whole_read_only {
            // 尽力而为：写不进去不影响回合
            let _ = crate::emotion::save(&self.env.paths, e);
        }
    }

    /// 这个会话最近一个回合的行为监督数字（回合开始时清零，每个工具步更新；没跑过回合是 `None`）。
    pub fn watchdog_stats(&self, sid: &str) -> Option<WatchdogStats> {
        self.watchdog_last.lock().unwrap_or_else(|p| p.into_inner()).get(sid).cloned()
    }

    fn record_watchdog(&self, sid: &str, w: &Watchdog) {
        self.watchdog_last.lock().unwrap_or_else(|p| p.into_inner()).insert(sid.to_string(), w.stats());
    }

    /// 会话当前的权限档位（没单独设过就是配置里的默认档）。
    pub fn permission_mode(&self, sid: &str) -> PermissionMode {
        let explicit = self.perm_modes.lock().unwrap_or_else(|p| p.into_inner()).get(sid).copied();
        explicit.unwrap_or_else(|| self.config().permission_mode)
    }

    /// 会话有没有单独设过档位。
    pub fn permission_mode_explicit(&self, sid: &str) -> Option<PermissionMode> {
        self.perm_modes.lock().unwrap_or_else(|p| p.into_inner()).get(sid).copied()
    }

    /// 设会话的档位；`None` 表示回到默认档。档位一变，「本会话允许同类」清空（同类许可是在旧档位下给的）。
    /// 下一次工具调用就生效（回合中途换档也一样）。
    pub fn set_permission_mode(&self, sid: &str, mode: Option<PermissionMode>) {
        let mut modes = self.perm_modes.lock().unwrap_or_else(|p| p.into_inner());
        let before = modes.get(sid).copied();
        match mode {
            Some(m) => modes.insert(sid.to_string(), m),
            None => modes.remove(sid),
        };
        if before != mode {
            self.perm_grants.lock().unwrap_or_else(|p| p.into_inner()).remove(sid);
        }
    }

    /// 这个会话「本会话允许同类」过的类别。
    pub fn session_grants(&self, sid: &str) -> Vec<ActionCategory> {
        let g = self.perm_grants.lock().unwrap_or_else(|p| p.into_inner());
        let mut v: Vec<ActionCategory> = g.get(sid).map(|s| s.iter().copied().collect()).unwrap_or_default();
        v.sort_by_key(|c| c.as_str());
        v
    }

    /// 清掉这个会话的同类许可（界面上的「收回」）。
    pub fn clear_session_grants(&self, sid: &str) {
        self.perm_grants.lock().unwrap_or_else(|p| p.into_inner()).remove(sid);
    }

    /// 当前回合配置的快照。
    pub fn config(&self) -> LoopConfig {
        self.config.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// 换掉回合配置：下一个回合生效，正在跑的回合不受影响（它在开头取过快照）。
    pub fn set_config(&self, c: LoopConfig) {
        *self.config.write().unwrap_or_else(|p| p.into_inner()) = c;
    }

    /// 本进程里的回合统计。
    pub fn stats(&self) -> LoopStats {
        LoopStats {
            auto_compactions: self.auto_compactions.load(Ordering::Relaxed),
            guard_breaks: self.guard_breaks.load(Ordering::Relaxed),
            stall_breaks: self.stall_breaks.load(Ordering::Relaxed),
            recall_pushes: self.recall_pushes.load(Ordering::Relaxed),
        }
    }

    fn calibrator(&self) -> std::sync::MutexGuard<'_, TokenCalibrator> {
        self.calibrator.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// 这个模型（`StepProfile.key`）在本进程里有没有用真实 usage 校准过；校准过就给出当前因子。
    pub fn calibration(&self, profile_key: &str) -> Option<f64> {
        let key = if profile_key.is_empty() { "default" } else { profile_key };
        let c = self.calibrator();
        (c.samples(key) > 0).then(|| c.factor(key))
    }

    /// 回合里的自动压缩（水位 / 换模型 / 超长 400）：两段式，模型填写失败就退回规则版。压缩不了就当没发生。
    async fn auto_compact(&self, sid: &str, opts: &CompactOptions, cancel: &CancellationToken) -> bool {
        let filler = BackendFiller(self.llm.as_ref());
        // 用户停止回合时放弃这次压缩（只会停在等模型填写的地方；落盘是同步的一段，不会写到一半）
        let work = compact_session(&self.sessions, sid, opts, Some(&filler), now_ms());
        let r = tokio::select! {
            r = work => r,
            _ = cancel.cancelled() => return false,
        };
        match r {
            Ok(o) => {
                if o.compacted {
                    self.auto_compactions.fetch_add(1, Ordering::Relaxed);
                }
                o.compacted
            }
            Err(e) => {
                tracing::warn!("自动压缩失败（回合继续）：{e}");
                false
            }
        }
    }

    /// 当前的系统提示（① persona、③ index）。
    pub fn prompt(&self) -> SystemPrompt {
        self.prompt.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// 换掉 ① persona（首启做完、SELF 重装配、改了账本名之后）。正在跑的回合不受影响：它在开头取过快照。
    pub fn set_persona(&self, persona: String) {
        self.prompt.write().unwrap_or_else(|p| p.into_inner()).persona = persona;
    }

    /// ② manual：基础协议 + 字典序工具清单（随工具集慢变）；注册了 `tool_log_read` 时再附折叠回查协议
    /// （同电脑端 loop.mjs:615-618）。
    pub fn manual(&self) -> String {
        let names = self.tools.names();
        let base = if names.is_empty() { format!("{MANUAL_BASE}\n\n当前没有注册任何工具。") } else { format!("{MANUAL_BASE}\n\n可用工具：{}", names.join("、")) };
        if self.tools.get(TOOL_LOG_READ).is_some() { format!("{base}\n\n{TOOL_LOG_READ_MANUAL_NOTE}") } else { base }
    }

    /// 换气过程熔断（电脑端 loop.mjs:1793-1863）：有半截输出先落 assistant 帧，再落 `huanqi-break` 事件；
    /// 开着自动压缩（且不是整体只读）就用规则版原地压一次，隔离复读段；回合以 `LoopFused` 结束。
    /// 这一步里到的插话落在事件之前（H-04）。
    #[allow(clippy::too_many_arguments)]
    fn huanqi_break(
        &self,
        sid: &str,
        acc: Acc,
        step: u32,
        v: &GuardVerdict,
        text: &str,
        reasoning: &str,
        cfg: &LoopConfig,
        io: &dyn TurnIo,
        cancel: &CancellationToken,
    ) -> TurnResult {
        self.guard_breaks.fetch_add(1, Ordering::Relaxed);
        if !text.is_empty() || !reasoning.is_empty() {
            let mut f = json!({"text": text});
            if !reasoning.is_empty() {
                f["reasoning"] = json!(reasoning);
            }
            let _ = self.append(sid, FrameType::Assistant, f);
        }
        self.keep_leftover_steers(sid, io, cancel);
        // 电脑端这里读的是 `d.tailSpan` / `d.repeatRatio`，判定里却叫 winChars / windowRepeat，落盘恒为 0；手机端写真实值
        let _ = self.append(
            sid,
            FrameType::Event,
            json!({"kind": "huanqi-break", "step": step, "reason": v.reason, "chars": v.chars, "tailSpan": v.win_chars, "repeatRatio": v.window_repeat}),
        );
        let mut compacted = false;
        if cfg.auto_compact && !self.env.whole_read_only {
            let opts = CompactOptions {
                reason: "huanqi-break".into(),
                keep_tail_frames: cfg.keep_tail_frames.min(8),
                ratio: cfg.compact_ratio,
                force: true,
                keep_relational: cfg.checkpoint_keep_relational,
                ..Default::default()
            };
            // 自愈压缩失败绝不掩盖熔断本身
            match compact_session_rules(&self.sessions, sid, &opts, now_ms()) {
                Ok(o) => compacted = o.compacted,
                Err(e) => tracing::warn!("过程熔断后的压缩失败：{e}"),
            }
        }
        let tail = if compacted { "，并已压缩上下文隔离复读段" } else { "" };
        self.finish(acc, Outcome::LoopFused { reason: format!("换气过程熔断：推理在原地复读（{}），已掐断本次请求{tail}。", v.reason) })
    }

    /// 换气停滞中断（电脑端 loop.mjs:2146-2159 的 `breakTurn`）：连续停滞到阈值，这一步的工具调用不再执行，
    /// 落 `huanqi-stall` 事件，回合以 `LoopFused` 结束。电脑端落的是 error 帧；手机端用事件帧，和过程熔断一致。
    #[allow(clippy::too_many_arguments)]
    fn stall_break(&self, sid: &str, acc: Acc, step: u32, v: &StallVerdict, threshold: u32, io: &dyn TurnIo, cancel: &CancellationToken) -> TurnResult {
        self.stall_breaks.fetch_add(1, Ordering::Relaxed);
        self.keep_leftover_steers(sid, io, cancel);
        let (code, label) = v.reason.map(|r| (r.as_str(), r.label())).unwrap_or(("no-output", "没有产出"));
        let reason = format!("换气停滞：连续 {} 次没有产出（{label}），已中断回合。", v.consecutive);
        let _ = self.append(
            sid,
            FrameType::Event,
            json!({"kind": "huanqi-stall", "step": step, "reason": code, "consecutive": v.consecutive, "threshold": threshold, "message": reason}),
        );
        self.finish(acc, Outcome::LoopFused { reason })
    }

    /// 本轮时空与运行态：回合开始时算一次，整轮冻结。也给系统提示预览用（FFI 17 `systemPromptPreview`）。
    pub fn runtime_state(&self, sid: &str, origin: Origin) -> String {
        use chrono::Datelike;
        let now = chrono::Local::now();
        let wd = ["一", "二", "三", "四", "五", "六", "日"][now.weekday().num_days_from_monday() as usize];
        let who = match origin {
            Origin::User => "用户发起",
            Origin::Resume => "用户选择续跑",
            Origin::Autonomy => "自主回合",
        };
        let ro = if self.env.whole_read_only { "\n只读：整体只读（写操作一律拒绝）" } else { "" };
        format!("===== 此刻 =====\n现在：{}（星期{wd}）\n会话：{sid}（{who}）{ro}", now.format("%Y-%m-%d %H:%M:%S %:z"))
    }

    fn append(&self, sid: &str, kind: FrameType, fields: Value) -> Result<Frame, String> {
        self.sessions.append(sid, kind, obj(fields)).map_err(|e| format!("写会话帧失败：{e}"))
    }

    fn finish(&self, acc: Acc, outcome: Outcome) -> TurnResult {
        TurnResult { outcome, steps: acc.steps, usage: acc.usage, calls: acc.calls, last_text: acc.last_text, sample: acc.sample }
    }

    /// 中止：落 `turn-aborted` 事件；用户主动取消算「放弃」，顺手落处理记录，免得又弹「续跑 / 放弃」。
    /// 自主回合到截止时间被停下（`abandon = false`）不落处理记录，留给用户选续跑或放弃。
    fn aborted_with(&self, sid: &str, acc: Acc, stage: &str, abandon: bool) -> TurnResult {
        let reason = if abandon { "cancelled" } else { "deadline" };
        let _ = self.append(sid, FrameType::Event, json!({"kind": "turn-aborted", "step": acc.steps, "stage": stage, "reason": reason}));
        if abandon
            && let Ok(frames) = self.recent_frames(sid)
            && let Some(p) = turn::detect(&frames)
        {
            let _ = self.sessions.append(sid, FrameType::System, turn::resolution_fields(&p, Resolution::Abandon, "cancel"));
        }
        self.finish(acc, Outcome::Cancelled)
    }

    /// 把排队的插话纠偏落成一条 user 帧（`steer: true`），返回条数。回合已取消就不取。
    fn apply_steers(&self, sid: &str, io: &dyn TurnIo, cancel: &CancellationToken) -> usize {
        self.apply_steers_with(sid, io, cancel, SteerTake::Take)
    }

    /// `Close`：回合要收尾了——用 [`TurnIo::close_steers`] 原子地「取走或关门」：
    /// 取到了就照常落帧、再走一步；没取到，之后的 `steer` 会被明确拒绝（不会 Ok 了又丢掉）。
    /// `Drain`：回合以非取消的方式结束，见 [`Self::keep_leftover_steers`]。
    fn apply_steers_with(&self, sid: &str, io: &dyn TurnIo, cancel: &CancellationToken, how: SteerTake) -> usize {
        if cancel.is_cancelled() {
            return 0;
        }
        let taken = match how {
            SteerTake::Take => io.take_steers(),
            SteerTake::Close => io.close_steers(),
            SteerTake::Drain => io.drain_steers(),
        };
        let texts: Vec<String> = taken.into_iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        if texts.is_empty() {
            return 0;
        }
        match self.append(sid, FrameType::User, json!({"text": texts.join("\n"), "steer": true})) {
            Ok(_) => texts.len(),
            Err(e) => {
                tracing::warn!("插话纠偏落盘失败：{e}");
                0
            }
        }
    }

    /// H-04 插话不丢：回合以步数上限、熔断、失败、结果不明结束时，把剩下的插话（`steer()` 当时已经返回 Ok）
    /// 落成和正常插话一样的 `steer:true` user 帧，留在会话里，下一回合自然进上下文；同时关门，之后的插话明确报错。
    /// 取消的回合照旧丢弃（同电脑端）。在落结束标记（事件帧、error 帧）之前调用，结束标记仍是最后一帧；
    /// 回合循环外层再兜底调一次（幂等）。
    fn keep_leftover_steers(&self, sid: &str, io: &dyn TurnIo, cancel: &CancellationToken) {
        let n = self.apply_steers_with(sid, io, cancel, SteerTake::Drain);
        if n > 0 {
            tracing::info!("回合结束时还有 {n} 条插话没进回合：已落成插话帧，留给下一回合");
        }
    }

    /// FocusState（K-04）：按活跃窗口最近 60 帧和会话待办做一次确定性同步，有变化就写回 `focus.json`（整体只读不写），
    /// 返回包尾里那一段的正文（没东西可说时为 None）。任何读写失败都不影响回合。
    fn focus_section(&self, sid: &str, frames: &[Frame]) -> Option<String> {
        let dir = self.sessions.dir(sid).ok()?;
        let window = select_active_window(frames);
        let recent = &window[window.len().saturating_sub(super::focus::RECENT_FRAMES)..];
        let todos: Vec<Value> = std::fs::read(dir.join(crate::tools::todo::TODO_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["todos"].as_array().cloned())
            .unwrap_or_default();
        let prev = super::focus::load(&dir, sid);
        let state = super::focus::sync(prev.clone(), sid, recent, &todos, &crate::clock::now_local_iso());
        let changed = {
            let strip = |s: &super::focus::FocusState| super::focus::FocusState { updated_at: None, ..s.clone() };
            strip(&state) != strip(&prev)
        };
        if changed && !self.env.whole_read_only && super::focus::worth_saving(&state) {
            let _ = super::focus::save(&dir, &state);
        }
        let latest = Self::latest_user(frames).1;
        let prior = recent.iter().filter(|f| f.kind == "user").count() > 1 || window.first().is_some_and(|f| f.kind == "summary");
        super::focus::render(&state, &latest, prior)
    }

    fn latest_user(frames: &[Frame]) -> (Option<u64>, String) {
        frames.iter().rev().find(|f| f.is(FrameType::User)).map(|f| (Some(f.seq), f.text().to_string())).unwrap_or((None, String::new()))
    }

    /// 判中断用的末尾几帧（S-03：只读尾部，图片只留占位）。
    fn recent_frames(&self, sid: &str) -> io::Result<Vec<Frame>> {
        self.sessions.load_tail(sid, CONTEXT_TAIL_FRAMES, ImagePolicy::Stub)
    }

    /// 回合开头定锚：最新一条 user 帧的索引行。先在尾读范围里找；找不到而且会话比尾读范围长（续跑时上一回合特别长）
    /// 再翻整份索引——只读索引，不读帧文件。
    fn anchor_line(&self, sid: &str) -> io::Result<Option<IndexLine>> {
        // 回溯过（FFI 19）就只在活跃视图里找
        let tail = crate::session::timetravel::visible_tail_lines(&self.sessions, sid, CONTEXT_TAIL_FRAMES)?;
        if let Some(l) = tail.iter().rev().find(|l| l.kind == "user") {
            return Ok(Some(l.clone()));
        }
        if tail.len() < CONTEXT_TAIL_FRAMES || tail.first().is_some_and(|l| l.seq == 0) {
            return Ok(None);
        }
        let rw = crate::session::timetravel::current(&self.sessions, sid);
        Ok(self.sessions.index(sid)?.into_iter().rev().find(|l| l.kind == "user" && crate::session::timetravel::is_visible(rw.as_ref(), l.seq)))
    }

    /// 这一步的上下文帧：按索引偏移读活跃窗口（从最后一个压缩检查点起，K-20，同电脑端 v4.1），不再先截 160 帧；
    /// 图片只原样读最新一条带图的 user 帧（S-03）。活跃窗口超过 [`CONTEXT_MAX_FRAMES`] 时才截断（起点对齐、锚点钉住，见
    /// [`pick_context_lines`]），截断了就去掉调用在范围外的工具结果。返回帧和截断起点（没截断为 None）。
    fn context_frames(&self, sid: &str, anchor: Option<&IndexLine>) -> io::Result<(Vec<Frame>, Option<u64>)> {
        // 回溯过（FFI 19 时间旅行）就只取活跃视图里的帧；被跳过的那段在盘上，模型看不见
        let epoch = crate::session::timetravel::active_epoch_lines(&self.sessions, sid)?;
        let (lines, tail_start) = if epoch.len() <= CONTEXT_MAX_FRAMES {
            (epoch, None)
        } else {
            let k = epoch.len() - CONTEXT_MAX_FRAMES;
            pick_context_lines(epoch[k..].to_vec(), anchor, CONTEXT_MAX_FRAMES, CONTEXT_TAIL_ALIGN)
        };
        let mut frames = self.sessions.read_frames(sid, &lines, ImagePolicy::LatestUser)?;
        if tail_start.is_some() {
            drop_orphan_tool_results(&mut frames);
        }
        Ok((frames, tail_start))
    }

    /// 跑一个回合。永不 panic 到调用方：工具里的 panic 被拦下记为失败。
    pub async fn run(&self, input: TurnInput, io: &dyn TurnIo, cancel: &CancellationToken) -> TurnResult {
        let sid = input.session_id.clone();
        let r = self.run_inner(input, io, cancel).await;
        // H-04 兜底：各结束路径在落结束标记之前已经取过；这里再取一次（比如读写会话失败那几条路），幂等
        if !matches!(r.outcome, Outcome::Completed | Outcome::Cancelled) {
            self.keep_leftover_steers(&sid, io, cancel);
        }
        r
    }

    async fn run_inner(&self, input: TurnInput, io: &dyn TurnIo, cancel: &CancellationToken) -> TurnResult {
        let sid = input.session_id.as_str();
        let abandon = input.cancel_is_abandon;
        // 系统提示与回合配置在回合开头取一次：回合中途换 persona / 改设置不会让同一回合变来变去
        let prompt = self.prompt();
        let mut cfg = self.config();
        if let Some(n) = input.max_steps {
            // 本回合的步数上限（「继续执行 +80 步」、对话页切 ∞）只影响这一个回合
            cfg.max_steps = n;
        }
        let mut acc = Acc { steps: 0, usage: LlmUsage::default(), calls: 0, last_text: String::new(), sample: None };
        if !self.sessions.exists(sid) {
            return self.finish(acc, Outcome::Failed { code: "NOT_FOUND".into(), detail: format!("没有这个会话：{sid}") });
        }
        if let Some(text) = &input.user_text {
            // 有待处理的中断时用户直接发了新消息：算放弃（照样不重发），悬空的工具调用补上失败结果
            if let Err(e) = self.resolve_as(sid, Resolution::Abandon, "new-message") {
                return self.finish(acc, Outcome::Failed { code: "STORE_WRITE_FAILED".into(), detail: e });
            }
            let mut f = json!({"text": text});
            if !input.images.is_empty() {
                f["images"] = Value::Array(input.images.clone());
            }
            if let Err(e) = self.append(sid, FrameType::User, f) {
                return self.finish(acc, Outcome::Failed { code: "STORE_WRITE_FAILED".into(), detail: e });
            }
        }
        // 既视感续接：进入步循环之前消费装填（先写帧并刷盘，再清装填）；整体只读时跳过
        if cfg.continuity
            && !self.env.whole_read_only
            && let Err(e) = crate::continuity::consume(&self.env.paths, &self.sessions, sid, chrono::Local::now())
        {
            tracing::warn!("续接注入失败（不影响回合）：{e}");
        }
        // 锚点：本回合开头那条 user 帧（续跑时是最新的一条 user）。只看索引，不整读帧文件（S-03）
        let anchor_line = match self.anchor_line(sid) {
            Ok(a) => a,
            Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
        };
        let anchor = anchor_line.as_ref().map(|l| l.seq);
        let runtime_state = self.runtime_state(sid, input.origin);
        let unlimited = cfg.max_steps == 0;
        let step_cap = if unlimited { cfg.hard_safety_cap.max(1) } else { cfg.max_steps };
        let notes = NoteSink::default();
        let manual = self.manual();
        let specs = self.tools.specs();
        // 六槽位里 ①②③ 的估算（回合内不变）与前缀记录用的摘要
        let (persona_tokens, manual_tokens, index_tokens) =
            (estimate_tokens(js_trim(&prompt.persona)), estimate_tokens(js_trim(&manual)), estimate_tokens(js_trim(&prompt.index)));
        let (persona_hash, manual_hash, index_hash) = (short_hash(&prompt.persona), short_hash(&manual), short_hash(&prompt.index));
        // 编译清单（K-05）里记的系统前缀哈希
        let system_prefix_hash = short_hash(&format!("{persona_hash}{manual_hash}{index_hash}"));
        // 换气停滞检测：每个回合一个判定器（关掉就完全不起作用）
        let mut stall = cfg.stall.enabled.then(|| StallDetector::new(&cfg.stall));
        let mut stall_retries = 0u32;
        // 主动想起：第 1 步定下，整轮冻结在包尾的 hmm-chain 段
        let mut recall_block: Option<String> = None;
        // 情绪（K-21，按 MORPH Affect V4 对齐）：
        // - 普通用户回合：用用户这句话按规则词表生成六维冲击 ΔS 并演化状态，再分级注入（L0 心境侧写每轮都带、L1 冲激强时给应对姿态、
        //   L2 表达门控），只给自然语言、严禁裸数值；电脑端普通对话不注入，这里是使用者的决定；
        // - 自主回合对应电脑端的主动搭话：挑一种情绪（同电脑端），侧写 + 这次的姿态。
        // 都是瞬态：只拼进这一轮请求的包尾（不落帧、不进历史和索引），整轮各步一样，不进 system（保住前缀缓存）；
        // 合计 ≤ 200 token，带护栏一句，开关关着就不放。
        let emotion_cue: Option<String> = {
            let now = crate::session::frame::now_ms();
            let mut e = self.emotion.lock().unwrap_or_else(|p| p.into_inner());
            match input.origin {
                Origin::User => {
                    // 久别重逢：距上一个用户回合（上次演化）至少 12 小时
                    let reunion = e.updated_at_ms != 0 && now.saturating_sub(e.updated_at_ms) >= crate::emotion::REUNION_GAP_MS;
                    if let Some(t) = input.user_text.as_deref().filter(|t| crate::echo::content_class::classify(t) == crate::echo::content_class::TextClass::Dialogue)
                        && e.observe_turn(t, "", now)
                    {
                        self.save_emotion(&e);
                    }
                    // 分级注入（MORPH Affect V4）：L0 侧写每轮都带，L1 / L2 按冲激和门控；瞬态，只在这一轮的包尾里
                    crate::emotion::conversation_cue(&e.decayed(now), reunion)
                }
                Origin::Autonomy => {
                    // 抽样用的随机数取自当下的毫秒（不需要密码学随机）
                    let roll = (now % 10_007) as f64 / 10_007.0;
                    let pick = e.pick_for_autonomy(roll);
                    e.record_emitted(crate::emotion::AUTONOMY_RULE_KEY, pick.emotion, now);
                    self.save_emotion(&e);
                    crate::emotion::autonomy_cue(&e, &pick)
                }
                Origin::Resume => None,
            }
        };
        // 并发工具的批次号（每回合内从 1 递增）
        let mut tool_batches = 0u32;
        let mut near_limit_notified = false;
        let mut late_steers = 0usize;
        let (mut last_call_sig, mut last_res_sig): (Option<String>, Option<String>) = (None, None);
        let mut repeat_streak = 0u32;
        let mut repeat_warned_for: Option<String> = None;
        let mut pending_repeat_hint: Option<String> = None;
        // 行为监督（H-01）：一个回合一份
        let mut watchdog = Watchdog::new(&cfg.watchdog);
        self.record_watchdog(sid, &watchdog);
        let mut pending_watchdog_hint: Option<String> = None;
        // 轮内思考回传：工具调用 id → 那一步的思考原文。只在本回合内存里；换了模型或挡位就清空。
        let mut turn_thinking: HashMap<String, Value> = HashMap::new();
        let mut thinking_key = String::new();
        // 上一步的预算：本步变小（中途换了窗口更小的模型）且估算已经超过它，就算「换模型缩窗」，强制压缩
        let mut prev_step_budget: Option<u64> = None;
        // 防空压④：本回合上一次水位压缩在第几步、当时历史有多少 token
        let mut last_watermark_compact: Option<(u32, u64)> = None;

        while acc.steps < step_cap {
            if cancel.is_cancelled() {
                return self.aborted_with(sid, acc, "before-step", abandon);
            }
            acc.steps += 1;
            let step = acc.steps;
            let steer_count = late_steers + self.apply_steers(sid, io, cancel);
            late_steers = 0;

            let (frames, tail_start) = match self.context_frames(sid, anchor_line.as_ref()) {
                Ok(f) => f,
                Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
            };
            // 编译清单（K-05 / FFI 20）记这一步发请求时会话的最后一帧
            let step_last_seq = frames.last().map(|f| f.seq);
            // 包尾提供者：只在第 1 步收集，只进第 1 步的包尾
            let providers = if step == 1 && !self.providers.is_empty() {
                let q = TailQuery { session_id: sid.to_string(), latest_user_text: Self::latest_user(&frames).1 };
                tokio::select! {
                    s = collect_sections(&self.providers, &q) => s,
                    _ = cancel.cancelled() => return self.aborted_with(sid, acc, "before-llm", abandon),
                }
            } else {
                Vec::new()
            };
            // 主动想起（R-27）：只在用户回合的第 1 步观察；放进包尾的那一段整轮冻结（同电脑端 frozenProactiveMemoryBlock）
            if step == 1
                && input.origin == Origin::User
                && cfg.recall.enabled
                && let Some(text) = input.user_text.as_deref()
            {
                // 把自己排除掉：用户这句话刚写进帧，检索会把它自己查出来。当前会话里 seq 不小于下面三者最小值的帧都不算——
                // 本回合的锚点（本回合的帧）、活跃窗口的起点（还在模型上下文里的帧）、最近 40 帧
                let next_seq = frames.last().map(|f| f.seq + 1).unwrap_or(0);
                let window_start = select_active_window(&frames).first().map(|f| f.seq);
                let exclude_from =
                    [anchor, window_start, Some(next_seq.saturating_sub(recall::EXCLUDE_RECENT_FRAMES))].into_iter().flatten().min().unwrap_or(0);
                if let Some(pick) = self.recaller.observe(&cfg.recall, &self.env, sid, text, exclude_from) {
                    self.recall_pushes.fetch_add(1, Ordering::Relaxed);
                    io.memory_recall(pick.note());
                    recall_block = Some(pick.tail_text());
                } else if let Some(tip) = self.recaller.take_advisory(sid) {
                    // 元认知盲区自检（K-14，同电脑端 formatReflexTailSection）：这一轮想不起来、而且这个主题之前就弃权过，提醒别编
                    recall_block = Some(format!("[ECHO L1 认知盲区自检] {tip}"));
                }
                if cancel.is_cancelled() {
                    return self.aborted_with(sid, acc, "before-llm", abandon);
                }
            }

            let mut alerts = Vec::new();
            if !unlimited && step_cap > 3 && !near_limit_notified && step_cap - step == 3 {
                near_limit_notified = true;
                alerts.push("===== 步数近限提醒 =====\n当前回合还剩 3 步，如任务未完可先整理阶段成果，用户可一键继续执行。".to_string());
            }
            if let Some(h) = pending_repeat_hint.take() {
                alerts.push(format!("===== 执行策略提醒 =====\n{h}"));
            }
            if let Some(h) = pending_watchdog_hint.take() {
                alerts.push(format!("===== 行为监督提醒 =====\n{h}"));
            }

            // 当前模型：每一步重取（回合中途换了模型，下一步就按新窗口算）
            let profile = self.llm.step_profile();
            let budget = match &profile {
                Some(p) => effective_budget_with(p.context_window, p.max_output, cfg.max_tokens, cfg.budget_ratio),
                // 报不出当前模型：有上限就用上限；上限填 0（只按窗口算）时按默认窗口算
                None if cfg.max_tokens > 0 => cfg.max_tokens,
                None => effective_budget_with(DEFAULT_WINDOW, DEFAULT_MAX_OUTPUT, 0, cfg.budget_ratio),
            }
            .max(MIN_BUDGET);
            let profile_key = profile.as_ref().map(|p| p.key.clone()).unwrap_or_default();
            if !thinking_key.is_empty() && profile_key != thinking_key {
                turn_thinking.clear();
                thinking_key.clear();
            }
            // 校准器按「供应商 + 模型 + 挡位」分开记（电脑端按模型名；挡位不同输入 token 一样，多分一层不影响结果）
            let calib_key = if profile_key.is_empty() { "default".to_string() } else { profile_key.clone() };
            let protocol = profile.as_ref().map(|p| p.protocol.clone()).unwrap_or_else(|| "openai".into());
            let window_tokens = profile.as_ref().map(|p| p.context_window).unwrap_or(DEFAULT_WINDOW);
            // FocusState（K-04）：每一步同步一次，放在包尾最前面
            let focus_text = self.focus_section(sid, &frames);
            let focus_tokens = focus_text.as_deref().map(|t| super::context::estimate_tokens(&format!("===== {} =====\n{t}", super::focus::TITLE))).unwrap_or(0);
            let fixed_sections = StepSections {
                focus: focus_text,
                emotion: emotion_cue.clone(),
                hmm_chain: recall_block.clone(),
                questions: None,
                providers,
                runtime_context: input.runtime_context.clone(),
                notes: notes.take(),
                steer_count,
            }
            .into_sections();
            let alerts_text = alerts.join("\n\n");
            let can_auto_compact = cfg.auto_compact && !self.env.whole_read_only;
            let (mut frames, mut tail_start) = (frames, tail_start);
            let mut watermark_tried = false;
            let mut overflow_retried = false;

            // 一步之内最多两次重来：水位到了先压缩再装配；服务商回「上下文超长」时压缩后只重发一次
            let (reply, partial_reasoning, raw_estimate) = 'attempt: loop {
                // turn-fold：过往回合的工具结果折成「摘要 + 门牌」，当前回合原文（超巨型照样截断）；纯内存投影
                let (window, mask_stats) = project_turn_fold_stats(&select_active_window(&frames), sid, anchor, cfg.turn_fold);
                let (history, _) = frames_to_dialog_with(&window, anchor, (!turn_thinking.is_empty()).then_some(&turn_thinking));
                let assembled = assemble(SlotInputs {
                    persona: prompt.persona.clone(),
                    manual: manual.clone(),
                    index: prompt.index.clone(),
                    history,
                    runtime_state: runtime_state.clone(),
                    alerts: alerts_text.clone(),
                    fixed_sections: fixed_sections.clone(),
                    max_tokens: budget,
                    min_history_turns: 1,
                    ..Default::default()
                });
                // 水位口径同电脑端：装配后的「/2.2」估算（正文 + 包尾），经真实 usage 校准后除以本步预算
                let raw_estimate = assembled.body_tokens + assembled.tail_tokens;

                // —— 水位自动压缩（电脑端 loop.mjs:1595-1625）——
                if can_auto_compact && !watermark_tried {
                    watermark_tried = true;
                    let calibrated = self.calibrator().refine_estimate(&calib_key, sid, raw_estimate, now_ms());
                    let shrunk = prev_step_budget.is_some_and(|p| budget < p) && calibrated >= budget;
                    // 防空压（电脑端 v2.6.1，只管水位压缩；换模型缩窗照旧强压）：
                    // ③ 历史本身太少不压——水位多半是固定前缀或热尾里的工具原文撑起来的，压了也省不下；
                    // ④ 同一回合两次水位压缩至少隔 3 步，除非这期间历史又涨了 8000 以上
                    let history_tokens: u64 = window.iter().map(crate::compact::frame_tokens).sum();
                    let guard = AntiEmptyCompaction::for_budget(budget);
                    let watermark_ok = calibrated as f64 / budget as f64 >= cfg.compact_watermark
                        && history_tokens >= guard.min_history
                        && last_watermark_compact.is_none_or(|(at_step, at_history)| {
                            step.saturating_sub(at_step) >= AntiEmptyCompaction::MIN_STEP_GAP
                                || history_tokens.saturating_sub(at_history) >= AntiEmptyCompaction::REGROW_TOKENS
                        });
                    if (watermark_ok || shrunk) && window.len() > cfg.keep_tail_frames {
                        let opts = CompactOptions {
                            reason: if shrunk { "model-switch" } else { "watermark" }.into(),
                            keep_tail_frames: cfg.keep_tail_frames,
                            ratio: cfg.compact_ratio,
                            max_frames: 400,
                            force: shrunk,
                            timeline_token_budget: timeline_budget(window_tokens),
                            keep_relational: cfg.checkpoint_keep_relational,
                            model_fill: cfg.checkpoint_model_fill,
                            // ①② 只给水位压缩
                            min_compact_tokens: if shrunk { 0 } else { guard.min_compact },
                            min_net_saving: if shrunk { 0 } else { guard.min_net_saving },
                            ..Default::default()
                        };
                        if self.auto_compact(sid, &opts, cancel).await {
                            turn_thinking.clear();
                            thinking_key.clear();
                            (frames, tail_start) = match self.context_frames(sid, anchor_line.as_ref()) {
                                Ok(f) => f,
                                Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
                            };
                            // 冷却从压完这一刻算，历史的基数是压完以后的（同电脑端 lastAutoCompactStep / lastAutoCompactHistoryTokens）
                            if !shrunk {
                                let post: u64 = select_active_window(&frames).iter().map(crate::compact::frame_tokens).sum();
                                last_watermark_compact = Some((step, post));
                            }
                            continue 'attempt;
                        }
                    }
                }

                // 前缀指纹（只算正文 + 工具表）与断开的原因
                let memo = PrefixMemo {
                    fp: prefix_fingerprint(&assembled.messages, &specs),
                    profile_key: profile_key.clone(),
                    persona: persona_hash.clone(),
                    manual: manual_hash.clone(),
                    index: index_hash.clone(),
                    checkpoint_seq: window.first().filter(|f| f.kind == "summary" && f.sub_kind() != Some("dejavu-continuity")).map(|f| f.seq),
                    tail_start,
                    anchor,
                    dropped_turns: assembled.dropped_turns,
                };
                let tools_tokens = memo.fp.tools_tokens;
                let (prefix_ratio, break_reason) = {
                    let mut memos = self.prefixes.lock().unwrap_or_else(|p| p.into_inner());
                    let r = memos.get(sid).map(|prev| (prefix_match(&prev.fp, &memo.fp).1, prefix_break_reason(prev, &memo, cfg.turn_fold)));
                    memos.insert(sid.to_string(), memo);
                    (r.map(|x| x.0), r.and_then(|x| x.1).map(str::to_string))
                };
                acc.sample = Some(ContextSample {
                    body_tokens: assembled.body_tokens,
                    tail_tokens: assembled.tail_tokens,
                    trimmed_material: assembled.dropped_materials.len() as u32,
                    trimmed_rounds: assembled.dropped_turns as u32,
                    prefix_ratio,
                    cache_hit_ratio: None,
                    budget_tokens: budget,
                    persona_tokens,
                    manual_tokens,
                    index_tokens,
                    tools_tokens,
                    cache_read_tokens: None,
                    cache_write_tokens: None,
                    break_reason,
                    prefix_cache_boundary: Some(prefix_cache_boundary(&assembled.messages)),
                    step_masked_results: mask_stats.masked,
                    step_mask_saved_tokens: mask_stats.saved_tokens,
                    focus_tokens,
                });

                if cancel.is_cancelled() {
                    return self.aborted_with(sid, acc, "before-llm", abandon);
                }
                io.phase(Phase::Requesting { step });
                let req = LlmRequest { messages: assembled.messages, tools: specs.clone(), tail: assembled.tail.map(|t| t.text) };
                let mut partial_text = String::new();
                let mut partial_reasoning = String::new();
                // 换气过程熔断（电脑端 loop.mjs:1692-1718）：每次请求一个；判到复读就取消这次请求（子令牌，不影响整个回合的取消）
                let mut guard = cfg.process_guard.then(ProcessGuard::default);
                let mut broke: Option<GuardVerdict> = None;
                let req_cancel = cancel.child_token();
                let result = {
                    let mut streaming = false;
                    let mut on_delta = |d: LlmDelta| {
                        if broke.is_some() {
                            return;
                        }
                        if !streaming {
                            streaming = true;
                            io.phase(Phase::Streaming { step });
                        }
                        match d {
                            LlmDelta::Text(t) => {
                                partial_text.push_str(&t);
                                io.text(&t);
                            }
                            LlmDelta::Reasoning(r) => {
                                partial_reasoning.push_str(&r);
                                io.reasoning(&r);
                                if let Some(v) = guard.as_mut().and_then(|g| g.push(&r)).filter(|v| v.should_break) {
                                    broke = Some(v);
                                    req_cancel.cancel();
                                }
                            }
                        }
                    };
                    tokio::select! {
                        r = self.llm.chat(&req, &mut on_delta, &req_cancel) => r,
                        _ = req_cancel.cancelled() => Err(LlmFailure::Cancelled),
                    }
                };
                // 流正常结束：对推理尾巴补判一次（push 只在满 200 字符时判）
                if broke.is_none()
                    && result.is_ok()
                    && let Some(v) = guard.as_mut().and_then(ProcessGuard::finalize).filter(|v| v.should_break)
                {
                    broke = Some(v);
                }
                if let Some(v) = broke.filter(|_| !cancel.is_cancelled()) {
                    return self.huanqi_break(sid, acc, step, &v, &partial_text, &partial_reasoning, &cfg, io, cancel);
                }

                match result {
                    Err(_) if cancel.is_cancelled() => {
                        if !partial_text.is_empty() || !partial_reasoning.is_empty() {
                            let mut f = json!({"text": partial_text});
                            if !partial_reasoning.is_empty() {
                                f["reasoning"] = json!(partial_reasoning);
                            }
                            let _ = self.append(sid, FrameType::Assistant, f);
                        }
                        return self.aborted_with(sid, acc, "during-llm", abandon);
                    }
                    Err(LlmFailure::Cancelled) => return self.aborted_with(sid, acc, "during-llm", abandon),
                    Err(LlmFailure::Unconfirmed { detail }) => {
                        // 插话落在 error 帧之前：会话末尾仍是「发出后结果不明」，续跑 / 放弃的提示照旧
                        self.keep_leftover_steers(sid, io, cancel);
                        let _ = self.append(sid, FrameType::Error, json!({"message": detail, "code": turn::UNCONFIRMED_CODE, "phase": "after-send"}));
                        return self.finish(acc, Outcome::Unconfirmed { detail });
                    }
                    Err(LlmFailure::Failed { code, detail }) => {
                        // —— 上下文超长 400 自愈（电脑端 loop.mjs:1720-1780）：强制压缩一次，只重发一次 ——
                        if can_auto_compact && !overflow_retried && is_overflow_failure(&code, &detail, &protocol) {
                            overflow_retried = true;
                            let opts = CompactOptions {
                                reason: "overflow-400".into(),
                                keep_tail_frames: cfg.keep_tail_frames.clamp(2, 6),
                                ratio: 0.65,
                                max_frames: 400,
                                force: true,
                                timeline_token_budget: timeline_budget(window_tokens),
                                keep_relational: cfg.checkpoint_keep_relational,
                                model_fill: cfg.checkpoint_model_fill,
                                ..Default::default()
                            };
                            if self.auto_compact(sid, &opts, cancel).await {
                                turn_thinking.clear();
                                thinking_key.clear();
                                (frames, tail_start) = match self.context_frames(sid, anchor_line.as_ref()) {
                                    Ok(f) => f,
                                    Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
                                };
                                continue 'attempt;
                            }
                        }
                        // 插话落在 error 帧之前：普通失败不会因为多了一条插话就变成「待续跑」
                        self.keep_leftover_steers(sid, io, cancel);
                        let _ = self.append(sid, FrameType::Error, json!({"message": detail, "code": code}));
                        return self.finish(acc, Outcome::Failed { code, detail });
                    }
                    Ok(r) => break 'attempt (r, partial_reasoning, raw_estimate),
                }
            };
            prev_step_budget = Some(budget);
            acc.calls += 1;
            if let Some(u) = reply.usage
                && u.prompt_tokens > 0
            {
                // 用真实 usage 校准估算（电脑端 loop.mjs:1891-1900）
                self.calibrator().observe(&calib_key, sid, raw_estimate, u.prompt_tokens, now_ms());
            }
            if let Some(u) = reply.usage {
                acc.usage.prompt_tokens += u.prompt_tokens;
                acc.usage.completion_tokens += u.completion_tokens;
                acc.usage.cached_tokens += u.cached_tokens;
                acc.usage.reasoning_tokens += u.reasoning_tokens;
                acc.usage.cache_write_tokens += u.cache_write_tokens;
                acc.usage.cache_miss_tokens += u.cache_miss_tokens;
                if let Some(s) = acc.sample.as_mut() {
                    s.cache_read_tokens = Some(u.cached_tokens);
                    s.cache_write_tokens = Some(u.cache_write_tokens);
                    if u.prompt_tokens > 0 {
                        s.cache_hit_ratio = Some(u.cached_tokens as f64 / u.prompt_tokens as f64);
                    }
                }
            }
            // 上下文编译清单（K-05）：零正文，每一步一行；整体只读不写
            if !self.env.whole_read_only
                && let Some(s) = acc.sample.as_ref()
                && let Ok(dir) = self.sessions.dir(sid)
            {
                let m = super::manifest::StepManifest {
                    session_id: sid,
                    step,
                    anchor_seq: anchor,
                    last_seq: step_last_seq,
                    profile_key: &profile_key,
                    protocol: &protocol,
                    sample: s,
                    usage: reply.usage.as_ref(),
                    system_prefix_hash: &system_prefix_hash,
                    at: crate::clock::now_local_iso(),
                    manifest_id: format!("mf_{}_{step}", now_ms()),
                };
                // 尽力而为：诊断遥测写不进去（盘满之类）不影响回合
                let _ = super::manifest::append(&dir, &super::manifest::record(&m));
            }
            io.usage(acc.usage, acc.calls);

            let reasoning = if reply.reasoning.is_empty() { partial_reasoning } else { reply.reasoning.clone() };
            if cancel.is_cancelled() {
                if !reply.text.is_empty() || !reasoning.is_empty() {
                    let mut f = json!({"text": reply.text});
                    if !reasoning.is_empty() {
                        f["reasoning"] = json!(reasoning);
                    }
                    let _ = self.append(sid, FrameType::Assistant, f);
                }
                return self.aborted_with(sid, acc, "after-llm", abandon);
            }
            if !reply.text.is_empty() || !reasoning.is_empty() {
                let mut f = json!({"text": reply.text});
                if !reasoning.is_empty() {
                    f["reasoning"] = json!(reasoning);
                }
                if let Err(e) = self.append(sid, FrameType::Assistant, f) {
                    return self.finish(acc, Outcome::Failed { code: "STORE_WRITE_FAILED".into(), detail: e });
                }
                if !reply.text.is_empty() {
                    acc.last_text = reply.text.clone();
                }
            }

            // —— 换气停滞检测（电脑端 core-entry.mjs 的换气器官 afterCall，loop.mjs:2146-2159）——
            // 这一步有没有产出（正文或工具调用）、推理是不是在复述上一步；连续到阈值就中断，这一步的工具调用不再执行
            let has_output = !reply.text.is_empty() || !reply.tool_calls.is_empty();
            let stall_v = stall.as_mut().map(|d| d.observe(has_output, &reasoning));
            if let (Some(d), Some(v)) = (stall.as_ref(), stall_v.as_ref())
                && d.should_break()
            {
                return self.stall_break(sid, acc, step, v, d.threshold(), io, cancel);
            }

            if !reply.tool_calls.is_empty() {
                if cancel.is_cancelled() {
                    return self.aborted_with(sid, acc, "before-tools", abandon);
                }
                let calls: Vec<ToolCallReq> = reply
                    .tool_calls
                    .iter()
                    .enumerate()
                    .map(|(i, c)| ToolCallReq {
                        id: if c.id.trim().is_empty() { format!("call_{step}_{i}") } else { c.id.clone() },
                        name: c.name.clone(),
                        args: if c.args.is_null() { json!({}) } else { c.args.clone() },
                    })
                    .collect();
                // 登记这一步的思考，后续各步随这些工具调用一起回传（同电脑端 loop.mjs:2145-2156）：
                // 后端给了协议原样载荷就用它（anthropic 的签名块、gemini 的 thoughtSignature）；
                // 没给、而协议是 openai 时，用思考原文拼成 reasoning_content 载荷。
                let payload = reply.thinking.clone().or_else(|| {
                    (!reasoning.is_empty() && profile.as_ref().is_some_and(|p| p.protocol == "openai"))
                        .then(|| json!({"protocol": "openai", "reasoningContent": reasoning}))
                });
                if let Some(p) = payload.filter(|_| profile.is_some()) {
                    thinking_key = profile_key.clone();
                    for c in &calls {
                        turn_thinking.insert(c.id.clone(), p.clone());
                    }
                }
                let outs = match self.run_tools(sid, step, &calls, input.origin, io, &notes, cancel, cfg.parallel_readonly, &mut tool_batches).await {
                    Ok(o) => o,
                    Err(stage) => return self.aborted_with(sid, acc, stage, abandon),
                };
                if cancel.is_cancelled() {
                    return self.aborted_with(sid, acc, "after-tools", abandon);
                }

                // 死循环守卫：同参数调用且没有新进展
                if cfg.repeat_limit > 0 {
                    let limit = cfg.repeat_limit;
                    let call_sig = call_signature(&calls);
                    let res_sig = result_signature(&outs);
                    let all_failed = !outs.is_empty() && outs.iter().all(|o| !o.ok);
                    if last_call_sig.as_deref() == Some(call_sig.as_str()) {
                        if last_res_sig.as_deref() == Some(res_sig.as_str()) || all_failed {
                            repeat_streak += 1;
                        } else {
                            repeat_streak = 1;
                            last_res_sig = Some(res_sig);
                            repeat_warned_for = None;
                        }
                    } else {
                        last_call_sig = Some(call_sig.clone());
                        last_res_sig = Some(res_sig);
                        repeat_streak = 1;
                        repeat_warned_for = None;
                    }
                    let mut names: Vec<&str> = Vec::new();
                    for c in &calls {
                        if !names.contains(&c.name.as_str()) {
                            names.push(&c.name);
                        }
                    }
                    let names = names.join("、");
                    if repeat_streak >= limit + 2 {
                        let reason = format!("智能死循环守卫已安全熔断：连续 {repeat_streak} 次以完全相同的参数调用工具（{names}）且无新进展，已停止以防空转。");
                        self.keep_leftover_steers(sid, io, cancel);
                        let _ = self.append(
                            sid,
                            FrameType::Event,
                            json!({"kind": "loop-repeat-break", "step": step, "repeatCount": repeat_streak, "limit": limit, "tools": names, "reason": reason}),
                        );
                        return self.finish(acc, Outcome::LoopFused { reason });
                    }
                    if repeat_streak >= limit && repeat_warned_for.as_deref() != Some(call_sig.as_str()) {
                        repeat_warned_for = Some(call_sig);
                        pending_repeat_hint = Some(format!(
                            "你已连续 {repeat_streak} 次使用完全相同的工具与参数（{names}）且未产生新进展。请立即更换检索词、换用其它工具、或者直接基于已有结果给出总结，不要继续重复同一调用。"
                        ));
                        let _ = self.append(
                            sid,
                            FrameType::Event,
                            json!({"kind": "loop-repeat-warn", "step": step, "repeatCount": repeat_streak, "limit": limit, "tools": names}),
                        );
                    }
                }

                // 行为监督（H-01）：模糊错误循环、无进展；先轻推，满额以后还不收敛就停
                let obs: Vec<ToolObservation<'_>> = calls
                    .iter()
                    .zip(&outs)
                    .map(|(c, o)| ToolObservation {
                        name: &c.name,
                        args: &c.args,
                        ok: o.ok,
                        content: &o.content,
                        is_write: self.tools.get(&c.name).is_some_and(|t| !t.read_only_ok(&c.args)),
                    })
                    .collect();
                let verdict = watchdog.observe_step(&obs);
                self.record_watchdog(sid, &watchdog);
                match verdict {
                    WatchdogVerdict::Nudge { count, max, signal, hint } => {
                        pending_watchdog_hint = Some(hint);
                        let _ = self.append(
                            sid,
                            FrameType::Event,
                            json!({"kind": "watchdog-nudge", "step": step, "signal": signal.kind.as_str(), "summary": signal.summary, "nudgeCount": count, "maxNudges": max}),
                        );
                    }
                    WatchdogVerdict::Break { count, signal, reason } => {
                        self.keep_leftover_steers(sid, io, cancel);
                        let _ = self.append(
                            sid,
                            FrameType::Event,
                            json!({"kind": "watchdog-break", "step": step, "signal": signal.kind.as_str(), "summary": signal.summary, "nudgeCount": count, "reason": reason}),
                        );
                        return self.finish(acc, Outcome::LoopFused { reason });
                    }
                    WatchdogVerdict::Quiet { .. } => {}
                }
                continue;
            }

            // —— 换气废轮（电脑端 endTurn 闸门，loop.mjs:2358-2373）：没有工具调用不等于做完了 ——
            // 这一步仍停滞（只有推理，或者在复述上一步）就不收尾：提示经包尾进下一步，自动再走一步，不留空回复。
            // 每回合最多补走 STALL_RETRY_MAX 次；补走那一步再停滞，照样会累计到阈值中断。
            if let Some(v) = stall_v.filter(|v| v.stalled)
                && stall_retries < STALL_RETRY_MAX
            {
                stall_retries += 1;
                let code = v.reason.map(|r| r.as_str()).unwrap_or("no-output");
                let label = v.reason.map(|r| r.label()).unwrap_or("没有产出");
                let _ = self.append(sid, FrameType::Event, json!({"kind": "huanqi-stall-retry", "step": step, "reason": code, "retry": stall_retries}));
                notes.push(TailSection::new(
                    "huanqi-void",
                    "换气提醒",
                    format!("[换气] 上一步没有产出（{label}），这一轮重开：请直接给出正文回答，或者调用工具推进，不要重复上一步已经想过的内容。"),
                ));
                continue;
            }

            // 回合本该结束，但最后一次调用期间又到了纠偏：落盘后再走一步。
            // 这里用「取走或关门」：没有迟到的插话就关门，之后的 steer 明确报错，不会被悄悄丢掉
            let late = self.apply_steers_with(sid, io, cancel, SteerTake::Close);
            if late > 0 {
                late_steers = late;
                continue;
            }
            io.phase(Phase::Finishing);
            return self.finish(acc, Outcome::Completed);
        }

        let message = if unlimited {
            format!("无限续航模式已触及单回合防失控安全上限（{} / {step_cap} 步），阶段成果已保存，可一键继续续航。", acc.steps)
        } else {
            format!("当前回合已达到步数上限（{} / {} 步），阶段成果已保存，可一键继续执行。", acc.steps, cfg.max_steps)
        };
        // 最后一步里到的插话没机会进回合了：落在步数上限事件之前，下一回合（或「继续执行」）就看得到（H-04）
        self.keep_leftover_steers(sid, io, cancel);
        let _ = self.append(
            sid,
            FrameType::Event,
            json!({"kind": "step-limit", "step": acc.steps, "maxSteps": cfg.max_steps, "canContinue": true, "message": message}),
        );
        io.phase(Phase::Finishing);
        self.finish(acc, Outcome::StepLimit)
    }

    /// 执行一批工具调用：只读全批并发，含写的严格串行；tool_call / tool_result 帧都按调用顺序落。
    /// 并发的这一批共用一个新的批次号（`batches` 是本回合的计数，从 1 递增），串行执行的批次号为 0。
    /// 返回 `Err(stage)` 表示中途被取消。
    #[allow(clippy::too_many_arguments)]
    async fn run_tools(
        &self,
        sid: &str,
        step: u32,
        calls: &[ToolCallReq],
        origin: Origin,
        io: &dyn TurnIo,
        notes: &NoteSink,
        cancel: &CancellationToken,
        parallel_readonly: bool,
        batches: &mut u32,
    ) -> Result<Vec<ToolOutput>, &'static str> {
        let parallel = parallel_readonly && calls.len() > 1 && calls.iter().all(|c| self.tools.parallel_safe(&c.name, &c.args));
        let batch = if parallel {
            *batches += 1;
            *batches
        } else {
            0
        };
        let note = |c: &ToolCallReq, phase: ToolPhase, out: Option<&ToolOutput>, ms: Option<u64>| ToolNote {
            call_id: c.id.clone(),
            name: c.name.clone(),
            level: self.tools.required_level(&c.name, &c.args),
            phase,
            args_preview: args_preview(&c.args),
            result_preview: out.map(|o| o.frame_content().chars().take(400).collect()),
            duration_ms: ms,
            batch,
        };
        let write_call = |c: &ToolCallReq| self.append(sid, FrameType::ToolCall, json!({"callId": c.id, "name": c.name, "args": c.args}));
        let write_result = |c: &ToolCallReq, o: &ToolOutput| {
            self.append(sid, FrameType::ToolResult, json!({"callId": c.id, "name": c.name, "content": o.frame_content()}))
        };
        let mut outs = Vec::with_capacity(calls.len());
        if parallel {
            for c in calls {
                if let Err(e) = write_call(c) {
                    tracing::warn!("{e}");
                }
                io.tool(note(c, ToolPhase::Started, None, None));
            }
            let names: Vec<&str> = calls.iter().map(|c| c.name.as_str()).collect();
            io.phase(Phase::RunningTool { step, tool: names.join("、") });
            let results = futures_util::future::join_all(calls.iter().map(|c| self.exec_one(sid, step, c, origin, io, notes, cancel))).await;
            for (c, (o, phase, ms)) in calls.iter().zip(results) {
                if let Err(e) = write_result(c, &o) {
                    tracing::warn!("{e}");
                }
                io.tool(note(c, phase, Some(&o), Some(ms)));
                outs.push(o);
            }
        } else {
            for c in calls {
                if cancel.is_cancelled() {
                    return Err("during-tools");
                }
                if let Err(e) = write_call(c) {
                    tracing::warn!("{e}");
                }
                io.tool(note(c, ToolPhase::Started, None, None));
                io.phase(Phase::RunningTool { step, tool: c.name.clone() });
                let (o, phase, ms) = self.exec_one(sid, step, c, origin, io, notes, cancel).await;
                if let Err(e) = write_result(c, &o) {
                    tracing::warn!("{e}");
                }
                io.tool(note(c, phase, Some(&o), Some(ms)));
                outs.push(o);
                if cancel.is_cancelled() {
                    return Err("during-tools");
                }
            }
        }
        Ok(outs)
    }

    /// 一次调用：整体只读 → 能力闸（必要时审批、核销票据）→ 执行（带超时，panic 记为失败）。
    #[allow(clippy::too_many_arguments)]
    async fn exec_one(
        &self,
        sid: &str,
        step: u32,
        c: &ToolCallReq,
        origin: Origin,
        io: &dyn TurnIo,
        notes: &NoteSink,
        cancel: &CancellationToken,
    ) -> (ToolOutput, ToolPhase, u64) {
        let t0 = Instant::now();
        let ms = |t0: Instant| t0.elapsed().as_millis() as u64;
        let Some(tool) = self.tools.get(&c.name) else {
            return (ToolOutput::fail(format!("未知工具：{}", c.name)), ToolPhase::Failed, ms(t0));
        };
        // 折叠占位符守卫（电脑端 createFoldedArgSentinelGuard）：模型照抄了过往回合的 [FOLDED_ARG:…] 就拒绝
        if let Some(msg) = folded_arg_guard(&c.name, &c.args) {
            return (ToolOutput::fail(msg), ToolPhase::Denied, ms(t0));
        }
        if self.env.whole_read_only && !tool.read_only_ok(&c.args) {
            return (ToolOutput::fail("UNAVAILABLE（SOUL_READONLY：整体只读，拒绝写操作）"), ToolPhase::Denied, ms(t0));
        }
        let mut approved = false;
        // 执行日志（H-08）：只记不能重放的写操作；上次中断时结果不明的「同一工具 + 同样参数」算可疑
        let journal = match (self.tools.effect(&c.name, &c.args).replay_safe, self.sessions.dir(sid)) {
            (false, Ok(dir)) => Some((dir, exec_journal::args_hash(&c.args))),
            _ => None,
        };
        let suspect = journal.as_ref().is_some_and(|(dir, h)| exec_journal::is_suspect(dir, &c.name, h));
        // 能力闸 + 会话权限档（H-02）：档位和同类许可每次调用现取，回合中途换档下一次调用就生效
        let mode = self.permission_mode(sid);
        let grants = self.perm_grants.lock().unwrap_or_else(|p| p.into_inner()).get(sid).cloned().unwrap_or_default();
        let verdict = match evaluate_mode(Some(tool.level()), tool.call_level(&c.args), origin, mode, &grants) {
            // 防重复写入（H-08）：本来直接放行的，交互回合改成先问用户；自主回合不重做
            Verdict::Allow { level } if suspect && origin.interactive() => Verdict::NeedsApproval { level },
            Verdict::Allow { level } if suspect => Verdict::Deny {
                level,
                code: "EXEC_DUPLICATE_SUSPECT",
                reason: "上次回合中断时，同样参数的这个写操作结果不明，可能已经执行过；自主回合不重做，等用户确认".into(),
            },
            v => v,
        };
        match verdict {
            Verdict::Allow { .. } => {}
            Verdict::Deny { code, reason, .. } => return (ToolOutput::fail(format!("{code}：{reason}")), ToolPhase::Denied, ms(t0)),
            Verdict::NeedsApproval { level } => match self.approve(sid, c, level, suspect, io, cancel).await {
                Ok(()) => {
                    approved = true;
                    io.phase(Phase::RunningTool { step, tool: c.name.clone() });
                }
                Err(o) => return (o, ToolPhase::Denied, ms(t0)),
            },
        }
        let ctx = ToolCtx { session_id: sid, call_id: &c.id, env: &self.env, io, notes, cancel, approved };
        if let Some((dir, h)) = &journal
            && let Err(e) = exec_journal::record_start(dir, sid, &c.id, &c.name, h)
        {
            tracing::warn!("执行日志写不进去（{}）：{e}", c.name);
        }
        let fut = std::panic::AssertUnwindSafe(tool.run(&c.args, &ctx)).catch_unwind();
        let out = match tool.timeout() {
            Some(d) => match tokio::time::timeout(d, fut).await {
                Ok(r) => r,
                Err(_) => Ok(ToolOutput::fail(format!("工具执行超时（{} 秒）", d.as_secs()))),
            },
            None => fut.await,
        };
        let out = out.unwrap_or_else(|_| ToolOutput::fail("工具内部错误（已拦下，回合继续）"));
        if let Some((dir, h)) = &journal {
            if let Err(e) = exec_journal::record_done(dir, sid, &c.id, &c.name, h, out.ok, &out.frame_content()) {
                tracing::warn!("执行日志写不进去（{}）：{e}", c.name);
            }
            // 用户确认过、真执行了：清掉可疑标记
            if suspect && let Err(e) = exec_journal::record_cleared(dir, &c.name, h) {
                tracing::warn!("执行日志写不进去（{}）：{e}", c.name);
            }
        }
        let phase = if out.ok { ToolPhase::Succeeded } else { ToolPhase::Failed };
        (out, phase, ms(t0))
    }

    /// 弹窗审批：用户批准后核销界面签好的票据（动作 = 工具名，范围 = 参数，等级 = 这次要求的等级）。
    /// `suspect`：上次中断时同样参数的写操作结果不明（H-08），审批卡带上原因，也不记「本会话允许同类」。
    #[allow(clippy::too_many_arguments)]
    async fn approve(&self, sid: &str, c: &ToolCallReq, level: Level, suspect: bool, io: &dyn TurnIo, cancel: &CancellationToken) -> Result<(), ToolOutput> {
        let request_id = format!("apr_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let ask = ApprovalAsk {
            request_id: request_id.clone(),
            tool: c.name.clone(),
            level,
            args: c.args.clone(),
            args_preview: args_preview(&c.args),
            scope_hash: scope_hash(&c.args),
            expires_in_sec: APPROVAL_EXPIRES_SEC,
            reason_code: suspect.then_some(REASON_EXEC_DUPLICATE_SUSPECT),
            reason: suspect.then(|| REASON_EXEC_DUPLICATE_SUSPECT_TEXT.to_string()),
        };
        io.phase(Phase::WaitingApproval { request_id });
        let reply = tokio::select! {
            r = io.request_approval(ask) => r,
            _ = cancel.cancelled() => return Err(ToolOutput::fail("回合已取消，审批没有完成")),
        };
        match reply {
            ApprovalReply::Denied => Err(ToolOutput::fail("CAPABILITY_APPROVAL_DENIED：用户拒绝了这次操作")),
            ApprovalReply::Approved { ticket_id } => {
                let r = self.tickets.lock().unwrap_or_else(|p| p.into_inner()).consume(&ticket_id, &c.name, &c.args, level, now_ms());
                r.map(|_| ()).map_err(|e| ToolOutput::fail(format!("{}：{}", e.code, e.reason)))
            }
            ApprovalReply::ApprovedForSession { ticket_id } => {
                // 票据照常核销；核销成功才记同类许可（票据不对就当没批）
                let r = self.tickets.lock().unwrap_or_else(|p| p.into_inner()).consume(&ticket_id, &c.name, &c.args, level, now_ms());
                r.map_err(|e| ToolOutput::fail(format!("{}：{}", e.code, e.reason)))?;
                let category = ActionCategory::of(level);
                // 特权操作（L3）不记同类许可：每次都要人签，选了也只当「允许一次」；
                // 带原因的审批（防重复写入）界面不给这个选项，万一回来了也只当「允许一次」
                if category.grantable() && !suspect {
                    self.perm_grants.lock().unwrap_or_else(|p| p.into_inner()).entry(sid.to_string()).or_default().insert(category);
                    let _ = self.append(sid, FrameType::Event, json!({"kind": "permission-grant", "category": category.as_str(), "tool": c.name}));
                }
                Ok(())
            }
        }
    }

    /// 会话末尾待处理的中断（不会自动重发任何东西）。只读末尾几帧（S-03）。
    pub fn pending(&self, sid: &str) -> Option<turn::Pending> {
        self.recent_frames(sid).ok().and_then(|f| turn::detect(&f))
    }

    /// 记下用户的处理（续跑 / 放弃）。续跑由调用方随后用 `Origin::Resume`、不带新消息再跑一个回合。
    /// 进程被杀时悬空的工具调用（有 tool_call、没有 tool_result）先补一条失败结果，否则下一次请求协议不合法。
    pub fn resolve(&self, sid: &str, r: Resolution) -> Result<Option<turn::Pending>, String> {
        self.resolve_as(sid, r, "user")
    }

    fn resolve_as(&self, sid: &str, r: Resolution, by: &str) -> Result<Option<turn::Pending>, String> {
        // 每个用户回合开头都会走到这里：先只读末尾几帧判有没有待处理的（S-03），绝大多数时候到此为止
        let recent = self.recent_frames(sid).map_err(|e| e.to_string())?;
        let Some(p) = turn::detect(&recent) else { return Ok(None) };
        // 真有待处理的才读整个会话找悬空的工具调用（图片只留占位，不读原文）
        let idx = self.sessions.index(sid).map_err(|e| e.to_string())?;
        let frames = self.sessions.read_frames(sid, &idx, ImagePolicy::Stub).map_err(|e| e.to_string())?;
        let dir = self.sessions.dir(sid).ok();
        for (call_id, name) in dangling_tool_calls(&frames) {
            // 执行日志对账（H-08）：写操作做完了就补真实结果；开始了没结果就说明结果不明，并把同样的调用记成可疑
            let rec = match dir.as_deref().map(|d| exec_journal::reconcile(d, &call_id)) {
                Some(Ok(r)) => r,
                Some(Err(e)) => {
                    tracing::warn!("执行日志读写失败（{call_id}）：{e}");
                    exec_journal::Reconciled::NotStarted
                }
                None => exec_journal::Reconciled::NotStarted,
            };
            let content = match rec {
                exec_journal::Reconciled::Completed { content, .. } => format!("{content}\n（回合中断前这次调用已经执行完，结果是从执行日志补回来的，不用再调用）"),
                exec_journal::Reconciled::Unknown => format!(
                    "[失败] 回合中断：{name} 是写操作，进程被结束时可能已经执行了一部分或全部，结果不明。不要直接重做：先查看现状（读文件、查账本）确认；确实没做成再调用，同样参数的调用会先请用户确认"
                ),
                exec_journal::Reconciled::NotStarted => "[失败] 回合中断：这次工具调用的结果没有保存下来（进程被结束了），需要的话请重新调用".to_string(),
            };
            self.append(sid, FrameType::ToolResult, json!({"callId": call_id, "name": name, "content": content}))?;
        }
        self.sessions.append(sid, FrameType::System, turn::resolution_fields(&p, r, by)).map_err(|e| e.to_string())?;
        Ok(Some(p))
    }
}

/// 检查点时间轴的 token 预算按窗口放大：`min(4000, round(2000 × clamp(窗口 / 128000, 1, 2)))`（电脑端 loop.mjs:1549-1552）。
fn timeline_budget(window: u64) -> u64 {
    let scale = (window as f64 / 128_000.0).clamp(1.0, 2.0);
    ((2000.0 * scale).round() as u64).min(4000)
}

/// 回合失败是不是「上下文超长」：后端把 HTTP 状态写在 `code`（`HTTP_400`）里，正文摘录在 `detail` 里。
fn is_overflow_failure(code: &str, detail: &str, protocol: &str) -> bool {
    let status = code.strip_prefix("HTTP_").and_then(|s| s.parse::<u16>().ok());
    is_context_overflow(status, &format!("{code} {detail}"), protocol)
}

/// 有 tool_call、没有对应 tool_result 的调用（按出现顺序）。
fn dangling_tool_calls(frames: &[Frame]) -> Vec<(String, String)> {
    let done: std::collections::HashSet<&str> =
        frames.iter().filter(|f| f.kind == "tool_result").filter_map(|f| f.str_field("callId")).collect();
    frames
        .iter()
        .filter(|f| f.kind == "tool_call")
        .filter_map(|f| f.str_field("callId").filter(|id| !done.contains(id)).map(|id| (id.to_string(), f.str_field("name").unwrap_or("").to_string())))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
