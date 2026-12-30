use crate::config::{discover_assets, resolve_code_dir, AssetManifest};
use crate::galaxy::GalaxyDimension;
use crate::models::{
    AvatarInfo, AvatarsListResponse, HarnessesResponse, HealthResponse, StatusResponse,
};
use crate::soulrig_stage::{
    SoulRigActiveSummary, SoulRigStageController, BUILTIN_MOTION_SPECS, HAND_GESTURE_SPECS,
};
use crate::theme::{
    active_palette, active_theme, bold_family_for, serif_family_for, ThemeId, ThemePalette,
};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, CornerRadius, FontId, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Ui, Vec2,
};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// 灵境左侧七曜甲板快捷跳转目标工作台枚举（供 `main.rs` 响应点击）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageDeckTabTarget {
    Chat,
    Team,
    Echo,
}

/// 灵境左侧七曜甲板交互回执动作（点击 `CORE PRISM` / 模块卡 / 试声钮后由 `main.rs` 消费）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageDeckAction {
    OpenKernelDiag,
    GoTab(StageDeckTabTarget),
    TriggerVoiceTest,
}

/// 灵境舞台真实遥测上下文（由 `main.rs` 透传实时 Core / 会话 / 记忆 / 蜂群 / 水位 / 缓存 / 宿主 / 联邦 / Rust Kernel / HMM 脉冲）。
#[derive(Debug, Clone, Default)]
pub struct StageTelemetryContext<'a> {
    pub core_online: bool,
    pub latency_ms: Option<u64>,
    pub session_count: usize,
    pub memory_entries: u64,
    pub active_swarms: usize,
    pub watermark_pct: Option<f32>,
    pub cache_hit_pct: Option<f32>,
    pub health: Option<&'a HealthResponse>,
    pub status: Option<&'a StatusResponse>,
    pub harnesses: Option<&'a HarnessesResponse>,
    pub federation_online: u64,
    pub federation_peers: u64,
    pub kernel_ready: bool,
    pub kernel_rows: u64,
    pub hmm_top_title: Option<&'a str>,
    pub latest_note_preview: Option<&'a str>,
    pub active_session_title: Option<&'a str>,
}

/// 形象条目类型别名（直接对齐 `models::AvatarInfo`）
#[allow(dead_code)]
pub type AvatarEntry = AvatarInfo;

/// Live2D 舞台的 7 大快捷动作态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Live2DAction {
    Idle,      // 待机
    Happy,     // 开心挥手
    Think,     // 思考
    Focus,     // 专注
    Butterfly, // 蝶讯
    Alert,     // 警觉
    Sleepy,    // 小憩
}

impl Live2DAction {
    pub const ALL: [Self; 7] = [
        Self::Idle,
        Self::Happy,
        Self::Think,
        Self::Focus,
        Self::Butterfly,
        Self::Alert,
        Self::Sleepy,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Idle => "待机",
            Self::Happy => "开心挥手",
            Self::Think => "思考",
            Self::Focus => "专注",
            Self::Butterfly => "蝶讯",
            Self::Alert => "警觉",
            Self::Sleepy => "小憩",
        }
    }

    pub fn aura_color(self) -> Color32 {
        let tp = crate::theme::active_palette();
        match self {
            Self::Idle => tp.accent_primary,
            Self::Happy => tp.semantic_ok,
            Self::Think => tp.accent_secondary,
            Self::Focus => tp.semantic_info,
            Self::Butterfly => tp.accent_highlight,
            Self::Alert => tp.semantic_warn,
            Self::Sleepy => tp.accent_warm,
        }
    }

    pub fn themed_aura_color(self, theme: ThemeId) -> Color32 {
        if theme == crate::theme::active_theme() {
            return self.aura_color();
        }
        let tp = theme.palette();
        match self {
            Self::Idle => tp.accent_primary,
            Self::Happy => tp.semantic_ok,
            Self::Think => tp.accent_secondary,
            Self::Focus => tp.semantic_info,
            Self::Butterfly => tp.accent_highlight,
            Self::Alert => tp.semantic_warn,
            Self::Sleepy => tp.accent_warm,
        }
    }

    pub fn label_for_theme(self, theme: ThemeId) -> &'static str {
        match (theme, self) {
            (ThemeId::DeepSeekWhale, Self::Butterfly) => "鲸跃",
            _ => self.label_zh(),
        }
    }

    pub fn default_speech(self) -> &'static str {
        match self {
            Self::Idle => "星穹液璃已澄澈映照，随时听候调度。",
            Self::Happy => "太好了，今天也一起稳稳推进吧。",
            Self::Think => "嗯……让我梳理一下记忆图谱里的线索。",
            Self::Focus => "进入专注模式，六层核心指标实时盯守中。",
            Self::Butterfly => "蓝紫晶蝶起翼——跨平台联邦信使待命！",
            Self::Alert => "检测到异常波动，请留意体征与双核看护。",
            Self::Sleepy => "夜色静谧……进入轻度休眠巡航。",
        }
    }

    pub fn speech_for_theme(self, theme: ThemeId) -> &'static str {
        match theme {
            ThemeId::SpatialAstralStudy | ThemeId::IonTide => self.default_speech(),
            ThemeId::GeminiStarcat => match self {
                Self::Idle => "午夜星穹已连线，异色双星轨静候你的指令。",
                Self::Happy => "星辉在耳畔闪烁——今天也要一起愉快前行！",
                Self::Think => "喵……让我沿着星语星座梳理一下记忆线索。",
                Self::Focus => "进入星穹专注态，六层核心遥测实时守望中。",
                Self::Butterfly => "星光双轨共鸣——跨平台记忆信使正在传讯！",
                Self::Alert => "星轨捕捉到异常波动，请留意体征与双核看护。",
                Self::Sleepy => "午夜极光轻落……进入轻度星海小憩模式。",
            },
            ThemeId::AbyssalBiolume => match self {
                Self::Idle => "深海极光水殿已点亮，大肥鱼随时待命！",
                Self::Happy => "噗噜噗噜——今天也元气满满地一起探索吧！",
                Self::Think => "唔……让我沿着深海星潮翻找一下记忆贝壳。",
                Self::Focus => "进入深潜专注姿态，六层体征指标实时盯守中。",
                Self::Butterfly => "小蓝鲸起跃啦——泡泡信使正穿过星潮传讯！",
                Self::Alert => "捕捉到洋流异常波动，请留意体征与双核看护。",
                Self::Sleepy => "海潮轻轻拍打……进入午夜深海巡航小憩。",
            },
            ThemeId::ObsidianPrism => match self {
                Self::Idle => "玄曜棱镜核芯已锁定，零噪战术仪轨待命。",
                Self::Happy => "指标全绿，按既定轨迹高效推进。",
                Self::Think => "正在交叉校验记忆拓扑与执行链路……",
                Self::Focus => "翡翠棱镜聚焦态已激活，六层遥测实时监控中。",
                Self::Butterfly => "战术信号脉冲已发出，跨端联邦链路同步中。",
                Self::Alert => "信号橙告警触发，请立即核查体征与核心负载。",
                Self::Sleepy => "进入低功耗静默值守模式，随时一键唤醒。",
            },
            ThemeId::NeoCeladonEditorial => match self {
                Self::Idle => "月白宣纸已铺展，青釉清辉伴你静心工作。",
                Self::Happy => "清风拂过青瓷案头，今天也顺顺利利！",
                Self::Think => "且停笔思索片刻，梳理眼前脉络与记事。",
                Self::Focus => "心澄如影青琉璃，全神贯注守望六层体征。",
                Self::Butterfly => "青瓷玉蝶轻掠案头，灵讯畅通无阻！",
                Self::Alert => "案头铃声微响，检测到指标波动，请留意。",
                Self::Sleepy => "茶烟袅袅……暂歇片刻再启程。",
            },
            ThemeId::SunlitConservatory => match self {
                Self::Idle => "温室暖阳正落在活页手账上，今天想先从哪一页开始？",
                Self::Happy => "花房微风正好，灵感像新芽一样冒出来啦！",
                Self::Think => "翻开燕尾书签记下的那一页，让我帮你理理思路。",
                Self::Focus => "阳光静静洒在木桌边，六层状态已安稳守好。",
                Self::Butterfly => "日光花房的信使振翅出发，跨端消息正在同步！",
                Self::Alert => "温室风铃轻响，检测到指标有轻微波动，请查看。",
                Self::Sleepy => "午后暖阳正好……泡杯花茶小憩一会儿吧。",
            },
            ThemeId::AstrolabeLattice => match self {
                Self::Idle => "黄铜浑天仪轨已完成校准，星穹坐标随时听候测绘。",
                Self::Happy => "星轨合相，今天的一切运转皆如精密天文钟般顺畅。",
                Self::Think => "转动星盘刻度……正在推演记忆星图中的隐藏关联。",
                Self::Focus => "天文台观测镜已锁定目标，六层核芯遥测持续记录中。",
                Self::Butterfly => "香槟星金脉冲沿天球经纬扩散，联邦信使正在传讯。",
                Self::Alert => "星象仪检测到轨道偏移，请留意系统体征告警。",
                Self::Sleepy => "深靛天穹归于静谧……天文台切入夜间低速巡航。",
            },
            ThemeId::GoldenDuskStudy => match self {
                Self::Idle => "黄昏电车的暖橘余晖照进书斋，随时陪你慢慢聊。",
                Self::Happy => "暮色温柔，今天也把想做的事一件件稳稳收好吧。",
                Self::Think => "伴着窗外夕阳与微声波，让我替你理清思绪。",
                Self::Focus => "书斋暖灯点亮，正为你安静盯守六层核心指标。",
                Self::Butterfly => "落日金霞化作轻盈信使，正在同步跨端讯息。",
                Self::Alert => "暖灯轻闪提醒：捕获到轻微波动，记得看一眼体征。",
                Self::Sleepy => "晚霞渐入暮云……安心歇息片刻，我一直都在。",
            },
            ThemeId::P3rReload => match self {
                Self::Idle => "午夜电青战术面板已就位，随时听候总攻击指令。",
                Self::Happy => "全员同步率极佳，今天也一鼓作气突破目标。",
                Self::Think => "正在交叉检索记忆图谱与战术节点……",
                Self::Focus => "冰电青专注态已锁定，六层核心体征全频监守中。",
                Self::Butterfly => "绯红战术信标已触发，跨端联邦链路同步中。",
                Self::Alert => "检测到高优先级波动信号，请立即核查体征与双核状态。",
                Self::Sleepy => "午夜钟声渐缓……切入静默值守模式，随时一键唤醒。",
            },
            ThemeId::HorizonPorcelain => match self {
                Self::Idle => "视界瓷白晴空已澄明展开，空间工作台随时待命。",
                Self::Happy => "清澈通透的节奏正好，今天也一起稳稳推进。",
                Self::Think => "正在沿着星轨梳理记忆脉络与上下文关联……",
                Self::Focus => "进入瓷白空间聚焦态，六层核心指标静谧守望中。",
                Self::Butterfly => "光学信使沿轨道掠过，跨端联邦讯息同步中。",
                Self::Alert => "轨道检测到异常波动，请留意体征与系统告警。",
                Self::Sleepy => "日光渐柔……暂入低功耗静息巡航。",
            },
            ThemeId::HorizonVoid => match self {
                Self::Idle => "事件视界深空环已校准，引力透镜静候你的指令。",
                Self::Happy => "吸积盘流光平稳如常，今天的一切运转顺畅。",
                Self::Think => "沿着深空星环检索记忆奇点中的隐含线索……",
                Self::Focus => "深空视界聚焦态已开启，六层遥测实时守望中。",
                Self::Butterfly => "蓝移星环脉冲已发射，跨端联邦链路正在传讯。",
                Self::Alert => "引力红移告警触发，请立即查看体征与双核看护。",
                Self::Sleepy => "深空归于静谧……切入低功耗轨道巡航模式。",
            },
            ThemeId::TideLetterR2 => match self {
                Self::Idle => "海岸邮局信笺已铺好，克莱因蓝刻度线静候来信。",
                Self::Happy => "今天的潮汐与航线都恰到好处，邮戳落印清朗。",
                Self::Think => "正在翻阅信纸档案与海图航线，核对线索……",
                Self::Focus => "海岸邮局专注态已开启，六层核心指标安静守望。",
                Self::Butterfly => "潮汐信笺正在跨端投递，联邦航线顺畅同步中。",
                Self::Alert => "海面观测到异常告警信号，请留意体征与系统状态。",
                Self::Sleepy => "潮水渐退、灯塔微明……暂入低功耗静息巡航。",
            },
            ThemeId::EndfieldIndustrial => match self {
                Self::Idle => "终末纪元协议终端待机中，工业标尺与坐标网已就位。",
                Self::Happy => "全链路遥测校准通过，工业矩阵运转处于最佳区间。",
                Self::Think => "正在按协议坐标检索记忆矩阵与系统指令……",
                Self::Focus => "战术终端锁止聚焦，六层体征与协议栈实时守望。",
                Self::Butterfly => "联邦信号脉冲已通过终端中继，正在同步节点状态。",
                Self::Alert => "协议终端触发橙红告警，请立即检查体征与安全栈。",
                Self::Sleepy => "协议矩阵进入静默 0Hz 待机，随时响应唤醒。",
            },
            ThemeId::WeaveLinenDay => match self {
                Self::Idle => "暖亚麻昼织书房已铺展，虚线织面静候你的长文与思绪。",
                Self::Happy => "今天的日光与纸色恰好，记忆经纬一针一线都很清晰。",
                Self::Think => "正在沿织我时间线梳理本轮想起与上下文证据……",
                Self::Focus => "进入暖亚麻纸墨专注态，静心读写、零背景干扰。",
                Self::Butterfly => "织蓝信笺沿经线掠过，跨端联邦消息同步中。",
                Self::Alert => "检测到需要留意的异常信号，请先核对体征与证据。",
                Self::Sleepy => "午后日光柔和下来……先收起多余动效，安静候着你。",
            },
            ThemeId::WeaveIndigoNight => match self {
                Self::Idle => "深海靛夜织书房已点亮暖灯，静谧护眼陪你夜读。",
                Self::Happy => "深夜织机运转平稳，记忆针脚与证据都已妥善收好。",
                Self::Think => "正在月光靛经纬里回溯本轮记忆命中与引用来源……",
                Self::Focus => "深海靛专注态已锁定，高对比暖白字面护眼守望。",
                Self::Butterfly => "月光靛讯息已送达联邦节点，同步状态平稳。",
                Self::Alert => "珊瑚告警亮起，请先查看体征与治理台账回执。",
                Self::Sleepy => "夜深了……暖灯调低、动效归静，随时等你回来。",
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotspotZone {
    HeadPat,
    HairpinButterfly,
    Body,
}

/// 5 套多阶段连贯编舞序列
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChoreographyId {
    ButterflyCall,   // 蝶讯唤起
    HeadPatCombo,    // 摸头连击
    SixLayerPatrol,  // 六层巡检
    MemoryEmerge,    // 主动记忆涌现
    MoonlightCruise, // 月夜巡航
}

impl ChoreographyId {
    pub const ALL: [Self; 5] = [
        Self::ButterflyCall,
        Self::HeadPatCombo,
        Self::SixLayerPatrol,
        Self::MemoryEmerge,
        Self::MoonlightCruise,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ButterflyCall => "蝶讯唤起",
            Self::HeadPatCombo => "摸头连击",
            Self::SixLayerPatrol => "六层巡检",
            Self::MemoryEmerge => "主动记忆涌现",
            Self::MoonlightCruise => "月夜巡航",
        }
    }

    pub fn accent_color(self) -> Color32 {
        let tp = crate::theme::active_palette();
        match self {
            Self::ButterflyCall => tp.semantic_info,
            Self::HeadPatCombo => tp.seal_red,
            Self::SixLayerPatrol => tp.semantic_ok,
            Self::MemoryEmerge => tp.accent_secondary,
            Self::MoonlightCruise => tp.accent_highlight,
        }
    }

    fn steps(self) -> &'static [ChoreoStep] {
        match self {
            Self::ButterflyCall => &[
                ChoreoStep {
                    action: Live2DAction::Focus,
                    duration: 0.95,
                    speech: "星辉蓄能……正在校准联邦晶蝶频道。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.6,
                    roll_impulse: -0.35,
                    bounce_impulse: 0.45,
                },
                ChoreoStep {
                    action: Live2DAction::Butterfly,
                    duration: 2.35,
                    speech: "蓝紫双螺旋晶蝶展翼——全域讯息同步中！",
                    burst: ChoreoBurst::DoubleHelix,
                    yaw_impulse: 0.85,
                    roll_impulse: 0.55,
                    bounce_impulse: 1.15,
                },
                ChoreoStep {
                    action: Live2DAction::Happy,
                    duration: 1.75,
                    speech: "蝶讯已顺利送达，各节点星桥畅通。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.2,
                    roll_impulse: -0.45,
                    bounce_impulse: 0.8,
                },
            ],
            Self::HeadPatCombo => &[
                ChoreoStep {
                    action: Live2DAction::Happy,
                    duration: 1.25,
                    speech: "唔……突然摸头会有点害羞的啦。",
                    burst: ChoreoBurst::Hearts,
                    yaw_impulse: 0.3,
                    roll_impulse: 1.4,
                    bounce_impulse: 1.25,
                },
                ChoreoStep {
                    action: Live2DAction::Happy,
                    duration: 1.35,
                    speech: "星辉暖暖的……收到你的鼓励，继续加油！",
                    burst: ChoreoBurst::HeartsBlink,
                    yaw_impulse: -0.35,
                    roll_impulse: -1.1,
                    bounce_impulse: 0.75,
                },
                ChoreoStep {
                    action: Live2DAction::Idle,
                    duration: 1.30,
                    speech: "好啦，重新整理心情，继续为你护航。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.0,
                    roll_impulse: 0.2,
                    bounce_impulse: 0.35,
                },
            ],
            Self::SixLayerPatrol => &[
                ChoreoStep {
                    action: Live2DAction::Think,
                    duration: 1.35,
                    speech: "正在逐层审视 ECHO 记忆、体征与能力脉络。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.75,
                    roll_impulse: -0.5,
                    bounce_impulse: 0.35,
                },
                ChoreoStep {
                    action: Live2DAction::Focus,
                    duration: 1.45,
                    speech: "双核自愈与宿主管线锁定校验完成。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: 0.75,
                    roll_impulse: 0.2,
                    bounce_impulse: 0.55,
                },
                ChoreoStep {
                    action: Live2DAction::Butterfly,
                    duration: 1.90,
                    speech: "六层巡检完毕，所有轨道平稳运行！",
                    burst: ChoreoBurst::DoubleHelix,
                    yaw_impulse: 0.15,
                    roll_impulse: 0.35,
                    bounce_impulse: 0.9,
                },
            ],
            Self::MemoryEmerge => &[
                ChoreoStep {
                    action: Live2DAction::Alert,
                    duration: 0.95,
                    speech: "捕捉到隐马尔可夫图谱脉冲信号！",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.5,
                    roll_impulse: -0.4,
                    bounce_impulse: 1.1,
                },
                ChoreoStep {
                    action: Live2DAction::Think,
                    duration: 1.45,
                    speech: "沿着高权记忆节点回溯关联上下文……",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.65,
                    roll_impulse: 0.55,
                    bounce_impulse: 0.4,
                },
                ChoreoStep {
                    action: Live2DAction::Butterfly,
                    duration: 1.95,
                    speech: "主动记忆已点亮，线索已推送至主视野。",
                    burst: ChoreoBurst::DoubleHelix,
                    yaw_impulse: 0.0,
                    roll_impulse: -0.25,
                    bounce_impulse: 0.85,
                },
            ],
            Self::MoonlightCruise => &[
                ChoreoStep {
                    action: Live2DAction::Idle,
                    duration: 1.50,
                    speech: "星海静谧，呼吸与深空频率同步中。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.25,
                    roll_impulse: 0.2,
                    bounce_impulse: 0.25,
                },
                ChoreoStep {
                    action: Live2DAction::Think,
                    duration: 1.55,
                    speech: "整理今日墨录残片，归档进长期星河。",
                    burst: ChoreoBurst::PulseRing,
                    yaw_impulse: -0.4,
                    roll_impulse: -0.35,
                    bounce_impulse: 0.2,
                },
                ChoreoStep {
                    action: Live2DAction::Sleepy,
                    duration: 2.30,
                    speech: "进入月夜低耗巡航……有事轻唤我即可。",
                    burst: ChoreoBurst::Stardust,
                    yaw_impulse: 0.0,
                    roll_impulse: 0.4,
                    bounce_impulse: -0.25,
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum ChoreoBurst {
    PulseRing,
    DoubleHelix,
    Hearts,
    HeartsBlink,
    Stardust,
}

#[derive(Debug, Clone, Copy)]
struct ChoreoStep {
    action: Live2DAction,
    duration: f32,
    speech: &'static str,
    burst: ChoreoBurst,
    yaw_impulse: f32,
    roll_impulse: f32,
    bounce_impulse: f32,
}

#[derive(Debug, Clone)]
struct ActiveChoreography {
    id: ChoreographyId,
    step_idx: usize,
    step_elapsed: f32,
    total_elapsed: f32,
    total_duration: f32,
    origin: Pos2,
}

/// 二阶阻尼弹簧物理节点：`acc = k * (target - pos) - d * vel`
#[derive(Debug, Clone, Copy)]
pub struct SpringNode {
    pub pos: f32,
    pub vel: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringNode {
    pub fn new(stiffness: f32, damping: f32) -> Self {
        Self {
            pos: 0.0,
            vel: 0.0,
            stiffness,
            damping,
        }
    }

    pub fn step(&mut self, target: f32, dt: f32) {
        let acc = self.stiffness * (target - self.pos) - self.damping * self.vel;
        self.vel += acc * dt;
        self.pos += self.vel * dt;
    }

    pub fn impulse(&mut self, dv: f32) {
        self.vel += dv;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParticleKind {
    Heart,
    Stardust,
    Butterfly,
    Bubble,
    Whale,
}

/// HMM 主动记忆线索递送气泡载荷（在舞台角色旁可点击浮现）
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ProactiveMemoryCue {
    pub title: String,
    pub summary: String,
    pub ptr: Option<String>,
    pub shown_at: f32,
    pub expire_at: f32,
}

#[derive(Debug, Clone)]
struct StageParticle {
    kind: ParticleKind,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    max_age: f32,
    size: f32,
    phase: f32,
    color: Color32,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct OrbitButterfly {
    angle: f32,
    radius: f32,
    y_bias: f32,
    speed: f32,
    size: f32,
    flap_phase: f32,
    color: Color32,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
struct StagePulseRing {
    age: f32,
    max_age: f32,
    color: Color32,
}

/// 纯逻辑 Live2D 物理/动作/编舞/双世界主题/生命感三件套状态机（无 GPU 依赖，100% 兼容 --self-check 与全部单测）
#[derive(Debug, Clone)]
pub struct Live2DState {
    pub action: Live2DAction,
    pub prev_action: Live2DAction,
    pub action_blend: f32,
    pub elapsed: f32,
    pub look_x: f32,
    pub look_y: f32,
    pub target_look_x: f32,
    pub target_look_y: f32,
    pub blink_val: f32,
    pub blink_timer: f32,
    pub blink_phase: f32,
    pub talk_until: f32,
    pub mouth_val: f32,
    pub pat_tilt: f32,
    pub pat_vel: f32,
    pub bounce: f32,
    pub bounce_vel: f32,
    pub blush_alpha: f32,
    pub butterfly_storm_until: f32,
    pub speech: Option<(String, f32)>, // (text, expire_at)
    pub pat_count: u32,
    pub butterfly_count: u32,

    // 7 节点二级耦合阻尼弹簧物理引擎 + 双世界扩展节点（鲸尾二次谐波摆动 & 呆毛弹性回弹）
    pub head_yaw: SpringNode,
    pub head_pitch: SpringNode,
    pub head_roll: SpringNode,
    pub body_sway: SpringNode,
    pub breath_depth: SpringNode,
    pub hair_lag: SpringNode,
    pub skirt_lag: SpringNode,
    pub tail_sway: SpringNode,
    pub ahoge_bounce: SpringNode,

    // 双世界主题自动联动与 300ms 丝滑光学淡入过渡
    pub active_theme: ThemeId,
    pub prev_theme: ThemeId,
    pub theme_transition: f32,

    // 真实生命感三件套扩展：偶发连眨双眨 + 流式实时口型 + 光标空闲自然回正
    blink_double_pending: bool,
    blink_double_gap: f32,
    pub streaming_speaking: bool,
    pub streaming_energy: f32,
    streaming_lip_phase: f32,
    pointer_idle_sec: f32,
    pointer_in_stage: bool,

    // HMM 主动记忆线索递送气泡与点击回传
    pub proactive_cue: Option<ProactiveMemoryCue>,
    #[allow(dead_code)]
    pub pending_clicked_cue: Option<ProactiveMemoryCue>,

    // 编舞与一镜到底联动状态
    choreo: Option<ActiveChoreography>,
    show_choreo_bar: bool,
    action_popover_open: bool,
    show_hotspot_hints: bool,
    double_helix_until: f32,
    speech_shown_at: f32,
    last_focused_dim: Option<GalaxyDimension>,
    focus_shift: f32,
    aura_rgb: [f32; 3],
    pulse_rings: Vec<StagePulseRing>,
    particles: Vec<StageParticle>,
    orbiters: Vec<OrbitButterfly>,
    mesh_scratch: Vec<Arc<Mesh>>,
    rng_state: u64,

    // 角色形象切换浮窗状态（对齐 /api/avatars，供 main.rs 异步切换形象与重载立绘纹理）
    pub avatar_picker_open: bool,
    pub available_avatars: Vec<AvatarInfo>,
    pub active_avatar_id: String,
    #[allow(dead_code)]
    pub pending_select_avatar: Option<String>,

    // 提案 A：灵境 ↔ 对话右翼共享坐标镜头推移双锚点注册与防重影标志
    pub last_registered_stage_rect: Option<Rect>,
    pub last_registered_chat_wing_rect: Option<Rect>,
    pub hero_morph_overlay_active: bool,
}

impl Default for Live2DState {
    fn default() -> Self {
        let init_theme = ThemeId::AstralLiquidGlass;
        let orbiters = build_theme_orbiters(init_theme);
        let base_aura = Live2DAction::Idle.themed_aura_color(init_theme);
        Self {
            action: Live2DAction::Idle,
            prev_action: Live2DAction::Idle,
            action_blend: 1.0,
            elapsed: 0.0,
            look_x: 0.0,
            look_y: 0.0,
            target_look_x: 0.0,
            target_look_y: 0.0,
            blink_val: 0.0,
            blink_timer: 3.1,
            blink_phase: 0.0,
            talk_until: 0.0,
            mouth_val: 0.0,
            pat_tilt: 0.0,
            pat_vel: 0.0,
            bounce: 0.0,
            bounce_vel: 0.0,
            blush_alpha: 0.0,
            butterfly_storm_until: 0.0,
            speech: Some((Live2DAction::Idle.default_speech().to_string(), 6.0)),
            pat_count: 0,
            butterfly_count: 0,

            // 差异化刚度与阻尼，形成头部敏捷、发梢与裙摆飘逸滞后、鲸尾灵动摇曳与呆毛弹跳回弹的真实物理层次
            head_yaw: SpringNode::new(48.0, 9.8),
            head_pitch: SpringNode::new(46.0, 9.5),
            head_roll: SpringNode::new(36.0, 6.8),
            body_sway: SpringNode::new(22.0, 6.2),
            breath_depth: SpringNode::new(28.0, 7.6),
            hair_lag: SpringNode::new(19.0, 4.1),
            skirt_lag: SpringNode::new(15.0, 3.6),
            tail_sway: SpringNode::new(16.0, 3.2),
            ahoge_bounce: SpringNode::new(52.0, 4.2),

            active_theme: init_theme,
            prev_theme: init_theme,
            theme_transition: 1.0,

            blink_double_pending: false,
            blink_double_gap: 0.0,
            streaming_speaking: false,
            streaming_energy: 0.0,
            streaming_lip_phase: 0.0,
            pointer_idle_sec: 0.0,
            pointer_in_stage: false,

            proactive_cue: None,
            pending_clicked_cue: None,

            choreo: None,
            show_choreo_bar: false,
            action_popover_open: false,
            show_hotspot_hints: false,
            double_helix_until: 0.0,
            speech_shown_at: 0.0,
            last_focused_dim: None,
            focus_shift: 0.0,
            aura_rgb: [
                base_aura.r() as f32,
                base_aura.g() as f32,
                base_aura.b() as f32,
            ],
            pulse_rings: Vec::new(),
            particles: Vec::new(),
            orbiters,
            mesh_scratch: Vec::new(),
            rng_state: 0x9E37_79B9_7F4A_7C15,

            avatar_picker_open: false,
            available_avatars: Vec::new(),
            active_avatar_id: "default".to_string(),
            pending_select_avatar: None,

            last_registered_stage_rect: None,
            last_registered_chat_wing_rect: None,
            hero_morph_overlay_active: false,
        }
    }
}

fn build_theme_orbiters(theme: ThemeId) -> Vec<OrbitButterfly> {
    let mut orbiters = Vec::with_capacity(8);
    let tp = if theme == crate::theme::active_theme() {
        crate::theme::active_palette()
    } else {
        theme.palette()
    };
    for i in 0..8 {
        let fi = i as f32;
        let color = match i % 3 {
            0 => tp.accent_primary,
            1 => tp.accent_secondary,
            _ => tp.accent_highlight,
        };
        orbiters.push(OrbitButterfly {
            angle: (fi / 8.0) * TAU,
            radius: 0.25 + (i % 4) as f32 * 0.058,
            y_bias: -0.22 + (i % 4) as f32 * 0.13,
            speed: 0.24 + (i % 3) as f32 * 0.09,
            size: 5.8 + (i % 3) as f32 * 1.9,
            flap_phase: fi * 1.37,
            color,
        });
    }
    orbiters
}

impl Live2DState {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    /// 双世界主题同步（300ms 丝滑光学淡入过渡 + 换场粒子编舞 + 角色物理冲量）
    #[allow(dead_code)]
    pub fn sync_theme(&mut self, theme: ThemeId) {
        if self.active_theme == theme {
            return;
        }
        self.prev_theme = self.active_theme;
        self.active_theme = theme;
        self.theme_transition = 0.0;
        self.active_avatar_id = theme.avatar_id().to_string();
        self.orbiters = build_theme_orbiters(theme);

        // 换场物理轻弹与脉冲环
        let accent = self.action.themed_aura_color(theme);
        self.bounce_vel += 1.05;
        self.head_roll.impulse(if theme == ThemeId::DeepSeekWhale {
            0.85
        } else {
            -0.65
        });
        self.hair_lag.impulse(1.1);
        self.skirt_lag.impulse(0.95);
        self.tail_sway.impulse(if theme == ThemeId::DeepSeekWhale {
            2.2
        } else {
            0.0
        });
        self.ahoge_bounce
            .impulse(if theme == ThemeId::DeepSeekWhale {
                2.6
            } else {
                0.0
            });
        self.particles.clear();
        self.pulse_rings.clear();
        self.pulse_rings.push(StagePulseRing {
            age: 0.0,
            max_age: 1.25,
            color: accent,
        });

        // 换肤仅在极远侧缘轻柔浮现 2-3 颗极微星尘/气泡/纤细蝶影并 1.35s 柔和淡出，绝不在舞台中央爆出大块贴纸
        let tp = theme.palette();
        let edge_anchors = [pos2(1240.0, 148.0), pos2(1288.0, 420.0)];
        match theme {
            ThemeId::AbyssalBiolume => {
                for (i, pt) in edge_anchors.iter().enumerate() {
                    self.particles.push(StageParticle {
                        kind: ParticleKind::Bubble,
                        x: pt.x,
                        y: pt.y,
                        vx: -6.0 - i as f32 * 4.0,
                        vy: -24.0 - i as f32 * 8.0,
                        age: 0.0,
                        max_age: 1.35,
                        size: 3.4 + i as f32 * 0.9,
                        phase: i as f32 * 1.4,
                        color: tp.accent_primary,
                    });
                }
                self.particles.push(StageParticle {
                    kind: ParticleKind::Whale,
                    x: 1210.0,
                    y: 260.0,
                    vx: 26.0,
                    vy: -28.0,
                    age: 0.0,
                    max_age: 1.30,
                    size: 4.8,
                    phase: 0.4,
                    color: tp.accent_secondary,
                });
                self.show_bubble_silent("深海鲸歌已响起——星潮与声呐仪轨已同步。", 3.2);
            }
            _ => {
                for (i, pt) in edge_anchors.iter().enumerate() {
                    self.particles.push(StageParticle {
                        kind: ParticleKind::Butterfly,
                        x: pt.x,
                        y: pt.y,
                        vx: -8.0 - i as f32 * 5.0,
                        vy: -16.0 - i as f32 * 6.0,
                        age: 0.0,
                        max_age: 1.35,
                        size: 3.3 + i as f32 * 0.7,
                        phase: i as f32 * 2.1,
                        color: if i % 2 == 0 {
                            tp.accent_primary
                        } else {
                            tp.accent_secondary
                        },
                    });
                    self.particles.push(StageParticle {
                        kind: ParticleKind::Stardust,
                        x: pt.x + 14.0,
                        y: pt.y - 10.0,
                        vx: -5.0,
                        vy: -14.0,
                        age: 0.0,
                        max_age: 1.25,
                        size: 2.2,
                        phase: i as f32 * 1.7,
                        color: tp.accent_highlight,
                    });
                }
                let whisper = match theme {
                    ThemeId::IonTide => "月蝶星潮已点亮。咱们接着上次的进度吧。",
                    ThemeId::SpatialAstralStudy => "星穹液璃已点亮——月夜书房与灵动岛已就绪。",
                    ThemeId::ObsidianPrism => "玄曜棱镜已校准——翡翠核芯与棱镜仪轨展开。",
                    ThemeId::NeoCeladonEditorial => "天青宋韵已铺展——宣纸乌丝栏伴你静心创作。",
                    ThemeId::SunlitConservatory => "白昼温室已迎光展开——鼠尾草手账已就位。",
                    ThemeId::AstrolabeLattice => "星象仪轨已校准——黄铜天球星轨实时守望中。",
                    ThemeId::GoldenDuskStudy => "暖暮书斋已点亮——落日琥珀微光陪你温润夜读。",
                    ThemeId::GeminiStarcat => {
                        "Gemini 星语猫娘已就位——午夜星穹与异色瞳双星轨已点亮。"
                    }
                    ThemeId::P3rReload => {
                        "午夜电青 · P3R Reload 已部署——深钴战术斜切与电青光刃就绪。"
                    }
                    ThemeId::HorizonPorcelain => "视界瓷白已澄明展开——光学液璃与悬浮灵动岛已就位。",
                    ThemeId::HorizonVoid => "事件视界已校准——深空黑洞引力环与极光星环已点亮。",
                    ThemeId::TideLetterR2 => {
                        "潮汐来信 · Tide R2 已展开——海岸邮局信纸与克莱因蓝航线已就位。"
                    }
                    ThemeId::EndfieldIndustrial => {
                        "终末纪元 · Endfield 已部署——工业协议标尺与战术终端已就绪。"
                    }
                    ThemeId::WeaveLinenDay => {
                        "暖亚麻昼织已铺展——WCAG AAA 温润纸墨与虚线织面就绪。"
                    }
                    ThemeId::WeaveIndigoNight => {
                        "深海靛夜织已点亮——护眼月光靛与暖灯书房伴你夜读。"
                    }
                    ThemeId::AbyssalBiolume => "深海鲸歌已响起。",
                };
                self.show_bubble_silent(whisper, 3.2);
            }
        }
    }

    /// 兼容旧接口：按形象 ID 切换状态（若是官方双主题形象自动同步对应世界主题）。
    #[allow(dead_code)]
    pub fn switch_avatar_by_id(&mut self, avatar_id: &str) {
        let trimmed = avatar_id.trim();
        if trimmed.is_empty() {
            return;
        }
        self.active_avatar_id = trimmed.to_string();
        let lower = trimmed.to_ascii_lowercase();
        if lower == "yanqing-obsidian" {
            self.sync_theme(ThemeId::AstralLiquidGlass);
        } else if lower == "deepseek-whale" {
            self.sync_theme(ThemeId::DeepSeekWhale);
        } else if lower == "gemini-starcat" || lower == "starcat" {
            self.sync_theme(ThemeId::GeminiStarcat);
        } else {
            self.action_blend = 0.0;
            self.pulse_rings.push(StagePulseRing {
                age: 0.0,
                max_age: 1.05,
                color: self.action.themed_aura_color(self.active_theme),
            });
        }
    }

    /// 流式说话实时口型驱动：按多频柔和语调包络驱动 `base.png <-> mouthOpen.png`，自然开合绝不机械抖动。
    #[allow(dead_code)]
    pub fn drive_streaming_lip_sync(&mut self, speaking: bool, energy: f32, dt: f32) {
        let step_dt = dt.clamp(0.001, 0.05);
        self.streaming_speaking = speaking;
        if speaking {
            let clean_energy = if energy.is_finite() {
                if energy > 0.01 {
                    energy.clamp(0.0, 1.0)
                } else {
                    0.62
                }
            } else {
                0.62
            };
            let alpha = 1.0 - (-step_dt * 12.0).exp();
            self.streaming_energy += (clean_energy - self.streaming_energy) * alpha;
            self.streaming_lip_phase += step_dt;

            // 多频自然音节包络（主语调 + 次共振峰 + 语流呼吸微顿）
            let p = self.streaming_lip_phase;
            let syllable = (p * 8.2).sin() * 0.5 + 0.5;
            let overtone = (p * 13.7 + 0.9).sin() * 0.5 + 0.5;
            let cadence = 0.35 + 0.65 * ((p * 2.55 + 0.4).sin() * 0.5 + 0.5).powf(0.65);
            let target =
                (self.streaming_energy * cadence * (0.28 + 0.52 * syllable + 0.20 * overtone))
                    .clamp(0.06, 0.96);

            let follow = 1.0 - (-step_dt * 16.5).exp();
            self.mouth_val += (target - self.mouth_val) * follow;
        } else {
            let decay = 1.0 - (-step_dt * 13.5).exp();
            self.streaming_energy += (0.0 - self.streaming_energy) * decay;
            if self.elapsed >= self.talk_until {
                self.mouth_val += (0.0 - self.mouth_val) * decay;
                if self.mouth_val < 0.005 {
                    self.mouth_val = 0.0;
                }
            }
        }
    }

    /// HMM 主动记忆线索递送：Theme A 飞出蓝紫晶蝶群，Theme B 跃出晶莹小蓝鲸与气泡环，并在旁浮现可点击线索轻语气泡！
    #[allow(dead_code)]
    pub fn trigger_proactive_memory(
        &mut self,
        title: impl Into<String>,
        summary: impl Into<String>,
        ptr: Option<String>,
    ) {
        let title_str = title.into();
        let summary_str = summary.into();
        let cue = ProactiveMemoryCue {
            title: title_str.clone(),
            summary: summary_str,
            ptr,
            shown_at: self.elapsed,
            expire_at: self.elapsed + 11.0,
        };
        self.proactive_cue = Some(cue);

        let origin = pos2(640.0, 320.0);
        self.bounce_vel += 0.92;
        self.head_yaw.impulse(0.55);
        self.head_roll.impulse(-0.42);
        self.ahoge_bounce.impulse(1.9);
        self.tail_sway.impulse(1.7);

        match self.active_theme {
            ThemeId::AbyssalBiolume => {
                self.butterfly_storm_until = self.elapsed + 4.6;
                self.spawn_whale_leap(origin, 4);
                self.spawn_bubble_burst(origin, 22);
                self.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.35,
                    color: Color32::from_rgb(0xEA, 0xB3, 0x64),
                });
                self.speak(
                    format!(
                        "小蓝鲸托起了一枚记忆贝壳：「{}」",
                        truncate_l2d_label(&title_str, 18)
                    ),
                    4.2,
                );
            }
            _ => {
                self.butterfly_storm_until = self.elapsed + 4.6;
                self.double_helix_until = self.elapsed + 4.4;
                self.spawn_butterfly_burst(origin, 18);
                self.spawn_stardust(origin, 10);
                self.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.35,
                    color: self.active_theme.palette().accent_primary,
                });
                self.speak(
                    format!(
                        "晶蝶衔来了一条记忆线索：「{}」",
                        truncate_l2d_label(&title_str, 18)
                    ),
                    4.2,
                );
            }
        }
    }

    /// 取出用户点击舞台线索轻语气泡的回执，供上层直达对应 ECHO 记忆原文。
    #[allow(dead_code)]
    pub fn take_clicked_proactive_cue(&mut self) -> Option<ProactiveMemoryCue> {
        self.pending_clicked_cue.take()
    }

    /// 同步 `/api/avatars` 返回的可用形象列表与当前激活形象 ID。
    #[allow(dead_code)]
    pub fn apply_avatars_list(&mut self, resp: &AvatarsListResponse) {
        if !resp.avatars.is_empty() {
            self.available_avatars = resp.avatars.clone();
        }
        if !resp.active_id.trim().is_empty() {
            self.active_avatar_id = resp.active_id.clone();
        }
    }

    /// 取出用户在形象选择浮窗中选中的待切换形象 ID，供 `main.rs` 触发 `api.select_avatar`。
    #[allow(dead_code)]
    pub fn take_pending_avatar_select(&mut self) -> Option<String> {
        self.pending_select_avatar.take()
    }

    fn next_rand(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn set_action(&mut self, next: Live2DAction) {
        // 手动切动作时停止自动编舞，避免覆盖用户选择
        self.choreo = None;
        let line = next.speech_for_theme(self.active_theme);
        self.apply_action_internal(next, Some(line), 3.4);
    }

    #[allow(dead_code)]
    pub fn trigger_action(&mut self, next: Live2DAction) {
        self.set_action(next);
    }

    fn apply_action_internal(&mut self, next: Live2DAction, speech: Option<&str>, speech_dur: f32) {
        if self.action != next {
            self.prev_action = self.action;
            self.action = next;
            self.action_blend = 0.0;
            // 切换姿态瞬间给予柔和的物理微冲量与光波环
            self.bounce_vel += 0.55;
            self.head_roll.impulse(if next == Live2DAction::Think {
                -0.65
            } else {
                0.45
            });
            self.ahoge_bounce.impulse(if next == Live2DAction::Happy {
                2.2
            } else {
                1.1
            });
            self.tail_sway.impulse(if next == Live2DAction::Happy {
                1.8
            } else {
                0.9
            });
            self.pulse_rings.push(StagePulseRing {
                age: 0.0,
                max_age: 1.05,
                color: next.themed_aura_color(self.active_theme),
            });
        }
        if next == Live2DAction::Butterfly {
            self.butterfly_storm_until = self.elapsed + 4.8;
            self.double_helix_until = self.elapsed + 4.8;
        }
        if let Some(txt) = speech {
            self.speak(txt, speech_dur);
        }
    }

    pub fn speak(&mut self, text: impl Into<String>, duration_sec: f32) {
        let dur = duration_sec.max(1.2);
        self.talk_until = self.talk_until.max(self.elapsed + dur.min(2.6));
        self.speech_shown_at = self.elapsed;
        self.speech = Some((text.into(), self.elapsed + dur));
    }

    /// 仅展示文字气泡而不推高 `talk_until`（用于真实 PCM 试声与停播提示，防止通道 A 反抢假张嘴）。
    pub fn show_bubble_silent(&mut self, text: impl Into<String>, duration_secs: f32) {
        let dur = duration_secs.max(1.2);
        self.speech_shown_at = self.elapsed;
        self.speech = Some((text.into(), self.elapsed + dur));
    }

    pub fn set_pointer_normalized(&mut self, nx: f32, ny: f32) {
        let cl_x = nx.clamp(-1.0, 1.0);
        let cl_y = ny.clamp(-1.0, 1.0);
        if (cl_x - self.target_look_x).abs() > 0.002 || (cl_y - self.target_look_y).abs() > 0.002 {
            self.pointer_idle_sec = 0.0;
        }
        self.target_look_x = cl_x;
        self.target_look_y = cl_y;
        self.pointer_in_stage = true;
    }

    /// 命中测试：把立绘归一化坐标 `(nx, ny)`（0..1）映射到交互热点。
    pub fn hit_test_hotspot(nx: f32, ny: f32) -> Option<HotspotZone> {
        if !(0.10..=0.90).contains(&nx) || !(0.02..=0.98).contains(&ny) {
            return None;
        }
        // 左右鬓发饰区域（同时兼容经典左鬓坐标与墨曜蝶影官方立绘右鬓蓝紫晶蝶发饰）
        if ((0.14..=0.43).contains(&nx) && (0.15..=0.34).contains(&ny))
            || ((0.56..=0.72).contains(&nx) && (0.06..=0.22).contains(&ny))
        {
            return Some(HotspotZone::HairpinButterfly);
        }
        // 头部摸头区域
        if ny < 0.27 && (0.24..=0.76).contains(&nx) {
            return Some(HotspotZone::HeadPat);
        }
        Some(HotspotZone::Body)
    }

    pub fn trigger_hotspot(&mut self, zone: HotspotZone, origin: Pos2) {
        match zone {
            HotspotZone::HeadPat => {
                self.pat_count += 1;
                let dir = if self.pat_count % 2 == 0 { 1.0 } else { -1.0 };
                self.pat_vel += dir * 2.4;
                self.bounce_vel += 1.65;
                self.head_roll.impulse(dir * 2.1);
                self.head_pitch.impulse(0.95);
                self.hair_lag.impulse(-dir * 1.6);
                self.ahoge_bounce.impulse(dir * 3.4);
                self.tail_sway.impulse(dir * 2.3);
                self.blush_alpha = 1.0;
                self.blink_phase = 0.001;
                self.spawn_pat_particles(origin);
                if self.active_theme == ThemeId::DeepSeekWhale {
                    self.spawn_bubble_burst(origin, 8);
                }
                let lines = match self.active_theme {
                    ThemeId::AbyssalBiolume => [
                        "呀！呆毛要弹起来啦，再摸就要冒泡泡了！",
                        "噗噜噗噜——大肥鱼元气满格，继续一起潜航！",
                        "鲸尾都要摇成小螺旋桨啦……谢谢你的鼓励！",
                    ],
                    _ => [
                        "唔……突然摸头会有点害羞的啦。",
                        "头顶信号良好，今天也要一起加油！",
                        "星辉有点发烫呢……收到你的鼓励啦。",
                    ],
                };
                let idx = (self.pat_count as usize) % lines.len();
                self.speak(lines[idx], 3.4);
                // 连续摸头 2 次及以上自动衔接「摸头连击」多阶段编舞
                if self.pat_count >= 2 {
                    self.start_choreography(ChoreographyId::HeadPatCombo, origin);
                    self.blush_alpha = 1.0;
                }
            }
            HotspotZone::HairpinButterfly => {
                self.butterfly_count += 1;
                self.butterfly_storm_until = self.elapsed + 5.2;
                self.double_helix_until = self.elapsed + 5.4;
                self.pat_vel -= 1.15;
                self.bounce_vel += 0.95;
                self.head_yaw.impulse(-1.2);
                self.hair_lag.impulse(1.8);
                self.ahoge_bounce.impulse(2.1);
                self.tail_sway.impulse(2.4);
                match self.active_theme {
                    ThemeId::AbyssalBiolume => {
                        self.spawn_whale_leap(origin, 4);
                        self.spawn_bubble_burst(origin, 18);
                        self.set_action(Live2DAction::Butterfly);
                        self.speak("鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！", 4.0);
                    }
                    _ => {
                        self.spawn_butterfly_burst(origin, 16);
                        self.set_action(Live2DAction::Butterfly);
                        self.speak("蓝紫晶蝶发饰共鸣中——双螺旋群蝶正环绕传讯！", 4.0);
                    }
                }
            }
            HotspotZone::Body => {
                self.bounce_vel += 0.72;
                self.body_sway
                    .impulse(if self.look_x >= 0.0 { 0.85 } else { -0.85 });
                self.skirt_lag.impulse(1.1);
                self.tail_sway
                    .impulse(if self.look_x >= 0.0 { 1.6 } else { -1.6 });
                match self.active_theme {
                    ThemeId::AbyssalBiolume => {
                        self.spawn_bubble_burst(origin, 12);
                        self.speak(
                            "鲸尾正在悠闲摇晃呢，点击底部姿态条或左下剧情连招即可互动！",
                            3.2,
                        );
                    }
                    _ => {
                        self.spawn_stardust(origin, 10);
                        self.speak(
                            "我在认真值守呢，点击底部姿态条或左下剧情连招即可编舞。",
                            3.2,
                        );
                    }
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn handle_hotspot_click(&mut self, zone: HotspotZone, origin: Pos2) {
        self.trigger_hotspot(zone, origin);
    }

    /// 启动 5 套多阶段连贯编舞序列之一
    pub fn start_choreography(&mut self, id: ChoreographyId, origin: Pos2) {
        let steps = id.steps();
        let total_duration: f32 = steps.iter().map(|s| s.duration).sum();
        self.choreo = Some(ActiveChoreography {
            id,
            step_idx: 0,
            step_elapsed: 0.0,
            total_elapsed: 0.0,
            total_duration: total_duration.max(0.5),
            origin,
        });
        if let Some(first) = steps.first() {
            self.enter_choreo_step(*first, origin);
        }
    }

    fn enter_choreo_step(&mut self, step: ChoreoStep, origin: Pos2) {
        self.apply_action_internal(step.action, Some(step.speech), step.duration + 0.6);
        self.head_yaw.impulse(step.yaw_impulse);
        self.head_roll.impulse(step.roll_impulse);
        self.bounce_vel += step.bounce_impulse;
        self.hair_lag.impulse(-step.yaw_impulse * 0.9);
        self.skirt_lag.impulse(step.roll_impulse * 0.7);
        self.tail_sway.impulse(step.roll_impulse * 1.4);
        self.ahoge_bounce.impulse(step.bounce_impulse * 2.0);

        match step.burst {
            ChoreoBurst::PulseRing => {
                self.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.2,
                    color: step.action.themed_aura_color(self.active_theme),
                });
                if self.active_theme == ThemeId::DeepSeekWhale {
                    self.spawn_bubble_burst(origin, 10);
                } else {
                    self.spawn_stardust(origin, 8);
                }
            }
            ChoreoBurst::DoubleHelix => {
                self.butterfly_storm_until = self.elapsed + step.duration + 1.8;
                self.double_helix_until = self.elapsed + step.duration + 2.0;
                if self.active_theme == ThemeId::DeepSeekWhale {
                    self.spawn_whale_leap(origin, 4);
                    self.spawn_bubble_burst(origin, 16);
                } else {
                    self.spawn_butterfly_burst(origin, 16);
                }
            }
            ChoreoBurst::Hearts => {
                self.blush_alpha = 1.0;
                self.spawn_pat_particles(origin);
            }
            ChoreoBurst::HeartsBlink => {
                self.blush_alpha = 0.92;
                self.blink_phase = 0.001;
                self.spawn_pat_particles(origin);
            }
            ChoreoBurst::Stardust => {
                if self.active_theme == ThemeId::DeepSeekWhale {
                    self.spawn_bubble_burst(origin, 12);
                } else {
                    self.spawn_stardust(origin, 12);
                }
            }
        }
    }

    pub fn active_choreography(&self) -> Option<(ChoreographyId, usize, usize, f32)> {
        self.choreo.as_ref().map(|c| {
            let total_steps = c.id.steps().len();
            let progress = (c.total_elapsed / c.total_duration).clamp(0.0, 1.0);
            (c.id, c.step_idx + 1, total_steps, progress)
        })
    }

    pub fn spawn_pat_particles(&mut self, origin: Pos2) {
        for i in 0..15 {
            let angle = -std::f32::consts::FRAC_PI_2 + (self.next_rand() - 0.5) * 1.9;
            let spd = 48.0 + self.next_rand() * 88.0;
            let is_heart = i % 2 == 0;
            let x = origin.x + (self.next_rand() - 0.5) * 44.0;
            let y = origin.y + (self.next_rand() - 0.5) * 20.0;
            let max_age = 1.3 + self.next_rand() * 0.95;
            let size = if is_heart {
                7.2 + self.next_rand() * 4.5
            } else {
                3.0 + self.next_rand() * 3.0
            };
            let phase = self.next_rand() * TAU;
            self.particles.push(StageParticle {
                kind: if is_heart {
                    ParticleKind::Heart
                } else {
                    ParticleKind::Stardust
                },
                x,
                y,
                vx: angle.cos() * spd,
                vy: angle.sin() * spd - 18.0,
                age: 0.0,
                max_age,
                size,
                phase,
                color: if is_heart {
                    crate::theme::active_palette().seal_red
                } else if i % 3 == 0 {
                    crate::theme::active_palette().semantic_ok
                } else {
                    crate::theme::active_palette().semantic_warn
                },
            });
        }
    }

    pub fn spawn_butterfly_burst(&mut self, origin: Pos2, count: usize) {
        let tp = self.active_theme.palette();
        for i in 0..count {
            let a = (i as f32 / count.max(1) as f32) * TAU + self.next_rand() * 0.4;
            let spd = 38.0 + self.next_rand() * 82.0;
            let x = origin.x + (self.next_rand() - 0.5) * 28.0;
            let y = origin.y + (self.next_rand() - 0.5) * 24.0;
            let max_age = 1.65 + self.next_rand() * 1.15;
            let size = 4.2 + self.next_rand() * 2.8;
            let phase = self.next_rand() * TAU;
            self.particles.push(StageParticle {
                kind: ParticleKind::Butterfly,
                x,
                y,
                vx: a.cos() * spd,
                vy: a.sin() * spd - 34.0,
                age: 0.0,
                max_age,
                size,
                phase,
                color: match i % 3 {
                    0 => tp.accent_primary,
                    1 => tp.accent_secondary,
                    _ => tp.accent_highlight,
                },
            });
        }
    }

    /// Theme B 专属：晶莹深海气泡爆发（跟随当前 ThemePalette 色槽）
    pub fn spawn_bubble_burst(&mut self, origin: Pos2, count: usize) {
        let tp = crate::theme::active_palette();
        for i in 0..count {
            let spread = (self.next_rand() - 0.5) * 140.0;
            let vx = (self.next_rand() - 0.5) * 46.0;
            let vy = -(38.0 + self.next_rand() * 76.0);
            let max_age = 1.9 + self.next_rand() * 1.5;
            let size = 4.2 + self.next_rand() * 7.8;
            let phase = self.next_rand() * TAU;
            let y_off = (self.next_rand() - 0.5) * 42.0;
            self.particles.push(StageParticle {
                kind: ParticleKind::Bubble,
                x: origin.x + spread,
                y: origin.y + y_off,
                vx,
                vy,
                age: 0.0,
                max_age,
                size,
                phase,
                color: match i % 3 {
                    0 => tp.accent_primary,
                    1 => tp.accent_secondary,
                    _ => tp.specular_rim,
                },
            });
        }
    }

    /// Theme B 专属：矢量跃动小蓝鲸特效（弧线跃起 + 轻盈喷水花）
    pub fn spawn_whale_leap(&mut self, origin: Pos2, count: usize) {
        let tp = crate::theme::active_palette();
        for i in 0..count {
            let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
            let vx = dir * (62.0 + self.next_rand() * 54.0);
            let vy = -(68.0 + self.next_rand() * 44.0);
            let max_age = 2.4 + self.next_rand() * 0.9;
            let size = 12.0 + self.next_rand() * 6.0;
            let phase = self.next_rand() * TAU;
            let sx = origin.x + (self.next_rand() - 0.5) * 56.0;
            let sy = origin.y + (self.next_rand() - 0.5) * 28.0;
            self.particles.push(StageParticle {
                kind: ParticleKind::Whale,
                x: sx,
                y: sy,
                vx,
                vy,
                age: 0.0,
                max_age,
                size,
                phase,
                color: if i % 2 == 0 {
                    tp.accent_secondary
                } else {
                    tp.accent_primary
                },
            });
        }
    }

    fn spawn_stardust(&mut self, origin: Pos2, count: usize) {
        let tp = self.active_theme.palette();
        for i in 0..count {
            let a = self.next_rand() * TAU;
            let spd = 24.0 + self.next_rand() * 56.0;
            let max_age = 1.0 + self.next_rand() * 0.75;
            let size = 2.0 + self.next_rand() * 2.0;
            let phase = self.next_rand() * TAU;
            let sx = origin.x + (self.next_rand() - 0.5) * 32.0;
            let sy = origin.y + (self.next_rand() - 0.5) * 26.0;
            self.particles.push(StageParticle {
                kind: ParticleKind::Stardust,
                x: sx,
                y: sy,
                vx: a.cos() * spd,
                vy: a.sin() * spd - 14.0,
                age: 0.0,
                max_age,
                size,
                phase,
                color: if i % 2 == 0 {
                    tp.accent_primary
                } else {
                    tp.accent_highlight
                },
            });
        }
    }

    pub fn active_particle_count(&self) -> usize {
        self.particles.len()
    }

    /// 立即清空所有粒子与光环脉冲队列（切入纯白极简低功耗模式时零动效零开销）。
    pub fn clear_fx(&mut self) {
        self.particles.clear();
        self.pulse_rings.clear();
        self.choreo = None;
    }

    /// 兼容别名：步进物理状态机
    #[allow(dead_code)]
    pub fn step(&mut self, dt_raw: f32) {
        self.tick(dt_raw);
    }

    /// 按帧步进 9 节点双世界物理引擎、300ms 主题/动作交叉淡入、自然随机眨眼(2.8-5.2s / 135ms + 偶发连眨)、流式口型、光标回正与粒子。
    pub fn tick(&mut self, dt_raw: f32) {
        let dt = dt_raw.clamp(0.001, 0.05);
        self.elapsed += dt;

        // 1. 多阶段编舞自动推进
        let mut next_step_to_enter: Option<(ChoreoStep, Pos2)> = None;
        let mut choreo_finished = false;
        if let Some(c) = &mut self.choreo {
            c.step_elapsed += dt;
            c.total_elapsed += dt;
            let steps = c.id.steps();
            if let Some(cur) = steps.get(c.step_idx) {
                if c.step_elapsed >= cur.duration {
                    c.step_elapsed -= cur.duration;
                    c.step_idx += 1;
                    if let Some(nxt) = steps.get(c.step_idx) {
                        next_step_to_enter = Some((*nxt, c.origin));
                    } else {
                        choreo_finished = true;
                    }
                }
            } else {
                choreo_finished = true;
            }
        }
        if choreo_finished {
            self.choreo = None;
        }
        if let Some((step, origin)) = next_step_to_enter {
            self.enter_choreo_step(step, origin);
        }

        // 2. 光学交叉淡入淡出（Off 模式瞬切，Reduced 模式 90ms，Full 模式 300ms）
        let blend_dur = match crate::theme::active_motion_mode() {
            crate::theme::MotionMode::Full => 0.30,
            crate::theme::MotionMode::Reduced => 0.09,
            crate::theme::MotionMode::Off => 0.0,
        };
        if self.action_blend < 1.0 {
            if blend_dur <= 0.0 {
                self.action_blend = 1.0;
            } else {
                self.action_blend = (self.action_blend + dt / blend_dur).min(1.0);
            }
        }
        if self.theme_transition < 1.0 {
            if blend_dur <= 0.0 {
                self.theme_transition = 1.0;
            } else {
                self.theme_transition = (self.theme_transition + dt / blend_dur).min(1.0);
            }
        }

        // 3. 视线平滑追踪（鼠标离场或长时间静置后自然阻尼回正）
        if !self.pointer_in_stage {
            self.pointer_idle_sec += dt;
            if self.pointer_idle_sec > 2.8 {
                let recenter = 1.0 - (-dt * 2.8).exp();
                self.target_look_x += (0.0 - self.target_look_x) * recenter;
                self.target_look_y += (0.0 - self.target_look_y) * recenter;
            }
        }
        let follow = 1.0 - (-dt * 8.5).exp();
        self.look_x += (self.target_look_x - self.look_x) * follow;
        self.look_y += (self.target_look_y - self.look_y) * follow;

        // 4. 经典摸头歪头 & 弹性轻弹弹簧（保持外部字段读取兼容）
        let acc_pat = -34.0 * self.pat_tilt - 6.2 * self.pat_vel;
        self.pat_vel += acc_pat * dt;
        self.pat_tilt += self.pat_vel * dt;

        let acc_b = -42.0 * self.bounce - 7.4 * self.bounce_vel;
        self.bounce_vel += acc_b * dt;
        self.bounce += self.bounce_vel * dt;

        // 5. 7 + 2 节点二级耦合阻尼弹簧物理系统（按双世界区分微动风味）
        let (breath_freq, breath_amp, pose_roll, pose_pitch, sway_amp) = match self.action {
            Live2DAction::Idle => (1.55, 1.0, 0.0, 0.0, 0.55),
            Live2DAction::Happy => (2.15, 1.15, 0.16, -0.08, 0.85),
            Live2DAction::Think => (1.30, 0.90, -0.24, 0.14, 0.35),
            Live2DAction::Focus => (1.75, 0.78, 0.04, -0.05, 0.25),
            Live2DAction::Butterfly => (2.05, 1.18, 0.12, -0.10, 0.92),
            Live2DAction::Alert => (2.80, 1.25, -0.10, -0.12, 0.38),
            Live2DAction::Sleepy => (0.95, 1.35, 0.22, 0.24, 0.32),
        };

        let t = self.elapsed;
        let theme_liveliness = if self.active_theme == ThemeId::DeepSeekWhale {
            1.14
        } else {
            1.0
        };
        let target_breath = (t * breath_freq).sin() * breath_amp
            + (t * breath_freq * 0.5 + 0.6).sin() * 0.22 * breath_amp;
        let target_sway = (t * 0.88).sin() * sway_amp * theme_liveliness
            + (t * 0.41 + 1.2).cos() * 0.22 * sway_amp
            + self.look_x * 0.42;
        let target_yaw = self.look_x * 0.95 + (t * 0.62).sin() * 0.14;
        let target_pitch = self.look_y * 0.85 + pose_pitch + target_breath * 0.08;
        let target_roll =
            pose_roll + self.pat_tilt * 1.15 + self.look_x * 0.18 + (t * 0.74 + 0.4).sin() * 0.12;

        // 一级躯干与头部弹簧
        self.breath_depth.step(target_breath, dt);
        self.body_sway.step(target_sway, dt);
        self.head_yaw.step(target_yaw, dt);
        self.head_pitch.step(target_pitch, dt);
        self.head_roll.step(target_roll, dt);

        // 二级耦合惯性滞后（发梢垂坠 + 黑裙柔摆 + 大肥鱼鲸尾二次谐波 + 顶部呆毛回弹）
        let target_hair =
            self.head_yaw.pos * 0.62 + self.head_roll.pos * 0.85 + self.body_sway.pos * 0.45
                - self.head_yaw.vel * 0.045;
        let target_skirt =
            self.body_sway.pos * 0.95 - self.body_sway.vel * 0.06 + self.bounce * 0.42;
        let target_tail = self.body_sway.pos * 0.85
            + (t * 2.15).sin() * 0.68
            + (t * 4.30 + 0.75).sin() * 0.28
            + self.bounce * 0.55;
        let target_ahoge = self.head_roll.pos * 0.95 - self.head_yaw.vel * 0.08
            + self.bounce * 1.15
            + (t * 3.1).sin() * 0.18;
        self.hair_lag.step(target_hair, dt);
        self.skirt_lag.step(target_skirt, dt);
        self.tail_sway.step(target_tail, dt);
        self.ahoge_bounce.step(target_ahoge, dt);

        // 6. 腮红渐褪
        if self.blush_alpha > 0.0 {
            self.blush_alpha = (self.blush_alpha - dt * 0.32).max(0.0);
        }

        // 7. 自然随机眨眼状态机：每 2.8-5.2s 触发一次 135ms 自然闭眼睁眼（约 18% 概率偶发连眨双眨）
        if self.action == Live2DAction::Sleepy {
            self.blink_val += (0.86 - self.blink_val) * (dt * 4.0).min(1.0);
            self.blink_double_pending = false;
        } else if self.blink_phase > 0.0 {
            self.blink_phase += dt / 0.135;
            if self.blink_phase >= 1.0 {
                self.blink_phase = 0.0;
                self.blink_val = 0.0;
                if self.blink_double_pending {
                    self.blink_double_pending = false;
                    self.blink_double_gap = 0.095;
                } else {
                    self.blink_timer = 2.8 + self.next_rand() * 2.4;
                }
            } else {
                // 非对称自然眨眼曲线：前 42% 轻快合眼，后 58% 柔和睁眼
                let p = self.blink_phase;
                self.blink_val = if p < 0.42 {
                    let u = (p / 0.42).clamp(0.0, 1.0);
                    (u * std::f32::consts::FRAC_PI_2).sin()
                } else {
                    let u = ((p - 0.42) / 0.58).clamp(0.0, 1.0);
                    ((1.0 - u) * std::f32::consts::FRAC_PI_2).sin().powf(0.85)
                };
            }
        } else if self.blink_double_gap > 0.0 {
            self.blink_val = 0.0;
            self.blink_double_gap -= dt;
            if self.blink_double_gap <= 0.0 {
                self.blink_double_gap = 0.0;
                self.blink_phase = 0.001;
            }
        } else {
            self.blink_val = 0.0;
            self.blink_timer -= dt;
            if self.blink_timer <= 0.0 {
                self.blink_phase = 0.001;
                // 约 18% 概率偶发自然双眨
                self.blink_double_pending = self.next_rand() < 0.18;
            }
        }

        // 8. 多频柔和口型驱动（流式说话优先；其次气泡台词播报；静默时丝滑合嘴）
        if self.streaming_speaking {
            // 若调用方仅标记 streaming_speaking 而未每帧再调 drive_streaming_lip_sync，保持流畅包络
            let e = if self.streaming_energy > 0.05 {
                self.streaming_energy
            } else {
                0.58
            };
            self.streaming_lip_phase += dt;
            let p = self.streaming_lip_phase;
            let syllable = (p * 8.2).sin() * 0.5 + 0.5;
            let overtone = (p * 13.7 + 0.9).sin() * 0.5 + 0.5;
            let cadence = 0.38 + 0.62 * ((p * 2.55 + 0.4).sin() * 0.5 + 0.5).powf(0.65);
            let target =
                (e * cadence * (0.28 + 0.52 * syllable + 0.20 * overtone)).clamp(0.05, 0.94);
            let k = 1.0 - (-dt * 15.0).exp();
            self.mouth_val += (target - self.mouth_val) * k;
        } else if self.elapsed < self.talk_until {
            let p = self.elapsed;
            let env = (0.35 + 0.65 * ((p * 3.1).sin() * 0.5 + 0.5))
                * (0.34
                    + 0.46 * ((p * 9.8).sin() * 0.5 + 0.5)
                    + 0.20 * ((p * 15.2).cos() * 0.5 + 0.5));
            let target = env.clamp(0.08, 0.88);
            let k = 1.0 - (-dt * 14.5).exp();
            self.mouth_val += (target - self.mouth_val) * k;
        } else {
            let decay = 1.0 - (-dt * 12.0).exp();
            self.mouth_val += (0.0 - self.mouth_val) * decay;
            if self.mouth_val < 0.004 {
                self.mouth_val = 0.0;
            }
        }

        if let Some((_, exp)) = &self.speech {
            if self.elapsed > *exp {
                self.speech = None;
            }
        }
        if let Some(cue) = &self.proactive_cue {
            if self.elapsed > cue.expire_at {
                self.proactive_cue = None;
            }
        }

        // 9. 环绕物（Theme A 晶蝶 / Theme B 气泡小鲸）与能量脉冲环更新
        let storm = if self.elapsed < self.butterfly_storm_until {
            2.45
        } else {
            1.0
        };
        for b in &mut self.orbiters {
            b.angle += b.speed * storm * dt;
            b.flap_phase += dt * (8.8 * storm);
        }
        for ring in &mut self.pulse_rings {
            ring.age += dt;
        }
        self.pulse_rings.retain(|r| r.age < r.max_age);

        // 10. 粒子物理步进（含气泡上浮轻摇与矢量小蓝鲸弧线跃动）
        for p in &mut self.particles {
            p.age += dt;
            p.phase += dt * 11.2;
            match p.kind {
                ParticleKind::Heart => {
                    p.x += (p.vx + (p.age * 4.2 + p.phase).sin() * 22.0) * dt;
                    p.y += p.vy * dt;
                    p.vy -= 18.0 * dt;
                    p.vx *= 0.985;
                }
                ParticleKind::Butterfly => {
                    p.x += (p.vx + (p.age * 5.2 + p.phase).cos() * 40.0) * dt;
                    p.y += (p.vy - 14.0 + (p.age * 3.8).sin() * 19.0) * dt;
                    p.vx *= 0.99;
                }
                ParticleKind::Stardust => {
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    p.vx *= 0.96;
                    p.vy *= 0.96;
                }
                ParticleKind::Bubble => {
                    p.x += (p.vx + (p.age * 3.6 + p.phase).sin() * 24.0) * dt;
                    p.y += p.vy * dt;
                    p.vy -= 12.0 * dt; // 轻盈浮力加速
                    p.vx *= 0.982;
                }
                ParticleKind::Whale => {
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    p.vy += 46.0 * dt; // 优雅抛物线跃水弧度
                    p.vx *= 0.992;
                }
            }
        }
        self.particles.retain(|p| p.age < p.max_age);
    }

    fn sync_focus_and_aura(&mut self, dt: f32, focused_dim: Option<GalaxyDimension>) -> Color32 {
        if self.last_focused_dim != focused_dim {
            self.last_focused_dim = focused_dim;
            if let Some(dim) = focused_dim {
                // 切层时触发一镜到底物理微脉冲与光波反馈
                self.head_yaw.impulse(-0.65);
                self.head_roll.impulse(0.38);
                self.hair_lag.impulse(0.85);
                self.tail_sway.impulse(1.15);
                self.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.15,
                    color: dim.base_color(),
                });
            }
        }

        let target_shift = if focused_dim.is_some() { 1.0 } else { 0.0 };
        let k_shift = 1.0 - (-dt * 7.5).exp();
        self.focus_shift += (target_shift - self.focus_shift) * k_shift;

        let base_aura = self.action.themed_aura_color(self.active_theme);
        let target_col = match focused_dim {
            Some(dim) => lerp_color(base_aura, dim.base_color(), 0.65),
            None => base_aura,
        };
        let k_col = 1.0 - (-dt * 6.0).exp();
        self.aura_rgb[0] += (target_col.r() as f32 - self.aura_rgb[0]) * k_col;
        self.aura_rgb[1] += (target_col.g() as f32 - self.aura_rgb[1]) * k_col;
        self.aura_rgb[2] += (target_col.b() as f32 - self.aura_rgb[2]) * k_col;

        Color32::from_rgb(
            self.aura_rgb[0].round().clamp(0.0, 255.0) as u8,
            self.aura_rgb[1].round().clamp(0.0, 255.0) as u8,
            self.aura_rgb[2].round().clamp(0.0, 255.0) as u8,
        )
    }
}

#[inline]
fn theme_slot(theme: ThemeId) -> usize {
    theme.slot_index()
}

/// 指定世界主题对应的本地磁盘美术资产路径清单（5 态透明立绘 + 专属舞台背景）
#[derive(Debug, Clone, Default)]
pub struct ThemeAssetPaths {
    pub backdrop: Option<PathBuf>,
    pub poses: HashMap<&'static str, PathBuf>,
}

impl ThemeAssetPaths {
    #[allow(dead_code)]
    pub fn pose_count(&self) -> usize {
        self.poses.len()
    }
}

fn collect_web_roots(app_root: Option<&Path>) -> Vec<PathBuf> {
    let mut web_roots = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p.is_dir() && !web_roots.contains(&p) {
            web_roots.push(p);
        }
    };

    if let Some(root) = app_root {
        let code_dir = resolve_code_dir(root);
        push_unique(code_dir.join("src").join("web"));
        if code_dir != root {
            push_unique(root.join("src").join("web"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let mut cur: Option<&Path> = Some(cwd.as_path());
        for _ in 0..4 {
            if let Some(dir) = cur {
                push_unique(dir.join("src").join("web"));
                cur = dir.parent();
            } else {
                break;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..5 {
            if let Some(dir) = cur {
                let code_dir = resolve_code_dir(dir);
                push_unique(code_dir.join("src").join("web"));
                push_unique(dir.join("src").join("web"));
                cur = dir.parent();
            } else {
                break;
            }
        }
    }
    web_roots
}

/// 探测指定主题的官方 5 态透明立绘与四界专属 2048×1152 高定舞台背景（优先 `V22AssetLocator::resolve_theme_backdrop`）。
pub fn discover_theme_assets(app_root: Option<&Path>, theme: ThemeId) -> ThemeAssetPaths {
    let web_roots = collect_web_roots(app_root);
    let avatar_id = theme.avatar_id();
    let v22_locator = crate::ui_assets::V22AssetLocator::discover(app_root);

    let mut out = ThemeAssetPaths::default();
    if let Some(v22_bg) = v22_locator.resolve_theme_backdrop(theme) {
        out.backdrop = Some(v22_bg);
    } else {
        for fname in [theme.backdrop_filename(), theme.legacy_backdrop_filename()] {
            for web in &web_roots {
                let bg = web.join("assets").join(fname);
                if bg.is_file() {
                    out.backdrop = Some(bg);
                    break;
                }
            }
            if out.backdrop.is_some() {
                break;
            }
        }
    }

    const POSE_FILES: [(&str, &str); 9] = [
        ("open", "base.png"),
        ("blink", "eyesClosed.png"),
        ("talk", "mouthOpen.png"),
        ("think", "think.png"),
        ("happy", "happy.png"),
        ("alert", "alert.png"),
        ("focus", "focus.png"),
        ("butterfly", "butterfly.png"),
        ("sleepy", "sleepy.png"),
    ];

    // 优先命中 v2.2/v2.4 八曜专属高定立绘（04 深海鲸歌与 11 星语猫娘优先检索自身公开立绘/头像包，不走私享皮肤覆盖）
    if matches!(theme, ThemeId::AbyssalBiolume | ThemeId::GeminiStarcat) {
        for web in &web_roots {
            let dir = web.join("avatars").join(avatar_id);
            if dir.is_dir() {
                for (slot, fname) in POSE_FILES {
                    if !out.poses.contains_key(slot) {
                        let p = dir.join(fname);
                        if p.is_file() {
                            out.poses.insert(slot, p);
                        }
                    }
                }
                if !out.poses.is_empty() {
                    break;
                }
            }
        }
        if let Some((mascot_path, _)) = v22_locator.resolve_theme_stage_mascot(theme) {
            out.poses.entry("open").or_insert(mascot_path);
        }
    } else if let Some((mascot_path, _)) = v22_locator.resolve_theme_stage_mascot(theme) {
        // 七曜高定独立动态构图立绘仅装载自身 open 纹理，绝不混入旧目录不同造型的表情切片
        out.poses.insert("open", mascot_path);
    } else {
        for web in &web_roots {
            let dir = web.join("avatars").join(avatar_id);
            if dir.is_dir() {
                for (slot, fname) in POSE_FILES {
                    if !out.poses.contains_key(slot) {
                        let p = dir.join(fname);
                        if p.is_file() {
                            out.poses.insert(slot, p);
                        }
                    }
                }
                if !out.poses.is_empty() {
                    break;
                }
            }
        }
    }

    // 若主题目录暂不可用，优雅回退 avatars/default/
    if out.poses.is_empty() {
        for web in &web_roots {
            let dir = web.join("avatars").join("default");
            if dir.is_dir() {
                for (slot, fname) in POSE_FILES {
                    if !out.poses.contains_key(slot) {
                        let p = dir.join(fname);
                        if p.is_file() {
                            out.poses.insert(slot, p);
                        }
                    }
                }
                if !out.poses.is_empty() {
                    break;
                }
            }
        }
    }

    out
}

/// GPU 纹理缓存（支持双世界官方主题 5 态立绘 + 专属舞台背景无缝切换，缺失时优雅回退 default / HTTP / 矢量守护形态）
pub struct Live2DTextureBank {
    loaded: bool,
    app_root: Option<PathBuf>,
    active_theme: ThemeId,
    custom_avatar_override: bool,
    pub manifest: AssetManifest,
    pub nebula_bg: Option<TextureHandle>,
    pub workshop_bg: Option<TextureHandle>,
    textures: HashMap<&'static str, TextureHandle>,
    theme_loaded: [bool; ThemeId::COUNT],
    theme_backdrops: [Option<TextureHandle>; ThemeId::COUNT],
    ion_scenery_cache: [std::sync::OnceLock<Option<TextureHandle>>; 2],
    theme_textures: [HashMap<&'static str, TextureHandle>; ThemeId::COUNT],
}

impl Live2DTextureBank {
    pub fn new(app_root: Option<&Path>) -> Self {
        Self {
            loaded: false,
            app_root: app_root.map(Path::to_path_buf),
            active_theme: active_theme(),
            custom_avatar_override: false,
            manifest: discover_assets(app_root),
            nebula_bg: None,
            workshop_bg: None,
            textures: HashMap::new(),
            theme_loaded: [false; ThemeId::COUNT],
            theme_backdrops: std::array::from_fn(|_| None),
            ion_scenery_cache: std::array::from_fn(|_| std::sync::OnceLock::new()),
            theme_textures: std::array::from_fn(|_| HashMap::new()),
        }
    }

    pub fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if crate::theme::is_low_power_lite_mode() {
            return;
        }
        if !self.loaded {
            self.loaded = true;
            if let Some(p) = &self.manifest.nebula_bg {
                self.nebula_bg = load_texture_from_file(ctx, "bg_nebula_ink", p, 1920);
            }
            if let Some(p) = &self.manifest.workshop_bg {
                self.workshop_bg = load_texture_from_file(ctx, "bg_workshop_sanctum", p, 1920);
            }
            let entries: [(&'static str, &Option<std::path::PathBuf>); 9] = [
                ("open", &self.manifest.open),
                ("blink", &self.manifest.blink),
                ("talk", &self.manifest.talk),
                ("alert", &self.manifest.alert),
                ("happy", &self.manifest.happy),
                ("think", &self.manifest.think),
                ("focus", &self.manifest.focus),
                ("butterfly", &self.manifest.butterfly),
                ("sleepy", &self.manifest.sleepy),
            ];
            for (key, opt_path) in entries {
                if let Some(p) = opt_path {
                    if let Some(tex) =
                        load_texture_from_file(ctx, &format!("live2d_{key}"), p, 1280)
                    {
                        self.textures.insert(key, tex);
                    }
                }
            }
        }
        let cur = active_theme();
        self.ensure_theme_loaded(ctx, cur);
    }

    fn ensure_theme_loaded(&mut self, ctx: &egui::Context, theme: ThemeId) {
        if crate::theme::is_low_power_lite_mode() {
            return;
        }
        let idx = theme_slot(theme);
        if self.theme_loaded[idx] {
            return;
        }
        self.theme_loaded[idx] = true;
        let assets = discover_theme_assets(self.app_root.as_deref(), theme);
        let tag = theme.as_str();
        if theme != ThemeId::IonTide {
            if let Some(bg_path) = &assets.backdrop {
                self.theme_backdrops[idx] =
                    load_texture_from_file(ctx, &format!("bg_theme_{tag}"), bg_path, 2048);
            }
        }
        for (slot, path) in &assets.poses {
            if let Some(tex) =
                load_texture_from_file(ctx, &format!("live2d_theme_{tag}_{slot}"), path, 1280)
            {
                self.theme_textures[idx].insert(*slot, tex);
            }
        }
    }

    /// 主动同步并按需加载目标双世界主题资产（切换后立刻生效且自动释放非当前主题大纹理，防显存累积膨胀）。
    pub fn sync_theme(&mut self, ctx: &egui::Context, theme: ThemeId) {
        self.sync_theme_preserving(ctx, theme, None);
    }

    /// 主题切换交叉淡入期间保留 `keep_prev` 纹理，待淡入结束后再释放非当前主题大纹理，消除换肤 300ms 暗底闪烁。
    pub fn sync_theme_preserving(
        &mut self,
        ctx: &egui::Context,
        theme: ThemeId,
        keep_prev: Option<ThemeId>,
    ) {
        if self.active_theme != theme {
            self.active_theme = theme;
            self.custom_avatar_override = false;
        }
        if crate::theme::is_low_power_lite_mode() {
            self.release_all_textures();
            return;
        }
        self.release_inactive_theme_textures_keeping(theme, keep_prev);
        self.ensure_loaded(ctx);
        self.ensure_theme_loaded(ctx, theme);
    }

    /// 立即释放全部已缓存的壁纸与立绘 `TextureHandle`，归还 OpenGL 显存（供切入纯白极简低功耗模式使用）。
    pub fn release_all_textures(&mut self) {
        self.loaded = false;
        self.nebula_bg = None;
        self.workshop_bg = None;
        for slot in &mut self.ion_scenery_cache {
            slot.take();
        }
        self.textures.clear();
        for idx in 0..ThemeId::COUNT {
            self.theme_loaded[idx] = false;
            self.theme_backdrops[idx] = None;
            self.theme_textures[idx].clear();
        }
    }

    /// 切换主题时释放除 `keep` 之外其余主题已缓存的 2K 背景与立绘纹理，防止来回试穿/切换导致显存单调增长。
    #[allow(dead_code)]
    pub fn release_inactive_theme_textures(&mut self, keep: ThemeId) {
        self.release_inactive_theme_textures_keeping(keep, None);
    }

    /// 切换主题时按需同时保留正在交叉淡出的 `keep_prev` 主题纹理。
    pub fn release_inactive_theme_textures_keeping(
        &mut self,
        keep: ThemeId,
        keep_prev: Option<ThemeId>,
    ) {
        if keep != ThemeId::IonTide && keep_prev != Some(ThemeId::IonTide) {
            for slot in &mut self.ion_scenery_cache {
                slot.take();
            }
        }
        let keep_idx = theme_slot(keep);
        let prev_idx = keep_prev.map(theme_slot);
        for idx in 0..ThemeId::COUNT {
            if idx != keep_idx && prev_idx != Some(idx) {
                self.theme_loaded[idx] = false;
                self.theme_backdrops[idx] = None;
                self.theme_textures[idx].clear();
            }
        }
    }

    /// 当前仍驻留在 GPU 纹理槽中的 `TextureHandle` 总数（用于低功耗模式显存释放回归单测）。
    #[cfg(test)]
    pub fn cached_texture_count(&self) -> usize {
        let mut count = self.textures.len()
            + self
                .ion_scenery_cache
                .iter()
                .filter(|s| s.get().is_some_and(Option::is_some))
                .count();
        if self.nebula_bg.is_some() {
            count += 1;
        }
        if self.workshop_bg.is_some() {
            count += 1;
        }
        for idx in 0..ThemeId::COUNT {
            if self.theme_backdrops[idx].is_some() {
                count += 1;
            }
            count += self.theme_textures[idx].len();
        }
        count
    }

    #[allow(dead_code)]
    pub fn active_theme(&self) -> ThemeId {
        self.active_theme
    }

    /// The editor wallpaper contains a portrait. The stage and companion
    /// surfaces can only select an empty sky and sea from this separate cache.
    pub fn ion_scenery(&self, ctx: &egui::Context, wide: bool) -> Option<&TextureHandle> {
        if crate::theme::is_low_power_lite_mode() {
            return None;
        }
        let slot = if wide { 0 } else { 1 };
        self.ion_scenery_cache[slot]
            .get_or_init(|| {
                let source: &[u8] = if wide {
                    include_bytes!("../assets/v22/themes/agentsoul-ion/stage-sea-wide.webp")
                } else {
                    include_bytes!("../assets/v22/themes/agentsoul-ion/stage-sea-portrait.webp")
                };
                let rgba = crate::ui_assets::fit_surface_image(
                    image::load_from_memory(source).ok()?,crate::ui_assets::texture_limit(ctx));
                let dims = [rgba.width() as usize, rgba.height() as usize];
                let color = egui::ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
                Some(ctx.load_texture(
                    if wide {
                        "ion_stage_ocean_wide"
                    } else {
                        "ion_stage_ocean_tall"
                    },
                    color,
                    egui::TextureOptions::LINEAR,
                ))
            })
            .as_ref()
    }

    /// 返回指定主题的专属舞台背景纹理（未就绪时优雅回退通用星云底图）。
    pub fn backdrop_for_theme(&self, theme: ThemeId) -> Option<&TextureHandle> {
        let idx = theme_slot(theme);
        self.theme_backdrops[idx]
            .as_ref()
            .or(self.nebula_bg.as_ref())
    }

    /// 兼容旧接口：按本地形象 ID 加载 5/9 态透明立绘（官方双主题走专属缓存，自定义形象直接从 `avatars/<id>/` 加载，缺失优雅回退 `default`）。
    #[allow(dead_code)]
    pub fn switch_avatar_by_id(&mut self, ctx: &egui::Context, avatar_id: &str) -> bool {
        let trimmed = avatar_id.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower == "yanqing-obsidian" {
            self.custom_avatar_override = false;
            self.sync_theme(ctx, ThemeId::AstralLiquidGlass);
            return !self.theme_textures[theme_slot(ThemeId::AstralLiquidGlass)].is_empty();
        }
        if lower == "deepseek-whale" {
            self.custom_avatar_override = false;
            self.sync_theme(ctx, ThemeId::DeepSeekWhale);
            return !self.theme_textures[theme_slot(ThemeId::DeepSeekWhale)].is_empty();
        }
        if trimmed.is_empty() || lower == "default" {
            self.custom_avatar_override = false;
            self.ensure_loaded(ctx);
            return self.loaded_count() > 0;
        }
        // 安全校验：禁止目录穿越
        if trimmed.contains("..") || trimmed.contains('/') || trimmed.contains('\\') {
            return false;
        }

        const POSE_FILES: [(&str, &str); 9] = [
            ("open", "base.png"),
            ("blink", "eyesClosed.png"),
            ("talk", "mouthOpen.png"),
            ("think", "think.png"),
            ("happy", "happy.png"),
            ("alert", "alert.png"),
            ("focus", "focus.png"),
            ("butterfly", "butterfly.png"),
            ("sleepy", "sleepy.png"),
        ];

        for web in collect_web_roots(self.app_root.as_deref()) {
            let dir = web.join("avatars").join(trimmed);
            if dir.is_dir() {
                let mut loaded_map: HashMap<&'static str, TextureHandle> = HashMap::new();
                for (slot, fname) in POSE_FILES {
                    let p = dir.join(fname);
                    if p.is_file() {
                        if let Some(tex) = load_texture_from_file(
                            ctx,
                            &format!("live2d_custom_{trimmed}_{slot}"),
                            &p,
                            1280,
                        ) {
                            loaded_map.insert(slot, tex);
                        }
                    }
                }
                if !loaded_map.is_empty() {
                    self.textures = loaded_map;
                    self.custom_avatar_override = true;
                    return true;
                }
            }
        }
        false
    }

    /// 将通过 HTTP 回退拉取到的图像字节动态注册进 GPU 纹理槽
    pub fn ingest_http_texture(&mut self, ctx: &egui::Context, key: &'static str, bytes: &[u8]) {
        if crate::theme::is_low_power_lite_mode() {
            return;
        }
        if self.textures.contains_key(key) {
            return;
        }
        if let Some(tex) = load_texture_from_bytes(ctx, &format!("live2d_http_{key}"), bytes, 1280)
        {
            self.textures.insert(key, tex);
        }
    }

    /// 切换角色形象前清空旧立绘纹理槽（保留星云、工坊与双主题背景缓存），准备重载新形象立绘。
    #[allow(dead_code)]
    pub fn reset_avatar_textures(&mut self) {
        self.textures.clear();
        self.custom_avatar_override = true;
    }

    /// 覆盖写入指定槽位的新形象立绘纹理（供形象切换后实时换装）。
    #[allow(dead_code)]
    pub fn replace_http_texture(&mut self, ctx: &egui::Context, key: &'static str, bytes: &[u8]) {
        if crate::theme::is_low_power_lite_mode() {
            return;
        }
        if let Some(tex) =
            load_texture_from_bytes(ctx, &format!("live2d_avatar_{key}"), bytes, 1280)
        {
            self.textures.insert(key, tex);
            self.custom_avatar_override = true;
        }
    }

    fn active_texture_map(&self) -> &HashMap<&'static str, TextureHandle> {
        if !self.custom_avatar_override {
            let themed = &self.theme_textures[theme_slot(self.active_theme)];
            if !themed.is_empty() {
                return themed;
            }
        }
        &self.textures
    }

    pub fn loaded_count(&self) -> usize {
        self.active_texture_map().len()
    }

    /// 查询指定主题槽位上的动作立绘（用于 300ms 主题切换交叉淡出前主题角色）。
    fn texture_for_theme_action(
        &self,
        theme: ThemeId,
        action: Live2DAction,
    ) -> Option<&TextureHandle> {
        let map = &self.theme_textures[theme_slot(theme)];
        if map.is_empty() {
            return self.texture_for_action(action);
        }
        lookup_action_in_map(map, action)
    }

    /// 按动作查询主纹理（自动优先当前双世界官方 5 态立绘，缺失优雅回退 `default` / `open` / `blink`，绝不崩溃）。
    pub fn texture_for_action(&self, action: Live2DAction) -> Option<&TextureHandle> {
        let map = self.active_texture_map();
        lookup_action_in_map(map, action).or_else(|| lookup_action_in_map(&self.textures, action))
    }

    pub fn blink_texture(&self) -> Option<&TextureHandle> {
        self.active_texture_map()
            .get("blink")
            .or_else(|| self.textures.get("blink"))
    }

    pub fn talk_texture(&self) -> Option<&TextureHandle> {
        self.active_texture_map()
            .get("talk")
            .or_else(|| self.textures.get("talk"))
    }
}

fn lookup_action_in_map<'a>(
    map: &'a HashMap<&'static str, TextureHandle>,
    action: Live2DAction,
) -> Option<&'a TextureHandle> {
    let chain: &[&str] = match action {
        Live2DAction::Idle => &["open"],
        Live2DAction::Happy => &["happy", "open"],
        Live2DAction::Think => &["think", "open"],
        Live2DAction::Focus => &["focus", "alert", "open"],
        Live2DAction::Butterfly => &["butterfly", "happy", "open"],
        Live2DAction::Alert => &["alert", "open"],
        Live2DAction::Sleepy => &["sleepy", "blink", "open"],
    };
    for key in chain {
        if let Some(t) = map.get(key) {
            return Some(t);
        }
    }
    map.values().next()
}

fn load_texture_from_file(
    ctx: &egui::Context,
    name: &str,
    path: &Path,
    max_dim: u32,
) -> Option<TextureHandle> {
    let bytes = std::fs::read(path).ok()?;
    load_texture_from_bytes(ctx, name, &bytes, max_dim)
}

fn load_texture_from_bytes(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
    max_dim: u32,
) -> Option<TextureHandle> {
    let mut img = image::load_from_memory(bytes).ok()?;
    let max_dim = max_dim.min(crate::ui_assets::texture_limit(ctx));
    if img.width() > max_dim || img.height() > max_dim {
        img = img.thumbnail(max_dim, max_dim);
    }
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(name, color_image, TextureOptions::LINEAR))
}

/// 渲染 60fps 旗舰级双世界灵境 Live2D 原生 GPU 舞台：
/// - 自动联动 `ThemeId::AstralLiquidGlass`（墨曜蝶影）⇄ `ThemeId::DeepSeekWhale`（深海鲸歌）与 300ms 丝滑光学淡入
/// - 9 节点双世界差异化二级弹簧物理（长卷发垂坠/黑裙柔摆 vs 鲸尾二次谐波摇曳/顶部呆毛弹性回弹）
/// - 真实生命感三件套：2.8–5.2s 随机 135ms 自然眨眼（含偶发连眨）+ 流式实时口型驱动 + 柔和光标视线跟随与空闲回正
/// - HMM 线索递送互动：Theme A 飞出蓝紫晶蝶群 / Theme B 跃出晶莹小蓝鲸与气泡环 + 可点击线索轻语气泡
#[allow(dead_code)]
pub fn render_live2d_stage(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    focused_dim: Option<GalaxyDimension>,
) -> Option<Live2DAction> {
    render_live2d_stage_with_soulrig(ui, state, bank, elapsed, dt, focused_dim, None)
}

/// 渲染双世界灵境原生 GPU 舞台（向后兼容入口，内部委托至四位一体黄金比例舞台 `render_live2d_stage_full`）。
pub fn render_live2d_stage_with_soulrig(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    focused_dim: Option<GalaxyDimension>,
    soulrig: Option<&mut SoulRigStageController>,
) -> Option<Live2DAction> {
    render_live2d_stage_full(
        ui,
        state,
        bank,
        elapsed,
        dt,
        focused_dim,
        soulrig,
        None,
        1,
        true,
        None,
        0,
    )
}

/// 渲染七曜旗舰 45:55 黄金比例混合活体舞台（向后兼容旧签名，内部委托至 `render_live2d_stage_v24`）。
#[allow(clippy::too_many_arguments)]
pub fn render_live2d_stage_full(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    focused_dim: Option<GalaxyDimension>,
    soulrig: Option<&mut SoulRigStageController>,
    stage_ctrl: Option<&mut crate::stage::StageController>,
    frame_id: u64,
    core_online: bool,
    latency_ms: Option<u64>,
    session_count: usize,
) -> Option<Live2DAction> {
    let telem = StageTelemetryContext {
        core_online,
        latency_ms,
        session_count,
        ..Default::default()
    };
    let (act, _deck_act) = render_live2d_stage_v24(
        ui,
        state,
        bank,
        elapsed,
        dt,
        focused_dim,
        soulrig,
        stage_ctrl,
        frame_id,
        &telem,
        None,
    );
    act
}

/// 渲染 v2.4 七曜旗舰 45:55 黄金比例混合活体舞台：
/// - 左侧 44%：七曜专属高信息密度真实遥测与可点击交互甲板（占满 60%–68% 黄金高度，消灭大空洞）；
/// - 左侧底部安全区：单排紧凑主题变形交互坞（绝不横切右侧 55% 角色落地裙摆）；
/// - 右侧 56%：零遮挡、自然贴底落地且实时联动红晕/微笑/思考/小憩的 `StageController` 活体舞台。
#[allow(clippy::too_many_arguments)]
pub fn render_live2d_stage_v24(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    elapsed: f32,
    dt: f32,
    focused_dim: Option<GalaxyDimension>,
    mut soulrig: Option<&mut SoulRigStageController>,
    mut stage_ctrl: Option<&mut crate::stage::StageController>,
    frame_id: u64,
    telem: &StageTelemetryContext<'_>,
    resolved_bg_override: Option<crate::ui_assets::P3rWallpaperVisual>,
) -> (Option<Live2DAction>, Option<StageDeckAction>) {
    let cur_theme = active_theme();
    let tp = active_palette();
    if state.active_theme != cur_theme {
        state.sync_theme(cur_theme);
    }
    let keep_prev_theme = (state.theme_transition < 0.995 && state.prev_theme != cur_theme)
        .then_some(state.prev_theme);
    bank.sync_theme_preserving(ui.ctx(), cur_theme, keep_prev_theme);

    let step_dt = if dt > 0.0001 {
        dt
    } else {
        ui.input(|i| i.stable_dt)
    }
    .clamp(0.001, 0.05);
    state.tick(step_dt);
    let aura = state.sync_focus_and_aura(step_dt, focused_dim);
    let raw_anim_t = if elapsed > 0.0 {
        elapsed
    } else {
        state.elapsed
    };
    let motion_mode = crate::theme::active_motion_mode();
    let anim_t = match motion_mode {
        crate::theme::MotionMode::Full => raw_anim_t,
        crate::theme::MotionMode::Reduced => raw_anim_t * 0.25,
        crate::theme::MotionMode::Off => 0.0,
    };

    let avail = ui.available_rect_before_wrap();
    let (rect, response) = ui.allocate_exact_size(avail.size(), Sense::click());
    let painter = ui.painter_at(rect);

    // 1. 七曜纯净 2K/4K 建筑光影舞台底图 + HORIZON 真黑洞视界特判（绝不贴古风旧图或撒星屑）
    let theme_ease = smoothstep(0.0, 1.0, state.theme_transition);
    let is_horizon = matches!(cur_theme, ThemeId::HorizonVoid | ThemeId::HorizonPorcelain);
    if is_horizon {
        crate::soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
            &painter,
            rect,
            tp.is_light,
        );
        crate::soul_gfx::aesthetics::paint_horizon_event_horizon_backdrop(
            &painter,
            rect,
            &tp,
            0.0,
            raw_anim_t,
            motion_mode,
        );
    } else {
        painter.rect_filled(rect, CornerRadius::ZERO, tp.bg_void);

        if theme_ease < 0.995
            && !matches!(
                state.prev_theme,
                ThemeId::HorizonVoid | ThemeId::HorizonPorcelain
            )
        {
            if let Some(prev_bg) = bank.backdrop_for_theme(state.prev_theme) {
                let uv = cover_uv(rect, prev_bg.size_vec2());
                let prev_a = (live2d_conserved_under_alpha(theme_ease) * 248.0).round() as u8;
                if prev_a > 1 {
                    painter.image(
                        prev_bg.id(),
                        rect,
                        uv,
                        Color32::from_rgba_unmultiplied(255, 255, 255, prev_a),
                    );
                }
            }
        }
        if let Some(bg_vis) = resolved_bg_override {
            if bg_vis.is_portrait || bg_vis.size[1] > bg_vis.size[0] {
                let edge_col = bg_vis.edge_bg_color.unwrap_or(tp.bg_void);
                crate::ui_assets::paint_negative_space_wallpaper(
                    &painter,
                    rect,
                    bg_vis.tex_id,
                    bg_vis.size,
                    edge_col,
                    crate::ui_assets::NegativeSpaceScene::StageWithActor,
                    theme_ease,
                );
                let lum = crate::ui_assets::relative_luminance_srgb(edge_col);
                let veil_a = ((18.0 + lum * 18.0) * theme_ease).round().clamp(0.0, 36.0) as u8;
                if veil_a > 0 {
                    painter.rect_filled(rect, CornerRadius::ZERO, with_alpha(tp.bg_void, veil_a));
                }
            } else {
                let uv = crate::ui_assets::compute_backdrop_cover_uv(rect, bg_vis.size, false);
                let cur_bg_a = (theme_ease * 248.0).round() as u8;
                painter.image(
                    bg_vis.tex_id,
                    rect,
                    uv,
                    Color32::from_rgba_unmultiplied(255, 255, 255, cur_bg_a),
                );
                let veil = with_alpha(tp.bg_void, if tp.is_light { 14 } else { 18 });
                painter.rect_filled(rect, CornerRadius::ZERO, veil);
            }
        } else if cur_theme == ThemeId::IonTide {
            let wide = rect.aspect_ratio() >= 1.15;
            if let Some(sea) = bank.ion_scenery(ui.ctx(), wide) {
                let uv = cover_uv(rect, sea.size_vec2());
                painter.image(
                    sea.id(),
                    rect,
                    uv,
                    Color32::from_white_alpha((255. * theme_ease).round() as u8),
                );
            } else {
                crate::ui_kit::paint_ion_sky(&painter, rect, wide);
            }
            if !crate::theme::is_low_power_lite_mode()
                && !crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
                && motion_mode != crate::theme::MotionMode::Off
            {
                let mouse_uv = ui.ctx().input(|i| {
                    i.pointer.hover_pos().map(|pos| {
                        [
                            ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0),
                            ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0),
                        ]
                    })
                });
                crate::soul_gfx::paint_ion_star_tide_backdrop(
                    &painter,
                    rect,
                    &tp,
                    crate::soul_gfx::IonStarTideInput {
                        elapsed: raw_anim_t,
                        intensity: 0.95 * theme_ease,
                        reading_mask: 0.12,
                        mouse_uv,
                        mouse_vel: [0.0, 0.0],
                        click_uv: None,
                        click_age: -1.0,
                        motion_mode,
                    },
                );
            }
        } else if let Some(bg) = bank.backdrop_for_theme(cur_theme) {
            let uv = cover_uv(rect, bg.size_vec2());
            let cur_bg_a = (theme_ease * 248.0).round() as u8;
            painter.image(
                bg.id(),
                rect,
                uv,
                Color32::from_rgba_unmultiplied(255, 255, 255, cur_bg_a),
            );
            let veil = with_alpha(tp.bg_void, if tp.is_light { 16 } else { 22 });
            painter.rect_filled(rect, CornerRadius::ZERO, veil);
        }
    }

    if motion_mode != crate::theme::MotionMode::Off {
        match cur_theme {
            ThemeId::AbyssalBiolume => {
                draw_abyss_tyndall_beams(&painter, rect, anim_t, aura);
                draw_rising_abyss_bubbles(&painter, rect, anim_t);
            }
            ThemeId::SpatialAstralStudy | ThemeId::AstrolabeLattice | ThemeId::GeminiStarcat => {
                draw_ambient_starfield(&painter, rect, anim_t, state.focus_shift, cur_theme);
            }
            _ => {}
        }
    }

    // 45:55 黄金分割空间计算：宽屏主窗下左侧 44% 留给八曜签名态势甲板，右侧 56% 为零遮挡角色落地舞台
    let golden_wide = rect.width() >= 860.0;
    let char_stage_rect = if golden_wide {
        let right_left =
            rect.left() + rect.width() * 0.43 - rect.width() * 0.12 * state.focus_shift;
        Rect::from_min_max(pos2(right_left, rect.top()), rect.right_bottom())
    } else {
        rect
    };
    // 提案 A：每帧注册灵境 Stage 侧锚点矩形，供共享坐标镜头推移实时跟踪纠偏
    state.last_registered_stage_rect = Some(char_stage_rect);
    let stage_center = pos2(char_stage_rect.center().x, char_stage_rect.center().y);
    let halo_r = char_stage_rect.width().min(char_stage_rect.height()) * 0.34;

    // 2. 光标视线轻随（以角色真实所在黄金舞台中心为基准，追视精准不偏斜）
    let ptr = ui.ctx().pointer_latest_pos();
    if let Some(p) = ptr {
        if rect.contains(p) {
            let nx = ((p.x - stage_center.x) / (char_stage_rect.width() * 0.5).max(1.0))
                .clamp(-1.0, 1.0);
            let ny = ((p.y - stage_center.y) / (char_stage_rect.height() * 0.5).max(1.0))
                .clamp(-1.0, 1.0);
            state.set_pointer_normalized(nx, ny);
        } else {
            state.pointer_in_stage = false;
        }
    } else {
        state.pointer_in_stage = false;
    }

    // 4. 后层互动精灵（仅在触发蝴蝶风暴/深海跃迁等互动时轻盈环绕角色，日常保持纯净画境）
    let helix_active = state.elapsed < state.double_helix_until;
    if helix_active {
        match cur_theme {
            ThemeId::AbyssalBiolume => {
                draw_double_helix_whales(&painter, stage_center, halo_r, anim_t, false);
            }
            _ => {
                draw_double_helix_butterflies(&painter, stage_center, halo_r, anim_t, false);
            }
        }
    }

    // 5. 四位一体活体演员渲染（SoulRig 显式开启 > StageController 高定微动/视频 > CPU 纹理回退，全部贴底落地！）
    let max_h = (char_stage_rect.height() - 18.0).clamp(260.0, 960.0);
    let blend_ease = smoothstep(0.0, 1.0, state.action_blend);
    let transition_pop = 1.0 + 0.012 * (blend_ease * PI).sin() + 0.014 * (theme_ease * PI).sin();

    let mut soulrig_painted_rect: Option<Rect> = None;
    if !state.hero_morph_overlay_active {
        if let Some(sr) = soulrig.as_deref_mut() {
            if sr.is_render_active() {
                let r = sr.compute_stage_draw_rect(char_stage_rect, stage_center, state);
                if sr.paint_gl_stage(&painter, rect, r, state, step_dt) {
                    if state.show_hotspot_hints {
                        draw_hotspot_guides(&painter, r, anim_t, Vec2::ZERO, cur_theme);
                    }
                    soulrig_painted_rect = Some(r);
                }
            } else if sr.is_voice_playing() {
                sr.tick_voice_only(state, step_dt);
            }
        }
    }

    let mut stage_actor_painted_rect: Option<Rect> = None;
    if !state.hero_morph_overlay_active && soulrig_painted_rect.is_none() {
        if let Some(sc) = stage_ctrl.as_deref_mut() {
            let sway_x = state.body_sway.pos * 3.5 + state.look_x * 4.5;
            let grounded_r = sc.compute_grounded_draw_rect(char_stage_rect, sway_x);
            // 实时透传 state.blush_alpha 与 state.action（微笑/思考/小憩/说话）到 .microrig v2！
            let eff_aff_state = match state.action {
                Live2DAction::Think => crate::affective::AffectiveState::Reasoning,
                Live2DAction::Focus => crate::affective::AffectiveState::ToolWorking,
                Live2DAction::Happy | Live2DAction::Butterfly => {
                    crate::affective::AffectiveState::Success
                }
                Live2DAction::Alert => crate::affective::AffectiveState::NeedsApproval,
                _ if state.streaming_speaking || state.mouth_val > 0.03 => {
                    crate::affective::AffectiveState::Speaking
                }
                _ if state.blush_alpha > 0.15 => crate::affective::AffectiveState::Affection,
                _ => crate::affective::AffectiveState::Idle,
            };
            let smile_boost = match state.action {
                Live2DAction::Happy => 0.92,
                Live2DAction::Butterfly => 0.78,
                _ => (state.blush_alpha * 0.68).clamp(0.0, 1.0),
            };
            let eff_mod = crate::affective::AffectiveModulation {
                gaze_bias: [
                    0.0,
                    if state.action == Live2DAction::Think {
                        0.18
                    } else {
                        0.0
                    },
                ],
                nod_intensity: if state.streaming_speaking || state.mouth_val > 0.04 {
                    0.45
                } else {
                    0.0
                },
                blush_boost: state.blush_alpha.clamp(0.0, 1.0),
                smile_boost,
            };
            let aff_input = crate::stage::StageAffectiveInput::from_live2d(
                frame_id.max(1),
                step_dt,
                state,
                eff_aff_state,
                eff_mod,
                false,
                &tp,
                crate::stage::BottomFeather::NONE,
            );
            let vp = crate::stage::StageRenderViewport {
                clip_rect: rect,
                draw_rect: grounded_r,
                is_pip: false,
            };
            if sc.paint_stage(&painter, vp, &aff_input) {
                if state.show_hotspot_hints {
                    draw_hotspot_guides(&painter, grounded_r, anim_t, Vec2::ZERO, cur_theme);
                }
                stage_actor_painted_rect = Some(grounded_r);
            }
        }
    }

    let draw_rect = if state.hero_morph_overlay_active {
        char_stage_rect
    } else if let Some(r) = soulrig_painted_rect.or(stage_actor_painted_rect) {
        r
    } else if let Some(tex) = bank.texture_for_action(state.action) {
        let tex_size = tex.size_vec2();
        let aspect = (tex_size.x / tex_size.y.max(1.0)).clamp(0.42, 1.42);
        let h = max_h * transition_pop;
        let w = (h * aspect).min(char_stage_rect.width() * 0.86);
        let h = w / aspect;

        let base_center = pos2(
            stage_center.x + state.body_sway.pos * 4.5 + state.look_x * 6.0,
            char_stage_rect.bottom() - h * 0.5,
        );
        let r = Rect::from_center_size(base_center, vec2(w, h));

        // 预计算 36 切片 × 3 列共享形变网格顶点，前后态/眨眼/口型 100% 像素对齐！
        let grid = build_36_slice_deform_grid(r, state, anim_t);
        let mut mesh_scratch_slot = 0usize;

        // 若正处于 300ms 双主题切场中，使用守恒 Alpha 淡出前主题角色（杜绝 25% 透底暗闪）
        if theme_ease < 0.995 {
            if let Some(prev_theme_tex) =
                bank.texture_for_theme_action(state.prev_theme, state.action)
            {
                let pt_a = (live2d_conserved_under_alpha(theme_ease) * 255.0).round() as u8;
                if pt_a > 1 {
                    draw_deformed_grid_texture(
                        &painter,
                        prev_theme_tex.id(),
                        &grid,
                        pt_a,
                        &mut state.mesh_scratch,
                        &mut mesh_scratch_slot,
                    );
                }
            }
        }

        // 300ms 光学交叉淡出前动作态（守恒底层 Alpha，避免动作切换时全身半透闪烁）
        if blend_ease < 0.995 {
            if let Some(prev_tex) = bank.texture_for_action(state.prev_action) {
                let prev_a =
                    (live2d_conserved_under_alpha(blend_ease) * theme_ease * 255.0).round() as u8;
                if prev_a > 1 {
                    draw_deformed_grid_texture(
                        &painter,
                        prev_tex.id(),
                        &grid,
                        prev_a,
                        &mut state.mesh_scratch,
                        &mut mesh_scratch_slot,
                    );
                }
            }
        }

        // 主姿态立绘淡入
        let cur_a = (blend_ease * theme_ease * 255.0).round() as u8;
        draw_deformed_grid_texture(
            &painter,
            tex.id(),
            &grid,
            cur_a,
            &mut state.mesh_scratch,
            &mut mesh_scratch_slot,
        );

        // 自然眨眼贴图叠层（沿用同一套 36 切片网格，精确混合 base.png <-> eyesClosed.png）
        if state.blink_val > 0.04
            && matches!(
                state.action,
                Live2DAction::Idle
                    | Live2DAction::Think
                    | Live2DAction::Focus
                    | Live2DAction::Happy
                    | Live2DAction::Butterfly
            )
        {
            if let Some(blink_tex) = bank.blink_texture() {
                let ba = (state.blink_val * theme_ease * 246.0).round() as u8;
                draw_deformed_grid_texture(
                    &painter,
                    blink_tex.id(),
                    &grid,
                    ba,
                    &mut state.mesh_scratch,
                    &mut mesh_scratch_slot,
                );
            }
        }

        // 流式说话 / 播报口型贴图叠层（沿用同一套 36 切片网格，精确混合 base.png <-> mouthOpen.png）
        if state.mouth_val > 0.06
            && matches!(
                state.action,
                Live2DAction::Idle
                    | Live2DAction::Happy
                    | Live2DAction::Think
                    | Live2DAction::Focus
                    | Live2DAction::Butterfly
            )
        {
            if let Some(talk_tex) = bank.talk_texture() {
                // 眨眼瞬间略收口型叠层避免眼部被覆盖
                let eye_guard = (1.0 - state.blink_val * 0.65).clamp(0.25, 1.0);
                let ma = (state.mouth_val * eye_guard * theme_ease * 228.0).round() as u8;
                if ma > 2 {
                    draw_deformed_grid_texture(
                        &painter,
                        talk_tex.id(),
                        &grid,
                        ma,
                        &mut state.mesh_scratch,
                        &mut mesh_scratch_slot,
                    );
                }
            }
        }

        // 摸头害羞脸颊绯红微光（精准贴合角色面部坐标）
        let (cheek_v, cheek_lx, cheek_rx, eye_v, eye_lx, eye_rx) = match cur_theme {
            ThemeId::AbyssalBiolume => (
                0.245_f32, 0.415_f32, 0.585_f32, 0.212_f32, 0.445_f32, 0.548_f32,
            ),
            _ => (
                0.175_f32, 0.432_f32, 0.568_f32, 0.145_f32, 0.455_f32, 0.542_f32,
            ),
        };
        if state.blush_alpha > 0.02 {
            let head_shift = grid.sample_center_offset(cheek_v);
            let ba = (state.blush_alpha * theme_ease * 96.0) as u8;
            let blush_col = Color32::from_rgba_unmultiplied(251, 113, 133, ba);
            let lc = pos2(
                r.left() + r.width() * cheek_lx,
                r.top() + r.height() * cheek_v,
            ) + head_shift;
            let rc = pos2(
                r.left() + r.width() * cheek_rx,
                r.top() + r.height() * cheek_v,
            ) + head_shift;
            painter.circle_filled(lc, r.width() * 0.036, blush_col);
            painter.circle_filled(rc, r.width() * 0.036, blush_col);
        }

        // 眼眸星辉微光追随（闭眼时自动渐隐，绝不穿帮画在眼皮上）
        let eye_open_vis = (1.0 - state.blink_val * 1.45).clamp(0.0, 1.0) * theme_ease;
        if eye_open_vis > 0.05 && state.action != Live2DAction::Sleepy {
            let eye_shift = grid.sample_center_offset(eye_v);
            let eye_dx = state.head_yaw.pos * r.width() * 0.0055;
            let eye_dy = state.head_pitch.pos * r.height() * 0.0038;
            let eye_glint =
                Color32::from_rgba_unmultiplied(244, 250, 255, (86.0 * eye_open_vis) as u8);
            painter.circle_filled(
                pos2(
                    r.left() + r.width() * eye_lx + eye_dx,
                    r.top() + r.height() * eye_v + eye_dy,
                ) + eye_shift,
                2.0,
                eye_glint,
            );
            painter.circle_filled(
                pos2(
                    r.left() + r.width() * eye_rx + eye_dx,
                    r.top() + r.height() * eye_v + eye_dy,
                ) + eye_shift,
                2.0,
                eye_glint,
            );
        }

        // 若开启「热点指引」，柔和标出摸头区与发饰区
        if state.show_hotspot_hints {
            draw_hotspot_guides(&painter, r, anim_t, head_shift_opt(&grid), cur_theme);
        }

        r
    } else {
        // 无本地 PNG 时的优雅高定矢量守护形态
        let r = Rect::from_center_size(
            pos2(
                stage_center.x + state.body_sway.pos * 8.0,
                stage_center.y - state.bounce * 10.0,
            ),
            vec2(260.0, 340.0),
        );
        for k in (0..12).rev() {
            let kt = k as f32 / 11.0;
            painter.circle_filled(
                pos2(r.center().x, r.top() + 92.0),
                42.0 + kt * 54.0,
                with_alpha(aura, ((1.0 - kt).powf(2.2) * 26.0) as u8),
            );
        }
        painter.circle_stroke(
            pos2(r.center().x, r.top() + 92.0),
            54.0,
            mk_stroke(1.4, aura),
        );
        let fallback_title = match cur_theme {
            ThemeId::IonTide => "AgentSoul 灵境 · 月蝶星潮",
            ThemeId::SpatialAstralStudy => {
                "AgentSoul 灵境 · 墨曜蝶影\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::AbyssalBiolume => {
                "AgentSoul 灵境 · 深海鲸歌\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::ObsidianPrism => {
                "AgentSoul 灵境 · 玄曜棱镜\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::NeoCeladonEditorial => {
                "AgentSoul 灵境 · 月白青釉\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::SunlitConservatory => {
                "AgentSoul 灵境 · 白昼温室\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::AstrolabeLattice => {
                "AgentSoul 灵境 · 星象仪轨\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::GoldenDuskStudy => {
                "AgentSoul 灵境 · 暖暮书斋\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::GeminiStarcat => {
                "AgentSoul 灵境 · 星语猫娘\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::P3rReload => {
                "AgentSoul 灵境 · P3R Reload\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::HorizonPorcelain => {
                "AgentSoul 灵境 · 视界瓷白\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::HorizonVoid => {
                "AgentSoul 灵境 · 事件视界\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::TideLetterR2 => {
                "AgentSoul 灵境 · 潮汐来信\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::EndfieldIndustrial => {
                "AgentSoul 灵境 · 终末纪元\n（未发现本地立绘 PNG，已启用矢量守护形态）"
            }
            ThemeId::WeaveLinenDay => {
                "AgentSoul 灵境 · 暖亚麻昼织\n（纸墨书房纯静模式，已启用矢量守护形态）"
            }
            ThemeId::WeaveIndigoNight => {
                "AgentSoul 灵境 · 深海靛夜织\n（深夜护眼纯静模式，已启用矢量守护形态）"
            }
        };
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            fallback_title,
            FontId::proportional(12.5),
            tp.text_secondary,
        );
        r
    };

    // 6. 前层互动粒子（仅保留触发时的粒子与螺旋特效，移除常态环绕杂乱漂浮物，保持立绘面部 100% 洁净）
    if helix_active {
        match cur_theme {
            ThemeId::AbyssalBiolume => {
                draw_double_helix_whales(&painter, stage_center, halo_r, anim_t, true);
            }
            _ => {
                draw_double_helix_butterflies(&painter, stage_center, halo_r, anim_t, true);
            }
        }
    }
    draw_stage_particles(&painter, &state.particles);

    // 7. 左侧 44% 七曜旗舰签名仪轨甲板（高信息密度 + 真实遥测 + 可点击交互；窄窗或模态展开时退回精简状态卡）
    let soulrig_summary = soulrig
        .as_deref()
        .filter(|sr| sr.is_render_active())
        .and_then(SoulRigStageController::active_summary);
    let stage_actor_kind = stage_ctrl.as_deref().and_then(|sc| sc.active_kind());
    let mut deck_action: Option<StageDeckAction> = None;
    let mut ui_consumed_click = false;

    if golden_wide && focused_dim.is_none() {
        let (da, deck_clicked) = render_golden_stage_left_deck(
            ui,
            &painter,
            rect,
            cur_theme,
            &tp,
            state,
            soulrig_summary.as_ref(),
            stage_actor_kind,
            telem,
            anim_t,
        );
        if da.is_some() {
            deck_action = da;
        }
        if deck_clicked {
            ui_consumed_click = true;
        }
    } else {
        draw_stage_status_card(
            &painter,
            rect,
            state,
            bank,
            soulrig_summary.as_ref(),
            telem,
            aura,
            focused_dim,
            anim_t,
        );
    }
    draw_speech_bubble(&painter, rect, draw_rect, state, aura);

    // 8. 交互控件区（宽屏下彻底瘦身收敛至左侧 43% 安全区单排紧凑坞，零横切右侧 55% 角色落地裙摆！）
    let mut triggered_action: Option<Live2DAction> = None;

    if render_proactive_cue_bubble(ui, &painter, rect, draw_rect, state, aura, anim_t) {
        ui_consumed_click = true;
    }

    let bar_rect = if golden_wide {
        let dock_left = rect.left() + 28.0;
        let dock_right = (rect.left() + rect.width() * 0.425).min(dock_left + 498.0);
        let dock_w = (dock_right - dock_left).max(300.0);
        let dock_y = rect.bottom() - 48.0;
        let btn_h = 30.0_f32;
        let gap = 6.0_f32;
        let slots = if soulrig.is_some() { 5usize } else { 4usize };
        let each_w = ((dock_w - gap * (slots as f32 - 1.0)) / slots as f32).clamp(62.0, 108.0);
        let mut cursor_x = dock_left;

        let act_toggle_r = Rect::from_min_size(pos2(cursor_x, dock_y), vec2(each_w, btn_h));
        cursor_x += each_w + gap;
        let choreo_r = Rect::from_min_size(pos2(cursor_x, dock_y), vec2(each_w, btn_h));
        cursor_x += each_w + gap;
        let avatar_r = Rect::from_min_size(pos2(cursor_x, dock_y), vec2(each_w, btn_h));
        cursor_x += each_w + gap;
        let voice_r_opt = if soulrig.is_some() {
            let vr = Rect::from_min_size(pos2(cursor_x, dock_y), vec2(each_w, btn_h));
            cursor_x += each_w + gap;
            Some(vr)
        } else {
            None
        };
        let hotspot_r = Rect::from_min_size(pos2(cursor_x, dock_y), vec2(each_w, btn_h));
        let full_dock_r = Rect::from_min_max(
            pos2(dock_left, dock_y),
            pos2(hotspot_r.right(), dock_y + btn_h),
        );

        // 8a-wide. 紧凑「姿态」切换钮 + 上浮 7 态微面板（全部在左侧安全区，零压盖右侧人物！）
        let (act_clicked, chosen_act) =
            render_compact_action_popover_dock(ui, &painter, rect, act_toggle_r, state, aura);
        if act_clicked {
            ui_consumed_click = true;
        }
        if let Some(act) = chosen_act {
            state.set_action(act);
            if let Some(sc) = stage_ctrl.as_deref_mut() {
                match act {
                    Live2DAction::Happy => {
                        let _ = sc.trigger_motion("happy_cheer");
                    }
                    Live2DAction::Butterfly => {
                        let _ = sc.trigger_motion("butterfly_twirl");
                    }
                    Live2DAction::Think => {
                        let _ = sc.trigger_motion("think_chin");
                    }
                    Live2DAction::Sleepy => {
                        let _ = sc.trigger_motion("sleepy_yawn");
                    }
                    _ => {}
                }
            }
            if let Some(sr) = soulrig.as_deref_mut() {
                sr.set_action(act);
                match act {
                    Live2DAction::Happy => {
                        let _ = sr.play_motion("happy_cheer");
                    }
                    Live2DAction::Butterfly => {
                        let _ = sr.play_motion("butterfly_twirl");
                    }
                    Live2DAction::Think => {
                        let _ = sr.play_motion("think_chin");
                    }
                    Live2DAction::Sleepy => {
                        let _ = sr.play_motion("sleepy_yawn");
                    }
                    Live2DAction::Idle | Live2DAction::Focus | Live2DAction::Alert => {
                        sr.stop_gesture_motion();
                    }
                }
            }
            if act == Live2DAction::Butterfly {
                if cur_theme == ThemeId::DeepSeekWhale {
                    state.spawn_whale_leap(stage_center, 3);
                    state.spawn_bubble_burst(stage_center, 12);
                } else {
                    state.spawn_butterfly_burst(stage_center, 10);
                }
            } else if act == Live2DAction::Happy {
                state.spawn_pat_particles(pos2(stage_center.x, stage_center.y - 68.0));
            }
            triggered_action = Some(act);
        }

        // 8b-wide. 「剧情连招」
        let (choreo_clicked, choreo_action) = render_choreography_dock(
            ui,
            &painter,
            rect,
            choreo_r,
            stage_center,
            state,
            soulrig.as_deref_mut(),
            anim_t,
        );
        if choreo_clicked {
            state.action_popover_open = false;
            ui_consumed_click = true;
        }
        if let Some(act) = choreo_action {
            if let Some(sr) = soulrig.as_deref_mut() {
                sr.set_action(act);
            }
            triggered_action = Some(act);
        }

        // 8c-wide. 「切换形象」
        if render_avatar_picker_dock(
            ui,
            &painter,
            rect,
            avatar_r,
            stage_center,
            state,
            soulrig.as_deref_mut(),
            anim_t,
        ) {
            state.action_popover_open = false;
            ui_consumed_click = true;
        }

        // 8d-wide. 「试声对口型」
        if let (Some(sr), Some(vr)) = (soulrig.as_deref_mut(), voice_r_opt) {
            if render_voice_test_dock(ui, &painter, rect, vr, state, sr, anim_t) {
                ui_consumed_click = true;
            }
            if sr.is_render_active()
                && render_hand_gesture_capsule_bar(ui, &painter, rect, vr, state, sr)
            {
                ui_consumed_click = true;
            }
        }

        // 8e-wide. 「热点指引」同排收敛至左侧安全区
        if render_hotspot_toggle_at(ui, &painter, hotspot_r, state, anim_t) {
            ui_consumed_click = true;
        }

        full_dock_r
    } else {
        // 窄屏/伴随态：维持紧凑适配布局
        let (bar_rect, bar_action, bar_clicked) =
            render_bottom_action_bar(ui, &painter, rect, stage_center.x, state, aura);
        if let Some(act) = bar_action {
            state.set_action(act);
            if let Some(sc) = stage_ctrl.as_deref_mut() {
                match act {
                    Live2DAction::Happy => {
                        let _ = sc.trigger_motion("happy_cheer");
                    }
                    Live2DAction::Butterfly => {
                        let _ = sc.trigger_motion("butterfly_twirl");
                    }
                    Live2DAction::Think => {
                        let _ = sc.trigger_motion("think_chin");
                    }
                    Live2DAction::Sleepy => {
                        let _ = sc.trigger_motion("sleepy_yawn");
                    }
                    _ => {}
                }
            }
            if let Some(sr) = soulrig.as_deref_mut() {
                sr.set_action(act);
            }
            triggered_action = Some(act);
        }
        if bar_clicked {
            ui_consumed_click = true;
        }

        let dock_layout = compute_stage_dock_button_layout(rect, state.focus_shift);
        let (choreo_clicked, choreo_action) = render_choreography_dock(
            ui,
            &painter,
            rect,
            dock_layout.choreo_rect,
            stage_center,
            state,
            soulrig.as_deref_mut(),
            anim_t,
        );
        if choreo_clicked {
            ui_consumed_click = true;
        }
        if let Some(act) = choreo_action {
            if let Some(sr) = soulrig.as_deref_mut() {
                sr.set_action(act);
            }
            triggered_action = Some(act);
        }
        if render_avatar_picker_dock(
            ui,
            &painter,
            rect,
            dock_layout.avatar_rect,
            stage_center,
            state,
            soulrig.as_deref_mut(),
            anim_t,
        ) {
            ui_consumed_click = true;
        }
        if let Some(sr) = soulrig.as_deref_mut() {
            if render_voice_test_dock(
                ui,
                &painter,
                rect,
                dock_layout.voice_rect,
                state,
                sr,
                anim_t,
            ) {
                ui_consumed_click = true;
            }
        }
        if render_hotspot_toggle(ui, &painter, rect, bar_rect, state, anim_t) {
            ui_consumed_click = true;
        }
        bar_rect
    };

    // 9. 立绘/骨骼活体交互热点点击响应（优先走 SurfCore #6 SkinInteractionManifest 数据驱动，回退传统热点）
    if !ui_consumed_click && response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            if draw_rect.contains(pos) {
                let nx = (pos.x - draw_rect.left()) / draw_rect.width().max(1.0);
                let ny = (pos.y - draw_rect.top()) / draw_rect.height().max(1.0);
                let manifest_outcome = soulrig
                    .as_deref_mut()
                    .filter(|sr| sr.is_render_active())
                    .and_then(|sr| sr.interact_manifest_at(nx, ny));
                let stage_hit_outcome = if manifest_outcome.is_none() {
                    stage_ctrl
                        .as_deref_mut()
                        .and_then(|sc| sc.hit_test_and_interact(nx, ny))
                } else {
                    None
                };

                if let Some(outcome) = manifest_outcome {
                    match outcome.region_id.as_str() {
                        "hairpin_butterfly" => {
                            state.butterfly_count += 1;
                            state.butterfly_storm_until = state.elapsed + 4.8;
                            state.double_helix_until = state.elapsed + 4.8;
                            state.spawn_butterfly_burst(pos, 16);
                        }
                        "head_pat" | "cheek_poke" => {
                            state.pat_count += 1;
                            state.blush_alpha = 1.0;
                            state.spawn_pat_particles(pos);
                        }
                        _ => {
                            state.spawn_stardust(pos, 12);
                        }
                    }
                    state.bounce_vel += 0.9;
                    state.speak(outcome.whisper, 3.6);
                } else if let Some(hit) = stage_hit_outcome {
                    state.pat_count += 1;
                    state.bounce_vel += 0.75;
                    if matches!(hit.region_id.as_str(), "head_pat" | "cheek_poke") {
                        state.blush_alpha = 1.0;
                        state.spawn_pat_particles(pos);
                    } else if cur_theme == ThemeId::AbyssalBiolume {
                        state.spawn_bubble_burst(pos, 10);
                    } else {
                        state.spawn_stardust(pos, 10);
                    }
                    if let Some(w) = hit.whisper {
                        state.speak(w, 3.4);
                    }
                } else if let Some(zone) = Live2DState::hit_test_hotspot(nx, ny) {
                    let prev_act = state.action;
                    state.trigger_hotspot(zone, pos);
                    if let Some(sr) = soulrig.as_deref_mut() {
                        sr.trigger_hotspot(zone);
                        sr.set_action(state.action);
                    }
                    if state.action != prev_act {
                        triggered_action = Some(state.action);
                    }
                }
            } else if cur_theme == ThemeId::DeepSeekWhale {
                state.spawn_bubble_burst(pos, 10);
                state.spawn_whale_leap(pos, 1);
            } else {
                state.spawn_butterfly_burst(pos, 7);
            }
        }
    }

    // 10. 鼠标悬停热点微提示浮标（优先展示 SkinInteractionManifest 区域标签）
    if !ui_consumed_click {
        if let Some(p) = ptr {
            if draw_rect.contains(p) && !bar_rect.contains(p) {
                let nx = (p.x - draw_rect.left()) / draw_rect.width().max(1.0);
                let ny = (p.y - draw_rect.top()) / draw_rect.height().max(1.0);
                let manifest_hint: Option<(String, Color32)> = soulrig
                    .as_deref()
                    .filter(|sr| sr.is_render_active())
                    .and_then(|sr| sr.interaction_manifest().hit_test(nx, ny))
                    .map(|reg| {
                        let col = match reg.id.as_str() {
                            "hairpin_butterfly" => tp.accent_primary,
                            "head_pat" => tp.accent_highlight,
                            "cheek_poke" => crate::theme::active_palette().seal_red,
                            _ => tp.accent_secondary,
                        };
                        (format!("{} · 点击触发 3D 互动", reg.label), col)
                    });

                let hint: Option<(String, Color32)> = manifest_hint.or_else(|| {
                    Live2DState::hit_test_hotspot(nx, ny).and_then(|zone| match (cur_theme, zone) {
                        (ThemeId::AbyssalBiolume, HotspotZone::HeadPat) => {
                            Some(("点击摸头 · 弹起呆毛冒泡泡".to_string(), tp.accent_primary))
                        }
                        (ThemeId::AbyssalBiolume, HotspotZone::HairpinButterfly) => {
                            Some(("点击鲸鳍发饰 · 跃出小蓝鲸群".to_string(), tp.accent_warm))
                        }
                        (_, HotspotZone::HeadPat) => {
                            Some(("点击摸头 · 触发害羞星尘".to_string(), tp.accent_highlight))
                        }
                        (_, HotspotZone::HairpinButterfly) => Some((
                            "点击晶蝶发饰 · 唤醒双螺旋晶蝶".to_string(),
                            tp.accent_primary,
                        )),
                        (_, HotspotZone::Body) => None,
                    })
                });

                if let Some((txt, col)) = hint {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    let tip_w = 216.0;
                    let tip_x = (p.x + 14.0).min(rect.right() - tip_w - 12.0);
                    let tip_y = (p.y - 24.0).max(rect.top() + 12.0);
                    let tip_rect = Rect::from_min_size(pos2(tip_x, tip_y), vec2(tip_w, 26.0));
                    draw_aurora_glass_pill(&painter, tip_rect, col, 228);
                    painter.text(
                        tip_rect.center(),
                        Align2::CENTER_CENTER,
                        txt,
                        FontId::proportional(11.0),
                        col,
                    );
                }
            }
        }
    }

    // SoulRig v4 节能帧率调度：严格响应低功耗模式与 MotionMode（Off 绝不 60fps 空烧 GPU）与窗口失焦降频
    if crate::theme::is_low_power_lite_mode() {
        return (triggered_action, deck_action);
    }
    let motion_mode = crate::theme::active_motion_mode();
    let speaking_now = state.streaming_speaking
        || soulrig
            .as_deref()
            .is_some_and(SoulRigStageController::is_voice_playing);
    let stage_needs_60fps = stage_ctrl
        .as_deref()
        .is_some_and(|sc| sc.needs_continuous_60fps());
    let has_active_fx = speaking_now
        || stage_needs_60fps
        || !state.particles.is_empty()
        || state.choreo.is_some()
        || state.action_blend < 0.99
        || state.theme_transition < 0.99
        || state.blink_phase > 0.0
        || state.blink_double_gap > 0.0
        || state.blink_val > 0.01
        || state.blush_alpha > 0.01
        || state.mouth_val > 0.01
        || state.pat_tilt.abs() > 0.01
        || state.bounce.abs() > 0.01;
    if speaking_now
        || stage_needs_60fps
        || (motion_mode != crate::theme::MotionMode::Off && has_active_fx)
    {
        ui.ctx()
            .request_repaint_after(crate::frame_scheduler::MEDIUM_FRAME_PERIOD);
    }
    (triggered_action, deck_action)
}

#[inline]
fn live2d_conserved_under_alpha(over_t: f32) -> f32 {
    let t = over_t.clamp(0.0, 1.0);
    if t >= 0.9999 {
        return 0.0;
    }
    ((1.0 - t) / (1.0 - 0.96 * t).max(1e-4)).clamp(0.0, 1.0)
}

// ── 36 切片双世界解剖学网格形变引擎 ────────────────────────────────────────────

const MESH_SLICES: usize = 36;

struct DeformGrid {
    /// 共 `(MESH_SLICES + 1)` 行，每行 3 列（左、中、右）屏幕坐标
    rows: Vec<[Pos2; 3]>,
    base_rect: Rect,
}

impl DeformGrid {
    fn sample_center_offset(&self, v_norm: f32) -> Vec2 {
        let idx = ((v_norm.clamp(0.0, 1.0) * MESH_SLICES as f32).round() as usize).min(MESH_SLICES);
        let p = self.rows[idx][1];
        let base = pos2(
            self.base_rect.center().x,
            self.base_rect.top() + self.base_rect.height() * (idx as f32 / MESH_SLICES as f32),
        );
        p - base
    }
}

fn head_shift_opt(grid: &DeformGrid) -> Vec2 {
    grid.sample_center_offset(0.16)
}

fn build_36_slice_deform_grid(r: Rect, state: &Live2DState, elapsed: f32) -> DeformGrid {
    let w = r.width();
    let h = r.height();
    let cx = r.center().x;
    let mut rows = Vec::with_capacity(MESH_SLICES + 1);

    let yaw = state.head_yaw.pos;
    let pitch = state.head_pitch.pos;
    let roll = state.head_roll.pos;
    let sway = state.body_sway.pos;
    let breath = state.breath_depth.pos;
    let hair = state.hair_lag.pos;
    let skirt = state.skirt_lag.pos;
    let tail = state.tail_sway.pos;
    let ahoge = state.ahoge_bounce.pos;
    let bounce = state.bounce;
    let is_whale = state.active_theme == ThemeId::DeepSeekWhale;

    for i in 0..=MESH_SLICES {
        let v = i as f32 / MESH_SLICES as f32;
        let base_y = r.top() + v * h;

        // 解剖学区段权重曲线（精准区分 Theme A 长卷发+不对称长黑裙 vs Theme B 顶部呆毛+右下鲸尾）
        let head_w = smoothstep(0.40, 0.06, v);
        let face_w = if is_whale {
            gaussian(v, 0.215, 0.095)
        } else {
            gaussian(v, 0.155, 0.095)
        };
        let chest_w = gaussian(v, 0.40, 0.135);
        let upper_w = smoothstep(0.95, 0.16, v);
        let hair_w = if is_whale {
            gaussian(v, 0.24, 0.12) * 0.50 + gaussian(v, 0.48, 0.14) * 0.72
        } else {
            // Theme A 温柔长卷发二级垂坠（覆盖双肩至腰侧长卷瀑布）
            gaussian(v, 0.14, 0.11) * 0.55 + gaussian(v, 0.46, 0.19) * 0.98
        };
        let skirt_w = if is_whale {
            gaussian(v, 0.68, 0.14) * 0.72
        } else {
            // Theme A 底部不对称黑裙丝滑柔摆
            smoothstep(0.48, 0.98, v)
        };

        // 顶部呆毛弹性回弹（仅 Theme B 生效于 v ∈ [0.00, 0.12]）
        let ahoge_w = if is_whale {
            smoothstep(0.12, 0.0, v)
        } else {
            0.0
        };
        let ahoge_dx = ahoge * 9.5 * ahoge_w + (elapsed * 3.8).sin() * 2.4 * ahoge_w;
        let ahoge_dy = -ahoge.abs() * 3.8 * ahoge_w;

        // 水平柔变偏移
        let neck_lever = -(v - 0.34) * h * (roll * 0.058) * smoothstep(0.48, 0.10, v);
        let hair_cascade = if !is_whale {
            (elapsed * 1.85 - v * 5.2).sin() * 2.4 * hair_w
        } else {
            0.0
        };
        let breeze = (elapsed * 2.15 - v * 4.4).sin() * if is_whale { 1.6 } else { 2.6 } * skirt_w;
        let dx = sway * 9.5 * upper_w
            + neck_lever
            + yaw * 6.5 * head_w
            + hair * if is_whale { 6.2 } else { 8.2 } * hair_w
            + skirt * if is_whale { 8.5 } else { 13.0 } * skirt_w
            + hair_cascade
            + breeze
            + ahoge_dx;

        // 垂直呼吸与弹跳偏移
        let dy = -breath * 4.2 * smoothstep(0.76, 0.18, v) + pitch * 4.2 * head_w
            - bounce * 10.5 * smoothstep(1.0, 0.12, v)
            + ahoge_dy;

        // 胸腔呼吸微扩 & 裙摆微风轻展
        let half_w = (w * 0.5)
            * (1.0 + breath * 0.015 * chest_w - bounce * 0.011 * chest_w
                + (elapsed * 1.7 + v * 3.1).sin() * if is_whale { 0.008 } else { 0.010 } * skirt_w);

        // 头部侧倾带来的左右轻微高低差
        let roll_dy = half_w * (roll * 0.052) * smoothstep(0.44, 0.08, v);

        // 2.5D 中轴微转向（让眼鼻随视线真正有立体微转感而非整张纸片平移）
        let mid_dx =
            (yaw * 4.8 * face_w + sway * 2.0 * chest_w).clamp(-half_w * 0.38, half_w * 0.38);
        let mid_dy = pitch * 3.4 * face_w;

        // Theme B 底部右侧鲸尾专属二次谐波灵动摇曳（只驱动右半侧鲸尾区域，不扭曲小腿！）
        let (tail_right_dx, tail_right_dy) = if is_whale {
            let tail_w = gaussian(v, 0.78, 0.13) * smoothstep(0.56, 0.70, v);
            let primary = (elapsed * 2.45 - v * 3.2).sin();
            let harmonic2 = (elapsed * 4.90 - v * 6.0 + 0.85).sin() * 0.44;
            let wag = (primary + harmonic2 + tail * 0.95) * tail_w;
            let max_dx = (half_w * 0.22).max(6.0);
            let r_dx = (wag * 11.5).clamp(-max_dx, max_dx);
            let r_dy = ((elapsed * 2.45 + 0.6).cos() * 4.6 + harmonic2 * 2.4) * tail_w;
            (r_dx, r_dy)
        } else {
            (0.0, 0.0)
        };

        let left_p = pos2(cx + dx - half_w, base_y + dy - roll_dy);
        let mid_p = pos2(cx + dx + mid_dx, base_y + dy + mid_dy);
        let right_x = (cx + dx + half_w + tail_right_dx).max(mid_p.x + 8.0);
        let right_p = pos2(right_x, base_y + dy + roll_dy + tail_right_dy);

        rows.push([left_p, mid_p, right_p]);
    }

    DeformGrid { rows, base_rect: r }
}

fn live2d_mesh_indices() -> &'static [u32] {
    static INDICES: OnceLock<Vec<u32>> = OnceLock::new();
    INDICES.get_or_init(|| {
        let mut indices = Vec::with_capacity(MESH_SLICES * 12);
        for i in 0..MESH_SLICES {
            let r0 = (i * 3) as u32;
            let r1 = ((i + 1) * 3) as u32;
            indices.extend_from_slice(&[
                r0,
                r0 + 1,
                r1 + 1,
                r0,
                r1 + 1,
                r1,
                r0 + 1,
                r0 + 2,
                r1 + 2,
                r0 + 1,
                r1 + 2,
                r1 + 1,
            ]);
        }
        indices
    })
}

fn draw_deformed_grid_texture(
    painter: &Painter,
    tex_id: TextureId,
    grid: &DeformGrid,
    alpha: u8,
    scratch: &mut Vec<Arc<Mesh>>,
    scratch_slot: &mut usize,
) {
    if alpha == 0 {
        return;
    }
    let col = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
    let slot = *scratch_slot;
    *scratch_slot += 1;
    if scratch.len() <= slot {
        scratch.resize_with(slot + 1, || Arc::new(Mesh::with_texture(tex_id)));
    }
    let mesh = Arc::make_mut(&mut scratch[slot]);
    mesh.texture_id = tex_id;
    mesh.vertices.clear();
    mesh.indices.clear();
    mesh.vertices.reserve((MESH_SLICES + 1) * 3);
    mesh.indices.reserve(MESH_SLICES * 12);

    for (i, row) in grid.rows.iter().enumerate() {
        let v = i as f32 / MESH_SLICES as f32;
        mesh.vertices.push(Vertex {
            pos: row[0],
            uv: pos2(0.0, v),
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: row[1],
            uv: pos2(0.5, v),
            color: col,
        });
        mesh.vertices.push(Vertex {
            pos: row[2],
            uv: pos2(1.0, v),
            color: col,
        });
    }

    mesh.indices.extend_from_slice(live2d_mesh_indices());

    painter.add(Shape::mesh(Arc::clone(&scratch[slot])));
}

// ── 体积背光、斜向月辉极光体积光束、浮升星萤、3D 月辉星盘法阵、双螺旋晶蝶阵 ─────────

/// 3 道极柔和（alpha 10~22）斜向月辉极光体积光束（位于星云图与立绘之间，随时间与光谱色缓慢摇曳呼吸）。
#[allow(dead_code)]
fn draw_volumetric_aurora_beams(
    painter: &Painter,
    rect: Rect,
    stage_center: Pos2,
    t: f32,
    aura: Color32,
) {
    let tp = crate::theme::active_palette();
    let moon_white = tp.specular_rim;
    let specs: [(f32, f32, f32, f32, f32, Color32); 3] = [
        (
            -0.18,
            0.26,
            0.095,
            0.34,
            19.0,
            lerp_color(moon_white, aura, 0.55),
        ),
        (
            -0.02,
            0.31,
            0.125,
            -0.27,
            16.0,
            lerp_color(aura, crate::theme::active_palette().semantic_info, 0.45),
        ),
        (
            0.13,
            0.23,
            0.085,
            0.22,
            13.0,
            lerp_color(aura, crate::theme::active_palette().accent_secondary, 0.52),
        ),
    ];

    let w = rect.width().max(320.0);
    let y0 = rect.top() - 18.0;
    let y1 = rect.bottom() - 48.0;
    let span_y = (y1 - y0).max(120.0);
    let rows = 5usize;

    for (idx, (x_off_frac, slant, half_w_frac, speed, peak_alpha, col)) in
        specs.into_iter().enumerate()
    {
        let fi = idx as f32;
        let sway = (t * speed + fi * 1.9).sin() * (w * 0.024);
        let breathe = 0.72 + 0.28 * ((t * (0.55 + fi * 0.16) + fi * 1.3).sin() * 0.5 + 0.5);
        let alpha_peak = (peak_alpha * breathe).clamp(10.0, 22.0);

        let top_x = stage_center.x + x_off_frac * w + sway;
        let base_hw = (w * half_w_frac).clamp(44.0, 175.0);

        // 5 行 × 3 列（左羽化透明 / 中轴体积光峰值 / 右羽化透明）平滑体积光柱 Mesh
        let mut mesh = Mesh::default();
        mesh.vertices.reserve((rows + 1) * 3);
        for r in 0..=rows {
            let v = r as f32 / rows as f32;
            let py = y0 + v * span_y;
            let cx = top_x + v * span_y * slant + (t * 0.45 + v * 2.1 + fi).sin() * 6.0;
            let hw = base_hw * (0.68 + v * 0.72);
            // 纵向软包络：顶部淡入 -> 中上段最柔亮 -> 底部自然消散
            let v_env = smoothstep(0.0, 0.24, v) * (1.0 - smoothstep(0.58, 1.0, v));
            let row_a = (alpha_peak * v_env).round().clamp(0.0, 22.0) as u8;
            let c_mid = with_alpha(col, row_a);
            let c_edge = Color32::TRANSPARENT;

            mesh.vertices.push(Vertex {
                pos: pos2(cx - hw, py),
                uv: WHITE_UV,
                color: c_edge,
            });
            mesh.vertices.push(Vertex {
                pos: pos2(cx, py),
                uv: WHITE_UV,
                color: c_mid,
            });
            mesh.vertices.push(Vertex {
                pos: pos2(cx + hw, py),
                uv: WHITE_UV,
                color: c_edge,
            });
        }
        for r in 0..rows {
            let r0 = (r * 3) as u32;
            let r1 = ((r + 1) * 3) as u32;
            mesh.add_triangle(r0, r0 + 1, r1 + 1);
            mesh.add_triangle(r0, r1 + 1, r1);
            mesh.add_triangle(r0 + 1, r0 + 2, r1 + 2);
            mesh.add_triangle(r0 + 1, r1 + 2, r1 + 1);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// 24 颗自下而上缓慢浮升的微光星萤光粒（营造灵境梦幻立体景深）。
#[allow(dead_code)]
fn draw_rising_starfireflies(
    painter: &Painter,
    rect: Rect,
    stage_center: Pos2,
    t: f32,
    aura: Color32,
) {
    let spread_x = (rect.width() * 0.46).clamp(180.0, 560.0);
    let rise_h = (rect.height() - 96.0).max(180.0);
    let start_y = rect.bottom() - 62.0;

    for i in 0..24 {
        let fi = i as f32;
        let speed = 0.036 + (i % 6) as f32 * 0.0085;
        let phase_u = (fi * 0.618_034 + t * speed).fract();
        let lane = ((fi * 0.754_877_6).fract() * 2.0 - 1.0) * spread_x;
        let sway =
            (t * (0.75 + (i % 5) as f32 * 0.18) + fi * 1.9).sin() * (14.0 + (i % 4) as f32 * 6.0);
        let px = (stage_center.x + lane + sway).clamp(rect.left() + 18.0, rect.right() - 18.0);
        let py = start_y - phase_u * rise_h;

        let life_env = (phase_u * PI).sin().powf(0.85);
        let shimmer =
            0.52 + 0.48 * ((t * (2.2 + (i % 5) as f32 * 0.45) + fi * 2.3).sin() * 0.5 + 0.5);
        let intensity = life_env * shimmer;
        if intensity < 0.04 {
            continue;
        }

        let base_col = match i % 4 {
            0 => lerp_color(aura, crate::theme::active_palette().specular_rim, 0.35),
            1 => crate::theme::active_palette().semantic_info,
            2 => crate::theme::active_palette().semantic_ok,
            _ => crate::theme::active_palette().accent_secondary,
        };
        let core_r = 1.25 + (i % 3) as f32 * 0.55;
        let halo_r = core_r * 3.8;
        let halo_a = (intensity * 46.0) as u8;
        let mid_a = (intensity * 135.0) as u8;
        let core_a = (intensity * 220.0) as u8;

        let p = pos2(px, py);
        // 亮萤附带柔和向上飘逸微光尾
        if i % 4 == 0 {
            let tail_p = pos2(px - sway * 0.06, py + 11.0 + core_r * 3.0);
            painter.line_segment([p, tail_p], mk_stroke(1.0, with_alpha(base_col, halo_a)));
        }
        painter.circle_filled(p, halo_r, with_alpha(base_col, halo_a));
        painter.circle_filled(p, core_r * 1.65, with_alpha(base_col, mid_a));
        painter.circle_filled(
            p,
            core_r,
            Color32::from_rgba_unmultiplied(244, 250, 255, core_a),
        );
    }
}

#[allow(dead_code)]
fn draw_volumetric_lunar_backdrop(
    painter: &Painter,
    c: Pos2,
    foot_c: Pos2,
    radius: f32,
    t: f32,
    aura: Color32,
    pulse_rings: &[StagePulseRing],
) {
    let tp = crate::theme::active_palette();
    let moon_white = tp.specular_rim;
    let deep_violet = tp.accent_secondary;

    // 1. 20 层连续平滑指数衰减体积极光背光（彻底告别生硬同心圈）
    let layers = 20;
    for i in (0..layers).rev() {
        let f = i as f32 / (layers - 1) as f32;
        let r = radius * (0.28 + f * 1.18);
        let falloff = (1.0 - f).powf(2.4);
        let col = if f < 0.30 {
            lerp_color(moon_white, aura, f / 0.30)
        } else {
            lerp_color(aura, deep_violet, (f - 0.30) / 0.70)
        };
        let a = (falloff * 18.0).clamp(1.0, 22.0) as u8;
        painter.circle_filled(c, r, with_alpha(col, a));
    }

    // 2. 背后星盘精细弧线双环
    let r_out = radius * 0.95;
    let r_in = radius * 0.79;
    painter.circle_stroke(c, r_out, mk_stroke(1.0, with_alpha(aura, 52)));
    for seg in 0..12 {
        let a0 = t * 0.16 + seg as f32 * (TAU / 12.0);
        draw_arc_polyline(
            painter,
            c,
            r_in,
            a0,
            a0 + 0.30,
            8,
            mk_stroke(
                1.1,
                with_alpha(crate::theme::active_palette().accent_secondary, 68),
            ),
        );
    }
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU + t * 0.22;
        let p = pos2(c.x + a.cos() * r_out, c.y + a.sin() * r_out);
        draw_vector_four_star(painter, p, 4.4, with_alpha(aura, 185));
    }

    // 3. 切层/切动作扩散能量脉冲环
    for ring in pulse_rings {
        let p = (ring.age / ring.max_age).clamp(0.0, 1.0);
        let rr = radius * (0.35 + p * 0.95);
        let a = ((1.0 - p).powf(2.0) * 110.0) as u8;
        painter.circle_stroke(
            c,
            rr,
            mk_stroke(1.8 * (1.0 - p * 0.5), with_alpha(ring.color, a)),
        );
    }

    // 4. 立体月辉星盘法阵（柔和边缘辉光 + 双层逆向刻线 + 内接星纹 + 透视深度星轨节点）
    let disk_rx = radius * 0.90;
    let disk_ry = disk_rx * 0.245;

    // 4a. 8 层平滑边缘体积辉光底晕
    for k in (0..8).rev() {
        let kt = k as f32 / 7.0;
        let rx = disk_rx * (0.36 + kt * 0.78);
        let ry = disk_ry * (0.36 + kt * 0.78);
        let col = if kt < 0.45 {
            lerp_color(moon_white, aura, kt / 0.45)
        } else {
            lerp_color(
                aura,
                crate::theme::active_palette().accent_secondary,
                (kt - 0.45) / 0.55,
            )
        };
        let a = ((1.0 - kt).powf(2.1) * 26.0) as u8;
        if a > 0 {
            draw_ellipse_filled_approx(painter, foot_c, rx, ry, with_alpha(col, a));
        }
    }

    // 外缘柔光扩散圈（双层宽细叠合，形成边缘辉光）
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 1.04,
        disk_ry * 1.04,
        mk_stroke(4.8, with_alpha(aura, 24)),
        64,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx,
        disk_ry,
        mk_stroke(1.3, with_alpha(lerp_color(aura, moon_white, 0.25), 145)),
        64,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.87,
        disk_ry * 0.87,
        mk_stroke(0.85, with_alpha(aura, 74)),
        56,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.68,
        disk_ry * 0.68,
        mk_stroke(
            1.0,
            with_alpha(crate::theme::active_palette().accent_secondary, 108),
        ),
        48,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.44,
        disk_ry * 0.44,
        mk_stroke(0.8, with_alpha(aura, 64)),
        36,
    );

    // 4b. 内接慢旋双三角透视星盘法纹（极淡几何线，高级不抢镜）
    let hex_rot = t * 0.14;
    for tri in 0..2 {
        let mut pts = Vec::with_capacity(4);
        let base = hex_rot + tri as f32 * (PI / 3.0);
        for v in 0..=3 {
            let a = base + (v % 3) as f32 * (TAU / 3.0);
            pts.push(pos2(
                foot_c.x + a.cos() * disk_rx * 0.68,
                foot_c.y + a.sin() * disk_ry * 0.68,
            ));
        }
        let col = if tri == 0 {
            with_alpha(aura, 48)
        } else {
            with_alpha(crate::theme::active_palette().accent_secondary, 44)
        };
        painter.add(Shape::line(pts, mk_stroke(0.85, col)));
    }

    // 4c. 外层顺时针 36 道精密刻度 + 12 道长刻度
    let cw = t * 0.24;
    for i in 0..36 {
        let a = (i as f32 / 36.0) * TAU + cw;
        let major = i % 3 == 0;
        let depth_vis = 0.58 + 0.42 * (a.sin() * 0.5 + 0.5);
        let inner_k = if major { 0.86 } else { 0.92 };
        let p0 = pos2(
            foot_c.x + a.cos() * disk_rx * inner_k,
            foot_c.y + a.sin() * disk_ry * inner_k,
        );
        let p1 = pos2(
            foot_c.x + a.cos() * disk_rx * 1.00,
            foot_c.y + a.sin() * disk_ry * 1.00,
        );
        let col = if major {
            with_alpha(
                lerp_color(aura, moon_white, 0.35),
                (145.0 * depth_vis) as u8,
            )
        } else {
            with_alpha(aura, (72.0 * depth_vis) as u8)
        };
        painter.line_segment([p0, p1], mk_stroke(if major { 1.1 } else { 0.75 }, col));
    }

    // 4d. 中层逆时针旋转星轨弧段（12 段精细虚弧）+ 逆向内圈短刻度
    let ccw = -t * 0.34;
    for i in 0..12 {
        let a0 = (i as f32 / 12.0) * TAU + ccw;
        let a1 = a0 + 0.29;
        let mut arc = Vec::with_capacity(7);
        for s in 0..=6 {
            let th = a0 + (a1 - a0) * (s as f32 / 6.0);
            arc.push(pos2(
                foot_c.x + th.cos() * disk_rx * 0.78,
                foot_c.y + th.sin() * disk_ry * 0.78,
            ));
        }
        let col = if i % 2 == 0 {
            with_alpha(crate::theme::active_palette().accent_secondary, 128)
        } else {
            with_alpha(aura, 112)
        };
        painter.add(Shape::line(arc, mk_stroke(1.15, col)));

        // 内核 12 道逆向微刻度
        let p0 = pos2(
            foot_c.x + a0.cos() * disk_rx * 0.44,
            foot_c.y + a0.sin() * disk_ry * 0.44,
        );
        let p1 = pos2(
            foot_c.x + a0.cos() * disk_rx * 0.54,
            foot_c.y + a0.sin() * disk_ry * 0.54,
        );
        painter.line_segment([p0, p1], mk_stroke(0.85, with_alpha(moon_white, 78)));
    }

    // 4e. 细密星轨发光节点（外环 6 颗顺行 + 中环 4 颗逆行，随 3D 透视深度调节亮度与尺寸）
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU + cw * 1.15;
        let persp = 0.72 + 0.44 * (a.sin() * 0.5 + 0.5);
        let p = pos2(
            foot_c.x + a.cos() * disk_rx * 1.00,
            foot_c.y + a.sin() * disk_ry * 1.00,
        );
        painter.circle_filled(p, 6.2 * persp, with_alpha(aura, (54.0 * persp) as u8));
        draw_vector_four_star(
            painter,
            p,
            3.8 * persp,
            with_alpha(moon_white, (215.0 * persp).min(245.0) as u8),
        );
    }
    for i in 0..4 {
        let a = (i as f32 / 4.0) * TAU + ccw * 1.45 + 0.4;
        let persp = 0.70 + 0.45 * (a.sin() * 0.5 + 0.5);
        let p = pos2(
            foot_c.x + a.cos() * disk_rx * 0.68,
            foot_c.y + a.sin() * disk_ry * 0.68,
        );
        painter.circle_filled(
            p,
            5.2 * persp,
            with_alpha(
                crate::theme::active_palette().accent_secondary,
                (66.0 * persp) as u8,
            ),
        );
        painter.circle_filled(
            p,
            2.0 * persp,
            with_alpha(moon_white, (220.0 * persp).min(245.0) as u8),
        );
    }
}

/// Theme A 专属：呼应 `bg-yanqing-sanctum.jpg` 左下角暖黄台灯的柔和呼吸琥珀光韵与微尘。
#[allow(dead_code)]
fn draw_sanctum_warm_lamp_glow(painter: &Painter, rect: Rect, t: f32) {
    let lamp = pos2(
        rect.left() + rect.width() * 0.055,
        rect.bottom() - rect.height() * 0.30,
    );
    let breathe = 0.84 + 0.16 * (t * 1.15).sin();
    let tp = crate::theme::active_palette();
    let warm_core = tp.accent_highlight;
    let warm_amber = tp.accent_warm;
    let base_r = (rect.width().min(rect.height()) * 0.28).clamp(110.0, 260.0);

    for k in (0..7).rev() {
        let f = k as f32 / 6.0;
        let r = base_r * (0.24 + f * 0.92);
        let a = ((1.0 - f).powf(2.2) * 20.0 * breathe).round() as u8;
        if a > 0 {
            let col = lerp_color(warm_core, warm_amber, f);
            painter.circle_filled(lamp, r, with_alpha(col, a));
        }
    }

    // 台灯上方几粒轻柔上升的暖金书房尘埃
    for i in 0..8 {
        let fi = i as f32;
        let u = (fi * 0.37 + t * (0.045 + (i % 3) as f32 * 0.012)).fract();
        let dx = ((fi * 0.71).fract() - 0.3) * base_r * 0.95 + (t * 0.9 + fi).sin() * 10.0;
        let dy = -u * base_r * 0.85;
        let env = (u * PI).sin();
        let a = (env * 120.0 * breathe) as u8;
        if a > 4 {
            let p = pos2(lamp.x + dx, lamp.y + dy);
            painter.circle_filled(p, 3.2, with_alpha(warm_amber, a / 4));
            painter.circle_filled(p, 1.3, with_alpha(warm_core, a));
        }
    }
}

/// Theme B 专属：4 道斜向深海钴蓝 / 海沫青丁达尔体积光束（呼应深海午夜极光水殿）。
fn draw_abyss_tyndall_beams(painter: &Painter, rect: Rect, t: f32, aura: Color32) {
    let tp = crate::theme::active_palette();
    let cobalt = tp.accent_secondary;
    let seafoam = tp.accent_primary;
    let aqua = tp.accent_highlight;
    let gold_mist = tp.accent_warm;

    let specs: [(f32, f32, f32, f32, f32, Color32); 4] = [
        (
            0.24,
            -0.34,
            0.085,
            0.30,
            22.0,
            lerp_color(cobalt, seafoam, 0.45),
        ),
        (
            0.45,
            -0.31,
            0.110,
            -0.24,
            24.0,
            lerp_color(seafoam, aqua, 0.38),
        ),
        (
            0.67,
            -0.29,
            0.092,
            0.21,
            20.0,
            lerp_color(cobalt, aura, 0.35),
        ),
        (
            0.84,
            -0.26,
            0.070,
            -0.19,
            15.0,
            lerp_color(seafoam, gold_mist, 0.22),
        ),
    ];

    let w = rect.width().max(320.0);
    let y0 = rect.top() - 14.0;
    let y1 = rect.bottom() - 36.0;
    let span_y = (y1 - y0).max(120.0);
    let rows = 5usize;

    for (idx, (x_frac, slant, hw_frac, speed, peak_alpha, col)) in specs.into_iter().enumerate() {
        let fi = idx as f32;
        let sway = (t * speed + fi * 1.65).sin() * (w * 0.022);
        let shimmer = 0.74 + 0.26 * ((t * (0.68 + fi * 0.15) + fi * 1.4).sin() * 0.5 + 0.5);
        let alpha_peak = (peak_alpha * shimmer).clamp(8.0, 26.0);
        let top_x = rect.left() + w * x_frac + sway;
        let base_hw = (w * hw_frac).clamp(40.0, 162.0);

        let mut mesh = Mesh::default();
        mesh.vertices.reserve((rows + 1) * 3);
        for r in 0..=rows {
            let v = r as f32 / rows as f32;
            let py = y0 + v * span_y;
            let cx = top_x + v * span_y * slant + (t * 0.55 + v * 2.4 + fi).sin() * 7.0;
            let hw = base_hw * (0.60 + v * 0.82);
            let v_env = smoothstep(0.0, 0.18, v) * (1.0 - smoothstep(0.55, 1.0, v));
            let row_a = (alpha_peak * v_env).round().clamp(0.0, 26.0) as u8;
            let c_mid = with_alpha(col, row_a);
            mesh.vertices.push(Vertex {
                pos: pos2(cx - hw, py),
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
            mesh.vertices.push(Vertex {
                pos: pos2(cx, py),
                uv: WHITE_UV,
                color: c_mid,
            });
            mesh.vertices.push(Vertex {
                pos: pos2(cx + hw, py),
                uv: WHITE_UV,
                color: Color32::TRANSPARENT,
            });
        }
        for r in 0..rows {
            let r0 = (r * 3) as u32;
            let r1 = ((r + 1) * 3) as u32;
            mesh.add_triangle(r0, r0 + 1, r1 + 1);
            mesh.add_triangle(r0, r1 + 1, r1);
            mesh.add_triangle(r0 + 1, r0 + 2, r1 + 2);
            mesh.add_triangle(r0 + 1, r1 + 2, r1 + 1);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// Theme B 专属：26 颗自下而上轻盈上浮的晶莹气泡群（带左上月白高光泡壁）。
fn draw_rising_abyss_bubbles(painter: &Painter, rect: Rect, t: f32) {
    let rise_h = (rect.height() - 48.0).max(180.0);
    let start_y = rect.bottom() - 24.0;
    let usable_w = (rect.width() - 56.0).max(200.0);

    for i in 0..26 {
        let fi = i as f32;
        let speed = 0.032 + (i % 7) as f32 * 0.0082;
        let phase_u = (fi * 0.618_034 + t * speed).fract();
        let lane = (fi * 0.754_877_6).fract();
        // 左右两侧分布偏密，中央适度稀疏不遮脸
        let x_base = rect.left() + 28.0 + lane * usable_w;
        let wobble =
            (t * (1.1 + (i % 5) as f32 * 0.24) + fi * 2.1).sin() * (8.0 + (i % 4) as f32 * 4.5);
        let px = (x_base + wobble).clamp(rect.left() + 18.0, rect.right() - 18.0);
        let py = start_y - phase_u * rise_h;

        let env = (phase_u * PI).sin().powf(0.75);
        let alpha = (env * if i % 5 == 0 { 195.0 } else { 145.0 }).round() as u8;
        if alpha < 8 {
            continue;
        }
        let radius = 3.2 + (i % 5) as f32 * 2.25;
        let col = match i % 3 {
            0 => Color32::from_rgb(0x38, 0xBD, 0xF8),
            1 => Color32::from_rgb(0x60, 0xA5, 0xFA),
            _ => Color32::from_rgb(0x93, 0xC5, 0xFD),
        };
        draw_crystal_bubble(painter, pos2(px, py), radius, col, alpha);
    }
}

/// Theme B 专属：深海体积背光 + 底部鎏金海浪潮汐环法阵（钴蓝/海沫青/鎏金贝壳纹 + 水波扩散圈）。
#[allow(dead_code)]
fn draw_volumetric_tidal_backdrop(
    painter: &Painter,
    c: Pos2,
    foot_c: Pos2,
    radius: f32,
    t: f32,
    aura: Color32,
    pulse_rings: &[StagePulseRing],
) {
    let pearl_white = Color32::from_rgb(0xF0, 0xF6, 0xFF);
    let cobalt = Color32::from_rgb(0x3B, 0x82, 0xF6);
    let seafoam = Color32::from_rgb(0x38, 0xBD, 0xF8);
    let shell_gold = Color32::from_rgb(0xEA, 0xB3, 0x64);

    // 1. 18 层平滑指数衰减深海极光背光
    let layers = 18;
    for i in (0..layers).rev() {
        let f = i as f32 / (layers - 1) as f32;
        let r = radius * (0.28 + f * 1.15);
        let falloff = (1.0 - f).powf(2.4);
        let col = if f < 0.30 {
            lerp_color(pearl_white, seafoam, f / 0.30)
        } else {
            lerp_color(lerp_color(seafoam, aura, 0.35), cobalt, (f - 0.30) / 0.70)
        };
        let a = (falloff * 18.0).clamp(1.0, 22.0) as u8;
        painter.circle_filled(c, r, with_alpha(col, a));
    }

    // 2. 背后深海鎏金罗盘细弧双环
    let r_out = radius * 0.94;
    let r_in = radius * 0.78;
    painter.circle_stroke(c, r_out, mk_stroke(1.0, with_alpha(seafoam, 50)));
    for seg in 0..12 {
        let a0 = -t * 0.14 + seg as f32 * (TAU / 12.0);
        let col = if seg % 3 == 0 { shell_gold } else { seafoam };
        draw_arc_polyline(
            painter,
            c,
            r_in,
            a0,
            a0 + 0.32,
            8,
            mk_stroke(1.15, with_alpha(col, 76)),
        );
    }
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU + t * 0.18;
        let p = pos2(c.x + a.cos() * r_out, c.y + a.sin() * r_out);
        draw_vector_four_star(painter, p, 4.2, with_alpha(shell_gold, 185));
    }

    // 3. 切层/切动作扩散水波纹脉冲圈
    for ring in pulse_rings {
        let p = (ring.age / ring.max_age).clamp(0.0, 1.0);
        let rr = radius * (0.35 + p * 0.95);
        let a = ((1.0 - p).powf(2.0) * 116.0) as u8;
        painter.circle_stroke(
            c,
            rr,
            mk_stroke(1.8 * (1.0 - p * 0.45), with_alpha(ring.color, a)),
        );
    }

    // 4. 脚下鎏金海浪潮汐环法阵（柔和椭圆底晕 + 鎏金波浪外圈 + 扇贝刻线 + 水波扩散涟漪）
    let disk_rx = radius * 0.92;
    let disk_ry = disk_rx * 0.245;

    for k in (0..8).rev() {
        let kt = k as f32 / 7.0;
        let rx = disk_rx * (0.36 + kt * 0.78);
        let ry = disk_ry * (0.36 + kt * 0.78);
        let col = if kt < 0.40 {
            lerp_color(pearl_white, seafoam, kt / 0.40)
        } else {
            lerp_color(cobalt, shell_gold, ((kt - 0.40) / 0.60) * 0.42)
        };
        let a = ((1.0 - kt).powf(2.1) * 26.0) as u8;
        if a > 0 {
            draw_ellipse_filled_approx(painter, foot_c, rx, ry, with_alpha(col, a));
        }
    }

    // 周期性扩散水波椭圆涟漪
    for w in 0..2 {
        let ph = (t * 0.28 + w as f32 * 0.5).fract();
        let wrx = disk_rx * (0.58 + ph * 0.65);
        let wry = disk_ry * (0.58 + ph * 0.65);
        let wa = ((1.0 - ph).powf(2.0) * 84.0) as u8;
        if wa > 2 {
            draw_ellipse_stroke(
                painter,
                foot_c,
                wrx,
                wry,
                mk_stroke(1.1, with_alpha(seafoam, wa)),
                48,
            );
        }
    }

    // 鎏金海浪正弦波动主环（64 段连贯起伏浪纹）
    let wave_segs = 72usize;
    let mut wave_pts = Vec::with_capacity(wave_segs + 1);
    for i in 0..=wave_segs {
        let a = (i as f32 / wave_segs as f32) * TAU;
        let wave_amp = 1.0 + 0.032 * (a * 12.0 - t * 2.2).sin();
        wave_pts.push(pos2(
            foot_c.x + a.cos() * disk_rx * wave_amp,
            foot_c.y + a.sin() * disk_ry * wave_amp,
        ));
    }
    painter.add(Shape::line(
        wave_pts.clone(),
        mk_stroke(4.2, with_alpha(shell_gold, 34)),
    ));
    painter.add(Shape::line(
        wave_pts,
        mk_stroke(1.45, with_alpha(shell_gold, 178)),
    ));

    // 内层海沫潮汐双椭圆 + 贝壳放射刻度
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.84,
        disk_ry * 0.84,
        mk_stroke(1.0, with_alpha(seafoam, 128)),
        56,
    );
    draw_ellipse_stroke(
        painter,
        foot_c,
        disk_rx * 0.62,
        disk_ry * 0.62,
        mk_stroke(1.05, with_alpha(cobalt, 118)),
        48,
    );

    let cw = t * 0.22;
    for i in 0..24 {
        let a = (i as f32 / 24.0) * TAU + cw;
        let is_shell = i % 3 == 0;
        let depth_vis = 0.58 + 0.42 * (a.sin() * 0.5 + 0.5);
        let in_k = if is_shell { 0.72 } else { 0.84 };
        let p0 = pos2(
            foot_c.x + a.cos() * disk_rx * in_k,
            foot_c.y + a.sin() * disk_ry * in_k,
        );
        let p1 = pos2(
            foot_c.x + a.cos() * disk_rx * 0.96,
            foot_c.y + a.sin() * disk_ry * 0.96,
        );
        let col = if is_shell {
            with_alpha(shell_gold, (165.0 * depth_vis) as u8)
        } else {
            with_alpha(seafoam, (86.0 * depth_vis) as u8)
        };
        painter.line_segment([p0, p1], mk_stroke(if is_shell { 1.25 } else { 0.8 }, col));
        if is_shell {
            painter.circle_filled(p1, 2.2, with_alpha(pearl_white, (195.0 * depth_vis) as u8));
        }
    }
}

/// Theme B 专属：双螺旋海潮气泡流带 + 沿轨跃动的矢量小蓝鲸。
fn draw_double_helix_whales(painter: &Painter, center: Pos2, halo_r: f32, t: f32, front: bool) {
    let height = halo_r * 1.90;
    let base_y = center.y + halo_r * 0.92;
    let rad = halo_r * 0.80;
    let cobalt = Color32::from_rgb(0x3B, 0x82, 0xF6);
    let seafoam = Color32::from_rgb(0x38, 0xBD, 0xF8);
    let gold = Color32::from_rgb(0xEA, 0xB3, 0x64);

    for strand in 0..2 {
        let phase_off = strand as f32 * PI;
        let col = if strand == 0 { seafoam } else { cobalt };

        let steps = 36;
        let mut prev: Option<(Pos2, bool)> = None;
        for s in 0..=steps {
            let f = s as f32 / steps as f32;
            let th = f * TAU * 1.65 + t * 2.0 + phase_off;
            let is_front = th.sin() >= 0.0;
            let r_cur = rad * (1.0 - f * 0.24);
            let p = pos2(center.x + th.cos() * r_cur, base_y - f * height);
            if let Some((pp, pf)) = prev {
                if is_front == front && pf == front {
                    let bell = (f * PI).sin();
                    let a = (bell * if front { 118.0 } else { 52.0 }) as u8;
                    painter.line_segment([pp, p], mk_stroke(1.7, with_alpha(col, a)));
                }
            }
            prev = Some((p, is_front));
        }

        for b in 0..5 {
            let f = (t * 0.26 + b as f32 * 0.2 + strand as f32 * 0.1).fract();
            let th = f * TAU * 1.65 + t * 2.0 + phase_off;
            let is_front = th.sin() >= 0.0;
            if is_front != front {
                continue;
            }
            let r_cur = rad * (1.0 - f * 0.24);
            let p = pos2(center.x + th.cos() * r_cur, base_y - f * height);
            let bell = (f * PI).sin();
            let a = (bell * if front { 238.0 } else { 150.0 }) as u8;
            if b % 2 == 0 {
                let facing = if th.sin().abs() < 0.01 {
                    1.0
                } else {
                    -th.sin().signum()
                };
                draw_vector_little_whale(
                    painter,
                    p,
                    if front { 11.0 } else { 8.4 },
                    t * 10.0 + b as f32 * 1.5,
                    facing,
                    if strand == 0 { cobalt } else { seafoam },
                    a,
                );
            } else {
                draw_crystal_bubble(
                    painter,
                    p,
                    if front { 6.2 } else { 4.4 },
                    if b == 1 { gold } else { seafoam },
                    a,
                );
            }
        }
    }
}

/// 蓝紫双螺旋晶蝶阵：两条相位差 π 的立体螺旋升空流带 + 10 只振翅晶蝶。
fn draw_double_helix_butterflies(
    painter: &Painter,
    center: Pos2,
    halo_r: f32,
    t: f32,
    front: bool,
) {
    let height = halo_r * 1.95;
    let base_y = center.y + halo_r * 0.95;
    let rad = halo_r * 0.78;

    for strand in 0..2 {
        let phase_off = strand as f32 * PI;
        let col = if strand == 0 {
            crate::theme::active_palette().semantic_info
        } else {
            crate::theme::active_palette().accent_secondary
        };

        // 螺旋柔光细丝（按 z 深度筛选前后半段）
        let steps = 36;
        let mut prev: Option<(Pos2, bool)> = None;
        for s in 0..=steps {
            let f = s as f32 / steps as f32;
            let th = f * TAU * 1.75 + t * 2.2 + phase_off;
            let z = th.sin();
            let is_front = z >= 0.0;
            let r_cur = rad * (1.0 - f * 0.28);
            let p = pos2(center.x + th.cos() * r_cur, base_y - f * height);
            if let Some((pp, pf)) = prev {
                if is_front == front && pf == front {
                    let bell = (f * PI).sin();
                    let a = (bell * if front { 115.0 } else { 52.0 }) as u8;
                    painter.line_segment([pp, p], mk_stroke(1.6, with_alpha(col, a)));
                }
            }
            prev = Some((p, is_front));
        }

        // 每条螺旋 5 只沿轨迹攀升的晶蝶
        for b in 0..5 {
            let f = (t * 0.28 + b as f32 * 0.2 + strand as f32 * 0.1).fract();
            let th = f * TAU * 1.75 + t * 2.2 + phase_off;
            let is_front = th.sin() >= 0.0;
            if is_front != front {
                continue;
            }
            let r_cur = rad * (1.0 - f * 0.28);
            let p = pos2(center.x + th.cos() * r_cur, base_y - f * height);
            let bell = (f * PI).sin();
            let a = (bell * if front { 240.0 } else { 145.0 }) as u8;
            draw_butterfly(
                painter,
                p,
                if front { 7.8 } else { 5.8 },
                t * 14.0 + b as f32 * 1.7,
                col,
                a,
            );
        }
    }
}

fn draw_hotspot_guides(painter: &Painter, r: Rect, t: f32, head_shift: Vec2, theme: ThemeId) {
    let pulse = 0.55 + 0.45 * (t * 3.5).sin().abs();
    let (head_col, pin_col, head_lbl, pin_lbl, pin_uv) = match theme {
        ThemeId::AbyssalBiolume => (
            Color32::from_rgb(0x38, 0xBD, 0xF8),
            Color32::from_rgb(0xEA, 0xB3, 0x64),
            "呆毛摸头区",
            "鲸鳍耳饰",
            (0.32_f32, 0.20_f32),
        ),
        _ => (
            theme.palette().accent_highlight,
            theme.palette().accent_primary,
            "摸头区",
            "晶蝶发饰",
            (0.60_f32, 0.12_f32),
        ),
    };

    // 摸头热点指示圈
    let head_c = pos2(r.left() + r.width() * 0.50, r.top() + r.height() * 0.11) + head_shift;
    let hr = (r.width() * 0.11).clamp(24.0, 46.0);
    for seg in 0..8 {
        let a0 = t * 0.8 + seg as f32 * (TAU / 8.0);
        draw_arc_polyline(
            painter,
            head_c,
            hr,
            a0,
            a0 + 0.42,
            6,
            mk_stroke(1.4, with_alpha(head_col, (pulse * 195.0) as u8)),
        );
    }
    painter.text(
        head_c + vec2(0.0, -hr - 8.0),
        Align2::CENTER_BOTTOM,
        head_lbl,
        FontId::proportional(11.0),
        head_col,
    );

    // 发饰热点指示圈
    let pin_c = pos2(
        r.left() + r.width() * pin_uv.0,
        r.top() + r.height() * pin_uv.1,
    ) + head_shift;
    let pr = (r.width() * 0.08).clamp(18.0, 32.0);
    for seg in 0..6 {
        let a0 = -t * 1.1 + seg as f32 * (TAU / 6.0);
        draw_arc_polyline(
            painter,
            pin_c,
            pr,
            a0,
            a0 + 0.58,
            6,
            mk_stroke(1.4, with_alpha(pin_col, (pulse * 210.0) as u8)),
        );
    }
    let (label_pos, align) = if pin_uv.0 > 0.5 {
        (pin_c + vec2(pr + 6.0, 0.0), Align2::LEFT_CENTER)
    } else {
        (pin_c + vec2(-pr - 6.0, 0.0), Align2::RIGHT_CENTER)
    };
    painter.text(
        label_pos,
        align,
        pin_lbl,
        FontId::proportional(11.0),
        pin_col,
    );
}

// ── 高定暗玻璃舞台 HUD 与交互控件（双世界自适应、零默认灰白按钮、零豆腐块） ──────────

/// 宽屏 45:55 黄金舞台左侧 44% 七曜旗舰签名仪轨甲板（高信息密度 + 真实遥测 + 真实可点击卡片，占满 60%–68% 黄金高度）。
#[allow(clippy::too_many_arguments)]
fn render_golden_stage_left_deck(
    ui: &mut Ui,
    painter: &Painter,
    stage_rect: Rect,
    theme: ThemeId,
    tp: &crate::theme::ThemePalette,
    state: &Live2DState,
    soulrig_info: Option<&SoulRigActiveSummary>,
    stage_actor_kind: Option<crate::stage::ActorKind>,
    telem: &StageTelemetryContext<'_>,
    elapsed: f32,
) -> (Option<StageDeckAction>, bool) {
    let ctx = ui.ctx().clone();
    let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
    let deck_left = stage_rect.left() + 28.0;
    let deck_right = (stage_rect.left() + stage_rect.width() * 0.425).min(deck_left + 498.0);
    let deck_w = (deck_right - deck_left).max(296.0);
    let ribbon_rect =
        Rect::from_min_size(pos2(deck_left, stage_rect.top() + 44.0), vec2(deck_w, 22.0));
    draw_stage_telemetry_ribbon(painter, ribbon_rect, tp, telem, elapsed);

    let top_y = stage_rect.top() + 72.0;
    let bottom_limit = (stage_rect.bottom() - 62.0).max(top_y + 292.0);
    let deck_h = (bottom_limit - top_y).clamp(312.0, 552.0);

    let mut action: Option<StageDeckAction> = None;
    let mut consumed = false;

    let bold_fam = bold_family_for(&ctx);
    let serif_fam = serif_family_for(&ctx);
    let health_pct: u32 = if !telem.core_online {
        0
    } else if let Some(st) = telem.status {
        let total = st.layers.len().max(1);
        let ok_cnt = st
            .layers
            .values()
            .filter(|l| l.level.as_deref().unwrap_or("ok") == "ok")
            .count();
        ((ok_cnt as f32 / total as f32) * 100.0)
            .round()
            .clamp(10.0, 100.0) as u32
    } else {
        100
    };
    let lat_txt = match (telem.core_online, telem.latency_ms) {
        (true, Some(ms)) => format!("{ms}ms"),
        (true, None) => "在线".to_string(),
        (false, _) => "离线".to_string(),
    };
    let model_name = telem
        .health
        .and_then(|h| h.model.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("路由待采样");
    let engine_short = if let Some(info) = soulrig_info {
        format!("SoulRig · {:.0}fps", info.fps_ema.clamp(1.0, 240.0))
    } else if let Some(kind) = stage_actor_kind {
        format!("{} · GL3.3", kind.label_zh())
    } else {
        "物理立绘 · 60fps".to_string()
    };
    let note_text = telem
        .latest_note_preview
        .filter(|s| !s.trim().is_empty())
        .or_else(|| telem.hmm_top_title.filter(|s| !s.trim().is_empty()))
        .or_else(|| telem.active_session_title.filter(|s| !s.trim().is_empty()))
        .unwrap_or("今日墨录尚静，轻点即可开启新的一页对话与记忆检索。");

    match theme {
        // ── 01 · 玄曜棱镜：可点击尖顶六边形 CORE PRISM + 45° 折线连向 3 张战术模块卡 ──
        ThemeId::ObsidianPrism => {
            let hex_r = (deck_w * 0.125).clamp(42.0, 58.0);
            let cards_x = deck_left + hex_r * 2.0 + 30.0;
            let card_w = (deck_right - cards_x).max(200.0);
            let card_h = ((deck_h - 86.0) / 3.0).clamp(84.0, 114.0);
            let gap_y = 14.0_f32;
            let c1 = Rect::from_min_size(pos2(cards_x, top_y + 10.0), vec2(card_w, card_h));
            let c2 = Rect::from_min_size(pos2(cards_x, c1.bottom() + gap_y), vec2(card_w, card_h));
            let c3 = Rect::from_min_size(pos2(cards_x, c2.bottom() + gap_y), vec2(card_w, card_h));
            let hex_center = pos2(deck_left + hex_r + 4.0, c2.center().y);

            let targets = [
                pos2(c1.left(), c1.center().y),
                pos2(c2.left(), c2.center().y),
                pos2(c3.left(), c3.center().y),
            ];
            let hex_hit = Rect::from_center_size(hex_center, vec2(hex_r * 2.15, hex_r * 2.15));
            let hex_resp = ui.interact(
                hex_hit,
                ui.id().with("stage_deck_01_core_prism"),
                Sense::click(),
            );
            if hex_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let hex_hov = crate::ui_motion::animate_bool(
                &ctx,
                hex_resp.id.with("hov"),
                hex_resp.hovered(),
                0.14,
            );

            crate::soul_gfx::stage_widgets::paint_prism_hex_core_and_connectors(
                painter,
                hex_center,
                hex_r + hex_hov * 2.5,
                &targets,
                tp.accent_primary,
                tp.accent_secondary,
                elapsed,
            );
            // 外围悬停霓虹六边微环
            if hex_hov > 0.04 {
                let outer = regular_hex_pts(hex_center, hex_r + 6.0, true);
                let mut ring = outer.clone();
                if let Some(&first) = outer.first() {
                    ring.push(first);
                }
                painter.add(Shape::line(
                    ring,
                    mk_stroke(1.4, with_alpha(tp.accent_primary, (180.0 * hex_hov) as u8)),
                ));
            }
            painter.text(
                pos2(hex_center.x, hex_center.y + hex_r + 12.0),
                Align2::CENTER_TOP,
                "CORE PRISM",
                FontId::new(11.5, bold_fam.clone()),
                tp.text_primary,
            );
            painter.text(
                pos2(hex_center.x, hex_center.y + hex_r + 28.0),
                Align2::CENTER_TOP,
                if telem.core_online {
                    format!("{health_pct}% · {lat_txt}")
                } else {
                    "OFFLINE".to_string()
                },
                FontId::monospace(11.0),
                if telem.core_online {
                    tp.semantic_ok
                } else {
                    tp.semantic_err
                },
            );
            if hex_resp
                .on_hover_text("点击打开 L2 双光轨内核诊断总览")
                .clicked()
            {
                action = Some(StageDeckAction::OpenKernelDiag);
                consumed = true;
            }

            let mod_cards = [
                (
                    "mod_01",
                    c1,
                    tp.accent_primary,
                    "MOD-01 // ECHO MEMORY",
                    format!("{} 条记忆索引", telem.memory_entries),
                    format!(
                        "{} · 点击进入记忆图谱",
                        if telem.kernel_ready
                            || telem
                                .health
                                .and_then(|h| h.kernel.as_ref())
                                .is_some_and(|k| k.ready)
                        {
                            let rows = telem.kernel_rows.max(
                                telem
                                    .health
                                    .and_then(|h| h.kernel.as_ref())
                                    .and_then(|k| k.rows)
                                    .unwrap_or(0),
                            );
                            if rows > 0 {
                                format!("Kernel 就绪 ({rows}行)")
                            } else {
                                "Kernel FTS5 就绪".to_string()
                            }
                        } else {
                            "等待索引同步".to_string()
                        }
                    ),
                    StageDeckAction::GoTab(StageDeckTabTarget::Echo),
                ),
                (
                    "mod_02",
                    c2,
                    tp.accent_warm,
                    "MOD-02 // SWARM OPS",
                    format!(
                        "{} 个活跃协作轨",
                        telem.active_swarms.max(telem.session_count)
                    ),
                    format!("在轨会话 {} · 多智能体指挥台", telem.session_count),
                    StageDeckAction::GoTab(StageDeckTabTarget::Team),
                ),
                (
                    "mod_03",
                    c3,
                    tp.accent_secondary,
                    "MOD-03 // LIVE CHAT",
                    truncate_l2d_label(model_name, 22),
                    format!("{engine_short} · 点击直达对话台"),
                    StageDeckAction::GoTab(StageDeckTabTarget::Chat),
                ),
            ];

            for (salt, rect_c, bar_col, eyebrow, headline, sub, click_act) in mod_cards {
                let resp = ui.interact(
                    rect_c,
                    ui.id().with(("stage_deck_01", salt)),
                    Sense::click(),
                );
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let hov =
                    crate::ui_motion::animate_bool(&ctx, resp.id.with("hov"), resp.hovered(), 0.14);
                let card_mouse = if resp.hovered() { mouse_pos } else { None };
                let mut style = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                    tp,
                    None,
                    None,
                    Some(bar_col),
                    Some(bar_col),
                    true,
                    card_mouse,
                );
                style.left_bar_width = 4.0;
                if hov > 0.05 {
                    style.border_color = with_alpha(bar_col, (175.0 + 70.0 * hov) as u8);
                }
                crate::soul_gfx::paint_sdf_surface(painter, rect_c, &style);

                painter.text(
                    rect_c.left_top() + vec2(15.0, 11.0),
                    Align2::LEFT_TOP,
                    eyebrow,
                    FontId::monospace(11.0),
                    bar_col,
                );
                painter.text(
                    rect_c.left_top() + vec2(15.0, 31.0),
                    Align2::LEFT_TOP,
                    headline,
                    FontId::new(15.0, bold_fam.clone()),
                    tp.text_primary,
                );
                painter.text(
                    rect_c.left_top() + vec2(15.0, rect_c.height() - 25.0),
                    Align2::LEFT_TOP,
                    truncate_l2d_label(&sub, 28),
                    FontId::proportional(11.5),
                    tp.text_secondary,
                );
                // 右侧精密尖锐 `>` 箭头
                paint_chevron_right_vec(
                    painter,
                    pos2(rect_c.right() - 18.0, rect_c.center().y),
                    5.0,
                    lerp_color(tp.text_muted, bar_col, 0.35 + 0.65 * hov),
                );
                if resp.clicked() {
                    action = Some(click_act);
                    consumed = true;
                }
            }

            // 底部战术摘要条（可点击打开内核诊断）
            let strip_r =
                Rect::from_min_size(pos2(deck_left, c3.bottom() + 14.0), vec2(deck_w, 36.0));
            if strip_r.bottom() <= bottom_limit {
                let sresp = ui.interact(
                    strip_r,
                    ui.id().with("stage_deck_01_diag_strip"),
                    Sense::click(),
                );
                if sresp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                    tp,
                    None,
                    None,
                    Some(tp.accent_primary),
                    None,
                    false,
                    if sresp.hovered() { mouse_pos } else { None },
                );
                crate::soul_gfx::paint_sdf_surface(painter, strip_r, &st);
                let wm_str = telem
                    .watermark_pct
                    .map(|p| format!("CTX {p:.0}%"))
                    .unwrap_or_else(|| "CTX --".to_string());
                painter.text(
                    pos2(strip_r.left() + 14.0, strip_r.center().y),
                    Align2::LEFT_CENTER,
                    format!("SYS // {lat_txt}  |  {wm_str}  |  {engine_short}"),
                    FontId::monospace(11.0),
                    tp.text_secondary,
                );
                painter.text(
                    pos2(strip_r.right() - 14.0, strip_r.center().y),
                    Align2::RIGHT_CENTER,
                    "DIAGNOSTICS >",
                    FontId::monospace(11.0),
                    tp.accent_primary,
                );
                if sresp.clicked() {
                    action = Some(StageDeckAction::OpenKernelDiag);
                    consumed = true;
                }
            }
        }

        // ── 02 · 星穹液璃：顶部 3 枚真液璃 KPI 卡 + Astral Study 主陪伴卡（双进度条 + 进入对话） ──
        ThemeId::SpatialAstralStudy => {
            let kpi_gap = 10.0_f32;
            let kpi_w = (deck_w - kpi_gap * 2.0) / 3.0;
            let kpi_h = 92.0_f32;
            let kpi_specs = [
                (
                    "health",
                    "HEALTH",
                    "健康度",
                    if telem.core_online {
                        format!("{health_pct}%")
                    } else {
                        "离线".to_string()
                    },
                    tp.accent_primary,
                    StageDeckAction::OpenKernelDiag,
                ),
                (
                    "latency",
                    "LATENCY",
                    "往返延迟",
                    lat_txt.clone(),
                    tp.accent_highlight,
                    StageDeckAction::OpenKernelDiag,
                ),
                (
                    "memory",
                    "MEMORY",
                    "记忆轨",
                    telem.memory_entries.to_string(),
                    tp.accent_secondary,
                    StageDeckAction::GoTab(StageDeckTabTarget::Echo),
                ),
            ];
            for (idx, (salt, en, zh, val, col, click_act)) in kpi_specs.into_iter().enumerate() {
                let kr = Rect::from_min_size(
                    pos2(deck_left + idx as f32 * (kpi_w + kpi_gap), top_y + 8.0),
                    vec2(kpi_w, kpi_h),
                );
                let resp = ui.interact(
                    kr,
                    ui.id().with(("stage_deck_02_kpi", salt)),
                    Sense::click(),
                );
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let mut st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                    tp,
                    None,
                    None,
                    Some(col),
                    None,
                    true,
                    if resp.hovered() { mouse_pos } else { None },
                );
                st.refraction_strength = st.refraction_strength.max(0.46);
                crate::soul_gfx::paint_sdf_surface(painter, kr, &st);

                painter.text(
                    kr.left_top() + vec2(12.0, 12.0),
                    Align2::LEFT_TOP,
                    en,
                    FontId::monospace(11.0),
                    col,
                );
                painter.text(
                    kr.left_top() + vec2(12.0, 34.0),
                    Align2::LEFT_TOP,
                    val,
                    FontId::new(21.0, bold_fam.clone()),
                    tp.text_primary,
                );
                painter.text(
                    kr.left_bottom() + vec2(12.0, -12.0),
                    Align2::LEFT_BOTTOM,
                    zh,
                    FontId::proportional(11.0),
                    tp.text_muted,
                );
                if resp.clicked() {
                    action = Some(click_act);
                    consumed = true;
                }
            }

            // 下方宽大 Astral Study 主陪伴卡
            let main_y = top_y + 8.0 + kpi_h + 14.0;
            let main_h = (bottom_limit - main_y).clamp(218.0, 290.0);
            let main_r = Rect::from_min_size(pos2(deck_left, main_y), vec2(deck_w, main_h));
            let mut main_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_primary),
                None,
                true,
                mouse_pos.filter(|m| main_r.expand(48.0).contains(*m)),
            );
            main_st.refraction_strength = main_st.refraction_strength.max(0.48);
            crate::soul_gfx::paint_sdf_surface(painter, main_r, &main_st);

            // 顶行：星标 + Session + Online 徽章
            draw_vector_four_star(
                painter,
                main_r.left_top() + vec2(22.0, 22.0),
                6.0,
                tp.accent_highlight,
            );
            painter.text(
                main_r.left_top() + vec2(34.0, 22.0),
                Align2::LEFT_CENTER,
                "Session · 星穹书房",
                FontId::proportional(12.0),
                tp.text_secondary,
            );
            let online_col = if telem.core_online {
                tp.semantic_ok
            } else {
                tp.semantic_err
            };
            let badge_r = Rect::from_min_size(
                pos2(main_r.right() - 78.0, main_r.top() + 12.0),
                vec2(64.0, 20.0),
            );
            painter.rect_filled(badge_r, CornerRadius::same(10), with_alpha(online_col, 30));
            painter.rect_stroke(
                badge_r,
                CornerRadius::same(10),
                mk_stroke(0.9, with_alpha(online_col, 140)),
                StrokeKind::Inside,
            );
            painter.circle_filled(
                pos2(badge_r.left() + 10.0, badge_r.center().y),
                3.0,
                online_col,
            );
            painter.text(
                pos2(badge_r.left() + 18.0, badge_r.center().y),
                Align2::LEFT_CENTER,
                if telem.core_online {
                    "Online"
                } else {
                    "Offline"
                },
                FontId::monospace(11.0),
                online_col,
            );

            painter.text(
                main_r.left_top() + vec2(18.0, 48.0),
                Align2::LEFT_TOP,
                "Astral Study Mode",
                FontId::new(19.0, bold_fam.clone()),
                tp.text_primary,
            );
            let sess_line = telem
                .active_session_title
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!("活跃会话：{} · {}", truncate_l2d_label(s, 18), model_name))
                .unwrap_or_else(|| format!("在轨会话 {} 轨 · {}", telem.session_count, model_name));
            painter.text(
                main_r.left_top() + vec2(18.0, 76.0),
                Align2::LEFT_TOP,
                truncate_l2d_label(&sess_line, 36),
                FontId::proportional(12.0),
                tp.text_secondary,
            );

            // 两条真实渐进进度条：前缀缓存效率 & 上下文留余
            let bar_x = main_r.left() + 18.0;
            let bar_w = main_r.width() - 36.0;
            let cache_ratio = telem.cache_hit_pct.map(|v| (v / 100.0).clamp(0.0, 1.0));
            let cache_label = telem
                .cache_hit_pct
                .map(|v| format!("{v:.0}%"))
                .unwrap_or_else(|| "待采样".to_string());
            paint_astral_progress_row(
                painter,
                pos2(bar_x, main_r.top() + 112.0),
                bar_w,
                "前缀缓存效率",
                &cache_label,
                cache_ratio.unwrap_or(0.0),
                tp.accent_primary,
                tp.accent_secondary,
                tp,
            );

            let rem_pct = telem.watermark_pct.map(|w| (100.0 - w).clamp(0.0, 100.0));
            let rem_label = rem_pct
                .map(|v| format!("{v:.0}%"))
                .unwrap_or_else(|| "待采样".to_string());
            paint_astral_progress_row(
                painter,
                pos2(bar_x, main_r.top() + 150.0),
                bar_w,
                "上下文留余",
                &rem_label,
                rem_pct.map(|v| v / 100.0).unwrap_or(0.0),
                tp.accent_highlight,
                tp.accent_primary,
                tp,
            );

            // 底部行动按钮：「进入对话」 + 「翻阅记忆」
            let cta_y = main_r.bottom() - 46.0;
            let chat_btn_r =
                Rect::from_min_size(pos2(bar_x, cta_y), vec2((bar_w - 10.0) * 0.62, 32.0));
            let mem_btn_r = Rect::from_min_size(
                pos2(chat_btn_r.right() + 10.0, cta_y),
                vec2((bar_w - 10.0) * 0.38, 32.0),
            );
            if paint_deck_button(
                ui,
                painter,
                chat_btn_r,
                "stage_deck_02_go_chat",
                "进入对话工作台",
                crate::ui_kit::ControlRole::PrimaryCta,
                tp.accent_primary,
                tp,
                bold_fam.clone(),
            ) {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Chat));
                consumed = true;
            }
            if paint_deck_button(
                ui,
                painter,
                mem_btn_r,
                "stage_deck_02_go_echo",
                "记忆星图",
                crate::ui_kit::ControlRole::Standard,
                tp.accent_secondary,
                tp,
                bold_fam.clone(),
            ) {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }
        }

        // ── 03 · 天青宋韵：Agent Profile 宣纸乌丝栏名帖（朱砂印）+ 近期手记 + 极简快捷入口 ──
        ThemeId::NeoCeladonEditorial => {
            let prof_h = 132.0_f32;
            let prof_r = Rect::from_min_size(pos2(deck_left, top_y + 8.0), vec2(deck_w, prof_h));
            let prof_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_primary),
                None,
                false,
                None,
            );
            crate::soul_gfx::paint_sdf_surface(painter, prof_r, &prof_st);
            // 右上东方朱砂篆印
            crate::soul_gfx::stage_widgets::paint_cinnabar_seal_stamp(
                painter,
                pos2(prof_r.right() - 24.0, prof_r.top() + 26.0),
                22.0,
                tp.decor_seal,
            );
            painter.text(
                prof_r.left_top() + vec2(18.0, 14.0),
                Align2::LEFT_TOP,
                "Agent Profile",
                FontId::new(17.5, serif_fam.clone()),
                tp.text_primary,
            );
            // 0.65px 乌丝栏横线
            painter.line_segment(
                [
                    pos2(prof_r.left() + 18.0, prof_r.top() + 42.0),
                    pos2(prof_r.right() - 48.0, prof_r.top() + 42.0),
                ],
                mk_stroke(0.65, tp.hairline),
            );

            let rows = [
                (
                    "HEALTH",
                    if telem.core_online {
                        format!("{health_pct}%")
                    } else {
                        "离线".to_string()
                    },
                    if telem.core_online {
                        tp.semantic_ok
                    } else {
                        tp.semantic_err
                    },
                ),
                ("LATENCY", lat_txt.clone(), tp.accent_primary),
                (
                    "CHRONICLE",
                    format!("{} 条墨录", telem.memory_entries),
                    tp.text_primary,
                ),
            ];
            for (idx, (k, v, col)) in rows.into_iter().enumerate() {
                let ry = prof_r.top() + 56.0 + idx as f32 * 23.0;
                painter.circle_filled(pos2(prof_r.left() + 22.0, ry), 2.2, tp.accent_primary);
                painter.text(
                    pos2(prof_r.left() + 32.0, ry),
                    Align2::LEFT_CENTER,
                    k,
                    FontId::monospace(11.0),
                    tp.text_muted,
                );
                painter.text(
                    pos2(prof_r.right() - 20.0, ry),
                    Align2::RIGHT_CENTER,
                    v,
                    FontId::new(12.5, bold_fam.clone()),
                    col,
                );
            }

            // 中卡：近期手记 · Chronicle
            let chron_y = prof_r.bottom() + 14.0;
            let chron_h = (bottom_limit - chron_y - 54.0).clamp(132.0, 210.0);
            let chron_r = Rect::from_min_size(pos2(deck_left, chron_y), vec2(deck_w, chron_h));
            let chron_resp = ui.interact(
                chron_r,
                ui.id().with("stage_deck_03_chronicle"),
                Sense::click(),
            );
            if chron_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let chron_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_secondary),
                None,
                false,
                None,
            );
            crate::soul_gfx::paint_sdf_surface(painter, chron_r, &chron_st);
            painter.text(
                chron_r.left_top() + vec2(18.0, 14.0),
                Align2::LEFT_TOP,
                "近期手记 · Chronicle",
                FontId::new(15.0, serif_fam.clone()),
                tp.text_primary,
            );
            painter.line_segment(
                [
                    pos2(chron_r.left() + 18.0, chron_r.top() + 40.0),
                    pos2(chron_r.right() - 18.0, chron_r.top() + 40.0),
                ],
                mk_stroke(0.65, tp.hairline),
            );
            let note_galley = painter.layout(
                truncate_l2d_label(note_text, 88),
                FontId::new(13.0, serif_fam.clone()),
                tp.text_secondary,
                chron_r.width() - 36.0,
            );
            painter.galley(
                chron_r.left_top() + vec2(18.0, 50.0),
                note_galley,
                tp.text_secondary,
            );
            painter.text(
                chron_r.left_bottom() + vec2(18.0, -14.0),
                Align2::LEFT_BOTTOM,
                format!(
                    "{} · 会话 {} 卷",
                    truncate_l2d_label(model_name, 18),
                    telem.session_count
                ),
                FontId::monospace(11.0),
                tp.text_muted,
            );
            if chron_resp.clicked() {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }

            // 底部极简乌丝栏方钮行
            let btn_y = chron_r.bottom() + 12.0;
            let btn_w = (deck_w - 16.0) / 3.0;
            let b1 = Rect::from_min_size(pos2(deck_left, btn_y), vec2(btn_w, 34.0));
            let b2 = Rect::from_min_size(pos2(b1.right() + 8.0, btn_y), vec2(btn_w, 34.0));
            let b3 = Rect::from_min_size(pos2(b2.right() + 8.0, btn_y), vec2(btn_w, 34.0));
            if paint_deck_button(
                ui,
                painter,
                b1,
                "stage_deck_03_chat",
                "入座清谈",
                crate::ui_kit::ControlRole::PrimaryCta,
                tp.accent_primary,
                tp,
                serif_fam.clone(),
            ) {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Chat));
                consumed = true;
            }
            if paint_deck_button(
                ui,
                painter,
                b2,
                "stage_deck_03_echo",
                "翻阅墨卷",
                crate::ui_kit::ControlRole::Standard,
                tp.accent_secondary,
                tp,
                serif_fam.clone(),
            ) {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }
            if paint_deck_button(
                ui,
                painter,
                b3,
                "stage_deck_03_diag",
                "系统脉象",
                crate::ui_kit::ControlRole::Standard,
                tp.accent_warm,
                tp,
                serif_fam.clone(),
            ) {
                action = Some(StageDeckAction::OpenKernelDiag);
                consumed = true;
            }
        }

        // ── 04 · 深海鲸歌：真实 ACOUSTIC SONAR 声呐与 80K 水位标尺 + ECHO SONAR 脉谱 + SWARM POD ──
        ThemeId::AbyssalBiolume => {
            // 上卡：ACOUSTIC SONAR（使用真实 watermark_pct，彻底消灭假正弦波 watermark_demo！）
            let sonar_h = (deck_h * 0.42).clamp(138.0, 178.0);
            let sonar_r = Rect::from_min_size(pos2(deck_left, top_y + 8.0), vec2(deck_w, sonar_h));
            let sonar_resp =
                ui.interact(sonar_r, ui.id().with("stage_deck_04_sonar"), Sense::click());
            if sonar_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let sonar_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_primary),
                Some(tp.accent_primary),
                true,
                if sonar_resp.hovered() {
                    mouse_pos
                } else {
                    None
                },
            );
            crate::soul_gfx::paint_sdf_surface(painter, sonar_r, &sonar_st);
            painter.text(
                sonar_r.left_top() + vec2(16.0, 12.0),
                Align2::LEFT_TOP,
                "ACOUSTIC SONAR // 上下文深度标尺",
                FontId::monospace(11.0),
                tp.accent_primary,
            );
            let wm_ratio = telem
                .watermark_pct
                .map(|p| (p / 100.0).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let wm_text = telem
                .watermark_pct
                .map(|p| format!("{p:.1}%"))
                .unwrap_or_else(|| "待采样".to_string());
            painter.text(
                sonar_r.right_top() + vec2(-16.0, 12.0),
                Align2::RIGHT_TOP,
                format!("DEPTH {wm_text}"),
                FontId::monospace(11.0),
                tp.accent_warm,
            );
            let gauge_r = Rect::from_min_max(
                sonar_r.left_top() + vec2(16.0, 38.0),
                sonar_r.right_bottom() - vec2(16.0, 28.0),
            );
            crate::soul_gfx::stage_widgets::paint_abyssal_sonar_and_depth_gauge(
                painter, gauge_r, wm_ratio, tp, elapsed,
            );
            painter.text(
                sonar_r.left_bottom() + vec2(16.0, -10.0),
                Align2::LEFT_BOTTOM,
                format!("Core {lat_txt} · {engine_short}"),
                FontId::monospace(11.0),
                tp.text_muted,
            );
            if sonar_resp.clicked() {
                action = Some(StageDeckAction::OpenKernelDiag);
                consumed = true;
            }

            // 中卡：ECHO SONAR 脉冲柱阵（点击进 Echo）
            let echo_y = sonar_r.bottom() + 12.0;
            let echo_h = (deck_h * 0.27).clamp(92.0, 118.0);
            let echo_r = Rect::from_min_size(pos2(deck_left, echo_y), vec2(deck_w, echo_h));
            let echo_resp = ui.interact(echo_r, ui.id().with("stage_deck_04_echo"), Sense::click());
            if echo_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let echo_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_secondary),
                Some(tp.accent_secondary),
                false,
                if echo_resp.hovered() { mouse_pos } else { None },
            );
            crate::soul_gfx::paint_sdf_surface(painter, echo_r, &echo_st);
            painter.text(
                echo_r.left_top() + vec2(16.0, 11.0),
                Align2::LEFT_TOP,
                format!(
                    "ECHO SONAR // {} · {} 条记忆",
                    if telem.core_online {
                        "ACTIVE"
                    } else {
                        "STANDBY"
                    },
                    telem.memory_entries
                ),
                FontId::monospace(11.0),
                tp.accent_secondary,
            );
            // 荧光青脉冲柱阵
            let bars_rect = Rect::from_min_max(
                echo_r.left_top() + vec2(16.0, 34.0),
                echo_r.right_bottom() - vec2(16.0, 14.0),
            );
            let bar_cnt = 26usize;
            let bgap = 3.0_f32;
            let bw =
                ((bars_rect.width() - bgap * (bar_cnt as f32 - 1.0)) / bar_cnt as f32).max(2.5);
            let energy = if telem.core_online {
                (0.35 + state.mouth_val * 0.55).clamp(0.25, 1.0)
            } else {
                0.15
            };
            for i in 0..bar_cnt {
                let fi = i as f32;
                let env = ((fi + 0.5) / bar_cnt as f32 * PI).sin();
                let wv = 0.5 + 0.5 * (elapsed * 2.4 + fi * 0.52).sin();
                let bh = (bars_rect.height() * (0.16 + 0.78 * energy * wv * env)).max(4.0);
                let bx = bars_rect.left() + fi * (bw + bgap);
                let br = Rect::from_min_size(pos2(bx, bars_rect.bottom() - bh), vec2(bw, bh));
                let col = lerp_color(tp.accent_secondary, tp.accent_primary, fi / bar_cnt as f32);
                painter.rect_filled(br, CornerRadius::same(1), with_alpha(col, 205));
            }
            if echo_resp.clicked() {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }

            // 下卡：SWARM POD 节点卡（点击进 Team）
            let pod_y = echo_r.bottom() + 12.0;
            let pod_h = (bottom_limit - pod_y).clamp(76.0, 102.0);
            let pod_r = Rect::from_min_size(pos2(deck_left, pod_y), vec2(deck_w, pod_h));
            let pod_resp = ui.interact(pod_r, ui.id().with("stage_deck_04_pod"), Sense::click());
            if pod_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let pod_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_warm),
                Some(tp.accent_warm),
                false,
                if pod_resp.hovered() { mouse_pos } else { None },
            );
            crate::soul_gfx::paint_sdf_surface(painter, pod_r, &pod_st);
            painter.text(
                pod_r.left_top() + vec2(16.0, 11.0),
                Align2::LEFT_TOP,
                format!("SWARM POD // {} NODES", telem.active_swarms.max(1)),
                FontId::monospace(11.0),
                tp.accent_warm,
            );
            painter.text(
                pod_r.left_top() + vec2(16.0, 34.0),
                Align2::LEFT_TOP,
                format!(
                    "在轨会话 {} 轨 · {}",
                    telem.session_count,
                    truncate_l2d_label(model_name, 20)
                ),
                FontId::new(13.5, bold_fam.clone()),
                tp.text_primary,
            );
            paint_chevron_right_vec(
                painter,
                pos2(pod_r.right() - 18.0, pod_r.center().y),
                5.0,
                tp.accent_warm,
            );
            if pod_resp.clicked() {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Team));
                consumed = true;
            }
        }

        // ── 08 · 白昼温室：MORNING FOCUS 精装手账待办打勾卡（双燕尾书签）+ Reading Notes ──
        ThemeId::SunlitConservatory => {
            let focus_h = (deck_h * 0.50).clamp(168.0, 212.0);
            let focus_r = Rect::from_min_size(pos2(deck_left, top_y + 8.0), vec2(deck_w, focus_h));
            let focus_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_primary),
                None,
                false,
                None,
            );
            crate::soul_gfx::paint_sdf_surface(painter, focus_r, &focus_st);
            crate::soul_gfx::stage_widgets::paint_swallowtail_bookmark(
                painter,
                focus_r,
                tp.decor_bookmark_primary,
                Some(tp.decor_bookmark_secondary),
            );
            painter.text(
                focus_r.left_top() + vec2(18.0, 16.0),
                Align2::LEFT_TOP,
                format!("MORNING FOCUS · {health_pct}%"),
                FontId::new(15.5, serif_fam.clone()),
                tp.text_primary,
            );
            painter.line_segment(
                [
                    pos2(focus_r.left() + 18.0, focus_r.top() + 42.0),
                    pos2(focus_r.right() - 56.0, focus_r.top() + 42.0),
                ],
                mk_stroke(0.65, tp.hairline),
            );

            let llm_ok = telem
                .health
                .and_then(|h| h.llm_usable.or(h.llm_ready))
                .unwrap_or(telem.core_online);
            let echo_ok = telem
                .health
                .and_then(|h| h.kernel.as_ref())
                .is_some_and(|k| k.ready)
                || telem.memory_entries > 0;
            let stage_ok = stage_actor_kind.is_some() || soulrig_info.is_some();
            let checklist = [
                (
                    "chk_core",
                    telem.core_online,
                    format!("Core 神经中枢在线 ({lat_txt})"),
                    StageDeckAction::OpenKernelDiag,
                ),
                (
                    "chk_llm",
                    llm_ok,
                    format!("语言模型就绪 · {}", truncate_l2d_label(model_name, 16)),
                    StageDeckAction::GoTab(StageDeckTabTarget::Chat),
                ),
                (
                    "chk_echo",
                    echo_ok,
                    format!("记忆手账索引已同步 ({} 条)", telem.memory_entries),
                    StageDeckAction::GoTab(StageDeckTabTarget::Echo),
                ),
                (
                    "chk_stage",
                    stage_ok,
                    format!("灵境活体舞台运行中 ({engine_short})"),
                    StageDeckAction::OpenKernelDiag,
                ),
            ];
            let row_step = ((focus_r.height() - 56.0) / 4.0).clamp(26.0, 36.0);
            for (idx, (salt, done, label, click_act)) in checklist.into_iter().enumerate() {
                let rr = Rect::from_min_size(
                    pos2(
                        focus_r.left() + 14.0,
                        focus_r.top() + 50.0 + idx as f32 * row_step,
                    ),
                    vec2(focus_r.width() - 28.0, row_step - 2.0),
                );
                let resp = ui.interact(rr, ui.id().with(("stage_deck_08", salt)), Sense::click());
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    painter.rect_filled(
                        rr,
                        CornerRadius::same(4),
                        with_alpha(tp.accent_primary, 18),
                    );
                }
                let cc = pos2(rr.left() + 12.0, rr.center().y);
                let dot_col = if done {
                    tp.accent_primary
                } else {
                    tp.text_muted
                };
                if done {
                    painter.circle_filled(cc, 7.0, with_alpha(dot_col, 220));
                    paint_check_mark_vec(painter, cc, 4.0, tp.surface_0);
                } else {
                    painter.circle_stroke(cc, 6.5, mk_stroke(1.1, dot_col));
                }
                painter.text(
                    pos2(rr.left() + 27.0, rr.center().y),
                    Align2::LEFT_CENTER,
                    truncate_l2d_label(&label, 28),
                    FontId::proportional(12.5),
                    if done { tp.text_primary } else { tp.text_muted },
                );
                if resp.clicked() {
                    action = Some(click_act);
                    consumed = true;
                }
            }

            // 下卡：Reading Notes 暖心摘录手账卡
            let notes_y = focus_r.bottom() + 14.0;
            let notes_h = (bottom_limit - notes_y).clamp(136.0, 210.0);
            let notes_r = Rect::from_min_size(pos2(deck_left, notes_y), vec2(deck_w, notes_h));
            let notes_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_secondary),
                None,
                false,
                None,
            );
            crate::soul_gfx::paint_sdf_surface(painter, notes_r, &notes_st);
            crate::soul_gfx::stage_widgets::paint_swallowtail_bookmark(
                painter,
                notes_r,
                tp.decor_bookmark_secondary,
                None,
            );
            painter.text(
                notes_r.left_top() + vec2(18.0, 14.0),
                Align2::LEFT_TOP,
                "Reading Notes",
                FontId::new(15.5, serif_fam.clone()),
                tp.text_primary,
            );
            let ng = painter.layout(
                truncate_l2d_label(note_text, 84),
                FontId::new(13.0, serif_fam.clone()),
                tp.text_secondary,
                notes_r.width() - 36.0,
            );
            painter.galley(notes_r.left_top() + vec2(18.0, 42.0), ng, tp.text_secondary);

            let act_y = notes_r.bottom() - 40.0;
            let half = (notes_r.width() - 46.0) * 0.5;
            if paint_deck_button(
                ui,
                painter,
                Rect::from_min_size(pos2(notes_r.left() + 18.0, act_y), vec2(half, 28.0)),
                "stage_deck_08_chat",
                "进入手账对话",
                crate::ui_kit::ControlRole::PrimaryCta,
                tp.accent_primary,
                tp,
                serif_fam.clone(),
            ) {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Chat));
                consumed = true;
            }
            if paint_deck_button(
                ui,
                painter,
                Rect::from_min_size(pos2(notes_r.left() + 28.0 + half, act_y), vec2(half, 28.0)),
                "stage_deck_08_echo",
                "翻阅记忆册",
                crate::ui_kit::ControlRole::Standard,
                tp.accent_secondary,
                tp,
                serif_fam.clone(),
            ) {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }
        }

        // ── 09 · 星象仪轨：ECHO CONSTELLATION 实时星座连线图 + ORBITAL SYNC 浑天仪同心环 ──
        ThemeId::AstrolabeLattice => {
            let const_h = (deck_h * 0.50).clamp(166.0, 214.0);
            let const_r = Rect::from_min_size(pos2(deck_left, top_y + 8.0), vec2(deck_w, const_h));
            let const_resp =
                ui.interact(const_r, ui.id().with("stage_deck_09_const"), Sense::click());
            if const_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let const_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_primary),
                None,
                true,
                if const_resp.hovered() {
                    mouse_pos
                } else {
                    None
                },
            );
            crate::soul_gfx::paint_sdf_surface(painter, const_r, &const_st);
            crate::soul_gfx::stage_widgets::paint_astrolabe_brass_arcs(
                painter,
                const_r,
                tp.accent_primary,
                tp.accent_secondary,
                elapsed,
            );
            painter.text(
                const_r.left_top() + vec2(16.0, 12.0),
                Align2::LEFT_TOP,
                format!("ECHO CONSTELLATION // {} NODES", telem.memory_entries),
                FontId::monospace(11.0),
                tp.accent_primary,
            );
            // 手绘星座节点与纤细连线
            let star_box = Rect::from_min_max(
                const_r.left_top() + vec2(20.0, 36.0),
                const_r.right_bottom() - vec2(20.0, 26.0),
            );
            let star_uvs: [(f32, f32); 8] = [
                (0.08, 0.62),
                (0.22, 0.28),
                (0.38, 0.56),
                (0.52, 0.22),
                (0.66, 0.48),
                (0.78, 0.78),
                (0.84, 0.26),
                (0.94, 0.54),
            ];
            let edges: [(usize, usize); 8] = [
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 4),
                (4, 5),
                (4, 6),
                (6, 7),
                (2, 4),
            ];
            let pts: Vec<Pos2> = star_uvs
                .iter()
                .enumerate()
                .map(|(i, &(u, v))| {
                    let drift = (elapsed * 0.45 + i as f32 * 1.1).sin() * 2.5;
                    pos2(
                        star_box.left() + star_box.width() * u,
                        star_box.top() + star_box.height() * v + drift,
                    )
                })
                .collect();
            for (a, b) in edges {
                painter.line_segment(
                    [pts[a], pts[b]],
                    mk_stroke(0.75, with_alpha(tp.accent_primary, 118)),
                );
            }
            for (i, &p) in pts.iter().enumerate() {
                let tw = 0.65 + 0.35 * (elapsed * 2.1 + i as f32 * 0.9).sin().abs();
                let col = if i % 3 == 0 {
                    tp.accent_primary
                } else {
                    tp.accent_secondary
                };
                crate::ui_kit::paint_radial_glow(painter, p, 9.0, col, (58.0 * tw) as u8);
                painter.circle_filled(p, if i == 3 || i == 4 { 3.2 } else { 2.2 }, col);
                painter.circle_filled(p, 1.1, tp.text_primary);
            }
            painter.text(
                const_r.left_bottom() + vec2(16.0, -10.0),
                Align2::LEFT_BOTTOM,
                "点击星图直达 ECHO 记忆中枢",
                FontId::proportional(11.0),
                tp.text_muted,
            );
            if const_resp.clicked() {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }

            // 下卡：ORBITAL SYNC 浑天仪同心环健康仪轨（点击开内核诊断）
            let orb_y = const_r.bottom() + 14.0;
            let orb_h = (bottom_limit - orb_y).clamp(146.0, 200.0);
            let orb_r = Rect::from_min_size(pos2(deck_left, orb_y), vec2(deck_w, orb_h));
            let orb_resp =
                ui.interact(orb_r, ui.id().with("stage_deck_09_orbital"), Sense::click());
            if orb_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let orb_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_secondary),
                None,
                false,
                if orb_resp.hovered() { mouse_pos } else { None },
            );
            crate::soul_gfx::paint_sdf_surface(painter, orb_r, &orb_st);
            painter.text(
                orb_r.left_top() + vec2(16.0, 12.0),
                Align2::LEFT_TOP,
                format!("ORBITAL SYNC // {health_pct}% · {lat_txt}"),
                FontId::monospace(11.0),
                tp.accent_primary,
            );
            let oc = pos2(orb_r.center().x, orb_r.center().y + 10.0);
            let rx_base = (orb_r.width() * 0.36).clamp(52.0, 132.0);
            let ry_base = (orb_r.height() * 0.28).clamp(24.0, 48.0);
            for (k, scale) in [1.0_f32, 0.72, 0.44].into_iter().enumerate() {
                draw_ellipse_stroke(
                    painter,
                    oc,
                    rx_base * scale,
                    ry_base * scale,
                    mk_stroke(
                        0.75,
                        with_alpha(tp.accent_primary, if k == 0 { 115 } else { 78 }),
                    ),
                    48,
                );
            }
            // 中央恒星核与 5 颗子系统在轨节点
            crate::ui_kit::paint_radial_glow(painter, oc, 18.0, tp.accent_primary, 72);
            painter.circle_filled(oc, 5.2, tp.accent_primary);
            for p_idx in 0..5 {
                let ang = elapsed * (0.28 + p_idx as f32 * 0.09) + p_idx as f32 * 1.25;
                let sc = if p_idx % 2 == 0 { 1.0 } else { 0.72 };
                let pp = pos2(
                    oc.x + ang.cos() * rx_base * sc,
                    oc.y + ang.sin() * ry_base * sc,
                );
                let col = if telem.core_online {
                    tp.accent_secondary
                } else {
                    tp.semantic_warn
                };
                painter.circle_filled(pp, 3.0, col);
            }
            painter.text(
                orb_r.left_bottom() + vec2(16.0, -10.0),
                Align2::LEFT_BOTTOM,
                format!("在轨会话 {} · 点击开启内核诊断仪轨", telem.session_count),
                FontId::proportional(11.0),
                tp.text_muted,
            );
            if orb_resp.clicked() {
                action = Some(StageDeckAction::OpenKernelDiag);
                consumed = true;
            }
        }

        // ── 10 · 暖暮书斋：TWILIGHT VOICE 宽幅暖金声波朗读卡（内置可点试声按钮）+ EVENING LOG ──
        ThemeId::GoldenDuskStudy => {
            let voice_h = (deck_h * 0.54).clamp(176.0, 224.0);
            let voice_r = Rect::from_min_size(pos2(deck_left, top_y + 8.0), vec2(deck_w, voice_h));
            let voice_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_primary),
                None,
                true,
                mouse_pos.filter(|m| voice_r.expand(48.0).contains(*m)),
            );
            crate::soul_gfx::paint_sdf_surface(painter, voice_r, &voice_st);

            let speaking_now = state.streaming_speaking || state.mouth_val > 0.04;
            painter.text(
                voice_r.left_top() + vec2(18.0, 14.0),
                Align2::LEFT_TOP,
                if speaking_now {
                    "TWILIGHT VOICE // SPEAKING LIVE"
                } else {
                    "TWILIGHT VOICE // VOICE READY · CALM"
                },
                FontId::monospace(11.0),
                tp.accent_primary,
            );
            painter.text(
                voice_r.right_top() + vec2(-18.0, 14.0),
                Align2::RIGHT_TOP,
                &lat_txt,
                FontId::monospace(11.0),
                tp.text_muted,
            );

            // 中央宽幅 32 柱落日暖金对称音频频谱
            let wave_r = Rect::from_min_max(
                voice_r.left_top() + vec2(20.0, 42.0),
                pos2(voice_r.right() - 20.0, voice_r.bottom() - 58.0),
            );
            let cols = 32usize;
            let gap = 3.0_f32;
            let bw = ((wave_r.width() - gap * (cols as f32 - 1.0)) / cols as f32).clamp(2.2, 6.0);
            let total_w = bw * cols as f32 + gap * (cols as f32 - 1.0);
            let sx = wave_r.center().x - total_w * 0.5;
            let e_amp = if speaking_now {
                state.mouth_val.max(0.45)
            } else {
                0.24
            };
            for i in 0..cols {
                let fi = i as f32;
                let bell = ((fi + 0.5) / cols as f32 * PI).sin();
                let osc = 0.5 + 0.5 * (elapsed * 3.4 + fi * 0.65).sin();
                let h = (wave_r.height() * (0.14 + 0.82 * e_amp * osc * bell)).max(4.0);
                let x = sx + fi * (bw + gap);
                let bar =
                    Rect::from_center_size(pos2(x + bw * 0.5, wave_r.center().y), vec2(bw, h));
                let col = lerp_color(tp.accent_primary, tp.accent_secondary, fi / cols as f32);
                painter.rect_filled(bar, CornerRadius::same(2), with_alpha(col, 220));
            }

            // 底部居中暖金「试声 / 聆听」播放控制键
            let play_btn_r = Rect::from_center_size(
                pos2(voice_r.center().x, voice_r.bottom() - 28.0),
                vec2(128.0, 30.0),
            );
            if paint_deck_button(
                ui,
                painter,
                play_btn_r,
                "stage_deck_10_voice_test",
                if speaking_now {
                    "正在聆听…"
                } else {
                    "试声 · 聆听"
                },
                crate::ui_kit::ControlRole::PrimaryCta,
                tp.accent_primary,
                tp,
                bold_fam.clone(),
            ) {
                action = Some(StageDeckAction::TriggerVoiceTest);
                consumed = true;
            }

            // 下卡：EVENING LOG 晚间手记卡（点击进 Echo）
            let log_y = voice_r.bottom() + 14.0;
            let log_h = (bottom_limit - log_y).clamp(118.0, 178.0);
            let log_r = Rect::from_min_size(pos2(deck_left, log_y), vec2(deck_w, log_h));
            let log_resp = ui.interact(log_r, ui.id().with("stage_deck_10_log"), Sense::click());
            if log_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let log_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_secondary),
                Some(tp.accent_primary),
                false,
                if log_resp.hovered() { mouse_pos } else { None },
            );
            crate::soul_gfx::paint_sdf_surface(painter, log_r, &log_st);
            painter.text(
                log_r.left_top() + vec2(18.0, 14.0),
                Align2::LEFT_TOP,
                format!("EVENING LOG · {} ENTRIES", telem.memory_entries),
                FontId::monospace(11.0),
                tp.accent_primary,
            );
            let lg = painter.layout(
                truncate_l2d_label(note_text, 78),
                FontId::new(13.0, serif_fam),
                tp.text_primary,
                log_r.width() - 56.0,
            );
            painter.galley(log_r.left_top() + vec2(18.0, 38.0), lg, tp.text_primary);
            painter.text(
                log_r.left_bottom() + vec2(18.0, -12.0),
                Align2::LEFT_BOTTOM,
                format!("活跃会话 {} · 点击翻阅晚间墨录", telem.session_count),
                FontId::proportional(11.0),
                tp.text_muted,
            );
            paint_chevron_right_vec(
                painter,
                pos2(log_r.right() - 20.0, log_r.center().y),
                5.0,
                tp.accent_primary,
            );
            if log_resp.clicked() {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }
        }

        ThemeId::IonTide => {
            let bounds = Rect::from_min_size(pos2(deck_left, top_y + 10.), vec2(deck_w, deck_h));
            return crate::ion::stage_deck(ui, painter, bounds, tp, telem);
        }

        // ── 11 · Gemini 星语猫娘 / 12-14 社区旗舰主题：签名态势脉冲卡 + 记忆日志卡 ──
        ThemeId::GeminiStarcat
        | ThemeId::P3rReload
        | ThemeId::HorizonPorcelain
        | ThemeId::HorizonVoid
        | ThemeId::TideLetterR2
        | ThemeId::EndfieldIndustrial
        | ThemeId::WeaveLinenDay
        | ThemeId::WeaveIndigoNight => {
            let star_h = (deck_h * 0.52).clamp(168.0, 218.0);
            let star_r = Rect::from_min_size(pos2(deck_left, top_y + 8.0), vec2(deck_w, star_h));
            let star_resp = ui.interact(
                star_r,
                ui.id().with("stage_deck_11_starcat"),
                Sense::click(),
            );
            if star_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let star_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_primary),
                Some(tp.accent_secondary),
                true,
                if star_resp.hovered() { mouse_pos } else { None },
            );
            crate::soul_gfx::paint_sdf_surface(painter, star_r, &star_st);
            crate::soul_gfx::stage_widgets::paint_starcat_constellation(
                painter,
                star_r,
                tp.accent_primary,
                tp.accent_secondary,
                tp.accent_highlight,
                elapsed,
            );
            painter.text(
                star_r.left_top() + vec2(18.0, 14.0),
                Align2::LEFT_TOP,
                if theme == ThemeId::GeminiStarcat {
                    "STARCAT CONSTELLATION // 双星轨脉冲"
                } else {
                    theme.display_name()
                },
                FontId::monospace(11.0),
                tp.accent_primary,
            );
            painter.text(
                star_r.left_top() + vec2(18.0, 40.0),
                Align2::LEFT_TOP,
                format!(
                    "会话 {} · 记忆 {} · {}",
                    telem.session_count, telem.memory_entries, lat_txt
                ),
                FontId::new(13.0, bold_fam.clone()),
                tp.text_primary,
            );
            painter.text(
                star_r.left_bottom() + vec2(18.0, -14.0),
                Align2::LEFT_BOTTOM,
                if theme == ThemeId::GeminiStarcat {
                    "异色瞳星辉金×蔷薇粉 · 点击开启内核诊断"
                } else {
                    "点击开启内核诊断"
                },
                FontId::proportional(11.0),
                tp.text_muted,
            );
            if star_resp.clicked() {
                action = Some(StageDeckAction::OpenKernelDiag);
                consumed = true;
            }

            let log_y = star_r.bottom() + 14.0;
            let log_h = (bottom_limit - log_y).clamp(118.0, 178.0);
            let log_r = Rect::from_min_size(pos2(deck_left, log_y), vec2(deck_w, log_h));
            let log_resp = ui.interact(log_r, ui.id().with("stage_deck_11_log"), Sense::click());
            if log_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let log_st = crate::soul_gfx::SdfSurfaceStyle::from_theme(
                tp,
                None,
                None,
                Some(tp.accent_secondary),
                Some(tp.accent_primary),
                false,
                if log_resp.hovered() { mouse_pos } else { None },
            );
            crate::soul_gfx::paint_sdf_surface(painter, log_r, &log_st);
            painter.text(
                log_r.left_top() + vec2(18.0, 14.0),
                Align2::LEFT_TOP,
                format!("ECHO   /   记忆记录  ·  {}", telem.memory_entries),
                FontId::monospace(11.0),
                tp.accent_secondary,
            );
            let lg = painter.layout(
                truncate_l2d_label(note_text, 78),
                FontId::new(13.0, serif_fam),
                tp.text_primary,
                log_r.width() - 56.0,
            );
            painter.galley(log_r.left_top() + vec2(18.0, 38.0), lg, tp.text_primary);
            painter.text(
                log_r.left_bottom() + vec2(18.0, -12.0),
                Align2::LEFT_BOTTOM,
                format!("活跃会话 {} · 打开记忆中枢", telem.session_count),
                FontId::proportional(11.0),
                tp.text_muted,
            );
            paint_chevron_right_vec(
                painter,
                pos2(log_r.right() - 20.0, log_r.center().y),
                5.0,
                tp.accent_secondary,
            );
            if log_resp.clicked() {
                action = Some(StageDeckAction::GoTab(StageDeckTabTarget::Echo));
                consumed = true;
            }
        }
    }

    (action, consumed)
}

fn regular_hex_pts(center: Pos2, radius: f32, pointy_top: bool) -> Vec<Pos2> {
    let offset = if pointy_top {
        -std::f32::consts::FRAC_PI_2
    } else {
        0.0
    };
    (0..6)
        .map(|i| {
            let a = offset + i as f32 * (TAU / 6.0);
            pos2(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect()
}

fn paint_chevron_right_vec(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let pts = vec![
        pos2(center.x - size * 0.45, center.y - size * 0.85),
        pos2(center.x + size * 0.45, center.y),
        pos2(center.x - size * 0.45, center.y + size * 0.85),
    ];
    painter.add(Shape::line(pts, mk_stroke(1.5, color)));
}

fn paint_check_mark_vec(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let pts = vec![
        pos2(center.x - size * 0.85, center.y + size * 0.05),
        pos2(center.x - size * 0.15, center.y + size * 0.72),
        pos2(center.x + size * 0.92, center.y - size * 0.68),
    ];
    painter.add(Shape::line(pts, mk_stroke(1.6, color)));
}

#[allow(clippy::too_many_arguments)]
fn paint_astral_progress_row(
    painter: &Painter,
    origin: Pos2,
    width: f32,
    label: &str,
    val_text: &str,
    ratio: f32,
    c0: Color32,
    c1: Color32,
    tp: &ThemePalette,
) {
    painter.text(
        origin,
        Align2::LEFT_TOP,
        label,
        FontId::proportional(11.5),
        tp.text_secondary,
    );
    painter.text(
        pos2(origin.x + width, origin.y),
        Align2::RIGHT_TOP,
        val_text,
        FontId::monospace(11.0),
        tp.text_primary,
    );
    let track = Rect::from_min_size(pos2(origin.x, origin.y + 18.0), vec2(width, 6.0));
    painter.rect_filled(track, CornerRadius::same(3), with_alpha(tp.hairline, 130));
    let k = ratio.clamp(0.0, 1.0);
    if k > 0.01 {
        let fw = (track.width() * k).max(6.0);
        let fill_r = Rect::from_min_size(track.left_top(), vec2(fw, track.height()));
        let mut mesh = Mesh::default();
        mesh.vertices.push(Vertex {
            pos: fill_r.left_top(),
            uv: WHITE_UV,
            color: c0,
        });
        mesh.vertices.push(Vertex {
            pos: fill_r.right_top(),
            uv: WHITE_UV,
            color: c1,
        });
        mesh.vertices.push(Vertex {
            pos: fill_r.left_bottom(),
            uv: WHITE_UV,
            color: c0,
        });
        mesh.vertices.push(Vertex {
            pos: fill_r.right_bottom(),
            uv: WHITE_UV,
            color: c1,
        });
        mesh.add_triangle(0, 1, 3);
        mesh.add_triangle(0, 3, 2);
        painter.add(Shape::mesh(mesh));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_deck_button(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    id_salt: &str,
    label: &str,
    role: crate::ui_kit::ControlRole,
    accent: Color32,
    tp: &ThemePalette,
    font_fam: egui::FontFamily,
) -> bool {
    let resp = ui.interact(rect, ui.id().with(id_salt), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let is_cta = matches!(
        role,
        crate::ui_kit::ControlRole::PrimaryCta | crate::ui_kit::ControlRole::DangerCta
    );
    crate::ui_kit::paint_themed_control_surface(
        painter,
        rect,
        tp,
        role,
        accent,
        is_cta,
        resp.hovered(),
        None,
    );
    let col = if is_cta && tp.is_light {
        accent
    } else if is_cta || resp.hovered() {
        tp.text_primary
    } else {
        tp.text_secondary
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::new(12.0, font_fam),
        col,
    );
    resp.clicked()
}

/// 宽屏左侧安全区单排紧凑「姿态」切换钮 + 上浮 7 态微面板（零横切右侧 55% 角色裙摆）。
fn render_compact_action_popover_dock(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    toggle_r: Rect,
    state: &mut Live2DState,
    aura: Color32,
) -> (bool, Option<Live2DAction>) {
    let tp = active_palette();
    let mut consumed = false;
    let mut chosen: Option<Live2DAction> = None;

    let resp = ui.interact(
        toggle_r,
        ui.id().with("l2d_compact_act_toggle"),
        Sense::click(),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    crate::ui_kit::paint_themed_control_surface(
        painter,
        toggle_r,
        &tp,
        crate::ui_kit::ControlRole::Standard,
        aura,
        state.action_popover_open,
        resp.hovered(),
        None,
    );
    painter.circle_filled(pos2(toggle_r.left() + 12.0, toggle_r.center().y), 3.0, aura);
    let tight = toggle_r.width() < 86.0;
    let lbl = if tight {
        truncate_l2d_label(state.action.label_for_theme(state.active_theme), 3)
    } else {
        format!(
            "姿态·{}",
            truncate_l2d_label(state.action.label_for_theme(state.active_theme), 2)
        )
    };
    painter.text(
        pos2(toggle_r.left() + 20.0, toggle_r.center().y),
        Align2::LEFT_CENTER,
        lbl,
        FontId::proportional(11.0),
        if state.action_popover_open || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        },
    );
    if resp.clicked() {
        state.action_popover_open = !state.action_popover_open;
        if state.action_popover_open {
            state.show_choreo_bar = false;
            state.avatar_picker_open = false;
        }
        consumed = true;
    }

    if state.action_popover_open {
        let item_w = 112.0_f32;
        let item_h = 27.0_f32;
        let gap = 5.0_f32;
        let panel_h = Live2DAction::ALL.len() as f32 * item_h
            + (Live2DAction::ALL.len() - 1) as f32 * gap
            + 16.0;
        let panel_r = Rect::from_min_size(
            pos2(
                toggle_r.left(),
                (toggle_r.top() - panel_h - 8.0).max(rect.top() + 72.0),
            ),
            vec2(item_w + 16.0, panel_h),
        );
        let bg_resp = ui.interact(
            panel_r,
            ui.id().with("l2d_compact_act_pop_bg"),
            Sense::click(),
        );
        if bg_resp.clicked() {
            consumed = true;
        }
        draw_aurora_glass_card(painter, panel_r, aura, 234);

        for (i, act) in Live2DAction::ALL.iter().enumerate() {
            let ir = Rect::from_min_size(
                pos2(
                    panel_r.left() + 8.0,
                    panel_r.top() + 8.0 + i as f32 * (item_h + gap),
                ),
                vec2(item_w, item_h),
            );
            let iresp = ui.interact(
                ir,
                ui.id().with(("l2d_compact_act_item", i)),
                Sense::click(),
            );
            if iresp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let selected = state.action == *act;
            let col = act.themed_aura_color(state.active_theme);
            crate::ui_kit::paint_themed_control_surface(
                painter,
                ir,
                &tp,
                crate::ui_kit::ControlRole::SubtleTab,
                col,
                selected,
                iresp.hovered(),
                None,
            );
            painter.circle_filled(pos2(ir.left() + 12.0, ir.center().y), 2.8, col);
            painter.text(
                pos2(ir.left() + 22.0, ir.center().y),
                Align2::LEFT_CENTER,
                act.label_for_theme(state.active_theme),
                FontId::proportional(11.5),
                if selected || iresp.hovered() {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
            );
            if iresp.clicked() {
                chosen = Some(*act);
                state.action_popover_open = false;
                consumed = true;
            }
        }
    }

    (consumed, chosen)
}

/// 在指定矩形上渲染「热点指引」主题变形按钮（供宽屏左侧单排紧凑坞使用）。
fn render_hotspot_toggle_at(
    ui: &mut Ui,
    painter: &Painter,
    r: Rect,
    state: &mut Live2DState,
    t: f32,
) -> bool {
    let resp = ui.interact(r, ui.id().with("l2d_hotspot_hint_compact"), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let tp = active_palette();
    let act = crate::ui_motion::animate_bool(
        ui.ctx(),
        resp.id.with("l2d_hsc_act"),
        state.show_hotspot_hints,
        0.14,
    );
    let col = lerp_color(tp.accent_secondary, tp.accent_primary, act);
    crate::ui_kit::paint_themed_control_surface(
        painter,
        r,
        &tp,
        crate::ui_kit::ControlRole::Standard,
        col,
        state.show_hotspot_hints,
        resp.hovered(),
        None,
    );
    let tight = r.width() < 86.0;
    let ic = pos2(r.left() + if tight { 13.0 } else { 16.0 }, r.center().y);
    if act > 0.1 {
        let pulse = 0.6 + 0.4 * (t * 3.6).sin().abs();
        crate::ui_kit::paint_radial_glow(painter, ic, 8.0, col, (54.0 * pulse * act) as u8);
    }
    painter.circle_stroke(ic, 4.6, mk_stroke(1.15, col));
    painter.circle_filled(ic, 1.8, col);
    painter.text(
        pos2(r.left() + if tight { 22.0 } else { 26.0 }, r.center().y),
        Align2::LEFT_CENTER,
        if tight { "热点" } else { "热点指引" },
        FontId::proportional(11.0),
        if state.show_hotspot_hints || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        },
    );
    if resp.clicked() {
        state.show_hotspot_hints = !state.show_hotspot_hints;
        return true;
    }
    false
}

/// 从星系舞台无损迁移至灵境左侧安全区顶部的高价值遥测微带：
/// 展示宿主通道（harnesses）、跨平台联邦（federation）、Rust Kernel（ready + rows）与 HMM Top-1 脉冲提示。
fn draw_stage_telemetry_ribbon(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    telem: &StageTelemetryContext<'_>,
    elapsed: f32,
) {
    let bg = if tp.is_light {
        with_alpha(tp.surface_1, 212)
    } else {
        with_alpha(tp.bg_glass_strong, 172)
    };
    let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 11 });
    painter.rect_filled(rect, cr, bg);
    painter.rect_stroke(
        rect,
        cr,
        mk_stroke(0.85, with_alpha(tp.border_glass, 128)),
        StrokeKind::Inside,
    );

    let (host_connected, host_installed) = telem
        .harnesses
        .map(|h| (h.connected_count, h.installed_count))
        .unwrap_or((0, 0));
    let (fed_online, fed_peers) = if telem.federation_peers > 0 || telem.federation_online > 0 {
        (telem.federation_online, telem.federation_peers)
    } else if let Some(fb) = telem.health.and_then(|h| h.federation.as_ref()) {
        (fb.online, fb.peers)
    } else {
        (0, 0)
    };
    let kernel_ready = telem.kernel_ready
        || telem
            .health
            .and_then(|h| h.kernel.as_ref())
            .is_some_and(|k| k.ready);
    let kernel_rows = telem.kernel_rows.max(
        telem
            .health
            .and_then(|h| h.kernel.as_ref())
            .and_then(|k| k.rows)
            .unwrap_or(0),
    );

    let host_txt = format!("宿主 {host_connected}/{host_installed}");
    let fed_txt = format!("联邦 {fed_online}/{fed_peers}");
    let kernel_txt = if kernel_ready {
        if kernel_rows > 0 {
            format!("Kernel {kernel_rows}行")
        } else {
            "Kernel 就绪".to_string()
        }
    } else {
        "Kernel 待命".to_string()
    };

    let mut chips: Vec<(Color32, String)> = vec![
        (
            if host_connected > 0 {
                tp.semantic_ok
            } else {
                tp.text_muted
            },
            host_txt,
        ),
        (
            if fed_online > 0 {
                tp.accent_secondary
            } else {
                tp.text_muted
            },
            fed_txt,
        ),
        (
            if kernel_ready {
                tp.accent_primary
            } else {
                tp.semantic_warn
            },
            kernel_txt,
        ),
    ];

    if let Some(hmm) = telem.hmm_top_title.map(str::trim).filter(|s| !s.is_empty()) {
        chips.push((
            tp.accent_highlight,
            format!("脉冲 {}", truncate_l2d_label(hmm, 10)),
        ));
    }

    let mut x = rect.left() + 10.0;
    let cy = rect.center().y;
    let pulse = 0.55 + 0.45 * (elapsed * 2.8).sin().abs();

    for (idx, (dot_col, text)) in chips.into_iter().enumerate() {
        let galley = painter.layout_no_wrap(text, FontId::proportional(11.0), tp.text_primary);
        let gw = galley.size().x;
        let gh = galley.size().y;
        let needed = 10.0 + gw + if idx > 0 { 10.0 } else { 0.0 };
        if x + needed > rect.right() - 8.0 {
            break;
        }
        if idx > 0 {
            painter.line_segment(
                [pos2(x, cy - 5.0), pos2(x, cy + 5.0)],
                mk_stroke(0.75, with_alpha(tp.hairline, 128)),
            );
            x += 8.0;
        }
        let dot_c = pos2(x + 3.0, cy);
        painter.circle_filled(dot_c, 4.2, with_alpha(dot_col, (pulse * 52.0) as u8));
        painter.circle_filled(dot_c, 2.3, dot_col);
        x += 9.0;
        painter.galley(pos2(x, cy - gh * 0.5), galley, tp.text_secondary);
        x += gw + 8.0;
    }
}

fn draw_stage_status_card(
    painter: &Painter,
    rect: Rect,
    state: &Live2DState,
    bank: &Live2DTextureBank,
    soulrig_info: Option<&SoulRigActiveSummary>,
    telem: &StageTelemetryContext<'_>,
    aura: Color32,
    focused_dim: Option<GalaxyDimension>,
    t: f32,
) {
    let tp = active_palette();
    let card_w = if rect.width() < 460.0 {
        (rect.width() - 32.0).clamp(210.0, 296.0)
    } else {
        312.0_f32.min(rect.width() * 0.45)
    };
    let card_h = 84.0;
    let card = Rect::from_min_size(rect.left_top() + vec2(16.0, 44.0), vec2(card_w, card_h));
    draw_aurora_glass_card(painter, card, aura, 218);

    // 矢量呼吸圆点
    let dot_c = pos2(card.left() + 16.0, card.top() + 20.0);
    let p = 0.55 + 0.45 * (t * 3.0).sin().abs();
    painter.circle_filled(dot_c, 5.8, with_alpha(aura, (p * 55.0) as u8));
    painter.circle_filled(dot_c, 3.0, aura);

    let world_tag = match state.active_theme {
        ThemeId::IonTide => "月蝶星潮",
        ThemeId::SpatialAstralStudy => "墨曜蝶影",
        ThemeId::AbyssalBiolume => "深海鲸歌",
        ThemeId::ObsidianPrism => "玄曜棱镜",
        ThemeId::NeoCeladonEditorial => "月白青釉",
        ThemeId::SunlitConservatory => "白昼温室",
        ThemeId::AstrolabeLattice => "星象仪轨",
        ThemeId::GoldenDuskStudy => "暖暮书斋",
        ThemeId::GeminiStarcat => "星语猫娘",
        ThemeId::P3rReload => "午夜电青",
        ThemeId::HorizonPorcelain => "视界瓷白",
        ThemeId::HorizonVoid => "事件视界",
        ThemeId::TideLetterR2 => "潮汐来信",
        ThemeId::EndfieldIndustrial => "终末纪元",
        ThemeId::WeaveLinenDay => "暖亚麻昼织",
        ThemeId::WeaveIndigoNight => "深海靛夜织",
    };
    painter.text(
        card.left_top() + vec2(26.0, 12.0),
        Align2::LEFT_TOP,
        format!(
            "{world_tag} · 姿态「{}」",
            state.action.label_for_theme(state.active_theme)
        ),
        FontId::proportional(12.5),
        tp.text_primary,
    );

    // 右上小徽章：当前联动维度光谱 or 活体/物理引擎标识
    let (badge_txt, badge_col) = if let Some(dim) = focused_dim {
        (dim.short_zh(), dim.base_color())
    } else if soulrig_info.is_some() {
        ("SoulRig 活体", crate::theme::active_palette().semantic_ok)
    } else {
        ("9节点物理", aura)
    };
    let badge_w = if soulrig_info.is_some() && focused_dim.is_none() {
        76.0
    } else {
        62.0
    };
    let badge = Rect::from_min_size(
        pos2(card.right() - badge_w - 12.0, card.top() + 10.0),
        vec2(badge_w, 19.0),
    );
    painter.rect_filled(badge, CornerRadius::same(9), with_alpha(badge_col, 34));
    painter.rect_stroke(
        badge,
        CornerRadius::same(9),
        mk_stroke(0.8, with_alpha(badge_col, 125)),
        StrokeKind::Inside,
    );
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        badge_txt,
        FontId::proportional(11.0),
        badge_col,
    );

    // 第二行：SoulRig 活体遥测或编舞/切片立绘状态
    let sub_line = if let Some(info) = soulrig_info {
        if let Some((cid, step, total, _)) = state.active_choreography() {
            format!("剧情连招: {} ({step}/{total}) · 60fps 骨骼", cid.label_zh())
        } else if state.streaming_speaking {
            format!(
                "语音口型同步 · {} 网格 · {:.0} FPS",
                info.mesh_count,
                info.fps_ema.clamp(1.0, 240.0)
            )
        } else {
            format!(
                "{} · {} 网格 · {} 物理 · {:.0} FPS",
                truncate_l2d_label(&info.name, 7),
                info.mesh_count,
                info.physics_count,
                info.fps_ema.clamp(1.0, 240.0)
            )
        }
    } else if let Some((cid, step, total, _)) = state.active_choreography() {
        format!(
            "剧情连招: {} ({step}/{total}) · 36 切片柔变",
            cid.label_zh()
        )
    } else if state.streaming_speaking {
        format!(
            "流式口型同步中 · 纹理 {} 态 · 粒子 {}",
            bank.loaded_count(),
            state.active_particle_count()
        )
    } else {
        format!(
            "36 切片网格 · 纹理 {} 态 · 粒子 {}",
            bank.loaded_count(),
            state.active_particle_count()
        )
    };
    painter.text(
        card.left_top() + vec2(14.0, 38.0),
        Align2::LEFT_TOP,
        sub_line,
        FontId::proportional(11.0),
        tp.text_secondary,
    );

    // 第三行：从星系迁移而来的精简遥测（宿主 / 联邦 / Kernel 行数）
    let (hc, hi) = telem
        .harnesses
        .map(|h| (h.connected_count, h.installed_count))
        .unwrap_or((0, 0));
    let k_lbl = if telem.kernel_ready {
        format!("Kernel {}行", telem.kernel_rows)
    } else {
        "Kernel 待命".to_string()
    };
    painter.text(
        card.left_top() + vec2(14.0, 56.0),
        Align2::LEFT_TOP,
        format!(
            "宿主 {hc}/{hi} · 联邦 {}/{} · {k_lbl}",
            telem.federation_online, telem.federation_peers
        ),
        FontId::proportional(11.0),
        tp.text_muted,
    );

    // 底部 7 节点弹簧微型跃动能量条（Theme B 融合鲸尾与呆毛波动）
    let springs = [
        state.head_yaw.pos,
        state.head_pitch.pos,
        state.head_roll.pos,
        state.body_sway.pos,
        state.breath_depth.pos,
        if state.active_theme == ThemeId::DeepSeekWhale {
            state.ahoge_bounce.pos
        } else {
            state.hair_lag.pos
        },
        if state.active_theme == ThemeId::DeepSeekWhale {
            state.tail_sway.pos
        } else {
            state.skirt_lag.pos
        },
    ];
    let bar_origin = pos2(card.right() - 62.0, card.bottom() - 11.0);
    for (i, val) in springs.iter().enumerate() {
        let h = (2.5 + val.abs().min(1.5) * 6.5).clamp(2.5, 11.0);
        let x = bar_origin.x + i as f32 * 7.5;
        painter.line_segment(
            [pos2(x, bar_origin.y), pos2(x, bar_origin.y - h)],
            mk_stroke(2.2, with_alpha(aura, 185)),
        );
    }
}

/// HMM 主动记忆线索递送可点击轻语气泡（优雅浮现于角色旁，Theme A 伴蓝紫晶蝶，Theme B 伴小蓝鲸）。
fn render_proactive_cue_bubble(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    draw_rect: Rect,
    state: &mut Live2DState,
    aura: Color32,
    t: f32,
) -> bool {
    let Some(cue) = state.proactive_cue.clone() else {
        return false;
    };
    let age = (state.elapsed - cue.shown_at).max(0.0);
    let enter_raw = (age / 0.28).clamp(0.0, 1.0);
    let enter = 1.0 - (1.0 - enter_raw).powi(3);
    let remain = (cue.expire_at - state.elapsed).max(0.0);
    let exit = (remain / 0.40).clamp(0.0, 1.0);
    let vis = (enter * exit).clamp(0.0, 1.0);
    if vis <= 0.03 {
        return false;
    }

    let tp = active_palette();
    let drawer_guard = 344.0 * state.focus_shift;
    let right_limit = (rect.right() - 18.0 - drawer_guard).max(rect.left() + 260.0);
    let bubble_w = 276.0_f32.min((right_limit - rect.left() - 36.0).max(200.0));
    let bubble_h = 68.0_f32;

    let min_cx = rect.left() + bubble_w * 0.5 + 16.0;
    let max_cx = (right_limit - bubble_w * 0.5).max(min_cx);
    let target_x = (draw_rect.right() + 28.0).clamp(min_cx, max_cx);
    let float_y = (t * 2.1).sin() * 2.6 + (1.0 - enter) * 10.0;
    let base_y = (draw_rect.top() + 132.0).clamp(
        rect.top() + 148.0,
        (rect.bottom() - 154.0).max(rect.top() + 148.0),
    );
    let bubble_center = if tp.id == ThemeId::IonTide {
        ion_caption_row(rect, draw_rect.center().x, (min_cx, max_cx), true)
    } else {
        pos2(target_x, base_y + float_y)
    };
    let bubble_r = Rect::from_center_size(bubble_center, vec2(bubble_w, bubble_h));

    let resp = ui.interact(
        bubble_r,
        ui.id().with("l2d_hmm_proactive_cue"),
        Sense::click(),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("l2d_cue_hov"), resp.hovered(), 0.14);

    let accent = match state.active_theme {
        ThemeId::AbyssalBiolume => lerp_color(Color32::from_rgb(0xEA, 0xB3, 0x64), aura, 0.22),
        _ => lerp_color(tp.accent_primary, aura, 0.28),
    };
    if hov > 0.04 {
        painter.rect_filled(
            bubble_r.expand(2.2),
            CornerRadius::same(15),
            with_alpha(accent, (36.0 * hov * vis) as u8),
        );
    }
    draw_aurora_glass_card(
        painter,
        bubble_r,
        accent,
        ((222.0 + 22.0 * hov) * vis).round() as u8,
    );

    // 左侧主题矢量信使徽标（晶蝶 / 小蓝鲸）
    let badge_c = pos2(bubble_r.left() + 23.0, bubble_r.center().y);
    painter.circle_filled(badge_c, 13.5, with_alpha(accent, (42.0 * vis) as u8));
    painter.circle_stroke(
        badge_c,
        13.5,
        mk_stroke(1.0, with_alpha(accent, (150.0 * vis) as u8)),
    );
    match state.active_theme {
        ThemeId::AbyssalBiolume => {
            draw_vector_little_whale(
                painter,
                badge_c,
                8.2,
                t * 7.5,
                1.0,
                Color32::from_rgb(0x38, 0xBD, 0xF8),
                (238.0 * vis) as u8,
            );
        }
        _ => {
            draw_butterfly(
                painter,
                badge_c,
                6.2,
                t * 9.0,
                tp.accent_secondary,
                (235.0 * vis) as u8,
            );
        }
    }

    let max_title_chars = ((bubble_w - 116.0) / 11.8).floor().max(10.0) as usize;
    let max_sum_chars = ((bubble_w - 62.0) / 10.6).floor().max(14.0) as usize;
    painter.text(
        pos2(bubble_r.left() + 44.0, bubble_r.top() + 16.0),
        Align2::LEFT_CENTER,
        truncate_l2d_label(&cue.title, max_title_chars),
        FontId::proportional(12.5),
        with_alpha(tp.text_primary, (245.0 * vis) as u8),
    );
    let tag_txt = if hov > 0.3 {
        "轻点查看"
    } else {
        "记忆线索"
    };
    let tag_r = Rect::from_min_size(
        pos2(bubble_r.right() - 62.0, bubble_r.top() + 8.0),
        vec2(52.0, 17.0),
    );
    painter.rect_filled(
        tag_r,
        CornerRadius::same(8),
        with_alpha(accent, (38.0 * vis) as u8),
    );
    painter.text(
        tag_r.center(),
        Align2::CENTER_CENTER,
        tag_txt,
        FontId::proportional(11.0),
        with_alpha(accent, (240.0 * vis) as u8),
    );

    painter.text(
        pos2(bubble_r.left() + 44.0, bubble_r.top() + 40.0),
        Align2::LEFT_CENTER,
        truncate_l2d_label(&cue.summary, max_sum_chars),
        FontId::proportional(11.0),
        with_alpha(tp.text_secondary, (232.0 * vis) as u8),
    );
    painter.text(
        pos2(bubble_r.left() + 44.0, bubble_r.bottom() - 11.0),
        Align2::LEFT_CENTER,
        "点击线索轻语即可唤起记忆详情",
        FontId::proportional(11.0),
        with_alpha(tp.text_muted, (215.0 * vis) as u8),
    );

    if resp.clicked() {
        let origin = bubble_r.center();
        state.pending_clicked_cue = Some(cue.clone());
        state.proactive_cue = None;
        if state.active_theme == ThemeId::DeepSeekWhale {
            state.spawn_whale_leap(origin, 2);
            state.spawn_bubble_burst(origin, 14);
        } else {
            state.spawn_butterfly_burst(origin, 12);
        }
        state.speak(
            format!(
                "已为你展开记忆线索「{}」",
                truncate_l2d_label(&cue.title, 18)
            ),
            3.2,
        );
        return true;
    }
    false
}

/// Reserve two subtitle rows near the hem. Neither the face nor the
/// lower-left action dock is an appropriate anchor for a reading surface.
fn ion_caption_row(stage: Rect, anchor_x: f32, center_limits: (f32, f32), cue: bool) -> Pos2 {
    let y = if cue {
        stage.bottom() - 162.
    } else {
        stage.bottom() - 92.
    };
    let x = anchor_x.clamp(center_limits.0, center_limits.1.max(center_limits.0));
    pos2(x, y.max(stage.top() + stage.height() * 0.52))
}

fn draw_speech_bubble(
    painter: &Painter,
    rect: Rect,
    draw_rect: Rect,
    state: &Live2DState,
    aura: Color32,
) {
    let Some((text, expire_at)) = &state.speech else {
        return;
    };
    // 细腻进入 / 退出过渡（0.24s 缓动淡入+微上浮，临近结束 0.35s 缓动淡出）
    let age = (state.elapsed - state.speech_shown_at).max(0.0);
    let enter_raw = if state.speech_shown_at <= 0.001 && state.elapsed > 0.24 {
        1.0
    } else {
        (age / 0.24).clamp(0.0, 1.0)
    };
    let enter = 1.0 - (1.0 - enter_raw).powi(3);
    let remain = (*expire_at - state.elapsed).max(0.0);
    let exit = (remain / 0.35).clamp(0.0, 1.0);
    let vis = (enter * exit).clamp(0.0, 1.0);
    if vis <= 0.02 {
        return;
    }

    let tp = active_palette();
    let drawer_guard = 344.0 * state.focus_shift;
    let right_limit = (rect.right() - 18.0 - drawer_guard).max(rect.left() + 260.0);
    let max_w = (right_limit - rect.left() - 32.0).clamp(188.0, 420.0);
    let est_w: f32 = text
        .chars()
        .map(|c| if c.is_ascii() { 7.0 } else { 12.6 })
        .sum();
    let bubble_w = (est_w + 42.0).clamp(188.0, max_w);
    let max_chars = ((bubble_w - 38.0) / 12.4).floor().max(12.0) as usize;
    let display_txt = truncate_l2d_label(text, max_chars);

    let min_cx = rect.left() + bubble_w * 0.5 + 16.0;
    let max_cx = (right_limit - bubble_w * 0.5).max(min_cx);
    let target_x = (draw_rect.right() - 10.0).clamp(min_cx, max_cx);
    let lift_y = (1.0 - enter) * 9.0;
    let target_y = (draw_rect.top() + 56.0).max(rect.top() + 86.0) + lift_y;
    let bubble_center = if tp.id == ThemeId::IonTide {
        ion_caption_row(rect, draw_rect.center().x, (min_cx, max_cx), false)
    } else {
        pos2(target_x, target_y)
    };
    let bubble_rect = Rect::from_center_size(bubble_center, vec2(bubble_w, 42.0));

    let bg_a = ((tp.bg_glass_strong.a() as f32) * vis)
        .round()
        .clamp(16.0, 245.0) as u8;
    let left_bar = if tp.is_light {
        Some(with_alpha(tp.accent_primary, (220.0 * vis) as u8))
    } else {
        Some(with_alpha(aura, (235.0 * vis) as u8))
    };
    let mut style = crate::soul_gfx::SdfSurfaceStyle::from_theme(
        &tp,
        None,
        Some(with_alpha(tp.bg_glass_strong, bg_a)),
        Some(aura),
        left_bar,
        !tp.is_light,
        None,
    );
    style.shadow_color = with_alpha(
        style.shadow_color,
        ((style.shadow_color.a() as f32) * vis) as u8,
    );
    style.border_color = with_alpha(
        style.border_color,
        ((style.border_color.a() as f32) * vis) as u8,
    );
    if tp.id == ThemeId::IonTide {
        style.fill_top = with_alpha(style.fill_top, bg_a);
        style.fill_bottom = with_alpha(style.fill_bottom, bg_a);
        style.border_color_alt = with_alpha(tp.specular_rim, (72.0 * vis) as u8);
        style.shimmer_strength *= vis;
    }
    crate::soul_gfx::paint_sdf_surface(painter, bubble_rect, &style);

    painter.text(
        pos2(bubble_rect.left() + 18.0, bubble_rect.center().y),
        Align2::LEFT_CENTER,
        display_txt,
        FontId::proportional(12.5),
        with_alpha(tp.text_primary, (245.0 * vis) as u8),
    );
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StageDockButtonLayout {
    pub choreo_rect: Rect,
    pub avatar_rect: Rect,
    pub voice_rect: Rect,
}

/// 统一规划底部三枚舞台交互按钮几何：
/// - 主窗模式（宽 `>= 520px`）：左下放「剧情连招」「切换形象」，「试声对口型」移至右侧安全区（右下热点指引正上方），
///   完全避开中央 `soul_six_layer_dock`，宽屏且右侧抽屉展开时同步平滑左移避让；
/// - 伴随态模式（宽 `< 520px`）：三枚按钮单行自适应紧凑排布（320px 下各自约 93px + 6px 间距，总宽 <= 292px），
///   绝不折行到 `bottom - 140` 撞进编舞列表或形象浮窗区。
pub(crate) fn compute_stage_dock_button_layout(
    rect: Rect,
    focus_shift: f32,
) -> StageDockButtonLayout {
    let btn_h = 30.0_f32;
    let y = rect.bottom() - 104.0;

    if rect.width() < 520.0 {
        let pad_x = 14.0_f32;
        let gap = 6.0_f32;
        let avail = (rect.width() - pad_x * 2.0 - gap * 2.0).max(180.0);
        let btn_w = (avail / 3.0).clamp(60.0, 108.0);
        let x0 = rect.left() + pad_x;
        let x1 = x0 + btn_w + gap;
        let x2 = x1 + btn_w + gap;
        StageDockButtonLayout {
            choreo_rect: Rect::from_min_size(pos2(x0, y), vec2(btn_w, btn_h)),
            avatar_rect: Rect::from_min_size(pos2(x1, y), vec2(btn_w, btn_h)),
            voice_rect: Rect::from_min_size(pos2(x2, y), vec2(btn_w, btn_h)),
        }
    } else {
        let (left_pad, choreo_w, avatar_w, left_gap) = if rect.width() < 1100.0 {
            (12.0_f32, 88.0_f32, 88.0_f32, 6.0_f32)
        } else {
            (16.0_f32, 110.0_f32, 108.0_f32, 8.0_f32)
        };
        let choreo_rect =
            Rect::from_min_size(pos2(rect.left() + left_pad, y), vec2(choreo_w, btn_h));
        let avatar_rect = Rect::from_min_size(
            pos2(choreo_rect.right() + left_gap, y),
            vec2(avatar_w, btn_h),
        );

        let voice_w = 104.0_f32;
        let right_edge_x = rect.right() - voice_w - 16.0;
        let dock_right_safe = rect.center().x + 305.0;
        let final_drawer_avoid_x = rect.right() - 344.0 - voice_w - 16.0;
        let can_avoid_drawer = final_drawer_avoid_x >= dock_right_safe;
        let voice_x = if can_avoid_drawer && focus_shift > 0.01 {
            rect.right() - 344.0 * focus_shift.clamp(0.0, 1.0) - voice_w - 16.0
        } else {
            right_edge_x
        };
        let voice_rect = Rect::from_min_size(pos2(voice_x, y), vec2(voice_w, btn_h));
        StageDockButtonLayout {
            choreo_rect,
            avatar_rect,
            voice_rect,
        }
    }
}

/// 计算「切换形象」浮窗外框几何，严格保证 `popup_r.bottom() <= toggle_r.top() - 8.0`（即使在 320x440 最小伴随态下也绝不压盖底部按钮）。
pub(crate) fn compute_avatar_picker_popup_rect(rect: Rect, toggle_r: Rect, raw_h: f32) -> Rect {
    let popup_w = 296.0_f32.min((rect.width() - 32.0).max(220.0));
    let gap_above_toggle = 8.0_f32;
    let top_margin = if rect.height() < 360.0 || rect.width() < 520.0 {
        12.0_f32
    } else {
        64.0_f32
    };
    let min_top = rect.top() + top_margin;
    let max_bottom = toggle_r.top() - gap_above_toggle;
    let avail_h = (max_bottom - min_top).max(64.0);
    let max_h = avail_h.min(468.0);
    let popup_h = raw_h.clamp(64.0, max_h);
    let popup_x = (rect.left() + 16.0).min((rect.right() - popup_w - 16.0).max(rect.left() + 16.0));
    let popup_y = (max_bottom - popup_h).max(min_top);
    Rect::from_min_size(pos2(popup_x, popup_y), vec2(popup_w, popup_h))
}

/// 计算底部 7 态动作条外框与单枚按钮参数（兼容 320px/380px 窄伴随态与全宽度主窗，零按钮溢出）。
pub(crate) fn compute_bottom_action_bar_metrics(
    rect: Rect,
    anchor_x: f32,
) -> (Rect, f32, f32, f32) {
    let count = Live2DAction::ALL.len();
    let ultra_narrow = rect.width() < 380.0;
    let max_bar_w = if rect.width() >= 1600.0 {
        596.0_f32
    } else {
        548.0_f32
    };
    let bar_w = if ultra_narrow {
        max_bar_w.min((rect.width() - 16.0).max(296.0))
    } else {
        max_bar_w.min((rect.width() - 36.0).max(304.0))
    };
    let left_margin = if ultra_narrow { 8.0_f32 } else { 16.0_f32 };
    let right_guard = if ultra_narrow { 8.0_f32 } else { 126.0_f32 };
    let min_cx = rect.left() + bar_w * 0.5 + left_margin;
    let max_cx = (rect.right() - bar_w * 0.5 - right_guard).max(min_cx);
    let cx = anchor_x.clamp(min_cx, max_cx);
    // 稳居 [bottom - 52, bottom - 10]，与上方 bottom - 64 的六层 Dock 保留 12px 呼吸空隙
    let bar_rect = Rect::from_center_size(pos2(cx, rect.bottom() - 31.0), vec2(bar_w, 42.0));

    let pad_x = if ultra_narrow { 6.0_f32 } else { 9.0_f32 };
    let gap = if ultra_narrow { 4.0_f32 } else { 6.0_f32 };
    let btn_w = ((bar_w - pad_x * 2.0 - gap * (count - 1) as f32) / count as f32).max(38.0);
    (bar_rect, pad_x, gap, btn_w)
}

/// 底部 7 态动作暗玻璃胶囊条（双世界色板联动、全自绘矢量交互、零重叠）。
fn render_bottom_action_bar(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    anchor_x: f32,
    state: &Live2DState,
    aura: Color32,
) -> (Rect, Option<Live2DAction>, bool) {
    let tp = active_palette();
    let (bar_rect, pad_x, gap, btn_w) = compute_bottom_action_bar_metrics(rect, anchor_x);

    draw_aurora_glass_pill(painter, bar_rect, aura, 228);

    let btn_h = 28.0;
    let y0 = bar_rect.center().y - btn_h * 0.5;

    let mut chosen = None;
    let mut any_clicked = false;

    for (i, act) in Live2DAction::ALL.iter().enumerate() {
        let x0 = bar_rect.left() + pad_x + i as f32 * (btn_w + gap);
        let br = Rect::from_min_size(pos2(x0, y0), vec2(btn_w, btn_h));
        let resp = ui.interact(br, ui.id().with(("l2d_act", i)), Sense::click());
        let selected = state.action == *act;
        let col = act.themed_aura_color(state.active_theme);

        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let hov = crate::ui_motion::animate_bool(
            ui.ctx(),
            resp.id.with("l2d_act_hov"),
            resp.hovered(),
            0.14,
        );
        let sel =
            crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("l2d_act_sel"), selected, 0.18);
        let emphasis = sel.max(hov * 0.72);

        // 悬停/选中柔和外微光
        if emphasis > 0.04 {
            painter.rect_filled(
                br.expand(1.5),
                CornerRadius::same(15),
                with_alpha(col, (34.0 * emphasis) as u8),
            );
        }

        let fill_col = lerp_color(tp.bg_card, col, 0.05 + 0.14 * hov + 0.18 * sel);
        let fill_a = (128.0 + 70.0 * hov + 96.0 * sel).clamp(128.0, 236.0) as u8;
        let border_col = lerp_color(
            tp.border_glass,
            col,
            (0.20 + 0.55 * hov + 0.80 * sel).clamp(0.0, 1.0),
        );
        let border_a = (62.0 + 92.0 * hov + 148.0 * sel).clamp(62.0, 224.0) as u8;
        let border_w = 0.85 + 0.20 * hov + 0.35 * sel;

        painter.rect_filled(br, CornerRadius::same(14), with_alpha(fill_col, fill_a));
        painter.rect_stroke(
            br,
            CornerRadius::same(14),
            mk_stroke(border_w, with_alpha(border_col, border_a)),
            StrokeKind::Inside,
        );

        // 顶部柔和极光微折射丝 & 底部选中短流光条
        if emphasis > 0.05 {
            painter.line_segment(
                [
                    pos2(br.left() + 11.0, br.top() + 1.0),
                    pos2(br.right() - 11.0, br.top() + 1.0),
                ],
                mk_stroke(
                    1.15,
                    with_alpha(
                        lerp_color(tp.text_primary, col, 0.4),
                        (150.0 * emphasis) as u8,
                    ),
                ),
            );
        }
        if sel > 0.04 {
            let glow_w = (br.width() * 0.44 * sel).max(10.0 * sel);
            let glow_bar =
                Rect::from_center_size(pos2(br.center().x, br.bottom() - 2.0), vec2(glow_w, 2.0));
            painter.rect_filled(
                glow_bar,
                CornerRadius::same(2),
                with_alpha(col, (225.0 * sel) as u8),
            );
        }

        let txt_col = if sel > 0.5 {
            tp.text_primary
        } else {
            lerp_color(
                tp.text_secondary,
                lerp_color(col, tp.text_primary, 0.45),
                hov,
            )
        };
        painter.text(
            br.center(),
            Align2::CENTER_CENTER,
            act.label_for_theme(state.active_theme),
            FontId::proportional(11.0),
            txt_col,
        );

        if resp.clicked() {
            chosen = Some(*act);
            any_clicked = true;
        }
    }

    (bar_rect, chosen, any_clicked)
}

/// 左下角「剧情连招」矢量按钮、5 套多阶段编舞与全 10 套 SoulRig 3D 编舞动作芯片。
#[allow(clippy::too_many_arguments)]
fn render_choreography_dock(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    toggle_r: Rect,
    stage_center: Pos2,
    state: &mut Live2DState,
    mut soulrig: Option<&mut SoulRigStageController>,
    t: f32,
) -> (bool, Option<Live2DAction>) {
    let mut consumed = false;
    let mut triggered_action = None;
    let tp = active_palette();

    let toggle_resp = ui.interact(toggle_r, ui.id().with("l2d_choreo_toggle"), Sense::click());
    let active_choreo = state.active_choreography();
    let accent = active_choreo
        .map(|(id, _, _, _)| id.accent_color())
        .unwrap_or(tp.accent_highlight);

    if toggle_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let toggle_hov = crate::ui_motion::animate_bool(
        ui.ctx(),
        toggle_resp.id.with("l2d_ch_tog_hov"),
        toggle_resp.hovered(),
        0.14,
    );
    let toggle_open = crate::ui_motion::animate_bool(
        ui.ctx(),
        toggle_resp.id.with("l2d_ch_tog_open"),
        state.show_choreo_bar,
        0.14,
    );
    let toggle_glow = toggle_hov.max(toggle_open * 0.8);

    if toggle_glow > 0.04 {
        painter.rect_filled(
            toggle_r.expand(2.0),
            CornerRadius::same(16),
            with_alpha(accent, (32.0 * toggle_glow) as u8),
        );
    }
    draw_aurora_glass_pill(
        painter,
        toggle_r,
        accent,
        (206.0 + 30.0 * toggle_glow) as u8,
    );
    let tight = toggle_r.width() < 102.0;
    draw_vector_play_icon(
        painter,
        pos2(
            toggle_r.left() + if tight { 13.0 } else { 18.0 },
            toggle_r.center().y,
        ),
        if tight { 4.4 } else { 5.0 },
        lerp_color(accent, tp.text_primary, 0.25 * toggle_hov),
    );
    painter.text(
        pos2(
            toggle_r.left() + if tight { 23.0 } else { 30.0 },
            toggle_r.center().y,
        ),
        Align2::LEFT_CENTER,
        "剧情连招",
        FontId::proportional(if tight { 11.0 } else { 11.5 }),
        lerp_color(
            tp.text_secondary,
            tp.text_primary,
            0.65 + 0.35 * toggle_glow,
        ),
    );
    if toggle_resp.clicked() {
        state.show_choreo_bar = !state.show_choreo_bar;
        if state.show_choreo_bar {
            state.avatar_picker_open = false;
        }
        consumed = true;
    }

    // 展开的 5 套编舞垂直胶囊列表（紧贴在按钮上方）
    if state.show_choreo_bar {
        let item_w = 136.0;
        let item_h = 28.0;
        let gap = 6.0;
        for (i, cid) in ChoreographyId::ALL.iter().rev().enumerate() {
            let y = toggle_r.top() - 8.0 - (i as f32 + 1.0) * item_h - i as f32 * gap;
            if y < rect.top() + 92.0 {
                break;
            }
            let ir = Rect::from_min_size(pos2(rect.left() + 16.0, y), vec2(item_w, item_h));
            let resp = ui.interact(ir, ui.id().with(("l2d_choreo_item", *cid)), Sense::click());
            let is_playing = active_choreo
                .map(|(id, _, _, _)| id == *cid)
                .unwrap_or(false);
            let col = cid.accent_color();

            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }

            let hov = crate::ui_motion::animate_bool(
                ui.ctx(),
                resp.id.with("l2d_ch_item_hov"),
                resp.hovered(),
                0.14,
            );
            let play_anim = crate::ui_motion::animate_bool(
                ui.ctx(),
                resp.id.with("l2d_ch_item_play"),
                is_playing,
                0.16,
            );
            let glow = play_anim.max(hov * 0.78);

            if glow > 0.04 {
                painter.rect_filled(
                    ir.expand(1.5),
                    CornerRadius::same(15),
                    with_alpha(col, (28.0 * glow) as u8),
                );
            }
            let fill_c = lerp_color(tp.bg_card, col, 0.05 + 0.11 * hov + 0.16 * play_anim);
            let fill_a = if tp.id.is_light() {
                (230.0 + 14.0 * hov + 10.0 * play_anim).min(252.0) as u8
            } else {
                (204.0 + 24.0 * hov + 26.0 * play_anim).min(238.0) as u8
            };
            let bd_a = (84.0 + 92.0 * hov + 130.0 * play_anim).min(226.0) as u8;

            painter.rect_filled(ir, CornerRadius::same(14), with_alpha(fill_c, fill_a));
            painter.rect_stroke(
                ir,
                CornerRadius::same(14),
                mk_stroke(0.85 + 0.35 * glow, with_alpha(col, bd_a)),
                StrokeKind::Inside,
            );
            if glow > 0.05 {
                painter.line_segment(
                    [
                        pos2(ir.left() + 12.0, ir.top() + 1.0),
                        pos2(ir.right() - 12.0, ir.top() + 1.0),
                    ],
                    mk_stroke(
                        1.0,
                        with_alpha(lerp_color(tp.text_primary, col, 0.45), (120.0 * glow) as u8),
                    ),
                );
            }

            // 播放进度流光底线
            if let Some((_, _, _, prog)) = active_choreo.filter(|(id, _, _, _)| id == cid) {
                let pw = (ir.width() - 20.0) * prog;
                painter.line_segment(
                    [
                        pos2(ir.left() + 10.0, ir.bottom() - 2.0),
                        pos2(ir.left() + 10.0 + pw, ir.bottom() - 2.0),
                    ],
                    mk_stroke(2.0, col),
                );
            }

            // 左侧小星芒或呼吸点
            let dot_p = pos2(ir.left() + 15.0, ir.center().y);
            if is_playing {
                let pulse = 0.65 + 0.35 * (t * 5.0).sin().abs();
                draw_vector_four_star(painter, dot_p, 4.4 * pulse, col);
            } else {
                painter.circle_filled(dot_p, 4.2, with_alpha(col, (48.0 * hov) as u8));
                painter.circle_filled(
                    dot_p,
                    2.4 + 0.5 * hov,
                    with_alpha(col, (195.0 + 50.0 * hov) as u8),
                );
            }

            painter.text(
                pos2(ir.left() + 26.0, ir.center().y),
                Align2::LEFT_CENTER,
                cid.label_zh(),
                FontId::proportional(11.0),
                lerp_color(tp.text_secondary, tp.text_primary, glow),
            );

            if resp.clicked() {
                state.start_choreography(*cid, pos2(stage_center.x, stage_center.y - 30.0));
                triggered_action = Some(state.action);
                consumed = true;
            }
        }

        // 紧挨剧情连招右侧渲染全 13 套 SoulRig v4 3D 动作编舞芯片 + 6 套手势行（仅当 SoulRig 活体骨骼激活且空间充足时展示）
        if let Some(sr) = soulrig.as_deref_mut().filter(|sr| sr.is_render_active()) {
            let col_left = rect.left() + 16.0 + item_w + 10.0;
            let chip_w = 78.0_f32;
            let chip_h = 25.0_f32;
            let chip_gap = 5.0_f32;
            let avail_w = (rect.right() - 16.0 - col_left).max(0.0);
            let cols = if avail_w >= chip_w * 3.0 + chip_gap * 2.0 + 16.0 {
                3usize
            } else {
                2usize
            };
            let panel_w = chip_w * cols as f32 + chip_gap * (cols.saturating_sub(1) as f32) + 16.0;
            let rows = (BUILTIN_MOTION_SPECS.len() + cols - 1) / cols;
            let gesture_row_h = 34.0_f32;
            let panel_h = 24.0
                + rows as f32 * chip_h
                + (rows.saturating_sub(1) as f32) * chip_gap
                + gesture_row_h
                + 14.0;
            let panel_y = (toggle_r.top() - 8.0 - panel_h).max(rect.top() + 92.0);
            if col_left + panel_w <= rect.right() - 16.0
                && panel_y + panel_h <= toggle_r.top() - 4.0
            {
                let panel_r = Rect::from_min_size(pos2(col_left, panel_y), vec2(panel_w, panel_h));
                let bg_resp = ui.interact(
                    panel_r,
                    ui.id().with("l2d_3d_motion_panel_bg"),
                    Sense::click(),
                );
                if bg_resp.clicked() {
                    consumed = true;
                }
                draw_aurora_glass_card(painter, panel_r, tp.accent_secondary, 232);
                painter.text(
                    pos2(panel_r.left() + 10.0, panel_r.top() + 13.0),
                    Align2::LEFT_CENTER,
                    "3D 编舞动作",
                    FontId::proportional(11.0),
                    tp.accent_secondary,
                );
                if sr.is_gesture_motion_playing() {
                    let stop_r = Rect::from_min_size(
                        pos2(panel_r.right() - 56.0, panel_r.top() + 5.0),
                        vec2(48.0, 16.0),
                    );
                    let stop_resp =
                        ui.interact(stop_r, ui.id().with("l2d_3d_motion_stop"), Sense::click());
                    if stop_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    painter.rect_filled(
                        stop_r,
                        CornerRadius::same(7),
                        with_alpha(crate::theme::active_palette().semantic_err, 42),
                    );
                    painter.rect_stroke(
                        stop_r,
                        CornerRadius::same(7),
                        mk_stroke(
                            0.8,
                            with_alpha(crate::theme::active_palette().semantic_err, 165),
                        ),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        stop_r.center(),
                        Align2::CENTER_CENTER,
                        "停止动作",
                        FontId::proportional(11.0),
                        crate::theme::active_palette().semantic_err,
                    );
                    if stop_resp.clicked() {
                        sr.stop_gesture_motion();
                        consumed = true;
                    }
                }

                let active_mid = sr.active_motion_id().map(str::to_string);
                let mut play_req: Option<(&'static str, &'static str)> = None;
                let mut stop_req = false;
                for (idx, spec) in BUILTIN_MOTION_SPECS.iter().enumerate() {
                    let col_i = idx % cols;
                    let row_i = idx / cols;
                    let cx = panel_r.left() + 8.0 + col_i as f32 * (chip_w + chip_gap);
                    let cy = panel_r.top() + 26.0 + row_i as f32 * (chip_h + chip_gap);
                    let cr = Rect::from_min_size(pos2(cx, cy), vec2(chip_w, chip_h));
                    let cresp =
                        ui.interact(cr, ui.id().with(("l2d_3d_m", spec.id)), Sense::click());
                    if cresp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let is_cur = active_mid.as_deref() == Some(spec.id);
                    let mcol = Color32::from_rgb(
                        spec.accent_rgb[0],
                        spec.accent_rgb[1],
                        spec.accent_rgb[2],
                    );
                    let hov = crate::ui_motion::animate_bool(
                        ui.ctx(),
                        cresp.id.with("m3d_hov"),
                        cresp.hovered(),
                        0.12,
                    );
                    let fill = lerp_color(
                        tp.bg_card,
                        mcol,
                        if is_cur { 0.24 } else { 0.06 + 0.12 * hov },
                    );
                    let bd_a = if is_cur {
                        220
                    } else {
                        (88.0 + 110.0 * hov) as u8
                    };
                    painter.rect_filled(cr, CornerRadius::same(9), with_alpha(fill, 224));
                    painter.rect_stroke(
                        cr,
                        CornerRadius::same(9),
                        mk_stroke(if is_cur { 1.15 } else { 0.85 }, with_alpha(mcol, bd_a)),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        cr.center(),
                        Align2::CENTER_CENTER,
                        spec.full_zh,
                        FontId::proportional(11.0),
                        if is_cur || hov > 0.4 {
                            tp.text_primary
                        } else {
                            tp.text_secondary
                        },
                    );
                    if cresp.clicked() {
                        consumed = true;
                        if is_cur && spec.id != "free_idle" {
                            stop_req = true;
                        } else {
                            play_req = Some((spec.id, spec.full_zh));
                        }
                    }
                }
                if stop_req {
                    sr.stop_gesture_motion();
                    state.show_bubble_silent("已柔和平滑收势。", 2.2);
                } else if let Some((mid, mname)) = play_req {
                    if sr.play_motion(mid) {
                        state.bounce_vel += 0.55;
                        state.show_bubble_silent(format!("正在演绎 3D 动作「{mname}」"), 2.8);
                    }
                }

                // 面板底部内置 6 套互斥手势快速切换行
                let g_top = panel_r.bottom() - gesture_row_h - 4.0;
                painter.line_segment(
                    [
                        pos2(panel_r.left() + 8.0, g_top),
                        pos2(panel_r.right() - 8.0, g_top),
                    ],
                    mk_stroke(1.0, with_alpha(tp.hairline, 145)),
                );
                let g_y = g_top + 6.0;
                let g_count = HAND_GESTURE_SPECS.len();
                let g_gap = 3.0_f32;
                let g_w = ((panel_r.width() - 16.0 - g_gap * (g_count - 1) as f32)
                    / g_count as f32)
                    .max(24.0);
                let cur_g = sr.current_hand_gesture();
                for (gi, gspec) in HAND_GESTURE_SPECS.iter().enumerate() {
                    let gx = panel_r.left() + 8.0 + gi as f32 * (g_w + g_gap);
                    let gr = Rect::from_min_size(pos2(gx, g_y), vec2(g_w, 22.0));
                    let gresp = ui.interact(
                        gr,
                        ui.id().with(("l2d_panel_gest", gspec.slot)),
                        Sense::click(),
                    );
                    if gresp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let sel = cur_g == gspec.slot;
                    let col = tp.accent_highlight;
                    let fill = lerp_color(
                        tp.bg_card,
                        col,
                        if sel {
                            0.24
                        } else if gresp.hovered() {
                            0.14
                        } else {
                            0.04
                        },
                    );
                    painter.rect_filled(gr, CornerRadius::same(7), with_alpha(fill, 224));
                    painter.rect_stroke(
                        gr,
                        CornerRadius::same(7),
                        mk_stroke(
                            if sel { 1.1 } else { 0.8 },
                            with_alpha(col, if sel { 215 } else { 95 }),
                        ),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        gr.center(),
                        Align2::CENTER_CENTER,
                        gspec.label_zh,
                        FontId::proportional(11.0),
                        if sel || gresp.hovered() {
                            tp.text_primary
                        } else {
                            tp.text_secondary
                        },
                    );
                    if gresp.clicked() {
                        sr.set_hand_gesture(gspec.slot);
                        state.show_bubble_silent(format!("已切换手势「{}」", gspec.label_zh), 2.0);
                        consumed = true;
                    }
                }
            }
        }
    }

    (consumed, triggered_action)
}

/// 灵境主舞台右侧悬浮 6 套手势胶囊条（位于「试声对口型」正上方安全区，80ms 弹性过渡切换手势）。
fn render_hand_gesture_capsule_bar(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    voice_rect: Rect,
    state: &mut Live2DState,
    sr: &mut SoulRigStageController,
) -> bool {
    let tp = active_palette();
    let bar_h = 30.0_f32;
    let chip_w = 34.0_f32;
    let chip_gap = 4.0_f32;
    let label_w = 30.0_f32;
    let bar_w = label_w
        + HAND_GESTURE_SPECS.len() as f32 * chip_w
        + (HAND_GESTURE_SPECS.len() - 1) as f32 * chip_gap
        + 18.0;
    let bar_x = (voice_rect.right() - bar_w).max(rect.left() + 16.0);
    let bar_y = (voice_rect.top() - bar_h - 8.0).max(rect.top() + 88.0);
    let bar_r = Rect::from_min_size(pos2(bar_x, bar_y), vec2(bar_w, bar_h));

    let bg_resp = ui.interact(bar_r, ui.id().with("l2d_gesture_bar_bg"), Sense::click());
    let mut consumed = bg_resp.clicked();
    draw_aurora_glass_pill(painter, bar_r, tp.accent_highlight, 218);

    painter.text(
        pos2(bar_r.left() + 10.0, bar_r.center().y),
        Align2::LEFT_CENTER,
        "手势",
        FontId::proportional(11.0),
        tp.text_muted,
    );

    let cur_slot = sr.current_hand_gesture();
    let start_x = bar_r.left() + 10.0 + label_w;
    for (idx, gspec) in HAND_GESTURE_SPECS.iter().enumerate() {
        let cx = start_x + idx as f32 * (chip_w + chip_gap);
        let cr = Rect::from_min_size(pos2(cx, bar_r.center().y - 10.5), vec2(chip_w, 21.0));
        let resp = ui.interact(
            cr,
            ui.id().with(("l2d_stage_gest", gspec.slot)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let active = cur_slot == gspec.slot;
        let hov = crate::ui_motion::animate_bool(
            ui.ctx(),
            resp.id.with("gest_hov"),
            resp.hovered(),
            0.12,
        );
        let fill = lerp_color(
            tp.bg_card,
            tp.accent_highlight,
            if active { 0.26 } else { 0.04 + 0.14 * hov },
        );
        painter.rect_filled(
            cr,
            CornerRadius::same(10),
            with_alpha(fill, if active { 234 } else { 192 }),
        );
        painter.rect_stroke(
            cr,
            CornerRadius::same(10),
            mk_stroke(
                if active { 1.1 } else { 0.75 },
                with_alpha(
                    tp.accent_highlight,
                    if active {
                        215
                    } else {
                        (68.0 + 100.0 * hov) as u8
                    },
                ),
            ),
            StrokeKind::Inside,
        );
        painter.text(
            cr.center(),
            Align2::CENTER_CENTER,
            gspec.label_zh,
            FontId::proportional(11.0),
            if active || hov > 0.45 {
                tp.text_primary
            } else {
                tp.text_secondary
            },
        );
        if resp.clicked() {
            sr.set_hand_gesture(gspec.slot);
            state.show_bubble_silent(format!("已切换手势「{}」", gspec.label_zh), 2.0);
            consumed = true;
        }
    }

    consumed
}

/// 左下角「剧情连招」旁「切换形象」暗玻璃按钮与半透明毛玻璃形象选择浮窗（融合 SoulRig 60fps 活体开关/模型切换/工坊同步 + `/api/avatars` 切片立绘）。
#[allow(clippy::too_many_arguments)]
fn render_avatar_picker_dock(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    toggle_r: Rect,
    stage_center: Pos2,
    state: &mut Live2DState,
    mut soulrig: Option<&mut SoulRigStageController>,
    t: f32,
) -> bool {
    let mut consumed = false;
    if toggle_r.right() > rect.right() - 6.0 {
        return false;
    }
    let tp = active_palette();
    let toggle_resp = ui.interact(
        toggle_r,
        ui.id().with("l2d_avatar_picker_toggle"),
        Sense::click(),
    );
    let rig_active = soulrig
        .as_deref()
        .is_some_and(SoulRigStageController::is_render_active);
    let accent = if state.avatar_picker_open || rig_active {
        tp.accent_primary
    } else {
        tp.accent_secondary
    };

    if toggle_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let tog_hov = crate::ui_motion::animate_bool(
        ui.ctx(),
        toggle_resp.id.with("l2d_av_tog_hov"),
        toggle_resp.hovered(),
        0.14,
    );
    let tog_open = crate::ui_motion::animate_bool(
        ui.ctx(),
        toggle_resp.id.with("l2d_av_tog_open"),
        state.avatar_picker_open,
        0.14,
    );
    let tog_glow = tog_hov.max(tog_open);

    if tog_glow > 0.04 {
        painter.rect_filled(
            toggle_r.expand(2.0),
            CornerRadius::same(16),
            with_alpha(accent, (32.0 * tog_glow) as u8),
        );
    }
    draw_aurora_glass_pill(painter, toggle_r, accent, (208.0 + 30.0 * tog_glow) as u8);
    let tight = toggle_r.width() < 102.0;
    draw_vector_avatar_icon(
        painter,
        pos2(
            toggle_r.left() + if tight { 14.0 } else { 18.0 },
            toggle_r.center().y,
        ),
        if tight { 5.2 } else { 6.0 },
        lerp_color(accent, tp.text_primary, 0.25 * tog_hov),
    );
    painter.text(
        pos2(
            toggle_r.left() + if tight { 24.0 } else { 31.0 },
            toggle_r.center().y,
        ),
        Align2::LEFT_CENTER,
        if tight { "形象" } else { "切换形象" },
        FontId::proportional(if tight { 11.0 } else { 11.5 }),
        lerp_color(tp.text_secondary, tp.text_primary, 0.65 + 0.35 * tog_glow),
    );

    if toggle_resp.clicked() {
        state.avatar_picker_open = !state.avatar_picker_open;
        if state.avatar_picker_open {
            state.show_choreo_bar = false;
            if let Some(sr) = soulrig.as_deref_mut() {
                sr.rescan_and_autoload();
            }
        }
        consumed = true;
    }

    if !state.avatar_picker_open {
        return consumed;
    }

    // 构造切片立绘展示条目：优先使用 /api/avatars 下发的全量列表，空时优雅回退内置默认形象卡
    let fallback_list: Vec<AvatarInfo> = if state.available_avatars.is_empty() {
        vec![AvatarInfo {
            id: if state.active_avatar_id.trim().is_empty() {
                "default".to_string()
            } else {
                state.active_avatar_id.clone()
            },
            name: "墨曜月灵 · 默认形象".to_string(),
            subtitle: "36 切片柔变 · 7 节点弹簧原生守护".to_string(),
            kind: "layered-2d".to_string(),
            builtin: true,
            ..Default::default()
        }]
    } else {
        state.available_avatars.clone()
    };

    let rig_models_count = soulrig
        .as_deref()
        .map(|sr| sr.discovered_models().len().min(3))
        .unwrap_or(0);
    let rig_section_h = if soulrig.is_some() {
        let rows_h = if rig_models_count == 0 {
            24.0
        } else {
            rig_models_count as f32 * 30.0 + (rig_models_count.saturating_sub(1) as f32) * 4.0
        };
        26.0 + 30.0 + rows_h + 14.0
    } else {
        0.0
    };

    let visible_count = fallback_list
        .len()
        .min(if soulrig.is_some() { 4 } else { 6 });
    let card_h = 48.0_f32;
    let card_gap = 6.0_f32;
    let header_h = 38.0_f32;
    let footer_h = 26.0_f32;
    let pad_y = 12.0_f32;
    let raw_h = header_h
        + pad_y * 2.0
        + rig_section_h
        + visible_count as f32 * card_h
        + (visible_count.saturating_sub(1) as f32) * card_gap
        + footer_h;
    let popup_r = compute_avatar_picker_popup_rect(rect, toggle_r, raw_h);

    // 拦截浮窗区域点击，避免点穿触发背景立绘热点
    let bg_resp = ui.interact(
        popup_r,
        ui.id().with("l2d_avatar_picker_bg"),
        Sense::click(),
    );
    if bg_resp.clicked() {
        consumed = true;
    }

    draw_aurora_glass_card(
        painter,
        popup_r,
        tp.accent_primary,
        if tp.id.is_light() { 246 } else { 238 },
    );

    // 浮窗顶栏：标题 + 数量徽章 + 矢量关闭按钮
    let title_y = popup_r.top() + 22.0;
    draw_vector_four_star(
        painter,
        pos2(popup_r.left() + 18.0, title_y),
        4.6,
        tp.accent_primary,
    );
    painter.text(
        pos2(popup_r.left() + 29.0, title_y),
        Align2::LEFT_CENTER,
        "角色形象切换",
        FontId::proportional(12.5),
        tp.text_primary,
    );
    let total_badge_cnt = fallback_list.len()
        + soulrig
            .as_deref()
            .map(|sr| sr.discovered_models().len())
            .unwrap_or(0);
    let cnt_badge = Rect::from_min_size(
        pos2(popup_r.left() + 114.0, title_y - 9.0),
        vec2(52.0, 18.0),
    );
    painter.rect_filled(
        cnt_badge,
        CornerRadius::same(9),
        with_alpha(tp.accent_secondary, 30),
    );
    painter.rect_stroke(
        cnt_badge,
        CornerRadius::same(9),
        mk_stroke(0.9, with_alpha(tp.accent_secondary, 120)),
        StrokeKind::Inside,
    );
    painter.text(
        cnt_badge.center(),
        Align2::CENTER_CENTER,
        format!("{total_badge_cnt} 款"),
        FontId::proportional(11.0),
        tp.accent_secondary,
    );

    let close_r = Rect::from_center_size(pos2(popup_r.right() - 20.0, title_y), vec2(20.0, 20.0));
    let close_resp = ui.interact(
        close_r,
        ui.id().with("l2d_avatar_picker_close"),
        Sense::click(),
    );
    if close_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let close_hov = crate::ui_motion::animate_bool(
        ui.ctx(),
        close_resp.id.with("l2d_av_close_hov"),
        close_resp.hovered(),
        0.14,
    );
    let close_bg = lerp_color(
        tp.bg_elevated,
        crate::theme::active_palette().semantic_err,
        0.34 * close_hov,
    );
    painter.circle_filled(
        close_r.center(),
        9.5,
        with_alpha(close_bg, (196.0 + 42.0 * close_hov) as u8),
    );
    let cd = 3.8;
    let c_col = lerp_color(tp.text_secondary, tp.text_primary, close_hov);
    painter.line_segment(
        [
            close_r.center() + vec2(-cd, -cd),
            close_r.center() + vec2(cd, cd),
        ],
        mk_stroke(1.3, c_col),
    );
    painter.line_segment(
        [
            close_r.center() + vec2(cd, -cd),
            close_r.center() + vec2(-cd, cd),
        ],
        mk_stroke(1.3, c_col),
    );
    if close_resp.clicked() {
        state.avatar_picker_open = false;
        consumed = true;
        return consumed;
    }

    // 顶部分割微光线
    painter.line_segment(
        [
            pos2(popup_r.left() + 12.0, popup_r.top() + header_h),
            pos2(popup_r.right() - 12.0, popup_r.top() + header_h),
        ],
        mk_stroke(
            0.9,
            with_alpha(tp.border_glass, if tp.id.is_light() { 155 } else { 72 }),
        ),
    );

    let mut y_cursor = popup_r.top() + header_h + 10.0;
    let list_bottom_limit = popup_r.bottom() - footer_h - 4.0;

    // ── SoulRig 60fps 骨骼活体专属控制与模型切换区块 ──
    if let Some(sr) = soulrig.as_deref_mut() {
        let sec_left = popup_r.left() + 12.0;
        let sec_w = popup_r.width() - 24.0;

        // 标题行 + 「从工坊同步活体」按钮
        painter.text(
            pos2(sec_left + 2.0, y_cursor + 10.0),
            Align2::LEFT_CENTER,
            "SoulRig 60fps 骨骼活体",
            FontId::proportional(11.0),
            tp.accent_primary,
        );
        let sync_w = 104.0_f32.min((sec_w * 0.44).max(76.0));
        let sync_r = Rect::from_min_size(
            pos2(sec_left + sec_w - sync_w, y_cursor),
            vec2(sync_w, 20.0),
        );
        let sync_resp = ui.interact(
            sync_r,
            ui.id().with("l2d_soulrig_studio_sync"),
            Sense::click(),
        );
        if sync_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let sync_hov = crate::ui_motion::animate_bool(
            ui.ctx(),
            sync_resp.id.with("l2d_sr_sync_hov"),
            sync_resp.hovered(),
            0.14,
        );
        let sync_busy = sr.is_sync_busy();
        let sync_col = if sync_busy {
            crate::theme::active_palette().semantic_warn
        } else {
            tp.accent_secondary
        };
        painter.rect_filled(
            sync_r,
            CornerRadius::same(10),
            with_alpha(
                lerp_color(tp.bg_elevated, sync_col, 0.14 + 0.14 * sync_hov),
                if tp.id.is_light() { 242 } else { 220 },
            ),
        );
        painter.rect_stroke(
            sync_r,
            CornerRadius::same(10),
            mk_stroke(0.9, with_alpha(sync_col, (125.0 + 95.0 * sync_hov) as u8)),
            StrokeKind::Inside,
        );
        painter.text(
            sync_r.center(),
            Align2::CENTER_CENTER,
            if sync_busy {
                "同步中…"
            } else {
                "从工坊同步活体"
            },
            FontId::proportional(11.0),
            lerp_color(sync_col, tp.text_primary, sync_hov * 0.55),
        );
        if sync_resp.clicked() {
            consumed = true;
            if let Err(err) = sr.start_studio_sync() {
                state.speak(format!("工坊同步未能启动：{err}"), 3.6);
            }
        }
        y_cursor += 24.0;

        // 双态模式切换胶囊：「60fps 活体」 / 「切片立绘」
        let half_w = (sec_w - 6.0) * 0.5;
        let live_btn_r = Rect::from_min_size(pos2(sec_left, y_cursor), vec2(half_w, 24.0));
        let slice_btn_r =
            Rect::from_min_size(pos2(sec_left + half_w + 6.0, y_cursor), vec2(half_w, 24.0));
        let live_resp = ui.interact(live_btn_r, ui.id().with("l2d_mode_soulrig"), Sense::click());
        let slice_resp = ui.interact(slice_btn_r, ui.id().with("l2d_mode_slice"), Sense::click());
        if live_resp.hovered() || slice_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let is_live_on = sr.is_enabled() && sr.has_document();
        for (br, lbl, active, col) in [
            (live_btn_r, "60fps 活体", is_live_on, tp.accent_primary),
            (slice_btn_r, "切片立绘", !is_live_on, tp.accent_highlight),
        ] {
            let fill = if active {
                with_alpha(
                    lerp_color(tp.bg_elevated, col, 0.22),
                    if tp.id.is_light() { 246 } else { 232 },
                )
            } else {
                with_alpha(tp.bg_card, if tp.id.is_light() { 232 } else { 196 })
            };
            let bd = if active {
                mk_stroke(1.1, with_alpha(col, 215))
            } else {
                mk_stroke(0.85, with_alpha(tp.border_glass, 145))
            };
            painter.rect_filled(br, CornerRadius::same(11), fill);
            painter.rect_stroke(br, CornerRadius::same(11), bd, StrokeKind::Inside);
            painter.text(
                br.center(),
                Align2::CENTER_CENTER,
                lbl,
                FontId::proportional(11.0),
                if active {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
            );
        }
        if live_resp.clicked() {
            consumed = true;
            sr.set_enabled(true);
            if sr.has_document() {
                state.speak("已切换至 SoulRig 60fps 骨骼活体模式。", 2.8);
            } else {
                state.speak("未发现本地 .soulrig 模型，可点击「从工坊同步活体」。", 3.6);
            }
        } else if slice_resp.clicked() {
            consumed = true;
            sr.set_enabled(false);
            state.speak("已切回 36 切片柔变立绘模式。", 2.8);
        }
        y_cursor += 30.0;

        // 本地已发现的 .soulrig 模型切换条目（最多显示 3 款）
        let models_snap = sr.discovered_models().to_vec();
        let active_path_snap = sr.active_model_path().map(Path::to_path_buf);
        if models_snap.is_empty() {
            let note = if let Some(gl_err) = sr.gl_error_message() {
                truncate_l2d_label(&gl_err, 26)
            } else {
                "暂未发现 .soulrig，可点击右上从工坊同步".to_string()
            };
            painter.text(
                pos2(sec_left + 4.0, y_cursor + 10.0),
                Align2::LEFT_CENTER,
                note,
                FontId::proportional(11.0),
                tp.text_muted,
            );
            y_cursor += 22.0;
        } else {
            let mut select_model_path: Option<(PathBuf, String)> = None;
            for (midx, entry) in models_snap.iter().take(3).enumerate() {
                if y_cursor + 28.0 > list_bottom_limit {
                    break;
                }
                let mr = Rect::from_min_size(pos2(sec_left, y_cursor), vec2(sec_w, 28.0));
                let mresp = ui.interact(
                    mr,
                    ui.id().with(("l2d_sr_model", midx, &entry.id)),
                    Sense::click(),
                );
                if mresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let m_active =
                    is_live_on && active_path_snap.as_ref().is_some_and(|p| p == &entry.path);
                let m_hov = crate::ui_motion::animate_bool(
                    ui.ctx(),
                    mresp.id.with("l2d_srm_hov"),
                    mresp.hovered(),
                    0.14,
                );
                let mcol = if m_active {
                    tp.accent_primary
                } else {
                    tp.accent_secondary
                };
                painter.rect_filled(
                    mr,
                    CornerRadius::same(9),
                    with_alpha(
                        lerp_color(tp.bg_card, mcol, if m_active { 0.18 } else { 0.08 * m_hov }),
                        if tp.id.is_light() { 242 } else { 216 },
                    ),
                );
                painter.rect_stroke(
                    mr,
                    CornerRadius::same(9),
                    mk_stroke(
                        if m_active { 1.05 } else { 0.85 },
                        with_alpha(
                            mcol,
                            if m_active {
                                195
                            } else {
                                (82.0 + 96.0 * m_hov) as u8
                            },
                        ),
                    ),
                    StrokeKind::Inside,
                );
                let kb = (entry.size_bytes as f64) / 1024.0;
                painter.text(
                    pos2(mr.left() + 10.0, mr.center().y),
                    Align2::LEFT_CENTER,
                    format!("{} ({kb:.0} KB)", truncate_l2d_label(&entry.name, 14)),
                    FontId::proportional(11.0),
                    if m_active {
                        tp.text_primary
                    } else {
                        tp.text_secondary
                    },
                );
                let badge_r = Rect::from_min_size(
                    pos2(mr.right() - 44.0, mr.center().y - 8.0),
                    vec2(36.0, 16.0),
                );
                painter.rect_filled(badge_r, CornerRadius::same(7), with_alpha(mcol, 32));
                painter.text(
                    badge_r.center(),
                    Align2::CENTER_CENTER,
                    if m_active { "当前" } else { "切换" },
                    FontId::proportional(11.0),
                    mcol,
                );
                if mresp.clicked() {
                    consumed = true;
                    select_model_path = Some((entry.path.clone(), entry.name.clone()));
                }
                y_cursor += 32.0;
            }
            if let Some((path, mname)) = select_model_path {
                match sr.load_model_from_path(&path) {
                    Ok(()) => {
                        sr.set_enabled(true);
                        state.pulse_rings.push(StagePulseRing {
                            age: 0.0,
                            max_age: 1.15,
                            color: crate::theme::active_palette().semantic_ok,
                        });
                        state.spawn_stardust(stage_center, 14);
                        state.speak(format!("已切换至 60fps 骨骼活体「{mname}」！"), 3.2);
                        state.avatar_picker_open = false;
                        return consumed;
                    }
                    Err(err) => {
                        state.speak(format!("加载活体模型失败：{err}"), 3.6);
                    }
                }
            }
        }

        // 区块分隔线
        y_cursor += 3.0;
        painter.line_segment(
            [pos2(sec_left, y_cursor), pos2(sec_left + sec_w, y_cursor)],
            mk_stroke(
                0.85,
                with_alpha(tp.border_glass, if tp.id.is_light() { 145 } else { 65 }),
            ),
        );
        y_cursor += 8.0;
    }

    // 切片立绘形象卡片列表
    let rig_taking_stage = soulrig
        .as_deref()
        .is_some_and(|sr| sr.is_enabled() && sr.has_document());
    for (idx, av) in fallback_list.iter().enumerate() {
        if y_cursor + card_h > list_bottom_limit + 2.0 {
            break;
        }
        let item_r = Rect::from_min_size(
            pos2(popup_r.left() + 12.0, y_cursor),
            vec2(popup_r.width() - 24.0, card_h),
        );
        let resp = ui.interact(
            item_r,
            ui.id().with(("l2d_avatar_item", idx, &av.id)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        let is_active = !rig_taking_stage
            && (av.id == state.active_avatar_id
                || (state.active_avatar_id.is_empty() && av.id == "default"));
        let item_col = avatar_accent_color(av, idx);
        let hov = crate::ui_motion::animate_bool(
            ui.ctx(),
            resp.id.with("l2d_av_item_hov"),
            resp.hovered(),
            0.14,
        );
        let act_anim = crate::ui_motion::animate_bool(
            ui.ctx(),
            resp.id.with("l2d_av_item_act"),
            is_active,
            0.16,
        );
        let hi = act_anim.max(hov * 0.78);

        let active_accent = tp.accent_primary;
        if hi > 0.04 {
            painter.rect_filled(
                item_r.expand(1.4),
                CornerRadius::same(12),
                with_alpha(
                    if is_active { active_accent } else { item_col },
                    (26.0 * hi) as u8,
                ),
            );
        }

        let base_c = lerp_color(
            tp.bg_card,
            if is_active { active_accent } else { item_col },
            0.04 + 0.10 * hov + 0.16 * act_anim,
        );
        let fill = with_alpha(
            base_c,
            if tp.id.is_light() {
                (232.0 + 14.0 * hov + 10.0 * act_anim).min(252.0) as u8
            } else {
                (200.0 + 26.0 * hov + 28.0 * act_anim).min(236.0) as u8
            },
        );
        let bd_col = if is_active {
            active_accent
        } else {
            lerp_color(tp.border_glass, item_col, 0.35 + 0.65 * hov)
        };
        let bd_a = (68.0 + 108.0 * hov + 150.0 * act_anim).min(224.0) as u8;
        let border = mk_stroke(0.9 + 0.35 * hi, with_alpha(bd_col, bd_a));

        painter.rect_filled(item_r, CornerRadius::same(11), fill);
        painter.rect_stroke(item_r, CornerRadius::same(11), border, StrokeKind::Inside);

        // 左侧色环徽标
        let disc_c = pos2(item_r.left() + 22.0, item_r.center().y);
        if is_active {
            let pulse = 0.65 + 0.35 * (t * 3.8).sin().abs();
            painter.circle_filled(disc_c, 13.0 * pulse, with_alpha(active_accent, 44));
        } else if hov > 0.05 {
            painter.circle_filled(disc_c, 12.6, with_alpha(item_col, (38.0 * hov) as u8));
        }
        painter.circle_filled(
            disc_c,
            10.5,
            with_alpha(item_col, (48.0 + 28.0 * hov) as u8),
        );
        painter.circle_stroke(disc_c, 10.5, mk_stroke(1.2, item_col));
        draw_vector_avatar_icon(painter, disc_c, 5.2, tp.text_primary);

        let display_name = if av.name.trim().is_empty() {
            av.id.as_str()
        } else {
            av.name.as_str()
        };
        let kind_lbl = if av.builtin {
            "内置"
        } else if av.kind.trim().is_empty() {
            "自定义"
        } else {
            av.kind.as_str()
        };
        let sub_text = if av.subtitle.trim().is_empty() {
            format!("ID: {} · {}", av.id, kind_lbl)
        } else {
            av.subtitle.clone()
        };

        painter.text(
            pos2(item_r.left() + 40.0, item_r.top() + 15.0),
            Align2::LEFT_CENTER,
            truncate_l2d_label(display_name, 16),
            FontId::proportional(12.5),
            tp.text_primary,
        );
        painter.text(
            pos2(item_r.left() + 40.0, item_r.bottom() - 14.0),
            Align2::LEFT_CENTER,
            truncate_l2d_label(&sub_text, 22),
            FontId::proportional(11.0),
            tp.text_muted,
        );

        // 右侧状态徽章（「当前」或类型胶囊）
        let tag_txt = if is_active { "当前" } else { kind_lbl };
        let tag_col = if is_active { active_accent } else { item_col };
        let tag_r = Rect::from_min_size(
            pos2(item_r.right() - 52.0, item_r.top() + 8.0),
            vec2(44.0, 17.0),
        );
        painter.rect_filled(tag_r, CornerRadius::same(8), with_alpha(tag_col, 32));
        painter.rect_stroke(
            tag_r,
            CornerRadius::same(8),
            mk_stroke(0.85, with_alpha(tag_col, 130)),
            StrokeKind::Inside,
        );
        painter.text(
            tag_r.center(),
            Align2::CENTER_CENTER,
            truncate_l2d_label(tag_txt, 6),
            FontId::proportional(11.0),
            tag_col,
        );

        if resp.clicked() {
            consumed = true;
            if let Some(sr) = soulrig.as_deref_mut() {
                sr.set_enabled(false);
            }
            if !is_active {
                state.active_avatar_id = av.id.clone();
                state.pending_select_avatar = Some(av.id.clone());
                state.pulse_rings.push(StagePulseRing {
                    age: 0.0,
                    max_age: 1.15,
                    color: item_col,
                });
                state.spawn_stardust(stage_center, 14);
                state.speak(format!("正在切换形象「{display_name}」，星辉重构中……"), 3.2);
            }
            state.avatar_picker_open = false;
            break;
        }

        y_cursor += card_h + card_gap;
    }

    // 浮窗底部状态说明
    let foot_txt = if state.available_avatars.is_empty() {
        "支持 60fps 骨骼活体与切片立绘秒级切换"
    } else if state.available_avatars.len() > visible_count {
        "点击活体模型或立绘卡片即刻切换"
    } else {
        "点击任意形象即刻切换并重载舞台"
    };
    painter.text(
        pos2(popup_r.center().x, popup_r.bottom() - 13.0),
        Align2::CENTER_CENTER,
        foot_txt,
        FontId::proportional(11.0),
        tp.text_muted,
    );

    consumed
}

/// 「试声对口型」精致暗玻璃按钮：请求本机 `:8899` 原声试听并实时驱动 PCM 口型，播放中点击立即停止。
/// 主窗模式位于右侧安全区（热点指引正上方），伴随态紧凑单行齐平，彻底零遮挡。
fn render_voice_test_dock(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    r: Rect,
    state: &mut Live2DState,
    soulrig: &mut SoulRigStageController,
    t: f32,
) -> bool {
    if r.top() < rect.top() + 86.0 || r.right() > rect.right() - 4.0 {
        return false;
    }

    let resp = ui.interact(r, ui.id().with("l2d_soulrig_voice_test"), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let tp = active_palette();
    let playing = soulrig.is_voice_playing();
    let busy = soulrig.is_tts_busy();
    let accent = if playing {
        tp.accent_primary
    } else if busy {
        crate::theme::active_palette().semantic_warn
    } else {
        tp.accent_highlight
    };

    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("l2d_vt_hov"), resp.hovered(), 0.14);
    let act =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("l2d_vt_act"), playing || busy, 0.16);
    let glow = act.max(hov * 0.85);

    if glow > 0.04 {
        painter.rect_filled(
            r.expand(2.0),
            CornerRadius::same(16),
            with_alpha(accent, (32.0 * glow) as u8),
        );
    }
    draw_aurora_glass_pill(painter, r, accent, (206.0 + 32.0 * glow) as u8);

    let level = if playing {
        soulrig.lip_level().max(0.22)
    } else if busy {
        0.35 + 0.25 * (t * 6.0).sin().abs()
    } else {
        0.18
    };
    let tight = r.width() < 100.0;
    draw_vector_wave_icon(
        painter,
        pos2(r.left() + if tight { 13.0 } else { 17.0 }, r.center().y),
        level,
        t,
        lerp_color(accent, tp.text_primary, 0.3 * glow),
    );
    let label = if playing {
        if tight {
            "停声"
        } else {
            "停止试声"
        }
    } else if busy {
        "合成中…"
    } else if tight {
        "试声"
    } else {
        "试声对口型"
    };
    painter.text(
        pos2(r.left() + if tight { 23.0 } else { 29.0 }, r.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.0),
        lerp_color(tp.text_secondary, tp.text_primary, 0.65 + 0.35 * glow),
    );

    if resp.clicked() {
        if playing {
            soulrig.stop_audio();
            if !state.streaming_speaking {
                state.talk_until = 0.0;
                state.mouth_val = 0.0;
            }
            state.show_bubble_silent("已停止试声对口型。", 2.2);
        } else if !busy {
            if let Err(err) = soulrig.start_voice_test(None) {
                state.show_bubble_silent(format!("试声启动失败：{err}"), 3.4);
            }
        }
        return true;
    }
    false
}

/// 纯矢量 3 柱声波微图标（零 Emoji、零豆腐块，随口型振幅实时律动）。
fn draw_vector_wave_icon(painter: &Painter, center: Pos2, level: f32, t: f32, color: Color32) {
    let lv = level.clamp(0.0, 1.0);
    let heights = [
        3.2 + lv * (4.2 + 2.0 * (t * 9.5).sin().abs()),
        4.6 + lv * (6.2 + 2.2 * (t * 12.2 + 1.1).sin().abs()),
        3.2 + lv * (4.2 + 2.0 * (t * 10.4 + 2.2).sin().abs()),
    ];
    for (i, h) in heights.into_iter().enumerate() {
        let x = center.x + (i as f32 - 1.0) * 3.8;
        let half = h * 0.5;
        painter.line_segment(
            [pos2(x, center.y - half), pos2(x, center.y + half)],
            mk_stroke(1.65, color),
        );
    }
}

fn avatar_accent_color(av: &AvatarInfo, idx: usize) -> Color32 {
    if let Some(hex) = av
        .palette
        .as_ref()
        .and_then(|v| v.get("accent").or_else(|| v.get("primary")))
        .and_then(|x| x.as_str())
    {
        if let Some(c) = parse_hex_color(hex) {
            return c;
        }
    }
    match idx % 4 {
        0 => crate::theme::active_palette().semantic_ok,
        1 => crate::theme::active_palette().accent_secondary,
        2 => crate::theme::active_palette().semantic_info,
        _ => crate::theme::active_palette().seal_red,
    }
}

fn parse_hex_color(s: &str) -> Option<Color32> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

fn truncate_l2d_label(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let head: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// 纯矢量人像轮廓微图标（零 Emoji、零豆腐块）
fn draw_vector_avatar_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let head_c = pos2(center.x, center.y - r * 0.34);
    painter.circle_stroke(head_c, r * 0.42, mk_stroke(1.25, color));
    let shoulders = [
        pos2(center.x - r * 0.78, center.y + r * 0.72),
        pos2(center.x - r * 0.56, center.y + r * 0.24),
        pos2(center.x, center.y + r * 0.14),
        pos2(center.x + r * 0.56, center.y + r * 0.24),
        pos2(center.x + r * 0.78, center.y + r * 0.72),
    ];
    painter.add(Shape::line(shoulders.to_vec(), mk_stroke(1.25, color)));
}

/// 右下角「热点指引」暗玻璃胶囊开关（丝滑悬停微光过渡，与 7 态动作条和六层 Dock 零重叠）。
fn render_hotspot_toggle(
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    bar_rect: Rect,
    state: &mut Live2DState,
    t: f32,
) -> bool {
    let btn_w = 102.0;
    let btn_h = 30.0;
    let x = (rect.right() - btn_w - 16.0).max(bar_rect.right() + 10.0);
    if x + btn_w > rect.right() - 6.0 {
        return false;
    }
    let r = Rect::from_min_size(pos2(x, rect.bottom() - 46.0), vec2(btn_w, btn_h));
    let resp = ui.interact(r, ui.id().with("l2d_hotspot_hint"), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let tp = active_palette();
    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("l2d_hs_hov"), resp.hovered(), 0.14);
    let act = crate::ui_motion::animate_bool(
        ui.ctx(),
        resp.id.with("l2d_hs_act"),
        state.show_hotspot_hints,
        0.14,
    );
    let glow = act.max(hov * 0.85);
    let col = lerp_color(tp.accent_secondary, tp.accent_primary, act);

    if glow > 0.04 {
        painter.rect_filled(
            r.expand(2.0),
            CornerRadius::same(16),
            with_alpha(col, (32.0 * glow) as u8),
        );
    }
    draw_aurora_glass_pill(painter, r, col, (200.0 + 36.0 * glow) as u8);

    // 手绘矢量准星图标（开启或悬停时带柔和脉冲光环）
    let ic = pos2(r.left() + 17.0, r.center().y);
    if act > 0.1 {
        let pulse = 0.6 + 0.4 * (t * 3.6).sin().abs();
        painter.circle_filled(ic, 7.6, with_alpha(col, (48.0 * pulse * act) as u8));
    }
    painter.circle_stroke(ic, 5.2, mk_stroke(1.15, col));
    painter.circle_filled(ic, 1.9, lerp_color(col, tp.text_primary, 0.35 * glow));
    painter.text(
        pos2(r.left() + 28.0, r.center().y),
        Align2::LEFT_CENTER,
        "热点指引",
        FontId::proportional(11.0),
        lerp_color(tp.text_secondary, tp.text_primary, 0.40 + 0.60 * glow),
    );

    if resp.clicked() {
        state.show_hotspot_hints = !state.show_hotspot_hints;
        return true;
    }
    false
}

// ── 矢量图形辅助工具 ─────────────────────────────────────────────────────────────

fn draw_ambient_starfield(painter: &Painter, rect: Rect, t: f32, focus_shift: f32, theme: ThemeId) {
    let para_x = -focus_shift * 26.0;
    for i in 0..84 {
        let fi = i as f32;
        let depth = 0.3 + (i % 3) as f32 * 0.35;
        let u = (fi * 0.618_034 + 0.11).fract();
        let v = match theme {
            ThemeId::AbyssalBiolume => (fi * 0.381_966 - t * 0.0036 * depth).rem_euclid(1.0),
            _ => (fi * 0.381_966 + t * 0.0028 * depth).fract(),
        };
        let sx = rect.left() + (u * rect.width() + para_x * depth).rem_euclid(rect.width());
        let sy = rect.top() + v * rect.height();
        let twinkle =
            0.30 + 0.70 * ((t * (1.1 + (i % 5) as f32 * 0.35) + fi * 1.7).sin() * 0.5 + 0.5);
        let alpha = (twinkle * if theme.is_light() { 96.0 } else { 155.0 }) as u8;
        let col = match theme {
            ThemeId::SpatialAstralStudy => match i % 4 {
                0 => Color32::from_rgba_unmultiplied(238, 243, 255, alpha),
                1 => with_alpha(crate::theme::active_palette().semantic_info, alpha),
                2 => with_alpha(crate::theme::active_palette().accent_secondary, alpha),
                _ => with_alpha(
                    crate::theme::active_palette().semantic_ok,
                    (alpha as f32 * 0.85) as u8,
                ),
            },
            ThemeId::AbyssalBiolume => match i % 4 {
                0 => Color32::from_rgba_unmultiplied(240, 246, 255, alpha),
                1 => with_alpha(Color32::from_rgb(0x38, 0xBD, 0xF8), alpha),
                2 => with_alpha(Color32::from_rgb(0x3B, 0x82, 0xF6), alpha),
                _ => with_alpha(
                    Color32::from_rgb(0xEA, 0xB3, 0x64),
                    (alpha as f32 * 0.82) as u8,
                ),
            },
            ThemeId::ObsidianPrism => match i % 4 {
                0 => Color32::from_rgba_unmultiplied(245, 248, 255, alpha),
                1 => with_alpha(Color32::from_rgb(0x7D, 0xD3, 0xFC), alpha),
                2 => with_alpha(Color32::from_rgb(0xC4, 0xB5, 0xFD), alpha),
                _ => with_alpha(Color32::from_rgb(0x9A, 0x8C, 0xFF), alpha),
            },
            ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory => match i % 4 {
                0 => with_alpha(Color32::from_rgb(0x1E, 0x7A, 0x6E), alpha),
                1 => with_alpha(Color32::from_rgb(0x2B, 0x5E, 0x87), alpha),
                2 => with_alpha(Color32::from_rgb(0x0E, 0x74, 0x90), alpha),
                _ => with_alpha(Color32::from_rgb(0x6C, 0x8B, 0x84), alpha),
            },
            ThemeId::AstrolabeLattice
            | ThemeId::GoldenDuskStudy
            | ThemeId::GeminiStarcat
            | ThemeId::P3rReload
            | ThemeId::HorizonPorcelain
            | ThemeId::HorizonVoid
            | ThemeId::TideLetterR2
            | ThemeId::IonTide
            | ThemeId::EndfieldIndustrial
            | ThemeId::WeaveLinenDay
            | ThemeId::WeaveIndigoNight => {
                let tp = theme.palette();
                match i % 4 {
                    0 => with_alpha(tp.text_primary, alpha),
                    1 => with_alpha(tp.accent_primary, alpha),
                    2 => with_alpha(tp.accent_secondary, alpha),
                    _ => with_alpha(tp.accent_warm, (alpha as f32 * 0.85) as u8),
                }
            }
        };
        let r = if i % 9 == 0 { 1.9 } else { 1.1 };
        painter.circle_filled(pos2(sx, sy), r, col);
    }
}

fn draw_aurora_glass_card(painter: &Painter, rect: Rect, accent: Color32, bg_alpha: u8) {
    let tp: ThemePalette = active_palette();
    let alpha_scale = (bg_alpha as f32 / 255.0).clamp(0.05, 1.0);
    let fill_a = ((tp.bg_glass_strong.a() as f32) * alpha_scale)
        .round()
        .clamp(12.0, 248.0) as u8;
    let mut style = crate::soul_gfx::SdfSurfaceStyle::from_theme(
        &tp,
        None,
        Some(with_alpha(tp.bg_glass_strong, fill_a)),
        Some(accent),
        None,
        !tp.is_light,
        None,
    );
    style.shadow_color = with_alpha(
        style.shadow_color,
        ((style.shadow_color.a() as f32) * alpha_scale) as u8,
    );
    style.border_color = with_alpha(
        style.border_color,
        ((style.border_color.a() as f32) * alpha_scale) as u8,
    );
    crate::soul_gfx::paint_sdf_surface(painter, rect, &style);
}

fn draw_aurora_glass_pill(painter: &Painter, rect: Rect, accent: Color32, bg_alpha: u8) {
    let tp = active_palette();
    let alpha_scale = (bg_alpha as f32 / 255.0).clamp(0.05, 1.0);
    let fill_a = ((tp.bg_glass_strong.a() as f32) * alpha_scale)
        .round()
        .clamp(12.0, 248.0) as u8;
    let mut style = crate::soul_gfx::SdfSurfaceStyle::from_theme(
        &tp,
        None,
        Some(with_alpha(tp.bg_glass_strong, fill_a)),
        Some(accent),
        None,
        !tp.is_light,
        None,
    );
    style.shadow_color = with_alpha(
        style.shadow_color,
        ((style.shadow_color.a() as f32) * alpha_scale) as u8,
    );
    style.border_color = with_alpha(
        style.border_color,
        ((style.border_color.a() as f32) * alpha_scale) as u8,
    );
    crate::soul_gfx::paint_sdf_surface(painter, rect, &style);
}

fn draw_vector_play_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    painter.add(Shape::convex_polygon(
        vec![
            pos2(center.x - r * 0.7, center.y - r * 0.85),
            pos2(center.x + r * 0.95, center.y),
            pos2(center.x - r * 0.7, center.y + r * 0.85),
        ],
        color,
        Stroke::NONE,
    ));
}

fn draw_vector_four_star(painter: &Painter, c: Pos2, size: f32, color: Color32) {
    let inner = size * 0.28;
    painter.add(Shape::convex_polygon(
        vec![
            pos2(c.x, c.y - size),
            pos2(c.x + inner, c.y - inner),
            pos2(c.x, c.y + size),
            pos2(c.x - inner, c.y - inner),
        ],
        color,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![
            pos2(c.x + size, c.y),
            pos2(c.x + inner, c.y + inner),
            pos2(c.x - size, c.y),
            pos2(c.x - inner, c.y - inner),
        ],
        color,
        Stroke::NONE,
    ));
}

fn draw_arc_polyline(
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

fn draw_ellipse_stroke(
    painter: &Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    stroke: Stroke,
    segs: usize,
) {
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * TAU;
        pts.push(pos2(center.x + a.cos() * rx, center.y + a.sin() * ry));
    }
    painter.add(Shape::line(pts, stroke));
}

fn draw_ellipse_filled_approx(painter: &Painter, center: Pos2, rx: f32, ry: f32, color: Color32) {
    let segs = 32;
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * TAU;
        pts.push(pos2(center.x + a.cos() * rx, center.y + a.sin() * ry));
    }
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn draw_butterfly(
    painter: &Painter,
    center: Pos2,
    size: f32,
    flap: f32,
    color: Color32,
    alpha: u8,
) {
    if size < 1.5 || alpha < 6 {
        return;
    }
    let tp = active_palette();
    let wing = flap.cos().abs().max(0.26);
    // 0 实心圆底盘：仅极淡羽化微辉光 + 纤细半透明四瓣羽翼（按当前七曜主题柔色融合）
    let themed = lerp_color(color, tp.accent_primary, 0.35);
    crate::ui_kit::paint_radial_glow(
        painter,
        center,
        size * 1.45,
        themed,
        ((alpha as f32) * 0.14).round().clamp(0.0, 38.0) as u8,
    );

    let upper_fill = with_alpha(themed, ((alpha as f32) * 0.72) as u8);
    let lower_fill = with_alpha(
        lerp_color(themed, tp.accent_secondary, 0.45),
        ((alpha as f32) * 0.56) as u8,
    );
    let rim = mk_stroke(
        0.65,
        with_alpha(tp.text_primary, ((alpha as f32) * 0.42) as u8),
    );

    let left_upper = vec![
        center,
        center + vec2(-size * 1.08 * wing, -size * 0.78),
        center + vec2(-size * 1.24 * wing, -size * 0.04),
        center + vec2(-size * 0.24 * wing, size * 0.10),
    ];
    let right_upper = vec![
        center,
        center + vec2(size * 1.08 * wing, -size * 0.78),
        center + vec2(size * 1.24 * wing, -size * 0.04),
        center + vec2(size * 0.24 * wing, size * 0.10),
    ];
    let left_lower = vec![
        center + vec2(0.0, size * 0.06),
        center + vec2(-size * 0.82 * wing, size * 0.16),
        center + vec2(-size * 0.56 * wing, size * 0.72),
        center + vec2(-size * 0.10 * wing, size * 0.42),
    ];
    let right_lower = vec![
        center + vec2(0.0, size * 0.06),
        center + vec2(size * 0.82 * wing, size * 0.16),
        center + vec2(size * 0.56 * wing, size * 0.72),
        center + vec2(size * 0.10 * wing, size * 0.42),
    ];

    painter.add(Shape::convex_polygon(left_lower, lower_fill, Stroke::NONE));
    painter.add(Shape::convex_polygon(right_lower, lower_fill, Stroke::NONE));
    painter.add(Shape::convex_polygon(left_upper, upper_fill, rim));
    painter.add(Shape::convex_polygon(right_upper, upper_fill, rim));
    painter.line_segment(
        [
            center + vec2(0.0, -size * 0.36),
            center + vec2(0.0, size * 0.42),
        ],
        mk_stroke(
            0.9,
            with_alpha(tp.text_primary, ((alpha as f32) * 0.78) as u8),
        ),
    );
}

/// Theme B 专属：精绘晶莹气泡（半透明海沫水球 + 精致折射泡壁 + 左上月白高光点与内弯月高光弧）。
fn draw_crystal_bubble(painter: &Painter, center: Pos2, radius: f32, tint: Color32, alpha: u8) {
    if radius < 1.2 || alpha < 4 {
        return;
    }
    let a_f = alpha as f32 / 255.0;
    // 外柔光水韵
    painter.circle_filled(center, radius * 1.45, with_alpha(tint, (22.0 * a_f) as u8));
    // 半透明通透泡芯
    painter.circle_filled(center, radius, with_alpha(tint, (34.0 * a_f) as u8));
    // 右下微紫/钴蓝折光
    painter.circle_filled(
        center + vec2(radius * 0.24, radius * 0.26),
        radius * 0.56,
        with_alpha(
            lerp_color(tint, Color32::from_rgb(0x3B, 0x82, 0xF6), 0.5),
            (28.0 * a_f) as u8,
        ),
    );
    // 晶莹泡壁描边
    painter.circle_stroke(
        center,
        radius,
        mk_stroke(
            0.95,
            with_alpha(
                lerp_color(tint, Color32::from_rgb(0xE0, 0xF2, 0xFE), 0.55),
                (178.0 * a_f) as u8,
            ),
        ),
    );
    // 左上内弯月高光弧
    draw_arc_polyline(
        painter,
        center,
        radius * 0.74,
        PI * 1.08,
        PI * 1.46,
        8,
        mk_stroke(
            (radius * 0.16).clamp(0.8, 1.8),
            Color32::from_rgba_unmultiplied(244, 251, 255, (205.0 * a_f) as u8),
        ),
    );
    // 左上月白晶莹高光点
    painter.circle_filled(
        center + vec2(-radius * 0.34, -radius * 0.34),
        (radius * 0.20).clamp(0.9, 3.0),
        Color32::from_rgba_unmultiplied(255, 255, 255, (238.0 * a_f) as u8),
    );
}

/// Theme B 专属：纯矢量可爱跃动小蓝鲸（圆润鲸身 + 翘起分叉尾鳍 + 浅海沫腹纹 + 灵动眼睛 + 头顶水花喷柱）。
fn draw_vector_little_whale(
    painter: &Painter,
    center: Pos2,
    size: f32,
    phase: f32,
    facing: f32,
    color: Color32,
    alpha: u8,
) {
    if size < 3.0 || alpha < 6 {
        return;
    }
    let dir = if facing >= 0.0 { 1.0 } else { -1.0 };
    let a_f = alpha as f32 / 255.0;
    let tail_wag = (phase * 0.85).sin() * size * 0.18;

    // 柔和深海光晕
    painter.circle_filled(center, size * 1.35, with_alpha(color, (36.0 * a_f) as u8));

    // 圆润鲸身（椭圆近似多边形）
    let mut body = Vec::with_capacity(14);
    for i in 0..14 {
        let th = (i as f32 / 14.0) * TAU;
        let rx = size * 0.78;
        let ry = size * 0.50;
        body.push(pos2(center.x + th.cos() * rx, center.y + th.sin() * ry));
    }
    painter.add(Shape::convex_polygon(
        body,
        with_alpha(color, alpha),
        Stroke::NONE,
    ));

    // 浅海沫圆肚腹纹
    let belly_c = center + vec2(dir * size * 0.12, size * 0.22);
    painter.circle_filled(
        belly_c,
        size * 0.32,
        Color32::from_rgba_unmultiplied(219, 234, 254, (190.0 * a_f) as u8),
    );

    // 后方翘起的分叉鲸尾鳍（带灵动摇摆）
    let tail_root = center + vec2(-dir * size * 0.68, size * 0.06);
    let tail_mid = center + vec2(-dir * size * 1.06, -size * 0.16 + tail_wag);
    let fluke_up = tail_mid + vec2(-dir * size * 0.26, -size * 0.38);
    let fluke_dn = tail_mid + vec2(-dir * size * 0.34, size * 0.14);
    painter.add(Shape::convex_polygon(
        vec![tail_root, tail_mid, fluke_up],
        with_alpha(
            lerp_color(color, Color32::from_rgb(0x38, 0xBD, 0xF8), 0.35),
            alpha,
        ),
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![tail_root, tail_mid, fluke_dn],
        with_alpha(color, alpha),
        Stroke::NONE,
    ));

    // 灵动小眼眸 + 眼白高光
    let eye_p = center + vec2(dir * size * 0.34, -size * 0.06);
    painter.circle_filled(
        eye_p,
        (size * 0.11).max(1.2),
        Color32::from_rgba_unmultiplied(10, 20, 42, alpha),
    );
    painter.circle_filled(
        eye_p + vec2(-dir * size * 0.03, -size * 0.03),
        (size * 0.045).max(0.7),
        Color32::from_rgba_unmultiplied(245, 251, 255, alpha),
    );

    // 头顶微水花喷柱（两道优雅分叉水弧 + 水珠）
    let spout_base = center + vec2(dir * size * 0.16, -size * 0.48);
    let spout_col = Color32::from_rgba_unmultiplied(186, 230, 253, (195.0 * a_f) as u8);
    let s_lift = size * (0.38 + 0.10 * (phase * 1.1).sin().abs());
    painter.line_segment(
        [spout_base, spout_base + vec2(-dir * size * 0.18, -s_lift)],
        mk_stroke(1.0, spout_col),
    );
    painter.line_segment(
        [
            spout_base,
            spout_base + vec2(dir * size * 0.20, -s_lift * 0.92),
        ],
        mk_stroke(1.0, spout_col),
    );
    painter.circle_filled(
        spout_base + vec2(-dir * size * 0.22, -s_lift - 1.2),
        (size * 0.08).max(1.0),
        spout_col,
    );
    painter.circle_filled(
        spout_base + vec2(dir * size * 0.24, -s_lift * 0.92 - 1.2),
        (size * 0.08).max(1.0),
        spout_col,
    );
}

fn draw_stage_particles(painter: &Painter, particles: &[StageParticle]) {
    for p in particles {
        let life = 1.0 - (p.age / p.max_age).clamp(0.0, 1.0);
        let alpha = (life * 238.0) as u8;
        let pos = pos2(p.x, p.y);
        match p.kind {
            ParticleKind::Butterfly => {
                draw_butterfly(painter, pos, p.size, p.phase, p.color, alpha)
            }
            ParticleKind::Heart => {
                let c = with_alpha(p.color, alpha);
                let s = p.size * 0.55;
                painter.circle_filled(pos + vec2(-s * 0.55, -s * 0.35), s * 0.62, c);
                painter.circle_filled(pos + vec2(s * 0.55, -s * 0.35), s * 0.62, c);
                painter.add(Shape::convex_polygon(
                    vec![
                        pos + vec2(-s * 1.15, -s * 0.15),
                        pos + vec2(s * 1.15, -s * 0.15),
                        pos + vec2(0.0, s * 1.25),
                    ],
                    c,
                    Stroke::NONE,
                ));
            }
            ParticleKind::Stardust => {
                let c = with_alpha(p.color, alpha);
                crate::ui_kit::paint_radial_glow(
                    painter,
                    pos,
                    p.size * 2.2,
                    p.color,
                    ((alpha as f32) * 0.20) as u8,
                );
                draw_vector_four_star(painter, pos, p.size * 1.15, c);
            }
            ParticleKind::Bubble => {
                draw_crystal_bubble(painter, pos, p.size, p.color, alpha);
            }
            ParticleKind::Whale => {
                let facing = if p.vx >= 0.0 { 1.0 } else { -1.0 };
                draw_vector_little_whale(painter, pos, p.size, p.phase, facing, p.color, alpha);
            }
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() < 1e-6 {
        return 0.0;
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn gaussian(x: f32, mu: f32, sigma: f32) -> f32 {
    let d = (x - mu) / sigma.max(1e-4);
    (-0.5 * d * d).exp()
}

fn cover_uv(rect: Rect, tex_size: Vec2) -> Rect {
    let rw = rect.width().max(1.0);
    let rh = rect.height().max(1.0);
    let tw = tex_size.x.max(1.0);
    let th = tex_size.y.max(1.0);
    let r_aspect = rw / rh;
    let t_aspect = tw / th;
    if t_aspect > r_aspect {
        let keep = (r_aspect / t_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let keep = (t_aspect / r_aspect).clamp(0.1, 1.0);
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

fn mk_stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let k = t.clamp(0.0, 1.0);
    let r = (a.r() as f32 + (b.r() as f32 - a.r() as f32) * k).round() as u8;
    let g = (a.g() as f32 + (b.g() as f32 - a.g() as f32) * k).round() as u8;
    let bl = (a.b() as f32 + (b.b() as f32 - a.b() as f32) * k).round() as u8;
    Color32::from_rgb(r, g, bl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live2d_mesh_topology_is_cached_and_mesh_storage_is_reused() {
        let indices = live2d_mesh_indices();
        assert_eq!(indices.len(), MESH_SLICES * 12);
        assert!(indices.iter().all(|index| *index < ((MESH_SLICES + 1) * 3) as u32));

        let context = egui::Context::default();
        let grid = DeformGrid {
            rows: (0..=MESH_SLICES)
                .map(|row| {
                    let y = row as f32;
                    [pos2(0.0, y), pos2(1.0, y), pos2(2.0, y)]
                })
                .collect(),
            base_rect: Rect::from_min_size(Pos2::ZERO, vec2(2.0, MESH_SLICES as f32)),
        };
        let mut scratch = Vec::new();
        let first = context.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                draw_deformed_grid_texture(
                    ui.painter(),
                    TextureId::default(),
                    &grid,
                    255,
                    &mut scratch,
                    &mut 0,
                );
            });
        });
        let vertex_capacity = scratch[0].vertices.capacity();
        let index_capacity = scratch[0].indices.capacity();
        drop(first);
        let second = context.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                draw_deformed_grid_texture(
                    ui.painter(),
                    TextureId::default(),
                    &grid,
                    255,
                    &mut scratch,
                    &mut 0,
                );
            });
        });
        assert_eq!(scratch[0].vertices.capacity(), vertex_capacity);
        assert_eq!(scratch[0].indices.capacity(), index_capacity);
        assert!(!second.shapes.is_empty());
    }

    #[test]
    fn test_7_spring_nodes_converge_and_lag_smoothly() {
        let mut st = Live2DState::new();
        st.set_pointer_normalized(0.85, -0.45);
        for _ in 0..40 {
            st.step(0.016);
        }
        assert!(st.head_yaw.pos > 0.3, "head_yaw 弹簧应跟随鼠标正偏航");
        assert!(st.head_pitch.pos < -0.1, "head_pitch 弹簧应跟随鼠标俯仰");
        assert!(
            st.hair_lag.pos.abs() > 0.05,
            "hair_lag 二级弹簧应产生耦合跟随"
        );
        assert!(
            st.skirt_lag.pos.abs() > 0.02,
            "skirt_lag 二级弹簧应产生耦合摆动"
        );
    }

    #[test]
    fn test_5_choreographies_multi_stage_progression() {
        for cid in ChoreographyId::ALL {
            let mut st = Live2DState::default();
            st.start_choreography(cid, pos2(400.0, 300.0));
            let first = st.active_choreography().expect("应进入第 1 阶段");
            assert_eq!(first.0, cid);
            assert_eq!(first.1, 1);
            assert_eq!(first.2, 3);

            // 步进至完成全部 3 阶段
            for _ in 0..400 {
                st.tick(0.02);
            }
            assert!(
                st.active_choreography().is_none(),
                "编舞 {:?} 应在总时长结束后优雅收势",
                cid
            );
        }
    }

    #[test]
    fn test_36_slice_deform_grid_topology() {
        let mut st = Live2DState::default();
        st.set_pointer_normalized(0.6, 0.2);
        st.tick(0.02);
        let r = Rect::from_min_size(pos2(200.0, 100.0), vec2(320.0, 520.0));
        let grid = build_36_slice_deform_grid(r, &st, 1.25);
        assert_eq!(grid.rows.len(), MESH_SLICES + 1);
        for row in &grid.rows {
            assert!(row[0].x < row[1].x && row[1].x < row[2].x);
        }
    }

    #[test]
    fn test_zero_tofu_characters_in_live2d_texts() {
        let forbidden = ['✦', '✧', '⌕', '🛡', '🦋', '🌌', '↻', '⚡', '♥', '♡'];
        for act in Live2DAction::ALL {
            for ch in forbidden {
                assert!(!act.default_speech().contains(ch));
                assert!(!act.label_zh().contains(ch));
            }
        }
        for cid in ChoreographyId::ALL {
            for ch in forbidden {
                assert!(!cid.label_zh().contains(ch));
            }
            for step in cid.steps() {
                for ch in forbidden {
                    assert!(!step.speech.contains(ch));
                }
            }
        }
    }

    #[test]
    fn test_avatar_picker_state_and_headless_render() {
        let mut st = Live2DState::default();
        assert!(!st.avatar_picker_open);
        assert_eq!(st.active_avatar_id, "default");
        assert!(st.available_avatars.is_empty());
        assert!(st.pending_select_avatar.is_none());

        let resp = AvatarsListResponse {
            ok: true,
            active_id: "aurora-mage".to_string(),
            stage_mode: "live2d".to_string(),
            avatars: vec![
                AvatarInfo {
                    id: "default".to_string(),
                    name: "墨曜月灵".to_string(),
                    subtitle: "默认原生守护".to_string(),
                    kind: "layered-2d".to_string(),
                    builtin: true,
                    ..Default::default()
                },
                AvatarInfo {
                    id: "aurora-mage".to_string(),
                    name: "极光星使".to_string(),
                    subtitle: "自定义导入形象".to_string(),
                    kind: "live2d".to_string(),
                    builtin: false,
                    ..Default::default()
                },
            ],
            error: None,
        };
        st.apply_avatars_list(&resp);
        assert_eq!(st.available_avatars.len(), 2);
        assert_eq!(st.active_avatar_id, "aurora-mage");

        // 展开形象选择浮窗并执行无头渲染，验证零 panic 且生成图元
        st.avatar_picker_open = true;
        let mut bank = Live2DTextureBank::new(None);
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_live2d_stage(ui, &mut st, &mut bank, 1.5, 0.016, None);
            });
        });
        assert!(!out.shapes.is_empty());

        st.pending_select_avatar = Some("default".to_string());
        assert_eq!(st.take_pending_avatar_select().as_deref(), Some("default"));
        assert!(st.take_pending_avatar_select().is_none());
    }

    #[test]
    fn test_dual_theme_asset_discovery_and_sync_theme_switch() {
        use crate::theme::set_active_theme;

        // 1. 验证四界官方主题磁盘资产（5 态透明立绘 + 四界专属 2048×1152 高定 WebP 背景）可被自动探测
        let a_assets = discover_theme_assets(None, ThemeId::AstralLiquidGlass);
        let c_assets = discover_theme_assets(None, ThemeId::NeoCeladonEditorial);
        let k_assets = discover_theme_assets(None, ThemeId::KineticMonolith);
        let b_assets = discover_theme_assets(None, ThemeId::DeepSeekWhale);
        assert!(
            a_assets.backdrop.as_ref().is_some_and(|p| {
                p.is_file()
                    && (p.ends_with("backdrop-2k.webp") || p.ends_with("bg-astral-study-v22.webp"))
            }),
            "应探测到星穹液璃书房舞台背景: {:?}",
            a_assets.backdrop
        );
        assert!(
            c_assets.backdrop.as_ref().is_some_and(|p| {
                p.is_file()
                    && (p.ends_with("backdrop-2k.webp")
                        || p.ends_with("bg-celadon-editorial-v22.webp"))
            }),
            "应探测到天青宋韵编辑部舞台背景: {:?}",
            c_assets.backdrop
        );
        assert!(
            k_assets.backdrop.as_ref().is_some_and(|p| {
                p.is_file()
                    && (p.ends_with("backdrop-2k.webp")
                        || p.ends_with("bg-kinetic-monolith-v22.webp"))
            }),
            "应探测到玄曜棱镜舞台背景: {:?}",
            k_assets.backdrop
        );
        assert!(
            b_assets.backdrop.as_ref().is_some_and(|p| {
                p.is_file()
                    && (p.ends_with("backdrop-2k.webp") || p.ends_with("bg-deep-whale-v22.webp"))
            }),
            "应探测到深海鲸歌舞台背景: {:?}",
            b_assets.backdrop
        );
        assert!(
            a_assets.poses.contains_key("open"),
            "Theme A 应探测到七曜高定主立绘 open"
        );
        assert!(
            b_assets.pose_count() >= 5,
            "Theme B 至少应探测到 5 态官方透明立绘"
        );
        for slot in ["open", "blink", "talk", "think", "happy"] {
            assert!(
                b_assets.poses.contains_key(slot),
                "Theme B 应包含 {slot} 态立绘"
            );
        }
        for th in ThemeId::ALL {
            let th_assets = discover_theme_assets(None, th);
            if th != ThemeId::EndfieldIndustrial {
                assert!(
                    th_assets.backdrop.as_ref().is_some_and(|p| p.is_file()),
                    "七曜主题 {:?} 必须命中有效舞台底图",
                    th
                );
            }
            assert!(
                th_assets.poses.contains_key("open"),
                "七曜主题 {:?} 必须命中有效舞台主立绘",
                th
            );
        }

        // 2. 验证 Live2DState::sync_theme 双主题无缝切换 + 300ms 光学过渡 + 专属粒子换场
        let mut st = Live2DState::default();
        assert_eq!(st.active_theme, ThemeId::AstralLiquidGlass);
        st.sync_theme(ThemeId::DeepSeekWhale);
        assert_eq!(st.active_theme, ThemeId::DeepSeekWhale);
        assert_eq!(st.prev_theme, ThemeId::AstralLiquidGlass);
        assert_eq!(st.theme_transition, 0.0);
        assert_eq!(st.active_avatar_id, "deepseek-whale");
        assert!(
            st.particles.iter().any(|p| p.kind == ParticleKind::Bubble),
            "切至深海鲸歌应触发晶莹气泡换场粒子"
        );
        assert!(
            st.particles.iter().any(|p| p.kind == ParticleKind::Whale),
            "切至深海鲸歌应触发矢量小蓝鲸换场粒子"
        );

        // 300ms (15 * 0.02s) 完成平滑过渡
        for _ in 0..16 {
            st.tick(0.02);
        }
        assert!(st.theme_transition >= 0.99);

        // 切回 Theme A（墨曜蝶影）
        st.sync_theme(ThemeId::AstralLiquidGlass);
        assert_eq!(st.active_theme, ThemeId::AstralLiquidGlass);
        assert_eq!(st.active_avatar_id, "yanqing-obsidian");
        assert!(
            st.particles
                .iter()
                .any(|p| p.kind == ParticleKind::Butterfly),
            "切回墨曜蝶影应触发蓝紫晶蝶换场粒子"
        );

        // 兼容 switch_avatar_by_id
        st.switch_avatar_by_id("deepseek-whale");
        assert_eq!(st.active_theme, ThemeId::DeepSeekWhale);
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_natural_blink_and_streaming_lip_sync_state_machines() {
        // 1. 验证自然随机眨眼在 2.8–5.2s 窗口内自然触发，并形成完整 135ms 闭眼→睁眼曲线
        let mut st = Live2DState::default();
        let mut max_blink = 0.0_f32;
        let mut blink_cycles = 0usize;
        let mut was_blinking = false;
        for _ in 0..600 {
            st.tick(0.02); // 累计 12 秒，必出现 2 次以上自然眨眼
            if st.blink_val > max_blink {
                max_blink = st.blink_val;
            }
            let now_blinking = st.blink_val > 0.25;
            if now_blinking && !was_blinking {
                blink_cycles += 1;
            }
            was_blinking = now_blinking;
        }
        assert!(max_blink > 0.85, "自然眨眼峰值应平滑接近闭眼: {max_blink}");
        assert!(
            blink_cycles >= 2,
            "12 秒内应至少自然眨眼 2 次: {blink_cycles}"
        );

        // 2. 验证流式说话实时口型驱动：开启时多频柔和开合，关闭后丝滑回零
        let mut talk_st = Live2DState::default();
        talk_st.talk_until = 0.0;
        let mut max_mouth = 0.0_f32;
        let mut min_active_mouth = 1.0_f32;
        for step in 0..80 {
            let energy = 0.45 + 0.45 * ((step as f32 * 0.2).sin().abs());
            talk_st.drive_streaming_lip_sync(true, energy, 0.02);
            max_mouth = max_mouth.max(talk_st.mouth_val);
            if step > 10 {
                min_active_mouth = min_active_mouth.min(talk_st.mouth_val);
            }
        }
        assert!(
            max_mouth > 0.35,
            "流式说话时口型开合度应有明显表达: {max_mouth}"
        );
        assert!(
            max_mouth - min_active_mouth > 0.08,
            "流式口型应有自然语调起伏而非死板定值"
        );
        for _ in 0..60 {
            talk_st.drive_streaming_lip_sync(false, 0.0, 0.02);
        }
        assert!(
            talk_st.mouth_val < 0.02,
            "停止说话后口型应自然闭合归零: {}",
            talk_st.mouth_val
        );

        // 3. 验证无鼠标时视线通过阻尼平滑自然回正
        let mut gaze_st = Live2DState::default();
        gaze_st.set_pointer_normalized(0.9, -0.5);
        for _ in 0..25 {
            gaze_st.tick(0.02);
        }
        assert!(gaze_st.look_x > 0.5);
        gaze_st.pointer_in_stage = false;
        for _ in 0..320 {
            gaze_st.tick(0.02); // > 6 秒，触发空闲回正
        }
        assert!(
            gaze_st.look_x.abs() < 0.15 && gaze_st.look_y.abs() < 0.15,
            "鼠标离场后视线应柔和回正: ({}, {})",
            gaze_st.look_x,
            gaze_st.look_y
        );
    }

    #[test]
    fn test_proactive_memory_cue_and_dual_theme_headless_render_and_no_tofu() {
        use crate::theme::set_active_theme;
        use crate::ui_kit::check_text_no_tofu_symbols;

        // 1. 零豆腐块全面覆盖双主题文案
        for theme in ThemeId::ALL {
            assert!(check_text_no_tofu_symbols(theme.display_name()));
            assert!(check_text_no_tofu_symbols(theme.subtitle()));
            for act in Live2DAction::ALL {
                assert!(check_text_no_tofu_symbols(act.label_for_theme(theme)));
                assert!(check_text_no_tofu_symbols(act.speech_for_theme(theme)));
            }
        }

        // 2. 双主题 HMM 线索递送特效差异化 + 1280x760 & 1920x1080 无头渲染验证
        let ctx = egui::Context::default();
        let mut bank = Live2DTextureBank::new(None);

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let mut st = Live2DState::default();
            st.sync_theme(theme);
            st.particles.clear();
            st.trigger_proactive_memory(
                "双主题视觉验收记忆",
                "点击展开 ECHO 图谱上下文原文",
                Some("log:demo#seq=42".to_string()),
            );
            assert!(st.proactive_cue.is_some());
            match theme {
                ThemeId::AbyssalBiolume => {
                    assert!(st.particles.iter().any(|p| p.kind == ParticleKind::Whale));
                    assert!(st.particles.iter().any(|p| p.kind == ParticleKind::Bubble));
                }
                _ => {
                    assert!(st
                        .particles
                        .iter()
                        .any(|p| p.kind == ParticleKind::Butterfly));
                }
            }

            // 验证鲸尾与呆毛网格拓扑在 Theme B 下仍 100% 严格有序（无翻转）
            st.tick(0.02);
            let r = Rect::from_min_size(pos2(200.0, 80.0), vec2(360.0, 540.0));
            let grid = build_36_slice_deform_grid(r, &st, 2.35);
            assert_eq!(grid.rows.len(), MESH_SLICES + 1);
            for row in &grid.rows {
                assert!(row[0].x < row[1].x && row[1].x < row[2].x);
            }

            // 1280x760 与 1920x1080 无头渲染验证
            for (w, h) in [(1280.0_f32, 760.0_f32), (1920.0_f32, 1080.0_f32)] {
                let mut raw = egui::RawInput::default();
                raw.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)));
                st.show_hotspot_hints = true;
                st.drive_streaming_lip_sync(true, 0.72, 0.016);
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_live2d_stage(
                            ui,
                            &mut st,
                            &mut bank,
                            2.4,
                            0.016,
                            Some(GalaxyDimension::Echo),
                        );
                    });
                });
                assert!(
                    !out.shapes.is_empty(),
                    "主题 {:?} 在 {w}x{h} 下无头渲染应生成有效图元",
                    theme
                );
            }
        }

        // 还原默认主题避免影响其他并发单测
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_h2_show_bubble_silent_never_pushes_talk_until_or_fake_mouth() {
        let mut st = Live2DState::default();
        st.talk_until = 0.0;
        st.mouth_val = 0.0;
        st.streaming_speaking = false;

        st.show_bubble_silent("已停止试声对口型。", 2.2);
        assert!(st.speech.is_some(), "静默气泡应正常展示文本");
        assert_eq!(
            st.talk_until, 0.0,
            "show_bubble_silent 绝不得推高 talk_until"
        );

        for _ in 0..30 {
            st.tick(0.016);
        }
        assert_eq!(
            st.mouth_val, 0.0,
            "停播后仅展示静默气泡期间 mouth_val 必须保持 0，绝不反抢假张嘴"
        );
    }

    #[test]
    fn test_h3_and_l5_stage_dock_and_action_bar_zero_overlap_across_viewports() {
        // 1. 伴随态（320 / 340 / 365 / 380 / 480px）：三枚按钮严格单行排布、互不重叠、绝不折行至 bottom - 140
        for w in [320.0_f32, 340.0, 365.0, 380.0, 480.0] {
            let rect = Rect::from_min_size(pos2(0.0, 40.0), vec2(w, 408.0));
            let layout = compute_stage_dock_button_layout(rect, 0.0);
            assert!(
                (layout.choreo_rect.top() - (rect.bottom() - 104.0)).abs() < 0.01
                    && (layout.avatar_rect.top() - layout.choreo_rect.top()).abs() < 0.01
                    && (layout.voice_rect.top() - layout.choreo_rect.top()).abs() < 0.01,
                "宽 {w}px 伴随态三枚按钮必须单行齐平于 bottom - 104，禁止折行到 bottom - 140"
            );
            assert!(layout.choreo_rect.left() >= rect.left() + 8.0);
            assert!(layout.choreo_rect.right() + 4.0 <= layout.avatar_rect.left());
            assert!(layout.avatar_rect.right() + 4.0 <= layout.voice_rect.left());
            assert!(
                layout.voice_rect.right() <= rect.right() - 8.0,
                "宽 {w}px 伴随态试声按钮右缘不得溢出舞台: {:?}",
                layout.voice_rect
            );
            if (w - 320.0).abs() < 0.1 {
                let total_span = layout.voice_rect.right() - layout.choreo_rect.left();
                assert!(
                    total_span <= 292.5,
                    "320px 最小宽下三枚按钮总跨度应 <= 292px，实测 {total_span}"
                );
            }

            // L-5: 7 枚底部动作按钮在 320px / 380px 下全部严格落在 bar_rect 与舞台内，零微溢
            let (bar_rect, pad_x, gap, btn_w) =
                compute_bottom_action_bar_metrics(rect, rect.center().x);
            let last_right = bar_rect.left()
                + pad_x
                + (Live2DAction::ALL.len() - 1) as f32 * (btn_w + gap)
                + btn_w;
            assert!(
                last_right <= bar_rect.right() + 0.5,
                "宽 {w}px 下第 7 动作按钮右缘 ({last_right}) 不得溢出 bar_rect ({})",
                bar_rect.right()
            );
            assert!(
                bar_rect.left() >= rect.left() && bar_rect.right() <= rect.right() + 0.5,
                "宽 {w}px 下 bar_rect 不得溢出舞台: {bar_rect:?}"
            );
        }

        // 1b. 最小伴随态高度 320x308 与标准伴随态 380x408 下展开「切换形象」浮窗，必须与三枚底部按钮零压盖
        for (w, h) in [(320.0_f32, 308.0_f32), (380.0, 408.0), (1024.0, 680.0)] {
            let rect = Rect::from_min_size(pos2(0.0, 40.0), vec2(w, h));
            let layout = compute_stage_dock_button_layout(rect, 0.0);
            let popup_r = compute_avatar_picker_popup_rect(rect, layout.avatar_rect, 320.0);
            assert!(
                popup_r.top() >= rect.top() + 10.0,
                "{w}x{h} 形象浮窗顶边越界: {popup_r:?}"
            );
            assert!(
                popup_r.bottom() <= layout.avatar_rect.top() - 7.9,
                "{w}x{h} 形象浮窗底边({})必须严格高于底部按钮顶边({})至少 8px",
                popup_r.bottom(),
                layout.avatar_rect.top()
            );
            assert!(!popup_r.intersects(layout.choreo_rect));
            assert!(!popup_r.intersects(layout.avatar_rect));
            assert!(!popup_r.intersects(layout.voice_rect));
        }

        // 2. 主窗模式（1024 / 1120 / 1240 / 1360 / 1440 / 1920px，抽屉收起与展开）：
        // 试声与左侧按钮均与中央 soul_six_layer_dock 真实微软雅黑安全包络（总宽 610px / 半宽 305px）零重叠，
        // 且抽屉动画过程（focus_shift 0.0 -> 1.0）连续无瞬移跳变
        for w in [1024.0_f32, 1120.0, 1240.0, 1360.0, 1440.0, 1920.0] {
            let rect = Rect::from_min_size(pos2(0.0, 56.0), vec2(w, 680.0));
            let dock_est = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 83.0),
                vec2(610.0, 38.0),
            );
            let mut prev_voice_x: Option<f32> = None;
            for step in 0..=20 {
                let focus_shift = step as f32 / 20.0;
                let layout = compute_stage_dock_button_layout(rect, focus_shift);
                if let Some(px) = prev_voice_x {
                    assert!(
                        (layout.voice_rect.left() - px).abs() <= 20.0,
                        "宽 {w}px 抽屉动画 focus={focus_shift} 试声按钮发生瞬移: prev={px} -> cur={}",
                        layout.voice_rect.left()
                    );
                }
                prev_voice_x = Some(layout.voice_rect.left());
                assert!(
                    !layout.voice_rect.intersects(dock_est),
                    "宽 {w}px (focus={focus_shift}) 试声按钮 {:?} 与六层 Dock {:?} 发生重叠",
                    layout.voice_rect,
                    dock_est
                );
                assert!(
                    !layout.choreo_rect.intersects(dock_est),
                    "宽 {w}px 剧情连招按钮与六层 Dock 重叠"
                );
                assert!(
                    !layout.avatar_rect.intersects(dock_est),
                    "宽 {w}px 切换形象按钮与六层 Dock 重叠"
                );
                assert!(layout.voice_rect.right() <= rect.right() - 12.0);
                // 与底部热点指引按钮 [bottom - 46, bottom - 16] 垂直无交集
                let hotspot_est = Rect::from_min_size(
                    pos2(rect.right() - 102.0 - 16.0, rect.bottom() - 46.0),
                    vec2(102.0, 30.0),
                );
                assert!(!layout.voice_rect.intersects(hotspot_est));
            }
            // 1920px 宽屏抽屉展开时，试声按钮应避开右侧 344px 抽屉区
            if w >= 1900.0 {
                let open_layout = compute_stage_dock_button_layout(rect, 1.0);
                assert!(open_layout.voice_rect.right() <= rect.right() - 344.0);
            }
        }
    }

    #[test]
    fn test_celadon_light_stage_dock_and_avatar_picker_render() {
        use crate::theme::{apply_theme_for, set_active_theme};

        let mut bank = Live2DTextureBank::new(None);
        let mut soulrig = SoulRigStageController::new(None, None, false);
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            for (choreo_open, avatar_open) in [(true, false), (false, true)] {
                let mut st = Live2DState::default();
                st.show_choreo_bar = choreo_open;
                st.avatar_picker_open = avatar_open;
                st.show_hotspot_hints = true;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_live2d_stage_with_soulrig(
                            ui,
                            &mut st,
                            &mut bank,
                            1.25,
                            0.016,
                            None,
                            Some(&mut soulrig),
                        );
                    });
                });
                assert!(!out.shapes.is_empty());
            }
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn ion_caption_rows_do_not_cover_face_or_dock() {
        for (width, height) in [(960., 493.), (1360., 773.), (1840., 984.)] {
            let r = Rect::from_min_size(pos2(10., 50.), vec2(width, height));
            for shift in [0., 344.] {
                let limits = (r.left() + 170., r.right() - 170. - shift);
                let cue = ion_caption_row(r, r.center().x + 180., limits, true);
                let caption = ion_caption_row(r, r.center().x + 180., limits, false);
                assert!(cue.y - 34. > r.top() + height * 0.45);
                assert!(cue.y + 34. < caption.y - 21.);
                assert!(caption.y + 21. < r.bottom() - 58.);
                assert!(caption.x + 138. <= r.right() - shift);
            }
        }
    }

    #[test]
    fn test_v24_render_stage_and_all_7_theme_left_decks_headless() {
        use crate::theme::{apply_theme_for, set_active_theme};

        let mut bank = Live2DTextureBank::new(None);
        let mut soulrig = SoulRigStageController::new(None, None, false);
        let telem = StageTelemetryContext {
            core_online: true,
            latency_ms: Some(14),
            session_count: 12,
            memory_entries: 4280,
            active_swarms: 2,
            watermark_pct: Some(36.0),
            cache_hit_pct: Some(88.5),
            health: None,
            status: None,
            harnesses: None,
            federation_online: 2,
            federation_peers: 3,
            kernel_ready: true,
            kernel_rows: 12500,
            hmm_top_title: Some("v2.5 星系退役与灵境遥测迁移"),
            latest_note_preview: Some("v2.4 全链路视觉与双光轨诊断联调记录"),
            active_session_title: Some("星穹共研工作台"),
        };
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let mut st = Live2DState::default();
            st.sync_theme(theme);
            for p in &st.particles {
                assert!(
                    p.size <= 5.5,
                    "主题 {:?} 换肤粒子尺寸过大 ({})，禁止出现巨型贴纸圆点",
                    theme,
                    p.size
                );
            }
            for popover_open in [false, true] {
                st.action_popover_open = popover_open;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1360.0, 860.0))),
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_live2d_stage_v24(
                            ui,
                            &mut st,
                            &mut bank,
                            2.4,
                            0.016,
                            None,
                            Some(&mut soulrig),
                            None,
                            1,
                            &telem,
                            None,
                        );
                    });
                });
                assert!(!out.shapes.is_empty());
            }
        }
        set_active_theme(ThemeId::AstralLiquidGlass);
    }

    #[test]
    fn test_issue65_live2d_conserved_crossfade_and_theme_transition_texture_retention() {
        // 1. 守恒底层 Alpha 防止 300ms 换肤与动作交叉淡入期间出现 25% 透明暗闪
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            let under = live2d_conserved_under_alpha(t);
            let combined = t + under * (1.0 - t);
            assert!(
                combined >= 0.96 && combined <= 1.0001,
                "live2d crossfade combined alpha at t={t} must be >= 0.96, got {combined}"
            );
        }
        assert_eq!(live2d_conserved_under_alpha(1.0), 0.0);

        // 2. 主题切换交叉淡入期间（keep_prev = Some(prev)），旧主题纹理槽不得提前释放；淡入结束后立即释放
        let ctx = egui::Context::default();
        let mut bank = Live2DTextureBank::new(None);
        let dummy = ColorImage::new([4, 4], Color32::from_rgb(100, 140, 220));
        let prev_tex = ctx.load_texture("prev_starcat_bg", dummy.clone(), TextureOptions::LINEAR);
        let cur_tex = ctx.load_texture("cur_p3r_bg", dummy, TextureOptions::LINEAR);

        let prev_idx = theme_slot(ThemeId::GeminiStarcat);
        let cur_idx = theme_slot(ThemeId::P3rReload);
        bank.theme_loaded[prev_idx] = true;
        bank.theme_backdrops[prev_idx] = Some(prev_tex);
        bank.theme_loaded[cur_idx] = true;
        bank.theme_backdrops[cur_idx] = Some(cur_tex);

        bank.release_inactive_theme_textures_keeping(ThemeId::P3rReload, Some(ThemeId::GeminiStarcat));
        assert!(
            bank.theme_backdrops[prev_idx].is_some(),
            "交叉淡入进行中必须保留 prev_theme 背景纹理，避免 300ms 暗底闪屏"
        );
        assert!(bank.theme_backdrops[cur_idx].is_some());

        bank.release_inactive_theme_textures_keeping(ThemeId::P3rReload, None);
        assert!(
            bank.theme_backdrops[prev_idx].is_none(),
            "交叉淡入完成后必须及时释放非当前主题背景纹理"
        );
        assert!(bank.theme_backdrops[cur_idx].is_some());
    }
}
