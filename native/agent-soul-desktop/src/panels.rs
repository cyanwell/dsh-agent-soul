use crate::api::{ApiExtEvent, ApiHub, EchoSurface, SearchMode};
use crate::models::{
    AutonomyResponse, AvatarsListResponse, CleanupResponse, DiagnoseResponse, DiaryDocResponse,
    DiaryListResponse, DshTurboStatusResponse, DualCoreStatusResponse, EchoAuthorityViewResponse,
    EchoDoctorResponse, EchoGraphResponse, EchoLiveResponse, EchoNeighborItem, EchoOpenResponse,
    EchoSearchResponse, EchoSentinelResponse, FederationDeliverResponse, FederationMessage,
    FederationPeer, FederationSendRequest, FederationWorkspacesResponse, HarnessHostItem,
    HarnessStatusResponse, HarnessesResponse, HealthResponse, HmmActionResponse,
    HmmObserveResponse, HmmPushedItem, HmmStateResponse, HmmTraceStep, HostLinkState,
    HuanqiAutoResponse, HuanqiInterveneResponse, HuanqiPanelResponse, IndexSyncStatusResponse,
    IndexSyncTriggerResponse, LedgerAppendRequest, LedgerAppendResponse, LedgerItem,
    LedgerStatsResponse, LedgerTraceResponse, McpHubActionResponse, McpHubStatusResponse,
    OrgansResponse, PluginSnapshot, PluginsViewResponse, SearchResponse, StatusLayer,
    StatusResponse, VitalsResponse,
};
use crate::theme::palette;
use crate::ui_kit::{
    action_pill_button, glass_card, nav_pill_button, paint_glass_panel, paint_icon,
    paint_metric_ring, paint_sparkline, status_beacon, toggle_pill_switch, IconKind,
};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::text::LayoutJob;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout,
    Margin, Painter, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    TextFormat, Ui,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 供自检审计的五大业务工作台固定文案清单（严禁出现任何易乱码 Unicode / Emoji / 箭头符号）
#[allow(dead_code)]
pub(crate) const PANEL_UI_LABELS: &[&str] = &[
    // ① Vital
    "体征与多宿主监测台",
    "体征与5大宿主全景",
    "换气诊断与上下文自愈",
    "自主运行与器官明细",
    "刷新体征",
    "试跑换气探测",
    "执行换气自愈",
    "刷新诊断",
    "刷新自主与器官",
    "体征健康度",
    "宿主接入率",
    "延迟水位",
    "控制通道在线",
    "本机已安装·未接入",
    "未检测到",
    "五大平台宿主控制矩阵",
    "三格上下文水位",
    "Soul 六层遥测总览",
    "无读数",
    // ② ECHO / 墨 / HMM / 索引 / 体检 / 日记
    "ECHO · 《墨》 · HMM 记忆中枢",
    "真 ECHO 检索",
    "《墨》主动记忆",
    "HMM 推理窗口",
    "索引与同步",
    "15项体检与哨兵",
    "日记档案",
    "ECHO 词/摘要真索引",
    "ECHO 图记忆联想",
    "会话帧库 /api/search",
    "Rust 2-gram",
    "立即检索",
    "展开一手原文",
    "一手原文与上下文",
    "SQLite · mo_ledger 权威真源",
    "记入《墨》",
    "提交写入",
    "门牌溯源",
    "双向门牌溯源详情",
    "喂入一轮观测",
    "重置权重",
    "同步会话态",
    "显式采纳 (+1)",
    "已采纳",
    "推理溯源链",
    "活跃会话独立观察与投递窗口",
    "observing 观察中",
    "loaded 已装载",
    "held 维持零重复",
    "updated 阶段更新",
    "unloaded 已回收",
    "一键触发增量同步",
    "刷新索引快照",
    "强制重跑体检",
    "刷新哨兵",
    "刷新日记",
    // ③ Plugins
    "微内核插件工坊与时光机",
    "拍摄时光机快照",
    "刷新插件",
    "热重载",
    "启用",
    "停用",
    "一键回滚",
    "灵魂时光机快照时间轴",
    // ④ DualCore + MCP Client Hub
    "原生 Harness 与双核自愈台",
    "一键双核探活",
    "刷新全部",
    "双核拓扑星轨",
    "原生 Harness 完全体运行态",
    "Rust DSH Turbo 极速反代",
    "启动 Turbo",
    "停止 Turbo",
    "清空缓存",
    "双核互备自愈看护",
    "MCP Client Hub 外部服务器管理",
    "一键重连",
    "断开连接",
    "刷新 MCP Hub",
    // ⑤ Federation
    "跨平台联邦星图",
    "刷新星图",
    "多平台联邦星际节点拓扑",
    "联邦节点矩阵",
    "跨平台消息派发台",
    "找不到 ID 自动拉起新会话",
    "自愈直投会话",
    "发送跨平台消息",
    "全网消息",
    "节点信箱",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoSubTab {
    Search,
    Ledger,
    Hmm,
    IndexSync,
    Doctor,
    Diary,
}

impl EchoSubTab {
    pub const ALL: [Self; 6] = [
        Self::Search,
        Self::Ledger,
        Self::Hmm,
        Self::IndexSync,
        Self::Doctor,
        Self::Diary,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Search => "真 ECHO 检索",
            Self::Ledger => "《墨》主动记忆",
            Self::Hmm => "HMM 推理窗口",
            Self::IndexSync => "索引与同步",
            Self::Doctor => "15项体检与哨兵",
            Self::Diary => "日记档案",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::Search => IconKind::SearchEcho,
            Self::Ledger => IconKind::InkLedger,
            Self::Hmm => IconKind::Sparkles,
            Self::IndexSync => IconKind::RefreshSync,
            Self::Doctor => IconKind::DualCoreShield,
            Self::Diary => IconKind::Layers,
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::Search => palette::ICE_BLUE,
            Self::Ledger => palette::AURORA_TEAL,
            Self::Hmm => palette::VIOLET,
            Self::IndexSync => palette::NEON_CYAN,
            Self::Doctor => palette::AMBER,
            Self::Diary => palette::ROSE_GOLD,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VitalSubTab {
    Overview,
    Huanqi,
    Autonomy,
}

impl VitalSubTab {
    pub const ALL: [Self; 3] = [Self::Overview, Self::Huanqi, Self::Autonomy];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Overview => "体征与5大宿主全景",
            Self::Huanqi => "换气诊断与上下文自愈",
            Self::Autonomy => "自主运行与器官明细",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::Overview => IconKind::VitalPulse,
            Self::Huanqi => IconKind::RefreshSync,
            Self::Autonomy => IconKind::Layers,
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::Overview => palette::ICE_BLUE,
            Self::Huanqi => palette::AMBER,
            Self::Autonomy => palette::NEON_CYAN,
        }
    }
}

/// HMM 动态推理链窗口的 5 态生命周期徽章
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HmmWindowPhase {
    Observing,
    Loaded,
    Held,
    Updated,
    Unloaded,
}

impl HmmWindowPhase {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Observing => "observing 观察中",
            Self::Loaded => "loaded 已装载",
            Self::Held => "held 维持零重复",
            Self::Updated => "updated 阶段更新",
            Self::Unloaded => "unloaded 已回收",
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Self::Observing => palette::ICE_BLUE,
            Self::Loaded => palette::NEON_CYAN,
            Self::Held => palette::AURORA_TEAL,
            Self::Updated => palette::VIOLET,
            Self::Unloaded => palette::AMBER,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HmmDeliveryRecord {
    pub turn: u32,
    pub stage_version: u32,
    pub phase: HmmWindowPhase,
    pub ptr: Option<String>,
    pub node_id: Option<String>,
    pub weight: Option<f64>,
    pub snippet: Option<String>,
    pub note: String,
}

/// 单个活跃会话独立的 HMM 观察与投递窗口状态
#[derive(Debug, Clone)]
pub struct HmmSessionWindow {
    pub session_id: String,
    pub phase: HmmWindowPhase,
    pub stage_version: u32,
    pub turn: u32,
    pub topic_epoch: u32,
    pub active_node_count: usize,
    pub total_pushes: u32,
    pub total_acks: u32,
    pub total_reclaimed: u32,
    pub active_ptr: Option<String>,
    pub active_node_id: Option<String>,
    pub active_weight: Option<f64>,
    pub active_snippet: Option<String>,
    pub active_chain: Vec<HmmTraceStep>,
    pub active_terms: Vec<String>,
    pub last_active_at: Option<String>,
    pub history: Vec<HmmDeliveryRecord>,
}

impl HmmSessionWindow {
    fn new(session_id: String) -> Self {
        Self {
            session_id,
            phase: HmmWindowPhase::Observing,
            stage_version: 0,
            turn: 0,
            topic_epoch: 0,
            active_node_count: 0,
            total_pushes: 0,
            total_acks: 0,
            total_reclaimed: 0,
            active_ptr: None,
            active_node_id: None,
            active_weight: None,
            active_snippet: None,
            active_chain: Vec::new(),
            active_terms: Vec::new(),
            last_active_at: None,
            history: Vec::new(),
        }
    }

    fn push_history(&mut self, rec: HmmDeliveryRecord) {
        self.history.insert(0, rec);
        if self.history.len() > 8 {
            self.history.truncate(8);
        }
    }
}

const LEDGER_STAR_GRAY: Color32 = Color32::from_rgb(0x94, 0xA3, 0xB8);

const LEDGER_TYPES: [(&str, &str, Color32); 8] = [
    ("fact", "事实", palette::ICE_BLUE),
    ("gain", "得", palette::NEON_CYAN),
    ("promise", "承诺", palette::AMBER),
    ("lead", "主导", palette::VIOLET),
    ("loss", "失", palette::SOFT_RED),
    ("shelved", "搁置", LEDGER_STAR_GRAY),
    ("container", "容器", palette::AURORA_TEAL),
    ("persona", "人格", palette::ROSE_GOLD),
];

pub struct PanelsState {
    // ── ECHO / 《墨》 / HMM / 索引 / 体检 / 日记 6 子页状态 ───────────────
    pub echo_sub_tab: EchoSubTab,

    // 子页 1：4 路检索引擎 + 一手原文抽屉
    pub search_query: String,
    pub search_mode: SearchMode,
    pub echo_surface: EchoSurface,
    pub search_limit: usize,
    pub search_busy: bool,
    pub search_endpoint: String,
    pub search_client_ms: Option<u64>,
    pub search_result: Option<SearchResponse>,
    pub echo_search_result: Option<EchoSearchResponse>,
    pub echo_graph_result: Option<EchoGraphResponse>,
    pub search_error: Option<String>,
    pub open_busy: bool,
    pub open_ptr: Option<String>,
    pub open_result: Option<EchoOpenResponse>,
    pub open_error: Option<String>,

    // 子页 2：《墨》SQLite 主动记忆
    pub ledger_stats: Option<LedgerStatsResponse>,
    pub ledger_items: Vec<LedgerItem>,
    pub ledger_total: u64,
    pub ledger_readonly: bool,
    pub ledger_filter_type: Option<String>,
    pub ledger_filter_query: String,
    pub ledger_loading: bool,
    pub ledger_error: Option<String>,
    pub ledger_form_open: bool,
    pub ledger_new_type: String,
    pub ledger_new_text: String,
    pub ledger_new_ref: String,
    pub ledger_new_feel: String,
    pub ledger_new_by_user: bool,
    pub ledger_new_allow_promise: bool,
    pub ledger_appending: bool,
    pub ledger_last_append: Option<LedgerAppendResponse>,
    pub ledger_append_error: Option<String>,
    pub ledger_trace_busy: bool,
    pub ledger_trace_row_id: Option<i64>,
    pub ledger_trace_result: Option<LedgerTraceResponse>,
    pub ledger_trace_error: Option<String>,

    // 子页 3：HMM 图脉冲 · 动态推理链窗口
    pub hmm_session_id: String,
    pub hmm_input_text: String,
    pub hmm_state: Option<HmmStateResponse>,
    pub hmm_last_observe: Option<HmmObserveResponse>,
    pub hmm_busy: bool,
    pub hmm_error: Option<String>,
    pub hmm_ack_busy: bool,
    pub hmm_last_action: Option<HmmActionResponse>,
    pub hmm_windows: BTreeMap<String, HmmSessionWindow>,
    hmm_last_synced_obs: Option<(String, u32, u32)>,

    // 子页 4：索引与自动同步控制台
    pub echo_authority: Option<EchoAuthorityViewResponse>,
    pub echo_live: Option<EchoLiveResponse>,
    pub index_status: Option<IndexSyncStatusResponse>,
    pub index_sync_busy: bool,
    pub index_last_trigger: Option<IndexSyncTriggerResponse>,
    pub index_error: Option<String>,

    // 子页 5：15 项 ECHO 体检 & 哨兵
    pub echo_doctor: Option<EchoDoctorResponse>,
    pub echo_sentinel: Option<EchoSentinelResponse>,
    pub doctor_busy: bool,
    pub sentinel_busy: bool,
    pub doctor_only_issues: bool,
    pub doctor_error: Option<String>,

    // 子页 6：日记档案沉浸阅读器
    pub diary_list: Option<DiaryListResponse>,
    pub diary_filter: String,
    pub diary_selected_name: Option<String>,
    pub diary_doc: Option<DiaryDocResponse>,
    pub diary_loading: bool,
    pub diary_error: Option<String>,

    // ── 体征 3 子页 · 换气实控与自主运行状态 ───────────────────────────────
    #[allow(dead_code)]
    pub vital_sub_tab: VitalSubTab,
    pub vitals: Option<VitalsResponse>,
    pub huanqi_panel: Option<HuanqiPanelResponse>,
    pub diagnose: Option<DiagnoseResponse>,
    pub diagnose_session_filter: String,
    pub cleanup: Option<CleanupResponse>,
    pub huanqi_busy: bool,
    pub huanqi_last_auto: Option<HuanqiAutoResponse>,
    pub huanqi_last_intervene: Option<HuanqiInterveneResponse>,
    pub huanqi_error: Option<String>,
    pub autonomy: Option<AutonomyResponse>,
    pub organs: Option<OrgansResponse>,
    pub autonomy_error: Option<String>,

    // ── 插件工坊状态 ───────────────────────────────────────────────────────
    pub plugins: Option<PluginsViewResponse>,
    pub snapshots: Vec<PluginSnapshot>,
    pub plugins_error: Option<String>,
    pub plugin_busy: bool,

    // ── Harness & 双核自愈 & MCP Client Hub 状态 ───────────────────────────
    pub harness_status: Option<HarnessStatusResponse>,
    pub dsh_turbo: Option<DshTurboStatusResponse>,
    pub dualcore: Option<DualCoreStatusResponse>,
    pub dualcore_error: Option<String>,
    pub dualcore_probing: bool,
    pub turbo_listen_port: u16,
    pub turbo_upstream_port: u16,
    pub mcp_hub: Option<McpHubStatusResponse>,
    pub mcp_hub_busy: bool,
    pub mcp_hub_last_action: Option<McpHubActionResponse>,
    pub mcp_hub_error: Option<String>,

    // ── 跨平台联邦星图 & 自愈投递台状态 ────────────────────────────────────
    pub fed_peers: Vec<FederationPeer>,
    pub fed_inbox_peer: String,
    pub fed_inbox: Vec<FederationMessage>,
    pub fed_messages: Vec<FederationMessage>,
    pub fed_error: Option<String>,
    pub fed_target: String,
    pub fed_kind: String,
    pub fed_priority: String,
    pub fed_title: String,
    pub fed_body: String,
    pub fed_workspace: String,
    pub fed_session_id: String,
    pub fed_auto_spawn_session: bool,
    pub fed_sending: bool,
    pub fed_show_inbox_only: bool,
    #[allow(dead_code)]
    pub fed_workspaces: Option<FederationWorkspacesResponse>,
    pub fed_last_deliver: Option<FederationDeliverResponse>,

    // ── Live2D 形象列表快照（供 main.rs 消费同步） ─────────────────────────
    #[allow(dead_code)]
    pub avatars_list: Option<AvatarsListResponse>,
}

impl Default for PanelsState {
    fn default() -> Self {
        Self {
            echo_sub_tab: EchoSubTab::Search,

            search_query: String::new(),
            search_mode: SearchMode::EchoFts,
            echo_surface: EchoSurface::Both,
            search_limit: 25,
            search_busy: false,
            search_endpoint: String::new(),
            search_client_ms: None,
            search_result: None,
            echo_search_result: None,
            echo_graph_result: None,
            search_error: None,
            open_busy: false,
            open_ptr: None,
            open_result: None,
            open_error: None,

            ledger_stats: None,
            ledger_items: Vec::new(),
            ledger_total: 0,
            ledger_readonly: false,
            ledger_filter_type: None,
            ledger_filter_query: String::new(),
            ledger_loading: false,
            ledger_error: None,
            ledger_form_open: false,
            ledger_new_type: "fact".to_string(),
            ledger_new_text: String::new(),
            ledger_new_ref: String::new(),
            ledger_new_feel: String::new(),
            ledger_new_by_user: false,
            ledger_new_allow_promise: false,
            ledger_appending: false,
            ledger_last_append: None,
            ledger_append_error: None,
            ledger_trace_busy: false,
            ledger_trace_row_id: None,
            ledger_trace_result: None,
            ledger_trace_error: None,

            hmm_session_id: "desktop-live".to_string(),
            hmm_input_text: String::new(),
            hmm_state: None,
            hmm_last_observe: None,
            hmm_busy: false,
            hmm_error: None,
            hmm_ack_busy: false,
            hmm_last_action: None,
            hmm_windows: BTreeMap::new(),
            hmm_last_synced_obs: None,

            echo_authority: None,
            echo_live: None,
            index_status: None,
            index_sync_busy: false,
            index_last_trigger: None,
            index_error: None,

            echo_doctor: None,
            echo_sentinel: None,
            doctor_busy: false,
            sentinel_busy: false,
            doctor_only_issues: false,
            doctor_error: None,

            diary_list: None,
            diary_filter: String::new(),
            diary_selected_name: None,
            diary_doc: None,
            diary_loading: false,
            diary_error: None,

            vital_sub_tab: VitalSubTab::Overview,
            vitals: None,
            huanqi_panel: None,
            diagnose: None,
            diagnose_session_filter: String::new(),
            cleanup: None,
            huanqi_busy: false,
            huanqi_last_auto: None,
            huanqi_last_intervene: None,
            huanqi_error: None,
            autonomy: None,
            organs: None,
            autonomy_error: None,

            plugins: None,
            snapshots: Vec::new(),
            plugins_error: None,
            plugin_busy: false,

            harness_status: None,
            dsh_turbo: None,
            dualcore: None,
            dualcore_error: None,
            dualcore_probing: false,
            turbo_listen_port: 3081,
            turbo_upstream_port: 3080,
            mcp_hub: None,
            mcp_hub_busy: false,
            mcp_hub_last_action: None,
            mcp_hub_error: None,

            fed_peers: Vec::new(),
            fed_inbox_peer: "dsh".to_string(),
            fed_inbox: Vec::new(),
            fed_messages: Vec::new(),
            fed_error: None,
            fed_target: "dsh".to_string(),
            fed_kind: "message".to_string(),
            fed_priority: "normal".to_string(),
            fed_title: String::new(),
            fed_body: String::new(),
            fed_workspace: String::new(),
            fed_session_id: String::new(),
            fed_auto_spawn_session: true,
            fed_sending: false,
            fed_show_inbox_only: false,
            fed_workspaces: None,
            fed_last_deliver: None,

            avatars_list: None,
        }
    }
}

impl PanelsState {
    /// 统一消费全部新增 ECHO / Vital / Diary / MCP / Avatar 扩展事件，返回可选 Toast 提示 `(text, ok)`。
    #[allow(dead_code)]
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) -> Option<(String, bool)> {
        match ev {
            ApiExtEvent::EchoAuthority(res) => match res {
                Ok(v) => {
                    self.index_error = None;
                    self.echo_authority = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.index_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::EchoLive(res) => match res {
                Ok(v) => {
                    self.echo_live = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.index_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::IndexStatus(res) => match res {
                Ok(v) => {
                    self.index_error = None;
                    self.index_sync_busy = v.running;
                    self.index_status = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.index_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::IndexSyncTriggered(res) => {
                self.index_sync_busy = false;
                match res {
                    Ok(v) => {
                        self.index_last_trigger = Some(v.clone());
                        if v.ok || v.started {
                            let reason = v.reason.as_deref().unwrap_or("增量同步任务已入队");
                            Some((format!("已触发 ECHO 索引增量同步 ({reason})"), true))
                        } else {
                            let err = v
                                .error
                                .as_deref()
                                .or(v.hint.as_deref())
                                .unwrap_or("触发增量同步未成功");
                            Some((err.to_string(), false))
                        }
                    }
                    Err(e) => {
                        self.index_error = Some(e.clone());
                        Some((format!("触发索引增量同步失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::EchoDoctor(res) => {
                self.doctor_busy = false;
                match res {
                    Ok(v) => {
                        self.doctor_error = None;
                        let ov = v.overall.as_deref().unwrap_or("unknown").to_string();
                        let total = v.checks.len();
                        self.echo_doctor = Some(v.clone());
                        Some((format!("ECHO 体检完成 ({total} 项 · 状态 {ov})"), v.ok))
                    }
                    Err(e) => {
                        self.doctor_error = Some(e.clone());
                        Some((format!("ECHO 体检失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::EchoSentinel(res) => {
                self.sentinel_busy = false;
                match res {
                    Ok(v) => {
                        self.echo_sentinel = Some(v.clone());
                        let st = v.state.as_deref().unwrap_or("ok");
                        Some((format!("回声哨兵已刷新 (状态: {st})"), v.ok))
                    }
                    Err(e) => {
                        self.doctor_error = Some(e.clone());
                        Some((format!("回声哨兵刷新失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::DiaryList(res) => {
                self.diary_loading = false;
                match res {
                    Ok(v) => {
                        self.diary_error = None;
                        self.diary_list = Some(v.clone());
                        None
                    }
                    Err(e) => {
                        self.diary_error = Some(e.clone());
                        Some((format!("加载日记目录失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::DiaryDoc { name, result } => {
                self.diary_loading = false;
                self.diary_selected_name = Some(name.clone());
                match result {
                    Ok(doc) => {
                        self.diary_error = None;
                        self.diary_doc = Some(doc.clone());
                        None
                    }
                    Err(e) => {
                        self.diary_error = Some(e.clone());
                        Some((format!("读取日记 {name} 失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::Vitals(res) => match res {
                Ok(v) => {
                    self.vitals = Some(v.clone());
                    None
                }
                Err(_) => None,
            },
            ApiExtEvent::Organs(res) => match res {
                Ok(v) => {
                    self.autonomy_error = None;
                    self.organs = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.autonomy_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::Autonomy(res) => match res {
                Ok(v) => {
                    self.autonomy_error = None;
                    self.autonomy = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.autonomy_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::Diagnose(res) => match res {
                Ok(v) => {
                    self.huanqi_error = None;
                    self.diagnose = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.huanqi_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::Cleanup(res) => match res {
                Ok(v) => {
                    self.cleanup = Some(v.clone());
                    None
                }
                Err(_) => None,
            },
            ApiExtEvent::HuanqiPanel(res) => match res {
                Ok(v) => {
                    self.huanqi_error = None;
                    self.huanqi_panel = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.huanqi_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::HuanqiAuto(res) => {
                self.huanqi_busy = false;
                match res {
                    Ok(v) => {
                        self.huanqi_error = None;
                        self.huanqi_last_auto = Some(v.clone());
                        let mode = if v.dry_run { "探测(dry_run)" } else { "自愈执行" };
                        let msg = if v.ok {
                            format!(
                                "换气{mode}完成: 扫描 {} / 热点 {} / 清理 {}",
                                v.scanned, v.hot, v.cleaned_count
                            )
                        } else {
                            v.error
                                .clone()
                                .or_else(|| v.note.clone())
                                .unwrap_or_else(|| format!("换气{mode}未成功"))
                        };
                        Some((msg, v.ok))
                    }
                    Err(e) => {
                        self.huanqi_error = Some(e.clone());
                        Some((format!("换气巡视失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::HuanqiIntervene(res) => {
                self.huanqi_busy = false;
                match res {
                    Ok(v) => {
                        self.huanqi_error = None;
                        self.huanqi_last_intervene = Some(v.clone());
                        let stage = v.stage.as_deref().unwrap_or("done");
                        let msg = if v.ok {
                            format!(
                                "换气单会话干预回执: stage={stage} · 候选段 {}",
                                v.ranges.len()
                            )
                        } else {
                            v.error
                                .clone()
                                .or_else(|| v.reason.clone())
                                .unwrap_or_else(|| "单会话换气干预未执行".to_string())
                        };
                        Some((msg, v.ok))
                    }
                    Err(e) => {
                        self.huanqi_error = Some(e.clone());
                        Some((format!("单会话换气干预失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::Avatars(res) => match res {
                Ok(v) => {
                    self.avatars_list = Some(v.clone());
                    None
                }
                Err(_) => None,
            },
            ApiExtEvent::AvatarSelected(res) => match res {
                Ok(v) => {
                    let active = v.active_id.clone();
                    self.avatars_list = Some(v.clone());
                    if v.ok {
                        Some((format!("已切换 Live2D 角色形象: {active}"), true))
                    } else {
                        Some((
                            v.error
                                .clone()
                                .unwrap_or_else(|| "切换角色形象失败".to_string()),
                            false,
                        ))
                    }
                }
                Err(e) => Some((format!("切换角色形象失败: {e}"), false)),
            },
            ApiExtEvent::McpHubStatus(res) => {
                self.mcp_hub_busy = false;
                match res {
                    Ok(v) => {
                        self.mcp_hub_error = v.error_message().map(String::from);
                        self.mcp_hub = Some(v.clone());
                        None
                    }
                    Err(e) => {
                        self.mcp_hub_error = Some(e.clone());
                        None
                    }
                }
            }
            ApiExtEvent::McpHubAction { action, result } => {
                self.mcp_hub_busy = false;
                match result {
                    Ok(v) => {
                        if let Some(hub) = &v.hub {
                            self.mcp_hub = Some(hub.clone());
                        }
                        self.mcp_hub_last_action = Some(v.clone());
                        if v.ok {
                            Some((format!("MCP Hub 操作完成: {action}"), true))
                        } else {
                            let err = v
                                .error
                                .clone()
                                .unwrap_or_else(|| format!("MCP Hub 操作失败: {action}"));
                            self.mcp_hub_error = Some(err.clone());
                            Some((err, false))
                        }
                    }
                    Err(e) => {
                        self.mcp_hub_error = Some(e.clone());
                        Some((format!("MCP Hub 操作失败 ({action}): {e}"), false))
                    }
                }
            }
            ApiExtEvent::FederationWorkspaces(res) => match res {
                Ok(v) => {
                    self.fed_error = None;
                    self.fed_workspaces = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.fed_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::FederationWorkspaceSaved(res) => match res {
                Ok(v) => Some((
                    v.message
                        .clone()
                        .or_else(|| v.error.clone())
                        .unwrap_or_else(|| "联邦工作区配置已更新".to_string()),
                    v.ok,
                )),
                Err(e) => Some((format!("保存联邦工作区失败: {e}"), false)),
            },
            ApiExtEvent::FederationDeliver(res) => {
                self.fed_sending = false;
                match res {
                    Ok(v) => {
                        self.fed_last_deliver = Some(v.clone());
                        if v.ok {
                            let sid = v.resolved_session_id.as_deref().unwrap_or("inbox");
                            let heal_tag = if v.healed { "（已自动自愈拉起新会话）" } else { "" };
                            Some((format!("联邦自愈投递成功: 会话 {sid}{heal_tag}"), true))
                        } else {
                            let err = v
                                .heal_reason
                                .clone()
                                .unwrap_or_else(|| "联邦自愈投递未完成".to_string());
                            Some((err, false))
                        }
                    }
                    Err(e) => {
                        self.fed_error = Some(e.clone());
                        Some((format!("联邦自愈投递失败: {e}"), false))
                    }
                }
            }
            _ => None,
        }
    }

    /// 把单次 HMM 观测响应同步进对应会话的独立动态推理链窗口，维护 5 态徽章、`stageVersion`、`activeChain` 与投递历史。
    pub fn record_hmm_observe(&mut self, obs: &HmmObserveResponse) {
        let sid = if obs.session_id.trim().is_empty() {
            self.hmm_session_id.clone()
        } else {
            obs.session_id.clone()
        };
        let win = self
            .hmm_windows
            .entry(sid.clone())
            .or_insert_with(|| HmmSessionWindow::new(sid));

        win.turn = obs.turn;
        win.topic_epoch = obs.topic_epoch;
        win.active_node_count = obs.active_node_count;
        win.total_reclaimed = win.total_reclaimed.saturating_add(obs.reclaimed);
        if !obs.terms.is_empty() {
            win.active_terms = obs.terms.clone();
        }

        if let Some(pushed) = &obs.pushed {
            let next_phase = if win.stage_version == 0 {
                HmmWindowPhase::Loaded
            } else if win.active_ptr.as_deref() == pushed.ptr.as_deref()
                && win.active_node_id.as_deref() == Some(pushed.node_id.as_str())
                && !obs.topic_shifted
            {
                HmmWindowPhase::Held
            } else {
                HmmWindowPhase::Updated
            };
            if matches!(next_phase, HmmWindowPhase::Loaded | HmmWindowPhase::Updated) {
                win.stage_version = win.stage_version.saturating_add(1);
                win.total_pushes = win.total_pushes.saturating_add(1);
            }
            win.phase = next_phase;
            win.active_ptr = pushed.ptr.clone();
            win.active_node_id = Some(pushed.node_id.clone());
            win.active_weight = Some(pushed.ephemeral_weight);
            win.active_snippet = pushed.snippet.clone();
            if !pushed.reasoning_trace.is_empty() {
                win.active_chain = pushed.reasoning_trace.clone();
            }
            win.push_history(HmmDeliveryRecord {
                turn: obs.turn,
                stage_version: win.stage_version,
                phase: next_phase,
                ptr: pushed.ptr.clone(),
                node_id: Some(pushed.node_id.clone()),
                weight: Some(pushed.ephemeral_weight),
                snippet: pushed.snippet.clone(),
                note: format!("脉冲权重 {:.3} · 活跃节点 {}", pushed.ephemeral_weight, obs.active_node_count),
            });
        } else if obs.topic_shifted {
            win.phase = HmmWindowPhase::Unloaded;
            win.active_ptr = None;
            win.active_node_id = None;
            win.active_weight = None;
            win.active_snippet = None;
            win.active_chain.clear();
            win.push_history(HmmDeliveryRecord {
                turn: obs.turn,
                stage_version: win.stage_version,
                phase: HmmWindowPhase::Unloaded,
                ptr: None,
                node_id: None,
                weight: None,
                snippet: None,
                note: format!("话题转移回收 {} 个旧节点", obs.reclaimed),
            });
        } else if win.active_ptr.is_some() {
            win.phase = HmmWindowPhase::Held;
            win.push_history(HmmDeliveryRecord {
                turn: obs.turn,
                stage_version: win.stage_version,
                phase: HmmWindowPhase::Held,
                ptr: win.active_ptr.clone(),
                node_id: win.active_node_id.clone(),
                weight: win.active_weight,
                snippet: None,
                note: format!("话题连贯 {:.0}% · 维持当前装载链零重复投递", obs.continuity * 100.0),
            });
        } else {
            win.phase = HmmWindowPhase::Observing;
        }
    }

    /// 从 `/api/echo/hmm/state` 与最近一次观测响应无损同步所有活跃会话的独立观察窗口。
    pub fn sync_hmm_windows(&mut self) {
        if let Some(obs) = self.hmm_last_observe.clone() {
            let sig = (obs.session_id.clone(), obs.turn, obs.topic_epoch);
            if self.hmm_last_synced_obs.as_ref() != Some(&sig) {
                self.record_hmm_observe(&obs);
                self.hmm_last_synced_obs = Some(sig);
            }
        }

        let Some(st) = self.hmm_state.clone() else {
            return;
        };
        for sess in &st.sessions {
            let win = self
                .hmm_windows
                .entry(sess.session_id.clone())
                .or_insert_with(|| HmmSessionWindow::new(sess.session_id.clone()));
            win.turn = sess.turn;
            win.topic_epoch = sess.topic_epoch;
            win.active_node_count = sess.active_node_count;
            win.total_pushes = sess.total_pushes;
            win.total_acks = sess.total_acks;
            win.total_reclaimed = sess.total_reclaimed_nodes;
            win.last_active_at = sess.last_active_at.clone();
            if !sess.active_topic_terms.is_empty() {
                win.active_terms = sess.active_topic_terms.clone();
            }
            if let Some(ptr) = sess.last_pushed_ptr.as_deref().filter(|s| !s.is_empty()) {
                let changed = win.active_ptr.as_deref() != Some(ptr);
                if changed {
                    win.active_ptr = Some(ptr.to_string());
                    win.stage_version = win.stage_version.max(sess.total_pushes.max(1));
                    win.phase = if sess.total_pushes > 1 {
                        HmmWindowPhase::Updated
                    } else {
                        HmmWindowPhase::Loaded
                    };
                    if win.history.is_empty() {
                        win.push_history(HmmDeliveryRecord {
                            turn: sess.turn,
                            stage_version: win.stage_version,
                            phase: win.phase,
                            ptr: Some(ptr.to_string()),
                            node_id: win.active_node_id.clone(),
                            weight: win.active_weight,
                            snippet: None,
                            note: format!("已装载门牌（累计推送 {} · 采纳 {}）", sess.total_pushes, sess.total_acks),
                        });
                    }
                } else if win.phase == HmmWindowPhase::Observing {
                    win.phase = HmmWindowPhase::Held;
                }
            } else if sess.total_reclaimed_nodes > 0 && sess.active_node_count == 0 {
                win.phase = HmmWindowPhase::Unloaded;
            }
        }

        if let Some(pushed) = &st.last_pushed {
            let sid = st
                .session_id
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| self.hmm_session_id.clone());
            let win = self
                .hmm_windows
                .entry(sid.clone())
                .or_insert_with(|| HmmSessionWindow::new(sid));
            if win.active_ptr.is_none() || win.active_ptr.as_deref() == pushed.ptr.as_deref() {
                win.active_ptr = pushed.ptr.clone();
                win.active_node_id = Some(pushed.node_id.clone());
                win.active_weight = Some(pushed.ephemeral_weight);
                win.active_snippet = pushed.snippet.clone();
                if !pushed.reasoning_trace.is_empty() {
                    win.active_chain = pushed.reasoning_trace.clone();
                }
                if win.stage_version == 0 {
                    win.stage_version = 1;
                }
                if win.phase == HmmWindowPhase::Observing {
                    win.phase = HmmWindowPhase::Loaded;
                }
            }
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════
// ① 体征与宿主台 (`Vital`)
// ════════════════════════════════════════════════════════════════════════════

#[allow(clippy::too_many_arguments)]
pub fn render_vital_panel(
    ui: &mut Ui,
    api: &ApiHub,
    online: bool,
    latency_ms: Option<u64>,
    latency_history: &[f32],
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tab_id = Id::new("vital_panel_subtab_persist");
    let saved_idx: u8 = ui.ctx().data(|d| d.get_temp::<u8>(tab_id)).unwrap_or(0);
    let mut local_state = PanelsState::default();
    local_state.vital_sub_tab = match saved_idx {
        1 => VitalSubTab::Huanqi,
        2 => VitalSubTab::Autonomy,
        _ => VitalSubTab::Overview,
    };
    render_vital_panel_with_state(
        ui,
        api,
        &mut local_state,
        online,
        latency_ms,
        latency_history,
        health,
        status,
        harnesses,
        elapsed,
    );
    let next_idx: u8 = match local_state.vital_sub_tab {
        VitalSubTab::Overview => 0,
        VitalSubTab::Huanqi => 1,
        VitalSubTab::Autonomy => 2,
    };
    ui.ctx().data_mut(|d| d.insert_temp(tab_id, next_idx));
}

#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub fn render_vital_panel_with_state(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    online: bool,
    latency_ms: Option<u64>,
    latency_history: &[f32],
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    ScrollArea::vertical()
        .id_salt("vital_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部高定标题栏 ─────────────────────────────────────────────
            render_panel_header(
                ui,
                state.vital_sub_tab.icon(),
                "体征与多宿主监测台",
                "Core 健康脉冲、换气诊断上下文自愈、自主运行与核心器官明细",
                state.vital_sub_tab.accent(),
                elapsed,
                |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "刷新体征",
                        palette::ICE_BLUE,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.fetch_health();
                        api.fetch_status();
                        api.fetch_harnesses();
                        api.fetch_vitals();
                        match state.vital_sub_tab {
                            VitalSubTab::Overview => {}
                            VitalSubTab::Huanqi => {
                                api.fetch_huanqi_panel();
                                api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                                api.fetch_cleanup();
                            }
                            VitalSubTab::Autonomy => {
                                api.fetch_autonomy();
                                api.fetch_organs();
                            }
                        }
                    }
                    if let Some(ms) = status.and_then(|s| s.took_ms) {
                        render_chip_badge(ui, &format!("status {ms}ms"), palette::NEON_CYAN);
                    }
                },
            );
            ui.add_space(8.0);

            // ── 顶部 3 态暗玻璃子页切换栏 ──────────────────────────────────
            render_segmented_glass_bar_wrapped(ui, state.vital_sub_tab.accent(), |ui| {
                for sub in VitalSubTab::ALL {
                    let active = state.vital_sub_tab == sub;
                    if nav_pill_button(ui, sub.icon(), sub.label_zh(), active, sub.accent(), elapsed)
                        .clicked()
                    {
                        state.vital_sub_tab = sub;
                        match sub {
                            VitalSubTab::Overview => {
                                api.fetch_health();
                                api.fetch_status();
                                api.fetch_harnesses();
                            }
                            VitalSubTab::Huanqi => {
                                api.fetch_vitals();
                                api.fetch_huanqi_panel();
                                api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                                api.fetch_cleanup();
                            }
                            VitalSubTab::Autonomy => {
                                api.fetch_vitals();
                                api.fetch_autonomy();
                                api.fetch_organs();
                            }
                        }
                    }
                }
            });
            ui.add_space(12.0);

            match state.vital_sub_tab {
                VitalSubTab::Overview => render_vital_overview_subtab(
                    ui,
                    online,
                    latency_ms,
                    latency_history,
                    health,
                    status,
                    harnesses,
                    elapsed,
                ),
                VitalSubTab::Huanqi => render_vital_huanqi_subtab(ui, api, state, status, elapsed),
                VitalSubTab::Autonomy => render_vital_autonomy_subtab(ui, api, state, elapsed),
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn render_vital_overview_subtab(
    ui: &mut Ui,
    online: bool,
    latency_ms: Option<u64>,
    latency_history: &[f32],
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
            // ── 顶部三联高定玻璃 KPI 卡片 ──────────────────────────────────
            let (health_ratio, health_label, health_col) =
                compute_vital_health(online, health, status);
            let (host_ratio, host_val_str, host_connected, host_installed, host_total) =
                match harnesses {
                    Some(hr) => {
                        let tot = hr.total.max(5);
                        let r = hr.connected_count as f32 / tot as f32;
                        (
                            r,
                            format!("{}/{}", hr.connected_count, tot),
                            hr.connected_count,
                            hr.installed_count,
                            tot,
                        )
                    }
                    None => (0.0, "待同步".to_string(), 0, 0, 5),
                };
            let (lat_ratio, lat_val_str, lat_col) = match latency_ms {
                Some(ms) => {
                    let score = (1.0 - (ms as f32 / 250.0)).clamp(0.12, 1.0);
                    let col = if ms <= 45 {
                        palette::NEON_CYAN
                    } else if ms <= 120 {
                        palette::ICE_BLUE
                    } else {
                        palette::AMBER
                    };
                    (score, format!("{ms}ms"), col)
                }
                None => (0.0, "无读数".to_string(), palette::TEXT_MUTED),
            };

            ui.columns(3, |cols| {
                // 卡 1：体征健康度 + Core / Kernel / Aurabot
                glass_card(&mut cols[0], Some(health_col), |ui| {
                    ui.set_min_height(136.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            36.0,
                            health_ratio,
                            health_col,
                            5.5,
                            "体征健康度",
                            &health_label,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let core_ver = health
                                .and_then(|h| h.version.as_deref())
                                .unwrap_or("—");
                            let core_beacon_lbl = if online {
                                format!("Core v{core_ver} 在线")
                            } else {
                                "Core 离线".to_string()
                            };
                            status_beacon(
                                ui,
                                &core_beacon_lbl,
                                if online {
                                    palette::NEON_CYAN
                                } else {
                                    palette::SOFT_RED
                                },
                                online,
                                elapsed,
                            );
                            let pid_txt = health
                                .and_then(|h| h.pid)
                                .map(|p| format!("PID {p}"))
                                .unwrap_or_else(|| "PID —".to_string());
                            let rss_txt = status
                                .and_then(|s| s.core.as_ref())
                                .and_then(|c| c.rss_mb)
                                .map(|r| format!("RSS {r:.0} MB"))
                                .unwrap_or_else(|| "RSS 无读数".to_string());
                            ui.label(
                                RichText::new(format!("{pid_txt} · {rss_txt}"))
                                    .size(11.5)
                                    .color(palette::TEXT_SECONDARY),
                            );
                            let kernel_txt = match health.and_then(|h| h.kernel.as_ref()) {
                                Some(k) if k.ready => format!(
                                    "Rust Kernel 就绪 · {} 行",
                                    k.rows.map(|r| r.to_string()).unwrap_or_else(|| "—".into())
                                ),
                                Some(_) => "Rust Kernel 未就绪".to_string(),
                                None => "Rust Kernel 无读数".to_string(),
                            };
                            ui.label(
                                RichText::new(kernel_txt)
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
                            );
                            let aura_txt = health
                                .and_then(|h| h.aurabot.as_ref())
                                .and_then(|a| a.state.as_deref())
                                .map(|s| format!("Aurabot: {s}"))
                                .unwrap_or_else(|| "Aurabot: 未挂载".to_string());
                            ui.label(RichText::new(aura_txt).size(11.0).color(palette::VIOLET));
                        });
                    });
                });

                // 卡 2：宿主控制接入率 + LLM 引擎状态
                let host_ring_col = if host_connected > 0 {
                    palette::NEON_CYAN
                } else if host_installed > 0 {
                    palette::AMBER
                } else {
                    palette::TEXT_MUTED
                };
                glass_card(&mut cols[1], Some(host_ring_col), |ui| {
                    ui.set_min_height(136.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            36.0,
                            host_ratio,
                            host_ring_col,
                            5.5,
                            "宿主接入率",
                            &host_val_str,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(
                                RichText::new("多宿主控制接入")
                                    .size(13.0)
                                    .strong()
                                    .color(palette::STARLIGHT),
                            );
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(
                                    ui,
                                    &format!("在线 {host_connected}"),
                                    if host_connected > 0 {
                                        palette::NEON_CYAN
                                    } else {
                                        palette::TEXT_MUTED
                                    },
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("已装 {host_installed}/{host_total}"),
                                    palette::AMBER,
                                );
                            });
                            let llm_model = health
                                .and_then(|h| h.model.as_deref())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("未配置模型");
                            let llm_ok = health.and_then(|h| h.llm_usable).unwrap_or(false);
                            ui.label(
                                RichText::new(format!("LLM: {llm_model}"))
                                    .size(11.5)
                                    .color(if llm_ok {
                                        palette::ICE_BLUE
                                    } else {
                                        palette::AMBER
                                    }),
                            );
                            let key_src = health
                                .and_then(|h| h.key_source.as_deref().or(h.api_key_ref.as_deref()))
                                .unwrap_or("未配置密钥");
                            ui.label(
                                RichText::new(format!(
                                    "协议 {} · {}",
                                    health.and_then(|h| h.protocol.as_deref()).unwrap_or("—"),
                                    key_src
                                ))
                                .size(10.5)
                                .color(palette::TEXT_MUTED),
                            );
                        });
                    });
                });

                // 卡 3：延迟水位 + 实时火花折线图
                glass_card(&mut cols[2], Some(lat_col), |ui| {
                    ui.set_min_height(136.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            36.0,
                            lat_ratio,
                            lat_col,
                            5.5,
                            "延迟水位",
                            &lat_val_str,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Core 实时延迟波形")
                                        .size(12.5)
                                        .strong()
                                        .color(palette::STARLIGHT),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{} 采样", latency_history.len()))
                                            .size(10.5)
                                            .color(palette::TEXT_MUTED),
                                    );
                                });
                            });
                            let (sp_r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width().max(80.0), 46.0),
                                Sense::hover(),
                            );
                            paint_sparkline(ui.painter(), sp_r, latency_history, lat_col);
                            let sessions_txt = health
                                .and_then(|h| h.sessions)
                                .map(|n| format!("会话容器 {n} 个"))
                                .unwrap_or_else(|| "会话容器 无读数".to_string());
                            ui.label(
                                RichText::new(sessions_txt)
                                    .size(11.0)
                                    .color(palette::TEXT_SECONDARY),
                            );
                        });
                    });
                });
            });

            // 若存在 LLM 异常则以柔和琥珀玻璃提示
            if let Some(err) = health.and_then(|h| h.llm_last_error.as_deref()) {
                ui.add_space(8.0);
                glass_card(ui, Some(palette::AMBER), |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                        ui.label(
                            RichText::new(format!("LLM 最近一次异常: {err}"))
                                .size(12.0)
                                .color(palette::AMBER),
                        );
                    });
                });
            }

            ui.add_space(12.0);

            // ── 三格上下文水位（严格遵守：无读数就是无读数，绝不顶 0） ─────
            glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                render_section_title(
                    ui,
                    IconKind::Layers,
                    "三格上下文水位 (Lead / Active / Mirror)",
                    palette::ICE_BLUE,
                    elapsed,
                );
                ui.add_space(8.0);
                let wm = status.and_then(|s| s.watermarks.as_ref());
                ui.columns(3, |cols| {
                    // 1. Lead
                    let lead = wm.and_then(|w| w.lead.as_ref());
                    render_watermark_slot(
                        &mut cols[0],
                        "1. 当前 Lead 上下文水位",
                        lead.and_then(|l| l.pct),
                        lead.and_then(|l| l.source.as_deref()),
                        lead.and_then(|l| l.why.as_deref()),
                        None,
                        elapsed,
                    );

                    // 2. Active
                    let active = wm.and_then(|w| w.active.as_ref());
                    let active_top = active.and_then(|a| a.top.as_ref());
                    let active_sub = active.map(|a| {
                        format!(
                            "30m 活跃 {} 个 · {}",
                            a.count
                                .map(|n| n.to_string())
                                .unwrap_or_else(|| "无读数".to_string()),
                            active_top
                                .and_then(|t| t.title.as_deref())
                                .unwrap_or("无活跃会话")
                        )
                    });
                    render_watermark_slot(
                        &mut cols[1],
                        "2. 30m 活跃会话最高水位",
                        active_top.and_then(|t| t.pct),
                        active_sub.as_deref(),
                        active.and_then(|a| a.why.as_deref()),
                        None,
                        elapsed,
                    );

                    // 3. Mirror
                    let mirror = wm.and_then(|w| w.mirror.as_ref());
                    render_watermark_slot(
                        &mut cols[2],
                        "3. 镜像帧字符估算",
                        mirror.and_then(|m| m.pct),
                        mirror.and_then(|m| m.note.as_deref()),
                        mirror.and_then(|m| m.why.as_deref()),
                        Some(palette::VIOLET),
                        elapsed,
                    );
                });
            });

            ui.add_space(14.0);

            // ── 5 大平台宿主矩阵（严格三态视觉分离） ───────────────────────
            render_section_title(
                ui,
                IconKind::FederationMesh,
                "五大平台宿主控制矩阵",
                palette::NEON_CYAN,
                elapsed,
            );
            ui.add_space(6.0);

            let canonical_hosts: [(&str, &str, &str); 5] = [
                ("dsh", "DSH", "DeepSeek Harness"),
                ("antigravity", "Antigravity", "Google DeepMind"),
                ("claude-code", "Claude Code", "Anthropic CLI"),
                ("codex", "OpenAI Codex CLI", "OpenAI CLI"),
                ("zcode", "ZCode", "ZCode IDE"),
            ];

            // 合并后端真实列表与 5 平台标准槽位，保持真实状态绝不混淆
            let host_items: Vec<HarnessHostItem> = if let Some(hr) = harnesses {
                let mut list = Vec::with_capacity(hr.harnesses.len().max(5));
                for (cid, cname, cvendor) in canonical_hosts {
                    if let Some(found) = hr.harnesses.iter().find(|h| {
                        h.id.eq_ignore_ascii_case(cid)
                            || (cid == "codex" && h.id.to_ascii_lowercase().contains("codex"))
                            || (cid == "claude-code" && h.id.to_ascii_lowercase().contains("claude"))
                    }) {
                        list.push(found.clone());
                    } else {
                        list.push(HarnessHostItem {
                            id: cid.to_string(),
                            name: cname.to_string(),
                            vendor: Some(cvendor.to_string()),
                            installed: false,
                            connected: false,
                            detected_paths: Vec::new(),
                            connections: Vec::new(),
                        });
                    }
                }
                for extra in &hr.harnesses {
                    if !list.iter().any(|x| x.id.eq_ignore_ascii_case(&extra.id)) {
                        list.push(extra.clone());
                    }
                }
                list
            } else {
                canonical_hosts
                    .iter()
                    .map(|(cid, cname, cvendor)| HarnessHostItem {
                        id: (*cid).to_string(),
                        name: (*cname).to_string(),
                        vendor: Some((*cvendor).to_string()),
                        installed: false,
                        connected: false,
                        detected_paths: Vec::new(),
                        connections: Vec::new(),
                    })
                    .collect()
            };

            let loaded_harnesses = harnesses.is_some();
            // 前 3 张一行，后 2 张一行（宽屏整齐呼吸感）
            for row_chunk in host_items.chunks(3) {
                let col_n = row_chunk.len().max(1);
                ui.columns(col_n, |cols| {
                    for (idx, h) in row_chunk.iter().enumerate() {
                        render_host_matrix_card(&mut cols[idx], h, loaded_harnesses, elapsed);
                    }
                });
                ui.add_space(8.0);
            }

            ui.add_space(8.0);

            // ── Soul 六层遥测总览网格 (2x3 暗玻璃卡片) ─────────────────────
            render_section_title(
                ui,
                IconKind::Galaxy,
                "Soul 六层遥测总览",
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(6.0);

            let six_layers: [(&str, &str, IconKind, Color32); 6] = [
                ("echo", "Ⅰ ECHO · 记忆索引", IconKind::SearchEcho, palette::ICE_BLUE),
                ("vital", "Ⅱ VITAL · 体征水位", IconKind::VitalPulse, palette::NEON_CYAN),
                ("capability", "Ⅲ 能力 · 插件与模型", IconKind::PluginCube, palette::VIOLET),
                ("archive", "Ⅳ 档案 · 《墨》与归档", IconKind::InkLedger, palette::AURORA_TEAL),
                ("ops", "Ⅴ 运维 · 双核与加速", IconKind::DualCoreShield, palette::AMBER),
                ("events", "Ⅵ 事件 · 联邦星网", IconKind::FederationMesh, palette::ROSE_GOLD),
            ];

            for chunk in six_layers.chunks(3) {
                ui.columns(3, |cols| {
                    for (i, (key, label, icon, base_col)) in chunk.iter().enumerate() {
                        let layer = status.and_then(|s| s.layers.get(*key));
                        render_soul_layer_card(
                            &mut cols[i],
                            label,
                            *icon,
                            *base_col,
                            layer,
                            online,
                            elapsed,
                        );
                    }
                });
                ui.add_space(8.0);
            }
}

// ── 体征子页 2：换气诊断与上下文自愈 ────────────────────────────────────────

fn render_vital_huanqi_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    status: Option<&StatusResponse>,
    elapsed: f32,
) {
    // 顶部控制条：试跑探测 + 执行自愈 + 刷新诊断
    glass_card(ui, Some(palette::AMBER), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::RefreshSync,
                "换气自主巡视与上下文自愈实控",
                palette::AMBER,
                elapsed,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新诊断",
                    palette::ICE_BLUE,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_vitals();
                    api.fetch_huanqi_panel();
                    api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                    api.fetch_cleanup();
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::Warn),
                    if state.huanqi_busy {
                        "换气执行中…"
                    } else {
                        "执行换气自愈"
                    },
                    palette::AMBER,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.huanqi_busy
                {
                    state.huanqi_busy = true;
                    state.huanqi_error = None;
                    api.trigger_huanqi_auto(false, None);
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::Play),
                    if state.huanqi_busy {
                        "探测中…"
                    } else {
                        "试跑换气探测 (dry_run=true)"
                    },
                    palette::NEON_CYAN,
                    !state.huanqi_busy,
                    elapsed,
                )
                .clicked()
                    && !state.huanqi_busy
                {
                    state.huanqi_busy = true;
                    state.huanqi_error = None;
                    api.trigger_huanqi_auto(true, None);
                }
            });
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "换气面板监控活跃会话距红线距离（退化分与连续无产出），诊断台按绕圈/重复/空转/重影挑出候选段；建议先试跑 dry_run=true 再按需执行自愈。",
            )
            .size(11.5)
            .color(palette::TEXT_SECONDARY),
        );

        // 最近一次换气自动巡视 / 单会话干预回执
        if let Some(auto_r) = &state.huanqi_last_auto {
            ui.add_space(8.0);
            let col = if auto_r.ok {
                palette::NEON_CYAN
            } else {
                palette::AMBER
            };
            Frame::NONE
                .fill(palette::mix_color(palette::BG_INPUT, col, 0.12, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 145)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(
                            ui,
                            if auto_r.dry_run {
                                "试跑回执 dry_run"
                            } else {
                                "实控自愈回执"
                            },
                            col,
                        );
                        render_chip_badge(
                            ui,
                            &format!(
                                "扫描 {} · 热点 {} · 动作 {} · 清理 {} · 冷却 {}",
                                auto_r.scanned,
                                auto_r.hot,
                                auto_r.acted_count,
                                auto_r.cleaned_count,
                                auto_r.cooled_count
                            ),
                            palette::STARLIGHT,
                        );
                        if let Some(ms) = auto_r.ms {
                            render_chip_badge(ui, &format!("{ms}ms"), palette::ICE_BLUE);
                        }
                        if let Some(msg) = auto_r
                            .note
                            .as_deref()
                            .or(auto_r.no_action.as_deref())
                            .or(auto_r.error.as_deref())
                        {
                            ui.label(RichText::new(msg).size(11.5).color(palette::TEXT_PRIMARY));
                        }
                    });
                });
        }

        if let Some(iv) = &state.huanqi_last_intervene {
            ui.add_space(6.0);
            let col = if iv.ok {
                palette::ICE_BLUE
            } else {
                palette::AMBER
            };
            Frame::NONE
                .fill(palette::mix_color(palette::BG_INPUT, col, 0.10, 220))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 135)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, "单会话干预", col);
                        render_chip_badge(
                            ui,
                            &format!(
                                "stage={} · 命中段 {}",
                                iv.stage.as_deref().unwrap_or("—"),
                                iv.ranges.len()
                            ),
                            palette::STARLIGHT,
                        );
                        if let Some(msg) = iv.reason.as_deref().or(iv.error.as_deref()) {
                            ui.label(RichText::new(msg).size(11.5).color(palette::TEXT_SECONDARY));
                        }
                    });
                });
        }
    });

    if let Some(err) = state.huanqi_error.as_deref() {
        ui.add_space(8.0);
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("换气接口异常: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
    }

    ui.add_space(10.0);

    // 第一区：实时三水位刻度尺 (LEAD / ACTIVE / MIRROR) + 心跳体征摘要
    glass_card(ui, Some(palette::ICE_BLUE), |ui| {
        render_section_title(
            ui,
            IconKind::Layers,
            "实时三水位刻度尺 (LEAD / ACTIVE / MIRROR) 与心跳体征",
            palette::ICE_BLUE,
            elapsed,
        );
        ui.add_space(8.0);

        let wm = status.and_then(|s| s.watermarks.as_ref());
        ui.columns(3, |cols| {
            let lead = wm.and_then(|w| w.lead.as_ref());
            render_watermark_ruler_slot(
                &mut cols[0],
                "LEAD · 主导会话水位",
                lead.and_then(|l| l.pct),
                lead.and_then(|l| l.source.as_deref()),
                lead.and_then(|l| l.why.as_deref()),
                elapsed,
            );

            let active = wm.and_then(|w| w.active.as_ref());
            let active_top = active.and_then(|a| a.top.as_ref());
            let active_note = active.map(|a| {
                format!(
                    "30m 活跃 {} 个 · {}",
                    a.count
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "无读数".to_string()),
                    active_top
                        .and_then(|t| t.title.as_deref())
                        .unwrap_or("无活跃会话")
                )
            });
            render_watermark_ruler_slot(
                &mut cols[1],
                "ACTIVE · 30m 最高水位",
                active_top.and_then(|t| t.pct),
                active_note.as_deref(),
                active.and_then(|a| a.why.as_deref()),
                elapsed,
            );

            let mirror = wm.and_then(|w| w.mirror.as_ref());
            render_watermark_ruler_slot(
                &mut cols[2],
                "MIRROR · 镜像帧估算",
                mirror.and_then(|m| m.pct),
                mirror.and_then(|m| m.note.as_deref()),
                mirror.and_then(|m| m.why.as_deref()),
                elapsed,
            );
        });

        if let Some(vt) = &state.vitals {
            ui.add_space(10.0);
            ui.columns(4, |cols| {
                let mem_val = vt
                    .mem_mb
                    .map(|m| format!("{m:.0} MB"))
                    .unwrap_or_else(|| "无读数".to_string());
                let heap_sub = vt
                    .heap_mb
                    .map(|h| format!("Heap {h:.0} MB"))
                    .unwrap_or_else(|| "—".to_string());
                render_mini_stat(&mut cols[0], &format!("Core 内存 ({heap_sub})"), &mem_val, palette::ICE_BLUE);

                let krss = vt
                    .kernel_rss_mb
                    .map(|k| format!("{k:.1} MB"))
                    .unwrap_or_else(|| "无读数".to_string());
                render_mini_stat(
                    &mut cols[1],
                    if vt.kernel_ready {
                        "Rust Kernel RSS (就绪)"
                    } else {
                        "Rust Kernel RSS (未就绪)"
                    },
                    &krss,
                    if vt.kernel_ready {
                        palette::NEON_CYAN
                    } else {
                        palette::AMBER
                    },
                );

                let persona_txt = match &vt.persona {
                    Some(p) if p.budget > 0 => format!(
                        "{:.1}% ({}/{})",
                        (p.chars as f64 / p.budget as f64) * 100.0,
                        p.chars,
                        p.budget
                    ),
                    Some(p) => format!("{} 字符", p.chars),
                    None => "无读数".to_string(),
                };
                render_mini_stat(&mut cols[2], "人格预算占比", &persona_txt, palette::VIOLET);

                let ctx_txt = match &vt.context {
                    Some(c) => format!(
                        "保留 {} / 折叠 {}",
                        c.kept.map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                        c.folded.map(|n| n.to_string()).unwrap_or_else(|| "—".into())
                    ),
                    None => format!("会话 {} · 待答 {}", vt.sessions, vt.open_questions),
                };
                render_mini_stat(&mut cols[3], "上下文折叠与待答", &ctx_txt, palette::AURORA_TEAL);
            });
        }
    });

    ui.add_space(12.0);

    // 第二区左右双栏：左 = 退化风险与换气预警面板 + 清理历史，右 = 会话诊断候选污染段清单
    let mut intervene_sid: Option<String> = None;

    ui.columns(2, |cols| {
        // 左栏：HuanqiPanel + Cleanup
        glass_card(&mut cols[0], Some(palette::AMBER), |ui| {
            render_section_title(
                ui,
                IconKind::VitalPulse,
                "退化风险预警与历史换气事件 (/api/huanqi/panel)",
                palette::AMBER,
                elapsed,
            );
            ui.add_space(8.0);

            if let Some(hp) = &state.huanqi_panel {
                ui.horizontal_wrapped(|ui| {
                    render_chip_badge(ui, &format!("扫描 {} 会话", hp.scanned), palette::ICE_BLUE);
                    render_chip_badge(ui, &format!("已评判 {}", hp.judged), palette::VIOLET);
                    render_chip_badge(ui, &format!("已清理段 {}", hp.purged_count), palette::NEON_CYAN);
                    if let Some(th) = &hp.thresholds {
                        let th_txt = format!(
                            "阈值 watch {:.2} / warn {:.2} / 干预 {:.2}",
                            th.watch.unwrap_or(0.0),
                            th.warn.unwrap_or(0.0),
                            th.intervene.unwrap_or(0.0)
                        );
                        render_chip_badge(ui, &th_txt, palette::AMBER);
                    }
                });

                if !hp.by_level.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for (lvl, cnt) in &hp.by_level {
                            let c = huanqi_level_color(lvl);
                            render_chip_badge(ui, &format!("{lvl}: {cnt}"), c);
                        }
                    });
                }

                ui.add_space(8.0);
                if hp.sessions.is_empty() {
                    ui.label(
                        RichText::new("当前时间窗内无退化告警会话，所有活跃上下文保持洁净。")
                            .size(11.5)
                            .color(palette::TEXT_SECONDARY),
                    );
                } else {
                    for s in hp.sessions.iter().take(12) {
                        let lvl = s.level.as_deref().unwrap_or("ok");
                        let col = huanqi_level_color(lvl);
                        Frame::NONE
                            .fill(palette::mix_color(palette::BG_INPUT, col, 0.06, 215))
                            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 118)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    render_chip_badge(ui, lvl, col);
                                    ui.label(
                                        RichText::new(truncate_chars(&s.session_id, 24))
                                            .monospace()
                                            .strong()
                                            .size(11.5)
                                            .color(palette::STARLIGHT),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Play),
                                            "试跑干预",
                                            palette::ICE_BLUE,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.huanqi_busy
                                        {
                                            intervene_sid = Some(s.session_id.clone());
                                        }
                                    });
                                });
                                let med = s
                                    .median
                                    .map(|m| format!("{m:.3}"))
                                    .unwrap_or_else(|| "—".to_string());
                                let age = s
                                    .age_minutes
                                    .map(|a| format!("{a:.1} 分钟前"))
                                    .unwrap_or_else(|| "—".to_string());
                                ui.label(
                                    RichText::new(format!(
                                        "退化中位分 {med} · 长回合 {}/{} · 最近活跃 {age}",
                                        s.long_turns, s.total_turns
                                    ))
                                    .size(10.5)
                                    .color(palette::TEXT_SECONDARY),
                                );
                            });
                        ui.add_space(5.0);
                    }
                }

                // 历史清理与巡视事件
                if let Some(rr) = &hp.recent_runs {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "近期自主巡视记录 ({} 条 · 间隔 {}m)",
                            rr.runs.len(),
                            rr.interval_minutes.unwrap_or(0)
                        ))
                        .size(11.0)
                        .strong()
                        .color(palette::TEXT_MUTED),
                    );
                    if let Some(why) = rr.why.as_deref().filter(|s| !s.is_empty()) {
                        ui.label(RichText::new(why).size(10.5).color(palette::TEXT_SECONDARY));
                    }
                    for run in rr.runs.iter().take(5) {
                        let summary = format_value_brief(run, 110);
                        ui.label(
                            RichText::new(format!("· {summary}"))
                                .monospace()
                                .size(10.5)
                                .color(palette::TEXT_SECONDARY),
                        );
                    }
                }
            } else {
                render_empty_glass_notice(
                    ui,
                    IconKind::VitalPulse,
                    "点击上方「刷新诊断」或「试跑换气探测」拉取活跃会话退化风险与换气面板。",
                    palette::AMBER,
                    elapsed,
                );
            }

            if let Some(cl) = &state.cleanup {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(format!(
                        "定点清理回执历史 ({} 条)",
                        cl.count.unwrap_or(cl.history.len())
                    ))
                    .size(11.0)
                    .strong()
                    .color(palette::AURORA_TEAL),
                );
                if let Some(note) = cl.note.as_deref().or(cl.why.as_deref()) {
                    ui.label(RichText::new(note).size(10.5).color(palette::TEXT_MUTED));
                }
                for h in cl.history.iter().take(4) {
                    ui.label(
                        RichText::new(format!("· {}", format_value_brief(h, 110)))
                            .monospace()
                            .size(10.5)
                            .color(palette::TEXT_SECONDARY),
                    );
                }
            }
        });

        // 右栏：DiagnoseResponse 会话诊断候选段清单
        glass_card(&mut cols[1], Some(palette::VIOLET), |ui| {
            render_section_title(
                ui,
                IconKind::SearchEcho,
                "会话诊断候选污染段清单 (/api/diagnose)",
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("会话过滤:").size(11.5).color(palette::TEXT_MUTED));
                let w = (ui.available_width() - 102.0).max(120.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.diagnose_session_filter)
                        .hint_text("留空自动诊断最近活跃会话…")
                        .desired_width(w)
                        .margin(Margin::symmetric(8, 5)),
                );
                if action_pill_button(
                    ui,
                    Some(IconKind::SearchEcho),
                    "诊断",
                    palette::VIOLET,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_diagnose(non_empty_opt(&state.diagnose_session_filter));
                }
            });
            ui.add_space(8.0);

            if let Some(diag) = &state.diagnose {
                ui.horizontal_wrapped(|ui| {
                    if let Some(sid) = diag.session.as_deref() {
                        render_chip_badge(ui, &format!("会话 {sid}"), palette::ICE_BLUE);
                    }
                    if let Some(f) = diag.frames {
                        render_chip_badge(ui, &format!("{f} 帧"), palette::TEXT_SECONDARY);
                    }
                    render_chip_badge(
                        ui,
                        &format!("可疑段 {}", diag.total),
                        if diag.total > 0 {
                            palette::AMBER
                        } else {
                            palette::NEON_CYAN
                        },
                    );
                    if let Some(ms) = diag.took_ms {
                        render_chip_badge(ui, &format!("{ms}ms"), palette::TEXT_MUTED);
                    }
                    for (k, v) in &diag.by_kind {
                        render_chip_badge(
                            ui,
                            &format!("{} {}", diagnose_kind_label(k), v),
                            diagnose_kind_color(k),
                        );
                    }
                });

                if let Some(note) = diag.note.as_deref().or(diag.error.as_deref()) {
                    ui.add_space(4.0);
                    ui.label(RichText::new(note).size(11.0).color(palette::TEXT_MUTED));
                }
                ui.add_space(8.0);

                if diag.items.is_empty() {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Check,
                        "当前会话未检出绕圈、重复、空转或重影污染段，上下文健康。",
                        palette::NEON_CYAN,
                        elapsed,
                    );
                } else {
                    for (idx, it) in diag.items.iter().take(20).enumerate() {
                        let col = diagnose_kind_color(&it.kind);
                        Frame::NONE
                            .fill(palette::with_alpha(palette::BG_INPUT, 200))
                            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 110)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    render_chip_badge(ui, &format!("#{}", idx + 1), palette::TEXT_MUTED);
                                    render_chip_badge(ui, diagnose_kind_label(&it.kind), col);
                                    if let (Some(f), Some(t)) = (it.from, it.to) {
                                        render_chip_badge(
                                            ui,
                                            &format!("帧 #{f} .. #{t}"),
                                            palette::ICE_BLUE,
                                        );
                                    }
                                    if let Some(c) = it.count {
                                        render_chip_badge(ui, &format!("{c} 次"), palette::STARLIGHT);
                                    }
                                    if it.alive == Some(true) {
                                        render_chip_badge(ui, "仍在活窗", palette::SOFT_RED);
                                    }
                                });
                                if let Some(why) = it.why.as_deref().filter(|s| !s.is_empty()) {
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(why)
                                            .size(11.5)
                                            .color(palette::TEXT_PRIMARY),
                                    );
                                }
                                if !it.door.is_empty() {
                                    ui.label(
                                        RichText::new(format!("门牌: {}", it.door.join(" , ")))
                                            .monospace()
                                            .size(10.5)
                                            .color(palette::NEON_CYAN),
                                    );
                                }
                                if let Some(sample) = it.sample.as_deref().filter(|s| !s.is_empty()) {
                                    ui.label(
                                        RichText::new(truncate_chars(sample, 130))
                                            .size(10.5)
                                            .color(palette::TEXT_SECONDARY),
                                    );
                                }
                            });
                        ui.add_space(6.0);
                    }
                }
            } else {
                render_empty_glass_notice(
                    ui,
                    IconKind::SearchEcho,
                    "点击「刷新诊断」或输入会话 ID 扫描候选污染段（仅指出证据，不擅自清理）。",
                    palette::VIOLET,
                    elapsed,
                );
            }
        });
    });

    if let Some(sid) = intervene_sid {
        state.huanqi_busy = true;
        state.huanqi_error = None;
        api.trigger_huanqi_intervene(sid, true);
    }
}

