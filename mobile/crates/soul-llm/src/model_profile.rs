//! 逐模型配置：用户覆写 + 预设，合成「这个模型实际怎么用」（移植电脑端 2.5.0
//! `src/llm/providers.mjs` 的 `normalizeModelOverrideEntry`、`mergeModelProfile`，
//! 以及 `src/llm/context-window.mjs` 的 `resolveEffectiveContextWindow`）。
//!
//! 窗口的优先级（照电脑端 v4.2.4 `context-window.mjs` 的 `resolveEffectiveContextWindow`，FFI 19 §1.19 F）：
//! 1. 「供应商 + 模型」的覆写（电脑端 providers[pid].modelOverrides[mid] / models[{id, contextWindow}]）→ User；
//! 2. 只写模型名、不分供应商的覆写（电脑端 llm.modelOverrides[mid]、llm.modelWindows[mid]）→ User；
//! 3. 供应商级默认窗口（电脑端 providers[pid].contextWindow）→ User；
//! 4. 上游探测到的真实窗口（`/models` 的 context_length、Gemini 的 inputTokenLimit……，见 [`crate::probe::extract_context_window`]）→ Upstream；
//! 5. 内置预设精确匹配 → Preset；
//! 6. 默认 1M → Default。
//!
//! 前三项在电脑端都算 user 类，所以都排在上游前面。电脑端的全局 `llm.contextWindow`（2b）手机不做：和 `context.maxTokens` 重复。
//! 其余字段（输出上限、图片、思考）：「供应商 + 模型」的覆写逐项优先，没写的项再看只写模型名的覆写，再看预设。
//! - 窗口：都没有就按默认 1M，和电脑端一样，不用名称推断出来的 128K。
//! - 图片：没有任何声明时按名称推断（预设表外的 gpt-4o、claude、gemini 等）；推断不出就当不收图片。
//! - 请求里的 `max_tokens`：有覆写用覆写，否则 4096（电脑端运行时也是全局默认值，预设的上限只给界面当滑块上界）。

use crate::presets::{ModelInfo, lookup_preset_model, normalize_reasoning_effort, resolve_static_model_info};

pub const DEFAULT_CONTEXT_WINDOW: u64 = 1_048_576;
pub const MIN_CONTEXT_WINDOW: u64 = 2048;
pub const MAX_CONTEXT_WINDOW: u64 = 10_000_000;
pub const DEFAULT_MAX_OUTPUT: u32 = 4096;
pub const MIN_MAX_OUTPUT: u32 = 256;
pub const MAX_MAX_OUTPUT: u32 = 1_048_576;
/// 覆写里能选的思考挡位（`off` 不算挡位，用 `supports_reasoning = false` 表达）。
pub const EFFORT_LEVELS: [&str; 4] = ["low", "medium", "high", "max"];

/// 一个模型的用户覆写。`None` 表示这一项不覆写。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelOverride {
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u32>,
    pub supports_vision: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub reasoning_efforts: Option<Vec<String>>,
    pub default_reasoning_effort: Option<String>,
    pub disable_thinking_compat: Option<bool>,
}

impl ModelOverride {
    pub fn is_empty(&self) -> bool {
        *self == ModelOverride::default()
    }
}

/// 覆写里哪一项不合法：`field` 用界面那一侧的字段名（camelCase）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverrideError {
    pub field: &'static str,
    pub message: String,
}

fn bad(field: &'static str, message: impl Into<String>) -> OverrideError {
    OverrideError { field, message: message.into() }
}

/// 校验并归一化覆写：越界就报错（整包拒绝，不静默钳制）；挡位去重、保留顺序。
pub fn validate_override(raw: &ModelOverride) -> Result<ModelOverride, OverrideError> {
    let mut out = raw.clone();
    if let Some(w) = raw.context_window
        && !(MIN_CONTEXT_WINDOW..=MAX_CONTEXT_WINDOW).contains(&w)
    {
        return Err(bad("contextWindow", format!("上下文窗口要在 {MIN_CONTEXT_WINDOW} 到 {MAX_CONTEXT_WINDOW} 之间（收到 {w}）")));
    }
    if let Some(m) = raw.max_output_tokens
        && !(MIN_MAX_OUTPUT..=MAX_MAX_OUTPUT).contains(&m)
    {
        return Err(bad("maxOutputTokens", format!("最大输出要在 {MIN_MAX_OUTPUT} 到 {MAX_MAX_OUTPUT} 之间（收到 {m}）")));
    }
    if let Some(list) = &raw.reasoning_efforts {
        let mut effs: Vec<String> = Vec::new();
        for e in list {
            let n = normalize_reasoning_effort(e);
            if !EFFORT_LEVELS.contains(&n) {
                return Err(bad("reasoningEfforts", format!("思考挡位只能是 low / medium / high / max（收到 {e:?}）")));
            }
            if !effs.iter().any(|x| x == n) {
                effs.push(n.to_string());
            }
        }
        if out.supports_reasoning.is_none() {
            out.supports_reasoning = Some(!effs.is_empty());
        }
        out.reasoning_efforts = Some(effs);
    }
    if let Some(d) = &raw.default_reasoning_effort {
        match normalize_reasoning_effort(d) {
            "" => return Err(bad("defaultReasoningEffort", format!("默认挡位只能是 off / low / medium / high / max（收到 {d:?}）"))),
            n => out.default_reasoning_effort = Some(n.to_string()),
        }
    }
    Ok(out)
}

