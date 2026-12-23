use crate::api::{ApiExtEvent, ApiHub};
use crate::models::{
    ConfigSaveResponse, ConfigViewResponse, FederationDeliverResponse, FederationHostWorkspace,
    FederationWorkspacesResponse, HarnessHostItem, HarnessesResponse, HostLinkState, LlmModelInfo,
    LlmProviderInfo, ModelOverridePayload, PairingCodeResponse, PairingStatusResponse,
    ProviderModelProfile, SetupStatusResponse, SoulArkResponse,
};
use crate::notify::panel::{render_notify_settings_tab, NotifySettingsState};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_kit::{
    action_pill_button, bold_text, paint_glass_panel, paint_glass_panel_into_slot, paint_icon,
    paint_radial_glow, status_beacon, toggle_pill_switch, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout,
    Margin, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

fn provider_retry_is_ready(last_fetch_at: Option<Instant>, now: Instant) -> bool {
    last_fetch_at.is_none_or(|last| now.duration_since(last) >= std::time::Duration::from_secs(3))
}

#[cfg(test)]
mod provider_recovery_tests {
    use super::provider_retry_is_ready;
    use std::time::{Duration, Instant};

    #[test]
    fn empty_provider_retries_back_off_for_three_seconds() {
        let started = Instant::now();
        assert!(provider_retry_is_ready(None, started));
        assert!(!provider_retry_is_ready(Some(started), started + Duration::from_millis(2999)));
        assert!(provider_retry_is_ready(Some(started), started + Duration::from_secs(3)));
    }
}

// Wave 2B modules are nested here to respect the main.rs ownership boundary.
#[path = "dev_hub_panel.rs"]
mod dev_hub_panel;
#[path = "plugin_marketplace_ui.rs"]
mod plugin_marketplace_ui;

/// 供零豆腐块自检审计的设置与向导工作台固定中文标签（严禁易乱码 Unicode / Emoji）
#[allow(dead_code)]
pub(crate) const SETTINGS_PANEL_UI_LABELS: &[&str] = &[
    "系统设置、八曜主题与灵魂方舟",
    "刷新配置",
    "模型与核心配置",
    "5 大平台宿主接入 & 专属工作区",
    "手机配对与远程通道",
    "灵魂方舟",
    "八曜旗舰主题中心",
    "星穹液璃 · Astral",
    "天青宋韵 · Celadon",
    "玄曜棱镜 · Prism",
    "深海鲸歌 · Abyssal",
    "前往主题中心",
    "一键重启 Core",
    "当前世界",
    "切换至此世界",
    "保存并原子生效",
    "打开首启 3 步向导",
    "120 步",
    "300 步",
    "无限续航",
    "一键复制 MCP 接入配置",
    "宿主专属通信工作区配置",
    "保存工作区配置",
    "生成 6 位配对码",
    "复制配对码",
    "吊销",
    "全部吊销",
    "1 配置模型",
    "2 宿主一键接入",
    "3 启程",
    "完成并启程",
    "稍后再说",
    "Soul Ark 灵魂方舟迁徙中心",
    "导出灵魂方舟",
    "SHA-256 校验",
    "演练预检 (Dry Run)",
    "执行恢复",
    "零凭据泄露认证",
    "提示音与语音播报",
    "+ 新增自定义供应商",
    "新增自定义供应商",
    "编辑自定义供应商",
    "获取可用模型",
    "全选",
    "取消全选",
    "同步模型",
    "刷新",
    "管理快捷模型",
    "删除自定义供应商",
    "确认删除",
    "全部加入",
    "全部移除",
    "主题中心",
    "打开完整主题中心",
    "探测可用模型",
    "保存模型配置 (热生效)",
    "保存后立即设为当前生效供应商",
    "恢复默认",
    "多模态图片识别",
    "上下文窗口",
    "最大输出 Token",
    "思考强度挡位",
    "跨上游关思考兼容",
    "灵魂机制 · 换气与自治",
    "换气与上下文压缩",
    "退化守门与工具约束",
    "自主思考 (Autonomy)",
    "ECHO / HMM 与《墨》记忆",
    "高级微调",
    "保存生效",
    "恢复推荐默认",
    "热生效",
    "需重启",
    "Live2D 与桌宠浮窗",
    "像素级透明穿透",
    "防误锁强制交互",
    "立即恢复交互",
    "旗舰 60",
    "均衡 30",
    "省电 15",
    "全屏免打扰",
    "老板键",
    "显存预算状态",
    "打开 Web 高级 Live2D 面板",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSubTab {
    ModelAndCore,
    ThemeCenter,
    HostsAndWorkspaces,
    MobilePairing,
    SoulArk,
    Notify,
    DeveloperEcosystem,
}

impl SettingsSubTab {
    pub const ALL: [Self; 6] = [
        Self::ModelAndCore,
        Self::ThemeCenter,
        Self::HostsAndWorkspaces,
        Self::MobilePairing,
        Self::SoulArk,
        Self::Notify,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ModelAndCore => "模型与核心配置",
            Self::ThemeCenter => "主题中心",
            Self::HostsAndWorkspaces => "5 大平台宿主接入 & 专属工作区",
            Self::MobilePairing => "手机配对与远程通道",
            Self::SoulArk => "灵魂方舟",
            Self::Notify => "提示音与语音播报",
            Self::DeveloperEcosystem => "开发者账户与生态",
        }
    }

    #[allow(dead_code)]
    pub fn subtitle_zh(self) -> &'static str {
        match self {
            Self::ModelAndCore => "LLM 供应商、逐模型能力覆写、灵魂换气与自治机制",
            Self::ThemeCenter => "八曜旗舰画廊 · 实时试穿 · 五维混搭 · 社区工坊",
            Self::HostsAndWorkspaces => "5 大平台宿主接入配置与联邦专属工作区",
            Self::MobilePairing => "移动端 6 位配对码与远程通道授权管理",
            Self::SoulArk => "零凭据泄露加密导出、校验与离线恢复",
            Self::Notify => "桌面提示音与语音播报偏好配置",
            Self::DeveloperEcosystem => "开发者账户、高级调试、实时交流与插件社区",
        }
    }

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::ModelAndCore => IconKind::Layers,
            Self::ThemeCenter => IconKind::Sparkles,
            Self::HostsAndWorkspaces => IconKind::FederationMesh,
            Self::MobilePairing => IconKind::Lock,
            Self::SoulArk => IconKind::ArkShield,
            Self::Notify => IconKind::Play,
            Self::DeveloperEcosystem => IconKind::ArkShield,
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::ModelAndCore => tp.accent_primary,
            Self::ThemeCenter => tp.accent_primary,
            Self::HostsAndWorkspaces => tp.semantic_ok,
            Self::MobilePairing => tp.accent_secondary,
            Self::SoulArk => tp.accent_highlight,
            Self::Notify => tp.semantic_warn,
            Self::DeveloperEcosystem => tp.accent_secondary,
        }
    }
}

/// 设置页口语模糊搜索与旧名直达建议项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsSearchSuggestion {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub target_tab: SettingsSubTab,
    pub model_core_section: Option<u8>,
    pub highlight_key: &'static str,
}

/// 按设置页搜索词匹配口语意图与旧名直达建议：
/// - 搜「别念出来 / 别自己说话 / 声音与播报」列出 3 条意图建议并直达通知页高亮对应开关；
/// - 搜「系统体征 / 运行状态」直达灵魂机制与系统体征参数；
/// - 搜「单次任务步数 / 最大步数」直达 `harness_max_steps`。
pub fn match_settings_intent_suggestions(query: &str) -> Vec<SettingsSearchSuggestion> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let has_any = |keys: &[&str]| keys.iter().any(|k| q.contains(k));
    let mut out: Vec<SettingsSearchSuggestion> = Vec::new();

    if has_any(&[
        "别念出来",
        "别自己说话",
        "声音与播报",
        "别念",
        "别说话",
        "闭嘴",
        "静音",
        "提示音",
        "语音播报",
        "朗读",
        "声音",
        "通知",
        "tts",
    ]) {
        out.push(SettingsSearchSuggestion {
            title: "关闭语音播报与智能体提示音（总开关）",
            subtitle: "直达通知页并高亮「启用智能体提示音」，关闭后保留原配置且不再出声",
            target_tab: SettingsSubTab::Notify,
            model_core_section: None,
            highlight_key: "notify_master",
        });
        out.push(SettingsSearchSuggestion {
            title: "任务完成时改为「不响」或「只响一声」",
            subtitle: "直达通知页高亮「任务完成时」，三选一关闭读出文字",
            target_tab: SettingsSubTab::Notify,
            model_core_section: None,
            highlight_key: "notify_done",
        });
        out.push(SettingsSearchSuggestion {
            title: "需要处理时改为「不响」或「只响一声」",
            subtitle: "直达通知页高亮「需要你处理时」，三选一控制提醒方式",
            target_tab: SettingsSubTab::Notify,
            model_core_section: None,
            highlight_key: "notify_attention",
        });
    }

    if has_any(&[
        "系统体征",
        "运行状态",
        "体征",
        "肺活量",
        "换气",
        "水位",
        "退化守门",
        "自主思考",
    ]) {
        out.push(SettingsSearchSuggestion {
            title: "系统体征 · 换气水位与运行状态参数",
            subtitle: "直达「灵魂机制 · 换气与自治」调节肺活量水位、压缩与自主运行守门",
            target_tab: SettingsSubTab::ModelAndCore,
            model_core_section: Some(1),
            highlight_key: "system_vitals",
        });
    }

    if has_any(&[
        "单次任务步数",
        "最大步数",
        "步数上限",
        "步数",
        "harness_max_steps",
        "maxsteps",
        "无限续航",
    ]) {
        out.push(SettingsSearchSuggestion {
            title: "单次任务最大步数 (harness_max_steps)",
            subtitle: "直达「模型与核心配置」并高亮内置 Harness 默认步数上限（120 / 300 / 无限）",
            target_tab: SettingsSubTab::ModelAndCore,
            model_core_section: Some(0),
            highlight_key: "harness_max_steps",
        });
    }

    out
}

