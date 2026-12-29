use super::{
    is_clean_model_id, is_valid_api_key_ref, match_settings_intent_suggestions,
    select_settings_subtab, suggest_dpapi_key_ref, ModelProfileEditorDraft,
    PetDesktopSettingsAction, PetDesktopSettingsSnapshot, SettingsPanelState,
    SettingsSearchSuggestion, SettingsSubTab, SoulMechanismsDraft, WorkspaceFormDraft,
    MAX_SYNCED_PROVIDER_MODELS,
};
use crate::api::{ApiExtEvent, ApiHub};
use crate::models::{ConfigViewResponse, LlmProviderInfo, ProviderModelProfile};
use crate::notify::panel::NotifySettingsState;
use crate::theme::ThemeId;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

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
            composer_intent_predict_enabled: true,
            composer_intent_predict_provider: String::new(),
            composer_intent_predict_model: String::new(),
            composer_intent_predict_idle_delay_ms: 650,
            composer_prompt_enhance_enabled: false,
            composer_prompt_enhance_provider: String::new(),
            composer_prompt_enhance_model: String::new(),
            composer_intent_predict_enabled_baseline: None,
            composer_intent_predict_provider_baseline: None,
            composer_intent_predict_model_baseline: None,
            composer_intent_predict_idle_delay_ms_baseline: None,
            composer_prompt_enhance_enabled_baseline: None,
            composer_prompt_enhance_provider_baseline: None,
            composer_prompt_enhance_model_baseline: None,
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
                            self.composer_intent_predict_enabled_baseline =
                                Some(self.composer_intent_predict_enabled);
                            self.composer_intent_predict_provider_baseline =
                                Some(self.composer_intent_predict_provider.clone());
                            self.composer_intent_predict_model_baseline =
                                Some(self.composer_intent_predict_model.clone());
                            self.composer_intent_predict_idle_delay_ms_baseline =
                                Some(self.composer_intent_predict_idle_delay_ms);
                            self.composer_prompt_enhance_enabled_baseline =
                                Some(self.composer_prompt_enhance_enabled);
                            self.composer_prompt_enhance_provider_baseline =
                                Some(self.composer_prompt_enhance_provider.clone());
                            self.composer_prompt_enhance_model_baseline =
                                Some(self.composer_prompt_enhance_model.clone());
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

    pub(super) fn hydrate_from_config_view(&mut self, view: &ConfigViewResponse) {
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
                    "composer.intentPredict.enabled" => {
                        if let Some(b) = field.value.as_bool() {
                            self.composer_intent_predict_enabled = b;
                            self.composer_intent_predict_enabled_baseline = Some(b);
                        }
                    }
                    "composer.intentPredict.provider" => {
                        if let Some(s) = field.value.as_str() {
                            let clean = s.trim().to_string();
                            self.composer_intent_predict_provider = clean.clone();
                            self.composer_intent_predict_provider_baseline = Some(clean);
                        }
                    }
                    "composer.intentPredict.model" => {
                        if let Some(s) = field.value.as_str() {
                            let clean = s.trim().to_string();
                            self.composer_intent_predict_model = clean.clone();
                            self.composer_intent_predict_model_baseline = Some(clean);
                        }
                    }
                    "composer.intentPredict.idleDelayMs" => {
                        if let Some(n) = field.value.as_u64() {
                            let clamped = n.clamp(100, 5000);
                            self.composer_intent_predict_idle_delay_ms = clamped;
                            self.composer_intent_predict_idle_delay_ms_baseline = Some(clamped);
                        }
                    }
                    "composer.promptEnhance.enabled" => {
                        if let Some(b) = field.value.as_bool() {
                            self.composer_prompt_enhance_enabled = b;
                            self.composer_prompt_enhance_enabled_baseline = Some(b);
                        }
                    }
                    "composer.promptEnhance.provider" => {
                        if let Some(s) = field.value.as_str() {
                            let clean = s.trim().to_string();
                            self.composer_prompt_enhance_provider = clean.clone();
                            self.composer_prompt_enhance_provider_baseline = Some(clean);
                        }
                    }
                    "composer.promptEnhance.model" => {
                        if let Some(s) = field.value.as_str() {
                            let clean = s.trim().to_string();
                            self.composer_prompt_enhance_model = clean.clone();
                            self.composer_prompt_enhance_model_baseline = Some(clean);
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
        if self
            .composer_intent_predict_enabled_baseline
            .unwrap_or(true)
            != self.composer_intent_predict_enabled
        {
            patch.insert(
                "composer.intentPredict.enabled".into(),
                json!(self.composer_intent_predict_enabled),
            );
        }
        if self
            .composer_intent_predict_provider_baseline
            .as_deref()
            .unwrap_or("")
            != self.composer_intent_predict_provider.trim()
        {
            patch.insert(
                "composer.intentPredict.provider".into(),
                json!(self.composer_intent_predict_provider.trim()),
            );
        }
        if self
            .composer_intent_predict_model_baseline
            .as_deref()
            .unwrap_or("")
            != self.composer_intent_predict_model.trim()
        {
            patch.insert(
                "composer.intentPredict.model".into(),
                json!(self.composer_intent_predict_model.trim()),
            );
        }
        let idle_ms = self.composer_intent_predict_idle_delay_ms.clamp(100, 5000);
        if self
            .composer_intent_predict_idle_delay_ms_baseline
            .unwrap_or(650)
            != idle_ms
        {
            patch.insert("composer.intentPredict.idleDelayMs".into(), json!(idle_ms));
        }
        if self
            .composer_prompt_enhance_enabled_baseline
            .unwrap_or(false)
            != self.composer_prompt_enhance_enabled
        {
            patch.insert(
                "composer.promptEnhance.enabled".into(),
                json!(self.composer_prompt_enhance_enabled),
            );
        }
        if self
            .composer_prompt_enhance_provider_baseline
            .as_deref()
            .unwrap_or("")
            != self.composer_prompt_enhance_provider.trim()
        {
            patch.insert(
                "composer.promptEnhance.provider".into(),
                json!(self.composer_prompt_enhance_provider.trim()),
            );
        }
        if self
            .composer_prompt_enhance_model_baseline
            .as_deref()
            .unwrap_or("")
            != self.composer_prompt_enhance_model.trim()
        {
            patch.insert(
                "composer.promptEnhance.model".into(),
                json!(self.composer_prompt_enhance_model.trim()),
            );
        }
        patch
    }

    pub(super) fn submit_core_config(&mut self, api: &ApiHub) {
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

    pub(super) fn build_wizard_llm_payload(&self) -> Value {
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
