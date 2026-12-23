//! 交互式聚光灯新手指引（Spotlight Coach-Mark Tour · 全模块深度零基础版）
//!
//! 交互体验：
//! 1. 首次使用时弹出轻量询问卡（取消则关闭并记住；确认则进入手把手指引）；
//! 2. 指引态：用上/下/左/右 4 块独立暗幕区域包围**真实控件/页签栏/功能区**（绝不使用假半屏切片），
//!    暗区彻底拦截鼠标点击，高亮区透亮并带主题色呼吸描边；
//! 3. 支持两类步骤：
//!    - 讲解步（ManualNext）：提供「跳过」「上一步（第 2 步起）」「下一步 / 完成」，并在跨子页签讲解时自动切到对应真实子页签；
//!    - 实操点击步（WaitForTab）：隐藏「下一步」按钮，只保留「上一步」与「跳过」，
//!      引导用户亲手点击高亮的顶部模块页签，切换后自动进入该模块的深度逐项讲解；
//! 4. 每帧实测说明卡真实高度并动态避让，确保说明卡完整落在暗幕区、绝不骑在高亮边框上；
//! 5. 无论中途点「跳过」还是最后一步点「完成」，都会进入收尾提醒阶段（FinishReminder），
//!    高亮底部状态栏的「界面指引」按钮并用箭头明确提醒用户以后随时可点这里重新查看。

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, Order, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, Vec2,
};

use crate::theme::active_palette;

const ID_MODULE_SUBTAB_RECT: &str = "spotlight_tour_ctx_module_subtab_rect";
const ID_TEAM_LEFT_RECT: &str = "spotlight_tour_ctx_team_left_rect";
const ID_TEAM_CENTER_RECT: &str = "spotlight_tour_ctx_team_center_rect";
const ID_TEAM_RIGHT_RECT: &str = "spotlight_tour_ctx_team_right_rect";

pub fn reset_ctx_anchors(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.remove::<Rect>(Id::new(ID_MODULE_SUBTAB_RECT));
        d.remove::<Rect>(Id::new(ID_TEAM_LEFT_RECT));
        d.remove::<Rect>(Id::new(ID_TEAM_CENTER_RECT));
        d.remove::<Rect>(Id::new(ID_TEAM_RIGHT_RECT));
    });
}

pub fn record_module_subtab_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(Id::new(ID_MODULE_SUBTAB_RECT), rect));
}

pub fn record_team_left_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(Id::new(ID_TEAM_LEFT_RECT), rect));
}

pub fn record_team_center_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(Id::new(ID_TEAM_CENTER_RECT), rect));
}

pub fn record_team_right_rect(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(Id::new(ID_TEAM_RIGHT_RECT), rect));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourTabId {
    Chat,
    Stage,
    Echo,
    Team,
    Events,
    PluginsHub,
    Settings,
}