/// 根据保存前快照构造真实写回 Core 的撤销补丁（跳过密钥/脱敏占位字段）。
pub(crate) fn build_undo_patch_from_snapshot(
    prev: &ConfigViewResponse,
    current: Option<&ConfigViewResponse>,
    changed_keys: &[String],
) -> Map<String, Value> {
    let mut prev_map: BTreeMap<&str, &Value> = BTreeMap::new();
    for g in &prev.groups {
        for f in &g.fields {
            if f.key.is_empty() || f.key == "llm.apiKey" || f.field_type == "secret" {
                continue;
            }
            if f.value.as_str().is_some_and(|s| s.contains("***")) {
                continue;
            }
            prev_map.insert(f.key.as_str(), &f.value);
        }
    }

    let mut patch = Map::new();
    if !changed_keys.is_empty() {
        for key in changed_keys {
            if let Some(val) = prev_map.get(key.as_str()) {
                patch.insert(key.clone(), (*val).clone());
            }
        }
        return patch;
    }

    if let Some(cur) = current {
        let mut cur_map: BTreeMap<&str, &Value> = BTreeMap::new();
        for g in &cur.groups {
            for f in &g.fields {
                cur_map.insert(f.key.as_str(), &f.value);
            }
        }
        for (k, prev_v) in prev_map {
            if cur_map.get(k) != Some(&prev_v) {
                patch.insert(k.to_string(), prev_v.clone());
            }
        }
    }
    patch
}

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
fn parse_quiet_hours_to_json(raw: &str) -> Value {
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
    match (parse_hour(parts[0]), parse_hour(parts[1])) {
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
                        Value::Array(arr) if arr.len() == 2 => {
                            if let (Some(start), Some(end)) = (arr[0].as_u64(), arr[1].as_u64()) {
                                if start <= 23 && end <= 23 {
                                    self.autonomy_quiet_hours = format!("{start}, {end}");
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
    fn from_host(hw: &FederationHostWorkspace) -> Self {
        Self {
            workspace: hw.workspace.clone(),
            project_id: hw.project_id.clone(),
            workspace_id: hw.workspace_id.clone(),
            default_session_id: hw.default_session_id.clone(),
            auto_heal: hw.auto_heal,
        }
    }
}

/// 过滤空串与历史脏数据 `"[object Object]"`（忽略大小写），避免异常模型 ID 污染快捷列表或配置抽屉。
pub(crate) fn is_clean_model_id(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && !t.eq_ignore_ascii_case("[object object]")
}

/// 严格对齐后端 `PROVIDER_ID_RE` (`^[a-z0-9][a-z0-9_-]{0,47}$`) 校验自定义供应商 ID。
pub fn is_valid_custom_provider_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 48 {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// 宽容规范化自定义供应商 ID：
/// - 优先规范化用户输入（大写转小写、空白转 `-`、保留 `[a-z0-9_-]`、去除首尾分隔符）；
/// - 若用户留空，尝试从显示名称中提取 ASCII 字母/数字推导默认 ID。
pub fn normalize_custom_provider_id(raw_id: &str, display_name: &str) -> String {
    let sanitize = |src: &str| -> String {
        let mut out = String::new();
        let mut last_dash = false;
        for ch in src.trim().chars() {
            let c = ch.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
                out.push(c);
                last_dash = false;
            } else if c == '-' || c.is_whitespace() || c == '.' || c == '/' {
                if !out.is_empty() && !last_dash {
                    out.push('-');
                    last_dash = true;
                }
            }
        }
        let trimmed = out.trim_matches(|c| c == '-' || c == '_');
        trimmed.chars().take(48).collect()
    };
    let from_id = sanitize(raw_id);
    if !from_id.is_empty() {
        return from_id;
    }
    sanitize(display_name)
}

/// 后端 `MAX_PROVIDER_MODELS = 200` 对齐上限。
pub const MAX_SYNCED_PROVIDER_MODELS: usize = 200;

/// Wave 10-B Live2D 与桌宠浮窗只读遥测快照（由 `main.rs` 每帧同步至设置页）。
#[derive(Debug, Clone)]
pub struct PetDesktopSettingsSnapshot {
    pub floating_open: bool,
    pub pixel_passthrough_enabled: bool,
    pub interactive_override: bool,
    pub power_tier: crate::pet_hit_mask::PowerTier,
    pub fullscreen_policy: crate::pet_hit_mask::FullscreenPolicy,
    pub idle_sleep_sec: u64,
    pub boss_key_hidden: bool,
    pub vram_used_kb: u64,
    pub vram_budget_kb: u64,
    pub vram_quality: crate::pet_hit_mask::TextureQuality,
    pub secondary_fx_enabled: bool,
    pub vram_within_budget: bool,
    pub vram_degradation_note: Option<String>,
    pub bubble_queue_len: usize,
    pub bubble_queue_cap: usize,
    pub bubble_dropped_count: u64,
    pub hit_mask_rebuild_count: u64,
    pub last_wake_reason: Option<String>,
}

impl Default for PetDesktopSettingsSnapshot {
    fn default() -> Self {
        Self {
            floating_open: false,
            pixel_passthrough_enabled: false,
            interactive_override: false,
            power_tier: crate::pet_hit_mask::PowerTier::Balanced30,
            fullscreen_policy: crate::pet_hit_mask::FullscreenPolicy::AutoHide,
            idle_sleep_sec: 45,
            boss_key_hidden: false,
            vram_used_kb: 0,
            vram_budget_kb: 256 * 1024,
            vram_quality: crate::pet_hit_mask::TextureQuality::High,
            secondary_fx_enabled: true,
            vram_within_budget: true,
            vram_degradation_note: None,
            bubble_queue_len: 0,
            bubble_queue_cap: 8,
            bubble_dropped_count: 0,
            hit_mask_rebuild_count: 0,
            last_wake_reason: None,
        }
    }
}

/// Live2D 与桌宠浮窗设置区块产出的控制命令（由 `main.rs` 消费并驱动 `pet_hit_mask` 运行时）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetDesktopSettingsAction {
    ToggleFloating,
    SetPixelPassthrough(bool),
    SetInteractiveOverride(bool),
    RestoreInteractiveNow,
    SetPowerTier(crate::pet_hit_mask::PowerTier),
    SetFullscreenPolicy(crate::pet_hit_mask::FullscreenPolicy),
    SetIdleSleepSec(u64),
    ToggleBossKey,
    SetVramBudgetMb(u32),
    EnforceVramBudgetNow,
    PushTestBubble,
    OpenWebLive2dPanel,
}

/// 提示音与语音播报子页（见 notify/panel.rs）与 Live2D 桌宠浮窗状态
pub struct SettingsPanelState {
    pub initialized: bool,
    pub sub_tab: SettingsSubTab,
    pub dev_hub_email: String,
    pub developer_mode_enabled: bool,
    pub highest_debug_enabled: bool,
    pub marketplace_query: String,
    pub dev_hub_post: String,
    pub dev_ecosystem_responses: BTreeMap<String, Value>,
    pub pending_dev_ecosystem_fetches: Vec<(String, String)>,
    pub wizard_open: bool,
    pub wizard_step: u8, // 0, 1, 2

    // 后端快照
    pub config_view: Option<ConfigViewResponse>,
    pub last_config_save: Option<ConfigSaveResponse>,
    pub providers: Vec<LlmProviderInfo>,
    pub models: Vec<LlmModelInfo>,
    pub setup_status: Option<SetupStatusResponse>,
    pub pairing_status: Option<PairingStatusResponse>,
    pub pairing_code: Option<PairingCodeResponse>,
    pub fed_workspaces: Option<FederationWorkspacesResponse>,
    pub last_deliver_res: Option<FederationDeliverResponse>,

    // 模型与核心参数表单
    pub selected_provider: String,
    pub active_global_provider: String,
    pub active_global_model: String,
    pub protocol: String,
    pub base_url: String,
    pub model: String,
    pub api_key_ref: String,
    pub keyless: bool,
    pub has_saved_key: bool,
    pub saved_key_source: String,
    pub api_key_input: String,
    pub show_api_key: bool,
    /// 用户已在主页面手动编辑模型/供应商表单，禁止异步 `Config`/`SetupStatus` 回包冲掉用户输入
    pub llm_form_dirty: bool,

    // 自定义供应商表单与端点可用模型探测 / 同步模型管理
    pub custom_form_open: bool,
    pub editing_custom_id: Option<String>,
    pub custom_form_id: String,
    pub custom_form_name: String,
    pub custom_form_protocol: String,
    pub custom_form_base_url: String,
    pub custom_form_model: String,
    pub custom_form_api_key: String,
    pub custom_form_models: Vec<String>,
    /// 新增/编辑自定义供应商保存成功后是否立即切换为当前生效供应商（默认 true）
    pub custom_form_activate_on_save: bool,
    /// 挂起待激活的自定义供应商元数据 `(id, protocol, base_url, default_model)`
    pub pending_activate_custom_provider: Option<(String, String, String, String)>,
    /// `CustomProviderSaved(Ok)` 触发后待由 `flush_pending_requests` 下发的 `PATCH /api/config`
    pub pending_activate_patch: Option<Map<String, Value>>,
    pub probed_models: Vec<String>,
    pub probe_state: u8, // 0=空闲 1=探测中 2=成功 3=失败
    pub probe_error: Option<String>,
    pub custom_form_error: Option<String>,
    pub custom_form_saving: bool,
    pub pending_remove_provider: Option<String>,
    pub sync_modal_open: bool,
    pub managed_models: Vec<String>,
    pub managed_model_input: String,
    pub sync_models: Vec<String>,
    pub sync_state: u8, // 0=空闲 1=拉取中 2=成功 3=失败
    pub sync_error: Option<String>,

    // Wave 2 · Track 3：逐模型精细能力覆写与草稿直探状态
    pub model_profile_drafts: BTreeMap<String, ModelProfileEditorDraft>,
    pub probed_model_profiles: BTreeMap<String, ProviderModelProfile>,
    /// 被用户点击「恢复默认」显式清除自定义覆写的模型 ID（保存时对应 key 传 JSON `null`）。
    pub cleared_model_overrides: BTreeSet<String>,
    pub model_profile_search: String,
    pub model_profiles_expanded_all: bool,
    pub expanded_model_config: Option<String>,
    pub model_config_springs: crate::ui_motion::SpringPool,
    pub draft_probe_busy: bool,
    pub draft_probe_hint: Option<(String, bool)>,
    pub saving_model_profiles: bool,

    // Wave 2 · Track 4：AgentSoul 独有灵魂机制设置草稿（模型页内双分区：0=模型与核心 / 1=灵魂机制 · 换气与自治）
    pub model_core_section: u8,
    pub soul_mech: SoulMechanismsDraft,
    pub saving_soul_mech: bool,

    pub harness_max_steps: u32, // 120 | 300 | 0(无限)
    pub harness_parallel_ro: bool,
    pub harness_bridge_soul: bool,
    pub harness_max_steps_baseline: Option<u32>,
    pub harness_parallel_ro_baseline: Option<bool>,
    pub harness_bridge_soul_baseline: Option<bool>,
    pub settings_search_query: String,
    pub settings_highlight_key: Option<String>,
    pub settings_undo_snapshot: Option<serde_json::Value>,
    pub settings_undo_changed_keys: Vec<String>,
    pub settings_undo_banner_until: Option<Instant>,
    pub settings_save_failed_error: Option<String>,
    pub echo_sync_enabled: bool,
    pub echo_sync_initial: bool,
    pub mo_ledger_enabled: bool,
    pub mo_ledger_enabled_baseline: Option<bool>,
    pub mo_ledger_config_key: Option<String>,

    // 跨页跳转预选防竞态状态（从对话页点未配置模型直达设置页时，防止异步 Config/SetupStatus 洗掉预选）
    pub pending_preselect_provider: Option<String>,
    pub providers_loading: bool,
    pub providers_error: Option<String>,
    pub providers_last_fetch_at: Option<Instant>,
    pub pending_fetch_models_for_provider: Option<String>,

    // 宿主专属工作区表单
    pub active_ws_host: String, // "antigravity" | "dsh" | "native"
    pub ws_drafts: BTreeMap<String, WorkspaceFormDraft>,
    pub show_deliver_test: bool,
    pub deliver_test_message: String,
    pub deliver_busy: bool,

    // 异步态与 UI 反馈
    pub saving_config: bool,
    pub restarting_core: bool,
    pub saving_workspace: bool,
    pub saving_wizard: bool,
    pub pairing_code_busy: bool,
    pub pairing_revoke_busy: bool,
    pub copied_hint: Option<(String, f32)>,
    pub last_error: Option<String>,

    // v2.0.0 双世界主题切换请求槽（由 main.rs 消费并全站热切换 + 持久化）
    pub pending_theme_change: Option<ThemeId>,

    // v2.0.0 Soul Ark 灵魂方舟迁徙中心状态
    pub ark_export_label: String,
    pub ark_export_busy: bool,
    pub ark_last_export: Option<SoulArkResponse>,
    pub ark_path_input: String,
    pub ark_target_dir_input: String,
    pub ark_verify_busy: bool,
    pub ark_last_verify: Option<SoulArkResponse>,
    pub ark_import_busy: bool,
    pub ark_last_import: Option<SoulArkResponse>,

    // 提示音与语音播报子页（见 notify/panel.rs）
    pub notify: NotifySettingsState,

    // Wave 10-B Live2D 与桌宠浮窗实时快照及控制队列（由 main.rs 同步与消费）
    pub pet_snapshot: PetDesktopSettingsSnapshot,
    pub pending_pet_actions: Vec<PetDesktopSettingsAction>,
}

impl Default for SettingsPanelState {
    fn default() -> Self {
        let mut ws_drafts = BTreeMap::new();
        for h in ["antigravity", "dsh", "native"] {
            ws_drafts.insert(
                h.to_string(),
                WorkspaceFormDraft {
                    auto_heal: true,
                    ..Default::default()
                },
            );
        }
        Self {
            initialized: false,
            sub_tab: SettingsSubTab::ModelAndCore,
            dev_hub_email: String::new(),
            developer_mode_enabled: false,
            highest_debug_enabled: false,
            marketplace_query: String::new(),
            dev_hub_post: String::new(),
            dev_ecosystem_responses: BTreeMap::new(),
            pending_dev_ecosystem_fetches: Vec::new(),
            wizard_open: false,
            wizard_step: 0,
            config_view: None,
            last_config_save: None,
            providers: Vec::new(),
            models: Vec::new(),
            setup_status: None,
            pairing_status: None,
            pairing_code: None,
            fed_workspaces: None,
            last_deliver_res: None,
            selected_provider: String::new(),
            active_global_provider: String::new(),
            active_global_model: String::new(),
            protocol: "openai".to_string(),
            base_url: String::new(),
            model: String::new(),
            api_key_ref: String::new(),
            keyless: false,
            has_saved_key: false,
            saved_key_source: String::new(),
            api_key_input: String::new(),
            show_api_key: false,
            llm_form_dirty: false,
            custom_form_open: false,
            editing_custom_id: None,
            custom_form_id: String::new(),
            custom_form_name: String::new(),
            custom_form_protocol: "openai".to_string(),
            custom_form_base_url: String::new(),
            custom_form_model: String::new(),
            custom_form_api_key: String::new(),
            custom_form_models: Vec::new(),
            custom_form_activate_on_save: true,
            pending_activate_custom_provider: None,
            pending_activate_patch: None,
            probed_models: Vec::new(),
            probe_state: 0,
            probe_error: None,
            custom_form_error: None,
            custom_form_saving: false,
            pending_remove_provider: None,
            sync_modal_open: false,
            managed_models: Vec::new(),
            managed_model_input: String::new(),
            sync_models: Vec::new(),
            sync_state: 0,
            sync_error: None,
            model_profile_drafts: BTreeMap::new(),
            probed_model_profiles: BTreeMap::new(),
            cleared_model_overrides: BTreeSet::new(),
            model_profile_search: String::new(),
            model_profiles_expanded_all: false,
            expanded_model_config: None,
            model_config_springs: crate::ui_motion::SpringPool::default(),
            draft_probe_busy: false,
            draft_probe_hint: None,
            saving_model_profiles: false,
            model_core_section: 0,
            soul_mech: SoulMechanismsDraft::default(),
            saving_soul_mech: false,
            harness_max_steps: 120,
            harness_parallel_ro: true,
            harness_bridge_soul: true,
            harness_max_steps_baseline: None,
            harness_parallel_ro_baseline: None,
            harness_bridge_soul_baseline: None,
            settings_search_query: String::new(),
            settings_highlight_key: None,
            settings_undo_snapshot: None,
            settings_undo_changed_keys: Vec::new(),
            settings_undo_banner_until: None,
            settings_save_failed_error: None,
            echo_sync_enabled: true,
            echo_sync_initial: true,
            mo_ledger_enabled: true,
            mo_ledger_enabled_baseline: None,
            mo_ledger_config_key: None,
            pending_preselect_provider: None,
            providers_loading: false,
            providers_error: None,
            providers_last_fetch_at: None,
            pending_fetch_models_for_provider: None,
            active_ws_host: "antigravity".to_string(),
            ws_drafts,
            show_deliver_test: false,
            deliver_test_message: String::new(),
            deliver_busy: false,
            saving_config: false,
            restarting_core: false,
            saving_workspace: false,
            saving_wizard: false,
            pairing_code_busy: false,
            pairing_revoke_busy: false,
            copied_hint: None,
            last_error: None,
            pending_theme_change: None,
            ark_export_label: String::new(),
            ark_export_busy: false,
            ark_last_export: None,
            ark_path_input: String::new(),
            ark_target_dir_input: String::new(),
            ark_verify_busy: false,
            ark_last_verify: None,
            ark_import_busy: false,
            ark_last_import: None,
            notify: NotifySettingsState::default(),
            pet_snapshot: PetDesktopSettingsSnapshot::default(),
            pending_pet_actions: Vec::new(),
        }
    }
}

impl SettingsPanelState {
    pub fn settings_search_matches(&self, section: &str, item: &str) -> bool {
        let q = self.settings_search_query.trim().to_ascii_lowercase();
        q.is_empty()
            || section.to_ascii_lowercase().contains(&q)
            || item.to_ascii_lowercase().contains(&q)
    }

    /// 返回按当前搜索词匹配到的口语意图与旧名直达建议列表。
    pub fn settings_intent_suggestions(&self) -> Vec<SettingsSearchSuggestion> {
        match_settings_intent_suggestions(&self.settings_search_query)
    }

    /// 应用一条设置搜索直达建议：切换目标子页与分区，并高亮对应开关/参数。
    pub fn apply_search_suggestion(&mut self, api: &ApiHub, sug: &SettingsSearchSuggestion) {
        select_settings_subtab(api, self, sug.target_tab);
        if let Some(sec) = sug.model_core_section {
            self.model_core_section = sec;
            if sec == 1 {
                api.fetch_config();
            }
        }
        self.settings_highlight_key = Some(sug.highlight_key.to_string());
        if sug.target_tab == SettingsSubTab::Notify {
            self.notify.highlight_target = Some(sug.highlight_key.to_string());
        } else {
            self.notify.highlight_target = None;
        }
    }
    /// 取出用户在设置页双主题画廊中选中的新主题，供 `main.rs` 统一热切换与持久化落盘。
    pub fn take_pending_theme_change(&mut self) -> Option<ThemeId> {
        self.pending_theme_change.take()
    }

    /// 切换设置面板至原生主题中心子页。
    pub fn open_theme_center(&mut self) {
        self.sub_tab = SettingsSubTab::ThemeCenter;
    }

    /// 切换设置面板至「Live2D 与桌宠浮窗」区块。
    #[allow(dead_code)]
    pub fn open_live2d_pet_section(&mut self) {
        self.sub_tab = SettingsSubTab::ModelAndCore;
        self.model_core_section = 2;
    }

    /// 取出 Live2D 与桌宠浮窗区块产出的控制命令队列。
    pub fn drain_pet_actions(&mut self) -> Vec<PetDesktopSettingsAction> {
        std::mem::take(&mut self.pending_pet_actions)
    }

    pub fn ensure_loaded(&mut self, api: &ApiHub) {
        if !self.initialized {
            self.initialized = true;
            self.refresh_all(api);
        } else if self.providers.is_empty() && !self.providers_loading {
            self.providers_loading = true;
            self.providers_error = None;
            self.providers_last_fetch_at = Some(Instant::now());
            api.fetch_llm_providers();
        }
    }

    pub fn refresh_all(&mut self, api: &ApiHub) {
        api.fetch_config();
        self.providers_loading = true;
        self.providers_last_fetch_at = Some(Instant::now());
        api.fetch_llm_providers();
        api.fetch_llm_models(None);
        api.fetch_setup_status();
        api.fetch_pairing_status();
        api.fetch_federation_workspaces();
    }

    /// 冲刷由异步回包（如 `LlmProviders` 命中预选供应商、`CustomProviderSaved` 保存后立即激活、开发者生态写操作后刷新）挂起的后续请求。
    pub fn flush_pending_requests(&mut self, api: &ApiHub) {
        if let Some(pid) = self.pending_fetch_models_for_provider.take() {
            api.fetch_llm_models(Some(pid));
        }
        if let Some(patch) = self.pending_activate_patch.take() {
            self.saving_config = true;
            api.save_config(Value::Object(patch));
        }
        for (key, path) in std::mem::take(&mut self.pending_dev_ecosystem_fetches) {
            api.fetch_dev_ecosystem(&key, &path);
        }
    }

    /// 消费 `ApiExtEvent` 更新设置与向导状态，返回可选 Toast `(消息, ok)`。
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) -> Option<(String, bool)> {
        match ev {
            ApiExtEvent::DevEcosystem { key, result } => {
                let stored = match result {
                    Ok(value) => value.clone(),
                    Err(error) => json!({ "ok": false, "error": error }),
                };
                let is_ok = result.is_ok()
                    && stored.get("ok").and_then(Value::as_bool) != Some(false)
                    && stored
                        .get("error")
                        .and_then(Value::as_str)
                        .is_none_or(|s| s.trim().is_empty());
                let err_detail = || -> String {
                    let code = stored
                        .get("code")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty());
                    let msg = stored
                        .get("error")
                        .or_else(|| stored.get("message"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("请求失败或权限不足");
                    match code {
                        Some(c) if !msg.contains(c) => format!("[{c}] {msg}"),
                        _ => msg.to_string(),
                    }
                };

                self.dev_ecosystem_responses
                    .insert(key.clone(), stored.clone());

                match key.as_str() {
                    "dev-account-status" => {
                        if is_ok {
                            if let Some(dm) =
                                stored.get("developerModeEnabled").and_then(Value::as_bool)
                            {
                                self.developer_mode_enabled = dm;
                            }
                            if let Some(hd) =
                                stored.get("highestDebugEnabled").and_then(Value::as_bool)
                            {
                                self.highest_debug_enabled = hd;
                            }
                            None
                        } else {
                            Some((format!("刷新开发者账户状态失败：{}", err_detail()), false))
                        }
                    }
                    "dev-debug-status" => {
                        if is_ok {
                            if let Some(hd) =
                                stored.get("highestDebugEnabled").and_then(Value::as_bool)
                            {
                                self.highest_debug_enabled = hd;
                            }
                            None
                        } else {
                            Some((format!("刷新调试授权状态失败：{}", err_detail()), false))
                        }
                    }
                    "dev-developer-mode" => {
                        if is_ok {
                            let enabled = stored
                                .get("developerModeEnabled")
                                .and_then(Value::as_bool)
                                .unwrap_or(self.developer_mode_enabled);
                            self.developer_mode_enabled = enabled;
                            if let Some(hd) =
                                stored.get("highestDebugEnabled").and_then(Value::as_bool)
                            {
                                self.highest_debug_enabled = hd;
                            } else if !enabled {
                                self.highest_debug_enabled = false;
                            }
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-account-status".to_string(),
                                "/api/dev-account/status".to_string(),
                            ));
                            Some((
                                if enabled {
                                    "本机开发者模式已开启".to_string()
                                } else {
                                    "本机开发者模式已关闭".to_string()
                                },
                                true,
                            ))
                        } else {
                            if let Some(dm) =
                                stored.get("developerModeEnabled").and_then(Value::as_bool)
                            {
                                self.developer_mode_enabled = dm;
                            } else {
                                self.developer_mode_enabled = false;
                            }
                            if !self.developer_mode_enabled {
                                self.highest_debug_enabled = false;
                            }
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-account-status".to_string(),
                                "/api/dev-account/status".to_string(),
                            ));
                            Some((format!("切换本机开发者模式失败：{}", err_detail()), false))
                        }
                    }
                    "dev-highest-debug" => {
                        if is_ok {
                            let enabled = stored
                                .get("highestDebugEnabled")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            self.highest_debug_enabled = enabled;
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-account-status".to_string(),
                                "/api/dev-account/status".to_string(),
                            ));
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-debug-status".to_string(),
                                "/api/dev/debug/status".to_string(),
                            ));
                            Some((
                                if enabled {
                                    "最高级调试模式已开启".to_string()
                                } else {
                                    "最高级调试模式已关闭".to_string()
                                },
                                true,
                            ))
                        } else {
                            self.highest_debug_enabled = stored
                                .get("highestDebugEnabled")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-account-status".to_string(),
                                "/api/dev-account/status".to_string(),
                            ));
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-debug-status".to_string(),
                                "/api/dev/debug/status".to_string(),
                            ));
                            Some((format!("切换最高级调试模式失败：{}", err_detail()), false))
                        }
                    }
                    "dev-email-activation" => {
                        if is_ok {
                            let msg = stored
                                .get("message")
                                .and_then(Value::as_str)
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or("已提交官网邮箱激活请求，请查收邮件");
                            Some((msg.to_string(), true))
                        } else {
                            Some((format!("请求邮箱激活链接失败：{}", err_detail()), false))
                        }
                    }
                    "dev-device-start" => {
                        if is_ok {
                            let code = stored.get("userCode").and_then(Value::as_str).unwrap_or("");
                            Some((
                                if code.is_empty() {
                                    "已启动设备码授权流程".to_string()
                                } else {
                                    format!("已生成设备码 {code}，请在官网完成授权")
                                },
                                true,
                            ))
                        } else {
                            Some((format!("启动设备码登录失败：{}", err_detail()), false))
                        }
                    }
                    "dev-device-poll" => {
                        if is_ok {
                            if stored.get("authenticated").and_then(Value::as_bool) == Some(true) {
                                if let Some(dm) =
                                    stored.get("developerModeEnabled").and_then(Value::as_bool)
                                {
                                    self.developer_mode_enabled = dm;
                                }
                                if let Some(hd) =
                                    stored.get("highestDebugEnabled").and_then(Value::as_bool)
                                {
                                    self.highest_debug_enabled = hd;
                                }
                                self.pending_dev_ecosystem_fetches.push((
                                    "dev-account-status".to_string(),
                                    "/api/dev-account/status".to_string(),
                                ));
                                Some(("开发者设备授权已通过".to_string(), true))
                            } else {
                                let msg = stored
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("正在等待官网端确认设备授权…");
                                Some((msg.to_string(), true))
                            }
                        } else {
                            Some((format!("检查设备授权失败：{}", err_detail()), false))
                        }
                    }
                    "dev-device-cancel" => {
                        if is_ok {
                            self.dev_ecosystem_responses.remove("dev-device-start");
                            self.dev_ecosystem_responses.remove("dev-device-poll");
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-account-status".to_string(),
                                "/api/dev-account/status".to_string(),
                            ));
                            Some(("已取消当前设备码授权流程".to_string(), true))
                        } else {
                            Some((format!("取消设备授权失败：{}", err_detail()), false))
                        }
                    }
                    "dev-logout" => {
                        if is_ok {
                            self.developer_mode_enabled = false;
                            self.highest_debug_enabled = false;
                            self.dev_ecosystem_responses.remove("dev-device-start");
                            self.dev_ecosystem_responses.remove("dev-device-poll");
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-account-status".to_string(),
                                "/api/dev-account/status".to_string(),
                            ));
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-debug-status".to_string(),
                                "/api/dev/debug/status".to_string(),
                            ));
                            Some(("已退出开发者账户并清理本机凭据".to_string(), true))
                        } else {
                            Some((format!("退出开发者账户失败：{}", err_detail()), false))
                        }
                    }
                    "dev-probe" => {
                        if is_ok {
                            if let Some(enabled) =
                                stored.get("highestDebugEnabled").and_then(Value::as_bool)
                            {
                                self.highest_debug_enabled = enabled;
                            }
                            let probe_name = stored
                                .get("probe")
                                .and_then(Value::as_str)
                                .unwrap_or("snapshot");
                            Some((format!("只读探针快照已更新（{probe_name}）"), true))
                        } else {
                            Some((format!("只读探针采集失败：{}", err_detail()), false))
                        }
                    }
                    "dev-diagnostics-export" => {
                        if is_ok {
                            Some(("脱敏诊断包预览已生成（未上传云端）".to_string(), true))
                        } else {
                            Some((format!("生成诊断包预览失败：{}", err_detail()), false))
                        }
                    }
                    "dev-gh-guide" => {
                        if is_ok {
                            let st = stored.get("status").unwrap_or(&stored);
                            let installed = st
                                .get("installed")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let auth = st
                                .get("authenticated")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            let ver = st
                                .get("version")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .unwrap_or("未知版本");
                            let msg = if installed {
                                format!(
                                    "gh CLI 已就绪（{ver}，{}）",
                                    if auth { "已登录" } else { "未登录" }
                                )
                            } else {
                                "未检测到 gh CLI，已生成建议配置命令".to_string()
                            };
                            Some((msg, true))
                        } else {
                            Some((format!("gh CLI 探测失败：{}", err_detail()), false))
                        }
                    }
                    "dev-message-post" => {
                        if is_ok {
                            self.dev_hub_post.clear();
                            self.pending_dev_ecosystem_fetches.push((
                                "dev-messages".to_string(),
                                "/api/dev/messages".to_string(),
                            ));
                            Some(("隐私扫描通过，消息已发布到交流室".to_string(), true))
                        } else {
                            Some((format!("发帖失败：{}", err_detail()), false))
                        }
                    }
                    "plugin-install" | "plugin-reload" | "plugin-uninstall" => {
                        let act_zh = match key.as_str() {
                            "plugin-install" => "安装",
                            "plugin-reload" => "热重载",
                            _ => "卸载",
                        };
                        if is_ok {
                            let pid = stored
                                .get("pluginId")
                                .or_else(|| stored.get("result").and_then(|r| r.get("pluginId")))
                                .and_then(Value::as_str)
                                .map(|id| format!(" ({id})"))
                                .unwrap_or_default();
                            Some((format!("插件{act_zh}成功{pid}"), true))
                        } else {
                            Some((format!("插件{act_zh}失败：{}", err_detail()), false))
                        }
                    }
                    _ => {
                        if is_ok {
                            None
                        } else {
                            Some((
                                format!("开发者生态请求失败（{key}）：{}", err_detail()),
                                false,
                            ))
                        }
                    }
                }
            }
            ApiExtEvent::Config(res) => {
                match res {
                    Ok(view) => {
                        self.hydrate_from_config_view(view);
                        self.config_view = Some(view.clone());
                        self.last_error = None;
                    }
                    Err(e) => self.last_error = Some(e.clone()),
                }
                None
            }

            ApiExtEvent::ConfigSaved(res) => {
                self.saving_config = false;
                self.saving_soul_mech = false;
                // 安全红线：提交后立刻清空密码输入框并复位显隐
                self.api_key_input.clear();
                self.show_api_key = false;
                match res {
                    Ok(save) if save.ok => {
                        self.settings_undo_snapshot = self
                            .config_view
                            .as_ref()
                            .and_then(|v| serde_json::to_value(v).ok());
                        self.settings_undo_changed_keys = save
                            .changed
                            .iter()
                            .map(|c| c.key.clone())
                            .filter(|k| !k.trim().is_empty())
                            .collect();
                        self.pending_preselect_provider = None;
                        self.llm_form_dirty = false;
                        if !save.groups.is_empty() {
                            let view = ConfigViewResponse {
                                ok: true,
                                groups: save.groups.clone(),
                                stats: save.stats.clone(),
                                ..self.config_view.clone().unwrap_or_default()
                            };
                            self.hydrate_from_config_view(&view);
                            self.config_view = Some(view);
                        } else {
                            // 后端未附带最新 groups 时，将基线同步为刚刚落盘成功的表单值
                            self.harness_max_steps_baseline = Some(self.harness_max_steps);
                            self.harness_parallel_ro_baseline = Some(self.harness_parallel_ro);
                            self.harness_bridge_soul_baseline = Some(self.harness_bridge_soul);
                            if self.mo_ledger_config_key.is_some() {
                                self.mo_ledger_enabled_baseline = Some(self.mo_ledger_enabled);
                            }
                        }
                        self.last_config_save = Some(save.clone());
                        self.settings_save_failed_error = None;
                        self.settings_undo_banner_until = Some(Instant::now() + Duration::from_secs(8));
                        let toast_msg = if save.restart_required.is_empty() {
                            format!(
                                "已落盘并实时热生效（无需重启），共变更 {} 项",
                                save.changed.len()
                            )
                        } else {
                            let fields: Vec<&str> = save
                                .restart_required
                                .iter()
                                .map(|c| {
                                    if c.label.trim().is_empty() {
                                        c.key.as_str()
                                    } else {
                                        c.label.as_str()
                                    }
                                })
                                .collect();
                            format!(
                                "已落盘（变更 {} 项），以下 {} 项需重启 Core 生效: {}",
                                save.changed.len(),
                                save.restart_required.len(),
                                fields.join("、")
                            )
                        };
                        Some((toast_msg, true))
                    }
                    Ok(save) => {
                        self.last_config_save = Some(save.clone());
                        // 失败绝不展示「已保存 · 撤销」，保留表单草稿并提供重试入口
                        self.settings_undo_banner_until = None;
                        let first_err = save
                            .errors
                            .first()
                            .map(|e| format!("{}: {}", e.field, e.message))
                            .or_else(|| save.note.clone())
                            .unwrap_or_else(|| "配置校验未通过".to_string());
                        let msg = format!("保存配置失败: {first_err}");
                        self.settings_save_failed_error = Some(msg.clone());
                        Some((msg, false))
                    }
                    Err(e) => {
                        self.settings_undo_banner_until = None;
                        let msg = format!("保存配置失败: {e}");
                        self.settings_save_failed_error = Some(msg.clone());
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::ProbeModels(res) => {
                self.draft_probe_busy = false;
                match res {
                    Ok(v) => {
                        let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                        if ok {
                            let mut ids: Vec<String> = v
                                .get("models")
                                .and_then(|x| x.as_array())
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|x| {
                                            x.as_str()
                                                .or_else(|| x.get("id").and_then(|id| id.as_str()))
                                                .map(str::trim)
                                                .filter(|s| is_clean_model_id(s))
                                                .map(str::to_string)
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            ids.truncate(MAX_SYNCED_PROVIDER_MODELS);

                            // 解析上游探测返回的 modelProfiles（含 contextWindow/maxTokens/模态/思考档）
                            let profiles: Vec<ProviderModelProfile> = v
                                .get("modelProfiles")
                                .and_then(|x| {
                                    serde_json::from_value::<Vec<ProviderModelProfile>>(x.clone())
                                        .ok()
                                })
                                .unwrap_or_default();
                            for prof in &profiles {
                                if is_clean_model_id(&prof.id) {
                                    self.probed_model_profiles
                                        .insert(prof.id.clone(), prof.clone());
                                    let existing_custom = self
                                        .model_profile_drafts
                                        .get(&prof.id)
                                        .is_some_and(|d| d.has_custom_override);
                                    if !existing_custom {
                                        self.model_profile_drafts.insert(
                                            prof.id.clone(),
                                            ModelProfileEditorDraft::from_profile(prof),
                                        );
                                    }
                                }
                            }

                            if self.sync_modal_open {
                                self.sync_models = ids.clone();
                                self.sync_state = 2;
                                self.sync_error = None;
                            }
                            if self.custom_form_open {
                                self.probed_models = ids.clone();
                                self.probe_state = 2;
                                self.probe_error = None;
                            }
                            if !self.sync_modal_open && !self.custom_form_open {
                                for m in ids.iter().take(24) {
                                    if !self.managed_models.contains(m) {
                                        self.managed_models.push(m.clone());
                                    }
                                    self.model_profile_drafts.entry(m.clone()).or_insert_with(
                                        || ModelProfileEditorDraft::fallback_for_id(m),
                                    );
                                }
                                let prof_n = profiles.len();
                                self.draft_probe_hint = Some((
                                    format!(
                                        "草稿探测成功：发现 {} 个可用模型（含 {} 条能力画像）",
                                        ids.len(),
                                        prof_n
                                    ),
                                    true,
                                ));
                            }
                        } else {
                            let msg = v
                                .get("error")
                                .and_then(|x| x.as_str())
                                .unwrap_or("探测失败")
                                .to_string();
                            let hint = v
                                .get("hint")
                                .and_then(|x| x.as_str())
                                .filter(|s| !s.is_empty())
                                .map(|s| format!("（{s}）"))
                                .unwrap_or_default();
                            let full = format!("{msg}{hint}");
                            if self.sync_modal_open {
                                self.sync_error = Some(full.clone());
                                self.sync_state = 3;
                            }
                            if self.custom_form_open {
                                self.probe_error = Some(full.clone());
                                self.probe_state = 3;
                            }
                            if !self.sync_modal_open && !self.custom_form_open {
                                self.draft_probe_hint = Some((full, false));
                            }
                        }
                        None
                    }
                    Err(e) => {
                        let msg = format!("探测请求失败: {e}");
                        if self.sync_modal_open {
                            self.sync_error = Some(msg.clone());
                            self.sync_state = 3;
                        }
                        if self.custom_form_open {
                            self.probe_error = Some(msg.clone());
                            self.probe_state = 3;
                        }
                        if !self.sync_modal_open && !self.custom_form_open {
                            self.draft_probe_hint = Some((msg, false));
                        }
                        None
                    }
                }
            }

            ApiExtEvent::CustomProviderSaved(res) => {
                self.custom_form_saving = false;
                match res {
                    Ok(v) => {
                        if v.get("ok").and_then(|x| x.as_bool()) != Some(true) {
                            let msg = v
                                .get("error")
                                .and_then(|x| x.as_str())
                                .unwrap_or("自定义供应商保存失败");
                            self.custom_form_error = Some(msg.to_string());
                            return Some((format!("自定义供应商操作失败: {msg}"), false));
                        }
                        self.custom_form_error = None;
                        let removed = v.get("action").and_then(|a| a.as_str()) == Some("remove");
                        let mut activated_id: Option<String> = None;
                        if !removed {
                            // 仅在服务端明确返回 ok: true 后才关闭并清空表单，失败时保留用户输入
                            self.custom_form_open = false;
                            self.editing_custom_id = None;
                            self.custom_form_id.clear();
                            self.custom_form_name.clear();
                            self.custom_form_base_url.clear();
                            self.custom_form_model.clear();
                            self.custom_form_api_key.clear();
                            self.custom_form_models.clear();
                            self.probed_models.clear();
                            self.probe_state = 0;
                            self.probe_error = None;

                            if let Some((pid, proto, base_url, def_model)) =
                                self.pending_activate_custom_provider.take()
                            {
                                self.pending_preselect_provider = Some(pid.clone());
                                self.selected_provider = pid.clone();
                                self.protocol = proto.clone();
                                self.base_url = base_url.clone();
                                if !def_model.trim().is_empty() {
                                    self.model = def_model.clone();
                                }
                                self.llm_form_dirty = false;
                                let mut patch = Map::new();
                                patch.insert("llm.provider".into(), json!(pid));
                                if matches!(proto.as_str(), "openai" | "anthropic" | "gemini") {
                                    patch.insert("llm.protocol".into(), json!(proto));
                                }
                                if !base_url.trim().is_empty() {
                                    patch.insert("llm.baseUrl".into(), json!(base_url));
                                }
                                if !def_model.trim().is_empty() {
                                    patch.insert("llm.model".into(), json!(def_model));
                                }
                                if let Some(dpapi_ref) = suggest_dpapi_key_ref(&pid) {
                                    patch.insert("llm.apiKeyRef".into(), json!(dpapi_ref));
                                    self.api_key_ref = dpapi_ref;
                                }
                                self.active_global_provider = pid.clone();
                                if !def_model.trim().is_empty() {
                                    self.active_global_model = def_model.clone();
                                }
                                self.pending_activate_patch = Some(patch);
                                activated_id = Some(pid);
                            }
                        } else {
                            self.pending_activate_custom_provider = None;
                        }
                        Some((
                            if removed {
                                "已删除自定义供应商并同步模型列表".to_string()
                            } else if let Some(pid) = activated_id {
                                format!("已保存自定义供应商「{pid}」并自动切换为当前生效供应商")
                            } else {
                                "已保存自定义供应商并同步模型列表".to_string()
                            },
                            true,
                        ))
                    }
                    Err(e) => {
                        self.pending_activate_custom_provider = None;
                        self.custom_form_error = Some(format!("操作失败: {e}"));
                        Some((format!("自定义供应商操作失败: {e}"), false))
                    }
                }
            }

            ApiExtEvent::ProviderModelsSaved(res) => {
                self.saving_model_profiles = false;
                match res {
                    Ok(v) => {
                        if v.get("ok").and_then(|x| x.as_bool()) != Some(true) {
                            let msg = v
                                .get("error")
                                .and_then(|x| x.as_str())
                                .unwrap_or("保存快捷模型清单失败");
                            return Some((format!("保存模型清单失败: {msg}"), false));
                        }
                        self.cleared_model_overrides.clear();
                        Some(("已保存逐模型能力配置并热生效".to_string(), true))
                    }
                    Err(e) => Some((format!("保存模型清单失败: {e}"), false)),
                }
            }

            ApiExtEvent::LlmProviders(res) => {
                self.providers_loading = false;
                match res {
                    Ok(list) => {
                        self.providers_error = None;
                        self.providers = list.providers.clone();
                        if let Some(pending_pid) = self.pending_preselect_provider.clone() {
                            if let Some(found) = self.providers.iter()
                                .find(|p| p.id.eq_ignore_ascii_case(pending_pid.trim())).cloned()
                            {
                                self.apply_selected_provider_state(&found);
                                self.pending_preselect_provider = None;
                                self.pending_fetch_models_for_provider = Some(found.id.clone());
                            } else if !self.providers.is_empty() {
                                self.pending_preselect_provider = None;
                            }
                        } else {
                            if self.selected_provider.is_empty() {
                                if let Some(active) = &list.active_provider {
                                    self.selected_provider = active.clone();
                                }
                            }
                            if self.model.is_empty() {
                                if let Some(model) = &list.active_model {
                                    self.model = model.clone();
                                }
                            }
                            if let Some(provider) = self.providers.iter()
                                .find(|p| p.id == self.selected_provider).cloned()
                            {
                                self.hydrate_provider_model_profiles(&provider);
                            }
                        }
                    }
                    Err(err) => self.providers_error = Some(err.clone()),
                }
                None
            }

            ApiExtEvent::LlmModels {
                provider: _,
                result,
            } => {
                if let Ok(list) = result {
                    self.models = list.models.clone();
                }
                None
            }

            ApiExtEvent::SetupStatus(res) => {
                if let Ok(st) = res {
                    if self.pending_preselect_provider.is_none() && !self.llm_form_dirty {
                        if let Some(llm) = &st.llm {
                            if self.selected_provider.is_empty() {
                                if let Some(p) = &llm.provider {
                                    self.selected_provider = p.clone();
                                }
                            }
                            if self.base_url.is_empty() {
                                if let Some(u) = &llm.base_url {
                                    self.base_url = u.clone();
                                }
                            }
                            if self.model.is_empty() {
                                if let Some(m) = &llm.model {
                                    self.model = m.clone();
                                }
                            }
                            if let Some(pr) = &llm.protocol {
                                if !pr.is_empty() {
                                    self.protocol = pr.clone();
                                }
                            }
                            self.keyless = llm.keyless;
                            if llm.has_key {
                                self.has_saved_key = true;
                            }
                        }
                    }
                    if let Some(dsh) = &st.dsh {
                        self.echo_sync_enabled = dsh.enabled;
                        self.echo_sync_initial = dsh.enabled;
                    }
                    self.setup_status = Some(st.clone());
                }
                None
            }

            ApiExtEvent::SetupSaved(res) => {
                self.saving_wizard = false;
                self.api_key_input.clear();
                self.show_api_key = false;
                match res {
                    Ok(r) if r.ok => {
                        self.echo_sync_initial = self.echo_sync_enabled;
                        Some((
                            format!("向导配置已保存 (更新 {} 项)", r.updated.len()),
                            true,
                        ))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "保存向导配置失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("保存向导配置失败: {e}"), false)),
                }
            }

            ApiExtEvent::SetupCompleted(res) => {
                self.saving_wizard = false;
                self.api_key_input.clear();
                self.show_api_key = false;
                match res {
                    Ok(r) if r.ok => {
                        self.wizard_open = false;
                        Some(("首启引导已完成，欢迎启程".to_string(), true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "完成首启引导失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("完成首启引导失败: {e}"), false)),
                }
            }

            ApiExtEvent::PairingStatus(res) => {
                if let Ok(st) = res {
                    self.pairing_status = Some(st.clone());
                }
                None
            }
            ApiExtEvent::RemoteAcpToggled(res) => match res {
                Ok(st) if st.ok => {
                    if let Some(remote) = &st.remote_acp {
                        self.pairing_status
                            .get_or_insert_with(Default::default)
                            .remote_acp = Some(remote.clone());
                    }
                    Some(("移动端 ACP 状态已更新".to_string(), true))
                }
                Ok(_) => Some(("移动端 ACP 状态更新失败".to_string(), false)),
                Err(err) => Some((format!("移动端 ACP 请求失败：{err}"), false)),
            },

            ApiExtEvent::PairingCode(res) => {
                self.pairing_code_busy = false;
                match res {
                    Ok(c) if c.ok && c.code.is_some() => {
                        self.pairing_code = Some(c.clone());
                        Some(("已生成一次性 6 位手机配对码".to_string(), true))
                    }
                    Ok(c) => {
                        let msg = c
                            .error
                            .clone()
                            .or_else(|| c.hint.clone())
                            .unwrap_or_else(|| {
                                "当前无法生成配对码，请检查远程通道配置".to_string()
                            });
                        Some((msg, false))
                    }
                    Err(e) => Some((format!("生成配对码失败: {e}"), false)),
                }
            }

            ApiExtEvent::PairingRevoked(res) => {
                self.pairing_revoke_busy = false;
                match res {
                    Ok(r) if r.ok => {
                        if let Some(st) = &mut self.pairing_status {
                            if let Some(id) = &r.id {
                                st.devices.retain(|d| d.id != *id);
                            } else {
                                st.devices.clear();
                            }
                        }
                        let n = r.revoked.unwrap_or(1);
                        Some((format!("已吊销 {n} 台已配对设备"), true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "吊销设备失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("吊销设备失败: {e}"), false)),
                }
            }

            ApiExtEvent::FederationWorkspaces(res) => {
                if let Ok(fw) = res {
                    for (host, cfg) in &fw.host_workspaces {
                        self.ws_drafts
                            .insert(host.clone(), WorkspaceFormDraft::from_host(cfg));
                    }
                    self.fed_workspaces = Some(fw.clone());
                }
                None
            }

            ApiExtEvent::FederationWorkspaceSaved(res) => {
                self.saving_workspace = false;
                match res {
                    Ok(r) if r.ok => {
                        if let Some(hw_map) = &r.host_workspaces {
                            for (host, cfg) in hw_map {
                                self.ws_drafts
                                    .insert(host.clone(), WorkspaceFormDraft::from_host(cfg));
                            }
                            if let Some(existing) = &mut self.fed_workspaces {
                                existing.host_workspaces = hw_map.clone();
                            }
                        }
                        let host_lbl = r.host.as_deref().unwrap_or(&self.active_ws_host);
                        Some((format!("已保存宿主 {host_lbl} 的专属通信工作区配置"), true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "保存宿主工作区配置失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("保存宿主工作区配置失败: {e}"), false)),
                }
            }

            ApiExtEvent::FederationDeliver(res) => {
                self.deliver_busy = false;
                match res {
                    Ok(d) => {
                        self.last_deliver_res = Some(d.clone());
                        if d.ok && d.delivered {
                            let heal = if d.healed {
                                " (已自愈拉起新会话)"
                            } else {
                                ""
                            };
                            Some((
                                format!(
                                    "已真实投递至 {} 会话 {}{heal}",
                                    d.host.as_deref().unwrap_or("--"),
                                    d.resolved_session_id.as_deref().unwrap_or("--")
                                ),
                                true,
                            ))
                        } else {
                            Some((
                                d.error
                                    .clone()
                                    .unwrap_or_else(|| "定向投递未完成".to_string()),
                                false,
                            ))
                        }
                    }
                    Err(e) => Some((format!("定向投递失败: {e}"), false)),
                }
            }

            ApiExtEvent::SoulArkExport(res) => {
                self.ark_export_busy = false;
                match res {
                    Ok(ark) => {
                        if let Some(p) = ark.ark_path.as_deref().filter(|s| !s.trim().is_empty()) {
                            self.ark_path_input = p.to_string();
                        }
                        self.ark_last_export = Some(ark.clone());
                        if ark.ok && ark.exported {
                            let leaks = ark.credential_leak_count.unwrap_or(0);
                            if leaks == 0 {
                                Some(("灵魂方舟已脱敏导出（零凭据泄露认证通过）".to_string(), true))
                            } else {
                                Some((
                                    format!("方舟导出检出 {leaks} 项潜在凭据风险，请核查"),
                                    false,
                                ))
                            }
                        } else {
                            Some((
                                ark.error
                                    .clone()
                                    .or_else(|| ark.reason.clone())
                                    .unwrap_or_else(|| "灵魂方舟导出未完成".to_string()),
                                false,
                            ))
                        }
                    }
                    Err(e) => Some((format!("灵魂方舟导出失败: {e}"), false)),
                }
            }

            ApiExtEvent::SoulArkVerify(res) => {
                self.ark_verify_busy = false;
                match res {
                    Ok(ark) => {
                        self.ark_last_verify = Some(ark.clone());
                        let valid = ark.valid.unwrap_or(ark.ok && ark.errors.is_empty());
                        let leaks = ark.credential_leak_count.unwrap_or(0);
                        if ark.ok && valid && leaks == 0 {
                            Some((
                                format!(
                                    "SHA-256 完整性校验通过（核验 {} 个文件，0 泄露）",
                                    ark.files_checked.unwrap_or(0)
                                ),
                                true,
                            ))
                        } else {
                            Some((
                                ark.error
                                    .clone()
                                    .or_else(|| ark.reason.clone())
                                    .unwrap_or_else(|| {
                                        "灵魂方舟校验未通过，存在篡改或凭据异常".to_string()
                                    }),
                                false,
                            ))
                        }
                    }
                    Err(e) => Some((format!("SHA-256 校验失败: {e}"), false)),
                }
            }

            ApiExtEvent::SoulArkImport(res) => {
                self.ark_import_busy = false;
                match res {
                    Ok(ark) => {
                        self.ark_last_import = Some(ark.clone());
                        if ark.ok && !ark.blocked {
                            if ark.dry_run {
                                Some((
                                    "灵魂方舟演练预检通过（0 写入），可执行正式恢复".to_string(),
                                    true,
                                ))
                            } else {
                                Some(("灵魂方舟已安全恢复完成".to_string(), true))
                            }
                        } else {
                            Some((
                                ark.error
                                    .clone()
                                    .or_else(|| ark.reason.clone())
                                    .unwrap_or_else(|| "灵魂方舟导入已被安全拦截".to_string()),
                                false,
                            ))
                        }
                    }
                    Err(e) => Some((format!("灵魂方舟导入失败: {e}"), false)),
                }
            }

            ApiExtEvent::CoreRestarted(res) => {
                self.restarting_core = false;
                match res {
                    Ok(r) if r.ok => {
                        let msg = r
                            .message
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| {
                                "已向 Core 发送平滑重启指令，请稍候自动重连".to_string()
                            });
                        Some((msg, true))
                    }
                    Ok(r) => {
                        let err = r
                            .error
                            .clone()
                            .or_else(|| r.message.clone())
                            .unwrap_or_else(|| "Core 重启请求未被受理".to_string());
                        Some((format!("重启 Core 失败: {err}"), false))
                    }
                    Err(e) => Some((format!("重启 Core 失败: {e}"), false)),
                }
            }

            _ => None,
        }
    }

    fn hydrate_from_config_view(&mut self, view: &ConfigViewResponse) {
        let skip_llm = self.pending_preselect_provider.is_some() || self.llm_form_dirty;
        for group in &view.groups {
            for field in &group.fields {
                match field.key.as_str() {
                    "llm.protocol" => {
                        if !skip_llm {
                            if let Some(s) = field.value.as_str() {
                                if !s.is_empty() {
                                    self.protocol = s.to_string();
                                }
                            }
                        }
                    }
                    "llm.provider" => {
                        if let Some(s) = field.value.as_str() {
                            self.active_global_provider = s.to_string();
                            if !skip_llm {
                                self.selected_provider = s.to_string();
                            }
                        }
                    }
                    "llm.baseUrl" => {
                        if !skip_llm {
                            if let Some(s) = field.value.as_str() {
                                self.base_url = s.to_string();
                            }
                        }
                    }
                    "llm.model" => {
                        if let Some(s) = field.value.as_str() {
                            self.active_global_model = s.to_string();
                            if !skip_llm {
                                self.model = s.to_string();
                            }
                        }
                    }
                    "llm.apiKeyRef" => {
                        if !skip_llm {
                            let valid_ref = field.value.as_str().map(str::trim).filter(|s| {
                                field.ref_valid == Some(true)
                                    && !s.is_empty()
                                    && is_valid_api_key_ref(s)
                            });
                            if let Some(s) = valid_ref {
                                self.api_key_ref = s.to_string();
                            } else {
                                self.api_key_ref.clear();
                            }
                        }
                    }
                    "llm.apiKey" => {
                        if !skip_llm {
                            self.has_saved_key = field.has_key.unwrap_or(false);
                            self.saved_key_source = field
                                .key_source
                                .clone()
                                .unwrap_or_else(|| "none".to_string());
                            if self.api_key_ref.trim().is_empty()
                                && field.key_ref_valid == Some(true)
                            {
                                if let Some(kr) = field
                                    .key_ref
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty() && is_valid_api_key_ref(s))
                                {
                                    self.api_key_ref = kr.to_string();
                                }
                            }
                        }
                    }
                    "harness.maxSteps" => {
                        if let Some(n) = field.value.as_u64() {
                            let v = n as u32;
                            self.harness_max_steps = v;
                            self.harness_max_steps_baseline = Some(v);
                        }
                    }
                    "harness.parallelReadOnlyTools" => {
                        if let Some(b) = field.value.as_bool() {
                            self.harness_parallel_ro = b;
                            self.harness_parallel_ro_baseline = Some(b);
                        }
                    }
                    "harness.bridgeSoulTools" => {
                        if let Some(b) = field.value.as_bool() {
                            self.harness_bridge_soul = b;
                            self.harness_bridge_soul_baseline = Some(b);
                        }
                    }
                    k if k.contains("ledger") && field.field_type == "bool" => {
                        self.mo_ledger_config_key = Some(k.to_string());
                        if let Some(b) = field.value.as_bool() {
                            self.mo_ledger_enabled = b;
                            self.mo_ledger_enabled_baseline = Some(b);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.soul_mech.hydrate_from_config(view);
    }

    /// 供外部工作台（如对话页点击未配置模型）直达设置页时预选对应供应商。
    /// 若供应商列表尚未载入，则挂起 `pending_preselect_provider` 防止异步 `Config`/`SetupStatus` 回包洗掉预选，
    /// 并在 `LlmProviders` 到达后自动补齐全部表单字段。
    pub fn preselect_provider_by_id(&mut self, provider_id: &str, api: &ApiHub) {
        let pid = provider_id.trim();
        if pid.is_empty() {
            return;
        }
        if let Some(found) = self
            .providers
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(pid))
            .cloned()
        {
            self.pending_preselect_provider = None;
            self.select_provider(&found, api);
        } else {
            self.pending_preselect_provider = Some(pid.to_string());
            self.selected_provider = pid.to_string();
            self.keyless = false;
            self.has_saved_key = false;
            self.saved_key_source = "none".to_string();
            let cur_ref = self.api_key_ref.trim();
            let is_manual_env = cur_ref.starts_with("env:") && is_valid_api_key_ref(cur_ref);
            if !is_manual_env {
                self.api_key_ref = suggest_dpapi_key_ref(pid).unwrap_or_default();
            }
            if !self.initialized {
                // 首次进入设置页由 ensure_loaded 统一发起一次加载，避免重复拉取 providers
                self.ensure_loaded(api);
            } else if !self.providers_loading {
                self.providers_loading = true;
                self.providers_last_fetch_at = Some(Instant::now());
                api.fetch_llm_providers();
            }
        }
    }

    pub(crate) fn apply_selected_provider_state(&mut self, p: &LlmProviderInfo) {
        self.llm_form_dirty = false;
        self.selected_provider = p.id.clone();
        if !p.protocol.is_empty() {
            self.protocol = p.protocol.clone();
        }
        if !p.base_url.is_empty() {
            self.base_url = p.base_url.clone();
        }
        if !p.default_model.is_empty() {
            self.model = p.default_model.clone();
        }
        self.keyless = p.keyless;

        // 严格依据所选供应商的 configured / api_key_source / keyless 同步更新界面凭据徽章，
        // 绝不残留旧激活供应商的绿色凭据状态，并自动将 llm.apiKeyRef 建议对准合法 dpapi:<provider_id> 防串味。
        let prev_saved_source = self.saved_key_source.trim().to_string();
        let src = p
            .api_key_source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if p.keyless {
            self.has_saved_key = false;
            self.saved_key_source = "keyless".to_string();
            if self.api_key_ref.trim().starts_with("dpapi:") {
                self.api_key_ref.clear();
            }
        } else {
            self.has_saved_key = p.configured;
            self.saved_key_source = if p.configured {
                src.unwrap_or("configured").to_string()
            } else {
                src.unwrap_or("none").to_string()
            };
            let cur_ref = self.api_key_ref.trim();
            // 仅当用户手工填写了合法的自定义 env: 引用（而非从旧供应商继承的来源）时保留，避免跨供应商串味
            let is_manual_env = cur_ref.starts_with("env:")
                && is_valid_api_key_ref(cur_ref)
                && cur_ref != prev_saved_source;
            if !is_manual_env {
                if let Some(s) = src.filter(|s| is_valid_api_key_ref(s)) {
                    self.api_key_ref = s.to_string();
                } else {
                    self.api_key_ref = suggest_dpapi_key_ref(&p.id).unwrap_or_default();
                }
            }
        }
        self.draft_probe_hint = None;
        self.expanded_model_config = None;
        self.hydrate_provider_model_profiles(p);
    }

    /// 从当前供应商的 `models` 与 `model_profiles` 水合逐模型精细配置草稿表。
    pub(crate) fn hydrate_provider_model_profiles(&mut self, p: &LlmProviderInfo) {
        let mut ordered: Vec<String> = Vec::new();
        for m in &p.models {
            let clean = m.trim();
            if is_clean_model_id(clean) && !ordered.iter().any(|x| x == clean) {
                ordered.push(clean.to_string());
            }
        }
        for prof in &p.model_profiles {
            let clean = prof.id.trim();
            if is_clean_model_id(clean) && !ordered.iter().any(|x| x == clean) {
                ordered.push(clean.to_string());
            }
        }
        let def_clean = p.default_model.trim();
        if is_clean_model_id(def_clean) && !ordered.iter().any(|x| x == def_clean) {
            ordered.insert(0, def_clean.to_string());
        }
        self.managed_models = ordered;
        self.model_profile_drafts.clear();
        self.cleared_model_overrides.clear();
        self.model_profile_search.clear();
        self.model_profiles_expanded_all = false;
        for prof in &p.model_profiles {
            let clean = prof.id.trim();
            if is_clean_model_id(clean) {
                self.model_profile_drafts.insert(
                    clean.to_string(),
                    ModelProfileEditorDraft::from_profile(prof),
                );
            }
        }
        for mid in &self.managed_models {
            self.model_profile_drafts
                .entry(mid.clone())
                .or_insert_with(|| {
                    if let Some(probed) = self.probed_model_profiles.get(mid) {
                        ModelProfileEditorDraft::from_profile(probed)
                    } else {
                        ModelProfileEditorDraft::fallback_for_id(mid)
                    }
                });
        }
    }

    /// 将指定模型草稿恢复为上游探测或默认能力预设，并标记为“显式清除覆写”（保存时传 JSON `null`）。
    pub(crate) fn reset_model_profile_to_default(&mut self, mid: &str) {
        let mut base_draft = if let Some(probed) = self.probed_model_profiles.get(mid) {
            ModelProfileEditorDraft::from_profile(probed)
        } else {
            ModelProfileEditorDraft::fallback_for_id(mid)
        };
        base_draft.has_custom_override = false;
        self.model_profile_drafts
            .insert(mid.to_string(), base_draft);
        self.cleared_model_overrides.insert(mid.to_string());
    }

    /// 构造 `POST /api/llm/provider-models` 的 `modelOverrides` 载荷：
    /// - 仅对 `has_custom_override == true` 的模型提交结构化覆写，绝不把未编辑模型固化为永久覆写；
    /// - 对点击过「恢复默认」显式清除覆写的模型，对应 key 传 JSON `null` 与后端合并协议对齐。
    pub(crate) fn build_structured_model_overrides(
        &self,
        model_ids: &[String],
    ) -> Map<String, Value> {
        let mut overrides = Map::new();
        for mid in model_ids {
            if self.cleared_model_overrides.contains(mid) {
                overrides.insert(mid.clone(), Value::Null);
                continue;
            }
            if let Some(draft) = self.model_profile_drafts.get(mid) {
                if draft.has_custom_override {
                    let p = draft.to_payload();
                    if let Ok(v) = serde_json::to_value(&p) {
                        overrides.insert(mid.clone(), v);
                    }
                }
            }
        }
        for cleared_id in &self.cleared_model_overrides {
            overrides.entry(cleared_id.clone()).or_insert(Value::Null);
        }
        overrides
    }

    /// 构造并提交结构化逐模型能力配置（`POST /api/llm/provider-models`，热生效）。
    pub(crate) fn save_structured_provider_models(&mut self, api: &ApiHub) {
        let provider = self.selected_provider.trim().to_string();
        if provider.is_empty() {
            return;
        }
        let mut model_ids: Vec<String> = Vec::new();
        for m in &self.managed_models {
            let clean = m.trim();
            if is_clean_model_id(clean) && !model_ids.iter().any(|x| x == clean) {
                model_ids.push(clean.to_string());
            }
        }
        let cur_model = self.model.trim();
        if is_clean_model_id(cur_model) && !model_ids.iter().any(|x| x == cur_model) {
            model_ids.insert(0, cur_model.to_string());
        }
        let overrides = self.build_structured_model_overrides(&model_ids);
        self.managed_models = model_ids.clone();
        self.saving_model_profiles = true;
        api.save_provider_models_structured(provider, model_ids, overrides);
    }

    pub(crate) fn select_provider(&mut self, p: &LlmProviderInfo, api: &ApiHub) {
        self.pending_preselect_provider = None;
        self.apply_selected_provider_state(p);
        api.fetch_llm_models(Some(p.id.clone()));
    }

    /// 构造提交给 `PATCH /api/config` 的核心配置增量补丁：
    /// 1) 过滤非法 `llm.apiKeyRef` 脏展示串（如 `"(空)"`），防 HTTP 400；
    /// 2) 仅提交用户实际相对基线修改过的 `harness.*` / `mo_ledger` 字段，避免触发无谓重启提示。
    pub(crate) fn build_core_config_patch(&self) -> Map<String, Value> {
        let mut patch = Map::new();
        let proto = self.protocol.trim().to_ascii_lowercase();
        if matches!(proto.as_str(), "openai" | "anthropic" | "gemini") {
            patch.insert("llm.protocol".into(), json!(proto));
        }
        if !self.selected_provider.trim().is_empty() {
            patch.insert("llm.provider".into(), json!(self.selected_provider.trim()));
        }
        if !self.base_url.trim().is_empty() {
            patch.insert("llm.baseUrl".into(), json!(self.base_url.trim()));
        }
        if !self.model.trim().is_empty() {
            patch.insert("llm.model".into(), json!(self.model.trim()));
        }
        if !self.keyless {
            let key_ref = self.api_key_ref.trim();
            if !key_ref.is_empty() && is_valid_api_key_ref(key_ref) {
                patch.insert("llm.apiKeyRef".into(), json!(key_ref));
            }
        }
        // 安全红线：仅当用户明确输入新密钥且非免 Key 模式时提交，绝不回显或打印
        if !self.keyless && !self.api_key_input.trim().is_empty() {
            patch.insert("llm.apiKey".into(), json!(self.api_key_input.trim()));
        }
        if self.harness_max_steps_baseline.unwrap_or(120) != self.harness_max_steps {
            patch.insert("harness.maxSteps".into(), json!(self.harness_max_steps));
        }
        if self.harness_parallel_ro_baseline.unwrap_or(true) != self.harness_parallel_ro {
            patch.insert(
                "harness.parallelReadOnlyTools".into(),
                json!(self.harness_parallel_ro),
            );
        }
        if self.harness_bridge_soul_baseline.unwrap_or(true) != self.harness_bridge_soul {
            patch.insert(
                "harness.bridgeSoulTools".into(),
                json!(self.harness_bridge_soul),
            );
        }
        if let Some(ledger_key) = &self.mo_ledger_config_key {
            let changed = self
                .mo_ledger_enabled_baseline
                .map_or(true, |b| b != self.mo_ledger_enabled);
            if changed {
                patch.insert(ledger_key.clone(), json!(self.mo_ledger_enabled));
            }
        }
        patch
    }

    fn submit_core_config(&mut self, api: &ApiHub) {
        self.saving_config = true;
        self.active_global_provider = self.selected_provider.trim().to_string();
        self.active_global_model = self.model.trim().to_string();
        let patch = self.build_core_config_patch();
        api.save_config(Value::Object(patch));

        // 若本地免 Key 或 ECHO 增量同步开关发生变更，同步走 /api/setup/save 持久化
        if self.keyless || self.echo_sync_enabled != self.echo_sync_initial {
            let mut setup_obj = Map::new();
            if self.echo_sync_enabled != self.echo_sync_initial {
                setup_obj.insert("sync".into(), json!({ "enabled": self.echo_sync_enabled }));
            }
            if self.keyless {
                setup_obj.insert(
                    "llm".into(),
                    json!({
                        "provider": self.selected_provider.trim(),
                        "protocol": self.protocol.trim(),
                        "baseUrl": self.base_url.trim(),
                        "model": self.model.trim(),
                        "keyless": true,
                    }),
                );
            }
            api.save_setup(Value::Object(setup_obj));
        }
    }

    /// 一键将当前供应商下的指定模型（含刚新增/探测的自定义模型）原子设为全局默认模型。
    pub(crate) fn set_global_default_model(&mut self, api: &ApiHub, model_id: &str) {
        let clean = model_id.trim();
        if clean.is_empty() {
            return;
        }
        self.model = clean.to_string();
        self.llm_form_dirty = false;
        self.submit_core_config(api);
    }

    pub(crate) fn is_global_default_model(&self, provider_id: &str, model_id: &str) -> bool {
        !self.active_global_provider.trim().is_empty()
            && !self.active_global_model.trim().is_empty()
            && self
                .active_global_provider
                .eq_ignore_ascii_case(provider_id.trim())
            && self.active_global_model.trim() == model_id.trim()
    }

    fn build_wizard_llm_payload(&self) -> Value {
        let mut llm = Map::new();
        if !self.protocol.trim().is_empty() {
            llm.insert("protocol".into(), json!(self.protocol.trim()));
        }
        if !self.selected_provider.trim().is_empty() {
            llm.insert("provider".into(), json!(self.selected_provider.trim()));
        }
        if !self.base_url.trim().is_empty() {
            llm.insert("baseUrl".into(), json!(self.base_url.trim()));
        }
        if !self.model.trim().is_empty() {
            llm.insert("model".into(), json!(self.model.trim()));
        }
        llm.insert("keyless".into(), json!(self.keyless));
        if !self.keyless {
            let key_ref = self.api_key_ref.trim();
            if !key_ref.is_empty() && is_valid_api_key_ref(key_ref) {
                llm.insert("apiKeyRef".into(), json!(key_ref));
            }
        }
        if !self.keyless && !self.api_key_input.trim().is_empty() {
            llm.insert("apiKey".into(), json!(self.api_key_input.trim()));
        }
        json!({
            "llm": Value::Object(llm),
            "sync": { "enabled": self.echo_sync_enabled },
        })
    }
}

/// 校验 DPAPI 槽位名是否满足 `^[a-z][a-z0-9_-]*$`。
fn is_valid_dpapi_slot(slot: &str) -> bool {
    let bytes = slot.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_lowercase() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
}

/// 校验 `llm.apiKeyRef` 引用串格式（仅接受合法 `dpapi:<slot>` 或 `env:<VAR>`，拒绝 `"(空)"` 等脏显示串）。
fn is_valid_api_key_ref(raw: &str) -> bool {
    let s = raw.trim();
    if let Some(slot) = s.strip_prefix("dpapi:") {
        is_valid_dpapi_slot(slot)
    } else if let Some(var) = s.strip_prefix("env:") {
        !var.is_empty() && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    } else {
        false
    }
}

/// 根据供应商 ID 规范化小写并校验 `^[a-z][a-z0-9_-]*$`，推导安全的默认 `dpapi:<id>`。
fn suggest_dpapi_key_ref(provider_id: &str) -> Option<String> {
    let norm = provider_id.trim().to_ascii_lowercase();
    if is_valid_dpapi_slot(&norm) {
        Some(format!("dpapi:{norm}"))
    } else {
        None
    }
}

/// 渲染原生设置、5 大宿主一键接入与手机配对面板（兼容无头自检与外部旧调用签名）。
pub fn render_settings_panel(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let mut fallback_tc = crate::theme_center::ThemeCenterState::new(
        active_theme(),
        crate::theme::active_theme_overrides(),
    );
    let _ = render_settings_panel_with_theme_center(
        ui,
        api,
        state,
        harnesses,
        &mut fallback_tc,
        None,
        elapsed,
    );
}

/// 渲染原生设置面板并接管 `SettingsSubTab::ThemeCenter` 的旗舰主题中心动作输出。
#[allow(clippy::too_many_arguments)]
pub fn render_settings_panel_with_theme_center(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    theme_center: &mut crate::theme_center::ThemeCenterState,
    theme_assets: Option<crate::theme_center::ThemeCenterAssets<'_>>,
    elapsed: f32,
) -> Option<crate::theme_center::ThemeCenterAction> {
    render_settings_panel_with_addons(
        ui,
        api,
        state,
        harnesses,
        theme_center,
        theme_assets,
        None,
        elapsed,
    )
    .0
}

/// 渲染原生设置面板，并同时接管主题中心与双轨更新检测设置区块的动作输出。
#[allow(clippy::too_many_arguments)]
pub fn render_settings_panel_with_addons(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    theme_center: &mut crate::theme_center::ThemeCenterState,
    theme_assets: Option<crate::theme_center::ThemeCenterAssets<'_>>,
    mut dual_updater: Option<&mut crate::updater_ui::DualChannelUpdaterState>,
    elapsed: f32,
) -> (
    Option<crate::theme_center::ThemeCenterAction>,
    Vec<crate::updater_ui::DualChannelUpdaterAction>,
) {
    state.ensure_loaded(api);
    state.flush_pending_requests(api);
    let mut theme_center_action = None;
    let mut dual_updater_actions = Vec::new();
    // A headless frame has no drawable viewport. Render a small safe label instead
    // of asking multi-column form controls to divide a zero-width region.
    if ui.available_width() <= 1.0 {
        ui.label(bold_text("系统设置", 15.5, active_palette().text_primary));
        return (None, dual_updater_actions);
    }

    let total_w = ui.available_width();
    let total_h = ui.available_height().max(240.0);
    let in_tide_arc =
        crate::theme::active_desktop_shell_mode() == crate::theme::DesktopShellMode::TideArc;
    if total_w >= 860.0 && !in_tide_arc {
        let sidebar_w = 196.0_f32;
        let gap = 12.0_f32;
        let right_w = (total_w - sidebar_w - gap).max(320.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            render_settings_sidebar(ui, api, state, elapsed, &mut theme_center_action);
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                vec2(right_w, total_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);
                    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .id_salt("settings_content_scroll")
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            let (page_action, upd_actions) = render_settings_content(
                                ui,
                                api,
                                state,
                                harnesses,
                                theme_center,
                                theme_assets,
                                dual_updater.as_deref_mut(),
                                elapsed,
                                false,
                            );
                            if page_action.is_some() {
                                theme_center_action = page_action;
                            }
                            dual_updater_actions.extend(upd_actions);
                        });
                },
            );
        });
    } else {
        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .id_salt("settings_panel_main_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                let (page_action, upd_actions) = render_settings_content(
                    ui,
                    api,
                    state,
                    harnesses,
                    theme_center,
                    theme_assets,
                    dual_updater.as_deref_mut(),
                    elapsed,
                    !in_tide_arc,
                );
                if page_action.is_some() {
                    theme_center_action = page_action;
                }
                dual_updater_actions.extend(upd_actions);
            });
    }

    // 自定义供应商新建/编辑弹窗、删除确认弹窗与「同步模型」管理弹窗（全部遵循 active_palette 8 主题）
    if state.custom_form_open {
        render_custom_provider_modal(ui.ctx(), api, state, elapsed);
    }
    if state.pending_remove_provider.is_some() {
        render_confirm_remove_provider_modal(ui.ctx(), api, state, elapsed);
    }
    if state.sync_modal_open {
        render_sync_models_modal(ui.ctx(), api, state, elapsed);
    }
    (theme_center_action, dual_updater_actions)
}

pub fn select_settings_subtab(api: &ApiHub, state: &mut SettingsPanelState, tab: SettingsSubTab) {
    state.sub_tab = tab;
    match tab {
        SettingsSubTab::ModelAndCore => {
            api.fetch_config();
            state.providers_loading = true;
            state.providers_error = None;
            state.providers_last_fetch_at = Some(Instant::now());
            api.fetch_llm_providers();
        }
        SettingsSubTab::ThemeCenter | SettingsSubTab::SoulArk => {}
        SettingsSubTab::HostsAndWorkspaces => {
            api.fetch_harnesses();
            api.fetch_federation_workspaces();
        }
        SettingsSubTab::MobilePairing => api.fetch_pairing_status(),
        SettingsSubTab::Notify => state.notify.request_reload(),
        SettingsSubTab::DeveloperEcosystem => {
            api.fetch_dev_ecosystem("dev-account-status", "/api/dev-account/status");
            api.fetch_dev_ecosystem("plugin-catalog", "/api/plugins/catalog");
            api.fetch_dev_ecosystem("dev-debug-status", "/api/dev/debug/status");
        }
    }
}

fn render_settings_sidebar(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
    theme_action: &mut Option<crate::theme_center::ThemeCenterAction>,
) {
    let tp = active_palette();
    // 真 L1 液态玻璃底板（低透明 hairline + 顶部柔和菲涅耳边；Focus/低功耗/纸面自动回退净底）
    let bg_slot = ui.painter().add(Shape::Noop);
    let sb_frame = Frame::NONE
        .inner_margin(Margin::symmetric(10, 10))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2(188.0, (ui.available_height() - 20.0).max(240.0)),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(188.0);
                    ui.set_max_width(188.0);
                    ui.label(bold_text("设置目录", 15.5, tp.text_primary));
                    ui.add_space(8.0);
                    let blade_slot = ui.painter().add(Shape::Noop);
                    let mut active_blade: Option<(Rect, Color32)> = None;
                    let font_px = crate::theme::scaled_px(type_scale::CAPTION);
                    for tab in SettingsSubTab::ALL
                        .into_iter()
                        .chain([SettingsSubTab::DeveloperEcosystem])
                    {
                        let active = state.sub_tab == tab;
                        let nav_label = match tab {
                            SettingsSubTab::ModelAndCore => "模型与核心配置",
                            SettingsSubTab::ThemeCenter => "主题中心",
                            SettingsSubTab::HostsAndWorkspaces => "宿主与专属工作区",
                            SettingsSubTab::MobilePairing => "手机配对与远程",
                            SettingsSubTab::SoulArk => "灵魂方舟",
                            SettingsSubTab::Notify => "提示音与播报",
                            SettingsSubTab::DeveloperEcosystem => "开发者账户与生态",
                        };
                        let (row_rect, resp) =
                            ui.allocate_exact_size(vec2(184.0, 31.0), Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ui.is_rect_visible(row_rect) {
                            if resp.hovered() && !active {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(4),
                                    palette::with_alpha(tab.accent(), 12),
                                );
                            }
                            ui.painter().text(
                                row_rect.left_center() + vec2(12.0, 0.0),
                                Align2::LEFT_CENTER,
                                nav_label,
                                FontId::proportional(font_px),
                                if active {
                                    tp.text_primary
                                } else {
                                    tp.text_secondary
                                },
                            );
                            if resp.has_focus() {
                                crate::ui_kit::paint_focus_ring(ui.painter(), row_rect, 4.0, &tp);
                            }
                        }
                        if active {
                            active_blade = Some((row_rect, tab.accent()));
                        }
                        if resp.on_hover_text(tab.subtitle_zh()).clicked() {
                            select_settings_subtab(api, state, tab);
                        }
                    }
                    if let Some((target_rect, accent)) = active_blade {
                        let shapes = crate::ui_kit::build_sliding_vertical_blade_shapes(
                            ui,
                            Id::new("settings_sidebar_sliding_blade"),
                            target_rect,
                            accent,
                        );
                        ui.painter().set(blade_slot, Shape::Vec(shapes));
                    }
                    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                        let lite_on = crate::theme::is_low_power_lite_mode();
                        if action_pill_button(
                            ui,
                            Some(IconKind::CeladonLeaf),
                            if lite_on {
                                "退出纯白低功耗"
                            } else {
                                "纯白低功耗模式"
                            },
                            if lite_on {
                                tp.semantic_ok
                            } else {
                                tp.accent_secondary
                            },
                            lite_on,
                            elapsed,
                        )
                        .clicked()
                        {
                            *theme_action = Some(
                                crate::theme_center::ThemeCenterAction::ToggleLowPowerLiteMode(!lite_on),
                            );
                        }
                        ui.add_space(4.0);
                        if action_pill_button(
                            ui,
                            Some(IconKind::Sparkles),
                            "首启 3 步向导",
                            tp.semantic_ok,
                            true,
                            elapsed,
                        )
                        .clicked()
                        {
                            state.wizard_open = true;
                            state.wizard_step = 0;
                            api.fetch_setup_status();
                            api.fetch_llm_providers();
                        }
                        ui.add_space(8.0);
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "刷新配置",
                            tp.accent_secondary,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            state.refresh_all(api);
                        }
                    });
                },
            );
        });
    let sr = sb_frame.response.rect;
    let hover_pos = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .filter(|&m| sr.expand(48.0).contains(m));
    let rail_style = crate::ui_kit::l1_glass_rail_style(&tp, hover_pos);
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, sr, &rail_style);
    if rail_style.blur_layer != BlurSourceLayer::None {
        crate::ui_kit::paint_fresnel_top_edge(ui.painter(), sr, 6.0, &tp);
    }
    ui.painter().line_segment(
        [pos2(sr.right(), sr.top() + 6.0), pos2(sr.right(), sr.bottom() - 6.0)],
        Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 110)),
    );
    crate::spotlight_tour::record_module_subtab_rect(ui.ctx(), sr);
}

