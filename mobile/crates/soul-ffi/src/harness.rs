//! FFI 8（对齐电脑端 2.5.0 期 A）：逐模型配置与上下文水位。契约见 `UI-CONTRACT.md` §1.10。
//!
//! 只做类型映射；合成规则在 `soul_llm::model_profile`，预算与水位在 `soul_core::agent::window`。

use soul_core::agent::window::{Level, effective_budget_with, usage_ratio, window_usage};
use soul_llm::model_profile::{EffectiveModel, ModelOverride as LlmModelOverride, WindowSource as LlmWindowSource, validate_override};

use crate::engine::SoulEngine;
use crate::error::SoulError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WindowSource {
    User,
    Upstream,
    Preset,
    Default,
}

impl From<LlmWindowSource> for WindowSource {
    fn from(s: LlmWindowSource) -> Self {
        match s {
            LlmWindowSource::User => WindowSource::User,
            LlmWindowSource::Upstream => WindowSource::Upstream,
            LlmWindowSource::Preset => WindowSource::Preset,
            LlmWindowSource::Default => WindowSource::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ContextLevel {
    Ok,
    Warn,
    Alert,
    Emergency,
}

impl From<Level> for ContextLevel {
    fn from(l: Level) -> Self {
        match l {
            Level::Ok => ContextLevel::Ok,
            Level::Warn => ContextLevel::Warn,
            Level::Alert => ContextLevel::Alert,
            Level::Emergency => ContextLevel::Emergency,
        }
    }
}

/// 一个模型的覆写；可空字段 = 不覆写。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ModelOverride {
    pub provider: String,
    pub model: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u32>,
    pub supports_vision: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub reasoning_efforts: Option<Vec<String>>,
    pub default_reasoning_effort: Option<String>,
    /// 期 A 只保存不生效，期 C 起生效。
    pub disable_thinking_compat: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ModelProfileView {
    pub provider: String,
    pub model: String,
    pub name: String,
    pub context_window: u64,
    pub window_source: WindowSource,
    /// 请求里实际发的 `max_tokens`。
    pub max_output_tokens: u32,
    /// 预设给的输出上限（滑块上界）；不知道是 None。
    pub max_output_limit: Option<u32>,
    pub supports_vision: bool,
    pub supports_reasoning: bool,
    pub reasoning_efforts: Vec<String>,
    pub default_reasoning_effort: String,
    pub disable_thinking_compat: bool,
    pub budget_tokens: u64,
    pub user_override: Option<ModelOverride>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ContextVitals {
    pub session_id: String,
    pub provider: String,
    pub model: String,
    pub estimated_tokens: u64,
    pub window_tokens: u64,
    pub window_source: WindowSource,
    pub budget_tokens: u64,
    pub usage_ratio: f64,
    pub level: ContextLevel,
    pub watermark_warn: f64,
    pub watermark_alert: f64,
    pub watermark_emergency: f64,
    pub frame_count: u32,
    pub last_checkpoint_seq: Option<u64>,
    /// 本进程里这个模型用真实 usage 校准过（期 B 起）；校准过时 `estimated_tokens` 已乘上校准因子。
    pub calibrated: bool,
    /// level ≥ Alert：肺活量微条上的「换气」按钮可点（`compact_session`）。
    /// `estimated_tokens` 含历史和系统前缀；`usage_ratio` = 估算 / `budget_tokens`（不是 / 窗口），和回合的水位同一把尺子。
    pub can_compact: bool,
}

fn to_llm(o: &ModelOverride) -> LlmModelOverride {
    LlmModelOverride {
        context_window: o.context_window,
        max_output_tokens: o.max_output_tokens,
        supports_vision: o.supports_vision,
        supports_reasoning: o.supports_reasoning,
        reasoning_efforts: o.reasoning_efforts.clone(),
        default_reasoning_effort: o.default_reasoning_effort.clone(),
        disable_thinking_compat: o.disable_thinking_compat,
    }
}

fn from_llm(provider: &str, model: &str, o: &LlmModelOverride) -> ModelOverride {
    ModelOverride {
        provider: provider.to_string(),
        model: model.to_string(),
        context_window: o.context_window,
        max_output_tokens: o.max_output_tokens,
        supports_vision: o.supports_vision,
        supports_reasoning: o.supports_reasoning,
        reasoning_efforts: o.reasoning_efforts.clone(),
        default_reasoning_effort: o.default_reasoning_effort.clone(),
        disable_thinking_compat: o.disable_thinking_compat,
    }
}

/// 这个模型每一步的预算：按窗口算，再和换气设置里的上下文上限取小。
/// 和回合循环同一个算法，比例取换气设置里的 `budgetRatio`（FFI 17）。
fn budget_of(e: &EffectiveModel, cap: u64, ratio: f64) -> u64 {
    effective_budget_with(e.context_window, u64::from(e.max_output_tokens), cap, ratio)
}

fn view(e: EffectiveModel, ov: Option<LlmModelOverride>, cap: u64, ratio: f64) -> ModelProfileView {
    let budget_tokens = budget_of(&e, cap, ratio);
    ModelProfileView {
        user_override: ov.as_ref().map(|o| from_llm(&e.provider, &e.model, o)),
        provider: e.provider,
        model: e.model,
        name: e.name,
        context_window: e.context_window,
        window_source: e.window_source.into(),
        max_output_tokens: e.max_output_tokens,
        max_output_limit: e.max_output_limit,
        supports_vision: e.supports_vision,
        supports_reasoning: e.supports_reasoning,
        reasoning_efforts: e.reasoning_efforts,
        default_reasoning_effort: e.default_reasoning_effort,
        disable_thinking_compat: e.disable_thinking_compat,
        budget_tokens,
    }
}

impl SoulEngine {
    /// 这个会话用的模型（会话级模型 > 全局，FFI 17）收不收图片（`start_turn` 的门禁）。
    pub(crate) fn session_supports_vision(&self, sid: &str) -> bool {
        let (p, m) = self.inner.llm.model_for(Some(sid));
        self.inner.llm.effective(&p, &m).map(|(e, _)| e.supports_vision).unwrap_or(false)
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 某个模型生效后的能力和预算（覆写 > 预设 > 保守默认）。
    pub fn model_profile(&self, provider: String, model: String) -> Result<ModelProfileView, SoulError> {
        self.inner.alive()?;
        let (e, ov) = self.inner.llm.effective(&provider, &model)?;
        let cfg = self.inner.agent.config();
        Ok(view(e, ov, cfg.max_tokens, cfg.budget_ratio))
    }

    /// 写入一个模型的覆写；任一项越界整包拒绝。全部字段都为空等于清除。
    pub fn set_model_override(&self, input: ModelOverride) -> Result<ModelProfileView, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let clean = validate_override(&to_llm(&input)).map_err(|e| SoulError::invalid("INVALID_INPUT", e.field, e.message))?;
        self.inner.llm.put_model_override(&input.provider, &input.model, Some(clean))?;
        self.model_profile(input.provider, input.model)
    }

    /// 删掉一个模型的全部覆写；本来就没有也不报错。
    pub fn clear_model_override(&self, provider: String, model: String) -> Result<ModelProfileView, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.llm.put_model_override(&provider, &model, None)?;
        self.model_profile(provider, model)
    }

    /// 只写模型名、不分供应商的覆写（FFI 19 §1.19 F），按模型名排序。每项的 `provider` 是空串。
    /// 优先级在「供应商 + 模型」的覆写之下、供应商级窗口之上，逐字段合并。
    pub fn global_model_overrides(&self) -> Vec<ModelOverride> {
        self.inner.llm.global_model_overrides().iter().map(|(m, o)| from_llm("", m, o)).collect()
    }

    /// 写入只写模型名的覆写：`value` 里的 `provider`、`model` 不看，以参数 `model` 为准；传 None 或全部字段为空等于删除。
    /// 校验同 `set_model_override`，任一项越界整包拒绝。整体只读报 `ReadOnly`。
    #[uniffi::method(default(value = None))]
    pub fn set_global_model_override(&self, model: String, value: Option<ModelOverride>) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let clean = match value {
            None => None,
            Some(v) => Some(validate_override(&to_llm(&v)).map_err(|e| SoulError::invalid("INVALID_INPUT", e.field, e.message))?),
        };
        self.inner.llm.put_global_model_override(&model, clean)
    }

    /// 会话的上下文水位，按这个会话用的模型算（会话级模型 > 全局，FFI 19 起窗口六级优先）。
    ///
    /// 和回合用同一把尺子（电脑端 v2.6.1 `/api/context/vitals` 的修复，内核#A-03）：
    /// - 分子 = 最后一个检查点起的历史 + 系统前缀（① persona ② manual ③ index，估算同回合的六槽位），乘本进程的校准因子；
    /// - 分母 = 这一步的预算（`budgetRatio`、上下文上限都算进去），不再是模型窗口；水位档、`canCompact` 都按这个比例判。
    /// 以前除以窗口：1M 模型在回合里已经压缩了，肺活量却只显示约 3%，「换气」按钮基本点不了。
    /// 每次现算（读当前的帧和当前的系统提示），手动换气、改设置后马上反映出来。
    pub fn context_vitals(&self, session_id: String) -> Result<ContextVitals, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(SoulError::NotFound { what: format!("会话 {session_id}") });
        };
        let frames = store.load(&session_id).map_err(|e| SoulError::Io { detail: e.to_string() })?;
        let (p, m) = self.inner.llm.model_for(Some(&session_id));
        let (e, _) = self.inner.llm.effective(&p, &m)?;
        let mut usage = window_usage(&frames);
        // 系统前缀：和回合里六槽位的 ①②③ 同一个估算
        let prompt = self.inner.agent.prompt();
        let manual = self.inner.agent.manual();
        let est = |s: &str| soul_core::agent::context::estimate_tokens(soul_core::agent::runtime_tail::js_trim(s));
        let prefix_tokens = est(&prompt.persona) + est(&manual) + est(&prompt.index);
        usage.estimated_tokens += prefix_tokens;
        // 期 B：这个模型在本进程里用真实 usage 校准过，就把估算乘上校准因子
        let factor = self.inner.agent.calibration(&self.inner.llm.step_profile_for(Some(&session_id)).key);
        if let Some(f) = factor {
            usage.estimated_tokens = (usage.estimated_tokens as f64 * f).ceil() as u64;
        }
        let cfg = self.inner.agent.config();
        let wm = cfg.watermarks;
        let budget_tokens = budget_of(&e, cfg.max_tokens, cfg.budget_ratio);
        let ratio = usage_ratio(usage.estimated_tokens, budget_tokens);
        let level = wm.level(ratio);
        Ok(ContextVitals {
            session_id,
            budget_tokens,
            provider: e.provider,
            model: e.model,
            estimated_tokens: usage.estimated_tokens,
            window_tokens: e.context_window,
            window_source: e.window_source.into(),
            usage_ratio: ratio,
            level: level.into(),
            watermark_warn: wm.warn,
            watermark_alert: wm.alert,
            watermark_emergency: wm.emergency,
            frame_count: usage.frame_count,
            last_checkpoint_seq: usage.last_checkpoint_seq,
            calibrated: factor.is_some(),
            can_compact: matches!(level, Level::Alert | Level::Emergency),
        })
    }
}