/// 每个模块内部要自动切换展示的真实子页签（保证用户看到的就是文字正在讲的）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourSubView {
    None,
    StageLive2D,
    StageVital,
    EchoHub,
    EchoCognitive,
    EchoDejaVu,
    EventsAurabotQq,
    EventsWaker,
    EventsQuestions,
    PluginsWorkshop,
    PluginsDualCore,
    PluginsFederation,
    SettingsModel,
    SettingsTheme,
    SettingsMobile,
    SettingsSoulArk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotlightPhase {
    Idle,
    AskPrompt,
    Guiding(usize),
    /// 点击「跳过」或最后一步「完成」后的收尾提醒：高亮底栏「界面指引」按钮
    FinishReminder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepGate {
    /// 常规讲解步：用户点「下一步 / 完成」推进
    ManualNext,
    /// 互动实操步：隐藏「下一步」，等待用户亲手点击顶部指定模块页签
    WaitForTab {
        target_tab: TourTabId,
        prompt: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourTarget {
    TopNav,
    NewSessionBtn,
    WorkspaceToolbar,
    LeftRail,
    ChatHeaderBar,
    ChatCenterArea,
    Composer,
    TabStage,
    TabEcho,
    TabEvents,
    TabPlugins,
    TabSettings,
    /// 中央灵动岛「工具」聚合域（自动化 / 协作 / 扩展 / 治理）
    TabTools,
    /// 顶栏右侧 ION 三态一键胶囊（回家 / 陪伴 / 专注）
    IonModePill,
    /// 当前模块顶部的真实子页签栏 / 左侧目录栏（灵境/记忆/工具/设置）
    ModuleSubtabBar,
    TeamLeftCol,
    TeamCenterCol,
    TeamRightCol,
    BottomStatus,
    BottomTourBtn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TourObserved {
    pub active_tab: TourTabId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotlightAction {
    None,
    /// 用户取消首次询问，或在收尾提醒点击「知道了，开始使用」后持久化 `spotlightTourCompleted = true`
    MarkCompleted,
    /// 用户确认开始指引：切回对话页并展开左栏
    EnsureChatWorkspace,
    /// 同步当前步骤对应的真实主模块/子页签（点下一步、上一步或自动推进时触发）
    SyncView {
        tab: TourTabId,
        sub_view: TourSubView,
    },
}

/// 每帧由主框架与各模块顺手采集的真实控件坐标
#[derive(Debug, Clone, Default)]
pub struct TourAnchors {
    pub top_nav: Option<Rect>,
    pub new_session_btn: Option<Rect>,
    pub left_rail: Option<Rect>,
    pub workspace_toolbar: Option<Rect>,
    pub chat_header_bar: Option<Rect>,
    pub chat_center_area: Option<Rect>,
    pub composer: Option<Rect>,
    pub tab_chat: Option<Rect>,
    pub avatar_btn: Option<Rect>,
    pub tab_stage: Option<Rect>,
    pub tab_echo: Option<Rect>,
    pub tab_tools: Option<Rect>,
    pub tab_team: Option<Rect>,
    pub tab_events: Option<Rect>,
    pub tab_plugins: Option<Rect>,
    pub tab_settings: Option<Rect>,
    pub ion_mode_btn: Option<Rect>,
    pub module_subtab_bar: Option<Rect>,
    pub team_left_col: Option<Rect>,
    pub team_center_col: Option<Rect>,
    pub team_right_col: Option<Rect>,
    pub top_right_tools: Option<Rect>,
    pub bottom_status: Option<Rect>,
    pub bottom_tour_btn: Option<Rect>,
}

impl TourAnchors {
    pub fn reset_frame(&mut self) {
        *self = Self::default();
    }

    pub fn merge_rect(slot: &mut Option<Rect>, rect: Rect) {
        *slot = Some(match *slot {
            Some(prev) => prev.union(rect),
            None => rect,
        });
    }

    pub fn pull_from_ctx(&mut self, ctx: &egui::Context) {
        ctx.data(|d| {
            self.module_subtab_bar = d.get_temp::<Rect>(Id::new(ID_MODULE_SUBTAB_RECT));
            self.team_left_col = d.get_temp::<Rect>(Id::new(ID_TEAM_LEFT_RECT));
            self.team_center_col = d.get_temp::<Rect>(Id::new(ID_TEAM_CENTER_RECT));
            self.team_right_col = d.get_temp::<Rect>(Id::new(ID_TEAM_RIGHT_RECT));
        });
    }

    pub fn resolve(&self, target: TourTarget) -> Option<Rect> {
        match target {
            TourTarget::TopNav => self.top_nav,
            TourTarget::NewSessionBtn => self.new_session_btn.or(self.left_rail),
            TourTarget::WorkspaceToolbar => self.workspace_toolbar.or(self.left_rail),
            TourTarget::LeftRail => self.left_rail,
            TourTarget::ChatHeaderBar => self
                .chat_header_bar
                .or(self.top_right_tools)
                .or(self.composer),
            TourTarget::ChatCenterArea => self.chat_center_area,
            TourTarget::Composer => self.composer,
            TourTarget::TabStage => self.avatar_btn.or(self.tab_stage).or(self.top_nav),
            TourTarget::TabEcho => self.tab_echo.or(self.top_nav),
            TourTarget::TabTools => self.tab_tools.or(self.top_nav),
            TourTarget::TabEvents => self.tab_events.or(self.tab_tools).or(self.top_nav),
            TourTarget::TabPlugins => self.tab_plugins.or(self.tab_tools).or(self.top_nav),
            TourTarget::TabSettings => self.tab_settings.or(self.top_right_tools).or(self.top_nav),
            TourTarget::IonModePill => self.ion_mode_btn.or(self.top_right_tools),
            TourTarget::ModuleSubtabBar => self.module_subtab_bar.or(self.top_nav),
            TourTarget::TeamLeftCol => self.team_left_col.or(self.tab_team),
            TourTarget::TeamCenterCol => self.team_center_col.or(self.tab_team),
            TourTarget::TeamRightCol => self.team_right_col.or(self.team_center_col),
            TourTarget::BottomStatus => self.bottom_status,
            TourTarget::BottomTourBtn => self.bottom_tour_btn.or(self.bottom_status),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TourStepSpec {
    pub target: TourTarget,
    pub gate: StepGate,
    pub title: &'static str,
    pub body: &'static str,
    pub sync_tab: TourTabId,
    pub sync_sub_view: TourSubView,
}

pub const TOUR_STEPS: &[TourStepSpec] = &[
    // ── 一、对话工作台（步骤 1 ~ 7） ──
    TourStepSpec {
        target: TourTarget::TopNav,
        gate: StepGate::ManualNext,
        title: "认识极简 3 域灵动岛与新顶栏",
        body: "全新方案 B 顶栏按直觉分为左、中、右三区：\n- 最左侧角色头像：点击弹出角色快调轻弹层，换人设/称呼并直达全屏灵境舞台与系统体征\n- 中央 3 域灵动岛：聚焦「工作台」「记忆」「工具」（自动化/协作/扩展/治理）三大高频主域\n- 最右侧 4 枚精简锚点：ION 三态（回家/陪伴/专注）、主题胶囊、设置入口与「···」更多菜单\n\n接下来我们会带你把全站核心模块逐一摸熟！",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::NewSessionBtn,
        gate: StepGate::ManualNext,
        title: "对话 · 新建一段全新的对话",
        body: "想聊一个全新的话题时，点左上角这个「+ 新会话」按钮，就能开启一条干干净净的新聊天，不会把上一个话题的上下文混在一起。",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::WorkspaceToolbar,
        gate: StepGate::ManualNext,
        title: "对话 · 工作区绑定、搜索与排序",
        body: "这一排小工具用来管理你的项目文件夹和历史聊天：\n• 添加：选一个电脑里的本地文件夹绑定为「工作区」，AI 就能直接帮你读里面的文档、整理文件或改代码；\n• 搜索：输入关键词，一秒翻出很久以前的对话；\n• 排序：按最近活跃时间或标题重新排列会话列表。",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::LeftRail,
        gate: StepGate::ManualNext,
        title: "对话 · 左侧会话栏与归档管理",
        body: "左边整栏用来管理你的所有历史对话：\n• 点任意一条对话即可切换回去继续聊；\n• 右键或点菜单可以对重要对话「置顶 / 重命名 / 归档」；\n• 不常用但舍不得删的旧对话收进上方「归档」后，随时还能只读翻看或一键恢复。",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::ChatHeaderBar,
        gate: StepGate::ManualNext,
        title: "对话 · 极简视野与三态切换",
        body: "普通单聊自动收起多余次级顶栏，把垂直空间完全还给对话与画布：\n• 边角微标：左上角随时展开/收起左侧会话栏，右上角按需唤出右翼面板（Ctrl+\\）；\n• 顶栏三态胶囊：随时切换「回家 / 陪伴 / 专注（Alt+F）」，专注态自动收拢边栏并切为纯色护眼底；\n• 项目多稿轮次：当开启多组评选或归档浏览时，上方会自动浮现极简「正在看 / 发往 / 看三稿」细带，绝不发错组。",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::ChatCenterArea,
        gate: StepGate::ManualNext,
        title: "对话 · 聊天主舞台与轻盈开场丸",
        body: "这里用来展示你和 AI 的纯净无框对话正文（长阅读时背景自动柔和压暗，不抢视线）。\n新对话首屏右侧完整留出伴侣画布，左侧轻点任意一枚圆角开场建议丸，就能一键发起巡检、找回记忆或梳理今日待办！",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::Composer,
        gate: StepGate::ManualNext,
        title: "对话 · 底部输入舱（发消息、换模型与换气）",
        body: "平时发消息都在这里操作：\n• 选择工作区：决定这次聊天要不要关联某个本地文件夹；\n• 肺活量 / 换气：代表当前对话剩余记忆容量，快满时点「换气」会自动整理压缩，防止 AI 聊太长变糊涂；\n• 输入框：打字后按 Enter 发送、Shift+Enter 换行，支持直接拖入图片或文件；\n• 底部按钮：可随时切换大模型、调最大步数、贴图或预览发给 AI 的提示词。",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },

    // ── 二、角色头像快调与灵境模块（步骤 8 ~ 10） ──
    TourStepSpec {
        target: TourTarget::TabStage,
        gate: StepGate::WaitForTab {
            target_tab: TourTabId::Stage,
            prompt: "请点击左上角高亮的「角色头像」并选择「进入全屏灵境舞台」",
        },
        title: "动手试试：角色快调与「灵境舞台」",
        body: "对话工作台已经摸透啦！左上角圆角头像随时可调整当前角色人设、称呼、回应风格与桌宠开关，也可一键进入全屏灵境舞台与系统体征。\n请点击左上角头像并进入「全屏灵境舞台」！",
        sync_tab: TourTabId::Chat,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "灵境 (1/2) · 「灵境舞台」形象互动",
        body: "灵境分为「灵境舞台」和「系统体征」两个子页签。\n当前是「灵境舞台」：\n• 可以展示并与 AI 的 Live2D / 立绘形象互动，感受它的实时情绪动作；\n• 支持切换角色形象、试听语音播报，还能开启「纯赏壁纸」全屏欣赏（按 Esc 随时恢复）。",
        sync_tab: TourTabId::Stage,
        sync_sub_view: TourSubView::StageLive2D,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "灵境 (2/2) · 「系统体征」健康体检",
        body: "已为你切到「系统体征」子页签！这里相当于软件的体检中心：\n• 一眼查看核心引擎心跳、响应延迟曲线和电脑资源水位；\n• 查看 5 大外部宿主连接是否正常、换气自愈和后台自主运行日志；\n• 遇到卡顿或连不上时，在这里点一键诊断/自愈最管用。",
        sync_tab: TourTabId::Stage,
        sync_sub_view: TourSubView::StageVital,
    },

    // ── 三、记忆模块（步骤 11 ~ 14） ──
    TourStepSpec {
        target: TourTarget::TabEcho,
        gate: StepGate::WaitForTab {
            target_tab: TourTabId::Echo,
            prompt: "请点击中央灵动岛高亮的「记忆」页签",
        },
        title: "动手试试：进入「记忆」模块",
        body: "AgentSoul 最大的特色是「越用越懂你」。\n请点击中央灵动岛高亮的「记忆」页签，看看 AI 的长期大脑与「本轮想起」证据织线！",
        sync_tab: TourTabId::Stage,
        sync_sub_view: TourSubView::StageVital,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "记忆 (1/3) · 「记忆中枢 (ECHO)」",
        body: "「记忆」顶部有 3 大子页签，当前是核心的「记忆中枢」：\n• 真 ECHO 检索：像百度一样搜索 AI 记住的所有历史事实；\n• 3D 记忆星图：用可视化星空图看知识点之间的关联；\n• 《墨》主动记忆 & 日记档案：翻看、手动补充或删除 AI 记下的每条笔记和日记；\n• 索引与同步 / 15 项体检：一键检查或重建记忆索引，确保 AI 找得准。",
        sync_tab: TourTabId::Echo,
        sync_sub_view: TourSubView::EchoHub,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "记忆 (2/3) · 「认知与情绪」",
        body: "已为你切到「认知与情绪」子页签！\n• 认知哨兵：实时监控 AI 的上下文理解是否跑偏；\n• 主动意图与情绪池：记录 AI 对你当前心情与待办意图的感知权重，让它能在合适的时候主动给你贴心提醒。",
        sync_tab: TourTabId::Echo,
        sync_sub_view: TourSubView::EchoCognitive,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "记忆 (3/3) · 「既视感认识卡」",
        body: "已为你切到「既视感认识卡」子页签！\n• 每次聊到新人物、新项目或你的重要习惯，AI 会自动沉淀成一张张「认识卡」；\n• 下次开新对话提到相关话题时，AI 会瞬间想起这些背景，不用你一遍遍重复介绍；你也可以在这里随时查看和管理它们。",
        sync_tab: TourTabId::Echo,
        sync_sub_view: TourSubView::EchoDejaVu,
    },

    // ── 四、工具 · 协作模块（步骤 15 ~ 18） ──
    TourStepSpec {
        target: TourTarget::TabTools,
        gate: StepGate::ManualNext,
        title: "进入「工具」聚合容器 · 协作 / 自动化 / 扩展 / 治理",
        body: "所有高级能力都收敛在中央灵动岛的「工具」主域里，内部左侧 180px 导航轨承载 4 大子区：\n- 自动化（AuraBot / QQ / 唤醒审批）\n- 协作（多 AI Swarm 群聊与委员会）\n- 扩展（微内核插件 / 双核 MCP / 联邦）\n- 治理（长期观察 / 例行维护 / 常驻规则 / 工程验收四大台账）\n\n点击「下一步」进入「协作」多 AI 作战室！",
        sync_tab: TourTabId::Echo,
        sync_sub_view: TourSubView::EchoDejaVu,
    },
    TourStepSpec {
        target: TourTarget::TeamLeftCol,
        gate: StepGate::ManualNext,
        title: "团队 (1/3) · 左侧群聊列表与筛选",
        body: "左边是你的所有多 AI 协作群：\n• 点「+ 发起群聊」可以像建微信群一样拉起一个新的 AI 团队；\n• 上方支持搜索群聊、按类型筛选（全部 / Codex / Swarm / 委员会），还能查看实时模型省钱与额度状态；\n• 点任意群聊即可切进去看讨论进度。",
        sync_tab: TourTabId::Team,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::TeamCenterCol,
        gate: StepGate::ManualNext,
        title: "团队 (2/3) · 中央作战群聊区",
        body: "中间就是你和多个 AI 一起讨论的主战场：\n• 顶部可以点「+ 拉 CLI / + 拉 Soul」随时把更多 AI 拉进群；\n• 底部输入框上方可以一键点「@全体」或「@某个成员」点名派活，也可以点「继续推进 / 跑测验真 / 汇总交卷」让它们自动把活干完。",
        sync_tab: TourTabId::Team,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::TeamRightCol,
        gate: StepGate::ManualNext,
        title: "团队 (3/3) · 右侧群信息抽屉",
        body: "右边「群信息」抽屉有 3 个超好用的监控页签：\n• 成员名册：查看群里每个 AI 当前在忙什么、是谁的分身，点「@Ta」直接喊话；\n• 源码 Diff：AI 改完代码后，直接在这里对照看它改了哪几行；\n• 日志与轨迹：像回放录像一样查看每一步工具调用记录。",
        sync_tab: TourTabId::Team,
        sync_sub_view: TourSubView::None,
    },

    // ── 五、工具 · 自动化（灵犀）模块（步骤 19 ~ 22） ──
    TourStepSpec {
        target: TourTarget::TabEvents,
        gate: StepGate::WaitForTab {
            target_tab: TourTabId::Events,
            prompt: "请点击工具左轨高亮的「自动化」子区",
        },
        title: "动手试试：切换到工具 · 「自动化」",
        body: "出门在外不在电脑旁，也想用手机随时找家里的 AI 干活？\n请点击工具左侧导航轨高亮的「自动化」看看 AuraBot 与 QQ 打通！",
        sync_tab: TourTabId::Team,
        sync_sub_view: TourSubView::None,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "灵犀 (1/3) · 「原生工坊」与「QQ / OneBot 打通」",
        body: "灵犀顶部有 5 个子页签：\n• 「灵犀原生工坊」提供 4 步向导配置机器人基础参数；\n• 当前展示的「QQ / OneBot 打通」可以点「探测」和「一键连接」，把 AgentSoul 接入 QQ 机器人——以后在手机 QQ 里发消息就能遥控电脑上的 AI 帮你办事！",
        sync_tab: TourTabId::Events,
        sync_sub_view: TourSubView::EventsAurabotQq,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "灵犀 (2/3) · 「唤醒台账 (Waker)」",
        body: "已为你切到「唤醒台账」子页签！\n• 这里记录所有由定时任务或外部事件自动唤醒 AI 执行的操作；\n• 顶部可按「待拍板 / 已完成 / 审计 / 自动 / 拦截」筛选；遇到敏感操作，你可以亲自点「批准放行」或「搁置/拦截」来把关，安全可控。",
        sync_tab: TourTabId::Events,
        sync_sub_view: TourSubView::EventsWaker,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "灵犀 (3/3) · 「向你提问」与「事件出站」",
        body: "已为你切到「向你提问」子页签！\n• 当后台 AI 干活遇到拿不准的选择时，会把问题发到这里等你拍板答复；\n• 最右侧的「事件出站 (Outbox)」则像快递单号记录一样，让你随时核对发往 QQ 或外部系统的每条消息有没有成功送达。",
        sync_tab: TourTabId::Events,
        sync_sub_view: TourSubView::EventsQuestions,
    },

    // ── 六、工具 · 扩展与治理模块（步骤 23 ~ 26） ──
    TourStepSpec {
        target: TourTarget::TabPlugins,
        gate: StepGate::WaitForTab {
            target_tab: TourTabId::PluginsHub,
            prompt: "请点击工具左轨高亮的「扩展」子区",
        },
        title: "动手试试：切换到工具 · 「扩展」",
        body: "想给 AI 装上更多新技能，或者把其他 AI 软件也接进来？\n请点击工具左轨高亮的「扩展」（此外左轨底部的「治理」台账可查看系统观察、维护、规则与验收）！",
        sync_tab: TourTabId::Events,
        sync_sub_view: TourSubView::EventsQuestions,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "插件 (1/3) · 「微内核插件工坊」与时光机快照",
        body: "插件顶部有 3 个子页签，当前是「微内核插件工坊」：\n• 左侧卡片展示所有内置/扩展插件，每个都可以一键「打开面板 / 热重载 / 停用」；\n• 右上角「拍摄时光机快照」+ 右侧「一键回滚」是超实用的后悔药——改乱任何插件配置时，点一下就能秒退回之前的稳定状态！",
        sync_tab: TourTabId::PluginsHub,
        sync_sub_view: TourSubView::PluginsWorkshop,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "插件 (2/3) · 「Harness 双核自愈 & MCP Hub」",
        body: "已为你切到「Harness · 双核自愈 & MCP Hub」子页签！\n• MCP Hub 用来把 Claude、Codex、Antigravity 等其他 AI 工具和 AgentSoul 联通，共享同一套记忆和工具；\n• 同时实时监控双核运行状态，出异常时支持自动恢复。",
        sync_tab: TourTabId::PluginsHub,
        sync_sub_view: TourSubView::PluginsDualCore,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "插件 (3/3) · 「跨平台联邦星图 & 自愈直投」",
        body: "已为你切到「跨平台联邦星图」子页签！\n• 如果你在多台设备或多个 AI 宿主间协同工作，这里可以直观看到所有互联节点的在线状态、消息直投日志和同步健康度。",
        sync_tab: TourTabId::PluginsHub,
        sync_sub_view: TourSubView::PluginsFederation,
    },

    // ── 七、设置模块（步骤 27 ~ 31） ──
    TourStepSpec {
        target: TourTarget::TabSettings,
        gate: StepGate::WaitForTab {
            target_tab: TourTabId::Settings,
            prompt: "请点击右上角高亮的「设置」锚点",
        },
        title: "动手试试：进入「设置」模块",
        body: "新手安装好软件后最先要用的核心模块来啦！\n请点击顶栏右上角高亮的「设置」入口！",
        sync_tab: TourTabId::PluginsHub,
        sync_sub_view: TourSubView::PluginsFederation,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "设置 (1/4) · 「模型与核心配置」（新手必看）",
        body: "左侧是全部设置目录，当前是「模型与核心配置」：\n• 第一次使用时，在这里添加你的大模型供应商，填入 API Key 和中转站地址（Base URL）；\n• 点「同步模型」就能拉出可用模型列表并设为默认，配完这一步就能立刻愉快聊天啦！",
        sync_tab: TourTabId::Settings,
        sync_sub_view: TourSubView::SettingsModel,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "设置 (2/4) · 「主题中心」个性化换肤",
        body: "已为你切到「主题中心」：\n• 内置 12 套风格迥异的主题（如电青、星穹液璃、白昼温室等），点击即刻实时预览换肤；\n• 还可以自定义背景壁纸、调整全局字号和透明/动效强度，把软件打扮成你最喜欢的样子。",
        sync_tab: TourTabId::Settings,
        sync_sub_view: TourSubView::SettingsTheme,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "设置 (3/4) · 「宿主工作区」与「手机配对」",
        body: "已为你切到「手机配对与远程」：\n• 在这里可以一键生成 6 位配对码或二维码，用手机端扫码即可随时远程连接你电脑上的 AgentSoul；\n• 上一项「宿主与专属工作区」则用于管理 5 大开发工具的自动接入与默认工作目录。",
        sync_tab: TourTabId::Settings,
        sync_sub_view: TourSubView::SettingsMobile,
    },
    TourStepSpec {
        target: TourTarget::ModuleSubtabBar,
        gate: StepGate::ManualNext,
        title: "设置 (4/4) · 「灵魂方舟」备份与「提示音播报」",
        body: "已为你切到「灵魂方舟」：\n• 灵魂方舟支持零凭据加密导出与离线恢复——换新电脑或重装系统前点一次备份，你的全部记忆、人格卡和配置都能完整搬家；\n• 下方「提示音与播报」可开关消息提示音和 AI 语音朗读，「开发者账户与生态」提供高级诊断入口。",
        sync_tab: TourTabId::Settings,
        sync_sub_view: TourSubView::SettingsSoulArk,
    },

    // ── 八、全局收尾工具（步骤 32 ~ 33） ──
    TourStepSpec {
        target: TourTarget::IonModePill,
        gate: StepGate::ManualNext,
        title: "顶栏右侧 4 锚：ION 三态、主题、设置与更多",
        body: "右上角精简为 4 枚高辨识锚点：\n- ION 三态胶囊（回家 / 陪伴 / 专注）：左键循环、右键直选，全局 Alt+F 一键秒切「专注」（纯色实底 + 0ms 零动画，把视觉带宽全让给阅读与评选）；\n- 主题胶囊：左键打开主题中心，右键快切皮肤；\n- 设置入口：直达模型与系统配置；\n- 「···」更多菜单：居中/全宽（1180px）、悬浮桌宠、纯白极简低功耗、Powertools 仪表盘与 F5 刷新都在这里。",
        sync_tab: TourTabId::Settings,
        sync_sub_view: TourSubView::SettingsSoulArk,
    },
    TourStepSpec {
        target: TourTarget::BottomStatus,
        gate: StepGate::ManualNext,
        title: "底部状态栏与实用小开关",
        body: "最下面这一条是全局状态栏：\n• 关窗停 Core：决定点右上角 X 时要不要一并关闭后台引擎；\n• Web 面板：在浏览器里打开网页版界面；\n• 指令板 Ctrl+K：按 Ctrl+K 可以像搜索框一样秒跳任意功能；\n• 新手向导：5 步快速配模型、建记忆索引的配置向导；\n• 右侧还有「反馈 / 提 Issue」和一键「检查更新」。",
        sync_tab: TourTabId::Settings,
        sync_sub_view: TourSubView::SettingsSoulArk,
    },
];

#[derive(Debug, Clone)]
pub struct SpotlightTourState {
    pub phase: SpotlightPhase,
    pub completed: bool,
    pub prompted_this_launch: bool,
    pub anchors: TourAnchors,
    /// 记录上一帧对应步骤的实测卡片尺寸，避免因估高偏小导致卡片骑在高亮边框上
    measured_step: Option<usize>,
    measured_card_size: Option<Vec2>,
    measured_finish_card_size: Option<Vec2>,
}

impl Default for SpotlightTourState {
    fn default() -> Self {
        Self {
            phase: SpotlightPhase::Idle,
            completed: false,
            prompted_this_launch: false,
            anchors: TourAnchors::default(),
            measured_step: None,
            measured_card_size: None,
            measured_finish_card_size: None,
        }
    }
}

impl SpotlightTourState {
    pub fn is_open(&self) -> bool {
        !matches!(self.phase, SpotlightPhase::Idle)
    }

    pub fn maybe_prompt_first_time(&mut self, other_modal_open: bool) {
        if self.completed || self.prompted_this_launch || other_modal_open || self.is_open() {
            return;
        }
        self.prompted_this_launch = true;
        self.phase = SpotlightPhase::AskPrompt;
    }

    /// 手动启动（如点击底栏「界面指引」按钮）：直接从第 1 步开始
    pub fn start_now(&mut self) {
        self.prompted_this_launch = true;
        self.measured_step = None;
        self.measured_card_size = None;
        self.phase = SpotlightPhase::Guiding(0);
    }

    /// 进入收尾提醒（无论跳过还是完成最后一步，都提醒用户底栏「界面指引」的位置）
    pub fn enter_finish_reminder(&mut self) {
        self.measured_finish_card_size = None;
        self.phase = SpotlightPhase::FinishReminder;
    }

    pub fn dismiss_and_complete(&mut self) -> SpotlightAction {
        self.phase = SpotlightPhase::Idle;
        self.completed = true;
        SpotlightAction::MarkCompleted
    }

    pub fn confirm_start(&mut self) -> SpotlightAction {
        self.measured_step = None;
        self.measured_card_size = None;
        self.phase = SpotlightPhase::Guiding(0);
        SpotlightAction::EnsureChatWorkspace
    }

    pub fn next_step(&mut self) -> SpotlightAction {
        if let SpotlightPhase::Guiding(idx) = self.phase {
            if idx + 1 < TOUR_STEPS.len() {
                let next_idx = idx + 1;
                self.phase = SpotlightPhase::Guiding(next_idx);
                let spec = &TOUR_STEPS[next_idx];
                return SpotlightAction::SyncView {
                    tab: spec.sync_tab,
                    sub_view: spec.sync_sub_view,
                };
            } else {
                self.enter_finish_reminder();
                return SpotlightAction::None;
            }
        }
        SpotlightAction::None
    }

    pub fn prev_step(&mut self) -> SpotlightAction {
        if let SpotlightPhase::Guiding(idx) = self.phase {
            if idx > 0 {
                let prev_idx = idx - 1;
                self.phase = SpotlightPhase::Guiding(prev_idx);
                let spec = &TOUR_STEPS[prev_idx];
                return SpotlightAction::SyncView {
                    tab: spec.sync_tab,
                    sub_view: spec.sync_sub_view,
                };
            }
        }
        SpotlightAction::None
    }

    /// 检查当前互动实操步是否已由用户完成，若是则自动进入下一步并返回需同步的子页签动作
    pub fn check_auto_advance(&mut self, observed: TourObserved) -> Option<SpotlightAction> {
        if let SpotlightPhase::Guiding(idx) = self.phase {
            if let Some(spec) = TOUR_STEPS.get(idx) {
                let satisfied = match spec.gate {
                    StepGate::ManualNext => false,
                    StepGate::WaitForTab { target_tab, .. } => observed.active_tab == target_tab,
                };
                if satisfied {
                    return Some(self.next_step());
                }
            }
        }
        None
    }
}

/// 渲染聚光灯新手指引浮层；应在所有常规面板与模态窗之后调用
pub fn render_spotlight_tour(
    ctx: &egui::Context,
    state: &mut SpotlightTourState,
    observed: TourObserved,
    elapsed: f32,
) -> SpotlightAction {
    if !state.is_open() {
        return SpotlightAction::None;
    }

    // 拉取本帧各模块写入 ctx 的真实子页签/侧栏坐标
    state.anchors.pull_from_ctx(ctx);

    // 先检查实操步是否刚刚被用户点击完成
    if let Some(auto_act) = state.check_auto_advance(observed) {
        ctx.request_repaint();
        return auto_act;
    }

    // Esc 快捷键处理：AskPrompt 直接取消并记住；Guiding 进入收尾提醒；FinishReminder 结束并记住
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        return match state.phase {
            SpotlightPhase::AskPrompt | SpotlightPhase::FinishReminder => {
                state.dismiss_and_complete()
            }
            SpotlightPhase::Guiding(_) => {
                state.enter_finish_reminder();
                ctx.request_repaint();
                SpotlightAction::None
            }
            SpotlightPhase::Idle => SpotlightAction::None,
        };
    }

    let tp = active_palette();
    let screen = ctx.screen_rect();

    match state.phase {
        SpotlightPhase::Idle => SpotlightAction::None,
        SpotlightPhase::AskPrompt => render_ask_prompt(ctx, state, screen, &tp),
        SpotlightPhase::Guiding(step) => {
            render_guiding_overlay(ctx, state, step, screen, &tp, elapsed)
        }
        SpotlightPhase::FinishReminder => render_finish_reminder(ctx, state, screen, &tp, elapsed),
    }
}

fn render_ask_prompt(
    ctx: &egui::Context,
    state: &mut SpotlightTourState,
    screen: Rect,
    tp: &crate::theme::ThemePalette,
) -> SpotlightAction {
    let mut action = SpotlightAction::None;
    let dim_alpha = if tp.is_light { 132 } else { 168 };
    let dim_color = Color32::from_rgba_unmultiplied(8, 12, 22, dim_alpha);

    egui::Area::new(Id::new("spotlight_tour_prompt_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
            ui.painter().rect_filled(r, CornerRadius::ZERO, dim_color);
        });

    let card_w = 456.0_f32.min(screen.width() - 32.0);
    let card_bg = if tp.is_light {
        Color32::from_rgb(252, 253, 255)
    } else {
        Color32::from_rgb(24, 28, 40)
    };

    egui::Area::new(Id::new("spotlight_tour_prompt_card"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .interactable(true)
        .show(ctx, |ui| {
            Frame::NONE
                .fill(card_bg)
                .stroke(Stroke::new(1.25_f32, tp.accent_primary))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(22))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 96),
                })
                .show(ui, |ui| {
                    ui.set_width(card_w - 44.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("欢迎来到 AgentSoul")
                                .size(17.0)
                                .text_style(egui::TextStyle::Button)
                                .color(tp.accent_primary),
                        );
                    });
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(
                            "检测到你是第一次使用 AgentSoul！\n需要带你做一遍「零基础全模块界面指引」吗？\n\n我们会依次高亮角色头像、3 域灵动岛（工作台、记忆、工具）、\nION 三态与设置等核心入口，随时都可以跳过。",
                        )
                        .size(13.5)
                        .color(tp.text_primary),
                    );
                    ui.add_space(18.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let start_btn = egui::Button::new(
                            RichText::new("开始指引")
                                .size(13.0)
                                .text_style(egui::TextStyle::Button)
                                .color(Color32::WHITE),
                        )
                        .fill(tp.accent_primary)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(96.0, 32.0));
                        if ui.add(start_btn).clicked() {
                            action = state.confirm_start();
                        }

                        ui.add_space(8.0);

                        let cancel_btn = egui::Button::new(
                            RichText::new("取消，直接使用")
                                .size(13.0)
                                .color(tp.text_secondary),
                        )
                        .fill(tp.surface_2)
                        .stroke(Stroke::new(1.0_f32, tp.hairline))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(112.0, 32.0));
                        if ui.add(cancel_btn).clicked() {
                            action = state.dismiss_and_complete();
                        }
                    });
                });
        });

    action
}