// ── 体征子页 3：自主运行与器官明细 ──────────────────────────────────────────

fn render_vital_autonomy_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    glass_card(ui, Some(palette::NEON_CYAN), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Sparkles,
                "自主运行状态机 (/api/autonomy)",
                palette::NEON_CYAN,
                elapsed,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新自主与器官",
                    palette::NEON_CYAN,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_autonomy();
                    api.fetch_organs();
                    api.fetch_vitals();
                }
            });
        });
        ui.add_space(8.0);

        if let Some(err) = state.autonomy_error.as_deref() {
            ui.label(
                RichText::new(format!("自主/器官接口异常: {err}"))
                    .size(11.5)
                    .color(palette::SOFT_RED),
            );
            ui.add_space(6.0);
        }

        if let Some(au) = &state.autonomy {
            let phase = au.phase.as_deref().unwrap_or("unknown");
            let phase_col = match phase {
                "ready" | "active" | "running" => palette::NEON_CYAN,
                "idle" | "cooldown" | "waiting" => palette::ICE_BLUE,
                "blocked" | "disabled" | "off" => palette::AMBER,
                _ => palette::VIOLET,
            };

            ui.horizontal_wrapped(|ui| {
                status_beacon(
                    ui,
                    &format!("阶段: {phase}"),
                    phase_col,
                    phase == "active" || phase == "running" || phase == "ready",
                    elapsed,
                );
                render_chip_badge(
                    ui,
                    if au.resolved {
                        "主导线索已解析"
                    } else {
                        "暂未锁定主导"
                    },
                    if au.resolved {
                        palette::NEON_CYAN
                    } else {
                        palette::TEXT_MUTED
                    },
                );
                if let Some(idle) = au.idle_minutes {
                    render_chip_badge(ui, &format!("静默 {idle:.1} 分钟"), palette::ICE_BLUE);
                }
                if let Some(src) = au.lead_source.as_deref() {
                    render_chip_badge(ui, &format!("来源 {src}"), palette::VIOLET);
                }
                if let Some(ts) = au.target_session.as_deref() {
                    render_chip_badge(ui, &format!("目标会话 {ts}"), palette::AURORA_TEAL);
                }
            });

            ui.add_space(8.0);

            // 从 verdict / lead 中提取自主开关、阈值、日预算、最近动作等结构化参数
            let enabled_val = extract_json_field_str(au.verdict.as_ref(), &["enabled", "on", "allow"])
                .or_else(|| extract_json_field_str(au.lead.as_ref(), &["enabled"]))
                .unwrap_or_else(|| if au.ok { "已挂载" } else { "关闭/受限" }.to_string());
            let budget_val = extract_budget_str(au.verdict.as_ref())
                .unwrap_or_else(|| "按配置守卫".to_string());
            let threshold_val = extract_json_field_str(
                au.verdict.as_ref(),
                &["idleThresholdMin", "minIdleMinutes", "cooldownMin", "threshold"],
            )
            .unwrap_or_else(|| {
                au.idle_minutes
                    .map(|m| format!("当前静默 {m:.1}m"))
                    .unwrap_or_else(|| "—".to_string())
            });
            let recent_action = extract_json_field_str(
                au.verdict.as_ref(),
                &["action", "lastAction", "decision", "next", "kind"],
            )
            .or_else(|| au.reason.clone())
            .unwrap_or_else(|| "等待静默阈值与主导任务判定".to_string());

            ui.columns(4, |cols| {
                render_mini_stat(&mut cols[0], "自主运行开关", &enabled_val, phase_col);
                render_mini_stat(&mut cols[1], "静默/触发阈值", &threshold_val, palette::ICE_BLUE);
                render_mini_stat(&mut cols[2], "日预算与次数", &budget_val, palette::VIOLET);
                render_mini_stat(
                    &mut cols[3],
                    "最近判定/动作",
                    &truncate_chars(&recent_action, 26),
                    palette::AURORA_TEAL,
                );
            });

            if let Some(reason) = au.reason.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("判定说明: {reason}"))
                        .size(11.5)
                        .color(palette::TEXT_SECONDARY),
                );
            }
            if let Some(v) = &au.verdict {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Verdict 详情: {}", format_value_brief(v, 180)))
                        .monospace()
                        .size(10.5)
                        .color(palette::TEXT_MUTED),
                );
            }
            if let Some(err) = au.lead_err.as_deref().or(au.verdict_err.as_deref()) {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("解析告警: {err}"))
                        .size(11.0)
                        .color(palette::AMBER),
                );
            }
        } else {
            render_empty_glass_notice(
                ui,
                IconKind::Sparkles,
                "点击右上角「刷新自主与器官」拉取 /api/autonomy 自主决策状态与日预算。",
                palette::NEON_CYAN,
                elapsed,
            );
        }
    });

    ui.add_space(12.0);

    // 下半区：核心器官实时健康卡片矩阵 (/api/organs)
    render_section_title(
        ui,
        IconKind::Layers,
        "核心器官实时健康矩阵 (/api/organs)",
        palette::ICE_BLUE,
        elapsed,
    );
    ui.add_space(8.0);

    if let Some(org) = &state.organs {
        if org.organs.is_empty() {
            render_empty_glass_notice(
                ui,
                IconKind::Layers,
                "器官接口暂未返回卡片数据。",
                palette::ICE_BLUE,
                elapsed,
            );
        } else {
            for row in org.organs.chunks(3) {
                let n = row.len().max(1);
                ui.columns(n, |cols| {
                    for (idx, card) in row.iter().enumerate() {
                        let lvl = card.level.as_deref().unwrap_or("ok");
                        let col = organ_level_color(lvl);
                        glass_card(&mut cols[idx], Some(col), |ui| {
                            ui.set_min_height(112.0);
                            ui.horizontal(|ui| {
                                // 左侧 3px 语义极光竖条
                                let (bar_r, _) =
                                    ui.allocate_exact_size(vec2(3.0, 22.0), Sense::hover());
                                ui.painter().rect_filled(bar_r, CornerRadius::same(2), col);
                                ui.label(
                                    RichText::new(&card.name)
                                        .size(13.5)
                                        .strong()
                                        .color(palette::STARLIGHT),
                                );
                                if let Some(k) = card.key.as_deref() {
                                    render_chip_badge(ui, k, palette::TEXT_SECONDARY);
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    status_beacon(
                                        ui,
                                        organ_level_label(lvl),
                                        col,
                                        lvl == "ok",
                                        elapsed,
                                    );
                                });
                            });
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(card.display_value())
                                    .size(20.0)
                                    .strong()
                                    .color(col),
                            );
                            if let Some(note) = card.note.as_deref().filter(|s| !s.trim().is_empty())
                            {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(note)
                                        .size(11.0)
                                        .color(palette::TEXT_SECONDARY),
                                );
                            }
                            if let Some(err) = card.error.as_deref().filter(|s| !s.trim().is_empty())
                            {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!("异常: {err}"))
                                        .size(10.5)
                                        .color(palette::SOFT_RED),
                                );
                            }
                        });
                    }
                });
                ui.add_space(8.0);
            }
        }
    } else {
        render_empty_glass_notice(
            ui,
            IconKind::Layers,
            "等待 /api/organs 同步 7 项核心器官状态卡（换气、自主、台账、人格占比、书房、思考退化、换气诊断）。",
            palette::ICE_BLUE,
            elapsed,
        );
    }
}