// —— 期 B：换气（FFI 10）——

/// 一次检查点压缩的结果。契约见 `UI-CONTRACT.md` §1.11。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CompactReport {
    pub compacted: bool,
    /// 写了：触发原因；没写：跳过原因（`below-min-frames` / `no-safe-cut-point`）。
    pub reason: String,
    pub summary_seq: Option<u64>,
    pub covered_from_seq: Option<u64>,
    pub covered_to_seq: Option<u64>,
    pub tail_start_seq: Option<u64>,
    pub compacted_frames: u32,
    pub kept_tail_frames: u32,
    pub before_tokens: u64,
    pub after_tokens: u64,
    pub saved_tokens: u64,
    pub used_model: bool,
    /// 想用模型但退回了规则版的原因。
    pub degrade_reason: Option<String>,
}

impl From<soul_core::compact::CompactOutcome> for CompactReport {
    fn from(o: soul_core::compact::CompactOutcome) -> Self {
        CompactReport {
            compacted: o.compacted,
            reason: o.reason,
            summary_seq: o.summary_seq,
            covered_from_seq: o.covered_from_seq,
            covered_to_seq: o.covered_to_seq,
            tail_start_seq: o.tail_start_seq,
            compacted_frames: o.compacted_frames,
            kept_tail_frames: o.kept_tail_frames,
            before_tokens: o.before_tokens,
            after_tokens: o.after_tokens,
            saved_tokens: o.saved_tokens,
            used_model: o.used_model,
            degrade_reason: o.degrade_reason,
        }
    }
}

