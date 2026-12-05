use crate::api::{ApiExtEvent, ApiHub};
use crate::models::{
    ConfigSaveResponse, ConfigViewResponse, FederationDeliverResponse, FederationHostWorkspace,
    FederationWorkspacesResponse, HarnessHostItem, HarnessesResponse, HostLinkState,
    LlmModelInfo, LlmProviderInfo, PairingCodeResponse, PairingStatusResponse,
    SetupStatusResponse, SoulArkResponse,
};
use crate::theme::{active_palette, active_theme, palette, ThemeId};
use crate::ui_kit::{
    action_pill_button, nav_pill_button, paint_fading_hairline, paint_glass_panel,
    paint_glass_panel_into_slot, paint_icon, paint_pill_tray, paint_pill_tray_into_slot,
    paint_radial_glow, status_beacon, toggle_pill_switch, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout,
    Margin, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// 供零豆腐块自检审计的设置与向导工作台固定中文标签（严禁易乱码 Unicode / Emoji）
#[allow(dead_code)]
pub(crate) const SETTINGS_PANEL_UI_LABELS: &[&str] = &[
    "系统设置、双世界主题与灵魂方舟",
    "刷新配置",
    "模型与核心配置",
    "5 大平台宿主接入 & 专属工作区",
    "手机配对与远程通道",
    "灵魂方舟",
    "双世界沉浸主题画廊",
    "墨曜蝶影 · Obsidian",
    "大肥鱼 · 深海鲸歌",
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
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSubTab {
    ModelAndCore,
    HostsAndWorkspaces,
    MobilePairing,
    SoulArk,
}

impl SettingsSubTab {
    pub const ALL: [Self; 4] = [
        Self::ModelAndCore,
        Self::HostsAndWorkspaces,
        Self::MobilePairing,
        Self::SoulArk,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ModelAndCore => "模型与核心配置",
            Self::HostsAndWorkspaces => "5 大平台宿主接入 & 专属工作区",
            Self::MobilePairing => "手机配对与远程通道",
            Self::SoulArk => "灵魂方舟",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::ModelAndCore => IconKind::Layers,
            Self::HostsAndWorkspaces => IconKind::FederationMesh,
            Self::MobilePairing => IconKind::Lock,
            Self::SoulArk => IconKind::ArkShield,
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::ModelAndCore => palette::ICE_BLUE,
            Self::HostsAndWorkspaces => palette::NEON_CYAN,
            Self::MobilePairing => palette::VIOLET,
            Self::SoulArk => palette::AURORA_TEAL,
        }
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

/// 原生设置、5 大宿主一键接入、手机配对与首启 3 步向导状态
pub struct SettingsPanelState {
    pub initialized: bool,
    pub sub_tab: SettingsSubTab,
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
    // 自定义供应商表单
    pub custom_form_open: bool,
    pub custom_form_id: String,
    pub custom_form_name: String,
    pub custom_form_protocol: String,
    pub custom_form_base_url: String,
    pub custom_form_model: String,
    pub custom_form_api_key: String,
    /// 已选中的模型（多选结果；第一个就是默认模型）
    pub custom_form_models: Vec<String>,
    /// 探测到的候选模型（点「获取可用模型」拉回来的）
    pub probed_models: Vec<String>,
    /// 正在编辑哪个自定义供应商（Some = 编辑已有，None = 新建）
    pub editing_custom_id: Option<String>,
    /// 「同步模型」弹窗：正在管理的模型集合（增删后点保存才落盘）
    pub managed_models: Vec<String>,
    /// 手动输入的待添加模型名
    pub managed_model_input: String,
    /// 「同步模型」弹窗：开没开 / 拉到的模型 / 状态
    pub sync_modal_open: bool,
    pub sync_models: Vec<String>,
    pub sync_state: u8,
    pub sync_error: Option<String>,
    /// 探测状态：0=没探测过 1=进行中 2=成功 3=失败
    pub probe_state: u8,
    pub probe_error: Option<String>,
    pub custom_form_error: Option<String>,
    /// 待确认删除的自定义供应商 id
    pub pending_remove_provider: Option<String>,
    /// 自定义供应商改动后，下一次渲染要重拉供应商清单（apply_ext_event 拿不到 api，只能打标记）
    pub needs_provider_refresh: bool,

    pub selected_provider: String,
    pub protocol: String,
    pub base_url: String,
    pub model: String,
    pub keyless: bool,
    pub has_saved_key: bool,
    pub saved_key_source: String,
    pub api_key_input: String,
    pub show_api_key: bool,

    pub harness_max_steps: u32, // 120 | 300 | 0(无限)
    pub harness_parallel_ro: bool,
    pub harness_bridge_soul: bool,
    pub echo_sync_enabled: bool,
    pub echo_sync_initial: bool,
    pub mo_ledger_enabled: bool,
    pub mo_ledger_config_key: Option<String>,

    // 宿主专属工作区表单
    pub active_ws_host: String, // "antigravity" | "dsh" | "native"
    pub ws_drafts: BTreeMap<String, WorkspaceFormDraft>,
    pub show_deliver_test: bool,
    pub deliver_test_message: String,
    pub deliver_busy: bool,

    // 异步态与 UI 反馈
    pub saving_config: bool,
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
            custom_form_open: false,
            custom_form_id: String::new(),
            custom_form_name: String::new(),
            custom_form_protocol: "openai".into(),
            custom_form_base_url: String::new(),
            custom_form_model: String::new(),
            custom_form_api_key: String::new(),
            custom_form_models: Vec::new(),
            probed_models: Vec::new(),
        editing_custom_id: None,
        managed_models: Vec::new(),
        managed_model_input: String::new(),
        sync_modal_open: false,
        sync_models: Vec::new(),
        sync_state: 0,
        sync_error: None,
            probe_state: 0,
            probe_error: None,
            custom_form_error: None,
            pending_remove_provider: None,
            needs_provider_refresh: false,
            selected_provider: String::new(),
            protocol: "openai".to_string(),
            base_url: String::new(),
            model: String::new(),
            keyless: false,
            has_saved_key: false,
            saved_key_source: String::new(),
            api_key_input: String::new(),
            show_api_key: false,
            harness_max_steps: 120,
            harness_parallel_ro: true,
            harness_bridge_soul: true,
            echo_sync_enabled: true,
            echo_sync_initial: true,
            mo_ledger_enabled: true,
            mo_ledger_config_key: None,
            active_ws_host: "antigravity".to_string(),
            ws_drafts,
            show_deliver_test: false,
            deliver_test_message: String::new(),
            deliver_busy: false,
            saving_config: false,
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
        }
    }
}

impl SettingsPanelState {
    /// 取出用户在设置页双主题画廊中选中的新主题，供 `main.rs` 统一热切换与持久化落盘。
    pub fn take_pending_theme_change(&mut self) -> Option<ThemeId> {
        self.pending_theme_change.take()
    }

    pub fn ensure_loaded(&mut self, api: &ApiHub) {
        if !self.initialized {
            self.initialized = true;
            self.refresh_all(api);
        }
    }

    pub fn refresh_all(&mut self, api: &ApiHub) {
        api.fetch_config();
        api.fetch_llm_providers();
        api.fetch_llm_models(None);
        api.fetch_setup_status();
        api.fetch_pairing_status();
        api.fetch_federation_workspaces();
    }

    /// 消费 `ApiExtEvent` 更新设置与向导状态，返回可选 Toast `(消息, ok)`。
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) -> Option<(String, bool)> {
        match ev {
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
                // 安全红线：提交后立刻清空密码输入框并复位显隐
                self.api_key_input.clear();
                self.show_api_key = false;
                match res {
                    Ok(save) if save.ok => {
                        if !save.groups.is_empty() {
                            let view = ConfigViewResponse {
                                ok: true,
                                groups: save.groups.clone(),
                                stats: save.stats.clone(),
                                ..self.config_view.clone().unwrap_or_default()
                            };
                            self.hydrate_from_config_view(&view);
                            self.config_view = Some(view);
                        }
                        self.last_config_save = Some(save.clone());
                        let restart_hint = if !save.restart_required.is_empty() {
                            format!(" (含 {} 项需重启 Core 生效)", save.restart_required.len())
                        } else {
                            String::new()
                        };
                        Some((
                            format!(
                                "配置已原子落盘并读回一致，共变更 {} 项{restart_hint}",
                                save.changed.len()
                            ),
                            true,
                        ))
                    }
                    Ok(save) => {
                        self.last_config_save = Some(save.clone());
                        let first_err = save
                            .errors
                            .first()
                            .map(|e| format!("{}: {}", e.field, e.message))
                            .or_else(|| save.note.clone())
                            .unwrap_or_else(|| "配置校验未通过".to_string());
                        Some((format!("保存配置失败: {first_err}"), false))
                    }
                    Err(e) => Some((format!("保存配置失败: {e}"), false)),
                }
            }

            ApiExtEvent::ProbeModels(res) => {
                match res {
                    Ok(v) => {
                        let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                        // 同步模型弹窗开着 → 结果也喂它一份
                        if self.sync_modal_open {
                            if ok {
                                let mut ids: Vec<String> = v
                                    .get("models")
                                    .and_then(|x| x.as_array())
                                    .map(|arr| {
                                        arr.iter()
                                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                ids.truncate(300);
                                self.sync_models = ids;
                                self.sync_state = 2;
                                self.sync_error = None;
                            } else {
                                let msg = v
                                    .get("error")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("拉取失败")
                                    .to_string();
                                self.sync_error = Some(msg);
                                self.sync_state = 3;
                            }
                        }
                        if ok {
                            let mut ids: Vec<String> = v
                                .get("models")
                                .and_then(|x| x.as_array())
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                        .collect()
                                })
                                .unwrap_or_default();
                            ids.truncate(200);
                            self.probed_models = ids;
                            self.probe_state = 2;
                            self.probe_error = None;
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
                            self.probe_error = Some(format!("{msg}{hint}"));
                            self.probe_state = 3;
                        }
                        None
                    }
                    Err(e) => {
                        self.probe_error = Some(format!("探测请求失败：{e}"));
                        self.probe_state = 3;
                        None
                    }
                }
            }

            ApiExtEvent::CustomProviderSaved(res) => {
                match res {
                    Ok(v) => {
                        // 保存/删除成功后重新拉一遍供应商清单，新卡片立刻出现
                        self.custom_form_error = None;
                        self.needs_provider_refresh = true;
                        let removed = v.get("action").and_then(|a| a.as_str()) == Some("remove");
                        Some((
                            if removed {
                                "已删除自定义供应商".to_string()
                            } else {
                                "已保存自定义供应商".to_string()
                            },
                            true,
                        ))
                    }
                    Err(e) => {
                        self.custom_form_error = Some(format!("失败：{e}"));
                        Some((format!("自定义供应商操作失败：{e}"), false))
                    }
                }
            }

            ApiExtEvent::LlmProviders(res) => {
                if let Ok(list) = res {
                    self.providers = list.providers.clone();
                    if self.selected_provider.is_empty() {
                        if let Some(active) = &list.active_provider {
                            self.selected_provider = active.clone();
                        }
                    }
                    if self.model.is_empty() {
                        if let Some(m) = &list.active_model {
                            self.model = m.clone();
                        }
                    }
                }
                None
            }

            ApiExtEvent::LlmModels { provider: _, result } => {
                if let Ok(list) = result {
                    self.models = list.models.clone();
                }
                None
            }

            ApiExtEvent::SetupStatus(res) => {
                if let Ok(st) = res {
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
                            .unwrap_or_else(|| "当前无法生成配对码，请检查远程通道配置".to_string());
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
                            let heal = if d.healed { " (已自愈拉起新会话)" } else { "" };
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
                                Some((format!("方舟导出检出 {leaks} 项潜在凭据风险，请核查"), false))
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
                                    .unwrap_or_else(|| "灵魂方舟校验未通过，存在篡改或凭据异常".to_string()),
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
                                Some(("灵魂方舟演练预检通过（0 写入），可执行正式恢复".to_string(), true))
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

            _ => None,
        }
    }

    fn hydrate_from_config_view(&mut self, view: &ConfigViewResponse) {
        for group in &view.groups {
            for field in &group.fields {
                match field.key.as_str() {
                    "llm.protocol" => {
                        if let Some(s) = field.value.as_str() {
                            if !s.is_empty() {
                                self.protocol = s.to_string();
                            }
                        }
                    }
                    "llm.provider" => {
                        if let Some(s) = field.value.as_str() {
                            self.selected_provider = s.to_string();
                        }
                    }
                    "llm.baseUrl" => {
                        if let Some(s) = field.value.as_str() {
                            self.base_url = s.to_string();
                        }
                    }
                    "llm.model" => {
                        if let Some(s) = field.value.as_str() {
                            self.model = s.to_string();
                        }
                    }
                    "llm.apiKey" => {
                        self.has_saved_key = field.has_key.unwrap_or(false);
                        self.saved_key_source =
                            field.key_source.clone().unwrap_or_else(|| "none".to_string());
                    }
                    "harness.maxSteps" => {
                        if let Some(n) = field.value.as_u64() {
                            self.harness_max_steps = n as u32;
                        }
                    }
                    "harness.parallelReadOnlyTools" => {
                        if let Some(b) = field.value.as_bool() {
                            self.harness_parallel_ro = b;
                        }
                    }
                    "harness.bridgeSoulTools" => {
                        if let Some(b) = field.value.as_bool() {
                            self.harness_bridge_soul = b;
                        }
                    }
                    k if k.contains("ledger") && field.field_type == "bool" => {
                        self.mo_ledger_config_key = Some(k.to_string());
                        if let Some(b) = field.value.as_bool() {
                            self.mo_ledger_enabled = b;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn select_provider(&mut self, p: &LlmProviderInfo, api: &ApiHub) {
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
        api.fetch_llm_models(Some(p.id.clone()));
    }

    fn submit_core_config(&mut self, api: &ApiHub) {
        self.saving_config = true;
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
        // 安全红线：仅当用户明确输入新密钥且非免 Key 模式时提交，绝不回显或打印
        if !self.keyless && !self.api_key_input.trim().is_empty() {
            patch.insert("llm.apiKey".into(), json!(self.api_key_input.trim()));
        }
        patch.insert("harness.maxSteps".into(), json!(self.harness_max_steps));
        patch.insert(
            "harness.parallelReadOnlyTools".into(),
            json!(self.harness_parallel_ro),
        );
        patch.insert(
            "harness.bridgeSoulTools".into(),
            json!(self.harness_bridge_soul),
        );
        if let Some(ledger_key) = &self.mo_ledger_config_key {
            patch.insert(ledger_key.clone(), json!(self.mo_ledger_enabled));
        }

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
        if !self.keyless && !self.api_key_input.trim().is_empty() {
            llm.insert("apiKey".into(), json!(self.api_key_input.trim()));
        }
        json!({
            "llm": Value::Object(llm),
            "sync": { "enabled": self.echo_sync_enabled },
        })
    }
}

/// 渲染原生设置、5 大宿主一键接入与手机配对面板。
pub fn render_settings_panel(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    state.ensure_loaded(api);

    ScrollArea::vertical()
        .id_salt("settings_panel_main_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部高定标题栏 ─────────────────────────────────────────────
            render_settings_header(ui, api, state, elapsed);
            ui.add_space(10.0);

            // ── 3 子页暗玻璃分段切换器 ─────────────────────────────────────
            render_settings_subtabs(ui, api, state, elapsed);
            ui.add_space(12.0);

            // ── 复制成功内联提示条 ─────────────────────────────────────────
            if let Some((msg, until)) = &state.copied_hint {
                if elapsed < *until {
                    Frame::NONE
                        .fill(palette::mix_color(palette::BG_ELEVATED, palette::NEON_CYAN, 0.14, 232))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 160)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (ir, _) =
                                    ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                                paint_icon(
                                    ui.painter(),
                                    ir.center(),
                                    13.5,
                                    IconKind::Check,
                                    palette::NEON_CYAN,
                                    elapsed,
                                );
                                ui.label(
                                    RichText::new(msg.as_str())
                                        .size(12.0)
                                        .strong()
                                        .color(palette::STARLIGHT),
                                );
                            });
                        });
                    ui.add_space(8.0);
                }
            }

            // ── 子页内容 ───────────────────────────────────────────────────
            match state.sub_tab {
                SettingsSubTab::ModelAndCore => render_model_core_tab(ui, api, state, elapsed),
                SettingsSubTab::HostsAndWorkspaces => {
                    render_hosts_workspaces_tab(ui, api, state, harnesses, elapsed)
                }
                SettingsSubTab::MobilePairing => render_mobile_pairing_tab(ui, api, state, elapsed),
                SettingsSubTab::SoulArk => render_soul_ark_tab(ui, api, state, elapsed),
            }

            ui.add_space(18.0);
        });

    // 供应商清单有变动 → 重拉一次（放在渲染里，因为这里能拿到 api）
    if state.needs_provider_refresh {
        state.needs_provider_refresh = false;
        api.fetch_llm_providers();
    }

    // ── 自定义供应商：新增表单 / 删除确认（玻璃浮层）──
    if state.custom_form_open {
        custom_provider_form(ui.ctx(), api, state);
    }
    if state.pending_remove_provider.is_some() {
        confirm_remove_provider(ui.ctx(), api, state);
    }
    sync_model_modal(ui.ctx(), api, state);
}

/// 新增/编辑自定义供应商的表单浮层。
///
/// ★ 存到哪：走后端 POST /api/llm/custom-providers —— 它把条目写进 config.json 的
///   llm.providers 字典。后端的 listSelectableModels（llm/providers.mjs:334）本来就会
///   遍历这个字典，所以存完这条就自动出现在供应商卡片列表里，不需要额外注册。
fn custom_provider_form(ctx: &egui::Context, api: &ApiHub, state: &mut SettingsPanelState) {
    let mut open = true;
    let mut submit = false;
    let mut cancel = false;

    let frame = egui::Frame::NONE
        .fill(palette::BG_GLASS_STRONG)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLOW))
        .inner_margin(Margin::symmetric(18, 16));

    egui::Window::new("custom_provider_form")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(2), palette::NEON_CYAN);
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if state.editing_custom_id.is_some() {
                        "编辑自定义供应商"
                    } else {
                        "新增自定义供应商"
                    })
                    .size(15.0)
                    .strong()
                    .color(palette::STARLIGHT),
                );
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(if state.editing_custom_id.is_some() {
                    "改完点保存即可。API Key 留空表示沿用原来那把。"
                } else {
                    "保存后会作为一张新卡片出现在上面的供应商列表里，可随时删除。"
                })
                    .size(11.5)
                    .color(palette::TEXT_MUTED),
            );
            ui.add_space(12.0);

            let field = |ui: &mut egui::Ui, label: &str, hint: &str, buf: &mut String| {
                ui.label(RichText::new(label).size(11.5).color(palette::TEXT_SECONDARY));
                ui.add_space(3.0);
                egui::Frame::NONE
                    .fill(palette::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(buf)
                                .frame(false)
                                .hint_text(hint)
                                .desired_width(f32::INFINITY),
                        );
                    });
                ui.add_space(9.0);
            };

            if state.editing_custom_id.is_some() {
                // 编辑时 id 锁死：它是字典的 key，改了等于造一个新条目、旧的还留着
                ui.label(RichText::new("ID（编辑时不可改）").size(11.5).color(palette::TEXT_SECONDARY));
                ui.add_space(3.0);
                ui.label(
                    RichText::new(state.custom_form_id.as_str())
                        .size(12.5)
                        .color(palette::TEXT_MUTED),
                );
                ui.add_space(9.0);
            } else {
                field(ui, "ID（唯一标识，字母数字下划线）", "比如 my-relay", &mut state.custom_form_id);
            }
            field(ui, "显示名称", "比如 B 中转站", &mut state.custom_form_name);
            field(ui, "Base URL", "https://api.example.com/v1", &mut state.custom_form_base_url);

            // ── API Key（可留空：本机免 Key 端点不需要）──
            ui.label(
                RichText::new(if state.editing_custom_id.is_some() {
                    "API Key（留空 = 沿用已保存的那把）"
                } else {
                    "API Key（留空表示该端点免 Key）"
                })
                .size(11.5)
                .color(palette::TEXT_SECONDARY),
            );
            ui.add_space(3.0);
            egui::Frame::NONE
                .fill(palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.custom_form_api_key)
                            .frame(false)
                            .password(true)
                            .hint_text("sk-...")
                            .desired_width(f32::INFINITY),
                    );
                });
            ui.add_space(9.0);

            // ── 模型：可自动探测，也可手动加 ──
            ui.horizontal(|ui| {
                ui.label(RichText::new("模型（第一个为默认）").size(11.5).color(palette::TEXT_SECONDARY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if state.probe_state == 1 { "获取中..." } else { "获取可用模型" };
                    if action_pill_button(ui, None, label, palette::NEON_CYAN, state.probe_state != 1, 0.0).clicked() {
                        state.probe_state = 1;
                        state.probe_error = None;
                        let form_id = state.custom_form_id.trim().to_string();
                        let form_key = state.custom_form_api_key.trim().to_string();
                        api.probe_models(
                            state.custom_form_base_url.trim().to_string(),
                            form_key,
                            state.custom_form_protocol.clone(),
                            form_id,
                        );
                    }
                });
            });
            ui.add_space(4.0);

            match state.probe_state {
                2 => {
                    if state.probed_models.is_empty() {
                        ui.label(RichText::new("端点没返回任何模型，手动填吧。").size(11.0).color(palette::AMBER));
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("拉到 {} 个模型", state.probed_models.len()))
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
                            );
                            ui.add_space(8.0);
                            let all_selected = !state.probed_models.is_empty()
                                && state.probed_models.iter().all(|m| state.custom_form_models.contains(m));
                            let chip = if all_selected { "取消全选" } else { "全选" };
                            if mini_chip(ui, chip, false, palette::ICE_BLUE).clicked() {
                                if all_selected {
                                    state.custom_form_models.clear();
                                } else {
                                    state.custom_form_models = state.probed_models.clone();
                                }
                            }
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("probe_models_scroll")
                            .max_height(150.0)
                            .show(ui, |ui| {
                                for m in state.probed_models.clone() {
                                    let mut on = state.custom_form_models.contains(&m);
                                    let txt =
                                        RichText::new(m.as_str()).size(11.5).color(palette::STARLIGHT);
                                    if ui.checkbox(&mut on, txt).changed() {
                                        if on {
                                            if !state.custom_form_models.contains(&m) {
                                                state.custom_form_models.push(m.clone());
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
                    let msg = state.probe_error.clone().unwrap_or_else(|| "探测失败".into());
                    ui.label(RichText::new(msg).size(11.0).color(palette::AMBER));
                    ui.label(
                        RichText::new("没关系，下面手动填模型名就行。")
                            .size(10.5)
                            .color(palette::TEXT_MUTED),
                    );
                }
                _ => {}
            }

            ui.add_space(6.0);
            if !state.custom_form_models.is_empty() {
                let mut remove: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                    for (i, m) in state.custom_form_models.iter().enumerate() {
                        let is_default = i == 0;
                        let label = if is_default {
                            format!("{m} (默认)")
                        } else {
                            m.clone()
                        };
                        // 白底黑字：之前是浅底+青色字，对比度不够看不清
                        let txt = RichText::new(label).size(11.0).color(Color32::BLACK).strong();
                        let fill = if is_default {
                            Color32::WHITE
                        } else {
                            Color32::from_gray(0xE0)
                        };
                        let btn = egui::Button::new(txt).small().fill(fill);
                        if ui.add(btn).on_hover_text("点一下移除").clicked() {
                            remove = Some(i);
                        }
                    }
                });
                if let Some(i) = remove {
                    state.custom_form_models.remove(i);
                }
                ui.add_space(6.0);
            }

            ui.horizontal(|ui| {
                egui::Frame::NONE
                    .fill(palette::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.custom_form_model)
                                .frame(false)
                                .hint_text("手动填模型名，比如 deepseek-v4.1-flash")
                                .desired_width(240.0),
                        );
                    });
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    None,
                    "加",
                    palette::ICE_BLUE,
                    !state.custom_form_model.trim().is_empty(),
                    0.0,
                )
                .clicked()
                {
                    let m = state.custom_form_model.trim().to_string();
                    if !m.is_empty() && !state.custom_form_models.contains(&m) {
                        state.custom_form_models.push(m);
                    }
                    state.custom_form_model.clear();
                }
            });

            ui.label(RichText::new("接口协议").size(11.5).color(palette::TEXT_SECONDARY));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for p in ["openai", "anthropic", "gemini"] {
                    let active = state.custom_form_protocol == p;
                    if mini_chip(ui, p, active, palette::NEON_CYAN).clicked() {
                        state.custom_form_protocol = p.to_string();
                    }
                }
            });

            if let Some(err) = &state.custom_form_error {
                ui.add_space(8.0);
                ui.label(RichText::new(err.as_str()).size(11.5).color(palette::AMBER));
            }

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if action_pill_button(ui, None, "保存", palette::NEON_CYAN, true, 0.0).clicked() {
                    submit = true;
                }
                ui.add_space(8.0);
                if action_pill_button(ui, None, "取消", palette::TEXT_MUTED, false, 0.0).clicked() {
                    cancel = true;
                }
            });
        });

    if cancel || !open {
        state.custom_form_open = false;
        state.editing_custom_id = None;
        state.custom_form_error = None;
        return;
    }
    if submit {
        let id = state.custom_form_id.trim().to_string();
        let name = state.custom_form_name.trim().to_string();
        let base = state.custom_form_base_url.trim().to_string();
        let proto = state.custom_form_protocol.clone();
        let key = state.custom_form_api_key.trim().to_string();
        // 第一个模型就是默认模型；没有选任何模型时，用手动框里那个
        let mut models = state.custom_form_models.clone();
        let manual = state.custom_form_model.trim().to_string();
        if !manual.is_empty() && !models.contains(&manual) {
            models.push(manual);
        }
        let default_model = models.first().cloned().unwrap_or_default();

        let mut err: Option<String> = None;
        if id.len() < 2 {
            err = Some("ID 至少 2 个字符".into());
        } else if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            err = Some("ID 只能包含字母、数字、下划线、连字符".into());
        } else if name.is_empty() {
            err = Some("显示名称不能为空".into());
        } else if !base.starts_with("http://") && !base.starts_with("https://") {
            err = Some("Base URL 必须以 http:// 或 https:// 开头".into());
        } else if models.is_empty() {
            err = Some("至少给一个模型（可以点「获取可用模型」自动拉，也可以手动填）".into());
        }
        if let Some(e) = err {
            state.custom_form_error = Some(e);
        } else {
            api.save_custom_provider(id, name, proto, base, default_model, models, key);
            state.custom_form_open = false;
            state.editing_custom_id = None;
            state.custom_form_error = None;
            state.custom_form_id.clear();
            state.custom_form_name.clear();
            state.custom_form_base_url.clear();
            state.custom_form_model.clear();
            state.custom_form_api_key.clear();
            state.custom_form_models.clear();
            state.probed_models.clear();
            state.probe_state = 0;
            state.probe_error = None;
        }
    }
}

