use crate::models::{
    ConfigViewResponse, FederationHostWorkspace, ModelOverridePayload, ProviderModelProfile,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// 逐模型精细配置草稿（对齐 `POST /api/llm/provider-models` 结构化覆写契约）。
#[derive(Debug, Clone)]
pub struct ModelProfileEditorDraft {
    pub id: String,
    pub label: String,
    pub supports_vision: bool,
    pub context_window_text: String,
    pub context_window_source: String,
    pub max_tokens_text: String,
    pub supports_reasoning: bool,
    pub reasoning_efforts: Vec<String>,
    pub default_reasoning_effort: String,
    pub disable_thinking_compat: bool,
    pub has_custom_override: bool,
}

impl ModelProfileEditorDraft {
    pub fn from_profile(p: &ProviderModelProfile) -> Self {
        let cw = if p.context_window >= 2048 {
            p.context_window
        } else {
            131_072
        };
        let mt = if p.max_tokens >= 256 {
            p.max_tokens
        } else {
            8_192
        };
        Self {
            id: p.id.clone(),
            label: if p.label.trim().is_empty() {
                p.id.clone()
            } else {
                p.label.clone()
            },
            supports_vision: p.effective_supports_vision(),
            context_window_text: format_token_shorthand(cw),
            context_window_source: if p.context_window_source.trim().is_empty() {
                "default".to_string()
            } else {
                p.context_window_source.clone()
            },
            max_tokens_text: format_token_shorthand(mt),
            supports_reasoning: p.supports_reasoning,
            reasoning_efforts: if p.supports_reasoning && p.reasoning_efforts.is_empty() {
                vec!["low".into(), "medium".into(), "high".into()]
            } else {
                p.reasoning_efforts.clone()
            },
            default_reasoning_effort: if !p.supports_reasoning {
                "off".to_string()
            } else if p.default_reasoning_effort.trim().is_empty() {
                "medium".to_string()
            } else {
                p.default_reasoning_effort.clone()
            },
            disable_thinking_compat: p.disable_thinking_compat,
            has_custom_override: p.has_custom_override,
        }
    }

    pub fn fallback_for_id(id: &str) -> Self {
        Self {
            id: id.to_string(),
            label: id.to_string(),
            supports_vision: false,
            context_window_text: "128K".to_string(),
            context_window_source: "default".to_string(),
            max_tokens_text: "8K".to_string(),
            supports_reasoning: false,
            reasoning_efforts: Vec::new(),
            default_reasoning_effort: "off".to_string(),
            disable_thinking_compat: false,
            has_custom_override: false,
        }
    }

    pub fn to_payload(&self) -> ModelOverridePayload {
        let input_modalities = if self.supports_vision {
            vec!["text".to_string(), "image".to_string()]
        } else {
            vec!["text".to_string()]
        };
        let efforts = if self.supports_reasoning {
            if self.reasoning_efforts.is_empty() {
                vec!["low".into(), "medium".into(), "high".into()]
            } else {
                self.reasoning_efforts.clone()
            }
        } else {
            Vec::new()
        };
        let def_effort = if !self.supports_reasoning {
            Some("off".to_string())
        } else if !self.default_reasoning_effort.trim().is_empty()
            && efforts.iter().any(|e| e == &self.default_reasoning_effort)
        {
            Some(self.default_reasoning_effort.clone())
        } else {
            efforts
                .first()
                .cloned()
                .or_else(|| Some("medium".to_string()))
        };
        ModelOverridePayload {
            id: self.id.clone(),
            label: if self.label.trim().is_empty() || self.label == self.id {
                None
            } else {
                Some(self.label.clone())
            },
            input_modalities,
            supports_vision: self.supports_vision,
            context_window: parse_token_shorthand(&self.context_window_text).filter(|&v| v >= 2048),
            max_tokens: parse_token_shorthand(&self.max_tokens_text).filter(|&v| v >= 256),
            supports_reasoning: self.supports_reasoning,
            reasoning_efforts: efforts,
            default_reasoning_effort: def_effort,
            disable_thinking_compat: self.disable_thinking_compat,
        }
    }
}

/// 解析 `64K` / `256k` / `1M` / `1.5M` / `128000` / `1,048,576` 等 Token 简写格式。
pub fn parse_token_shorthand(raw: &str) -> Option<u64> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',' && *c != '_')
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let upper = cleaned.to_ascii_uppercase();
    if let Some(num_str) = upper.strip_suffix('M') {
        let v: f64 = num_str.parse().ok()?;
        if v.is_finite() && v > 0.0 {
            return Some((v * 1_048_576.0).round() as u64);
        }
        return None;
    }
    if let Some(num_str) = upper.strip_suffix('K') {
        let v: f64 = num_str.parse().ok()?;
        if v.is_finite() && v > 0.0 {
            return Some((v * 1024.0).round() as u64);
        }
        return None;
    }
    upper.parse::<u64>().ok().filter(|&v| v > 0)
}