/// 换气期间占住这个会话（不开新回合、不归档删除），结束时（含被取消）放开。
/// 回合后的规则压缩（`turns::run_post_turn`，soul_compact 登记的）也用它。
pub(crate) struct CompactingGuard {
    pub(crate) inner: std::sync::Arc<crate::engine::Inner>,
    pub(crate) sid: String,
}

impl Drop for CompactingGuard {
    fn drop(&mut self) {
        self.inner.compacting.lock().unwrap_or_else(|p| p.into_inner()).remove(&self.sid);
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 手动换气（肺活量微条上的按钮）。`use_model = false` 是纯规则版（电脑端 `POST /api/context/huanqi`），
    /// `true` 是两段式（`POST /api/harness/compact`），模型填写失败就退回规则版。
    pub async fn compact_session(&self, session_id: String, use_model: bool) -> Result<CompactReport, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if !self.inner.sessions.exists(&session_id) {
            return Err(SoulError::NotFound { what: format!("会话 {session_id}") });
        }
        {
            // 在 turns 锁里查忙、登记换气：spawn_turn 也是在 turns 锁里查换气的，两边不会同时放行
            let turns = self.inner.turns.lock().unwrap_or_else(|p| p.into_inner());
            let s8 = self.inner.s8_busy.lock().unwrap_or_else(|p| p.into_inner()).contains_key(&session_id);
            let mut compacting = self.inner.compacting.lock().unwrap_or_else(|p| p.into_inner());
            if turns.values().any(|t| t.session_id == session_id) || s8 || compacting.contains(&session_id) {
                return Err(SoulError::busy("TURN_ACTIVE", "这个会话有回合在跑或正在换气，等它结束再换气"));
            }
            compacting.insert(session_id.clone());
        }
        let guard = CompactingGuard { inner: self.inner.clone(), sid: session_id.clone() };
        let inner = self.inner.clone();
        self.inner
            .run_cancellable(move |cancel| async move {
                let _guard = guard;
                // 压缩比例和热尾帧数取换气设置（FFI 11）；电脑端手动入口实际固定 0.5（键名传错了），手机端统一用设置值
                let cfg = inner.agent.config();
                let opts = soul_core::compact::CompactOptions {
                    reason: if use_model { "manual-compact" } else { "manual-lung-huanqi" }.into(),
                    ratio: cfg.compact_ratio,
                    keep_tail_frames: cfg.keep_tail_frames,
                    force: true,
                    model_fill: use_model,
                    ..Default::default()
                };
                let llm = inner.agent.llm.clone();
                let filler = soul_core::agent::backend::BackendFiller(llm.as_ref());
                let work = soul_core::compact::compact_session(&inner.sessions, &session_id, &opts, use_model.then_some(&filler as &dyn soul_core::compact::CheckpointFiller), now_ms());
                // 模型填写也按这个会话用的模型（FFI 17）
                let work = crate::backend::in_session(session_id.clone(), work);
                // 用量记账（FFI 17）：手动换气的模型填写不属于任何回合，回合 id 记空
                let work = crate::usage::scope(crate::usage::RequestCtx::new(&inner, &session_id, "", crate::types::TurnOrigin::User), work);
                tokio::select! {
                    r = work => {
                        let r = r.map(CompactReport::from).map_err(|e| SoulError::Io { detail: e.to_string() })?;
                        if r.compacted {
                            inner.manual_compactions.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        Ok(r)
                    }
                    _ = cancel.cancelled() => Err(SoulError::Cancelled),
                }
            })
            .await
    }
}
// —— 期 D：换气设置、VITAL、工具原文分页（FFI 11）——

/// 换气设置。契约见 `UI-CONTRACT.md` §1.12、§1.17 B；默认值取电脑端 Core `src/config.mjs`。
/// FFI 17 新加的字段都带默认值：Kotlin / Swift 原来的构造不用改，老的 `config/harness.json` 没有这些键也照样读。
#[derive(Debug, Clone, PartialEq, uniffi::Record, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HuanqiSettings {
    pub auto_compact: bool,
    pub watermark_warn: f64,
    pub watermark_alert: f64,
    pub watermark_emergency: f64,
    pub compact_watermark: f64,
    pub compact_ratio: f64,
    pub keep_tail_frames: u32,
    /// 0 表示不封顶，只按模型窗口算（FFI 17）。
    pub context_max_tokens: u64,
    pub turn_fold: bool,
    pub process_guard: bool,
    /// 单回合步数上限（120；0..=500，0 = 不封顶但安全上限 500）。
    #[uniffi(default = 120)]
    pub max_steps: u32,
    /// 同参重复几次提醒（4；2..=50），再多 2 次熔断。
    #[uniffi(default = 4)]
    pub loop_repeat_limit: u32,
    /// 只读工具同批并发（true）。
    #[uniffi(default = true)]
    pub parallel_read_only: bool,
    /// 每步预算的窗口比例（0.90，电脑端 v2.6.1 起；以前 0.80；0.40..=0.95）。
    #[uniffi(default = 0.9)]
    pub budget_ratio: f64,
    /// 回合内自动压缩时让模型提炼检查点（true）。
    #[uniffi(default = true)]
    pub checkpoint_model_fill: bool,
    /// 检查点保留陪伴 / 情绪事件（true；这些事件会随对话发给模型服务）。
    #[uniffi(default = true)]
    pub checkpoint_keep_relational: bool,
    /// 换气停滞检测（true）。
    #[uniffi(default = true)]
    pub stall_detect: bool,
    /// 连续停滞几次中断回合（3；1..=50）。
    #[uniffi(default = 3)]
    pub stall_threshold: u32,
    /// 推理复述上一步的包含度阈值（0.85；0.50..=0.99）。
    #[uniffi(default = 0.85)]
    pub containment_min: f64,
    /// 主动想起（true）。
    #[uniffi(default = true)]
    pub recall_enabled: bool,
    /// 最好的一条分数够这个才放进包尾（0.60；0.34..=1.0）。
    #[uniffi(default = 0.6)]
    pub recall_min_score: f64,
    /// 话题连续停留几轮才放（2；1..=10）。
    #[uniffi(default = 2)]
    pub recall_dwell_turns: u32,
    /// 同一条放过以后几轮内不再放（4；0..=50）。
    #[uniffi(default = 4)]
    pub recall_cooldown_turns: u32,
    /// 行为监督（true；FFI 19，H-01）。阈值保持内核默认，不开放。
    #[uniffi(default = true)]
    pub watchdog_enabled: bool,
}