fn render_watermark_ruler_slot(
    ui: &mut Ui,
    title: &str,
    pct: Option<f64>,
    sub: Option<&str>,
    why: Option<&str>,
    elapsed: f32,
) {
    let slot_accent = pct.map(watermark_color).unwrap_or(palette::BORDER_GLASS);
    Frame::NONE
        .fill(palette::mix_color(palette::BG_INPUT, slot_accent, 0.04, 206))
        .stroke(Stroke::new(
            1.0_f32,
            palette::mix_color(palette::BORDER_SUBTLE, slot_accent, 0.28, 128),
        ))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(11))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(11.5).color(palette::TEXT_MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(v) = pct {
                        ui.label(
                            RichText::new(format!("{v:.1}%"))
                                .size(16.5)
                                .strong()
                                .color(watermark_color(v)),
                        );
                    } else {
                        ui.label(
                            RichText::new("无读数")
                                .size(13.0)
                                .strong()
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });
            });
            ui.add_space(4.0);
            paint_aurora_watermark_ruler(ui, pct, None, elapsed, true);
            ui.add_space(4.0);
            ui.label(
                RichText::new("刻度: 0% · 70% 警戒 · 85% 自愈红线")
                    .size(9.5)
                    .color(palette::TEXT_MUTED),
            );
            if let Some(s) = sub.filter(|x| !x.trim().is_empty()) {
                ui.label(RichText::new(s).size(10.5).color(palette::TEXT_SECONDARY));
            }
            if let Some(w) = why.filter(|x| !x.trim().is_empty()) {
                ui.label(RichText::new(w).size(10.0).color(palette::TEXT_MUTED));
            }
        });
}

/// 分段极光渐变水位尺：支持 0%-55%-70%-85%-100% 渐变填充、70%/85% 精细虚线警戒标与当前水位发光光珠。
fn paint_aurora_watermark_ruler(
    ui: &mut Ui,
    pct: Option<f64>,
    fixed_color: Option<Color32>,
    elapsed: f32,
    show_threshold_labels: bool,
) {
    let top_pad = if show_threshold_labels { 13.0 } else { 4.0 };
    let bar_h = 11.0_f32;
    let total_h = top_pad + bar_h + 4.0;
    let (alloc_r, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(96.0), total_h), Sense::hover());
    let r = Rect::from_min_size(
        pos2(alloc_r.left(), alloc_r.top() + top_pad),
        vec2(alloc_r.width(), bar_h),
    );
    let p = ui.painter();
    let cr = CornerRadius::same(5);

    // 1. 深空暗槽 + 10% 细密刻度参考线
    p.rect_filled(r, cr, palette::BG_VOID);
    for step in 1..10 {
        let tx = step as f32 * 0.1;
        let gx = r.left() + r.width() * tx;
        p.line_segment(
            [pos2(gx, r.top() + 2.0), pos2(gx, r.bottom() - 2.0)],
            Stroke::new(0.7_f32, palette::with_alpha(palette::BORDER_GLASS, 92)),
        );
    }
    p.rect_stroke(
        r,
        cr,
        Stroke::new(0.9_f32, palette::with_alpha(palette::BORDER_GLASS, 175)),
        StrokeKind::Inside,
    );

    // 2. 分段极光渐变填充（Mesh 丝滑色带 + 顶部微玻璃反光）
    if let Some(v) = pct {
        let frac = (v as f32 / 100.0).clamp(0.0, 1.0);
        let tip_col = fixed_color.unwrap_or_else(|| watermark_color(v));
        if frac > 0.004 {
            let fill_w = (r.width() * frac).max(6.0);
            let fill_rect = Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2((fill_w - 2.0).max(4.0), r.height() - 2.0));

            // 外柔晕底光
            p.rect_filled(
                fill_rect.expand2(vec2(1.0, 2.0)),
                CornerRadius::same(5),
                palette::with_alpha(tip_col, 34),
            );

            // 分段极光渐变停点
            let stops: [(f32, Color32); 5] = if let Some(fc) = fixed_color {
                [
                    (0.0, palette::mix_color(palette::ICE_BLUE, fc, 0.35, 235)),
                    (0.40, palette::mix_color(palette::ICE_BLUE, fc, 0.65, 240)),
                    (0.70, fc),
                    (0.85, palette::mix_color(fc, palette::ROSE_GOLD, 0.35, 245)),
                    (1.0, palette::mix_color(fc, palette::SOFT_RED, 0.45, 250)),
                ]
            } else {
                [
                    (0.0, palette::NEON_CYAN),
                    (0.55, palette::ICE_BLUE),
                    (0.70, palette::AMBER),
                    (0.85, palette::mix_color(palette::AMBER, palette::SOFT_RED, 0.65, 250)),
                    (1.0, palette::SOFT_RED),
                ]
            };

            let segs = ((frac * 24.0).ceil() as usize).clamp(4, 24);
            let mut mesh = Mesh::default();
            mesh.vertices.reserve((segs + 1) * 2);
            for i in 0..=segs {
                let u = i as f32 / segs as f32;
                let global_t = u * frac;
                let col = sample_gradient_stops(&stops, global_t);
                let top_c = palette::mix_color(col, palette::STARLIGHT, 0.16, 245);
                let bot_c = palette::mix_color(col, palette::BG_VOID, 0.18, 240);
                let x = fill_rect.left() + u * fill_rect.width();
                mesh.vertices.push(Vertex {
                    pos: pos2(x, fill_rect.top()),
                    uv: WHITE_UV,
                    color: top_c,
                });
                mesh.vertices.push(Vertex {
                    pos: pos2(x, fill_rect.bottom()),
                    uv: WHITE_UV,
                    color: bot_c,
                });
                if i < segs {
                    let idx = (i * 2) as u32;
                    mesh.add_triangle(idx, idx + 1, idx + 2);
                    mesh.add_triangle(idx + 2, idx + 1, idx + 3);
                }
            }
            p.add(Shape::mesh(mesh));

            // 顶部极细高光折射丝
            if fill_rect.width() > 8.0 {
                p.line_segment(
                    [
                        pos2(fill_rect.left() + 2.0, fill_rect.top() + 0.8),
                        pos2(fill_rect.right() - 2.0, fill_rect.top() + 0.8),
                    ],
                    Stroke::new(0.9_f32, palette::with_alpha(palette::STARLIGHT, 95)),
                );
            }

            // 4. 当前水位发光光珠（外脉冲光晕 + 语义光环 + 月白星核）
            let pulse = 0.55 + 0.45 * (elapsed * 2.8).sin().abs();
            let bead = pos2(fill_rect.right().clamp(r.left() + 4.0, r.right() - 3.0), r.center().y);
            p.circle_filled(bead, 8.2 + pulse * 1.6, palette::with_alpha(tip_col, (56.0 * pulse) as u8));
            p.circle_filled(bead, 4.8, palette::with_alpha(tip_col, 195));
            p.circle_filled(bead, 2.5, palette::STARLIGHT);
        }
    }

    // 3. 70% 琥珀警戒与 85% 柔红干预精细虚线警戒标
    let x70 = r.left() + r.width() * 0.70;
    let x85 = r.left() + r.width() * 0.85;
    paint_dashed_line(
        p,
        pos2(x70, r.top() - 3.0),
        pos2(x70, r.bottom() + 3.0),
        2.4,
        2.0,
        Stroke::new(1.2_f32, palette::with_alpha(palette::AMBER, 215)),
    );
    paint_dashed_line(
        p,
        pos2(x85, r.top() - 3.0),
        pos2(x85, r.bottom() + 3.0),
        2.4,
        2.0,
        Stroke::new(1.2_f32, palette::with_alpha(palette::SOFT_RED, 225)),
    );
    if show_threshold_labels {
        p.text(
            pos2(x70, alloc_r.top() + 5.0),
            Align2::CENTER_CENTER,
            "70%",
            FontId::proportional(9.0),
            palette::with_alpha(palette::AMBER, 205),
        );
        p.text(
            pos2(x85, alloc_r.top() + 5.0),
            Align2::CENTER_CENTER,
            "85%",
            FontId::proportional(9.0),
            palette::with_alpha(palette::SOFT_RED, 215),
        );
    }
}

fn sample_gradient_stops(stops: &[(f32, Color32)], t: f32) -> Color32 {
    let clamped = t.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if clamped <= t1 {
            let local = ((clamped - t0) / (t1 - t0).max(1e-4)).clamp(0.0, 1.0);
            return palette::mix_color(c0, c1, local, 255);
        }
    }
    stops.last().map(|s| s.1).unwrap_or(palette::NEON_CYAN)
}

fn huanqi_level_color(lvl: &str) -> Color32 {
    match lvl.to_ascii_lowercase().as_str() {
        "intervene" | "emergency" | "bad" | "error" | "critical" => palette::SOFT_RED,
        "warn" | "watch" | "hot" => palette::AMBER,
        "ok" | "clean" | "healthy" => palette::NEON_CYAN,
        _ => palette::ICE_BLUE,
    }
}

fn diagnose_kind_label(kind: &str) -> &'static str {
    match kind {
        "spin" => "绕圈 (spin)",
        "repeat" => "重复 (repeat)",
        "empty" => "空转 (empty)",
        "dup" => "重影 (dup)",
        _ => "候选段",
    }
}

fn diagnose_kind_color(kind: &str) -> Color32 {
    match kind {
        "spin" => palette::SOFT_RED,
        "repeat" => palette::AMBER,
        "empty" => palette::VIOLET,
        "dup" => palette::ICE_BLUE,
        _ => palette::AURORA_TEAL,
    }
}

fn organ_level_color(lvl: &str) -> Color32 {
    match lvl.to_ascii_lowercase().as_str() {
        "ok" | "healthy" => palette::NEON_CYAN,
        "warn" | "watch" => palette::AMBER,
        "bad" | "error" | "emergency" => palette::SOFT_RED,
        _ => palette::ICE_BLUE,
    }
}

fn organ_level_label(lvl: &str) -> &'static str {
    match lvl.to_ascii_lowercase().as_str() {
        "ok" | "healthy" => "正常",
        "warn" | "watch" => "告警",
        "emergency" => "紧急",
        "bad" | "error" => "异常",
        _ => "观测",
    }
}

fn extract_json_field_str(val: Option<&Value>, keys: &[&str]) -> Option<String> {
    let obj = val?.as_object()?;
    for &k in keys {
        if let Some(v) = obj.get(k) {
            match v {
                Value::String(s) if !s.trim().is_empty() => return Some(s.clone()),
                Value::Bool(b) => return Some(if *b { "开启" } else { "关闭" }.to_string()),
                Value::Number(n) => return Some(n.to_string()),
                _ => {}
            }
        }
    }
    None
}

fn extract_budget_str(val: Option<&Value>) -> Option<String> {
    let obj = val?.as_object()?;
    let used = obj
        .get("todayRuns")
        .or_else(|| obj.get("runsToday"))
        .or_else(|| obj.get("used"))
        .and_then(|x| x.as_u64());
    let limit = obj
        .get("dailyBudget")
        .or_else(|| obj.get("maxDailyRuns"))
        .or_else(|| obj.get("budget"))
        .or_else(|| obj.get("limit"))
        .and_then(|x| x.as_u64());
    match (used, limit) {
        (Some(u), Some(l)) => Some(format!("{u} / {l} 次")),
        (None, Some(l)) => Some(format!("上限 {l} 次/日")),
        (Some(u), None) => Some(format!("今日 {u} 次")),
        (None, None) => None,
    }
}

fn format_value_brief(v: &Value, max_chars: usize) -> String {
    let raw = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    truncate_chars(&raw, max_chars)
}

fn compute_vital_health(
    online: bool,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
) -> (f32, String, Color32) {
    if !online {
        return (0.0, "离线".to_string(), palette::SOFT_RED);
    }
    let mut score = 0.55_f32;
    if health
        .and_then(|h| h.kernel.as_ref())
        .map(|k| k.ready)
        .unwrap_or(false)
    {
        score += 0.15;
    }
    if health.and_then(|h| h.llm_usable).unwrap_or(false) {
        score += 0.10;
    }
    if let Some(st) = status {
        let mut errs = 0usize;
        let mut warns = 0usize;
        for l in st.layers.values() {
            match l.level.as_deref() {
                Some("error") => errs += 1,
                Some("warn") => warns += 1,
                _ => {}
            }
        }
        score += 0.20;
        score -= errs as f32 * 0.22 + warns as f32 * 0.08;
    }
    let clamped = score.clamp(0.15, 1.0);
    let col = if clamped >= 0.80 {
        palette::NEON_CYAN
    } else if clamped >= 0.55 {
        palette::AMBER
    } else {
        palette::SOFT_RED
    };
    (clamped, format!("{}%", (clamped * 100.0).round() as u32), col)
}

fn render_watermark_slot(
    ui: &mut Ui,
    title: &str,
    pct: Option<f64>,
    sub: Option<&str>,
    why: Option<&str>,
    fixed_color: Option<Color32>,
    elapsed: f32,
) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(11.5).color(palette::TEXT_MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(v) = pct {
                    let col = fixed_color.unwrap_or_else(|| watermark_color(v));
                    ui.label(
                        RichText::new(format!("{v:.1}%"))
                            .size(18.0)
                            .strong()
                            .color(col),
                    );
                } else {
                    ui.label(
                        RichText::new("无读数")
                            .size(14.0)
                            .strong()
                            .color(palette::TEXT_MUTED),
                    );
                }
            });
        });
        paint_aurora_watermark_ruler(ui, pct, fixed_color, elapsed, true);
        if let Some(s) = sub.filter(|x| !x.trim().is_empty()) {
            ui.label(RichText::new(s).size(10.5).color(palette::TEXT_SECONDARY));
        }
        if let Some(w) = why.filter(|x| !x.trim().is_empty()) {
            ui.label(RichText::new(w).size(10.5).color(palette::TEXT_MUTED));
        }
    });
}

fn render_host_matrix_card(
    ui: &mut Ui,
    host: &HarnessHostItem,
    loaded: bool,
    elapsed: f32,
) {
    let state = host.link_state();
    let (accent, state_text, pulsing, icon) = if !loaded {
        (palette::TEXT_MUTED, "待同步", false, IconKind::RefreshSync)
    } else {
        match state {
            HostLinkState::Connected => {
                (palette::NEON_CYAN, "控制通道在线", true, IconKind::Check)
            }
            HostLinkState::InstalledOnly => {
                (palette::AMBER, "本机已安装·未接入", false, IconKind::Warn)
            }
            HostLinkState::NotInstalled => {
                (palette::TEXT_MUTED, "未检测到", false, IconKind::Layers)
            }
        }
    };

    glass_card(ui, Some(accent), |ui| {
        ui.set_min_height(106.0);
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 26.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(
                    RichText::new(&host.name)
                        .size(13.5)
                        .strong()
                        .color(palette::STARLIGHT),
                );
                let sub = host
                    .vendor
                    .as_deref()
                    .map(|v| format!("{} · {}", host.id, v))
                    .unwrap_or_else(|| host.id.clone());
                ui.label(RichText::new(sub).size(10.5).color(palette::TEXT_MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_beacon(ui, state_text, accent, pulsing, elapsed);
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let ws_txt = if host.connected {
                format!("WS 连接 {} 路", host.connections.len().max(1))
            } else {
                "WS 未接入".to_string()
            };
            render_chip_badge(
                ui,
                &ws_txt,
                if host.connected {
                    palette::NEON_CYAN
                } else {
                    palette::TEXT_MUTED
                },
            );
            render_chip_badge(
                ui,
                if host.installed {
                    "本地已安装"
                } else {
                    "本地未检出"
                },
                if host.installed {
                    palette::AMBER
                } else {
                    palette::TEXT_MUTED
                },
            );
        });

        ui.add_space(4.0);
        let path_txt = if host.detected_paths.is_empty() {
            "脱敏探测路径: 无".to_string()
        } else {
            format!("探测路径: {}", host.detected_paths.join(" ; "))
        };
        ui.label(
            RichText::new(truncate_chars(&path_txt, 58))
                .size(10.5)
                .color(palette::TEXT_SECONDARY),
        );
    });
}

fn render_soul_layer_card(
    ui: &mut Ui,
    label: &str,
    icon: IconKind,
    base_col: Color32,
    layer: Option<&StatusLayer>,
    online: bool,
    elapsed: f32,
) {
    let (status_col, status_txt, pulsing) = if !online {
        (palette::TEXT_MUTED, "离线", false)
    } else {
        match layer.and_then(|l| l.level.as_deref()) {
            Some("error") => (palette::SOFT_RED, "异常", false),
            Some("warn") => (palette::AMBER, "告警", false),
            Some("ok") => (palette::NEON_CYAN, "健康", true),
            _ => (base_col, "待同步", false),
        }
    };

    glass_card(ui, Some(status_col), |ui| {
        ui.set_min_height(132.0);
        ui.horizontal(|ui| {
            render_inline_icon(ui, icon, 15.0, base_col, elapsed);
            ui.label(
                RichText::new(label)
                    .size(13.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_beacon(ui, status_txt, status_col, pulsing, elapsed);
            });
        });

        ui.add_space(6.0);
        if let Some(l) = layer {
            if let Some(ms) = l.ms {
                ui.label(
                    RichText::new(format!(
                        "{} · 采样 {}ms",
                        l.title.as_deref().unwrap_or("实时读数"),
                        ms
                    ))
                    .size(10.5)
                    .color(palette::TEXT_MUTED),
                );
            }
            ui.add_space(4.0);
            if l.items.is_empty() {
                ui.label(RichText::new("无读数").size(12.0).color(palette::TEXT_MUTED));
            } else {
                for it in l.items.iter().take(4) {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&it.label)
                                .size(11.5)
                                .color(palette::TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let val = it.display_value();
                            ui.label(
                                RichText::new(val)
                                    .size(11.5)
                                    .strong()
                                    .color(if it.na {
                                        palette::AMBER
                                    } else {
                                        palette::STARLIGHT
                                    }),
                            );
                        });
                    });
                }
            }
        } else {
            ui.add_space(10.0);
            ui.label(
                RichText::new("无读数 · 等待 /api/status 遥测")
                    .size(11.5)
                    .color(palette::TEXT_MUTED),
            );
        }
    });
}

fn watermark_color(pct: f64) -> Color32 {
    if pct >= 85.0 {
        palette::SOFT_RED
    } else if pct >= 70.0 {
        palette::AMBER
    } else {
        palette::NEON_CYAN
    }
}

// ════════════════════════════════════════════════════════════════════════════
// ② ECHO · 《墨》SQLite · HMM 记忆中枢 (`ECHO`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_echo_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    render_panel_header(
        ui,
        state.echo_sub_tab.icon(),
        "ECHO · 《墨》 · HMM 记忆中枢",
        "统一真索引检索、SQLite 主动记忆、动态推理链窗口、增量同步、15项体检与日记档案",
        state.echo_sub_tab.accent(),
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "同步当前页",
                state.echo_sub_tab.accent(),
                false,
                elapsed,
            )
            .clicked()
            {
                match state.echo_sub_tab {
                    EchoSubTab::Search => {
                        if !state.search_query.trim().is_empty() && !state.search_busy {
                            state.search_busy = true;
                            api.search_unified(
                                state.search_query.trim().to_string(),
                                state.search_mode,
                                state.echo_surface,
                                state.search_limit,
                                non_empty_opt(&state.hmm_session_id),
                            );
                        }
                    }
                    EchoSubTab::Ledger => {
                        state.ledger_loading = true;
                        api.fetch_ledger_stats();
                        api.fetch_ledger_list(
                            30,
                            state.ledger_filter_type.clone(),
                            non_empty_opt(&state.ledger_filter_query),
                        );
                    }
                    EchoSubTab::Hmm => api.fetch_hmm_state(None),
                    EchoSubTab::IndexSync => {
                        api.fetch_echo_authority();
                        api.fetch_echo_live();
                        api.fetch_index_status();
                    }
                    EchoSubTab::Doctor => {
                        state.doctor_busy = true;
                        state.sentinel_busy = true;
                        api.fetch_echo_doctor(false);
                        api.fetch_echo_sentinel(false);
                    }
                    EchoSubTab::Diary => {
                        state.diary_loading = true;
                        api.fetch_diary_list();
                    }
                }
            }
        },
    );
    ui.add_space(8.0);

    // 6 态暗玻璃分段切换胶囊（宽屏单行舒展、窄屏优雅折行）
    render_segmented_glass_bar_wrapped(ui, state.echo_sub_tab.accent(), |ui| {
        for tab in EchoSubTab::ALL {
            let active = state.echo_sub_tab == tab;
            if nav_pill_button(ui, tab.icon(), tab.label_zh(), active, tab.accent(), elapsed)
                .clicked()
            {
                state.echo_sub_tab = tab;
                match tab {
                    EchoSubTab::Search => {}
                    EchoSubTab::Ledger => {
                        api.fetch_ledger_stats();
                        api.fetch_ledger_list(
                            30,
                            state.ledger_filter_type.clone(),
                            non_empty_opt(&state.ledger_filter_query),
                        );
                    }
                    EchoSubTab::Hmm => {
                        api.fetch_hmm_state(None);
                    }
                    EchoSubTab::IndexSync => {
                        api.fetch_echo_authority();
                        api.fetch_echo_live();
                        api.fetch_index_status();
                    }
                    EchoSubTab::Doctor => {
                        api.fetch_echo_doctor(false);
                        api.fetch_echo_sentinel(false);
                    }
                    EchoSubTab::Diary => {
                        api.fetch_diary_list();
                    }
                }
            }
        }
    });
    ui.add_space(10.0);

    match state.echo_sub_tab {
        EchoSubTab::Search => render_echo_search_subtab(ui, api, state, elapsed),
        EchoSubTab::Ledger => render_echo_ledger_subtab(ui, api, state, elapsed),
        EchoSubTab::Hmm => render_echo_hmm_subtab(ui, api, state, elapsed),
        EchoSubTab::IndexSync => render_echo_index_sync_subtab(ui, api, state, elapsed),
        EchoSubTab::Doctor => render_echo_doctor_subtab(ui, api, state, elapsed),
        EchoSubTab::Diary => render_echo_diary_subtab(ui, api, state, elapsed),
    }
}

// ── 子页 A：真 ECHO 检索引擎 ─────────────────────────────────────────────────

fn render_echo_search_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    // 顶部 4 路引擎切换 + 搜索栏暗玻璃卡片
    glass_card(ui, Some(palette::ICE_BLUE), |ui| {
        // 1. 4 路检索引擎切换胶囊
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for mode in SearchMode::ALL {
                let active = state.search_mode == mode;
                let accent = match mode {
                    SearchMode::EchoFts => palette::ICE_BLUE,
                    SearchMode::EchoGraph => palette::VIOLET,
                    SearchMode::SessionFrames => palette::AURORA_TEAL,
                    SearchMode::RustKernel => palette::NEON_CYAN,
                };
                if filter_chip(
                    ui,
                    &format!("{} · {}", mode.label_zh(), mode.tag()),
                    None,
                    active,
                    accent,
                    elapsed,
                )
                .clicked()
                {
                    state.search_mode = mode;
                }
            }
        });

        ui.add_space(8.0);

        // 2. 深空搜索输入栏 + 立即检索胶囊按钮
        let mut trigger_search = false;
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 122.0).max(200.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.search_query)
                    .hint_text("输入记忆关键词（支持中文词句、门牌特征、代码标识，按 Enter 立即检索）…")
                    .desired_width(input_w)
                    .margin(Margin::symmetric(12, 8)),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                trigger_search = true;
            }
            if action_pill_button(
                ui,
                Some(IconKind::SearchEcho),
                if state.search_busy {
                    "检索中…"
                } else {
                    "立即检索"
                },
                palette::ICE_BLUE,
                true,
                elapsed,
            )
            .clicked()
                && !state.search_busy
            {
                trigger_search = true;
            }
        });

        if trigger_search && !state.search_query.trim().is_empty() && !state.search_busy {
            state.search_busy = true;
            state.search_error = None;
            let hmm_sess = if state.search_mode == SearchMode::EchoGraph {
                non_empty_opt(&state.hmm_session_id)
            } else {
                None
            };
            api.search_unified(
                state.search_query.trim().to_string(),
                state.search_mode,
                state.echo_surface,
                state.search_limit,
                hmm_sess,
            );
        }

        ui.add_space(8.0);

        // 3. Surface 筛选（仅 EchoFts）+ 实时耗时/元数据遥测行
        ui.horizontal_wrapped(|ui| {
            if state.search_mode == SearchMode::EchoFts {
                ui.label(RichText::new("检索面:").size(11.5).color(palette::TEXT_MUTED));
                for sf in EchoSurface::ALL {
                    let act = state.echo_surface == sf;
                    if filter_chip(ui, sf.label_zh(), None, act, palette::AURORA_TEAL, elapsed)
                        .clicked()
                    {
                        state.echo_surface = sf;
                    }
                }
                ui.add_space(6.0);
            }

            if state.search_busy {
                status_beacon(ui, "正在执行真库检索", palette::ICE_BLUE, true, elapsed);
            }
            render_echo_search_meta_badges(ui, state);
        });
    });

    if let Some(err) = &state.search_error {
        ui.add_space(8.0);
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("检索失败: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
    }

    ui.add_space(10.0);

    // 主体区：打开了一手原文抽屉时分左右双栏，否则全宽展示检索流
    let has_open_drawer = state.open_busy
        || state.open_result.is_some()
        || state.open_error.is_some()
        || state.open_ptr.is_some();

    let mut ptr_to_open: Option<String> = None;
    let mut close_open_drawer = false;

    if has_open_drawer {
        let total_w = ui.available_width();
        let left_w = (total_w * 0.58).max(320.0);
        let right_w = (total_w - left_w - 12.0).max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(left_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_search_results_list(ui, state, elapsed, &mut ptr_to_open);
            });
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(vec2(right_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_echo_open_drawer(
                    ui,
                    state,
                    elapsed,
                    &mut ptr_to_open,
                    &mut close_open_drawer,
                );
            });
        });
    } else {
        render_search_results_list(ui, state, elapsed, &mut ptr_to_open);
    }

    if close_open_drawer {
        state.open_ptr = None;
        state.open_result = None;
        state.open_error = None;
        state.open_busy = false;
    }
    if let Some(ptr) = ptr_to_open {
        state.open_busy = true;
        state.open_ptr = Some(ptr.clone());
        state.open_error = None;
        api.open_echo_ptr(ptr);
    }
}

fn render_echo_search_meta_badges(ui: &mut Ui, state: &PanelsState) {
    match state.search_mode {
        SearchMode::EchoFts => {
            if let Some(res) = &state.echo_search_result {
                let eng = res.engine.as_deref().unwrap_or("echo-fts");
                render_chip_badge(ui, &format!("引擎 {eng}"), palette::NEON_CYAN);
                if let Some(ms) = res.ms {
                    render_chip_badge(ui, &format!("服务端 {ms}ms"), palette::ICE_BLUE);
                }
                if let Some(cm) = state.search_client_ms {
                    render_chip_badge(ui, &format!("端到端 {cm}ms"), palette::VIOLET);
                }
                if res.worker_offloaded == Some(true) {
                    render_chip_badge(ui, "Worker 卸载", palette::AURORA_TEAL);
                }
                if let Some(sp) = res.scan_path.as_deref() {
                    render_chip_badge(ui, sp, palette::TEXT_SECONDARY);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.results.len()),
                    palette::STARLIGHT,
                );
            }
        }
        SearchMode::EchoGraph => {
            if let Some(res) = &state.echo_graph_result {
                render_chip_badge(ui, "引擎 echo-graph", palette::VIOLET);
                let graph_lbl = if res.graph_ready {
                    format!("图节点 {}", res.graph_nodes)
                } else {
                    "图索引未就绪".to_string()
                };
                render_chip_badge(
                    ui,
                    &graph_lbl,
                    if res.graph_ready {
                        palette::NEON_CYAN
                    } else {
                        palette::AMBER
                    },
                );
                if let Some(ms) = res.ms {
                    render_chip_badge(ui, &format!("图检索 {ms}ms"), palette::ICE_BLUE);
                }
                if let Some(active) = res.hmm_active_nodes.filter(|&n| n > 0) {
                    render_chip_badge(ui, &format!("叠加 HMM {active} 节点"), palette::ROSE_GOLD);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.results.len()),
                    palette::STARLIGHT,
                );
            }
        }
        SearchMode::SessionFrames | SearchMode::RustKernel => {
            if let Some(res) = &state.search_result {
                let eng = res.engine.as_deref().unwrap_or("legacy");
                render_chip_badge(ui, &format!("引擎 {eng}"), palette::NEON_CYAN);
                if let Some(ms) = res.took_ms {
                    render_chip_badge(ui, &format!("耗时 {ms}ms"), palette::ICE_BLUE);
                }
                if let Some(cm) = state.search_client_ms {
                    render_chip_badge(ui, &format!("端到端 {cm}ms"), palette::VIOLET);
                }
                render_chip_badge(
                    ui,
                    &format!("命中 {} 条", res.hits.len()),
                    palette::STARLIGHT,
                );
            }
        }
    }
}

fn render_search_results_list(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    ptr_to_open: &mut Option<String>,
) {
    ScrollArea::vertical()
        .id_salt("echo_search_results_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| match state.search_mode {
            SearchMode::EchoFts => {
                if let Some(res) = &state.echo_search_result {
                    if !res.ok {
                        glass_card(ui, Some(palette::AMBER), |ui| {
                            ui.horizontal(|ui| {
                                render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                                ui.label(
                                    RichText::new(
                                        res.error
                                            .as_deref()
                                            .unwrap_or("ECHO 真索引返回降级状态"),
                                    )
                                    .strong()
                                    .color(palette::AMBER),
                                );
                            });
                            if let Some(hint) = res.hint.as_deref() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(hint)
                                        .size(11.5)
                                        .color(palette::TEXT_SECONDARY),
                                );
                            }
                        });
                        return;
                    }
                    if res.results.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::SearchEcho,
                            "未检索到匹配的 ECHO 词句或摘要，可尝试换词或切换「ECHO 图记忆联想」。",
                            palette::ICE_BLUE,
                            elapsed,
                        );
                        return;
                    }
                    let q = res
                        .query
                        .as_deref()
                        .unwrap_or(state.search_query.trim());
                    for (idx, item) in res.results.iter().enumerate() {
                        let surface = item.surface.as_deref().unwrap_or("words");
                        let badge_col = if surface == "summaries" {
                            palette::VIOLET
                        } else {
                            palette::ICE_BLUE
                        };
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == item.ptr.as_deref();
                        let bar_col = if is_opened { palette::NEON_CYAN } else { badge_col };
                        render_semantic_accent_card(ui, bar_col, is_opened, |ui| {
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), palette::TEXT_SECONDARY);
                                render_chip_badge(ui, surface, badge_col);
                                if let Some(role) = item.role.as_deref() {
                                    render_chip_badge(ui, role, palette::AURORA_TEAL);
                                }
                                if let Some(ptr) = item.ptr.as_deref() {
                                    ui.label(
                                        RichText::new(ptr)
                                            .monospace()
                                            .size(11.5)
                                            .color(palette::NEON_CYAN),
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some(ptr) = item.ptr.as_deref() {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            "展开一手原文",
                                            palette::ICE_BLUE,
                                            is_opened,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            *ptr_to_open = Some(ptr.to_string());
                                        }
                                    }
                                    if let Some(score) = item.score {
                                        render_chip_badge(
                                            ui,
                                            &format!("分值 {score:.2}"),
                                            palette::TEXT_MUTED,
                                        );
                                    }
                                });
                            });
                            if let Some(t) = item.t.as_deref() {
                                ui.label(
                                    RichText::new(format!(
                                        "时间 {} · 会话 {}",
                                        t,
                                        item.session.as_deref().unwrap_or("—")
                                    ))
                                    .size(10.5)
                                    .color(palette::TEXT_MUTED),
                                );
                            }
                            ui.add_space(4.0);
                            let raw = item.snippet.as_deref().unwrap_or("(无文本片段)");
                            ui.label(build_highlighted_job(raw, q));
                        });
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::SearchEcho,
                        "当前已选中「ECHO 词/摘要真索引」(GET /api/echo/search)，输入关键词按 Enter 即可直接检索 meta.sqlite 真派生索引，并一键回取一手原文。",
                        palette::ICE_BLUE,
                        elapsed,
                    );
                }
            }
            SearchMode::EchoGraph => {
                if let Some(res) = &state.echo_graph_result {
                    if !res.ok {
                        glass_card(ui, Some(palette::AMBER), |ui| {
                            ui.horizontal(|ui| {
                                render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                                ui.label(
                                    RichText::new(
                                        res.error
                                            .as_deref()
                                            .unwrap_or("ECHO 图记忆库暂未就绪"),
                                    )
                                    .color(palette::AMBER),
                                );
                            });
                        });
                        return;
                    }
                    if res.results.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Sparkles,
                            "图记忆库未联想出匹配节点，可换用更具体的实体词或检查 echo-graph.db 状态。",
                            palette::VIOLET,
                            elapsed,
                        );
                        return;
                    }
                    let q = res
                        .query
                        .as_deref()
                        .unwrap_or(state.search_query.trim());
                    for (idx, item) in res.results.iter().enumerate() {
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == item.ptr.as_deref();
                        let bar_col = if is_opened {
                            palette::NEON_CYAN
                        } else if item.ephemeral_weight.is_some_and(|w| w > 0.0) {
                            palette::ROSE_GOLD
                        } else if item.from_seed == Some(true) {
                            palette::ICE_BLUE
                        } else {
                            palette::VIOLET
                        };
                        render_semantic_accent_card(ui, bar_col, is_opened, |ui| {
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), palette::TEXT_SECONDARY);
                                render_chip_badge(ui, "graph", palette::VIOLET);
                                render_chip_badge(ui, &item.node_id, palette::ICE_BLUE);
                                if let Some(ew) = item.ephemeral_weight.filter(|&w| w > 0.0) {
                                    render_chip_badge(
                                        ui,
                                        &format!("HMM +{ew:.2}"),
                                        palette::ROSE_GOLD,
                                    );
                                }
                                if let Some(ptr) = item.ptr.as_deref() {
                                    ui.label(
                                        RichText::new(ptr)
                                            .monospace()
                                            .size(11.0)
                                            .color(palette::NEON_CYAN),
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if let Some(ptr) = item.ptr.as_deref() {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            "展开一手原文",
                                            palette::VIOLET,
                                            is_opened,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            *ptr_to_open = Some(ptr.to_string());
                                        }
                                    }
                                    if let Some(score) = item.score {
                                        render_chip_badge(
                                            ui,
                                            &format!("图分 {score:.3}"),
                                            palette::AURORA_TEAL,
                                        );
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            let meta_line = format!(
                                "来源 {} · 边 {} · 采纳 {}",
                                if item.from_seed == Some(true) {
                                    "种子命中"
                                } else {
                                    "图边扩散"
                                },
                                item.edge_kind.as_deref().unwrap_or("—"),
                                item.calls.unwrap_or(0)
                            );
                            ui.label(
                                RichText::new(meta_line)
                                    .size(10.5)
                                    .color(palette::TEXT_MUTED),
                            );
                            ui.add_space(4.0);
                            let raw = item
                                .snippet
                                .as_deref()
                                .unwrap_or("(图节点无内联摘要，请点击展开一手原文)");
                            ui.label(build_highlighted_job(raw, q));
                        });
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Sparkles,
                        "「ECHO 图记忆联想」(GET /api/echo/graph) 基于 echo-graph.db 实体关系扩散，并自动叠加当前 HMM 会话临时权重。",
                        palette::VIOLET,
                        elapsed,
                    );
                }
            }
            SearchMode::SessionFrames | SearchMode::RustKernel => {
                if let Some(res) = &state.search_result {
                    if res.hits.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::SearchEcho,
                            "当前引擎未命中会话帧，建议切换「ECHO 词/摘要真索引」。",
                            palette::AURORA_TEAL,
                            elapsed,
                        );
                        return;
                    }
                    let q = res
                        .query
                        .as_deref()
                        .unwrap_or(state.search_query.trim());
                    for (idx, hit) in res.hits.iter().enumerate() {
                        let (tag, bar_col) = if state.search_mode == SearchMode::RustKernel {
                            ("rust-2gram", palette::NEON_CYAN)
                        } else {
                            ("frame", palette::AURORA_TEAL)
                        };
                        let is_opened = state.open_ptr.as_deref().is_some()
                            && state.open_ptr.as_deref() == hit.ptr.as_deref();
                        render_semantic_accent_card(
                            ui,
                            if is_opened { palette::NEON_CYAN } else { bar_col },
                            is_opened,
                            |ui| {
                                ui.horizontal(|ui| {
                                    render_chip_badge(ui, &format!("#{}", idx + 1), palette::TEXT_SECONDARY);
                                    render_chip_badge(ui, tag, bar_col);
                                    if let Some(sid) = &hit.session_id {
                                        ui.label(
                                            RichText::new(format!("会话 {sid}"))
                                                .monospace()
                                                .size(11.0)
                                                .color(palette::NEON_CYAN),
                                        );
                                    }
                                    if let Some(ptr) = &hit.ptr {
                                        ui.label(
                                            RichText::new(ptr)
                                                .monospace()
                                                .size(11.0)
                                                .color(palette::VIOLET),
                                        );
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(ptr) = hit.ptr.as_deref() {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Layers),
                                                "展开一手原文",
                                                bar_col,
                                                is_opened,
                                                elapsed,
                                            )
                                            .clicked()
                                            {
                                                *ptr_to_open = Some(ptr.to_string());
                                            }
                                        }
                                    });
                                });
                                ui.add_space(4.0);
                                let raw = hit.snippet.as_deref().unwrap_or("(无片段文本)");
                                ui.label(build_highlighted_job(raw, q));
                            },
                        );
                        ui.add_space(8.0);
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::SearchEcho,
                        "可输入关键词直连会话帧库 (/api/search) 或 Rust 2-gram 内核高速检索。",
                        palette::AURORA_TEAL,
                        elapsed,
                    );
                }
            }
        });
}