/// 将 Token 数量格式化为可读简写（`1M` / `256K` / `128K` / `8K` / 整数）。
pub fn format_token_shorthand(n: u64) -> String {
    if n == 0 {
        return "0".to_string();
    }
    if n % 1_048_576 == 0 {
        format!("{}M", n / 1_048_576)
    } else if n == 1_000_000 {
        "1M".to_string()
    } else if n % 1024 == 0 && n >= 4096 {
        format!("{}K", n / 1024)
    } else if n % 1000 == 0 && n >= 4000 {
        format!("{}K", n / 1000)
    } else {
        n.to_string()
    }
}

/// AgentSoul 独有灵魂机制设置草稿（换气 / 水位 / 退化守门 / 自主思考 / ECHO & HMM & 墨）。
#[derive(Debug, Clone)]
pub struct SoulMechanismsDraft {
    // ① 换气与上下文压缩
    pub huanqi_enabled: bool,
    pub huanqi_process_guard: bool,
    pub watermark_warn: f32,
    pub watermark_alert: f32,
    pub watermark_emergency: f32,
    pub compact_watermark_ratio: f32,
    pub compact_ratio: f32,
    pub keep_tail_frames: u32,
    pub max_frames: u32,
    pub max_tokens: u64,
    pub window_tokens: u64,
    pub stall_threshold: u32,
    pub containment_min: f32,
    pub auto_patrol_minutes: u32,

    // ② 退化守门与工具约束
    pub deg_low_output_tokens: u32,
    pub deg_same_turn_growth_min: f32,
    pub deg_watch_at: u32,
    pub deg_intervene_at: u32,
    pub deg_break_zero_streak: u32,

    // ③ 自主思考 (Autonomy)
    pub autonomy_enabled: bool,
    pub autonomy_idle_threshold_min: u32,
    pub autonomy_warmup_min: u32,
    pub autonomy_max_runs_per_day: u32,
    pub autonomy_quiet_hours: String,
    pub autonomy_push_to_host: bool,

    // ④ ECHO / HMM 与《墨》记忆
    pub echo_live_enabled: bool,
    pub echo_live_interval_sec: u32,
    pub index_auto_sync: bool,
    pub index_interval_min: u32,
    pub hmm_enabled: bool,
    pub hmm_milestone_delta_threshold: f32,
    pub ledger_enabled: bool,
    pub aurabot_engine: String,

    // UI 折叠与元数据
    pub show_adv_huanqi: bool,
    pub show_adv_degradation: bool,
    pub show_adv_autonomy: bool,
    pub show_adv_memory: bool,
    pub hot_reload_by_key: BTreeMap<String, bool>,
    pub baseline: BTreeMap<String, Value>,
}

impl Default for SoulMechanismsDraft {
    fn default() -> Self {
        Self {
            huanqi_enabled: true,
            huanqi_process_guard: true,
            watermark_warn: 0.55,
            watermark_alert: 0.75,
            watermark_emergency: 0.90,
            compact_watermark_ratio: 0.72,
            compact_ratio: 0.50,
            keep_tail_frames: 8,
            max_frames: 60,
            max_tokens: 120_000,
            window_tokens: 131_072,
            stall_threshold: 4,
            containment_min: 0.85,
            auto_patrol_minutes: 10,
            deg_low_output_tokens: 64,
            deg_same_turn_growth_min: 1.5,
            deg_watch_at: 3,
            deg_intervene_at: 6,
            deg_break_zero_streak: 4,
            autonomy_enabled: false,
            autonomy_idle_threshold_min: 15,
            autonomy_warmup_min: 5,
            autonomy_max_runs_per_day: 8,
            autonomy_quiet_hours: String::new(),
            autonomy_push_to_host: true,
            echo_live_enabled: true,
            echo_live_interval_sec: 15,
            index_auto_sync: true,
            index_interval_min: 10,
            hmm_enabled: true,
            hmm_milestone_delta_threshold: 0.35,
            ledger_enabled: true,
            aurabot_engine: "rust".to_string(),
            show_adv_huanqi: false,
            show_adv_degradation: false,
            show_adv_autonomy: false,
            show_adv_memory: false,
            hot_reload_by_key: BTreeMap::new(),
            baseline: BTreeMap::new(),
        }
    }
}