impl Default for HuanqiSettings {
    fn default() -> Self {
        from_loop(&soul_core::agent::LoopConfig::default())
    }
}

fn from_loop(c: &soul_core::agent::LoopConfig) -> HuanqiSettings {
    HuanqiSettings {
        auto_compact: c.auto_compact,
        watermark_warn: c.watermarks.warn,
        watermark_alert: c.watermarks.alert,
        watermark_emergency: c.watermarks.emergency,
        compact_watermark: c.compact_watermark,
        compact_ratio: c.compact_ratio,
        keep_tail_frames: c.keep_tail_frames as u32,
        context_max_tokens: c.max_tokens,
        turn_fold: c.turn_fold,
        process_guard: c.process_guard,
        max_steps: c.max_steps,
        loop_repeat_limit: c.repeat_limit,
        parallel_read_only: c.parallel_readonly,
        budget_ratio: c.budget_ratio,
        checkpoint_model_fill: c.checkpoint_model_fill,
        checkpoint_keep_relational: c.checkpoint_keep_relational,
        stall_detect: c.stall.enabled,
        stall_threshold: c.stall.threshold,
        containment_min: c.stall.containment_min,
        recall_enabled: c.recall.enabled,
        recall_min_score: c.recall.min_score,
        recall_dwell_turns: c.recall.dwell_turns,
        recall_cooldown_turns: c.recall.cooldown_turns,
        watchdog_enabled: c.watchdog.enabled,
    }
}

