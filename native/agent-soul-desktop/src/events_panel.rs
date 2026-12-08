use crate::api::{ApiExtEvent, ApiHub};
use crate::models::{
    AurabotPanelStateResponse, AurabotStatusResponse, EventsResponse, OutboxResponse,
    QqConnectResponse, QqProbeResponse, QuestionItem, QuestionsResponse, WakerDecideRequest,
    WakerItem, WakerResponse,
};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, ThemeId};
use crate::ui_kit::{
    action_pill_button, nav_pill_button, paint_fading_hairline, paint_glass_panel,
    paint_glass_panel_into_slot, paint_icon, paint_obsidian_micro_brackets, paint_pill_tray,
    paint_pill_tray_into_slot, paint_radial_glow, status_beacon, toggle_pill_switch, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin,
    RichText, ScrollArea, Sense, Shape, Stroke, Ui,
};
#[cfg(test)]
use egui::Rect;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// 供零豆腐块自检审计的事件与 Aurabot 中心固定文案（严禁任何易乱码 Unicode / Emoji）
#[allow(dead_code)]
pub(crate) const EVENTS_PANEL_UI_LABELS: &[&str] = &[
    "事件、唤醒、拍板与 Aurabot QQ 中心",
    "刷新全部",
    "待决唤醒",
    "待答问题",
    "Aurabot 状态",
    "QQ 网关状态",
    "事件总数",
    "出站记录数",
    "Aurabot 控制面板",
    "QQ / OneBot 打通",
    "内置 Aurabot & QQ 一键打通",
    "唤醒台账 (Waker)",
    "向你提问 (Ask)",
    "事件总线与出站",
    "总开关 (启用 Aurabot)",
    "试运行模式 (不实发 QQ)",
    "刷新 Aurabot 面板",
    "打开完整 /aurabot 控制台",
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

/// 事件中心向外冒泡的宿主动作（例如调用安全回环浏览器打开完整 `/aurabot` 控制台）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventsPanelAction {
    OpenAurabotWeb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventsSubTab {
    AurabotPanel,
    AurabotQq,
    Waker,
    Questions,
    BusOutbox,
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
            Self::AurabotPanel => "Aurabot 控制面板",
            Self::AurabotQq => "QQ / OneBot 打通",
            Self::Waker => "唤醒台账 (Waker)",
            Self::Questions => "向你提问 (Ask)",
            Self::BusOutbox => "事件总线与出站",
        }
    }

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
    pub aurabot_panel: Option<AurabotPanelStateResponse>,
    pub aurabot_logs: Vec<Value>,
    pub qq_probe: Option<QqProbeResponse>,
    pub qq_connect: Option<QqConnectResponse>,
    pub waker: Option<WakerResponse>,
    pub questions: Option<QuestionsResponse>,
    pub events: Option<EventsResponse>,
    pub outbox: Option<OutboxResponse>,

    // 加载与错误状态
    pub probe_busy: bool,
    pub connect_busy: bool,
    pub refreshing: bool,
    pub aurabot_panel_busy: bool,
    pub aurabot_action_busy: bool,
    pub pending_post_connect_refresh: bool,
    pub pending_aurabot_refresh: bool,
    pub last_error: Option<String>,
    pub aurabot_panel_err: Option<String>,
    pub show_aurabot_logs: bool,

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
            aurabot_panel: None,
            aurabot_logs: Vec::new(),
            qq_probe: None,
            qq_connect: None,
            waker: None,
            questions: None,
            events: None,
            outbox: None,
            probe_busy: false,
            connect_busy: false,
            refreshing: false,
            aurabot_panel_busy: false,
            aurabot_action_busy: false,
            pending_post_connect_refresh: false,
            pending_aurabot_refresh: false,
            last_error: None,
            aurabot_panel_err: None,
            show_aurabot_logs: false,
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

    pub fn refresh_all(&mut self, api: &ApiHub) {
        self.refreshing = true;
        self.probe_busy = true;
        self.aurabot_panel_busy = true;
        api.fetch_aurabot_status();
        api.fetch_aurabot_panel_state();
        api.fetch_aurabot_logs(40);
        api.probe_qq_gateway();
        api.fetch_waker();
        api.fetch_questions();
        api.fetch_events();
        api.fetch_outbox();
    }

    pub fn flush_pending_refresh(&mut self, api: &ApiHub) {
        if self.pending_post_connect_refresh {
            self.pending_post_connect_refresh = false;
            api.fetch_events();
            api.fetch_outbox();
            api.fetch_aurabot_status();
            api.fetch_aurabot_panel_state();
        }
        if self.pending_aurabot_refresh {
            self.pending_aurabot_refresh = false;
            self.aurabot_panel_busy = true;
            api.fetch_aurabot_status();
            api.fetch_aurabot_panel_state();
            api.fetch_aurabot_logs(40);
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

            ApiExtEvent::AurabotPanelState(res) => {
                self.aurabot_panel_busy = false;
                self.refreshing = false;
                match res {
                    Ok(st) => {
                        self.aurabot_panel_err = if st.ok {
                            None
                        } else {
                            st.error
                                .clone()
                                .or_else(|| st.message.clone())
                                .or_else(|| Some("Aurabot 面板接口返回未就绪".to_string()))
                        };
                        self.aurabot_panel = Some(st.clone());
                    }
                    Err(e) => {
                        self.aurabot_panel_err = Some(e.clone());
                    }
                }
                None
            }

            ApiExtEvent::AurabotSaved(res) => {
                self.aurabot_action_busy = false;
                self.aurabot_panel_busy = false;
                match res {
                    Ok(st) => {
                        self.aurabot_panel_err = if st.ok { None } else { st.error.clone().or_else(|| st.message.clone()) };
                        let msg = st
                            .message
                            .clone()
                            .or_else(|| st.error.clone())
                            .unwrap_or_else(|| {
                                if st.ok {
                                    "Aurabot 设置已热保存生效".to_string()
                                } else {
                                    "Aurabot 设置保存失败".to_string()
                                }
                            });
                        self.aurabot_panel = Some(st.clone());
                        Some((msg, st.ok))
                    }
                    Err(e) => {
                        self.aurabot_panel_err = Some(e.clone());
                        Some((format!("Aurabot 设置保存失败: {e}"), false))
                    }
                }
            }

            ApiExtEvent::AurabotLogs(res) => {
                if let Ok(lg) = res {
                    if lg.ok {
                        self.aurabot_logs = lg.entries.clone();
                    }
                }
                None
            }

            ApiExtEvent::AurabotAction { action, result } => {
                self.aurabot_action_busy = false;
                match result {
                    Ok(r) => {
                        if r.ok {
                            self.pending_aurabot_refresh = true;
                        }
                        let default_msg = match action.as_str() {
                            "persona_use" => "已切换 Aurabot 活跃人格",
                            "modules_reload" => "已重新加载 Aurabot 扩展模块",
                            "snowluma_start" => "已触发 SnowLuma 启动",
                            "snowluma_stop" => "已触发 SnowLuma 停止",
                            "test_send" => "已触发 Aurabot 自测发送",
                            _ => "Aurabot 操作已执行",
                        };
                        let msg = r
                            .message
                            .clone()
                            .or_else(|| r.error.clone())
                            .unwrap_or_else(|| default_msg.to_string());
                        Some((msg, r.ok))
                    }
                    Err(e) => Some((format!("Aurabot 操作失败: {e}"), false)),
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
                if let Ok(w) = res {
                    self.waker = Some(w.clone());
                }
                None
            }

            ApiExtEvent::WakerDecided { key, result } => {
                if self.waker_busy_key.as_deref() == Some(key.as_str()) {
                    self.waker_busy_key = None;
                }
                match result {
                    Ok(r) if r.ok => {
                        self.waker_notes.remove(key);
                        if let Some(w) = &mut self.waker {
                            let before = w.views.act.len();
                            w.views.act.retain(|it| it.key != *key);
                            if w.views.act.len() < before {
                                w.counts.act = w.views.act.len();
                                w.counts.done = w.counts.done.saturating_add(1);
                            }
                        }
                        Some(("已写入唤醒台账拍板决定".to_string(), true))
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
                                item.answered_at = r.answered_at.clone().or_else(|| r.recorded_at.clone());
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
                if let Ok(e) = res {
                    self.events = Some(e.clone());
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

            _ => None,
        }
    }
}

/// 渲染原生事件、唤醒、拍板与内置 Aurabot 控制中心。
pub fn render_events_panel(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) -> Option<EventsPanelAction> {
    state.ensure_loaded(api);
    state.flush_pending_refresh(api);
    let mut panel_action: Option<EventsPanelAction> = None;

    ScrollArea::vertical()
        .id_salt("events_panel_main_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 1. 顶部高定标题栏 ───────────────────────────────────────────
            render_panel_banner(ui, api, state, elapsed, &mut panel_action);
            ui.add_space(10.0);

            // ── 2. 顶部 6 联暗玻璃 KPI 统计卡 ───────────────────────────────
            render_six_kpi_strip(ui, state, elapsed);
            ui.add_space(12.0);

            // ── 3. 5 子页暗玻璃分段切换器 ───────────────────────────────────
            render_subtab_bar(ui, api, state, elapsed);
            ui.add_space(12.0);

            // ── 4. 当前子页主体 ─────────────────────────────────────────────
            match state.sub_tab {
                EventsSubTab::AurabotPanel => {
                    render_aurabot_panel_tab(ui, api, state, elapsed, &mut panel_action);
                }
                EventsSubTab::AurabotQq => render_aurabot_qq_tab(ui, api, state, elapsed),
                EventsSubTab::Waker => render_waker_tab(ui, api, state, elapsed),
                EventsSubTab::Questions => render_questions_tab(ui, api, state, elapsed),
                EventsSubTab::BusOutbox => render_bus_outbox_tab(ui, api, state, elapsed),
            }

            ui.add_space(16.0);
        });

    panel_action
}

fn render_panel_banner(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
    panel_action: &mut Option<EventsPanelAction>,
) {
    let tp = active_palette();
    crate::ui_kit::workspace_header(
        ui,
        &tp,
        IconKind::Butterfly,
        "事件、唤醒、拍板与 Aurabot QQ 中心",
        "统一掌控内置 Aurabot 控制面板、QQ 一键打通、唤醒审批、ask_user 拍板与事件入出站总线",
        tp.accent_highlight,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Butterfly),
                "打开完整 /aurabot 控制台",
                tp.accent_highlight,
                false,
                elapsed,
            )
            .clicked()
            {
                *panel_action = Some(EventsPanelAction::OpenAurabotWeb);
            }
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.refreshing { "同步中..." } else { "刷新全部" },
                tp.accent_secondary,
                true,
                elapsed,
            )
            .clicked()
            {
                state.refresh_all(api);
            }
        },
    );
}