fn render_echo_open_drawer(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    ptr_to_open: &mut Option<String>,
    close_clicked: &mut bool,
) {
    glass_card(ui, Some(palette::NEON_CYAN), |ui| {
        ui.horizontal(|ui| {
            render_inline_icon(ui, IconKind::Layers, 15.0, palette::NEON_CYAN, elapsed);
            ui.label(
                RichText::new("一手原文与上下文")
                    .size(14.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    palette::TEXT_SECONDARY,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    *close_clicked = true;
                }
            });
        });

        if let Some(ptr) = state.open_ptr.as_deref() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(ptr)
                    .monospace()
                    .size(11.5)
                    .color(palette::ICE_BLUE),
            );
        }
        ui.add_space(6.0);

        if state.open_busy {
            status_beacon(ui, "正在回取一手原文…", palette::ICE_BLUE, true, elapsed);
            return;
        }
        if let Some(err) = state.open_error.as_deref() {
            ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
            return;
        }
        let Some(open) = &state.open_result else {
            return;
        };
        if !open.ok {
            ui.label(
                RichText::new(open.error.as_deref().unwrap_or("门牌回取未命中"))
                    .size(12.0)
                    .color(palette::AMBER),
            );
            return;
        }

        ScrollArea::vertical()
            .id_salt("echo_open_drawer_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if let Some(ctx) = &open.context {
                    if !ctx.before.is_empty() {
                        ui.label(
                            RichText::new("前文邻居脉络")
                                .size(11.0)
                                .strong()
                                .color(palette::TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        for n in &ctx.before {
                            render_neighbor_row(ui, n, palette::TEXT_SECONDARY, ptr_to_open, elapsed);
                        }
                        ui.add_space(8.0);
                    }
                }

                // 当前锚点一手正文卡片
                Frame::NONE
                    .fill(palette::mix_color(palette::BG_INPUT, palette::NEON_CYAN, 0.08, 228))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 130)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                open.kind.as_deref().unwrap_or("word"),
                                palette::NEON_CYAN,
                            );
                            if let Some(w) = &open.word {
                                if let Some(role) = w.role.as_deref() {
                                    render_chip_badge(ui, role, palette::ICE_BLUE);
                                }
                                if let Some(t) = w.t.as_deref() {
                                    ui.label(RichText::new(t).size(10.5).color(palette::TEXT_MUTED));
                                }
                            } else if let Some(s) = &open.summary {
                                if let Some(cid) = s.cmp_id.as_deref() {
                                    render_chip_badge(ui, cid, palette::VIOLET);
                                }
                                if let Some(t) = s.t.as_deref() {
                                    ui.label(RichText::new(t).size(10.5).color(palette::TEXT_MUTED));
                                }
                            }
                        });
                        ui.add_space(6.0);
                        let body = open
                            .word
                            .as_ref()
                            .map(|w| w.text.as_str())
                            .or_else(|| open.summary.as_ref().map(|s| s.summary.as_str()))
                            .unwrap_or("(无正文内容)");
                        ui.label(
                            RichText::new(body)
                                .size(13.0)
                                .color(palette::STARLIGHT),
                        );
                    });

                if let Some(ctx) = &open.context {
                    if !ctx.after.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("后文邻居脉络")
                                .size(11.0)
                                .strong()
                                .color(palette::TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                        for n in &ctx.after {
                            render_neighbor_row(ui, n, palette::TEXT_SECONDARY, ptr_to_open, elapsed);
                        }
                    }
                }
            });
    });
}

fn render_neighbor_row(
    ui: &mut Ui,
    item: &EchoNeighborItem,
    col: Color32,
    ptr_to_open: &mut Option<String>,
    elapsed: f32,
) {
    Frame::NONE
        .fill(palette::with_alpha(palette::BG_INPUT, 185))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(role) = item.role.as_deref() {
                    render_chip_badge(ui, role, palette::ICE_BLUE);
                }
                if let Some(seq) = item.seq {
                    ui.label(
                        RichText::new(format!("#{seq}"))
                            .monospace()
                            .size(10.5)
                            .color(palette::TEXT_MUTED),
                    );
                }
                if let Some(ptr) = item.ptr.as_deref() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "打开",
                            palette::ICE_BLUE,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            *ptr_to_open = Some(ptr.to_string());
                        }
                    });
                }
            });
            if let Some(snip) = item.snippet.as_deref() {
                ui.label(RichText::new(snip).size(11.5).color(col));
            }
        });
    ui.add_space(4.0);
}

// ── 子页 B：《墨》SQLite 主动记忆 ────────────────────────────────────────────

fn render_echo_ledger_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let total_count = state
        .ledger_stats
        .as_ref()
        .map(|s| s.total)
        .unwrap_or(state.ledger_total);
    let live_count = state.ledger_stats.as_ref().map(|s| s.live_count).unwrap_or(0);
    let imported_count = state
        .ledger_stats
        .as_ref()
        .map(|s| s.imported_count)
        .unwrap_or(0);
    let readonly = state
        .ledger_stats
        .as_ref()
        .map(|s| s.readonly)
        .unwrap_or(state.ledger_readonly);

    // 顶部《墨》权威真源状态卡 + 8 类胶囊筛选
    glass_card(ui, Some(palette::AURORA_TEAL), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_icon_disc(ui, IconKind::InkLedger, palette::AURORA_TEAL, 30.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    render_chip_badge(ui, "SQLite · mo_ledger 权威真源", palette::AURORA_TEAL);
                    render_chip_badge(ui, &format!("{total_count} 条"), palette::STARLIGHT);
                    render_chip_badge(ui, &format!("本机实时 {live_count}"), palette::NEON_CYAN);
                    render_chip_badge(ui, &format!("历史导入 {imported_count}"), palette::ICE_BLUE);
                    if readonly {
                        render_chip_badge(ui, "只读守护", palette::AMBER);
                    }
                });
                let span_txt = match state.ledger_stats.as_ref() {
                    Some(st) => format!(
                        "时间跨度 {} 至 {} · 导入批次 {}",
                        st.first.as_deref().unwrap_or("—"),
                        st.last.as_deref().unwrap_or("—"),
                        st.batches
                    ),
                    None => "等待 GET /api/ledger/stats 同步…".to_string(),
                };
                ui.label(RichText::new(span_txt).size(11.0).color(palette::TEXT_MUTED));
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新账本",
                    palette::ICE_BLUE,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.ledger_loading = true;
                    api.fetch_ledger_stats();
                    api.fetch_ledger_list(
                        30,
                        state.ledger_filter_type.clone(),
                        non_empty_opt(&state.ledger_filter_query),
                    );
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::InkLedger),
                    if state.ledger_form_open {
                        "收起写入表单"
                    } else {
                        "记入《墨》"
                    },
                    palette::AURORA_TEAL,
                    !state.ledger_form_open,
                    elapsed,
                )
                .clicked()
                {
                    state.ledger_form_open = !state.ledger_form_open;
                }
            });
        });

        ui.add_space(10.0);

        // 8 类分类胶囊计数筛选行
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 6.0;

            let all_active = state.ledger_filter_type.is_none();
            if filter_chip(
                ui,
                "全部类型",
                Some(total_count),
                all_active,
                palette::STARLIGHT,
                elapsed,
            )
            .clicked()
            {
                state.ledger_filter_type = None;
                state.ledger_loading = true;
                api.fetch_ledger_list(30, None, non_empty_opt(&state.ledger_filter_query));
            }

            for (ty, zh, col) in LEDGER_TYPES {
                let cnt = state
                    .ledger_stats
                    .as_ref()
                    .and_then(|s| s.by_type.get(ty).copied());
                let act = state.ledger_filter_type.as_deref() == Some(ty);
                if filter_chip(ui, &format!("{ty} {zh}"), cnt, act, col, elapsed).clicked() {
                    state.ledger_filter_type = Some(ty.to_string());
                    state.ledger_loading = true;
                    api.fetch_ledger_list(
                        30,
                        Some(ty.to_string()),
                        non_empty_opt(&state.ledger_filter_query),
                    );
                }
            }
        });
    });

    // 受控写入内联折叠暗玻璃表单
    if state.ledger_form_open {
        ui.add_space(8.0);
        render_ledger_append_form(ui, api, state, elapsed);
    }

    if let Some(err) = state.ledger_error.as_deref() {
        ui.add_space(8.0);
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("《墨》账本读取失败: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
    }

    ui.add_space(10.0);

    // 主体区：点击门牌溯源后左右分栏展示双向溯源抽屉
    let has_trace = state.ledger_trace_busy
        || state.ledger_trace_result.is_some()
        || state.ledger_trace_error.is_some();
    let mut trace_row_click: Option<i64> = None;
    let mut close_trace = false;

    if has_trace {
        let total_w = ui.available_width();
        let left_w = (total_w * 0.58).max(320.0);
        let right_w = (total_w - left_w - 12.0).max(260.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(left_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_ledger_items_list(ui, state, elapsed, &mut trace_row_click);
            });
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(vec2(right_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                render_ledger_trace_drawer(ui, state, elapsed, &mut close_trace);
            });
        });
    } else {
        render_ledger_items_list(ui, state, elapsed, &mut trace_row_click);
    }

    if close_trace {
        state.ledger_trace_busy = false;
        state.ledger_trace_row_id = None;
        state.ledger_trace_result = None;
        state.ledger_trace_error = None;
    }
    if let Some(row_id) = trace_row_click {
        state.ledger_trace_busy = true;
        state.ledger_trace_row_id = Some(row_id);
        state.ledger_trace_error = None;
        api.trace_ledger(row_id);
    }
}

fn render_ledger_append_form(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    glass_card(ui, Some(palette::VIOLET), |ui| {
        render_section_title(
            ui,
            IconKind::InkLedger,
            "受控写入《墨》SQLite (POST /api/ledger/append · 闸门强校验)",
            palette::VIOLET,
            elapsed,
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("记录类型:").size(11.5).color(palette::TEXT_MUTED));
            for (ty, zh, col) in LEDGER_TYPES {
                let act = state.ledger_new_type == ty;
                if filter_chip(ui, &format!("{ty} {zh}"), None, act, col, elapsed).clicked() {
                    state.ledger_new_type = ty.to_string();
                }
            }
        });
        ui.add_space(8.0);

        ui.add(
            egui::TextEdit::multiline(&mut state.ledger_new_text)
                .hint_text("输入要铭刻进 SQLite mo_ledger 的事实、收获、搁置或判断正文…")
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8)),
        );
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            cols[0].add(
                egui::TextEdit::singleline(&mut state.ledger_new_ref)
                    .hint_text("可选 ref 门牌（如 墨:1 / log:<sid>#seq=12 / echo:<id>）")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 6)),
            );
            cols[1].add(
                egui::TextEdit::singleline(&mut state.ledger_new_feel)
                    .hint_text("可选 feel 感受注记（可留空）")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 6)),
            );
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let can_submit = !state.ledger_appending && !state.ledger_new_text.trim().is_empty();
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.ledger_appending {
                    "提交中…"
                } else {
                    "提交写入"
                },
                palette::NEON_CYAN,
                can_submit,
                elapsed,
            )
            .clicked()
                && can_submit
            {
                state.ledger_appending = true;
                state.ledger_append_error = None;
                state.ledger_last_append = None;
                api.append_ledger(LedgerAppendRequest {
                    r#type: state.ledger_new_type.clone(),
                    text: state.ledger_new_text.trim().to_string(),
                    r#ref: non_empty_opt(&state.ledger_new_ref),
                    feel: non_empty_opt(&state.ledger_new_feel),
                    session_id: None,
                    by_user: state.ledger_new_by_user,
                    allow_promise: state.ledger_new_allow_promise,
                });
            }

            if state.ledger_new_type == "promise" {
                render_chip_badge(
                    ui,
                    "promise 受双闸门保护 (PROMISE_HUMAN_REQUIRED)",
                    palette::ROSE_GOLD,
                );
            } else {
                ui.label(
                    RichText::new("门牌 ref 传入时将经过服务端格式强校验，非法格式将诚实返回 INVALID_REF")
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                );
            }
        });

        // 诚实回显最近一次写入结果或闸门拒绝码
        if let Some(resp) = &state.ledger_last_append {
            ui.add_space(8.0);
            if resp.ok {
                let rid = resp
                    .effective_row_id()
                    .map(|id| format!("#{id}"))
                    .unwrap_or_else(|| "成功".to_string());
                Frame::NONE
                    .fill(palette::mix_color(palette::BG_INPUT, palette::NEON_CYAN, 0.14, 220))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 150)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            render_inline_icon(ui, IconKind::Check, 14.0, palette::NEON_CYAN, elapsed);
                            ui.label(
                                RichText::new(format!(
                                    "已写入 SQLite mo_ledger (rowId {rid})，列表与统计已同步刷新"
                                ))
                                .size(12.0)
                                .color(palette::NEON_CYAN),
                            );
                        });
                    });
            } else {
                let code = resp
                    .code
                    .as_deref()
                    .or(resp.sqlite_code.as_deref())
                    .unwrap_or("REJECTED");
                let msg = resp.error.as_deref().unwrap_or("写入已被账本闸门拒绝");
                Frame::NONE
                    .fill(palette::mix_color(palette::BG_INPUT, palette::AMBER, 0.14, 225))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::AMBER, 165)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_inline_icon(ui, IconKind::Warn, 14.0, palette::AMBER, elapsed);
                            render_chip_badge(ui, code, palette::SOFT_RED);
                            ui.label(RichText::new(msg).size(12.0).color(palette::AMBER));
                        });
                    });
            }
        } else if let Some(err) = state.ledger_append_error.as_deref() {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
        }
    });
}

fn render_ledger_items_list(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    trace_row_click: &mut Option<i64>,
) {
    ScrollArea::vertical()
        .id_salt("ledger_items_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            if state.ledger_items.is_empty() {
                render_empty_glass_notice(
                    ui,
                    IconKind::InkLedger,
                    if state.ledger_loading {
                        "正在从 SQLite mo_ledger 拉取《墨》记忆流…"
                    } else {
                        "当前筛选条件下暂无《墨》记录，可点击上方「刷新账本」或切换分类筛选。"
                    },
                    palette::AURORA_TEAL,
                    elapsed,
                );
                return;
            }

            for item in &state.ledger_items {
                let ty_col = ledger_type_color(&item.r#type);
                let is_traced = state.ledger_trace_row_id == Some(item.row_id);
                render_semantic_accent_card(ui, ty_col, is_traced, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("墨:{}", item.row_id), palette::STARLIGHT);
                        let zh = item
                            .label
                            .as_deref()
                            .unwrap_or_else(|| ledger_type_label(&item.r#type));
                        render_chip_badge(ui, &format!("{} {}", item.r#type, zh), ty_col);
                        render_chip_badge(
                            ui,
                            item.source_label(),
                            if item.imported {
                                palette::ICE_BLUE
                            } else {
                                palette::NEON_CYAN
                            },
                        );
                        if let Some(t) = item.t.as_deref() {
                            ui.label(RichText::new(t).size(10.5).color(palette::TEXT_MUTED));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if item.r#ref.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::SearchEcho),
                                    "门牌溯源",
                                    ty_col,
                                    is_traced,
                                    elapsed,
                                )
                                .clicked()
                                {
                                    *trace_row_click = Some(item.row_id);
                                }
                            }
                        });
                    });

                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(&item.text)
                            .size(13.0)
                            .color(palette::TEXT_PRIMARY),
                    );

                    if item.r#ref.is_some() || item.feel.is_some() {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if let Some(rf) = item.r#ref.as_deref().filter(|s| !s.is_empty()) {
                                ui.label(
                                    RichText::new(format!("门牌 {rf}"))
                                        .monospace()
                                        .size(11.0)
                                        .color(palette::ICE_BLUE),
                                );
                            }
                            if let Some(feel) = item.feel.as_deref().filter(|s| !s.is_empty()) {
                                ui.label(
                                    RichText::new(format!("感受: {feel}"))
                                        .size(11.0)
                                        .color(palette::ROSE_GOLD),
                                );
                            }
                        });
                    }
                });
                ui.add_space(7.0);
            }
        });
}

fn render_ledger_trace_drawer(
    ui: &mut Ui,
    state: &PanelsState,
    elapsed: f32,
    close_clicked: &mut bool,
) {
    glass_card(ui, Some(palette::AURORA_TEAL), |ui| {
        ui.horizontal(|ui| {
            render_inline_icon(ui, IconKind::SearchEcho, 15.0, palette::AURORA_TEAL, elapsed);
            ui.label(
                RichText::new("双向门牌溯源详情")
                    .size(14.0)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "",
                    palette::TEXT_SECONDARY,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    *close_clicked = true;
                }
            });
        });
        ui.add_space(6.0);

        if state.ledger_trace_busy {
            status_beacon(ui, "正在执行门牌双向溯源…", palette::AURORA_TEAL, true, elapsed);
            return;
        }
        if let Some(err) = state.ledger_trace_error.as_deref() {
            ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
            return;
        }
        let Some(tr) = &state.ledger_trace_result else {
            return;
        };

        ScrollArea::vertical()
            .id_salt("ledger_trace_scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(rid) = state.ledger_trace_row_id {
                        render_chip_badge(ui, &format!("来源 墨:{rid}"), palette::STARLIGHT);
                    }
                    render_chip_badge(
                        ui,
                        if tr.traced { "溯源命中" } else { "未直接回取" },
                        if tr.traced {
                            palette::NEON_CYAN
                        } else {
                            palette::AMBER
                        },
                    );
                    if let Some(tk) = tr.target_kind.as_deref() {
                        render_chip_badge(ui, tk, palette::VIOLET);
                    }
                    if let Some(ec) = tr.error_code.as_deref() {
                        render_chip_badge(ui, ec, palette::SOFT_RED);
                    }
                });

                if let Some(rf) = tr.r#ref.as_deref().or(tr.ptr.as_deref()) {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("门牌: {rf}"))
                            .monospace()
                            .size(11.5)
                            .color(palette::ICE_BLUE),
                    );
                }

                ui.add_space(8.0);
                if let Some(txt) = tr.best_text() {
                    Frame::NONE
                        .fill(palette::mix_color(
                            palette::BG_INPUT,
                            palette::AURORA_TEAL,
                            0.08,
                            228,
                        ))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(palette::AURORA_TEAL, 130),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("溯源一手原文")
                                    .size(11.0)
                                    .strong()
                                    .color(palette::AURORA_TEAL),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new(txt).size(12.5).color(palette::STARLIGHT));
                        });
                } else {
                    let msg = tr
                        .reason
                        .as_deref()
                        .or(tr.error.as_deref())
                        .unwrap_or("未能直接回取原文内容");
                    ui.label(RichText::new(msg).size(12.0).color(palette::AMBER));
                }

                if !tr.context_before.is_empty() || !tr.context_after.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "附带上下文: 前 {} 条 / 后 {} 条",
                            tr.context_before.len(),
                            tr.context_after.len()
                        ))
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                    );
                    for n in tr.context_before.iter().chain(tr.context_after.iter()).take(4) {
                        if let Some(s) = n.snippet.as_deref() {
                            ui.label(
                                RichText::new(format!(
                                    "[{}] {}",
                                    n.role.as_deref().unwrap_or("ctx"),
                                    truncate_chars(s, 120)
                                ))
                                .size(11.0)
                                .color(palette::TEXT_SECONDARY),
                            );
                        }
                    }
                }
            });
    });
}

// ── 子页 C：HMM 图脉冲 · Top-1 推送台 ────────────────────────────────────────

fn render_echo_hmm_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    state.sync_hmm_windows();
    ScrollArea::vertical()
        .id_salt("echo_hmm_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 顶部双列：左侧对话观测输入台，右侧实时话题连贯度与脉冲仪
            ui.columns(2, |cols| {
                glass_card(&mut cols[0], Some(palette::VIOLET), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Sparkles,
                        "会话级 HMM 观测输入",
                        palette::VIOLET,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("会话 ID:").size(11.5).color(palette::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.hmm_session_id)
                                .hint_text("如 desktop-live")
                                .desired_width(180.0)
                                .margin(Margin::symmetric(8, 5)),
                        );
                    });
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut state.hmm_input_text)
                            .hint_text("输入本轮对话或话题文本，喂入 HMM 图脉冲观察临时权重累积与 Top-1 主动推送…")
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 8)),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let can_obs = !state.hmm_busy && !state.hmm_input_text.trim().is_empty();
                        if action_pill_button(
                            ui,
                            Some(IconKind::Play),
                            if state.hmm_busy {
                                "脉冲扩散中…"
                            } else {
                                "喂入一轮观测"
                            },
                            palette::VIOLET,
                            can_obs,
                            elapsed,
                        )
                        .clicked()
                            && can_obs
                        {
                            state.hmm_busy = true;
                            state.hmm_error = None;
                            let sid = if state.hmm_session_id.trim().is_empty() {
                                "desktop-live".to_string()
                            } else {
                                state.hmm_session_id.trim().to_string()
                            };
                            api.observe_hmm(sid, state.hmm_input_text.trim().to_string());
                        }

                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "重置权重",
                            palette::AMBER,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !state.hmm_busy
                        {
                            let sid = if state.hmm_session_id.trim().is_empty() {
                                "desktop-live".to_string()
                            } else {
                                state.hmm_session_id.trim().to_string()
                            };
                            if let Some(win) = state.hmm_windows.get_mut(&sid) {
                                win.phase = HmmWindowPhase::Unloaded;
                                win.active_ptr = None;
                                win.active_node_id = None;
                                win.active_weight = None;
                                win.active_snippet = None;
                                win.active_chain.clear();
                                let cur_turn = win.turn;
                                let cur_ver = win.stage_version;
                                win.push_history(HmmDeliveryRecord {
                                    turn: cur_turn,
                                    stage_version: cur_ver,
                                    phase: HmmWindowPhase::Unloaded,
                                    ptr: None,
                                    node_id: None,
                                    weight: None,
                                    snippet: None,
                                    note: "手动重置临时权重并回收窗口".to_string(),
                                });
                            }
                            api.reset_hmm(sid);
                        }

                        if action_pill_button(
                            ui,
                            Some(IconKind::Layers),
                            "同步会话态",
                            palette::ICE_BLUE,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            api.fetch_hmm_state(None);
                        }
                    });
                });

                // 右侧：实时话题连贯度仪表卡
                let obs = state.hmm_last_observe.as_ref();
                let continuity = obs.map(|o| o.continuity).unwrap_or(0.0);
                let shifted = obs.map(|o| o.topic_shifted).unwrap_or(false);
                let cont_col = if shifted {
                    palette::AMBER
                } else if continuity >= 0.4 {
                    palette::NEON_CYAN
                } else {
                    palette::ICE_BLUE
                };
                glass_card(&mut cols[1], Some(cont_col), |ui| {
                    ui.horizontal(|ui| {
                        render_section_title(
                            ui,
                            IconKind::VitalPulse,
                            "话题连贯度与临时权重场",
                            cont_col,
                            elapsed,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(o) = obs {
                                status_beacon(
                                    ui,
                                    if o.topic_shifted {
                                        "话题转移·已回收旧场"
                                    } else {
                                        "话题驻留·权重累积"
                                    },
                                    cont_col,
                                    !o.topic_shifted,
                                    elapsed,
                                );
                            }
                        });
                    });
                    ui.add_space(8.0);

                    // 实时话题连贯度进度条
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("实时话题连贯度")
                                .size(11.5)
                                .color(palette::TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", (continuity * 100.0).clamp(0.0, 100.0)))
                                    .size(14.0)
                                    .strong()
                                    .color(cont_col),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    draw_aurora_progress(ui, continuity as f32, cont_col, 8.0);
                    ui.add_space(8.0);

                    if let Some(o) = obs {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, &format!("轮次 Turn {}", o.turn), palette::ICE_BLUE);
                            render_chip_badge(ui, &format!("纪元 Epoch {}", o.topic_epoch), palette::VIOLET);
                            render_chip_badge(
                                ui,
                                &format!("活跃节点 {}", o.active_node_count),
                                palette::NEON_CYAN,
                            );
                            render_chip_badge(
                                ui,
                                &format!("已回收 {}", o.reclaimed),
                                palette::AMBER,
                            );
                            if let Some(ms) = o.ms {
                                render_chip_badge(ui, &format!("{ms}ms"), palette::TEXT_MUTED);
                            }
                        });
                        if !o.terms.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("提取词项:").size(11.0).color(palette::TEXT_MUTED),
                                );
                                for t in o.terms.iter().take(8) {
                                    render_chip_badge(ui, t, palette::AURORA_TEAL);
                                }
                            });
                        }
                    } else if let Some(st) = &state.hmm_state {
                        ui.label(
                            RichText::new(format!(
                                "当前内存驻留活跃会话 {} 个（上限 {}）；在左侧喂入 2 轮相关话题即可观察 Top-1 聚焦推送。",
                                st.sessions.len(),
                                st.config
                                    .as_ref()
                                    .and_then(|c| c.min_turns_for_push)
                                    .unwrap_or(2)
                            ))
                            .size(11.5)
                            .color(palette::TEXT_SECONDARY),
                        );
                    } else {
                        ui.label(
                            RichText::new("等待同步 /api/echo/hmm/state 或在左侧喂入观测文本…")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });
            });

            if let Some(err) = state.hmm_error.as_deref() {
                ui.add_space(8.0);
                glass_card(ui, Some(palette::SOFT_RED), |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                        ui.label(RichText::new(err).size(12.0).color(palette::SOFT_RED));
                    });
                });
            }

            // ── 高亮微光 Top-1 主动推送主推卡 ───────────────────────────────
            let active_push: Option<HmmPushedItem> = state
                .hmm_last_observe
                .as_ref()
                .and_then(|o| o.pushed.clone())
                .or_else(|| {
                    state
                        .hmm_state
                        .as_ref()
                        .and_then(|s| s.last_pushed.clone())
                });

            if let Some(pushed) = active_push {
                ui.add_space(12.0);
                render_hmm_top1_push_card(ui, api, state, &pushed, elapsed);
            }

            ui.add_space(12.0);

            // ── 下方双栏：Top 候选热度榜 + 活跃 HMM 会话列表 ───────────────
            let push_threshold = state
                .hmm_state
                .as_ref()
                .and_then(|s| s.config.as_ref())
                .and_then(|c| c.push_threshold)
                .unwrap_or(0.72);
            let candidates = state
                .hmm_last_observe
                .as_ref()
                .map(|o| o.top_candidates.clone())
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    state
                        .hmm_state
                        .as_ref()
                        .map(|s| s.hot_nodes.clone())
                })
                .unwrap_or_default();

            let sessions = state
                .hmm_state
                .as_ref()
                .map(|s| s.sessions.clone())
                .unwrap_or_default();

            ui.columns(2, |cols| {
                glass_card(&mut cols[0], Some(palette::ICE_BLUE), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        &format!("Top 候选热度榜（推送阈值 {push_threshold:.2}）"),
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if candidates.is_empty() {
                        ui.label(
                            RichText::new("暂无候选激活节点，连续喂入同话题观测后将展示图扩散热度。")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    } else {
                        for (idx, c) in candidates.iter().enumerate() {
                            let ratio = (c.ephemeral_weight / push_threshold.max(0.1)).clamp(0.0, 1.0)
                                as f32;
                            let col = if c.ephemeral_weight >= push_threshold {
                                palette::NEON_CYAN
                            } else {
                                palette::ICE_BLUE
                            };
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, &format!("#{}", idx + 1), col);
                                ui.label(
                                    RichText::new(c.ptr.as_deref().unwrap_or(&c.node_id))
                                        .monospace()
                                        .size(11.0)
                                        .color(palette::STARLIGHT),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "w={:.3} · {} 轮",
                                            c.ephemeral_weight, c.turns_accumulated
                                        ))
                                        .size(11.0)
                                        .color(col),
                                    );
                                });
                            });
                            ui.add_space(3.0);
                            draw_aurora_progress(ui, ratio, col, 5.0);
                            ui.add_space(6.0);
                        }
                    }
                });

                glass_card(&mut cols[1], Some(palette::AURORA_TEAL), |ui| {
                    render_section_title(
                        ui,
                        IconKind::FederationMesh,
                        &format!("活跃 HMM 会话态 ({})", sessions.len()),
                        palette::AURORA_TEAL,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if sessions.is_empty() {
                        ui.label(
                            RichText::new("当前没有驻留中的 HMM 会话，喂入第一轮观测后将自动创建。")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    } else {
                        for sess in &sessions {
                            let is_cur = sess.session_id == state.hmm_session_id;
                            let win_phase = state
                                .hmm_windows
                                .get(&sess.session_id)
                                .map(|w| w.phase)
                                .unwrap_or(HmmWindowPhase::Observing);
                            let stage_v = state
                                .hmm_windows
                                .get(&sess.session_id)
                                .map(|w| w.stage_version)
                                .unwrap_or(0);
                            Frame::NONE
                                .fill(palette::mix_color(
                                    palette::BG_INPUT,
                                    palette::AURORA_TEAL,
                                    if is_cur { 0.12 } else { 0.02 },
                                    210,
                                ))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if is_cur {
                                        palette::with_alpha(palette::AURORA_TEAL, 145)
                                    } else {
                                        palette::BORDER_SUBTLE
                                    },
                                ))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(&sess.session_id)
                                                .monospace()
                                                .strong()
                                                .size(12.0)
                                                .color(palette::STARLIGHT),
                                        );
                                        render_chip_badge(ui, win_phase.label_zh(), win_phase.color());
                                        render_chip_badge(
                                            ui,
                                            &format!("stageVersion v{stage_v}"),
                                            palette::VIOLET,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("T{}", sess.turn),
                                            palette::ICE_BLUE,
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if action_pill_button(
                                                    ui,
                                                    Some(IconKind::ChevronRight),
                                                    if is_cur { "当前" } else { "观察" },
                                                    palette::AURORA_TEAL,
                                                    is_cur,
                                                    elapsed,
                                                )
                                                .clicked()
                                                {
                                                    state.hmm_session_id = sess.session_id.clone();
                                                    api.fetch_hmm_state(Some(
                                                        sess.session_id.clone(),
                                                    ));
                                                }
                                            },
                                        );
                                    });
                                    if let Some(ptr) = sess.last_pushed_ptr.as_deref() {
                                        ui.label(
                                            RichText::new(format!(
                                                "活跃门牌: {ptr} · 节点 {} · 推送 {} · 采纳 {}",
                                                sess.active_node_count,
                                                sess.total_pushes,
                                                sess.total_acks
                                            ))
                                            .monospace()
                                            .size(10.5)
                                            .color(palette::VIOLET),
                                        );
                                    }
                                });
                            ui.add_space(5.0);
                        }
                    }
                });
            });

            // ── 全宽新增：每个活跃会话独立观察与投递窗口（5 态徽章 + stageVersion + activeChain + 投递历史） ──
            ui.add_space(12.0);
            render_hmm_session_windows_board(ui, api, state, elapsed);
        });
}

fn render_hmm_session_windows_board(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let windows: Vec<HmmSessionWindow> = state.hmm_windows.values().cloned().collect();
    let mut open_ptr_req: Option<String> = None;
    let mut focus_sid_req: Option<String> = None;

    glass_card(ui, Some(palette::VIOLET), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                &format!("活跃会话独立观察与投递窗口 ({} 窗口)", windows.len()),
                palette::VIOLET,
                elapsed,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for phase in [
                    HmmWindowPhase::Unloaded,
                    HmmWindowPhase::Updated,
                    HmmWindowPhase::Held,
                    HmmWindowPhase::Loaded,
                    HmmWindowPhase::Observing,
                ] {
                    render_chip_badge(ui, phase.label_zh(), phase.color());
                }
            });
        });
        ui.add_space(8.0);

        if windows.is_empty() {
            render_empty_glass_notice(
                ui,
                IconKind::Sparkles,
                "暂无活跃会话观察窗口；喂入一轮观测或点击「同步会话态」后，将为每个会话独立展示窗口态、stageVersion、activeChain 与最近投递历史。",
                palette::VIOLET,
                elapsed,
            );
            return;
        }

        for win in &windows {
            let phase_col = win.phase.color();
            let is_cur = win.session_id == state.hmm_session_id;
            render_semantic_accent_card(ui, phase_col, is_cur, |ui| {
                // 窗口顶行：高对比发光状态徽章 + 会话 ID + 5 态阶段进度点阵 + stageVersion + 快捷切换
                ui.horizontal_wrapped(|ui| {
                    render_hmm_phase_glow_badge(ui, win.phase, elapsed);
                    ui.label(
                        RichText::new(&win.session_id)
                            .monospace()
                            .strong()
                            .size(13.0)
                            .color(palette::STARLIGHT),
                    );
                    render_chip_badge(
                        ui,
                        &format!("stageVersion v{}", win.stage_version),
                        palette::VIOLET,
                    );
                    render_chip_badge(
                        ui,
                        &format!("Turn {} · Epoch {}", win.turn, win.topic_epoch),
                        palette::ICE_BLUE,
                    );
                    render_chip_badge(
                        ui,
                        &format!(
                            "活跃节点 {} · 推送 {} · 采纳 {} · 回收 {}",
                            win.active_node_count,
                            win.total_pushes,
                            win.total_acks,
                            win.total_reclaimed
                        ),
                        palette::TEXT_SECONDARY,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !is_cur
                            && action_pill_button(
                                ui,
                                Some(IconKind::ChevronRight),
                                "聚焦此会话",
                                phase_col,
                                false,
                                elapsed,
                            )
                            .clicked()
                        {
                            focus_sid_req = Some(win.session_id.clone());
                        }
                        if let Some(ptr) = win.active_ptr.as_deref() {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Layers),
                                "展开一手原文",
                                palette::NEON_CYAN,
                                false,
                                elapsed,
                            )
                            .clicked()
                            {
                                open_ptr_req = Some(ptr.to_string());
                            }
                        }
                    });
                });

                // 精致 5 态阶段进度点阵条
                ui.add_space(6.0);
                paint_hmm_phase_dot_matrix(ui, win.phase, elapsed);
                ui.add_space(8.0);

                // 左右分栏：左 = 当前已装载 activeChain，右 = 最近投递历史
                ui.columns(2, |cols| {
                    // 左：activeChain
                    Frame::NONE
                        .fill(palette::with_alpha(palette::BG_CARD, 210))
                        .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(10))
                        .show(&mut cols[0], |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("当前已装载 activeChain")
                                        .size(11.5)
                                        .strong()
                                        .color(palette::NEON_CYAN),
                                );
                                if let Some(w) = win.active_weight {
                                    render_chip_badge(
                                        ui,
                                        &format!("权重 {w:.3}"),
                                        palette::VIOLET,
                                    );
                                }
                            });
                            ui.add_space(5.0);

                            if let Some(ptr) = win.active_ptr.as_deref() {
                                ui.label(
                                    RichText::new(format!(
                                        "锚点门牌: {ptr} ({})",
                                        win.active_node_id.as_deref().unwrap_or("node")
                                    ))
                                    .monospace()
                                    .size(11.0)
                                    .color(palette::ICE_BLUE),
                                );
                                if let Some(snip) = win.active_snippet.as_deref() {
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(truncate_chars(snip, 120))
                                            .size(11.5)
                                            .color(palette::TEXT_PRIMARY),
                                    );
                                }
                                if !win.active_chain.is_empty() {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for (s_idx, st) in win.active_chain.iter().enumerate() {
                                            if s_idx > 0 {
                                                render_inline_icon(
                                                    ui,
                                                    IconKind::ChevronRight,
                                                    10.0,
                                                    palette::TEXT_MUTED,
                                                    elapsed,
                                                );
                                            }
                                            let tag = format!(
                                                "T{} {} {}",
                                                st.turn,
                                                st.kind,
                                                st.ptr.as_deref().unwrap_or(&st.node_id)
                                            );
                                            let sc = if st.kind == "seed" {
                                                palette::NEON_CYAN
                                            } else {
                                                palette::ICE_BLUE
                                            };
                                            render_chip_badge(ui, &truncate_chars(&tag, 28), sc);
                                        }
                                    });
                                } else {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("已锁定单锚点链，下轮脉冲到达时自动展开多跳轨迹。")
                                            .size(10.5)
                                            .color(palette::TEXT_MUTED),
                                    );
                                }
                            } else {
                                let empty_hint = match win.phase {
                                    HmmWindowPhase::Unloaded => {
                                        "旧场已回收卸载 (unloaded)，当前上下文零残留。"
                                    }
                                    _ => "观察累积中 (observing)，尚未跨过装载阈值。",
                                };
                                ui.label(
                                    RichText::new(empty_hint)
                                        .size(11.0)
                                        .color(palette::TEXT_MUTED),
                                );
                            }

                            if !win.active_terms.is_empty() {
                                ui.add_space(5.0);
                                ui.label(
                                    RichText::new(format!(
                                        "驻留话题词: {}",
                                        win.active_terms
                                            .iter()
                                            .take(6)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(" · ")
                                    ))
                                    .size(10.5)
                                    .color(palette::AURORA_TEAL),
                                );
                            }
                        });

                    // 右：最近投递历史
                    Frame::NONE
                        .fill(palette::with_alpha(palette::BG_CARD, 210))
                        .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(10))
                        .show(&mut cols[1], |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                RichText::new(format!("最近投递历史 ({} 条)", win.history.len()))
                                    .size(11.5)
                                    .strong()
                                    .color(palette::ICE_BLUE),
                            );
                            ui.add_space(5.0);
                            if win.history.is_empty() {
                                ui.label(
                                    RichText::new("尚未发生窗口投递事件。")
                                        .size(11.0)
                                        .color(palette::TEXT_MUTED),
                                );
                            } else {
                                for rec in win.history.iter().take(4) {
                                    ui.horizontal_wrapped(|ui| {
                                        render_chip_badge(
                                            ui,
                                            &format!("v{} T{}", rec.stage_version, rec.turn),
                                            palette::TEXT_SECONDARY,
                                        );
                                        render_chip_badge(
                                            ui,
                                            rec.phase.label_zh(),
                                            rec.phase.color(),
                                        );
                                        if let Some(p) = rec.ptr.as_deref() {
                                            ui.label(
                                                RichText::new(truncate_chars(p, 26))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(palette::NEON_CYAN),
                                            );
                                        } else if let Some(nid) = rec.node_id.as_deref() {
                                            ui.label(
                                                RichText::new(nid)
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(palette::ICE_BLUE),
                                            );
                                        }
                                        if let Some(w) = rec.weight {
                                            render_chip_badge(
                                                ui,
                                                &format!("w={w:.2}"),
                                                palette::VIOLET,
                                            );
                                        }
                                    });
                                    ui.label(
                                        RichText::new(&rec.note)
                                            .size(10.5)
                                            .color(palette::TEXT_SECONDARY),
                                    );
                                    if let Some(snip) = rec.snippet.as_deref() {
                                        ui.label(
                                            RichText::new(truncate_chars(snip, 78))
                                                .size(10.0)
                                                .color(palette::TEXT_MUTED),
                                        );
                                    }
                                    ui.add_space(3.0);
                                }
                            }
                        });
                });
            });
            ui.add_space(8.0);
        }
    });

    if let Some(sid) = focus_sid_req {
        state.hmm_session_id = sid.clone();
        api.fetch_hmm_state(Some(sid));
    }
    if let Some(ptr) = open_ptr_req {
        state.echo_sub_tab = EchoSubTab::Search;
        state.open_busy = true;
        state.open_ptr = Some(ptr.clone());
        state.open_error = None;
        api.open_echo_ptr(ptr);
    }
}