fn apply_to(mut c: soul_core::agent::LoopConfig, s: &HuanqiSettings) -> soul_core::agent::LoopConfig {
    c.auto_compact = s.auto_compact;
    c.watermarks = soul_core::agent::window::Watermarks { warn: s.watermark_warn, alert: s.watermark_alert, emergency: s.watermark_emergency };
    c.compact_watermark = s.compact_watermark;
    c.compact_ratio = s.compact_ratio;
    c.keep_tail_frames = s.keep_tail_frames as usize;
    c.max_tokens = s.context_max_tokens;
    c.turn_fold = s.turn_fold;
    c.process_guard = s.process_guard;
    // FFI 17：0 步 = 不封顶，安全上限仍是 hard_safety_cap（500），这里不动它
    c.max_steps = s.max_steps;
    c.repeat_limit = s.loop_repeat_limit;
    c.parallel_readonly = s.parallel_read_only;
    c.budget_ratio = s.budget_ratio;
    c.checkpoint_model_fill = s.checkpoint_model_fill;
    c.checkpoint_keep_relational = s.checkpoint_keep_relational;
    c.stall = soul_core::agent::StallConfig { enabled: s.stall_detect, threshold: s.stall_threshold, containment_min: s.containment_min };
    c.recall = soul_core::agent::RecallConfig {
        enabled: s.recall_enabled,
        min_score: s.recall_min_score,
        dwell_turns: s.recall_dwell_turns,
        cooldown_turns: s.recall_cooldown_turns,
    };
    c.watchdog.enabled = s.watchdog_enabled;
    c
}

/// 逐项校验；不合法就点名字段，整包拒绝。
fn validate_settings(s: &HuanqiSettings) -> Result<(), SoulError> {
    let bad = |field: &str, msg: String| Err(SoulError::invalid("INVALID_INPUT", field, msg));
    let range = |field: &str, v: f64, lo: f64, hi: f64| -> Result<(), SoulError> {
        if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { bad(field, format!("要在 {lo} 到 {hi} 之间（收到 {v}）")) }
    };
    range("watermarkWarn", s.watermark_warn, 0.10, 1.50)?;
    range("watermarkAlert", s.watermark_alert, 0.10, 1.50)?;
    range("watermarkEmergency", s.watermark_emergency, 0.10, 1.50)?;
    if s.watermark_alert < s.watermark_warn + 0.05 - 1e-9 {
        return bad("watermarkAlert", "要比 warn 至少大 0.05".into());
    }
    if s.watermark_emergency < s.watermark_alert + 0.05 - 1e-9 {
        return bad("watermarkEmergency", "要比 alert 至少大 0.05".into());
    }
    range("compactWatermark", s.compact_watermark, 0.30, 0.98)?;
    range("compactRatio", s.compact_ratio, 0.20, 0.85)?;
    let int = |field: &str, v: u64, lo: u64, hi: u64| -> Result<(), SoulError> {
        if (lo..=hi).contains(&v) { Ok(()) } else { bad(field, format!("要在 {lo} 到 {hi} 之间（收到 {v}）")) }
    };
    int("keepTailFrames", u64::from(s.keep_tail_frames), 2, 60)?;
    // FFI 17：0 表示不封顶（只按模型窗口算，`effective_budget` 的 cap = 0）
    if s.context_max_tokens != 0 && !(2000..=1_000_000).contains(&s.context_max_tokens) {
        return bad("contextMaxTokens", format!("要么是 0（只按模型窗口算），要么在 2000 到 1000000 之间（收到 {}）", s.context_max_tokens));
    }
    // —— FFI 17 新字段 ——
    int("maxSteps", u64::from(s.max_steps), 0, u64::from(crate::turns::MAX_STEPS_CAP))?;
    int("loopRepeatLimit", u64::from(s.loop_repeat_limit), 2, 50)?;
    range("budgetRatio", s.budget_ratio, 0.40, 0.95)?;
    int("stallThreshold", u64::from(s.stall_threshold), 1, 50)?;
    range("containmentMin", s.containment_min, 0.50, 0.99)?;
    range("recallMinScore", s.recall_min_score, 0.34, 1.0)?;
    int("recallDwellTurns", u64::from(s.recall_dwell_turns), 1, 10)?;
    int("recallCooldownTurns", u64::from(s.recall_cooldown_turns), 0, 50)?;
    Ok(())
}

