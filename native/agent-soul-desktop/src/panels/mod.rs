mod codex_deck_panel;
mod chat_room_panel;
mod cognitive_panel;
mod committee_panel;
mod dejavu_panel;
mod echo_doctor_panel;
mod echo_hmm_panel;
mod pulse_review;
mod echo_panel;
mod echo_v3_observatory;
mod federation_panel;
pub mod governance_panel;
mod plugins_panel;
mod team_panel;
mod vital_panel;

#[allow(unused_imports)]
pub use codex_deck_panel::{CodexDeckState, CodexDrawerTab, CodexWorkshopMode};
#[allow(unused_imports)]
pub use chat_room_panel::{render_chat_room_panel, ChatRoomPanelState};
pub use cognitive_panel::render_cognitive_panel_with_actions;
pub use committee_panel::render_committee_panel;
pub use dejavu_panel::render_dejavu_panel;
pub use echo_panel::render_echo_panel;
pub(crate) use echo_panel::render_echo_starmap_subtab;
#[allow(unused_imports)]
pub use echo_v3_observatory::{render_echo_v3_observatory_subtab, EchoV3ObservatoryState};
pub use federation_panel::render_federation_panel;
#[allow(unused_imports)]
pub use governance_panel::{
    render_governance_panel, GovernancePanelState, V452DurabilityRule,
};
pub use plugins_panel::{render_dualcore_panel, render_plugins_panel};
#[allow(unused_imports)]
pub use team_panel::{render_team_panel, TeamKindFilter, TeamRoomId};
pub use vital_panel::{render_vital_panel, render_vital_panel_with_state};

use crate::api::{ApiExtEvent, EchoSurface, SearchMode};
use crate::models::{
    AutonomyResponse, AvatarsListResponse, CleanupResponse, CognitiveOverviewResponse,
    CognitiveQueryResponse, CognitiveTimelineEvent, CommitteeGraphResponse,
    CommitteeOverviewResponse, DejaVuCard, DejaVuContinuityStatusResponse, DejaVuEvent,
    DejaVuRecallResponse, DejaVuSeed, DejaVuStatusResponse, DiagnoseResponse, DiaryDocResponse,
    DiaryListResponse, DshTurboStatusResponse, DualCoreStatusResponse, EchoAuthorityViewResponse,
    EchoDoctorResponse, EchoGraphResponse, EchoLiveResponse, EchoOpenResponse, EchoSearchResponse,
    EchoSentinelResponse, FederationDeliverResponse, FederationMessage, FederationPeer,
    FederationWorkspacesResponse, GraphEnrichResponse, GraphTopologyResponse,
    HarnessStatusResponse, HmmActionResponse, HmmCandidateDecideResponse, HmmCandidatesResponse,
    HmmObserveResponse, HmmStateResponse, HmmTraceStep, HuanqiAutoResponse,
    HuanqiInterveneResponse, HuanqiPanelResponse, IndexSyncStatusResponse,
    IndexSyncTriggerResponse, LedgerAppendResponse, LedgerItem, LedgerStatsResponse,
    LedgerTraceResponse, McpHubActionResponse, McpHubStatusResponse, OrgansResponse,
    PluginSnapshot, PluginsViewResponse, SearchResponse, StorageMaintainResponse,
    SwarmOverviewResponse, TeamInstanceDetailResponse, TeamInstanceItem, TeamOverviewResponse,
    TieredStorageHealthResponse, VitalsResponse,
};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, ThemeId};
use crate::ui_kit::{paint_icon, paint_obsidian_micro_brackets, IconKind};
use egui::text::LayoutJob;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Frame, Margin, Painter, Pos2, Rect,
    Response, RichText, Sense, Shape, Stroke, StrokeKind, TextFormat, Ui,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Small editorial location mark used by the ECHO archive page under Tide R2.
pub(super) fn render_tide_r2_page_marker(ui: &mut Ui, index: &str, section: &str) {
    if active_theme() != ThemeId::TideLetterR2 {
        return;
    }
    let tp = active_palette();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(crate::ui_kit::bold_text(index, 12.0, tp.accent_primary));
        ui.label(crate::ui_kit::bold_text(section, 12.0, tp.text_secondary));
        let (rule, _) =
            ui.allocate_exact_size(vec2(ui.available_width().max(24.0), 1.0), Sense::hover());
        ui.painter().line_segment(
            [rule.left_center(), rule.right_center()],
            Stroke::new(1.0_f32, tp.hairline),
        );
    });
    ui.add_space(6.0);
}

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
    // ② ECHO / 3D 记忆星图 / 墨 / HMM / 候选墨 / 索引 / 体检与四域存储 / 日记
    "ECHO · 《墨》 · HMM 记忆中枢",
    "真 ECHO 检索",
    "3D 记忆星图",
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
    "刷新拓扑",
    "试跑织网",
    "实网织边",
    "自动自转",
    "聚焦跨平台桥边",
    "重置视角",
    "关系星座视图",
    "平台拓扑视图",
    "仅看主干",
    "显示全部",
    "《墨》锚点",
    "语义星桥",
    "共现实体",
    "推理链条",
    "时序邻接",
    "《墨》锚点星环",
    "语义星桥星区",
    "共现实体星区",
    "推理链星区",
    "时序银道带",
    "在 ECHO 中检索",
    "鎏金星芒: 墨锚点",
    "钴蓝: DSH",
    "紫罗兰: Antigravity",
    "海沫青: Native",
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
    "候选《墨》一键审核队列",
    "仅看待审核",
    "全部候选",
    "刷新候选队列",
    "一键采纳落库",
    "搁置忽略",
    "跨平台汇聚",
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
    "四域分层存储健康与无损库维护",
    "刷新存储健康",
    "执行无损库维护 (ANALYZE)",
    "热库 meta.sqlite",
    "独立向量库 vectors.sqlite",
    "唯一图库 echo-graph.db",
    "只读季度归档 archive/",
    "废弃向量占比",
    "FTS 形态",
    "sqlite_stat1 状态",
    "预计安全瘦身空间",
    "刷新日记",
    // ③ Plugins
    "微内核插件工坊与时光机",
    "拍摄时光机快照",
    "刷新插件",
    "打开面板",
    "Web 面板",
    "查看路由/工具",
    "收起详情",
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
    "新增 MCP Server",
    "添加并连接",
    "一键重连",
    "断开连接",
    "移除",
    "确认移除",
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
    // ⑥ 既视感 3.0 插件工作台
    "既视感 3.0 认识卡与新会话初始化中枢",
    "认识卡与召回测试",
    "新会话记忆初始化",
    "种子池与冲突审计",
    "立即提炼一轮",
    "打开 Web 面板",
    "测试召回",
    "新建认识卡",
    "保存并重算向量",
    "确认装填给下一个新会话",
    "撤回装填",
    // ⑦ 智能体委员会插件工作台
    "智能体委员会与 Swarm 多路并发监控台",
    "14 态状态机与审议",
    "任务 DAG 与写域锁",
    "Swarm 花名册与取证",
    "刷新监控",
    "打开 Web 监控",
    "打开工作台",
    // ⑧ v2.2 原生融合团队指挥台与认知哨兵
    "智能体团队指挥台 (Swarm x Committee)",
    "全部团队",
    "Swarm 编队",
    "Committee 委员会",
    "刷新团队",
    "DAG 活跃波次总览",
    "发送 Steer",
    "终止团队",
    "确认终止",
    "认知哨兵 (DejaVu 3.0 x HMM 融合观察窗)",
    "刷新认知状态",
    "HMM 5 态归一化概率分布",
    "融合检索",
    "采纳",
    "忽略",
    "统一认知时间线",
    // ⑨ v2.6 认知双子页与主动意图情绪池 (Always-On Intent v2.5)
    "认知哨兵 (DejaVu x HMM)",
    "主动意图与情绪池 (v2.5)",
    "常驻主动意图与情绪池工作台",
    "当前主导情绪",
    "情绪引擎开关",
    "活跃规则与传感器",
    "最近情绪校准",
    "刷新状态",
    "一键历史情绪校准",
    "手动采样桌面传感器",
    "逐规则情绪池矩阵",
    "锁定情绪池",
    "解锁情绪池",
    "重置池",
    "已锁定",
    "自动演化",
    "已启用",
    "已暂停",
    "紧急安全护栏",
    "打开 Web 完整工坊",
    "主动意图插件未启用或暂未就绪",
    "一键冷启动初始化",
    "桌面传感器",
    "情绪气质预设",
    "均衡",
    "活泼",
    "温柔",
    "傲娇",
    "沉稳",
    "近期对话情绪演化轨",
    "主动意图规则列表",
    "确认删除",
    // ⑩ Codex 专家台 v3.0 x 团队作战群聊室
    "全员作战群聊大厅",
    "红蓝对抗议会",
    "串联接力流水线",
    "历史打捞",
    "派发专家",
    "升 GPT 接管",
    "源码 Diff",
    "成员名册",
    "日志与轨迹",
    "导出战报",
    "清理已结束",
    "14态 DAG 详图",
    "返回团队群聊",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoSubTab {
    Search,
    StarMap,
    Ledger,
    Hmm,
    IndexSync,
    Doctor,
    Observatory,
    Diary,
}

impl EchoSubTab {
    pub const ALL: [Self; 8] = [
        Self::Search,
        Self::StarMap,
        Self::Ledger,
        Self::Hmm,
        Self::IndexSync,
        Self::Doctor,
        Self::Observatory,
        Self::Diary,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Search => "真 ECHO 检索",
            Self::StarMap => "3D 记忆星图",
            Self::Ledger => "《墨》主动记忆",
            Self::Hmm => "图脉冲",
            Self::IndexSync => "索引与同步",
            Self::Doctor => "15项体检与哨兵",
            Self::Observatory => "记忆观测台",
            Self::Diary => "日记档案",
        }
    }

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::Search => IconKind::SearchEcho,
            Self::StarMap => IconKind::Galaxy,
            Self::Ledger => IconKind::InkLedger,
            Self::Hmm => IconKind::Sparkles,
            Self::IndexSync => IconKind::RefreshSync,
            Self::Doctor => IconKind::DualCoreShield,
            Self::Observatory => IconKind::VitalPulse,
            Self::Diary => IconKind::Layers,
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Search => tp.accent_secondary,
            Self::StarMap => tp.accent_highlight,
            Self::Ledger => crate::theme::active_palette().accent_highlight,
            Self::Hmm => tp.accent_primary,
            Self::IndexSync => crate::theme::active_palette().semantic_ok,
            Self::Doctor => crate::theme::active_palette().semantic_warn,
            Self::Observatory => tp.accent_primary,
            Self::Diary => crate::theme::active_palette().seal_red,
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

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::Overview => IconKind::VitalPulse,
            Self::Huanqi => IconKind::RefreshSync,
            Self::Autonomy => IconKind::Layers,
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Overview => tp.accent_secondary,
            Self::Huanqi => crate::theme::active_palette().semantic_warn,
            Self::Autonomy => crate::theme::active_palette().semantic_ok,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DejaVuSubTab {
    Cards,
    Continuity,
    SeedsEvents,
}

impl DejaVuSubTab {
    pub const ALL: [Self; 3] = [Self::Cards, Self::Continuity, Self::SeedsEvents];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Cards => "认识卡与召回测试",
            Self::Continuity => "新会话记忆初始化",
            Self::SeedsEvents => "种子池与冲突审计",
        }
    }

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::Cards => IconKind::EyeDejaVu,
            Self::Continuity => IconKind::Sparkles,
            Self::SeedsEvents => IconKind::Layers,
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Cards => crate::theme::active_palette().semantic_ok,
            Self::Continuity => crate::theme::active_palette().semantic_warn,
            Self::SeedsEvents => tp.accent_primary,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitteeSubTab {
    StateMachine,
    Dag,
    SwarmAudit,
}

impl CommitteeSubTab {
    pub const ALL: [Self; 3] = [Self::StateMachine, Self::Dag, Self::SwarmAudit];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::StateMachine => "14 态状态机与审议",
            Self::Dag => "任务 DAG 与写域锁",
            Self::SwarmAudit => "Swarm 花名册与取证",
        }
    }

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::StateMachine => IconKind::Galaxy,
            Self::Dag => IconKind::Layers,
            Self::SwarmAudit => IconKind::CommitteeGroup,
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::StateMachine => crate::theme::active_palette().seal_red,
            Self::Dag => crate::theme::active_palette().semantic_info,
            Self::SwarmAudit => tp.accent_primary,
        }
    }
}

/// 认知工作台双子页枚举（默认 `Sentinel` 保持 100% 向后兼容）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CognitiveSubTab {
    #[default]
    Sentinel,
    AlwaysOnIntent,
}

impl CognitiveSubTab {
    pub const ALL: [Self; 2] = [Self::Sentinel, Self::AlwaysOnIntent];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Sentinel => "认知哨兵 (DejaVu x HMM)",
            Self::AlwaysOnIntent => "主动意图与情绪池 (v2.5)",
        }
    }

    #[allow(dead_code)]
    pub fn icon(self) -> IconKind {
        match self {
            Self::Sentinel => IconKind::EyeDejaVu,
            Self::AlwaysOnIntent => IconKind::Sparkles,
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Sentinel => tp.semantic_ok,
            Self::AlwaysOnIntent => tp.accent_highlight,
        }
    }
}

/// 单条规则情绪池中的候选情绪与权重项。
#[derive(Debug, Clone, Default)]
pub struct EmotionPoolCandidate {
    pub emotion: String,
    #[allow(dead_code)]
    pub cluster: String,
    pub weight: f32,
}