fn estimate_step_card_height(spec: &TourStepSpec, has_wait_prompt: bool) -> f32 {
    let mut visual_lines = 0usize;
    for line in spec.body.split('\n') {
        let chars = line.chars().count();
        visual_lines += (chars.saturating_add(23) / 24).max(1);
    }
    let base = 112.0_f32 + (visual_lines as f32) * 19.5_f32;
    let prompt_extra = if has_wait_prompt { 46.0_f32 } else { 0.0_f32 };
    (base + prompt_extra).clamp(170.0, 440.0)
}

fn render_guiding_overlay(
    ctx: &egui::Context,
    state: &mut SpotlightTourState,
    step_idx: usize,
    screen: Rect,
    tp: &crate::theme::ThemePalette,
    elapsed: f32,
) -> SpotlightAction {
    let total = TOUR_STEPS.len();
    let idx = step_idx.min(total.saturating_sub(1));
    let spec = &TOUR_STEPS[idx];
    let target_opt = state.anchors.resolve(spec.target);
    let hole = target_opt
        .map(|r| r.expand(6.0).intersect(screen))
        .filter(|r| r.width() > 4.0 && r.height() > 4.0);

    paint_spotlight_mask_and_ring(ctx, screen, hole, tp, elapsed, "spotlight_mask");

    let wait_prompt: Option<&'static str> = match spec.gate {
        StepGate::ManualNext => None,
        StepGate::WaitForTab { prompt, .. } => {
            if hole.is_some() {
                Some(prompt)
            } else {
                None
            }
        }
    };

    let card_w = 398.0_f32.min(screen.width() - 32.0);
    let layout_size = if state.measured_step == Some(idx) {
        state.measured_card_size.unwrap_or_else(|| {
            Vec2::new(
                card_w,
                estimate_step_card_height(spec, wait_prompt.is_some()),
            )
        })
    } else {
        Vec2::new(
            card_w,
            estimate_step_card_height(spec, wait_prompt.is_some()),
        )
    };
    let (card_pos, arrow_from, arrow_to) = compute_card_and_arrow(screen, hole, layout_size);

    if let (Some(from), Some(to)) = (arrow_from, arrow_to) {
        let arrow_painter = ctx.layer_painter(egui::LayerId::new(
            Order::Tooltip,
            Id::new("spotlight_arrow_layer"),
        ));
        paint_arrow(&arrow_painter, from, to, tp.accent_primary);
    }

    let card_bg = if tp.is_light {
        Color32::from_rgb(252, 253, 255)
    } else {
        Color32::from_rgb(24, 28, 40)
    };

    let mut action = SpotlightAction::None;
    let card_resp = egui::Area::new(Id::new("spotlight_tour_guide_card"))
        .order(Order::Tooltip)
        .fixed_pos(card_pos)
        .interactable(true)
        .show(ctx, |ui| {
            Frame::NONE
                .fill(card_bg)
                .stroke(Stroke::new(1.25_f32, tp.accent_primary))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(16))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 92),
                })
                .show(ui, |ui| {
                    ui.set_width(card_w - 32.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("步骤 {} / {}", idx + 1, total))
                                .size(11.5)
                                .text_style(egui::TextStyle::Button)
                                .color(tp.accent_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if wait_prompt.is_some() {
                                ui.label(
                                    RichText::new("互动实操")
                                        .size(11.0)
                                        .text_style(egui::TextStyle::Button)
                                        .color(tp.semantic_warn),
                                );
                            } else {
                                ui.label(
                                    RichText::new("新手指引")
                                        .size(11.0)
                                        .color(tp.text_muted),
                                );
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(spec.title)
                            .size(15.5)
                            .text_style(egui::TextStyle::Button)
                            .color(tp.text_primary),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(spec.body)
                            .size(12.8)
                            .color(tp.text_secondary),
                    );

                    if let Some(prompt_text) = wait_prompt {
                        ui.add_space(10.0);
                        let badge_bg = Color32::from_rgba_unmultiplied(
                            tp.accent_primary.r(),
                            tp.accent_primary.g(),
                            tp.accent_primary.b(),
                            if tp.is_light { 26 } else { 42 },
                        );
                        Frame::NONE
                            .fill(badge_bg)
                            .stroke(Stroke::new(1.0_f32, tp.accent_primary))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(prompt_text)
                                        .size(12.5)
                                        .text_style(egui::TextStyle::Button)
                                        .color(tp.accent_primary),
                                );
                            });
                    }

                    ui.add_space(14.0);

                    ui.horizontal(|ui| {
                        let skip_btn = egui::Button::new(
                            RichText::new("跳过").size(12.5).color(tp.text_muted),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0_f32, tp.hairline))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(Vec2::new(60.0, 28.0));
                        if ui.add(skip_btn).clicked() {
                            state.enter_finish_reminder();
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if wait_prompt.is_none() {
                                let is_last = idx + 1 >= total;
                                let next_label = if is_last { "完成" } else { "下一步" };
                                let next_btn = egui::Button::new(
                                    RichText::new(next_label)
                                        .size(12.5)
                                        .text_style(egui::TextStyle::Button)
                                        .color(Color32::WHITE),
                                )
                                .fill(tp.accent_primary)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(76.0, 28.0));
                                if ui.add(next_btn).clicked() {
                                    action = state.next_step();
                                }
                            }

                            if idx > 0 {
                                if wait_prompt.is_none() {
                                    ui.add_space(6.0);
                                }
                                let prev_btn = egui::Button::new(
                                    RichText::new("上一步")
                                        .size(12.5)
                                        .color(tp.text_primary),
                                )
                                .fill(tp.surface_2)
                                .stroke(Stroke::new(1.0_f32, tp.hairline))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(68.0, 28.0));
                                if ui.add(prev_btn).clicked() {
                                    action = state.prev_step();
                                }
                            }
                        });
                    });
                });
        });

    let actual_size = card_resp.response.rect.size();
    let changed = state.measured_step != Some(idx)
        || (actual_size.y - layout_size.y).abs() > 1.0
        || (actual_size.x - layout_size.x).abs() > 1.0;
    state.measured_step = Some(idx);
    state.measured_card_size = Some(actual_size);
    if changed {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    action
}