/// 窗口来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSource {
    /// 用户写的：「供应商 + 模型」的覆写、只写模型名的覆写、供应商级默认窗口。
    User,
    /// 探测时从上游接口取到的。
    Upstream,
    Preset,
    Default,
}

/// 一个模型合成后的样子。
#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveModel {
    pub provider: String,
    pub model: String,
    pub name: String,
    pub context_window: u64,
    pub window_source: WindowSource,
    /// 请求里实际发的 `max_tokens`。
    pub max_output_tokens: u32,
    /// 预设给的输出上限（界面滑块的上界）；预设没命中就不知道。
    pub max_output_limit: Option<u32>,
    pub supports_vision: bool,
    pub supports_reasoning: bool,
    pub reasoning_efforts: Vec<String>,
    /// 不支持思考时是 `off`。
    pub default_reasoning_effort: String,
    pub disable_thinking_compat: bool,
}

/// 窗口和覆写的其余来源（FFI 19 §1.19 F），都可以没有。
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowInputs<'a> {
    /// 只写模型名、不分供应商的覆写（已校验）。
    pub global_override: Option<&'a ModelOverride>,
    /// 供应商级默认窗口。
    pub provider_window: Option<u64>,
    /// 探测时从上游取到的窗口。
    pub upstream_window: Option<u64>,
}

/// 窗口在合法范围里才用（电脑端 validPositiveWindow），否则当没有。
fn valid_window(w: Option<u64>) -> Option<u64> {
    w.filter(|w| (MIN_CONTEXT_WINDOW..=MAX_CONTEXT_WINDOW).contains(w))
}

/// 两层覆写逐项合并：`specific`（供应商 + 模型）写了的项优先，没写的项取 `global`（只写模型名）。
pub fn layered_override(specific: Option<&ModelOverride>, global: Option<&ModelOverride>) -> ModelOverride {
    let s = specific.cloned().unwrap_or_default();
    let Some(g) = global else { return s };
    ModelOverride {
        context_window: s.context_window.or(g.context_window),
        max_output_tokens: s.max_output_tokens.or(g.max_output_tokens),
        supports_vision: s.supports_vision.or(g.supports_vision),
        supports_reasoning: s.supports_reasoning.or(g.supports_reasoning),
        reasoning_efforts: s.reasoning_efforts.or_else(|| g.reasoning_efforts.clone()),
        default_reasoning_effort: s.default_reasoning_effort.or_else(|| g.default_reasoning_effort.clone()),
        disable_thinking_compat: s.disable_thinking_compat.or(g.disable_thinking_compat),
    }
}

/// 合成，只看「供应商 + 模型」的覆写（没有别的来源时；同 [`effective_model_with`] 传空的 [`WindowInputs`]）。
pub fn effective_model(provider: &str, model: &str, ov: Option<&ModelOverride>) -> EffectiveModel {
    effective_model_with(provider, model, ov, WindowInputs::default())
}