/// 删除自定义供应商的确认浮层（删除是写操作，必须先问一句）。
fn confirm_remove_provider(ctx: &egui::Context, api: &ApiHub, state: &mut SettingsPanelState) {
    let Some(id) = state.pending_remove_provider.clone() else {
        return;
    };
    let mut decision: Option<bool> = None;

    let frame = egui::Frame::NONE
        .fill(palette::BG_GLASS_STRONG)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLOW))
        .inner_margin(Margin::symmetric(18, 16));

    egui::Window::new("confirm_remove_provider")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_max_width(340.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(2), palette::AMBER);
                ui.add_space(6.0);
                ui.label(RichText::new("删除自定义供应商").size(15.0).strong().color(palette::STARLIGHT));
            });
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!("确定删掉「{}」？", id))
                    .size(12.5)
                    .color(palette::TEXT_PRIMARY),
            );
            ui.add_space(5.0);
            ui.label(
                RichText::new("会从 config.json 的 llm.providers 里移除这一条。当前会话若正用着它，模型不会立刻切换。")
                    .size(11.0)
                    .color(palette::TEXT_MUTED),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if action_pill_button(ui, None, "确认删除", palette::AMBER, true, 0.0).clicked() {
                    decision = Some(true);
                }
                ui.add_space(8.0);
                if action_pill_button(ui, None, "取消", palette::TEXT_MUTED, false, 0.0).clicked() {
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


/// 「同步模型」弹窗：把端点实际支持的模型列出来，点一个就填进 Model 输入框。
///
/// ★ 用途区别：这个不写配置，只是「看一眼端点到底有什么、顺手挑一个」。
///   真正要落盘的是下面那张表单里的 Model 字段（保存配置时一起写）。
fn sync_model_modal(ctx: &egui::Context, api: &ApiHub, state: &mut SettingsPanelState) {
    if !state.sync_modal_open {
        return;
    }
    let mut close = false;
    let mut save = false;
    let frame = egui::Frame::NONE
        .fill(palette::BG_GLASS_STRONG)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLOW))
        .inner_margin(Margin::symmetric(18, 16));

    egui::Window::new("sync_model_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .frame(frame)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(440.0);
            ui.set_max_width(560.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(2), palette::NEON_CYAN);
                ui.add_space(6.0);
                ui.label(
                    RichText::new("管理快捷模型")
                        .size(15.0)
                        .strong()
                        .color(palette::STARLIGHT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("关闭").size(11.5).color(Color32::BLACK),
                            )
                            .small()
                            .fill(Color32::from_gray(0xE0)),
                        )
                        .clicked()
                    {
                        close = true;
                    }
                    ui.add_space(6.0);
                    if action_pill_button(ui, None, "保存", palette::NEON_CYAN, true, 0.0)
                        .on_hover_text("把这份清单存进这个供应商")
                        .clicked()
                    {
                        save = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "给「{}」增删模型。保存后外面那排快捷芯片会跟着变；选哪个仍然在外面点。",
                    if state.selected_provider.is_empty() {
                        "(未选中供应商)"
                    } else {
                        state.selected_provider.as_str()
                    }
                ))
                .size(11.0)
                .color(palette::TEXT_MUTED),
            );
            ui.add_space(10.0);

            // ── 已选（当前清单）──
            ui.label(
                RichText::new(format!("当前清单 · {} 个", state.managed_models.len()))
                    .size(11.5)
                    .color(palette::TEXT_SECONDARY),
            );
            ui.add_space(4.0);
            if state.managed_models.is_empty() {
                ui.label(
                    RichText::new("还没有模型。下面从端点拉取，或者手动加。")
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                );
            } else {
                let mut remove: Option<usize> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                    for (i, m) in state.managed_models.iter().enumerate() {
                        let is_default = i == 0;
                        let label = if is_default {
                            format!("{m} (默认)")
                        } else {
                            m.clone()
                        };
                        let txt = RichText::new(label).size(11.0).color(Color32::BLACK).strong();
                        let fill = if is_default {
                            Color32::WHITE
                        } else {
                            Color32::from_gray(0xE0)
                        };
                        if ui
                            .add(egui::Button::new(txt).small().fill(fill))
                            .on_hover_text("点一下移除")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    }
                });
                if let Some(i) = remove {
                    state.managed_models.remove(i);
                }
            }

            ui.add_space(10.0);

            // ── 从端点拉取 ──
            ui.horizontal(|ui| {
                ui.label(RichText::new("端点可用").size(11.5).color(palette::TEXT_SECONDARY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if state.sync_state == 1 { "拉取中..." } else { "刷新" };
                    if action_pill_button(
                        ui,
                        None,
                        label,
                        palette::ICE_BLUE,
                        state.sync_state != 1,
                        0.0,
                    )
                    .on_hover_text("重新问端点要一次模型清单")
                    .clicked()
                    {
                        state.sync_state = 1;
                        state.sync_error = None;
                        let cur_provider = state.selected_provider.clone();
                        api.probe_models(
                            state.base_url.trim().to_string(),
                            String::new(),
                            state.protocol.clone(),
                            cur_provider,
                        );
                    }
                });
            });
            ui.add_space(4.0);

            match state.sync_state {
                1 => {
                    ui.label(
                        RichText::new("正在问端点要模型清单…")
                            .size(11.5)
                            .color(palette::TEXT_SECONDARY),
                    );
                }
                2 => {
                    if state.sync_models.is_empty() {
                        ui.label(
                            RichText::new("端点没返回模型。手动加吧。")
                                .size(11.0)
                                .color(palette::AMBER),
                        );
                    } else {
                        let all_in = state
                            .sync_models
                            .iter()
                            .all(|m| state.managed_models.contains(m));
                        ui.horizontal(|ui| {
                            if mini_chip(
                                ui,
                                if all_in { "全部移除" } else { "全部加入" },
                                false,
                                palette::ICE_BLUE,
                            )
                            .clicked()
                            {
                                if all_in {
                                    let set: Vec<String> = state.sync_models.clone();
                                    state.managed_models.retain(|m| !set.contains(m));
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
                        egui::ScrollArea::vertical()
                            .id_salt("managed_models_scroll")
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for m in state.sync_models.clone() {
                                    let mut on = state.managed_models.contains(&m);
                                    let txt =
                                        RichText::new(m.as_str()).size(11.5).color(palette::STARLIGHT);
                                    if ui.checkbox(&mut on, txt).changed() {
                                        if on {
                                            if !state.managed_models.contains(&m) {
                                                state.managed_models.push(m.clone());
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
                    let msg = state.sync_error.clone().unwrap_or_else(|| "拉取失败".into());
                    ui.label(RichText::new(msg).size(11.0).color(palette::AMBER));
                }
                _ => {}
            }

            ui.add_space(8.0);
            // ── 手动加 ──
            ui.horizontal(|ui| {
                egui::Frame::NONE
                    .fill(palette::BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.managed_model_input)
                                .frame(false)
                                .hint_text("手动加模型名")
                                .desired_width(240.0),
                        );
                    });
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    None,
                    "加",
                    palette::ICE_BLUE,
                    !state.managed_model_input.trim().is_empty(),
                    0.0,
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
        let provider = state.selected_provider.clone();
        if !provider.is_empty() {
            api.save_provider_models(provider, state.managed_models.clone());
        }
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
) {
    let tp = active_palette();
    let w = ui.available_width().max(320.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
    paint_glass_panel(
        ui.painter(),
        rect,
        14.0,
        tp.bg_glass_strong,
        tp.accent_secondary,
        true,
    );

    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(16.0, 10.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let (ic_r, _) = inner.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
    paint_icon(
        inner.painter(),
        ic_r.center(),
        25.0,
        IconKind::Layers,
        tp.accent_secondary,
        elapsed,
    );
    inner.add_space(6.0);
    inner.vertical(|ui| {
        ui.label(
            RichText::new("系统设置、双世界主题与灵魂方舟")
                .size(16.5)
                .strong()
                .color(tp.text_primary),
        );
        ui.label(
            RichText::new("双世界沉浸视觉画廊、模型零明文凭据配置、5 大平台宿主接入、手机配对与 Soul Ark 迁徙中心")
                .size(11.5)
                .color(tp.text_secondary),
        );
    });

    inner.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if action_pill_button(
            ui,
            Some(IconKind::Sparkles),
            "打开首启 3 步向导",
            palette::NEON_CYAN,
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
            "刷新配置",
            palette::ICE_BLUE,
            false,
            elapsed,
        )
        .clicked()
        {
            state.refresh_all(api);
        }
    });
}

fn render_settings_subtabs(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let w = ui.available_width().max(320.0);
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(7, 5))
        .show(ui, |ui| {
            ui.set_min_width((w - 14.0).max(200.0));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                for tab in SettingsSubTab::ALL {
                    let active = state.sub_tab == tab;
                    if nav_pill_button(
                        ui,
                        tab.icon(),
                        tab.label_zh(),
                        active,
                        tab.accent(),
                        elapsed,
                    )
                    .clicked()
                    {
                        state.sub_tab = tab;
                        match tab {
                            SettingsSubTab::ModelAndCore => {
                                api.fetch_config();
                                api.fetch_llm_providers();
                            }
                            SettingsSubTab::HostsAndWorkspaces => {
                                api.fetch_harnesses();
                                api.fetch_federation_workspaces();
                            }
                            SettingsSubTab::MobilePairing => {
                                api.fetch_pairing_status();
                            }
                            SettingsSubTab::SoulArk => {}
                        }
                    }
                }
            });
        });
    paint_pill_tray_into_slot(
        ui.painter(),
        slot,
        inner.response.rect,
        13.0,
        state.sub_tab.accent(),
    );
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 1：双世界主题画廊 + 模型与核心配置
// ═════════════════════════════════════════════════════════════════════════════

fn render_model_core_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    // ── 0. 双世界沉浸主题视觉画廊切换卡 ─────────────────────────────────────
    render_dual_theme_gallery_section(ui, state, elapsed);
    ui.add_space(12.0);

    // ── 1. 供应商快速选择网格 ───────────────────────────────────────────────
    glass_section_box(ui, palette::ICE_BLUE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("模型供应商快速选型 (支持 13+ 主流云端与本地免 Key 模型)")
                    .size(14.5)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.label(
                RichText::new(format!("已载入 {} 家", state.providers.len()))
                    .size(11.0)
                    .color(palette::TEXT_MUTED),
            );
        });
        ui.add_space(8.0);

        if state.providers.is_empty() {
            ui.label(
                RichText::new("正在从 Core 拉取供应商清单，或可直接于下方手动填写 Base URL 与 Model。")
                    .size(12.0)
                    .color(palette::TEXT_MUTED),
            );
        } else {
            let mut providers_snapshot = state.providers.clone();
            // 内置排前面，自定义全部排最后；自定义之间按首次创建时间早的在前。
            // ★ 判据用 preset（后端 listProviders 确实返回它）。上一版用的 custom ——
            //   那个字段只有 listSelectableModels 给，listProviders 没有，
            //   结果恒为 false、排序等于没排，自定义还是紧跟在 DeepSeek官方 后面。
            providers_snapshot.sort_by(|a, b| {
                let (ac, bc) = (!a.preset, !b.preset);
                if ac != bc {
                    return ac.cmp(&bc);
                }
                if ac && bc {
                    return a.created_at.cmp(&b.created_at);
                }
                std::cmp::Ordering::Equal
            });
            let avail_w = ui.available_width().max(300.0);
            let cols = ((avail_w / 188.0).floor() as usize).clamp(2, 5);
            let gap = 7.0_f32;
            let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(140.0);

            for chunk in providers_snapshot.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for p in chunk {
                        let selected = state.selected_provider == p.id;
                        let card_resp = render_provider_card(ui, p, selected, card_w);
                        // 自定义供应商：右上角叠一个删除叉（内置预设不显示）
                        // 只有真正自定义的才显示删除叉 —— 用后端 preset 标志判断，
                        // 不再依赖前端硬编码 id 表（之前把阿里百炼的 dashscope 漏了，导致它长了删除叉）
                        let is_custom = !p.preset;
                        if is_custom {
                            let del_rect = Rect::from_center_size(
                                pos2(card_resp.rect.right() - 13.0, card_resp.rect.top() + 13.0),
                                vec2(20.0, 18.0),
                            );
                            let del =
                                ui.interact(del_rect, card_resp.id.with("prov_del"), Sense::click());
                            let dc = del_rect.center();
                            ui.painter().circle_filled(
                                dc,
                                7.0,
                                if del.hovered() {
                                    palette::AMBER
                                } else {
                                    palette::with_alpha(palette::BG_DEEP, 200)
                                },
                            );
                            ui.painter().text(
                                dc,
                                Align2::CENTER_CENTER,
                                "x",
                                FontId::proportional(9.5),
                                palette::STARLIGHT,
                            );
                            if del.on_hover_text("删除这个自定义供应商").clicked() {
                                state.pending_remove_provider = Some(p.id.clone());
                            }
                        }
                        // 双击自定义卡片 = 编辑（和新增同一个表单，只是预填了现值）
                        if card_resp.double_clicked() && !p.preset {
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
                });
                ui.add_space(7.0);
            }

            // 末尾：「+ 新增自定义供应商」
            ui.add_space(2.0);
            let add_w = card_w.min(avail_w);
            let (add_rect, add_resp) = ui.allocate_exact_size(vec2(add_w, 44.0), Sense::click());
            let ah = ui
                .ctx()
                .animate_bool_with_time(add_resp.id.with("prov_add_hov"), add_resp.hovered(), 0.14);
            if ui.is_rect_visible(add_rect) {
                let p = ui.painter();
                p.rect_filled(
                    add_rect,
                    CornerRadius::same(12),
                    palette::mix_color(
                        palette::BG_CARD,
                        palette::BG_GLASS_HOVER,
                        ah,
                        (170.0 + 40.0 * ah) as u8,
                    ),
                );
                p.rect_stroke(
                    add_rect,
                    CornerRadius::same(12),
                    Stroke::new(
                        1.0_f32,
                        palette::mix_color(
                            palette::BORDER_GLASS,
                            palette::NEON_CYAN,
                            0.25 + 0.6 * ah,
                            (140.0 + 70.0 * ah) as u8,
                        ),
                    ),
                    StrokeKind::Inside,
                );
                p.text(
                    add_rect.center(),
                    Align2::CENTER_CENTER,
                    "+ 新增自定义供应商",
                    FontId::proportional(12.5),
                    if add_resp.hovered() {
                        palette::STARLIGHT
                    } else {
                        palette::TEXT_SECONDARY
                    },
                );
            }
            if add_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if add_resp.clicked() {
                state.custom_form_open = true;
                state.custom_form_error = None;
                // 新建：清空编辑态和表单残留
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
        }
    });

    ui.add_space(12.0);

    // ── 2. 连接参数与零明文 API Key 配置 ────────────────────────────────────
    glass_section_box(ui, palette::NEON_CYAN, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("模型端点与安全凭据")
                    .size(14.5)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            // 右上角两个动作：
            //   同步模型 —— 拿当前 Base URL + Key 去问端点实际支持哪些模型
            //   刷新     —— 只重拉这一块要用的数据（配置 / 供应商 / 模型清单），
            //               不碰页面其它区域，也不重启任何东西
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(ui, None, "刷新", palette::TEXT_MUTED, true, elapsed)
                    .on_hover_text("只刷新这一块（配置 / 供应商 / 模型清单）")
                    .clicked()
                {
                    api.fetch_config();
                    api.fetch_llm_providers();
                    api.fetch_llm_models(Some(state.selected_provider.clone()));
                }
                ui.add_space(6.0);
                if action_pill_button(ui, None, "同步模型", palette::NEON_CYAN, true, elapsed)
                    .on_hover_text("从当前端点拉取可用模型，点一个就填进 Model")
                    .clicked()
                {
                    state.sync_modal_open = true;
                    state.sync_state = 1;
                    state.sync_error = None;
                    let cur_provider = state.selected_provider.clone();
                    // 打开时先把当前供应商的模型灌进来，用户在这份基础上增删
                    state.managed_models = state
                        .providers
                        .iter()
                        .find(|p| p.id == cur_provider)
                        .map(|p| p.models.clone())
                        .unwrap_or_default();
                    state.managed_model_input.clear();
                    api.probe_models(
                        state.base_url.trim().to_string(),
                        String::new(),
                        state.protocol.clone(),
                        cur_provider,
                    );
                }
            });
            if state.has_saved_key {
                status_beacon(
                    ui,
                    &format!("凭据已配置 ({})", state.saved_key_source),
                    palette::NEON_CYAN,
                    false,
                    elapsed,
                );
            } else if state.keyless {
                status_beacon(ui, "本地免 Key 模式", palette::AURORA_TEAL, false, elapsed);
            } else {
                status_beacon(ui, "尚未配置 API Key", palette::AMBER, false, elapsed);
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("接口协议:")
                    .size(11.5)
                    .color(palette::TEXT_SECONDARY),
            );
            for pr in ["openai", "anthropic", "gemini"] {
                if mini_chip(ui, pr, state.protocol.eq_ignore_ascii_case(pr), palette::ICE_BLUE)
                    .clicked()
                {
                    state.protocol = pr.to_string();
                }
            }
            ui.add_space(10.0);
            toggle_pill_switch(
                ui,
                &mut state.keyless,
                "本地免 Key 模型 (Ollama / LM Studio)",
                palette::AURORA_TEAL,
            );
        });

        ui.add_space(8.0);
        ui.columns(2, |cols| {
            labeled_input_box(
                &mut cols[0],
                "Base URL (接口基础地址)",
                &mut state.base_url,
                "例如 https://api.deepseek.com 或 http://127.0.0.1:11434/v1",
                false,
            );
            labeled_input_box(
                &mut cols[1],
                "Model (模型标识)",
                &mut state.model,
                "例如 deepseek-chat / claude-sonnet-4 / qwen2.5",
                false,
            );
        });

        // 从所选供应商或 /api/llm/models 提供一键点选模型芯片
        let suggested_models = collect_model_suggestions(state);
        if !suggested_models.is_empty() {
            ui.add_space(7.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("快捷模型点选:")
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                );
                for m in suggested_models.iter().take(12) {
                    if mini_chip(ui, m, state.model == *m, palette::NEON_CYAN).clicked() {
                        state.model = m.clone();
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
                    palette::AMBER,
                    elapsed,
                );
                ui.label(
                    RichText::new("API Key (留空保留当前已存密钥，仅填写新密钥时才提交覆盖)")
                        .size(11.5)
                        .color(palette::TEXT_SECONDARY),
                );
                if mini_chip(
                    ui,
                    if state.show_api_key { "隐藏明文" } else { "临时显隐" },
                    state.show_api_key,
                    palette::AMBER,
                )
                .clicked()
                {
                    state.show_api_key = !state.show_api_key;
                }
            });
            ui.add_space(4.0);
            Frame::NONE
                .fill(palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.api_key_input)
                            .frame(false)
                            .password(!state.show_api_key)
                            .hint_text(if state.has_saved_key {
                                "已安全保存 (留空不修改；输入新密钥以替换)"
                            } else {
                                "输入新 API Key (不落日志、保存后立即清空前端缓存)"
                            })
                            .desired_width(f32::INFINITY),
                    );
                });
        }
    });

    ui.add_space(12.0);

    // ── 3. 核心运行参数 ─────────────────────────────────────────────────────
    glass_section_box(ui, palette::VIOLET, |ui| {
        ui.label(
            RichText::new("核心运行参数与引擎开关")
                .size(14.5)
                .strong()
                .color(palette::STARLIGHT),
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("内置 Harness 默认步数上限:")
                    .size(12.0)
                    .color(palette::TEXT_SECONDARY),
            );
            for (val, label) in [(120_u32, "120 步"), (300_u32, "300 步"), (0_u32, "无限续航")] {
                let acc = if val == 0 {
                    palette::NEON_CYAN
                } else {
                    palette::ICE_BLUE
                };
                if mini_chip(ui, label, state.harness_max_steps == val, acc).clicked() {
                    state.harness_max_steps = val;
                }
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.echo_sync_enabled,
                "ECHO 增量同步开关",
                palette::AURORA_TEAL,
            );
            toggle_pill_switch(
                ui,
                &mut state.mo_ledger_enabled,
                "SQLite 《墨》主动记忆开关",
                palette::NEON_CYAN,
            );
            toggle_pill_switch(
                ui,
                &mut state.harness_parallel_ro,
                "只读工具并发批处理",
                palette::ICE_BLUE,
            );
            toggle_pill_switch(
                ui,
                &mut state.harness_bridge_soul,
                "桥接全部灵魂工具",
                palette::VIOLET,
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
                palette::NEON_CYAN,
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
                palette::VIOLET,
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

        // 上次保存读回校验回执
        if let Some(save) = &state.last_config_save {
            ui.add_space(8.0);
            let col = if save.ok {
                palette::NEON_CYAN
            } else {
                palette::SOFT_RED
            };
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
            let note = if save.ok {
                format!("上次原子写入成功 (变更 {} 项){rb}", save.changed.len())
            } else {
                save.errors
                    .first()
                    .map(|e| format!("校验失败 [{}]: {}", e.field, e.message))
                    .unwrap_or_else(|| "配置未写入磁盘".to_string())
            };
            ui.label(RichText::new(note).size(11.5).color(col));
        }
    });
}

