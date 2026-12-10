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

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use futures_util::FutureExt;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::backend::{LlmBackend, LlmDelta, LlmFailure, LlmRequest, LlmUsage, ToolCallReq};
use super::budget::{MIN_BUDGET, SlotInputs, assemble};
use super::context::{Fingerprint, canonical_json, frames_to_dialog_with, prefix_fingerprint, prefix_match, select_active_window, sha256_hex};
use super::backend::BackendFiller;
use super::fold::{TOOL_LOG_READ, TOOL_LOG_READ_MANUAL_NOTE, folded_arg_guard, project_turn_fold};
use super::guard::{GuardVerdict, ProcessGuard};
use super::window::{Watermarks, effective_budget};
use crate::compact::{CompactOptions, TokenCalibrator, compact_session, compact_session_rules, is_context_overflow};
use super::io::{ApprovalAsk, ApprovalReply, Phase, ToolNote, ToolPhase, TurnIo};
use super::tail::{NoteSink, StepSections, TailProvider, TailQuery, collect_sections};
use super::turn::{self, Resolution};
use crate::capability::{Level, Origin, TicketGate, Verdict, evaluate, scope_hash};
use crate::session::{Frame, FrameType, SessionStore, frame::now_ms};
use crate::tools::{ToolCtx, ToolEnv, ToolOutput, ToolRegistry, args_preview};

pub const DEFAULT_MAX_STEPS: u32 = 120;
pub const HARD_SAFETY_CAP: u32 = 500;
pub const DEFAULT_REPEAT_LIMIT: u32 = 4;
/// 审批弹窗的有效期（同票据默认 60 秒）。
pub const APPROVAL_EXPIRES_SEC: u32 = 60;