fn settings_file(paths: &soul_core::paths::Paths) -> std::path::PathBuf {
    paths.config().join("harness.json")
}

/// `harness.json` 里的预算口径版本键（不进 `HuanqiSettings`，只在文件里）。
/// 2 = 比例默认 0.90 的口径（电脑端 v2.6.1，12-10）。保存设置时写上；没有这个键的是旧文件。
const BUDGET_REV_KEY: &str = "budgetRev";
const BUDGET_REV: u64 = 2;

/// 旧文件迁移（使用者 12-10 拍板）：没有 `budgetRev` 的文件里，`budgetRatio` 正好是旧默认 0.80、
/// 上下文上限也还是旧默认 40000（或没写），说明用户没动过这两项，比例迁到新默认 0.90，上限保持 40000。
/// 和旧默认不一样的，说明用户手动改过，照原样保留。迁移只在读时做，下次保存设置时写上 `budgetRev`，之后不再迁移。
fn migrate_budget(obj: &mut serde_json::Map<String, serde_json::Value>) {
    if obj.contains_key(BUDGET_REV_KEY) {
        return;
    }
    let ratio_is_old_default = obj.get("budgetRatio").and_then(serde_json::Value::as_f64).is_some_and(|r| (r - soul_core::agent::window::LEGACY_BUDGET_RATIO).abs() < 1e-9);
    let cap_is_old_default = obj.get("contextMaxTokens").is_none_or(|v| v.as_u64() == Some(soul_core::agent::window::DEFAULT_CONTEXT_CAP));
    if ratio_is_old_default && cap_is_old_default {
        obj.insert("budgetRatio".into(), serde_json::json!(soul_core::agent::window::BUDGET_RATIO));
        log::info!("harness.json：预算比例是旧默认 0.80、上限没改过，按新默认 0.90 算（下次保存设置时写定）");
    }
}

/// 把 `harness.json` 的内容宽松地读成设置：
/// - 老文件没有的键用默认值；
/// - 整份合法就整份用；
/// - 不然逐个键试：类型不对、越界、和已收下的键冲突（如水位线顺序）的键回落默认值，其余照用；
/// - 不是 JSON 对象就整份用默认值。
fn settings_from_json(bytes: &[u8]) -> HuanqiSettings {
    let mut value: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("harness.json 解析不了（{e}），按默认值");
            return HuanqiSettings::default();
        }
    };
    let Some(obj) = value.as_object_mut() else {
        log::warn!("harness.json 不是对象，按默认值");
        return HuanqiSettings::default();
    };
    migrate_budget(obj);
    let obj = obj.clone();
    if let Ok(s) = serde_json::from_value::<HuanqiSettings>(value.clone())
        && validate_settings(&s).is_ok()
    {
        return s;
    }
    // 按默认值序列化出来的键序逐个收（顺序固定，结果确定）；不认识的键忽略
    let known = serde_json::to_value(HuanqiSettings::default()).ok().and_then(|v| v.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>())).unwrap_or_default();
    let mut accepted = serde_json::Map::new();
    for key in known {
        let Some(v) = obj.get(&key) else { continue };
        let mut trial = accepted.clone();
        trial.insert(key.clone(), v.clone());
        match serde_json::from_value::<HuanqiSettings>(serde_json::Value::Object(trial.clone())) {
            Ok(s) if validate_settings(&s).is_ok() => accepted = trial,
            _ => log::warn!("harness.json 里的 {key} 不合法，这一项按默认值"),
        }
    }
    serde_json::from_value(serde_json::Value::Object(accepted)).unwrap_or_default()
}