/// 内置供应商 id —— 不在这张表里的就是用户自定义的（决定显不显示删除按钮）。
const BUILTIN_PROVIDER_IDS: &[&str] = &[
    "deepseek-official",
    "deepseek-anthropic",
    "openai",
    "anthropic",
    "gemini",
    "openrouter",
    "siliconflow",
    "zhipu",
    "qwen",
    "moonshot",
    "ollama",
    "lmstudio",
    "vllm",
];

fn render_provider_card(
    ui: &mut Ui,
    p: &LlmProviderInfo,
    selected: bool,
    width: f32,
) -> egui::Response {
    let h = 72.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("prov_hov"), resp.hovered(), 0.14);
    let sel = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("prov_sel"), selected, 0.18);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cr = CornerRadius::same(12);
        let accent = if p.keyless {
            palette::AURORA_TEAL
        } else if p.active || selected {
            palette::NEON_CYAN
        } else {
            palette::ICE_BLUE
        };

        // 选中或悬停外围极光微晕
        let glow_k = sel.max(hov * 0.55);
        if glow_k > 0.02 {
            painter.rect_filled(
                rect.expand(1.8),
                CornerRadius::same(14),
                palette::with_alpha(accent, (26.0 * glow_k) as u8),
            );
        }

        let fill = if sel > 0.04 {
            palette::mix_color(palette::BG_GLASS_ACTIVE, accent, 0.18 * sel + 0.05 * hov, 236)
        } else {
            palette::mix_color(
                palette::BG_CARD,
                palette::BG_GLASS_HOVER,
                hov,
                (204.0 + 28.0 * hov) as u8,
            )
        };
        let bd = if sel > 0.04 {
            palette::with_alpha(accent, (145.0 + 85.0 * sel) as u8)
        } else {
            palette::mix_color(
                palette::BORDER_GLASS,
                accent,
                0.22 + 0.58 * hov,
                (128.0 + 70.0 * hov) as u8,
            )
        };
        painter.rect_filled(rect, cr, fill);
        painter.rect_stroke(rect, cr, Stroke::new(1.0 + 0.25 * sel, bd), StrokeKind::Inside);

        // 顶部渐隐极光高光线 + 左侧选中指示光柱
        if sel > 0.04 || hov > 0.08 {
            let rim_a = ((45.0 * hov).max(125.0 * sel)) as u8;
            paint_fading_hairline(
                painter,
                rect.left() + 12.0,
                rect.right() - 12.0,
                rect.top() + 1.1,
                1.1,
                palette::mix_color(palette::STARLIGHT, accent, 0.45, rim_a),
            );
        }
        if sel > 0.04 {
            let bar = Rect::from_center_size(
                pos2(rect.left() + 3.5, rect.center().y),
                vec2(2.8, (rect.height() - 22.0) * sel),
            );
            painter.rect_filled(
                bar.expand2(vec2(1.4, 1.2)),
                CornerRadius::same(3),
                palette::with_alpha(accent, (64.0 * sel) as u8),
            );
            painter.rect_filled(bar, CornerRadius::same(2), accent);
        }

        let name = if p.name.is_empty() {
            p.id.as_str()
        } else {
            p.name.as_str()
        };
        painter.text(
            pos2(rect.left() + 13.0, rect.top() + 13.0),
            Align2::LEFT_TOP,
            truncate_chars(name, 16),
            FontId::proportional(13.0),
            palette::mix_color(
                palette::TEXT_PRIMARY,
                palette::STARLIGHT,
                (sel + hov * 0.6).clamp(0.0, 1.0),
                255,
            ),
        );

        let tag = if p.active {
            ("使用中", palette::NEON_CYAN)
        } else if p.keyless {
            ("免 Key", palette::AURORA_TEAL)
        } else if p.configured {
            ("已配", palette::ICE_BLUE)
        } else {
            (p.protocol.as_str(), palette::TEXT_MUTED)
        };
        let tag_galley =
            painter.layout_no_wrap(tag.0.to_string(), FontId::proportional(9.8), tag.1);
        let tw = tag_galley.size().x + 10.0;
        let th = 16.5_f32;
        let trect = Rect::from_min_size(
            pos2(rect.right() - tw - 10.0, rect.top() + 11.0),
            vec2(tw, th),
        );
        painter.rect_filled(
            trect,
            CornerRadius::same(8),
            palette::mix_color(palette::BG_INPUT, tag.1, 0.16, 215),
        );
        painter.rect_stroke(
            trect,
            CornerRadius::same(8),
            Stroke::new(0.8_f32, palette::with_alpha(tag.1, 118)),
            StrokeKind::Inside,
        );
        painter.galley(
            pos2(
                trect.center().x - tag_galley.size().x * 0.5,
                trect.center().y - tag_galley.size().y * 0.5,
            ),
            tag_galley,
            tag.1,
        );

        let sub = if p.default_model.is_empty() {
            p.protocol.as_str()
        } else {
            p.default_model.as_str()
        };
        painter.text(
            pos2(rect.left() + 13.0, rect.bottom() - 12.0),
            Align2::LEFT_BOTTOM,
            truncate_chars(sub, 20),
            FontId::monospace(10.5),
            palette::TEXT_MUTED,
        );
    }
    resp
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 2：5 大平台宿主接入 & 专属通信工作区
// ═════════════════════════════════════════════════════════════════════════════