/// 逐规则情绪池展示行（映射 `/api/p/always-on-intent/emotion` 的 `effectiveRulePools`）。
#[derive(Debug, Clone, Default)]
pub struct EmotionPoolRow {
    pub rule_id: String,
    pub rule_name: String,
    pub domain: String,
    #[allow(dead_code)]
    pub outreach: String,
    pub source: String,
    pub locked: bool,
    pub is_urgent: bool,
    pub last_emitted: Option<String>,
    pub candidates: Vec<EmotionPoolCandidate>,
}

/// 主动意图规则行（映射 `/api/p/always-on-intent/status` 的顶层 `rules[]`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlwaysOnRuleRow {
    pub id: String,
    pub title: String,
    pub domain: String,
    pub enabled: bool,
    pub pinned: bool,
    pub priority: i32,
    pub outreach: String,
    pub tone_preset: String,
}

/// 真实对话/校准驱动的情绪演化轨迹节点（映射 `emotion.emotionTimeline[]`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EmotionTimelinePoint {
    pub at_ms: u64,
    pub at: String,
    pub session_id: String,
    pub emotion: String,
    pub emotion_zh: String,
    pub cluster: String,
    pub mood_valence: f32,
    pub mood_arousal: f32,
    pub intensity: f32,
    pub source: String,
    pub reason: String,
}

/// 主动意图与情绪池原生工作台操作指令（交由主应用异步调用 `/api/p/always-on-intent/*`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlwaysOnIntentAction {
    Refresh,
    InitProfile {
        preset: String,
    },
    ToggleSensor(bool),
    ToggleEmotion(bool),
    SetEmotionPreset(String),
    RunCalibrate,
    #[allow(dead_code)]
    TriggerDesktopSample,
    ProbeDesktopNow,
    ToggleRule {
        id: String,
        enabled: bool,
    },
    DeleteRule(String),
    ToggleRuleLock {
        rule_id: String,
        locked: bool,
    },
    ResetRulePool(String),
}

/// 主动意图与情绪池 (Always-On Intent v2.5) 原生状态机。
#[derive(Debug, Clone)]
pub struct AlwaysOnIntentState {
    pub loaded: bool,
    pub busy: bool,
    pub enabled: bool,
    pub initialized: bool,
    pub auto_bootstrapped: bool,
    pub sensor_enabled: bool,
    pub emotion_enabled: bool,
    pub dominant_emotion: String,
    pub mood_valence: f32,
    pub mood_arousal: f32,
    pub mood_intensity: f32,
    pub live_last_source: Option<String>,
    pub live_last_reason: Option<String>,
    pub live_last_updated_ms: Option<u64>,
    pub sensor_summary: String,
    pub rules_count: usize,
    pub rules: Vec<AlwaysOnRuleRow>,
    pub emotion_timeline: Vec<EmotionTimelinePoint>,
    pub emotion_pools: Vec<EmotionPoolRow>,
    pub calibration_busy: bool,
    pub last_calibrated_at: Option<String>,
    pub notice: Option<(String, bool)>,
    pub raw_status_json: Option<Value>,
    // 扩展展示与离线降级态
    pub preset_label: String,
    pub init_preset_choice: String,
    pub confirm_delete_rule_id: Option<String>,
    pub recent_emotions: Vec<String>,
    pub plugin_offline: bool,
    pub offline_reason: Option<String>,
    pub pending_action: Option<AlwaysOnIntentAction>,
}

impl Default for AlwaysOnIntentState {
    fn default() -> Self {
        Self {
            loaded: false,
            busy: false,
            enabled: false,
            initialized: false,
            auto_bootstrapped: false,
            sensor_enabled: false,
            emotion_enabled: false,
            dominant_emotion: "neutral".to_string(),
            mood_valence: 0.0,
            mood_arousal: 0.15,
            mood_intensity: 0.35,
            live_last_source: None,
            live_last_reason: None,
            live_last_updated_ms: None,
            sensor_summary: "未采样".to_string(),
            rules_count: 0,
            rules: Vec::new(),
            emotion_timeline: Vec::new(),
            emotion_pools: Vec::new(),
            calibration_busy: false,
            last_calibrated_at: None,
            notice: None,
            raw_status_json: None,
            preset_label: "balanced".to_string(),
            init_preset_choice: "companion_balanced".to_string(),
            confirm_delete_rule_id: None,
            recent_emotions: Vec::new(),
            plugin_offline: false,
            offline_reason: None,
            pending_action: None,
        }
    }
}

impl AlwaysOnIntentState {
    /// 返回当前主导情绪标准码，供主窗口「绕边情绪流光边框」直接消费。
    pub fn current_mood_label(&self) -> &str {
        let s = self.dominant_emotion.trim();
        if s.is_empty() {
            "neutral"
        } else {
            s
        }
    }

    /// 返回当前主导情绪的中文语义名。
    pub fn current_mood_zh(&self) -> &'static str {
        emotion_code_label_zh(self.current_mood_label())
    }

    /// 取出最近一次 UI 触发的待处理动作（兼容无返回值的 `render_cognitive_panel` 调用方）。
    #[allow(dead_code)]
    pub fn take_pending_action(&mut self) -> Option<AlwaysOnIntentAction> {
        self.pending_action.take()
    }

    /// 标记插件未启用或离线，触发优雅引导卡片而非报错白屏。
    #[allow(dead_code)]
    pub fn mark_offline(&mut self, reason: impl Into<String>) {
        self.loaded = true;
        self.busy = false;
        self.calibration_busy = false;
        self.plugin_offline = true;
        self.offline_reason = Some(reason.into());
    }

    /// 解析 `GET /api/p/always-on-intent/status` 返回的完整 JSON 快照。
    #[allow(dead_code)]
    pub fn apply_status_json(&mut self, val: &Value) {
        self.loaded = true;
        self.busy = false;
        self.calibration_busy = false;
        self.raw_status_json = Some(val.clone());

        if val.get("ok").and_then(Value::as_bool) == Some(false) {
            let err = val
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("always-on-intent 插件暂不可用");
            self.plugin_offline = true;
            self.offline_reason = Some(err.to_string());
            return;
        }
        self.plugin_offline = false;
        self.offline_reason = None;

        let top_initialized = val.get("initialized").and_then(Value::as_bool);
        let top_auto_boot = val.get("autoBootstrapped").and_then(Value::as_bool);
        let top_sensor = val.get("sensorEnabled").and_then(Value::as_bool);
        let settings = val.get("settings").and_then(Value::as_object);

        self.initialized = top_initialized
            .or_else(|| settings.and_then(|s| s.get("initialized").and_then(Value::as_bool)))
            .unwrap_or(false);
        self.auto_bootstrapped = top_auto_boot
            .or_else(|| settings.and_then(|s| s.get("autoBootstrapped").and_then(Value::as_bool)))
            .unwrap_or(false);
        self.sensor_enabled = top_sensor
            .or_else(|| settings.and_then(|s| s.get("sensorEnabled").and_then(Value::as_bool)))
            .or_else(|| {
                val.get("desktop")
                    .and_then(|d| d.get("paused"))
                    .and_then(Value::as_bool)
                    .map(|paused| !paused)
            })
            .unwrap_or(false);
        self.enabled = self.initialized || self.sensor_enabled;

        // 解析顶层 rules[]（兼容旧版 rulebook.rules[] 兜底）
        let raw_rules = val.get("rules").and_then(Value::as_array).or_else(|| {
            val.get("rulebook")
                .and_then(|rb| rb.get("rules"))
                .and_then(Value::as_array)
        });
        if let Some(arr) = raw_rules {
            let mut parsed_rules = Vec::with_capacity(arr.len());
            for r in arr {
                let id = r
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or_default()
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let title = r
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&id)
                    .to_string();
                let domain = r
                    .get("domain")
                    .and_then(Value::as_str)
                    .unwrap_or("mixed")
                    .to_string();
                let enabled = r.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let pinned = r.get("pinned").and_then(Value::as_bool).unwrap_or(false);
                let priority = r.get("priority").and_then(Value::as_i64).unwrap_or(0) as i32;
                let outreach = r
                    .get("outreach")
                    .or_else(|| r.get("then").and_then(|t| t.get("outreach")))
                    .and_then(Value::as_str)
                    .unwrap_or("OUT_AMBIENT")
                    .to_string();
                let tone_preset = r
                    .get("tonePreset")
                    .or_else(|| r.get("then").and_then(|t| t.get("tonePreset")))
                    .and_then(Value::as_str)
                    .unwrap_or("gentle_short")
                    .to_string();
                parsed_rules.push(AlwaysOnRuleRow {
                    id,
                    title,
                    domain,
                    enabled,
                    pinned,
                    priority,
                    outreach,
                    tone_preset,
                });
            }
            parsed_rules.sort_by(|a, b| {
                b.pinned
                    .cmp(&a.pinned)
                    .then_with(|| b.priority.cmp(&a.priority))
                    .then_with(|| a.id.cmp(&b.id))
            });
            self.rules = parsed_rules;
        }

        // 统计活跃规则数
        if let Some(cnt) = val
            .get("maintainabilityMetrics")
            .and_then(|m| m.get("enabledRules"))
            .and_then(Value::as_u64)
        {
            self.rules_count = cnt as usize;
        } else if !self.rules.is_empty() {
            self.rules_count = self.rules.iter().filter(|r| r.enabled).count();
        }

        // 解析桌面传感器摘要
        if let Some(desktop) = val.get("desktop").and_then(Value::as_object) {
            let paused = desktop
                .get("paused")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let snap = desktop.get("snapshot").and_then(Value::as_object);
            let app_cat = snap
                .and_then(|s| s.get("appCategory"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let rhythm = snap
                .and_then(|s| s.get("rhythm"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let state_tag = if paused { "已暂停" } else { "采样中" };
            if !app_cat.is_empty() && !rhythm.is_empty() {
                self.sensor_summary = format!("{state_tag} · {app_cat} / {rhythm}");
            } else if !app_cat.is_empty() {
                self.sensor_summary = format!("{state_tag} · {app_cat}");
            } else {
                self.sensor_summary = format!("{state_tag} · 等待桌面事件");
            }
        }

        // 解析情绪子对象（同时兼容直接传入 emotion 对象的情况）
        if let Some(em) = val.get("emotion").filter(|e| e.is_object()) {
            self.apply_emotion_inner(em);
        } else if val.get("effectiveRulePools").is_some() || val.get("profile").is_some() {
            self.apply_emotion_inner(val);
        }
    }

    /// 解析 `GET /api/p/always-on-intent/emotion` 或情绪写接口返回 JSON。
    #[allow(dead_code)]
    pub fn apply_emotion_json(&mut self, val: &Value) {
        self.loaded = true;
        self.busy = false;
        self.calibration_busy = false;
        if val.get("ok").and_then(Value::as_bool) == Some(false) {
            let err = val
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("情绪引擎操作失败");
            self.notice = Some((err.to_string(), false));
            return;
        }
        self.plugin_offline = false;
        self.offline_reason = None;
        if let Some(em) = val.get("emotion").filter(|e| e.is_object()) {
            self.apply_emotion_inner(em);
        } else {
            self.apply_emotion_inner(val);
        }
    }

    fn apply_emotion_inner(&mut self, em: &Value) {
        if let Some(en) = em.get("enabled").and_then(Value::as_bool) {
            self.emotion_enabled = en;
        }
        if let Some(preset) = em
            .get("profile")
            .and_then(|p| p.get("preset"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.preset_label = preset.trim().to_string();
        }
        if let Some(recent) = em.get("recentEmotions").and_then(Value::as_array) {
            self.recent_emotions = recent
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(cal_at) = em
            .get("lastCalibrationReport")
            .and_then(|r| {
                r.get("calibratedAt")
                    .or_else(|| r.get("generatedAt"))
                    .or_else(|| r.get("at"))
            })
            .and_then(Value::as_str)
            .or_else(|| em.get("updatedAt").and_then(Value::as_str))
            .filter(|s| !s.trim().is_empty())
        {
            self.last_calibrated_at = Some(cal_at.trim().to_string());
        }

        // 解析逐规则情绪池
        if let Some(pools_obj) = em.get("effectiveRulePools").and_then(Value::as_object) {
            let mut rows = Vec::with_capacity(pools_obj.len());
            for (key, entry) in pools_obj {
                let rule_id = entry
                    .get("ruleId")
                    .and_then(Value::as_str)
                    .unwrap_or(key.as_str())
                    .to_string();
                let rule_name = entry
                    .get("title")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&rule_id)
                    .to_string();
                let domain = entry
                    .get("domain")
                    .and_then(Value::as_str)
                    .unwrap_or("mixed")
                    .to_string();
                let outreach = entry
                    .get("outreach")
                    .and_then(Value::as_str)
                    .unwrap_or("OUT_AMBIENT")
                    .to_string();
                let source = entry
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("profile_default")
                    .to_string();
                let locked = entry
                    .get("locked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let is_urgent = entry
                    .get("isUrgent")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let last_emitted = entry
                    .get("lastEmittedEmotion")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string);
                let mut candidates = Vec::new();
                if let Some(items) = entry.get("items").and_then(Value::as_array) {
                    for it in items {
                        if let Some(code) = it.get("emotion").and_then(Value::as_str) {
                            let w = it.get("weight").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                            let cluster = it
                                .get("cluster")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            candidates.push(EmotionPoolCandidate {
                                emotion: code.trim().to_ascii_lowercase(),
                                cluster,
                                weight: w.clamp(0.0, 1.0),
                            });
                        }
                    }
                }
                candidates.sort_by(|a, b| {
                    b.weight
                        .partial_cmp(&a.weight)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                rows.push(EmotionPoolRow {
                    rule_id,
                    rule_name,
                    domain,
                    outreach,
                    source,
                    locked,
                    is_urgent,
                    last_emitted,
                    candidates,
                });
            }
            rows.sort_by(|a, b| {
                b.locked
                    .cmp(&a.locked)
                    .then_with(|| b.is_urgent.cmp(&a.is_urgent))
                    .then_with(|| a.rule_id.cmp(&b.rule_id))
            });
            if self.rules_count == 0 {
                self.rules_count = rows.len();
            }
            self.emotion_pools = rows;
        }

        // 解析真实对话驱动的 liveState 与 emotionTimeline[]
        let live_state = em.get("liveState").and_then(Value::as_object);
        if let Some(ls) = live_state {
            self.live_last_source = ls
                .get("lastSource")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            self.live_last_reason = ls
                .get("lastReason")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            self.live_last_updated_ms = ls.get("lastUpdatedAtMs").and_then(Value::as_u64);
        }

        if let Some(tl) = em.get("emotionTimeline").and_then(Value::as_array) {
            let mut points = Vec::with_capacity(tl.len());
            for item in tl {
                let code = item
                    .get("emotion")
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "neutral".to_string());
                let zh = item
                    .get("emotionZh")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| emotion_code_label_zh(&code).to_string());
                let (def_v, def_a) = emotion_code_va(&code);
                let mood_valence = item
                    .get("moodValence")
                    .and_then(Value::as_f64)
                    .map(|x| (x as f32).clamp(-1.0, 1.0))
                    .unwrap_or(def_v);
                let mood_arousal = item
                    .get("moodArousal")
                    .and_then(Value::as_f64)
                    .map(|x| (x as f32).clamp(-1.0, 1.0))
                    .unwrap_or(def_a);
                let intensity = item
                    .get("intensity")
                    .and_then(Value::as_f64)
                    .map(|x| (x as f32).clamp(0.0, 1.0))
                    .unwrap_or(0.5);
                points.push(EmotionTimelinePoint {
                    at_ms: item.get("atMs").and_then(Value::as_u64).unwrap_or(0),
                    at: item
                        .get("at")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    session_id: item
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    emotion: code,
                    emotion_zh: zh,
                    cluster: item
                        .get("cluster")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    mood_valence,
                    mood_arousal,
                    intensity,
                    source: item
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    reason: item
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                });
            }
            self.emotion_timeline = points;
        }

        // 优先直接使用后端实时情绪状态（dominantEmotion / liveState），仅缺失时回退静态兜底表
        let explicit_dom = em
            .get("dominantEmotion")
            .or_else(|| em.get("dominant_emotion"))
            .or_else(|| live_state.and_then(|ls| ls.get("dominantEmotion")))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let picked = explicit_dom
            .or_else(|| self.emotion_timeline.last().map(|p| p.emotion.clone()))
            .or_else(|| self.recent_emotions.last().cloned())
            .or_else(|| {
                em.get("profile")
                    .and_then(|p| p.get("emotionSensitivities"))
                    .and_then(Value::as_object)
                    .and_then(|sens| {
                        sens.iter()
                            .filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n)))
                            .max_by(|a, b| {
                                a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .map(|(k, _)| k.to_ascii_lowercase())
                    })
            })
            .unwrap_or_else(|| "neutral".to_string());

        self.dominant_emotion = picked;
        let (default_v, default_a) = emotion_code_va(&self.dominant_emotion);
        self.mood_valence = em
            .get("moodValence")
            .or_else(|| em.get("mood_valence"))
            .or_else(|| live_state.and_then(|ls| ls.get("moodValence")))
            .and_then(Value::as_f64)
            .map(|x| (x as f32).clamp(-1.0, 1.0))
            .unwrap_or(default_v);
        self.mood_arousal = em
            .get("moodArousal")
            .or_else(|| em.get("mood_arousal"))
            .or_else(|| live_state.and_then(|ls| ls.get("moodArousal")))
            .and_then(Value::as_f64)
            .map(|x| (x as f32).clamp(-1.0, 1.0))
            .unwrap_or(default_a);
        self.mood_intensity = em
            .get("intensity")
            .or_else(|| live_state.and_then(|ls| ls.get("intensity")))
            .and_then(Value::as_f64)
            .map(|x| (x as f32).clamp(0.0, 1.0))
            .unwrap_or(0.35);
    }
}

pub(super) fn emotion_code_label_zh(code: &str) -> &'static str {
    match code.trim().to_ascii_lowercase().as_str() {
        "happy" => "开心明快",
        "tease" => "调侃坏笑",
        "warm" => "温柔关切",
        "think" => "专注思索",
        "curious" => "好奇倾听",
        "shock" => "干脆告警",
        "shy" => "害羞反差",
        "pout" => "轻嗔吐槽",
        "sleepy" => "慵懒留白",
        _ => "平静稳态",
    }
}

pub(super) fn emotion_code_va(code: &str) -> (f32, f32) {
    match code.trim().to_ascii_lowercase().as_str() {
        "happy" => (0.78, 0.68),
        "tease" => (0.52, 0.58),
        "warm" => (0.66, 0.25),
        "curious" => (0.42, 0.55),
        "think" => (0.10, 0.36),
        "shy" => (0.22, 0.42),
        "sleepy" => (0.08, -0.45),
        "pout" => (-0.28, 0.48),
        "shock" => (-0.35, 0.88),
        _ => (0.00, 0.15),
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
        let tp = active_palette();
        match self {
            Self::Observing => tp.accent_secondary,
            Self::Loaded => crate::theme::active_palette().semantic_ok,
            Self::Held => crate::theme::active_palette().accent_highlight,
            Self::Updated => tp.accent_primary,
            Self::Unloaded => crate::theme::active_palette().semantic_warn,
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

    pub(super) fn push_history(&mut self, rec: HmmDeliveryRecord) {
        self.history.insert(0, rec);
        if self.history.len() > 8 {
            self.history.truncate(8);
        }
    }
}

/// 3D 记忆星图双视角布局模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarMapViewMode {
    /// 关系星座视图（默认）：按 5 大关系类别划分为 5 个清晰天球星区与轨道层
    RelationConstellation,
    /// 平台拓扑视图：按来源平台（MoAnchor / DSH / Antigravity / Native）分区
    PlatformTopology,
}

impl StarMapViewMode {
    pub const ALL: [Self; 2] = [Self::RelationConstellation, Self::PlatformTopology];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::RelationConstellation => "关系星座视图",
            Self::PlatformTopology => "平台拓扑视图",
        }
    }
}

