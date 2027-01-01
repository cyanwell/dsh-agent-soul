use crate::api::{ApiExtEvent, ApiHub, PresenceFetchError};
use crate::aurabot_ui::{
    render_aurabot_studio, AurabotContextInfo, AurabotLogEntry, AurabotModuleView,
    AurabotPersonaView, AurabotPublicConfigView, AurabotRustStatus, AurabotSimulateResult,
    AurabotStickerView, AurabotStudioAction, AurabotStudioState, AurabotUsageSummaryView,
    AurabotUsageView, TitleFilterStatsView,
};
use crate::models::{
    AurabotStatusResponse, EventsResponse, OutboxResponse, PresenceLeaseItem,
    PresenceStatusResponse, QqConnectResponse, QqProbeResponse, QuestionItem, QuestionsResponse,
    WakerDecideRequest, WakerItem, WakerResponse,
};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, paint_fading_hairline, paint_glass_panel_into_slot, paint_icon,
    paint_radial_glow, status_beacon, toggle_pill_switch, IconKind,
};
#[cfg(test)]
use egui::Rect;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Sense, Shape, Stroke, Ui,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// 供零豆腐块自检审计的灵犀事件与外联中心固定文案（严禁任何易乱码 Unicode / Emoji）
#[allow(dead_code)]
pub(crate) const EVENTS_PANEL_UI_LABELS: &[&str] = &[
    "灵犀 · 原生事件与外联中心",
    "旧版兼容视图",
    "刷新全部",
    "待决唤醒",
    "待答问题",
    "灵犀状态",
    "QQ 网关状态",
    "事件总数",
    "出站记录数",
    "单通道入站租约",
    "已排队未送达",
    "回执确认",
    "未确认",
    "失败",
    "灵犀原生工坊",
    "QQ / OneBot 打通",
    "唤醒台账 (Waker)",
    "向你提问 (Ask)",
    "事件总线与出站",
    "总开关 (启用灵犀外联)",
    "试运行模式 (不实发 QQ)",
    "刷新灵犀面板",
    "发送自测消息",
    "启动 SnowLuma",
    "停止 SnowLuma",
    "人格与角色切换",
    "已加载扩展模块",
    "重载全部模块",
    "活跃社交会话",
    "实时运行日志",
    "已打通在线",
    "待扫码登录",
    "Token 认证失败",
    "网关未启动",
    "一键探测 QQ 网关",
    "一键打通 QQ / OneBot 连接",
    "高级连接参数 (可选覆盖)",
    "放行",
    "跳过",
    "提交回答",
    "1 端口探测",
    "2 鉴权核验",
    "3 配置落盘",
    "4 通道重连",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventsSubTab {
    AurabotPanel,
    AurabotQq,
    Waker,
    Questions,
    BusOutbox,
}

#[cfg(test)]
mod v422_timeline_tests {
    use super::*;

    #[test]
    fn v422_timeline_orders_out_of_order_events_and_keeps_all_receipts() {
        let events: EventsResponse = serde_json::from_value(json!({"ingress":{"events":{"items":[
            {"eventId":"e2","receivedAt":"2026-01-02T00:00:00Z"},
            {"eventId":"e1","receivedAt":"2026-01-01T00:00:00Z"}
        ]}}}))
        .unwrap();
        let outbox: OutboxResponse = serde_json::from_value(json!({"recent":[
            {"at":"2026-01-03T00:00:00Z","action":"send","ok":true,"messageId":1},
            {"at":"2026-01-04T00:00:00Z","action":"send","ok":false}
        ]}))
        .unwrap();
        let pulses = build_unified_presence_timeline(Some(&events), None, None, Some(&outbox));
        assert_eq!(pulses.len(), 4);
        assert_eq!(pulses[0].stable_id.as_deref(), Some("e1"));
        assert_eq!(pulses[2].status.as_deref(), Some("sent"));
        assert_eq!(pulses[3].status.as_deref(), Some("failed"));
        assert!(pulses[2].stable_id.is_none());
    }

    #[test]
    fn v422_timeline_marks_missing_ids_and_handles_empty_input() {
        let event: EventsResponse = serde_json::from_value(
            json!({"ingress":{"events":{"items":[{"receivedAt":"2026-01-01T00:00:00Z"}]}}}),
        )
        .unwrap();
        let pulses = build_unified_presence_timeline(Some(&event), None, None, None);
        assert_eq!(pulses.len(), 1);
        assert!(pulses[0].stable_id.is_none());
        assert!(build_unified_presence_timeline(None, None, None, None).is_empty());
    }
}

impl EventsSubTab {
    pub const ALL: [Self; 5] = [
        Self::AurabotPanel,
        Self::AurabotQq,
        Self::Waker,
        Self::Questions,
        Self::BusOutbox,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::AurabotPanel => "灵犀原生工坊",
            Self::AurabotQq => "QQ / OneBot 打通",
            Self::Waker => "唤醒台账 (Waker)",
            Self::Questions => "向你提问 (Ask)",
            Self::BusOutbox => "事件总线与出站",
        }
    }

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::AurabotPanel => IconKind::Butterfly,
            Self::AurabotQq => IconKind::DualCoreShield,
            Self::Waker => IconKind::VitalPulse,
            Self::Questions => IconKind::Warn,
            Self::BusOutbox => IconKind::FederationMesh,
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::AurabotPanel => crate::theme::active_palette().accent_highlight,
            Self::AurabotQq => crate::theme::active_palette().semantic_ok,
            Self::Waker => crate::theme::active_palette().semantic_warn,
            Self::Questions => crate::theme::active_palette().accent_secondary,
            Self::BusOutbox => crate::theme::active_palette().semantic_info,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakerViewFilter {
    Act,
    Done,
    Audit,
    Auto,
    Blocked,
}

impl WakerViewFilter {
    pub const ALL: [Self; 5] = [
        Self::Act,
        Self::Done,
        Self::Audit,
        Self::Auto,
        Self::Blocked,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Act => "待拍板",
            Self::Done => "已完成",
            Self::Audit => "审计",
            Self::Auto => "自动",
            Self::Blocked => "已拦截",
        }
    }
}

/// 原生事件、唤醒、拍板与 Aurabot QQ 一键打通中心状态
pub struct EventsPanelState {
    pub initialized: bool,
    pub sub_tab: EventsSubTab,

    // 后端遥测数据
    pub aurabot: Option<AurabotStatusResponse>,
    pub presence_status: Option<PresenceStatusResponse>,
    pub presence_legacy_fallback: bool,
    pub presence_error: Option<PresenceFetchError>,
    pub qq_probe: Option<QqProbeResponse>,
    pub qq_connect: Option<QqConnectResponse>,
    pub waker: Option<WakerResponse>,
    pub questions: Option<QuestionsResponse>,
    pub events: Option<EventsResponse>,
    pub events_error: Option<String>,
    pub outbox: Option<OutboxResponse>,

    // 加载与错误状态
    pub probe_busy: bool,
    pub connect_busy: bool,
    pub refreshing: bool,
    pub aurabot_action_busy: bool,
    pub pending_post_connect_refresh: bool,
    pub pending_aurabot_refresh: bool,
    pub pending_snowluma_reprobe: bool,
    pub pending_wizard_connect: bool,
    pub last_error: Option<String>,

    // Aurabot QQ 一键打通可选高级参数（严格空默认，零本机路径/QQ硬编码）
    pub show_advanced_qq: bool,
    pub qq_http_url: String,
    pub qq_ws_url: String,
    pub qq_onebot_config_path: String,
    pub qq_token_env: String,
    pub qq_token_input: String,
    pub qq_show_token: bool,
    pub qq_force_write: bool,

    // Waker 筛选与拍板草稿
    pub waker_filter: WakerViewFilter,
    pub waker_notes: BTreeMap<String, String>,
    pub waker_busy_key: Option<String>,

    // Aurabot 原生工坊（6 组 16 视图）状态机
    pub aurabot_studio: AurabotStudioState,

    // Questions 回答草稿
    pub question_drafts: BTreeMap<String, String>,
    pub answering_id: Option<String>,
}

impl Default for EventsPanelState {
    fn default() -> Self {
        Self {
            initialized: false,
            sub_tab: EventsSubTab::AurabotPanel,
            aurabot: None,
            presence_status: None,
            presence_legacy_fallback: false,
            presence_error: None,
            qq_probe: None,
            qq_connect: None,
            waker: None,
            questions: None,
            events: None,
            events_error: None,
            outbox: None,
            probe_busy: false,
            connect_busy: false,
            refreshing: false,
            aurabot_action_busy: false,
            pending_post_connect_refresh: false,
            pending_aurabot_refresh: false,
            pending_snowluma_reprobe: false,
            pending_wizard_connect: false,
            last_error: None,
            show_advanced_qq: false,
            qq_http_url: String::new(),
            qq_ws_url: String::new(),
            qq_onebot_config_path: String::new(),
            qq_token_env: String::new(),
            qq_token_input: String::new(),
            qq_show_token: false,
            qq_force_write: false,
            waker_filter: WakerViewFilter::Act,
            waker_notes: BTreeMap::new(),
            waker_busy_key: None,
            aurabot_studio: AurabotStudioState::default(),
            question_drafts: BTreeMap::new(),
            answering_id: None,
        }
    }
}

impl EventsPanelState {
    pub fn ensure_loaded(&mut self, api: &ApiHub) {
        if !self.initialized {
            self.initialized = true;
            self.refresh_all(api);
        }
    }

    fn dispatch_aurabot_rust_refresh(&mut self, api: &ApiHub) {
        self.aurabot_studio.busy = true;
        self.probe_busy = true;
        api.fetch_aurabot_rust_status();
        api.fetch_aurabot_rust_config();
        api.fetch_aurabot_rust_personas();
        api.fetch_aurabot_rust_logs(80);
        api.fetch_aurabot_rust_usage();
        api.fetch_aurabot_stickers();
        api.fetch_aurabot_modules();
        api.fetch_aurabot_mood();
        api.fetch_aurabot_diary();
        api.fetch_aurabot_capabilities();
        api.fetch_aurabot_qq();
        api.probe_qq_gateway();
        api.fetch_aurabot_status();
        api.fetch_presence_status();
    }

    pub fn refresh_all(&mut self, api: &ApiHub) {
        self.refreshing = true;
        self.dispatch_aurabot_rust_refresh(api);
        api.fetch_waker();
        api.fetch_questions();
        api.fetch_events();
        api.fetch_outbox();
    }

    pub fn flush_pending_refresh(&mut self, api: &ApiHub) {
        if self.pending_wizard_connect {
            self.pending_wizard_connect = false;
            if !self.connect_busy {
                self.connect_busy = true;
                api.connect_qq_one_click(build_qq_connect_payload(self));
            }
        }
        if self.pending_post_connect_refresh {
            self.pending_post_connect_refresh = false;
            api.fetch_events();
            api.fetch_outbox();
            api.fetch_aurabot_status();
            api.fetch_presence_status();
            api.fetch_aurabot_rust_status();
            api.fetch_aurabot_rust_config();
            api.fetch_aurabot_stickers();
            api.fetch_aurabot_modules();
            api.probe_qq_gateway();
        }
        if self.pending_aurabot_refresh {
            self.pending_aurabot_refresh = false;
            self.dispatch_aurabot_rust_refresh(api);
        }
        if self.pending_snowluma_reprobe {
            self.pending_snowluma_reprobe = false;
            self.probe_busy = true;
            if self.qq_http_url.trim().is_empty()
                && self.qq_ws_url.trim().is_empty()
                && self.qq_onebot_config_path.trim().is_empty()
                && self.qq_token_env.trim().is_empty()
            {
                api.probe_qq_gateway();
            } else {
                api.probe_qq_gateway_with_options(
                    non_empty(&self.qq_http_url),
                    non_empty(&self.qq_ws_url),
                    non_empty(&self.qq_onebot_config_path),
                    non_empty(&self.qq_token_env),
                );
            }
        }
    }