#[allow(clippy::too_many_arguments)]
fn render_settings_content(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    theme_center: &mut crate::theme_center::ThemeCenterState,
    theme_assets: Option<crate::theme_center::ThemeCenterAssets<'_>>,
    dual_updater: Option<&mut crate::updater_ui::DualChannelUpdaterState>,
    elapsed: f32,
    show_tabs: bool,
) -> (
    Option<crate::theme_center::ThemeCenterAction>,
    Vec<crate::updater_ui::DualChannelUpdaterAction>,
) {
    // 宽屏左栏已展示完整目录：ThemeCenter 自带单行 40px 合并顶条，避免宽屏叠加双层 40px 死条；
    // 其余子页在窄屏下展示紧凑横排页签条，宽屏直接以页面正文起手。
    if show_tabs {
        render_settings_header(ui, api, state, elapsed, true);
        ui.add_space(4.0);
    }
    if let Some((msg, until)) = &state.copied_hint {
        if elapsed < *until {
            crate::ui_kit::render_floating_toast_layer_timed(
                ui.ctx(),
                msg,
                true,
                *until - elapsed,
            );
        }
    }
    let mut action = None;
    let search_query = state.settings_search_query.trim().to_ascii_lowercase();
    let tp_search = active_palette();
    let cap_px = crate::theme::scaled_px(type_scale::CAPTION);
    ui.horizontal_wrapped(|ui| {
        ui.label(crate::ui_kit::bold_text("设置搜索", cap_px, tp_search.text_primary));
        ui.add_space(6.0);
        let search_w = (ui.available_width() - 96.0).clamp(340.0, 460.0);
        ui.add(
            egui::TextEdit::singleline(&mut state.settings_search_query)
                .desired_width(search_w)
                .hint_text("搜口语或旧名：如 别念出来 / 系统体征 / 最大步数"),
        );
        if !search_query.is_empty()
            && crate::ui_kit::interactive_chip(ui, &tp_search, "清空", false, tp_search.text_secondary)
                .clicked()
        {
            state.settings_search_query.clear();
            state.settings_highlight_key = None;
            state.notify.highlight_target = None;
        }
    });

    if !search_query.is_empty() {
        let intent_suggestions = state.settings_intent_suggestions();
        let all_tabs = [
            SettingsSubTab::ModelAndCore,
            SettingsSubTab::ThemeCenter,
            SettingsSubTab::HostsAndWorkspaces,
            SettingsSubTab::MobilePairing,
            SettingsSubTab::SoulArk,
            SettingsSubTab::Notify,
            SettingsSubTab::DeveloperEcosystem,
        ];
        let matched_tabs: Vec<SettingsSubTab> = all_tabs
            .into_iter()
            .filter(|tab| state.settings_search_matches(tab.label_zh(), tab.subtitle_zh()))
            .collect();

        ui.add_space(6.0);
        Frame::NONE
            .fill(palette::with_alpha(tp_search.surface_1, 226))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp_search.hairline, 165)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 4.0).max(200.0));
                if !intent_suggestions.is_empty() {
                    ui.label(crate::ui_kit::bold_text(
                        format!("直达建议（{} 条）", intent_suggestions.len()),
                        cap_px,
                        tp_search.accent_primary,
                    ));
                    ui.add_space(4.0);
                    for sug in &intent_suggestions {
                        let is_hl = state.settings_highlight_key.as_deref() == Some(sug.highlight_key);
                        ui.horizontal_wrapped(|ui| {
                            if crate::ui_kit::interactive_chip(
                                ui,
                                &tp_search,
                                sug.title,
                                is_hl,
                                sug.target_tab.accent(),
                            )
                            .clicked()
                            {
                                state.apply_search_suggestion(api, sug);
                            }
                            ui.label(RichText::new(sug.subtitle).size(cap_px).color(tp_search.text_muted));
                        });
                    }
                }
                if !matched_tabs.is_empty() {
                    if !intent_suggestions.is_empty() {
                        ui.add_space(4.0);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("匹配分区：").size(cap_px).color(tp_search.text_muted));
                        for tab in matched_tabs {
                            let active = state.sub_tab == tab;
                            if crate::ui_kit::interactive_chip(
                                ui,
                                &tp_search,
                                tab.label_zh(),
                                active,
                                tab.accent(),
                            )
                            .clicked()
                            {
                                select_settings_subtab(api, state, tab);
                            }
                        }
                    });
                } else if intent_suggestions.is_empty() {
                    ui.label(crate::ui_kit::mono_meta(
                        "未找到匹配设置项，可试试「别念出来」「系统体征」「单次任务步数」",
                        cap_px,
                        tp_search.text_muted,
                    ));
                }
            });
        ui.add_space(6.0);
    }

    if let Some(err_msg) = state.settings_save_failed_error.clone() {
        Frame::NONE
            .fill(palette::mix_color(tp_search.surface_1, tp_search.semantic_err, 0.12, 232))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp_search.semantic_err, 165)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::ui_kit::bold_text("保存未生效 · 已保留当前草稿", cap_px, tp_search.semantic_err));
                    ui.label(RichText::new(err_msg.as_str()).size(cap_px).color(tp_search.text_primary));
                    if crate::ui_kit::action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "重试保存",
                        tp_search.semantic_warn,
                        true,
                        elapsed,
                    )
                    .clicked()
                        && !state.saving_config
                    {
                        state.submit_core_config(api);
                    }
                });
            });
        ui.add_space(6.0);
    } else if let Some(until) = state.settings_undo_banner_until {
        if until > Instant::now() {
            Frame::NONE
                .fill(palette::mix_color(tp_search.surface_1, tp_search.semantic_ok, 0.10, 230))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp_search.semantic_ok, 150)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::ui_kit::bold_text("已保存 · 撤销", cap_px, tp_search.semantic_ok));
                        if state.settings_undo_snapshot.is_some()
                            && crate::ui_kit::action_pill_button(
                                ui,
                                None,
                                if state.saving_config {
                                    "正在回写撤销..."
                                } else {
                                    "撤销本次保存"
                                },
                                tp_search.accent_secondary,
                                true,
                                elapsed,
                            )
                            .clicked()
                            && !state.saving_config
                        {
                            state.settings_undo_banner_until = None;
                            if let Some(prev) = state
                                .settings_undo_snapshot
                                .take()
                                .and_then(|snap| serde_json::from_value::<ConfigViewResponse>(snap).ok())
                            {
                                let changed_keys = std::mem::take(&mut state.settings_undo_changed_keys);
                                let mut rollback_patch = build_undo_patch_from_snapshot(
                                    &prev,
                                    state.config_view.as_ref(),
                                    &changed_keys,
                                );
                                state.hydrate_from_config_view(&prev);
                                state.config_view = Some(prev);
                                if rollback_patch.is_empty() {
                                    rollback_patch = state.build_core_config_patch();
                                }
                                if !rollback_patch.is_empty() {
                                    state.saving_config = true;
                                    api.save_config(Value::Object(rollback_patch));
                                    state.copied_hint = Some((
                                        "已提交撤销变更并写回 Core 配置".to_string(),
                                        elapsed + 3.0,
                                    ));
                                }
                            }
                        }
                    });
                });
            ui.add_space(6.0);
        } else {
            state.settings_undo_banner_until = None;
        }
    }
    let mut dual_updater_actions = Vec::new();
    match state.sub_tab {
        SettingsSubTab::ModelAndCore => {
            render_model_core_tab(ui, api, state, elapsed);
            if let Some(du) = dual_updater {
                ui.add_space(12.0);
                dual_updater_actions.extend(crate::updater_ui::render_update_settings_section(
                    ui, du, elapsed,
                ));
            }
        }
        SettingsSubTab::ThemeCenter => {
            action =
                crate::theme_center::render_theme_center(ui, theme_center, theme_assets, elapsed)
                    .action;
        }
        SettingsSubTab::HostsAndWorkspaces => {
            render_hosts_workspaces_tab(ui, api, state, harnesses, elapsed)
        }
        SettingsSubTab::MobilePairing => render_mobile_pairing_tab(ui, api, state, elapsed),
        SettingsSubTab::SoulArk => render_soul_ark_tab(ui, api, state, elapsed),
        SettingsSubTab::Notify => {
            render_ion_ui_audio_section(ui, elapsed);
            ui.add_space(10.0);
            crate::ui_kit::stitch_divider(ui, &active_palette());
            ui.add_space(10.0);
            render_notify_settings_tab(ui, &mut state.notify, elapsed);
        }
        SettingsSubTab::DeveloperEcosystem => {
            dev_hub_panel::render(
                ui,
                api,
                &mut state.dev_hub_email,
                &mut state.developer_mode_enabled,
                &mut state.highest_debug_enabled,
                &mut state.dev_hub_post,
                &state.dev_ecosystem_responses,
                elapsed,
            );
            ui.add_space(16.0);
            plugin_marketplace_ui::render(
                ui,
                api,
                &mut state.marketplace_query,
                &state.dev_ecosystem_responses,
                elapsed,
            );
        }
    }
    ui.add_space(18.0);
    (action, dual_updater_actions)
}

fn render_ion_ui_audio_section(ui: &mut Ui, elapsed: f32) {
    let tp = active_palette();
    let cap_px = crate::theme::scaled_px(type_scale::CAPTION);
    crate::ui_kit::fading_section_header(
        ui,
        &tp,
        "00",
        "界面轻音反馈（ION 5 枚默认静默事件音）",
        "带冷却防打扰、单通道不重叠、Focus 自动静音",
    );
    ui.add_space(8.0);
    let Some(svc) = crate::notify::service() else {
        ui.label(
            RichText::new("通知音频服务尚未初始化，启动桌面客户端后可实时开启与试听。")
                .size(cap_px)
                .color(tp.text_muted),
        );
        return;
    };
    let mut cfg = svc.ion_ui_audio_config();
    let orig = cfg;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 6.0);
        toggle_pill_switch(ui, &mut cfg.enabled, "开启界面轻音反馈（默认关闭）", tp.accent_primary);
        toggle_pill_switch(ui, &mut cfg.do_not_disturb, "免打扰静音", tp.text_secondary);
        if cfg.enabled {
            let mut vol = cfg.volume as i32;
            ui.label(RichText::new(format!("轻音音量 {vol}%")).size(cap_px).color(tp.text_secondary));
            crate::ui_kit::styled_slider(ui, &mut vol, 10..=100, 120.0, tp.accent_primary);
            cfg.volume = vol.clamp(0, 100) as u32;
        }
    });
    if cfg != orig {
        svc.set_ion_ui_audio_config(cfg);
    }
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        ui.label(RichText::new("单次试听：").size(cap_px).color(tp.text_muted));
        for cue in crate::notify::models::IonAudioCue::ALL {
            let tip = format!(
                "{}（{}ms · 冷却 {}s）",
                cue.label_zh(),
                cue.duration_ms(),
                cue.cooldown_ms() / 1000
            );
            if action_pill_button(
                ui,
                Some(IconKind::VoiceWave),
                cue.label_zh(),
                tp.accent_secondary,
                false,
                elapsed,
            )
            .on_hover_text(tip)
            .clicked()
            {
                let _ = svc.preview_ion_cue(cue, cfg.volume);
            }
        }
    });
}

fn themed_modal_frame() -> Frame {
    let tp = active_palette();
    Frame::NONE
        .fill(tp.bg_glass_strong)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::new(1.0_f32, tp.border_glow))
        .inner_margin(Margin::symmetric(18, 16))
}