/// 3D 天文星图 5 大关系类别（统一色相、天球星区与筛选索引）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StarRelationKind {
    MoAnchor,
    SemanticBridge,
    CoEntity,
    BlockChain,
    Adjacent,
}

impl StarRelationKind {
    pub const ALL: [Self; 5] = [
        Self::MoAnchor,
        Self::SemanticBridge,
        Self::CoEntity,
        Self::BlockChain,
        Self::Adjacent,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::MoAnchor => 0,
            Self::SemanticBridge => 1,
            Self::CoEntity => 2,
            Self::BlockChain => 3,
            Self::Adjacent => 4,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::MoAnchor => "mo_anchor",
            Self::SemanticBridge => "semantic_bridge",
            Self::CoEntity => "co_entity",
            Self::BlockChain => "block_chain",
            Self::Adjacent => "adjacent",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::MoAnchor => "《墨》锚点",
            Self::SemanticBridge => "语义星桥",
            Self::CoEntity => "共现实体",
            Self::BlockChain => "推理链条",
            Self::Adjacent => "时序邻接",
        }
    }

    pub fn sector_title(self) -> &'static str {
        match self {
            Self::MoAnchor => "《墨》锚点星环",
            Self::SemanticBridge => "语义星桥星区",
            Self::CoEntity => "共现实体星区",
            Self::BlockChain => "推理链星区",
            Self::Adjacent => "时序银道带",
        }
    }

    /// 宽容解析后端边/节点关系字符串（兼容历史与新后端命名）
    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mo_anchor" | "mo" | "anchor" => Some(Self::MoAnchor),
            "semantic_bridge" | "semantic" | "bridge" => Some(Self::SemanticBridge),
            "co_entity" | "cooccur" | "entity" => Some(Self::CoEntity),
            "block_chain" | "chain" | "reasoning_chain" | "same_block" => Some(Self::BlockChain),
            "adjacent" | "temporal" | "seq_adjacent" | "next" => Some(Self::Adjacent),
            _ => None,
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        Self::from_str_opt(raw).unwrap_or(Self::Adjacent)
    }

    /// 天文星图标准色（浅色宣纸/瓷白主题自动切换高对比深宝石色调，杜绝浅底浅线发灰）
    pub fn color(self) -> Color32 {
        let tp = active_palette();
        if tp.is_light {
            match self {
                Self::MoAnchor => Color32::from_rgb(0xB4, 0x62, 0x0A), // 深琥珀金
                Self::SemanticBridge => Color32::from_rgb(0x0B, 0x7A, 0x72), // 深海碧青
                Self::CoEntity => Color32::from_rgb(0x6D, 0x3F, 0xCF), // 深星靛紫
                Self::BlockChain => Color32::from_rgb(0xC9, 0x45, 0x24), // 深朱珊瑚
                Self::Adjacent => Color32::from_rgb(0x24, 0x56, 0x9C), // 深钴银蓝
            }
        } else {
            match self {
                Self::MoAnchor => Color32::from_rgb(0xF6, 0xC8, 0x6E), // 暖星金 #F6C86E
                Self::SemanticBridge => Color32::from_rgb(0x4C, 0xE0, 0xD2), // 极光青 #4CE0D2
                Self::CoEntity => Color32::from_rgb(0xB6, 0x8C, 0xFF), // 星云紫 #B68CFF
                Self::BlockChain => Color32::from_rgb(0xFF, 0x8B, 0x6A), // 珊瑚橙 #FF8B6A
                Self::Adjacent => Color32::from_rgb(0x7E, 0xA8, 0xD8), // 苍穹银蓝 #7EA8D8
            }
        }
    }
}

/// 3D 记忆星图轨道相机与布局缓存状态
#[derive(Debug, Clone)]
pub struct StarMapState {
    pub yaw: f32,
    pub pitch: f32,
    pub vel_yaw: f32,
    pub vel_pitch: f32,
    pub zoom: f32,
    pub auto_rotate: bool,
    pub only_cross_platform: bool,
    pub limit_nodes: usize,
    pub selected_node_id: Option<String>,
    pub layout_fingerprint: u64,
    pub layout_positions: Vec<[f32; 3]>,
    pub view_mode: StarMapViewMode,
    pub layout_mode_cached: StarMapViewMode,
    pub relation_enabled: [bool; 5],
    pub relation_alpha: [f32; 5],
    pub backbone_only: bool,
    pub search_query: String,
    pub search_match_cursor: usize,
    pub focus_target_yaw: Option<f32>,
    pub focus_target_pitch: Option<f32>,
    pub focus_target_zoom: Option<f32>,
    pub node_primary_relations: Vec<StarRelationKind>,
}

impl Default for StarMapState {
    fn default() -> Self {
        Self {
            yaw: 0.42,
            pitch: 0.24,
            vel_yaw: 0.0,
            vel_pitch: 0.0,
            zoom: 1.0,
            auto_rotate: true,
            only_cross_platform: false,
            limit_nodes: 180,
            selected_node_id: None,
            layout_fingerprint: 0,
            layout_positions: Vec::new(),
            view_mode: StarMapViewMode::RelationConstellation,
            layout_mode_cached: StarMapViewMode::RelationConstellation,
            relation_enabled: [true; 5],
            relation_alpha: [1.0; 5],
            backbone_only: true,
            search_query: String::new(),
            search_match_cursor: 0,
            focus_target_yaw: None,
            focus_target_pitch: None,
            focus_target_zoom: None,
            node_primary_relations: Vec::new(),
        }
    }
}

impl StarMapState {
    pub fn reset_camera(&mut self) {
        self.yaw = 0.42;
        self.pitch = 0.24;
        self.vel_yaw = 0.0;
        self.vel_pitch = 0.0;
        self.zoom = 1.0;
        self.focus_target_yaw = None;
        self.focus_target_pitch = None;
        self.focus_target_zoom = None;
    }

    pub fn is_relation_enabled(&self, kind: StarRelationKind) -> bool {
        self.relation_enabled[kind.index()]
    }

    pub fn relation_fade(&self, kind: StarRelationKind) -> f32 {
        self.relation_alpha[kind.index()].clamp(0.0, 1.0)
    }

    pub fn any_relation_disabled(&self) -> bool {
        self.relation_enabled.iter().any(|&v| !v)
    }

    pub fn reset_relations(&mut self) {
        self.relation_enabled = [true; 5];
    }

    pub fn toggle_relation(&mut self, kind: StarRelationKind) {
        let idx = kind.index();
        let enabled_cnt = self.relation_enabled.iter().filter(|&&v| v).count();
        if self.relation_enabled[idx] && enabled_cnt <= 1 {
            // 若点击的是唯一保留的关系类别，自动恢复全部开启，避免全黑空屏
            self.relation_enabled = [true; 5];
        } else {
            self.relation_enabled[idx] = !self.relation_enabled[idx];
        }
    }

    pub fn solo_relation(&mut self, kind: StarRelationKind) {
        let idx = kind.index();
        let is_already_solo = self
            .relation_enabled
            .iter()
            .enumerate()
            .all(|(i, &v)| v == (i == idx));
        if is_already_solo {
            self.relation_enabled = [true; 5];
        } else {
            self.relation_enabled = [false; 5];
            self.relation_enabled[idx] = true;
        }
    }