fn render_six_kpi_strip(ui: &mut Ui, state: &EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    let waker_pending = state.waker.as_ref().map(|w| w.counts.act).unwrap_or(0);
    let open_q_cnt = state.questions.as_ref().map(|q| q.open.len()).unwrap_or(0);

    let (ab_val, ab_sub, ab_col) = match &state.aurabot {
        Some(ab) if ab.ready => (
            "运行就绪".to_string(),
            ab.mode.clone().unwrap_or_else(|| "native".to_string()),
            crate::theme::active_palette().semantic_ok,
        ),
        Some(ab) if ab.unconfigured == Some(true) => (
            "未配置".to_string(),
            "待打通网关".to_string(),
            tp.text_muted,
        ),
        Some(ab) if ab.error.as_deref().map(|s| !s.is_empty()).unwrap_or(false) => (
            "异常".to_string(),
            truncate_chars(ab.error.as_deref().unwrap_or(""), 16),
            crate::theme::active_palette().semantic_err,
        ),
        Some(ab) => (
            ab.state
                .clone()
                .unwrap_or_else(|| "待机".to_string()),
            ab.mode.clone().unwrap_or_else(|| "builtin".to_string()),
            crate::theme::active_palette().semantic_warn,
        ),
        None => ("等待遥测".to_string(), "未拉取".to_string(), tp.text_muted),
    };

    let (qq_val, qq_col) = qq_status_badge_color(state.qq_probe.as_ref());
    let qq_sub = state
        .qq_probe
        .as_ref()
        .and_then(|p| p.login.as_ref())
        .filter(|l| l.logged_in)
        .map(|l| {
            if !l.nickname.is_empty() {
                truncate_chars(&l.nickname, 14)
            } else {
                "已登录".to_string()
            }
        })
        .unwrap_or_else(|| "OneBot 探诊".to_string());

    let event_total = state
        .events
        .as_ref()
        .map(|e| {
            e.ingress
                .as_ref()
                .and_then(|ig| ig.events.as_ref())
                .map(|b| b.total as usize)
                .unwrap_or(e.recent.len())
        })
        .unwrap_or(0);
    let event_sub = state
        .events
        .as_ref()
        .and_then(|e| e.ingress.as_ref())
        .and_then(|ig| ig.mode.clone())
        .unwrap_or_else(|| "bus".to_string());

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
    let outbox_sub = state
        .outbox
        .as_ref()
        .and_then(|o| o.egress_mode.clone().or_else(|| o.mode.clone()))
        .unwrap_or_else(|| "off".to_string());

    let cards: [(&str, String, String, Color32, IconKind); 6] = [
        (
            "待决唤醒",
            waker_pending.to_string(),
            if waker_pending > 0 {
                "需要你拍板".to_string()
            } else {
                "队列清空".to_string()
            },
            if waker_pending > 0 {
                crate::theme::active_palette().semantic_warn
            } else {
                crate::theme::active_palette().semantic_ok
            },
            IconKind::VitalPulse,
        ),
        (
            "待答问题",
            open_q_cnt.to_string(),
            if open_q_cnt > 0 {
                "ask_user 等待中".to_string()
            } else {
                "无阻塞提问".to_string()
            },
            if open_q_cnt > 0 {
                crate::theme::active_palette().semantic_err
            } else {
                tp.accent_secondary
            },
            IconKind::Warn,
        ),
        ("Aurabot 状态", ab_val, ab_sub, ab_col, IconKind::Butterfly),
        (
            "QQ 网关状态",
            qq_val.to_string(),
            qq_sub,
            qq_col,
            IconKind::DualCoreShield,
        ),
        (
            "事件总数",
            event_total.to_string(),
            format!("接入模式: {event_sub}"),
            tp.accent_secondary,
            IconKind::Layers,
        ),
        (
            "出站记录数",
            outbox_cnt.to_string(),
            format!("出站通道: {outbox_sub}"),
            tp.accent_primary,
            IconKind::FederationMesh,
        ),
    ];

    let total_w = ui.available_width().max(320.0);
    let cols = if total_w >= 1180.0 {
        6
    } else if total_w >= 540.0 {
        3
    } else {
        2
    };
    let gap = 8.0_f32;
    let card_w = ((total_w - gap * (cols as f32 - 1.0)) / cols as f32).max(120.0);

    for chunk in cards.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (title, val, sub, accent, icon) in chunk {
                let (rect, _) = ui.allocate_exact_size(vec2(card_w, 84.0), Sense::hover());
                paint_glass_panel(
                    ui.painter(),
                    rect,
                    12.0,
                    palette::mix_color(tp.bg_card, *accent, 0.05, 228),
                    *accent,
                    true,
                );
                let mut c_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(12.0, 9.0)))
                        .layout(Layout::top_down(Align::Min)),
                );
                c_ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                    paint_icon(ui.painter(), ir.center(), 12.5, *icon, *accent, elapsed);
                    ui.label(
                        RichText::new(*title)
                            .size(11.0)
                            .color(tp.text_muted),
                    );
                });
                c_ui.add_space(4.0);
                c_ui.label(
                    crate::ui_kit::bold_text(val.as_str(), 20.0, *accent),
                );
                c_ui.add_space(2.0);
                c_ui.label(
                    RichText::new(sub.as_str())
                        .size(11.0)
                        .color(tp.text_secondary),
                );
            }
        });
        ui.add_space(8.0);
    }
}