fn render_hmm_top1_push_card(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    pushed: &HmmPushedItem,
    elapsed: f32,
) {
    let pulse = 0.5 + 0.5 * (elapsed * 2.4).sin();
    let glow_accent = palette::mix_color(palette::NEON_CYAN, palette::VIOLET, pulse * 0.45, 255);

    glass_card(ui, Some(glow_accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_icon_disc(ui, IconKind::Sparkles, palette::NEON_CYAN, 30.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal_wrapped(|ui| {
                    status_beacon(
                        ui,
                        "Top-1 聚焦主动推送触发",
                        palette::NEON_CYAN,
                        true,
                        elapsed,
                    );
                    render_chip_badge(
                        ui,
                        &format!("临时权重 {:.3}", pushed.ephemeral_weight),
                        palette::VIOLET,
                    );
                    render_chip_badge(
                        ui,
                        &format!("连续 {} 轮汇聚", pushed.turns_accumulated),
                        palette::ICE_BLUE,
                    );
                });
                ui.label(
                    RichText::new(format!(
                        "门牌 {} · 节点 {}",
                        pushed.ptr.as_deref().unwrap_or("—"),
                        pushed.node_id
                    ))
                    .monospace()
                    .size(11.5)
                    .color(palette::NEON_CYAN),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pushed.acknowledged {
                    status_beacon(ui, "已采纳", palette::NEON_CYAN, false, elapsed);
                } else if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if state.hmm_ack_busy {
                        "采纳中…"
                    } else {
                        "显式采纳 (+1)"
                    },
                    palette::NEON_CYAN,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.hmm_ack_busy
                {
                    state.hmm_ack_busy = true;
                    api.ack_hmm(
                        state.hmm_session_id.clone(),
                        pushed.ptr.clone(),
                        Some(pushed.node_id.clone()),
                        pushed.sid.clone(),
                    );
                }

                if let Some(ptr) = pushed.ptr.as_deref() {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        "展开一手原文",
                        palette::ICE_BLUE,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.echo_sub_tab = EchoSubTab::Search;
                        state.open_busy = true;
                        state.open_ptr = Some(ptr.to_string());
                        state.open_error = None;
                        api.open_echo_ptr(ptr.to_string());
                    }
                }
            });
        });

        ui.add_space(10.0);

        // 一手摘要片段高光框
        Frame::NONE
            .fill(palette::mix_color(palette::BG_INPUT, palette::NEON_CYAN, 0.08, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 118)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                let txt = pushed
                    .snippet
                    .as_deref()
                    .unwrap_or("(该图节点暂无摘要片段，可点击右上角展开一手原文)");
                ui.label(RichText::new(txt).size(13.0).color(palette::STARLIGHT));
            });

        // 分步骤可视化推理溯源链时间轴
        if !pushed.reasoning_trace.is_empty() {
            ui.add_space(12.0);
            render_section_title(
                ui,
                IconKind::Layers,
                &format!("推理溯源链 ({} 步图脉冲轨迹)", pushed.reasoning_trace.len()),
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(8.0);
            render_hmm_reasoning_timeline(ui, &pushed.reasoning_trace);
        }
    });
}

fn render_hmm_reasoning_timeline(ui: &mut Ui, steps: &[HmmTraceStep]) {
    for (idx, step) in steps.iter().enumerate() {
        let is_last = idx + 1 == steps.len();
        let col = match step.kind.as_str() {
            "seed" => palette::NEON_CYAN,
            "spread-1hop" => palette::ICE_BLUE,
            _ => palette::VIOLET,
        };
        let kind_zh = match step.kind.as_str() {
            "seed" => "种子激活",
            "spread-1hop" => "一跳扩散",
            "spread-2hop" => "二跳汇聚",
            other => other,
        };

        ui.horizontal_top(|ui| {
            // 左侧矢量发光时间轴节点与连线
            let (axis_r, _) = ui.allocate_exact_size(vec2(24.0, 56.0), Sense::hover());
            let p = ui.painter();
            let node_c = pos2(axis_r.center().x, axis_r.top() + 14.0);
            if idx > 0 {
                p.line_segment(
                    [pos2(node_c.x, axis_r.top()), pos2(node_c.x, node_c.y - 6.0)],
                    Stroke::new(1.5_f32, palette::with_alpha(col, 130)),
                );
            }
            if !is_last {
                p.line_segment(
                    [pos2(node_c.x, node_c.y + 6.0), pos2(node_c.x, axis_r.bottom() + 8.0)],
                    Stroke::new(1.5_f32, palette::with_alpha(palette::ICE_BLUE, 105)),
                );
            }
            p.circle_filled(node_c, 8.0, palette::with_alpha(col, 42));
            p.circle_filled(node_c, 4.2, col);
            p.circle_filled(node_c, 1.8, palette::STARLIGHT);

            // 右侧步骤内容暗玻璃条
            Frame::NONE
                .fill(palette::with_alpha(palette::BG_INPUT, 190))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 85)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(200.0));
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, &format!("步骤 {}", idx + 1), palette::TEXT_SECONDARY);
                        render_chip_badge(ui, &format!("Turn {}", step.turn), palette::ICE_BLUE);
                        render_chip_badge(ui, kind_zh, col);
                        if let Some(d) = step.delta {
                            render_chip_badge(ui, &format!("+{d:.3}"), palette::NEON_CYAN);
                        }
                        if let Some(edge) = step.via_edge.as_deref() {
                            let ew = step
                                .edge_weight
                                .map(|w| format!(" ({w:.2})"))
                                .unwrap_or_default();
                            render_chip_badge(ui, &format!("边 {edge}{ew}"), palette::VIOLET);
                        }
                        if let Some(ptr) = step.ptr.as_deref() {
                            ui.label(
                                RichText::new(ptr)
                                    .monospace()
                                    .size(10.5)
                                    .color(palette::TEXT_SECONDARY),
                            );
                        }
                    });
                    if !step.terms.is_empty() {
                        ui.label(
                            RichText::new(format!("触发词: {}", step.terms.join(" / ")))
                                .size(11.0)
                                .color(palette::AURORA_TEAL),
                        );
                    }
                    if let Some(snip) = step.snippet.as_deref() {
                        ui.label(
                            RichText::new(truncate_chars(snip, 140))
                                .size(11.5)
                                .color(palette::TEXT_PRIMARY),
                        );
                    }
                });
        });
        ui.add_space(4.0);
    }
}

// ── 子页 4：索引与自动同步控制台 ─────────────────────────────────────────────

fn render_echo_index_sync_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    ScrollArea::vertical()
        .id_salt("echo_index_sync_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 顶部控制条：一键触发增量同步 + 刷新索引快照
            glass_card(ui, Some(palette::NEON_CYAN), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::RefreshSync,
                        "ECHO 权威索引与自动增量同步控制台",
                        palette::NEON_CYAN,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "刷新索引快照",
                            palette::ICE_BLUE,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            api.fetch_echo_authority();
                            api.fetch_echo_live();
                            api.fetch_index_status();
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::Play),
                            if state.index_sync_busy {
                                "增量同步运行中…"
                            } else {
                                "一键触发增量同步"
                            },
                            palette::NEON_CYAN,
                            !state.index_sync_busy,
                            elapsed,
                        )
                        .clicked()
                            && !state.index_sync_busy
                        {
                            state.index_sync_busy = true;
                            state.index_error = None;
                            api.trigger_index_sync();
                        }
                    });
                });

                if let Some(trig) = &state.index_last_trigger {
                    ui.add_space(8.0);
                    let ok = trig.ok || trig.started;
                    let col = if ok { palette::NEON_CYAN } else { palette::AMBER };
                    Frame::NONE
                        .fill(palette::mix_color(palette::BG_INPUT, col, 0.12, 224))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 145)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(
                                    ui,
                                    if ok { "增量同步已触发" } else { "触发回执" },
                                    col,
                                );
                                let detail = trig
                                    .reason
                                    .as_deref()
                                    .or(trig.detail.as_deref())
                                    .or(trig.error.as_deref())
                                    .or(trig.hint.as_deref())
                                    .unwrap_or("已向 Core 发送 POST /api/index/sync");
                                ui.label(RichText::new(detail).size(11.5).color(palette::STARLIGHT));
                            });
                        });
                }

                if let Some(err) = state.index_error.as_deref() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("索引同步异常: {err}"))
                            .size(11.5)
                            .color(palette::SOFT_RED),
                    );
                }
            });

            ui.add_space(10.0);

            // 顶部 4 联 KPI 玻璃卡
            let sources = state.echo_authority.as_ref().and_then(|a| a.sources.as_ref());
            let source_rows = sources
                .and_then(|s| s.rows.as_ref())
                .map(|r| r.as_slice())
                .unwrap_or(&[]);
            let aligned_opt = sources.and_then(|s| s.aligned);
            let idx_st = state.index_status.as_ref();
            let live_st = state.echo_live.as_ref();

            ui.columns(4, |cols| {
                let (align_val, align_col) = match aligned_opt {
                    Some(true) => ("FTS 已对齐", palette::NEON_CYAN),
                    Some(false) => ("待对齐", palette::AMBER),
                    None => ("待同步", palette::TEXT_MUTED),
                };
                render_kpi_glass_tile(
                    &mut cols[0],
                    IconKind::Check,
                    "权威源与 FTS 对齐",
                    align_val,
                    &format!("权威源 {} 路", source_rows.len()),
                    align_col,
                    elapsed,
                );

                let sched_val = match idx_st {
                    Some(s) if s.running => "正在同步",
                    Some(s) if s.enabled => "自动守护开启",
                    Some(_) => "定时同步关闭",
                    None => "待同步",
                };
                let sched_sub = match idx_st {
                    Some(s) => format!(
                        "累计 {} 轮 · 周期 {}m · 耗时 {}",
                        s.runs,
                        s.interval_min.unwrap_or(0),
                        s.last_duration_ms
                            .map(|m| format!("{m}ms"))
                            .unwrap_or_else(|| "—".into())
                    ),
                    None => "GET /api/index/status".to_string(),
                };
                render_kpi_glass_tile(
                    &mut cols[1],
                    IconKind::RefreshSync,
                    "自动索引守护",
                    sched_val,
                    &sched_sub,
                    palette::ICE_BLUE,
                    elapsed,
                );

                let db_val = idx_st
                    .map(|s| {
                        if s.db_exists {
                            format_bytes_human(s.db_bytes)
                        } else {
                            "未建立".to_string()
                        }
                    })
                    .unwrap_or_else(|| "待同步".to_string());
                let lock_sub = match idx_st.and_then(|s| s.write_lock.as_ref()) {
                    Some(wl) if wl.locked => format!(
                        "写锁占用 ({})",
                        wl.holder
                            .as_ref()
                            .and_then(|h| h.owner.as_deref())
                            .unwrap_or("active")
                    ),
                    Some(_) => "写锁空闲 · 可安全读写".to_string(),
                    None => "等待读锁状态".to_string(),
                };
                render_kpi_glass_tile(
                    &mut cols[2],
                    IconKind::Lock,
                    "meta.sqlite 体积与锁",
                    &db_val,
                    &lock_sub,
                    palette::VIOLET,
                    elapsed,
                );

                let live_val = match live_st {
                    Some(l) if l.running == Some(true) => "增量运行中",
                    Some(l) if l.enabled == Some(true) => "实时监听就绪",
                    Some(_) => "未启用",
                    None => "待同步",
                };
                let live_sub = match live_st.and_then(|l| l.stats.as_ref()) {
                    Some(st) => format!(
                        "轮次 {} · 导入 {} · 代数 {}",
                        st.rounds.unwrap_or(0),
                        st.imported.unwrap_or(0),
                        st.last_generation.unwrap_or(0)
                    ),
                    None => "GET /api/echo-live".to_string(),
                };
                render_kpi_glass_tile(
                    &mut cols[3],
                    IconKind::Sparkles,
                    "实时增量 echo-live",
                    live_val,
                    &live_sub,
                    palette::AURORA_TEAL,
                    elapsed,
                );
            });

            ui.add_space(12.0);

            // 主体双栏：左 = 权威源明细 (v4log / log)，右 = 自动同步与实时增量状态详情
            ui.columns(2, |cols| {
                glass_card(&mut cols[0], Some(palette::ICE_BLUE), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        "权威源快照明细 (v4log / log)",
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.add_space(8.0);

                    if let Some(issue) = state
                        .echo_authority
                        .as_ref()
                        .and_then(|a| a.issue.as_deref())
                        .filter(|s| !s.trim().is_empty())
                    {
                        render_chip_badge(ui, &format!("告警: {issue}"), palette::AMBER);
                        ui.add_space(6.0);
                    }

                    if source_rows.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Layers,
                            "点击「刷新索引快照」拉取 GET /api/echo/authority-view 权威源词条、摘要与 FTS 对齐数据。",
                            palette::ICE_BLUE,
                            elapsed,
                        );
                    } else {
                        for row in source_rows {
                            let is_aligned = row.aligned.unwrap_or(false);
                            let col = if is_aligned {
                                palette::NEON_CYAN
                            } else {
                                palette::AMBER
                            };
                            let sid = row.source_id.as_deref().unwrap_or("unknown");
                            let ns = row.namespace.as_deref().unwrap_or("main");
                            let cnts = row.counts.as_ref();
                            let words = cnts.and_then(|c| c.words).unwrap_or(0);
                            let words_fts = cnts.and_then(|c| c.words_fts).unwrap_or(words);
                            let summaries = cnts.and_then(|c| c.summaries).unwrap_or(0);
                            let summaries_fts =
                                cnts.and_then(|c| c.summaries_fts).unwrap_or(summaries);

                            Frame::NONE
                                .fill(palette::mix_color(palette::BG_INPUT, col, 0.05, 215))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 118)))
                                .corner_radius(CornerRadius::same(11))
                                .inner_margin(Margin::same(11))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(sid)
                                                .monospace()
                                                .strong()
                                                .size(13.0)
                                                .color(palette::STARLIGHT),
                                        );
                                        render_chip_badge(ui, &format!("ns:{ns}"), palette::ICE_BLUE);
                                        if let Some(st) = row.state.as_deref() {
                                            render_chip_badge(ui, st, palette::VIOLET);
                                        }
                                        if let Some(gen_n) = row.generation {
                                            render_chip_badge(
                                                ui,
                                                &format!("代次 G{gen_n}"),
                                                palette::AURORA_TEAL,
                                            );
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                status_beacon(
                                                    ui,
                                                    if is_aligned {
                                                        "FTS 已对齐"
                                                    } else {
                                                        "FTS 未对齐"
                                                    },
                                                    col,
                                                    is_aligned,
                                                    elapsed,
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(6.0);
                                    ui.columns(3, |c| {
                                        render_mini_stat(
                                            &mut c[0],
                                            "词条 / FTS",
                                            &format!("{words} / {words_fts}"),
                                            palette::ICE_BLUE,
                                        );
                                        render_mini_stat(
                                            &mut c[1],
                                            "摘要 / FTS",
                                            &format!("{summaries} / {summaries_fts}"),
                                            palette::VIOLET,
                                        );
                                        render_mini_stat(
                                            &mut c[2],
                                            "游标 seq",
                                            &row.cursor_seq
                                                .map(|v| v.to_string())
                                                .unwrap_or_else(|| "—".into()),
                                            palette::NEON_CYAN,
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "版本 {} · 导入时间 {}",
                                            row.source_version.as_deref().unwrap_or("—"),
                                            row.imported_at
                                                .as_deref()
                                                .or(row.built_at.as_deref())
                                                .unwrap_or("—")
                                        ))
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                    );
                                });
                            ui.add_space(7.0);
                        }
                    }
                });

                glass_card(&mut cols[1], Some(palette::AURORA_TEAL), |ui| {
                    render_section_title(
                        ui,
                        IconKind::VitalPulse,
                        "增量同步遥测与执行日志",
                        palette::AURORA_TEAL,
                        elapsed,
                    );
                    ui.add_space(8.0);

                    // 权威同步统计 (authority.sync.stats / echo_live.stats)
                    let sync_stats = state
                        .echo_authority
                        .as_ref()
                        .and_then(|a| a.sync.as_ref())
                        .and_then(|s| s.stats.as_ref())
                        .or_else(|| live_st.and_then(|l| l.stats.as_ref()));

                    if let Some(ss) = sync_stats {
                        ui.columns(3, |c| {
                            render_mini_stat(
                                &mut c[0],
                                "最近同步代数",
                                &ss.last_generation
                                    .map(|g| format!("G{g}"))
                                    .unwrap_or_else(|| "—".into()),
                                palette::NEON_CYAN,
                            );
                            render_mini_stat(
                                &mut c[1],
                                "最近增量耗时",
                                &ss.last_ms
                                    .map(|m| format!("{m}ms"))
                                    .unwrap_or_else(|| "—".into()),
                                palette::ICE_BLUE,
                            );
                            render_mini_stat(
                                &mut c[2],
                                "最近导入词条",
                                &ss.last_words
                                    .map(|w| w.to_string())
                                    .unwrap_or_else(|| "—".into()),
                                palette::VIOLET,
                            );
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                &format!("总轮次 {}", ss.rounds.unwrap_or(0)),
                                palette::TEXT_SECONDARY,
                            );
                            render_chip_badge(
                                ui,
                                &format!("导入 {}", ss.imported.unwrap_or(0)),
                                palette::NEON_CYAN,
                            );
                            render_chip_badge(
                                ui,
                                &format!("无变化 {}", ss.unchanged.unwrap_or(0)),
                                palette::ICE_BLUE,
                            );
                            let fail = ss.failed.unwrap_or(0);
                            render_chip_badge(
                                ui,
                                &format!("失败 {fail}"),
                                if fail > 0 {
                                    palette::SOFT_RED
                                } else {
                                    palette::TEXT_MUTED
                                },
                            );
                            if let Some(code) = ss.last_code.as_deref() {
                                render_chip_badge(ui, code, palette::AURORA_TEAL);
                            }
                        });
                        if let Some(at) = ss.last_at.as_deref() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("最近增量时间: {at}"))
                                    .size(10.5)
                                    .color(palette::TEXT_MUTED),
                            );
                        }
                    }

                    if let Some(ist) = idx_st {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("后台全量/增量脚本执行器 (/api/index/status)")
                                .size(11.5)
                                .strong()
                                .color(palette::STARLIGHT),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "上次启动: {} · 完成: {} · 退出码: {}",
                                ist.last_started_at.as_deref().unwrap_or("—"),
                                ist.last_finished_at.as_deref().unwrap_or("—"),
                                ist.last_exit_code
                                    .map(|c| c.to_string())
                                    .unwrap_or_else(|| "—".into())
                            ))
                            .size(11.0)
                            .color(palette::TEXT_SECONDARY),
                        );
                        if let Some(reason) = ist.last_reason.as_deref() {
                            ui.label(
                                RichText::new(format!("触发原因: {reason}"))
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
                            );
                        }
                        if let Some(sum) = ist.last_summary.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            ui.add_space(4.0);
                            Frame::NONE
                                .fill(palette::with_alpha(palette::BG_INPUT, 200))
                                .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(truncate_chars(sum, 260))
                                            .monospace()
                                            .size(10.5)
                                            .color(palette::TEXT_PRIMARY),
                                    );
                                });
                        }
                        if let Some(err) = ist.last_error.as_deref().or(ist.error.as_deref()) {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("最近错误: {err}"))
                                    .size(11.0)
                                    .color(palette::SOFT_RED),
                            );
                        }
                        if let Some(off) = ist.schedule_off_reason.as_deref() {
                            ui.label(
                                RichText::new(format!("定时关闭说明: {off}"))
                                    .size(10.5)
                                    .color(palette::AMBER),
                            );
                        }
                    } else if sync_stats.is_none() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::RefreshSync,
                            "等待同步 /api/index/status 与 /api/echo-live 遥测数据。",
                            palette::AURORA_TEAL,
                            elapsed,
                        );
                    }
                });
            });
        });
}

// ── 子页 5：15 项 ECHO 体检 & 哨兵 ──────────────────────────────────────────

fn render_echo_doctor_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    ScrollArea::vertical()
        .id_salt("echo_doctor_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 顶部控制栏：强制重跑体检 + 刷新哨兵
            glass_card(ui, Some(palette::AMBER), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::DualCoreShield,
                        "15 项 ECHO 深度体检与回声哨兵",
                        palette::AMBER,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            if state.sentinel_busy {
                                "哨兵探测中…"
                            } else {
                                "刷新哨兵"
                            },
                            palette::ICE_BLUE,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !state.sentinel_busy
                        {
                            state.sentinel_busy = true;
                            api.fetch_echo_sentinel(true);
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::DualCoreShield),
                            if state.doctor_busy {
                                "体检运行中…"
                            } else {
                                "强制重跑体检"
                            },
                            palette::AMBER,
                            !state.doctor_busy,
                            elapsed,
                        )
                        .clicked()
                            && !state.doctor_busy
                        {
                            state.doctor_busy = true;
                            state.doctor_error = None;
                            api.fetch_echo_doctor(true);
                        }
                    });
                });

                if let Some(err) = state.doctor_error.as_deref() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("体检/哨兵请求异常: {err}"))
                            .size(11.5)
                            .color(palette::SOFT_RED),
                    );
                }
            });

            ui.add_space(10.0);

            // 顶部双列：左 = 健康度环形仪表 + 体检统计，右 = 哨兵探针卡片
            let doc = state.echo_doctor.as_ref();
            let (ok_cnt, warn_cnt, err_cnt, total_cnt) = match doc {
                Some(d) => {
                    let mut ok_n = 0usize;
                    let mut warn_n = 0usize;
                    let mut err_n = 0usize;
                    for c in &d.checks {
                        match classify_doctor_check(c.ok, c.status.as_deref(), c.level.as_deref()) {
                            0 => ok_n += 1,
                            1 => warn_n += 1,
                            _ => err_n += 1,
                        }
                    }
                    (ok_n, warn_n, err_n, d.checks.len())
                }
                None => (0, 0, 0, 0),
            };
            let health_ratio = if total_cnt > 0 {
                (ok_cnt as f32 + warn_cnt as f32 * 0.5) / total_cnt as f32
            } else {
                0.0
            };
            let ring_col = if total_cnt == 0 {
                palette::TEXT_MUTED
            } else if err_cnt > 0 {
                palette::SOFT_RED
            } else if warn_cnt > 0 {
                palette::AMBER
            } else {
                palette::NEON_CYAN
            };
            let ring_val = if total_cnt > 0 {
                format!("{}%", (health_ratio * 100.0).round() as u32)
            } else {
                "待检".to_string()
            };

            ui.columns(2, |cols| {
                // 左：健康度环形仪表
                glass_card(&mut cols[0], Some(ring_col), |ui| {
                    ui.set_min_height(132.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(92.0, 92.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            38.0,
                            health_ratio,
                            ring_col,
                            5.5,
                            "体检健康度",
                            &ring_val,
                        );
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 5.0;
                            let overall = doc
                                .and_then(|d| d.overall.as_deref())
                                .unwrap_or("尚未体检");
                            status_beacon(
                                ui,
                                &format!("综合评级: {overall}"),
                                ring_col,
                                err_cnt == 0 && total_cnt > 0,
                                elapsed,
                            );
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(
                                    ui,
                                    &format!("通过 {ok_cnt}"),
                                    palette::NEON_CYAN,
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("告警 {warn_cnt}"),
                                    palette::AMBER,
                                );
                                render_chip_badge(
                                    ui,
                                    &format!("异常 {err_cnt}"),
                                    if err_cnt > 0 {
                                        palette::SOFT_RED
                                    } else {
                                        palette::TEXT_MUTED
                                    },
                                );
                            });
                            if let Some(d) = doc {
                                let cache_txt = if d.cached {
                                    format!(
                                        "缓存快照 ({}ms 前) · 时间 {}",
                                        d.age_ms.unwrap_or(0),
                                        d.at.as_deref().unwrap_or("—")
                                    )
                                } else {
                                    format!("实时直跑 · 时间 {}", d.at.as_deref().unwrap_or("—"))
                                };
                                ui.label(
                                    RichText::new(cache_txt)
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                );
                                if let Some(why) = d.why.as_deref().or(d.error.as_deref()) {
                                    ui.label(
                                        RichText::new(why)
                                            .size(11.0)
                                            .color(palette::AMBER),
                                    );
                                }
                            } else {
                                ui.label(
                                    RichText::new("点击「强制重跑体检」执行全部 15 项 ECHO 诊断。")
                                        .size(11.0)
                                        .color(palette::TEXT_MUTED),
                                );
                            }
                        });
                    });
                });

                // 右：哨兵探针卡片
                let sent = state.echo_sentinel.as_ref();
                let sent_col = match sent {
                    Some(s) if s.probing => palette::ICE_BLUE,
                    Some(s) if s.ok && s.stale != Some(true) => palette::NEON_CYAN,
                    Some(s) if s.stale == Some(true) => palette::AMBER,
                    Some(_) => palette::SOFT_RED,
                    None => palette::TEXT_MUTED,
                };
                glass_card(&mut cols[1], Some(sent_col), |ui| {
                    ui.set_min_height(132.0);
                    ui.horizontal(|ui| {
                        render_section_title(
                            ui,
                            IconKind::VitalPulse,
                            "回声哨兵探针 (/api/echo-sentinel)",
                            sent_col,
                            elapsed,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(s) = sent {
                                status_beacon(
                                    ui,
                                    if s.probing {
                                        "探针巡检中"
                                    } else {
                                        s.state.as_deref().unwrap_or("就绪")
                                    },
                                    sent_col,
                                    s.probing || s.ok,
                                    elapsed,
                                );
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if let Some(s) = sent {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                if s.stale == Some(true) {
                                    "已过鲜 (stale)"
                                } else {
                                    "新鲜有效"
                                },
                                if s.stale == Some(true) {
                                    palette::AMBER
                                } else {
                                    palette::NEON_CYAN
                                },
                            );
                            if let Some(age) = s.age_ms {
                                render_chip_badge(
                                    ui,
                                    &format!("距今 {:.1}s", age as f64 / 1000.0),
                                    palette::ICE_BLUE,
                                );
                            }
                            if let Some(ttl) = s.ttl_ms {
                                render_chip_badge(
                                    ui,
                                    &format!("TTL {}s", ttl / 1000),
                                    palette::TEXT_SECONDARY,
                                );
                            }
                        });
                        ui.add_space(5.0);
                        ui.label(
                            RichText::new(format!(
                                "最近探针时间: {}",
                                s.result_at
                                    .as_deref()
                                    .or(s.at.as_deref())
                                    .unwrap_or("—")
                            ))
                            .size(11.0)
                            .color(palette::TEXT_SECONDARY),
                        );
                        if let Some(why) = s.why.as_deref().filter(|w| !w.trim().is_empty()) {
                            ui.label(
                                RichText::new(format!("哨兵说明: {why}"))
                                    .size(11.0)
                                    .color(palette::AMBER),
                            );
                        }
                        if let Some(rec) = &s.record {
                            ui.label(
                                RichText::new(format!("探针摘要: {}", format_value_brief(rec, 120)))
                                    .monospace()
                                    .size(10.0)
                                    .color(palette::TEXT_MUTED),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("等待同步回声哨兵状态，可点击右上角「刷新哨兵」即时探活。")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });
            });

            ui.add_space(12.0);

            // 下方：15 项体检条目清单
            glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        &format!("ECHO 体检条目清单 ({total_cnt} 项)"),
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if filter_chip(
                            ui,
                            "仅看告警与异常",
                            Some((warn_cnt + err_cnt) as u64),
                            state.doctor_only_issues,
                            palette::AMBER,
                            elapsed,
                        )
                        .clicked()
                        {
                            state.doctor_only_issues = !state.doctor_only_issues;
                        }
                        if filter_chip(
                            ui,
                            "全部条目",
                            Some(total_cnt as u64),
                            !state.doctor_only_issues,
                            palette::ICE_BLUE,
                            elapsed,
                        )
                        .clicked()
                        {
                            state.doctor_only_issues = false;
                        }
                    });
                });
                ui.add_space(8.0);

                if let Some(d) = doc {
                    let mut shown = 0usize;
                    for (idx, chk) in d.checks.iter().enumerate() {
                        let sev = classify_doctor_check(
                            chk.ok,
                            chk.status.as_deref(),
                            chk.level.as_deref(),
                        );
                        if state.doctor_only_issues && sev == 0 {
                            continue;
                        }
                        shown += 1;
                        let (col, badge_txt) = match sev {
                            0 => (palette::NEON_CYAN, "通过 OK"),
                            1 => (palette::AMBER, "告警 WARN"),
                            _ => (palette::SOFT_RED, "异常 FAIL"),
                        };
                        let name = chk
                            .name
                            .as_deref()
                            .or(chk.id.as_deref())
                            .unwrap_or("未命名检查项");
                        Frame::NONE
                            .fill(palette::mix_color(palette::BG_INPUT, col, 0.04, 205))
                            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 96)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(11, 8))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    render_chip_badge(
                                        ui,
                                        &format!("{:02}", idx + 1),
                                        palette::TEXT_SECONDARY,
                                    );
                                    render_chip_badge(ui, badge_txt, col);
                                    ui.label(
                                        RichText::new(name)
                                            .size(12.5)
                                            .strong()
                                            .color(palette::STARLIGHT),
                                    );
                                    if let Some(id) = chk.id.as_deref() {
                                        ui.label(
                                            RichText::new(id)
                                                .monospace()
                                                .size(10.5)
                                                .color(palette::TEXT_MUTED),
                                        );
                                    }
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if let Some(ms) = chk.ms {
                                                render_chip_badge(
                                                    ui,
                                                    &format!("{ms}ms"),
                                                    palette::TEXT_MUTED,
                                                );
                                            }
                                        },
                                    );
                                });
                                if let Some(msg) =
                                    chk.message.as_deref().filter(|s| !s.trim().is_empty())
                                {
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(msg)
                                            .size(11.5)
                                            .color(palette::TEXT_PRIMARY),
                                    );
                                }
                                if let Some(det) = &chk.detail {
                                    let hint = extract_json_field_str(
                                        Some(det),
                                        &["hint", "suggestion", "advice", "reason"],
                                    )
                                    .unwrap_or_else(|| format_value_brief(det, 140));
                                    if !hint.is_empty() && hint != "null" {
                                        ui.label(
                                            RichText::new(format!("详情/建议: {hint}"))
                                                .size(10.5)
                                                .color(palette::TEXT_SECONDARY),
                                        );
                                    }
                                }
                            });
                        ui.add_space(5.0);
                    }
                    if shown == 0 {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Check,
                            "当前筛选条件下无告警或异常检查项，全部体检通过。",
                            palette::NEON_CYAN,
                            elapsed,
                        );
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::DualCoreShield,
                        "尚未加载体检清单，点击上方「强制重跑体检」即可查看全部 15 项体检结果与修复建议。",
                        palette::AMBER,
                        elapsed,
                    );
                }
            });
        });
}

fn classify_doctor_check(ok: Option<bool>, status: Option<&str>, level: Option<&str>) -> u8 {
    let tag = status.or(level).unwrap_or("").to_ascii_lowercase();
    if tag.contains("err") || tag.contains("fail") || tag.contains("bad") || tag.contains("crit") {
        return 2;
    }
    if tag.contains("warn") || tag.contains("degrad") || tag.contains("stale") || tag.contains("skip") {
        return 1;
    }
    match ok {
        Some(true) => 0,
        Some(false) => 2,
        None => {
            if tag == "ok" || tag == "pass" || tag == "healthy" {
                0
            } else {
                1
            }
        }
    }
}

// ── 子页 6：日记档案沉浸阅读器 ──────────────────────────────────────────────

