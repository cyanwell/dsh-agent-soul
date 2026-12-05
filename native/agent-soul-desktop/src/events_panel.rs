use crate::api::{ApiExtEvent, ApiHub};
use crate::models::{
    AurabotStatusResponse, EventsResponse, OutboxResponse, QqConnectResponse, QqProbeResponse,
    QuestionItem, QuestionsResponse, WakerDecideRequest, WakerItem, WakerResponse,
};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, nav_pill_button, paint_fading_hairline, paint_glass_panel,
    paint_glass_panel_into_slot, paint_icon, paint_pill_tray, paint_pill_tray_into_slot,
    paint_radial_glow, status_beacon, toggle_pill_switch, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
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
    "内置 Aurabot & QQ 一键打通",
    "唤醒台账 (Waker)",
    "向你提问 (Ask)",
    "事件总线与出站",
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
    AurabotQq,
    Waker,
    Questions,
    BusOutbox,
}

impl EventsSubTab {
    pub const ALL: [Self; 4] = [
        Self::AurabotQq,
        Self::Waker,
        Self::Questions,
        Self::BusOutbox,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::AurabotQq => "内置 Aurabot & QQ 一键打通",
            Self::Waker => "唤醒台账 (Waker)",
            Self::Questions => "向你提问 (Ask)",
            Self::BusOutbox => "事件总线与出站",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::AurabotQq => IconKind::Butterfly,
            Self::Waker => IconKind::VitalPulse,
            Self::Questions => IconKind::Warn,
            Self::BusOutbox => IconKind::FederationMesh,
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::AurabotQq => palette::NEON_CYAN,
            Self::Waker => palette::AMBER,
            Self::Questions => palette::VIOLET,
            Self::BusOutbox => palette::ICE_BLUE,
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
    pub pending_post_connect_refresh: bool,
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

    // Questions 回答草稿
    pub question_drafts: BTreeMap<String, String>,
    pub answering_id: Option<String>,
}

impl Default for EventsPanelState {
    fn default() -> Self {
        Self {
            initialized: false,
            sub_tab: EventsSubTab::AurabotQq,
            aurabot: None,
            qq_probe: None,
            qq_connect: None,
            waker: None,
            questions: None,
            events: None,
            outbox: None,
            probe_busy: false,
            connect_busy: false,
            refreshing: false,
            pending_post_connect_refresh: false,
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
        api.fetch_aurabot_status();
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

/// 渲染原生事件、唤醒、拍板与 Aurabot QQ 一键打通中心。
pub fn render_events_panel(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
    elapsed: f32,
) {
    state.ensure_loaded(api);
    state.flush_pending_refresh(api);

    ScrollArea::vertical()
        .id_salt("events_panel_main_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 1. 顶部高定标题栏 ───────────────────────────────────────────
            render_panel_banner(ui, api, state, elapsed);
            ui.add_space(10.0);

            // ── 2. 顶部 6 联暗玻璃 KPI 统计卡 ───────────────────────────────
            render_six_kpi_strip(ui, state, elapsed);
            ui.add_space(12.0);

            // ── 3. 4 子页暗玻璃分段切换器 ───────────────────────────────────
            render_subtab_bar(ui, api, state, elapsed);
            ui.add_space(12.0);

            // ── 4. 当前子页主体 ─────────────────────────────────────────────
            match state.sub_tab {
                EventsSubTab::AurabotQq => render_aurabot_qq_tab(ui, api, state, elapsed),
                EventsSubTab::Waker => render_waker_tab(ui, api, state, elapsed),
                EventsSubTab::Questions => render_questions_tab(ui, api, state, elapsed),
                EventsSubTab::BusOutbox => render_bus_outbox_tab(ui, api, state, elapsed),
            }

            ui.add_space(16.0);
        });
}

fn render_panel_banner(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut EventsPanelState,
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
        tp.accent_highlight,
        true,
    );

    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(16.0, 10.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let (ic_r, _) = inner.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
    paint_icon(
        inner.painter(),
        ic_r.center(),
        26.0,
        IconKind::Butterfly,
        tp.accent_highlight,
        elapsed,
    );
    inner.add_space(6.0);
    inner.vertical(|ui| {
        ui.label(
            RichText::new("事件、唤醒、拍板与 Aurabot QQ 中心")
                .size(16.5)
                .strong()
                .color(tp.text_primary),
        );
        ui.label(
            RichText::new("统一掌控内置 Aurabot QQ 一键打通、唤醒审批、ask_user 拍板与事件入出站总线")
                .size(11.5)
                .color(tp.text_secondary),
        );
    });

    inner.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
    });
}

fn render_six_kpi_strip(ui: &mut Ui, state: &EventsPanelState, elapsed: f32) {
    let tp = active_palette();
    let waker_pending = state.waker.as_ref().map(|w| w.counts.act).unwrap_or(0);
    let open_q_cnt = state.questions.as_ref().map(|q| q.open.len()).unwrap_or(0);

    let (ab_val, ab_sub, ab_col) = match &state.aurabot {
        Some(ab) if ab.ready => (
            "运行就绪".to_string(),
            ab.mode.clone().unwrap_or_else(|| "native".to_string()),
            palette::NEON_CYAN,
        ),
        Some(ab) if ab.unconfigured == Some(true) => (
            "未配置".to_string(),
            "待打通网关".to_string(),
            tp.text_muted,
        ),
        Some(ab) if ab.error.as_deref().map(|s| !s.is_empty()).unwrap_or(false) => (
            "异常".to_string(),
            truncate_chars(ab.error.as_deref().unwrap_or(""), 16),
            palette::SOFT_RED,
        ),
        Some(ab) => (
            ab.state
                .clone()
                .unwrap_or_else(|| "待机".to_string()),
            ab.mode.clone().unwrap_or_else(|| "builtin".to_string()),
            palette::AMBER,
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
                palette::AMBER
            } else {
                palette::NEON_CYAN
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
                palette::SOFT_RED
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
                    RichText::new(val.as_str())
                        .size(18.0)
                        .strong()
                        .color(*accent),
                );
                c_ui.add_space(2.0);
                c_ui.label(
                    RichText::new(sub.as_str())
                        .size(10.5)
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
    paint_pill_tray_into_slot(
        ui.painter(),
        bg_slot,
        inner.response.rect,
        13.0,
        state.sub_tab.accent(),
    );
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 1：内置 Aurabot & QQ 一键打通（视觉焦点 Hero 暗玻璃横幅 + 4 步进度轨道）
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
    match probe.map(|p| p.status.as_str()) {
        Some("ready") => palette::NEON_CYAN,
        Some("not_logged_in") => palette::AMBER,
        Some("auth_failed") => palette::SOFT_RED,
        _ => palette::DEEP_OCEAN,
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
            (QqTrackStepState::Done, QqTrackStepState::Done) => palette::NEON_CYAN,
            (QqTrackStepState::Done, QqTrackStepState::Active) => tp.accent_secondary,
            (QqTrackStepState::Done, QqTrackStepState::Warn) => palette::AMBER,
            (QqTrackStepState::Done, QqTrackStepState::Failed) => palette::SOFT_RED,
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
            QqTrackStepState::Done => palette::NEON_CYAN,
            QqTrackStepState::Active => tp.accent_secondary,
            QqTrackStepState::Warn => palette::AMBER,
            QqTrackStepState::Failed => palette::SOFT_RED,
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
                    FontId::proportional(11.5),
                    tp.text_primary,
                );
            }
            _ => {
                p.text(
                    c,
                    Align2::CENTER_CENTER,
                    (idx + 1).to_string(),
                    FontId::proportional(10.5),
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
            QqTrackStepState::Warn => palette::AMBER,
            QqTrackStepState::Failed => palette::SOFT_RED,
            QqTrackStepState::Pending => tp.text_muted,
        };
        p.text(
            pos2(c.x, label_y),
            Align2::CENTER_CENTER,
            LABELS[idx],
            FontId::proportional(11.2),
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
                            RichText::new("Aurabot Native 与 QQ / OneBot 一键打通中心")
                                .size(16.0)
                                .strong()
                                .color(tp.text_primary),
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
                            .size(12.2)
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
                        palette::NEON_CYAN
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
                        palette::NEON_CYAN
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
                        palette::ICE_BLUE
                    } else {
                        palette::AMBER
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
                    palette::ICE_BLUE,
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
                    palette::NEON_CYAN,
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
                    palette::VIOLET,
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
                                palette::AMBER,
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
                            palette::AMBER,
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
            palette::NEON_CYAN
        } else if conn.status == "not_logged_in" {
            palette::AMBER
        } else {
            palette::SOFT_RED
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
                    RichText::new("QQ / OneBot 一键打通执行轨迹")
                        .size(14.5)
                        .strong()
                        .color(tp.text_primary),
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
                        palette::NEON_CYAN
                    } else {
                        palette::SOFT_RED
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
                                    RichText::new(format!(
                                        "{}. {}",
                                        i + 1,
                                        qq_step_title_zh(&step.id)
                                    ))
                                    .size(12.0)
                                    .strong()
                                    .color(scol),
                                );
                                ui.label(
                                    RichText::new(step.detail.as_str())
                                        .size(12.0)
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
                        RichText::new("下一步指引")
                            .size(11.5)
                            .strong()
                            .color(accent),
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
    glass_section_box(ui, palette::AMBER, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("唤醒台账五视图")
                    .size(14.5)
                    .strong()
                    .color(tp.text_primary),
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
                            if mini_toggle_chip(ui, &label, state.waker_filter == f, palette::AMBER)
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
                palette::AMBER,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新台账",
                    palette::AMBER,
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
                palette::AMBER
            } else {
                tp.accent_secondary
            };
            accent_item_card(ui, accent, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(if item.title.is_empty() {
                                item.key.as_str()
                            } else {
                                item.title.as_str()
                            })
                            .size(13.5)
                            .strong()
                            .color(tp.text_primary),
                        );
                        if let Some(tier) = item.tier.as_deref() {
                            mini_badge(ui, tier, tp.accent_primary);
                        }
                        if let Some(stage) = item.stage.as_deref() {
                            mini_badge(ui, stage, accent);
                        }
                        if let Some(dec) = item.decision.as_deref() {
                            mini_badge(ui, dec, palette::NEON_CYAN);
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
                                .size(12.0)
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
                                palette::NEON_CYAN,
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
                                palette::SOFT_RED,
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
                RichText::new(format!("待你拍板的问题 ({})", open_list.len()))
                    .size(14.5)
                    .strong()
                    .color(tp.text_primary),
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
                    palette::SOFT_RED
                } else {
                    palette::AMBER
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
                                        .size(10.5)
                                        .color(tp.text_muted),
                                );
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(q.question.as_str())
                                .size(13.8)
                                .strong()
                                .color(tp.text_primary),
                        );
                        if !q.detail.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(q.detail.as_str())
                                    .size(12.0)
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
                            palette::NEON_CYAN,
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
            RichText::new(format!("历史已答记录 ({})", answered_list.len()))
                .size(14.0)
                .strong()
                .color(tp.text_primary),
        );
        ui.add_space(8.0);
        if answered_list.is_empty() {
            ui.label(
                RichText::new("暂无历史已答记录")
                    .size(12.0)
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
                            mini_badge(ui, "已回答", palette::NEON_CYAN);
                            ui.label(
                                RichText::new(q.question.as_str())
                                    .size(12.5)
                                    .strong()
                                    .color(tp.text_primary),
                            );
                        });
                        if let Some(ans) = q.answer.as_deref() {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(format!("回复: {ans}"))
                                    .size(12.0)
                                    .color(palette::AURORA_TEAL),
                            );
                        }
                        if let Some(at) = q.answered_at.as_deref() {
                            ui.label(
                                RichText::new(format!("时间: {at}"))
                                    .size(10.5)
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
            RichText::new("入站事件接入与出站通道实时时间轴")
                .size(13.5)
                .strong()
                .color(tp.text_primary),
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
                    RichText::new("入站事件总线")
                        .size(14.0)
                        .strong()
                        .color(tp.text_primary),
                );
                if let Some(ig) = state.events.as_ref().and_then(|e| e.ingress.as_ref()) {
                    let col = if ig.connected {
                        palette::NEON_CYAN
                    } else if ig.enabled {
                        palette::AMBER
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
                                .color(palette::SOFT_RED),
                        );
                    }
                    ui.add_space(8.0);

                    if let Some(bucket) = &ig.events {
                        if bucket.items.is_empty() {
                            ui.label(
                                RichText::new("暂无入站事件记录")
                                    .size(12.0)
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
                                                    .size(10.5)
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
                            .size(12.0)
                            .color(tp.text_muted),
                    );
                }
            } else {
                ui.label(
                    RichText::new("正在同步事件总线数据...")
                        .size(12.0)
                        .color(tp.text_muted),
                );
            }
        });