fn render_subtab_bar(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) {
    let w = ui.available_width().max(320.0);
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(7, 5))
        .show(ui, |ui| {
            ui.set_min_width((w - 14.0).max(200.0));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                for tab in EventsSubTab::ALL {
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
                            EventsSubTab::AurabotPanel => {
                                state.aurabot_panel_busy = true;
                                api.fetch_aurabot_status();
                                api.fetch_aurabot_panel_state();
                                api.fetch_aurabot_logs(40);
                            }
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
            });
        });
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    if is_editorial {
        let r = inner.response.rect;
        ui.painter().set(
            bg_slot,
            Shape::line_segment(
                [r.left_bottom(), r.right_bottom()],
                Stroke::new(0.65_f32, palette::with_alpha(tp.hairline, 200)),
            ),
        );
    } else {
        let mut st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.use_chamfer { 0.0 } else { 12.0 }),
            Some(tp.bg_glass_strong),
            Some(state.sub_tab.accent()),
            None,
            true,
            None,
        );
        if tp.glass_refraction > 0.02 {
            st.blur_layer = BlurSourceLayer::L1StageBackdrop;
        }
        soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, inner.response.rect, &st);
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 1：内置 Aurabot Native 完整原生控制面板（直连 /aurabot/api/*）
// ═════════════════════════════════════════════════════════════════════════════

fn render_aurabot_panel_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
    panel_action: &mut Option<EventsPanelAction>,
) {
    let tp = active_palette();
    let ab_status = state.aurabot.as_ref();
    let ab_mounted = ab_status.map(|a| a.ready).unwrap_or(false);
    let panel = state.aurabot_panel.as_ref();
    let panel_ok = panel.map(|p| p.ok).unwrap_or(false);

    let cfg_enabled = panel
        .and_then(|p| p.config.get("enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let cfg_dry_run = panel
        .and_then(|p| p.config.get("dryRun"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let cfg_gateway = panel
        .and_then(|p| p.config.get("gateway"))
        .and_then(|v| v.as_str())
        .unwrap_or("onebot");
    let cfg_safe_mode = panel
        .and_then(|p| p.config.get("safeMode"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let cur_persona = panel
        .and_then(|p| p.config.get("persona"))
        .and_then(|p| p.get("current"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let allow_groups_cnt = panel
        .and_then(|p| p.config.get("allow"))
        .and_then(|a| a.get("groups"))
        .and_then(|g| g.as_array())
        .map(|arr| arr.len())
        .unwrap_or(0);

    let hero_accent = if ab_mounted && cfg_enabled {
        tp.semantic_ok
    } else if ab_mounted {
        tp.accent_highlight
    } else {
        tp.semantic_warn
    };

    // ── 1. Aurabot Native 控制台 Hero（总开关 / 试运行 / 自测 / 独立网页控制台） ──
    let mut save_patch: Option<Value> = None;
    let mut switch_to_qq_tab = false;

    let hero_slot = ui.painter().add(Shape::Noop);
    let hero_inner = Frame::NONE
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(200.0));

            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
                let breath = 0.5 + 0.5 * (elapsed * 2.0).sin();
                paint_radial_glow(
                    ui.painter(),
                    ir.center(),
                    24.0 + breath * 5.0,
                    hero_accent,
                    (44.0 + 24.0 * breath) as u8,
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
                        ui.label(crate::ui_kit::bold_text(
                            "内置 Aurabot Native 社交控制面板",
                            16.0,
                            tp.text_primary,
                        ));
                        let state_text = if ab_mounted {
                            format!(
                                "已挂载 · {}",
                                ab_status.and_then(|a| a.mode.as_deref()).unwrap_or("native")
                            )
                        } else {
                            ab_status
                                .and_then(|a| a.state.as_deref())
                                .unwrap_or("待初始化")
                                .to_string()
                        };
                        status_beacon(ui, &state_text, hero_accent, ab_mounted, elapsed);
                        if let Some(p) = panel {
                            if !p.version.is_empty() {
                                mini_badge(ui, &format!("v{}", p.version), tp.accent_secondary);
                            }
                        }
                        if cfg_safe_mode {
                            mini_badge(ui, "安全模式", tp.semantic_warn);
                        }
                    });
                    ui.add_space(3.0);
                    let subtitle = ab_status
                        .and_then(|a| a.reason.as_deref())
                        .filter(|s| !s.is_empty())
                        .or(state.aurabot_panel_err.as_deref())
                        .unwrap_or("AgentSoul v4 原生内置社交闭环：直接掌控总开关、SnowLuma、人格、模块热重载与实时日志。");
                    ui.label(RichText::new(subtitle).size(12.5).color(tp.text_secondary));
                });
            });

            if let Some(err) = state
                .aurabot_panel_err
                .as_deref()
                .filter(|s| !s.is_empty())
            {
                ui.add_space(8.0);
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_card, tp.semantic_warn, 0.12, 224))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.semantic_warn, 130)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("面板遥测提示: {err}"))
                                .size(12.0)
                                .color(tp.text_primary),
                        );
                    });
            }

            ui.add_space(12.0);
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

            // 热开关行：总开关 & 试运行
            if panel_ok {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(16.0, 8.0);
                    let mut en = cfg_enabled;
                    if toggle_pill_switch(ui, &mut en, "总开关 (启用 Aurabot)", tp.semantic_ok)
                        .changed()
                        && !state.aurabot_action_busy
                    {
                        save_patch = Some(json!({ "enabled": en }));
                    }
                    let mut dry = cfg_dry_run;
                    if toggle_pill_switch(
                        ui,
                        &mut dry,
                        "试运行模式 (不实发 QQ)",
                        tp.semantic_warn,
                    )
                    .changed()
                        && !state.aurabot_action_busy
                    {
                        save_patch = Some(json!({ "dryRun": dry }));
                    }
                    mini_badge(
                        ui,
                        &format!("网关模式: {cfg_gateway}"),
                        tp.accent_secondary,
                    );
                    mini_badge(
                        ui,
                        &format!("白名单群: {allow_groups_cnt}"),
                        tp.accent_primary,
                    );
                });
                ui.add_space(12.0);
            }

            // 操作胶囊行
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.aurabot_panel_busy {
                        "读取面板中..."
                    } else {
                        "刷新 Aurabot 面板"
                    },
                    tp.accent_secondary,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.aurabot_panel_busy
                {
                    state.aurabot_panel_busy = true;
                    api.fetch_aurabot_status();
                    api.fetch_aurabot_panel_state();
                    api.fetch_aurabot_logs(40);
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    "打开完整 /aurabot 控制台",
                    tp.accent_highlight,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    *panel_action = Some(EventsPanelAction::OpenAurabotWeb);
                }

                if panel_ok
                    && action_pill_button(
                        ui,
                        Some(IconKind::Butterfly),
                        if state.aurabot_action_busy {
                            "执行中..."
                        } else {
                            "发送自测消息"
                        },
                        tp.semantic_ok,
                        false,
                        elapsed,
                    )
                    .clicked()
                    && !state.aurabot_action_busy
                {
                    state.aurabot_action_busy = true;
                    api.aurabot_test_send();
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::DualCoreShield),
                    "前往 QQ / OneBot 打通",
                    tp.semantic_info,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    switch_to_qq_tab = true;
                }
            });
        });

    let hero_rect = hero_inner.response.rect;
    paint_glass_panel_into_slot(
        ui.painter(),
        hero_slot,
        hero_rect,
        16.0,
        palette::mix_color(tp.bg_glass_strong, hero_accent, 0.06, 236),
        hero_accent,
        true,
    );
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

    if let Some(patch) = save_patch {
        state.aurabot_action_busy = true;
        api.save_aurabot_config(patch);
    }
    if switch_to_qq_tab {
        state.sub_tab = EventsSubTab::AurabotQq;
        api.probe_qq_gateway();
    }

    let Some(p) = state.aurabot_panel.clone().filter(|x| x.ok) else {
        ui.add_space(12.0);
        glass_section_box(ui, tp.accent_secondary, |ui| {
            ui.label(crate::ui_kit::bold_text(
                "Aurabot 面板数据尚未就绪",
                14.0,
                tp.text_primary,
            ));
            ui.add_space(5.0);
            ui.label(
                RichText::new(
                    "请确认 Core 已开启 aurabot.enabled = true 并完成挂载；也可直接点击上方「打开完整 /aurabot 控制台」在浏览器查看。",
                )
                .size(12.5)
                .color(tp.text_secondary),
            );
        });
        return;
    };

    // ── 2. 四联核心生态状态卡（心情 / 表情与语音 / SnowLuma / OneBot 通道） ──
    ui.add_space(12.0);
    let mood_val = p
        .mood
        .get("value")
        .and_then(|v| v.as_f64())
        .map(|v| format!("{v:.0} / 100"))
        .unwrap_or_else(|| "--".to_string());
    let mood_lbl = p
        .mood
        .get("label")
        .and_then(|v| v.as_str())
        .unwrap_or("心情平稳");
    let sticker_cnt = p
        .stickers
        .get("count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let edge_tts = p
        .voice
        .get("edgeInstalled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let sl_installed = p
        .snowluma
        .get("installed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let sl_running = p
        .snowluma
        .get("running")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let ob_owner = p
        .onebot
        .get("owner")
        .and_then(|v| v.as_str())
        .unwrap_or("core-events-ingress");
    let ob_state = p
        .onebot
        .get("state")
        .and_then(|v| v.as_str())
        .unwrap_or("stopped");
    let ob_nick = p
        .onebot
        .get("login")
        .and_then(|l| l.get("nickname"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());

    let cols_w = ui.available_width().max(320.0);
    if cols_w >= 860.0 {
        ui.columns(4, |cols| {
            sub_metric_card(
                &mut cols[0],
                "当前心情状态",
                &mood_val,
                mood_lbl,
                tp.accent_highlight,
            );
            sub_metric_card(
                &mut cols[1],
                "表情库与语音引擎",
                &format!("{sticker_cnt} 张表情"),
                if edge_tts {
                    "Edge 语音可用"
                } else {
                    "本地/默认语音"
                },
                tp.accent_secondary,
            );
            sub_metric_card(
                &mut cols[2],
                "活跃社交会话",
                &format!("{} 个会话", p.sessions.len()),
                &format!("已加载 {} 个模块", p.modules.len()),
                tp.semantic_info,
            );
            sub_metric_card(
                &mut cols[3],
                "OneBot & SnowLuma",
                if sl_running {
                    "SnowLuma 运行中"
                } else if ob_owner == "core-events-ingress" {
                    "Core 事件托管"
                } else {
                    ob_state
                },
                ob_nick.unwrap_or(if sl_installed {
                    "SnowLuma 已安装"
                } else {
                    "标准 OneBot 接入"
                }),
                if sl_running || ob_owner == "core-events-ingress" {
                    tp.semantic_ok
                } else {
                    tp.semantic_warn
                },
            );
        });
    } else {
        ui.columns(2, |cols| {
            sub_metric_card(
                &mut cols[0],
                "当前心情状态",
                &mood_val,
                mood_lbl,
                tp.accent_highlight,
            );
            sub_metric_card(
                &mut cols[1],
                "表情库与会话",
                &format!("{sticker_cnt} 表情 / {} 会话", p.sessions.len()),
                if sl_running {
                    "SnowLuma 运行中"
                } else {
                    ob_owner
                },
                tp.accent_secondary,
            );
        });
    }

    if sl_installed {
        ui.add_space(10.0);
        glass_section_box(
            ui,
            if sl_running {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            },
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::ui_kit::bold_text(
                        "SnowLuma 本地网关控制",
                        14.0,
                        tp.text_primary,
                    ));
                    status_beacon(
                        ui,
                        if sl_running { "运行中" } else { "已停止" },
                        if sl_running {
                            tp.semantic_ok
                        } else {
                            tp.semantic_warn
                        },
                        sl_running,
                        elapsed,
                    );
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        "启动 SnowLuma",
                        tp.semantic_ok,
                        !sl_running,
                        elapsed,
                    )
                    .clicked()
                        && !state.aurabot_action_busy
                    {
                        state.aurabot_action_busy = true;
                        api.aurabot_snowluma_action(true);
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "停止 SnowLuma",
                        tp.semantic_err,
                        false,
                        elapsed,
                    )
                    .clicked()
                        && !state.aurabot_action_busy
                    {
                        state.aurabot_action_busy = true;
                        api.aurabot_snowluma_action(false);
                    }
                });
            },
        );
    }

    // ── 3. 人格与角色热切换 ───────────────────────────────────────────────────
    ui.add_space(12.0);
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "人格与角色切换",
                14.0,
                tp.text_primary,
            ));
            mini_badge(
                ui,
                &format!("共 {} 套人格", p.personas.len()),
                tp.accent_primary,
            );
            if !cur_persona.is_empty() {
                mini_badge(ui, &format!("当前: {cur_persona}"), tp.semantic_ok);
            }
        });
        ui.add_space(8.0);
        if p.personas.is_empty() {
            ui.label(
                RichText::new("暂未发现可切换的 Aurabot 人格配置。")
                    .size(12.5)
                    .color(tp.text_muted),
            );
        } else {
            let mut pick_persona: Option<String> = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for item in &p.personas {
                    let pid = item
                        .get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if pid.is_empty() {
                        continue;
                    }
                    let pname = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(pid);
                    let active = pid == cur_persona;
                    let label = if active {
                        format!("{pname} (当前)")
                    } else {
                        pname.to_string()
                    };
                    if mini_toggle_chip(ui, &label, active, tp.accent_primary).clicked()
                        && !active
                        && !state.aurabot_action_busy
                    {
                        pick_persona = Some(pid.to_string());
                    }
                }
            });
            if let Some(pid) = pick_persona {
                state.aurabot_action_busy = true;
                api.use_aurabot_persona(pid);
            }
        }
    });

    // ── 4. 已加载扩展模块管理与热重载 ─────────────────────────────────────────
    ui.add_space(12.0);
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "已加载扩展模块",
                14.0,
                tp.text_primary,
            ));
            mini_badge(
                ui,
                &format!("{} 个模块", p.modules.len()),
                tp.accent_secondary,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重载全部模块",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.aurabot_action_busy
                {
                    state.aurabot_action_busy = true;
                    api.reload_aurabot_module(None);
                }
            });
        });
        ui.add_space(8.0);
        if p.modules.is_empty() {
            ui.label(
                RichText::new("当前没有已注册的 Aurabot 模块。")
                    .size(12.5)
                    .color(tp.text_muted),
            );
        } else {
            let mut reload_id: Option<String> = None;
            for m in &p.modules {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("module");
                let mname = m
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(mid);
                let enabled = m
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let builtin = m
                    .get("builtin")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let err = m
                    .get("error")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty());
                let desc = m
                    .get("description")
                    .and_then(|v| v.as_str())
                    .or_else(|| m.get("summary").and_then(|v| v.as_str()))
                    .unwrap_or("");
                let m_accent = if err.is_some() {
                    tp.semantic_err
                } else if enabled {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                };
                accent_item_card(ui, m_accent, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::ui_kit::bold_text(mname, 13.0, tp.text_primary));
                        mini_badge(ui, mid, tp.accent_secondary);
                        if builtin {
                            mini_badge(ui, "内置", tp.accent_primary);
                        }
                        mini_badge(
                            ui,
                            if err.is_some() {
                                "异常"
                            } else if enabled {
                                "运行中"
                            } else {
                                "已关闭"
                            },
                            m_accent,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if mini_toggle_chip(ui, "重载", false, tp.accent_secondary).clicked()
                                && !state.aurabot_action_busy
                            {
                                reload_id = Some(mid.to_string());
                            }
                        });
                    });
                    if let Some(e) = err {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(truncate_chars(e, 160))
                                .size(11.5)
                                .color(tp.semantic_err),
                        );
                    } else if !desc.trim().is_empty() {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(truncate_chars(desc, 140))
                                .size(11.5)
                                .color(tp.text_secondary),
                        );
                    }
                });
                ui.add_space(5.0);
            }
            if let Some(id) = reload_id {
                state.aurabot_action_busy = true;
                api.reload_aurabot_module(Some(id));
            }
        }
    });

    // ── 5. 活跃社交会话与实时运行日志 ─────────────────────────────────────────
    ui.add_space(12.0);
    glass_section_box(ui, tp.semantic_info, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "活跃社交会话与实时运行日志",
                14.0,
                tp.text_primary,
            ));
            mini_badge(
                ui,
                &format!("{} 个活跃会话", p.sessions.len()),
                tp.semantic_info,
            );
            mini_badge(
                ui,
                &format!("{} 条最近日志", state.aurabot_logs.len()),
                tp.accent_secondary,
            );
            if mini_toggle_chip(
                ui,
                if state.show_aurabot_logs {
                    "收起日志流"
                } else {
                    "展开实时日志"
                },
                state.show_aurabot_logs,
                tp.semantic_info,
            )
            .clicked()
            {
                state.show_aurabot_logs = !state.show_aurabot_logs;
                if state.show_aurabot_logs {
                    api.fetch_aurabot_logs(60);
                }
            }
        });

        if !p.sessions.is_empty() {
            ui.add_space(8.0);
            for sess in p.sessions.iter().take(12) {
                let sid = sess
                    .get("chatId")
                    .or_else(|| sess.get("sessionId"))
                    .or_else(|| sess.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("session");
                let title = sess
                    .get("name")
                    .or_else(|| sess.get("title"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(sid);
                let turns = sess
                    .get("turns")
                    .or_else(|| sess.get("messages"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let busy = sess
                    .get("busy")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                accent_item_card(
                    ui,
                    if busy { tp.semantic_warn } else { tp.semantic_info },
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(crate::ui_kit::bold_text(
                                truncate_chars(title, 42),
                                12.5,
                                tp.text_primary,
                            ));
                            mini_badge(
                                ui,
                                if busy { "处理中" } else { "空闲" },
                                if busy { tp.semantic_warn } else { tp.semantic_ok },
                            );
                            if turns > 0 {
                                mini_badge(ui, &format!("{turns} 轮"), tp.accent_secondary);
                            }
                        });
                    },
                );
                ui.add_space(4.0);
            }
        }

        if state.show_aurabot_logs {
            ui.add_space(8.0);
            if state.aurabot_logs.is_empty() {
                ui.label(
                    RichText::new("暂无 Aurabot 运行日志记录。")
                        .size(12.0)
                        .color(tp.text_muted),
                );
            } else {
                Frame::NONE
                    .fill(tp.bg_input)
                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        for entry in state.aurabot_logs.iter().rev().take(24) {
                            let lvl = entry
                                .get("level")
                                .and_then(|v| v.as_str())
                                .unwrap_or("info");
                            let area = entry
                                .get("area")
                                .and_then(|v| v.as_str())
                                .unwrap_or("aurabot");
                            let msg = entry
                                .get("message")
                                .or_else(|| entry.get("text"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let col = match lvl {
                                "error" => tp.semantic_err,
                                "warn" => tp.semantic_warn,
                                _ => tp.text_secondary,
                            };
                            ui.label(
                                RichText::new(format!(
                                    "[{}][{}] {}",
                                    lvl.to_uppercase(),
                                    area,
                                    truncate_chars(msg, 120)
                                ))
                                .size(11.0)
                                .monospace()
                                .color(col),
                            );
                        }
                    });
            }
        }
    });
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
    let http_ok = probe.and_then(|p| p.http.as_ref()).map(|h| h.reachable).unwrap_or(false);
    let ws_ok = probe.and_then(|p| p.ws.as_ref()).map(|w| w.reachable).unwrap_or(false);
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
    paint_pill_tray(p, rect, 12.0, tray_col);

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
            (QqTrackStepState::Done, QqTrackStepState::Done) => crate::theme::active_palette().semantic_ok,
            (QqTrackStepState::Done, QqTrackStepState::Active) => tp.accent_secondary,
            (QqTrackStepState::Done, QqTrackStepState::Warn) => crate::theme::active_palette().semantic_warn,
            (QqTrackStepState::Done, QqTrackStepState::Failed) => crate::theme::active_palette().semantic_err,
            _ => palette::with_alpha(tp.border_glass, 165),
        };
        if states[i] == QqTrackStepState::Done {
            p.line_segment([a, b], Stroke::new(4.2_f32, palette::with_alpha(seg_col, 34)));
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
                    FontId::proportional(11.0),
                    tp.text_primary,
                );
            }
            _ => {
                p.text(
                    c,
                    Align2::CENTER_CENTER,
                    (idx + 1).to_string(),
                    FontId::proportional(11.0),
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
            FontId::proportional(11.0),
            lbl_col,
        );
    }
}

fn render_aurabot_qq_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) {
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
                    let mut obj = Map::new();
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
                    api.connect_qq_one_click(Value::Object(obj));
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

            // 可折叠高级参数区（严格零预填隐私路径或 QQ 号！）
            if state.show_advanced_qq {
                ui.add_space(12.0);
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_input, 222))
                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                "全部字段均为可选项。留空时由后端自动从现有 config.json 或标准回环端口探测；Token 仅注入进程内存环境变量，绝不落盘明文。",
                            )
                            .size(11.0)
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
                                    .size(11.0)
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
        glass_section_box(ui, accent, |ui| {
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
                ui.label(
                    crate::ui_kit::bold_text("QQ / OneBot 一键打通执行轨迹", 14.0, tp.text_primary),
                );
                status_beacon(
                    ui,
                    if conn.connected { "打通成功" } else { "待处理" },
                    accent,
                    conn.connected,
                    elapsed,
                );
            });

            if !conn.steps.is_empty() {
                ui.add_space(8.0);
                for (i, step) in conn.steps.iter().enumerate() {
                    let scol = if step.ok {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_err
                    };
                    Frame::NONE
                        .fill(palette::mix_color(tp.bg_card, scol, 0.07, 215))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(scol, 105)))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(11, 7))
                        .show(ui, |ui| {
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
                                ui.label(
                                    crate::ui_kit::bold_text(format!(
                                        "{}. {}",
                                        i + 1,
                                        qq_step_title_zh(&step.id)
                                    ), 12.5, scol),
                                );
                                ui.label(
                                    RichText::new(step.detail.as_str())
                                        .size(12.5)
                                        .color(tp.text_primary),
                                );
                            });
                        });
                    ui.add_space(5.0);
                }
            }

            ui.add_space(6.0);
            let next_guide = qq_next_action_guide_zh(&conn.next_action, &conn.hint);
            Frame::NONE
                .fill(palette::mix_color(tp.bg_elevated, accent, 0.12, 225))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 145)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.label(
                        crate::ui_kit::bold_text("下一步指引", 11.0, accent),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(next_guide)
                            .size(12.5)
                            .color(tp.text_primary),
                    );
                });
        });
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 2：唤醒台账 (Waker)
// ═════════════════════════════════════════════════════════════════════════════

fn render_waker_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    glass_section_box(ui, crate::theme::active_palette().semantic_warn, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                crate::ui_kit::bold_text("唤醒台账五视图", 14.0, tp.text_primary),
            );
            let filter_slot = ui.painter().add(Shape::Noop);
            let filter_inner = Frame::NONE
                .inner_margin(Margin::symmetric(5, 3))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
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
                            if mini_toggle_chip(ui, &label, state.waker_filter == f, crate::theme::active_palette().semantic_warn)
                                .clicked()
                            {
                                state.waker_filter = f;
                            }
                        }
                    });
                });
            paint_pill_tray_into_slot(
                ui.painter(),
                filter_slot,
                filter_inner.response.rect,
                11.0,
                crate::theme::active_palette().semantic_warn,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新台账",
                    crate::theme::active_palette().semantic_warn,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_waker();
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
                .unwrap_or("当前视图下暂无唤醒记录");
            ui.label(
                RichText::new(reason)
                    .size(12.5)
                    .color(tp.text_muted),
            );
            return;
        }

        let mut decide_req: Option<WakerDecideRequest> = None;
        for item in &items {
            let can_decide = state.waker_filter == WakerViewFilter::Act;
            let accent = if can_decide {
                crate::theme::active_palette().semantic_warn
            } else {
                tp.accent_secondary
            };
            accent_item_card(ui, accent, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            crate::ui_kit::bold_text(if item.title.is_empty() {
                                item.key.as_str()
                            } else {
                                item.title.as_str()
                            }, 14.0, tp.text_primary),
                        );
                        if let Some(tier) = item.tier.as_deref() {
                            mini_badge(ui, tier, tp.accent_primary);
                        }
                        if let Some(stage) = item.stage.as_deref() {
                            mini_badge(ui, stage, accent);
                        }
                        if let Some(dec) = item.decision.as_deref() {
                            mini_badge(ui, dec, crate::theme::active_palette().semantic_ok);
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
                            .size(11.0)
                            .monospace()
                            .color(tp.text_muted),
                    );
                    if let Some(note) = item
                        .note
                        .as_deref()
                        .or(item.charter_note.as_deref())
                        .filter(|s| !s.is_empty())
                    {
                        ui.add_space(5.0);
                        ui.label(
                            RichText::new(note)
                                .size(12.5)
                                .color(tp.text_secondary),
                        );
                    }

                    if can_decide {
                        ui.add_space(9.0);
                        let note_buf = state.waker_notes.entry(item.key.clone()).or_default();
                        ui.horizontal(|ui| {
                            Frame::NONE
                                .fill(tp.bg_input)
                                .stroke(Stroke::new(1.0_f32, tp.border_glass))
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(note_buf)
                                            .frame(false)
                                            .hint_text("可选拍板备注...")
                                            .desired_width(220.0),
                                    );
                                });
                            let busy = state.waker_busy_key.as_deref() == Some(item.key.as_str());
                            if action_pill_button(
                                ui,
                                Some(IconKind::Check),
                                if busy { "提交中..." } else { "放行" },
                                crate::theme::active_palette().semantic_ok,
                                true,
                                elapsed,
                            )
                            .clicked()
                                && !busy
                            {
                                decide_req = Some(WakerDecideRequest {
                                    key: item.key.clone(),
                                    decision: Some("allow".to_string()),
                                    charter: None,
                                    charter_note: None,
                                    note: non_empty(note_buf),
                                });
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "跳过",
                                crate::theme::active_palette().semantic_err,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !busy
                            {
                                decide_req = Some(WakerDecideRequest {
                                    key: item.key.clone(),
                                    decision: Some("skip".to_string()),
                                    charter: None,
                                    charter_note: None,
                                    note: non_empty(note_buf),
                                });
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

fn render_questions_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) {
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
            ui.label(
                crate::ui_kit::bold_text(format!("待你拍板的问题 ({})", open_list.len()), 14.0, tp.text_primary),
            );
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
                                ui.label(
                                    RichText::new(at)
                                        .size(11.0)
                                        .color(tp.text_muted),
                                );
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            crate::ui_kit::bold_text(q.question.as_str(), 14.0, tp.text_primary),
                        );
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
                                ui.label(
                                    RichText::new("建议选项:")
                                        .size(11.0)
                                        .color(tp.text_muted),
                                );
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
        ui.label(
            crate::ui_kit::bold_text(format!("历史已答记录 ({})", answered_list.len()), 14.0, tp.text_primary),
        );
        ui.add_space(8.0);
        if answered_list.is_empty() {
            ui.label(
                RichText::new("暂无历史已答记录")
                    .size(12.5)
                    .color(tp.text_muted),
            );
        } else {
            for q in answered_list.iter().take(20) {
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_card, 200))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 100)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            mini_badge(ui, "已回答", crate::theme::active_palette().semantic_ok);
                            ui.label(
                                crate::ui_kit::bold_text(q.question.as_str(), 12.5, tp.text_primary),
                            );
                        });
                        if let Some(ans) = q.answer.as_deref() {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!("回复: {ans}"))
                                    .size(12.5)
                                    .color(crate::theme::active_palette().accent_highlight),
                            );
                        }
                        if let Some(at) = q.answered_at.as_deref() {
                            ui.label(
                                RichText::new(format!("时间: {at}"))
                                    .size(11.0)
                                    .color(tp.text_muted),
                            );
                        }
                    });
                ui.add_space(6.0);
            }
        }
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 4：事件总线与出站
// ═════════════════════════════════════════════════════════════════════════════

fn render_bus_outbox_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.horizontal(|ui| {
        ui.label(
            crate::ui_kit::bold_text("入站事件接入与出站通道实时时间轴", 14.0, tp.text_primary),
        );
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
        glass_section_box(&mut cols[0], tp.accent_secondary, |ui| {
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
            ui.add_space(6.0);

            if let Some(ev) = &state.events {
                if let Some(ig) = &ev.ingress {
                    ui.label(
                        RichText::new(format!(
                            "模式: {}  |  去重计数: {}  |  最后来源: {}",
                            ig.mode.as_deref().unwrap_or("off"),
                            ig.dedup_count,
                            ig.last_source.as_deref().unwrap_or("--")
                        ))
                        .size(11.0)
                        .color(tp.text_secondary),
                    );
                    if let Some(err) = ig.last_error.as_deref().filter(|s| !s.is_empty()) {
                        ui.label(
                            RichText::new(format!("最近错误: {}", truncate_chars(err, 90)))
                                .size(11.0)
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
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(tp.text_muted),
                                            );
                                        }
                                    });
                                    if let Some(ptr) = it.raw_ptr.as_deref() {
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(ptr)
                                                .size(11.0)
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
                                .size(11.0)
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
        glass_section_box(&mut cols[1], tp.accent_primary, |ui| {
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
            ui.add_space(6.0);

            if let Some(ob) = &state.outbox {
                if let Some(st) = &ob.stats {
                    ui.label(
                        RichText::new(format!(
                            "已发送: {}  |  去重拦截: {}  |  失败: {}  |  模式: {}",
                            st.sent,
                            st.deduped,
                            st.failed,
                            ob.egress_mode
                                .as_deref()
                                .or(ob.mode.as_deref())
                                .unwrap_or("off")
                        ))
                        .size(11.0)
                        .color(tp.text_secondary),
                    );
                }
                ui.add_space(8.0);
                if ob.recent.is_empty() {
                    ui.label(
                        RichText::new("暂无最近出站投递记录")
                            .size(12.5)
                            .color(tp.text_muted),
                    );
                } else {
                    for rec in ob.recent.iter().rev().take(24) {
                        let col = if rec.deduped {
                            crate::theme::active_palette().semantic_warn
                        } else if rec.ok {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            crate::theme::active_palette().semantic_err
                        };
                        let st_txt = if rec.deduped {
                            "已去重"
                        } else if rec.ok {
                            "发送成功"
                        } else {
                            "发送失败"
                        };
                        accent_item_card(ui, col, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                mini_badge(ui, st_txt, col);
                                if let Some(act) = rec.action.as_deref() {
                                    ui.label(
                                        RichText::new(act)
                                            .size(11.0)
                                            .monospace()
                                            .color(tp.text_primary),
                                    );
                                }
                                if let Some(at) = rec.at.as_deref() {
                                    ui.label(
                                        RichText::new(at)
                                            .size(11.0)
                                            .color(tp.text_muted),
                                    );
                                }
                            });
                            if let Some(prev) = rec.preview.as_deref().filter(|s| !s.is_empty()) {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(truncate_chars(prev, 120))
                                        .size(11.0)
                                        .color(tp.text_secondary),
                                );
                            }
                            if let Some(err) = rec.error.as_deref().filter(|s| !s.is_empty()) {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(truncate_chars(err, 120))
                                        .size(11.0)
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
        Some("auth_failed") => ("Token 认证失败", crate::theme::active_palette().semantic_err),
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

/// 带左侧 3px 抗锯齿语义色柱的七曜 SDF 子项卡片（Waker / Ask / 入站 / 出站统一复用）
fn accent_item_card(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 17,
            right: 13,
            top: 11,
            bottom: 11,
        })
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 6.0).max(140.0));
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        accent,
        if tp.is_light { 0.025 } else { 0.055 },
        if tp.is_light { 244 } else { 216 },
    );
    let mut st = SdfSurfaceStyle::from_theme(
        &tp,
        None,
        Some(fill),
        Some(accent),
        Some(accent),
        false,
        ui.ctx().input(|i| i.pointer.hover_pos()),
    );
    st.left_bar_width = 3.0;
    if tp.glass_refraction > 0.02 {
        st.blur_layer = BlurSourceLayer::L1StageBackdrop;
    }
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, rect, &st);
    if cur_theme == ThemeId::ObsidianPrism {
        paint_obsidian_micro_brackets(ui.painter(), rect, palette::with_alpha(accent, 130), 6.5);
    }
}

fn sub_metric_card(ui: &mut Ui, title: &str, value: &str, detail: &str, accent: Color32) {
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE.inner_margin(Margin::same(10)).show(ui, |ui| {
        ui.set_min_width((ui.available_width() - 4.0).max(120.0));
        ui.label(RichText::new(title).size(11.0).color(tp.text_muted));
        ui.add_space(3.0);
        ui.label(crate::ui_kit::bold_text(value, 14.0, accent));
        ui.add_space(2.0);
        ui.label(
            RichText::new(truncate_chars(detail, 44))
                .size(11.0)
                .monospace()
                .color(tp.text_secondary),
        );
    });
    let mut st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.use_chamfer { 0.0 } else if tp.is_light { 4.0 } else { 10.0 }),
        Some(palette::mix_color(
            tp.bg_input,
            accent,
            if tp.is_light { 0.03 } else { 0.06 },
            if tp.is_light { 240 } else { 216 },
        )),
        Some(accent),
        None,
        false,
        None,
    );
    st.shadow_blur = 0.0;
    st.shadow_color = Color32::TRANSPARENT;
    st.blur_layer = BlurSourceLayer::None;
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
}

fn labeled_input(ui: &mut Ui, label: &str, buf: &mut String, hint: &str, secret: bool) {
    let tp = active_palette();
    ui.vertical(|ui| {
        ui.label(
            RichText::new(label)
                .size(11.0)
                .color(tp.text_secondary),
        );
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
            Some(if tp.use_chamfer { 0.0 } else if tp.is_light { 4.0 } else { 8.0 }),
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

#[cfg(test)]
mod events_p0_tests {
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

        // 在 1024px 窄窗下四主题渲染 5 大子页（含内置 Aurabot 完整控制面板，均应非空无 panic）
        let panel_sample: AurabotPanelStateResponse = serde_json::from_str(
            r#"{"ok":true,"version":"1.2.0","config":{"enabled":true,"dryRun":false,"gateway":"snowluma","safeMode":false,"persona":{"current":"whale"},"allow":{"groups":["10001"]}},"onebot":{"owner":"core-events-ingress","state":"stopped"},"snowluma":{"installed":true,"running":true},"mood":{"value":86,"label":"元气满满"},"stickers":{"count":42},"voice":{"edgeInstalled":true},"sessions":{"group:10001":{"sessionId":"s_group_10001","preset":"aurabot-social","level":"social","createdAt":1733600000000,"title":"测试群"}},"personas":[{"id":"whale","name":"大肥鱼"},{"id":"scholar","name":"书房助手"}],"modules":[{"id":"stickers","name":"表情包库","enabled":true,"builtin":true,"description":"自动收发表情"}]}"#,
        )
        .unwrap();
        st.apply_ext_event(&ApiExtEvent::AurabotPanelState(Ok(panel_sample)));
        st.show_aurabot_logs = true;
        st.apply_ext_event(&ApiExtEvent::AurabotLogs(Ok(crate::models::AurabotLogsResponse {
            ok: true,
            entries: vec![json!({"level": "info", "area": "core", "message": "Aurabot 面板初始化完成"})],
            ..Default::default()
        })));
        assert!(st.aurabot_panel.as_ref().map(|p| p.ok).unwrap_or(false));
        assert_eq!(EventsSubTab::ALL.len(), 5);
        assert_eq!(EventsPanelState::default().sub_tab, EventsSubTab::AurabotPanel);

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
}