fn render_echo_diary_subtab(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let entries_total = state
        .diary_list
        .as_ref()
        .map(|l| l.entries.len())
        .unwrap_or(0);
    let dir_state_ok = state
        .diary_list
        .as_ref()
        .map(|l| l.state.ok)
        .unwrap_or(true);

    // 顶部日记栏
    glass_card(ui, Some(palette::ROSE_GOLD), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                "日记档案沉浸阅读器 (/api/diary/*)",
                palette::ROSE_GOLD,
                elapsed,
            );
            render_chip_badge(ui, &format!("{entries_total} 篇归档"), palette::ROSE_GOLD);
            if let Some(list) = &state.diary_list {
                let code_col = if list.state.ok {
                    palette::NEON_CYAN
                } else {
                    palette::AMBER
                };
                render_chip_badge(
                    ui,
                    if list.state.code.is_empty() {
                        "OK"
                    } else {
                        &list.state.code
                    },
                    code_col,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.diary_loading {
                        "加载中…"
                    } else {
                        "刷新日记"
                    },
                    palette::ROSE_GOLD,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.diary_loading = true;
                    state.diary_error = None;
                    api.fetch_diary_list();
                }
            });
        });

        if let Some(err) = state.diary_error.as_deref() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("日记读取异常: {err}"))
                    .size(11.5)
                    .color(palette::SOFT_RED),
            );
        }
    });

    ui.add_space(10.0);

    // 若目录配置异常，按 diary.html 规范诚实区分「读不到」与「空目录」
    if let Some(list) = &state.diary_list {
        if !dir_state_ok {
            glass_card(ui, Some(palette::AMBER), |ui| {
                ui.horizontal(|ui| {
                    render_inline_icon(ui, IconKind::Warn, 15.0, palette::AMBER, elapsed);
                    ui.label(
                        RichText::new(format!("日记目录暂不可读 ({})", list.state.code))
                            .size(13.0)
                            .strong()
                            .color(palette::AMBER),
                    );
                });
                if let Some(hint) = list.state.hint.as_deref() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(hint).size(12.0).color(palette::TEXT_SECONDARY));
                }
            });
            return;
        }
    }

    let total_w = ui.available_width();
    let left_w = (total_w * 0.32).clamp(230.0, 340.0);
    let right_w = (total_w - left_w - 14.0).max(280.0);
    let body_h = ui.available_height().max(320.0);
    let mut doc_to_load: Option<String> = None;

    ui.horizontal_top(|ui| {
        // 左栏：可过滤日记时间轴列表
        ui.allocate_ui_with_layout(vec2(left_w, body_h), Layout::top_down(Align::LEFT), |ui| {
            glass_card(ui, Some(palette::ROSE_GOLD), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.diary_filter)
                        .hint_text("按日期或标题过滤日记…")
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 6)),
                );
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("diary_timeline_scroll")
                    .max_height((body_h - 74.0).max(160.0))
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        let Some(list) = &state.diary_list else {
                            ui.label(
                                RichText::new("点击「刷新日记」加载日记时间轴。")
                                    .size(11.5)
                                    .color(palette::TEXT_MUTED),
                            );
                            return;
                        };
                        if list.entries.is_empty() {
                            ui.label(
                                RichText::new("日记目录已连通，当前暂无 .md 日记归档。")
                                    .size(11.5)
                                    .color(palette::TEXT_MUTED),
                            );
                            return;
                        }
                        let needle = state.diary_filter.trim().to_lowercase();
                        let mut matched = 0usize;
                        for entry in &list.entries {
                            if !needle.is_empty()
                                && !entry.title.to_lowercase().contains(&needle)
                                && !entry.name.to_lowercase().contains(&needle)
                            {
                                continue;
                            }
                            matched += 1;
                            let is_sel =
                                state.diary_selected_name.as_deref() == Some(entry.name.as_str());
                            let card_col = if is_sel {
                                palette::ROSE_GOLD
                            } else {
                                palette::BORDER_GLASS
                            };
                            let resp = Frame::NONE
                                .fill(if is_sel {
                                    palette::mix_color(
                                        palette::BG_GLASS_ACTIVE,
                                        palette::ROSE_GOLD,
                                        0.16,
                                        232,
                                    )
                                } else {
                                    palette::with_alpha(palette::BG_INPUT, 195)
                                })
                                .stroke(Stroke::new(
                                    if is_sel { 1.2_f32 } else { 1.0_f32 },
                                    if is_sel {
                                        palette::with_alpha(palette::ROSE_GOLD, 185)
                                    } else {
                                        card_col
                                    },
                                ))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        if is_sel {
                                            let (bar, _) = ui.allocate_exact_size(
                                                vec2(3.0, 26.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                CornerRadius::same(2),
                                                palette::ROSE_GOLD,
                                            );
                                        }
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            let title = if entry.title.trim().is_empty() {
                                                entry.name.as_str()
                                            } else {
                                                entry.title.as_str()
                                            };
                                            ui.label(
                                                RichText::new(truncate_chars(title, 26))
                                                    .size(12.5)
                                                    .strong()
                                                    .color(if is_sel {
                                                        palette::STARLIGHT
                                                    } else {
                                                        palette::TEXT_PRIMARY
                                                    }),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {}",
                                                    entry.name,
                                                    format_bytes_human(entry.size)
                                                ))
                                                .size(10.5)
                                                .color(palette::TEXT_MUTED),
                                            );
                                        });
                                    });
                                })
                                .response
                                .interact(Sense::click());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                doc_to_load = Some(entry.name.clone());
                            }
                            ui.add_space(5.0);
                        }
                        if matched == 0 {
                            ui.label(
                                RichText::new("没有匹配过滤关键词的日记条目。")
                                    .size(11.5)
                                    .color(palette::TEXT_MUTED),
                            );
                        }
                    });
            });
        });

        ui.add_space(14.0);

        // 右栏：高定暗玻璃日记正文沉浸阅读面板
        ui.allocate_ui_with_layout(vec2(right_w, body_h), Layout::top_down(Align::LEFT), |ui| {
            glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                if state.diary_loading && state.diary_doc.is_none() {
                    status_beacon(ui, "正在读取日记正文…", palette::ROSE_GOLD, true, elapsed);
                    return;
                }
                let Some(doc) = &state.diary_doc else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Layers,
                        "在左侧时间轴选择一篇日记，即可在此沉浸阅读排版后的 Markdown 正文。",
                        palette::ROSE_GOLD,
                        elapsed,
                    );
                    return;
                };
                if !doc.ok {
                    ui.label(
                        RichText::new(format!(
                            "读取失败 ({}): {}",
                            doc.code.as_deref().unwrap_or("ERR"),
                            doc.hint.as_deref().unwrap_or("请确认该日记文件可读")
                        ))
                        .size(12.0)
                        .color(palette::AMBER),
                    );
                    return;
                }

                let text = doc.text.as_deref().unwrap_or("");
                let char_count = text.chars().filter(|c| !c.is_whitespace()).count();
                let title = doc
                    .title
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or(doc.name.as_deref())
                    .unwrap_or("未命名日记");

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(title)
                            .size(17.0)
                            .strong()
                            .color(palette::STARLIGHT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        render_chip_badge(ui, &format!("{char_count} 字"), palette::NEON_CYAN);
                        if let Some(sz) = doc.size {
                            render_chip_badge(ui, &format_bytes_human(sz), palette::ICE_BLUE);
                        }
                        if let Some(name) = doc.name.as_deref() {
                            render_chip_badge(ui, name, palette::ROSE_GOLD);
                        }
                    });
                });
                ui.add_space(6.0);
                let (sep_r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().line_segment(
                    [sep_r.left_center(), sep_r.right_center()],
                    Stroke::new(1.0_f32, palette::with_alpha(palette::ROSE_GOLD, 85)),
                );
                ui.add_space(10.0);

                ScrollArea::vertical()
                    .id_salt("diary_reader_body_scroll")
                    .max_height((body_h - 92.0).max(160.0))
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        // 黄金舒适阅读宽度（最大 720px，宽屏对称留白，避免超长行眼疲劳）
                        let avail_w = ui.available_width();
                        let col_w = avail_w.min(720.0);
                        let side_pad = ((avail_w - col_w) * 0.5).max(8.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(side_pad);
                            ui.allocate_ui_with_layout(
                                vec2((col_w - 8.0).max(220.0), 0.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.add_space(4.0);
                                    render_markdown_reader_body(ui, text);
                                    ui.add_space(16.0);
                                },
                            );
                        });
                    });
            });
        });
    });

    if let Some(name) = doc_to_load {
        state.diary_selected_name = Some(name.clone());
        state.diary_loading = true;
        state.diary_error = None;
        api.fetch_diary_doc(name);
    }
}

fn render_markdown_reader_body(ui: &mut Ui, src: &str) {
    // 柔和暖白纸韵色阶（护眼且极具书房墨卷氛围）
    let warm_body = Color32::from_rgb(0xF3, 0xEE, 0xE6);
    let warm_quote = Color32::from_rgb(0xD8, 0xCE, 0xC2);
    let warm_heading = Color32::from_rgb(0xFB, 0xF6, 0xEE);

    let mut in_code = false;
    let mut code_lines: Vec<&str> = Vec::new();

    for raw_line in src.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            if in_code {
                let code_txt = code_lines.join("\n");
                Frame::NONE
                    .fill(palette::mix_color(palette::BG_INPUT, palette::ICE_BLUE, 0.04, 224))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::ICE_BLUE, 78)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(code_txt)
                                .monospace()
                                .size(11.8)
                                .color(palette::ICE_BLUE),
                        );
                    });
                ui.add_space(10.0);
                code_lines.clear();
                in_code = false;
            } else {
                in_code = true;
            }
            continue;
        }
        if in_code {
            code_lines.push(raw_line);
            continue;
        }
        if trimmed.is_empty() {
            ui.add_space(8.0);
            continue;
        }
        if let Some(h1) = trimmed.strip_prefix("# ") {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(3.5, 22.0), Sense::hover());
                ui.painter().rect_filled(bar, CornerRadius::same(2), palette::ROSE_GOLD);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(h1)
                        .size(17.5)
                        .strong()
                        .color(warm_heading),
                );
            });
            ui.add_space(4.0);
            let (sep, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().line_segment(
                [sep.left_center(), sep.right_center()],
                Stroke::new(0.9_f32, palette::with_alpha(palette::ROSE_GOLD, 64)),
            );
            ui.add_space(8.0);
        } else if let Some(h2) = trimmed.strip_prefix("## ") {
            ui.add_space(11.0);
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(3.0, 18.0), Sense::hover());
                ui.painter().rect_filled(bar, CornerRadius::same(2), palette::ICE_BLUE);
                ui.add_space(3.0);
                ui.label(
                    RichText::new(h2)
                        .size(15.2)
                        .strong()
                        .color(palette::ICE_BLUE),
                );
            });
            ui.add_space(6.0);
        } else if let Some(h3) = trimmed.strip_prefix("### ") {
            ui.add_space(8.0);
            ui.label(
                RichText::new(h3)
                    .size(13.8)
                    .strong()
                    .color(palette::AURORA_TEAL),
            );
            ui.add_space(4.0);
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE
                .inner_margin(Margin {
                    left: 16,
                    right: 14,
                    top: 9,
                    bottom: 9,
                })
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(q)
                            .size(13.2)
                            .italics()
                            .color(warm_quote),
                    );
                });
            let qr = inner.response.rect;
            let bar_r = Rect::from_min_max(
                pos2(qr.left() + 3.0, qr.top() + 5.0),
                pos2(qr.left() + 6.0, qr.bottom() - 5.0),
            );
            ui.painter().set(
                bg_slot,
                Shape::Vec(vec![
                    Shape::rect_filled(
                        qr,
                        CornerRadius::same(9),
                        palette::mix_color(palette::BG_INPUT, palette::ROSE_GOLD, 0.08, 198),
                    ),
                    Shape::rect_stroke(
                        qr,
                        CornerRadius::same(9),
                        Stroke::new(0.9_f32, palette::with_alpha(palette::ROSE_GOLD, 82)),
                        StrokeKind::Inside,
                    ),
                    Shape::rect_filled(bar_r, CornerRadius::same(2), palette::ROSE_GOLD),
                ]),
            );
            ui.add_space(7.0);
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            ui.horizontal_top(|ui| {
                ui.add_space(8.0);
                let (dot_r, _) = ui.allocate_exact_size(vec2(12.0, 18.0), Sense::hover());
                let dc = pos2(dot_r.center().x, dot_r.top() + 9.5);
                ui.painter().circle_filled(dc, 4.2, palette::with_alpha(palette::ROSE_GOLD, 42));
                ui.painter().circle_filled(dc, 2.2, palette::ROSE_GOLD);
                ui.label(
                    RichText::new(item)
                        .size(13.6)
                        .color(warm_body),
                );
            });
            ui.add_space(5.0);
        } else if trimmed == "---" || trimmed == "***" {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().line_segment(
                [r.left_center(), r.right_center()],
                Stroke::new(1.0_f32, palette::with_alpha(palette::ROSE_GOLD, 54)),
            );
            ui.add_space(10.0);
        } else {
            let mut job = LayoutJob::default();
            job.append(
                trimmed,
                0.0,
                TextFormat {
                    font_id: FontId::proportional(13.8),
                    color: warm_body,
                    line_height: Some(22.5),
                    ..Default::default()
                },
            );
            ui.label(job);
            ui.add_space(7.0);
        }
    }
    if in_code && !code_lines.is_empty() {
        let code_txt = code_lines.join("\n");
        Frame::NONE
            .fill(palette::mix_color(palette::BG_INPUT, palette::ICE_BLUE, 0.04, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::ICE_BLUE, 78)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(code_txt)
                        .monospace()
                        .size(11.8)
                        .color(palette::ICE_BLUE),
                );
            });
    }
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

// ════════════════════════════════════════════════════════════════════════════
// ③ 微内核插件工坊 (`Plugins`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_plugins_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    render_panel_header(
        ui,
        IconKind::PluginCube,
        "微内核插件工坊与时光机",
        "热插拔能力生态、动态工具与路由装配、一键快照回滚",
        palette::VIOLET,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新插件",
                palette::ICE_BLUE,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_plugins();
                api.fetch_plugin_snapshots();
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "拍摄时光机快照",
                palette::AMBER,
                !state.plugin_busy,
                elapsed,
            )
            .clicked()
                && !state.plugin_busy
            {
                state.plugin_busy = true;
                api.create_plugin_snapshot("native-desktop-manual".to_string());
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.plugins_error.as_deref() {
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("加载插件失败: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
        ui.add_space(8.0);
    }

    // 顶部 KPI 概览卡（含环形活跃率仪表）
    let (active_cnt, total_cnt, disabled_cnt, faulted_cnt, dyn_tools, dyn_mcp, dyn_routes) =
        match &state.plugins {
            Some(pv) => (
                pv.active,
                pv.total,
                pv.disabled,
                pv.faulted,
                pv.dynamic_tools,
                pv.dynamic_mcp_tools,
                pv.dynamic_routes,
            ),
            None => (0, 0, 0, 0, 0, 0, 0),
        };
    let active_ratio = if total_cnt > 0 {
        active_cnt as f32 / total_cnt as f32
    } else {
        0.0
    };

    ui.columns(4, |cols| {
        glass_card(&mut cols[0], Some(palette::NEON_CYAN), |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                paint_metric_ring(
                    ui.painter(),
                    r.center(),
                    27.0,
                    active_ratio,
                    palette::NEON_CYAN,
                    4.5,
                    "活跃率",
                    &format!("{active_cnt}/{total_cnt}"),
                );
                ui.vertical(|ui| {
                    ui.label(RichText::new("已装微内核插件").size(11.5).color(palette::TEXT_MUTED));
                    ui.label(
                        RichText::new(format!("{active_cnt} 活跃"))
                            .size(16.0)
                            .strong()
                            .color(palette::NEON_CYAN),
                    );
                    ui.label(
                        RichText::new(format!("停用 {disabled_cnt} · 故障 {faulted_cnt}"))
                            .size(11.0)
                            .color(if faulted_cnt > 0 {
                                palette::SOFT_RED
                            } else {
                                palette::TEXT_SECONDARY
                            }),
                    );
                });
            });
        });
        render_kpi_glass_tile(
            &mut cols[1],
            IconKind::PluginCube,
            "动态装配工具",
            &format!("{dyn_tools}"),
            &format!("MCP 动态工具 {dyn_mcp}"),
            palette::VIOLET,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[2],
            IconKind::FederationMesh,
            "热挂动态路由",
            &format!("{dyn_routes}"),
            "零重启 HTTP 路由槽",
            palette::ICE_BLUE,
            elapsed,
        );
        render_kpi_glass_tile(
            &mut cols[3],
            IconKind::Layers,
            "时光机快照",
            &format!("{}", state.snapshots.len()),
            "任意节点秒级回滚",
            palette::AMBER,
            elapsed,
        );
    });

    ui.add_space(12.0);

    // 主区域：左 62% 插件网格卡片流，右 38% 灵魂时光机快照时间轴
    let total_w = ui.available_width();
    let left_w = (total_w * 0.62).max(360.0);
    let right_w = (total_w - left_w - 14.0).max(240.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(left_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
            render_section_title(
                ui,
                IconKind::PluginCube,
                "微内核插件网格",
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(8.0);
            ScrollArea::vertical()
                .id_salt("plugins_grid_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    let Some(pv) = state.plugins.clone() else {
                        render_empty_glass_notice(
                            ui,
                            IconKind::PluginCube,
                            "正在从 GET /api/plugins 加载微内核插件清单…",
                            palette::VIOLET,
                            elapsed,
                        );
                        return;
                    };
                    if pv.plugins.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::PluginCube,
                            "当前尚未装载微内核插件。",
                            palette::VIOLET,
                            elapsed,
                        );
                        return;
                    }
                    for pair in pv.plugins.chunks(2) {
                        ui.columns(pair.len(), |cols| {
                            for (i, p) in pair.iter().enumerate() {
                                let st_col = match p.status.as_str() {
                                    "active" => palette::NEON_CYAN,
                                    "faulted" => palette::SOFT_RED,
                                    "disabled" => palette::TEXT_MUTED,
                                    _ => palette::AMBER,
                                };
                                glass_card(&mut cols[i], Some(st_col), |ui| {
                                    ui.set_min_height(148.0);
                                    ui.horizontal(|ui| {
                                        render_icon_disc(
                                            ui,
                                            IconKind::PluginCube,
                                            st_col,
                                            26.0,
                                            elapsed,
                                        );
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.label(
                                                RichText::new(&p.name)
                                                    .size(13.5)
                                                    .strong()
                                                    .color(palette::STARLIGHT),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · v{} · {}",
                                                    p.id, p.version, p.source
                                                ))
                                                .size(10.5)
                                                .color(palette::TEXT_MUTED),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            status_beacon(
                                                ui,
                                                &p.status,
                                                st_col,
                                                p.status == "active",
                                                elapsed,
                                            );
                                        });
                                    });

                                    ui.add_space(6.0);
                                    if !p.description.is_empty() {
                                        ui.label(
                                            RichText::new(truncate_chars(&p.description, 88))
                                                .size(11.5)
                                                .color(palette::TEXT_SECONDARY),
                                        );
                                        ui.add_space(5.0);
                                    }

                                    ui.horizontal_wrapped(|ui| {
                                        render_chip_badge(
                                            ui,
                                            &format!("rev {}", p.rev),
                                            palette::VIOLET,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("工具 {}", p.counts.tools),
                                            palette::ICE_BLUE,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("路由 {}", p.counts.routes),
                                            palette::AURORA_TEAL,
                                        );
                                        render_chip_badge(
                                            ui,
                                            &format!("重载 {} 次", p.reload_count),
                                            palette::TEXT_MUTED,
                                        );
                                    });

                                    if let Some(err) = p.last_error.as_deref() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(format!("最近错误: {err}"))
                                                .size(11.0)
                                                .color(palette::SOFT_RED),
                                        );
                                    }

                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::RefreshSync),
                                            "热重载",
                                            palette::ICE_BLUE,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.plugin_busy
                                        {
                                            state.plugin_busy = true;
                                            api.plugin_action(p.id.clone(), "reload".to_string());
                                        }
                                        if p.enabled {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Close),
                                                "停用",
                                                palette::AMBER,
                                                false,
                                                elapsed,
                                            )
                                            .clicked()
                                                && !state.plugin_busy
                                            {
                                                state.plugin_busy = true;
                                                api.plugin_action(
                                                    p.id.clone(),
                                                    "disable".to_string(),
                                                );
                                            }
                                        } else if action_pill_button(
                                            ui,
                                            Some(IconKind::Play),
                                            "启用",
                                            palette::NEON_CYAN,
                                            true,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.plugin_busy
                                        {
                                            state.plugin_busy = true;
                                            api.plugin_action(p.id.clone(), "enable".to_string());
                                        }
                                    });
                                });
                            }
                        });
                        ui.add_space(8.0);
                    }
                });
        });

        ui.add_space(14.0);

        ui.allocate_ui_with_layout(vec2(right_w, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                "灵魂时光机快照时间轴",
                palette::AMBER,
                elapsed,
            );
            ui.add_space(8.0);
            ScrollArea::vertical()
                .id_salt("snapshots_timeline_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    if state.snapshots.is_empty() {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Sparkles,
                            "当前尚无时光机快照，点击右上角「拍摄时光机快照」即可建立即时可回滚检查点。",
                            palette::AMBER,
                            elapsed,
                        );
                        return;
                    }
                    let snaps = state.snapshots.clone();
                    for (idx, snap) in snaps.iter().enumerate() {
                        let is_last = idx + 1 == snaps.len();
                        ui.horizontal_top(|ui| {
                            let (ax_r, _) = ui.allocate_exact_size(vec2(20.0, 66.0), Sense::hover());
                            let p = ui.painter();
                            let c = pos2(ax_r.center().x, ax_r.top() + 18.0);
                            if idx > 0 {
                                p.line_segment(
                                    [pos2(c.x, ax_r.top()), pos2(c.x, c.y - 6.0)],
                                    Stroke::new(1.5_f32, palette::with_alpha(palette::AMBER, 130)),
                                );
                            }
                            if !is_last {
                                p.line_segment(
                                    [pos2(c.x, c.y + 6.0), pos2(c.x, ax_r.bottom() + 10.0)],
                                    Stroke::new(1.5_f32, palette::with_alpha(palette::AMBER, 90)),
                                );
                            }
                            p.circle_filled(c, 7.5, palette::with_alpha(palette::AMBER, 44));
                            p.circle_filled(c, 3.8, palette::AMBER);
                            p.circle_filled(c, 1.5, palette::STARLIGHT);

                            ui.vertical(|ui| {
                                glass_card(ui, Some(palette::AMBER), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&snap.id)
                                                .monospace()
                                                .strong()
                                                .size(12.0)
                                                .color(palette::AMBER),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if action_pill_button(
                                                    ui,
                                                    Some(IconKind::RefreshSync),
                                                    "一键回滚",
                                                    palette::AMBER,
                                                    false,
                                                    elapsed,
                                                )
                                                .clicked()
                                                    && !state.plugin_busy
                                                {
                                                    state.plugin_busy = true;
                                                    api.rollback_plugin_snapshot(snap.id.clone());
                                                }
                                            },
                                        );
                                    });
                                    ui.label(
                                        RichText::new(format!(
                                            "原因: {}",
                                            snap.reason.as_deref().unwrap_or("—")
                                        ))
                                        .size(11.5)
                                        .color(palette::TEXT_SECONDARY),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "时间: {} · 插件 {}",
                                            snap.at.as_deref().unwrap_or("—"),
                                            snap.plugin_count
                                                .map(|n| n.to_string())
                                                .unwrap_or_else(|| "—".into())
                                        ))
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                    );
                                });
                            });
                        });
                        ui.add_space(6.0);
                    }
                });
        });
    });
}

// ════════════════════════════════════════════════════════════════════════════
// ④ 原生 Harness & 双核自愈 (`Dual-Core`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_dualcore_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    render_panel_header(
        ui,
        IconKind::DualCoreShield,
        "原生 Harness 与双核自愈台",
        "原生 GPU 双核拓扑星轨、完全体 Harness 运行态、Rust DSH Turbo 反代与 PeerWatchdog 看护",
        palette::AMBER,
        elapsed,
        |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新全部",
                palette::ICE_BLUE,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_harness_status();
                api.fetch_dsh_turbo_status();
                api.fetch_dualcore_status();
                api.fetch_mcp_hub_status();
            }
            if action_pill_button(
                ui,
                Some(IconKind::DualCoreShield),
                if state.dualcore_probing {
                    "探活中…"
                } else {
                    "一键双核探活"
                },
                palette::NEON_CYAN,
                !state.dualcore_probing,
                elapsed,
            )
            .clicked()
                && !state.dualcore_probing
            {
                state.dualcore_probing = true;
                api.probe_dualcore();
            }
        },
    );
    ui.add_space(10.0);

    ScrollArea::vertical()
        .id_salt("dualcore_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部：原生 GPU 矢量「AgentSoul Core 双轨 DSH Turbo 拓扑星轨图」 ──
            glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                ui.horizontal(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Galaxy,
                        "双核拓扑星轨 (AgentSoul Core / DSH Turbo & PeerWatchdog)",
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let turbo_on = state
                            .dsh_turbo
                            .as_ref()
                            .map(|d| d.running)
                            .unwrap_or(false);
                        status_beacon(
                            ui,
                            if turbo_on {
                                "双轨加速在线"
                            } else {
                                "守护监听待命"
                            },
                            if turbo_on {
                                palette::NEON_CYAN
                            } else {
                                palette::AMBER
                            },
                            turbo_on,
                            elapsed,
                        );
                    });
                });
                ui.add_space(8.0);
                paint_dualcore_topology_canvas(
                    ui,
                    state.harness_status.as_ref(),
                    state.dsh_turbo.as_ref(),
                    state.dualcore.as_ref(),
                    elapsed,
                );
            });

            ui.add_space(12.0);

            // ── 下方左右双列高定玻璃卡 ─────────────────────────────────────
            ui.columns(2, |cols| {
                // 左栏：原生 Harness 完全体运行态 + DSH Turbo 控制卡
                glass_card(&mut cols[0], Some(palette::ICE_BLUE), |ui| {
                    render_section_title(
                        ui,
                        IconKind::Sparkles,
                        "原生 Harness 完全体运行态",
                        palette::ICE_BLUE,
                        elapsed,
                    );
                    ui.add_space(8.0);
                    if let Some(hs) = &state.harness_status {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                &format!("活跃回合 {}", hs.active_count),
                                if hs.active_count > 0 {
                                    palette::NEON_CYAN
                                } else {
                                    palette::ICE_BLUE
                                },
                            );
                            render_chip_badge(
                                ui,
                                &format!("内建工具 {}", hs.tool_count),
                                palette::VIOLET,
                            );
                            if let Some(sub) = &hs.subtasks {
                                render_chip_badge(
                                    ui,
                                    &format!(
                                        "子任务 运行 {} / 完成 {} / 总 {}",
                                        sub.running, sub.done, sub.total
                                    ),
                                    palette::AURORA_TEAL,
                                );
                            }
                            if let Some(hub) = &hs.mcp_hub {
                                render_chip_badge(
                                    ui,
                                    &format!(
                                        "MCP Hub {}/{} ({} 工具)",
                                        hub.connected, hub.total, hub.total_tools
                                    ),
                                    palette::AMBER,
                                );
                            }
                        });

                        if let Some(st) = &hs.stats {
                            ui.add_space(8.0);
                            ui.columns(3, |s_cols| {
                                render_mini_stat(&mut s_cols[0], "累计回合", &st.total_turns.to_string(), palette::STARLIGHT);
                                render_mini_stat(&mut s_cols[1], "Steer 纠偏", &st.total_steers.to_string(), palette::ICE_BLUE);
                                render_mini_stat(
                                    &mut s_cols[2],
                                    "中止 / 失败",
                                    &format!("{} / {}", st.aborted_turns, st.failed_turns),
                                    if st.failed_turns > 0 {
                                        palette::SOFT_RED
                                    } else {
                                        palette::NEON_CYAN
                                    },
                                );
                            });
                        }

                        if !hs.active_turns.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("当前活跃执行流 ({} 条)", hs.active_turns.len()))
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("正在同步 /api/harness/status 运行态…")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });

                cols[0].add_space(10.0);

                // 左下：Rust DSH Turbo 极速反代卡
                let turbo_running = state
                    .dsh_turbo
                    .as_ref()
                    .map(|d| d.running)
                    .unwrap_or(false);
                glass_card(
                    &mut cols[0],
                    Some(if turbo_running {
                        palette::NEON_CYAN
                    } else {
                        palette::AMBER
                    }),
                    |ui| {
                        ui.horizontal(|ui| {
                            render_section_title(
                                ui,
                                IconKind::Layers,
                                "Rust DSH Turbo 极速反代",
                                palette::NEON_CYAN,
                                elapsed,
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                status_beacon(
                                    ui,
                                    if turbo_running { "运行中" } else { "已停止" },
                                    if turbo_running {
                                        palette::NEON_CYAN
                                    } else {
                                        palette::TEXT_MUTED
                                    },
                                    turbo_running,
                                    elapsed,
                                );
                            });
                        });
                        ui.add_space(8.0);

                        if let Some(dt) = &state.dsh_turbo {
                            let hit_ratio = if dt.proxied_requests > 0 {
                                (dt.cache_hits as f32 / dt.proxied_requests as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            ui.horizontal(|ui| {
                                let (ring_r, _) =
                                    ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                                paint_metric_ring(
                                    ui.painter(),
                                    ring_r.center(),
                                    30.0,
                                    hit_ratio,
                                    palette::NEON_CYAN,
                                    4.5,
                                    "命中率",
                                    &format!("{}%", (hit_ratio * 100.0).round() as u32),
                                );
                                ui.add_space(8.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Kernel 就绪: {} · 监听 :{} · 上游 {}",
                                            if dt.kernel_ready { "是" } else { "否" },
                                            if dt.listen_port > 0 {
                                                dt.listen_port.to_string()
                                            } else {
                                                "未监听".to_string()
                                            },
                                            dt.upstream_url
                                                .as_deref()
                                                .filter(|s| !s.is_empty())
                                                .unwrap_or("—")
                                        ))
                                        .size(11.5)
                                        .color(palette::TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "代理请求 {} · 缓存命中 {} · 条目 {} ({:.1} KB) · 冷启兜底 {}",
                                            dt.proxied_requests,
                                            dt.cache_hits,
                                            dt.cache_entries,
                                            dt.cache_bytes as f64 / 1024.0,
                                            dt.cold_start_served
                                        ))
                                        .size(11.0)
                                        .color(palette::TEXT_SECONDARY),
                                    );
                                    if let Some(note) = dt.note.as_deref() {
                                        ui.label(
                                            RichText::new(note).size(11.0).color(palette::AMBER),
                                        );
                                    }
                                });
                            });
                        } else {
                            ui.label(
                                RichText::new("正在同步 /api/dsh-turbo/status…")
                                    .size(11.5)
                                    .color(palette::TEXT_MUTED),
                            );
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("监听端口:").size(11.5).color(palette::TEXT_MUTED),
                            );
                            ui.add(
                                egui::DragValue::new(&mut state.turbo_listen_port)
                                    .range(1024..=65535),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("上游端口:").size(11.5).color(palette::TEXT_MUTED),
                            );
                            ui.add(
                                egui::DragValue::new(&mut state.turbo_upstream_port)
                                    .range(1024..=65535),
                            );
                        });
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Play),
                                "启动 Turbo",
                                palette::NEON_CYAN,
                                !turbo_running,
                                elapsed,
                            )
                            .clicked()
                            {
                                api.dsh_turbo_action(
                                    "start",
                                    state.turbo_listen_port,
                                    state.turbo_upstream_port,
                                );
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "停止 Turbo",
                                palette::SOFT_RED,
                                false,
                                elapsed,
                            )
                            .clicked()
                            {
                                api.dsh_turbo_action(
                                    "stop",
                                    state.turbo_listen_port,
                                    state.turbo_upstream_port,
                                );
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::RefreshSync),
                                "清空缓存",
                                palette::AMBER,
                                false,
                                elapsed,
                            )
                            .clicked()
                            {
                                api.dsh_turbo_action(
                                    "purge",
                                    state.turbo_listen_port,
                                    state.turbo_upstream_port,
                                );
                            }
                        });
                    },
                );

                // 右栏：PeerWatchdog 双核互备自愈看护卡
                glass_card(&mut cols[1], Some(palette::VIOLET), |ui| {
                    ui.horizontal(|ui| {
                        render_section_title(
                            ui,
                            IconKind::DualCoreShield,
                            "双核互备自愈看护 (PeerWatchdog)",
                            palette::VIOLET,
                            elapsed,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(pol) = state
                                .dualcore
                                .as_ref()
                                .and_then(|d| d.host_mutation_policy.as_deref())
                            {
                                render_chip_badge(ui, pol, palette::VIOLET);
                            }
                        });
                    });
                    ui.add_space(8.0);

                    if let Some(err) = state.dualcore_error.as_deref() {
                        ui.label(
                            RichText::new(format!("读取失败: {err}"))
                                .size(12.0)
                                .color(palette::SOFT_RED),
                        );
                    }

                    if let Some(dc) = &state.dualcore {
                        let peers = dc.peer_list();
                        if peers.is_empty() {
                            ui.label(
                                RichText::new("当前暂无受监控对端节点。")
                                    .size(11.5)
                                    .color(palette::TEXT_MUTED),
                            );
                        } else {
                            for p in peers {
                                let col = match p.state.as_str() {
                                    "healthy" => palette::NEON_CYAN,
                                    "degraded" => palette::AMBER,
                                    "healing" => palette::ICE_BLUE,
                                    "circuit-open" => palette::SOFT_RED,
                                    _ => palette::TEXT_MUTED,
                                };
                                Frame::NONE
                                    .fill(palette::mix_color(palette::BG_INPUT, col, 0.06, 215))
                                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 118)))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::same(11))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("{} ({})", p.name, p.id))
                                                    .size(13.0)
                                                    .strong()
                                                    .color(palette::STARLIGHT),
                                            );
                                            status_beacon(
                                                ui,
                                                &p.state,
                                                col,
                                                p.state == "healthy",
                                                elapsed,
                                            );
                                            if p.rescue_needed {
                                                render_chip_badge(
                                                    ui,
                                                    "熔断需人工救援",
                                                    palette::SOFT_RED,
                                                );
                                            }
                                        });
                                        ui.add_space(6.0);
                                        let fail_frac = if p.fail_threshold > 0 {
                                            (p.consecutive_failures as f32
                                                / p.fail_threshold as f32)
                                                .clamp(0.0, 1.0)
                                        } else {
                                            0.0
                                        };
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "连续失败 {}/{} · 熔断窗口拉回 {}/{}",
                                                    p.consecutive_failures,
                                                    p.fail_threshold,
                                                    p.heals_in_window,
                                                    p.max_heals_in_window
                                                ))
                                                .size(11.0)
                                                .color(palette::TEXT_SECONDARY),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(
                                                            p.last_latency_ms
                                                                .map(|m| format!("{m}ms"))
                                                                .unwrap_or_else(|| "无读数".into()),
                                                        )
                                                        .size(11.5)
                                                        .strong()
                                                        .color(col),
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(3.0);
                                        draw_aurora_progress(ui, fail_frac, col, 5.0);
                                        ui.add_space(5.0);
                                        ui.label(
                                            RichText::new(format!(
                                                "总探活 {} · 总失败 {} · 自动拉回 {} · WS 通道 {}",
                                                p.total_probes,
                                                p.total_failures,
                                                if p.auto_heal { "开" } else { "只读提案" },
                                                match p.last_ws_connected {
                                                    Some(true) => "在线",
                                                    Some(false) => "未连",
                                                    None => "未知",
                                                }
                                            ))
                                            .size(10.5)
                                            .color(palette::TEXT_MUTED),
                                        );
                                        if let Some(err) = p.last_error.as_deref() {
                                            ui.label(
                                                RichText::new(format!("最近探测: {err}"))
                                                    .size(11.0)
                                                    .color(palette::AMBER),
                                            );
                                        }
                                    });
                                ui.add_space(7.0);
                            }
                        }

                        if !dc.recent_incidents.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "最近看护事件 ({} 条)",
                                    dc.recent_incidents.len()
                                ))
                                .size(11.0)
                                .strong()
                                .color(palette::TEXT_MUTED),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("正在同步双核自愈看护状态…")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    }
                });
            });

            // ── 全宽新增：MCP Client Hub 外部服务器管理暗玻璃区 ──────────────
            ui.add_space(12.0);
            render_mcp_hub_section(ui, api, state, elapsed);
        });
}

fn render_mcp_hub_section(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let mut reconnect_id: Option<String> = None;
    let mut disconnect_id: Option<String> = None;

    glass_card(ui, Some(palette::AURORA_TEAL), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::PluginCube,
                "MCP Client Hub 外部服务器管理 (/api/harness/mcp-servers)",
                palette::AURORA_TEAL,
                elapsed,
            );
            if let Some(hub) = &state.mcp_hub {
                render_chip_badge(ui, &format!("总计 {}", hub.total), palette::STARLIGHT);
                render_chip_badge(ui, &format!("已连接 {}", hub.connected), palette::NEON_CYAN);
                let err_n = hub.error_count();
                render_chip_badge(
                    ui,
                    &format!("异常 {err_n}"),
                    if err_n > 0 {
                        palette::SOFT_RED
                    } else {
                        palette::TEXT_MUTED
                    },
                );
                render_chip_badge(ui, &format!("已断开 {}", hub.disconnected), palette::AMBER);
                render_chip_badge(ui, &format!("外部工具 {}", hub.total_tools), palette::VIOLET);
            } else if let Some(hb) = state
                .harness_status
                .as_ref()
                .and_then(|h| h.mcp_hub.as_ref())
            {
                render_chip_badge(
                    ui,
                    &format!("已连接 {}/{}", hb.connected, hb.total),
                    palette::NEON_CYAN,
                );
                render_chip_badge(ui, &format!("外部工具 {}", hb.total_tools), palette::VIOLET);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.mcp_hub_busy {
                        "同步中…"
                    } else {
                        "刷新 MCP Hub"
                    },
                    palette::AURORA_TEAL,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.mcp_hub_busy
                {
                    state.mcp_hub_busy = true;
                    state.mcp_hub_error = None;
                    api.fetch_mcp_hub_status();
                }
            });
        });

        if let Some(err) = state.mcp_hub_error.as_deref() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("MCP Hub 状态提示: {err}"))
                    .size(11.5)
                    .color(palette::AMBER),
            );
        }

        ui.add_space(8.0);

        if let Some(hub) = &state.mcp_hub {
            if hub.servers.is_empty() {
                render_empty_glass_notice(
                    ui,
                    IconKind::PluginCube,
                    "当前尚未挂载外部 MCP 服务器；接入外部 MCP Server 后可在此实时查看连接态、工具清单并一键重连或断开。",
                    palette::AURORA_TEAL,
                    elapsed,
                );
            } else {
                for row in hub.servers.chunks(2) {
                    let n = row.len().max(1);
                    ui.columns(n, |cols| {
                        for (idx, srv) in row.iter().enumerate() {
                            let st_col = match srv.status.as_str() {
                                "connected" | "online" | "ready" => palette::NEON_CYAN,
                                "connecting" | "reconnecting" => palette::ICE_BLUE,
                                "error" | "failed" => palette::SOFT_RED,
                                _ => palette::AMBER,
                            };
                            let is_connected = srv.status == "connected" || srv.status == "online";
                            Frame::NONE
                                .fill(palette::mix_color(palette::BG_INPUT, st_col, 0.05, 215))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(st_col, 118)))
                                .corner_radius(CornerRadius::same(11))
                                .inner_margin(Margin::same(11))
                                .show(&mut cols[idx], |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        let disp = if srv.name.trim().is_empty() {
                                            srv.id.as_str()
                                        } else {
                                            srv.name.as_str()
                                        };
                                        ui.label(
                                            RichText::new(disp)
                                                .size(13.0)
                                                .strong()
                                                .color(palette::STARLIGHT),
                                        );
                                        render_chip_badge(ui, &srv.transport, palette::ICE_BLUE);
                                        render_chip_badge(
                                            ui,
                                            &format!("{} 工具", srv.tool_count),
                                            palette::VIOLET,
                                        );
                                        if let Some(ms) = srv.latency_ms {
                                            render_chip_badge(
                                                ui,
                                                &format!("{ms}ms"),
                                                palette::TEXT_SECONDARY,
                                            );
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                status_beacon(
                                                    ui,
                                                    &srv.status,
                                                    st_col,
                                                    is_connected,
                                                    elapsed,
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "ID: {} · 目标: {} · 协议: {}",
                                            srv.id,
                                            srv.target.as_deref().unwrap_or("—"),
                                            srv.protocol_version.as_deref().unwrap_or("—")
                                        ))
                                        .monospace()
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
                                    );
                                    if !srv.tools.is_empty() {
                                        ui.add_space(4.0);
                                        let preview = srv
                                            .tools
                                            .iter()
                                            .take(5)
                                            .map(|t| t.name.as_str())
                                            .collect::<Vec<_>>()
                                            .join(" , ");
                                        ui.label(
                                            RichText::new(format!("已注册工具: {preview}"))
                                                .size(10.5)
                                                .color(palette::TEXT_SECONDARY),
                                        );
                                    }
                                    if let Some(err) = srv.last_error.as_deref() {
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(format!(
                                                "最近异常: {}",
                                                truncate_chars(err, 120)
                                            ))
                                            .size(10.5)
                                            .color(palette::SOFT_RED),
                                        );
                                    }
                                    ui.add_space(7.0);
                                    ui.horizontal(|ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::RefreshSync),
                                            "一键重连",
                                            palette::NEON_CYAN,
                                            !is_connected,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.mcp_hub_busy
                                        {
                                            reconnect_id = Some(srv.id.clone());
                                        }
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Close),
                                            "断开连接",
                                            palette::AMBER,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                            && !state.mcp_hub_busy
                                        {
                                            disconnect_id = Some(srv.id.clone());
                                        }
                                    });
                                });
                        }
                    });
                    ui.add_space(7.0);
                }
            }
        } else {
            render_empty_glass_notice(
                ui,
                IconKind::PluginCube,
                "点击「刷新 MCP Hub」拉取外部 MCP Client Hub 服务器清单与工具注册状态。",
                palette::AURORA_TEAL,
                elapsed,
            );
        }
    });

    if let Some(sid) = reconnect_id {
        state.mcp_hub_busy = true;
        state.mcp_hub_error = None;
        api.reconnect_mcp_server(sid);
    }
    if let Some(sid) = disconnect_id {
        state.mcp_hub_busy = true;
        state.mcp_hub_error = None;
        api.disconnect_mcp_server(sid);
    }
}