/// 4 主题高对比模型芯片（默认模型带主题高亮边框与底色，普通模型用玻璃卡片底色，点击移除）。
fn render_removable_model_chip(ui: &mut Ui, model: &str, is_default: bool) -> egui::Response {
    let tp = active_palette();
    let label = if is_default {
        format!("{model} (默认)")
    } else {
        model.to_string()
    };
    let text_col = if is_default {
        tp.text_primary
    } else {
        tp.text_secondary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label, FontId::proportional(12.0), text_col);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + vec2(18.0, 9.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(9);
        let accent = if is_default {
            tp.accent_primary
        } else {
            tp.accent_secondary
        };
        let fill = if resp.hovered() {
            palette::mix_color(
                tp.bg_elevated,
                crate::theme::active_palette().semantic_warn,
                0.20,
                238,
            )
        } else if is_default {
            palette::mix_color(tp.bg_elevated, accent, 0.22, 236)
        } else {
            palette::with_alpha(tp.bg_card, 224)
        };
        let bd = if resp.hovered() {
            palette::with_alpha(crate::theme::active_palette().semantic_warn, 190)
        } else if is_default {
            palette::with_alpha(accent, 190)
        } else {
            palette::with_alpha(tp.border_glass, 140)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
    }
    resp.on_hover_text("点击移除该模型")
}

/// 新增 / 编辑自定义供应商弹窗（支持按协议探测可用模型、多选/全选、手动添加，完全适配 4 主题）。
fn render_custom_provider_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut open = true;
    let mut submit = false;
    let mut cancel = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));

    egui::Window::new("custom_provider_form")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(Order::Foreground)
        .frame(themed_modal_frame())
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_min_width(420.0);
            ui.set_max_width(480.0);
            let max_h = (ctx.screen_rect().height() - 120.0).clamp(320.0, 600.0);
            ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .id_salt("custom_provider_form_scroll")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                        ui.painter()
                            .rect_filled(r, CornerRadius::same(2), tp.accent_highlight);
                        ui.add_space(6.0);
                        ui.label(crate::ui_kit::bold_text(
                            if state.editing_custom_id.is_some() {
                                "编辑自定义供应商"
                            } else {
                                "新增自定义供应商"
                            },
                            16.0,
                            tp.text_primary,
                        ));
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(if state.editing_custom_id.is_some() {
                            "修改后点击保存立即生效；API Key 留空则沿用已保存凭据。"
                        } else {
                            "保存后将作为自定义卡片加入供应商列表，并可立即切换为当前生效供应商。"
                        })
                        .size(12.0)
                        .color(tp.text_muted),
                    );
                    ui.add_space(10.0);

                    let themed_field = |ui: &mut Ui,
                                        id_key: &str,
                                        label: &str,
                                        hint: &str,
                                        buf: &mut String,
                                        password: bool| {
                        ui.label(RichText::new(label).size(12.0).color(tp.text_secondary));
                        ui.add_space(3.0);
                        let te_id = ui.make_persistent_id(id_key);
                        let focused = ui.memory(|m| m.has_focus(te_id));
                        let stroke = if focused {
                            Stroke::new(1.4_f32, tp.accent_primary)
                        } else {
                            Stroke::new(1.0_f32, tp.border_glass)
                        };
                        Frame::NONE
                            .fill(tp.bg_input)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(9, 6))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(buf)
                                        .id(te_id)
                                        .text_color(tp.text_primary)
                                        .frame(false)
                                        .password(password)
                                        .hint_text(hint)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        ui.add_space(8.0);
                    };

                    if state.editing_custom_id.is_some() {
                        ui.label(
                            RichText::new("ID（编辑时不可更改）")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(state.custom_form_id.as_str())
                                .size(12.5)
                                .monospace()
                                .color(tp.accent_secondary),
                        );
                        ui.add_space(8.0);
                    } else {
                        themed_field(
                            ui,
                            "custom_prov_id",
                            "ID（唯一标识，自动规范为小写字母/数字/连字符，留空按名称推导）",
                            "例如 my-relay（可留空自动推导）",
                            &mut state.custom_form_id,
                            false,
                        );
                    }
                    themed_field(
                        ui,
                        "custom_prov_name",
                        "显示名称",
                        "例如 自定义中转站 / MyRelay",
                        &mut state.custom_form_name,
                        false,
                    );
                    themed_field(
                        ui,
                        "custom_prov_base_url",
                        "Base URL",
                        "https://api.example.com/v1",
                        &mut state.custom_form_base_url,
                        false,
                    );
                    themed_field(
                        ui,
                        "custom_prov_api_key",
                        if state.editing_custom_id.is_some() {
                            "API Key（留空表示沿用已保存凭据）"
                        } else {
                            "API Key（免 Key 本地端点可留空）"
                        },
                        "输入 API Key...",
                        &mut state.custom_form_api_key,
                        true,
                    );

                    ui.label(
                        RichText::new("接口协议")
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for pr in ["openai", "anthropic", "gemini"] {
                            let active = state.custom_form_protocol.eq_ignore_ascii_case(pr);
                            if mini_chip(ui, pr, active, tp.accent_secondary).clicked() {
                                state.custom_form_protocol = pr.to_string();
                            }
                        }
                    });
                    ui.add_space(9.0);

                    // 模型清单与按协议探测可用模型
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("模型清单（首个为默认模型）")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let lbl = if state.probe_state == 1 {
                                "获取中..."
                            } else {
                                "获取可用模型"
                            };
                            if action_pill_button(
                                ui,
                                Some(IconKind::RefreshSync),
                                lbl,
                                tp.accent_primary,
                                state.probe_state != 1,
                                elapsed,
                            )
                            .on_hover_text("按当前协议向端点探测可用模型列表")
                            .clicked()
                                && state.probe_state != 1
                            {
                                state.probe_state = 1;
                                state.probe_error = None;
                                api.probe_models(
                                    state.custom_form_base_url.trim().to_string(),
                                    state.custom_form_api_key.trim().to_string(),
                                    state.custom_form_protocol.clone(),
                                    state.custom_form_id.trim().to_string(),
                                );
                            }
                        });
                    });
                    ui.add_space(4.0);

                    match state.probe_state {
                        2 => {
                            if state.probed_models.is_empty() {
                                ui.label(
                                    RichText::new("端点未返回模型，可在下方手动添加。")
                                        .size(12.0)
                                        .color(crate::theme::active_palette().semantic_warn),
                                );
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "探测到 {} 个模型",
                                            state.probed_models.len()
                                        ))
                                        .size(12.0)
                                        .color(tp.text_muted),
                                    );
                                    ui.add_space(6.0);
                                    let all_selected = !state.probed_models.is_empty()
                                        && state
                                            .probed_models
                                            .iter()
                                            .all(|m| state.custom_form_models.contains(m));
                                    let chip = if all_selected {
                                        "取消全选"
                                    } else {
                                        "全选"
                                    };
                                    if mini_chip(ui, chip, all_selected, tp.accent_secondary)
                                        .clicked()
                                    {
                                        if all_selected {
                                            state.custom_form_models.clear();
                                        } else {
                                            state.custom_form_models = state.probed_models.clone();
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                                ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                                    .id_salt("probe_models_scroll")
                                    .max_height(140.0)
                                    .show(ui, |ui| {
                                        for m in state.probed_models.clone() {
                                            let mut on = state.custom_form_models.contains(&m);
                                            if crate::ui_kit::toggle_pill_switch(
                                                ui,
                                                &mut on,
                                                m.as_str(),
                                                tp.accent_primary,
                                            )
                                            .changed()
                                            {
                                                if on {
                                                    if !state.custom_form_models.contains(&m) {
                                                        state.custom_form_models.push(m);
                                                    }
                                                } else {
                                                    state.custom_form_models.retain(|x| x != &m);
                                                }
                                            }
                                        }
                                    });
                            }
                        }
                        3 => {
                            let msg = state
                                .probe_error
                                .clone()
                                .unwrap_or_else(|| "探测失败".to_string());
                            ui.label(
                                RichText::new(msg)
                                    .size(12.0)
                                    .color(crate::theme::active_palette().semantic_warn),
                            );
                            ui.label(
                                RichText::new("也可直接在下方手动填写模型名称。")
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }
                        _ => {}
                    }

                    if !state.custom_form_models.is_empty() {
                        ui.add_space(6.0);
                        let mut remove_idx: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                            for (i, m) in state.custom_form_models.iter().enumerate() {
                                if render_removable_model_chip(ui, m, i == 0).clicked() {
                                    remove_idx = Some(i);
                                }
                            }
                        });
                        if let Some(i) = remove_idx {
                            state.custom_form_models.remove(i);
                        }
                    }

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let man_id = ui.make_persistent_id("custom_prov_manual_model");
                        let man_focused = ui.memory(|m| m.has_focus(man_id));
                        Frame::NONE
                            .fill(tp.bg_input)
                            .stroke(Stroke::new(
                                if man_focused { 1.4_f32 } else { 1.0_f32 },
                                if man_focused {
                                    tp.accent_primary
                                } else {
                                    tp.border_glass
                                },
                            ))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(9, 6))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.custom_form_model)
                                        .id(man_id)
                                        .text_color(tp.text_primary)
                                        .frame(false)
                                        .hint_text("手动输入模型名，例如 gpt-4o / deepseek-chat")
                                        .desired_width(260.0),
                                );
                            });
                        ui.add_space(6.0);
                        if action_pill_button(
                            ui,
                            None,
                            "添加",
                            tp.accent_secondary,
                            !state.custom_form_model.trim().is_empty(),
                            elapsed,
                        )
                        .clicked()
                        {
                            let m = state.custom_form_model.trim().to_string();
                            if is_clean_model_id(&m) && !state.custom_form_models.contains(&m) {
                                state.custom_form_models.push(m);
                            }
                            state.custom_form_model.clear();
                        }
                    });

                    ui.add_space(8.0);
                    toggle_pill_switch(
                        ui,
                        &mut state.custom_form_activate_on_save,
                        "保存后立即设为当前生效供应商",
                        tp.semantic_ok,
                    );

                    if let Some(err) = &state.custom_form_error {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(err.as_str())
                                .size(12.0)
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    }

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let save_lbl = if state.custom_form_saving {
                            "保存中..."
                        } else {
                            "保存"
                        };
                        if action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            save_lbl,
                            tp.accent_highlight,
                            !state.custom_form_saving,
                            elapsed,
                        )
                        .clicked()
                            && !state.custom_form_saving
                        {
                            submit = true;
                        }
                        ui.add_space(8.0);
                        if action_pill_button(ui, None, "取消", tp.text_secondary, false, elapsed)
                            .clicked()
                            && !state.custom_form_saving
                        {
                            cancel = true;
                        }
                    });
                });
        });

    if (cancel || !open) && !state.custom_form_saving {
        state.custom_form_open = false;
        state.editing_custom_id = None;
        state.custom_form_error = None;
        return;
    }
    if submit {
        let name = state.custom_form_name.trim().to_string();
        let id = if state.editing_custom_id.is_some() {
            state.custom_form_id.trim().to_string()
        } else {
            let norm = normalize_custom_provider_id(&state.custom_form_id, &name);
            if !norm.is_empty() {
                state.custom_form_id = norm.clone();
            }
            norm
        };
        let base = state.custom_form_base_url.trim().to_string();
        let proto = state.custom_form_protocol.clone();
        let key = state.custom_form_api_key.trim().to_string();
        let mut models: Vec<String> = state
            .custom_form_models
            .iter()
            .map(|s| s.trim())
            .filter(|s| is_clean_model_id(s))
            .map(str::to_string)
            .collect();
        let manual = state.custom_form_model.trim().to_string();
        if is_clean_model_id(&manual) && !models.contains(&manual) {
            models.push(manual);
        }
        models.truncate(MAX_SYNCED_PROVIDER_MODELS);
        let existing_default = state
            .editing_custom_id
            .as_deref()
            .and_then(|eid| state.providers.iter().find(|p| p.id == eid))
            .map(|p| p.default_model.trim().to_string())
            .filter(|dm| !dm.is_empty() && models.iter().any(|m| m == dm));
        let default_model = existing_default
            .or_else(|| models.first().cloned())
            .unwrap_or_default();

        let err: Option<String> = if id.is_empty() {
            Some(
                "无法从输入或名称推导出英文/数字 ID，请在 ID 栏填入如 my-relay 的小写英文标识"
                    .to_string(),
            )
        } else if !is_valid_custom_provider_id(&id) {
            Some(
                "ID 须以小写字母或数字开头，仅含小写字母、数字、下划线或连字符，且不超过 48 个字符"
                    .to_string(),
            )
        } else if name.is_empty() {
            Some("显示名称不能为空".to_string())
        } else if !base.starts_with("http://") && !base.starts_with("https://") {
            Some("Base URL 必须以 http:// 或 https:// 开头".to_string())
        } else if models.is_empty() {
            Some("请至少添加一个模型（可点击「获取可用模型」或手动输入）".to_string())
        } else {
            None
        };

        if let Some(e) = err {
            state.custom_form_error = Some(e);
        } else {
            // 保持弹窗打开并进入保存态，待服务端明确返回 ok: true 再关闭并清空，失败时完整保留输入
            state.custom_form_error = None;
            state.custom_form_saving = true;
            state.pending_activate_custom_provider = if state.custom_form_activate_on_save {
                Some((
                    id.clone(),
                    proto.clone(),
                    base.clone(),
                    default_model.clone(),
                ))
            } else {
                None
            };
            api.save_custom_provider(id, name, proto, base, default_model, models, key);
        }
    }
}

/// 删除自定义供应商二次确认弹窗（4 主题琉璃皮肤）。
fn render_confirm_remove_provider_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let Some(id) = state.pending_remove_provider.clone() else {
        return;
    };
    let tp = active_palette();
    let mut decision: Option<bool> =
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            Some(false)
        } else {
            None
        };

    egui::Window::new("confirm_remove_provider")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(themed_modal_frame())
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_max_width(348.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(2),
                    crate::theme::active_palette().semantic_warn,
                );
                ui.add_space(6.0);
                ui.label(crate::ui_kit::bold_text(
                    "删除自定义供应商",
                    16.0,
                    tp.text_primary,
                ));
            });
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("确定移除自定义供应商「{id}」？"))
                    .size(12.5)
                    .color(tp.text_primary),
            );
            ui.add_space(5.0);
            ui.label(
                RichText::new("将从 llm.providers 配置中移除该条目，并同步刷新可选模型目录。")
                    .size(12.0)
                    .color(tp.text_muted),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if action_pill_button(
                    ui,
                    None,
                    "确认删除",
                    crate::theme::active_palette().semantic_warn,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    decision = Some(true);
                }
                ui.add_space(8.0);
                if action_pill_button(ui, None, "取消", tp.text_secondary, false, elapsed).clicked()
                {
                    decision = Some(false);
                }
            });
        });

    match decision {
        Some(true) => {
            api.remove_custom_provider(id);
            state.pending_remove_provider = None;
        }
        Some(false) => state.pending_remove_provider = None,
        None => {}
    }
}

/// 「同步模型」管理弹窗：按协议探测当前端点可用模型，支持全选/多选/手动增删并保存至当前供应商（4 主题适配）。
fn render_sync_models_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let mut save = false;

    egui::Window::new("sync_model_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(themed_modal_frame())
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(440.0);
            ui.set_max_width(560.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(2), tp.accent_highlight);
                ui.add_space(6.0);
                ui.label(crate::ui_kit::bold_text(
                    "管理快捷模型",
                    16.0,
                    tp.text_primary,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(ui, None, "关闭", tp.text_secondary, false, elapsed)
                        .clicked()
                    {
                        close = true;
                    }
                    ui.add_space(6.0);
                    if action_pill_button(
                        ui,
                        Some(IconKind::Check),
                        "保存",
                        tp.accent_highlight,
                        true,
                        elapsed,
                    )
                    .on_hover_text("将当前模型清单保存到该供应商配置")
                    .clicked()
                    {
                        save = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "管理「{}」的快捷模型清单；保存后将同步更新设置页与对话模型选择器。",
                    if state.selected_provider.trim().is_empty() {
                        "(未选中供应商)"
                    } else {
                        state.selected_provider.as_str()
                    }
                ))
                .size(12.0)
                .color(tp.text_muted),
            );
            ui.add_space(10.0);

            ui.label(
                RichText::new(format!("当前清单 · {} 个", state.managed_models.len()))
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            ui.add_space(4.0);
            if state.managed_models.is_empty() {
                ui.label(
                    RichText::new("暂无已选模型，可从下方探测结果勾选或手动添加。")
                        .size(12.0)
                        .color(tp.text_muted),
                );
            } else {
                let mut remove_idx: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                    for (i, m) in state.managed_models.iter().enumerate() {
                        if render_removable_model_chip(ui, m, i == 0).clicked() {
                            remove_idx = Some(i);
                        }
                    }
                });
                if let Some(i) = remove_idx {
                    state.managed_models.remove(i);
                }
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("端点可用模型")
                        .size(12.0)
                        .color(tp.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let lbl = if state.sync_state == 1 {
                        "拉取中..."
                    } else {
                        "刷新"
                    };
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        lbl,
                        tp.accent_secondary,
                        state.sync_state != 1,
                        elapsed,
                    )
                    .on_hover_text("重新向当前端点探测可用模型")
                    .clicked()
                        && state.sync_state != 1
                    {
                        state.sync_state = 1;
                        state.sync_error = None;
                        api.probe_models(
                            state.base_url.trim().to_string(),
                            state.api_key_input.trim().to_string(),
                            state.protocol.clone(),
                            state.selected_provider.clone(),
                        );
                    }
                });
            });
            ui.add_space(4.0);

            match state.sync_state {
                1 => {
                    ui.label(
                        RichText::new("正在向端点探测可用模型列表…")
                            .size(12.0)
                            .color(tp.accent_secondary),
                    );
                }
                2 => {
                    if state.sync_models.is_empty() {
                        ui.label(
                            RichText::new("端点未返回模型，可在下方手动添加。")
                                .size(12.0)
                                .color(crate::theme::active_palette().semantic_warn),
                        );
                    } else {
                        let all_in = state
                            .sync_models
                            .iter()
                            .all(|m| state.managed_models.contains(m));
                        ui.horizontal(|ui| {
                            if mini_chip(
                                ui,
                                if all_in {
                                    "全部移除"
                                } else {
                                    "全部加入"
                                },
                                all_in,
                                tp.accent_secondary,
                            )
                            .clicked()
                            {
                                if all_in {
                                    let probed = state.sync_models.clone();
                                    state.managed_models.retain(|m| !probed.contains(m));
                                } else {
                                    for m in state.sync_models.clone() {
                                        if !state.managed_models.contains(&m) {
                                            state.managed_models.push(m);
                                        }
                                    }
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .id_salt("managed_models_scroll")
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for m in state.sync_models.clone() {
                                    let mut on = state.managed_models.contains(&m);
                                    if crate::ui_kit::toggle_pill_switch(
                                        ui,
                                        &mut on,
                                        m.as_str(),
                                        tp.accent_primary,
                                    )
                                    .changed()
                                    {
                                        if on {
                                            if !state.managed_models.contains(&m) {
                                                state.managed_models.push(m);
                                            }
                                        } else {
                                            state.managed_models.retain(|x| x != &m);
                                        }
                                    }
                                }
                            });
                    }
                }
                3 => {
                    let msg = state
                        .sync_error
                        .clone()
                        .unwrap_or_else(|| "拉取失败".to_string());
                    ui.label(
                        RichText::new(msg)
                            .size(12.0)
                            .color(crate::theme::active_palette().semantic_warn),
                    );
                }
                _ => {}
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                Frame::NONE
                    .fill(tp.bg_input)
                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.managed_model_input)
                                .frame(false)
                                .hint_text("手动添加模型名称...")
                                .desired_width(260.0),
                        );
                    });
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    None,
                    "添加",
                    tp.accent_secondary,
                    !state.managed_model_input.trim().is_empty(),
                    elapsed,
                )
                .clicked()
                {
                    let m = state.managed_model_input.trim().to_string();
                    if !m.is_empty() && !state.managed_models.contains(&m) {
                        state.managed_models.push(m);
                    }
                    state.managed_model_input.clear();
                }
            });
        });

    if save {
        state.save_structured_provider_models(api);
        state.sync_modal_open = false;
    } else if close {
        state.sync_modal_open = false;
    }
}

fn render_settings_header(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
    show_tabs: bool,
) {
    let tp = active_palette();
    let tabs: Vec<_> = SettingsSubTab::ALL
        .into_iter()
        .chain([SettingsSubTab::DeveloperEcosystem])
        .filter(|_| show_tabs)
        .map(|tab| {
            let short = match tab {
                SettingsSubTab::ModelAndCore => "模型",
                SettingsSubTab::HostsAndWorkspaces => "宿主",
                SettingsSubTab::MobilePairing => "手机",
                SettingsSubTab::SoulArk => "方舟",
                SettingsSubTab::ThemeCenter => "主题",
                SettingsSubTab::Notify => "通知",
                SettingsSubTab::DeveloperEcosystem => "开发者",
            };
            (short, state.sub_tab == tab, tab.accent())
        })
        .collect();
    let chosen = crate::ui_kit::compact_toolbar_header(
        ui,
        &tp,
        IconKind::Layers,
        "系统设置",
        &tabs,
        tp.accent_secondary,
        elapsed,
        |ui| {
            if show_tabs {
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    "向导",
                    tp.semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    state.wizard_open = true;
                    state.wizard_step = 0;
                    api.fetch_setup_status();
                    api.fetch_llm_providers();
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.refresh_all(api);
                }
            }
        },
    );
    if let Some(index) = chosen {
        if let Some(tab) = SettingsSubTab::ALL
            .into_iter()
            .chain([SettingsSubTab::DeveloperEcosystem])
            .nth(index)
        {
            select_settings_subtab(api, state, tab);
        }
    }
}

fn render_model_core_tab(ui: &mut Ui, api: &ApiHub, state: &mut SettingsPanelState, elapsed: f32) {
    let tp = active_palette();

    // ── 分区切换栏：模型与核心配置 / 灵魂机制 · 换气与自治 / Live2D 与桌宠浮窗 ──
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        if action_pill_button(
            ui,
            Some(IconKind::Layers),
            "模型与核心配置",
            tp.accent_primary,
            state.model_core_section == 0,
            elapsed,
        )
        .clicked()
        {
            state.model_core_section = 0;
        }
        if action_pill_button(
            ui,
            Some(IconKind::VitalPulse),
            "灵魂机制 · 换气与自治",
            tp.semantic_ok,
            state.model_core_section == 1,
            elapsed,
        )
        .on_hover_text("调节三档肺活量水位、换气压缩、退化守门、自主思考与 ECHO/HMM/《墨》引擎")
        .clicked()
        {
            state.model_core_section = 1;
            api.fetch_config();
        }
        if action_pill_button(
            ui,
            Some(IconKind::FloatingPet),
            "Live2D 与桌宠浮窗",
            tp.accent_highlight,
            state.model_core_section == 2,
            elapsed,
        )
        .on_hover_text("配置逐像素透明穿透、防误锁强制交互、功耗档位、全屏免打扰、老板键与显存预算")
        .clicked()
        {
            state.model_core_section = 2;
        }
    });
    ui.add_space(10.0);

    if state.model_core_section == 1 {
        render_soul_mechanisms_tab(ui, api, state, elapsed);
        return;
    }
    if state.model_core_section == 2 {
        render_live2d_pet_section(ui, state, elapsed);
        return;
    }

    // ── 0. 当前外观紧凑摘要条（52px 一行，一键直达主题中心） ───────────────
    render_compact_theme_summary_bar(ui, state, elapsed);
    ui.add_space(10.0);

    // ── 1. 供应商快速选择网格 ───────────────────────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "模型供应商快速选型 (支持 13+ 主流云端与本地免 Key 模型)",
                14.0,
                tp.text_primary,
            ));
            ui.label(
                RichText::new(format!("已载入 {} 家", state.providers.len()))
                    .size(12.0)
                    .color(tp.text_muted),
            );
        });
        ui.add_space(8.0);

        if state.providers.is_empty() {
            let retry_ready = provider_retry_is_ready(state.providers_last_fetch_at, Instant::now());
            if !state.providers_loading && retry_ready {
                state.providers_loading = true;
                state.providers_last_fetch_at = Some(Instant::now());
                api.fetch_llm_providers();
            }
            ui.horizontal_wrapped(|ui| {
                if let Some(error) = state
                    .providers_error
                    .as_deref()
                    .filter(|error| !error.trim().is_empty())
                {
                    ui.label(
                        RichText::new(format!(
                            "拉取供应商清单失败：{error}（可点击右侧重试，或直接于下方手动填写 Base URL 与 Model）"
                        ))
                        .size(12.2)
                        .color(tp.semantic_warn),
                    );
                } else {
                    ui.label(
                        RichText::new(
                            "正在从 Core 拉取供应商清单，或可直接于下方手动填写 Base URL 与 Model。",
                        )
                        .size(12.5)
                        .color(tp.text_muted),
                    );
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重试拉取",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.providers_loading = true;
                    state.providers_error = None;
                    state.providers_last_fetch_at = Some(Instant::now());
                    api.fetch_config();
                    api.fetch_llm_providers();
                }
            });
        } else {
            let mut providers_snapshot = state.providers.clone();
            // 内置预设在前，自定义供应商按创建时间排在末尾（基于服务端 custom / preset 标志，不硬编码内置 ID 表）
            providers_snapshot.sort_by(|a, b| {
                let (ac, bc) = (a.is_custom_provider(), b.is_custom_provider());
                if ac != bc {
                    return ac.cmp(&bc);
                }
                if ac && bc {
                    return a.created_at.cmp(&b.created_at);
                }
                std::cmp::Ordering::Equal
            });
            // LG-004：将 72px 供应商大框墙收敛为 32px 高密度紧凑流式胶囊带 + 同高「+ 自定义」按钮
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for p in &providers_snapshot {
                    let selected = state.selected_provider == p.id;
                    let is_custom = p.is_custom_provider();
                    let (card_resp, del_clicked) = render_provider_pill(ui, p, selected, is_custom);
                    if del_clicked {
                        state.pending_remove_provider = Some(p.id.clone());
                    } else if card_resp.double_clicked() && is_custom {
                        state.editing_custom_id = Some(p.id.clone());
                        state.custom_form_id = p.id.clone();
                        state.custom_form_name = p.name.clone();
                        state.custom_form_base_url = p.base_url.clone();
                        state.custom_form_protocol = p.protocol.clone();
                        state.custom_form_api_key.clear();
                        state.custom_form_models = p.models.clone();
                        state.custom_form_model.clear();
                        state.probed_models.clear();
                        state.probe_state = 0;
                        state.probe_error = None;
                        state.custom_form_error = None;
                        state.custom_form_open = true;
                    } else if card_resp.clicked() {
                        state.select_provider(p, api);
                    }
                }

                // 紧随胶囊带末尾：同高 32px「+ 自定义」紧凑胶囊按钮
                let add_galley = ui.painter().layout_no_wrap(
                    "+ 自定义".to_string(),
                    FontId::proportional(12.5),
                    tp.text_primary,
                );
                let add_w = (add_galley.size().x + 22.0).max(86.0).ceil();
                let (add_rect, add_resp) =
                    ui.allocate_exact_size(vec2(add_w, 32.0), Sense::click());
                let ah = crate::ui_motion::animate_bool(
                    ui.ctx(),
                    add_resp.id.with("prov_add_hov"),
                    add_resp.hovered(),
                    0.14,
                );
                if ui.is_rect_visible(add_rect) {
                    let p = ui.painter();
                    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 16 });
                    p.rect_filled(
                        add_rect,
                        cr,
                        palette::mix_color(
                            tp.bg_card,
                            tp.accent_primary,
                            0.04 + 0.10 * ah,
                            if tp.is_light { 234 } else { (196.0 + 32.0 * ah) as u8 },
                        ),
                    );
                    p.rect_stroke(
                        add_rect,
                        cr,
                        Stroke::new(
                            1.0_f32,
                            palette::mix_color(
                                tp.border_glass,
                                tp.accent_primary,
                                0.30 + 0.55 * ah,
                                (145.0 + 75.0 * ah) as u8,
                            ),
                        ),
                        StrokeKind::Inside,
                    );
                    p.galley(
                        pos2(
                            add_rect.center().x - add_galley.size().x * 0.5,
                            add_rect.center().y - add_galley.size().y * 0.5,
                        ),
                        add_galley,
                        if add_resp.hovered() {
                            tp.text_primary
                        } else {
                            tp.accent_primary
                        },
                    );
                }
                if add_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if add_resp
                    .on_hover_text(
                        "新增自定义 OpenAI / Anthropic / Gemini 兼容端点（双击已有自定义胶囊可编辑）",
                    )
                    .clicked()
                {
                    state.custom_form_open = true;
                    state.custom_form_error = None;
                    state.editing_custom_id = None;
                    state.custom_form_id.clear();
                    state.custom_form_name.clear();
                    state.custom_form_base_url.clear();
                    state.custom_form_api_key.clear();
                    state.custom_form_models.clear();
                    state.custom_form_model.clear();
                    state.probed_models.clear();
                    state.probe_state = 0;
                    state.probe_error = None;
                }
            });
        }
    });

    ui.add_space(12.0);

    // ── 2. 连接参数与零明文 API Key 配置 ────────────────────────────────────
    glass_section_box(ui, crate::theme::active_palette().semantic_ok, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "模型端点与安全凭据",
                14.0,
                tp.text_primary,
            ));
            if state.keyless {
                status_beacon(
                    ui,
                    "本地免 Key 模式",
                    crate::theme::active_palette().accent_highlight,
                    false,
                    elapsed,
                );
            } else if state.has_saved_key {
                let src_lbl = if state.saved_key_source.trim().is_empty()
                    || state.saved_key_source == "none"
                {
                    "已配置"
                } else {
                    state.saved_key_source.as_str()
                };
                status_beacon(
                    ui,
                    &format!("凭据已配置 ({src_lbl})"),
                    crate::theme::active_palette().semantic_ok,
                    false,
                    elapsed,
                );
            } else {
                status_beacon(
                    ui,
                    "尚未配置 API Key",
                    crate::theme::active_palette().semantic_warn,
                    false,
                    elapsed,
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .on_hover_text("重新拉取当前模型配置、供应商列表与模型清单")
                .clicked()
                {
                    state.llm_form_dirty = false;
                    api.fetch_config();
                    api.fetch_llm_providers();
                    api.fetch_models();
                    if !state.selected_provider.trim().is_empty() {
                        api.fetch_llm_models(Some(state.selected_provider.clone()));
                    }
                }
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "同步模型",
                    tp.accent_highlight,
                    true,
                    elapsed,
                )
                .on_hover_text("探测当前端点可用模型并管理该供应商快捷模型清单")
                .clicked()
                {
                    state.sync_modal_open = true;
                    state.sync_state = 1;
                    state.sync_error = None;
                    let cur_provider = state.selected_provider.clone();
                    if state.managed_models.is_empty() {
                        state.managed_models = state
                            .providers
                            .iter()
                            .find(|p| p.id == cur_provider)
                            .map(|p| p.models.clone())
                            .unwrap_or_default();
                    }
                    state.managed_model_input.clear();
                    api.probe_models(
                        state.base_url.trim().to_string(),
                        state.api_key_input.trim().to_string(),
                        state.protocol.clone(),
                        cur_provider,
                    );
                }
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    if state.draft_probe_busy {
                        "探测中..."
                    } else {
                        "探测可用模型"
                    },
                    tp.accent_primary,
                    !state.draft_probe_busy && !state.base_url.trim().is_empty(),
                    elapsed,
                )
                .on_hover_text(
                    "保存前直接用当前 Base URL 与 API Key 探测上游模型及其上下文/模态能力",
                )
                .clicked()
                    && !state.draft_probe_busy
                    && !state.base_url.trim().is_empty()
                {
                    state.draft_probe_busy = true;
                    state.draft_probe_hint = None;
                    api.probe_models(
                        state.base_url.trim().to_string(),
                        state.api_key_input.trim().to_string(),
                        state.protocol.clone(),
                        state.selected_provider.clone(),
                    );
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("接口协议:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for pr in ["openai", "anthropic", "gemini"] {
                if mini_chip(
                    ui,
                    pr,
                    state.protocol.eq_ignore_ascii_case(pr),
                    tp.accent_secondary,
                )
                .clicked()
                {
                    state.protocol = pr.to_string();
                    state.llm_form_dirty = true;
                }
            }
            ui.add_space(10.0);
            toggle_pill_switch(
                ui,
                &mut state.keyless,
                "本地免 Key 模型 (Ollama / LM Studio)",
                crate::theme::active_palette().accent_highlight,
            );
        });

        ui.add_space(8.0);
        if ui.available_width() >= 560.0 {
            ui.columns(2, |cols| {
                render_provider_id_field(&mut cols[0], state);
                render_key_slot_field(&mut cols[1], state);
            });
        } else {
            render_provider_id_field(ui, state);
            render_key_slot_field(ui, state);
        }
        ui.add_space(3.0);
        ui.label(
            RichText::new(
                "说明：系统默认通过本机 Windows 加密密钥库按供应商独立保管，避免多供应商切换混用；高级用户也可指定环境变量引用，免密本地模型可留空。",
            )
            .size(12.0)
            .color(tp.text_muted),
        );

        ui.add_space(8.0);
        if ui.available_width() >= 480.0 {
            ui.columns(2, |cols| {
                if labeled_input_box(
                    &mut cols[0],
                    "Base URL (接口基础地址)",
                    &mut state.base_url,
                    "例如 https://api.deepseek.com 或 http://127.0.0.1:11434/v1",
                    false,
                ) {
                    state.llm_form_dirty = true;
                }
                if labeled_input_box(
                    &mut cols[1],
                    "Model (模型标识)",
                    &mut state.model,
                    "例如 deepseek-chat / claude-sonnet-4 / qwen2.5",
                    false,
                ) {
                    state.llm_form_dirty = true;
                }
            });
        } else {
            if labeled_input_box(
                ui,
                "Base URL (接口基础地址)",
                &mut state.base_url,
                "例如 https://api.deepseek.com 或 http://127.0.0.1:11434/v1",
                false,
            ) {
                state.llm_form_dirty = true;
            }
            if labeled_input_box(
                ui,
                "Model (模型标识)",
                &mut state.model,
                "例如 deepseek-chat / claude-sonnet-4 / qwen2.5",
                false,
            ) {
                state.llm_form_dirty = true;
            }
        }

        // 从所选供应商或 /api/llm/models 提供一键点选模型芯片
        let suggested_models = collect_model_suggestions(state);
        if !suggested_models.is_empty() {
            ui.add_space(7.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("快捷模型点选:")
                        .size(12.0)
                        .color(tp.text_muted),
                );
                for m in suggested_models.iter().take(48) {
                    if mini_chip(
                        ui,
                        m,
                        state.model == *m,
                        crate::theme::active_palette().semantic_ok,
                    )
                    .on_hover_text("点击填入默认模型栏（再点右侧「设为全局默认」立即生效）")
                    .clicked()
                    {
                        state.model = m.clone();
                        state.llm_form_dirty = true;
                    }
                }
                if !state.model.trim().is_empty() {
                    if state.is_global_default_model(&state.selected_provider, &state.model) {
                        crate::ui_kit::semantic_badge(ui, &tp, "当前全局默认", tp.semantic_ok);
                    } else if mini_chip(ui, "设为全局默认", false, tp.accent_primary)
                        .on_hover_text("立即将该供应商与模型写入全局配置，对所有新会话生效")
                        .clicked()
                        && !state.saving_config
                    {
                        let target = state.model.clone();
                        state.set_global_default_model(api, &target);
                    }
                }
            });
        }

        // API Key 密码掩码输入框（严格仅提交修改，绝不显示历史明文）
        if !state.keyless {
            ui.add_space(9.0);
            ui.horizontal_wrapped(|ui| {
                let (lr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    lr.center(),
                    13.0,
                    IconKind::Lock,
                    crate::theme::active_palette().semantic_warn,
                    elapsed,
                );
                ui.label(
                    RichText::new("API Key (留空保留当前已存密钥，仅填写新密钥时才提交覆盖)")
                        .size(12.0)
                        .color(tp.text_secondary),
                );
                if mini_chip(
                    ui,
                    if state.show_api_key {
                        "隐藏明文"
                    } else {
                        "临时显隐"
                    },
                    state.show_api_key,
                    crate::theme::active_palette().semantic_warn,
                )
                .clicked()
                {
                    state.show_api_key = !state.show_api_key;
                }
            });
            ui.add_space(4.0);
            let key_te_id = ui.make_persistent_id("settings_main_api_key_input");
            let key_focused = ui.memory(|m| m.has_focus(key_te_id));
            Frame::NONE
                .fill(tp.bg_input)
                .stroke(Stroke::new(
                    if key_focused { 1.4_f32 } else { 1.0_f32 },
                    if key_focused {
                        tp.accent_primary
                    } else {
                        tp.border_glass
                    },
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.api_key_input)
                                .id(key_te_id)
                                .text_color(tp.text_primary)
                                .frame(false)
                                .password(!state.show_api_key)
                                .hint_text(if state.has_saved_key {
                                    "已安全保存 (留空不修改；输入新密钥以替换)"
                                } else {
                                    "输入新 API Key (不落日志、保存后立即清空前端缓存)"
                                })
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        state.llm_form_dirty = true;
                    }
                });
        }

        // 草稿探测反馈条
        if let Some((hint, ok)) = &state.draft_probe_hint {
            ui.add_space(6.0);
            let col = if *ok {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            ui.label(
                RichText::new(hint.as_str())
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(col),
            );
        }

        // ── 2b. 逐模型能力精细自定义（多模态视觉 / 上下文窗口 / 最大输出 / 思考强度 / 关思考兼容）──
        render_provider_model_profiles_editor(ui, api, state, elapsed);
    });

    ui.add_space(12.0);

    // ── 3. 核心运行参数 ─────────────────────────────────────────────────────
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.label(crate::ui_kit::bold_text(
            "核心运行参数与引擎开关",
            14.0,
            tp.text_primary,
        ));
        ui.add_space(8.0);

        let hl_steps = state.settings_highlight_key.as_deref() == Some("harness_max_steps");
        let steps_frame = if hl_steps {
            Frame::NONE
                .fill(palette::mix_color(tp.surface_1, tp.accent_primary, 0.10, 224))
                .stroke(Stroke::new(1.5_f32, tp.accent_primary))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(8, 6))
        } else {
            Frame::NONE
        };
        steps_frame.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("内置 Harness 默认步数上限 (单次任务步数):")
                        .size(12.5)
                        .color(if hl_steps { tp.accent_primary } else { tp.text_secondary }),
                );
                for (val, label) in [
                    (120_u32, "120 步"),
                    (300_u32, "300 步"),
                    (0_u32, "无限续航"),
                ] {
                    let acc = if val == 0 {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.accent_secondary
                    };
                    if mini_chip(ui, label, state.harness_max_steps == val, acc).clicked() {
                        state.harness_max_steps = val;
                    }
                }
                if hl_steps {
                    mini_badge(ui, "搜索定位", tp.accent_primary);
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.echo_sync_enabled,
                "ECHO 增量同步开关",
                crate::theme::active_palette().accent_highlight,
            );
            toggle_pill_switch(
                ui,
                &mut state.mo_ledger_enabled,
                "SQLite 《墨》主动记忆开关",
                crate::theme::active_palette().semantic_ok,
            );
            toggle_pill_switch(
                ui,
                &mut state.harness_parallel_ro,
                "只读工具并发批处理",
                tp.accent_secondary,
            );
            toggle_pill_switch(
                ui,
                &mut state.harness_bridge_soul,
                "桥接全部灵魂工具",
                tp.accent_primary,
            );
        });

        ui.add_space(12.0);

        // 保存按钮栏
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.saving_config {
                    "原子写入中..."
                } else {
                    "保存并原子生效"
                },
                crate::theme::active_palette().semantic_ok,
                true,
                elapsed,
            )
            .clicked()
                && !state.saving_config
            {
                state.submit_core_config(api);
            }

            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "打开首启 3 步向导",
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.wizard_open = true;
                state.wizard_step = 0;
                api.fetch_setup_status();
            }
        });

        // 上次保存读回校验与热生效/重启回执（严格依据后端 restart_required 诚实展示）
        if let Some(save) = &state.last_config_save {
            ui.add_space(8.0);
            let rb = save
                .read_back
                .as_ref()
                .map(|r| {
                    if r.matched {
                        format!(" · 磁盘读回校验通过 ({} 项一致)", r.checked)
                    } else {
                        " · 读回校验存在差异".to_string()
                    }
                })
                .unwrap_or_default();
            if save.ok {
                if save.restart_required.is_empty() {
                    ui.label(crate::ui_kit::bold_text(
                        format!(
                            "已落盘并实时热生效（无需重启） · 变更 {} 项{rb}",
                            save.changed.len()
                        ),
                        11.0,
                        crate::theme::active_palette().semantic_ok,
                    ));
                } else {
                    let fields: Vec<String> = save
                        .restart_required
                        .iter()
                        .map(|c| {
                            if c.label.trim().is_empty() {
                                c.key.clone()
                            } else {
                                format!("{} ({})", c.label, c.key)
                            }
                        })
                        .collect();
                    let mut trigger_restart = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "已落盘（变更 {} 项{rb}），以下 {} 项仍需重启 Core 生效：{}",
                                save.changed.len(),
                                save.restart_required.len(),
                                fields.join("、")
                            ))
                            .size(12.0)
                            .color(tp.semantic_warn),
                        );
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            if state.restarting_core {
                                "重启中..."
                            } else {
                                "一键重启 Core"
                            },
                            tp.semantic_warn,
                            !state.restarting_core,
                            elapsed,
                        )
                        .clicked()
                            && !state.restarting_core
                        {
                            trigger_restart = true;
                        }
                    });
                    if trigger_restart {
                        state.restarting_core = true;
                        api.restart_core();
                    }
                    if let Some(rn) = save
                        .restart_note
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        ui.label(RichText::new(rn).size(12.0).color(tp.text_muted));
                    }
                }
            } else {
                let err_note = save
                    .errors
                    .first()
                    .map(|e| format!("校验失败 [{}]: {}", e.field, e.message))
                    .unwrap_or_else(|| "配置未写入磁盘".to_string());
                ui.label(
                    RichText::new(err_note)
                        .size(12.0)
                        .color(crate::theme::active_palette().semantic_err),
                );
            }
        }
    });
}