/// 引擎打开时用：读 `config/harness.json` 合成回合配置。没有就用默认值；坏了宽松回落（只记日志，不让引擎打不开）。
pub(crate) fn loop_config_from_disk(paths: &soul_core::paths::Paths) -> soul_core::agent::LoopConfig {
    // 新会话的默认权限档单独存在 config/permission.json（FFI 19 E），存换气设置时不会被冲掉
    let base = soul_core::agent::LoopConfig { permission_mode: crate::permission::default_from_disk(paths), ..Default::default() };
    let Ok(bytes) = std::fs::read(settings_file(paths)) else { return base };
    apply_to(base, &settings_from_json(&bytes))
}

/// 工具帧原文的一页。偏移和长度都按字符（Unicode 标量）计。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ToolLogSlice {
    pub session_id: String,
    pub seq: u64,
    /// `tool_call` 或 `tool_result`。
    pub kind: String,
    pub tool_name: Option<String>,
    pub offset: u64,
    pub text: String,
    pub total_chars: u64,
    /// 下一页从哪里开始；读完了是 None。
    pub next_offset: Option<u64>,
}

/// VITAL 聚合页。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct VitalsView {
    pub uptime_secs: u64,
    pub sessions: u32,
    pub archived_sessions: u32,
    pub active_turns: u32,
    pub context: Option<ContextVitals>,
    pub huanqi: HuanqiSettings,
    /// 本进程里回合中自动压缩成功的次数（水位 / 换模型 / 超长 400）。
    pub auto_compactions: u64,
    /// 本进程里手动换气成功的次数。
    pub manual_compactions: u64,
    /// 本进程里过程熔断的次数。
    pub guard_breaks: u64,
    pub autonomy_enabled: bool,
    pub last_doctor_at: Option<String>,
    pub doctor_failed: u32,
    pub doctor_warned: u32,
    pub doctor_pending: u32,
    /// ECHO 2-gram 索引里的检索单元总数（FFI 17）。
    #[uniffi(default = 0)]
    pub index_units: u64,
    /// 索引最近一次提交的时间（`hub/index/meta.json` 的修改时间，本地 ISO 8601）；没建过索引是 None。
    #[uniffi(default = None)]
    pub index_updated_at: Option<String>,
    /// 本进程里换气停滞检测中断回合的次数（FFI 17）。
    #[uniffi(default = 0)]
    pub stall_breaks: u64,
    /// 本进程里主动想起把记忆放进包尾的次数（FFI 17）。
    #[uniffi(default = 0)]
    pub recall_pushes: u64,
}

/// 索引规模与最近提交时间：各来源各分片的单元数求和；时间取 `meta.json` 的修改时间（它是提交点，原子替换）。
fn index_vitals(paths: &soul_core::paths::Paths) -> (u64, Option<String>) {
    let meta = soul_core::echo::ngram::load_meta(paths);
    let units = meta.sources.values().flat_map(|s| s.shards.iter()).map(|s| s.units).sum();
    let at = std::fs::metadata(paths.hub().join("index").join(soul_core::echo::ngram::META_FILE))
        .and_then(|m| m.modified())
        .ok()
        .map(|t| chrono::DateTime::<chrono::Local>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Millis, false));
    (units, at)
}

#[uniffi::export]
impl SoulEngine {
    /// 当前换气设置。
    pub fn huanqi_settings(&self) -> HuanqiSettings {
        from_loop(&self.inner.agent.config())
    }