    /// 消费 `ApiExtEvent` 并更新事件中心数据，返回可选 Toast `(消息, ok)`。
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) -> Option<(String, bool)> {
        match ev {
            ApiExtEvent::AurabotStatus(res) => {
                self.refreshing = false;
                match res {
                    Ok(st) => {
                        self.aurabot = Some(st.clone());
                        self.last_error = None;
                    }
                    Err(e) => self.last_error = Some(e.clone()),
                }
                None
            }

            ApiExtEvent::AurabotRustStatus(res) => {
                self.aurabot_studio.busy = false;
                self.refreshing = false;
                match res {
                    Ok(val) => {
                        let available = val
                            .get("available")
                            .and_then(Value::as_bool)
                            .unwrap_or_else(|| {
                                val.get("ok").and_then(Value::as_bool).unwrap_or(true)
                            });
                        if available {
                            let body = val.get("status").unwrap_or(val);
                            let cfg_path = body
                                .get("configPath")
                                .or_else(|| body.pointer("/paths/config"))
                                .or_else(|| val.get("configPath"))
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            let data_dir = body
                                .get("dataDir")
                                .or_else(|| val.get("dataDir"))
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            if let Some(parsed) = parse_aurabot_rust_status_value(val) {
                                self.aurabot_studio.apply_remote_status(parsed);
                            } else {
                                self.aurabot_studio.status.engine = "rust-v2.5".to_string();
                                self.aurabot_studio.status.ok = true;
                            }
                            self.aurabot_studio.update_truth_paths(cfg_path, data_dir);
                            if let Some(cfg_v) = body.get("config").or_else(|| val.get("config")) {
                                if let Ok(pub_cfg) =
                                    serde_json::from_value::<AurabotPublicConfigView>(cfg_v.clone())
                                {
                                    self.aurabot_studio.apply_remote_config(pub_cfg);
                                }
                            }
                        } else {
                            self.aurabot_studio.status.ok = false;
                            self.aurabot_studio.status.mode = "offline".to_string();
                        }
                    }
                    Err(_) => {
                        self.aurabot_studio.status.ok = false;
                        self.aurabot_studio.status.mode = "offline".to_string();
                    }
                }
                None
            }

            ApiExtEvent::AurabotRustConfig(res) => {
                self.aurabot_studio.busy = false;
                if let Ok(val) = res {
                    if val.get("available").and_then(Value::as_bool) != Some(false) {
                        let cfg_path = val
                            .get("configPath")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        let data_dir = val
                            .get("dataDir")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        self.aurabot_studio.update_truth_paths(cfg_path, data_dir);
                        let cfg_node = val.get("config").unwrap_or(val);
                        match serde_json::from_value::<AurabotPublicConfigView>(cfg_node.clone()) {
                            Ok(pub_cfg) => {
                                self.aurabot_studio.apply_remote_config(pub_cfg);
                            }
                            Err(e) => {
                                self.aurabot_studio
                                    .set_notice(format!("AuraBot 配置解析失败：{e}"), true);
                            }
                        }
                    }
                }
                None
            }

            ApiExtEvent::AurabotRustConfigSaved(res) => {
                self.aurabot_studio.busy = false;
                match res {
                    Ok(val) => {
                        let cfg_path = val
                            .get("configPath")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        let data_dir = val
                            .get("dataDir")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        self.aurabot_studio.update_truth_paths(cfg_path, data_dir);
                        let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false)
                            && val.get("available").and_then(Value::as_bool) != Some(false);
                        if ok {
                            let parsed_cfg = val.get("config").and_then(|cfg_node| {
                                serde_json::from_value::<AurabotPublicConfigView>(cfg_node.clone())
                                    .ok()
                            });
                            self.aurabot_studio.commit_saved_config(parsed_cfg);
                            if self.aurabot_studio.wizard_finish_pending_connect {
                                self.aurabot_studio.wizard_finish_pending_connect = false;
                                self.aurabot_studio.wizard_open = false;
                                self.pending_wizard_connect = true;
                                self.sub_tab = EventsSubTab::AurabotQq;
                                let notice =
                                    "新手引导配置已落盘，正在自动发起 QQ / OneBot 一键打通..."
                                        .to_string();
                                self.aurabot_studio.set_notice(notice.clone(), false);
                                Some((notice, true))
                            } else {
                                let notice = match self.aurabot_studio.config_path.as_deref() {
                                    Some(p) => format!("AuraBot 配置已真实落盘生效 ({p})"),
                                    None => "AuraBot 配置已保存生效".to_string(),
                                };
                                self.aurabot_studio.set_notice(notice.clone(), false);
                                Some((notice, true))
                            }
                        } else if self.aurabot_studio.finish_failed_save() {
                            self.aurabot_studio.wizard_finish_pending_connect = false;
                            let err = val
                                .get("error")
                                .or_else(|| val.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("保存配置失败（后端引擎返回失败）")
                                .to_string();
                            self.aurabot_studio.last_save_error = Some(err.clone());
                            self.aurabot_studio.set_notice(err.clone(), true);
                            Some((err, false))
                        } else {
                            self.aurabot_studio.wizard_finish_pending_connect = false;
                            None
                        }
                    }
                    Err(e) => {
                        self.aurabot_studio.wizard_finish_pending_connect = false;
                        if self.aurabot_studio.finish_failed_save() {
                            let msg = format!("保存 AuraBot 配置失败: {e}");
                            self.aurabot_studio.last_save_error = Some(msg.clone());
                            self.aurabot_studio.set_notice(msg.clone(), true);
                            Some((msg, false))
                        } else {
                            None
                        }
                    }
                }
            }

            ApiExtEvent::AurabotRustPersonas(res) => {
                if let Ok(val) = res {
                    if let Some(parsed) = parse_aurabot_personas_lenient(&val) {
                        if !parsed.is_empty() {
                            self.aurabot_studio.personas = parsed;
                            let cur = val
                                .get("current")
                                .or_else(|| val.pointer("/data/current"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if !cur.is_empty() {
                                self.aurabot_studio.draft_config.persona.current = cur.clone();
                                if !self.aurabot_studio.persona_dirty {
                                    self.aurabot_studio.select_persona(&cur);
                                }
                            }
                        }
                    }
                }
                None
            }

            ApiExtEvent::AurabotRustPersonaSaved(res) => match res {
                Ok(val) if val.get("ok").and_then(Value::as_bool) == Some(true) => {
                    let cfg_path = val
                        .get("configPath")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let data_dir = val
                        .get("dataDir")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    self.aurabot_studio.update_truth_paths(cfg_path, data_dir);
                    self.aurabot_studio.persona_dirty = false;
                    self.aurabot_studio.last_save_error = None;
                    self.aurabot_studio.last_save_succeeded_at = Some(std::time::Instant::now());
                    self.aurabot_studio
                        .set_notice("人格卡已保存并落盘同步", false);
                    self.pending_aurabot_refresh = true;
                    Some(("人格卡已保存并落盘同步".to_string(), true))
                }
                Ok(val) => {
                    let msg = val
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("保存人格卡失败")
                        .to_string();
                    self.aurabot_studio.set_notice(msg.clone(), true);
                    Some((msg, false))
                }
                Err(e) => {
                    let msg = format!("保存人格卡失败: {e}");
                    self.aurabot_studio.set_notice(msg.clone(), true);
                    Some((msg, false))
                }
            },

            ApiExtEvent::AurabotRustSimulate(res) => {
                self.aurabot_studio.sim_busy = false;
                match res {
                    Ok(val) if val.get("ok").and_then(Value::as_bool) == Some(true) => {
                        match serde_json::from_value::<AurabotSimulateResult>(val.clone()) {
                            Ok(mut parsed) => {
                                // 优先采用后端权威返回的 titleFilterVerdict；仅当后端未返回时才由前端本地兜底预演
                                if parsed.title_filter_verdict.is_empty() {
                                    let target_title =
                                        self.aurabot_studio.draft_config.title_filter.title.trim();
                                    let sim_title = self.aurabot_studio.sim_sender_title.trim();
                                    if self.aurabot_studio.draft_config.title_filter.enabled
                                        && !target_title.is_empty()
                                        && sim_title == target_title
                                    {
                                        let allowed_at = self.aurabot_studio.sim_mentioned
                                            && self
                                                .aurabot_studio
                                                .draft_config
                                                .title_filter
                                                .allow_at;
                                        parsed.title_filter_verdict =
                                            crate::aurabot_ui::state::TitleFilterVerdict {
                                                evaluated: true,
                                                applies: true,
                                                ignored: !allowed_at,
                                                from_filtered_title: Some(
                                                    target_title.to_string(),
                                                ),
                                                reason: if allowed_at {
                                                    format!(
                                                        "命中受控头衔「{target_title}」：显式 @ 按双冷却放行 1 次（出站剥反 @/引用）"
                                                    )
                                                } else {
                                                    format!("命中受控头衔「{target_title}」：将被头衔过滤器静默拦截")
                                                },
                                            };
                                    }
                                }
                                self.aurabot_studio.sim_result = Some(parsed);
                                self.aurabot_studio
                                    .set_notice("离线推演完成（零真 QQ 发送）", false);
                                None
                            }
                            Err(err) => {
                                let msg = format!("离线推演响应反序列化失败: {err}");
                                self.aurabot_studio.set_notice(msg.clone(), true);
                                Some((msg, false))
                            }
                        }
                    }
                    Ok(val) => {
                        let msg = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("离线推演暂不可用（Rust 微内核未启动）")
                            .to_string();
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                    Err(e) => {
                        let msg = format!("离线推演请求失败: {e}");
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::AurabotRustLogs(res) => {
                if let Ok(val) = res {
                    if let Some(arr) = val.get("runtimeLogs").and_then(Value::as_array) {
                        self.aurabot_studio.runtime_logs = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect();
                    }
                    if let Some(entries) = val.get("entries") {
                        if let Ok(parsed) = serde_json::from_value::<
                            Vec<crate::aurabot_ui::state::AurabotRuntimeLogItem>,
                        >(entries.clone())
                        {
                            self.aurabot_studio.runtime_log_entries = parsed;
                        }
                    }
                    if let Some(counts) = val.get("counts") {
                        if let Ok(parsed) = serde_json::from_value::<
                            crate::aurabot_ui::state::AurabotLogCounts,
                        >(counts.clone())
                        {
                            self.aurabot_studio.runtime_log_counts = parsed;
                        }
                    }
                    if let Some(lf) = val.get("logFile").and_then(Value::as_str) {
                        self.aurabot_studio.runtime_log_file = Some(lf.to_string());
                    }
                    if let Some(chats) = val.get("chatLogs") {
                        if let Ok(rows) =
                            serde_json::from_value::<Vec<AurabotLogEntry>>(chats.clone())
                        {
                            self.aurabot_studio.chat_logs = rows;
                        }
                    }
                }
                None
            }

            ApiExtEvent::AurabotRustUsage(res) => {
                if let Ok(val) = res {
                    if let Some(usage_view) = parse_aurabot_rust_usage_value(val) {
                        self.aurabot_studio.usage = usage_view;
                    }
                }
                None
            }

            ApiExtEvent::AurabotRustStickers(res) => {
                if let Ok(val) = res {
                    if val.get("ok").and_then(Value::as_bool) != Some(false) {
                        self.aurabot_studio.stickers = parse_aurabot_stickers_value(val);
                    }
                }
                None
            }

            ApiExtEvent::AurabotRustModules(res) => {
                if let Ok(val) = res {
                    if val.get("ok").and_then(Value::as_bool) != Some(false) {
                        let mods = parse_aurabot_modules_value(val);
                        if !mods.is_empty() {
                            self.aurabot_studio.modules = mods;
                            self.aurabot_studio.sync_modules_from_config();
                        }
                    }
                }
                None
            }

            ApiExtEvent::AurabotRustTtsTest(res) => {
                self.aurabot_studio.tts_test_busy = false;
                match res {
                    Ok(val) if val.get("ok").and_then(Value::as_bool) == Some(true) => {
                        let engine = val
                            .get("engine")
                            .and_then(Value::as_str)
                            .unwrap_or(self.aurabot_studio.draft_config.voice.engine.as_str());
                        let bytes = val
                            .get("bytes")
                            .or_else(|| val.get("audioBytes"))
                            .and_then(Value::as_u64);
                        let msg = if let Some(m) = val.get("message").and_then(Value::as_str) {
                            m.to_string()
                        } else if let Some(b) = bytes {
                            format!("TTS 试听合成成功（引擎: {engine} · 音频 {b} 字节）")
                        } else {
                            format!("TTS 试听合成成功（引擎: {engine}）")
                        };
                        self.aurabot_studio.tts_test_result = Some(msg.clone());
                        self.aurabot_studio.set_notice(msg.clone(), false);
                        Some((msg, true))
                    }
                    Ok(val) => {
                        let msg = val
                            .get("error")
                            .or_else(|| val.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("TTS 试听合成失败")
                            .to_string();
                        self.aurabot_studio.tts_test_result = Some(format!("失败: {msg}"));
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                    Err(e) => {
                        let msg = format!("TTS 试听请求失败: {e}");
                        self.aurabot_studio.tts_test_result = Some(msg.clone());
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::AurabotRustBackup(res) => {
                self.aurabot_studio.backup_busy = false;
                match res {
                    Ok(val) if val.get("ok").and_then(Value::as_bool) == Some(true) => {
                        let pretty =
                            serde_json::to_string_pretty(val).unwrap_or_else(|_| val.to_string());
                        self.aurabot_studio.last_backup_preview = Some(pretty);
                        self.aurabot_studio
                            .set_notice("已生成脱敏配置与用量备份快照（零明文密钥）", false);
                        Some(("已导出 AuraBot 脱敏备份快照".to_string(), true))
                    }
                    Ok(val) => {
                        let msg = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("导出备份失败")
                            .to_string();
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                    Err(e) => {
                        let msg = format!("导出备份失败: {e}");
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::AurabotAction { action, result } => {
                self.aurabot_action_busy = false;
                if action == "test_send" {
                    self.aurabot_studio.test_send_busy = false;
                }
                match result {
                    Ok(r) => {
                        if r.ok {
                            self.pending_aurabot_refresh = true;
                            if action == "snowluma_start" || action == "snowluma_attach" {
                                self.pending_snowluma_reprobe = true;
                            }
                        }
                        let default_msg = match action.as_str() {
                            "persona_use" => "已切换 AuraBot 活跃人格",
                            "modules_reload" => "已重新加载 AuraBot 扩展模块",
                            "snowluma_start" => "已触发 SnowLuma 启动",
                            "snowluma_stop" => "已触发 SnowLuma 停止",
                            "snowluma_attach" => "已触发 SnowLuma 附着注入 QQ",
                            "test_send" => "已触发 AuraBot 测试消息发送给主人",
                            _ => "AuraBot 操作已执行",
                        };
                        let msg = r
                            .message
                            .clone()
                            .or_else(|| r.error.clone())
                            .unwrap_or_else(|| default_msg.to_string());
                        if action == "test_send" {
                            self.aurabot_studio.test_send_result = Some(msg.clone());
                        }
                        self.aurabot_studio.set_notice(msg.clone(), !r.ok);
                        Some((msg, r.ok))
                    }
                    Err(e) => {
                        let msg = format!("AuraBot 操作失败: {e}");
                        if action == "test_send" {
                            self.aurabot_studio.test_send_result = Some(msg.clone());
                        }
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::QqProbe(res) => {
                self.probe_busy = false;
                match res {
                    Ok(p) => {
                        let (label, ok_flag) = qq_status_meta(Some(p));
                        self.qq_probe = Some(p.clone());
                        self.last_error = p.error.clone();
                        Some((format!("QQ 网关探测完成: {label}"), ok_flag))
                    }
                    Err(e) => {
                        self.last_error = Some(e.clone());
                        Some((format!("探测 QQ 网关失败: {e}"), false))
                    }
                }
            }

            ApiExtEvent::QqConnect(res) => {
                self.connect_busy = false;
                // 安全红线：无论成功失败，提交回执后立即清空前端临时 Token 缓冲
                self.qq_token_input.clear();
                self.qq_show_token = false;
                match res {
                    Ok(r) => {
                        if let Some(p) = &r.probe {
                            self.qq_probe = Some(p.clone());
                        }
                        self.qq_connect = Some(r.clone());
                        if r.ok {
                            self.pending_post_connect_refresh = true;
                        }
                        let msg = if !r.hint.is_empty() {
                            r.hint.clone()
                        } else if let Some(err) = &r.error {
                            err.clone()
                        } else if r.connected {
                            "QQ / OneBot 通道已一键打通".to_string()
                        } else {
                            "已执行 QQ 通道打通检查".to_string()
                        };
                        Some((msg, r.ok && r.connected))
                    }
                    Err(e) => {
                        self.last_error = Some(e.clone());
                        Some((format!("一键打通 QQ 失败: {e}"), false))
                    }
                }
            }

            ApiExtEvent::Waker(res) => {
                self.refreshing = false;
                match res {
                    Ok(w) => {
                        self.waker = Some(w.clone());
                        None
                    }
                    Err(e) => {
                        self.last_error = Some(e.clone());
                        Some((format!("读取唤醒台账失败: {e}"), false))
                    }
                }
            }

            ApiExtEvent::WakerDecided { key, result } => {
                if self.waker_busy_key.as_deref() == Some(key.as_str()) {
                    self.waker_busy_key = None;
                }
                match result {
                    Ok(r) if r.ok => {
                        if key == WAKER_DRILL_KEY {
                            self.waker_filter = WakerViewFilter::Act;
                            return Some((
                                "已生成安全演练唤醒（进入待拍板视图，可验证拍板流转）".to_string(),
                                true,
                            ));
                        }
                        self.waker_notes.remove(key);
                        let next_stage = r
                            .event
                            .as_ref()
                            .and_then(|v| v.get("stage"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if let Some(w) = &mut self.waker {
                            w.views.act.retain(|it| it.key != *key);
                            w.counts.act = w.views.act.len();
                            if next_stage != "auditing" && next_stage != "stuck" {
                                w.views.audit.retain(|it| it.key != *key);
                                w.counts.audit = w.views.audit.len();
                            }
                            if next_stage != "blocked" {
                                w.views.blocked.retain(|it| it.key != *key);
                                w.counts.blocked = w.views.blocked.len();
                            }
                        }
                        let msg = match next_stage {
                            "done" => "已批准放行并写入唤醒台账（已完成）",
                            "blocked" => "已拒绝拦截并写入唤醒台账（已拦截）",
                            "auditing" => "已转入唤醒台账审计队列（审计）",
                            "held" => "已搁置并写入唤醒台账",
                            _ => "已写入唤醒台账拍板决定",
                        };
                        Some((msg.to_string(), true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "唤醒拍板失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("唤醒拍板失败: {e}"), false)),
                }
            }

            ApiExtEvent::Questions(res) => {
                self.refreshing = false;
                if let Ok(q) = res {
                    self.questions = Some(q.clone());
                }
                None
            }

            ApiExtEvent::QuestionAnswered { id, result } => {
                if self.answering_id.as_deref() == Some(id.as_str()) {
                    self.answering_id = None;
                }
                match result {
                    Ok(r) if r.ok => {
                        self.question_drafts.remove(id);
                        if let Some(qs) = &mut self.questions {
                            if let Some(pos) = qs.open.iter().position(|x| x.id == *id) {
                                let mut item = qs.open.remove(pos);
                                item.status = "answered".to_string();
                                item.answered_at =
                                    r.answered_at.clone().or_else(|| r.recorded_at.clone());
                                qs.answered.insert(0, item);
                            }
                        }
                        Some(("已提交问题回答".to_string(), true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "提交回答失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("提交回答失败: {e}"), false)),
                }
            }

            ApiExtEvent::Events(res) => {
                self.refreshing = false;
                match res {
                    Ok(e) => {
                        self.events = Some(e.clone());
                        self.events_error = None;
                    }
                    Err(err) => {
                        self.events_error = Some(err.clone());
                        self.last_error = Some(format!("加载事件总线失败: {err}"));
                    }
                }
                None
            }

            ApiExtEvent::Outbox(res) => {
                self.refreshing = false;
                if let Ok(o) = res {
                    self.outbox = Some(o.clone());
                }
                None
            }

            ApiExtEvent::AurabotRustMood(res) => {
                match res {
                    Ok(val) if val.get("ok").and_then(Value::as_bool) != Some(false) => {
                        self.aurabot_studio.mood_state = Some(val.clone());
                        self.aurabot_studio.mood_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Ready;
                        None
                    }
                    Ok(val) => {
                        let msg = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("读取统一情绪状态失败")
                            .to_string();
                        self.aurabot_studio.mood_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Disconnected;
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                    Err(e) => {
                        let msg = format!("统一情绪状态请求失败: {e}");
                        self.aurabot_studio.mood_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Disconnected;
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::AurabotRustDiary(res) => {
                match res {
                    Ok(val) if val.get("ok").and_then(Value::as_bool) != Some(false) => {
                        let empty = val
                            .get("state")
                            .and_then(|s| s.get("history"))
                            .and_then(Value::as_array)
                            .map(|a| a.is_empty())
                            .unwrap_or(true);
                        self.aurabot_studio.diary_state = Some(val.clone());
                        self.aurabot_studio.diary_load_state = if empty {
                            crate::aurabot_ui::state::AsyncSlotState::Empty
                        } else {
                            crate::aurabot_ui::state::AsyncSlotState::Ready
                        };
                        None
                    }
                    Ok(val) => {
                        let msg = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("读取日记状态失败")
                            .to_string();
                        self.aurabot_studio.diary_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Disconnected;
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                    Err(e) => {
                        self.aurabot_studio.diary_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Disconnected;
                        let msg = format!("日记状态请求失败: {e}");
                        self.aurabot_studio.set_notice(msg.clone(), true);
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::AurabotRustReload(res) => match res {
                Ok(val) if val.get("ok").and_then(Value::as_bool) == Some(true) => {
                    if let Some(cfg_node) = val.get("config") {
                        if let Ok(pub_cfg) =
                            serde_json::from_value::<AurabotPublicConfigView>(cfg_node.clone())
                        {
                            self.aurabot_studio.apply_remote_config(pub_cfg);
                        }
                    }
                    let msg = "已从磁盘强制重载 AuraBot 配置".to_string();
                    self.aurabot_studio.set_notice(msg.clone(), false);
                    Some((msg, true))
                }
                Ok(val) => {
                    let msg = val
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("重载 AuraBot 配置失败")
                        .to_string();
                    self.aurabot_studio.set_notice(msg.clone(), true);
                    Some((msg, false))
                }
                Err(e) => {
                    let msg = format!("重载 AuraBot 配置失败: {e}");
                    self.aurabot_studio.set_notice(msg.clone(), true);
                    Some((msg, false))
                }
            },

            ApiExtEvent::AurabotRustCapabilities(res) => {
                match res {
                    Ok(val) if val.get("ok").and_then(Value::as_bool) != Some(false) => {
                        self.aurabot_studio.capabilities_state = Some(val.clone());
                        self.aurabot_studio.capabilities_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Ready;
                        None
                    }
                    _ => {
                        self.aurabot_studio.capabilities_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Disconnected;
                        None
                    }
                }
            }

            ApiExtEvent::AurabotQqOverview(res) => {
                match res {
                    Ok(val) if val.get("ok").and_then(Value::as_bool) != Some(false) => {
                        self.aurabot_studio.qq_state = Some(val.clone());
                        self.aurabot_studio.qq_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Ready;
                        None
                    }
                    _ => {
                        self.aurabot_studio.qq_load_state =
                            crate::aurabot_ui::state::AsyncSlotState::Disconnected;
                        None
                    }
                }
            }

            ApiExtEvent::PresenceStatus(res) => {
                self.refreshing = false;
                match res {
                    Ok(st) => {
                        self.presence_status = Some(st.clone());
                        self.presence_legacy_fallback = false;
                        self.presence_error = None;
                    }
                    Err(PresenceFetchError::NotFound) => {
                        self.presence_status = None;
                        self.presence_legacy_fallback = true;
                        self.presence_error = None;
                    }
                    Err(err) => {
                        self.presence_legacy_fallback = false;
                        self.presence_error = Some(err.clone());
                    }
                }
                None
            }

            _ => None,
        }
    }
}

/// Parses both the legacy persona array and the newer nested response shape.
/// Null collections and null body aliases are ignored so valid fallback keys win.
fn parse_aurabot_personas_lenient(value: &Value) -> Option<Vec<AurabotPersonaView>> {
    fn find_list(value: &Value, depth: usize) -> Option<&Vec<Value>> {
        if depth > 4 {
            return None;
        }
        if let Some(items) = value.get("personas").and_then(Value::as_array) {
            return Some(items);
        }
        for key in ["data", "result", "payload", "value"] {
            if let Some(child) = value.get(key) {
                if let Some(items) = find_list(child, depth + 1) {
                    return Some(items);
                }
            }
        }
        value.as_array()
    }
    let items = find_list(value, 0)?;
    Some(
        items
            .iter()
            .filter_map(|item| {
                let object = item.as_object()?;
                let string = |keys: &[&str]| {
                    keys.iter().find_map(|key| {
                        object
                            .get(*key)
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    })
                };
                let tags = object
                    .get("tags")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let body = string(&["body", "content", "prompt"])
                    .unwrap_or_default()
                    .to_owned();
                let id = string(&["id", "personaId", "key"])
                    .unwrap_or_default()
                    .to_owned();
                let name = string(&["name", "title"]).unwrap_or(&id).to_owned();
                let chars = object
                    .get("chars")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
                    .unwrap_or_else(|| body.chars().count());
                Some(AurabotPersonaView {
                    id,
                    name,
                    tags,
                    body,
                    chars,
                })
            })
            .collect(),
    )
}

/// 渲染原生事件、唤醒、拍板与 AuraBot 原生工坊中心（彻底移除任何外部浏览器跳转）。
pub fn render_events_panel(ui: &mut Ui, api: &ApiHub, state: &mut EventsPanelState, elapsed: f32) {
    state.ensure_loaded(api);
    state.flush_pending_refresh(api);

    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .id_salt("events_panel_main_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 进入 AuraBot 原生工坊时隐藏外层多余标题头与摘要条，仅保留单行 30px 无框光刃子页切条，
            // 直接给 AuraBot 左导航 + 右画布释放 >200px 纵向视野。
            if state.sub_tab == EventsSubTab::AurabotPanel {
                render_aurabot_minimal_subtab_bar(ui, api, state);
                render_presence_error_banner_if_any(ui, state);
                render_aurabot_studio_tab(ui, api, state, elapsed);
            } else {
                render_events_toolbar(ui, api, state, elapsed);
                render_presence_error_banner_if_any(ui, state);
                render_compact_events_summary_bar(ui, api, state, elapsed);
                ui.add_space(8.0);

                match state.sub_tab {
                    EventsSubTab::AurabotPanel => {
                        // 工具栏可能在同一帧将 sub_tab 切至 AurabotPanel；直接安全渲染并在下一帧切换为极简顶栏，严禁 unreachable!() 闪退
                        render_aurabot_studio_tab(ui, api, state, elapsed);
                        ui.ctx().request_repaint();
                    }
                    EventsSubTab::AurabotQq => render_aurabot_qq_tab(ui, api, state, elapsed),
                    EventsSubTab::Waker => render_waker_tab(ui, api, state, elapsed),
                    EventsSubTab::Questions => render_questions_tab(ui, api, state, elapsed),
                    EventsSubTab::BusOutbox => render_bus_outbox_tab(ui, api, state, elapsed),
                }
            }

            ui.add_space(16.0);
        });
}

/// AuraBot 工坊激活时的极简 30px 无框光刃切换条（隐藏外层多余头，零框中框）。
fn render_aurabot_minimal_subtab_bar(ui: &mut Ui, api: &ApiHub, state: &mut EventsPanelState) {
    let tp = active_palette();
    let font_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
    let mut chosen: Option<EventsSubTab> = None;

    let bar = ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        for tab in EventsSubTab::ALL {
            let active = state.sub_tab == tab;
            let font = FontId::proportional(font_px);
            let galley = ui
                .painter()
                .layout_no_wrap(tab.label_zh().to_string(), font.clone(), tp.text_primary);
            let w = (galley.size().x + 18.0).max(56.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
            if ui.is_rect_visible(rect) {
                if active || resp.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(3),
                        palette::with_alpha(tab.accent(), if active { 20 } else { 10 }),
                    );
                }
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    tab.label_zh(),
                    font,
                    if active {
                        tp.text_primary
                    } else {
                        tp.text_secondary
                    },
                );
                if active {
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            pos2(rect.left() + 5.0, rect.bottom() - 2.0),
                            vec2((rect.width() - 10.0).max(8.0), 2.0),
                        ),
                        CornerRadius::ZERO,
                        tab.accent(),
                    );
                }
            }
            if resp.clicked() {
                chosen = Some(tab);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            render_presence_lease_compact_pill(ui, state);
        });
    });
    let r = bar.response.rect;
    ui.painter().line_segment(
        [pos2(r.left(), r.bottom() + 1.0), pos2(r.right(), r.bottom() + 1.0)],
        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 140)),
    );
    crate::spotlight_tour::record_module_subtab_rect(ui.ctx(), r);
    ui.add_space(4.0);

    if let Some(tab) = chosen {
        state.sub_tab = tab;
        match tab {
            EventsSubTab::AurabotPanel => state.dispatch_aurabot_rust_refresh(api),
            EventsSubTab::AurabotQq => {
                api.fetch_aurabot_status();
                api.probe_qq_gateway();
            }
            EventsSubTab::Waker => api.fetch_waker(),
            EventsSubTab::Questions => api.fetch_questions(),
            EventsSubTab::BusOutbox => {
                api.fetch_events();
                api.fetch_outbox();
            }
        }
    }
}

/// 统一提取当前活跃的灵犀单通道入站租约条目（优先 `GET /api/presence/status`，
/// 回退检查 `aurabot/events/outbox.presenceLease`；均无则返回 `None`）。
fn resolve_active_presence_lease(
    state: &EventsPanelState,
    now_ms: i64,
) -> Option<PresenceLeaseItem> {
    if let Some(ref ps) = state.presence_status {
        if let Some(ref leases) = ps.leases {
            if let Some(active) = leases.items.iter().find(|l| l.is_active_at(now_ms)) {
                return Some(active.clone());
            }
            if let Some(first) = leases.items.first() {
                return Some(first.clone());
            }
        }
        if let Some(ref direct) = ps.presence_lease {
            return Some(direct.clone());
        }
    }
    let fallback_val = state
        .events
        .as_ref()
        .and_then(|e| e.presence_lease.as_ref())
        .or_else(|| {
            state
                .outbox
                .as_ref()
                .and_then(|o| o.presence_lease.as_ref())
        })
        .or_else(|| {
            state
                .aurabot
                .as_ref()
                .and_then(|a| a.presence_lease.as_ref())
        });
    fallback_val.and_then(|v| serde_json::from_value::<PresenceLeaseItem>(v.clone()).ok())
}

/// 在工具栏下方按需渲染 Presence 错误横幅，绝不撑爆 40px 顶部工具栏。
fn render_presence_error_banner_if_any(ui: &mut Ui, state: &EventsPanelState) {
    let Some(ref err) = state.presence_error else {
        return;
    };
    let tp = active_palette();
    Frame::NONE
        .fill(palette::mix_color(tp.bg_card, tp.semantic_err, 0.14, 232))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.semantic_err, 175),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                mini_badge(ui, "Presence 异常", tp.semantic_err);
                ui.label(
                    RichText::new(err.display_zh())
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_primary),
                );
            });
        });
    ui.add_space(6.0);
}

/// 顶部工具栏右侧使用的极简租约微胶囊（1 枚短标签 + 悬停完整租约详情，零碰撞）。
fn render_presence_lease_compact_pill(ui: &mut Ui, state: &EventsPanelState) {
    let tp = active_palette();
    let now_ms = crate::models::unix_now_ms();
    let has_new_presence = state.presence_status.is_some();
    let snapshot_stale = state
        .presence_status
        .as_ref()
        .is_some_and(|ps| ps.is_stale_snapshot_at(now_ms, 60_000));
    let lease_opt = resolve_active_presence_lease(state, now_ms);

    let (label, detail, col) = if let Some(ref err) = state.presence_error {
        (
            "租约异常".to_string(),
            format!("Presence 状态拉取失败：{}", err.display_zh()),
            tp.semantic_err,
        )
    } else if let Some(lease) = lease_opt {
        let expired_or_stale = lease.is_stale_at(now_ms) || snapshot_stale;
        let (st_short, st_full, st_col) = if expired_or_stale {
            if lease.is_expired_at(now_ms) {
                ("租约过期", "stale 已过期 (已实时降级)", tp.semantic_err)
            } else if snapshot_stale {
                ("快照陈旧", "stale 快照已陈旧", tp.semantic_warn)
            } else {
                ("租约陈旧", "stale 过期", tp.semantic_err)
            }
        } else if lease.is_active_at(now_ms) {
            ("租约活跃", "active 持有中", tp.semantic_ok)
        } else if lease.state.eq_ignore_ascii_case("released") {
            ("已释放", "released 已释放", tp.text_muted)
        } else {
            ("未租约", "unleased 未租约", tp.semantic_warn)
        };
        let ws_txt = match lease.transport_connected {
            Some(true) if !expired_or_stale => "WS 连通",
            Some(false) if !expired_or_stale => "WS 未连通",
            _ => "WS 未知",
        };
        (
            format!("{st_short} #{}", lease.effective_epoch()),
            format!(
                "单通道入站租约: {st_full}\nowner: {} · epoch: #{} · ch: {} · {ws_txt}",
                lease.effective_owner(),
                lease.effective_epoch(),
                if lease.channel_id.trim().is_empty() {
                    "-"
                } else {
                    lease.channel_id.as_str()
                }
            ),
            st_col,
        )
    } else if has_new_presence {
        let ps = state.presence_status.as_ref().unwrap();
        let state_txt = if ps.state.trim().is_empty() {
            "unconfigured"
        } else {
            ps.state.as_str()
        };
        (
            format!("灵犀:{state_txt}"),
            format!("Presence 状态: {state_txt}"),
            if snapshot_stale {
                tp.semantic_warn
            } else {
                tp.text_muted
            },
        )
    } else if state.presence_legacy_fallback {
        (
            "旧版兼容".to_string(),
            "旧版兼容视图 · HTTP 404 (Core 未启用 /api/presence/status)".to_string(),
            tp.semantic_warn,
        )
    } else {
        (
            "同步租约中".to_string(),
            "正在拉取 Presence 单租约状态...".to_string(),
            tp.text_muted,
        )
    };
    ui.scope(|ui| {
        mini_badge(ui, &label, col);
    })
    .response
    .on_hover_text(detail);
}

/// 渲染单通道入站租约状态徽章（实时按 `expiresAt`/`checkedAt` 降级过期态）或诚实错误/404 旧版兼容横幅。
#[allow(dead_code)]
fn render_presence_lease_badge_strip(ui: &mut Ui, state: &EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    let now_ms = crate::models::unix_now_ms();
    let has_new_presence = state.presence_status.is_some();
    let snapshot_stale = state
        .presence_status
        .as_ref()
        .is_some_and(|ps| ps.is_stale_snapshot_at(now_ms, 60_000));
    let lease_opt = resolve_active_presence_lease(state, now_ms);

    if let Some(ref err) = state.presence_error {
        Frame::NONE
            .fill(palette::mix_color(tp.bg_card, tp.semantic_err, 0.14, 232))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.semantic_err, 175),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    mini_badge(ui, "Presence 异常", tp.semantic_err);
                    ui.label(
                        RichText::new(err.display_zh())
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_primary),
                    );
                });
            });
        ui.add_space(6.0);
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        if let Some(lease) = lease_opt {
            let expired_or_stale = lease.is_stale_at(now_ms) || snapshot_stale;
            let (st_label, st_col, pulsing) = if expired_or_stale {
                if lease.is_expired_at(now_ms) {
                    ("stale 已过期 (已实时降级)", tp.semantic_err, false)
                } else if snapshot_stale {
                    ("stale 快照已陈旧", tp.semantic_warn, false)
                } else {
                    ("stale 过期", tp.semantic_err, false)
                }
            } else if lease.is_active_at(now_ms) {
                ("active 持有中", tp.semantic_ok, true)
            } else if lease.state.eq_ignore_ascii_case("released") {
                ("released 已释放", tp.text_muted, false)
            } else {
                ("unleased 未租约", tp.semantic_warn, false)
            };
            status_beacon(
                ui,
                &format!("单通道入站租约: {st_label}"),
                st_col,
                pulsing,
                elapsed,
            );
            mini_badge(
                ui,
                &format!("owner: {}", lease.effective_owner()),
                tp.accent_secondary,
            );
            mini_badge(
                ui,
                &format!("epoch: #{}", lease.effective_epoch()),
                tp.accent_primary,
            );
            if !lease.channel_id.trim().is_empty() {
                mini_badge(ui, &format!("ch: {}", lease.channel_id), tp.semantic_info);
            }
            if !expired_or_stale {
                if let Some(tc) = lease.transport_connected {
                    if tc {
                        mini_badge(ui, "WS 连通", tp.semantic_ok);
                    } else {
                        mini_badge(ui, "WS 未连通", tp.semantic_warn);
                    }
                }
            }
        } else if has_new_presence {
            let ps = state.presence_status.as_ref().unwrap();
            let (active_cnt, stale_cnt) = if let Some(ref ls) = ps.leases {
                if !ls.items.is_empty() {
                    let a = ls
                        .items
                        .iter()
                        .filter(|l| l.is_active_at(now_ms) && !snapshot_stale)
                        .count();
                    let s = ls
                        .items
                        .iter()
                        .filter(|l| l.is_stale_at(now_ms) || snapshot_stale)
                        .count();
                    (a, s)
                } else if snapshot_stale {
                    (0, ls.active.saturating_add(ls.stale))
                } else {
                    (ls.active, ls.stale)
                }
            } else {
                (0, 0)
            };
            let col = if stale_cnt > 0 || snapshot_stale {
                tp.semantic_warn
            } else if active_cnt > 0 {
                tp.semantic_ok
            } else {
                tp.text_muted
            };
            let badge_txt = format!(
                "单通道入站租约: active={active_cnt} stale={stale_cnt} (state={}{})",
                if ps.state.trim().is_empty() {
                    "unconfigured"
                } else {
                    ps.state.as_str()
                },
                if snapshot_stale {
                    " · 快照已陈旧"
                } else {
                    ""
                }
            );
            mini_badge(ui, &badge_txt, col);
        } else if state.presence_legacy_fallback {
            mini_badge(
                ui,
                "旧版兼容视图 · HTTP 404 (Core 未启用 /api/presence/status)",
                tp.semantic_warn,
            );
        } else if state.presence_error.is_none() {
            mini_badge(ui, "正在拉取 Presence 单租约状态...", tp.text_muted);
        }
    });
}

/// JOUSKA 雾港信号台无框细线英雄总览带（大号等宽计数 + 诚实未取证态 + 一键钻取）。
fn render_compact_events_summary_bar(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    _elapsed: f32,
) {
    let tp = active_palette();
    let waker_opt = state.waker.as_ref().map(|w| w.counts.act);
    let open_q_opt = state.questions.as_ref().map(|q| q.open.len());

    let (ab_val, ab_sub, ab_col) = match &state.aurabot {
        Some(ab) if ab.ready => (
            "就绪".to_string(),
            ab.mode.clone().unwrap_or_else(|| "native".to_string()),
            tp.semantic_ok,
        ),
        Some(ab) if ab.unconfigured == Some(true) => (
            "未配置".to_string(),
            "待打通网关".to_string(),
            tp.text_muted,
        ),
        Some(ab) if ab.error.as_deref().map(|s| !s.is_empty()).unwrap_or(false) => (
            "异常".to_string(),
            truncate_chars(ab.error.as_deref().unwrap_or(""), 16),
            tp.semantic_err,
        ),
        Some(ab) => (
            ab.state.clone().unwrap_or_else(|| "待机".to_string()),
            ab.mode.clone().unwrap_or_else(|| "builtin".to_string()),
            tp.semantic_warn,
        ),
        None => ("未取证".to_string(), "待拉取".to_string(), tp.text_muted),
    };

    let (qq_val, _qq_col) = qq_status_badge_color(state.qq_probe.as_ref());
    let event_opt = state.events.as_ref().map(|e| {
        e.ingress
            .as_ref()
            .and_then(|ig| ig.events.as_ref())
            .map(|b| b.total as usize)
            .unwrap_or(e.recent.len())
    });
    let outbox_cnt = state
        .outbox
        .as_ref()
        .map(|o| {
            o.stats
                .as_ref()
                .map(|s| s.sent as usize)
                .unwrap_or(o.recent.len())
        })
        .unwrap_or(0);

    let hero_cells: [(&str, String, String, Color32, EventsSubTab); 4] = [
        (
            "01  待决唤醒",
            waker_opt
                .map(|v| format!("{v:02}"))
                .unwrap_or_else(|| "未取证".to_string()),
            match waker_opt {
                Some(v) if v > 0 => "需要拍板".to_string(),
                Some(_) => "队列清空".to_string(),
                None => "点击拉取唤醒台账".to_string(),
            },
            match waker_opt {
                Some(v) if v > 0 => tp.semantic_warn,
                Some(_) => tp.semantic_ok,
                None => tp.text_muted,
            },
            EventsSubTab::Waker,
        ),
        (
            "02  待答问题",
            open_q_opt
                .map(|v| format!("{v:02}"))
                .unwrap_or_else(|| "未取证".to_string()),
            match open_q_opt {
                Some(v) if v > 0 => "ask_user 等待中".to_string(),
                Some(_) => "无阻塞提问".to_string(),
                None => "点击查看提问".to_string(),
            },
            match open_q_opt {
                Some(v) if v > 0 => tp.semantic_err,
                Some(_) => tp.accent_secondary,
                None => tp.text_muted,
            },
            EventsSubTab::Questions,
        ),
        (
            "03  近期事件",
            event_opt
                .map(|v| format!("{v:02}"))
                .unwrap_or_else(|| "未取证".to_string()),
            format!("出站 {outbox_cnt} · QQ {qq_val}"),
            if event_opt.is_some() {
                tp.accent_primary
            } else {
                tp.text_muted
            },
            EventsSubTab::BusOutbox,
        ),
        (
            "04  自动化工坊",
            ab_val,
            ab_sub,
            ab_col,
            EventsSubTab::AurabotPanel,
        ),
    ];

    let avail_w = ui.available_width().max(240.0);
    let cols = if avail_w >= 620.0 { 4 } else { 2 };
    let rows = if cols == 4 { 1 } else { 2 };
    let hero_h = if rows == 1 { 64.0 } else { 124.0 };
    let (hero_rect, _) = ui.allocate_exact_size(vec2(avail_w, hero_h), Sense::hover());
    let p = ui.painter();
    let hero_cr = if tp.use_chamfer {
        CornerRadius::same(2)
    } else {
        CornerRadius::same(tp.chip_radius().max(6))
    };
    p.rect_filled(
        hero_rect,
        hero_cr,
        palette::with_alpha(tp.surface_0, if tp.is_light { 210 } else { 172 }),
    );
    p.rect_stroke(
        hero_rect,
        hero_cr,
        Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 130)),
        egui::StrokeKind::Inside,
    );

    let cell_w = hero_rect.width() / cols as f32;
    let cell_h = hero_rect.height() / rows as f32;
    let mut jump_tab: Option<EventsSubTab> = None;
    for (idx, (kicker, val, sub, accent, target_tab)) in hero_cells.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cell = egui::Rect::from_min_size(
            pos2(
                hero_rect.left() + col as f32 * cell_w,
                hero_rect.top() + row as f32 * cell_h,
            ),
            vec2(cell_w, cell_h),
        );
        let active = state.sub_tab == *target_tab;
        let resp = ui.interact(
            cell,
            ui.id().with(("events_hero_cell", idx)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if active || resp.hovered() {
            ui.painter().rect_filled(
                cell.shrink(2.0),
                CornerRadius::same(if tp.use_chamfer { 2 } else { 4 }),
                palette::with_alpha(*accent, if active { 20 } else { 12 }),
            );
        }
        if resp.has_focus() {
            crate::ui_kit::paint_focus_ring(ui.painter(), cell.shrink(1.0), 4.0, &tp);
        }
        if col > 0 {
            ui.painter().line_segment(
                [pos2(cell.left(), cell.top() + 10.0), pos2(cell.left(), cell.bottom() - 10.0)],
                Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 110)),
            );
        }
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                pos2(cell.left() + 8.0, cell.top() + 2.0),
                vec2(if active { (cell.width() - 16.0).max(16.0) } else { 18.0 }, 2.5),
            ),
            CornerRadius::same(1),
            *accent,
        );
        ui.painter().text(
            pos2(cell.left() + 12.0, cell.top() + 15.0),
            Align2::LEFT_CENTER,
            *kicker,
            FontId::monospace(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            tp.text_muted,
        );
        ui.painter().text(
            pos2(cell.left() + 12.0, cell.top() + 36.0),
            Align2::LEFT_CENTER,
            val.as_str(),
            FontId::monospace(crate::theme::scaled_px(17.5)),
            *accent,
        );
        ui.painter().text(
            pos2(cell.left() + 12.0, cell.bottom() - 10.0),
            Align2::LEFT_CENTER,
            truncate_chars(sub, 22),
            FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            tp.text_secondary,
        );
        if resp.clicked() {
            jump_tab = Some(*target_tab);
        }
    }

    if let Some(tab) = jump_tab {
        state.sub_tab = tab;
        match tab {
            EventsSubTab::AurabotPanel => state.dispatch_aurabot_rust_refresh(api),
            EventsSubTab::AurabotQq => {
                api.fetch_aurabot_status();
                api.probe_qq_gateway();
            }
            EventsSubTab::Waker => api.fetch_waker(),
            EventsSubTab::Questions => api.fetch_questions(),
            EventsSubTab::BusOutbox => {
                api.fetch_events();
                api.fetch_outbox();
            }
        }
    }
    ui.add_space(4.0);
    crate::ui_kit::stitch_divider(ui, &tp);
}

fn render_events_toolbar(ui: &mut Ui, api: &ApiHub, state: &mut EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    let tabs: Vec<_> = EventsSubTab::ALL
        .iter()
        .map(|tab| (tab.label_zh(), state.sub_tab == *tab, tab.accent()))
        .collect();
    let mut chosen = None;
    let tb_resp = ui.scope(|ui| {
        chosen = crate::ui_kit::compact_toolbar_header(
            ui,
            &tp,
            IconKind::Butterfly,
            "灵犀",
            &tabs,
            tp.accent_highlight,
            elapsed,
            |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.refreshing {
                        "同步中"
                    } else {
                        "刷新"
                    },
                    tp.accent_secondary,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    state.refresh_all(api);
                }
                render_presence_lease_compact_pill(ui, state);
            },
        );
    });
    crate::spotlight_tour::record_module_subtab_rect(ui.ctx(), tb_resp.response.rect);
    if let Some(idx) = chosen {
        if let Some(tab) = EventsSubTab::ALL.get(idx).copied() {
            state.sub_tab = tab;
            match tab {
                EventsSubTab::AurabotPanel => state.dispatch_aurabot_rust_refresh(api),
                EventsSubTab::AurabotQq => {
                    api.fetch_aurabot_status();
                    api.probe_qq_gateway();
                }
                EventsSubTab::Waker => api.fetch_waker(),
                EventsSubTab::Questions => api.fetch_questions(),
                EventsSubTab::BusOutbox => {
                    api.fetch_events();
                    api.fetch_outbox();
                }
            }
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 1：内置 AuraBot 纯 Rust 原生工坊（直连 /api/aurabot/rust/api/*）
// ═════════════════════════════════════════════════════════════════════════════

fn render_aurabot_studio_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) {
    let dt = ui.ctx().input(|i| i.stable_dt);
    let qq_status = state
        .qq_probe
        .as_ref()
        .map(|p| p.status.as_str())
        .unwrap_or("unknown");
    let qq_hint = state
        .qq_probe
        .as_ref()
        .map(|p| p.hint.as_str())
        .unwrap_or("");
    let core_aurabot_state = state
        .aurabot
        .as_ref()
        .and_then(|a| a.state.as_deref())
        .unwrap_or("");
    let aurabot_status_ready = state.aurabot.as_ref().is_some_and(|a| {
        a.ready
            || a.state.as_deref().is_some_and(|s| {
                s.eq_ignore_ascii_case("ready")
                    || s.eq_ignore_ascii_case("connected")
                    || s.eq_ignore_ascii_case("online")
            })
    });
    let core_qq_connected =
        qq_status == "ready" || aurabot_status_ready || state.aurabot_studio.status.online;

    let ctx_info = AurabotContextInfo {
        elapsed,
        dt,
        qq_gateway_status: qq_status,
        qq_gateway_hint: qq_hint,
        qq_probe_busy: state.probe_busy,
        qq_connect_busy: state.connect_busy,
        core_qq_connected,
        core_aurabot_state,
    };

    if let Some(action) = render_aurabot_studio(ui, &mut state.aurabot_studio, &ctx_info) {
        match action {
            AurabotStudioAction::RefreshAll => {
                state.dispatch_aurabot_rust_refresh(api);
            }
            AurabotStudioAction::ToggleEnabled(v) => {
                state
                    .aurabot_studio
                    .begin_optimistic_save(Some(v), None, None, 1);
                api.save_aurabot_rust_config(json!({ "enabled": v }));
            }
            AurabotStudioAction::ToggleDryRun(v) => {
                let debug_next = if v { Some(false) } else { None };
                state
                    .aurabot_studio
                    .begin_optimistic_save(None, Some(v), debug_next, 1);
                let patch = if v {
                    json!({ "dryRun": true, "debug": false })
                } else {
                    json!({ "dryRun": false })
                };
                api.save_aurabot_rust_config(patch);
            }
            AurabotStudioAction::ToggleDebug(v) => {
                let dry_next = if v { Some(false) } else { None };
                state
                    .aurabot_studio
                    .begin_optimistic_save(None, dry_next, Some(v), 1);
                let patch = if v {
                    json!({ "debug": true, "dryRun": false })
                } else {
                    json!({ "debug": false })
                };
                api.save_aurabot_rust_config(patch);
            }
            AurabotStudioAction::SaveConfig(patch) => {
                state.aurabot_studio.begin_optimistic_save(
                    Some(state.aurabot_studio.draft_config.enabled),
                    Some(state.aurabot_studio.draft_config.dry_run),
                    Some(state.aurabot_studio.draft_config.debug),
                    1,
                );
                api.save_aurabot_rust_config(patch);
            }
            AurabotStudioAction::SavePersona {
                id,
                name,
                tags,
                body,
                activate,
            } => {
                // 单一纯 Rust 写盘权威：保存人设并在 activate=true 时原子写盘 config.json
                api.save_aurabot_rust_persona(json!({
                    "id": id,
                    "name": name,
                    "tags": tags,
                    "body": body,
                    "activate": activate,
                }));
            }
            AurabotStudioAction::SaveGroupPolicy(payload) => {
                state
                    .aurabot_studio
                    .begin_optimistic_save(None, None, None, 1);
                api.save_aurabot_rust_group_policy(payload);
            }
            AurabotStudioAction::SaveTitleFilter(payload) => {
                state
                    .aurabot_studio
                    .begin_optimistic_save(None, None, None, 1);
                api.save_aurabot_rust_title_filter(payload);
            }
            AurabotStudioAction::RunSimulate(req) => {
                state.aurabot_studio.sim_busy = true;
                if let Ok(payload) = serde_json::to_value(&req) {
                    api.run_aurabot_rust_simulate(payload);
                }
            }
            AurabotStudioAction::ExportBackup => {
                state.aurabot_studio.backup_busy = true;
                api.export_aurabot_rust_backup();
            }
            AurabotStudioAction::ProbeGateway => {
                state.sub_tab = EventsSubTab::AurabotQq;
                state.probe_busy = true;
                api.probe_qq_gateway();
            }
            AurabotStudioAction::ConnectGateway => {
                state.sub_tab = EventsSubTab::AurabotQq;
                if !state.connect_busy {
                    state.connect_busy = true;
                    api.connect_qq_one_click(build_qq_connect_payload(state));
                }
            }
            AurabotStudioAction::StartSnowLuma => {
                state.aurabot_action_busy = true;
                api.aurabot_snowluma_action("start");
            }
            AurabotStudioAction::StopSnowLuma => {
                state.aurabot_action_busy = true;
                api.aurabot_snowluma_action("stop");
            }
            AurabotStudioAction::AttachSnowLuma => {
                state.aurabot_action_busy = true;
                api.aurabot_snowluma_action("attach");
            }
            AurabotStudioAction::ReloadModules => {
                state.aurabot_action_busy = true;
                api.reload_aurabot_module(None);
            }
            AurabotStudioAction::TestTts(text) => {
                state.aurabot_studio.tts_test_busy = true;
                let mut payload = state.aurabot_studio.build_tts_test_payload();
                if !text.trim().is_empty() {
                    payload["text"] = Value::String(text.trim().to_string());
                }
                api.test_aurabot_tts_with_preview(payload);
            }
            AurabotStudioAction::TestSendOwner => {
                state.aurabot_action_busy = true;
                state.aurabot_studio.test_send_busy = true;
                api.aurabot_test_send(
                    non_empty(&state.aurabot_studio.draft_config.owner_qq),
                    Some("AuraBot 桌面端测试消息：QQ 出站通道连通正常！".to_string()),
                );
            }
            AurabotStudioAction::JumpToWaker => {
                state.sub_tab = EventsSubTab::Waker;
                api.fetch_waker();
            }
            AurabotStudioAction::ClearRuntimeLogs => {
                api.clear_aurabot_rust_logs();
                state
                    .aurabot_studio
                    .set_notice("已清空 AuraBot 运行日志并重新拉取", false);
            }
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 2：QQ / OneBot 一键打通（视觉焦点 Hero 暗玻璃横幅 + 4 步进度轨道）
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QqTrackStepState {
    Done,
    Active,
    Warn,
    Failed,
    Pending,
}

fn qq_hero_accent(probe: Option<&QqProbeResponse>) -> Color32 {
    let tp = active_palette();
    match probe.map(|p| p.status.as_str()) {
        Some("ready") => tp.semantic_ok,
        Some("not_logged_in") => tp.semantic_warn,
        Some("auth_failed") => tp.semantic_err,
        _ => tp.semantic_info,
    }
}

fn compute_qq_four_steps(state: &EventsPanelState) -> [QqTrackStepState; 4] {
    let probe = state.qq_probe.as_ref();
    let conn = state.qq_connect.as_ref();
    let ab_ready = state.aurabot.as_ref().map(|a| a.ready).unwrap_or(false);

    let step_result = |id: &str| -> Option<bool> {
        conn.and_then(|c| c.steps.iter().find(|s| s.id == id).map(|s| s.ok))
    };

    // 1. 端口探测
    let http_ok = probe
        .and_then(|p| p.http.as_ref())
        .map(|h| h.reachable)
        .unwrap_or(false);
    let ws_ok = probe
        .and_then(|p| p.ws.as_ref())
        .map(|w| w.reachable)
        .unwrap_or(false);
    let s1 = if http_ok || ws_ok {
        QqTrackStepState::Done
    } else if state.probe_busy || state.connect_busy {
        QqTrackStepState::Active
    } else if probe.is_some() {
        QqTrackStepState::Warn
    } else {
        QqTrackStepState::Pending
    };

    // 2. 鉴权核验
    let p_status = probe.map(|p| p.status.as_str()).unwrap_or("");
    let s2 = if p_status == "auth_failed" || step_result("inject_token_env") == Some(false) {
        QqTrackStepState::Failed
    } else if p_status == "ready"
        || (http_ok && probe.map(|p| p.has_token).unwrap_or(false) && p_status != "not_logged_in")
    {
        QqTrackStepState::Done
    } else if p_status == "not_logged_in" {
        QqTrackStepState::Warn
    } else if state.connect_busy && s1 == QqTrackStepState::Done {
        QqTrackStepState::Active
    } else {
        QqTrackStepState::Pending
    };

    // 3. 配置落盘
    let s3 = if step_result("write_config") == Some(false) {
        QqTrackStepState::Failed
    } else if step_result("write_config") == Some(true)
        || conn.map(|c| c.connected).unwrap_or(false)
        || (p_status == "ready" && ab_ready)
    {
        QqTrackStepState::Done
    } else if state.connect_busy && s2 == QqTrackStepState::Done {
        QqTrackStepState::Active
    } else {
        QqTrackStepState::Pending
    };

    // 4. 通道重连
    let recon_fail = step_result("reconnect_ingress") == Some(false)
        || step_result("refresh_outbox") == Some(false);
    let s4 = if recon_fail {
        QqTrackStepState::Failed
    } else if conn.map(|c| c.connected).unwrap_or(false) || (p_status == "ready" && ab_ready) {
        QqTrackStepState::Done
    } else if state.connect_busy && s3 == QqTrackStepState::Done {
        QqTrackStepState::Active
    } else {
        QqTrackStepState::Pending
    };

    [s1, s2, s3, s4]
}

fn render_qq_connect_step_track(ui: &mut Ui, state: &EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    const LABELS: [&str; 4] = ["1 端口探测", "2 鉴权核验", "3 配置落盘", "4 通道重连"];
    let states = compute_qq_four_steps(state);

    let total_w = ui.available_width().max(300.0);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 60.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let p = ui.painter();
    let tray_col = qq_hero_accent(state.qq_probe.as_ref());
    p.rect_filled(
        rect,
        CornerRadius::same(6),
        palette::with_alpha(tp.surface_1, if tp.is_light { 228 } else { 196 }),
    );
    p.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0_f32, palette::with_alpha(tray_col, 140)),
    );
    p.line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 120)),
    );

    let pad_x = (total_w * 0.10).clamp(36.0, 72.0);
    let span = (total_w - pad_x * 2.0).max(120.0);
    let node_y = rect.top() + 22.0;
    let label_y = rect.bottom() - 12.0;

    let centers: [egui::Pos2; 4] = [
        pos2(rect.left() + pad_x, node_y),
        pos2(rect.left() + pad_x + span / 3.0, node_y),
        pos2(rect.left() + pad_x + span * 2.0 / 3.0, node_y),
        pos2(rect.left() + pad_x + span, node_y),
    ];

    // 先画 3 段纯矢量进度连接线（零箭头字符）
    for i in 0..3 {
        let a = centers[i] + vec2(12.0, 0.0);
        let b = centers[i + 1] - vec2(12.0, 0.0);
        if b.x <= a.x {
            continue;
        }
        let seg_col = match (states[i], states[i + 1]) {
            (QqTrackStepState::Done, QqTrackStepState::Done) => {
                crate::theme::active_palette().semantic_ok
            }
            (QqTrackStepState::Done, QqTrackStepState::Active) => tp.accent_secondary,
            (QqTrackStepState::Done, QqTrackStepState::Warn) => {
                crate::theme::active_palette().semantic_warn
            }
            (QqTrackStepState::Done, QqTrackStepState::Failed) => {
                crate::theme::active_palette().semantic_err
            }
            _ => palette::with_alpha(tp.border_glass, 165),
        };
        if states[i] == QqTrackStepState::Done {
            p.line_segment(
                [a, b],
                Stroke::new(4.2_f32, palette::with_alpha(seg_col, 34)),
            );
        }
        p.line_segment([a, b], Stroke::new(1.8_f32, seg_col));
    }

    // 再画 4 枚状态节点与标题
    let pulse = 0.5 + 0.5 * (elapsed * 3.4).sin();
    for idx in 0..4 {
        let c = centers[idx];
        let st = states[idx];
        let col = match st {
            QqTrackStepState::Done => crate::theme::active_palette().semantic_ok,
            QqTrackStepState::Active => tp.accent_secondary,
            QqTrackStepState::Warn => crate::theme::active_palette().semantic_warn,
            QqTrackStepState::Failed => crate::theme::active_palette().semantic_err,
            QqTrackStepState::Pending => tp.text_muted,
        };

        if st == QqTrackStepState::Active {
            p.circle_filled(c, 13.0 + pulse * 3.5, palette::with_alpha(col, 48));
            p.circle_stroke(
                c,
                11.5 + pulse * 2.0,
                Stroke::new(1.1_f32, palette::with_alpha(col, 145)),
            );
        } else if st != QqTrackStepState::Pending {
            p.circle_filled(c, 12.2, palette::with_alpha(col, 36));
        }

        let node_fill = match st {
            QqTrackStepState::Done => palette::mix_color(tp.bg_elevated, col, 0.34, 245),
            QqTrackStepState::Active => palette::mix_color(tp.bg_elevated, col, 0.28, 245),
            QqTrackStepState::Warn | QqTrackStepState::Failed => {
                palette::mix_color(tp.bg_card, col, 0.24, 240)
            }
            QqTrackStepState::Pending => tp.bg_card,
        };
        p.circle_filled(c, 9.5, node_fill);
        p.circle_stroke(
            c,
            9.5,
            Stroke::new(
                1.2_f32,
                if st == QqTrackStepState::Pending {
                    tp.border_glass
                } else {
                    col
                },
            ),
            // circle_stroke takes Stroke
        );

        match st {
            QqTrackStepState::Done => {
                paint_icon(p, c, 10.5, IconKind::Check, tp.text_primary, elapsed);
            }
            QqTrackStepState::Failed => {
                paint_icon(p, c, 9.5, IconKind::Close, tp.text_primary, elapsed);
            }
            QqTrackStepState::Warn => {
                p.text(
                    c,
                    Align2::CENTER_CENTER,
                    "!",
                    FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                    tp.text_primary,
                );
            }
            _ => {
                p.text(
                    c,
                    Align2::CENTER_CENTER,
                    (idx + 1).to_string(),
                    FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                    if st == QqTrackStepState::Active {
                        tp.text_primary
                    } else {
                        tp.text_muted
                    },
                );
            }
        }

        let lbl_col = match st {
            QqTrackStepState::Done | QqTrackStepState::Active => tp.text_primary,
            QqTrackStepState::Warn => crate::theme::active_palette().semantic_warn,
            QqTrackStepState::Failed => crate::theme::active_palette().semantic_err,
            QqTrackStepState::Pending => tp.text_muted,
        };
        p.text(
            pos2(c.x, label_y),
            Align2::CENTER_CENTER,
            LABELS[idx],
            FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
            lbl_col,
        );
    }
}

fn render_aurabot_qq_tab(ui: &mut Ui, api: &ApiHub, state: &mut EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    let (qq_label, qq_col) = qq_status_badge_color(state.qq_probe.as_ref());
    let hero_accent = qq_hero_accent(state.qq_probe.as_ref());
    let qq_ready = state
        .qq_probe
        .as_ref()
        .map(|p| p.status == "ready")
        .unwrap_or(false);

    // ── 视觉焦点 Hero 暗玻璃横幅（随 4 态切换顶部氛围溢光 + 左侧极光径向辉晕 + 4 步进度轨道）──
    let hero_slot = ui.painter().add(Shape::Noop);
    let hero_inner = Frame::NONE
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(200.0));

            // 顶部 Hero 标题行（呼吸光晕星蝶徽标 + 主副标题 + 双信标）
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
                let breath = 0.5 + 0.5 * (elapsed * 2.1).sin();
                paint_radial_glow(
                    ui.painter(),
                    ir.center(),
                    24.0 + breath * 6.0,
                    hero_accent,
                    (46.0 + 26.0 * breath) as u8,
                );
                ui.painter().circle_filled(
                    ir.center(),
                    16.5,
                    palette::mix_color(tp.bg_card, hero_accent, 0.22, 232),
                );
                ui.painter().circle_stroke(
                    ir.center(),
                    16.5,
                    Stroke::new(1.1_f32, palette::with_alpha(hero_accent, 175)),
                );
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    20.0,
                    IconKind::Butterfly,
                    hero_accent,
                    elapsed,
                );

                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            crate::ui_kit::bold_text("Aurabot Native 与 QQ / OneBot 一键打通中心", 16.0, tp.text_primary),
                        );
                        status_beacon(ui, qq_label, qq_col, qq_ready, elapsed);
                        if let Some(ab) = &state.aurabot {
                            let ab_txt = if ab.ready {
                                format!(
                                    "Aurabot {} 就绪",
                                    ab.mode.as_deref().unwrap_or("native")
                                )
                            } else {
                                format!(
                                    "Aurabot: {}",
                                    ab.state.as_deref().unwrap_or("待初始化")
                                )
                            };
                            status_beacon(
                                ui,
                                &ab_txt,
                                if ab.ready {
                                    tp.accent_secondary
                                } else {
                                    tp.text_muted
                                },
                                ab.ready,
                                elapsed,
                            );
                        }
                    });
                    ui.add_space(3.0);
                    let hint_text = state
                        .qq_probe
                        .as_ref()
                        .map(|p| p.hint.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            state
                                .aurabot
                                .as_ref()
                                .and_then(|a| a.reason.as_deref())
                                .filter(|s| !s.is_empty())
                        })
                        .unwrap_or("点击「一键探测 QQ 网关」以只读检查本地 OneBot HTTP 与正向 WebSocket 连通性。");
                    ui.label(
                        RichText::new(hint_text)
                            .size(12.5)
                            .color(tp.text_secondary),
                    );
                });
            });

            ui.add_space(12.0);
            // 4 步精致发光进度轨道：1 端口探测 -> 2 鉴权核验 -> 3 配置落盘 -> 4 通道重连
            render_qq_connect_step_track(ui, state, elapsed);

            // HTTP & WS 双向探诊指标
            if let Some(probe) = &state.qq_probe {
                ui.add_space(12.0);
                ui.columns(3, |cols| {
                    // HTTP 网关
                    let http_ok = probe.http.as_ref().map(|h| h.reachable).unwrap_or(false);
                    let http_col = if http_ok {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    };
                    sub_metric_card(
                        &mut cols[0],
                        "OneBot HTTP 出站",
                        if http_ok { "已连通" } else { "未连通" },
                        &probe
                            .http
                            .as_ref()
                            .map(|h| {
                                format!(
                                    "{} ({} ms)",
                                    if h.url.is_empty() { "--" } else { h.url.as_str() },
                                    h.latency_ms
                                )
                            })
                            .unwrap_or_else(|| "--".to_string()),
                        http_col,
                    );

                    // 正向 WS
                    let ws_ok = probe.ws.as_ref().map(|w| w.reachable).unwrap_or(false);
                    let ws_col = if ws_ok {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    };
                    sub_metric_card(
                        &mut cols[1],
                        "OneBot 正向 WS 入站",
                        if ws_ok { "已连通" } else { "未连通" },
                        &probe
                            .ws
                            .as_ref()
                            .map(|w| {
                                format!(
                                    "{} ({} ms)",
                                    if w.url.is_empty() { "--" } else { w.url.as_str() },
                                    w.latency_ms
                                )
                            })
                            .unwrap_or_else(|| "--".to_string()),
                        ws_col,
                    );

                    // 登录与鉴权
                    let logged_in = probe.login.as_ref().map(|l| l.logged_in).unwrap_or(false);
                    let login_col = if logged_in {
                        crate::theme::active_palette().semantic_info
                    } else {
                        crate::theme::active_palette().semantic_warn
                    };
                    let login_val = if logged_in {
                        probe
                            .login
                            .as_ref()
                            .map(|l| {
                                if !l.nickname.is_empty() {
                                    l.nickname.clone()
                                } else {
                                    "QQ 已在线".to_string()
                                }
                            })
                            .unwrap_or_else(|| "已登录".to_string())
                    } else {
                        "尚未登录".to_string()
                    };
                    let token_note = if probe.has_token {
                        format!(
                            "凭据来源: {} ({})",
                            probe.token_source,
                            if probe.token_env.is_empty() {
                                "内存注入"
                            } else {
                                probe.token_env.as_str()
                            }
                        )
                    } else {
                        "未检测到 Token 凭据".to_string()
                    };
                    sub_metric_card(&mut cols[2], "QQ 登录与鉴权", &login_val, &token_note, login_col);
                });
            }

            ui.add_space(14.0);
            let sep_y = ui.cursor().min.y;
            let sx = ui.cursor().min.x;
            paint_fading_hairline(
                ui.painter(),
                sx + 8.0,
                sx + ui.available_width() - 8.0,
                sep_y,
                1.0,
                palette::mix_color(tp.border_glass, hero_accent, 0.36, 118),
            );
            ui.add_space(12.0);

            // 主操作胶囊行
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::SearchEcho),
                    if state.probe_busy {
                        "探测中..."
                    } else {
                        "一键探测 QQ 网关"
                    },
                    crate::theme::active_palette().semantic_info,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.probe_busy
                {
                    state.probe_busy = true;
                    if state.qq_http_url.trim().is_empty()
                        && state.qq_ws_url.trim().is_empty()
                        && state.qq_onebot_config_path.trim().is_empty()
                        && state.qq_token_env.trim().is_empty()
                    {
                        api.probe_qq_gateway();
                    } else {
                        api.probe_qq_gateway_with_options(
                            non_empty(&state.qq_http_url),
                            non_empty(&state.qq_ws_url),
                            non_empty(&state.qq_onebot_config_path),
                            non_empty(&state.qq_token_env),
                        );
                    }
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    if state.connect_busy {
                        "正在打通通道..."
                    } else {
                        "一键打通 QQ / OneBot 连接"
                    },
                    crate::theme::active_palette().semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.connect_busy
                {
                    state.connect_busy = true;
                    api.connect_qq_one_click(build_qq_connect_payload(state));
                }

                let is_gateway_offline = state
                    .qq_probe
                    .as_ref()
                    .is_some_and(|p| p.status == "gateway_offline")
                    || state
                        .qq_connect
                        .as_ref()
                        .is_some_and(|c| !c.connected && c.status == "gateway_offline");
                if is_gateway_offline {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Play),
                        if state.aurabot_action_busy {
                            "正在启动 SnowLuma..."
                        } else {
                            "启动 SnowLuma 网关"
                        },
                        crate::theme::active_palette().semantic_warn,
                        true,
                        elapsed,
                    )
                    .on_hover_text("检测到本地 OneBot 网关未启动，一键拉起 SnowLuma 并在启动后自动复探 QQ 连接")
                    .clicked()
                        && !state.aurabot_action_busy
                    {
                        state.aurabot_action_busy = true;
                        api.aurabot_snowluma_action("start");
                    }
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    if state.show_advanced_qq {
                        "收起高级参数"
                    } else {
                        "高级连接参数 (可选覆盖)"
                    },
                    crate::theme::active_palette().accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.show_advanced_qq = !state.show_advanced_qq;
                }
            });

            // 可折叠高级参数区（零嵌套描边卡片，仅顶部分隔线 + 轻内边距）
            if state.show_advanced_qq {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                Frame::NONE
                    .inner_margin(Margin::symmetric(4, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                "全部字段均为可选项。留空时由后端自动从现有 config.json 或标准回环端口探测；Token 仅注入进程内存环境变量，绝不落盘明文。",
                            )
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                        );
                        ui.add_space(9.0);

                        ui.columns(2, |cols| {
                            labeled_input(
                                &mut cols[0],
                                "可选 HTTP 网关地址 (httpUrl)",
                                &mut state.qq_http_url,
                                "留空自动探测，例如 http://127.0.0.1:3000",
                                false,
                            );
                            labeled_input(
                                &mut cols[1],
                                "可选正向 WS 地址 (wsUrl)",
                                &mut state.qq_ws_url,
                                "留空自动探测，例如 ws://127.0.0.1:3001",
                                false,
                            );
                        });
                        ui.add_space(8.0);
                        ui.columns(2, |cols| {
                            labeled_input(
                                &mut cols[0],
                                "可选 OneBot 配置文件路径 (onebotConfigPath)",
                                &mut state.qq_onebot_config_path,
                                "留空不读取外部文件，例如 <dir>/onebot.json",
                                false,
                            );
                            labeled_input(
                                &mut cols[1],
                                "可选 Token 环境变量名 (tokenEnv)",
                                &mut state.qq_token_env,
                                "默认 AGENT_SOUL_ONEBOT_TOKEN",
                                false,
                            );
                        });
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new("可选临时 Access Token (仅内存注入)")
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_secondary),
                            );
                            if mini_toggle_chip(
                                ui,
                                if state.qq_show_token { "隐藏明文" } else { "显示输入" },
                                state.qq_show_token,
                                crate::theme::active_palette().semantic_warn,
                            )
                            .clicked()
                            {
                                state.qq_show_token = !state.qq_show_token;
                            }
                        });
                        ui.add_space(4.0);
                        Frame::NONE
                            .fill(tp.bg_card)
                            .stroke(Stroke::new(1.0_f32, tp.border_glass))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(9, 6))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.qq_token_input)
                                        .frame(false)
                                        .password(!state.qq_show_token)
                                        .hint_text("仅在网关返回 401/403 时填写，提交后自动清空")
                                        .desired_width(f32::INFINITY),
                                );
                            });
                        ui.add_space(9.0);
                        toggle_pill_switch(
                            ui,
                            &mut state.qq_force_write,
                            "网关未就绪时仍强制写入配置 (forceWrite)",
                            crate::theme::active_palette().semantic_warn,
                        );
                    });
            }
        });

    let hero_rect = hero_inner.response.rect;
    let hero_fill = palette::mix_color(tp.bg_glass_strong, hero_accent, 0.065, 236);
    paint_glass_panel_into_slot(
        ui.painter(),
        hero_slot,
        hero_rect,
        16.0,
        hero_fill,
        hero_accent,
        true,
    );
    // 顶部强氛围溢光丝，突出 Hero 四态视觉焦点
    if hero_rect.width() > 60.0 {
        paint_fading_hairline(
            ui.painter(),
            hero_rect.left() + 22.0,
            hero_rect.right() - 22.0,
            hero_rect.top() + 1.4,
            1.8,
            palette::with_alpha(hero_accent, 185),
        );
    }

    // ── 分步打通结果与下一步中文指引 ─────────────────────────────────────────
    if let Some(conn) = &state.qq_connect {
        ui.add_space(12.0);
        let accent = if conn.ok && conn.connected {
            crate::theme::active_palette().semantic_ok
        } else if conn.status == "not_logged_in" {
            crate::theme::active_palette().semantic_warn
        } else {
            crate::theme::active_palette().semantic_err
        };
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    16.0,
                    if conn.connected {
                        IconKind::Check
                    } else {
                        IconKind::Warn
                    },
                    accent,
                    elapsed,
                );
                ui.label(crate::ui_kit::bold_text(
                    "QQ / OneBot 一键打通执行轨迹",
                    14.0,
                    tp.text_primary,
                ));
                status_beacon(
                    ui,
                    if conn.connected {
                        "打通成功"
                    } else {
                        "待处理"
                    },
                    accent,
                    conn.connected,
                    elapsed,
                );
            });

            if !conn.steps.is_empty() {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                for (i, step) in conn.steps.iter().enumerate() {
                    let scol = if step.ok {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_err
                    };
                    if i > 0 {
                        ui.add_space(2.0);
                        ui.separator();
                        ui.add_space(3.0);
                    }
                    ui.horizontal_wrapped(|ui| {
                        let (ir, _) =
                            ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ir.center(),
                            13.5,
                            if step.ok {
                                IconKind::Check
                            } else {
                                IconKind::Error
                            },
                            scol,
                            elapsed,
                        );
                        ui.label(crate::ui_kit::bold_text(
                            format!("{}. {}", i + 1, qq_step_title_zh(&step.id)),
                            12.5,
                            scol,
                        ));
                        ui.label(
                            RichText::new(step.detail.as_str())
                                .size(12.5)
                                .color(tp.text_primary),
                        );
                        });
                }
            }

            ui.add_space(8.0);
            let next_guide = qq_next_action_guide_zh(&conn.next_action, &conn.hint);
            accent_item_card(ui, accent, |ui| {
                ui.label(crate::ui_kit::bold_text(
                    "下一步指引",
                    crate::theme::scaled_px(crate::theme::type_scale::CAPTION),
                    accent,
                ));
                ui.add_space(3.0);
                ui.label(RichText::new(next_guide).size(12.5).color(tp.text_primary));
            });
        });
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 2：唤醒台账 (Waker)
// ═════════════════════════════════════════════════════════════════════════════

const WAKER_DRILL_KEY: &str = "__drill__";

fn build_waker_drill_request() -> WakerDecideRequest {
    WakerDecideRequest {
        key: WAKER_DRILL_KEY.to_string(),
        decision: Some("drill".to_string()),
        charter: None,
        charter_note: None,
        note: Some("桌面端人工触发台账全链路安全演练".to_string()),
    }
}

fn build_waker_approve_request(
    key: &str,
    note: Option<String>,
    from_blocked: bool,
) -> WakerDecideRequest {
    WakerDecideRequest {
        key: key.to_string(),
        decision: Some("resume".to_string()),
        charter: Some("pass".to_string()),
        charter_note: if from_blocked {
            Some("桌面端人工复核解封放行".to_string())
        } else {
            None
        },
        note,
    }
}

fn build_waker_audit_request(key: &str, note: Option<String>) -> WakerDecideRequest {
    WakerDecideRequest {
        key: key.to_string(),
        decision: Some("audit".to_string()),
        charter: Some("ask".to_string()),
        charter_note: Some("桌面端转入人工审计复核".to_string()),
        note,
    }
}

fn build_waker_block_request(key: &str, note: Option<String>) -> WakerDecideRequest {
    let reason = note
        .clone()
        .unwrap_or_else(|| "桌面端人工拒绝拦截".to_string());
    WakerDecideRequest {
        key: key.to_string(),
        decision: Some("block".to_string()),
        charter: Some("block".to_string()),
        charter_note: Some(reason),
        note,
    }
}

fn waker_stage_label_zh(stage: &str) -> &str {
    match stage {
        "pending" => "待处理",
        "woken" => "待拍板",
        "done" => "已完成",
        "held" => "已搁置",
        "auditing" => "待审计",
        "stuck" => "唤醒超时",
        "blocked" => "已拦截",
        other => other,
    }
}

fn waker_charter_label_zh(charter: &str) -> &str {
    match charter {
        "pass" => "宪章放行",
        "ask" => "宪章待审",
        "block" => "宪章拦截",
        "unchecked" => "未经审核",
        other => other,
    }
}

fn waker_decision_label_zh(decision: &str) -> &str {
    match decision {
        "resume" => "批准放行",
        "hold" => "搁置/拦截",
        "audit" => "转入审计",
        other => other,
    }
}

fn render_waker_tab(ui: &mut Ui, api: &ApiHub, state: &mut EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    glass_section_box(ui, tp.semantic_warn, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "唤醒台账五视图",
                14.0,
                tp.text_primary,
            ));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                for f in WakerViewFilter::ALL {
                    let cnt = state
                        .waker
                        .as_ref()
                        .map(|w| match f {
                            WakerViewFilter::Act => w.counts.act,
                            WakerViewFilter::Done => w.counts.done,
                            WakerViewFilter::Audit => w.counts.audit,
                            WakerViewFilter::Auto => w.counts.auto,
                            WakerViewFilter::Blocked => w.counts.blocked,
                        })
                        .unwrap_or(0);
                    let label = format!("{} ({cnt})", f.label_zh());
                    let chip_accent = if f == WakerViewFilter::Blocked && cnt > 0 {
                        tp.semantic_err
                    } else {
                        tp.semantic_warn
                    };
                    if mini_toggle_chip(ui, &label, state.waker_filter == f, chip_accent).clicked()
                    {
                        state.waker_filter = f;
                    }
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新台账",
                    tp.semantic_warn,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_waker();
                }
                let drill_busy = state.waker_busy_key.as_deref() == Some(WAKER_DRILL_KEY);
                if action_pill_button(
                    ui,
                    Some(IconKind::Play),
                    if drill_busy {
                        "演练中..."
                    } else {
                        "演练唤醒"
                    },
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !drill_busy
                {
                    state.waker_busy_key = Some(WAKER_DRILL_KEY.to_string());
                    api.decide_waker(build_waker_drill_request());
                }
            });
        });

        ui.add_space(12.0);

        let items: Vec<WakerItem> = state
            .waker
            .as_ref()
            .map(|w| match state.waker_filter {
                WakerViewFilter::Act => w.views.act.clone(),
                WakerViewFilter::Done => w.views.done.clone(),
                WakerViewFilter::Audit => w.views.audit.clone(),
                WakerViewFilter::Auto => w.views.auto.clone(),
                WakerViewFilter::Blocked => w.views.blocked.clone(),
            })
            .unwrap_or_default();

        if items.is_empty() {
            let reason = state
                .waker
                .as_ref()
                .and_then(|w| w.why.as_deref())
                .filter(|s| !s.is_empty())
                .unwrap_or("当前筛选视图下暂无唤醒记录。");
            ui.label(RichText::new(reason).size(12.5).color(tp.text_muted));
            if let Some(w) = state.waker.as_ref() {
                let non_empty_others: Vec<(WakerViewFilter, usize)> = WakerViewFilter::ALL
                    .into_iter()
                    .filter(|f| *f != state.waker_filter)
                    .filter_map(|f| {
                        let cnt = match f {
                            WakerViewFilter::Act => w.counts.act,
                            WakerViewFilter::Done => w.counts.done,
                            WakerViewFilter::Audit => w.counts.audit,
                            WakerViewFilter::Auto => w.counts.auto,
                            WakerViewFilter::Blocked => w.counts.blocked,
                        };
                        if cnt > 0 {
                            Some((f, cnt))
                        } else {
                            None
                        }
                    })
                    .collect();
                if !non_empty_others.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("其他视图已有记录，可点击直达：")
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                        for (f, cnt) in non_empty_others {
                            let jump_label = format!("查看{} ({cnt})", f.label_zh());
                            let jump_accent = if f == WakerViewFilter::Blocked {
                                tp.semantic_err
                            } else {
                                tp.semantic_warn
                            };
                            if mini_toggle_chip(ui, &jump_label, false, jump_accent).clicked() {
                                state.waker_filter = f;
                            }
                        }
                    });
                }
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new("提示：点击右上角「演练唤醒」可写入一条安全测试记录，用于现场验证批准放行、转审计、拒绝拦截与持久化闭环。")
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_muted),
            );
            return;
        }

        let mut decide_req: Option<WakerDecideRequest> = None;
        for item in &items {
            let is_blocked_view = state.waker_filter == WakerViewFilter::Blocked
                || item.stage.as_deref() == Some("blocked")
                || item.charter.as_deref() == Some("block");
            let can_decide = matches!(
                state.waker_filter,
                WakerViewFilter::Act | WakerViewFilter::Audit | WakerViewFilter::Blocked
            );
            let accent = if is_blocked_view {
                tp.semantic_err
            } else if state.waker_filter == WakerViewFilter::Act
                || state.waker_filter == WakerViewFilter::Audit
            {
                tp.semantic_warn
            } else {
                tp.accent_secondary
            };
            accent_item_card(ui, accent, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::ui_kit::bold_text(
                        if item.title.is_empty() {
                            item.key.as_str()
                        } else {
                            item.title.as_str()
                        },
                        14.0,
                        tp.text_primary,
                    ));
                    if let Some(tier) = item.tier.as_deref().filter(|s| !s.is_empty()) {
                        mini_badge(ui, tier, tp.accent_primary);
                    }
                    if let Some(stage) = item.stage.as_deref().filter(|s| !s.is_empty()) {
                        mini_badge(ui, waker_stage_label_zh(stage), accent);
                    }
                    if let Some(charter) = item.charter.as_deref().filter(|s| !s.is_empty()) {
                        let charter_col = match charter {
                            "pass" => tp.semantic_ok,
                            "block" => tp.semantic_err,
                            "ask" => tp.semantic_warn,
                            _ => tp.text_muted,
                        };
                        mini_badge(ui, waker_charter_label_zh(charter), charter_col);
                    }
                    if let Some(dec) = item.decision.as_deref().filter(|s| !s.is_empty()) {
                        let dec_col = if dec == "resume" {
                            tp.semantic_ok
                        } else if is_blocked_view {
                            tp.semantic_err
                        } else {
                            tp.semantic_warn
                        };
                        mini_badge(ui, waker_decision_label_zh(dec), dec_col);
                    }
                });
                ui.add_space(5.0);
                let meta_line = format!(
                    "键: {}  |  来源: {}  |  时间: {}",
                    item.key,
                    item.from.as_deref().unwrap_or("--"),
                    item.t.as_deref().unwrap_or("--")
                );
                ui.label(
                    RichText::new(meta_line)
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .monospace()
                        .color(tp.text_muted),
                );
                if let Some(charter_note) = item
                    .charter_note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    ui.add_space(5.0);
                    let prefix = if is_blocked_view {
                        "拦截原因: "
                    } else {
                        "宪章说明: "
                    };
                    let note_col = if is_blocked_view {
                        tp.semantic_err
                    } else {
                        tp.text_secondary
                    };
                    ui.label(
                        RichText::new(format!("{prefix}{charter_note}"))
                            .size(12.5)
                            .color(note_col),
                    );
                }
                if let Some(note) = item
                    .note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("拍板备注: {note}"))
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                }

                if can_decide {
                    ui.add_space(9.0);
                    let note_buf = state.waker_notes.entry(item.key.clone()).or_default();
                    let hint = if state.waker_filter == WakerViewFilter::Blocked {
                        "可选复核理由（推翻拦截放行时写入）..."
                    } else {
                        "可选拍板或拦截理由..."
                    };
                    ui.horizontal_wrapped(|ui| {
                        Frame::NONE
                            .fill(tp.bg_input)
                            .stroke(Stroke::new(1.0_f32, tp.border_glass))
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(Margin::symmetric(9, 6))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(note_buf)
                                        .frame(false)
                                        .hint_text(hint)
                                        .desired_width(220.0),
                                );
                            });
                        let busy = state.waker_busy_key.as_deref() == Some(item.key.as_str());
                        let approve_label = if busy {
                            "提交中..."
                        } else if state.waker_filter == WakerViewFilter::Blocked {
                            "人工复核放行"
                        } else {
                            "批准放行"
                        };
                        if action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            approve_label,
                            tp.semantic_ok,
                            true,
                            elapsed,
                        )
                        .clicked()
                            && !busy
                        {
                            decide_req = Some(build_waker_approve_request(
                                &item.key,
                                non_empty(note_buf),
                                state.waker_filter == WakerViewFilter::Blocked,
                            ));
                        }
                        if state.waker_filter != WakerViewFilter::Audit {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Warn),
                                "转审计",
                                tp.semantic_warn,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !busy
                            {
                                decide_req =
                                    Some(build_waker_audit_request(&item.key, non_empty(note_buf)));
                            }
                        }
                        if state.waker_filter != WakerViewFilter::Blocked {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "拒绝拦截",
                                tp.semantic_err,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !busy
                            {
                                decide_req =
                                    Some(build_waker_block_request(&item.key, non_empty(note_buf)));
                            }
                        }
                    });
                }
            });
            ui.add_space(9.0);
        }

        if let Some(req) = decide_req {
            state.waker_busy_key = Some(req.key.clone());
            api.decide_waker(req);
        }
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 3：向你提问 (Ask)
// ═════════════════════════════════════════════════════════════════════════════

fn render_questions_tab(ui: &mut Ui, api: &ApiHub, state: &mut EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    let open_list: Vec<QuestionItem> = state
        .questions
        .as_ref()
        .map(|q| q.open.clone())
        .unwrap_or_default();
    let answered_list: Vec<QuestionItem> = state
        .questions
        .as_ref()
        .map(|q| q.answered.clone())
        .unwrap_or_default();

    // 待答问题区
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal(|ui| {
            ui.label(crate::ui_kit::bold_text(
                format!("待你拍板的问题 ({})", open_list.len()),
                14.0,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新问题",
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_questions();
                }
            });
        });
        ui.add_space(9.0);

        if open_list.is_empty() {
            ui.label(
                RichText::new("当前没有等待你拍板的 ask_user 问题。")
                    .size(12.5)
                    .color(tp.text_muted),
            );
        } else {
            let mut submit_item: Option<(String, String)> = None;
            for q in &open_list {
                let urg_col = if q.urgency.eq_ignore_ascii_case("block") {
                    crate::theme::active_palette().semantic_err
                } else {
                    crate::theme::active_palette().semantic_warn
                };
                accent_item_card(ui, urg_col, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        mini_badge(
                            ui,
                            if q.urgency.is_empty() {
                                "待拍板"
                            } else {
                                q.urgency.as_str()
                            },
                            urg_col,
                        );
                        if let Some(sid) = q.session_id.as_deref() {
                            mini_badge(ui, &format!("会话 {sid}"), tp.accent_secondary);
                        }
                        if let Some(at) = q.asked_at.as_deref() {
                            ui.label(RichText::new(at).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(crate::ui_kit::bold_text(
                        q.question.as_str(),
                        14.0,
                        tp.text_primary,
                    ));
                    if !q.detail.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(q.detail.as_str())
                                .size(12.5)
                                .color(tp.text_secondary),
                        );
                    }

                    let draft = state.question_drafts.entry(q.id.clone()).or_default();
                    if !q.options.is_empty() {
                        ui.add_space(7.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("建议选项:").size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                            for opt in &q.options {
                                if mini_toggle_chip(ui, opt, draft == opt, tp.accent_secondary)
                                    .clicked()
                                {
                                    *draft = opt.clone();
                                }
                            }
                        });
                    }

                    ui.add_space(8.0);
                    Frame::NONE
                        .fill(tp.bg_input)
                        .stroke(Stroke::new(1.0_f32, tp.border_glass))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(11, 8))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(draft)
                                    .frame(false)
                                    .hint_text("输入你的明确回答或指令...")
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    ui.add_space(8.0);
                    let busy = state.answering_id.as_deref() == Some(q.id.as_str());
                    let can_submit = !draft.trim().is_empty() && !busy;
                    if action_pill_button(
                        ui,
                        Some(IconKind::Check),
                        if busy { "提交中..." } else { "提交回答" },
                        crate::theme::active_palette().semantic_ok,
                        can_submit,
                        elapsed,
                    )
                    .clicked()
                        && can_submit
                    {
                        submit_item = Some((q.id.clone(), draft.trim().to_string()));
                    }
                });
                ui.add_space(10.0);
            }
            if let Some((qid, ans)) = submit_item {
                state.answering_id = Some(qid.clone());
                api.answer_question(qid, ans);
            }
        }
    });

    // 历史已答问题区
    ui.add_space(12.0);
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.label(crate::ui_kit::bold_text(
            format!("历史已答记录 ({})", answered_list.len()),
            14.0,
            tp.text_primary,
        ));
        ui.add_space(8.0);
        if answered_list.is_empty() {
            ui.label(
                RichText::new("暂无历史已答记录")
                    .size(12.5)
                    .color(tp.text_muted),
            );
        } else {
            for (idx, q) in answered_list.iter().take(20).enumerate() {
                if idx > 0 {
                    ui.separator();
                }
                accent_item_card(ui, tp.semantic_ok, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        mini_badge(ui, "已回答", tp.semantic_ok);
                        ui.label(crate::ui_kit::bold_text(
                            q.question.as_str(),
                            12.5,
                            tp.text_primary,
                        ));
                    });
                    if let Some(ans) = q.answer.as_deref() {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(format!("回复: {ans}"))
                                .size(12.5)
                                .color(tp.accent_highlight),
                        );
                    }
                    if let Some(at) = q.answered_at.as_deref() {
                        ui.label(
                            RichText::new(format!("时间: {at}"))
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(tp.text_muted),
                        );
                    }
                });
                ui.add_space(4.0);
            }
        }
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 4：事件总线与出站
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, PartialEq, Eq)]
struct PresenceTimelinePulse {
    at: String,
    lane: u8,
    stable_id: Option<String>,
    title: String,
    status: Option<String>,
}

fn build_unified_presence_timeline(
    events: Option<&EventsResponse>,
    waker: Option<&WakerResponse>,
    questions: Option<&QuestionsResponse>,
    outbox: Option<&OutboxResponse>,
) -> Vec<PresenceTimelinePulse> {
    let mut pulses = Vec::new();
    if let Some(items) = events
        .and_then(|e| e.ingress.as_ref())
        .and_then(|i| i.events.as_ref())
    {
        for event in &items.items {
            pulses.push(PresenceTimelinePulse {
                at: event
                    .received_at
                    .as_ref()
                    .or(event.created_at.as_ref())
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned(),
                lane: 0,
                stable_id: event.event_id.clone().filter(|s| !s.is_empty()),
                title: format!(
                    "Inbound Envelope · {}",
                    event.event_type.as_deref().unwrap_or("event")
                ),
                status: None,
            });
        }
    }
    if let Some(waker) = waker {
        for item in [
            &waker.views.act,
            &waker.views.done,
            &waker.views.audit,
            &waker.views.auto,
            &waker.views.blocked,
        ]
        .into_iter()
        .flatten()
        {
            pulses.push(PresenceTimelinePulse {
                at: item.t.clone().unwrap_or_default(),
                lane: 2,
                stable_id: (!item.key.is_empty()).then(|| item.key.clone()),
                title: format!("Waker · {}", item.title),
                status: item.decision.clone(),
            });
        }
    }
    if let Some(questions) = questions {
        for item in questions.open.iter().chain(questions.answered.iter()) {
            pulses.push(PresenceTimelinePulse {
                at: item
                    .asked_at
                    .clone()
                    .or(item.answered_at.clone())
                    .unwrap_or_default(),
                lane: 2,
                stable_id: (!item.id.is_empty()).then(|| item.id.clone()),
                title: format!("Ask · {}", item.question),
                status: Some(item.status.clone()),
            });
        }
    }
    if let Some(outbox) = outbox {
        for item in &outbox.recent {
            let state = item.honest_delivery_state().to_owned();
            pulses.push(PresenceTimelinePulse {
                at: item.at.clone().unwrap_or_default(),
                lane: 3,
                stable_id: None,
                title: format!(
                    "Core Outbox · {}",
                    item.action.as_deref().unwrap_or("delivery")
                ),
                status: Some(state),
            });
        }
    }
    pulses.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then(a.lane.cmp(&b.lane))
            .then(a.title.cmp(&b.title))
    });
    pulses
}

fn render_bus_outbox_tab(ui: &mut Ui, api: &ApiHub, state: &mut EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    let pulses = build_unified_presence_timeline(
        state.events.as_ref(),
        state.waker.as_ref(),
        state.questions.as_ref(),
        state.outbox.as_ref(),
    );
    egui::CollapsingHeader::new(crate::ui_kit::bold_text(
        "灵犀单轴实时事件脉冲时间线 · Inbound -> Policy Route -> Ask/Waker -> Core Outbox",
        crate::theme::scaled_px(crate::theme::type_scale::SUBTITLE),
        tp.text_primary,
    ))
    .default_open(true)
    .show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let cap_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
            for (label, color) in [
                ("Inbound Envelope", tp.accent_secondary),
                ("Policy Route", tp.accent_primary),
                ("Ask/Waker", tp.semantic_warn),
                ("Core Outbox 回执", tp.semantic_info),
            ] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (dr, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
                    ui.painter().circle_filled(dr.center(), 3.2, color);
                    ui.label(crate::ui_kit::bold_text(label, cap_px, color));
                });
            }
        });
        let cap_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
        ui.label(
            RichText::new("Policy Route · 当前 API 未提供可验证路由记录，保留为空段")
                .size(cap_px)
                .color(tp.text_muted),
        );
        if pulses.is_empty() {
            ui.label(RichText::new("暂无可显示的事件记录").size(cap_px).color(tp.text_muted));
        }
        for pulse in &pulses {
            let id_label = pulse
                .stable_id
                .as_deref()
                .map(|id| format!("ID {id}"))
                .unwrap_or_else(|| "独立记录 / 关联缺失".to_owned());
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::ui_kit::bold_text(
                    [
                        "Inbound Envelope",
                        "Policy Route",
                        "Ask/Waker",
                        "Core Outbox 回执",
                    ][pulse.lane as usize],
                    cap_px,
                    [
                        tp.accent_secondary,
                        tp.accent_primary,
                        tp.semantic_warn,
                        tp.semantic_info,
                    ][pulse.lane as usize],
                ));
                ui.label(RichText::new(&pulse.title).size(cap_px).color(tp.text_primary));
                ui.label(RichText::new(id_label).size(cap_px).color(tp.text_secondary));
                if let Some(status) = &pulse.status {
                    ui.label(RichText::new(status).size(cap_px).color(tp.text_secondary));
                }
                if !pulse.at.is_empty() {
                    ui.label(RichText::new(&pulse.at).size(cap_px).color(tp.text_muted));
                }
            });
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(crate::ui_kit::bold_text(
            "入站事件接入与出站通道实时时间轴",
            14.0,
            tp.text_primary,
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新事件与出站",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_events();
                api.fetch_outbox();
            }
        });
    });
    ui.add_space(8.0);

    ui.columns(2, |cols| {
        // 左列：事件总线与接入时间轴
        cols[0].vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    crate::ui_kit::bold_text("入站事件总线", 14.0, tp.text_primary),
                );
                if let Some(ig) = state.events.as_ref().and_then(|e| e.ingress.as_ref()) {
                    let col = if ig.connected {
                        crate::theme::active_palette().semantic_ok
                    } else if ig.enabled {
                        crate::theme::active_palette().semantic_warn
                    } else {
                        tp.text_muted
                    };
                    let txt = if ig.connected {
                        "WS 已连通"
                    } else if ig.enabled {
                        "重连等待中"
                    } else {
                        "未启用"
                    };
                    status_beacon(ui, txt, col, ig.connected, elapsed);
                }
            });
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(6.0);

            if let Some(err) = state.events_error.as_deref().filter(|s| !s.is_empty()) {
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_card, tp.semantic_err, 0.14, 232))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.semantic_err, 175)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            mini_badge(ui, "事件拉取异常", tp.semantic_err);
                            ui.label(
                                RichText::new(truncate_chars(err, 140))
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.text_primary),
                            );
                        });
                    });
                ui.add_space(6.0);
            }

            if let Some(ev) = &state.events {
                if let Some(ig) = &ev.ingress {
                    ui.label(
                        RichText::new(format!(
                            "模式: {}  |  去重计数: {}  |  最后来源: {}",
                            ig.mode.as_deref().unwrap_or("off"),
                            ig.dedup_count,
                            ig.last_source.as_deref().unwrap_or("--")
                        ))
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_secondary),
                    );
                    if let Some(err) = ig.last_error.as_deref().filter(|s| !s.is_empty()) {
                        ui.label(
                            RichText::new(format!("最近错误: {}", truncate_chars(err, 90)))
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    }
                    ui.add_space(8.0);

                    if let Some(bucket) = &ig.events {
                        if bucket.items.is_empty() {
                            ui.label(
                                RichText::new("暂无入站事件记录")
                                    .size(12.5)
                                    .color(tp.text_muted),
                            );
                        } else {
                            for it in bucket.items.iter().rev().take(24) {
                                accent_item_card(ui, tp.accent_secondary, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        mini_badge(
                                            ui,
                                            it.source.as_deref().unwrap_or("event"),
                                            tp.accent_secondary,
                                        );
                                        mini_badge(
                                            ui,
                                            it.event_type.as_deref().unwrap_or("msg"),
                                            tp.accent_primary,
                                        );
                                        if let Some(seq) = it.seq {
                                            ui.label(
                                                RichText::new(format!("#{seq}"))
                                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                                    .monospace()
                                                    .color(tp.text_muted),
                                            );
                                        }
                                    });
                                    if let Some(ptr) = it.raw_ptr.as_deref() {
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(ptr)
                                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                                .monospace()
                                                .color(tp.text_secondary),
                                        );
                                    }
                                });
                                ui.add_space(7.0);
                            }
                        }
                    }
                } else if !ev.recent.is_empty() {
                    for val in ev.recent.iter().rev().take(20) {
                        ui.label(
                            RichText::new(truncate_chars(&val.to_string(), 140))
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .monospace()
                                .color(tp.text_secondary),
                        );
                        ui.add_space(4.0);
                    }
                } else {
                    ui.label(
                        RichText::new("暂无事件总线记录")
                            .size(12.5)
                            .color(tp.text_muted),
                    );
                }
            } else {
                ui.label(
                    RichText::new("正在同步事件总线数据...")
                        .size(12.5)
                        .color(tp.text_muted),
                );
            }
        });

        // 右列：出站记录时间轴
        cols[1].vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    crate::ui_kit::bold_text("出站投递通道 (Outbox)", 14.0, tp.text_primary),
                );
                if let Some(ob) = &state.outbox {
                    let col = if ob.configured && !ob.closed {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    };
                    let txt = if ob.configured && !ob.closed {
                        "已就绪"
                    } else {
                        "未启用"
                    };
                    status_beacon(ui, txt, col, ob.configured && !ob.closed, elapsed);
                }
            });
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(6.0);

            if let Some(ob) = &state.outbox {
                // 单一权威数据源（Wave 8 P1-15）：计数与列表严格同源自 `/api/outbox`，绝不跨源混拼
                let (queued_cnt, sent_cnt, unconfirmed_cnt, failed_cnt, deduped_cnt) =
                    if let Some(st) = &ob.stats {
                        (st.queued, st.sent, st.unconfirmed, st.failed, st.deduped)
                    } else {
                        let mut q = 0_u64;
                        let mut s = 0_u64;
                        let mut u = 0_u64;
                        let mut f = 0_u64;
                        let mut d = 0_u64;
                        for rec in &ob.recent {
                            match rec.honest_delivery_state() {
                                "queued" => q += 1,
                                "sent" => s += 1,
                                "unconfirmed" => u += 1,
                                "deduped" => d += 1,
                                _ => f += 1,
                            }
                        }
                        (q, s, u, f, d)
                    };
                ui.label(
                    RichText::new(format!(
                        "排队: {}  |  回执确认: {}  |  未确认: {}  |  失败: {}  |  去重: {}  |  模式: {}",
                        queued_cnt,
                        sent_cnt,
                        unconfirmed_cnt,
                        failed_cnt,
                        deduped_cnt,
                        ob.egress_mode
                            .as_deref()
                            .or(ob.mode.as_deref())
                            .unwrap_or("off")
                    ))
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_secondary),
                );
                ui.add_space(8.0);
                if ob.recent.is_empty() {
                    ui.label(
                        RichText::new("暂无最近出站投递记录")
                            .size(12.5)
                            .color(tp.text_muted),
                    );
                } else {
                    for rec in ob.recent.iter().rev().take(24) {
                        let honest_state = rec.honest_delivery_state();
                        let (st_txt, col) = match honest_state {
                            "queued" => ("已排队未送达", tp.semantic_info),
                            "sent" => ("回执确认", tp.semantic_ok),
                            "unconfirmed" => ("未确认", tp.semantic_warn),
                            "deduped" => ("已去重", tp.semantic_warn),
                            _ => ("失败", tp.semantic_err),
                        };
                        accent_item_card(ui, col, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                mini_badge(ui, st_txt, col);
                                mini_badge(ui, honest_state, tp.text_muted);
                                if let Some(act) = rec.action.as_deref() {
                                    ui.label(
                                        RichText::new(act)
                                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                            .monospace()
                                            .color(tp.text_primary),
                                    );
                                }
                                if let Some(at) = rec.at.as_deref() {
                                    ui.label(
                                        RichText::new(at)
                                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                            .color(tp.text_muted),
                                    );
                                }
                            });
                            if honest_state == "unconfirmed" {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(
                                        "请求已发出但未收到网关回执（已锁定禁止自动重发，请人工核对）",
                                    )
                                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                    .color(tp.semantic_warn),
                                );
                            }
                            if let Some(prev) = rec.preview.as_deref().filter(|s| !s.is_empty()) {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(truncate_chars(prev, 120))
                                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                        .color(tp.text_secondary),
                                );
                            }
                            if let Some(err) = rec.error.as_deref().filter(|s| !s.is_empty()) {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(truncate_chars(err, 120))
                                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                        .color(crate::theme::active_palette().semantic_err),
                                );
                            }
                        });
                        ui.add_space(7.0);
                    }
                }
            } else {
                ui.label(
                    RichText::new("正在同步出站通道数据...")
                        .size(12.5)
                        .color(tp.text_muted),
                );
            }
        });
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// 内部语义映射与复用暗玻璃原语
// ═════════════════════════════════════════════════════════════════════════════

fn qq_status_badge_color(probe: Option<&QqProbeResponse>) -> (&'static str, Color32) {
    let tp = active_palette();
    match probe.map(|p| p.status.as_str()) {
        Some("ready") => ("已打通在线", crate::theme::active_palette().semantic_ok),
        Some("not_logged_in") => ("待扫码登录", crate::theme::active_palette().semantic_warn),
        Some("auth_failed") => (
            "Token 认证失败",
            crate::theme::active_palette().semantic_err,
        ),
        _ => ("网关未启动", tp.text_muted),
    }
}

fn qq_status_meta(probe: Option<&QqProbeResponse>) -> (&'static str, bool) {
    let (label, _) = qq_status_badge_color(probe);
    let ok = probe.map(|p| p.status == "ready").unwrap_or(false);
    (label, ok)
}

fn qq_step_title_zh(id: &str) -> &'static str {
    match id {
        "probe_gateway" => "探测 OneBot 网关与登录态",
        "validate_endpoints" => "校验 HTTP 与正向 WS 端点",
        "inject_token_env" => "内存环境变量注入鉴权凭据",
        "write_config" => "原子更新 config.json",
        "refresh_outbox" => "热刷新出站通道 Outbox",
        "reconnect_ingress" => "重置退避并热重连入站 WS",
        "notify_aurabot" => "同步内置 Aurabot 网关端点",
        _ => "通道处理步骤",
    }
}

fn qq_next_action_guide_zh(next_action: &str, hint: &str) -> String {
    if !hint.is_empty() {
        return hint.to_string();
    }
    match next_action {
        "connected" | "ready" => {
            "QQ / OneBot 入站 WS 与出站 HTTP 已全部打通，现在可直接通过内置 Aurabot 收发 QQ 消息。"
                .to_string()
        }
        "scan_qq_login" => {
            "网关服务已启动但 QQ 尚未登录。请在你的 OneBot / SnowLuma / NapCat 网关窗口扫码登录后，再次点击「一键打通」。"
                .to_string()
        }
        "check_token" => {
            "网关端口可达但 Token 鉴权未通过 (HTTP 401/403)。请展开「高级连接参数」填入正确的 Access Token 或指定 OneBot 配置文件后重试。"
                .to_string()
        }
        "enable_ws" => {
            "HTTP 网关已在线，但正向 WebSocket 端口未连通。请在网关设置中启用正向 WS 服务后重试。"
                .to_string()
        }
        _ => "请先启动本地 OneBot / SnowLuma / NapCat 网关并开启 HTTP 与正向 WS 服务，再点击「一键探测 QQ 网关」。"
            .to_string(),
    }
}

fn glass_section_box(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    crate::ui_kit::block_card(ui, &tp, Some(accent), |ui| {
        ui.set_min_width((ui.available_width() - 4.0).max(160.0));
        add_contents(ui);
    });
}

/// 轻量平铺语义列表行（3px 左侧语义色条 + 极轻底雾 + 底部分隔丝，彻底杜绝「卡片套卡片」）。
fn accent_item_card(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 14,
            right: 8,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(140.0));
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let tint_bg = palette::with_alpha(accent, if tp.is_light { 12 } else { 16 });
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(rect, CornerRadius::same(3), tint_bg),
            Shape::rect_filled(
                egui::Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                CornerRadius::ZERO,
                accent,
            ),
            Shape::line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 120)),
            ),
        ]),
    );
}

/// 轻量内联探诊指标栏（去嵌套外框，3px 左色条 + 等宽数值，彻底消除 Hero 内卡片套卡片）。
fn sub_metric_card(ui: &mut Ui, title: &str, value: &str, detail: &str, accent: Color32) {
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 12,
            right: 6,
            top: 6,
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(120.0));
            ui.label(
                RichText::new(title)
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_muted),
            );
            ui.add_space(2.0);
            ui.label(crate::ui_kit::bold_text(value, 14.0, accent));
            ui.add_space(2.0);
            ui.label(
                RichText::new(truncate_chars(detail, 44))
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .monospace()
                    .color(tp.text_secondary),
            );
        });
    let rect = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::rect_filled(
            egui::Rect::from_min_size(
                pos2(rect.left(), rect.top() + 4.0),
                vec2(2.5, (rect.height() - 8.0).max(8.0)),
            ),
            CornerRadius::ZERO,
            palette::with_alpha(accent, 190),
        ),
    );
}

fn labeled_input(ui: &mut Ui, label: &str, buf: &mut String, hint: &str, secret: bool) {
    let tp = active_palette();
    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_secondary));
        ui.add_space(3.0);
        let slot = ui.painter().add(Shape::Noop);
        let inner = Frame::NONE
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
        let mut st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.use_chamfer {
                0.0
            } else if tp.is_light {
                4.0
            } else {
                8.0
            }),
            Some(tp.bg_card),
            None,
            None,
            false,
            None,
        );
        st.shadow_blur = 0.0;
        st.shadow_color = Color32::TRANSPARENT;
        st.blur_layer = BlurSourceLayer::None;
        soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
    });
}

fn mini_badge(ui: &mut Ui, text: &str, color: Color32) {
    let tp = active_palette();
    crate::ui_kit::semantic_badge(ui, &tp, text, color);
}

fn mini_toggle_chip(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let tp = active_palette();
    crate::ui_kit::interactive_chip(ui, &tp, label, active, accent)
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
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

/// 解析 `GET /api/aurabot/rust/status` 返回体：
/// 优先读取顶层 `botQq / gateway / allowedGroupsCount / enabled / dryRun / activeSessions / snowluma`，
/// 若顶层缺省或为空则优雅回落读取嵌套 `config.*` / `titleFilter.stats` / `outboxQueued` / `snowluma.*`。
pub(crate) fn parse_aurabot_rust_status_value(val: &Value) -> Option<AurabotRustStatus> {
    let body = val.get("status").unwrap_or(val);
    if !body.is_object() {
        return None;
    }
    let mut parsed = serde_json::from_value::<AurabotRustStatus>(body.clone()).unwrap_or_default();
    let cfg = body.get("config").or_else(|| val.get("config"));

    if parsed.engine.trim().is_empty() {
        parsed.engine = "rust-v2.5".to_string();
    }
    if body.get("ok").is_none() {
        parsed.ok = val
            .get("ok")
            .or_else(|| val.get("available"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
    }
    if parsed.bot_qq.trim().is_empty() {
        if let Some(qq) = cfg
            .and_then(|c| c.get("botQq").or_else(|| c.get("botQQ")))
            .and_then(Value::as_str)
        {
            parsed.bot_qq = qq.to_string();
        }
    }
    if parsed.gateway.trim().is_empty() {
        if let Some(gw) = cfg.and_then(|c| c.get("gateway")).and_then(Value::as_str) {
            parsed.gateway = gw.to_string();
        }
    }
    if body.get("allowedGroupsCount").is_none() {
        if let Some(cnt) = cfg
            .and_then(|c| c.pointer("/allow/groups"))
            .and_then(Value::as_array)
            .map(Vec::len)
        {
            parsed.allowed_groups_count = cnt;
        }
    }
    if body.get("enabled").is_none() {
        if let Some(b) = cfg.and_then(|c| c.get("enabled")).and_then(Value::as_bool) {
            parsed.enabled = b;
        }
    }
    if body.get("dryRun").is_none() {
        if let Some(b) = cfg.and_then(|c| c.get("dryRun")).and_then(Value::as_bool) {
            parsed.dry_run = b;
        }
    }
    if body.get("activeSessions").is_none() {
        if let Some(cnt) = body
            .get("sessions")
            .and_then(|v| {
                v.as_array()
                    .map(Vec::len)
                    .or_else(|| v.as_object().map(Map::len))
                    .or_else(|| v.as_u64().map(|n| n as usize))
            })
            .or_else(|| {
                cfg.and_then(|c| c.get("activeSessions"))
                    .and_then(Value::as_u64)
                    .map(|n| n as usize)
            })
        {
            parsed.active_sessions = cnt;
        }
    }
    if body.get("outboxDepth").is_none() {
        if let Some(cnt) = body.get("outboxQueued").and_then(Value::as_u64) {
            parsed.outbox_depth = cnt as usize;
        }
    }
    if body.get("titleFilterStats").is_none() {
        if let Some(stats_v) = body.pointer("/titleFilter/stats") {
            if let Ok(stats) = serde_json::from_value::<TitleFilterStatsView>(stats_v.clone()) {
                parsed.title_filter_stats = stats;
            }
        }
    }
    let sl_node = body
        .get("snowluma")
        .or_else(|| val.get("snowluma"))
        .or_else(|| cfg.and_then(|c| c.get("snowluma")));
    if let Some(sl) = sl_node.and_then(Value::as_object) {
        if body.get("snowlumaRunning").is_none() {
            if let Some(r) = sl.get("running").and_then(Value::as_bool) {
                parsed.snowluma_running = r;
            }
        }
        if body.get("snowlumaAttached").is_none() {
            if let Some(a) = sl.get("attached").and_then(Value::as_bool) {
                parsed.snowluma_attached = a;
            }
        }
    }

    Some(parsed)
}

/// 解析 `GET /api/aurabot/rust/api/usage` 返回体：
/// 优先读取 `today` / `last7d` / `last30d` 分窗统计，仅在对应窗口缺失时优雅回落至 `summary`。
pub(crate) fn parse_aurabot_rust_usage_value(val: &Value) -> Option<AurabotUsageView> {
    let parse_sum = |v: Option<&Value>| -> Option<AurabotUsageSummaryView> {
        v.filter(|x| x.is_object())
            .and_then(|x| serde_json::from_value::<AurabotUsageSummaryView>(x.clone()).ok())
    };
    let summary_opt = parse_sum(val.get("summary"));
    let today_opt = parse_sum(val.get("today"));
    let last_7d_opt = parse_sum(val.get("last7d").or_else(|| val.get("last_7d")));
    let last_30d_opt = parse_sum(val.get("last30d").or_else(|| val.get("last_30d")));

    if summary_opt.is_none()
        && today_opt.is_none()
        && last_7d_opt.is_none()
        && last_30d_opt.is_none()
    {
        return None;
    }

    let has_window_breakdown =
        today_opt.is_some() || last_7d_opt.is_some() || last_30d_opt.is_some();
    let summary = summary_opt.unwrap_or_default();
    let today = today_opt.unwrap_or_else(|| summary.clone());
    let last_7d = last_7d_opt.unwrap_or_else(|| summary.clone());
    let last_30d = last_30d_opt.unwrap_or_else(|| summary.clone());

    Some(AurabotUsageView {
        today,
        last_7d,
        last_30d,
        summary,
        has_window_breakdown,
    })
}

/// 解析 `GET /api/aurabot/rust/api/stickers` 返回体。
pub(crate) fn parse_aurabot_stickers_value(val: &Value) -> Vec<AurabotStickerView> {
    let arr = val
        .get("stickers")
        .or_else(|| val.get("items"))
        .and_then(Value::as_array)
        .or_else(|| val.as_array());
    let Some(items) = arr else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            let id = obj
                .get("id")
                .or_else(|| obj.get("file"))
                .or_else(|| obj.get("name"))
                .and_then(Value::as_str)?
                .trim()
                .to_string();
            if id.is_empty() {
                return None;
            }
            let name = obj
                .get("name")
                .or_else(|| obj.get("caption"))
                .or_else(|| obj.get("file"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&id)
                .to_string();
            let tags = match obj.get("tags") {
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect(),
                Some(Value::String(s)) => s
                    .split(|c: char| matches!(c, ',' | '，' | ';' | '；'))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect(),
                _ => Vec::new(),
            };
            let use_count = obj
                .get("useCount")
                .or_else(|| obj.get("uses"))
                .or_else(|| obj.get("count"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            Some(AurabotStickerView {
                id,
                name,
                tags,
                use_count,
            })
        })
        .collect()
}

/// 解析 `GET /api/aurabot/rust/api/modules` 返回体。
pub(crate) fn parse_aurabot_modules_value(val: &Value) -> Vec<AurabotModuleView> {
    let arr = val
        .get("modules")
        .or_else(|| val.get("items"))
        .and_then(Value::as_array)
        .or_else(|| val.as_array());
    let Some(items) = arr else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            let id = obj.get("id").and_then(Value::as_str)?.trim().to_string();
            if id.is_empty() {
                return None;
            }
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&id)
                .to_string();
            let description = obj
                .get("description")
                .or_else(|| obj.get("desc"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let builtin = obj.get("builtin").and_then(Value::as_bool).unwrap_or(true);
            Some(AurabotModuleView {
                id,
                name,
                description,
                enabled,
                builtin,
            })
        })
        .collect()
}

/// 构造 `POST /api/aurabot/qq-connect` 请求体（始终带上 `autoStartSnowluma: true` 联动本机 SnowLuma 拉起）。
fn build_qq_connect_payload(state: &EventsPanelState) -> Value {
    let mut obj = Map::new();
    obj.insert("autoStartSnowluma".into(), json!(true));
    if let Some(u) = non_empty(&state.qq_http_url) {
        obj.insert("httpUrl".into(), json!(u));
    }
    if let Some(u) = non_empty(&state.qq_ws_url) {
        obj.insert("wsUrl".into(), json!(u));
    }
    if let Some(p) = non_empty(&state.qq_onebot_config_path) {
        obj.insert("onebotConfigPath".into(), json!(p));
    }
    if let Some(te) = non_empty(&state.qq_token_env) {
        obj.insert("tokenEnv".into(), json!(te));
    }
    if let Some(tok) = non_empty(&state.qq_token_input) {
        obj.insert("token".into(), json!(tok));
    }
    if state.qq_force_write {
        obj.insert("forceWrite".into(), json!(true));
    }
    Value::Object(obj)
}

#[cfg(test)]
mod events_p0_tests {
    #[test]
    fn aurabot_persona_lenient_parser_handles_nulls_and_alias_fallbacks() {
        let value = serde_json::json!({
            "personas": null,
            "data": {
                "personas": [
                    {"id":"p1","name":"One","body":"正文","content":"备用","tags":null,"chars":null},
                    {"id":"p2","body":null,"content":"真实内容","tags":["safe"],"chars":null},
                    {"id":"p3","body":"","content":"空串回退内容","prompt":"备选提示"}
                ]
            }
        });
        let parsed = super::parse_aurabot_personas_lenient(&value).unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].body, "正文");
        assert!(parsed[0].tags.is_empty());
        assert_eq!(parsed[0].chars, 2);
        assert_eq!(parsed[1].body, "真实内容");
        assert_eq!(parsed[1].chars, 4);
        assert_eq!(parsed[2].body, "空串回退内容");
    }
    use super::*;
    use crate::theme::{apply_theme_for, set_active_theme, ThemeId};

    #[test]
    fn test_qq_connect_success_arms_kpi_refresh_and_narrow_1024px_render() {
        let mut st = EventsPanelState::default();
        assert!(!st.pending_post_connect_refresh);

        let resp = QqConnectResponse {
            ok: true,
            connected: true,
            status: "ready".to_string(),
            hint: "QQ 网关已打通".to_string(),
            ..Default::default()
        };
        let toast = st.apply_ext_event(&ApiExtEvent::QqConnect(Ok(resp)));
        assert_eq!(toast.map(|(_, ok)| ok), Some(true));
        assert!(
            st.pending_post_connect_refresh,
            "QqConnect success must arm automatic events/outbox/aurabot refresh"
        );

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        st.initialized = true;
        st.flush_pending_refresh(&api);
        assert!(!st.pending_post_connect_refresh);

        // 在 1024px 窄窗下全主题渲染 5 大子页（全部喂入纯 Rust 控制面事件，均应非空无 panic）
        st.apply_ext_event(&ApiExtEvent::AurabotRustStatus(Ok(json!({
            "ok": true,
            "available": true,
            "status": {
                "engine": "rust-v2.5",
                "version": "0.1.0",
                "online": true,
                "activeSessions": 2,
                "snowluma": { "running": true, "attached": true },
                "config": {
                    "enabled": true,
                    "dryRun": false,
                    "gateway": "snowluma",
                    "botQq": "1000000001",
                    "allow": { "groups": ["10001", "10002"] }
                }
            }
        }))));
        st.apply_ext_event(&ApiExtEvent::AurabotRustUsage(Ok(json!({
            "ok": true,
            "today": { "totalCalls": 3, "totalTokens": 1200, "totalCostUsd": 0.002 },
            "last7d": { "totalCalls": 18, "totalTokens": 9600, "totalCostUsd": 0.015 },
            "last30d": { "totalCalls": 42, "totalTokens": 24000, "totalCostUsd": 0.038 }
        }))));
        st.apply_ext_event(&ApiExtEvent::AurabotRustStickers(Ok(json!({
            "ok": true,
            "stickers": [{ "id": "st1", "name": "开心猫猫", "tags": ["开心", "猫"], "useCount": 7 }]
        }))));
        st.apply_ext_event(&ApiExtEvent::AurabotRustModules(Ok(json!({
            "ok": true,
            "modules": [{ "id": "stickers", "name": "表情包库", "description": "自动收发表情", "enabled": true, "builtin": true }]
        }))));
        assert_eq!(st.aurabot_studio.status.bot_qq, "1000000001");
        assert_eq!(st.aurabot_studio.status.allowed_groups_count, 2);
        assert!(st.aurabot_studio.status.snowluma_running);
        assert!(st.aurabot_studio.status.snowluma_attached);
        assert_eq!(st.aurabot_studio.usage.effective_7d().total_tokens, 9600);
        assert_eq!(st.aurabot_studio.stickers.len(), 1);
        assert_eq!(st.aurabot_studio.modules.len(), 1);

        // 验证 4 步向导闭环：wizard_finish_pending_connect 在 AurabotRustConfigSaved 成功后自动触发一键打通
        st.aurabot_studio.wizard_open = true;
        st.aurabot_studio.wizard_finish_pending_connect = true;
        let wiz_toast = st.apply_ext_event(&ApiExtEvent::AurabotRustConfigSaved(Ok(json!({
            "ok": true,
            "config": { "enabled": true, "botQq": "1000000001", "ownerQq": "1000000002" }
        }))));
        assert_eq!(wiz_toast.map(|(_, ok)| ok), Some(true));
        assert!(!st.aurabot_studio.wizard_finish_pending_connect);
        assert!(!st.aurabot_studio.wizard_open);
        assert!(st.pending_wizard_connect);
        assert_eq!(st.sub_tab, EventsSubTab::AurabotQq);
        st.flush_pending_refresh(&api);
        assert!(!st.pending_wizard_connect);
        assert!(st.connect_busy);

        assert_eq!(EventsSubTab::ALL.len(), 5);
        assert_eq!(
            EventsPanelState::default().sub_tab,
            EventsSubTab::AurabotPanel
        );

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            for sub in EventsSubTab::ALL {
                st.sub_tab = sub;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 700.0))),
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_events_panel(ui, &api, &mut st, 1.0);
                    });
                });
                assert!(!out.shapes.is_empty());
            }
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_qq_connect_payload_enables_autostart_and_snowluma_start_arms_reprobe() {
        let mut st = EventsPanelState::default();
        let payload = build_qq_connect_payload(&st);
        assert_eq!(
            payload.get("autoStartSnowluma").and_then(Value::as_bool),
            Some(true),
            "qq-connect payload must always include autoStartSnowluma: true"
        );

        // 模拟 gateway_offline 探针状态
        st.qq_probe = Some(QqProbeResponse {
            ok: false,
            status: "gateway_offline".to_string(),
            hint: "本地 OneBot 网关未启动".to_string(),
            ..Default::default()
        });
        assert!(!st.pending_snowluma_reprobe);

        let act_res = crate::models::AurabotActionResponse {
            ok: true,
            message: Some("SnowLuma 已拉起".to_string()),
            ..Default::default()
        };
        let toast = st.apply_ext_event(&ApiExtEvent::AurabotAction {
            action: "snowluma_start".to_string(),
            result: Ok(act_res),
        });
        assert_eq!(toast.map(|(_, ok)| ok), Some(true));
        assert!(st.pending_aurabot_refresh);
        assert!(
            st.pending_snowluma_reprobe,
            "snowluma_start success must arm automatic QQ gateway reprobe"
        );

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        st.initialized = true;
        st.flush_pending_refresh(&api);
        assert!(!st.pending_snowluma_reprobe);
        assert!(st.probe_busy, "reprobe must mark probe_busy while querying");

        // 在 gateway_offline 下渲染 AurabotQq 子页（包含「启动 SnowLuma 网关」快捷按钮），不得 panic
        st.sub_tab = EventsSubTab::AurabotQq;
        set_active_theme(ThemeId::AstralLiquidGlass);
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, ThemeId::AstralLiquidGlass);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_events_panel(ui, &api, &mut st, 2.0);
            });
        });
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn test_waker_requests_and_five_views_render() {
        let drill = build_waker_drill_request();
        assert_eq!(drill.key, WAKER_DRILL_KEY);
        assert_eq!(drill.decision.as_deref(), Some("drill"));

        let approve = build_waker_approve_request("k-1", Some("同意执行".to_string()), false);
        assert_eq!(approve.decision.as_deref(), Some("resume"));
        assert_eq!(approve.charter.as_deref(), Some("pass"));

        let audit = build_waker_audit_request("k-2", None);
        assert_eq!(audit.decision.as_deref(), Some("audit"));
        assert_eq!(audit.charter.as_deref(), Some("ask"));

        let block = build_waker_block_request("k-3", Some("高风险操作拒绝".to_string()));
        assert_eq!(block.decision.as_deref(), Some("block"));
        assert_eq!(block.charter.as_deref(), Some("block"));
        assert_eq!(block.charter_note.as_deref(), Some("高风险操作拒绝"));

        let mut st = EventsPanelState::default();
        st.sub_tab = EventsSubTab::Waker;
        let sample: WakerResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "badge": 2,
                "total": 4,
                "counts": {"act": 1, "done": 1, "audit": 1, "auto": 1, "blocked": 1},
                "views": {
                    "act": [{"key": "k-act", "t": "2026-12-10T10:00:00Z", "title": "待拍板演练", "from": "waker-drill", "tier": "act", "stage": "woken", "charter": "unchecked", "note": "等待拍板"}],
                    "done": [{"key": "k-done", "t": "2026-12-10T09:00:00Z", "title": "已完成记录", "from": "v4-panel", "tier": "act", "stage": "done", "decision": "resume", "charter": "pass"}],
                    "audit": [{"key": "k-audit", "t": "2026-12-10T09:30:00Z", "title": "待审计记录", "from": "v4-panel", "tier": "act", "stage": "auditing", "decision": "audit", "charter": "ask", "charterNote": "需人工核查"}],
                    "auto": [{"key": "k-done", "t": "2026-12-10T09:00:00Z", "title": "已完成记录", "from": "v4-panel", "tier": "act", "stage": "done", "decision": "resume", "charter": "pass"}],
                    "blocked": [{"key": "k-blk", "t": "2026-12-03T08:41:29Z", "title": "凭据护栏拦截记录", "from": "v4-panel", "tier": "act", "stage": "blocked", "charter": "block", "charterNote": "凭据：请求涉及凭据（token）", "note": "人工复核备注"}]
                }
            }"#,
        )
        .unwrap();
        assert!(st
            .apply_ext_event(&ApiExtEvent::Waker(Ok(sample)))
            .is_none());

        // 演练成功回执自动切回 Act
        st.waker_filter = WakerViewFilter::Blocked;
        st.waker_busy_key = Some(WAKER_DRILL_KEY.to_string());
        let drill_toast = st.apply_ext_event(&ApiExtEvent::WakerDecided {
            key: WAKER_DRILL_KEY.to_string(),
            result: Ok(crate::models::WakerDecideResponse {
                ok: true,
                key: Some("drill|1".to_string()),
                event: Some(json!({"stage": "woken"})),
                error: None,
            }),
        });
        assert_eq!(drill_toast.map(|(_, ok)| ok), Some(true));
        assert_eq!(st.waker_filter, WakerViewFilter::Act);
        assert!(st.waker_busy_key.is_none());

        // 常规拒绝拦截拍板回执，不乱加 done 计数
        let dec_toast = st.apply_ext_event(&ApiExtEvent::WakerDecided {
            key: "k-act".to_string(),
            result: Ok(crate::models::WakerDecideResponse {
                ok: true,
                key: Some("k-act".to_string()),
                event: Some(json!({"stage": "blocked"})),
                error: None,
            }),
        });
        assert_eq!(dec_toast.map(|(_, ok)| ok), Some(true));
        assert_eq!(st.waker.as_ref().unwrap().counts.act, 0);
        assert_eq!(st.waker.as_ref().unwrap().counts.done, 1);

        // 五视图在四主题下均可正常渲染无 panic
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            for view in WakerViewFilter::ALL {
                st.waker_filter = view;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 700.0))),
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_events_panel(ui, &api, &mut st, 1.5);
                    });
                });
                assert!(!out.shapes.is_empty());
            }
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_wave8_presence_error_taxonomy_lease_expiry_and_outbox_honesty() {
        use crate::models::{OutboxRecentItem, PresenceLeaseItem};

        let mut st = EventsPanelState::default();

        // 1) HTTP 401/500 绝不能伪装为旧版兼容视图，必须记录 presence_error
        let _ = st.apply_ext_event(&ApiExtEvent::PresenceStatus(Err(
            PresenceFetchError::Unauthorized(401, "missing token".to_string()),
        )));
        assert!(!st.presence_legacy_fallback);
        assert!(matches!(
            st.presence_error,
            Some(PresenceFetchError::Unauthorized(401, _))
        ));

        let _ = st.apply_ext_event(&ApiExtEvent::PresenceStatus(Err(
            PresenceFetchError::HttpError(500, "internal error".to_string()),
        )));
        assert!(!st.presence_legacy_fallback);
        assert!(matches!(
            st.presence_error,
            Some(PresenceFetchError::HttpError(500, _))
        ));

        // 2) 仅 HTTP 404 允许进入旧版兼容视图
        let _ = st.apply_ext_event(&ApiExtEvent::PresenceStatus(Err(
            PresenceFetchError::NotFound,
        )));
        assert!(st.presence_legacy_fallback);
        assert!(st.presence_error.is_none());

        // 3) 过期租约必须实时降级，绝不保留过期绿灯
        let expired_lease = PresenceLeaseItem {
            channel_id: "qq:onebot".to_string(),
            state: "active".to_string(),
            runtime: Some("rust_connector".to_string()),
            lease_epoch: 4,
            expires_at_ms: Some(1_000),
            ..Default::default()
        };
        assert!(expired_lease.is_expired_at(2_000));
        assert!(expired_lease.is_stale_at(2_000));
        assert!(!expired_lease.is_active_at(2_000));
        assert!(expired_lease.is_active_at(500));

        // 4) Outbox 未识别的显式状态即使 ok=true 也绝不能误判为 "sent"
        let unknown_explicit = OutboxRecentItem {
            ok: true,
            state: Some("mystery_state".to_string()),
            ..Default::default()
        };
        assert_eq!(unknown_explicit.honest_delivery_state(), "unconfirmed");

        let ok_without_receipt = OutboxRecentItem {
            ok: true,
            retcode: None,
            message_id: None,
            ..Default::default()
        };
        assert_eq!(ok_without_receipt.honest_delivery_state(), "unconfirmed");

        let ok_with_receipt = OutboxRecentItem {
            ok: true,
            retcode: Some(0),
            ..Default::default()
        };
        assert_eq!(ok_with_receipt.honest_delivery_state(), "sent");

        // 5) P0-2：ApiExtEvent::Events(Err(...)) 绝不能静默吞错，必须记录到 events_error 与 last_error
        let _ = st.apply_ext_event(&ApiExtEvent::Events(Err(
            "decode error: invalid type".to_string()
        )));
        assert_eq!(
            st.events_error.as_deref(),
            Some("decode error: invalid type")
        );
        assert!(st
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("decode error: invalid type"));
        let _ = st.apply_ext_event(&ApiExtEvent::Events(Ok(EventsResponse::default())));
        assert!(st.events_error.is_none());
    }

    #[test]
    fn switching_to_aurabot_panel_never_hits_unreachable() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = EventsPanelState::default();
        st.sub_tab = EventsSubTab::Waker;
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        let prop = defs
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        defs.families.insert(crate::theme::font_family_bold(), prop.clone());
        defs.families.insert(crate::theme::font_family_serif(), prop);
        ctx.set_fonts(defs);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_events_panel(ui, &api, &mut st, 0.0);
                // 模拟同一帧工具栏切至 AurabotPanel，再渲染一次绝不触发 unreachable!()
                st.sub_tab = EventsSubTab::AurabotPanel;
                render_events_panel(ui, &api, &mut st, 0.016);
            });
        });
        assert_eq!(st.sub_tab, EventsSubTab::AurabotPanel);
    }
}