fn render_finish_reminder(
    ctx: &egui::Context,
    state: &mut SpotlightTourState,
    screen: Rect,
    tp: &crate::theme::ThemePalette,
    elapsed: f32,
) -> SpotlightAction {
    let hole = state
        .anchors
        .resolve(TourTarget::BottomTourBtn)
        .map(|r| r.expand(6.0).intersect(screen))
        .filter(|r| r.width() > 4.0 && r.height() > 4.0);

    paint_spotlight_mask_and_ring(ctx, screen, hole, tp, elapsed, "spotlight_finish_mask");

    let mut action = SpotlightAction::None;
    let card_w = 370.0_f32.min(screen.width() - 32.0);
    let layout_size = state
        .measured_finish_card_size
        .unwrap_or_else(|| Vec2::new(card_w, 172.0_f32));
    let (card_pos, arrow_from, arrow_to) = compute_card_and_arrow(screen, hole, layout_size);

    if let (Some(from), Some(to)) = (arrow_from, arrow_to) {
        let arrow_painter = ctx.layer_painter(egui::LayerId::new(
            Order::Tooltip,
            Id::new("spotlight_finish_arrow_layer"),
        ));
        paint_arrow(&arrow_painter, from, to, tp.accent_primary);
    }

    let card_bg = if tp.is_light {
        Color32::from_rgb(252, 253, 255)
    } else {
        Color32::from_rgb(24, 28, 40)
    };

    let card_resp = egui::Area::new(Id::new("spotlight_tour_finish_card"))
        .order(Order::Tooltip)
        .fixed_pos(card_pos)
        .interactable(true)
        .show(ctx, |ui| {
            Frame::NONE
                .fill(card_bg)
                .stroke(Stroke::new(1.5_f32, tp.accent_primary))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(18))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 20,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 92),
                })
                .show(ui, |ui| {
                    ui.set_width(card_w - 36.0);
                    ui.label(
                        RichText::new("随时可以再次查看指引")
                            .size(15.5)
                            .text_style(egui::TextStyle::Button)
                            .color(tp.accent_primary),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "以后任何时候忘了某个功能怎么用，只需点击下方状态栏高亮的「界面指引」按钮，就可以随时重新打开这套教程哦！",
                        )
                        .size(13.0)
                        .color(tp.text_primary),
                    );
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let done_btn = egui::Button::new(
                            RichText::new("知道了，开始使用")
                                .size(13.0)
                                .text_style(egui::TextStyle::Button)
                                .color(Color32::WHITE),
                        )
                        .fill(tp.accent_primary)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(132.0, 32.0));
                        if ui.add(done_btn).clicked() {
                            action = state.dismiss_and_complete();
                        }
                    });
                });
        });

    let actual_size = card_resp.response.rect.size();
    let changed = state.measured_finish_card_size.is_none()
        || (actual_size.y - layout_size.y).abs() > 1.0;
    state.measured_finish_card_size = Some(actual_size);
    if changed {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    action
}