/// 合成：覆写 > 预设（> 名称推断）> 保守默认；窗口按模块说明的六级优先级。
pub fn effective_model_with(provider: &str, model: &str, ov: Option<&ModelOverride>, inputs: WindowInputs<'_>) -> EffectiveModel {
    let preset: Option<ModelInfo> = lookup_preset_model(provider, model);
    let base = preset.clone().unwrap_or_else(|| resolve_static_model_info(provider, model));
    // 1、2：layered_override 按先后合好（供应商 + 模型 > 只写模型名）
    let ov = layered_override(ov, inputs.global_override);
    let (context_window, window_source) = if let Some(w) = valid_window(ov.context_window) {
        (w, WindowSource::User)
    } else if let Some(w) = valid_window(inputs.provider_window) {
        (w, WindowSource::User)
    } else if let Some(w) = valid_window(inputs.upstream_window) {
        (w, WindowSource::Upstream)
    } else if let Some(p) = preset.as_ref().filter(|p| p.context_window >= MIN_CONTEXT_WINDOW) {
        (p.context_window, WindowSource::Preset)
    } else {
        (DEFAULT_CONTEXT_WINDOW, WindowSource::Default)
    };
    let supports_vision = ov
        .supports_vision
        .unwrap_or_else(|| base.input_modalities.as_ref().is_some_and(|m| m.iter().any(|x| x == "image")));
    let supports_reasoning = ov
        .supports_reasoning
        .or_else(|| ov.reasoning_efforts.as_ref().map(|e| !e.is_empty()))
        .unwrap_or(base.supports_reasoning || base.reasoning.is_some());
    let reasoning_efforts: Vec<String> = if !supports_reasoning {
        Vec::new()
    } else if let Some(e) = ov.reasoning_efforts.as_ref().filter(|e| !e.is_empty()) {
        e.clone()
    } else if let Some(r) = base.reasoning.as_ref().filter(|r| !r.efforts.is_empty()) {
        r.efforts.clone()
    } else {
        EFFORT_LEVELS.iter().map(|s| s.to_string()).collect()
    };
    let default_reasoning_effort = if !supports_reasoning {
        "off".to_string()
    } else if let Some(d) = ov.default_reasoning_effort.clone().filter(|d| !d.is_empty()) {
        d
    } else if let Some(r) = base.reasoning.as_ref().filter(|r| !r.default_effort.is_empty()) {
        r.default_effort.clone()
    } else if reasoning_efforts.iter().any(|e| e == "medium") {
        "medium".to_string()
    } else {
        reasoning_efforts.first().cloned().unwrap_or_else(|| "off".to_string())
    };
    EffectiveModel {
        provider: provider.to_string(),
        model: model.to_string(),
        name: if base.name.is_empty() { model.to_string() } else { base.name.clone() },
        context_window,
        window_source,
        max_output_tokens: ov.max_output_tokens.unwrap_or(DEFAULT_MAX_OUTPUT),
        max_output_limit: preset.map(|p| p.max_tokens.min(u32::MAX as u64) as u32),
        supports_vision,
        supports_reasoning,
        reasoning_efforts,
        default_reasoning_effort,
        disable_thinking_compat: ov.disable_thinking_compat.unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_resolution_order() {
        // 预设命中：用预设
        let p = effective_model("deepseek-official", "deepseek-chat", None);
        assert_eq!(p.window_source, WindowSource::Preset);
        assert!(p.context_window >= MIN_CONTEXT_WINDOW);
        assert_eq!(p.max_output_tokens, DEFAULT_MAX_OUTPUT, "请求里的 max_tokens 默认 4096，预设上限只给界面");
        assert_eq!(p.max_output_limit, Some(8192));
        // 预设没命中：默认 1M，不用名称推断的 128K（同电脑端）
        let d = effective_model("my-relay", "my-model", None);
        assert_eq!((d.context_window, d.window_source, d.max_output_limit), (DEFAULT_CONTEXT_WINDOW, WindowSource::Default, None));
        assert!(!d.supports_vision, "不认识的模型不猜图片");
        // 用户覆写最优先
        let ov = ModelOverride { context_window: Some(32_768), max_output_tokens: Some(2048), ..Default::default() };
        let u = effective_model("deepseek-official", "deepseek-chat", Some(&ov));
        assert_eq!((u.context_window, u.window_source, u.max_output_tokens), (32_768, WindowSource::User, 2048));
    }

    /// FFI 19 §1.19 F：六级优先级，一级一级拿掉看下一级接上；不合法的窗口当没有；其余字段逐项合并。
    #[test]
    fn six_level_window_order() {
        let specific = ModelOverride { context_window: Some(40_000), ..Default::default() };
        let global = ModelOverride { context_window: Some(50_000), max_output_tokens: Some(3000), supports_vision: Some(true), ..Default::default() };
        let all = WindowInputs { global_override: Some(&global), provider_window: Some(60_000), upstream_window: Some(70_000) };
        let w = |ov: Option<&ModelOverride>, i: WindowInputs<'_>| {
            let e = effective_model_with("deepseek-official", "deepseek-chat", ov, i);
            (e.context_window, e.window_source)
        };
        assert_eq!(w(Some(&specific), all), (40_000, WindowSource::User), "1. 供应商 + 模型的覆写");
        assert_eq!(w(None, all), (50_000, WindowSource::User), "2. 只写模型名的覆写");
        assert_eq!(w(None, WindowInputs { global_override: None, ..all }), (60_000, WindowSource::User), "3. 供应商级");
        assert_eq!(w(None, WindowInputs { upstream_window: Some(70_000), ..Default::default() }), (70_000, WindowSource::Upstream), "4. 上游");
        assert_eq!(w(None, WindowInputs::default()).1, WindowSource::Preset, "5. 预设");
        let d = effective_model_with("my-relay", "my-model", None, WindowInputs::default());
        assert_eq!((d.context_window, d.window_source), (DEFAULT_CONTEXT_WINDOW, WindowSource::Default), "6. 默认");
        // 不合法的（太小、太大）当没有，落到下一级
        let bad = WindowInputs { provider_window: Some(100), upstream_window: Some(MAX_CONTEXT_WINDOW + 1), ..Default::default() };
        assert_eq!(w(None, bad).1, WindowSource::Preset);
        // 其余字段：供应商 + 模型写了的优先，没写的取只写模型名的
        let mix = ModelOverride { max_output_tokens: Some(2000), ..Default::default() };
        let e = effective_model_with("my-relay", "my-model", Some(&mix), WindowInputs { global_override: Some(&global), ..Default::default() });
        assert_eq!((e.max_output_tokens, e.supports_vision, e.context_window), (2000, true, 50_000));
        // 不传别的来源时和以前的 effective_model 一样
        assert_eq!(effective_model("deepseek-official", "deepseek-chat", Some(&specific)), effective_model_with("deepseek-official", "deepseek-chat", Some(&specific), WindowInputs::default()));
    }

    #[test]
    fn vision_and_reasoning_merge() {
        // 名称推断出来的图片能力
        assert!(effective_model("my-relay", "relay-gpt-4o-x", None).supports_vision);
        // 覆写关掉 / 打开
        let off = ModelOverride { supports_vision: Some(false), ..Default::default() };
        assert!(!effective_model("my-relay", "relay-gpt-4o-x", Some(&off)).supports_vision);
        let on = ModelOverride { supports_vision: Some(true), ..Default::default() };
        assert!(effective_model("my-relay", "my-model", Some(&on)).supports_vision);

        // 不支持思考：挡位空、默认 off
        let none = ModelOverride { supports_reasoning: Some(false), ..Default::default() };
        let n = effective_model("deepseek-official", "deepseek-flash", Some(&none));
        assert!(n.reasoning_efforts.is_empty() && n.default_reasoning_effort == "off");
        // 覆写挡位与默认挡
        let ov = validate_override(&ModelOverride {
            reasoning_efforts: Some(vec!["High".into(), "low".into(), "high".into()]),
            default_reasoning_effort: Some("LOW".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(ov.reasoning_efforts.as_deref(), Some(&["high".to_string(), "low".to_string()][..]), "去重、保留顺序、归一化");
        assert_eq!(ov.supports_reasoning, Some(true), "给了挡位就算支持");
        let m = effective_model("my-relay", "my-model", Some(&ov));
        assert_eq!((m.reasoning_efforts.clone(), m.default_reasoning_effort.as_str()), (vec!["high".to_string(), "low".to_string()], "low"));
        // 不认识的思考模型：默认四档，默认 medium
        let r = effective_model("my-relay", "relay-qwen3-x", None);
        assert!(r.supports_reasoning && r.default_reasoning_effort == "medium" && r.reasoning_efforts.len() == 4);
    }

    #[test]
    fn override_validation_rejects_out_of_range() {
        let e = |o: ModelOverride| validate_override(&o).unwrap_err().field;
        assert_eq!(e(ModelOverride { context_window: Some(1024), ..Default::default() }), "contextWindow");
        assert_eq!(e(ModelOverride { context_window: Some(MAX_CONTEXT_WINDOW + 1), ..Default::default() }), "contextWindow");
        assert_eq!(e(ModelOverride { max_output_tokens: Some(100), ..Default::default() }), "maxOutputTokens");
        assert_eq!(e(ModelOverride { reasoning_efforts: Some(vec!["off".into()]), ..Default::default() }), "reasoningEfforts");
        assert_eq!(e(ModelOverride { default_reasoning_effort: Some("turbo".into()), ..Default::default() }), "defaultReasoningEffort");
        assert!(validate_override(&ModelOverride { context_window: Some(MIN_CONTEXT_WINDOW), max_output_tokens: Some(MAX_MAX_OUTPUT), ..Default::default() }).is_ok());
        assert!(ModelOverride::default().is_empty());
    }
}