/// LG-004：32px 高密度紧凑供应商胶囊（替代旧 72px 大框墙，无二次折射，内置自定义删除热区与完整悬停提示）。
fn render_provider_pill(
    ui: &mut Ui,
    p: &LlmProviderInfo,
    selected: bool,
    is_custom: bool,
) -> (egui::Response, bool) {
    let tp = active_palette();
    let h = 32.0_f32;
    let name = if p.name.is_empty() {
        p.id.as_str()
    } else {
        p.name.as_str()
    };
    let display_name = truncate_chars(name, 16);
    let badge_opt: Option<(&str, Color32)> = if p.active {
        Some(("使用中", tp.semantic_ok))
    } else if p.keyless {
        Some(("免Key", tp.accent_highlight))
    } else if p.configured {
        Some(("已配", tp.accent_secondary))
    } else {
        None
    };

    let name_font = if selected {
        FontId::new(12.5, crate::theme::font_family_bold())
    } else {
        FontId::proportional(12.5)
    };
    let name_galley = ui
        .painter()
        .layout_no_wrap(display_name, name_font, tp.text_primary);
    let badge_galley = badge_opt.map(|(txt, col)| {
        (
            ui.painter()
                .layout_no_wrap(txt.to_string(), FontId::proportional(12.0), col),
            col,
        )
    });
    let dot_w = 14.0_f32;
    let badge_w = badge_galley
        .as_ref()
        .map(|(g, _)| g.size().x + 14.0)
        .unwrap_or(0.0);
    let del_w = if is_custom { 22.0 } else { 0.0 };
    let total_w = (10.0 + dot_w + name_galley.size().x + badge_w + del_w + 10.0)
        .max(88.0)
        .ceil();

    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("prov_hov"), resp.hovered(), 0.14);
    let sel = crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("prov_sel"), selected, 0.18);

    let accent = if selected {
        tp.accent_primary
    } else if p.active {
        tp.semantic_ok
    } else if p.keyless {
        tp.accent_highlight
    } else {
        tp.accent_secondary
    };

    let mut del_clicked = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 16 });
        let fill = if sel > 0.04 {
            palette::mix_color(
                tp.bg_elevated,
                accent,
                if tp.is_light {
                    0.12
                } else {
                    0.20 * sel + 0.04 * hov
                },
                if tp.is_light { 244 } else { 226 },
            )
        } else {
            palette::mix_color(
                tp.bg_card,
                tp.bg_elevated,
                hov,
                if tp.is_light {
                    236
                } else {
                    (198.0 + 28.0 * hov) as u8
                },
            )
        };
        let border = if sel > 0.04 {
            palette::with_alpha(accent, (160.0 + 70.0 * sel) as u8)
        } else {
            palette::mix_color(
                tp.border_glass,
                accent,
                0.35 * hov,
                if tp.is_light { 140 } else { 128 },
            )
        };
        painter.rect_filled(rect, cr, fill);
        painter.rect_stroke(
            rect,
            cr,
            Stroke::new(if sel > 0.04 { 1.25_f32 } else { 0.9_f32 }, border),
            StrokeKind::Inside,
        );
        if sel > 0.04 {
            let blade_w = (rect.width() * 0.56).clamp(18.0, rect.width() - 20.0);
            painter.rect_filled(
                Rect::from_min_size(
                    pos2(rect.center().x - blade_w * 0.5, rect.bottom() - 2.0),
                    vec2(blade_w, 2.0),
                ),
                CornerRadius::same(1),
                accent,
            );
        }

        let dot_col = if p.active {
            tp.semantic_ok
        } else if p.keyless {
            tp.accent_highlight
        } else if p.configured {
            tp.accent_secondary
        } else {
            tp.text_muted
        };
        let mut cursor_x = rect.left() + 10.0;
        painter.circle_filled(pos2(cursor_x + 3.5, rect.center().y), 3.3, dot_col);
        cursor_x += dot_w;

        let text_col = if selected || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        };
        painter.galley(
            pos2(cursor_x, rect.center().y - name_galley.size().y * 0.5),
            name_galley.clone(),
            text_col,
        );
        cursor_x += name_galley.size().x + 6.0;

        if let Some((bg, col)) = badge_galley {
            let bw = bg.size().x + 8.0;
            let bh = 16.0_f32;
            let brect =
                Rect::from_min_size(pos2(cursor_x, rect.center().y - bh * 0.5), vec2(bw, bh));
            painter.rect_filled(
                brect,
                CornerRadius::same(8),
                palette::mix_color(tp.bg_input, col, 0.16, 212),
            );
            painter.galley(
                pos2(
                    brect.center().x - bg.size().x * 0.5,
                    brect.center().y - bg.size().y * 0.5,
                ),
                bg,
                col,
            );
        }

        if is_custom {
            let del_rect = Rect::from_center_size(
                pos2(rect.right() - 12.0, rect.center().y),
                vec2(16.0, 16.0),
            );
            let del = ui.interact(del_rect, resp.id.with("prov_del"), Sense::click());
            let dc = del_rect.center();
            painter.circle_filled(
                dc,
                6.5,
                if del.hovered() {
                    tp.semantic_warn
                } else {
                    palette::with_alpha(tp.bg_input, 200)
                },
            );
            painter.text(
                dc,
                Align2::CENTER_CENTER,
                "×",
                FontId::proportional(12.0),
                if del.hovered() {
                    tp.bg_void
                } else {
                    tp.text_secondary
                },
            );
            if del.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if del.on_hover_text("删除该自定义供应商").clicked() {
                del_clicked = true;
            }
        }
    }

    let model_hint = if p.default_model.is_empty() {
        p.protocol.as_str()
    } else {
        p.default_model.as_str()
    };
    let hover_tip = if is_custom {
        format!(
            "{} · {} · 默认模型：{}（单击选用 / 双击编辑）",
            name, p.protocol, model_hint
        )
    } else {
        format!("{} · {} · 默认模型：{}", name, p.protocol, model_hint)
    };
    let resp = resp.on_hover_text(hover_tip);
    (resp, del_clicked)
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 2：5 大平台宿主接入 & 专属通信工作区
// ═════════════════════════════════════════════════════════════════════════════

const FIVE_HOSTS_SPEC: [(&str, &str, &str); 5] = [
    ("dsh", "DSH Desktop", "原生控制通道 + MCP + Turbo 加速"),
    (
        "antigravity",
        "Antigravity",
        "IDE Agent 原生 MCP + 专属工作区直投",
    ),
    (
        "claude-code",
        "Claude Code",
        "CLI MCP 记忆接入与联邦信箱协作",
    ),
    ("codex", "OpenAI Codex CLI", "CLI MCP 工具桥接与图记忆检索"),
    ("zcode", "ZCode", "多平台 MCP 协议与跨会话联邦协作"),
];

const CTX_WINDOW_PRESETS: &[(&str, &str)] = &[
    ("64K", "64K"),
    ("128K", "128K"),
    ("256K", "256K"),
    ("512K", "512K"),
    ("1M", "1M"),
];

const MAX_TOKENS_PRESETS: &[(&str, &str)] = &[
    ("4K", "4K"),
    ("8K", "8K"),
    ("16K", "16K"),
    ("32K", "32K"),
    ("64K", "64K"),
];

const ALL_REASONING_EFFORTS: &[&str] = &["minimal", "low", "medium", "high", "max", "xhigh"];

/// Wave 2 · Track 3：逐模型能力精细自定义区（接入 `SpringPool` 顺滑展开）。
fn render_provider_model_profiles_editor(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut visible_models: Vec<String> = state
        .managed_models
        .iter()
        .map(|s| s.trim())
        .filter(|s| is_clean_model_id(s))
        .map(str::to_string)
        .collect();
    let cur_m = state.model.trim();
    if visible_models.is_empty() && is_clean_model_id(cur_m) {
        visible_models.push(cur_m.to_string());
    }
    if visible_models.is_empty() {
        return;
    }

    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(crate::ui_kit::bold_text(
            format!("逐模型能力精细自定义 ({} 个)", visible_models.len()),
            type_scale::BODY,
            tp.text_primary,
        ));
        crate::ui_kit::semantic_badge(ui, &tp, "热生效", tp.semantic_ok);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.saving_model_profiles {
                    "保存中..."
                } else {
                    "保存模型配置 (热生效)"
                },
                tp.accent_primary,
                !state.saving_model_profiles && !state.selected_provider.trim().is_empty(),
                elapsed,
            )
            .on_hover_text("将所有模型的视觉/窗口/输出/思考档位配置落盘并热生效")
            .clicked()
                && !state.saving_model_profiles
                && !state.selected_provider.trim().is_empty()
            {
                state.save_structured_provider_models(api);
            }
        });
    });

    ui.add_space(4.0);
    ui.label(
        RichText::new("点击任意模型旁的「配置」可展开编辑多模态视觉、上下文窗口、最大输出与思考强度挡位（仅已编辑模型会落盘覆写）。")
            .size(crate::theme::scaled_px(type_scale::CAPTION))
            .color(tp.text_muted),
    );
    ui.add_space(6.0);

    // 模型搜索过滤栏（解除 24 条静默截断，支持即时检索与展开全部）
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        Frame::NONE
            .fill(tp.bg_input)
            .stroke(Stroke::new(1.0_f32, tp.border_glass))
            .corner_radius(tp.badge_radius())
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.model_profile_search)
                        .frame(false)
                        .hint_text("搜索模型 ID（例如 claude / gemini / deepseek）")
                        .desired_width(240.0),
                );
            });
        if !state.model_profile_search.trim().is_empty()
            && mini_chip(ui, "清空筛选", false, tp.text_secondary).clicked()
        {
            state.model_profile_search.clear();
        }
    });
    ui.add_space(6.0);

    let search_q = state.model_profile_search.trim().to_ascii_lowercase();
    let filtered_models: Vec<String> = if search_q.is_empty() {
        visible_models
    } else {
        visible_models
            .into_iter()
            .filter(|m| m.to_ascii_lowercase().contains(&search_q))
            .collect()
    };

    if filtered_models.is_empty() {
        ui.label(
            RichText::new("没有匹配当前关键词的模型，请调整搜索条件或点击「清空筛选」。")
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
        );
        return;
    }

    const COLLAPSED_MODEL_LIMIT: usize = 24;
    let total_filtered = filtered_models.len();
    let display_limit =
        if state.model_profiles_expanded_all || total_filtered <= COLLAPSED_MODEL_LIMIT {
            total_filtered
        } else {
            COLLAPSED_MODEL_LIMIT
        };

    let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.001, 0.05);

    for mid in filtered_models.iter().take(display_limit) {
        ui.push_id(mid, |ui| {
            state
                .model_profile_drafts
                .entry(mid.clone())
                .or_insert_with(|| {
                    if let Some(probed) = state.probed_model_profiles.get(mid) {
                        ModelProfileEditorDraft::from_profile(probed)
                    } else {
                        ModelProfileEditorDraft::fallback_for_id(mid)
                    }
                });

            let mut is_expanded = state.expanded_model_config.as_deref() == Some(mid.as_str());
            let spring_key = format!("model_cfg::{mid}");
            let target = if is_expanded { 1.0 } else { 0.0 };
            let open_t = state.model_config_springs.animate(
                &spring_key,
                target,
                0.0,
                crate::ui_motion::SpringConfig::DRAWER_SLIDE,
            );

            let is_active_model = state.model == *mid;
            let row_fill = if is_expanded {
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.09, 236)
            } else if is_active_model {
                palette::mix_color(tp.surface_2, tp.semantic_ok, 0.07, 224)
            } else {
                palette::with_alpha(tp.surface_2, 200)
            };
            let row_stroke = if is_expanded {
                palette::with_alpha(tp.accent_primary, 170)
            } else {
                palette::with_alpha(tp.hairline, 155)
            };

            Frame::NONE
                .fill(row_fill)
                .stroke(Stroke::new(1.0_f32, row_stroke))
                .corner_radius(tp.chip_radius())
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    let (vision_on, ctx_txt, max_txt, reasoning_on, has_ov) = {
                        let d = state.model_profile_drafts.get(mid).unwrap();
                        (
                            d.supports_vision,
                            d.context_window_text.clone(),
                            d.max_tokens_text.clone(),
                            d.supports_reasoning,
                            d.has_custom_override,
                        )
                    };

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        let is_global_def =
                            state.is_global_default_model(&state.selected_provider, mid);
                        if mini_chip(ui, mid, is_active_model, tp.semantic_ok)
                            .on_hover_text("填入上方模型框")
                            .clicked()
                        {
                            state.model = mid.clone();
                            state.llm_form_dirty = true;
                        }
                        if is_global_def {
                            crate::ui_kit::semantic_badge(ui, &tp, "全局默认", tp.semantic_ok);
                        } else if mini_chip(ui, "设为全局默认", false, tp.accent_primary)
                            .on_hover_text("立即将该模型设为全局默认，所有新会话自动使用")
                            .clicked()
                            && !state.saving_config
                        {
                            state.set_global_default_model(api, mid);
                        }
                        if vision_on {
                            crate::ui_kit::semantic_badge(ui, &tp, "视觉", tp.accent_highlight);
                        }
                        crate::ui_kit::semantic_badge(
                            ui,
                            &tp,
                            &format!("窗口 {ctx_txt}"),
                            tp.accent_secondary,
                        );
                        crate::ui_kit::semantic_badge(
                            ui,
                            &tp,
                            &format!("输出 {max_txt}"),
                            tp.text_secondary,
                        );
                        if reasoning_on {
                            crate::ui_kit::semantic_badge(ui, &tp, "思考", tp.accent_primary);
                        }
                        if has_ov {
                            crate::ui_kit::semantic_badge(ui, &tp, "已覆写", tp.semantic_info);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if mini_chip(
                                ui,
                                if is_expanded { "收起" } else { "配置" },
                                is_expanded,
                                tp.accent_primary,
                            )
                            .clicked()
                            {
                                is_expanded = !is_expanded;
                                state.expanded_model_config =
                                    if is_expanded { Some(mid.clone()) } else { None };
                                state
                                    .model_config_springs
                                    .set_target(&spring_key, if is_expanded { 1.0 } else { 0.0 });
                                ui.ctx().request_repaint();
                            }
                        });
                    });

                    if is_expanded || open_t > 0.02 {
                        let alpha_scale = if is_expanded {
                            open_t.clamp(0.15, 1.0)
                        } else {
                            open_t.clamp(0.0, 1.0)
                        };
                        ui.add_space(6.0 * alpha_scale);
                        ui.separator();
                        ui.add_space(6.0 * alpha_scale);

                        let mut reset_to_default = false;
                        let mut save_now = false;
                        let mut edited_custom = false;

                        if let Some(draft) = state.model_profile_drafts.get_mut(mid) {
                            // 1) 多模态图片识别开关
                            ui.horizontal_wrapped(|ui| {
                                if toggle_pill_switch(
                                    ui,
                                    &mut draft.supports_vision,
                                    "多模态图片识别 (supportsVision)",
                                    tp.accent_highlight,
                                )
                                .changed()
                                {
                                    draft.has_custom_override = true;
                                    edited_custom = true;
                                }
                                ui.label(
                                    RichText::new(if draft.supports_vision {
                                        "模态: text + image（允许贴图与拖拽发图）"
                                    } else {
                                        "模态: text（发图前将在输入舱提示门禁）"
                                    })
                                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                                    .color(tp.text_muted),
                                );
                            });

                            ui.add_space(6.0);
                            // 2) 上下文窗口 Context Window
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                ui.label(
                                    RichText::new("上下文窗口:")
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_secondary),
                                );
                                for &(lbl, val) in CTX_WINDOW_PRESETS {
                                    let active =
                                        draft.context_window_text.trim().eq_ignore_ascii_case(val);
                                    if mini_chip(ui, lbl, active, tp.accent_secondary).clicked() {
                                        draft.context_window_text = val.to_string();
                                        draft.context_window_source = "user".to_string();
                                        draft.has_custom_override = true;
                                        edited_custom = true;
                                    }
                                }
                                Frame::NONE
                                    .fill(tp.bg_input)
                                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                                    .corner_radius(tp.badge_radius())
                                    .inner_margin(Margin::symmetric(7, 3))
                                    .show(ui, |ui| {
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(
                                                    &mut draft.context_window_text,
                                                )
                                                .frame(false)
                                                .hint_text("如 256K / 1M / 200000")
                                                .desired_width(92.0),
                                            )
                                            .changed()
                                        {
                                            draft.context_window_source = "user".to_string();
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    });
                                let src_zh = match draft.context_window_source.as_str() {
                                    "upstream" => "来源: 上游探测",
                                    "user" => "来源: 手动覆写",
                                    _ => "来源: 默认",
                                };
                                ui.label(
                                    RichText::new(src_zh)
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_muted),
                                );
                            });

                            ui.add_space(6.0);
                            // 3) 最大输出 Token
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                ui.label(
                                    RichText::new("最大输出 Token:")
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_secondary),
                                );
                                for &(lbl, val) in MAX_TOKENS_PRESETS {
                                    let active =
                                        draft.max_tokens_text.trim().eq_ignore_ascii_case(val);
                                    if mini_chip(ui, lbl, active, tp.accent_primary).clicked() {
                                        draft.max_tokens_text = val.to_string();
                                        draft.has_custom_override = true;
                                        edited_custom = true;
                                    }
                                }
                                Frame::NONE
                                    .fill(tp.bg_input)
                                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                                    .corner_radius(tp.badge_radius())
                                    .inner_margin(Margin::symmetric(7, 3))
                                    .show(ui, |ui| {
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(
                                                    &mut draft.max_tokens_text,
                                                )
                                                .frame(false)
                                                .hint_text("如 16K / 8192")
                                                .desired_width(82.0),
                                            )
                                            .changed()
                                        {
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    });
                            });

                            ui.add_space(6.0);
                            // 4) 思考强度挡位预选 + 跨上游关思考兼容
                            ui.horizontal_wrapped(|ui| {
                                if toggle_pill_switch(
                                    ui,
                                    &mut draft.supports_reasoning,
                                    "支持思考强度挡位 (supportsReasoning)",
                                    tp.accent_primary,
                                )
                                .changed()
                                {
                                    draft.has_custom_override = true;
                                    edited_custom = true;
                                    if draft.supports_reasoning
                                        && draft.reasoning_efforts.is_empty()
                                    {
                                        draft.reasoning_efforts =
                                            vec!["low".into(), "medium".into(), "high".into()];
                                        draft.default_reasoning_effort = "medium".to_string();
                                    }
                                }
                                if toggle_pill_switch(
                                    ui,
                                    &mut draft.disable_thinking_compat,
                                    "跨上游关思考兼容 (disableThinkingCompat)",
                                    tp.semantic_warn,
                                )
                                .on_hover_text(
                                    "关闭思考时兼容中转站/异构上游，自动移除不识别的 thinking 参数",
                                )
                                .changed()
                                {
                                    draft.has_custom_override = true;
                                    edited_custom = true;
                                }
                            });

                            if draft.supports_reasoning {
                                ui.add_space(5.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                    ui.label(
                                        RichText::new("可用挡位 (多选):")
                                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                                            .color(tp.text_secondary),
                                    );
                                    for &eff in ALL_REASONING_EFFORTS {
                                        let on = draft.reasoning_efforts.iter().any(|x| x == eff);
                                        if mini_chip(ui, eff, on, tp.accent_secondary).clicked() {
                                            if on {
                                                draft.reasoning_efforts.retain(|x| x != eff);
                                            } else {
                                                draft.reasoning_efforts.push(eff.to_string());
                                            }
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                    ui.label(
                                        RichText::new("默认挡位:")
                                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                                            .color(tp.text_secondary),
                                    );
                                    let choices: Vec<String> = if draft.reasoning_efforts.is_empty()
                                    {
                                        vec![
                                            "off".into(),
                                            "low".into(),
                                            "medium".into(),
                                            "high".into(),
                                        ]
                                    } else {
                                        let mut v = vec!["off".to_string()];
                                        v.extend(draft.reasoning_efforts.clone());
                                        v
                                    };
                                    for eff in &choices {
                                        let is_def = draft.default_reasoning_effort == *eff;
                                        if mini_chip(ui, eff, is_def, tp.accent_primary).clicked() {
                                            draft.default_reasoning_effort = eff.clone();
                                            draft.has_custom_override = true;
                                            edited_custom = true;
                                        }
                                    }
                                });
                            }

                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::RefreshSync),
                                    "恢复默认",
                                    tp.text_secondary,
                                    true,
                                    elapsed,
                                )
                                .on_hover_text("还原为上游探测或默认能力预设")
                                .clicked()
                                {
                                    reset_to_default = true;
                                }
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Check),
                                    "保存模型配置 (热生效)",
                                    tp.semantic_ok,
                                    !state.saving_model_profiles,
                                    elapsed,
                                )
                                .clicked()
                                    && !state.saving_model_profiles
                                {
                                    save_now = true;
                                }
                            });
                        }

                        if edited_custom {
                            state.cleared_model_overrides.remove(mid);
                        }
                        if reset_to_default {
                            state.reset_model_profile_to_default(mid);
                        }
                        if save_now {
                            state.save_structured_provider_models(api);
                        }
                    }
                });
            ui.add_space(5.0);
        });
    }

    if total_filtered > COLLAPSED_MODEL_LIMIT {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let toggle_label = if state.model_profiles_expanded_all {
                format!("收起列表 (仅显示前 {COLLAPSED_MODEL_LIMIT} 个)")
            } else {
                format!("展开全部 (共 {total_filtered} 个模型)")
            };
            if action_pill_button(
                ui,
                None,
                &toggle_label,
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.model_profiles_expanded_all = !state.model_profiles_expanded_all;
            }
            if !state.model_profiles_expanded_all {
                ui.label(
                    RichText::new(format!(
                        "当前已展示 {display_limit} / {total_filtered} 个模型，也可使用上方搜索框快速定位"
                    ))
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.text_muted),
                );
            }
        });
    }

    state
        .model_config_springs
        .tick_and_request_repaint(ui.ctx(), dt);
}

/// Wave 2 · Track 4：AgentSoul 独有灵魂机制设置窗（4 块高定卡片 + 热生效/需重启徽章 + 高级微调折叠）。
/// 渲染 Wave 10-B「Live2D 与桌宠浮窗」完整设置区块（零硬编码 RGB、零豆腐块）。
fn render_live2d_pet_section(ui: &mut Ui, state: &mut SettingsPanelState, elapsed: f32) {
    use crate::pet_hit_mask::{FullscreenPolicy, PowerTier, TextureQuality};
    let tp = active_palette();
    let snap = state.pet_snapshot.clone();

    // 1. 悬浮桌宠总控 + 像素穿透 + 防误锁安全开关
    glass_section_box(ui, tp.accent_highlight, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "Live2D 与桌宠浮窗控制",
                14.5,
                tp.text_primary,
            ));
            status_beacon(
                ui,
                if snap.boss_key_hidden {
                    "老板键已隐藏"
                } else if snap.floating_open {
                    "桌宠浮窗运行中"
                } else {
                    "桌宠浮窗未开启"
                },
                if snap.boss_key_hidden {
                    tp.semantic_warn
                } else if snap.floating_open {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
                snap.floating_open && !snap.boss_key_hidden,
                elapsed,
            );
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "透明区点击自动穿透至下层应用，角色本体区响应摸头与拖拽；防误锁强制交互开关保证永不锁死。",
            )
            .size(12.0)
            .color(tp.text_secondary),
        );
        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if action_pill_button(
                ui,
                Some(IconKind::FloatingPet),
                if snap.floating_open {
                    "收起悬浮桌宠"
                } else {
                    "唤出悬浮桌宠"
                },
                tp.accent_highlight,
                snap.floating_open,
                elapsed,
            )
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::ToggleFloating);
            }

            let mut pixel_pass = snap.pixel_passthrough_enabled;
            if toggle_pill_switch(ui, &mut pixel_pass, "像素级透明穿透", tp.accent_primary)
                .changed()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::SetPixelPassthrough(pixel_pass));
            }

            let mut override_on = snap.interactive_override;
            if toggle_pill_switch(
                ui,
                &mut override_on,
                "防误锁强制交互 (interactive_override)",
                tp.semantic_warn,
            )
            .changed()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::SetInteractiveOverride(
                        override_on,
                    ));
            }

            if action_pill_button(
                ui,
                Some(IconKind::Lock),
                "立即恢复交互",
                tp.semantic_ok,
                snap.interactive_override,
                elapsed,
            )
            .on_hover_text("一键解除透明穿透并启用防误锁恢复交互")
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::RestoreInteractiveNow);
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "CPU 降采样掩码重建次数: {} (仅纹理/尺寸/DPI 变更时重建，零逐帧 GPU 读回)",
                snap.hit_mask_rebuild_count
            ))
            .size(12.0)
            .color(tp.text_muted),
        );
    });
    ui.add_space(10.0);

    // 2. 功耗档位 + 静止休眠 + 全屏免打扰 + 老板键
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.label(crate::ui_kit::bold_text(
            "功耗档位、全屏免打扰与老板键",
            14.0,
            tp.text_primary,
        ));
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("功耗档位:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for (tier, lbl, hint) in [
                (
                    PowerTier::Flagship60,
                    "旗舰 60",
                    "活跃 60fps / 静止降频 15fps / 长时间无交互 0fps 休眠",
                ),
                (
                    PowerTier::Balanced30,
                    "均衡 30",
                    "活跃 30fps / 静止降频 15fps / 长时间无交互 0fps 休眠 (推荐)",
                ),
                (
                    PowerTier::Eco15,
                    "省电 15",
                    "活跃 15fps / 静止降频 10fps / 核显与笔记本超长续航",
                ),
            ] {
                if action_pill_button(
                    ui,
                    None,
                    lbl,
                    tp.accent_primary,
                    snap.power_tier == tier,
                    elapsed,
                )
                .on_hover_text(hint)
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetPowerTier(tier));
                }
            }
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("全屏免打扰:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for (pol, lbl) in [
                (FullscreenPolicy::AutoHide, "全屏自动隐藏"),
                (FullscreenPolicy::DndBubbleOnly, "全屏仅静默气泡"),
                (FullscreenPolicy::KeepVisible, "全屏保持可见"),
            ] {
                if action_pill_button(
                    ui,
                    None,
                    lbl,
                    tp.accent_secondary,
                    snap.fullscreen_policy == pol,
                    elapsed,
                )
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetFullscreenPolicy(pol));
                }
            }
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("静止 0fps 休眠:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for sec in [30_u64, 45, 90] {
                if action_pill_button(
                    ui,
                    None,
                    &format!("{sec} 秒"),
                    tp.semantic_info,
                    snap.idle_sleep_sec == sec,
                    elapsed,
                )
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetIdleSleepSec(sec));
                }
            }

            if action_pill_button(
                ui,
                Some(IconKind::Lock),
                if snap.boss_key_hidden {
                    "老板键: 已隐藏 (点击恢复)"
                } else {
                    "老板键: 一键隐藏桌宠"
                },
                tp.semantic_warn,
                snap.boss_key_hidden,
                elapsed,
            )
            .on_hover_text("老板键最高优先级隐藏桌宠并静默全部通知气泡")
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::ToggleBossKey);
            }
        });
        if let Some(ref reason) = snap.last_wake_reason {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("最近唤醒原因: {reason}"))
                    .size(12.0)
                    .color(tp.text_muted),
            );
        }
    });
    ui.add_space(10.0);

    // 3. 显存预算状态 + 有界气泡队列 + Web 高级 Live2D 面板入口
    glass_section_box(ui, tp.accent_secondary, |ui| {
        let used_mb = snap.vram_used_kb as f64 / 1024.0;
        let budget_mb = (snap.vram_budget_kb.max(1024)) as f64 / 1024.0;
        let quality_zh = match snap.vram_quality {
            TextureQuality::High => "高画质 (100%)",
            TextureQuality::Medium => "中画质 (60%)",
            TextureQuality::Low => "省显存 (35%)",
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "显存预算状态与高级 Live2D 入口",
                14.0,
                tp.text_primary,
            ));
            status_beacon(
                ui,
                if snap.vram_within_budget {
                    "显存预算健康"
                } else {
                    "超出显存预算"
                },
                if snap.vram_within_budget {
                    tp.semantic_ok
                } else {
                    tp.semantic_err
                },
                false,
                elapsed,
            );
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "估算显存: {:.1} MB / {:.0} MB  |  纹理档位: {}  |  次要特效: {}  |  气泡队列: {}/{} (已淘汰 {})",
                used_mb,
                budget_mb,
                quality_zh,
                if snap.secondary_fx_enabled { "开启" } else { "已降级关闭" },
                snap.bubble_queue_len,
                snap.bubble_queue_cap,
                snap.bubble_dropped_count
            ))
            .size(12.0)
            .color(tp.text_secondary),
        );
        if let Some(ref note) = snap.vram_degradation_note {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("降级记录: {note}"))
                    .size(12.0)
                    .color(tp.semantic_warn),
            );
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("显存上限:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            let cur_budget_mb = (snap.vram_budget_kb / 1024) as u32;
            for mb in [96_u32, 128, 256, 512] {
                if action_pill_button(
                    ui,
                    None,
                    &format!("{mb} MB"),
                    tp.accent_secondary,
                    cur_budget_mb == mb,
                    elapsed,
                )
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetVramBudgetMb(mb));
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "执行显存核算",
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::EnforceVramBudgetNow);
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "发送测试气泡",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::PushTestBubble);
            }
            if action_pill_button(
                ui,
                Some(IconKind::Galaxy),
                "打开 Web 高级 Live2D 面板",
                tp.accent_highlight,
                true,
                elapsed,
            )
            .on_hover_text("在默认浏览器打开本机同源 AgentSoul Web 高级 Live2D 控制台")
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::OpenWebLive2dPanel);
            }
        });
    });
}