fn paint_spotlight_mask_and_ring(
    ctx: &egui::Context,
    screen: Rect,
    hole: Option<Rect>,
    tp: &crate::theme::ThemePalette,
    elapsed: f32,
    id_prefix: &str,
) {
    let dim_alpha = if tp.is_light { 142 } else { 174 };
    let dim_color = Color32::from_rgba_unmultiplied(8, 12, 22, dim_alpha);

    if let Some(h) = hole {
        let bands = [
            (
                "top",
                Rect::from_min_max(screen.min, Pos2::new(screen.max.x, h.min.y)),
            ),
            (
                "bottom",
                Rect::from_min_max(Pos2::new(screen.min.x, h.max.y), screen.max),
            ),
            (
                "left",
                Rect::from_min_max(Pos2::new(screen.min.x, h.min.y), Pos2::new(h.min.x, h.max.y)),
            ),
            (
                "right",
                Rect::from_min_max(Pos2::new(h.max.x, h.min.y), Pos2::new(screen.max.x, h.max.y)),
            ),
        ];
        for (name, rect) in bands {
            if rect.width() > 0.5 && rect.height() > 0.5 {
                egui::Area::new(Id::new(format!("{id_prefix}_{name}")))
                    .order(Order::Foreground)
                    .fixed_pos(rect.min)
                    .interactable(true)
                    .show(ctx, |ui| {
                        let (r, _) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
                        ui.painter().rect_filled(r, CornerRadius::ZERO, dim_color);
                    });
            }
        }

        let pulse = 0.65 + 0.35 * (elapsed * 3.8).sin().abs();
        let ring_alpha = (255.0 * pulse).round().clamp(120.0, 255.0) as u8;
        let ring_color = Color32::from_rgba_unmultiplied(
            tp.accent_primary.r(),
            tp.accent_primary.g(),
            tp.accent_primary.b(),
            ring_alpha,
        );
        let glow_color = Color32::from_rgba_unmultiplied(
            tp.accent_primary.r(),
            tp.accent_primary.g(),
            tp.accent_primary.b(),
            (72.0 * pulse) as u8,
        );
        let painter = ctx.layer_painter(egui::LayerId::new(
            Order::Tooltip,
            Id::new(format!("{id_prefix}_ring")),
        ));
        painter.rect_stroke(
            h.expand(3.0),
            CornerRadius::same(11),
            Stroke::new(4.0_f32, glow_color),
            StrokeKind::Outside,
        );
        painter.rect_stroke(
            h,
            CornerRadius::same(9),
            Stroke::new(2.2_f32, ring_color),
            StrokeKind::Outside,
        );
    } else {
        egui::Area::new(Id::new(format!("{id_prefix}_full")))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                ui.painter().rect_filled(r, CornerRadius::ZERO, dim_color);
            });
    }
}