#[derive(Debug, Clone)]
pub struct LoopConfig {
    /// 0 表示不限（只受安全上限约束）。
    pub max_steps: u32,
    pub hard_safety_cap: u32,
    /// 0 关闭死循环守卫。
    pub repeat_limit: u32,
    pub parallel_readonly: bool,
    /// 上下文上限（电脑端 `context.maxTokens`）。后端报得出当前模型时，每一步的预算是
    /// `min(这个上限, 按模型窗口算的预算)`，见 [`effective_budget`]；报不出就直接用它。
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
            budget_ratio: 0.80,
            checkpoint_model_fill: true,
            checkpoint_keep_relational: true,
            stall: StallConfig::default(),
            recall: RecallConfig::default(),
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
    /// 换气停滞检测中断回合的次数（FFI 17，VITAL 的 `stallBreaks`）。
    pub stall_breaks: u64,
    /// 主动想起把记忆放进包尾的次数（FFI 17，VITAL 的 `recallPushes`）。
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
    /// 每个会话上一次请求的前缀指纹（只在内存里）。
    fingerprints: Mutex<HashMap<String, Fingerprint>>,
    /// 估算的 EMA 校准器（只在内存里，同电脑端每个 loop 一份）。
    calibrator: Mutex<TokenCalibrator>,
    auto_compactions: AtomicU64,
    guard_breaks: AtomicU64,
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
            env,
            providers,
            tickets,
            prompt: RwLock::new(prompt),
            config: RwLock::new(config),
            fingerprints: Mutex::new(HashMap::new()),
            calibrator: Mutex::new(TokenCalibrator::new()),
            auto_compactions: AtomicU64::new(0),
            guard_breaks: AtomicU64::new(0),
        }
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
            ..LoopStats::default()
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
    #[allow(clippy::too_many_arguments)]
    fn huanqi_break(&self, sid: &str, acc: Acc, step: u32, v: &GuardVerdict, text: &str, reasoning: &str, cfg: &LoopConfig) -> TurnResult {
        self.guard_breaks.fetch_add(1, Ordering::Relaxed);
        if !text.is_empty() || !reasoning.is_empty() {
            let mut f = json!({"text": text});
            if !reasoning.is_empty() {
                f["reasoning"] = json!(reasoning);
            }
            let _ = self.append(sid, FrameType::Assistant, f);
        }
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
            && let Ok(frames) = self.sessions.load(sid)
            && let Some(p) = turn::detect(&frames)
        {
            let _ = self.sessions.append(sid, FrameType::System, turn::resolution_fields(&p, Resolution::Abandon, "cancel"));
        }
        self.finish(acc, Outcome::Cancelled)
    }

    /// 把排队的插话纠偏落成一条 user 帧（`steer: true`），返回条数。回合已取消就不取。
    fn apply_steers(&self, sid: &str, io: &dyn TurnIo, cancel: &CancellationToken) -> usize {
        self.apply_steers_with(sid, io, cancel, false)
    }

    /// `closing`：回合要收尾了——用 [`TurnIo::close_steers`] 原子地「取走或关门」：
    /// 取到了就照常落帧、再走一步；没取到，之后的 `steer` 会被明确拒绝（不会 Ok 了又丢掉）。
    fn apply_steers_with(&self, sid: &str, io: &dyn TurnIo, cancel: &CancellationToken, closing: bool) -> usize {
        if cancel.is_cancelled() {
            return 0;
        }
        let taken = if closing { io.close_steers() } else { io.take_steers() };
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

    fn latest_user(frames: &[Frame]) -> (Option<u64>, String) {
        frames.iter().rev().find(|f| f.is(FrameType::User)).map(|f| (Some(f.seq), f.text().to_string())).unwrap_or((None, String::new()))
    }

    /// 跑一个回合。永不 panic 到调用方：工具里的 panic 被拦下记为失败。
    pub async fn run(&self, input: TurnInput, io: &dyn TurnIo, cancel: &CancellationToken) -> TurnResult {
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
        let frames = match self.sessions.load(sid) {
            Ok(f) => f,
            Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
        };
        let (anchor, _) = Self::latest_user(&frames);
        let runtime_state = self.runtime_state(sid, input.origin);
        let unlimited = cfg.max_steps == 0;
        let step_cap = if unlimited { cfg.hard_safety_cap.max(1) } else { cfg.max_steps };
        let notes = NoteSink::default();
        let manual = self.manual();
        let specs = self.tools.specs();
        let mut near_limit_notified = false;
        let mut late_steers = 0usize;
        let (mut last_call_sig, mut last_res_sig): (Option<String>, Option<String>) = (None, None);
        let mut repeat_streak = 0u32;
        let mut repeat_warned_for: Option<String> = None;
        let mut pending_repeat_hint: Option<String> = None;
        // 轮内思考回传：工具调用 id → 那一步的思考原文。只在本回合内存里；换了模型或挡位就清空。
        let mut turn_thinking: HashMap<String, Value> = HashMap::new();
        let mut thinking_key = String::new();
        // 上一步的预算：本步变小（中途换了窗口更小的模型）且估算已经超过它，就算「换模型缩窗」，强制压缩
        let mut prev_step_budget: Option<u64> = None;

        while acc.steps < step_cap {
            if cancel.is_cancelled() {
                return self.aborted_with(sid, acc, "before-step", abandon);
            }
            acc.steps += 1;
            let step = acc.steps;
            let steer_count = late_steers + self.apply_steers(sid, io, cancel);
            late_steers = 0;

            let frames = match self.sessions.load(sid) {
                Ok(f) => f,
                Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
            };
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

            let mut alerts = Vec::new();
            if !unlimited && step_cap > 3 && !near_limit_notified && step_cap - step == 3 {
                near_limit_notified = true;
                alerts.push("===== 步数近限提醒 =====\n当前回合还剩 3 步，如任务未完可先整理阶段成果，用户可一键继续执行。".to_string());
            }
            if let Some(h) = pending_repeat_hint.take() {
                alerts.push(format!("===== 执行策略提醒 =====\n{h}"));
            }

            // 当前模型：每一步重取（回合中途换了模型，下一步就按新窗口算）
            let profile = self.llm.step_profile();
            let budget = match &profile {
                Some(p) => effective_budget(p.context_window, p.max_output, cfg.max_tokens),
                None => cfg.max_tokens,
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
            let window_tokens = profile.as_ref().map(|p| p.context_window).unwrap_or(1_048_576);
            let fixed_sections = StepSections {
                hmm_chain: None,
                questions: None,
                providers,
                runtime_context: input.runtime_context.clone(),
                notes: notes.take(),
                steer_count,
            }
            .into_sections();
            let alerts_text = alerts.join("\n\n");
            let can_auto_compact = cfg.auto_compact && !self.env.whole_read_only;
            let mut frames = frames;
            let mut watermark_tried = false;
            let mut overflow_retried = false;

            // 一步之内最多两次重来：水位到了先压缩再装配；服务商回「上下文超长」时压缩后只重发一次
            let (reply, partial_reasoning, raw_estimate) = 'attempt: loop {
                // turn-fold：过往回合的工具结果折成「摘要 + 门牌」，当前回合原文（超巨型照样截断）；纯内存投影
                let window: Vec<Frame> = project_turn_fold(&select_active_window(&frames), sid, anchor, cfg.turn_fold);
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
                    if (calibrated as f64 / budget as f64 >= cfg.compact_watermark || shrunk) && window.len() > cfg.keep_tail_frames {
                        let opts = CompactOptions {
                            reason: if shrunk { "model-switch" } else { "watermark" }.into(),
                            keep_tail_frames: cfg.keep_tail_frames,
                            ratio: cfg.compact_ratio,
                            max_frames: 400,
                            force: shrunk,
                            timeline_token_budget: timeline_budget(window_tokens),
                            model_fill: true,
                            ..Default::default()
                        };
                        if self.auto_compact(sid, &opts, cancel).await {
                            turn_thinking.clear();
                            thinking_key.clear();
                            frames = match self.sessions.load(sid) {
                                Ok(f) => f,
                                Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
                            };
                            continue 'attempt;
                        }
                    }
                }

                let fp = prefix_fingerprint(&assembled.messages, &specs);
                let prefix_ratio = {
                    let mut fps = self.fingerprints.lock().unwrap_or_else(|p| p.into_inner());
                    let r = fps.get(sid).map(|prev| prefix_match(prev, &fp).1);
                    fps.insert(sid.to_string(), fp);
                    r
                };
                acc.sample = Some(ContextSample {
                    body_tokens: assembled.body_tokens,
                    tail_tokens: assembled.tail_tokens,
                    trimmed_material: assembled.dropped_materials.len() as u32,
                    trimmed_rounds: assembled.dropped_turns as u32,
                    prefix_ratio,
                    cache_hit_ratio: None,
                    budget_tokens: budget,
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
                    return self.huanqi_break(sid, acc, step, &v, &partial_text, &partial_reasoning, &cfg);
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
                                model_fill: true,
                                ..Default::default()
                            };
                            if self.auto_compact(sid, &opts, cancel).await {
                                turn_thinking.clear();
                                thinking_key.clear();
                                frames = match self.sessions.load(sid) {
                                    Ok(f) => f,
                                    Err(e) => return self.finish(acc, Outcome::Failed { code: "STORE_READ_FAILED".into(), detail: e.to_string() }),
                                };
                                continue 'attempt;
                            }
                        }
                        let _ = self.append(sid, FrameType::Error, json!({"message": detail, "code": code}));
                        return self.finish(acc, Outcome::Failed { code, detail });
                    }
                    Ok(r) => break 'attempt (r, partial_reasoning, raw_estimate),
                }
            };
            prev_step_budget = Some(budget);            acc.calls += 1;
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
                if let Some(s) = acc.sample.as_mut()
                    && u.prompt_tokens > 0
                {
                    s.cache_hit_ratio = Some(u.cached_tokens as f64 / u.prompt_tokens as f64);
                }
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
                let outs = match self.run_tools(sid, step, &calls, input.origin, io, &notes, cancel, cfg.parallel_readonly).await {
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
                continue;
            }

            // 回合本该结束，但最后一次调用期间又到了纠偏：落盘后再走一步。
            // 这里用「取走或关门」：没有迟到的插话就关门，之后的 steer 明确报错，不会被悄悄丢掉
            let late = self.apply_steers_with(sid, io, cancel, true);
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
        let _ = self.append(
            sid,
            FrameType::Event,
            json!({"kind": "step-limit", "step": acc.steps, "maxSteps": cfg.max_steps, "canContinue": true, "message": message}),
        );
        io.phase(Phase::Finishing);
        self.finish(acc, Outcome::StepLimit)
    }

    /// 执行一批工具调用：只读全批并发，含写的严格串行；tool_call / tool_result 帧都按调用顺序落。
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
    ) -> Result<Vec<ToolOutput>, &'static str> {
        let parallel = parallel_readonly && calls.len() > 1 && calls.iter().all(|c| self.tools.parallel_safe(&c.name, &c.args));
        let note = |c: &ToolCallReq, phase: ToolPhase, out: Option<&ToolOutput>, ms: Option<u64>| ToolNote {
            call_id: c.id.clone(),
            name: c.name.clone(),
            level: self.tools.required_level(&c.name, &c.args),
            phase,
            args_preview: args_preview(&c.args),
            result_preview: out.map(|o| o.frame_content().chars().take(400).collect()),
            duration_ms: ms,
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
        match evaluate(Some(tool.level()), tool.call_level(&c.args), origin) {
            Verdict::Allow { .. } => {}
            Verdict::Deny { code, reason, .. } => return (ToolOutput::fail(format!("{code}：{reason}")), ToolPhase::Denied, ms(t0)),
            Verdict::NeedsApproval { level } => match self.approve(c, level, io, cancel).await {
                Ok(()) => {
                    approved = true;
                    io.phase(Phase::RunningTool { step, tool: c.name.clone() });
                }
                Err(o) => return (o, ToolPhase::Denied, ms(t0)),
            },
        }
        let ctx = ToolCtx { session_id: sid, call_id: &c.id, env: &self.env, io, notes, cancel, approved };
        let fut = std::panic::AssertUnwindSafe(tool.run(&c.args, &ctx)).catch_unwind();
        let out = match tool.timeout() {
            Some(d) => match tokio::time::timeout(d, fut).await {
                Ok(r) => r,
                Err(_) => Ok(ToolOutput::fail(format!("工具执行超时（{} 秒）", d.as_secs()))),
            },
            None => fut.await,
        };
        let out = out.unwrap_or_else(|_| ToolOutput::fail("工具内部错误（已拦下，回合继续）"));
        let phase = if out.ok { ToolPhase::Succeeded } else { ToolPhase::Failed };
        (out, phase, ms(t0))
    }

    /// 弹窗审批：用户批准后核销界面签好的票据（动作 = 工具名，范围 = 参数，等级 = 这次要求的等级）。
    async fn approve(&self, c: &ToolCallReq, level: Level, io: &dyn TurnIo, cancel: &CancellationToken) -> Result<(), ToolOutput> {
        let request_id = format!("apr_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let ask = ApprovalAsk {
            request_id: request_id.clone(),
            tool: c.name.clone(),
            level,
            args: c.args.clone(),
            args_preview: args_preview(&c.args),
            scope_hash: scope_hash(&c.args),
            expires_in_sec: APPROVAL_EXPIRES_SEC,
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
        }
    }

    /// 会话末尾待处理的中断（不会自动重发任何东西）。
    pub fn pending(&self, sid: &str) -> Option<turn::Pending> {
        self.sessions.load(sid).ok().and_then(|f| turn::detect(&f))
    }

    /// 记下用户的处理（续跑 / 放弃）。续跑由调用方随后用 `Origin::Resume`、不带新消息再跑一个回合。
    /// 进程被杀时悬空的工具调用（有 tool_call、没有 tool_result）先补一条失败结果，否则下一次请求协议不合法。
    pub fn resolve(&self, sid: &str, r: Resolution) -> Result<Option<turn::Pending>, String> {
        self.resolve_as(sid, r, "user")
    }

    fn resolve_as(&self, sid: &str, r: Resolution, by: &str) -> Result<Option<turn::Pending>, String> {
        let frames = self.sessions.load(sid).map_err(|e| e.to_string())?;
        let Some(p) = turn::detect(&frames) else { return Ok(None) };
        for (call_id, name) in dangling_tool_calls(&frames) {
            self.append(
                sid,
                FrameType::ToolResult,
                json!({"callId": call_id, "name": name, "content": "[失败] 回合中断：这次工具调用的结果没有保存下来（进程被结束了），需要的话请重新调用"}),
            )?;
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