    /// 整包写入换气设置：先校验，再落 `config/harness.json`（原子写），再换掉回合配置（下一个回合生效）。
    pub fn set_huanqi_settings(&self, settings: HuanqiSettings) -> Result<HuanqiSettings, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        validate_settings(&settings)?;
        // 写上预算口径版本：之后读这个文件不再做旧默认迁移（用户这次显式存的 0.80 就是 0.80）
        let mut doc = serde_json::to_value(&settings).map_err(|e| SoulError::internal(e.to_string()))?;
        if let Some(o) = doc.as_object_mut() {
            o.insert(BUDGET_REV_KEY.into(), serde_json::json!(BUDGET_REV));
        }
        let mut bytes = serde_json::to_vec_pretty(&doc).map_err(|e| SoulError::internal(e.to_string()))?;
        bytes.push(b'\n');
        let path = settings_file(&self.inner.paths);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        soul_core::fsx::atomic_write(&path, &bytes)?;
        self.inner.agent.set_config(apply_to(self.inner.agent.config(), &settings));
        Ok(self.huanqi_settings())
    }

    /// VITAL 聚合：引擎、会话、换气、自主、体检。给了会话就带上它的水位；会话不存在时 `context` 为 None。
    pub fn vitals(&self, session_id: Option<String>) -> VitalsView {
        let inner = &self.inner;
        let stats = inner.agent.stats();
        let doctor = inner.last_doctor.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let (index_units, index_updated_at) = index_vitals(&inner.paths);
        VitalsView {
            index_units,
            index_updated_at,
            stall_breaks: stats.stall_breaks,
            recall_pushes: stats.recall_pushes,
            uptime_secs: inner.opened_at.elapsed().as_secs(),
            sessions: inner.sessions.list().map(|l| l.len() as u32).unwrap_or(0),
            archived_sessions: inner.archive.list().map(|l| l.len() as u32).unwrap_or(0),
            active_turns: inner.turns.lock().map(|t| t.len() as u32).unwrap_or(0),
            context: session_id.and_then(|sid| self.context_vitals(sid).ok()),
            huanqi: self.huanqi_settings(),
            auto_compactions: stats.auto_compactions,
            manual_compactions: inner.manual_compactions.load(std::sync::atomic::Ordering::Relaxed),
            guard_breaks: stats.guard_breaks,
            autonomy_enabled: crate::p4::autonomy_settings_of(inner).enabled,
            last_doctor_at: doctor.as_ref().map(|d| d.0.clone()),
            doctor_failed: doctor.as_ref().map(|d| d.1.error).unwrap_or(0),
            doctor_warned: doctor.as_ref().map(|d| d.1.warn).unwrap_or(0),
            doctor_pending: doctor.as_ref().map(|d| d.1.pending).unwrap_or(0),
        }
    }

    /// 按页读一条工具帧的完整原文（工具卡片的「展开全文」）。`max_chars` 夹在 1..=16000。
    pub fn tool_log_slice(&self, session_id: String, seq: u64, offset: u64, max_chars: u32) -> Result<ToolLogSlice, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(SoulError::NotFound { what: format!("会话 {session_id}") });
        };
        let frames = store.load(&session_id).map_err(|e| SoulError::Io { detail: e.to_string() })?;
        let Some(f) = frames.into_iter().find(|f| f.seq == seq) else {
            return Err(SoulError::NotFound { what: format!("{session_id}#{seq}") });
        };
        let full = match f.kind.as_str() {
            "tool_result" => soul_core::agent::context::content_string(f.fields.get("content")),
            "tool_call" => f.fields.get("args").map(soul_core::agent::context::canonical_json).unwrap_or_default(),
            other => return Err(SoulError::invalid("NOT_TOOL_FRAME", "seq", format!("seq={seq} 是 {other} 帧，不是工具帧"))),
        };
        let total = full.chars().count() as u64;
        let take = u64::from(max_chars.clamp(1, 16_000));
        let start = offset.min(total);
        let text: String = full.chars().skip(start as usize).take(take as usize).collect();
        let end = start + text.chars().count() as u64;
        Ok(ToolLogSlice {
            session_id,
            seq,
            kind: f.kind.clone(),
            tool_name: f.fields.get("name").and_then(|v| v.as_str()).map(str::to_string),
            offset: start,
            text,
            total_chars: total,
            next_offset: (end < total).then_some(end),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratio_cap(json: &str) -> (f64, u64) {
        let s = settings_from_json(json.as_bytes());
        (s.budget_ratio, s.context_max_tokens)
    }

    /// 预算口径迁移（使用者 12-10 拍板的折中方案）：旧文件里比例和上限都还是旧默认（0.80 / 40000）才迁到 0.90，上限不动；
    /// 用户改过的照原样；保存过新口径（带 budgetRev）的不再迁移；没写比例的老文件直接用新默认。
    #[test]
    fn budget_migration_only_touches_untouched_defaults() {
        assert_eq!(ratio_cap(r#"{"budgetRatio":0.8,"contextMaxTokens":40000}"#), (0.9, 40_000), "两项都是旧默认：迁移");
        assert_eq!(ratio_cap(r#"{"budgetRatio":0.8}"#), (0.9, 40_000), "上限没写：也算没改过");
        assert_eq!(ratio_cap(r#"{"budgetRatio":0.8,"contextMaxTokens":60000}"#), (0.8, 60_000), "上限改过：照原样");
        assert_eq!(ratio_cap(r#"{"budgetRatio":0.8,"contextMaxTokens":0}"#), (0.8, 0), "取消了上限：照原样");
        assert_eq!(ratio_cap(r#"{"budgetRatio":0.85,"contextMaxTokens":40000}"#), (0.85, 40_000), "比例改过：照原样");
        assert_eq!(ratio_cap(r#"{"budgetRatio":0.8,"contextMaxTokens":40000,"budgetRev":2}"#), (0.8, 40_000), "新口径下显式存的 0.80");
        assert_eq!(ratio_cap(r#"{"keepTailFrames":6}"#), (0.9, 40_000), "FFI 17 之前的老文件没有比例：新默认");
        assert_eq!(HuanqiSettings::default().budget_ratio, 0.9);
        assert_eq!(HuanqiSettings::default().context_max_tokens, 40_000, "手机端默认仍封顶 40000");
    }
}