/// 智能计算说明卡位置以及从卡片指向高亮框的矢量箭头起止点，保证说明卡绝不与高亮框重叠
pub fn compute_card_and_arrow(
    screen: Rect,
    hole: Option<Rect>,
    card_size: Vec2,
) -> (Pos2, Option<Pos2>, Option<Pos2>) {
    let margin = 16.0_f32;
    let gap = 28.0_f32;
    let max_x = (screen.max.x - card_size.x - margin).max(screen.min.x + margin);
    let max_y = (screen.max.y - card_size.y - margin).max(screen.min.y + margin);

    let Some(h) = hole else {
        let cx = (screen.center().x - card_size.x * 0.5).clamp(screen.min.x + margin, max_x);
        let cy = (screen.center().y - card_size.y * 0.5).clamp(screen.min.y + margin, max_y);
        return (Pos2::new(cx, cy), None, None);
    };

    // 1. 优先放目标下方
    if h.max.y + gap + card_size.y <= screen.max.y - margin {
        let x = (h.center().x - card_size.x * 0.5).clamp(screen.min.x + margin, max_x);
        let y = h.max.y + gap;
        let card_rect = Rect::from_min_size(Pos2::new(x, y), card_size);
        let from = Pos2::new(
            h.center()
                .x
                .clamp(card_rect.min.x + 28.0, card_rect.max.x - 28.0),
            card_rect.min.y,
        );
        let to = Pos2::new(h.center().x, h.max.y + 4.0);
        return (card_rect.min, Some(from), Some(to));
    }

    // 2. 其次放目标上方
    if h.min.y - gap - card_size.y >= screen.min.y + margin {
        let x = (h.center().x - card_size.x * 0.5).clamp(screen.min.x + margin, max_x);
        let y = h.min.y - gap - card_size.y;
        let card_rect = Rect::from_min_size(Pos2::new(x, y), card_size);
        let from = Pos2::new(
            h.center()
                .x
                .clamp(card_rect.min.x + 28.0, card_rect.max.x - 28.0),
            card_rect.max.y,
        );
        let to = Pos2::new(h.center().x, h.min.y - 4.0);
        return (card_rect.min, Some(from), Some(to));
    }

    // 3. 其次放目标右侧
    if h.max.x + gap + card_size.x <= screen.max.x - margin {
        let x = h.max.x + gap;
        let y = (h.center().y - card_size.y * 0.5).clamp(screen.min.y + margin, max_y);
        let card_rect = Rect::from_min_size(Pos2::new(x, y), card_size);
        let from = Pos2::new(
            card_rect.min.x,
            h.center()
                .y
                .clamp(card_rect.min.y + 28.0, card_rect.max.y - 28.0),
        );
        let to = Pos2::new(h.max.x + 4.0, h.center().y);
        return (card_rect.min, Some(from), Some(to));
    }

    // 4. 其次放目标左侧
    if h.min.x - gap - card_size.x >= screen.min.x + margin {
        let x = h.min.x - gap - card_size.x;
        let y = (h.center().y - card_size.y * 0.5).clamp(screen.min.y + margin, max_y);
        let card_rect = Rect::from_min_size(Pos2::new(x, y), card_size);
        let from = Pos2::new(
            card_rect.max.x,
            h.center()
                .y
                .clamp(card_rect.min.y + 28.0, card_rect.max.y - 28.0),
        );
        let to = Pos2::new(h.min.x - 4.0, h.center().y);
        return (card_rect.min, Some(from), Some(to));
    }

    // 5. 兜底：选上下左右剩余空间最大的一侧
    let x = (screen.center().x - card_size.x * 0.5).clamp(screen.min.x + margin, max_x);
    let y = if h.min.y - screen.min.y >= screen.max.y - h.max.y {
        (screen.min.y + margin).min(max_y)
    } else {
        max_y
    };
    (Pos2::new(x, y), None, None)
}