const FIVE_HOSTS_SPEC: [(&str, &str, &str); 5] = [
    ("dsh", "DSH Desktop", "原生控制通道 + MCP + Turbo 加速"),
    ("antigravity", "Antigravity", "IDE Agent 原生 MCP + 专属工作区直投"),
    ("claude-code", "Claude Code", "CLI MCP 记忆接入与联邦信箱协作"),
    ("codex", "OpenAI Codex CLI", "CLI MCP 工具桥接与图记忆检索"),
    ("zcode", "ZCode", "多平台 MCP 协议与跨会话联邦协作"),
];

fn render_hosts_workspaces_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    // ── 1. 五大平台宿主高定三态卡片网格 ─────────────────────────────────────
    glass_section_box(ui, palette::NEON_CYAN, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("5 大平台宿主接入矩阵 (严格三态分离)")
                    .size(14.5)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            if let Some(hr) = harnesses {
                mini_badge(
                    ui,
                    &format!("已接入 {} / 已安装 {}", hr.connected_count, hr.installed_count),
                    palette::NEON_CYAN,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重新探测宿主",
                    palette::ICE_BLUE,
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
                        HostLinkState::Connected => (palette::NEON_CYAN, "已接入控制通道"),
                        HostLinkState::InstalledOnly => (palette::AMBER, "本机已安装·待接入"),
                        HostLinkState::NotInstalled => (palette::TEXT_MUTED, "未检测到安装"),
                    };
                    let (rect, _) = ui.allocate_exact_size(vec2(card_w, 140.0), Sense::hover());
                    paint_glass_panel(
                        ui.painter(),
                        rect,
                        13.0,
                        palette::mix_color(palette::BG_CARD, state_col, 0.06, 232),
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
                            if *link_state == HostLinkState::NotInstalled { 22 } else { 52 },
                        ),
                    );
                    ui.painter().rect_filled(
                        bar,
                        CornerRadius::same(2),
                        palette::with_alpha(
                            state_col,
                            if *link_state == HostLinkState::NotInstalled { 96 } else { 225 },
                        ),
                    );

                    let mut c_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(16.0, 14.0)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    c_ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(*display_name)
                                .size(14.0)
                                .strong()
                                .color(palette::STARLIGHT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            mini_badge(ui, state_txt, state_col);
                        });
                    });
                    c_ui.add_space(6.0);
                    c_ui.label(
                        RichText::new(*desc)
                            .size(11.2)
                            .color(palette::TEXT_SECONDARY),
                    );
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
                            palette::NEON_CYAN
                        } else {
                            palette::ICE_BLUE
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
    glass_section_box(ui, palette::ICE_BLUE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("宿主专属通信工作区配置")
                    .size(14.5)
                    .strong()
                    .color(palette::STARLIGHT),
            );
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
                        palette::NEON_CYAN
                    } else {
                        palette::ICE_BLUE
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
                    palette::ICE_BLUE,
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
            .size(11.5)
            .color(palette::TEXT_SECONDARY),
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
                    if hw.online { "宿主在线" } else { "宿主离线 (支持信箱兜底)" },
                    if hw.online {
                        palette::NEON_CYAN
                    } else {
                        palette::TEXT_MUTED
                    },
                    hw.online,
                    elapsed,
                );
                if let Some(live_sid) = hw.live_session_id.as_deref().filter(|s| !s.is_empty()) {
                    mini_badge(ui, &format!("当前活跃会话: {live_sid}"), palette::ICE_BLUE);
                }
            });
        }

        ui.add_space(9.0);
        let host_key = state.active_ws_host.clone();
        let draft = state.ws_drafts.entry(host_key.clone()).or_insert_with(|| {
            WorkspaceFormDraft {
                auto_heal: true,
                ..Default::default()
            }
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
            palette::NEON_CYAN,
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
                palette::NEON_CYAN,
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
                palette::VIOLET,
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
                .fill(palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "向宿主 {} 发送定向协作消息 (触发真实路由与自愈拉起验证)",
                            state.active_ws_host
                        ))
                        .size(11.5)
                        .color(palette::TEXT_SECONDARY),
                    );
                    ui.add_space(5.0);
                    Frame::NONE
                        .fill(palette::BG_CARD)
                        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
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
                        palette::VIOLET,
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
                            palette::NEON_CYAN
                        } else {
                            palette::AMBER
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
                        ui.label(RichText::new(txt).size(11.5).color(col));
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
                    .size(11.0)
                    .color(palette::TEXT_MUTED),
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
                        .size(11.0)
                        .monospace()
                        .color(palette::TEXT_SECONDARY),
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
    let ps = state.pairing_status.as_ref();
    let is_running = ps.map(|s| s.enabled && s.started).unwrap_or(false);
    let reason = ps.and_then(|s| s.reason.as_deref()).unwrap_or("");
    let accent = if is_running {
        palette::NEON_CYAN
    } else {
        palette::AMBER
    };

    // ── 1. 远程通道运行态横幅 ──────────────────────────────────────────────
    glass_section_box(ui, accent, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("手机远程配对通道运行态")
                    .size(14.5)
                    .strong()
                    .color(palette::STARLIGHT),
            );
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
                    palette::ICE_BLUE,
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
            ui.label(RichText::new(guide).size(12.0).color(palette::AMBER));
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
                .size(12.0)
                .color(palette::TEXT_PRIMARY),
            );
            if !s.urls.is_empty() {
                ui.add_space(6.0);
                for url in &s.urls {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(url.as_str())
                                .size(12.0)
                                .monospace()
                                .color(palette::ICE_BLUE),
                        );
                        if mini_chip(ui, "复制地址", false, palette::ICE_BLUE).clicked() {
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
    glass_section_box(ui, palette::VIOLET, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.5,
                IconKind::Lock,
                palette::VIOLET,
                elapsed,
            );
            ui.label(
                RichText::new("一次性 6 位手机配对码")
                    .size(15.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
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
            palette::NEON_CYAN
        } else {
            palette::VIOLET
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
                                palette::NEON_CYAN,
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
                                    palette::with_alpha(palette::NEON_CYAN, 185)
                                } else {
                                    palette::with_alpha(palette::TEXT_MUTED, 110)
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
                                    palette::with_alpha(
                                        tile_accent,
                                        (16.0 + 12.0 * breath) as u8,
                                    ),
                                );
                            }
                            let tile_fill = if has_code {
                                palette::mix_color(palette::BG_ELEVATED, tile_accent, 0.11, 240)
                            } else {
                                palette::with_alpha(palette::BG_CARD, 215)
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
                                    palette::STARLIGHT
                                } else {
                                    palette::TEXT_MUTED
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
                    ui.label(RichText::new(sub).size(11.5).color(palette::TEXT_SECONDARY));
                });
            });
        paint_glass_panel_into_slot(
            ui.painter(),
            chamber_slot,
            chamber_inner.response.rect,
            15.0,
            palette::mix_color(palette::BG_INPUT, tile_accent, 0.045, 232),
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
                palette::NEON_CYAN,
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
                    palette::NEON_CYAN
                } else {
                    palette::ICE_BLUE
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
    glass_section_box(ui, palette::ICE_BLUE, |ui| {
        let devices = ps.map(|s| s.devices.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("已配对手机设备 ({})", devices.len()))
                    .size(14.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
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
                        palette::SOFT_RED,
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
                    .size(12.0)
                    .color(palette::TEXT_MUTED),
            );
        } else {
            let mut revoke_id: Option<String> = None;
            for dev in &devices {
                Frame::NONE
                    .fill(palette::with_alpha(palette::BG_CARD, 210))
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(if dev.label.is_empty() {
                                        dev.id.as_str()
                                    } else {
                                        dev.label.as_str()
                                    })
                                    .size(13.0)
                                    .strong()
                                    .color(palette::STARLIGHT),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "ID: {}  |  配对: {}  |  最后活跃: {}",
                                        dev.id,
                                        dev.created_at.as_deref().unwrap_or("--"),
                                        dev.last_seen_at.as_deref().unwrap_or("--")
                                    ))
                                    .size(11.0)
                                    .monospace()
                                    .color(palette::TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Close),
                                    "吊销",
                                    palette::SOFT_RED,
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
    if !state.wizard_open {
        return;
    }

    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("agentsoul_setup_wizard_overlay"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            // 深空柔暗遮罩 + 背景居中双色极光径向大晕（让引导卡片如浮于宇宙观测穹顶中央）
            let _backdrop = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0x04, 0x06, 0x0E, 0xCE),
            );
            let modal_w = (screen.width() * 0.72).clamp(540.0, 748.0);
            let modal_h = (screen.height() * 0.78).clamp(450.0, 610.0);
            let modal_rect = Rect::from_center_size(screen.center(), vec2(modal_w, modal_h));
            let wiz_breath = 0.5 + 0.5 * (elapsed * 1.4).sin();
            paint_radial_glow(
                ui.painter(),
                modal_rect.center() + vec2(-modal_w * 0.22, -modal_h * 0.24),
                modal_w * 0.52,
                palette::NEON_CYAN,
                (16.0 + 10.0 * wiz_breath) as u8,
            );
            paint_radial_glow(
                ui.painter(),
                modal_rect.center() + vec2(modal_w * 0.24, modal_h * 0.22),
                modal_w * 0.48,
                palette::VIOLET,
                (14.0 + 9.0 * (1.0 - wiz_breath)) as u8,
            );

            paint_glass_panel(
                ui.painter(),
                modal_rect,
                20.0,
                palette::BG_GLASS_STRONG,
                palette::NEON_CYAN,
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
                paint_radial_glow(
                    ui.painter(),
                    ir.center(),
                    18.0,
                    palette::NEON_CYAN,
                    48,
                );
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    23.0,
                    IconKind::BrandOrb,
                    palette::NEON_CYAN,
                    elapsed,
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("AgentSoul v4 首启 3 步引导")
                        .size(17.5)
                        .strong()
                        .color(palette::STARLIGHT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "稍后再说",
                        palette::TEXT_SECONDARY,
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
            let body_rect = Rect::from_min_size(m_ui.cursor().min, vec2(m_ui.available_width(), body_h));
            {
                let mut body_ui = m_ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(body_rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                ScrollArea::vertical()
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
                    && action_pill_button(
                        ui,
                        None,
                        "上一步",
                        palette::TEXT_SECONDARY,
                        false,
                        elapsed,
                    )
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
                            palette::NEON_CYAN,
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
                        palette::NEON_CYAN,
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
    let steps = ["1 配置模型", "2 宿主一键接入", "3 启程"];
    let total_w = ui.available_width().max(320.0);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 64.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let p = ui.painter();
    let tray_accent = if step >= 2 {
        palette::NEON_CYAN
    } else {
        palette::ICE_BLUE
    };
    paint_pill_tray(p, rect, 13.0, tray_accent);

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
                Stroke::new(5.0_f32, palette::with_alpha(palette::NEON_CYAN, 38)),
            );
            p.line_segment([a, b], Stroke::new(2.0_f32, palette::NEON_CYAN));
        } else {
            p.line_segment(
                [a, b],
                Stroke::new(1.6_f32, palette::with_alpha(palette::BORDER_GLASS, 175)),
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
                palette::with_alpha(palette::ICE_BLUE, (40.0 + 26.0 * pulse) as u8),
            );
            p.circle_stroke(
                c,
                13.8 + pulse * 2.2,
                Stroke::new(1.15_f32, palette::with_alpha(palette::ICE_BLUE, 150)),
            );
        } else if done {
            p.circle_filled(c, 14.5, palette::with_alpha(palette::NEON_CYAN, 42));
        }

        let (fill, border_col) = if done {
            (
                palette::mix_color(palette::BG_ELEVATED, palette::NEON_CYAN, 0.40, 245),
                palette::NEON_CYAN,
            )
        } else if active {
            (
                palette::mix_color(palette::BG_ELEVATED, palette::ICE_BLUE, 0.34, 245),
                palette::ICE_BLUE,
            )
        } else {
            (palette::BG_CARD, palette::BORDER_GLASS)
        };

        p.circle_filled(c, 11.2, fill);
        p.circle_stroke(c, 11.2, Stroke::new(1.3_f32, border_col));

        if done {
            paint_icon(p, c, 12.0, IconKind::Check, palette::STARLIGHT, elapsed);
        } else {
            p.text(
                c,
                Align2::CENTER_CENTER,
                (idx + 1).to_string(),
                FontId::proportional(11.5),
                if active {
                    palette::STARLIGHT
                } else {
                    palette::TEXT_MUTED
                },
            );
        }

        let lbl_col = if active {
            palette::STARLIGHT
        } else if done {
            palette::NEON_CYAN
        } else {
            palette::TEXT_MUTED
        };
        p.text(
            pos2(c.x, label_y),
            Align2::CENTER_CENTER,
            *title,
            FontId::proportional(11.8),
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
    ui.label(
        RichText::new("选择云端供应商或本地免 Key 模型，几秒钟完成大脑接线")
            .size(12.5)
            .color(palette::TEXT_SECONDARY),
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
                if mini_chip(ui, name, state.selected_provider == p.id, palette::ICE_BLUE).clicked()
                {
                    state.select_provider(p, api);
                }
            }
        });
        ui.add_space(10.0);
    }

    ui.horizontal_wrapped(|ui| {
        for pr in ["openai", "anthropic", "gemini"] {
            if mini_chip(ui, pr, state.protocol.eq_ignore_ascii_case(pr), palette::ICE_BLUE)
                .clicked()
            {
                state.protocol = pr.to_string();
            }
        }
        toggle_pill_switch(ui, &mut state.keyless, "本地免 Key 模式", palette::AURORA_TEAL);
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
                    .size(11.5)
                    .color(palette::TEXT_SECONDARY),
            );
            if mini_chip(
                ui,
                if state.show_api_key { "隐藏" } else { "显示" },
                state.show_api_key,
                palette::AMBER,
            )
            .clicked()
            {
                state.show_api_key = !state.show_api_key;
            }
        });
        ui.add_space(3.0);
        Frame::NONE
            .fill(palette::BG_INPUT)
            .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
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
        palette::ICE_BLUE,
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
    ui.label(
        RichText::new("将 AgentSoul v4 长期记忆与工具一键接入你常用的 AI 平台宿主")
            .size(12.5)
            .color(palette::TEXT_SECONDARY),
    );
    ui.add_space(10.0);

    for (id, name, desc, link_state) in resolve_five_hosts(harnesses) {
        let (col, st_lbl) = match link_state {
            HostLinkState::Connected => (palette::NEON_CYAN, "已接入"),
            HostLinkState::InstalledOnly => (palette::AMBER, "已安装"),
            HostLinkState::NotInstalled => (palette::TEXT_MUTED, "未安装"),
        };
        Frame::NONE
            .fill(palette::mix_color(palette::BG_CARD, col, 0.05, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 115)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(name)
                                    .size(13.0)
                                    .strong()
                                    .color(palette::STARLIGHT),
                            );
                            mini_badge(ui, st_lbl, col);
                        });
                        ui.label(
                            RichText::new(desc)
                                .size(11.0)
                                .color(palette::TEXT_SECONDARY),
                        );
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
                            if just_copied { "已复制" } else { "复制 MCP 配置" },
                            if just_copied {
                                palette::NEON_CYAN
                            } else {
                                palette::ICE_BLUE
                            },
                            just_copied,
                            elapsed,
                        )
                        .clicked()
                        {
                            ui.ctx().copy_text(build_host_mcp_snippet(id));
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(wcopy_key, elapsed + 2.2));
                            state.copied_hint = Some((
                                format!("已复制 {name} 的 MCP 接入配置"),
                                elapsed + 2.5,
                            ));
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
    ui.vertical_centered(|ui| {
        ui.add_space(12.0);
        let (ir, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        paint_icon(
            ui.painter(),
            ir.center(),
            40.0,
            IconKind::Sparkles,
            palette::NEON_CYAN,
            elapsed,
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("一切准备就绪，即将启程")
                .size(17.0)
                .strong()
                .color(palette::STARLIGHT),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new("以下为本次首启向导配置核对，后续随时可在设置页精细微调")
                .size(12.0)
                .color(palette::TEXT_SECONDARY),
        );
    });

    ui.add_space(14.0);
    Frame::NONE
        .fill(palette::BG_INPUT)
        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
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

            summary_line(ui, "对话模型", &model_disp, palette::NEON_CYAN);
            summary_line(ui, "鉴权凭据", key_disp, palette::ICE_BLUE);
            summary_line(
                ui,
                "平台宿主",
                &format!("已接入 {connected} 个 · 本机检测到 {installed} 个"),
                palette::VIOLET,
            );
            summary_line(
                ui,
                "ECHO 增量同步",
                if state.echo_sync_enabled {
                    "开启"
                } else {
                    "关闭"
                },
                palette::AURORA_TEAL,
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
                hr.harnesses
                    .iter()
                    .find(|item| item.id.eq_ignore_ascii_case(id) || item.name.to_ascii_lowercase().contains(id))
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
        "codex" => format!(
            concat!(
                "# AgentSoul v4 MCP 接入配置 (Codex CLI)\n",
                "[mcp_servers.agent-soul]\n",
                "url = \"http://127.0.0.1:7310/mcp\"\n",
                "http_headers = {{ \"X-Soul-Token\" = \"<YOUR_SOUL_TOKEN>\" }}\n"
            )
        ),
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
    if let Some(p) = state
        .providers
        .iter()
        .find(|x| x.id == state.selected_provider)
    {
        for m in &p.models {
            if !m.is_empty() && !out.contains(m) {
                out.push(m.clone());
            }
        }
    }
    for m in &state.models {
        let keep = state.selected_provider.is_empty()
            || m.provider.eq_ignore_ascii_case(&state.selected_provider);
        if keep {
            let val = if !m.model.is_empty() {
                &m.model
            } else {
                &m.id
            };
            if !val.is_empty() && !out.iter().any(|x| x == val) {
                out.push(val.clone());
            }
        }
    }
    out
}

fn glass_section_box(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(160.0));
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let fill = palette::mix_color(tp.bg_card, accent, 0.045, 232);
    paint_glass_panel_into_slot(ui.painter(), slot, rect, 14.0, fill, accent, true);
}