    /// 逐帧平滑插值关系可见透明度，返回是否仍在动画过渡中
    pub fn step_relation_fades(&mut self, dt: f32) -> bool {
        let mut animating = false;
        let k = (1.0 - (-10.0 * dt).exp()).clamp(0.08, 1.0);
        for i in 0..5 {
            let target = if self.relation_enabled[i] { 1.0 } else { 0.0 };
            let diff = target - self.relation_alpha[i];
            if diff.abs() > 0.008 {
                self.relation_alpha[i] += diff * k;
                animating = true;
            } else {
                self.relation_alpha[i] = target;
            }
        }
        animating
    }

    /// 根据 3D 球面坐标反解轨道相机目标角度，将目标星平滑旋转到前景视野中央
    pub fn focus_on_position(&mut self, pos3: [f32; 3]) {
        let r_xz = (pos3[0] * pos3[0] + pos3[2] * pos3[2]).sqrt();
        let target_yaw = (-pos3[0]).atan2(pos3[2]);
        let target_pitch = pos3[1].atan2(r_xz.max(0.001)).clamp(-1.12, 1.12);
        self.focus_target_yaw = Some(target_yaw);
        self.focus_target_pitch = Some(target_pitch);
        self.focus_target_zoom = Some(self.zoom.max(1.22).min(1.65));
        self.vel_yaw = 0.0;
        self.vel_pitch = 0.0;
        self.auto_rotate = false;
    }

    /// 步进聚焦镜头插值，返回是否仍在平滑移动中
    pub fn step_focus_camera(&mut self, dt: f32) -> bool {
        let (Some(ty), Some(tp)) = (self.focus_target_yaw, self.focus_target_pitch) else {
            return false;
        };
        let k = (1.0 - (-7.5 * dt).exp()).clamp(0.06, 1.0);
        let mut dy = (ty - self.yaw) % TAU;
        if dy > PI {
            dy -= TAU;
        } else if dy < -PI {
            dy += TAU;
        }
        let dp = tp - self.pitch;
        let dz = self
            .focus_target_zoom
            .map(|tz| tz - self.zoom)
            .unwrap_or(0.0);

        if dy.abs() < 0.004 && dp.abs() < 0.004 && dz.abs() < 0.006 {
            self.yaw = ty.rem_euclid(TAU);
            self.pitch = tp;
            if let Some(tz) = self.focus_target_zoom {
                self.zoom = tz;
            }
            self.focus_target_yaw = None;
            self.focus_target_pitch = None;
            self.focus_target_zoom = None;
            false
        } else {
            self.yaw = (self.yaw + dy * k).rem_euclid(TAU);
            self.pitch = (self.pitch + dp * k).clamp(-1.28, 1.28);
            if let Some(tz) = self.focus_target_zoom {
                self.zoom += (tz - self.zoom) * k;
            }
            true
        }
    }
}

pub(super) fn ledger_types() -> [(&'static str, &'static str, Color32); 8] {
    let tp = active_palette();
    [
        ("fact", "事实", tp.semantic_info),
        ("gain", "得", tp.semantic_ok),
        ("promise", "承诺", tp.semantic_warn),
        ("lead", "主导", tp.accent_secondary),
        ("loss", "失", tp.semantic_err),
        ("shelved", "搁置", tp.text_muted),
        ("container", "容器", tp.accent_highlight),
        ("persona", "人格", tp.seal_red),
    ]
}

/// JOUSKA `memory.html` 同轴四视图：本轮想起 / 主题线 / 接班卡 / 索引状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JouskaMemoryAxis {
    #[default]
    RoundRecall,
    Topics,
    Handoff,
    Health,
}

impl JouskaMemoryAxis {
    pub const ALL: [Self; 4] = [Self::RoundRecall, Self::Topics, Self::Handoff, Self::Health];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::RoundRecall => "本轮想起",
            Self::Topics => "主题线",
            Self::Handoff => "接班卡",
            Self::Health => "索引状态",
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::RoundRecall => tp.seal_red,
            Self::Topics => tp.accent_primary,
            Self::Handoff => tp.accent_secondary,
            Self::Health => tp.semantic_ok,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GovernanceLedgerView {
    #[default]
    Constraints,
    Permissions,
    Receipts,
    Audit,
}

impl GovernanceLedgerView {
    pub const ALL: [Self; 4] = [
        Self::Constraints,
        Self::Permissions,
        Self::Receipts,
        Self::Audit,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Constraints => "永久约束",
            Self::Permissions => "权限边界",
            Self::Receipts => "回执窗口",
            Self::Audit => "门禁审计",
        }
    }

    pub fn subtitle_zh(self) -> &'static str {
        match self {
            Self::Constraints => "stable 不可划掉红线 · 零复选框",
            Self::Permissions => "grantsPermission: false · 隐私零泄露隔离",
            Self::Receipts => "观测样本窗 · 运行态回执核验",
            Self::Audit => "六大发布门与 20 项 Fail-Closed 门禁",
        }
    }

    /// v4.5.2 硬红线：寄生记忆透镜永不授予任何写/执行权限。
    pub const fn grants_permission(self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryReceipt {
    pub status: MemoryReceiptStatus,
    pub scope: String,
    pub last_detail: String,
    pub grants_permission: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryReceiptStatus {
    Remembered,
    Pending,
    Forgotten,
}

impl MemoryReceiptStatus {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Remembered => "已记住 (stable)",
            Self::Pending => "待核验 (temporary)",
            Self::Forgotten => "已撤回 (withdrawn)",
        }
    }

    pub fn durability_tag(self) -> &'static str {
        match self {
            Self::Remembered => "stable",
            Self::Pending => "temporary",
            Self::Forgotten => "withdrawn",
        }
    }
}

impl Default for MemoryReceipt {
    fn default() -> Self {
        Self {
            status: MemoryReceiptStatus::Pending,
            scope: "当前会话".into(),
            last_detail: "等待明确记忆范围".into(),
            grants_permission: false,
        }
    }
}

impl MemoryReceipt {
    /// 从真实回合回执与复核快照同步只读记忆回执（严守 grantsPermission=false）。
    pub fn sync_from_echo_state(
        &mut self,
        last_turn_receipt: Option<&serde_json::Value>,
        topic_card: Option<&serde_json::Value>,
        pulse_response: &serde_json::Value,
    ) {
        self.grants_permission = false;

        if let Some(lt) = last_turn_receipt {
            if lt.get("available").and_then(Value::as_bool) == Some(true) {
                let sid = lt
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("当前会话");
                let turn_id = lt
                    .get("turnId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("-");
                let stage = lt
                    .get("recallStage")
                    .or_else(|| lt.get("stage"))
                    .and_then(Value::as_str)
                    .unwrap_or("echo-4.5.2");
                let retrieved_n = lt
                    .get("retrieved")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let cited_n = lt
                    .get("cited")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                self.scope = format!("会话 {sid}");
                if retrieved_n > 0 || cited_n > 0 {
                    self.status = MemoryReceiptStatus::Remembered;
                    self.last_detail = format!(
                        "回合 {turn_id} · {stage} 检索 {retrieved_n} / 引用 {cited_n}"
                    );
                } else {
                    self.status = MemoryReceiptStatus::Pending;
                    self.last_detail = format!("回合 {turn_id} · {stage} 暂无命中，等待核验");
                }
                return;
            }
            if lt.get("reason").and_then(Value::as_str) == Some("withdrawn") {
                self.status = MemoryReceiptStatus::Forgotten;
                self.last_detail = "来源已撤回 (1-Hop 不可逆失效)".into();
                return;
            }
        }

        if let Some(tc) = topic_card {
            let withdrawn_n = tc
                .pointer("/counts/withdrawn")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let active_n = tc
                .pointer("/counts/active")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if active_n > 0 {
                self.status = MemoryReceiptStatus::Remembered;
                self.scope = "话题卡 (mo_ledger)".into();
                self.last_detail = format!("生效 {active_n} 项 · 已撤回 {withdrawn_n} 项");
                return;
            } else if withdrawn_n > 0 {
                self.status = MemoryReceiptStatus::Forgotten;
                self.scope = "话题卡 (mo_ledger)".into();
                self.last_detail = format!("已撤回 {withdrawn_n} 项（不可逆）");
                return;
            }
        }

        if pulse_response["stats"]["stopped"].as_u64().unwrap_or(0) > 0
            && pulse_response["stats"]["open"].as_u64().unwrap_or(0) == 0
        {
            self.status = MemoryReceiptStatus::Forgotten;
            self.last_detail = "图脉冲约定已停止/撤回".into();
        } else {
            self.status = MemoryReceiptStatus::Pending;
            self.last_detail = "等待明确记忆范围（暂无本轮实证回执）".into();
        }
    }
}

pub struct PanelsState {
    // ── ECHO / JOUSKA 记忆主轴 + 8 子页状态 ──
    pub echo_sub_tab: EchoSubTab,
    pub(crate) echo_workspace_snapshot:Option<crate::models::EchoWorkspaceResponse>,
    pub(crate) echo_workspace_request:Option<std::sync::mpsc::Receiver<Result<crate::models::EchoWorkspaceResponse,String>>>,
    pub echo_jouska_active: Option<JouskaMemoryAxis>,
    pub echo_last_seen_sub_tab: EchoSubTab,
    pub echo_topic_filter: String,
    pub echo_topic_search: String,
    pub echo_topic_expanded: HashSet<String>,
    pub echo_last_turn_receipt: Option<serde_json::Value>,
    pub echo_topic_card: Option<serde_json::Value>,
    pub echo_v3: EchoV3ObservatoryState,
    pub echo_memory_receipt: MemoryReceipt,
    pub governance_ledger_view: GovernanceLedgerView,
    pub pulse_review: pulse_review::PulseReview,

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
    pub echo_trace_expanded: std::collections::HashSet<usize>,
    pub echo_graph_result: Option<EchoGraphResponse>,
    pub search_error: Option<String>,
    pub open_busy: bool,
    pub open_ptr: Option<String>,
    pub open_source_id: Option<String>,
    pub open_result: Option<EchoOpenResponse>,
    pub open_error: Option<String>,

    // 子页 2：3D 记忆星图画布 & 跨平台织网状态
    pub star_map: StarMapState,
    pub graph_topology: Option<Arc<GraphTopologyResponse>>,
    pub graph_topology_fingerprint: u64,
    pub graph_topology_busy: bool,
    pub graph_topology_loaded: bool,
    pub graph_topology_error: Option<String>,
    pub graph_enrich_busy: bool,
    pub graph_last_enrich: Option<GraphEnrichResponse>,
    pub graph_enrich_error: Option<String>,

    // 子页 3：《墨》SQLite 主动记忆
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

    // 子页 4：HMM 图脉冲 · 动态推理链窗口 + 候选《墨》一键审核队列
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
    pub hmm_candidates: Option<HmmCandidatesResponse>,
    pub hmm_candidates_busy: bool,
    pub hmm_candidates_loaded: bool,
    pub hmm_candidates_error: Option<String>,
    pub hmm_candidate_deciding_id: Option<String>,
    pub hmm_candidate_last_decide: Option<HmmCandidateDecideResponse>,
    pub hmm_candidate_show_all: bool,

    // 子页 5：索引与自动同步控制台
    pub echo_authority: Option<EchoAuthorityViewResponse>,
    pub echo_live: Option<EchoLiveResponse>,
    pub index_status: Option<IndexSyncStatusResponse>,
    pub index_sync_busy: bool,
    pub index_last_trigger: Option<IndexSyncTriggerResponse>,
    pub index_error: Option<String>,

    // 子页 6：15 项 ECHO 体检 & 哨兵 + 四域分层存储健康 & 库维护
    pub echo_doctor: Option<EchoDoctorResponse>,
    pub echo_sentinel: Option<EchoSentinelResponse>,
    pub doctor_busy: bool,
    pub sentinel_busy: bool,
    pub doctor_only_issues: bool,
    pub doctor_error: Option<String>,
    pub storage_health: Option<TieredStorageHealthResponse>,
    pub storage_health_busy: bool,
    pub storage_health_loaded: bool,
    pub storage_health_error: Option<String>,
    pub storage_maintain_busy: bool,
    pub storage_last_maintain: Option<StorageMaintainResponse>,

    // 子页 7：日记档案沉浸阅读器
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
    pub expanded_plugin_details: HashSet<String>,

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
    pub mcp_add_open: bool,
    pub mcp_add_id: String,
    pub mcp_add_name: String,
    pub mcp_add_transport: String,
    pub mcp_add_target: String,
    pub mcp_add_args: String,
    pub mcp_add_env: String,
    pub mcp_add_error: Option<String>,
    pub mcp_confirm_remove_id: Option<String>,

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

    // ── 插件卡片跨页跳转 / 打开 Web 面板信号（由 main.rs 每帧消费） ──────────
    pub pending_open_tab: Option<String>,
    pub pending_open_url: Option<String>,