        // 右列：出站记录时间轴
        glass_section_box(&mut cols[1], tp.accent_primary, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("出站投递通道 (Outbox)")
                        .size(14.0)
                        .strong()
                        .color(tp.text_primary),
                );
                if let Some(ob) = &state.outbox {
                    let col = if ob.configured && !ob.closed {
                        palette::NEON_CYAN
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
                            .size(12.0)
                            .color(tp.text_muted),
                    );
                } else {
                    for rec in ob.recent.iter().rev().take(24) {
                        let col = if rec.deduped {
                            palette::AMBER
                        } else if rec.ok {
                            palette::NEON_CYAN
                        } else {
                            palette::SOFT_RED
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
                                            .size(10.0)
                                            .color(tp.text_muted),
                                    );
                                }
                            });
                            if let Some(prev) = rec.preview.as_deref().filter(|s| !s.is_empty()) {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(truncate_chars(prev, 120))
                                        .size(11.5)
                                        .color(tp.text_secondary),
                                );
                            }
                            if let Some(err) = rec.error.as_deref().filter(|s| !s.is_empty()) {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(truncate_chars(err, 120))
                                        .size(11.0)
                                        .color(palette::SOFT_RED),
                                );
                            }
                        });
                        ui.add_space(7.0);
                    }
                }
            } else {
                ui.label(
                    RichText::new("正在同步出站通道数据...")
                        .size(12.0)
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
        Some("ready") => ("已打通在线", palette::NEON_CYAN),
        Some("not_logged_in") => ("待扫码登录", palette::AMBER),
        Some("auth_failed") => ("Token 认证失败", palette::SOFT_RED),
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

/// 带左侧 3px 语义极光色条与舒展呼吸留白的暗玻璃子项卡片（Waker / Ask / 入站 / 出站统一复用）
fn accent_item_card(ui: &mut Ui, accent: Color32, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 16,
            right: 13,
            top: 11,
            bottom: 11,
        })
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 6.0).max(140.0));
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let fill = palette::mix_color(tp.bg_card, accent, 0.055, 222);
    let border = palette::mix_color(tp.border_glass, accent, 0.34, 132);
    let bar = Rect::from_min_size(
        pos2(rect.left() + 3.0, rect.top() + 8.0),
        vec2(3.0, (rect.height() - 16.0).max(8.0)),
    );
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(rect, CornerRadius::same(11), fill),
            Shape::rect_stroke(
                rect,
                CornerRadius::same(11),
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            ),
            Shape::rect_filled(
                bar.expand2(vec2(1.5, 1.2)),
                CornerRadius::same(3),
                palette::with_alpha(accent, 42),
            ),
            Shape::rect_filled(bar, CornerRadius::same(2), palette::with_alpha(accent, 215)),
        ]),
    );
}

