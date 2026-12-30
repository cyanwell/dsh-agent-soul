use crate::api::ApiHub;
use crate::models::{
    ConfigSaveResponse, ConfigViewResponse, FederationDeliverResponse,
    FederationWorkspacesResponse, HarnessesResponse, LlmModelInfo, LlmProviderInfo,
    PairingCodeResponse, PairingStatusResponse, ProviderModelProfile, SetupStatusResponse,
    SoulArkResponse,
};
use crate::notify::panel::{render_notify_settings_tab, NotifySettingsState};
use crate::soul_gfx::{self, BlurSourceLayer};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_kit::{action_pill_button, bold_text, toggle_pill_switch, IconKind};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout,
    Margin, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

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


#[path = "settings_panel/drafts.rs"]
mod drafts;
#[path = "settings_panel/hosts_and_pairing_tab.rs"]
mod hosts_and_pairing_tab;
#[path = "settings_panel/live2d_pet_section.rs"]
mod live2d_pet_section;
#[path = "settings_panel/modals.rs"]
mod modals;
#[path = "settings_panel/model_core_tab.rs"]
mod model_core_tab;
#[path = "settings_panel/model_profiles.rs"]
mod model_profiles;
#[path = "settings_panel/setup_wizard.rs"]
mod setup_wizard;
#[path = "settings_panel/soul_ark_tab.rs"]
mod soul_ark_tab;
#[path = "settings_panel/soul_mechanisms_tab.rs"]
mod soul_mechanisms_tab;
#[path = "settings_panel/state_methods.rs"]
mod state_methods;
#[path = "settings_panel/ui_helpers.rs"]
mod ui_helpers;

pub use drafts::{
    format_token_shorthand, ModelProfileEditorDraft, SoulMechanismsDraft, WorkspaceFormDraft,
};
#[allow(unused_imports)]
pub use drafts::parse_token_shorthand;
pub use setup_wizard::render_setup_wizard_overlay;
pub(crate) use ui_helpers::{glass_section_box, labeled_input_box, mini_badge, mini_chip};
use hosts_and_pairing_tab::{render_hosts_workspaces_tab, render_mobile_pairing_tab};
use modals::{
    render_confirm_remove_provider_modal, render_custom_provider_modal, render_sync_models_modal,
};
use model_core_tab::{render_model_core_tab, render_settings_header};
use soul_ark_tab::render_soul_ark_tab;
/// 供零豆腐块自检审计的设置与向导工作台固定中文标签（严禁易乱码 Unicode / Emoji）
#[allow(dead_code)]
pub(crate) const SETTINGS_PANEL_UI_LABELS: &[&str] = &[
    "系统设置、旗舰主题与灵魂方舟",
    "刷新配置",
    "模型与核心配置",
    "5 大平台宿主接入 & 专属工作区",
    "手机配对与远程通道",
    "灵魂方舟",
    "旗舰主题中心",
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
    "输入框意图预测 (Beta)",
    "输入框提示词增强 (Beta)",
    "跟随当前生效模型",
    "预测模型",
    "增强模型",
    "开启意图预测",
    "开启提示词增强",
    "默认开启",
    "默认关闭",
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
    pub const ALL: [Self; 7] = [
        Self::ModelAndCore,
        Self::ThemeCenter,
        Self::HostsAndWorkspaces,
        Self::MobilePairing,
        Self::SoulArk,
        Self::Notify,
        Self::DeveloperEcosystem,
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
            Self::ThemeCenter => "旗舰主题画廊 · 实时试穿 · 五维混搭 · 社区工坊",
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

    // Wave 9：输入框意图预测 (Beta) & 提示词增强 (Beta) 配置（全部热生效）
    pub composer_intent_predict_enabled: bool,
    pub composer_intent_predict_provider: String,
    pub composer_intent_predict_model: String,
    pub composer_intent_predict_idle_delay_ms: u64,
    pub composer_prompt_enhance_enabled: bool,
    pub composer_prompt_enhance_provider: String,
    pub composer_prompt_enhance_model: String,
    pub composer_intent_predict_enabled_baseline: Option<bool>,
    pub composer_intent_predict_provider_baseline: Option<String>,
    pub composer_intent_predict_model_baseline: Option<String>,
    pub composer_intent_predict_idle_delay_ms_baseline: Option<u64>,
    pub composer_prompt_enhance_enabled_baseline: Option<bool>,
    pub composer_prompt_enhance_provider_baseline: Option<String>,
    pub composer_prompt_enhance_model_baseline: Option<String>,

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
    let in_ion_oneshot = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new("ion_oneshot_shell_active")))
        .unwrap_or(false);
    let hide_internal_nav = in_tide_arc || in_ion_oneshot;
    if total_w >= 860.0 && !hide_internal_nav {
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
                    !hide_internal_nav,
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
                    for tab in SettingsSubTab::ALL {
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
        let matched_tabs: Vec<SettingsSubTab> = SettingsSubTab::ALL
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


#[cfg(test)]
#[path = "settings_panel/tests.rs"]
mod settings_p0_tests;