/// 原生 GPU 矢量「AgentSoul Core 双轨 DSH Turbo 拓扑星轨图」
fn paint_dualcore_topology_canvas(
    ui: &mut Ui,
    harness: Option<&HarnessStatusResponse>,
    turbo: Option<&DshTurboStatusResponse>,
    dualcore: Option<&DualCoreStatusResponse>,
    elapsed: f32,
) {
    let desired = vec2(ui.available_width().max(460.0), 206.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let p = ui.painter_at(rect);

    // 1. 深空暗玻璃底板 + 微淡正交精密网格 + 雷达同心环 + 四角校准标 + 星尘
    paint_glass_panel(
        &p,
        rect,
        14.0,
        palette::BG_DEEP,
        palette::ICE_BLUE,
        true,
    );
    paint_canvas_tech_grid(&p, rect, palette::ICE_BLUE, 28.0);
    paint_starfield_dots(&p, rect, 34, elapsed);

    let center = rect.center();
    let left_c = pos2(rect.left() + rect.width() * 0.20, center.y - 4.0);
    let right_c = pos2(rect.right() - rect.width() * 0.20, center.y - 4.0);

    // 中央与双核微淡雷达同心环
    for (k, mult) in [0.46_f32, 0.74, 1.0].into_iter().enumerate() {
        let rx = (rect.width() * 0.32 * mult).clamp(44.0, 260.0);
        let ry = (rect.height() * 0.42 * mult).clamp(26.0, 86.0);
        let a = match k {
            0 => 26_u8,
            1 => 20_u8,
            _ => 15_u8,
        };
        let pts = ellipse_pts(center + vec2(0.0, -4.0), rx, ry, 0.0, 56);
        p.add(Shape::closed_line(
            pts,
            Stroke::new(0.85_f32, palette::with_alpha(palette::ICE_BLUE, a)),
        ));
    }
    p.circle_stroke(
        left_c,
        48.0,
        Stroke::new(0.8_f32, palette::with_alpha(palette::NEON_CYAN, 26)),
    );
    p.circle_stroke(
        right_c,
        48.0,
        Stroke::new(0.8_f32, palette::with_alpha(palette::VIOLET, 26)),
    );

    let peers = dualcore.map(|d| d.peer_list()).unwrap_or_default();
    let dsh_peer = peers.first();
    let dsh_state = dsh_peer.map(|x| x.state.as_str()).unwrap_or("standby");
    let right_col = match dsh_state {
        "healthy" => palette::NEON_CYAN,
        "degraded" => palette::AMBER,
        "circuit-open" => palette::SOFT_RED,
        _ => {
            if turbo.map(|t| t.running).unwrap_or(false) {
                palette::ICE_BLUE
            } else {
                palette::VIOLET
            }
        }
    };
    let left_col = palette::NEON_CYAN;

    // 2. 双曲线二次贝塞尔能量通道（柔光外轨 + 主轨 + 8 节渐隐拖尾彗星光珠）
    let top_ctrl = pos2(center.x, center.y - 54.0);
    let bot_ctrl = pos2(center.x, center.y + 46.0);
    let start_top = left_c + vec2(36.0, -11.0);
    let end_top = right_c + vec2(-36.0, -11.0);
    let start_bot = right_c + vec2(-36.0, 11.0);
    let end_bot = left_c + vec2(36.0, 11.0);

    let top_pts = quad_bezier_points(start_top, top_ctrl, end_top, 36);
    let bot_pts = quad_bezier_points(start_bot, bot_ctrl, end_bot, 36);

    p.add(Shape::line(
        top_pts.clone(),
        Stroke::new(6.0_f32, palette::with_alpha(palette::ICE_BLUE, 20)),
    ));
    p.add(Shape::line(
        top_pts.clone(),
        Stroke::new(3.0_f32, palette::with_alpha(palette::ICE_BLUE, 46)),
    ));
    p.add(Shape::line(
        top_pts,
        Stroke::new(1.4_f32, palette::with_alpha(palette::ICE_BLUE, 185)),
    ));

    p.add(Shape::line(
        bot_pts.clone(),
        Stroke::new(6.0_f32, palette::with_alpha(right_col, 20)),
    ));
    p.add(Shape::line(
        bot_pts.clone(),
        Stroke::new(3.0_f32, palette::with_alpha(right_col, 46)),
    ));
    p.add(Shape::line(
        bot_pts,
        Stroke::new(1.4_f32, palette::with_alpha(right_col, 185)),
    ));

    // 上下双轨各 3 颗带 8 节渐隐拖尾的定向能量流光珠
    for i in 0..3 {
        let phase_top = (elapsed * 0.40 + i as f32 / 3.0).fract();
        paint_bezier_comet(
            &p,
            start_top,
            top_ctrl,
            end_top,
            phase_top,
            8,
            palette::ICE_BLUE,
            2.9,
        );
        let phase_bot = (elapsed * 0.40 + i as f32 / 3.0 + 0.16).fract();
        paint_bezier_comet(
            &p,
            start_bot,
            bot_ctrl,
            end_bot,
            phase_bot,
            8,
            right_col,
            2.9,
        );
    }

    // 3. 中央实时延迟微标（带脉冲呼吸灯）与底部看护策略微标
    let lat_ms = dsh_peer.and_then(|x| x.last_latency_ms);
    let (lat_txt, lat_col) = match lat_ms {
        Some(m) if m <= 50 => (format!("实时延迟 {m} ms · 双轨畅通"), palette::NEON_CYAN),
        Some(m) if m <= 160 => (format!("实时延迟 {m} ms · 链路平稳"), palette::ICE_BLUE),
        Some(m) => (format!("实时延迟 {m} ms · 波动关注"), palette::AMBER),
        None => ("探活心跳 · 实时监听中".to_string(), palette::ICE_BLUE),
    };
    let policy_txt = dualcore
        .and_then(|d| d.host_mutation_policy.as_deref())
        .unwrap_or("PeerWatchdog 自愈通道");
    paint_canvas_latency_badge(
        &p,
        pos2(center.x, center.y - 42.0),
        &lat_txt,
        lat_col,
        elapsed,
    );
    paint_canvas_pill(
        &p,
        pos2(center.x, center.y + 38.0),
        policy_txt,
        right_col,
    );

    // 4. 左侧发光星核：AgentSoul Core
    paint_glow_core_orb(&p, left_c, 32.0, left_col, elapsed, 0.0);
    paint_icon(&p, left_c, 22.0, IconKind::BrandOrb, palette::STARLIGHT, elapsed);
    p.text(
        left_c + vec2(0.0, 46.0),
        Align2::CENTER_TOP,
        "AgentSoul Core",
        FontId::proportional(12.5),
        palette::STARLIGHT,
    );
    let left_sub = match harness {
        Some(h) => format!("活跃 {} · 工具 {}", h.active_count, h.tool_count),
        None => "主核运行中".to_string(),
    };
    p.text(
        left_c + vec2(0.0, 63.0),
        Align2::CENTER_TOP,
        left_sub,
        FontId::proportional(10.5),
        palette::TEXT_SECONDARY,
    );

    // 5. 右侧发光星核：DSH Turbo & Host
    paint_glow_core_orb(&p, right_c, 32.0, right_col, elapsed, 1.8);
    paint_icon(
        &p,
        right_c,
        21.0,
        IconKind::DualCoreShield,
        palette::STARLIGHT,
        elapsed,
    );
    p.text(
        right_c + vec2(0.0, 46.0),
        Align2::CENTER_TOP,
        "DSH Turbo & Host",
        FontId::proportional(12.5),
        palette::STARLIGHT,
    );
    let right_sub = match turbo {
        Some(t) if t.running => format!("端口 :{} · 命中 {}", t.listen_port, t.cache_hits),
        _ => format!("看护态: {dsh_state}"),
    };
    p.text(
        right_c + vec2(0.0, 63.0),
        Align2::CENTER_TOP,
        right_sub,
        FontId::proportional(10.5),
        palette::TEXT_SECONDARY,
    );

    ui.ctx().request_repaint();
}

// ════════════════════════════════════════════════════════════════════════════
// ⑤ 跨平台联邦星图 (`Federation`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_federation_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let online_peers = state
        .fed_peers
        .iter()
        .filter(|p| p.status == "online")
        .count();

    render_panel_header(
        ui,
        IconKind::FederationMesh,
        "跨平台联邦星图",
        "多平台联邦星际节点连线画布、实时状态矩阵与跨端协作消息派发",
        palette::ROSE_GOLD,
        elapsed,
        |ui| {
            status_beacon(
                ui,
                &format!("{} 在线 / {} 节点", online_peers, state.fed_peers.len()),
                if online_peers > 0 {
                    palette::NEON_CYAN
                } else {
                    palette::VIOLET
                },
                online_peers > 0,
                elapsed,
            );
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新星图",
                palette::ICE_BLUE,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_federation_peers();
                api.fetch_federation_messages();
                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.fed_error.as_deref() {
        glass_card(ui, Some(palette::SOFT_RED), |ui| {
            ui.horizontal(|ui| {
                render_inline_icon(ui, IconKind::Error, 14.0, palette::SOFT_RED, elapsed);
                ui.label(
                    RichText::new(format!("联邦接口异常: {err}"))
                        .size(12.0)
                        .color(palette::SOFT_RED),
                );
            });
        });
        ui.add_space(8.0);
    }

    ScrollArea::vertical()
        .id_salt("federation_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部全宽原生 GPU 矢量「多平台联邦星际节点连线画布」 ────────
            glass_card(ui, Some(palette::VIOLET), |ui| {
                ui.horizontal(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Galaxy,
                        "多平台联邦星际节点拓扑（点击任意节点切换目标与信箱）",
                        palette::VIOLET,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        render_chip_badge(
                            ui,
                            &format!("当前目标: {}", state.fed_target),
                            palette::NEON_CYAN,
                        );
                    });
                });
                ui.add_space(8.0);
                if let Some(peer_id) = draw_federation_star_map(
                    ui,
                    &state.fed_peers,
                    &state.fed_target,
                    elapsed,
                ) {
                    state.fed_target = peer_id.clone();
                    state.fed_inbox_peer = peer_id.clone();
                    api.fetch_federation_inbox(peer_id);
                }
            });

            ui.add_space(12.0);

            // ── 下方左右双栏：左 = 节点状态卡片列表，右 = 派发台 + 实时收件箱 ──
            let total_w = ui.available_width();
            let left_w = (total_w * 0.42).max(290.0);
            let right_w = (total_w - left_w - 14.0).max(320.0);

            ui.horizontal_top(|ui| {
                // 左栏：联邦节点矩阵卡片列表
                ui.allocate_ui_with_layout(vec2(left_w, 520.0), Layout::top_down(Align::LEFT), |ui| {
                    render_section_title(
                        ui,
                        IconKind::FederationMesh,
                        "联邦节点矩阵",
                        palette::ROSE_GOLD,
                        elapsed,
                    );
                    ui.add_space(8.0);

                    let defaults = [
                        ("dsh", "DSH", "ws-push"),
                        ("antigravity", "Antigravity", "mcp-inbox"),
                        ("claude-code", "Claude Code", "mcp-inbox"),
                        ("codex", "Codex", "mcp-inbox"),
                        ("zcode", "ZCode", "mcp-inbox"),
                        ("aurabot", "Aurabot", "builtin"),
                    ];
                    let mut clicked_peer: Option<String> = None;

                    for (id, fallback_label, fallback_tr) in defaults {
                        let peer = state
                            .fed_peers
                            .iter()
                            .find(|x| x.id == id || x.platform == id);
                        let status = peer.map(|x| x.status.as_str()).unwrap_or("offline");
                        let label = peer
                            .map(|x| x.label.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(fallback_label);
                        let transport = peer
                            .map(|x| x.transport.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(fallback_tr);
                        let unread = peer.map(|x| x.unread_count).unwrap_or(0);
                        let is_sel = state.fed_target == id;
                        let col = match status {
                            "online" => palette::NEON_CYAN,
                            "standby" => palette::ICE_BLUE,
                            _ => palette::TEXT_MUTED,
                        };

                        glass_card(
                            ui,
                            Some(if is_sel { palette::ROSE_GOLD } else { col }),
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(label)
                                                    .size(13.0)
                                                    .strong()
                                                    .color(palette::STARLIGHT),
                                            );
                                            render_chip_badge(ui, transport, palette::VIOLET);
                                            if unread > 0 {
                                                render_chip_badge(
                                                    ui,
                                                    &format!("未读 {unread}"),
                                                    palette::AMBER,
                                                );
                                            }
                                        });
                                        ui.label(
                                            RichText::new(format!(
                                                "ID: {id} · 最近活跃 {}",
                                                peer.and_then(|x| x.last_seen_at.as_deref())
                                                    .unwrap_or("—")
                                            ))
                                            .size(10.5)
                                            .color(palette::TEXT_MUTED),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::ChevronRight),
                                            if is_sel { "已选中" } else { "选定" },
                                            col,
                                            is_sel,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            clicked_peer = Some(id.to_string());
                                        }
                                        status_beacon(
                                            ui,
                                            match status {
                                                "online" => "在线",
                                                "standby" => "待命",
                                                _ => "离线",
                                            },
                                            col,
                                            status == "online",
                                            elapsed,
                                        );
                                    });
                                });
                            },
                        );
                        ui.add_space(6.0);
                    }

                    if let Some(pid) = clicked_peer {
                        state.fed_target = pid.clone();
                        state.fed_inbox_peer = pid.clone();
                        api.fetch_federation_inbox(pid);
                    }
                });

                ui.add_space(14.0);

                // 右栏：跨平台消息派发台 + 实时收件箱
                ui.allocate_ui_with_layout(vec2(right_w, 520.0), Layout::top_down(Align::LEFT), |ui| {
                    // 派发台
                    glass_card(ui, Some(palette::NEON_CYAN), |ui| {
                        render_section_title(
                            ui,
                            IconKind::Butterfly,
                            "跨平台消息派发台 (POST /api/federation/send)",
                            palette::NEON_CYAN,
                            elapsed,
                        );
                        ui.add_space(8.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("目标:").size(11.5).color(palette::TEXT_MUTED));
                            for t in [
                                "dsh",
                                "antigravity",
                                "claude-code",
                                "codex",
                                "zcode",
                                "broadcast",
                            ] {
                                let act = state.fed_target == t;
                                if filter_chip(ui, t, None, act, palette::NEON_CYAN, elapsed)
                                    .clicked()
                                {
                                    state.fed_target = t.to_string();
                                }
                            }
                        });
                        ui.add_space(5.0);

                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("类型:").size(11.5).color(palette::TEXT_MUTED));
                            for k in ["message", "task", "handoff", "event"] {
                                let act = state.fed_kind == k;
                                if filter_chip(ui, k, None, act, palette::ICE_BLUE, elapsed)
                                    .clicked()
                                {
                                    state.fed_kind = k.to_string();
                                }
                            }
                            ui.add_space(8.0);
                            ui.label(RichText::new("优先级:").size(11.5).color(palette::TEXT_MUTED));
                            for pr in ["normal", "high", "urgent"] {
                                let act = state.fed_priority == pr;
                                let c = match pr {
                                    "urgent" => palette::SOFT_RED,
                                    "high" => palette::AMBER,
                                    _ => palette::VIOLET,
                                };
                                if filter_chip(ui, pr, None, act, c, elapsed).clicked() {
                                    state.fed_priority = pr.to_string();
                                }
                            }
                        });

                        ui.add_space(8.0);
                        // 目标工作区 (workspace) 与目标会话 ID (sessionId) 自愈投递配置
                        ui.columns(2, |cols| {
                            cols[0].add(
                                egui::TextEdit::singleline(&mut state.fed_workspace)
                                    .hint_text("目标工作区 workspace（可选，留空由对端自动匹配）")
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(10, 6)),
                            );
                            cols[1].add(
                                egui::TextEdit::singleline(&mut state.fed_session_id)
                                    .hint_text("目标会话 ID sessionId（留空或失效自动自愈拉起）")
                                    .desired_width(f32::INFINITY)
                                    .margin(Margin::symmetric(10, 6)),
                            );
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            toggle_pill_switch(
                                ui,
                                &mut state.fed_auto_spawn_session,
                                "找不到 ID 自动拉起新会话",
                                palette::NEON_CYAN,
                            );
                            render_chip_badge(
                                ui,
                                if state.fed_auto_spawn_session {
                                    "自愈模式: 失效自动新建会话"
                                } else {
                                    "严格模式: 仅投递既有会话"
                                },
                                if state.fed_auto_spawn_session {
                                    palette::NEON_CYAN
                                } else {
                                    palette::AMBER
                                },
                            );
                        });

                        ui.add_space(7.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut state.fed_title)
                                .hint_text("消息标题 (title)…")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        );
                        ui.add_space(5.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut state.fed_body)
                                .hint_text("消息正文 (body)，支持任务派发、交接或协作通知（自动通过宪章脱敏闸）…")
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 8)),
                        );
                        ui.add_space(8.0);

                        ui.horizontal_wrapped(|ui| {
                            let can_send = !state.fed_sending
                                && (!state.fed_title.trim().is_empty()
                                    || !state.fed_body.trim().is_empty());
                            if action_pill_button(
                                ui,
                                Some(IconKind::Sparkles),
                                if state.fed_sending {
                                    "自愈投递中…"
                                } else {
                                    "自愈直投会话"
                                },
                                palette::NEON_CYAN,
                                can_send,
                                elapsed,
                            )
                            .clicked()
                                && can_send
                            {
                                state.fed_sending = true;
                                let mut obj = serde_json::Map::new();
                                obj.insert("host".into(), serde_json::json!(state.fed_target));
                                obj.insert("toPeer".into(), serde_json::json!(state.fed_target));
                                obj.insert("kind".into(), serde_json::json!(state.fed_kind));
                                obj.insert("priority".into(), serde_json::json!(state.fed_priority));
                                obj.insert(
                                    "autoHeal".into(),
                                    serde_json::json!(state.fed_auto_spawn_session),
                                );
                                obj.insert(
                                    "autoSpawnSession".into(),
                                    serde_json::json!(state.fed_auto_spawn_session),
                                );
                                if !state.fed_workspace.trim().is_empty() {
                                    obj.insert(
                                        "workspace".into(),
                                        serde_json::json!(state.fed_workspace.trim()),
                                    );
                                }
                                if !state.fed_session_id.trim().is_empty() {
                                    obj.insert(
                                        "sessionId".into(),
                                        serde_json::json!(state.fed_session_id.trim()),
                                    );
                                }
                                if !state.fed_title.trim().is_empty() {
                                    obj.insert(
                                        "title".into(),
                                        serde_json::json!(state.fed_title.trim()),
                                    );
                                }
                                let text_body = if !state.fed_body.trim().is_empty() {
                                    state.fed_body.trim()
                                } else {
                                    state.fed_title.trim()
                                };
                                obj.insert("text".into(), serde_json::json!(text_body));
                                obj.insert("body".into(), serde_json::json!(text_body));
                                api.deliver_federation_session(Value::Object(obj));
                            }

                            if action_pill_button(
                                ui,
                                Some(IconKind::Butterfly),
                                if state.fed_sending {
                                    "投递中…"
                                } else {
                                    "发送跨平台消息"
                                },
                                palette::ICE_BLUE,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && can_send
                            {
                                state.fed_sending = true;
                                let mut body_out = state.fed_body.trim().to_string();
                                let mut meta_parts: Vec<String> = Vec::new();
                                if !state.fed_workspace.trim().is_empty() {
                                    meta_parts.push(format!(
                                        "workspace={}",
                                        state.fed_workspace.trim()
                                    ));
                                }
                                if !state.fed_session_id.trim().is_empty() {
                                    meta_parts.push(format!(
                                        "sessionId={}",
                                        state.fed_session_id.trim()
                                    ));
                                }
                                if !meta_parts.is_empty() {
                                    meta_parts.push(format!(
                                        "autoSpawn={}",
                                        state.fed_auto_spawn_session
                                    ));
                                    let prefix = format!("[deliver: {}]", meta_parts.join(" ; "));
                                    if body_out.is_empty() {
                                        body_out = prefix;
                                    } else {
                                        body_out = format!("{prefix}\n{body_out}");
                                    }
                                }
                                api.send_federation_message(FederationSendRequest {
                                    from_peer: "agent-soul".to_string(),
                                    to_peer: state.fed_target.clone(),
                                    kind: state.fed_kind.clone(),
                                    priority: state.fed_priority.clone(),
                                    title: state.fed_title.trim().to_string(),
                                    body: body_out,
                                });
                            }
                        });

                        if let Some(deliv) = &state.fed_last_deliver {
                            ui.add_space(7.0);
                            let col = if deliv.ok && deliv.delivered {
                                palette::NEON_CYAN
                            } else if deliv.queued_to_inbox {
                                palette::ICE_BLUE
                            } else {
                                palette::AMBER
                            };
                            Frame::NONE
                                .fill(palette::mix_color(palette::BG_INPUT, col, 0.10, 220))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 140)))
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        render_chip_badge(
                                            ui,
                                            if deliv.healed {
                                                "自愈拉起新会话"
                                            } else if deliv.delivered {
                                                "直投送达"
                                            } else if deliv.queued_to_inbox {
                                                "离线入信箱"
                                            } else {
                                                "投递回执"
                                            },
                                            col,
                                        );
                                        if let Some(sid) = deliv.resolved_session_id.as_deref() {
                                            render_chip_badge(
                                                ui,
                                                &format!("承接会话 {sid}"),
                                                palette::STARLIGHT,
                                            );
                                        }
                                        if let Some(ch) = deliv.channel.as_deref() {
                                            render_chip_badge(ui, ch, palette::VIOLET);
                                        }
                                        if let Some(reason) = deliv.heal_reason.as_deref() {
                                            ui.label(
                                                RichText::new(reason)
                                                    .size(11.0)
                                                    .color(palette::TEXT_SECONDARY),
                                            );
                                        }
                                    });
                                });
                        }
                    });

                    ui.add_space(10.0);

                    // 实时收件箱与消息流
                    glass_card(ui, Some(palette::ICE_BLUE), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_section_title(
                                ui,
                                IconKind::Layers,
                                "实时收件箱与联邦消息流",
                                palette::ICE_BLUE,
                                elapsed,
                            );
                            ui.add_space(8.0);
                            if filter_chip(
                                ui,
                                "全网消息",
                                Some(state.fed_messages.len() as u64),
                                !state.fed_show_inbox_only,
                                palette::ICE_BLUE,
                                elapsed,
                            )
                            .clicked()
                            {
                                state.fed_show_inbox_only = false;
                                api.fetch_federation_messages();
                            }
                            if filter_chip(
                                ui,
                                &format!("{} 节点信箱", state.fed_inbox_peer),
                                Some(state.fed_inbox.len() as u64),
                                state.fed_show_inbox_only,
                                palette::VIOLET,
                                elapsed,
                            )
                            .clicked()
                            {
                                state.fed_show_inbox_only = true;
                                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
                            }
                        });
                        ui.add_space(8.0);

                        let list = if state.fed_show_inbox_only {
                            &state.fed_inbox
                        } else {
                            &state.fed_messages
                        };

                        ScrollArea::vertical()
                            .id_salt("fed_inbox_stream_scroll")
                            .max_height(260.0)
                            .auto_shrink([false; 2])
                            .show(ui, |ui| {
                                if list.is_empty() {
                                    ui.label(
                                        RichText::new("当前视图暂无跨平台消息，可在上方直接派发测试。")
                                            .size(11.5)
                                            .color(palette::TEXT_MUTED),
                                    );
                                } else {
                                    for m in list.iter().rev() {
                                        let st_col = if m.status.contains("ws") {
                                            palette::NEON_CYAN
                                        } else {
                                            palette::ICE_BLUE
                                        };
                                        Frame::NONE
                                            .fill(palette::with_alpha(palette::BG_INPUT, 195))
                                            .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
                                            .corner_radius(CornerRadius::same(10))
                                            .inner_margin(Margin::symmetric(10, 8))
                                            .show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    render_chip_badge(
                                                        ui,
                                                        &m.from_peer,
                                                        palette::VIOLET,
                                                    );
                                                    render_inline_icon(
                                                        ui,
                                                        IconKind::ChevronRight,
                                                        11.0,
                                                        palette::TEXT_MUTED,
                                                        elapsed,
                                                    );
                                                    render_chip_badge(
                                                        ui,
                                                        &m.to_peer,
                                                        palette::NEON_CYAN,
                                                    );
                                                    render_chip_badge(
                                                        ui,
                                                        &m.kind,
                                                        palette::ICE_BLUE,
                                                    );
                                                    render_chip_badge(ui, &m.status, st_col);
                                                    ui.label(
                                                        RichText::new(&m.created_at)
                                                            .size(10.0)
                                                            .color(palette::TEXT_MUTED),
                                                    );
                                                });
                                                if !m.title.is_empty() {
                                                    ui.add_space(3.0);
                                                    ui.label(
                                                        RichText::new(&m.title)
                                                            .strong()
                                                            .size(12.5)
                                                            .color(palette::STARLIGHT),
                                                    );
                                                }
                                                if !m.body.is_empty() {
                                                    ui.label(
                                                        RichText::new(&m.body)
                                                            .size(11.5)
                                                            .color(palette::TEXT_SECONDARY),
                                                    );
                                                }
                                            });
                                        ui.add_space(5.0);
                                    }
                                }
                            });
                    });
                });
            });
        });
}

fn draw_federation_star_map(
    ui: &mut Ui,
    peers: &[FederationPeer],
    selected_target: &str,
    elapsed: f32,
) -> Option<String> {
    let desired = vec2(ui.available_width().max(480.0), 258.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let p = ui.painter_at(rect);

    paint_glass_panel(&p, rect, 14.0, palette::BG_DEEP, palette::VIOLET, true);
    paint_canvas_tech_grid(&p, rect, palette::VIOLET, 34.0);
    paint_starfield_dots(&p, rect, 44, elapsed);

    let center = rect.center();
    let rx = (rect.width() * 0.365).clamp(124.0, 358.0);
    let ry = (rect.height() * 0.365).clamp(74.0, 96.0);

    // 1. 3 圈极淡星际雷达同心环 + 极淡十字经纬细线 + 慢旋柔光雷达扫描扇叶
    let radar_rings: [(f32, Color32, u8, f32); 3] = [
        (0.38, palette::NEON_CYAN, 36, 0.85),
        (0.69, palette::ICE_BLUE, 34, 0.90),
        (1.00, palette::VIOLET, 52, 1.05),
    ];
    for (scale, col, alpha, width) in radar_rings {
        let pts = ellipse_pts(center, rx * scale, ry * scale, 0.0, 64);
        p.add(Shape::closed_line(
            pts,
            Stroke::new(width, palette::with_alpha(col, alpha)),
        ));
    }
    // 十字星际坐标微线
    p.line_segment(
        [pos2(center.x - rx * 1.06, center.y), pos2(center.x + rx * 1.06, center.y)],
        Stroke::new(0.7_f32, palette::with_alpha(palette::ICE_BLUE, 20)),
    );
    p.line_segment(
        [pos2(center.x, center.y - ry * 1.08), pos2(center.x, center.y + ry * 1.08)],
        Stroke::new(0.7_f32, palette::with_alpha(palette::ICE_BLUE, 20)),
    );
    // 外圈 24 道极淡星际雷达刻度
    for i in 0..24 {
        let th = (i as f32 / 24.0) * TAU + elapsed * 0.04;
        let len = if i % 6 == 0 { 0.055 } else { 0.025 };
        let p0 = pos2(center.x + th.cos() * rx * (1.0 - len), center.y + th.sin() * ry * (1.0 - len));
        let p1 = pos2(center.x + th.cos() * rx * (1.0 + len), center.y + th.sin() * ry * (1.0 + len));
        p.line_segment(
            [p0, p1],
            Stroke::new(0.8_f32, palette::with_alpha(palette::VIOLET, if i % 6 == 0 { 52 } else { 26 })),
        );
    }
    // 柔和旋转雷达扫描扇叶（Mesh 径向+角向羽化，零生硬边）
    {
        let sweep_head = elapsed * 0.42;
        let sweep_span = 0.72_f32;
        let segs = 14usize;
        let mut sweep = Mesh::default();
        sweep.vertices.push(Vertex {
            pos: center,
            uv: WHITE_UV,
            color: palette::with_alpha(palette::NEON_CYAN, 20),
        });
        for s in 0..=segs {
            let f = s as f32 / segs as f32;
            let th = sweep_head - sweep_span * (1.0 - f);
            let edge_a = (f.powf(1.8) * 18.0) as u8;
            sweep.vertices.push(Vertex {
                pos: pos2(center.x + th.cos() * rx, center.y + th.sin() * ry),
                uv: WHITE_UV,
                color: palette::with_alpha(palette::ICE_BLUE, edge_a),
            });
            if s > 0 {
                sweep.add_triangle(0, s as u32, (s + 1) as u32);
            }
        }
        p.add(Shape::mesh(sweep));
        let head_p = pos2(center.x + sweep_head.cos() * rx, center.y + sweep_head.sin() * ry);
        p.line_segment(
            [center, head_p],
            Stroke::new(1.0_f32, palette::with_alpha(palette::NEON_CYAN, 48)),
        );
    }

    let defaults = [
        ("dsh", "DSH"),
        ("antigravity", "Antigravity"),
        ("claude-code", "Claude Code"),
        ("codex", "Codex"),
        ("zcode", "ZCode"),
        ("aurabot", "Aurabot"),
    ];

    let mut clicked = None;
    let mut any_node_hovered = false;
    let ptr_pos = ui.ctx().pointer_latest_pos();

    for (idx, (id, fallback_label)) in defaults.iter().enumerate() {
        let angle = -FRAC_PI_2 + (idx as f32 / defaults.len() as f32) * TAU;
        let node_p = pos2(center.x + angle.cos() * rx, center.y + angle.sin() * ry);
        let peer_info = peers.iter().find(|x| x.id == *id || x.platform == *id);
        let status = peer_info.map(|x| x.status.as_str()).unwrap_or("offline");
        let unread = peer_info.map(|x| x.unread_count).unwrap_or(0);
        let label = peer_info
            .map(|x| x.label.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(*fallback_label);

        let col = match status {
            "online" => palette::NEON_CYAN,
            "standby" => palette::ICE_BLUE,
            _ => palette::TEXT_MUTED,
        };
        let is_sel = selected_target == *id;
        let is_hovered = ptr_pos.map(|pos| pos.distance(node_p) <= 26.0).unwrap_or(false);
        if is_hovered {
            any_node_hovered = true;
        }

        // 微弧二次贝塞尔星桥：在线/待机/选中节点带多层柔辉与 6 节拖尾定向光珠；离线柔虚线
        let delta = node_p - center;
        let perp = vec2(-delta.y, delta.x);
        let perp_n = if perp.length() > 1.0 {
            perp / perp.length()
        } else {
            vec2(0.0, 1.0)
        };
        let curve_sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
        let ctrl = center.lerp(node_p, 0.5) + perp_n * (14.0 * curve_sign);

        if status == "online" || status == "standby" || is_sel {
            let bridge_pts = quad_bezier_points(center, ctrl, node_p, 24);
            let line_a = if status == "online" || is_sel { 172 } else { 96 };
            p.add(Shape::line(
                bridge_pts.clone(),
                Stroke::new(4.8_f32, palette::with_alpha(col, 24)),
            ));
            p.add(Shape::line(
                bridge_pts,
                Stroke::new(
                    if is_sel || is_hovered { 2.0_f32 } else { 1.35_f32 },
                    palette::with_alpha(col, line_a),
                ),
            ));
            let bead_count = if status == "online" { 2 } else { 1 };
            for b in 0..bead_count {
                let flow = (elapsed * 0.48 + idx as f32 * 0.17 + b as f32 * 0.5).fract();
                paint_bezier_comet(&p, center, ctrl, node_p, flow, 6, col, 2.5);
            }
        } else {
            paint_dashed_line(
                &p,
                center,
                node_p,
                5.0,
                5.0,
                Stroke::new(1.0_f32, palette::with_alpha(palette::TEXT_MUTED, 76)),
            );
        }

        // 2. 在线/选中节点发光脉冲波纹（2 道平滑扩散平方衰减波纹）
        let r = if is_sel {
            15.5
        } else if is_hovered {
            14.0
        } else {
            12.2
        };
        if status == "online" || is_sel {
            for k in 0..2 {
                let wave = (elapsed * 0.52 + idx as f32 * 0.19 + k as f32 * 0.5).fract();
                let wr = r * (1.05 + wave * 1.65);
                let wa = ((1.0 - wave).powf(2.0) * if is_sel { 130.0 } else { 95.0 }) as u8;
                if wa > 2 {
                    p.circle_stroke(node_p, wr, Stroke::new(1.25_f32, palette::with_alpha(col, wa)));
                }
            }
            let pulse = 0.5 + 0.5 * (elapsed * 2.8 + idx as f32).sin();
            p.circle_filled(
                node_p,
                r * (1.72 + pulse * 0.24),
                palette::with_alpha(col, if is_sel { 52 } else { 30 }),
            );
        } else if is_hovered {
            p.circle_filled(node_p, r * 1.55, palette::with_alpha(col, 34));
        }

        // 立体节点球芯 + 亮高光点
        p.circle_filled(node_p, r, palette::BG_CARD);
        p.circle_filled(node_p, r * 0.85, palette::mix_color(palette::BG_CARD, col, 0.22, 232));
        p.circle_stroke(
            node_p,
            r,
            Stroke::new(if is_sel { 2.2_f32 } else { 1.4_f32 }, col),
        );
        p.circle_filled(node_p, 4.4, col);
        p.circle_filled(node_p + vec2(-1.2, -1.2), 1.6, palette::STARLIGHT);

        if unread > 0 {
            let badge_c = node_p + vec2(r * 0.92, -r * 0.92);
            p.circle_filled(badge_c, 9.6, palette::with_alpha(palette::AMBER, 52));
            p.circle_filled(badge_c, 7.8, palette::AMBER);
            p.text(
                badge_c,
                Align2::CENTER_CENTER,
                format!("{unread}"),
                FontId::proportional(9.5),
                palette::BG_VOID,
            );
        }

        p.text(
            node_p + vec2(0.0, r + 8.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(11.2),
            if is_sel || status == "online" || is_hovered {
                palette::STARLIGHT
            } else {
                palette::TEXT_SECONDARY
            },
        );

        if resp.clicked() && is_hovered {
            clicked = Some((*id).to_string());
        }
    }

    if any_node_hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    // 3. 中心 AgentSoul Hub 体积多环辉光 + 双层反向慢旋星盘环
    let hub_r = 27.0_f32;
    let hub_breathe = 1.0 + 0.05 * (elapsed * 2.1).sin();
    for i in (0..12).rev() {
        let t = i as f32 / 11.0;
        let gr = hub_r * (0.65 + t * 2.25) * hub_breathe;
        let col = if t < 0.45 {
            palette::mix_color(palette::NEON_CYAN, palette::VIOLET, t / 0.45, 255)
        } else {
            palette::mix_color(palette::VIOLET, palette::AURORA_INDIGO, (t - 0.45) / 0.55, 255)
        };
        let a = ((1.0 - t).powf(2.3) * 28.0).clamp(1.0, 30.0) as u8;
        p.circle_filled(center, gr, palette::with_alpha(col, a));
    }
    // 反向双层星盘短弧环
    let rot_a = elapsed * 0.32;
    let rot_b = -elapsed * 0.24;
    for s in 0..6 {
        let a0 = rot_a + s as f32 * (TAU / 6.0);
        paint_arc_line(
            &p,
            center,
            hub_r * 1.48,
            a0,
            a0 + 0.52,
            8,
            Stroke::new(1.1_f32, palette::with_alpha(palette::NEON_CYAN, 118)),
        );
    }
    for s in 0..8 {
        let a0 = rot_b + s as f32 * (TAU / 8.0);
        paint_arc_line(
            &p,
            center,
            hub_r * 1.24,
            a0,
            a0 + 0.36,
            6,
            Stroke::new(1.0_f32, palette::with_alpha(palette::VIOLET, 132)),
        );
    }
    paint_glow_core_orb(&p, center, hub_r, palette::VIOLET, elapsed, 0.6);
    paint_icon(&p, center, 19.0, IconKind::BrandOrb, palette::STARLIGHT, elapsed);
    paint_canvas_pill(
        &p,
        center + vec2(0.0, 44.0),
        "AgentSoul Hub",
        palette::VIOLET,
    );

    ui.ctx().request_repaint();
    clicked
}

// ════════════════════════════════════════════════════════════════════════════
// 内部高定墨曜极光组件 & 矢量绘制辅助
// ════════════════════════════════════════════════════════════════════════════

/// 左侧带 3px 语义色发光竖条的高定暗玻璃卡片（用于 ECHO 命中卡、《墨》条目流、HMM 5 态窗口卡）。
fn render_semantic_accent_card(
    ui: &mut Ui,
    accent: Color32,
    highlighted: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 19,
            right: 14,
            top: 12,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let cr = CornerRadius::same(13);
    let tint = if highlighted { 0.09 } else { 0.045 };
    let fill = palette::mix_color(palette::BG_CARD, accent, tint, if highlighted { 236 } else { 226 });
    let border_col = palette::mix_color(
        palette::BORDER_GLASS,
        accent,
        if highlighted { 0.72 } else { 0.36 },
        if highlighted { 195 } else { 138 },
    );

    let mut shapes = Vec::with_capacity(8);
    // 1. 柔和深空底投影
    shapes.push(Shape::rect_filled(
        rect.expand2(vec2(1.0, 1.8)).translate(vec2(0.0, 2.2)),
        CornerRadius::same(14),
        Color32::from_rgba_unmultiplied(2, 4, 10, 84),
    ));
    // 2. 主体暗玻璃底
    shapes.push(Shape::rect_filled(rect, cr, fill));
    // 3. 顶部微光高光丝
    if rect.width() > 36.0 {
        let inset = 16.0_f32.min(rect.width() * 0.18);
        shapes.push(Shape::line_segment(
            [
                pos2(rect.left() + inset, rect.top() + 1.0),
                pos2(rect.right() - inset, rect.top() + 1.0),
            ],
            Stroke::new(
                1.0_f32,
                palette::mix_color(palette::STARLIGHT, accent, 0.45, if highlighted { 112 } else { 64 }),
            ),
        ));
    }
    // 4. 外描边
    shapes.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(if highlighted { 1.25_f32 } else { 1.0_f32 }, border_col),
        StrokeKind::Inside,
    ));
    // 5. 左侧 3px 语义色发光光条（外柔光晕 + 3px 实心语义光条 + 中央月白微高光芯）
    if rect.height() > 16.0 {
        let bar_top = rect.top() + 8.0;
        let bar_bot = rect.bottom() - 8.0;
        let bar_rect = Rect::from_min_max(pos2(rect.left() + 4.5, bar_top), pos2(rect.left() + 7.5, bar_bot));
        shapes.push(Shape::rect_filled(
            bar_rect.expand2(vec2(2.2, 2.0)),
            CornerRadius::same(4),
            palette::with_alpha(accent, if highlighted { 64 } else { 38 }),
        ));
        shapes.push(Shape::rect_filled(bar_rect, CornerRadius::same(2), accent));
        let core_h = (bar_bot - bar_top) * 0.46;
        let core_rect = Rect::from_center_size(bar_rect.center(), vec2(1.2, core_h.max(4.0)));
        shapes.push(Shape::rect_filled(
            core_rect,
            CornerRadius::same(1),
            palette::with_alpha(palette::STARLIGHT, if highlighted { 165 } else { 110 }),
        ));
    }
    ui.painter().set(bg_slot, Shape::Vec(shapes));
}

/// HMM 5 态窗口高对比发光状态徽章（让已装载 / 维持零重复 / 阶段更新一目了然）。
fn render_hmm_phase_glow_badge(ui: &mut Ui, phase: HmmWindowPhase, elapsed: f32) {
    let col = phase.color();
    let short_zh = match phase {
        HmmWindowPhase::Observing => "观察中",
        HmmWindowPhase::Loaded => "已装载",
        HmmWindowPhase::Held => "维持零重复",
        HmmWindowPhase::Updated => "阶段更新",
        HmmWindowPhase::Unloaded => "已回收",
    };
    let code_en = match phase {
        HmmWindowPhase::Observing => "observing",
        HmmWindowPhase::Loaded => "loaded",
        HmmWindowPhase::Held => "held",
        HmmWindowPhase::Updated => "updated",
        HmmWindowPhase::Unloaded => "unloaded",
    };
    let text = format!("{short_zh} · {code_en}");
    let galley = ui
        .painter()
        .layout_no_wrap(text, FontId::proportional(11.5), palette::STARLIGHT);
    let w = (26.0 + galley.size().x + 12.0).ceil();
    let h = 26.0_f32;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(13);
        let active_pulse = matches!(
            phase,
            HmmWindowPhase::Loaded | HmmWindowPhase::Updated | HmmWindowPhase::Held
        );
        let pulse = 0.55 + 0.45 * (elapsed * 3.0).sin().abs();

        // 外柔发光晕
        p.rect_filled(
            rect.expand(1.6),
            CornerRadius::same(14),
            palette::with_alpha(col, if active_pulse { (42.0 * pulse) as u8 } else { 22 }),
        );
        p.rect_filled(
            rect,
            cr,
            palette::mix_color(palette::BG_CARD, col, 0.24, 240),
        );
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.25_f32, palette::with_alpha(col, 215)),
            StrokeKind::Inside,
        );
        // 左侧双层脉冲状态灯
        let dc = pos2(rect.left() + 13.5, rect.center().y);
        if active_pulse {
            p.circle_filled(dc, 5.2 + pulse * 2.2, palette::with_alpha(col, (78.0 * pulse) as u8));
        } else {
            p.circle_filled(dc, 5.0, palette::with_alpha(col, 42));
        }
        p.circle_filled(dc, 3.1, col);
        p.circle_filled(dc + vec2(-0.8, -0.8), 1.1, palette::STARLIGHT);

        p.galley(
            pos2(rect.left() + 23.0, rect.center().y - galley.size().y * 0.5),
            galley,
            palette::STARLIGHT,
        );
    }
}