fn sub_metric_card(ui: &mut Ui, title: &str, value: &str, detail: &str, accent: Color32) {
    let tp = active_palette();
    Frame::NONE
        .fill(palette::mix_color(tp.bg_input, accent, 0.06, 225))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 95)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(120.0));
            ui.label(RichText::new(title).size(11.0).color(tp.text_muted));
            ui.add_space(3.0);
            ui.label(RichText::new(value).size(14.5).strong().color(accent));
            ui.add_space(2.0);
            ui.label(
                RichText::new(truncate_chars(detail, 44))
                    .size(10.5)
                    .monospace()
                    .color(tp.text_secondary),
            );
        });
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
        Frame::NONE
            .fill(tp.bg_card)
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
    let tp = active_palette();
    Frame::NONE
        .fill(palette::mix_color(tp.bg_card, color, 0.16, 215))
        .stroke(Stroke::new(0.8_f32, palette::with_alpha(color, 130)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

fn mini_toggle_chip(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let tp = active_palette();
    let font = FontId::proportional(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
    let w = (galley.size().x + 18.0).ceil();
    let h = 24.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("ev_chip_hov"), resp.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("ev_chip_act"), active, 0.16);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(11);
        let active_base = palette::mix_color(tp.bg_elevated, tp.accent_primary, 0.12, 240);
        let hover_base = palette::mix_color(tp.bg_elevated, tp.accent_secondary, 0.08, 232);
        let fill = if act > 0.03 {
            palette::mix_color(active_base, accent, 0.22 * act + 0.05 * hov, 232)
        } else {
            palette::mix_color(tp.bg_card, hover_base, hov, (182.0 + 45.0 * hov) as u8)
        };
        let border = if act > 0.03 {
            palette::with_alpha(accent, (112.0 + 95.0 * act) as u8)
        } else {
            palette::mix_color(tp.border_glass, accent, 0.45 * hov, (118.0 + 55.0 * hov) as u8)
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
                tp.text_secondary,
                tp.text_primary,
                (act + hov * 0.75).clamp(0.0, 1.0),
                255,
            ),
        );
    }
    resp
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

        // 在 1024px 窄窗下双主题渲染 6 联 KPI 卡（应走 3x2 排布无 panic）
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 700.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_events_panel(ui, &api, &mut st, 1.0);
                });
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::YanqingObsidian);
    }
}