fn paint_arrow(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32) {
    let dir = to - from;
    let len = dir.length();
    if len < 6.0 {
        return;
    }
    let u = dir / len;
    let perp = Vec2::new(-u.y, u.x);
    let head_len = 11.0_f32;
    let head_w = 6.5_f32;
    let shaft_end = to - u * (head_len * 0.65);

    painter.line_segment(
        [from, shaft_end],
        Stroke::new(5.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 90)),
    );
    painter.line_segment([from, shaft_end], Stroke::new(2.6_f32, color));

    let tip = to;
    let left = to - u * head_len + perp * head_w;
    let right = to - u * head_len - perp * head_w;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 160)),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotlight_all_modules_subview_sync_and_finish_reminder() {
        let mut st = SpotlightTourState::default();
        assert_eq!(TOUR_STEPS.len(), 33);

        st.maybe_prompt_first_time(false);
        assert_eq!(st.phase, SpotlightPhase::AskPrompt);

        assert_eq!(st.confirm_start(), SpotlightAction::EnsureChatWorkspace);
        assert_eq!(st.phase, SpotlightPhase::Guiding(0));

        // 跳到第 8 步（索引 7：等待点击「灵境」）
        st.phase = SpotlightPhase::Guiding(7);
        assert_eq!(
            st.check_auto_advance(TourObserved {
                active_tab: TourTabId::Stage,
            }),
            Some(SpotlightAction::SyncView {
                tab: TourTabId::Stage,
                sub_view: TourSubView::StageLive2D,
            })
        );
        assert_eq!(st.phase, SpotlightPhase::Guiding(8));

        // 点「下一步」切到系统体征
        assert_eq!(
            st.next_step(),
            SpotlightAction::SyncView {
                tab: TourTabId::Stage,
                sub_view: TourSubView::StageVital,
            }
        );

        // 点「跳过」进入 FinishReminder -> 点「知道了」完成
        st.enter_finish_reminder();
        assert_eq!(st.phase, SpotlightPhase::FinishReminder);
        assert_eq!(st.dismiss_and_complete(), SpotlightAction::MarkCompleted);
        assert!(st.completed);
    }

    #[test]
    fn spotlight_card_never_overlaps_hole_for_tall_cards() {
        let screen = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1280.0, 800.0));
        let tall_card = Vec2::new(398.0, 310.0);

        let composer_hole = Rect::from_min_max(Pos2::new(260.0, 560.0), Pos2::new(1240.0, 758.0));
        let (pos, from, to) = compute_card_and_arrow(screen, Some(composer_hole), tall_card);
        let card_rect = Rect::from_min_size(pos, tall_card);
        assert!(!card_rect.intersects(composer_hole));
        assert!(from.is_some() && to.is_some());
    }
}