fn render_soul_mechanisms_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();

    // 顶部操作条
    glass_section_box(ui, tp.semantic_ok, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "灵魂机制 · 换气与自治",
                type_scale::TITLE,
                tp.text_primary,
            ));
            crate::ui_kit::semantic_badge(ui, &tp, "核心安全网 · 全参数可控", tp.semantic_ok);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if state.saving_soul_mech {
                        "写入生效中..."
                    } else {
                        "保存生效"
                    },
                    tp.accent_primary,
                    !state.saving_soul_mech,
                    elapsed,
                )
                .on_hover_text("将本页变更的灵魂机制参数原子写入 Core 并触发热重载")
                .clicked()
                    && !state.saving_soul_mech
                {
                    let patch = state.soul_mech.build_patch();
                    if patch.is_empty() {
                        state.last_error =
                            Some("当前所有灵魂机制参数与运行值一致，无需重复保存".to_string());
                    } else {
                        state.saving_soul_mech = true;
                        state.last_error = None;
                        api.save_config(Value::Object(patch));
                    }
                }
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "恢复推荐默认",
                    tp.text_secondary,
                    true,
                    elapsed,
                )
                .on_hover_text("将本页 4 组参数恢复为推荐稳态默认值（需点「保存生效」落盘）")
                .clicked()
                {
                    state.soul_mech.reset_recommended_defaults();
                }
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("这里集中控制 AgentSoul 独有的三档肺活量水位、换气压缩、退化守门、自主思考以及 ECHO / HMM / 《墨》记忆引擎。")
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );
    });

    ui.add_space(10.0);

    // ── 卡片 ①：换气与上下文压缩 ────────────────────────────────────────────
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "1. 换气与上下文压缩",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_huanqi {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_huanqi,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_huanqi = !state.soul_mech.show_adv_huanqi;
                }
            });
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.huanqi_enabled,
                "启用自动换气器官 (organs.huanqi.enabled)",
                tp.semantic_ok,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "organs.huanqi.enabled");
            ui.add_space(10.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.huanqi_process_guard,
                "过程复读熔断 (huanqi.processGuard)",
                tp.accent_highlight,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "huanqi.processGuard");
        });

        ui.add_space(8.0);
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.watermark.warn",
            "温和水位线 (warn)",
            &mut state.soul_mech.watermark_warn,
            0.30..=0.85,
            tp.semantic_info,
        );
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.watermark.alert",
            "预警水位线 (alert)",
            &mut state.soul_mech.watermark_alert,
            0.45..=0.92,
            tp.semantic_warn,
        );
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.watermark.emergency",
            "紧急水位线 (emergency)",
            &mut state.soul_mech.watermark_emergency,
            0.60..=0.98,
            tp.semantic_err,
        );
        // 保持三档水位单调递增
        if state.soul_mech.watermark_alert < state.soul_mech.watermark_warn + 0.05 {
            state.soul_mech.watermark_alert = (state.soul_mech.watermark_warn + 0.05).min(0.92);
        }
        if state.soul_mech.watermark_emergency < state.soul_mech.watermark_alert + 0.05 {
            state.soul_mech.watermark_emergency =
                (state.soul_mech.watermark_alert + 0.05).min(0.98);
        }

        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.compactWatermarkRatio",
            "自动压缩触发线 (compactWatermarkRatio)",
            &mut state.soul_mech.compact_watermark_ratio,
            0.40..=0.95,
            tp.accent_primary,
        );
        render_mech_ratio_slider(
            ui,
            &state.soul_mech.hot_reload_by_key,
            "context.compactRatio",
            "单次裁切比例 (compactRatio)",
            &mut state.soul_mech.compact_ratio,
            0.15..=0.85,
            tp.accent_secondary,
        );

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "context.keepTailFrames",
                "尾部保留帧",
                &mut state.soul_mech.keep_tail_frames,
                2..=48,
                "帧",
            );
            ui.add_space(12.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "context.maxFrames",
                "单会话最大帧数",
                &mut state.soul_mech.max_frames,
                12..=300,
                "帧",
            );
        });

        if state.soul_mech.show_adv_huanqi {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u64_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "context.maxTokens",
                    "上下文 Token 上限",
                    &mut state.soul_mech.max_tokens,
                    8192..=1_500_000,
                    "tok",
                );
                ui.add_space(10.0);
                render_mech_u64_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "context.windowTokens",
                    "默认窗口估值",
                    &mut state.soul_mech.window_tokens,
                    8192..=2_097_152,
                    "tok",
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.huanqi.stallThreshold",
                    "卡顿判定阈值",
                    &mut state.soul_mech.stall_threshold,
                    1..=20,
                    "次",
                );
                ui.add_space(10.0);
                render_mech_ratio_slider(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.huanqi.containmentMin",
                    "复读包含度阈值 (containmentMin)",
                    &mut state.soul_mech.containment_min,
                    0.50..=0.99,
                    tp.accent_secondary,
                );
                ui.add_space(10.0);
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.huanqi.autoPatrolMinutes",
                    "自动巡检周期",
                    &mut state.soul_mech.auto_patrol_minutes,
                    1..=120,
                    "分",
                );
            });
        }
    });

    ui.add_space(10.0);

    // ── 卡片 ②：退化守门与工具约束 ──────────────────────────────────────────
    glass_section_box(ui, tp.semantic_warn, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "2. 退化守门与工具约束",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_degradation {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_degradation,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_degradation = !state.soul_mech.show_adv_degradation;
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "organs.degradation.watchAt",
                "观察预警计数 (watchAt)",
                &mut state.soul_mech.deg_watch_at,
                1..=15,
                "轮",
            );
            ui.add_space(12.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "organs.degradation.interveneAt",
                "介入干预计数 (interveneAt)",
                &mut state.soul_mech.deg_intervene_at,
                2..=30,
                "轮",
            );
            ui.add_space(12.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "organs.degradation.breakZeroStreak",
                "零有效输出熔断",
                &mut state.soul_mech.deg_break_zero_streak,
                1..=15,
                "连击",
            );
        });
        if state.soul_mech.show_adv_degradation {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "organs.degradation.lowOutputTokens",
                    "低输出 Token 阈值",
                    &mut state.soul_mech.deg_low_output_tokens,
                    8..=1024,
                    "tok",
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new("同回合增长倍数下限:")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                let g_lbl = format!("{:.1}x", state.soul_mech.deg_same_turn_growth_min);
                crate::theme_center::themed_range_slider(
                    ui,
                    &tp,
                    &mut state.soul_mech.deg_same_turn_growth_min,
                    1.0,
                    12.0,
                    0.1,
                    &g_lbl,
                    tp.semantic_warn,
                );
                render_mech_hot_badge(ui, &state.soul_mech, "organs.degradation.sameTurnGrowthMin");
            });
        }
    });

    ui.add_space(10.0);

    // ── 卡片 ③：自主思考 (Autonomy) ─────────────────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "3. 自主思考 (Autonomy)",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_autonomy {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_autonomy,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_autonomy = !state.soul_mech.show_adv_autonomy;
                }
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("默认关闭；建议先明确适用会话与每日上限后再按需开启。")
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.autonomy_enabled,
                "启用空闲自主思考 (autonomy.enabled)",
                tp.accent_secondary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "autonomy.enabled");
        });
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.autonomy_push_to_host,
                "自主产出推送宿主 (autonomy.pushToHost)",
                tp.accent_primary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "autonomy.pushToHost");
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "autonomy.idleThresholdMinutes",
                "空闲触发阈值",
                &mut state.soul_mech.autonomy_idle_threshold_min,
                1..=360,
                "分",
            );
            render_mech_u32_control(
                ui,
                &state.soul_mech.hot_reload_by_key,
                "autonomy.maxRunsPerDay",
                "每日上限",
                &mut state.soul_mech.autonomy_max_runs_per_day,
                1..=200,
                "次",
            );
        });
        if state.soul_mech.show_adv_autonomy {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "autonomy.warmupMinutes",
                    "启动预热缓冲",
                    &mut state.soul_mech.autonomy_warmup_min,
                    0..=60,
                    "分",
                );
            });
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.label(
                    RichText::new("勿扰静默时段 (quietHours):")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                let qh_id = ui.make_persistent_id("soul_mech_quiet_hours");
                let qh_focused = ui.memory(|m| m.has_focus(qh_id));
                Frame::NONE
                    .fill(tp.bg_input)
                    .stroke(Stroke::new(
                        if qh_focused { 1.4_f32 } else { 1.0_f32 },
                        if qh_focused {
                            tp.accent_primary
                        } else {
                            tp.border_glass
                        },
                    ))
                    .corner_radius(tp.badge_radius())
                    .inner_margin(Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.soul_mech.autonomy_quiet_hours)
                                .id(qh_id)
                                .text_color(tp.text_primary)
                                .frame(false)
                                .hint_text("如 2, 7 或 02:00-07:00（留空关闭）")
                                .desired_width(156.0),
                        );
                    });
                render_mech_hot_badge(ui, &state.soul_mech, "autonomy.quietHours");
            });
        }
    });

    ui.add_space(10.0);

    // ── 卡片 ④：ECHO / HMM 与《墨》记忆（含 aurabot.engine 切换）──────────────
    glass_section_box(ui, tp.accent_highlight, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "4. ECHO / HMM 与《墨》记忆",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if mini_chip(
                    ui,
                    if state.soul_mech.show_adv_memory {
                        "收起高级微调"
                    } else {
                        "高级微调"
                    },
                    state.soul_mech.show_adv_memory,
                    tp.text_secondary,
                )
                .clicked()
                {
                    state.soul_mech.show_adv_memory = !state.soul_mech.show_adv_memory;
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.echo_live_enabled,
                "ECHO 实时增量 (echoLive.enabled)",
                tp.accent_highlight,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "echoLive.enabled");
            ui.add_space(8.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.index_auto_sync,
                "索引自动同步 (index.autoSync)",
                tp.accent_secondary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "index.autoSync");
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.hmm_enabled,
                "HMM 认知状态机 (hmm.enabled)",
                tp.accent_primary,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "hmm.enabled");
            ui.add_space(8.0);
            toggle_pill_switch(
                ui,
                &mut state.soul_mech.ledger_enabled,
                "SQLite 《墨》台账 (ledger.enabled)",
                tp.semantic_ok,
            );
            render_mech_hot_badge(ui, &state.soul_mech, "ledger.enabled");
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Aurabot 社交引擎 (aurabot.engine):")
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            for (eng, lbl) in [
                ("rust", "纯 Rust 原生引擎 (推荐)"),
                ("auto", "自动 (Rust 优先)"),
            ] {
                if mini_chip(
                    ui,
                    lbl,
                    state.soul_mech.aurabot_engine.eq_ignore_ascii_case(eng),
                    tp.accent_highlight,
                )
                .clicked()
                {
                    state.soul_mech.aurabot_engine = eng.to_string();
                }
            }
            render_mech_hot_badge(ui, &state.soul_mech, "aurabot.engine");
        });
        if state.soul_mech.show_adv_memory {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "echoLive.intervalSec",
                    "ECHO 刷新间隔",
                    &mut state.soul_mech.echo_live_interval_sec,
                    3..=300,
                    "秒",
                );
                ui.add_space(10.0);
                render_mech_u32_control(
                    ui,
                    &state.soul_mech.hot_reload_by_key,
                    "index.intervalMin",
                    "索引同步周期",
                    &mut state.soul_mech.index_interval_min,
                    1..=180,
                    "分",
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new("HMM 里程碑跃迁阈值:")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                let hmm_lbl = format!("{:.2}", state.soul_mech.hmm_milestone_delta_threshold);
                crate::theme_center::themed_range_slider(
                    ui,
                    &tp,
                    &mut state.soul_mech.hmm_milestone_delta_threshold,
                    0.05,
                    0.95,
                    0.05,
                    &hmm_lbl,
                    tp.accent_primary,
                );
                render_mech_hot_badge(ui, &state.soul_mech, "hmm.milestoneDeltaThreshold");
            });
        }
    });
}

fn is_mech_key_hot_reload(hot_map: &BTreeMap<String, bool>, key: &str) -> bool {
    if let Some(&b) = hot_map.get(key) {
        return b;
    }
    !matches!(key, "aurabot.engine" | "ledger.enabled")
}

fn render_mech_hot_badge(ui: &mut Ui, draft: &SoulMechanismsDraft, key: &str) {
    render_mech_hot_badge_map(ui, &draft.hot_reload_by_key, key);
}

fn render_mech_hot_badge_map(ui: &mut Ui, hot_map: &BTreeMap<String, bool>, key: &str) {
    let tp = active_palette();
    if is_mech_key_hot_reload(hot_map, key) {
        crate::ui_kit::semantic_badge(ui, &tp, "热生效", tp.semantic_ok);
    } else {
        crate::ui_kit::semantic_badge(ui, &tp, "需重启", tp.semantic_warn);
    }
}

fn render_mech_ratio_slider(
    ui: &mut Ui,
    hot_map: &BTreeMap<String, bool>,
    key: &str,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    accent: Color32,
) {
    let tp = active_palette();
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{label}:"))
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        let pct_lbl = format!("{:.0}%", *val * 100.0);
        crate::theme_center::themed_range_slider(
            ui,
            &tp,
            val,
            *range.start(),
            *range.end(),
            0.01,
            &pct_lbl,
            accent,
        );
        render_mech_hot_badge_map(ui, hot_map, key);
    });
}

fn render_mech_u32_control(
    ui: &mut Ui,
    hot_map: &BTreeMap<String, bool>,
    key: &str,
    label: &str,
    val: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
) {
    let tp = active_palette();
    let min_v = *range.start();
    let max_v = *range.end();
    let step: u32 = if max_v - min_v >= 100 { 5 } else { 1 };
    ui.label(
        RichText::new(format!("{label}:"))
            .size(crate::theme::scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    if mini_chip(ui, "-", false, tp.text_secondary).clicked() {
        *val = val.saturating_sub(step).max(min_v);
    }
    ui.label(crate::ui_kit::mono_meta(
        format!("{} {suffix}", *val),
        type_scale::CAPTION,
        tp.text_primary,
    ));
    if mini_chip(ui, "+", false, tp.accent_primary).clicked() {
        *val = val.saturating_add(step).min(max_v);
    }
    render_mech_hot_badge_map(ui, hot_map, key);
}

fn render_mech_u64_control(
    ui: &mut Ui,
    hot_map: &BTreeMap<String, bool>,
    key: &str,
    label: &str,
    val: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    suffix: &str,
) {
    let tp = active_palette();
    let min_v = *range.start();
    let max_v = *range.end();
    let step: u64 = 16_384;
    ui.label(
        RichText::new(format!("{label}:"))
            .size(crate::theme::scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    if mini_chip(ui, "-16K", false, tp.text_secondary).clicked() {
        *val = val.saturating_sub(step).max(min_v);
    }
    ui.label(crate::ui_kit::mono_meta(
        format!("{} {suffix}", format_token_shorthand(*val)),
        type_scale::CAPTION,
        tp.text_primary,
    ));
    if mini_chip(ui, "+16K", false, tp.accent_primary).clicked() {
        *val = val.saturating_add(step).min(max_v);
    }
    render_mech_hot_badge_map(ui, hot_map, key);
}

fn render_hosts_workspaces_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    // ── 1. 五大平台宿主高定三态卡片网格 ─────────────────────────────────────
    glass_section_box(ui, crate::theme::active_palette().semantic_ok, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "5 大平台宿主接入矩阵 (严格三态分离)",
                14.0,
                tp.text_primary,
            ));
            if let Some(hr) = harnesses {
                mini_badge(
                    ui,
                    &format!(
                        "已接入 {} / 已安装 {}",
                        hr.connected_count, hr.installed_count
                    ),
                    crate::theme::active_palette().semantic_ok,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重新探测宿主",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_harnesses();
                }
            });
        });

        ui.add_space(10.0);

        let cards = resolve_five_hosts(harnesses);
        let avail_w = ui.available_width().max(320.0);
        let cols = if avail_w >= 860.0 {
            3
        } else if avail_w >= 540.0 {
            2
        } else {
            1
        };
        let gap = 9.0_f32;
        let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(200.0);

        for chunk in cards.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (id, display_name, desc, link_state) in chunk {
                    let (state_col, state_txt) = match link_state {
                        HostLinkState::Connected => {
                            (crate::theme::active_palette().semantic_ok, "已接入控制通道")
                        }
                        HostLinkState::InstalledOnly => (
                            crate::theme::active_palette().semantic_warn,
                            "本机已安装·待接入",
                        ),
                        HostLinkState::NotInstalled => (tp.text_muted, "未检测到安装"),
                    };
                    let (rect, _) = ui.allocate_exact_size(vec2(card_w, 140.0), Sense::hover());
                    paint_glass_panel(
                        ui.painter(),
                        rect,
                        13.0,
                        palette::mix_color(tp.bg_card, state_col, 0.06, 232),
                        state_col,
                        *link_state != HostLinkState::NotInstalled,
                    );
                    // 左侧 3px 宿主三态发光指示条
                    let bar = Rect::from_min_size(
                        pos2(rect.left() + 3.0, rect.top() + 14.0),
                        vec2(3.0, (rect.height() - 28.0).max(16.0)),
                    );
                    ui.painter().rect_filled(
                        bar.expand2(vec2(1.5, 1.5)),
                        CornerRadius::same(3),
                        palette::with_alpha(
                            state_col,
                            if *link_state == HostLinkState::NotInstalled {
                                22
                            } else {
                                52
                            },
                        ),
                    );
                    ui.painter().rect_filled(
                        bar,
                        CornerRadius::same(2),
                        palette::with_alpha(
                            state_col,
                            if *link_state == HostLinkState::NotInstalled {
                                96
                            } else {
                                225
                            },
                        ),
                    );

                    let mut c_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(16.0, 14.0)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    c_ui.horizontal(|ui| {
                        ui.label(crate::ui_kit::bold_text(
                            *display_name,
                            14.0,
                            tp.text_primary,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            mini_badge(ui, state_txt, state_col);
                        });
                    });
                    c_ui.add_space(6.0);
                    c_ui.label(RichText::new(*desc).size(12.0).color(tp.text_secondary));
                    c_ui.add_space(12.0);
                    let copy_key = Id::new(("host_mcp_copied", *id));
                    let copied_until: f32 = c_ui
                        .ctx()
                        .data(|d| d.get_temp::<f32>(copy_key).unwrap_or(-1.0));
                    let just_copied = elapsed < copied_until;
                    if action_pill_button(
                        &mut c_ui,
                        Some(if just_copied {
                            IconKind::Check
                        } else {
                            IconKind::PluginCube
                        }),
                        if just_copied {
                            "已复制到剪贴板"
                        } else {
                            "一键复制 MCP 接入配置"
                        },
                        if just_copied || *link_state == HostLinkState::Connected {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            crate::theme::active_palette().semantic_info
                        },
                        just_copied || *link_state != HostLinkState::NotInstalled,
                        elapsed,
                    )
                    .clicked()
                    {
                        let snippet = build_host_mcp_snippet(id);
                        ui.ctx().copy_text(snippet);
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(copy_key, elapsed + 2.2));
                        state.copied_hint = Some((
                            format!("已复制 {display_name} 的零隐私 MCP 接入配置到剪贴板"),
                            elapsed + 3.0,
                        ));
                    }
                }
            });
            ui.add_space(10.0);
        }
    });

    ui.add_space(12.0);

    // ── 2. 宿主专属通信工作区配置卡 (GET/POST /api/federation/workspaces) ──
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "宿主专属通信工作区配置",
                14.0,
                tp.text_primary,
            ));
            for h in ["antigravity", "dsh", "native"] {
                let online = state
                    .fed_workspaces
                    .as_ref()
                    .and_then(|fw| fw.host_workspaces.get(h))
                    .map(|c| c.online)
                    .unwrap_or(false);
                let lbl = if online {
                    format!("{h} (在线)")
                } else {
                    h.to_string()
                };
                if mini_chip(
                    ui,
                    &lbl,
                    state.active_ws_host == h,
                    if online {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.accent_secondary
                    },
                )
                .clicked()
                {
                    state.active_ws_host = h.to_string();
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新路由映射",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_federation_workspaces();
                }
            });
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "为每个宿主绑定专属通信工作区、项目 ID 与默认承接会话；当目标会话失效时可按工作区自动自愈拉起新会话承接跨平台任务。",
            )
            .size(12.0)
            .color(tp.text_secondary),
        );

        // 当前宿主在线与活跃会话提示
        if let Some(hw) = state
            .fed_workspaces
            .as_ref()
            .and_then(|fw| fw.host_workspaces.get(&state.active_ws_host))
        {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                status_beacon(
                    ui,
                    if hw.online {
                        "宿主在线"
                    } else {
                        "宿主离线 (支持信箱兜底)"
                    },
                    if hw.online {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    },
                    hw.online,
                    elapsed,
                );
                if let Some(live_sid) = hw.live_session_id.as_deref().filter(|s| !s.is_empty()) {
                    mini_badge(
                        ui,
                        &format!("当前活跃会话: {live_sid}"),
                        tp.accent_secondary,
                    );
                }
            });
        }

        ui.add_space(9.0);
        let host_key = state.active_ws_host.clone();
        let draft = state
            .ws_drafts
            .entry(host_key.clone())
            .or_insert_with(|| WorkspaceFormDraft {
                auto_heal: true,
                ..Default::default()
            });

        ui.columns(2, |cols| {
            labeled_input_box(
                &mut cols[0],
                "专属通信工作区目录 (workspace)",
                &mut draft.workspace,
                "填入该宿主专属协作工作区路径 (留空使用默认)",
                false,
            );
            labeled_input_box(
                &mut cols[1],
                "默认承接会话 ID (defaultSessionId)",
                &mut draft.default_session_id,
                "可选固定会话 ID；失效时由 autoHeal 自动拉起新会话",
                false,
            );
        });
        ui.add_space(7.0);
        ui.columns(2, |cols| {
            labeled_input_box(
                &mut cols[0],
                "项目 ID (projectId，Antigravity 可选)",
                &mut draft.project_id,
                "可选项目标识",
                false,
            );
            labeled_input_box(
                &mut cols[1],
                "工作区 ID (workspaceId，DSH 可选)",
                &mut draft.workspace_id,
                "可选 DSH workspaceId",
                false,
            );
        });
        ui.add_space(8.0);
        toggle_pill_switch(
            ui,
            &mut draft.auto_heal,
            "目标会话不存在或归档时自动自愈拉起新会话 (autoHeal)",
            crate::theme::active_palette().semantic_ok,
        );

        let save_payload = json!({
            "host": host_key,
            "workspace": draft.workspace.trim(),
            "projectId": draft.project_id.trim(),
            "workspaceId": draft.workspace_id.trim(),
            "defaultSessionId": draft.default_session_id.trim(),
            "autoHeal": draft.auto_heal,
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.saving_workspace {
                    "保存中..."
                } else {
                    "保存工作区配置"
                },
                crate::theme::active_palette().semantic_ok,
                true,
                elapsed,
            )
            .clicked()
                && !state.saving_workspace
            {
                state.saving_workspace = true;
                api.save_federation_workspace(save_payload);
            }

            if action_pill_button(
                ui,
                Some(IconKind::Play),
                if state.show_deliver_test {
                    "收起定向投递测试"
                } else {
                    "测试跨宿主定向投递"
                },
                crate::theme::active_palette().accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.show_deliver_test = !state.show_deliver_test;
            }
        });

        // 可选折叠：跨宿主定向投递测试（对接 POST /api/federation/deliver）
        if state.show_deliver_test {
            ui.add_space(9.0);
            Frame::NONE
                .fill(tp.bg_input)
                .stroke(Stroke::new(1.0_f32, tp.border_glass))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "向宿主 {} 发送定向协作消息 (触发真实路由与自愈拉起验证)",
                            state.active_ws_host
                        ))
                        .size(12.0)
                        .color(tp.text_secondary),
                    );
                    ui.add_space(5.0);
                    Frame::NONE
                        .fill(tp.bg_card)
                        .stroke(Stroke::new(1.0_f32, tp.border_glass))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(9, 6))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.deliver_test_message)
                                    .frame(false)
                                    .hint_text("输入定向投递正文...")
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    ui.add_space(6.0);
                    let can_send =
                        !state.deliver_busy && !state.deliver_test_message.trim().is_empty();
                    if action_pill_button(
                        ui,
                        Some(IconKind::Play),
                        if state.deliver_busy {
                            "投递中..."
                        } else {
                            "执行真实定向投递"
                        },
                        crate::theme::active_palette().accent_secondary,
                        can_send,
                        elapsed,
                    )
                    .clicked()
                        && can_send
                    {
                        state.deliver_busy = true;
                        let ws_d = state
                            .ws_drafts
                            .get(&state.active_ws_host)
                            .cloned()
                            .unwrap_or_default();
                        let mut obj = Map::new();
                        obj.insert("host".into(), json!(state.active_ws_host));
                        obj.insert("from".into(), json!("native-desktop"));
                        obj.insert("message".into(), json!(state.deliver_test_message.trim()));
                        obj.insert("autoHeal".into(), json!(ws_d.auto_heal));
                        if !ws_d.workspace.trim().is_empty() {
                            obj.insert("workspace".into(), json!(ws_d.workspace.trim()));
                        }
                        if !ws_d.default_session_id.trim().is_empty() {
                            obj.insert("sessionId".into(), json!(ws_d.default_session_id.trim()));
                        }
                        api.deliver_federation_session(Value::Object(obj));
                    }

                    if let Some(dr) = &state.last_deliver_res {
                        ui.add_space(6.0);
                        let col = if dr.ok && dr.delivered {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            crate::theme::active_palette().semantic_warn
                        };
                        let txt = if dr.ok && dr.delivered {
                            format!(
                                "投递成功: host={} · 通道={} · 会话={} · 自愈={}",
                                dr.host.as_deref().unwrap_or("--"),
                                dr.channel.as_deref().unwrap_or("--"),
                                dr.resolved_session_id.as_deref().unwrap_or("--"),
                                if dr.healed { "是" } else { "否" }
                            )
                        } else {
                            format!(
                                "未直投: {}",
                                dr.error.as_deref().unwrap_or("宿主离线或已入队信箱")
                            )
                        };
                        ui.label(RichText::new(txt).size(12.0).color(col));
                    }
                });
        }

        // 活跃路由映射摘要
        if let Some(fw) = &state.fed_workspaces {
            if let Some(st) = &fw.stats {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "路由投递统计: 总计 {} · 成功 {} · 自愈 {} · 离线入队 {} · 失败 {}",
                        st.total_deliveries, st.succeeded, st.healed, st.queued_offline, st.failed
                    ))
                    .size(12.0)
                    .color(tp.text_muted),
                );
            }
            if !fw.routes.is_empty() {
                ui.add_space(6.0);
                for r in fw.routes.iter().take(6) {
                    ui.label(
                        RichText::new(format!(
                            "[{}] {}  |  承接会话: {}  |  自愈次数: {}",
                            r.host,
                            if r.workspace.is_empty() {
                                "(默认工作区)"
                            } else {
                                r.workspace.as_str()
                            },
                            r.last_resolved_session_id,
                            r.healed_count
                        ))
                        .size(12.0)
                        .monospace()
                        .color(tp.text_secondary),
                    );
                }
            }
        }
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 3：手机配对与远程通道
// ═════════════════════════════════════════════════════════════════════════════

fn render_mobile_pairing_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let ps = state.pairing_status.as_ref();
    let remote = ps.and_then(|s| s.remote_acp.as_ref());
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "移动端远程灵魂 · ACP v1 与记忆同步",
                14.0,
                tp.text_primary,
            ));
            let mut active = remote.is_some_and(|r| r.enabled);
            if toggle_pill_switch(ui, &mut active, "ACP 远程通道", tp.accent_secondary).clicked()
            {
                api.toggle_remote_acp(active);
            }
        });
        let counts = remote.cloned().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                ("在线连接", counts.active_connections),
                ("活跃远程会话", counts.active_sessions),
                ("待批手机审批", counts.pending_approvals),
            ] {
                crate::ui_kit::semantic_badge(
                    ui,
                    &tp,
                    &format!("{label} {value}"),
                    tp.accent_secondary,
                );
            }
            crate::ui_kit::semantic_badge(
                ui,
                &tp,
                if counts.memsync_enabled {
                    "MEMSYNC 同步"
                } else {
                    "MEMSYNC 关闭"
                },
                if counts.memsync_enabled {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
            );
        });
        if let Some((base, ws_path)) = counts.lan_urls.iter().find_map(|u| {
            let parsed = url::Url::parse(u).ok()?;
            let host = parsed.host_str()?;
            let port = parsed.port_or_known_default()?;
            Some((
                format!(
                    "{}://{}:{}",
                    if parsed.scheme() == "https" {
                        "wss"
                    } else {
                        "ws"
                    },
                    if host.contains(':') && !host.starts_with('[') {
                        format!("[{host}]")
                    } else {
                        host.to_string()
                    },
                    port
                ),
                counts.ws_path.as_str(),
            ))
        }) {
            let ws = format!("{base}{ws_path}");
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&ws)
                        .monospace()
                        .size(12.0)
                        .color(tp.accent_secondary),
                );
                if mini_chip(ui, "复制 WS 地址", false, tp.accent_secondary).clicked() {
                    ui.ctx().copy_text(ws.clone());
                    state.copied_hint = Some((format!("已复制 ACP 地址 {ws}"), elapsed + 2.5));
                }
            });
        } else {
            ui.label(
                RichText::new("暂无局域网地址，连接局域网后会显示 ACP 地址")
                    .size(12.0)
                    .color(tp.text_muted),
            );
        }
    });
    ui.add_space(10.0);
    let is_running = ps.map(|s| s.enabled && s.started).unwrap_or(false);
    let reason = ps.and_then(|s| s.reason.as_deref()).unwrap_or("");
    let accent = if is_running {
        crate::theme::active_palette().semantic_ok
    } else {
        crate::theme::active_palette().semantic_warn
    };

    // ── 1. 远程通道运行态横幅 ──────────────────────────────────────────────
    glass_section_box(ui, accent, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "手机远程配对通道运行态",
                14.0,
                tp.text_primary,
            ));
            status_beacon(
                ui,
                if is_running {
                    "远程通道在线"
                } else if reason == "OFF_BY_CONFIG" {
                    "按配置关闭 (OFF_BY_CONFIG)"
                } else {
                    "未启动"
                },
                accent,
                is_running,
                elapsed,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新通道状态",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_pairing_status();
                }
            });
        });

        ui.add_space(7.0);
        if !is_running {
            let guide = ps
                .and_then(|s| s.hint.as_deref())
                .filter(|s| !s.is_empty())
                .unwrap_or(
                    "手机远程配对通道当前未启用 (例如 OFF_BY_CONFIG)。如需用手机局域网安全连接，请在 config.json 中启用远程聊天通道 (chat.enabled = true) 并重启 Core。",
                );
            ui.label(
                RichText::new(guide)
                    .size(12.5)
                    .color(crate::theme::active_palette().semantic_warn),
            );
        } else if let Some(s) = ps {
            let port_str = s
                .port
                .map(|p| p.to_string())
                .unwrap_or_else(|| "--".to_string());
            ui.label(
                RichText::new(format!(
                    "监听端口: {port_str}  |  鉴权模式: {}  |  已配对设备: {} 台",
                    s.auth.as_deref().unwrap_or("pair"),
                    s.devices.len()
                ))
                .size(12.5)
                .color(tp.text_primary),
            );
            if !s.urls.is_empty() {
                ui.add_space(6.0);
                for url in &s.urls {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(url.as_str())
                                .size(12.5)
                                .monospace()
                                .color(tp.accent_secondary),
                        );
                        if mini_chip(ui, "复制地址", false, tp.accent_secondary).clicked() {
                            ui.ctx().copy_text(url.clone());
                            state.copied_hint =
                                Some((format!("已复制访问地址 {url}"), elapsed + 2.5));
                        }
                    });
                }
            }
        }
    });

    ui.add_space(12.0);

    // ── 2. 6 枚独立发光暗玻璃数字瓦片配对码卡片 ─────────────────────────────
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.5,
                IconKind::Lock,
                tp.accent_primary,
                elapsed,
            );
            ui.label(crate::ui_kit::bold_text(
                "一次性 6 位手机配对码",
                16.0,
                tp.text_primary,
            ));
        });
        ui.add_space(12.0);

        let code_raw = state
            .pairing_code
            .as_ref()
            .and_then(|c| c.code.as_deref())
            .unwrap_or("");
        let has_code = !code_raw.is_empty();
        let chars: Vec<char> = code_raw.chars().collect();
        let tile_accent = if has_code {
            crate::theme::active_palette().semantic_ok
        } else {
            tp.accent_primary
        };

        let chamber_slot = ui.painter().add(Shape::Noop);
        let chamber_inner = Frame::NONE
            .inner_margin(Margin::symmetric(20, 22))
            .show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 4.0).max(220.0));
                ui.vertical_centered(|ui| {
                    // 6 枚独立发光暗玻璃数字瓦片（3 + 星辉分隔双点 + 3，响应式自适应宽度）
                    let avail_w = ui.available_width().max(240.0);
                    let tile_w = ((avail_w - 86.0) / 6.0).clamp(36.0, 62.0);
                    let tile_h = (tile_w * 1.28).clamp(52.0, 78.0);
                    let gap = 9.0_f32;
                    let mid_gap = 22.0_f32;
                    let total_row_w = tile_w * 6.0 + gap * 4.0 + mid_gap;
                    let (row_rect, _) =
                        ui.allocate_exact_size(vec2(total_row_w, tile_h + 6.0), Sense::hover());

                    if ui.is_rect_visible(row_rect) {
                        let p = ui.painter();
                        let breath = 0.5 + 0.5 * (elapsed * 2.2).sin();

                        // 有配对码时在瓦片组后铺一层极淡中央极光氛围光晕
                        if has_code {
                            paint_radial_glow(
                                p,
                                row_rect.center(),
                                (total_row_w * 0.42).max(90.0),
                                crate::theme::active_palette().semantic_ok,
                                (22.0 + 14.0 * breath) as u8,
                            );
                        }

                        let mut x = row_rect.left();
                        let y = row_rect.top() + 3.0;
                        for idx in 0..6 {
                            if idx == 3 {
                                // 3-3 中央垂直星辉双点分隔
                                let sep_x = x + mid_gap * 0.5;
                                let sep_col = if has_code {
                                    palette::with_alpha(
                                        crate::theme::active_palette().semantic_ok,
                                        185,
                                    )
                                } else {
                                    palette::with_alpha(tp.text_muted, 110)
                                };
                                p.circle_filled(pos2(sep_x, y + tile_h * 0.36), 2.4, sep_col);
                                p.circle_filled(pos2(sep_x, y + tile_h * 0.64), 2.4, sep_col);
                                x += mid_gap;
                            }

                            let trect = Rect::from_min_size(pos2(x, y), vec2(tile_w, tile_h));
                            if has_code {
                                p.rect_filled(
                                    trect.expand(2.2),
                                    CornerRadius::same(15),
                                    palette::with_alpha(tile_accent, (16.0 + 12.0 * breath) as u8),
                                );
                            }
                            let tile_fill = if has_code {
                                palette::mix_color(tp.bg_elevated, tile_accent, 0.11, 240)
                            } else {
                                palette::with_alpha(tp.bg_card, 215)
                            };
                            paint_glass_panel(p, trect, 13.0, tile_fill, tile_accent, has_code);

                            let ch_str = chars
                                .get(idx)
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "-".to_string());
                            let font_sz = (tile_w * 0.56).clamp(22.0, 34.0);
                            p.text(
                                trect.center() + vec2(0.0, 1.0),
                                Align2::CENTER_CENTER,
                                ch_str,
                                FontId::monospace(font_sz),
                                if has_code {
                                    tp.text_primary
                                } else {
                                    tp.text_muted
                                },
                            );

                            x += tile_w;
                            if idx != 2 && idx != 5 {
                                x += gap;
                            }
                        }
                    }

                    ui.add_space(12.0);
                    let sub = if let Some(c) = &state.pairing_code {
                        let ttl = c
                            .ttl_sec
                            .map(|t| format!("有效时长 {t} 秒"))
                            .unwrap_or_default();
                        let exp = c
                            .expires_at
                            .as_deref()
                            .map(|e| format!(" · 过期时间 {e}"))
                            .unwrap_or_default();
                        format!("单次有效，使用后自动焚毁 · {ttl}{exp}")
                    } else if let Some(pend) = ps.and_then(|s| s.pending_code.as_ref()) {
                        format!(
                            "当前存在待使用配对码 (剩余尝试 {} 次)",
                            pend.attempts_left.unwrap_or(0)
                        )
                    } else {
                        "点击下方「生成 6 位配对码」，在手机浏览器输入完成安全绑定".to_string()
                    };
                    ui.label(RichText::new(sub).size(12.0).color(tp.text_secondary));
                });
            });
        paint_glass_panel_into_slot(
            ui.painter(),
            chamber_slot,
            chamber_inner.response.rect,
            15.0,
            palette::mix_color(tp.bg_input, tile_accent, 0.045, 232),
            tile_accent,
            has_code,
        );

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.pairing_code_busy {
                    "生成中..."
                } else {
                    "生成 6 位配对码"
                },
                crate::theme::active_palette().semantic_ok,
                true,
                elapsed,
            )
            .clicked()
                && !state.pairing_code_busy
            {
                state.pairing_code_busy = true;
                api.create_pairing_code();
            }

            let copy_code_key = Id::new("pairing_code_just_copied");
            let code_copied_until: f32 = ui
                .ctx()
                .data(|d| d.get_temp::<f32>(copy_code_key).unwrap_or(-1.0));
            let code_just_copied = elapsed < code_copied_until;
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if code_just_copied {
                    "已复制配对码"
                } else {
                    "复制配对码"
                },
                if code_just_copied {
                    crate::theme::active_palette().semantic_ok
                } else {
                    crate::theme::active_palette().semantic_info
                },
                code_just_copied || has_code,
                elapsed,
            )
            .clicked()
                && has_code
            {
                ui.ctx().copy_text(code_raw.to_string());
                ui.ctx()
                    .data_mut(|d| d.insert_temp(copy_code_key, elapsed + 2.2));
                state.copied_hint = Some(("已复制 6 位配对码到剪贴板".to_string(), elapsed + 2.5));
            }
        });
    });

    ui.add_space(12.0);

    // ── 3. 已配对设备清单与一键吊销 ─────────────────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        let devices = ps.map(|s| s.devices.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(crate::ui_kit::bold_text(
                format!("已配对手机设备 ({})", devices.len()),
                14.0,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !devices.is_empty()
                    && action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        if state.pairing_revoke_busy {
                            "吊销中..."
                        } else {
                            "全部吊销"
                        },
                        crate::theme::active_palette().semantic_err,
                        false,
                        elapsed,
                    )
                    .clicked()
                    && !state.pairing_revoke_busy
                {
                    state.pairing_revoke_busy = true;
                    api.revoke_pairing_device(None);
                }
            });
        });

        ui.add_space(8.0);
        if devices.is_empty() {
            ui.label(
                RichText::new("当前没有已配对的手机设备。")
                    .size(12.5)
                    .color(tp.text_muted),
            );
        } else {
            let mut revoke_id: Option<String> = None;
            for dev in &devices {
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_card, 210))
                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(crate::ui_kit::bold_text(
                                    if dev.label.is_empty() {
                                        dev.id.as_str()
                                    } else {
                                        dev.label.as_str()
                                    },
                                    12.5,
                                    tp.text_primary,
                                ));
                                ui.label(
                                    RichText::new(format!(
                                        "ID: {}  |  配对: {}  |  最后活跃: {}",
                                        dev.id,
                                        dev.created_at.as_deref().unwrap_or("--"),
                                        dev.last_seen_at.as_deref().unwrap_or("--")
                                    ))
                                    .size(12.0)
                                    .monospace()
                                    .color(tp.text_muted),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Close),
                                    "吊销",
                                    crate::theme::active_palette().semantic_err,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                    && !state.pairing_revoke_busy
                                {
                                    revoke_id = Some(dev.id.clone());
                                }
                            });
                        });
                    });
                ui.add_space(6.0);
            }
            if let Some(id) = revoke_id {
                state.pairing_revoke_busy = true;
                api.revoke_pairing_device(Some(id));
            }
        }
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// 首启 3 步无脑引导覆盖层 (render_setup_wizard_overlay)
// ═════════════════════════════════════════════════════════════════════════════