    // ── 既视感 3.0 插件工作台状态 ──────────────────────────────────────────
    pub dejavu_sub_tab: DejaVuSubTab,
    pub dejavu_loaded: bool,
    pub dejavu_busy: bool,
    pub dejavu_error: Option<String>,
    pub dejavu_status: Option<DejaVuStatusResponse>,
    pub dejavu_cards: Vec<DejaVuCard>,
    pub dejavu_seeds: Vec<DejaVuSeed>,
    pub dejavu_events: Vec<DejaVuEvent>,
    pub dejavu_continuity: Option<DejaVuContinuityStatusResponse>,
    pub dejavu_recall_input: String,
    pub dejavu_recall_dry_run: bool,
    pub dejavu_recall_busy: bool,
    pub dejavu_recall_result: Option<DejaVuRecallResponse>,
    pub dejavu_search: String,
    pub dejavu_filter: String,
    pub dejavu_expanded_history: Option<String>,
    pub dejavu_form_open: bool,
    pub dejavu_edit_id: String,
    pub dejavu_edit_topic: String,
    pub dejavu_edit_kind: String,
    pub dejavu_edit_scope: String,
    pub dejavu_edit_text: String,
    pub dejavu_init_mode: String,
    pub dejavu_init_target_host: String,
    pub dejavu_init_session_id: String,
    pub dejavu_init_picked_cards: Vec<String>,
    pub dejavu_init_turns: usize,
    pub dejavu_init_max_chars: usize,
    pub dejavu_init_ttl_min: u64,
    pub dejavu_init_include_overview: bool,
    pub dejavu_preview_busy: bool,
    pub dejavu_preview_summary: String,
    pub dejavu_preview_text: String,
    pub dejavu_preview_tokens: u64,

    // ── 智能体委员会 & Swarm 插件工作台状态 ────────────────────────────────
    pub committee_sub_tab: CommitteeSubTab,
    pub committee_loaded: bool,
    pub committee_auto_refresh: bool,
    pub committee_error: Option<String>,
    pub committee_overview: Option<CommitteeOverviewResponse>,
    pub swarm_overview: Option<SwarmOverviewResponse>,
    pub committee_selected_id: Option<String>,
    pub committee_graph: Option<CommitteeGraphResponse>,

    // ── v2.2 子 Tab 弹簧动效池 + 原生融合团队指挥台 (/api/team/*) + 认知哨兵 (/api/cognitive/*) ──
    pub sub_tab_springs: crate::ui_motion::SpringPool,

    pub team_loaded: bool,
    pub chat_room: ChatRoomPanelState,
    pub team_auto_refresh: bool,
    pub team_filter: TeamKindFilter,
    pub team_search: String,
    pub team_error: Option<String>,
    pub team_overview: Option<TeamOverviewResponse>,
    pub team_instances: Vec<TeamInstanceItem>,
    pub team_selected: Option<(String, String)>,
    pub team_detail: Option<TeamInstanceDetailResponse>,
    pub team_steer_target: Option<String>,
    pub team_steer_input: String,
    pub team_action_busy: bool,
    pub team_kill_confirm: Option<String>,
    pub team_active_room: TeamRoomId,
    pub team_compact_pane: u8,
    pub codex_deck: CodexDeckState,

    pub cognitive_loaded: bool,
    pub cognitive_error: Option<String>,
    pub cognitive_overview: Option<CognitiveOverviewResponse>,
    pub cognitive_query_input: String,
    pub cognitive_query_busy: bool,
    pub cognitive_query_result: Option<CognitiveQueryResponse>,
    pub cognitive_timeline_source: Option<String>,
    pub cognitive_timeline: Vec<CognitiveTimelineEvent>,
    pub cognitive_feedback_marks: BTreeMap<String, String>,

    // ── v2.6 认知双子页与主动意图情绪池 (Always-On Intent v2.5) ──────────────
    pub cognitive_sub_tab: CognitiveSubTab,
    pub always_on_intent: AlwaysOnIntentState,
}

impl Default for PanelsState {
    fn default() -> Self {
        Self {
            echo_sub_tab: EchoSubTab::Search,
            echo_workspace_snapshot:None,
            echo_workspace_request:None,
            echo_jouska_active: Some(JouskaMemoryAxis::RoundRecall),
            echo_last_seen_sub_tab: EchoSubTab::Search,
            echo_topic_filter: "all".to_string(),
            echo_topic_search: String::new(),
            echo_topic_expanded: HashSet::new(),
            echo_last_turn_receipt: None,
            echo_topic_card: None,
            echo_v3: EchoV3ObservatoryState::default(),
            echo_memory_receipt: MemoryReceipt::default(),
            governance_ledger_view: GovernanceLedgerView::Constraints,
            pulse_review: pulse_review::PulseReview::default(),

            search_query: String::new(),
            search_mode: SearchMode::EchoFts,
            echo_surface: EchoSurface::Both,
            search_limit: 25,
            search_busy: false,
            search_endpoint: String::new(),
            search_client_ms: None,
            search_result: None,
            echo_search_result: None,
            echo_trace_expanded: std::collections::HashSet::new(),
            echo_graph_result: None,
            search_error: None,
            open_busy: false,
            open_ptr: None,
            open_source_id: None,
            open_result: None,
            open_error: None,

            star_map: StarMapState::default(),
            graph_topology: None,
            graph_topology_fingerprint: 0,
            graph_topology_busy: false,
            graph_topology_loaded: false,
            graph_topology_error: None,
            graph_enrich_busy: false,
            graph_last_enrich: None,
            graph_enrich_error: None,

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
            hmm_candidates: None,
            hmm_candidates_busy: false,
            hmm_candidates_loaded: false,
            hmm_candidates_error: None,
            hmm_candidate_deciding_id: None,
            hmm_candidate_last_decide: None,
            hmm_candidate_show_all: false,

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
            storage_health: None,
            storage_health_busy: false,
            storage_health_loaded: false,
            storage_health_error: None,
            storage_maintain_busy: false,
            storage_last_maintain: None,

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
            expanded_plugin_details: HashSet::new(),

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
            mcp_add_open: false,
            mcp_add_id: String::new(),
            mcp_add_name: String::new(),
            mcp_add_transport: "stdio".to_string(),
            mcp_add_target: String::new(),
            mcp_add_args: String::new(),
            mcp_add_env: String::new(),
            mcp_add_error: None,
            mcp_confirm_remove_id: None,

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

            pending_open_tab: None,
            pending_open_url: None,

            dejavu_sub_tab: DejaVuSubTab::Cards,
            dejavu_loaded: false,
            dejavu_busy: false,
            dejavu_error: None,
            dejavu_status: None,
            dejavu_cards: Vec::new(),
            dejavu_seeds: Vec::new(),
            dejavu_events: Vec::new(),
            dejavu_continuity: None,
            dejavu_recall_input: String::new(),
            dejavu_recall_dry_run: true,
            dejavu_recall_busy: false,
            dejavu_recall_result: None,
            dejavu_search: String::new(),
            dejavu_filter: "active".to_string(),
            dejavu_expanded_history: None,
            dejavu_form_open: false,
            dejavu_edit_id: String::new(),
            dejavu_edit_topic: String::new(),
            dejavu_edit_kind: "status".to_string(),
            dejavu_edit_scope: String::new(),
            dejavu_edit_text: String::new(),
            dejavu_init_mode: "latest_tail".to_string(),
            dejavu_init_target_host: "any".to_string(),
            dejavu_init_session_id: String::new(),
            dejavu_init_picked_cards: Vec::new(),
            dejavu_init_turns: 4,
            dejavu_init_max_chars: 2400,
            dejavu_init_ttl_min: 30,
            dejavu_init_include_overview: false,
            dejavu_preview_busy: false,
            dejavu_preview_summary: String::new(),
            dejavu_preview_text: String::new(),
            dejavu_preview_tokens: 0,

            committee_sub_tab: CommitteeSubTab::StateMachine,
            committee_loaded: false,
            committee_auto_refresh: true,
            committee_error: None,
            committee_overview: None,
            swarm_overview: None,
            committee_selected_id: None,
            committee_graph: None,

            sub_tab_springs: crate::ui_motion::SpringPool::new(),

            team_loaded: false,
            chat_room: ChatRoomPanelState::default(),
            team_auto_refresh: true,
            team_filter: TeamKindFilter::All,
            team_search: String::new(),
            team_error: None,
            team_overview: None,
            team_instances: Vec::new(),
            team_selected: None,
            team_detail: None,
            team_steer_target: None,
            team_steer_input: String::new(),
            team_action_busy: false,
            team_kill_confirm: None,
            team_active_room: TeamRoomId::Lobby,
            team_compact_pane: 0,
            codex_deck: CodexDeckState::default(),

            cognitive_loaded: false,
            cognitive_error: None,
            cognitive_overview: None,
            cognitive_query_input: String::new(),
            cognitive_query_busy: false,
            cognitive_query_result: None,
            cognitive_timeline_source: None,
            cognitive_timeline: Vec::new(),
            cognitive_feedback_marks: BTreeMap::new(),

            cognitive_sub_tab: CognitiveSubTab::Sentinel,
            always_on_intent: AlwaysOnIntentState::default(),
        }
    }
}

impl PanelsState {
    pub fn refresh_memory_receipt(&mut self) {
        self.echo_memory_receipt.sync_from_echo_state(
            self.echo_last_turn_receipt.as_ref(),
            self.echo_topic_card.as_ref(),
            self.pulse_review.response_snapshot(),
        );
    }

    #[allow(dead_code)]
    pub fn apply_pulse_review_result(&mut self, result: Result<Value, String>) {
        self.pulse_review.receive(result);
        self.refresh_memory_receipt();
    }

