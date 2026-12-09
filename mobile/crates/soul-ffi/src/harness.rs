//! FFI 8（对齐电脑端 2.5.0 期 A）：逐模型配置与上下文水位。契约见 `UI-CONTRACT.md` §1.10。
//!
//! 只做类型映射；合成规则在 `soul_llm::model_profile`，预算与水位在 `soul_core::agent::window`。

use soul_core::agent::window::{DEFAULT_CONTEXT_CAP, Level, Watermarks, effective_budget, usage_ratio, window_usage};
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

/// 这个模型每一步的预算（上下文上限期 D 才开放设置，现在是默认值）。
fn budget_of(e: &EffectiveModel) -> u64 {
    effective_budget(e.context_window, u64::from(e.max_output_tokens), DEFAULT_CONTEXT_CAP)
}

fn view(e: EffectiveModel, ov: Option<LlmModelOverride>) -> ModelProfileView {
    let budget_tokens = budget_of(&e);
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
    /// 当前选中的模型收不收图片（`start_turn` 的门禁）。
    pub(crate) fn current_supports_vision(&self) -> bool {
        let (p, m) = self.inner.llm.current_model();
        self.inner.llm.effective(&p, &m).map(|(e, _)| e.supports_vision).unwrap_or(false)
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 某个模型生效后的能力和预算（覆写 > 预设 > 保守默认）。
    pub fn model_profile(&self, provider: String, model: String) -> Result<ModelProfileView, SoulError> {
        let (e, ov) = self.inner.llm.effective(&provider, &model)?;
        Ok(view(e, ov))
    }

    /// 写入一个模型的覆写；任一项越界整包拒绝。全部字段都为空等于清除。
    pub fn set_model_override(&self, input: ModelOverride) -> Result<ModelProfileView, SoulError> {
        self.inner.writable()?;
        let clean = validate_override(&to_llm(&input)).map_err(|e| SoulError::invalid("INVALID_INPUT", e.field, e.message))?;
        self.inner.llm.put_model_override(&input.provider, &input.model, Some(clean))?;
        self.model_profile(input.provider, input.model)
    }

    /// 删掉一个模型的全部覆写；本来就没有也不报错。
    pub fn clear_model_override(&self, provider: String, model: String) -> Result<ModelProfileView, SoulError> {
        self.inner.writable()?;
        self.inner.llm.put_model_override(&provider, &model, None)?;
        self.model_profile(provider, model)
    }

    /// 会话的上下文水位，按当前选中的模型算（口径同电脑端 `GET /api/context/vitals`）。
    pub fn context_vitals(&self, session_id: String) -> Result<ContextVitals, SoulError> {
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(SoulError::NotFound { what: format!("会话 {session_id}") });
        };
        let frames = store.load(&session_id).map_err(|e| SoulError::Io { detail: e.to_string() })?;
        let (p, m) = self.inner.llm.current_model();
        let (e, _) = self.inner.llm.effective(&p, &m)?;
        let mut usage = window_usage(&frames);
        // 期 B：这个模型在本进程里用真实 usage 校准过，就把估算乘上校准因子
        let factor = self.inner.agent.calibration(&self.inner.llm.step_profile().key);
        if let Some(f) = factor {
            usage.estimated_tokens = (usage.estimated_tokens as f64 * f).ceil() as u64;
        }
        let wm = Watermarks::default();
        let ratio = usage_ratio(usage.estimated_tokens, e.context_window);
        let level = wm.level(ratio);
        Ok(ContextVitals {
            session_id,
            budget_tokens: budget_of(&e),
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
struct CompactingGuard {
    inner: std::sync::Arc<crate::engine::Inner>,
    sid: String,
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
                let opts = soul_core::compact::CompactOptions {
                    reason: if use_model { "manual-compact" } else { "manual-lung-huanqi" }.into(),
                    force: true,
                    model_fill: use_model,
                    ..Default::default()
                };
                let llm = inner.agent.llm.clone();
                let filler = soul_core::agent::backend::BackendFiller(llm.as_ref());
                let work = soul_core::compact::compact_session(&inner.sessions, &session_id, &opts, use_model.then_some(&filler as &dyn soul_core::compact::CheckpointFiller), now_ms());
                tokio::select! {
                    r = work => r.map(CompactReport::from).map_err(|e| SoulError::Io { detail: e.to_string() }),
                    _ = cancel.cancelled() => Err(SoulError::Cancelled),
                }
            })
            .await
    }
}