/// 渲染首启 3 步无脑引导暗玻璃模态覆盖层（步骤：`1 配置模型` / `2 宿主一键接入` / `3 启程`）。
pub fn render_setup_wizard_overlay(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let pop_t = crate::ui_motion::animate_bool(
        ctx,
        Id::new("agentsoul_setup_wizard_pop"),
        state.wizard_open,
        if state.wizard_open { 0.18 } else { 0.12 },
    );
    if !state.wizard_open && pop_t <= 0.01 {
        return;
    }
    let (modal_opacity, modal_scale, modal_dy) = crate::ui_kit::modal_pop_anim_values(pop_t);

    let tp = active_palette();
    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("agentsoul_setup_wizard_overlay"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            // 渐进 Cinema Rack Focus 景深暗幕 + 居中双色极光径向大晕
            let _backdrop = ui.allocate_rect(screen, Sense::click());
            soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), screen, &tp, modal_opacity);
            ui.multiply_opacity(modal_opacity);
            let modal_w = (screen.width() * 0.72).clamp(540.0, 748.0) * modal_scale;
            let modal_h = (screen.height() * 0.78).clamp(450.0, 610.0) * modal_scale;
            let modal_rect = Rect::from_center_size(
                screen.center() + vec2(0.0, modal_dy),
                vec2(modal_w, modal_h),
            );
            let wiz_breath = crate::ui_motion::motion_pulse(elapsed as f64, 1.4);
            paint_radial_glow(
                ui.painter(),
                modal_rect.center() + vec2(-modal_w * 0.22, -modal_h * 0.24),
                modal_w * 0.52,
                tp.accent_highlight,
                (16.0 + 10.0 * wiz_breath) as u8,
            );
            paint_radial_glow(
                ui.painter(),
                modal_rect.center() + vec2(modal_w * 0.24, modal_h * 0.22),
                modal_w * 0.48,
                tp.accent_primary,
                (14.0 + 9.0 * (1.0 - wiz_breath)) as u8,
            );

            paint_glass_panel(
                ui.painter(),
                modal_rect,
                20.0,
                tp.bg_glass_strong,
                tp.accent_highlight,
                true,
            );

            let mut m_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(modal_rect.shrink(26.0))
                    .layout(Layout::top_down(Align::Min)),
            );

            // 顶栏：发光星核品牌标识 + 关闭跳过
            m_ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                paint_radial_glow(ui.painter(), ir.center(), 18.0, tp.accent_highlight, 48);
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    23.0,
                    IconKind::BrandOrb,
                    tp.accent_highlight,
                    elapsed,
                );
                ui.add_space(4.0);
                ui.label(crate::ui_kit::bold_text(
                    "AgentSoul v4 首启 3 步引导",
                    16.0,
                    tp.text_primary,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "稍后再说",
                        tp.text_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.wizard_open = false;
                    }
                });
            });

            m_ui.add_space(16.0);

            // 带连线圆点的 3 步发光进度轨（已完成翠青勾 / 当前冰蓝呼吸光环 / 待进行暗灰）
            render_wizard_stepper(&mut m_ui, state.wizard_step, elapsed);
            m_ui.add_space(16.0);

            // 中部滚动内容区
            let body_h = (m_ui.available_height() - 48.0).max(200.0);
            let body_rect =
                Rect::from_min_size(m_ui.cursor().min, vec2(m_ui.available_width(), body_h));
            {
                let mut body_ui = m_ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(body_rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .id_salt("setup_wizard_step_scroll")
                    .auto_shrink([false; 2])
                    .show(&mut body_ui, |ui| match state.wizard_step {
                        0 => render_wizard_step_model(ui, api, state, elapsed),
                        1 => render_wizard_step_hosts(ui, state, harnesses, elapsed),
                        _ => render_wizard_step_launch(ui, state, harnesses, elapsed),
                    });
            }
            m_ui.allocate_rect(body_rect, Sense::hover());

            m_ui.add_space(10.0);

            // 底部导航按钮条
            m_ui.horizontal(|ui| {
                if state.wizard_step > 0
                    && action_pill_button(ui, None, "上一步", tp.text_secondary, false, elapsed)
                        .clicked()
                {
                    state.wizard_step = state.wizard_step.saturating_sub(1);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.wizard_step < 2 {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "下一步",
                            crate::theme::active_palette().semantic_ok,
                            true,
                            elapsed,
                        )
                        .clicked()
                        {
                            if state.wizard_step == 0
                                && (!state.base_url.trim().is_empty()
                                    || !state.model.trim().is_empty()
                                    || !state.api_key_input.trim().is_empty()
                                    || state.keyless)
                            {
                                state.saving_wizard = true;
                                let payload = state.build_wizard_llm_payload();
                                api.save_setup(payload);
                            }
                            state.wizard_step += 1;
                        }
                    } else if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        if state.saving_wizard {
                            "正在完成..."
                        } else {
                            "完成并启程"
                        },
                        crate::theme::active_palette().semantic_ok,
                        true,
                        elapsed,
                    )
                    .clicked()
                        && !state.saving_wizard
                    {
                        state.saving_wizard = true;
                        let payload = state.build_wizard_llm_payload();
                        api.complete_setup(Some(payload));
                    }
                });
            });
        });
}

fn render_wizard_stepper(ui: &mut Ui, step: u8, elapsed: f32) {
    let tp = active_palette();
    let steps = ["1 配置模型", "2 宿主一键接入", "3 启程"];
    let total_w = ui.available_width().max(320.0);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 64.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let p = ui.painter();
    let tray_accent = if step >= 2 {
        crate::theme::active_palette().semantic_ok
    } else {
        tp.accent_secondary
    };
    p.rect_filled(
        rect,
        CornerRadius::same(6),
        palette::with_alpha(tp.surface_1, if tp.is_light { 228 } else { 196 }),
    );
    p.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0_f32, palette::with_alpha(tray_accent, 140)),
    );
    p.line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 120)),
    );

    let pad_x = (total_w * 0.16).clamp(52.0, 96.0);
    let span = (total_w - pad_x * 2.0).max(120.0);
    let node_y = rect.top() + 23.0;
    let label_y = rect.bottom() - 13.0;

    let centers = [
        pos2(rect.left() + pad_x, node_y),
        pos2(rect.left() + pad_x + span * 0.5, node_y),
        pos2(rect.left() + pad_x + span, node_y),
    ];

    // 2 段纯矢量发光轨道连线（已完成翠青亮线带柔晕 / 未完成深空细轨）
    for i in 0..2 {
        let a = centers[i] + vec2(15.0, 0.0);
        let b = centers[i + 1] - vec2(15.0, 0.0);
        if b.x <= a.x {
            continue;
        }
        let seg_done = (i as u8) < step;
        if seg_done {
            p.line_segment(
                [a, b],
                Stroke::new(
                    5.0_f32,
                    palette::with_alpha(crate::theme::active_palette().semantic_ok, 38),
                ),
            );
            p.line_segment(
                [a, b],
                Stroke::new(2.0_f32, crate::theme::active_palette().semantic_ok),
            );
        } else {
            p.line_segment(
                [a, b],
                Stroke::new(1.6_f32, palette::with_alpha(tp.border_glass, 175)),
            );
        }
    }

    // 3 枚圆形步骤节点（已完成翠青勾 / 当前冰蓝呼吸光环 / 待进行暗灰）
    let pulse = 0.5 + 0.5 * (elapsed * 3.0).sin();
    for (idx, title) in steps.iter().enumerate() {
        let i = idx as u8;
        let done = i < step;
        let active = i == step;
        let c = centers[idx];

        if active {
            p.circle_filled(
                c,
                16.0 + pulse * 4.2,
                palette::with_alpha(tp.accent_secondary, (40.0 + 26.0 * pulse) as u8),
            );
            p.circle_stroke(
                c,
                13.8 + pulse * 2.2,
                Stroke::new(1.15_f32, palette::with_alpha(tp.accent_secondary, 150)),
            );
        } else if done {
            p.circle_filled(
                c,
                14.5,
                palette::with_alpha(crate::theme::active_palette().semantic_ok, 42),
            );
        }

        let (fill, border_col) = if done {
            (
                palette::mix_color(
                    tp.bg_elevated,
                    crate::theme::active_palette().semantic_ok,
                    0.40,
                    245,
                ),
                crate::theme::active_palette().semantic_ok,
            )
        } else if active {
            (
                palette::mix_color(tp.bg_elevated, tp.accent_secondary, 0.34, 245),
                tp.accent_secondary,
            )
        } else {
            (tp.bg_card, tp.border_glass)
        };

        p.circle_filled(c, 11.2, fill);
        p.circle_stroke(c, 11.2, Stroke::new(1.3_f32, border_col));

        if done {
            paint_icon(p, c, 12.0, IconKind::Check, tp.text_primary, elapsed);
        } else {
            p.text(
                c,
                Align2::CENTER_CENTER,
                (idx + 1).to_string(),
                FontId::proportional(12.0),
                if active {
                    tp.text_primary
                } else {
                    tp.text_muted
                },
            );
        }

        let lbl_col = if active {
            tp.text_primary
        } else if done {
            crate::theme::active_palette().semantic_ok
        } else {
            tp.text_muted
        };
        p.text(
            pos2(c.x, label_y),
            Align2::CENTER_CENTER,
            *title,
            FontId::proportional(12.5),
            lbl_col,
        );
    }
}

fn render_wizard_step_model(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.label(
        RichText::new("选择云端供应商或本地免 Key 模型，几秒钟完成大脑接线")
            .size(12.5)
            .color(tp.text_secondary),
    );
    ui.add_space(8.0);

    if !state.providers.is_empty() {
        let snapshot = state.providers.clone();
        ui.horizontal_wrapped(|ui| {
            for p in snapshot.iter().take(10) {
                let name = if p.name.is_empty() {
                    p.id.as_str()
                } else {
                    p.name.as_str()
                };
                if mini_chip(
                    ui,
                    name,
                    state.selected_provider == p.id,
                    tp.accent_secondary,
                )
                .clicked()
                {
                    state.select_provider(p, api);
                }
            }
        });
        ui.add_space(10.0);
    }

    ui.horizontal_wrapped(|ui| {
        for pr in ["openai", "anthropic", "gemini"] {
            if mini_chip(
                ui,
                pr,
                state.protocol.eq_ignore_ascii_case(pr),
                tp.accent_secondary,
            )
            .clicked()
            {
                state.protocol = pr.to_string();
            }
        }
        toggle_pill_switch(
            ui,
            &mut state.keyless,
            "本地免 Key 模式",
            crate::theme::active_palette().accent_highlight,
        );
    });
    ui.add_space(8.0);

    ui.columns(2, |cols| {
        labeled_input_box(
            &mut cols[0],
            "Base URL",
            &mut state.base_url,
            "例如 https://api.deepseek.com",
            false,
        );
        labeled_input_box(
            &mut cols[1],
            "Model",
            &mut state.model,
            "例如 deepseek-chat",
            false,
        );
    });

    if !state.keyless {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("API Key (安全掩码输入)")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            if mini_chip(
                ui,
                if state.show_api_key {
                    "隐藏"
                } else {
                    "显示"
                },
                state.show_api_key,
                crate::theme::active_palette().semantic_warn,
            )
            .clicked()
            {
                state.show_api_key = !state.show_api_key;
            }
        });
        ui.add_space(3.0);
        Frame::NONE
            .fill(tp.bg_input)
            .stroke(Stroke::new(1.0_f32, tp.border_glass))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.api_key_input)
                        .frame(false)
                        .password(!state.show_api_key)
                        .hint_text(if state.has_saved_key {
                            "已配置 (留空沿用当前密钥)"
                        } else {
                            "输入模型 API Key"
                        })
                        .desired_width(f32::INFINITY),
                );
            });
    }

    ui.add_space(10.0);
    if action_pill_button(
        ui,
        Some(IconKind::Check),
        if state.saving_wizard {
            "保存中..."
        } else {
            "立即保存模型配置"
        },
        tp.accent_secondary,
        false,
        elapsed,
    )
    .clicked()
        && !state.saving_wizard
    {
        state.saving_wizard = true;
        let payload = state.build_wizard_llm_payload();
        api.save_setup(payload);
    }
}

fn render_wizard_step_hosts(
    ui: &mut Ui,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.label(
        RichText::new("将 AgentSoul v4 长期记忆与工具一键接入你常用的 AI 平台宿主")
            .size(12.5)
            .color(tp.text_secondary),
    );
    ui.add_space(10.0);

    for (id, name, desc, link_state) in resolve_five_hosts(harnesses) {
        let (col, st_lbl) = match link_state {
            HostLinkState::Connected => (crate::theme::active_palette().semantic_ok, "已接入"),
            HostLinkState::InstalledOnly => {
                (crate::theme::active_palette().semantic_warn, "已安装")
            }
            HostLinkState::NotInstalled => (tp.text_muted, "未安装"),
        };
        Frame::NONE
            .fill(palette::mix_color(tp.bg_card, col, 0.05, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 115)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(crate::ui_kit::bold_text(name, 12.5, tp.text_primary));
                            mini_badge(ui, st_lbl, col);
                        });
                        ui.label(RichText::new(desc).size(12.0).color(tp.text_secondary));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let wcopy_key = Id::new(("wiz_host_mcp_copied", id));
                        let copied_until: f32 = ui
                            .ctx()
                            .data(|d| d.get_temp::<f32>(wcopy_key).unwrap_or(-1.0));
                        let just_copied = elapsed < copied_until;
                        if action_pill_button(
                            ui,
                            Some(if just_copied {
                                IconKind::Check
                            } else {
                                IconKind::PluginCube
                            }),
                            if just_copied {
                                "已复制"
                            } else {
                                "复制 MCP 配置"
                            },
                            if just_copied {
                                crate::theme::active_palette().semantic_ok
                            } else {
                                tp.accent_secondary
                            },
                            just_copied,
                            elapsed,
                        )
                        .clicked()
                        {
                            ui.ctx().copy_text(build_host_mcp_snippet(id));
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(wcopy_key, elapsed + 2.2));
                            state.copied_hint =
                                Some((format!("已复制 {name} 的 MCP 接入配置"), elapsed + 2.5));
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }
}

fn render_wizard_step_launch(
    ui: &mut Ui,
    state: &SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.vertical_centered(|ui| {
        ui.add_space(12.0);
        let (ir, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        paint_icon(
            ui.painter(),
            ir.center(),
            40.0,
            IconKind::Sparkles,
            crate::theme::active_palette().semantic_ok,
            elapsed,
        );
        ui.add_space(8.0);
        ui.label(crate::ui_kit::bold_text(
            "一切准备就绪，即将启程",
            16.0,
            tp.text_primary,
        ));
        ui.add_space(6.0);
        ui.label(
            RichText::new("以下为本次首启向导配置核对，后续随时可在设置页精细微调")
                .size(12.5)
                .color(tp.text_secondary),
        );
    });

    ui.add_space(14.0);
    Frame::NONE
        .fill(tp.bg_input)
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            let model_disp = if state.model.trim().is_empty() {
                "稍后在设置页配置".to_string()
            } else {
                format!("{} ({})", state.model.trim(), state.protocol)
            };
            let key_disp = if state.keyless {
                "本地免 Key 模式"
            } else if state.has_saved_key || !state.api_key_input.trim().is_empty() {
                "已就绪 (安全托管)"
            } else {
                "尚未填写"
            };
            let connected = harnesses.map(|h| h.connected_count).unwrap_or(0);
            let installed = harnesses.map(|h| h.installed_count).unwrap_or(0);

            summary_line(
                ui,
                "对话模型",
                &model_disp,
                crate::theme::active_palette().semantic_ok,
            );
            summary_line(
                ui,
                "鉴权凭据",
                key_disp,
                crate::theme::active_palette().semantic_info,
            );
            summary_line(
                ui,
                "平台宿主",
                &format!("已接入 {connected} 个 · 本机检测到 {installed} 个"),
                crate::theme::active_palette().accent_secondary,
            );
            summary_line(
                ui,
                "ECHO 增量同步",
                if state.echo_sync_enabled {
                    "开启"
                } else {
                    "关闭"
                },
                crate::theme::active_palette().accent_highlight,
            );
        });
}

// ═════════════════════════════════════════════════════════════════════════════
// 内部辅助函数（零隐私硬编码、零豆腐块）
// ═════════════════════════════════════════════════════════════════════════════

fn resolve_five_hosts(
    harnesses: Option<&HarnessesResponse>,
) -> Vec<(&'static str, &'static str, &'static str, HostLinkState)> {
    FIVE_HOSTS_SPEC
        .iter()
        .map(|&(id, name, desc)| {
            let matched: Option<&HarnessHostItem> = harnesses.and_then(|hr| {
                hr.harnesses.iter().find(|item| {
                    item.id.eq_ignore_ascii_case(id) || item.name.to_ascii_lowercase().contains(id)
                })
            });
            let st = matched
                .map(|m| m.link_state())
                .unwrap_or(HostLinkState::NotInstalled);
            (id, name, desc, st)
        })
        .collect()
}

/// 生成零隐私、标准通用的 MCP 接入配置 JSON 片段（仅含本机回环端点与占位符，绝不含任何真实路径或密钥）。
fn build_host_mcp_snippet(host_id: &str) -> String {
    match host_id {
        "codex" => format!(concat!(
            "# AgentSoul v4 MCP 接入配置 (Codex CLI)\n",
            "[mcp_servers.agent-soul]\n",
            "url = \"http://127.0.0.1:7310/mcp\"\n",
            "http_headers = {{ \"X-Soul-Token\" = \"<YOUR_SOUL_TOKEN>\" }}\n"
        )),
        _ => serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "agent-soul": {
                    "type": "streamable-http",
                    "url": "http://127.0.0.1:7310/mcp",
                    "headers": {
                        "X-Soul-Token": "<YOUR_SOUL_TOKEN>"
                    },
                    "note": format!("AgentSoul v4 MCP for {host_id}")
                }
            }
        }))
        .unwrap_or_default(),
    }
}

fn collect_model_suggestions(state: &SettingsPanelState) -> Vec<String> {
    let mut out = Vec::new();
    // 优先合并当前表单中刚新增/探测到的 managed_models，保证新增模型立刻可见、可一键全局选用
    for m in &state.managed_models {
        let clean = m.trim();
        if is_clean_model_id(clean) && !out.iter().any(|x| x == clean) {
            out.push(clean.to_string());
        }
    }
    if let Some(p) = state
        .providers
        .iter()
        .find(|x| x.id == state.selected_provider)
    {
        for m in &p.models {
            let clean = m.trim();
            if is_clean_model_id(clean) && !out.iter().any(|x| x == clean) {
                out.push(clean.to_string());
            }
        }
    }
    for m in &state.models {
        let keep = state.selected_provider.is_empty()
            || m.provider.eq_ignore_ascii_case(&state.selected_provider);
        if keep {
            let val = if is_clean_model_id(&m.model) {
                m.model.trim()
            } else {
                m.id.trim()
            };
            if is_clean_model_id(val) && !out.iter().any(|x| x == val) {
                out.push(val.to_string());
            }
        }
    }
    out
}

pub(crate) fn glass_section_box(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    // 去盒化扁平分区：用轻磨砂无框底雾 + 左侧 2.5px 语义丝 + 底部 1px 缝合虚线替代重型闭合盒卡
    let tp = active_palette();
    let cr = if tp.use_chamfer {
        CornerRadius::same(2)
    } else {
        CornerRadius::same(tp.chip_radius().max(6))
    };
    let inner = Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 222 } else { 184 },
        ))
        .corner_radius(cr)
        .inner_margin(Margin {
            left: 16,
            right: 14,
            top: 12,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(160.0));
            add_contents(ui);
        });
    let r = inner.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(
            pos2(r.left() + 2.0, r.top() + 8.0),
            vec2(2.5, (r.height() - 16.0).max(12.0)),
        ),
        CornerRadius::same(1),
        palette::with_alpha(accent, 196),
    );
    ui.add_space(4.0);
    crate::ui_kit::stitch_divider(ui, &tp);
}

fn render_provider_id_field(ui: &mut Ui, state: &mut SettingsPanelState) {
    let changed = labeled_input_box(
        ui,
        "供应商标识",
        &mut state.selected_provider,
        "例如 deepseek-exclusive / openai / anthropic / ollama",
        false,
    );
    if changed {
        state.llm_form_dirty = true;
        let cur_ref = state.api_key_ref.trim();
        if cur_ref.is_empty() || cur_ref.starts_with("dpapi:") {
            state.api_key_ref =
                suggest_dpapi_key_ref(state.selected_provider.trim()).unwrap_or_default();
        }
    }
}

fn render_key_slot_field(ui: &mut Ui, state: &mut SettingsPanelState) {
    if labeled_input_box(
        ui,
        "安全密钥槽位（系统自动隔离保管）",
        &mut state.api_key_ref,
        "自动生成独立加密槽位；本地免密端点可留空",
        false,
    ) {
        state.llm_form_dirty = true;
    }
}

pub(crate) fn labeled_input_box(
    ui: &mut Ui,
    label: &str,
    buf: &mut String,
    hint: &str,
    secret: bool,
) -> bool {
    let tp = active_palette();
    let mut changed = false;
    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(12.0).color(tp.text_secondary));
        ui.add_space(3.0);
        let te_id = ui.make_persistent_id(("labeled_input_box", label));
        let focused = ui.memory(|m| m.has_focus(te_id));
        Frame::NONE
            .fill(tp.bg_input)
            .stroke(Stroke::new(
                if focused { 1.4_f32 } else { 1.0_f32 },
                if focused {
                    tp.accent_primary
                } else {
                    tp.border_glass
                },
            ))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(9, 6))
            .show(ui, |ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(buf)
                            .id(te_id)
                            .text_color(tp.text_primary)
                            .frame(false)
                            .password(secret)
                            .hint_text(hint)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
    });
    changed
}

pub(crate) fn mini_badge(ui: &mut Ui, text: &str, color: Color32) {
    let tp = active_palette();
    crate::ui_kit::semantic_badge(ui, &tp, text, color);
}

pub(crate) fn mini_chip(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let tp = active_palette();
    crate::ui_kit::interactive_chip(ui, &tp, label, active, accent)
}

fn summary_line(ui: &mut Ui, key: &str, val: &str, val_col: Color32) {
    let tp = active_palette();
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(12.5).color(tp.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(crate::ui_kit::bold_text(val, 12.5, val_col));
        });
    });
    ui.add_space(4.0);
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let clean = s.replace('\r', "");
    let mut out = String::new();
    for (i, ch) in clean.chars().enumerate() {
        if i >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

// ═════════════════════════════════════════════════════════════════════════════
// 紧凑外观摘要条（52px 一行，取代旧版重复 8 主题大卡画廊，点击直达主题中心）
// ═════════════════════════════════════════════════════════════════════════════

fn render_compact_theme_summary_bar(ui: &mut Ui, state: &mut SettingsPanelState, elapsed: f32) {
    let cur = active_theme();
    let tp = active_palette();
    let ov = crate::theme::active_theme_overrides();
    let swatches = [
        tp.surface_0,
        tp.accent_primary,
        tp.accent_secondary,
        tp.accent_warm,
    ];
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_height(32.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // 4 枚主题色票圆珠
                for sw in swatches {
                    let (sr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(sr.center(), 6.0, sw);
                    ui.painter().circle_stroke(
                        sr.center(),
                        6.0,
                        Stroke::new(1.0_f32, palette::with_alpha(tp.text_primary, 130)),
                    );
                }
                ui.label(crate::ui_kit::bold_text(
                    format!("当前外观 · {}", cur.display_name()),
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                let meta = format!(
                    "字号 {:.0}% · 动效 {:?}",
                    ov.font_scale * 100.0,
                    ov.motion_mode
                );
                ui.label(
                    RichText::new(meta)
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        "前往主题中心",
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .on_hover_text(
                        "在原生主题中心切换八曜皮肤、实时试穿与五维混搭微调 (Ctrl+Shift+T)",
                    )
                    .clicked()
                    {
                        state.open_theme_center();
                    }
                });
            });
        });

    let rect = inner.response.rect;
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        tp.accent_primary,
        if tp.is_light { 0.03 } else { 0.05 },
        if tp.is_light { 244 } else { 226 },
    );
    let st = crate::ui_kit::apply_embedded_relief(
        SdfSurfaceStyle::from_theme(
            &tp,
            None,
            Some(fill),
            Some(tp.accent_primary),
            Some(tp.accent_primary),
            false,
            None,
        ),
        &tp,
    );
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 4：Soul Ark 灵魂方舟迁徙中心（一键脱敏导出 + SHA-256 校验 + 安全恢复/预演）
// ═════════════════════════════════════════════════════════════════════════════

fn render_soul_ark_tab(ui: &mut Ui, api: &ApiHub, state: &mut SettingsPanelState, elapsed: f32) {
    let tp = active_palette();

    // ── 1. 一键脱敏导出区 ───────────────────────────────────────────────────
    glass_section_box(ui, crate::theme::active_palette().accent_highlight, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                18.5,
                IconKind::ArkShield,
                crate::theme::active_palette().accent_highlight,
                elapsed,
            );
            ui.label(crate::ui_kit::bold_text(
                "Soul Ark 灵魂方舟迁徙中心",
                16.0,
                tp.text_primary,
            ));
            mini_badge(
                ui,
                "零凭据泄露认证",
                crate::theme::active_palette().semantic_ok,
            );
        });
        ui.add_space(5.0);
        ui.label(
            RichText::new("一键打包导出《墨》账本、会话归档、图谱元数据与主题偏好，全程剥离 API Key / Token 等敏感凭据并签发 SHA-256 完整性清单。")
                .size(12.0)
                .color(tp.text_secondary),
        );
        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() - 180.0).clamp(200.0, 420.0), 46.0),
                Layout::top_down(Align::Min),
                |ui| {
                    labeled_input_box(
                        ui,
                        "可选方舟标签 (label)",
                        &mut state.ark_export_label,
                        "例如 release-v2-backup 或 workstation-migrate",
                        false,
                    );
                },
            );
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(17.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::ArkShield),
                    if state.ark_export_busy {
                        "正在脱敏导出..."
                    } else {
                        "导出灵魂方舟"
                    },
                    crate::theme::active_palette().semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.ark_export_busy
                {
                    state.ark_export_busy = true;
                    let label = {
                        let s = state.ark_export_label.trim();
                        if s.is_empty() {
                            None
                        } else {
                            Some(s.to_string())
                        }
                    };
                    api.export_soul_ark(label);
                }
            });
        });

        if let Some(exp) = state.ark_last_export.clone() {
            ui.add_space(10.0);
            render_ark_result_card(ui, state, "最新导出回执", &exp, elapsed);
        }
    });

    ui.add_space(12.0);

    // ── 2. SHA-256 完整性校验 & 安全恢复/预演区 ──────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                16.0,
                IconKind::DualCoreShield,
                tp.accent_secondary,
                elapsed,
            );
            ui.label(crate::ui_kit::bold_text(
                "完整性 SHA-256 校验与安全恢复",
                14.0,
                tp.text_primary,
            ));
        });
        ui.add_space(5.0);
        ui.label(
            RichText::new("建议先执行「SHA-256 校验」与「演练预检 (Dry Run)」，确认零篡改与零凭据泄露后再执行正式恢复。")
                .size(12.0)
                .color(tp.text_secondary),
        );
        ui.add_space(9.0);

        ui.columns(2, |cols| {
            labeled_input_box(
                &mut cols[0],
                "灵魂方舟路径 (arkPath)",
                &mut state.ark_path_input,
                "输入方舟目录或压缩包路径（导出后将自动填入）",
                false,
            );
            labeled_input_box(
                &mut cols[1],
                "恢复目标目录 (可选 targetDir，留空为默认数据域)",
                &mut state.ark_target_dir_input,
                "留空则恢复至当前 AgentSoul 数据目录",
                false,
            );
        });

        ui.add_space(10.0);
        let has_path = !state.ark_path_input.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.ark_verify_busy {
                    "校验中..."
                } else {
                    "SHA-256 校验"
                },
                tp.accent_primary,
                has_path && !state.ark_verify_busy,
                elapsed,
            )
            .clicked()
                && has_path
                && !state.ark_verify_busy
            {
                state.ark_verify_busy = true;
                api.verify_soul_ark(state.ark_path_input.trim().to_string());
            }

            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.ark_import_busy {
                    "演练中..."
                } else {
                    "演练预检 (Dry Run)"
                },
                crate::theme::active_palette().semantic_warn,
                has_path && !state.ark_import_busy,
                elapsed,
            )
            .clicked()
                && has_path
                && !state.ark_import_busy
            {
                state.ark_import_busy = true;
                let target = {
                    let s = state.ark_target_dir_input.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(s.to_string())
                    }
                };
                api.import_soul_ark(state.ark_path_input.trim().to_string(), target, true);
            }

            if action_pill_button(
                ui,
                Some(IconKind::ArkShield),
                if state.ark_import_busy {
                    "恢复中..."
                } else {
                    "执行恢复"
                },
                crate::theme::active_palette().semantic_ok,
                has_path && !state.ark_import_busy,
                elapsed,
            )
            .clicked()
                && has_path
                && !state.ark_import_busy
            {
                state.ark_import_busy = true;
                let target = {
                    let s = state.ark_target_dir_input.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(s.to_string())
                    }
                };
                api.import_soul_ark(state.ark_path_input.trim().to_string(), target, false);
            }
        });

        if let Some(ver) = state.ark_last_verify.clone() {
            ui.add_space(10.0);
            render_ark_result_card(ui, state, "SHA-256 完整性校验报告", &ver, elapsed);
        }
        if let Some(imp) = state.ark_last_import.clone() {
            ui.add_space(10.0);
            let title = if imp.dry_run {
                "演练预检报告 (Dry Run · 0 写入)"
            } else {
                "正式恢复导入回执"
            };
            render_ark_result_card(ui, state, title, &imp, elapsed);
        }
    });
}