fn labeled_input_box(ui: &mut Ui, label: &str, buf: &mut String, hint: &str, secret: bool) {
    let tp = active_palette();
    ui.vertical(|ui| {
        ui.label(
            RichText::new(label)
                .size(11.0)
                .color(tp.text_secondary),
        );
        ui.add_space(3.0);
        Frame::NONE
            .fill(tp.bg_input)
            .stroke(Stroke::new(1.0_f32, tp.border_glass))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(9, 6))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(buf)
                        .frame(false)
                        .password(secret)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
            });
    });
}

fn mini_badge(ui: &mut Ui, text: &str, color: Color32) {
    Frame::NONE
        .fill(palette::mix_color(palette::BG_CARD, color, 0.16, 215))
        .stroke(Stroke::new(0.8_f32, palette::with_alpha(color, 130)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

fn mini_chip(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let font = FontId::proportional(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette::TEXT_PRIMARY);
    let w = (galley.size().x + 18.0).ceil();
    let h = 24.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("set_chip_hov"), resp.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("set_chip_act"), active, 0.16);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(11);
        let fill = if act > 0.03 {
            palette::mix_color(palette::BG_GLASS_ACTIVE, accent, 0.22 * act + 0.05 * hov, 232)
        } else {
            palette::mix_color(
                palette::BG_CARD,
                palette::BG_GLASS_HOVER,
                hov,
                (184.0 + 44.0 * hov) as u8,
            )
        };
        let border = if act > 0.03 {
            palette::with_alpha(accent, (112.0 + 95.0 * act) as u8)
        } else {
            palette::mix_color(
                palette::BORDER_GLASS,
                accent,
                0.45 * hov,
                (118.0 + 55.0 * hov) as u8,
            )
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            palette::mix_color(
                palette::TEXT_SECONDARY,
                palette::STARLIGHT,
                (act + hov * 0.75).clamp(0.0, 1.0),
                255,
            ),
        );
    }
    resp
}

fn summary_line(ui: &mut Ui, key: &str, val: &str, val_col: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(12.0).color(palette::TEXT_MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(val).size(12.5).strong().color(val_col));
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
// v2.0.0 双世界沉浸主题画廊切换卡
// ═════════════════════════════════════════════════════════════════════════════

fn render_dual_theme_gallery_section(
    ui: &mut Ui,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let cur = active_theme();
    let tp = active_palette();
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                17.0,
                match cur {
                    ThemeId::YanqingObsidian => IconKind::Butterfly,
                    ThemeId::DeepSeekWhale => IconKind::Whale,
                },
                tp.accent_primary,
                elapsed,
            );
            ui.label(
                RichText::new("双世界沉浸主题画廊")
                    .size(15.0)
                    .strong()
                    .color(tp.text_primary),
            );
            mini_badge(ui, cur.display_name(), tp.accent_secondary);
            ui.label(
                RichText::new("点击切换即时热重载全站暗玻璃色板、Live2D 5 态立绘与专属舞台，并自动持久化保存")
                    .size(11.0)
                    .color(tp.text_muted),
            );
        });
        ui.add_space(10.0);

        let avail_w = ui.available_width().max(320.0);
        if avail_w >= 620.0 {
            let gap = 12.0_f32;
            let card_w = ((avail_w - gap) * 0.5).max(260.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if render_theme_world_card(ui, ThemeId::YanqingObsidian, cur, card_w, elapsed) {
                    state.pending_theme_change = Some(ThemeId::YanqingObsidian);
                }
                if render_theme_world_card(ui, ThemeId::DeepSeekWhale, cur, card_w, elapsed) {
                    state.pending_theme_change = Some(ThemeId::DeepSeekWhale);
                }
            });
        } else {
            if render_theme_world_card(ui, ThemeId::YanqingObsidian, cur, avail_w, elapsed) {
                state.pending_theme_change = Some(ThemeId::YanqingObsidian);
            }
            ui.add_space(10.0);
            if render_theme_world_card(ui, ThemeId::DeepSeekWhale, cur, avail_w, elapsed) {
                state.pending_theme_change = Some(ThemeId::DeepSeekWhale);
            }
        }
    });
}