/// HMM 5 态生命周期阶段进度点阵（直观展示当前会话处于 5 态演进中的精确阶段）。
fn paint_hmm_phase_dot_matrix(ui: &mut Ui, phase: HmmWindowPhase, elapsed: f32) {
    let stages: [(HmmWindowPhase, &str); 5] = [
        (HmmWindowPhase::Observing, "观察中"),
        (HmmWindowPhase::Loaded, "已装载"),
        (HmmWindowPhase::Held, "维持零重复"),
        (HmmWindowPhase::Updated, "阶段更新"),
        (HmmWindowPhase::Unloaded, "已回收"),
    ];
    let cur_idx = match phase {
        HmmWindowPhase::Observing => 0usize,
        HmmWindowPhase::Loaded => 1,
        HmmWindowPhase::Held => 2,
        HmmWindowPhase::Updated => 3,
        HmmWindowPhase::Unloaded => 4,
    };

    let avail_w = ui.available_width().max(260.0);
    let (rect, _) = ui.allocate_exact_size(vec2(avail_w, 30.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    let cr = CornerRadius::same(9);
    p.rect_filled(rect, cr, palette::with_alpha(palette::BG_INPUT, 182));
    p.rect_stroke(
        rect,
        cr,
        Stroke::new(0.85_f32, palette::with_alpha(phase.color(), 58)),
        StrokeKind::Inside,
    );

    let pad_x = 34.0_f32;
    let span = (rect.width() - pad_x * 2.0).max(80.0);
    let dot_y = rect.top() + 10.5;
    let label_y = rect.bottom() - 7.5;
    let pulse = 0.55 + 0.45 * (elapsed * 3.2).sin().abs();

    let mut centers = [Pos2::ZERO; 5];
    for (i, slot) in centers.iter_mut().enumerate() {
        let tx = i as f32 / 4.0;
        *slot = pos2(rect.left() + pad_x + span * tx, dot_y);
    }

    // 连接线
    for i in 0..4 {
        let reached = i < cur_idx;
        let line_col = if reached {
            palette::with_alpha(stages[i + 1].0.color(), 135)
        } else {
            palette::with_alpha(palette::BORDER_GLASS, 115)
        };
        p.line_segment(
            [centers[i] + vec2(6.5, 0.0), centers[i + 1] - vec2(6.5, 0.0)],
            Stroke::new(if reached { 1.4_f32 } else { 1.0_f32 }, line_col),
        );
    }

    // 5 个阶段点阵节点与中文短标签
    for (i, (st, lbl)) in stages.iter().enumerate() {
        let c = centers[i];
        let scol = st.color();
        if i == cur_idx {
            p.circle_filled(c, 7.6 + pulse * 2.0, palette::with_alpha(scol, (58.0 * pulse) as u8));
            p.circle_filled(c, 4.4, scol);
            p.circle_filled(c, 1.9, palette::STARLIGHT);
            p.text(
                pos2(c.x, label_y),
                Align2::CENTER_CENTER,
                *lbl,
                FontId::proportional(9.8),
                scol,
            );
        } else if i < cur_idx {
            p.circle_filled(c, 3.6, palette::with_alpha(scol, 185));
            p.circle_filled(c, 1.4, palette::with_alpha(palette::STARLIGHT, 175));
            p.text(
                pos2(c.x, label_y),
                Align2::CENTER_CENTER,
                *lbl,
                FontId::proportional(9.3),
                palette::TEXT_SECONDARY,
            );
        } else {
            p.circle_filled(c, 3.4, palette::BG_VOID);
            p.circle_stroke(
                c,
                3.4,
                Stroke::new(1.0_f32, palette::with_alpha(palette::TEXT_MUTED, 125)),
            );
            p.text(
                pos2(c.x, label_y),
                Align2::CENTER_CENTER,
                *lbl,
                FontId::proportional(9.2),
                palette::TEXT_MUTED,
            );
        }
    }
}

/// 在双核拓扑与联邦星图画布上绘制极淡精密正交网格与四角校准短标。
fn paint_canvas_tech_grid(painter: &Painter, rect: Rect, accent: Color32, step: f32) {
    let grid_col = palette::with_alpha(accent, 13);
    let inner = rect.shrink(6.0);
    let mut x = inner.left() + step;
    while x < inner.right() {
        painter.line_segment(
            [pos2(x, inner.top()), pos2(x, inner.bottom())],
            Stroke::new(0.6_f32, grid_col),
        );
        x += step;
    }
    let mut y = inner.top() + step;
    while y < inner.bottom() {
        painter.line_segment(
            [pos2(inner.left(), y), pos2(inner.right(), y)],
            Stroke::new(0.6_f32, grid_col),
        );
        y += step;
    }
    // 四角精密 L 形校准微标
    let tick = 10.0_f32;
    let corner_col = palette::with_alpha(accent, 68);
    let cs = Stroke::new(1.1_f32, corner_col);
    let r = rect.shrink(10.0);
    painter.line_segment([r.left_top(), r.left_top() + vec2(tick, 0.0)], cs);
    painter.line_segment([r.left_top(), r.left_top() + vec2(0.0, tick)], cs);
    painter.line_segment([r.right_top(), r.right_top() + vec2(-tick, 0.0)], cs);
    painter.line_segment([r.right_top(), r.right_top() + vec2(0.0, tick)], cs);
    painter.line_segment([r.left_bottom(), r.left_bottom() + vec2(tick, 0.0)], cs);
    painter.line_segment([r.left_bottom(), r.left_bottom() + vec2(0.0, -tick)], cs);
    painter.line_segment([r.right_bottom(), r.right_bottom() + vec2(-tick, 0.0)], cs);
    painter.line_segment([r.right_bottom(), r.right_bottom() + vec2(0.0, -tick)], cs);
}

/// 沿二次贝塞尔曲线绘制带多节渐隐拖尾的发光定向彗星光珠。
#[allow(clippy::too_many_arguments)]
fn paint_bezier_comet(
    painter: &Painter,
    p0: Pos2,
    p1: Pos2,
    p2: Pos2,
    head_t: f32,
    tail_steps: usize,
    color: Color32,
    head_radius: f32,
) {
    let head = quad_bezier_eval(p0, p1, p2, head_t);
    let mut prev = head;
    for s in 1..=tail_steps {
        let t = (head_t - s as f32 * 0.024).max(0.0);
        if t <= 0.001 && s > 1 {
            break;
        }
        let pt = quad_bezier_eval(p0, p1, p2, t);
        let frac = 1.0 - (s as f32 / (tail_steps + 1) as f32);
        let a = (frac.powf(1.6) * 165.0) as u8;
        let w = 0.65 + frac * head_radius * 0.9;
        painter.line_segment([prev, pt], Stroke::new(w, palette::with_alpha(color, a)));
        prev = pt;
    }
    let env = (head_t * PI).sin().clamp(0.25, 1.0);
    painter.circle_filled(
        head,
        head_radius * 2.4,
        palette::with_alpha(color, (64.0 * env) as u8),
    );
    painter.circle_filled(
        head,
        head_radius,
        palette::with_alpha(palette::STARLIGHT, (240.0 * env) as u8),
    );
}

/// 画布内带脉冲呼吸指示灯的实时延迟微标胶囊。
fn paint_canvas_latency_badge(
    painter: &Painter,
    center: Pos2,
    text: &str,
    accent: Color32,
    elapsed: f32,
) {
    let galley =
        painter.layout_no_wrap(text.to_string(), FontId::proportional(10.5), palette::STARLIGHT);
    let rect = Rect::from_center_size(center, galley.size() + vec2(28.0, 9.0));
    let cr = CornerRadius::same(11);
    painter.rect_filled(
        rect.expand(1.2),
        CornerRadius::same(12),
        palette::with_alpha(accent, 24),
    );
    painter.rect_filled(rect, cr, palette::mix_color(palette::BG_CARD, accent, 0.18, 232));
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, palette::with_alpha(accent, 155)),
        StrokeKind::Inside,
    );
    let pulse = 0.55 + 0.45 * (elapsed * 3.0).sin().abs();
    let dot_c = pos2(rect.left() + 11.0, rect.center().y);
    painter.circle_filled(dot_c, 5.2, palette::with_alpha(accent, (64.0 * pulse) as u8));
    painter.circle_filled(dot_c, 2.5, accent);
    painter.circle_filled(dot_c + vec2(-0.6, -0.6), 0.9, palette::STARLIGHT);
    painter.galley(
        pos2(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5),
        galley,
        palette::STARLIGHT,
    );
}

fn paint_arc_line(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    start_a: f32,
    end_a: f32,
    segs: usize,
    stroke: Stroke,
) {
    let n = segs.max(2);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let a = start_a + (end_a - start_a) * (i as f32 / n as f32);
        pts.push(pos2(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(Shape::line(pts, stroke));
}

fn render_panel_header(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
    right_ui: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        render_icon_disc(ui, icon, accent, 34.0, elapsed);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(
                RichText::new(title)
                    .size(18.5)
                    .strong()
                    .color(palette::STARLIGHT),
            );
            ui.label(
                RichText::new(subtitle)
                    .size(11.5)
                    .color(palette::TEXT_SECONDARY),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            right_ui(ui);
        });
    });
}

fn render_section_title(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    accent: Color32,
    elapsed: f32,
) {
    ui.horizontal(|ui| {
        render_inline_icon(ui, icon, 14.5, accent, elapsed);
        ui.label(
            RichText::new(title)
                .size(13.5)
                .strong()
                .color(palette::STARLIGHT),
        );
    });
}

fn render_inline_icon(ui: &mut Ui, icon: IconKind, size: f32, color: Color32, elapsed: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(size + 2.0, size + 2.0), Sense::hover());
    paint_icon(ui.painter(), r.center(), size, icon, color, elapsed);
}

fn render_icon_disc(ui: &mut Ui, icon: IconKind, accent: Color32, diameter: f32, elapsed: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::hover());
    let p = ui.painter();
    let rad = diameter * 0.5;
    p.circle_filled(r.center(), rad, palette::with_alpha(accent, 30));
    p.circle_stroke(
        r.center(),
        rad,
        Stroke::new(1.0_f32, palette::with_alpha(accent, 132)),
    );
    paint_icon(p, r.center(), diameter * 0.56, icon, accent, elapsed);
}

fn render_segmented_glass_bar_wrapped(
    ui: &mut Ui,
    accent: Color32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.spacing_mut().item_spacing.y = 5.0;
                add_contents(ui);
            });
        });
    let rect = inner.response.rect;
    let cr = CornerRadius::same(14);
    let mut shapes = vec![
        Shape::rect_filled(rect, cr, palette::BG_GLASS_STRONG),
        Shape::rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, palette::mix_color(palette::BORDER_GLASS, accent, 0.34, 150)),
            StrokeKind::Inside,
        ),
    ];
    if rect.width() > 36.0 {
        let inset = 14.0_f32.min(rect.width() * 0.2);
        shapes.push(Shape::line_segment(
            [
                pos2(rect.left() + inset, rect.top() + 1.0),
                pos2(rect.right() - inset, rect.top() + 1.0),
            ],
            Stroke::new(1.0_f32, palette::mix_color(palette::STARLIGHT, accent, 0.4, 72)),
        ));
    }
    ui.painter().set(bg_slot, Shape::Vec(shapes));
}

fn filter_chip(
    ui: &mut Ui,
    label: &str,
    count: Option<u64>,
    active: bool,
    accent: Color32,
    _elapsed: f32,
) -> Response {
    let txt = match count {
        Some(n) => format!("{label}  {n}"),
        None => label.to_string(),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(txt, FontId::proportional(11.5), palette::TEXT_PRIMARY);
    let w = (galley.size().x + 20.0).ceil();
    let h = 25.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(13);
        let fill = if active {
            palette::mix_color(palette::BG_GLASS_ACTIVE, accent, 0.22, 236)
        } else if resp.hovered() {
            palette::mix_color(palette::BG_GLASS_HOVER, accent, 0.10, 218)
        } else {
            palette::with_alpha(palette::BG_INPUT, 196)
        };
        let border = if active {
            palette::with_alpha(accent, 210)
        } else if resp.hovered() {
            palette::with_alpha(accent, 125)
        } else {
            palette::BORDER_GLASS
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        let text_col = if active {
            palette::STARLIGHT
        } else if resp.hovered() {
            palette::TEXT_PRIMARY
        } else {
            palette::TEXT_SECONDARY
        };
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            text_col,
        );
    }
    resp
}

fn render_chip_badge(ui: &mut Ui, text: &str, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(11.0), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(14.0, 6.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(11);
        p.rect_filled(
            rect,
            cr,
            palette::mix_color(palette::BG_CARD, color, 0.14, 216),
        );
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.0_f32, palette::with_alpha(color, 118)),
            StrokeKind::Inside,
        );
        p.galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            palette::mix_color(palette::STARLIGHT, color, 0.45, 255),
        );
    }
}

fn render_kpi_glass_tile(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    value: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
) {
    glass_card(ui, Some(accent), |ui| {
        ui.set_min_height(64.0);
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 28.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(11.0).color(palette::TEXT_MUTED));
                ui.label(RichText::new(value).size(18.0).strong().color(accent));
                ui.label(
                    RichText::new(subtitle)
                        .size(10.5)
                        .color(palette::TEXT_SECONDARY),
                );
            });
        });
    });
}

fn render_mini_stat(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    Frame::NONE
        .fill(palette::with_alpha(palette::BG_INPUT, 190))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(label).size(10.5).color(palette::TEXT_MUTED));
            ui.label(RichText::new(value).size(14.0).strong().color(color));
        });
}

fn render_empty_glass_notice(
    ui: &mut Ui,
    icon: IconKind,
    text: &str,
    accent: Color32,
    elapsed: f32,
) {
    glass_card(ui, Some(accent), |ui| {
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 28.0, elapsed);
            ui.add_space(4.0);
            ui.label(RichText::new(text).size(12.0).color(palette::TEXT_SECONDARY));
        });
    });
}

fn draw_aurora_progress(ui: &mut Ui, frac: f32, color: Color32, height: f32) {
    let clamped = frac.clamp(0.0, 1.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(60.0), height), Sense::hover());
    let p = ui.painter();
    let cr = CornerRadius::same((height * 0.5).round() as u8);
    p.rect_filled(r, cr, palette::BG_INPUT);
    p.rect_stroke(r, cr, Stroke::new(0.8_f32, palette::BORDER_SUBTLE), StrokeKind::Inside);
    if clamped > 0.005 {
        let w = (r.width() * clamped).max(height);
        let fill_r = Rect::from_min_size(r.min, vec2(w, r.height()));
        p.rect_filled(
            fill_r.expand2(vec2(1.0, 1.5)),
            cr,
            palette::with_alpha(color, 44),
        );
        p.rect_filled(fill_r, cr, color);
        p.circle_filled(
            pos2(fill_r.right() - height * 0.4, fill_r.center().y),
            (height * 0.34).max(1.5),
            palette::STARLIGHT,
        );
    }
}

fn paint_glow_core_orb(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
    elapsed: f32,
    phase_off: f32,
) {
    let breathe = 1.0 + 0.06 * (elapsed * 2.2 + phase_off).sin();
    painter.circle_filled(center, radius * 1.65 * breathe, palette::with_alpha(color, 20));
    painter.circle_filled(center, radius * 1.24 * breathe, palette::with_alpha(color, 46));
    painter.circle_filled(center, radius, palette::mix_color(palette::BG_CARD, color, 0.24, 245));
    painter.circle_stroke(center, radius, Stroke::new(1.8_f32, color));

    // 倾斜微旋星环
    let ring = ellipse_pts(center, radius * 1.28, radius * 0.46, -0.42 + phase_off * 0.15, 32);
    painter.add(Shape::closed_line(
        ring,
        Stroke::new(1.0_f32, palette::with_alpha(palette::STARLIGHT, 95)),
    ));
}

fn paint_canvas_pill(painter: &Painter, center: Pos2, text: &str, accent: Color32) {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(10.5), palette::STARLIGHT);
    let rect = Rect::from_center_size(center, galley.size() + vec2(16.0, 8.0));
    let cr = CornerRadius::same(10);
    painter.rect_filled(rect, cr, palette::mix_color(palette::BG_CARD, accent, 0.16, 224));
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, palette::with_alpha(accent, 130)),
        StrokeKind::Inside,
    );
    painter.galley(
        pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        palette::mix_color(palette::STARLIGHT, accent, 0.35, 255),
    );
}

fn paint_starfield_dots(painter: &Painter, rect: Rect, count: usize, elapsed: f32) {
    for i in 0..count {
        let f = i as f32;
        let sx = ((f * 73.137).sin() * 0.5 + 0.5) * rect.width();
        let sy = ((f * 41.873 + 1.3).cos() * 0.5 + 0.5) * rect.height();
        let tw = 0.35 + 0.65 * (elapsed * (1.1 + (i % 4) as f32 * 0.35) + f).sin().abs();
        let a = (28.0 + tw * 70.0) as u8;
        let r = if i % 5 == 0 { 1.4 } else { 0.9 };
        painter.circle_filled(
            pos2(rect.left() + sx, rect.top() + sy),
            r,
            palette::with_alpha(palette::STARLIGHT, a),
        );
    }
}

fn paint_dashed_line(painter: &Painter, a: Pos2, b: Pos2, dash: f32, gap: f32, stroke: Stroke) {
    let delta = b - a;
    let dist = delta.length();
    if dist < 1.0 {
        return;
    }
    let dir = delta / dist;
    let step = (dash + gap).max(2.0);
    let mut t = 0.0_f32;
    while t < dist {
        let end = (t + dash).min(dist);
        painter.line_segment([a + dir * t, a + dir * end], stroke);
        t += step;
    }
}

fn quad_bezier_eval(p0: Pos2, p1: Pos2, p2: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    let x = u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x;
    let y = u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y;
    pos2(x, y)
}

fn quad_bezier_points(p0: Pos2, p1: Pos2, p2: Pos2, segs: usize) -> Vec<Pos2> {
    let n = segs.max(4);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        pts.push(quad_bezier_eval(p0, p1, p2, i as f32 / n as f32));
    }
    pts
}

fn ellipse_pts(c: Pos2, rx: f32, ry: f32, tilt: f32, segs: usize) -> Vec<Pos2> {
    let ct = tilt.cos();
    let st = tilt.sin();
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let th = (i as f32 / segs as f32) * TAU;
        let lx = th.cos() * rx;
        let ly = th.sin() * ry;
        pts.push(pos2(c.x + lx * ct - ly * st, c.y + lx * st + ly * ct));
    }
    pts
}

fn ledger_type_color(ty: &str) -> Color32 {
    LEDGER_TYPES
        .iter()
        .find(|(k, _, _)| *k == ty)
        .map(|(_, _, c)| *c)
        .unwrap_or(palette::ICE_BLUE)
}

fn ledger_type_label(ty: &str) -> &'static str {
    LEDGER_TYPES
        .iter()
        .find(|(k, _, _)| *k == ty)
        .map(|(_, zh, _)| *zh)
        .unwrap_or("记录")
}

fn non_empty_opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let taken: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

fn build_highlighted_job(text: &str, needle: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    let normal = TextFormat {
        font_id: FontId::proportional(12.5),
        color: palette::TEXT_PRIMARY,
        ..Default::default()
    };
    let hi = TextFormat {
        font_id: FontId::proportional(12.5),
        color: palette::BG_VOID,
        background: palette::NEON_CYAN,
        ..Default::default()
    };

    let n = needle.trim();
    if n.is_empty() {
        job.append(text, 0.0, normal);
        return job;
    }

    let lower_text = text.to_lowercase();
    let lower_n = n.to_lowercase();
    let mut cursor = 0usize;
    while cursor < text.len() {
        if let Some(pos) = lower_text[cursor..].find(&lower_n) {
            let abs = cursor + pos;
            if abs > cursor && text.is_char_boundary(cursor) && text.is_char_boundary(abs) {
                job.append(&text[cursor..abs], 0.0, normal.clone());
            }
            let end = abs + lower_n.len();
            if text.is_char_boundary(abs) && text.is_char_boundary(end) {
                job.append(&text[abs..end], 0.0, hi.clone());
                cursor = end;
            } else {
                job.append(&text[cursor..], 0.0, normal);
                return job;
            }
        } else {
            if text.is_char_boundary(cursor) {
                job.append(&text[cursor..], 0.0, normal);
            }
            break;
        }
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        AvatarInfo, DiagnoseItem, DiaryEntry, DiaryState, EchoAuthoritySourceCounts,
        EchoAuthoritySourceRow, EchoAuthoritySources, EchoDoctorCheck, HuanqiPanelSession,
        McpServerView, McpToolBrief, OrganCard,
    };
    use serde_json::json;

    #[test]
    fn test_echo_6_subtabs_and_vital_3_subtabs_headless_with_ext_events() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut state = PanelsState::default();

        // 1. 通过 apply_ext_event 注入全部新增业务模型并校验状态与 Toast 回执
        let auth_ev = ApiExtEvent::EchoAuthority(Ok(EchoAuthorityViewResponse {
            ok: Some(true),
            sources: Some(EchoAuthoritySources {
                available: Some(true),
                aligned: Some(true),
                truncated: Some(false),
                rows: Some(vec![EchoAuthoritySourceRow {
                    source_id: Some("v4log".into()),
                    namespace: Some("main".into()),
                    generation: Some(4),
                    state: Some("active".into()),
                    counts: Some(EchoAuthoritySourceCounts {
                        words: Some(12800),
                        words_fts: Some(12800),
                        summaries: Some(320),
                        summaries_fts: Some(320),
                        ..Default::default()
                    }),
                    aligned: Some(true),
                    ..Default::default()
                }]),
            }),
            ..Default::default()
        }));
        assert!(state.apply_ext_event(&auth_ev).is_none());
        assert!(state.echo_authority.is_some());

        let idx_trig = ApiExtEvent::IndexSyncTriggered(Ok(IndexSyncTriggerResponse {
            ok: true,
            started: true,
            reason: Some("manual".into()),
            ..Default::default()
        }));
        let toast = state.apply_ext_event(&idx_trig).unwrap();
        assert!(toast.1);

        let doc_ev = ApiExtEvent::EchoDoctor(Ok(EchoDoctorResponse {
            ok: true,
            overall: Some("healthy".into()),
            checks: vec![EchoDoctorCheck {
                id: Some("fts5".into()),
                name: Some("FTS5 对齐".into()),
                status: Some("ok".into()),
                ok: Some(true),
                message: Some("索引表与词表完全一致".into()),
                ms: Some(12),
                ..Default::default()
            }],
            ..Default::default()
        }));
        assert!(state.apply_ext_event(&doc_ev).unwrap().1);

        let sent_ev = ApiExtEvent::EchoSentinel(Ok(EchoSentinelResponse {
            ok: true,
            state: Some("healthy".into()),
            stale: Some(false),
            age_ms: Some(2500),
            ..Default::default()
        }));
        assert!(state.apply_ext_event(&sent_ev).unwrap().1);

        let diary_list_ev = ApiExtEvent::DiaryList(Ok(DiaryListResponse {
            at: Some("2026-12-03T00:00:00Z".into()),
            state: DiaryState {
                ok: true,
                code: "OK".into(),
                ..Default::default()
            },
            entries: vec![DiaryEntry {
                name: "2026-12-03.md".into(),
                title: "星系观测笔记".into(),
                size: 1024,
                mtime: Some(1764720000000.0),
            }],
        }));
        state.apply_ext_event(&diary_list_ev);

        let diary_doc_ev = ApiExtEvent::DiaryDoc {
            name: "2026-12-03.md".into(),
            result: Ok(DiaryDocResponse {
                ok: true,
                name: Some("2026-12-03.md".into()),
                title: Some("星系观测笔记".into()),
                text: Some("# 今日记事\n\n> 墨曜极光平稳运行\n\n- 完成了 6 子页全对齐".into()),
                size: Some(1024),
                ..Default::default()
            }),
        };
        state.apply_ext_event(&diary_doc_ev);

        let hq_panel_ev = ApiExtEvent::HuanqiPanel(Ok(HuanqiPanelResponse {
            ok: true,
            scanned: 3,
            judged: 3,
            sessions: vec![HuanqiPanelSession {
                session_id: "s_demo".into(),
                level: Some("watch".into()),
                median: Some(0.42),
                long_turns: 1,
                total_turns: 8,
                age_minutes: Some(2.5),
                ..Default::default()
            }],
            ..Default::default()
        }));
        state.apply_ext_event(&hq_panel_ev);

        let diag_ev = ApiExtEvent::Diagnose(Ok(DiagnoseResponse {
            ok: true,
            session: Some("s_demo".into()),
            frames: Some(48),
            total: 1,
            items: vec![DiagnoseItem {
                kind: "repeat".into(),
                from: Some(10),
                to: Some(14),
                door: vec!["log:s_demo#seq=10".into()],
                count: Some(3),
                why: Some("重复片段示例".into()),
                sample: Some("示例片段文本".into()),
                alive: Some(true),
            }],
            ..Default::default()
        }));
        state.apply_ext_event(&diag_ev);

        let auto_ev = ApiExtEvent::Autonomy(Ok(AutonomyResponse {
            ok: true,
            resolved: true,
            phase: Some("idle".into()),
            idle_minutes: Some(5.0),
            lead_source: Some("ledger".into()),
            verdict: Some(json!({"enabled": true, "todayRuns": 1, "dailyBudget": 6})),
            ..Default::default()
        }));
        state.apply_ext_event(&auto_ev);

        let org_ev = ApiExtEvent::Organs(Ok(OrgansResponse {
            at: Some("2026-12-03T00:00:00Z".into()),
            organs: vec![OrganCard {
                name: "换气".into(),
                key: Some("huanqi".into()),
                value: json!("0 / 3"),
                note: Some("运行平稳".into()),
                level: Some("ok".into()),
                error: None,
            }],
        }));
        state.apply_ext_event(&org_ev);

        let mcp_ev = ApiExtEvent::McpHubStatus(Ok(McpHubStatusResponse {
            ok: true,
            total: 1,
            connected: 1,
            error: json!(0),
            disconnected: 0,
            total_tools: 3,
            servers: vec![McpServerView {
                id: "fs-tools".into(),
                name: "Local FS MCP".into(),
                transport: "stdio".into(),
                enabled: true,
                status: "connected".into(),
                tool_count: 3,
                tools: vec![McpToolBrief {
                    name: "read_text".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        }));
        state.apply_ext_event(&mcp_ev);

        let av_ev = ApiExtEvent::Avatars(Ok(AvatarsListResponse {
            ok: true,
            active_id: "default".into(),
            stage_mode: "live2d".into(),
            avatars: vec![AvatarInfo {
                id: "default".into(),
                name: "默认".into(),
                builtin: true,
                ..Default::default()
            }],
            error: None,
        }));
        state.apply_ext_event(&av_ev);
        assert!(state.avatars_list.is_some());

        // 2. 验证 HMM 独立会话窗口 5 态演进
        state.record_hmm_observe(&HmmObserveResponse {
            ok: true,
            session_id: "win-s1".into(),
            turn: 1,
            topic_epoch: 1,
            continuity: 0.3,
            active_node_count: 5,
            ..Default::default()
        });
        assert_eq!(state.hmm_windows["win-s1"].phase, HmmWindowPhase::Observing);

        state.record_hmm_observe(&HmmObserveResponse {
            ok: true,
            session_id: "win-s1".into(),
            turn: 2,
            topic_epoch: 1,
            continuity: 0.85,
            active_node_count: 9,
            pushed: Some(HmmPushedItem {
                node_id: "w:10".into(),
                ptr: Some("log:win-s1#seq=2".into()),
                ephemeral_weight: 0.88,
                turns_accumulated: 2,
                snippet: Some("装载首链".into()),
                reasoning_trace: vec![HmmTraceStep {
                    turn: 1,
                    node_id: "w:10".into(),
                    ptr: Some("log:win-s1#seq=2".into()),
                    kind: "seed".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(state.hmm_windows["win-s1"].phase, HmmWindowPhase::Loaded);
        assert_eq!(state.hmm_windows["win-s1"].stage_version, 1);

        state.record_hmm_observe(&HmmObserveResponse {
            ok: true,
            session_id: "win-s1".into(),
            turn: 3,
            topic_epoch: 1,
            continuity: 0.9,
            active_node_count: 10,
            ..Default::default()
        });
        assert_eq!(state.hmm_windows["win-s1"].phase, HmmWindowPhase::Held);

        state.record_hmm_observe(&HmmObserveResponse {
            ok: true,
            session_id: "win-s1".into(),
            turn: 4,
            topic_epoch: 1,
            continuity: 0.82,
            active_node_count: 12,
            pushed: Some(HmmPushedItem {
                node_id: "w:22".into(),
                ptr: Some("log:win-s1#seq=9".into()),
                ephemeral_weight: 0.93,
                turns_accumulated: 3,
                snippet: Some("阶段更新链".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(state.hmm_windows["win-s1"].phase, HmmWindowPhase::Updated);
        assert_eq!(state.hmm_windows["win-s1"].stage_version, 2);

        state.record_hmm_observe(&HmmObserveResponse {
            ok: true,
            session_id: "win-s1".into(),
            turn: 5,
            topic_epoch: 2,
            topic_shifted: true,
            reclaimed: 12,
            active_node_count: 0,
            ..Default::default()
        });
        assert_eq!(state.hmm_windows["win-s1"].phase, HmmWindowPhase::Unloaded);

        // 3. 无头渲染全部 6 个 ECHO 子页 + 全部 3 个 Vital 子页 + DualCore(含 MCP Hub) + Federation
        let ctx = egui::Context::default();
        let latency_hist = vec![12.0_f32, 16.0, 14.0];

        assert_eq!(EchoSubTab::ALL.len(), 6);
        for sub in EchoSubTab::ALL {
            state.echo_sub_tab = sub;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_echo_panel(ui, &api, &mut state, 1.5);
                });
            });
            assert!(!out.shapes.is_empty(), "ECHO subtab {:?} rendered empty", sub);
        }

        assert_eq!(VitalSubTab::ALL.len(), 3);
        for vsub in VitalSubTab::ALL {
            state.vital_sub_tab = vsub;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_vital_panel_with_state(
                        ui,
                        &api,
                        &mut state,
                        true,
                        Some(14),
                        &latency_hist,
                        None,
                        None,
                        None,
                        1.5,
                    );
                });
            });
            assert!(!out.shapes.is_empty(), "Vital subtab {:?} rendered empty", vsub);
        }

        let out_dc = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_dualcore_panel(ui, &api, &mut state, 1.5);
            });
        });
        assert!(!out_dc.shapes.is_empty());

        state.fed_workspace = "workspace-demo".into();
        state.fed_session_id = "sess-auto-01".into();
        let deliv_ev = ApiExtEvent::FederationDeliver(Ok(FederationDeliverResponse {
            ok: true,
            delivered: true,
            healed: true,
            resolved_session_id: Some("sess-healed-02".into()),
            channel: Some("ws-push".into()),
            heal_reason: Some("原会话失效，已自动拉起新会话".into()),
            ..Default::default()
        }));
        assert!(state.apply_ext_event(&deliv_ev).unwrap().1);
        let out_fed = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_federation_panel(ui, &api, &mut state, 1.5);
            });
        });
        assert!(!out_fed.shapes.is_empty());
    }
}