fn render_ark_result_card(
    ui: &mut Ui,
    state: &mut SettingsPanelState,
    heading: &str,
    ark: &SoulArkResponse,
    elapsed: f32,
) {
    let tp = active_palette();
    let leaks = ark.credential_leak_count.unwrap_or(0);
    let valid_flag = ark.valid.unwrap_or(ark.ok && ark.errors.is_empty());
    let healthy = ark.ok && valid_flag && !ark.blocked && leaks == 0 && ark.errors.is_empty();
    let accent = if healthy {
        crate::theme::active_palette().semantic_ok
    } else {
        crate::theme::active_palette().semantic_err
    };

    Frame::NONE
        .fill(palette::mix_color(tp.bg_input, accent, 0.08, 232))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 145)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    13.5,
                    if healthy {
                        IconKind::Check
                    } else {
                        IconKind::Error
                    },
                    accent,
                    elapsed,
                );
                ui.label(crate::ui_kit::bold_text(heading, 12.5, accent));
                if leaks == 0 {
                    mini_badge(
                        ui,
                        "零凭据泄露认证 (0 项)",
                        crate::theme::active_palette().semantic_ok,
                    );
                } else {
                    mini_badge(
                        ui,
                        &format!("检出凭据风险 {leaks} 项"),
                        crate::theme::active_palette().semantic_err,
                    );
                }
                if let Some(fc) = ark.files_checked {
                    mini_badge(
                        ui,
                        &format!("核验 {fc} 文件"),
                        crate::theme::active_palette().semantic_info,
                    );
                }
                if ark.dry_run {
                    mini_badge(ui, "Dry Run", crate::theme::active_palette().semantic_warn);
                }
                if ark.blocked {
                    mini_badge(
                        ui,
                        "已安全拦截",
                        crate::theme::active_palette().semantic_err,
                    );
                }
            });

            if let Some(path) = ark.ark_path.as_deref() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("方舟路径:").size(12.0).color(tp.text_muted));
                    ui.label(
                        RichText::new(path)
                            .size(12.0)
                            .monospace()
                            .color(tp.text_primary),
                    );
                    if mini_chip(ui, "复制路径", false, tp.accent_secondary).clicked() {
                        ui.ctx().copy_text(path.to_string());
                        state.copied_hint =
                            Some(("已复制 Soul Ark 方舟路径".to_string(), elapsed + 2.2));
                    }
                });
            }

            if let Some(sha) = ark.manifest_sha256.as_deref() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Manifest SHA-256:")
                            .size(12.0)
                            .color(tp.text_muted),
                    );
                    ui.label(
                        RichText::new(sha)
                            .size(12.0)
                            .monospace()
                            .color(crate::theme::active_palette().accent_highlight),
                    );
                    if mini_chip(
                        ui,
                        "复制摘要",
                        false,
                        crate::theme::active_palette().accent_highlight,
                    )
                    .clicked()
                    {
                        ui.ctx().copy_text(sha.to_string());
                        state.copied_hint =
                            Some(("已复制 SHA-256 校验摘要".to_string(), elapsed + 2.2));
                    }
                });
            }

            if let Some(receipt) = ark.receipt_path.as_deref() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("恢复回执:").size(12.0).color(tp.text_muted));
                    ui.label(
                        RichText::new(receipt)
                            .size(12.0)
                            .monospace()
                            .color(tp.text_secondary),
                    );
                });
            }

            // 展开各类条数统计 counts
            if let Some(counts_obj) = ark.counts.as_ref().and_then(|v| v.as_object()) {
                if !counts_obj.is_empty() {
                    ui.add_space(7.0);
                    ui.horizontal_wrapped(|ui| {
                        for (k, v) in counts_obj {
                            let val_txt = match v {
                                Value::Number(n) => n.to_string(),
                                Value::String(s) => s.clone(),
                                Value::Bool(b) => if *b { "是" } else { "否" }.to_string(),
                                other => other.to_string(),
                            };
                            mini_badge(
                                ui,
                                &format!("{k}: {val_txt}"),
                                crate::theme::active_palette().semantic_info,
                            );
                        }
                    });
                }
            }

            // 任何篡改或异常项明确标红展示
            if !ark.errors.is_empty() {
                ui.add_space(7.0);
                for err in &ark.errors {
                    ui.label(
                        RichText::new(format!("异常项: {err}"))
                            .size(12.0)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                }
            } else if let Some(err) = ark.error.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("错误详情: {err}"))
                        .size(12.0)
                        .color(crate::theme::active_palette().semantic_err),
                );
            }
        });
}

#[cfg(test)]
mod settings_p0_tests {
    use super::*;
    use crate::models::{ConfigChangeItem, ConfigField, ConfigGroup};
    use crate::theme::{apply_theme_for, set_active_theme, ThemeId};

    #[test]
    fn test_select_provider_syncs_badge_and_dpapi_ref_without_cross_leak() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = SettingsPanelState::default();
        st.selected_provider = "deepseek-exclusive".to_string();
        st.has_saved_key = true;
        st.saved_key_source = "dpapi:deepseek-exclusive".to_string();
        st.api_key_ref = "dpapi:deepseek-exclusive".to_string();

        // 切至未配置的 openai：旧绿色凭据态必须清零，且建议对准 dpapi:openai
        let unconfigured_openai = LlmProviderInfo {
            id: "openai".to_string(),
            name: "OpenAI".to_string(),
            protocol: "openai".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            default_model: "gpt-4o".to_string(),
            configured: false,
            keyless: false,
            active: false,
            api_key_source: None,
            ..Default::default()
        };
        st.select_provider(&unconfigured_openai, &api);
        assert!(!st.has_saved_key);
        assert_eq!(st.saved_key_source, "none");
        assert_eq!(st.api_key_ref, "dpapi:openai");

        // 手工填写自定义 env: 引用时切换云端供应商应予以保留
        st.api_key_ref = "env:MY_CUSTOM_OPENAI_KEY".to_string();
        let anthropic = LlmProviderInfo {
            id: "anthropic".to_string(),
            name: "Anthropic".to_string(),
            protocol: "anthropic".to_string(),
            configured: false,
            keyless: false,
            ..Default::default()
        };
        st.select_provider(&anthropic, &api);
        assert_eq!(st.api_key_ref, "env:MY_CUSTOM_OPENAI_KEY");

        // 切回已配置 dpapi 供应商时恢复其凭据徽章状态
        st.api_key_ref = "dpapi:anthropic".to_string();
        let ds = LlmProviderInfo {
            id: "deepseek-exclusive".to_string(),
            name: "DeepSeek".to_string(),
            protocol: "openai".to_string(),
            configured: true,
            keyless: false,
            api_key_source: Some("dpapi:deepseek-exclusive".to_string()),
            ..Default::default()
        };
        st.select_provider(&ds, &api);
        assert!(st.has_saved_key);
        assert_eq!(st.saved_key_source, "dpapi:deepseek-exclusive");
        assert_eq!(st.api_key_ref, "dpapi:deepseek-exclusive");

        // 切至本地免 Key 端点时清空 dpapi 槽避免串味
        let ollama = LlmProviderInfo {
            id: "ollama".to_string(),
            name: "Ollama".to_string(),
            protocol: "openai".to_string(),
            keyless: true,
            configured: true,
            ..Default::default()
        };
        st.select_provider(&ollama, &api);
        assert!(st.keyless);
        assert!(!st.has_saved_key);
        assert!(st.api_key_ref.is_empty());
    }

    #[test]
    fn test_config_view_hydrates_api_key_ref_and_restart_toast_honesty() {
        let mut st = SettingsPanelState::default();
        let view = ConfigViewResponse {
            ok: true,
            groups: vec![ConfigGroup {
                id: "llm".to_string(),
                fields: vec![
                    ConfigField {
                        key: "llm.provider".to_string(),
                        value: json!("deepseek-exclusive"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.apiKeyRef".to_string(),
                        value: json!("dpapi:deepseek-exclusive"),
                        ref_valid: Some(true),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        st.hydrate_from_config_view(&view);
        assert_eq!(st.selected_provider, "deepseek-exclusive");
        assert_eq!(st.api_key_ref, "dpapi:deepseek-exclusive");

        // restart_required 为空 -> 如实提示实时热生效（无需重启）
        let hot_save = ConfigSaveResponse {
            ok: true,
            changed: vec![ConfigChangeItem {
                key: "llm.model".to_string(),
                ..Default::default()
            }],
            restart_required: vec![],
            ..Default::default()
        };
        let (msg_hot, ok_hot) = st
            .apply_ext_event(&ApiExtEvent::ConfigSaved(Ok(hot_save)))
            .expect("should emit toast");
        assert!(ok_hot);
        assert!(msg_hot.contains("实时热生效（无需重启）"));

        // restart_required 非空 -> 如实列出需重启字段
        let restart_save = ConfigSaveResponse {
            ok: true,
            changed: vec![ConfigChangeItem {
                key: "chat.port".to_string(),
                ..Default::default()
            }],
            restart_required: vec![ConfigChangeItem {
                key: "chat.port".to_string(),
                label: "远程聊天端口".to_string(),
                restart: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let (msg_rst, ok_rst) = st
            .apply_ext_event(&ApiExtEvent::ConfigSaved(Ok(restart_save)))
            .expect("should emit toast");
        assert!(ok_rst);
        assert!(msg_rst.contains("需重启 Core 生效"));
        assert!(msg_rst.contains("远程聊天端口"));

        // 双主题渲染（含热生效回执与重启回执）零 panic
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        st.initialized = true;
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_settings_panel(ui, &api, &mut st, None, 1.0);
                });
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_b1_empty_key_ref_display_string_never_hydrated_or_submitted() {
        let mut st = SettingsPanelState::default();
        st.api_key_ref = "dpapi:stale-old".to_string();
        let empty_view = ConfigViewResponse {
            ok: true,
            groups: vec![ConfigGroup {
                id: "llm".to_string(),
                fields: vec![
                    ConfigField {
                        key: "llm.provider".to_string(),
                        value: json!("deepseek"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.model".to_string(),
                        value: json!("deepseek-chat"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.apiKeyRef".to_string(),
                        value: Value::Null,
                        ref_valid: Some(false),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.apiKey".to_string(),
                        has_key: Some(false),
                        key_source: Some("none".to_string()),
                        key_ref: Some("(空)".to_string()),
                        key_ref_valid: Some(false),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        st.hydrate_from_config_view(&empty_view);
        assert!(
            st.api_key_ref.is_empty(),
            "empty/invalid keyRef like '(空)' must never be hydrated into form"
        );
        let patch = st.build_core_config_patch();
        assert!(
            !patch.contains_key("llm.apiKeyRef"),
            "empty api_key_ref must not emit llm.apiKeyRef"
        );

        // 即便手工误填非法展示串，提交前兜底校验也绝不提交脏串避免 HTTP 400
        st.api_key_ref = "(空)".to_string();
        assert!(!st.build_core_config_patch().contains_key("llm.apiKeyRef"));
        st.api_key_ref = "invalid".to_string();
        assert!(!st.build_core_config_patch().contains_key("llm.apiKeyRef"));
        st.api_key_ref = "dpapi:UPPER_BAD".to_string();
        assert!(!st.build_core_config_patch().contains_key("llm.apiKeyRef"));

        // 合法引用串通过校验，suggest_dpapi_key_ref 规范化为小写
        assert_eq!(
            suggest_dpapi_key_ref("DeepSeek-Exclusive"),
            Some("dpapi:deepseek-exclusive".to_string())
        );
        assert_eq!(suggest_dpapi_key_ref("123bad"), None);
        st.api_key_ref = "dpapi:deepseek-exclusive".to_string();
        assert_eq!(
            st.build_core_config_patch().get("llm.apiKeyRef"),
            Some(&json!("dpapi:deepseek-exclusive"))
        );
    }

    #[test]
    fn test_b2_preselect_provider_survives_async_config_and_setup_status_race() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = SettingsPanelState::default();
        // 模拟首次从对话页点击未配置的 openai 模型，此时设置页尚未初始化、providers 为空
        st.preselect_provider_by_id("openai", &api);
        assert_eq!(st.pending_preselect_provider.as_deref(), Some("openai"));
        assert_eq!(st.selected_provider, "openai");
        assert_eq!(st.api_key_ref, "dpapi:openai");

        // 1) 异步 Config 先到达（后端当前激活的是 deepseek-exclusive，且 harness.maxSteps = 300）
        let cfg_view = ConfigViewResponse {
            ok: true,
            groups: vec![
                ConfigGroup {
                    id: "llm".to_string(),
                    fields: vec![
                        ConfigField {
                            key: "llm.provider".to_string(),
                            value: json!("deepseek-exclusive"),
                            ..Default::default()
                        },
                        ConfigField {
                            key: "llm.model".to_string(),
                            value: json!("deepseek-chat"),
                            ..Default::default()
                        },
                        ConfigField {
                            key: "llm.baseUrl".to_string(),
                            value: json!("https://api.deepseek.com"),
                            ..Default::default()
                        },
                        ConfigField {
                            key: "llm.apiKeyRef".to_string(),
                            value: json!("dpapi:deepseek-exclusive"),
                            ref_valid: Some(true),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                ConfigGroup {
                    id: "harness".to_string(),
                    fields: vec![ConfigField {
                        key: "harness.maxSteps".to_string(),
                        value: json!(300),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        st.apply_ext_event(&ApiExtEvent::Config(Ok(cfg_view)));
        // 非 LLM 字段正常回填，但 LLM 预选绝不被洗掉
        assert_eq!(st.harness_max_steps, 300);
        assert_eq!(st.harness_max_steps_baseline, Some(300));
        assert_eq!(st.selected_provider, "openai");
        assert_eq!(st.api_key_ref, "dpapi:openai");

        // 2) 异步 SetupStatus 随后到达（仍指向 deepseek-exclusive）
        let setup_st = SetupStatusResponse {
            ok: true,
            llm: Some(crate::models::SetupLlmSummary {
                provider: Some("deepseek-exclusive".to_string()),
                protocol: Some("anthropic".to_string()),
                base_url: Some("https://api.deepseek.com".to_string()),
                model: Some("deepseek-chat".to_string()),
                has_key: true,
                keyless: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        st.apply_ext_event(&ApiExtEvent::SetupStatus(Ok(setup_st)));
        assert_eq!(st.selected_provider, "openai");
        assert!(!st.has_saved_key);

        // 3) 最终 LlmProviders 到达，自动命中 openai 并补齐 protocol/base_url/model/api_key_ref/has_saved_key
        let provs = crate::models::LlmProvidersResponse {
            ok: true,
            active_provider: Some("deepseek-exclusive".to_string()),
            active_model: Some("deepseek-chat".to_string()),
            providers: vec![
                LlmProviderInfo {
                    id: "deepseek-exclusive".to_string(),
                    name: "DeepSeek".to_string(),
                    protocol: "openai".to_string(),
                    base_url: "https://api.deepseek.com".to_string(),
                    default_model: "deepseek-chat".to_string(),
                    configured: true,
                    api_key_source: Some("dpapi:deepseek-exclusive".to_string()),
                    ..Default::default()
                },
                LlmProviderInfo {
                    id: "openai".to_string(),
                    name: "OpenAI".to_string(),
                    protocol: "openai".to_string(),
                    base_url: "https://api.openai.com/v1".to_string(),
                    default_model: "gpt-4o".to_string(),
                    configured: false,
                    keyless: false,
                    api_key_source: None,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        st.apply_ext_event(&ApiExtEvent::LlmProviders(Ok(provs)));
        assert!(st.pending_preselect_provider.is_none());
        assert_eq!(st.selected_provider, "openai");
        assert_eq!(st.protocol, "openai");
        assert_eq!(st.base_url, "https://api.openai.com/v1");
        assert_eq!(st.model, "gpt-4o");
        assert_eq!(st.api_key_ref, "dpapi:openai");
        assert!(!st.has_saved_key);
        assert_eq!(st.saved_key_source, "none");
        assert_eq!(
            st.pending_fetch_models_for_provider.as_deref(),
            Some("openai")
        );
    }

    #[test]
    fn test_h1_patch_omits_unchanged_harness_fields_for_hot_reload() {
        let mut st = SettingsPanelState::default();
        let view = ConfigViewResponse {
            ok: true,
            groups: vec![
                ConfigGroup {
                    id: "llm".to_string(),
                    fields: vec![
                        ConfigField {
                            key: "llm.provider".to_string(),
                            value: json!("deepseek-exclusive"),
                            ..Default::default()
                        },
                        ConfigField {
                            key: "llm.model".to_string(),
                            value: json!("deepseek-chat"),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                ConfigGroup {
                    id: "harness".to_string(),
                    fields: vec![
                        ConfigField {
                            key: "harness.maxSteps".to_string(),
                            value: json!(120),
                            ..Default::default()
                        },
                        ConfigField {
                            key: "harness.parallelReadOnlyTools".to_string(),
                            value: json!(true),
                            ..Default::default()
                        },
                        ConfigField {
                            key: "harness.bridgeSoulTools".to_string(),
                            value: json!(false),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        st.hydrate_from_config_view(&view);

        // 只改 llm.model：未改动的 3 个 harness.* 不应出现在 patch 中
        st.model = "deepseek-reasoner".to_string();
        let patch = st.build_core_config_patch();
        assert_eq!(patch.get("llm.model"), Some(&json!("deepseek-reasoner")));
        assert!(!patch.contains_key("harness.maxSteps"));
        assert!(!patch.contains_key("harness.parallelReadOnlyTools"));
        assert!(!patch.contains_key("harness.bridgeSoulTools"));

        // 明确改动 harness.maxSteps 后才纳入 patch
        st.harness_max_steps = 300;
        let patch2 = st.build_core_config_patch();
        assert_eq!(patch2.get("harness.maxSteps"), Some(&json!(300)));
        assert!(!patch2.contains_key("harness.parallelReadOnlyTools"));
        assert!(!patch2.contains_key("harness.bridgeSoulTools"));

        // 保存成功后基线更新，再次构建 patch 不再重复提交 harness.maxSteps
        st.apply_ext_event(&ApiExtEvent::ConfigSaved(Ok(ConfigSaveResponse {
            ok: true,
            ..Default::default()
        })));
        let patch3 = st.build_core_config_patch();
        assert!(!patch3.contains_key("harness.maxSteps"));
    }

    #[test]
    fn test_pr45_custom_provider_and_sync_modals_four_themes_render() {
        use crate::theme::{apply_theme_for, set_active_theme, ThemeId};

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = SettingsPanelState::default();
        st.initialized = true;
        st.selected_provider = "my-relay".to_string();
        st.providers = vec![
            LlmProviderInfo {
                id: "deepseek-official".to_string(),
                name: "DeepSeek 官方".to_string(),
                protocol: "openai".to_string(),
                preset: true,
                custom: false,
                ..Default::default()
            },
            LlmProviderInfo {
                id: "my-relay".to_string(),
                name: "自定义中转".to_string(),
                protocol: "openai".to_string(),
                base_url: "https://api.example.com/v1".to_string(),
                models: vec!["gpt-4o".to_string(), "gpt-4o-mini".to_string()],
                preset: false,
                custom: true,
                created_at: 1765000000000,
                ..Default::default()
            },
        ];

        // 校验 PROVIDER_ID_RE 严格规则与 200 模型截断上限
        assert!(is_valid_custom_provider_id("a"));
        assert!(is_valid_custom_provider_id("my-relay_01"));
        assert!(is_valid_custom_provider_id(&"a".repeat(48)));
        assert!(!is_valid_custom_provider_id(""));
        assert!(!is_valid_custom_provider_id("MyRelay"));
        assert!(!is_valid_custom_provider_id("_leading"));
        assert!(!is_valid_custom_provider_id("-leading"));
        assert!(!is_valid_custom_provider_id(&"a".repeat(49)));

        // 模拟 ProbeModels 超过 200 个时严格截断至 200
        let many_models: Vec<String> = (0..260).map(|i| format!("model-{i}")).collect();
        st.custom_form_open = true;
        st.sync_modal_open = true;
        let _ = st.apply_ext_event(&ApiExtEvent::ProbeModels(Ok(json!({
            "ok": true,
            "models": many_models
        }))));
        assert_eq!(st.probe_state, 2);
        assert_eq!(st.probed_models.len(), MAX_SYNCED_PROVIDER_MODELS);
        assert_eq!(st.sync_state, 2);
        assert_eq!(st.sync_models.len(), MAX_SYNCED_PROVIDER_MODELS);
        st.custom_form_models = vec!["gpt-4o".to_string()];
        st.managed_models = vec!["gpt-4o".to_string()];

        // 缺 ok 字段或 ok=false 时，绝不误判为成功，且保留表单输入不关窗
        st.custom_form_id = "my-relay".to_string();
        st.custom_form_saving = true;
        let toast_err = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
            "error": "base_url_blocked"
        }))));
        assert!(toast_err.is_some_and(|(m, ok)| !ok && m.contains("base_url_blocked")));
        assert!(!st.custom_form_saving);
        assert!(st.custom_form_open, "保存失败时必须保持表单打开并保留输入");
        assert_eq!(st.custom_form_id, "my-relay");

        let toast_models_err = st.apply_ext_event(&ApiExtEvent::ProviderModelsSaved(Ok(json!({
            "error": "too_many_models"
        }))));
        assert!(toast_models_err.is_some_and(|(_, ok)| !ok));

        // 服务端明确返回 ok: true 时才关闭并清空表单
        st.custom_form_saving = true;
        let toast_saved = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
            "ok": true,
            "action": "save"
        }))));
        assert!(toast_saved.is_some_and(|(_, ok)| ok));
        assert!(!st.custom_form_open);
        assert!(st.custom_form_id.is_empty());

        // 4 套主题下（含浅色 CeladonLight）无头渲染主设置页 + 自定义弹窗 + 同步模型弹窗均正常出图
        st.custom_form_open = true;
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_settings_panel(ui, &api, &mut st, None, 1.0);
                });
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_v25_provider_form_dirty_guard_id_normalize_auto_activate_and_autonomy_off() {
        // 1. 自主思考默认关闭，恢复推荐默认后依然关闭
        let mut mech = SoulMechanismsDraft::default();
        assert!(!mech.autonomy_enabled);
        mech.autonomy_enabled = true;
        mech.reset_recommended_defaults();
        assert!(!mech.autonomy_enabled);

        // 2. 自定义供应商 ID 宽容规范化
        assert_eq!(normalize_custom_provider_id("MyRelay", ""), "myrelay");
        assert_eq!(
            normalize_custom_provider_id(" My Relay 01 ", ""),
            "my-relay-01"
        );
        assert_eq!(
            normalize_custom_provider_id("", "OpenRouter Proxy"),
            "openrouter-proxy"
        );
        assert!(is_valid_custom_provider_id(&normalize_custom_provider_id(
            "My Relay", ""
        )));

        // 3. llm_form_dirty 防止异步 Config 回包冲掉用户正在填写的表单
        let mut st = SettingsPanelState::default();
        st.selected_provider = "my-new-relay".to_string();
        st.base_url = "https://relay.example.com/v1".to_string();
        st.model = "gpt-4.1".to_string();
        st.llm_form_dirty = true;
        let stale_view = ConfigViewResponse {
            ok: true,
            groups: vec![ConfigGroup {
                id: "llm".to_string(),
                fields: vec![
                    ConfigField {
                        key: "llm.provider".to_string(),
                        value: json!("deepseek-exclusive"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.baseUrl".to_string(),
                        value: json!("https://api.deepseek.com"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.model".to_string(),
                        value: json!("deepseek-chat"),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        st.hydrate_from_config_view(&stale_view);
        assert_eq!(st.selected_provider, "my-new-relay");
        assert_eq!(st.base_url, "https://relay.example.com/v1");
        assert_eq!(st.model, "gpt-4.1");

        // 4. CustomProviderSaved(Ok) 且勾选立即激活时，自动生成 pending_activate_patch 并更新表单
        st.custom_form_open = true;
        st.custom_form_saving = true;
        st.pending_activate_custom_provider = Some((
            "my-relay".to_string(),
            "openai".to_string(),
            "https://relay.example.com/v1".to_string(),
            "claude-sonnet-4".to_string(),
        ));
        let toast = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
            "ok": true,
            "action": "save"
        }))));
        assert!(toast.is_some_and(|(m, ok)| ok && m.contains("my-relay")));
        assert_eq!(st.selected_provider, "my-relay");
        assert_eq!(st.pending_preselect_provider.as_deref(), Some("my-relay"));
        let patch = st
            .pending_activate_patch
            .as_ref()
            .expect("must enqueue immediate activation PATCH /api/config");
        assert_eq!(patch.get("llm.provider"), Some(&json!("my-relay")));
        assert_eq!(patch.get("llm.model"), Some(&json!("claude-sonnet-4")));

        // 5. 脏模型 ID `[object Object]` 必须被过滤
        st.hydrate_provider_model_profiles(&LlmProviderInfo {
            id: "my-relay".to_string(),
            models: vec![
                "[object Object]".to_string(),
                "claude-sonnet-4".to_string(),
                " ".to_string(),
            ],
            ..Default::default()
        });
        assert_eq!(st.managed_models, vec!["claude-sonnet-4".to_string()]);
    }

    #[test]
    fn test_autonomy_quiet_hours_roundtrip_and_json_type_safety() {
        // 1. 默认值对齐后端 src/config.mjs，且静默时段为空串 -> JSON null（绝不发字符串触发 HTTP 400）
        let mut mech = SoulMechanismsDraft::default();
        assert_eq!(mech.autonomy_idle_threshold_min, 15);
        assert_eq!(mech.autonomy_max_runs_per_day, 8);
        assert!(mech.autonomy_quiet_hours.is_empty());
        assert_eq!(parse_quiet_hours_to_json(""), Value::Null);
        assert_eq!(parse_quiet_hours_to_json("   "), Value::Null);
        assert_eq!(parse_quiet_hours_to_json("null"), Value::Null);
        assert_eq!(parse_quiet_hours_to_json("2-7"), json!([2, 7]));
        assert_eq!(parse_quiet_hours_to_json("2, 7"), json!([2, 7]));
        assert_eq!(parse_quiet_hours_to_json("01:00-07:30"), json!([1, 7]));
        assert_eq!(parse_quiet_hours_to_json("23:00-06:00"), json!([23, 6]));
        assert_eq!(parse_quiet_hours_to_json("25-30"), Value::Null);

        let patch_empty = mech.build_patch();
        assert_eq!(patch_empty.get("autonomy.quietHours"), Some(&Value::Null));

        // 2. 从后端 JSON 数组 [2, 7] 与 null 水合再导出
        let view_arr = ConfigViewResponse {
            ok: true,
            groups: vec![ConfigGroup {
                id: "autonomy".to_string(),
                fields: vec![ConfigField {
                    key: "autonomy.quietHours".to_string(),
                    value: json!([2, 7]),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        mech.hydrate_from_config(&view_arr);
        assert_eq!(mech.autonomy_quiet_hours, "2, 7");
        mech.autonomy_quiet_hours = "01:00-07:30".to_string();
        let patch_range = mech.build_patch();
        assert_eq!(patch_range.get("autonomy.quietHours"), Some(&json!([1, 7])));

        let view_null = ConfigViewResponse {
            ok: true,
            groups: vec![ConfigGroup {
                id: "autonomy".to_string(),
                fields: vec![ConfigField {
                    key: "autonomy.quietHours".to_string(),
                    value: Value::Null,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        mech.hydrate_from_config(&view_null);
        assert!(mech.autonomy_quiet_hours.is_empty());
    }

    #[test]
    fn test_p1_model_override_selective_submit_and_explicit_null_clear() {
        let mut st = SettingsPanelState::default();
        st.hydrate_provider_model_profiles(&LlmProviderInfo {
            id: "relay".to_string(),
            default_model: "m-untouched".to_string(),
            models: vec![
                "m-untouched".to_string(),
                "m-edited".to_string(),
                "m-reset".to_string(),
            ],
            model_profiles: vec![ProviderModelProfile {
                id: "m-reset".to_string(),
                has_custom_override: true,
                context_window: 262_144,
                max_tokens: 16_384,
                ..Default::default()
            }],
            ..Default::default()
        });

        // 仅编辑 m-edited
        if let Some(d) = st.model_profile_drafts.get_mut("m-edited") {
            d.supports_vision = true;
            d.has_custom_override = true;
        }
        // 点击「恢复默认」清除 m-reset 的自定义覆写
        st.reset_model_profile_to_default("m-reset");
        assert!(
            !st.model_profile_drafts["m-reset"].has_custom_override,
            "reset to default must clear has_custom_override"
        );
        assert!(st.cleared_model_overrides.contains("m-reset"));

        let ids = vec![
            "m-untouched".to_string(),
            "m-edited".to_string(),
            "m-reset".to_string(),
        ];
        let overrides = st.build_structured_model_overrides(&ids);
        // 1) 未编辑模型绝不固化进 overrides
        assert!(
            !overrides.contains_key("m-untouched"),
            "untouched model must NOT be persisted as custom override"
        );
        // 2) 已编辑模型完整提交对象
        assert!(
            overrides
                .get("m-edited")
                .and_then(|v| v.get("supportsVision"))
                .and_then(Value::as_bool)
                == Some(true)
        );
        // 3) 恢复默认的模型显式传 JSON null
        assert_eq!(overrides.get("m-reset"), Some(&Value::Null));

        // 4) 超过 24 条模型时支持过滤与展开全部（无静默截断）
        st.managed_models = (0..32).map(|i| format!("model-{i:02}")).collect();
        st.model_profile_search = "model-31".to_string();
        assert_eq!(
            st.managed_models
                .iter()
                .filter(|m| m.contains(&st.model_profile_search))
                .count(),
            1
        );
        st.model_profile_search.clear();
        st.model_profiles_expanded_all = true;
        assert_eq!(st.managed_models.len(), 32);
    }

    #[test]
    fn newly_added_managed_models_appear_in_suggestions_and_global_default_match_works() {
        let mut st = SettingsPanelState::default();
        st.selected_provider = "ssll-relay".to_string();
        st.managed_models = vec![
            "my-new-custom-model".to_string(),
            "claude-sonnet-4-5".to_string(),
        ];
        let suggestions = collect_model_suggestions(&st);
        assert!(
            suggestions.contains(&"my-new-custom-model".to_string()),
            "newly added managed_models must appear in quick suggestions"
        );

        st.active_global_provider = "ssll-relay".to_string();
        st.active_global_model = "my-new-custom-model".to_string();
        assert!(st.is_global_default_model("ssll-relay", "my-new-custom-model"));
        assert!(!st.is_global_default_model("deepseek", "my-new-custom-model"));
        assert!(!st.is_global_default_model("ssll-relay", "claude-sonnet-4-5"));

        // 验证自定义供应商保存自动激活时 patch 携带 llm.apiKeyRef，防止残留旧供应商凭据引用
        st.pending_activate_custom_provider = Some((
            "ssll-relay".to_string(),
            "anthropic".to_string(),
            "https://relay.example.com/v1".to_string(),
            "my-new-custom-model".to_string(),
        ));
        let _ = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
            "ok": true,
            "action": "save"
        }))));
        let patch = st
            .pending_activate_patch
            .expect("auto-activate patch must be queued");
        assert_eq!(patch.get("llm.provider"), Some(&json!("ssll-relay")));
        assert_eq!(patch.get("llm.model"), Some(&json!("my-new-custom-model")));
        assert_eq!(
            patch.get("llm.apiKeyRef"),
            Some(&json!("dpapi:ssll-relay")),
            "auto-activate patch must include target provider apiKeyRef"
        );
    }

    #[test]
    fn settings_fuzzy_intent_search_and_save_failure_behavior() {
        // 1) 口语搜「别念出来 / 别自己说话 / 声音与播报」返回 3 条通知直达建议
        for q in ["别念出来", "别自己说话", "声音与播报"] {
            let sugs = match_settings_intent_suggestions(q);
            assert_eq!(sugs.len(), 3, "query {q} must return 3 notify intent suggestions");
            assert!(sugs.iter().all(|s| s.target_tab == SettingsSubTab::Notify));
        }

        // 2) 搜「系统体征 / 运行状态」直达灵魂机制与系统体征分区
        for q in ["系统体征", "运行状态"] {
            let sugs = match_settings_intent_suggestions(q);
            assert!(sugs
                .iter()
                .any(|s| s.target_tab == SettingsSubTab::ModelAndCore && s.model_core_section == Some(1)));
        }

        // 3) 搜「单次任务步数 / 最大步数」直达 harness_max_steps
        for q in ["单次任务步数", "最大步数"] {
            let sugs = match_settings_intent_suggestions(q);
            assert!(sugs
                .iter()
                .any(|s| s.highlight_key == "harness_max_steps" && s.target_tab == SettingsSubTab::ModelAndCore));
        }

        // 4) 保存失败绝不显示「已保存 · 撤销」，保留表单草稿并给出重试错误
        let mut st = SettingsPanelState::default();
        st.harness_max_steps = 300;
        let res = st.apply_ext_event(&ApiExtEvent::ConfigSaved(Err("network down".into())));
        assert_eq!(res.map(|(_, ok)| ok), Some(false));
        assert!(st.settings_undo_banner_until.is_none());
        assert!(st.settings_save_failed_error.is_some());
        assert_eq!(st.harness_max_steps, 300, "draft must be preserved on save failure");

        // 5) 撤销补丁真实从保存前快照提取回写键，并跳过密钥/脱敏字段
        let prev_view = ConfigViewResponse {
            ok: true,
            groups: vec![crate::models::ConfigGroup {
                id: "core".into(),
                name: "Core".into(),
                fields: vec![
                    crate::models::ConfigField {
                        key: "harness.maxSteps".into(),
                        value: json!(120),
                        ..Default::default()
                    },
                    crate::models::ConfigField {
                        key: "llm.apiKey".into(),
                        value: json!("sk-***masked"),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let undo_patch = build_undo_patch_from_snapshot(
            &prev_view,
            None,
            &["harness.maxSteps".to_string(), "llm.apiKey".to_string()],
        );
        assert_eq!(undo_patch.get("harness.maxSteps"), Some(&json!(120)));
        assert!(!undo_patch.contains_key("llm.apiKey"));
    }
}