fn render_theme_world_card(
    ui: &mut Ui,
    target: ThemeId,
    active: ThemeId,
    width: f32,
    elapsed: f32,
) -> bool {
    let is_active = target == active;
    let tpal = target.palette();
    let card_h = 158.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, card_h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("theme_card_hov"), resp.hovered(), 0.16);
    let sel = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("theme_card_sel"), is_active, 0.20);

    let (title, tagline, desc, icon, swatches) = match target {
        ThemeId::YanqingObsidian => (
            "墨曜蝶影 · Obsidian",
            "冰蓝渐紫 · 蓝紫晶蝶 · 墨曜天文书房",
            "冰蓝紫晶长发、蓝紫晶蝶发饰、深空夜帷星盘与暖灯书房氛围，冷静澄澈的黑曜石极光主场。",
            IconKind::Butterfly,
            [
                tpal.bg_void,
                tpal.accent_primary,
                tpal.accent_secondary,
                tpal.accent_highlight,
            ],
        ),
        ThemeId::DeepSeekWhale => (
            "大肥鱼 · 深海鲸歌",
            "钴蓝鲸尾 · 海沫气泡 · 深海鎏金水殿",
            "钴蓝波浪长发、呆毛与鲸鳍耳、白围裙小蓝鲸、深海丁达尔光束与鎏金潮汐环，通透灵动的深海主场。",
            IconKind::Whale,
            [
                tpal.bg_void,
                tpal.accent_primary,
                tpal.accent_secondary,
                tpal.accent_highlight,
            ],
        ),
    };

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(14);
        let accent = tpal.accent_primary;

        if sel > 0.02 || hov > 0.02 {
            let glow_a = ((28.0 * sel).max(18.0 * hov)) as u8;
            p.rect_filled(
                rect.expand(2.6),
                CornerRadius::same(16),
                palette::with_alpha(accent, glow_a),
            );
        }

        // 独立预览对应世界底色，让用户切之前就能直观感受两套深色世界的差异
        let card_fill = palette::mix_color(tpal.bg_card, accent, 0.06 + 0.08 * sel + 0.04 * hov, 240);
        p.rect_filled(rect, cr, card_fill);

        // 右上角专属氛围径向辉光（Theme A 紫晶暖灯 / Theme B 钴蓝丁达尔鎏金）
        let clipped = p.with_clip_rect(rect);
        paint_radial_glow(
            &clipped,
            pos2(rect.right() - 48.0, rect.top() + 34.0),
            92.0,
            tpal.accent_primary,
            (32.0 + 20.0 * sel + 12.0 * hov) as u8,
        );
        paint_radial_glow(
            &clipped,
            pos2(rect.right() - 22.0, rect.bottom() - 26.0),
            76.0,
            tpal.accent_highlight,
            (22.0 + 16.0 * sel) as u8,
        );

        let border_col = if is_active {
            palette::with_alpha(accent, 220)
        } else {
            palette::mix_color(tpal.border_glass, accent, 0.30 + 0.55 * hov, 185)
        };
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(if is_active { 1.6_f32 } else { 1.0_f32 }, border_col),
            StrokeKind::Inside,
        );
        paint_fading_hairline(
            p,
            rect.left() + 16.0,
            rect.right() - 16.0,
            rect.top() + 1.2,
            1.2,
            palette::mix_color(tpal.text_primary, accent, 0.45, (72.0 + 96.0 * sel) as u8),
        );
    }

    let mut switch_clicked = resp.clicked();
    let mut inner_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(16.0, 13.0)))
            .layout(Layout::top_down(Align::Min)),
    );

    inner_ui.horizontal(|ui| {
        let (ic_r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
        ui.painter().circle_filled(
            ic_r.center(),
            14.5,
            palette::with_alpha(tpal.accent_primary, 40),
        );
        ui.painter().circle_stroke(
            ic_r.center(),
            14.5,
            Stroke::new(1.0_f32, palette::with_alpha(tpal.accent_secondary, 155)),
        );
        paint_icon(
            ui.painter(),
            ic_r.center(),
            17.0,
            icon,
            tpal.accent_secondary,
            elapsed,
        );
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                RichText::new(title)
                    .size(14.5)
                    .strong()
                    .color(tpal.text_primary),
            );
            ui.label(
                RichText::new(tagline)
                    .size(10.8)
                    .color(tpal.accent_secondary),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if is_active {
                mini_badge(ui, "当前世界", tpal.accent_highlight);
            } else if mini_chip(ui, "切换至此世界", false, tpal.accent_primary).clicked() {
                switch_clicked = true;
            }
        });
    });

    inner_ui.add_space(8.0);
    inner_ui.label(
        RichText::new(desc)
            .size(11.6)
            .color(tpal.text_secondary),
    );

    inner_ui.add_space(10.0);
    // 4 色色板预览珠 + 资产标识
    inner_ui.horizontal(|ui| {
        ui.label(
            RichText::new("色板预览")
                .size(10.5)
                .color(tpal.text_muted),
        );
        ui.add_space(4.0);
        for sw in swatches {
            let (sr, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            ui.painter().circle_filled(sr.center(), 6.8, sw);
            ui.painter().circle_stroke(
                sr.center(),
                6.8,
                Stroke::new(1.0_f32, palette::with_alpha(tpal.text_primary, 130)),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(target.as_str())
                    .size(10.0)
                    .monospace()
                    .color(tpal.text_muted),
            );
        });
    });

    switch_clicked && !is_active
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 4：Soul Ark 灵魂方舟迁徙中心（一键脱敏导出 + SHA-256 校验 + 安全恢复/预演）
// ═════════════════════════════════════════════════════════════════════════════