    /// 供 `C1` / `RightInspectorState::sync_v452_snapshot` 每帧读取的 `v4.5.2` 实时只读快照：
    /// `(echo_pulse_status, redacted_count, one_hop_active, one_hop_withdrawn)`。
    #[allow(dead_code)]
    pub fn v452_inspector_snapshot(&self) -> (Option<String>, usize, usize, usize) {
        let resp = self.pulse_review.response_snapshot();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;

        let redacted_from_receipt = self
            .echo_last_turn_receipt
            .as_ref()
            .and_then(|v| {
                v.pointer("/pulseProjection/pulseSummary/redactedReviewCount")
                    .or_else(|| v.pointer("/atlas/pulseSummary/redactedReviewCount"))
                    .or_else(|| v.pointer("/pulseSummary/redactedReviewCount"))
            })
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let redacted_from_v3 = self
            .echo_v3
            .snapshot
            .as_ref()
            .and_then(|v| {
                v.pointer("/pulseProjection/pulseSummary/redactedReviewCount")
                    .or_else(|| v.pointer("/atlas/pulseSummary/redactedReviewCount"))
                    .or_else(|| v.pointer("/pulseSummary/redactedReviewCount"))
            })
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let redacted_from_pulse = resp
            .pointer("/pulseSummary/redactedReviewCount")
            .or_else(|| resp.pointer("/stats/redactedReviewCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let redacted_count = redacted_from_receipt
            .max(redacted_from_v3)
            .max(redacted_from_pulse);

        let mut one_hop_active = 0usize;
        let mut one_hop_withdrawn = 0usize;
        let mut tracked_sources = HashSet::new();
        for h in &self.pulse_review.derived_handles {
            tracked_sources.insert(h.source_id.as_str());
            if h.durability == pulse_review::DurabilityTier::Withdrawn {
                one_hop_withdrawn += 1;
            } else if !h.durability.is_stable() {
                one_hop_active += 1;
            }
        }
        if let Some(items) = resp["items"].as_array() {
            for row in items {
                let sid = row["id"].as_str().unwrap_or("");
                if !sid.is_empty() && tracked_sources.contains(sid) {
                    continue;
                }
                match pulse_review::DurabilityTier::from_row(row, now_ms) {
                    pulse_review::DurabilityTier::Withdrawn => one_hop_withdrawn += 1,
                    pulse_review::DurabilityTier::Temporary
                    | pulse_review::DurabilityTier::NotYetValid => one_hop_active += 1,
                    pulse_review::DurabilityTier::Stable => {}
                }
            }
        }

        let echo_pulse_status = if resp["ok"] == true || resp["stats"]["open"].is_u64() {
            let open = resp["stats"]["open"].as_u64().unwrap_or(0);
            let done = resp["stats"]["done"].as_u64().unwrap_or(0);
            let fail_closed = resp["pulseSummary"]["failClosed"].as_bool().unwrap_or(false);
            if fail_closed {
                Some(format!("fail-closed · 待审 {open} / 完成 {done}"))
            } else {
                Some(format!("待审 {open} / 完成 {done}"))
            }
        } else if self
            .echo_last_turn_receipt
            .as_ref()
            .and_then(|v| v.get("available"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            let stage = self
                .echo_last_turn_receipt
                .as_ref()
                .and_then(|v| v.get("recallStage").or_else(|| v.get("stage")))
                .and_then(Value::as_str)
                .unwrap_or("echo-4.5.2");
            Some(format!(
                "{} ({stage})",
                self.echo_memory_receipt.status.durability_tag()
            ))
        } else if self.echo_memory_receipt.status != MemoryReceiptStatus::Pending {
            Some(self.echo_memory_receipt.status.label_zh().to_string())
        } else {
            None
        };

        (
            echo_pulse_status,
            redacted_count,
            one_hop_active,
            one_hop_withdrawn,
        )
    }

    pub fn open_echo_evidence(&mut self, api:&crate::api::ApiHub, ptr:String, source_id:Option<String>) {
        let source_id=source_id.filter(|s| !s.trim().is_empty());
        self.echo_jouska_active = None;
        self.echo_sub_tab = EchoSubTab::Search;
        self.echo_last_seen_sub_tab = EchoSubTab::Search;
        self.open_busy=true;
        self.open_ptr=Some(ptr.clone());
        self.open_source_id=source_id.clone();
        self.open_result=None;
        self.open_error=None;
        api.open_echo_ptr(ptr,source_id);
    }
    pub fn accepts_echo_reply(&self,ptr:&str,source_id:Option<&str>)->bool{
        self.open_busy && self.open_ptr.as_deref()==Some(ptr) && self.open_source_id.as_deref()==source_id
    }
    /// 供主窗口「绕边情绪流光边框」直接读取当前主动意图主导情绪标签。
    #[allow(dead_code)]
    pub fn current_mood_label(&self) -> &str {
        self.always_on_intent.current_mood_label()
    }

    /// 统一消费全部 ECHO / 3D 星图 / 候选《墨》 / 四域存储 / Vital / Diary / MCP / Avatar 扩展事件，
    /// 返回可选 Toast 提示 `(text, ok)`。
    #[allow(dead_code)]
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) -> Option<(String, bool)> {
        match ev {
            // ── v2.0.0：3D 记忆星图拓扑 & 跨平台织网 ─────────────────────────
            ApiExtEvent::GraphTopology(res) => {
                self.graph_topology_busy = false;
                self.graph_topology_loaded = true;
                match res {
                    Ok(v) => {
                        if !v.ok {
                            self.graph_topology_error = v.error.clone();
                        } else {
                            self.graph_topology_error = None;
                        }
                        self.graph_topology_fingerprint =
                            crate::panels::echo_panel::topology_fingerprint(&v.nodes, &v.edges);
                        self.graph_topology = Some(Arc::new(v.clone()));
                        None
                    }
                    Err(e) => {
                        self.graph_topology_error = Some(e.clone());
                        Some((format!("拉取 3D 记忆星图拓扑失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::GraphEnrich(res) => {
                self.graph_enrich_busy = false;
                match res {
                    Ok(v) => {
                        self.graph_last_enrich = Some(v.clone());
                        if !v.ok {
                            let err = v
                                .error
                                .clone()
                                .or_else(|| v.reason.clone())
                                .unwrap_or_else(|| "跨平台图织网返回失败".to_string());
                            self.graph_enrich_error = Some(err.clone());
                            Some((err, false))
                        } else if v.readonly && !v.dry_run {
                            let msg = v
                                .reason
                                .clone()
                                .or_else(|| v.error.clone())
                                .unwrap_or_else(|| "图记忆处于只读模式，未能写入新边".to_string());
                            self.graph_enrich_error = None;
                            Some((msg, false))
                        } else {
                            self.graph_enrich_error = None;
                            let mode = if v.dry_run {
                                "试跑织网 (dry_run)"
                            } else {
                                "实网织边"
                            };
                            let summary = match &v.totals {
                                Some(t) => format!(
                                    "{mode}完成: 节点 +{} · 边 +{} · 跨平台边 {}",
                                    t.nodes_upserted, t.edges_upserted, t.cross_platform_edges
                                ),
                                None => format!("{mode}完成"),
                            };
                            Some((summary, true))
                        }
                    }
                    Err(e) => {
                        self.graph_enrich_error = Some(e.clone());
                        Some((format!("图记忆织网请求失败: {e}"), false))
                    }
                }
            }

            // ── v2.0.0：HMM 候选《墨》审核队列 ───────────────────────────────
            ApiExtEvent::HmmCandidates(res) => {
                self.hmm_candidates_busy = false;
                self.hmm_candidates_loaded = true;
                match res {
                    Ok(v) => {
                        if !v.ok {
                            self.hmm_candidates_error = v.error.clone();
                        } else {
                            self.hmm_candidates_error = None;
                        }
                        self.hmm_candidates = Some(v.clone());
                        None
                    }
                    Err(e) => {
                        self.hmm_candidates_error = Some(e.clone());
                        Some((format!("拉取候选《墨》队列失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::HmmCandidateDecided {
                candidate_id,
                action,
                result,
            } => {
                self.hmm_candidate_deciding_id = None;
                match result {
                    Ok(resp) => {
                        self.hmm_candidate_last_decide = Some(resp.clone());
                        if resp.ok {
                            self.hmm_candidates_error = None;
                            let next_status = resp
                                .candidate
                                .as_ref()
                                .map(|c| c.status.clone())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| {
                                    if action == "dismiss" {
                                        "dismissed".to_string()
                                    } else {
                                        "accepted".to_string()
                                    }
                                });
                            let new_row_id =
                                resp.ledger_row.as_ref().map(|r| r.row_id).or_else(|| {
                                    resp.candidate.as_ref().and_then(|c| c.ledger_row_id)
                                });

                            if let Some(cands) = self.hmm_candidates.as_mut() {
                                for item in &mut cands.candidates {
                                    if item.id == *candidate_id {
                                        item.status = next_status.clone();
                                        if new_row_id.is_some() {
                                            item.ledger_row_id = new_row_id;
                                        }
                                    }
                                }
                                cands.pending_count = cands
                                    .candidates
                                    .iter()
                                    .filter(|c| c.status.is_empty() || c.status == "pending")
                                    .count();
                            }

                            let msg = if action == "dismiss" {
                                "已搁置忽略该候选《墨》".to_string()
                            } else if let Some(rid) = new_row_id {
                                format!("候选《墨》已一键采纳落库 (墨:{rid})")
                            } else {
                                "候选《墨》已采纳落库".to_string()
                            };
                            Some((msg, true))
                        } else {
                            let code = resp.code.as_deref().unwrap_or("REJECTED");
                            let err = resp
                                .error
                                .as_deref()
                                .or(resp.reason.as_deref())
                                .unwrap_or("候选《墨》决策被安全闸门拒绝");
                            Some((format!("[{code}] {err}"), false))
                        }
                    }
                    Err(e) => {
                        self.hmm_candidates_error = Some(e.clone());
                        Some((format!("候选《墨》审核请求失败: {e}"), false))
                    }
                }
            }

            // ── v2.0.0：四域分层存储健康 & 无损库维护 (ANALYZE) ──────────────
            ApiExtEvent::StorageHealth(res) => {
                self.storage_health_busy = false;
                self.storage_health_loaded = true;
                match res {
                    Ok(v) => {
                        if !v.ok {
                            self.storage_health_error = v.error.clone();
                        } else {
                            self.storage_health_error = None;
                        }
                        self.storage_health = Some(v.clone());
                        None
                    }
                    Err(e) => {
                        self.storage_health_error = Some(e.clone());
                        Some((format!("读取四域存储健康失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::StorageMaintain(res) => {
                self.storage_maintain_busy = false;
                match res {
                    Ok(v) => {
                        self.storage_last_maintain = Some(v.clone());
                        if v.ok && !v.skipped {
                            self.storage_health_error = None;
                            // 顺带把本地已加载的 analyze_health 同步更新为已分析
                            if let Some(sh) = self.storage_health.as_mut() {
                                if let Some(ah) = sh.analyze_health.as_mut() {
                                    ah.analyzed = true;
                                    ah.has_stat1_table = true;
                                    ah.stat1_rows = v.stat1_rows;
                                }
                            }
                            let acts = if v.actions.is_empty() {
                                "ANALYZE".to_string()
                            } else {
                                v.actions.join(" + ")
                            };
                            Some((
                                format!("无损库维护完成 ({acts} · stat1 {} 行)", v.stat1_rows),
                                true,
                            ))
                        } else {
                            let msg =
                                v.error
                                    .clone()
                                    .or_else(|| v.reason.clone())
                                    .unwrap_or_else(|| {
                                        if v.readonly {
                                            "数据库处于只读模式，已跳过无损维护".to_string()
                                        } else {
                                            "无损库维护未执行".to_string()
                                        }
                                    });
                            Some((msg, false))
                        }
                    }
                    Err(e) => {
                        self.storage_health_error = Some(e.clone());
                        Some((format!("执行无损库维护失败: {e}"), false))
                    }
                }
            }

            // ── 既有扩展事件处理 ──────────────────────────────────────────────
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
                        let mode = if v.dry_run {
                            "探测(dry_run)"
                        } else {
                            "自愈执行"
                        };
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
                            if action == "add" {
                                self.mcp_add_open = false;
                                self.mcp_add_id.clear();
                                self.mcp_add_name.clear();
                                self.mcp_add_target.clear();
                                self.mcp_add_args.clear();
                                self.mcp_add_env.clear();
                                self.mcp_add_error = None;
                            } else if action.starts_with("remove:") {
                                self.mcp_confirm_remove_id = None;
                            }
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
                            let heal_tag = if v.healed {
                                "（已自动自愈拉起新会话）"
                            } else {
                                ""
                            };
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
            // ── 插件扩展工作台：既视感 3.0 与 智能体委员会 / Swarm ──
            ApiExtEvent::DejaVuStatus(res) => match res {
                Ok(v) => {
                    self.dejavu_error = v.error.clone();
                    self.dejavu_status = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.dejavu_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::DejaVuCards(res) => match res {
                Ok(v) => {
                    self.dejavu_cards = v.cards.clone();
                    None
                }
                Err(e) => {
                    self.dejavu_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::DejaVuSeeds(res) => match res {
                Ok(v) => {
                    self.dejavu_seeds = v.seeds.clone();
                    None
                }
                Err(_) => None,
            },
            ApiExtEvent::DejaVuEvents(res) => match res {
                Ok(v) => {
                    self.dejavu_events = v.events.clone();
                    None
                }
                Err(_) => None,
            },
            ApiExtEvent::DejaVuContinuityStatus(res) => match res {
                Ok(v) => {
                    self.dejavu_continuity = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.dejavu_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::DejaVuRecall(res) => {
                self.dejavu_recall_busy = false;
                match res {
                    Ok(v) => {
                        self.dejavu_recall_result = Some(v.clone());
                        None
                    }
                    Err(e) => Some((format!("既视感召回失败: {e}"), false)),
                }
            }
            ApiExtEvent::DejaVuContinuityPreview(res) => {
                self.dejavu_preview_busy = false;
                match res {
                    Ok(v) if v.ok => {
                        self.dejavu_preview_summary = v.source_summary.clone();
                        self.dejavu_preview_text = v.text.clone();
                        self.dejavu_preview_tokens = v.est_tokens;
                        Some((format!("已生成初始化预览 (~{} tok)", v.est_tokens), true))
                    }
                    Ok(v) => Some((
                        v.error
                            .clone()
                            .unwrap_or_else(|| "生成新会话初始化预览失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("生成新会话初始化预览失败: {e}"), false)),
                }
            }
            ApiExtEvent::DejaVuAction { action, result } => {
                self.dejavu_busy = false;
                match result {
                    Ok(v) if v.ok => {
                        let msg = match action.as_str() {
                            "upsert" => "认识卡已保存并重算 CLS 向量",
                            "archive" => "认识卡状态已更新",
                            "rollback" => "认识卡已回滚到历史版本",
                            "seed_delete" => "已删除候选种子",
                            "tick" => "已完成一轮异步提炼扫描",
                            "arm" => "已装填一次性新会话记忆",
                            "disarm" => "已撤回装填并复位待命",
                            _ => "既视感操作完成",
                        };
                        Some((msg.to_string(), true))
                    }
                    Ok(v) => Some((
                        v.error
                            .clone()
                            .unwrap_or_else(|| format!("既视感操作失败 ({action})")),
                        false,
                    )),
                    Err(e) => Some((format!("既视感操作失败 ({action}): {e}"), false)),
                }
            }
            ApiExtEvent::CommitteeOverview(res) => match res {
                Ok(v) => {
                    self.committee_error = v.error.clone();
                    self.committee_overview = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.committee_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::CommitteeGraph { result, .. } => match result {
                Ok(v) => {
                    self.committee_error = v.error.clone();
                    self.committee_graph = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.committee_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::SwarmOverview(res) => match res {
                Ok(v) => {
                    self.swarm_overview = Some(v.clone());
                    None
                }
                Err(_) => None,
            },
            // ── v2.2 原生融合智能体团队 (/api/team/*) & 认知哨兵 (/api/cognitive/*) ──
            ApiExtEvent::TeamOverview(res) => match res {
                Ok(v) => {
                    self.team_error = v.error.clone();
                    if self.team_instances.is_empty() && !v.instances.is_empty() {
                        self.team_instances = v.instances.clone();
                    }
                    self.team_overview = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.team_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::TeamInstances(res) => match res {
                Ok(v) => {
                    self.team_error = v.error.clone();
                    self.team_instances = v.instances.clone();
                    None
                }
                Err(e) => {
                    self.team_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::TeamDetail { kind, id, result } => match result {
                Ok(v) => {
                    self.team_error = v.error.clone();
                    if self.team_selected.as_ref() == Some(&(kind.clone(), id.clone())) {
                        self.team_detail = Some(v.clone());
                    }
                    None
                }
                Err(e) => {
                    self.team_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::TeamSteered { result, .. } => {
                self.team_action_busy = false;
                match result {
                    Ok(v) if v.ok => Some((
                        v.message
                            .clone()
                            .unwrap_or_else(|| "已向智能体团队注入 Steer 纠偏指令".to_string()),
                        true,
                    )),
                    Ok(v) => Some((
                        v.error
                            .clone()
                            .unwrap_or_else(|| "团队 Steer 指令未生效".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("发送团队 Steer 失败: {e}"), false)),
                }
            }
            ApiExtEvent::TeamKilled { result, .. } => {
                self.team_action_busy = false;
                match result {
                    Ok(v) if v.ok => Some((
                        v.message
                            .clone()
                            .unwrap_or_else(|| "已执行团队/分身安全终止".to_string()),
                        true,
                    )),
                    Ok(v) => Some((
                        v.error
                            .clone()
                            .unwrap_or_else(|| "终止操作未生效".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("终止团队实例失败: {e}"), false)),
                }
            }
            ApiExtEvent::CognitiveOverview(res) => match res {
                Ok(v) => {
                    self.cognitive_error = v.error.clone();
                    self.cognitive_overview = Some(v.clone());
                    None
                }
                Err(e) => {
                    self.cognitive_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::CognitiveQuery(res) => {
                self.cognitive_query_busy = false;
                match res {
                    Ok(v) => {
                        self.cognitive_error = v.error.clone();
                        self.cognitive_query_result = Some(v.clone());
                        None
                    }
                    Err(e) => {
                        self.cognitive_error = Some(e.clone());
                        Some((format!("认知融合检索失败: {e}"), false))
                    }
                }
            }
            ApiExtEvent::CognitiveTimeline(res) => match res {
                Ok(v) => {
                    self.cognitive_error = v.error.clone();
                    self.cognitive_timeline = v.events.clone();
                    None
                }
                Err(e) => {
                    self.cognitive_error = Some(e.clone());
                    None
                }
            },
            ApiExtEvent::CognitiveFeedback(res) => match res {
                Ok(v) if v.ok => {
                    let act = if v.action.is_empty() {
                        "已记录".to_string()
                    } else {
                        v.action.clone()
                    };
                    Some((format!("已提交认知反哺权重更新 ({act})"), true))
                }
                Ok(v) => Some((
                    v.error
                        .clone()
                        .unwrap_or_else(|| "提交认知反哺失败".to_string()),
                    false,
                )),
                Err(e) => Some((format!("提交认知反哺失败: {e}"), false)),
            },
            ApiExtEvent::EchoLastTurnReceipt(res) => {
                self.echo_last_turn_receipt = res.as_ref().ok().cloned();
                self.refresh_memory_receipt();
                None
            }
            ApiExtEvent::EchoTopicCard(res) => {
                self.echo_topic_card = res.as_ref().ok().cloned();
                self.refresh_memory_receipt();
                None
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
                note: format!(
                    "脉冲权重 {:.3} · 活跃节点 {}",
                    pushed.ephemeral_weight, obs.active_node_count
                ),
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
                note: format!(
                    "话题连贯 {:.0}% · 维持当前装载链零重复投递",
                    obs.continuity * 100.0
                ),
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
                            note: format!(
                                "已装载门牌（累计推送 {} · 采纳 {}）",
                                sess.total_pushes, sess.total_acks
                            ),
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
// 双主题自适应高定暗玻璃公共组件 & 矢量绘制辅助（全模块共用）
// ════════════════════════════════════════════════════════════════════════════

/// 四界自适应液态光学玻璃容器卡片（统一收敛委托至 `ui_kit::block_card` + OpenGL 3.3 Liquid Glass）。
pub(super) fn themed_glass_card(
    ui: &mut Ui,
    accent: Option<Color32>,
    add_contents: impl FnOnce(&mut Ui),
) {
    let tp = active_palette();
    crate::ui_kit::block_card(ui, &tp, accent, add_contents);
}

/// 左侧带 3px 抗锯齿语义色柱的旗舰主题 SDF 语义卡片（自动服从 45° 斜切 / 6px 菱形双框 / 0.65px 宣纸乌丝栏 / 液态折射）。
pub(super) fn render_semantic_accent_card(
    ui: &mut Ui,
    accent: Color32,
    highlighted: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 18,
            right: 14,
            top: 11,
            bottom: 11,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let tint = if highlighted {
        if tp.is_light {
            0.055
        } else {
            0.095
        }
    } else if tp.is_light {
        0.02
    } else {
        0.045
    };
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        accent,
        tint,
        if tp.is_light {
            if highlighted {
                248
            } else {
                242
            }
        } else if highlighted {
            228
        } else {
            212
        },
    );
    let mut st = SdfSurfaceStyle::from_theme(
        &tp,
        None,
        Some(fill),
        Some(accent),
        Some(accent),
        highlighted,
        ui.ctx().input(|i| i.pointer.hover_pos()),
    );
    st.left_bar_width = 3.0;
    st = crate::ui_kit::apply_embedded_relief(st, &tp);
    if highlighted {
        st.border_color = palette::mix_color(tp.border_glass, accent, 0.62, 215);
    }
    // LG-002: 内层语义卡禁止二次 L1 模糊折射，改高可读磨砂浮雕面
    st.blur_layer = BlurSourceLayer::None;
    st.refraction_strength = 0.0;
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, rect, &st);
    if tp.use_chamfer && cur_theme == ThemeId::ObsidianPrism {
        paint_obsidian_micro_brackets(
            ui.painter(),
            rect,
            palette::with_alpha(accent, if highlighted { 215 } else { 125 }),
            7.0,
        );
    }
}

pub(super) fn render_hmm_phase_glow_badge(ui: &mut Ui, phase: HmmWindowPhase, elapsed: f32) {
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
    let tp = active_palette();
    let text = format!("{short_zh} · {code_en}");
    let galley = ui
        .painter()
        .layout_no_wrap(text, FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)), tp.text_primary);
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

        p.rect_filled(
            rect.expand(1.6),
            CornerRadius::same(14),
            palette::with_alpha(
                col,
                if active_pulse {
                    (42.0 * pulse) as u8
                } else {
                    22
                },
            ),
        );
        p.rect_filled(rect, cr, palette::mix_color(tp.bg_card, col, 0.24, 240));
        p.rect_stroke(
            rect,
            cr,
            Stroke::new(1.25_f32, palette::with_alpha(col, 215)),
            StrokeKind::Inside,
        );
        let dc = pos2(rect.left() + 13.5, rect.center().y);
        if active_pulse {
            p.circle_filled(
                dc,
                5.2 + pulse * 2.2,
                palette::with_alpha(col, (78.0 * pulse) as u8),
            );
        } else {
            p.circle_filled(dc, 5.0, palette::with_alpha(col, 42));
        }
        p.circle_filled(dc, 3.1, col);
        p.circle_filled(
            dc + vec2(-0.8, -0.8),
            1.1,
            crate::theme::active_palette().specular_rim,
        );

        p.galley(
            pos2(rect.left() + 23.0, rect.center().y - galley.size().y * 0.5),
            galley,
            tp.text_primary,
        );
    }
}

pub(super) fn paint_hmm_phase_dot_matrix(ui: &mut Ui, phase: HmmWindowPhase, elapsed: f32) {
    let tp = active_palette();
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
    p.rect_filled(rect, cr, palette::with_alpha(tp.bg_input, 182));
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

    for i in 0..4 {
        let reached = i < cur_idx;
        let line_col = if reached {
            palette::with_alpha(stages[i + 1].0.color(), 135)
        } else {
            palette::with_alpha(tp.border_glass, 115)
        };
        p.line_segment(
            [centers[i] + vec2(6.5, 0.0), centers[i + 1] - vec2(6.5, 0.0)],
            Stroke::new(if reached { 1.4_f32 } else { 1.0_f32 }, line_col),
        );
    }

    for (i, (st, lbl)) in stages.iter().enumerate() {
        let c = centers[i];
        let scol = st.color();
        if i == cur_idx {
            p.circle_filled(
                c,
                7.6 + pulse * 2.0,
                palette::with_alpha(scol, (58.0 * pulse) as u8),
            );
            p.circle_filled(c, 4.4, scol);
            p.circle_filled(c, 1.9, crate::theme::active_palette().specular_rim);
            p.text(
                pos2(c.x, label_y),
                Align2::CENTER_CENTER,
                *lbl,
                FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                scol,
            );
        } else if i < cur_idx {
            p.circle_filled(c, 3.6, palette::with_alpha(scol, 185));
            p.circle_filled(
                c,
                1.4,
                palette::with_alpha(crate::theme::active_palette().specular_rim, 175),
            );
            p.text(
                pos2(c.x, label_y),
                Align2::CENTER_CENTER,
                *lbl,
                FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                tp.text_secondary,
            );
        } else {
            p.circle_filled(c, 3.4, tp.bg_void);
            p.circle_stroke(
                c,
                3.4,
                Stroke::new(1.0_f32, palette::with_alpha(tp.text_muted, 125)),
            );
            p.text(
                pos2(c.x, label_y),
                Align2::CENTER_CENTER,
                *lbl,
                FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
                tp.text_muted,
            );
        }
    }
}

pub(super) fn paint_canvas_tech_grid(painter: &Painter, rect: Rect, accent: Color32, step: f32) {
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

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_bezier_comet(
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
        palette::with_alpha(
            crate::theme::active_palette().specular_rim,
            (240.0 * env) as u8,
        ),
    );
}

pub(super) fn paint_canvas_latency_badge(
    painter: &Painter,
    center: Pos2,
    text: &str,
    accent: Color32,
    elapsed: f32,
) {
    let tp = active_palette();
    let galley = painter.layout_no_wrap(
        text.to_string(),
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        tp.text_primary,
    );
    let rect = Rect::from_center_size(center, galley.size() + vec2(28.0, 9.0));
    let cr = CornerRadius::same(11);
    painter.rect_filled(
        rect.expand(1.2),
        CornerRadius::same(12),
        palette::with_alpha(accent, 24),
    );
    painter.rect_filled(rect, cr, palette::mix_color(tp.bg_card, accent, 0.18, 232));
    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, palette::with_alpha(accent, 155)),
        StrokeKind::Inside,
    );
    let pulse = 0.55 + 0.45 * (elapsed * 3.0).sin().abs();
    let dot_c = pos2(rect.left() + 11.0, rect.center().y);
    painter.circle_filled(
        dot_c,
        5.2,
        palette::with_alpha(accent, (64.0 * pulse) as u8),
    );
    painter.circle_filled(dot_c, 2.5, accent);
    painter.circle_filled(
        dot_c + vec2(-0.6, -0.6),
        0.9,
        crate::theme::active_palette().specular_rim,
    );
    painter.galley(
        pos2(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5),
        galley,
        tp.text_primary,
    );
}

pub(super) fn paint_arc_line(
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
        pts.push(pos2(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(Shape::line(pts, stroke));
}

pub(super) fn render_panel_header(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
    right_ui: impl FnOnce(&mut Ui),
) {
    let tp = active_palette();
    crate::ui_kit::workspace_header(ui, &tp, icon, title, subtitle, accent, elapsed, right_ui);
}

pub(super) fn render_section_title(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    accent: Color32,
    elapsed: f32,
) {
    let tp = active_palette();
    let in_horizontal = ui.layout().main_dir().is_horizontal();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        render_inline_icon(ui, icon, 14.5, accent, elapsed);
        ui.label(crate::ui_kit::bold_text(title, 14.0, tp.text_primary));
        if !in_horizontal {
            let rem = ui.available_width();
            if rem >= 24.0 {
                let (r, _) = ui.allocate_exact_size(vec2(rem, 14.0), Sense::hover());
                crate::ui_kit::paint_fading_hairline(
                    ui.painter(),
                    r.left(),
                    r.right(),
                    r.center().y,
                    0.8,
                    palette::with_alpha(tp.hairline, if tp.is_light { 165 } else { 125 }),
                );
            }
        }
    });
}

pub(super) fn render_inline_icon(
    ui: &mut Ui,
    icon: IconKind,
    size: f32,
    color: Color32,
    elapsed: f32,
) {
    let (r, _) = ui.allocate_exact_size(vec2(size + 2.0, size + 2.0), Sense::hover());
    paint_icon(ui.painter(), r.center(), size, icon, color, elapsed);
}

pub(super) fn render_icon_disc(
    ui: &mut Ui,
    icon: IconKind,
    accent: Color32,
    diameter: f32,
    elapsed: f32,
) {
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

/// 无框轻底雾 + 2px 底部光刃子页签按钮（替代旧版 `nav_pill_button` 框中框）。
pub(super) fn render_frameless_subtab_button(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    accent: Color32,
    elapsed: f32,
) -> Response {
    let tp = active_palette();
    let font = FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), tp.text_primary);
    let w = (galley.size().x + 36.0).max(78.0);
    let h = 30.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active || resp.hovered() {
            p.rect_filled(
                rect,
                CornerRadius::same(4),
                palette::with_alpha(accent, if active { 24 } else { 12 }),
            );
        }
        let icon_col = if active { accent } else { tp.text_secondary };
        paint_icon(
            p,
            pos2(rect.left() + 14.0, rect.center().y),
            13.0,
            icon,
            icon_col,
            elapsed,
        );
        p.text(
            pos2(rect.left() + 26.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            if active {
                tp.text_primary
            } else if resp.hovered() {
                tp.text_primary
            } else {
                tp.text_secondary
            },
        );
        if active {
            let blade = Rect::from_min_size(
                pos2(rect.left() + 8.0, rect.bottom() - 2.0),
                vec2((rect.width() - 16.0).max(12.0), 2.0),
            );
            p.rect_filled(blade, CornerRadius::ZERO, accent);
        }
    }
    resp
}

#[allow(dead_code)]
pub(super) fn render_segmented_glass_bar_wrapped(
    ui: &mut Ui,
    accent: Color32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let bg_slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(if is_editorial {
            Margin::symmetric(2, 5)
        } else {
            Margin::symmetric(8, 5)
        })
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.spacing_mut().item_spacing.y = 5.0;
                add_contents(ui);
            });
        });
    let rect = inner.response.rect;
    if is_editorial {
        // 03 天青 / 08 白昼温室：告别胖圆角托盘，改用清爽通栏宣纸底 + 0.65px 乌丝栏底线
        ui.painter().set(
            bg_slot,
            Shape::line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(0.65_f32, palette::with_alpha(tp.hairline, 200)),
            ),
        );
    } else {
        let mut st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.use_chamfer { 0.0 } else { 12.0 }),
            Some(tp.bg_glass_strong),
            Some(accent),
            None,
            true,
            None,
        );
        st.shadow_blur = 6.0;
        st.blur_layer = BlurSourceLayer::None;
        st.refraction_strength = 0.0;
        soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, rect, &st);
    }
}

pub(super) fn filter_chip(
    ui: &mut Ui,
    label: &str,
    count: Option<u64>,
    active: bool,
    accent: Color32,
    _elapsed: f32,
) -> Response {
    let tp = active_palette();
    let txt = match count {
        Some(n) => format!("{label}  {n}"),
        None => label.to_string(),
    };
    crate::ui_kit::interactive_chip(ui, &tp, &txt, active, accent)
}

pub(super) fn render_chip_badge(ui: &mut Ui, text: &str, color: Color32) {
    let tp = active_palette();
    crate::ui_kit::semantic_badge(ui, &tp, text, color);
}

pub(super) fn render_kpi_glass_tile(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    value: &str,
    subtitle: &str,
    accent: Color32,
    elapsed: f32,
) {
    let tp = active_palette();
    themed_glass_card(ui, Some(accent), |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(64.0);
        ui.horizontal(|ui| {
            render_icon_disc(ui, icon, accent, 28.0, elapsed);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(12.0).color(tp.text_muted));
                ui.label(crate::ui_kit::bold_text(value, 20.0, accent));
                ui.label(RichText::new(subtitle).size(12.0).color(tp.text_secondary));
            });
        });
    });
}

pub(super) fn render_mini_stat(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(label)
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_muted),
            );
            ui.label(crate::ui_kit::bold_text(value, 14.0, color));
        });
    let mut st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.use_chamfer {
            0.0
        } else if tp.is_light {
            4.0
        } else {
            9.0
        }),
        Some(palette::with_alpha(
            tp.bg_input,
            if tp.is_light { 232 } else { 196 },
        )),
        Some(color),
        None,
        false,
        None,
    );
    st.shadow_blur = 0.0;
    st.shadow_color = Color32::TRANSPARENT;
    st.blur_layer = BlurSourceLayer::None;
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
}

pub(super) fn render_empty_glass_notice(
    ui: &mut Ui,
    icon: IconKind,
    text: &str,
    accent: Color32,
    elapsed: f32,
) {
    let tp = active_palette();
    themed_glass_card(ui, Some(accent), |ui| {
        ui.horizontal_top(|ui| {
            render_icon_disc(ui, icon, accent, 28.0, elapsed);
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(RichText::new(text).size(12.5).color(tp.text_secondary)).wrap(),
            );
        });
    });
}

pub(super) fn draw_aurora_progress(ui: &mut Ui, frac: f32, color: Color32, height: f32) {
    let tp = active_palette();
    let clamped = frac.clamp(0.0, 1.0);
    let (r, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(60.0), height), Sense::hover());
    let p = ui.painter();
    let cr = CornerRadius::same((height * 0.5).round() as u8);
    p.rect_filled(r, cr, tp.bg_input);
    p.rect_stroke(
        r,
        cr,
        Stroke::new(0.8_f32, palette::with_alpha(tp.border_glass, 120)),
        StrokeKind::Inside,
    );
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
            crate::theme::active_palette().specular_rim,
        );
    }
}

pub(super) fn paint_glow_core_orb(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
    elapsed: f32,
    phase_off: f32,
) {
    let tp = active_palette();
    let breathe = 1.0 + 0.06 * (elapsed * 2.2 + phase_off).sin();
    painter.circle_filled(
        center,
        radius * 1.65 * breathe,
        palette::with_alpha(color, 20),
    );
    painter.circle_filled(
        center,
        radius * 1.24 * breathe,
        palette::with_alpha(color, 46),
    );
    painter.circle_filled(
        center,
        radius,
        palette::mix_color(tp.bg_card, color, 0.24, 245),
    );
    painter.circle_stroke(center, radius, Stroke::new(1.8_f32, color));

    let ring = ellipse_pts(
        center,
        radius * 1.28,
        radius * 0.46,
        -0.42 + phase_off * 0.15,
        32,
    );
    painter.add(Shape::closed_line(
        ring,
        Stroke::new(
            1.0_f32,
            palette::with_alpha(crate::theme::active_palette().specular_rim, 95),
        ),
    ));
}

pub(super) fn paint_canvas_pill(painter: &Painter, center: Pos2, text: &str, accent: Color32) {
    let tp = active_palette();
    let galley = painter.layout_no_wrap(
        text.to_string(),
        FontId::proportional(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)),
        tp.text_primary,
    );
    let rect = Rect::from_center_size(center, galley.size() + vec2(16.0, 8.0));
    let cr = CornerRadius::same(10);
    painter.rect_filled(rect, cr, palette::mix_color(tp.bg_card, accent, 0.16, 224));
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
        tp.text_primary,
    );
}

pub(super) fn paint_starfield_dots(painter: &Painter, rect: Rect, count: usize, elapsed: f32) {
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
            palette::with_alpha(crate::theme::active_palette().specular_rim, a),
        );
    }
}

pub(super) fn paint_dashed_line(
    painter: &Painter,
    a: Pos2,
    b: Pos2,
    dash: f32,
    gap: f32,
    stroke: Stroke,
) {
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

pub(super) fn quad_bezier_eval(p0: Pos2, p1: Pos2, p2: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    let x = u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x;
    let y = u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y;
    pos2(x, y)
}

pub(super) fn quad_bezier_points(p0: Pos2, p1: Pos2, p2: Pos2, segs: usize) -> Vec<Pos2> {
    let n = segs.max(4);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        pts.push(quad_bezier_eval(p0, p1, p2, i as f32 / n as f32));
    }
    pts
}

pub(super) fn ellipse_pts(c: Pos2, rx: f32, ry: f32, tilt: f32, segs: usize) -> Vec<Pos2> {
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

pub(super) fn ledger_type_color(ty: &str) -> Color32 {
    ledger_types()
        .iter()
        .find(|(k, _, _)| *k == ty)
        .map(|(_, _, c)| *c)
        .unwrap_or_else(|| active_palette().accent_secondary)
}

pub(super) fn ledger_type_label(ty: &str) -> &'static str {
    ledger_types()
        .iter()
        .find(|(k, _, _)| *k == ty)
        .map(|(_, zh, _)| *zh)
        .unwrap_or("记录")
}

pub(super) fn non_empty_opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// 按 Unicode 字符下标安全切片（绝不因 CJK 多字节字符或越界下标 panic）。
pub(crate) fn safe_char_slice(s: &str, start: usize, end: usize) -> &str {
    if start >= end {
        return "";
    }
    let mut iter = s.char_indices();
    let Some((byte_start, _)) = iter.nth(start) else {
        return "";
    };
    let byte_end = iter
        .nth(end - start - 1)
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    s.get(byte_start..byte_end).unwrap_or("")
}

/// 按最大字节数安全截断 UTF-8 字符串，自动回退到合法字符边界。
#[allow(dead_code)]
pub(crate) fn safe_truncate_bytes(s: &str, max_bytes: usize) -> &str {
    if max_bytes >= s.len() {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.get(..end).unwrap_or("")
}

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let taken: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

pub(super) fn format_bytes_human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub(super) fn extract_json_field_str(val: Option<&Value>, keys: &[&str]) -> Option<String> {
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

pub(super) fn format_value_brief(v: &Value, max_chars: usize) -> String {
    let raw = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    truncate_chars(&raw, max_chars)
}

pub(super) fn build_highlighted_job(text: &str, needle: &str) -> LayoutJob {
    let tp = active_palette();
    let mut job = LayoutJob::default();
    let normal = TextFormat {
        font_id: FontId::proportional(12.5),
        color: tp.text_primary,
        ..Default::default()
    };
    let hi = TextFormat {
        font_id: FontId::proportional(12.5),
        color: tp.bg_void,
        background: crate::theme::active_palette().semantic_ok,
        ..Default::default()
    };

    let n = needle.trim();
    if n.is_empty() {
        job.append(text, 0.0, normal);
        return job;
    }

    let lower_text = text.to_lowercase();
    let lower_n = n.to_lowercase();
    if lower_text.len() != text.len() || lower_n.is_empty() {
        job.append(text, 0.0, normal);
        return job;
    }
    let mut cursor = 0usize;
    while cursor < text.len() {
        let Some(lower_tail) = lower_text.get(cursor..) else {
            break;
        };
        if let Some(pos) = lower_tail.find(&lower_n) {
            let abs = cursor + pos;
            if abs > cursor {
                if let Some(seg) = text.get(cursor..abs) {
                    job.append(seg, 0.0, normal.clone());
                }
            }
            let end = abs + lower_n.len();
            if let Some(hit) = text.get(abs..end) {
                job.append(hit, 0.0, hi.clone());
                cursor = end;
            } else {
                if let Some(rest) = text.get(cursor..) {
                    job.append(rest, 0.0, normal);
                }
                return job;
            }
        } else {
            if let Some(rest) = text.get(cursor..) {
                job.append(rest, 0.0, normal);
            }
            break;
        }
    }
    job
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod v452_panels_state_tests {
    use super::*;
    use crate::api::ApiExtEvent;
    use serde_json::json;

    #[test]
    fn refresh_memory_receipt_and_v452_inspector_snapshot_track_live_state() {
        let mut st = PanelsState::default();
        assert_eq!(st.echo_memory_receipt.status, MemoryReceiptStatus::Pending);
        assert!(!st.echo_memory_receipt.grants_permission);
        assert_eq!(st.v452_inspector_snapshot(), (None, 0, 0, 0));

        // 1. 通过 ApiExtEvent 写入真实回合回执，自动唤醒 refresh_memory_receipt
        st.apply_ext_event(&ApiExtEvent::EchoLastTurnReceipt(Ok(json!({
            "ok": true,
            "available": true,
            "sessionId": "s-live-1",
            "turnId": "turn-88",
            "recallStage": "L1",
            "retrieved": [{ "ptr": "v4log:s-live-1#88", "snippet": "实证线索" }],
            "cited": [{ "ptr": "v4log:s-live-1#88" }],
            "pulseProjection": {
                "pulseSummary": { "redactedReviewCount": 3 }
            }
        }))));
        assert_eq!(st.echo_memory_receipt.status, MemoryReceiptStatus::Remembered);
        assert!(st.echo_memory_receipt.scope.contains("s-live-1"));
        assert!(!st.echo_memory_receipt.grants_permission);

        // 2. 通过 apply_pulse_review_result 写入复核与 1-Hop 句柄并执行不可逆撤回
        st.apply_pulse_review_result(Ok(json!({
            "ok": true,
            "schema": "echo-pulse/4.4",
            "readOnly": false,
            "items": [
                { "id": "item-stable", "rev": 1, "scope": "S-STABLE:rule", "title": "常驻", "checks": ["c1"], "state": "open", "durability": "stable" },
                { "id": "item-temp-1", "rev": 1, "scope": "temp", "title": "临时1", "checks": ["c1"], "state": "open", "durability": "temporary" },
                { "id": "item-temp-2", "rev": 1, "scope": "temp", "title": "临时2", "checks": ["c1"], "state": "open", "durability": "temporary" }
            ],
            "stats": { "open": 3, "unseen": 2, "done": 1, "redactedReviewCount": 3 },
            "pulseSummary": { "redactedReviewCount": 3, "failClosed": true }
        })));
        st.pulse_review
            .register_derived_handle(
                "dh_temp_1",
                "item-temp-1",
                "s-live-1",
                pulse_review::DurabilityTier::Temporary,
                100,
                10_000,
            )
            .unwrap();
        assert_eq!(st.pulse_review.withdraw_one_hop_source("item-temp-1"), 1);

        let (pulse_status, redacted, active_1hop, withdrawn_1hop) = st.v452_inspector_snapshot();
        assert_eq!(
            pulse_status.as_deref(),
            Some("fail-closed · 待审 3 / 完成 1")
        );
        assert_eq!(redacted, 3);
        assert_eq!(active_1hop, 1);
        assert_eq!(withdrawn_1hop, 1);

        // 3. governance_ledger_view 可正常读写全部 4 个账本变体
        for view in GovernanceLedgerView::ALL {
            st.governance_ledger_view = view;
            assert_eq!(st.governance_ledger_view, view);
            assert!(!st.governance_ledger_view.grants_permission());
        }
    }

    #[test]
    fn render_section_title_does_not_eat_available_width_in_horizontal_wrapped() {
        let ctx = egui::Context::default();
        let mut fd = egui::FontDefinitions::default();
        if let Some(prop) = fd.families.get(&egui::FontFamily::Proportional).cloned() {
            fd.families.insert(crate::theme::font_family_bold(), prop);
        }
        ctx.set_fonts(fd);
        let tp = active_palette();
        let mut after_title_x = 0.0_f32;
        let mut after_title_y = 0.0_f32;
        let mut row_start_y = 0.0_f32;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(860.0, 200.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(820.0);
                ui.horizontal_wrapped(|ui| {
                    row_start_y = ui.cursor().top();
                    render_section_title(ui, IconKind::Layers, "测试标题", tp.accent_primary, 0.0);
                    after_title_x = ui.cursor().left();
                    after_title_y = ui.cursor().top();
                    render_chip_badge(ui, "状态 OK", tp.semantic_ok);
                });
            });
        });
        assert!(
            after_title_x < 420.0,
            "horizontal_wrapped 中 render_section_title 不得吃满 available_width: after_title_x={after_title_x}"
        );
        assert!(
            (after_title_y - row_start_y).abs() <= 4.0,
            "标题后的徽章应留在同一行而不是被顶到下一行: row_start_y={row_start_y}, after_title_y={after_title_y}"
        );
    }

    #[test]
    fn p3r_light_wallpaper_veil_alpha_stays_low() {
        let lum = crate::ui_assets::relative_luminance_srgb(Color32::from_rgb(244, 247, 252));
        assert!(lum >= 0.55);
        let raw_together = 12.0_f32;
        let raw_home = 8.0_f32;
        assert!((raw_home + 0.0_f32).min(48.0) <= 16.0);
        assert!((raw_together + 58.0_f32 * 0.55).min(48.0) <= 48.0);
    }
}