/// 将界面输入的静默时段文本（空串 / `"2, 7"` / `"2-7"` / `"01:00-07:30"`）
/// 严格转换为后端 `src/config.mjs` 接受的 `null` 或 `[startHour, endHour]`（0..=23 整数数组），
/// 杜绝发送字符串触发 HTTP 400 拒写。
pub(super) fn parse_quiet_hours_to_json(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("null")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed == "关闭"
    {
        return Value::Null;
    }
    let parts: Vec<&str> = trimmed
        .split(|c: char| matches!(c, ',' | '，' | '-' | '~' | '–' | '—') || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() != 2 {
        return Value::Null;
    }
    let parse_hour = |part: &str| -> Option<u64> {
        let head = part.split(':').next()?.trim();
        let h = head.parse::<u64>().ok()?;
        (h <= 23).then_some(h)
    };
    let [p0, p1] = parts.as_slice() else {
        return Value::Null;
    };
    match (parse_hour(p0), parse_hour(p1)) {
        (Some(start), Some(end)) => json!([start, end]),
        _ => Value::Null,
    }
}

impl SoulMechanismsDraft {
    pub fn reset_recommended_defaults(&mut self) {
        let keep_hot = self.hot_reload_by_key.clone();
        let keep_base = self.baseline.clone();
        let show_h = self.show_adv_huanqi;
        let show_d = self.show_adv_degradation;
        let show_a = self.show_adv_autonomy;
        let show_m = self.show_adv_memory;
        *self = Self::default();
        self.hot_reload_by_key = keep_hot;
        self.baseline = keep_base;
        self.show_adv_huanqi = show_h;
        self.show_adv_degradation = show_d;
        self.show_adv_autonomy = show_a;
        self.show_adv_memory = show_m;
    }

    pub fn hydrate_from_config(&mut self, view: &ConfigViewResponse) {
        for group in &view.groups {
            for f in &group.fields {
                let hr = f.hot_reload.unwrap_or(!f.restart);
                self.hot_reload_by_key.insert(f.key.clone(), hr);
                self.baseline.insert(f.key.clone(), f.value.clone());
                let as_f32 = || f.value.as_f64().map(|v| v as f32);
                let as_u32 = || f.value.as_u64().map(|v| v as u32);
                let as_u64 = || f.value.as_u64();
                let as_bool = || f.value.as_bool();
                match f.key.as_str() {
                    "organs.huanqi.enabled" => {
                        if let Some(b) = as_bool() {
                            self.huanqi_enabled = b;
                        }
                    }
                    "huanqi.processGuard" => {
                        if let Some(b) = as_bool() {
                            self.huanqi_process_guard = b;
                        }
                    }
                    "context.watermark.warn" => {
                        if let Some(v) = as_f32() {
                            self.watermark_warn = v.clamp(0.10, 0.95);
                        }
                    }
                    "context.watermark.alert" => {
                        if let Some(v) = as_f32() {
                            self.watermark_alert = v.clamp(0.20, 0.98);
                        }
                    }
                    "context.watermark.emergency" => {
                        if let Some(v) = as_f32() {
                            self.watermark_emergency = v.clamp(0.30, 0.99);
                        }
                    }
                    "context.compactWatermarkRatio" => {
                        if let Some(v) = as_f32() {
                            self.compact_watermark_ratio = v.clamp(0.20, 0.98);
                        }
                    }
                    "context.compactRatio" => {
                        if let Some(v) = as_f32() {
                            self.compact_ratio = v.clamp(0.10, 0.90);
                        }
                    }
                    "context.keepTailFrames" => {
                        if let Some(v) = as_u32() {
                            self.keep_tail_frames = v.clamp(2, 64);
                        }
                    }
                    "context.maxFrames" => {
                        if let Some(v) = as_u32() {
                            self.max_frames = v.clamp(8, 500);
                        }
                    }
                    "context.maxTokens" => {
                        if let Some(v) = as_u64() {
                            self.max_tokens = v.clamp(4096, 2_000_000);
                        }
                    }
                    "context.windowTokens" => {
                        if let Some(v) = as_u64() {
                            self.window_tokens = v.clamp(4096, 2_097_152);
                        }
                    }
                    "organs.huanqi.stallThreshold" => {
                        if let Some(v) = as_u32() {
                            self.stall_threshold = v.clamp(1, 30);
                        }
                    }
                    "organs.huanqi.containmentMin" => {
                        if let Some(v) = as_f32() {
                            self.containment_min = v.clamp(0.50, 0.99);
                        }
                    }
                    "organs.huanqi.autoPatrolMinutes" => {
                        if let Some(v) = as_u32() {
                            self.auto_patrol_minutes = v.clamp(1, 240);
                        }
                    }
                    "organs.degradation.lowOutputTokens" => {
                        if let Some(v) = as_u32() {
                            self.deg_low_output_tokens = v.clamp(8, 2048);
                        }
                    }
                    "organs.degradation.sameTurnGrowthMin" => {
                        if let Some(v) = as_f32() {
                            self.deg_same_turn_growth_min = v.clamp(1.0, 20.0);
                        }
                    }
                    "organs.degradation.watchAt" => {
                        if let Some(v) = as_u32() {
                            self.deg_watch_at = v.clamp(1, 20);
                        }
                    }
                    "organs.degradation.interveneAt" => {
                        if let Some(v) = as_u32() {
                            self.deg_intervene_at = v.clamp(2, 40);
                        }
                    }
                    "organs.degradation.breakZeroStreak" => {
                        if let Some(v) = as_u32() {
                            self.deg_break_zero_streak = v.clamp(1, 20);
                        }
                    }
                    "autonomy.enabled" => {
                        if let Some(b) = as_bool() {
                            self.autonomy_enabled = b;
                        }
                    }
                    "autonomy.idleThresholdMinutes" => {
                        if let Some(v) = as_u32() {
                            self.autonomy_idle_threshold_min = v.clamp(1, 480);
                        }
                    }
                    "autonomy.warmupMinutes" => {
                        if let Some(v) = as_u32() {
                            self.autonomy_warmup_min = v.clamp(0, 120);
                        }
                    }
                    "autonomy.maxRunsPerDay" => {
                        if let Some(v) = as_u32() {
                            self.autonomy_max_runs_per_day = v.clamp(1, 500);
                        }
                    }
                    "autonomy.quietHours" => match &f.value {
                        Value::Null => {
                            self.autonomy_quiet_hours.clear();
                        }
                        Value::Array(arr) => {
                            if let [v0, v1] = arr.as_slice() {
                                if let (Some(start), Some(end)) = (v0.as_u64(), v1.as_u64()) {
                                    if start <= 23 && end <= 23 {
                                        self.autonomy_quiet_hours = format!("{start}, {end}");
                                    }
                                }
                            }
                        }
                        Value::String(s) => {
                            self.autonomy_quiet_hours = s.trim().to_string();
                        }
                        _ => {}
                    },
                    "autonomy.pushToHost" => {
                        if let Some(b) = as_bool() {
                            self.autonomy_push_to_host = b;
                        }
                    }
                    "echoLive.enabled" => {
                        if let Some(b) = as_bool() {
                            self.echo_live_enabled = b;
                        }
                    }
                    "echoLive.intervalSec" => {
                        if let Some(v) = as_u32() {
                            self.echo_live_interval_sec = v.clamp(3, 600);
                        }
                    }
                    "index.autoSync" => {
                        if let Some(b) = as_bool() {
                            self.index_auto_sync = b;
                        }
                    }
                    "index.intervalMin" => {
                        if let Some(v) = as_u32() {
                            self.index_interval_min = v.clamp(1, 240);
                        }
                    }
                    "hmm.enabled" => {
                        if let Some(b) = as_bool() {
                            self.hmm_enabled = b;
                        }
                    }
                    "hmm.milestoneDeltaThreshold" => {
                        if let Some(v) = as_f32() {
                            self.hmm_milestone_delta_threshold = v.clamp(0.05, 1.0);
                        }
                    }
                    "ledger.enabled" => {
                        if let Some(b) = as_bool() {
                            self.ledger_enabled = b;
                        }
                    }
                    "aurabot.engine" => {
                        if let Some(s) = f.value.as_str() {
                            self.aurabot_engine = match s.trim().to_ascii_lowercase().as_str() {
                                "auto" => "auto".to_string(),
                                _ => "rust".to_string(),
                            };
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn build_patch(&self) -> Map<String, Value> {
        let mut all = Map::new();
        let r2 = |v: f32| ((v as f64) * 100.0).round() / 100.0;
        all.insert("organs.huanqi.enabled".into(), json!(self.huanqi_enabled));
        all.insert(
            "huanqi.processGuard".into(),
            json!(self.huanqi_process_guard),
        );
        all.insert(
            "context.watermark.warn".into(),
            json!(r2(self.watermark_warn)),
        );
        all.insert(
            "context.watermark.alert".into(),
            json!(r2(self.watermark_alert)),
        );
        all.insert(
            "context.watermark.emergency".into(),
            json!(r2(self.watermark_emergency)),
        );
        all.insert(
            "context.compactWatermarkRatio".into(),
            json!(r2(self.compact_watermark_ratio)),
        );
        all.insert("context.compactRatio".into(), json!(r2(self.compact_ratio)));
        all.insert(
            "context.keepTailFrames".into(),
            json!(self.keep_tail_frames),
        );
        all.insert("context.maxFrames".into(), json!(self.max_frames));
        all.insert("context.maxTokens".into(), json!(self.max_tokens));
        all.insert("context.windowTokens".into(), json!(self.window_tokens));
        all.insert(
            "organs.huanqi.stallThreshold".into(),
            json!(self.stall_threshold),
        );
        all.insert(
            "organs.huanqi.containmentMin".into(),
            json!(r2(self.containment_min)),
        );
        all.insert(
            "organs.huanqi.autoPatrolMinutes".into(),
            json!(self.auto_patrol_minutes),
        );
        all.insert(
            "organs.degradation.lowOutputTokens".into(),
            json!(self.deg_low_output_tokens),
        );
        all.insert(
            "organs.degradation.sameTurnGrowthMin".into(),
            json!(r2(self.deg_same_turn_growth_min)),
        );
        all.insert(
            "organs.degradation.watchAt".into(),
            json!(self.deg_watch_at),
        );
        all.insert(
            "organs.degradation.interveneAt".into(),
            json!(self.deg_intervene_at),
        );
        all.insert(
            "organs.degradation.breakZeroStreak".into(),
            json!(self.deg_break_zero_streak),
        );
        all.insert("autonomy.enabled".into(), json!(self.autonomy_enabled));
        all.insert(
            "autonomy.idleThresholdMinutes".into(),
            json!(self.autonomy_idle_threshold_min),
        );
        all.insert(
            "autonomy.warmupMinutes".into(),
            json!(self.autonomy_warmup_min),
        );
        all.insert(
            "autonomy.maxRunsPerDay".into(),
            json!(self.autonomy_max_runs_per_day),
        );
        all.insert(
            "autonomy.quietHours".into(),
            parse_quiet_hours_to_json(&self.autonomy_quiet_hours),
        );
        all.insert(
            "autonomy.pushToHost".into(),
            json!(self.autonomy_push_to_host),
        );
        all.insert("echoLive.enabled".into(), json!(self.echo_live_enabled));
        all.insert(
            "echoLive.intervalSec".into(),
            json!(self.echo_live_interval_sec),
        );
        all.insert("index.autoSync".into(), json!(self.index_auto_sync));
        all.insert("index.intervalMin".into(), json!(self.index_interval_min));
        all.insert("hmm.enabled".into(), json!(self.hmm_enabled));
        all.insert(
            "hmm.milestoneDeltaThreshold".into(),
            json!(r2(self.hmm_milestone_delta_threshold)),
        );
        all.insert("ledger.enabled".into(), json!(self.ledger_enabled));
        let normalized_engine = match self.aurabot_engine.trim().to_ascii_lowercase().as_str() {
            "auto" => "auto",
            _ => "rust",
        };
        all.insert("aurabot.engine".into(), json!(normalized_engine));

        if self.baseline.is_empty() {
            return all;
        }
        let mut diff = Map::new();
        for (k, v) in all {
            match self.baseline.get(&k) {
                Some(prev) if prev == &v => {}
                Some(_) => {
                    diff.insert(k, v);
                }
                None => {
                    // 仅当后端已声明过该 key 或从未收到 config_view 时才提交，避免未知键校验报错
                }
            }
        }
        diff
    }
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceFormDraft {
    pub workspace: String,
    pub project_id: String,
    pub workspace_id: String,
    pub default_session_id: String,
    pub auto_heal: bool,
}

impl WorkspaceFormDraft {
    pub(super) fn from_host(hw: &FederationHostWorkspace) -> Self {
        Self {
            workspace: hw.workspace.clone(),
            project_id: hw.project_id.clone(),
            workspace_id: hw.workspace_id.clone(),
            default_session_id: hw.default_session_id.clone(),
            auto_heal: hw.auto_heal,
        }
    }
}