fn render_soul_ark_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();

    // ── 1. 一键脱敏导出区 ───────────────────────────────────────────────────
    glass_section_box(ui, palette::AURORA_TEAL, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                18.5,
                IconKind::ArkShield,
                palette::AURORA_TEAL,
                elapsed,
            );
            ui.label(
                RichText::new("Soul Ark 灵魂方舟迁徙中心")
                    .size(15.0)
                    .strong()
                    .color(tp.text_primary),
            );
            mini_badge(ui, "零凭据泄露认证", palette::NEON_CYAN);
        });
        ui.add_space(5.0);
        ui.label(
            RichText::new("一键打包导出《墨》账本、会话归档、图谱元数据与主题偏好，全程剥离 API Key / Token 等敏感凭据并签发 SHA-256 完整性清单。")
                .size(11.5)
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
                    palette::NEON_CYAN,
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
    glass_section_box(ui, palette::ICE_BLUE, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                16.0,
                IconKind::DualCoreShield,
                palette::ICE_BLUE,
                elapsed,
            );
            ui.label(
                RichText::new("完整性 SHA-256 校验与安全恢复")
                    .size(14.5)
                    .strong()
                    .color(tp.text_primary),
            );
        });
        ui.add_space(5.0);
        ui.label(
            RichText::new("建议先执行「SHA-256 校验」与「演练预检 (Dry Run)」，确认零篡改与零凭据泄露后再执行正式恢复。")
                .size(11.3)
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
                palette::ICE_BLUE,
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
                palette::AMBER,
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
                palette::NEON_CYAN,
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
        palette::NEON_CYAN
    } else {
        palette::SOFT_RED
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
                    if healthy { IconKind::Check } else { IconKind::Error },
                    accent,
                    elapsed,
                );
                ui.label(
                    RichText::new(heading)
                        .size(12.8)
                        .strong()
                        .color(accent),
                );
                if leaks == 0 {
                    mini_badge(ui, "零凭据泄露认证 (0 项)", palette::NEON_CYAN);
                } else {
                    mini_badge(ui, &format!("检出凭据风险 {leaks} 项"), palette::SOFT_RED);
                }
                if let Some(fc) = ark.files_checked {
                    mini_badge(ui, &format!("核验 {fc} 文件"), palette::ICE_BLUE);
                }
                if ark.dry_run {
                    mini_badge(ui, "Dry Run", palette::AMBER);
                }
                if ark.blocked {
                    mini_badge(ui, "已安全拦截", palette::SOFT_RED);
                }
            });

            if let Some(path) = ark.ark_path.as_deref() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("方舟路径:").size(11.0).color(tp.text_muted));
                    ui.label(
                        RichText::new(path)
                            .size(11.0)
                            .monospace()
                            .color(tp.text_primary),
                    );
                    if mini_chip(ui, "复制路径", false, palette::ICE_BLUE).clicked() {
                        ui.ctx().copy_text(path.to_string());
                        state.copied_hint = Some(("已复制 Soul Ark 方舟路径".to_string(), elapsed + 2.2));
                    }
                });
            }

            if let Some(sha) = ark.manifest_sha256.as_deref() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Manifest SHA-256:").size(11.0).color(tp.text_muted));
                    ui.label(
                        RichText::new(sha)
                            .size(10.8)
                            .monospace()
                            .color(palette::AURORA_TEAL),
                    );
                    if mini_chip(ui, "复制摘要", false, palette::AURORA_TEAL).clicked() {
                        ui.ctx().copy_text(sha.to_string());
                        state.copied_hint = Some(("已复制 SHA-256 校验摘要".to_string(), elapsed + 2.2));
                    }
                });
            }

            if let Some(receipt) = ark.receipt_path.as_deref() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("恢复回执:").size(11.0).color(tp.text_muted));
                    ui.label(
                        RichText::new(receipt)
                            .size(10.8)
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
                            mini_badge(ui, &format!("{k}: {val_txt}"), palette::ICE_BLUE);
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
                            .size(11.2)
                            .color(palette::SOFT_RED),
                    );
                }
            } else if let Some(err) = ark.error.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("错误详情: {err}"))
                        .size(11.2)
                        .color(palette::SOFT_RED),
                );
            }
        });
}
