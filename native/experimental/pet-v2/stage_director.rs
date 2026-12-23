//! 纯 Rust 四层情绪导演引擎与受控随机动作编排器（Phase 4 核心底座）。
//!
//! 设计红线：
//! 1. 双机位弹性舞台（`StageMode`）仅由用户显式开关切换，绝不用启发式算法乱猜；
//! 2. 情绪识别输入必须经过 `sanitize_for_emotion` 严格净化，彻底剥离代码、工具回执、堆栈与宿主时间注入；
//! 3. 四层解耦调音台（双段零延迟识别 → V/A 二维临界阻尼状态机 → 去重随机动作池 + 有界抖动 + 平滑底噪 → 抽象参数帧），
//!    与底层 Live2D 模型格式彻底解耦，待外部绑骨工作流接入后仅需实现 `ModelParameterAdapter` 映射表即可驱动；
//! 4. 零外部 crate 依赖（内置确定性 `SplitMix64` PRNG 与 1D Hermite 平滑噪声），可 100% 离线复现与单测。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 双机位弹性舞台模式：严格由用户显式开关/快捷键指定，禁止算法隐式猜测切换。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StageMode {
    /// 杂谈直播态：角色居中 C 位大画面，动作与表情幅度 100% 充分表现
    #[default]
    TalkLive,
    /// 工作投屏态：角色画中画缩居角落，主画面投屏代码/文档，动作幅度微敛防干扰阅读
    WorkScreenShare,
    /// 极简传统态：退回常规对话窗，仅维持轻量待机
    Classic,
}

impl StageMode {
    pub fn motion_scale(self) -> f32 {
        match self {
            Self::TalkLive => 1.0,
            Self::WorkScreenShare => 0.72,
            Self::Classic => 0.45,
        }
    }
}

/// 桌宠双脑运行模式：严格由用户显式按钮切换，绝不通过启发式猜测自动切换。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BrainModeKind {
    /// 路线 A：轻伴随前台 + 后台委派（默认）
    #[default]
    RouteA,
    /// 路线 B：专注附身（直连指定主会话，完整推理能力）
    RouteB,
}

impl BrainModeKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::RouteA => "route_a",
            Self::RouteB => "route_b",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::RouteA => "伴聊",
            Self::RouteB => "专注",
        }
    }

    pub fn from_str_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "route_b" | "routeb" | "focus" | "attached" => Self::RouteB,
            _ => Self::RouteA,
        }
    }

    /// 返回未来绑骨工作流可消费的仪式感切换提示（Rig Cue），与占位渲染彻底解耦。
    pub fn rig_ceremony_cue(self) -> &'static str {
        match self {
            Self::RouteB => "switch_to_focus_ceremony",
            Self::RouteA => "switch_to_companion_ceremony",
        }
    }
}

/// Phase 3：双脑模式显式切换仪式感方向（进入专注 / 退回伴随）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeTransitionDirection {
    EnterFocus,
    LeaveFocus,
}

/// 桌宠双脑显式切换时的过渡动画元数据（解耦外部 Live2D 绑骨工作流的仪式感切换动画）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeTransition {
    pub from_mode: BrainModeKind,
    pub to_mode: BrainModeKind,
    /// 过渡进度 `0.0..=1.0`
    pub progress: f32,
    /// 过渡总时长（秒）
    pub duration_sec: f32,
    /// 绑骨动画触发提示（例如 `"switch_to_focus_ceremony"` / `"switch_to_companion_ceremony"`）
    pub rig_cue: Option<String>,
}

impl ModeTransition {
    #[allow(dead_code)]
    pub fn direction(&self) -> ModeTransitionDirection {
        match self.to_mode {
            BrainModeKind::RouteB => ModeTransitionDirection::EnterFocus,
            BrainModeKind::RouteA => ModeTransitionDirection::LeaveFocus,
        }
    }

    pub fn eased_progress(&self) -> f32 {
        let t = if self.progress.is_finite() {
            self.progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        t * t * (3.0 - 2.0 * t)
    }

    #[allow(dead_code)]
    pub fn is_finished(&self) -> bool {
        !self.progress.is_finite() || self.progress >= 1.0
    }

    #[allow(dead_code)]
    pub fn ceremony_frame(&self) -> ModeTransitionCeremonyFrame {
        ModeTransitionCeremonyFrame::from_transition(self)
    }
}

/// Phase 3：纯函数解耦的双脑模式切换仪式感单帧参数（同时驱动当前 2.5D 渲染与未来绑骨插件）。
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub struct ModeTransitionCeremonyFrame {
    pub direction: ModeTransitionDirection,
    pub rig_cue: String,
    /// 原始线性进度 `0.0..=1.0`
    pub progress: f32,
    /// smoothstep 缓动进度 `0.0..=1.0`
    pub eased: f32,
    /// 钟形包络 `(eased * PI).sin().clamp(0.0, 1.0)`（起止为 0、中点峰值 1）
    pub envelope: f32,
    /// 角色整体呼吸/锁定微缩放系数
    pub scale_pulse: f32,
    /// 角色垂直重心偏移（像素，正值微沉、负值轻盈上浮）
    pub body_lift_px: f32,
    /// 头部点头角（度）
    pub head_nod_deg: f32,
    /// 头部侧倾角（度）
    pub head_roll_deg: f32,
    /// 仪式感星环归一化半径（EnterFocus 1.25 -> 0.52 收敛；LeaveFocus 0.48 -> 1.32 舒展）
    pub aura_ring_radius_norm: f32,
    /// 仪式感星环不透明度 `0.0..=0.72`
    pub aura_ring_alpha: f32,
}

impl ModeTransitionCeremonyFrame {
    #[allow(dead_code)]
    pub fn from_transition(tr: &ModeTransition) -> Self {
        let direction = tr.direction();
        let progress = if tr.progress.is_finite() {
            tr.progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let eased = tr.eased_progress();
        let pi = std::f32::consts::PI;
        let env = (eased * pi).sin().clamp(0.0, 1.0);
        let rig_cue = tr
            .rig_cue
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| tr.to_mode.rig_ceremony_cue().to_string());

        let (scale_pulse, body_lift_px, head_nod_deg, head_roll_deg, aura_ring_radius_norm) =
            match direction {
                ModeTransitionDirection::EnterFocus => {
                    let wave2 = (2.0 * pi * eased).sin();
                    (
                        1.0 - 0.025 * env + 0.018 * wave2,
                        4.5 * env + 2.5 * wave2,
                        -5.2 * env,
                        3.2 * env,
                        1.25 + (0.52 - 1.25) * eased,
                    )
                }
                ModeTransitionDirection::LeaveFocus => (
                    1.0 + 0.028 * env,
                    -8.0 * env,
                    3.4 * env,
                    -4.4 * env,
                    0.48 + (1.32 - 0.48) * eased,
                ),
            };

        Self {
            direction,
            rig_cue,
            progress,
            eased,
            envelope: env,
            scale_pulse,
            body_lift_px,
            head_nod_deg,
            head_roll_deg,
            aura_ring_radius_norm,
            aura_ring_alpha: (env * 0.72).clamp(0.0, 0.72),
        }
    }
}

/// 精炼的 10 类管人杂谈基础情绪（高辨识度、彼此边界清晰）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EmotionKind {
    #[default]
    Neutral,
    Happy,
    Tease,
    Warm,
    Think,
    Curious,
    Shock,
    Shy,
    Pout,
    Sleepy,
}

impl EmotionKind {
    pub const ALL: [EmotionKind; 10] = [
        EmotionKind::Neutral,
        EmotionKind::Happy,
        EmotionKind::Tease,
        EmotionKind::Warm,
        EmotionKind::Think,
        EmotionKind::Curious,
        EmotionKind::Shock,
        EmotionKind::Shy,
        EmotionKind::Pout,
        EmotionKind::Sleepy,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Happy => "happy",
            Self::Tease => "tease",
            Self::Warm => "warm",
            Self::Think => "think",
            Self::Curious => "curious",
            Self::Shock => "shock",
            Self::Shy => "shy",
            Self::Pout => "pout",
            Self::Sleepy => "sleepy",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Neutral => "平静",
            Self::Happy => "开心",
            Self::Tease => "调侃坏笑",
            Self::Warm => "温柔关切",
            Self::Think => "思索琢磨",
            Self::Curious => "好奇倾听",
            Self::Shock => "惊讶",
            Self::Shy => "害羞",
            Self::Pout => "轻嗔吐槽",
            Self::Sleepy => "困倦慵懒",
        }
    }

    /// 解析 `[e:...]` 与旧版 `[act:...]` 情绪/动作标签别名（同时兼容中文情绪名供调参覆盖使用）
    pub fn from_tag_alias(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let s = trimmed.to_ascii_lowercase();
        match s.as_str() {
            "neutral" | "idle" | "calm" | "normal" => Some(Self::Neutral),
            "happy" | "joy" | "smile" | "laugh" | "cheer" | "butterfly" | "whale" | "excited" => {
                Some(Self::Happy)
            }
            "tease" | "smug" | "smirk" | "joke" | "playful" | "cheeky" | "sarcastic" => {
                Some(Self::Tease)
            }
            "warm" | "care" | "comfort" | "gentle" | "soft" | "empathy" | "love" => {
                Some(Self::Warm)
            }
            "think" | "thinking" | "focus" | "ponder" | "serious" | "work" => Some(Self::Think),
            "curious" | "question" | "wonder" | "listen" | "interested" => Some(Self::Curious),
            "shock" | "surprise" | "surprised" | "alert" | "warn" | "wow" | "gasp" => {
                Some(Self::Shock)
            }
            "shy" | "blush" | "bashful" | "embarrassed" => Some(Self::Shy),
            "pout" | "annoyed" | "hmph" | "grumpy" | "complaint" | "sad" | "cry" => {
                Some(Self::Pout)
            }
            "sleepy" | "tired" | "yawn" | "drowsy" | "late" => Some(Self::Sleepy),
            _ => match trimmed {
                "平静" => Some(Self::Neutral),
                "开心" | "高兴" | "快乐" => Some(Self::Happy),
                "调侃" | "调侃坏笑" | "坏笑" => Some(Self::Tease),
                "温柔" | "温柔关切" | "关切" | "温暖" => Some(Self::Warm),
                "思索" | "思索琢磨" | "思考" => Some(Self::Think),
                "好奇" | "好奇倾听" => Some(Self::Curious),
                "惊讶" | "震惊" => Some(Self::Shock),
                "害羞" | "脸红" => Some(Self::Shy),
                "轻嗔" | "轻嗔吐槽" | "吐槽" | "委屈" => Some(Self::Pout),
                "困倦" | "困倦慵懒" | "犯困" | "慵懒" => Some(Self::Sleepy),
                _ => None,
            },
        }
    }

    /// 情绪固有的基础活力系数（用于联动动作随机幅度区间的天然基准）
    pub fn liveliness_factor(self) -> f32 {
        match self {
            Self::Shock => 1.08,
            Self::Happy => 1.06,
            Self::Tease => 1.04,
            Self::Curious => 1.01,
            Self::Pout => 0.99,
            Self::Shy => 0.95,
            Self::Warm => 0.92,
            Self::Think => 0.89,
            Self::Sleepy => 0.83,
            Self::Neutral => 0.84,
        }
    }

    /// 情绪在二维连续情感空间中的标准锚点 `(Valence ∈ [-1, 1], Arousal ∈ [0, 1])`
    pub fn valence_arousal_anchor(self) -> (f32, f32) {
        match self {
            Self::Neutral => (0.00, 0.18),
            Self::Happy => (0.86, 0.74),
            Self::Tease => (0.58, 0.62),
            Self::Warm => (0.66, 0.34),
            Self::Think => (0.04, 0.42),
            Self::Curious => (0.28, 0.56),
            Self::Shock => (-0.08, 0.92),
            Self::Shy => (0.46, 0.58),
            Self::Pout => (-0.44, 0.56),
            Self::Sleepy => (-0.04, 0.08),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmotionSource {
    /// 倾听预热期（用户发完、模型首字前的 0 Token 轻幅第一反应，上限 0.35）
    ListenerPreheat,
    /// 主模型流式说话期句内微标记 `[e:emotion,intensity]`（精准主力）
    InlineTag,
    /// 句尾标点/口语韵律兜底补帧（低幅防僵硬）
    ProsodyFallback,
    /// 外部显式事件（如系统提醒、摸头互动）
    ExplicitEvent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionSignal {
    pub emotion: EmotionKind,
    /// 情绪强度 `0.0..=1.0`
    pub intensity: f32,
    pub source: EmotionSource,
    /// 识别置信度 `0.0..=1.0`
    pub confidence: f32,
}

impl EmotionSignal {
    pub fn new(
        emotion: EmotionKind,
        intensity: f32,
        source: EmotionSource,
        confidence: f32,
    ) -> Self {
        Self {
            emotion,
            intensity: intensity.clamp(0.0, 1.0),
            source,
            confidence: confidence.clamp(0.0, 1.0),
        }
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// 个性化调参倾向档案（跨用户/跨底模校准 + 分情绪灵敏度联动动作随机区间）
// ──────────────────────────────────────────────────────────────────────────────

/// 面向普通用户的 5 档调参倾向预设，决定不同情绪的默认灵敏度分配与演出活力基调。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TuningBiasPreset {
    /// 均衡自然：日常杂谈与工作兼顾，情绪识别与动作幅度最稳健
    #[default]
    Balanced,
    /// 活泼外向：管人直播强演出，放大开心/调侃/惊讶/好奇灵敏度与动作随机上限
    Lively,
    /// 温柔治愈：轻声陪伴感，放大温柔/害羞/慵懒灵敏度，收敛突兀动作并延长温暖余韵
    Gentle,
    /// 灵动傲娇：爱接梗吐槽反差，突出调侃/轻嗔/害羞的灵动表现
    Tsundere,
    /// 沉静克制：高专注效率搭档，整体收敛晃动幅度，突出思索与温和关切
    Calm,
}

impl TuningBiasPreset {
    pub fn code(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Lively => "lively",
            Self::Gentle => "gentle",
            Self::Tsundere => "tsundere",
            Self::Calm => "calm",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Balanced => "均衡自然",
            Self::Lively => "活泼外向",
            Self::Gentle => "温柔治愈",
            Self::Tsundere => "灵动傲娇",
            Self::Calm => "沉静克制",
        }
    }

    pub fn from_alias(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        match trimmed.to_ascii_lowercase().as_str() {
            "balanced" | "default" | "normal" | "均衡" | "均衡自然" => Some(Self::Balanced),
            "lively" | "energetic" | "vtuber" | "active" | "活泼" | "活泼外向" => Some(Self::Lively),
            "gentle" | "warm" | "soft" | "healing" | "温柔" | "温柔治愈" => Some(Self::Gentle),
            "tsundere" | "playful" | "cheeky" | "傲娇" | "灵动傲娇" => Some(Self::Tsundere),
            "calm" | "quiet" | "focus" | "沉静" | "沉静克制" | "克制" => Some(Self::Calm),
            _ => None,
        }
    }

    /// 不同调参倾向在真实语料上期望的有效情绪命中率健康区间 `(min_rate, max_rate)`
    pub fn target_hit_rate_band(self) -> (f32, f32) {
        match self {
            Self::Balanced => (0.38, 0.62),
            Self::Lively => (0.48, 0.72),
            Self::Gentle => (0.35, 0.58),
            Self::Tsundere => (0.44, 0.68),
            Self::Calm => (0.25, 0.45),
        }
    }
}

/// 9 类非平静情绪的独立灵敏度倍率（`0.30..=2.00`，默认 `1.0`）。
///
/// 灵敏度双向生效：
/// 1. 识别层：放大/抑制该情绪的口语与标点触发得分；
/// 2. 动作层：直接把该情绪的动作幅度随机区间上移或收敛（更活泼的情绪随机区间落在更大数值上）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionSensitivityMap {
    #[serde(default = "default_one")]
    pub happy: f32,
    #[serde(default = "default_one")]
    pub tease: f32,
    #[serde(default = "default_one")]
    pub warm: f32,
    #[serde(default = "default_one")]
    pub think: f32,
    #[serde(default = "default_one")]
    pub curious: f32,
    #[serde(default = "default_one")]
    pub shock: f32,
    #[serde(default = "default_one")]
    pub shy: f32,
    #[serde(default = "default_one")]
    pub pout: f32,
    #[serde(default = "default_one")]
    pub sleepy: f32,
}

fn default_one() -> f32 {
    1.0
}

impl Default for EmotionSensitivityMap {
    fn default() -> Self {
        Self {
            happy: 1.0,
            tease: 1.0,
            warm: 1.0,
            think: 1.0,
            curious: 1.0,
            shock: 1.0,
            shy: 1.0,
            pout: 1.0,
            sleepy: 1.0,
        }
    }
}

impl EmotionSensitivityMap {
    pub fn for_preset(preset: TuningBiasPreset) -> Self {
        match preset {
            TuningBiasPreset::Balanced => Self::default(),
            TuningBiasPreset::Lively => Self {
                happy: 1.35,
                tease: 1.28,
                warm: 1.05,
                think: 0.90,
                curious: 1.20,
                shock: 1.25,
                shy: 1.05,
                pout: 1.10,
                sleepy: 0.85,
            },
            TuningBiasPreset::Gentle => Self {
                happy: 1.08,
                tease: 0.85,
                warm: 1.38,
                think: 1.05,
                curious: 1.00,
                shock: 0.72,
                shy: 1.22,
                pout: 0.80,
                sleepy: 1.18,
            },
            TuningBiasPreset::Tsundere => Self {
                happy: 1.05,
                tease: 1.38,
                warm: 0.95,
                think: 0.92,
                curious: 1.05,
                shock: 1.12,
                shy: 1.32,
                pout: 1.35,
                sleepy: 0.85,
            },
            TuningBiasPreset::Calm => Self {
                happy: 0.88,
                tease: 0.78,
                warm: 1.12,
                think: 1.22,
                curious: 1.05,
                shock: 0.62,
                shy: 0.75,
                pout: 0.72,
                sleepy: 0.92,
            },
        }
    }

    pub fn get(&self, emotion: EmotionKind) -> f32 {
        let v = match emotion {
            EmotionKind::Neutral => 1.0,
            EmotionKind::Happy => self.happy,
            EmotionKind::Tease => self.tease,
            EmotionKind::Warm => self.warm,
            EmotionKind::Think => self.think,
            EmotionKind::Curious => self.curious,
            EmotionKind::Shock => self.shock,
            EmotionKind::Shy => self.shy,
            EmotionKind::Pout => self.pout,
            EmotionKind::Sleepy => self.sleepy,
        };
        if v.is_finite() {
            v.clamp(0.30, 2.00)
        } else {
            1.0
        }
    }

    pub fn set(&mut self, emotion: EmotionKind, val: f32) {
        let clamped = if val.is_finite() {
            val.clamp(0.30, 2.00)
        } else {
            1.0
        };
        match emotion {
            EmotionKind::Neutral => {}
            EmotionKind::Happy => self.happy = clamped,
            EmotionKind::Tease => self.tease = clamped,
            EmotionKind::Warm => self.warm = clamped,
            EmotionKind::Think => self.think = clamped,
            EmotionKind::Curious => self.curious = clamped,
            EmotionKind::Shock => self.shock = clamped,
            EmotionKind::Shy => self.shy = clamped,
            EmotionKind::Pout => self.pout = clamped,
            EmotionKind::Sleepy => self.sleepy = clamped,
        }
    }

    pub fn clamp_all(&mut self) {
        for &e in &EmotionKind::ALL[1..] {
            let v = self.get(e);
            self.set(e, v);
        }
    }
}

/// 单类情绪经过灵敏度与活力基线映射后的专属动作随机参数包络区间。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionMotionEnvelopeBand {
    /// 动作随机幅度下界（默认约 `0.80`，高灵敏活泼情绪自动抬高）
    pub amp_min: f32,
    /// 动作随机幅度上界（默认约 `1.22`，高灵敏活泼情绪自动抬高且硬钳位 `<= 1.62` 防穿模）
    pub amp_max: f32,
    /// 动作持续时长倍率（高灵敏活泼情绪更轻快 `~0.86x`，低灵敏温柔/沉静更舒缓 `~1.15x`）
    pub duration_scale: f32,
}

/// 可持久化、可按用户语料自动校准的完整情绪导演参数档案（`emotion-profile.json`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionTuningProfile {
    #[serde(default = "default_profile_version")]
    pub version: u32,
    #[serde(default)]
    pub preset: TuningBiasPreset,
    #[serde(default)]
    pub emotion_sensitivities: EmotionSensitivityMap,
    /// 普通自然语言触发情绪的最低得分门槛（默认 `0.40`，范围 `0.24..=0.72`）
    #[serde(default = "default_base_threshold")]
    pub base_trigger_threshold: f32,
    /// 工程/技术汇报语境下的高门槛（默认 `0.65`，范围 `0.48..=0.92`）
    #[serde(default = "default_eng_threshold")]
    pub engineering_trigger_threshold: f32,
    /// 倾听预热期（模型首字前）强度上限（默认 `0.35`，范围 `0.20..=0.52`）
    #[serde(default = "default_listener_cap")]
    pub listener_intensity_cap: f32,
    /// 助手无内联标签时句尾韵律补帧上限（默认 `0.30`，范围 `0.18..=0.50`）
    #[serde(default = "default_prosody_cap")]
    pub prosody_fallback_cap: f32,
    /// 全局动作幅度基准系数（默认 `1.00`，范围 `0.65..=1.35`）
    #[serde(default = "default_one")]
    pub global_amp_scale: f32,
    /// 激动度 Arousal 余韵半衰时间常数（秒，默认 `6.0`）
    #[serde(default = "default_arousal_decay")]
    pub arousal_decay_sec: f32,
    /// 愉悦度 Valence 余韵半衰时间常数（秒，默认 `22.0`）
    #[serde(default = "default_valence_decay")]
    pub valence_decay_sec: f32,
    /// 去重动作池刚命中变体的降权系数（默认 `0.12`，范围 `0.05..=0.40`）
    #[serde(default = "default_anti_repeat_decay")]
    pub anti_repeat_decay: f32,
}

fn default_profile_version() -> u32 {
    1
}
fn default_base_threshold() -> f32 {
    0.40
}
fn default_eng_threshold() -> f32 {
    0.65
}
fn default_listener_cap() -> f32 {
    0.35
}
fn default_prosody_cap() -> f32 {
    0.30
}
fn default_arousal_decay() -> f32 {
    6.0
}
fn default_valence_decay() -> f32 {
    22.0
}
fn default_anti_repeat_decay() -> f32 {
    0.12
}

impl Default for EmotionTuningProfile {
    fn default() -> Self {
        Self::from_preset(TuningBiasPreset::Balanced)
    }
}

impl EmotionTuningProfile {
    pub fn from_preset(preset: TuningBiasPreset) -> Self {
        let (global_amp_scale, valence_decay_sec, arousal_decay_sec, base_trigger_threshold) =
            match preset {
                TuningBiasPreset::Balanced => (1.00, 22.0, 6.0, 0.40),
                TuningBiasPreset::Lively => (1.12, 20.0, 5.5, 0.37),
                TuningBiasPreset::Gentle => (0.92, 26.0, 7.2, 0.41),
                TuningBiasPreset::Tsundere => (1.08, 21.0, 5.8, 0.38),
                TuningBiasPreset::Calm => (0.82, 24.0, 7.5, 0.46),
            };
        Self {
            version: 1,
            preset,
            emotion_sensitivities: EmotionSensitivityMap::for_preset(preset),
            base_trigger_threshold,
            engineering_trigger_threshold: 0.65,
            listener_intensity_cap: 0.35,
            prosody_fallback_cap: 0.30,
            global_amp_scale,
            arousal_decay_sec,
            valence_decay_sec,
            anti_repeat_decay: 0.12,
        }
    }

    /// 钳位所有字段至物理与算法安全边界，防止手改 JSON 导致 NaN 或穿模。
    pub fn normalized(mut self) -> Self {
        self.version = 1;
        self.emotion_sensitivities.clamp_all();
        let clamp_or = |v: f32, lo: f32, hi: f32, fb: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { fb }
        };
        self.base_trigger_threshold = clamp_or(self.base_trigger_threshold, 0.24, 0.72, 0.40);
        self.engineering_trigger_threshold = clamp_or(
            self.engineering_trigger_threshold,
            self.base_trigger_threshold.max(0.48),
            0.92,
            0.65,
        );
        self.listener_intensity_cap = clamp_or(self.listener_intensity_cap, 0.20, 0.52, 0.35);
        self.prosody_fallback_cap = clamp_or(self.prosody_fallback_cap, 0.18, 0.50, 0.30);
        self.global_amp_scale = clamp_or(self.global_amp_scale, 0.65, 1.35, 1.0);
        self.arousal_decay_sec = clamp_or(self.arousal_decay_sec, 2.5, 16.0, 6.0);
        self.valence_decay_sec = clamp_or(self.valence_decay_sec, 8.0, 45.0, 22.0);
        self.anti_repeat_decay = clamp_or(self.anti_repeat_decay, 0.05, 0.40, 0.12);
        self
    }

    pub fn sensitivity(&self, emotion: EmotionKind) -> f32 {
        self.emotion_sensitivities.get(emotion)
    }

    pub fn set_sensitivity(&mut self, emotion: EmotionKind, val: f32) {
        self.emotion_sensitivities.set(emotion, val);
    }

    /// 应用类似 `"happy=1.45,warm=1.2,害羞=1.3"` 的灵敏度覆盖项，返回成功覆盖的情绪列表。
    pub fn apply_sensitivity_overrides(
        &mut self,
        overrides: &[(EmotionKind, f32)],
    ) {
        for &(emo, val) in overrides {
            self.set_sensitivity(emo, val);
        }
    }

    /// 将「情绪固有活力 × 灵敏度分配 × 全局幅度」映射为该情绪专属的受控随机动作幅度区间。
    ///
    /// 规律：更活泼、或用户分配更高灵敏度的情绪，其随机幅度区间会平滑落在更大的数值上；
    /// 同时严格钳位在物理安全红线 `[0.45, 1.62]` 内，避免动作穿模变形。
    pub fn motion_band_for(&self, emotion: EmotionKind) -> EmotionMotionEnvelopeBand {
        let sens = self.sensitivity(emotion);
        let delta = sens - 1.0; // [-0.70, +1.00]
        let liveliness = emotion.liveliness_factor();
        let center = 1.01 * liveliness * self.global_amp_scale + delta * 0.36;
        let half_span = (0.21 + delta.max(0.0) * 0.08 - (-delta).max(0.0) * 0.05).clamp(0.12, 0.30);
        let amp_min = (center - half_span).clamp(0.45, 1.35);
        let amp_max = (center + half_span).clamp(amp_min + 0.14, 1.62);
        let duration_scale = (1.0 - delta * 0.14).clamp(0.82, 1.22);
        EmotionMotionEnvelopeBand {
            amp_min: (amp_min * 1000.0).round() / 1000.0,
            amp_max: (amp_max * 1000.0).round() / 1000.0,
            duration_scale: (duration_scale * 1000.0).round() / 1000.0,
        }
    }

    pub fn load_from_file(path: &std::path::Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("读取情绪调参档案失败 ({}): {e}", path.display()))?;
        let parsed: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("解析情绪调参档案 JSON 失败 ({}): {e}", path.display()))?;
        Ok(parsed.normalized())
    }

    pub fn save_to_file(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建档案目录失败 ({}): {e}", parent.display()))?;
            }
        }
        let clean = self.clone().normalized();
        let json = serde_json::to_string_pretty(&clean)
            .map_err(|e| format!("序列化情绪调参档案失败: {e}"))?;
        std::fs::write(path, json)
            .map_err(|e| format!("写入情绪调参档案失败 ({}): {e}", path.display()))
    }
}

/// 解析类似 `"happy=1.45, warm=1.2, 害羞=1.3"` 的灵敏度分配字符串。
pub fn parse_sensitivity_overrides(raw: &str) -> Result<Vec<(EmotionKind, f32)>, String> {
    let mut out = Vec::new();
    for part in raw.split([',', '，', ';', '；']) {
        let item = part.trim();
        if item.is_empty() {
            continue;
        }
        let Some((k, v)) = item.split_once('=').or_else(|| item.split_once(':')) else {
            return Err(format!("灵敏度覆盖项格式无效「{item}」，请使用 情绪=数值（如 happy=1.4）"));
        };
        let Some(emo) = EmotionKind::from_tag_alias(k) else {
            return Err(format!("未知情绪名「{}」", k.trim()));
        };
        if emo == EmotionKind::Neutral {
            continue;
        }
        let val = v
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("情绪「{}」的灵敏度「{}」不是有效数字", k.trim(), v.trim()))?;
        if !val.is_finite() || val < 0.30 || val > 2.00 {
            return Err(format!(
                "情绪「{}」的灵敏度 {:.2} 超出安全范围 [0.30, 2.00]",
                emo.label_zh(),
                val
            ));
        }
        out.push((emo, val));
    }
    Ok(out)
}

// ──────────────────────────────────────────────────────────────────────────────
// Layer 0：纯 Rust 情绪输入净化器（隔离代码、工具回执、报错堆栈、宿主时间注入）
// ──────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedText {
    /// 净化后的纯自然语言文本（可直接喂给情绪识别）
    pub clean: String,
    pub stripped_code_blocks: usize,
    pub stripped_inline_code: usize,
    pub stripped_file_links: usize,
    pub stripped_noise_lines: usize,
    pub is_system_injected: bool,
    pub natural_chars: usize,
}

impl SanitizedText {
    pub fn is_empty_for_emotion(&self) -> bool {
        self.is_system_injected || self.natural_chars < 2 || self.clean.trim().is_empty()
    }
}

fn strip_xml_blocks(input: &str, tag_names: &[&str]) -> (String, bool) {
    let mut s = input.to_string();
    let mut saw_system_tag = false;
    for tag in tag_names {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        loop {
            let Some(start) = s.find(&open) else {
                break;
            };
            saw_system_tag = true;
            if let Some(end_rel) = s[start + open.len()..].find(&close) {
                let end = start + open.len() + end_rel + close.len();
                s.replace_range(start..end, "\n");
            } else {
                // 未闭合系统块直接截断到末尾
                s.truncate(start);
                break;
            }
        }
    }
    (s, saw_system_tag)
}

fn strip_inline_backticks(line: &str) -> (String, usize) {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut removed = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '`' {
            // 扫描到闭合反引号；若无闭合则原样保留字符
            let mut buf = String::new();
            let mut closed = false;
            for next in chars.by_ref() {
                if next == '`' {
                    closed = true;
                    break;
                }
                buf.push(next);
            }
            if closed {
                removed += 1;
                out.push(' ');
            } else {
                out.push('`');
                out.push_str(&buf);
            }
        } else {
            out.push(ch);
        }
    }
    (out, removed)
}

fn strip_urls_and_paths(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for token in line.split_whitespace() {
        let low = token.to_ascii_lowercase();
        let is_url = low.starts_with("http://")
            || low.starts_with("https://")
            || low.starts_with("file:///")
            || low.starts_with("ws://")
            || low.starts_with("wss://");
        let is_win_path = token.len() >= 3
            && token.as_bytes()[0].is_ascii_alphabetic()
            && token.as_bytes()[1] == b':'
            && (token.as_bytes()[2] == b'\\' || token.as_bytes()[2] == b'/');
        let is_unix_path = token.starts_with("/usr/")
            || token.starts_with("/etc/")
            || token.starts_with("/var/")
            || token.starts_with("/home/")
            || token.starts_with("./src/")
            || token.starts_with("src/");
        if is_url || is_win_path || is_unix_path {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(token);
    }
    out
}

fn is_host_or_engineering_noise_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    let low = t.to_ascii_lowercase();

    // 1. DSH / Antigravity / AgentSoul 宿主注入的系统时间戳、运行时上下文与任务回调行
    const HOST_PREFIXES: &[&str] = &[
        "time sampled while preparing turn",
        "browser time zone for this request",
        "elapsed since the preceding",
        "current runtime context.",
        "this snapshot supersedes earlier",
        "the current local time is:",
        "[message] timestamp=",
        "task id \"",
        "command exited with code",
        "log: file:///",
        "created at:",
        "completed at:",
        "the following is a <system_message>",
        "it is provided by the system",
        "tool is running as a background task",
        "[browser_host_facts",
        "visited_origins:",
        "blocked_origins:",
        "latest_screenshot:",
        "active workspace:",
        "working directory:",
        "current working directory:",
        "current dsh file policy:",
        "approval prompts are disabled",
        "current deepseek harness ",
        "you are the team lead named",
        "use list_agents(",
        "to message another teammate,",
    ];
    if HOST_PREFIXES.iter().any(|p| low.starts_with(p)) {
        return true;
    }

    // 2. 明显 JSON / 结构化工具载荷行
    if (t.starts_with('{') || t.starts_with('}') || t.starts_with('[') || t.starts_with(']'))
        && (t.contains("\":") || t.contains("\": ") || t.len() <= 3)
    {
        return true;
    }

    // 3. 编译输出、单元测试、堆栈回溯与 HTTP 原始诊断行
    const ENG_PREFIXES: &[&str] = &[
        "compiling ",
        "finished ",
        "running unittests",
        "test result:",
        "error[e",
        "error:",
        "warning:",
        "thread '",
        "stack backtrace:",
        "at line:",
        "+ categoryinfo",
        "+ fullyqualifiederrorid",
        "http_code:",
        "get /api/",
        "post /api/",
        "diff --git",
        "+++ ",
        "--- ",
        "@@ ",
    ];
    if ENG_PREFIXES.iter().any(|p| low.starts_with(p)) {
        return true;
    }
    if low.starts_with("at ") && (low.contains(".js:") || low.contains(".mjs:") || low.contains(".rs:")) {
        return true;
    }

    // 4. Markdown 表格分隔线或纯装饰分割线
    if t.chars()
        .all(|c| matches!(c, '-' | '_' | '=' | '|' | ':' | '*' | ' ' | '─' | '━'))
    {
        return true;
    }

    // 5. 高密度代码符号行（中文为 0 且代码语法符号占比过高）
    let cjk = t.chars().filter(|c| is_cjk(*c)).count();
    if cjk == 0 {
        let code_syms = t
            .chars()
            .filter(|c| matches!(c, '{' | '}' | ';' | '(' | ')' | '[' | ']' | '=' | '<' | '>' | '\\' | '/' | '_'))
            .count();
        let total = t.chars().count().max(1);
        if code_syms >= 4 && (code_syms as f32 / total as f32) >= 0.18 {
            return true;
        }
        if low.starts_with("fn ")
            || low.starts_with("pub fn ")
            || low.starts_with("struct ")
            || low.starts_with("impl ")
            || low.starts_with("import ")
            || low.starts_with("export ")
            || low.starts_with("const ")
            || low.starts_with("let ")
            || low.starts_with("function ")
            || low.starts_with("async function ")
            || low.starts_with("select-string ")
            || low.starts_with("curl.exe ")
        {
            return true;
        }
    }

    false
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

fn strip_markdown_decorations(line: &str) -> (String, usize) {
    let mut s = line.trim_start_matches(['#', '>', '-', '*', ' ', '\t']).to_string();
    let mut stripped_file_links = 0usize;
    // 去掉 [text](file:///...) 或 [text](https://...) 的链接目标，只留人类可见文本
    while let Some(open_b) = s.find('[') {
        let Some(mid) = s[open_b..].find("](") else {
            break;
        };
        let mid_abs = open_b + mid;
        let Some(close_p) = s[mid_abs + 2..].find(')') else {
            break;
        };
        let close_abs = mid_abs + 2 + close_p;
        let link_text = s[open_b + 1..mid_abs].to_string();
        let link_url = &s[mid_abs + 2..close_abs];
        if link_url.starts_with("file:///")
            || link_url.starts_with("http://")
            || link_url.starts_with("https://")
        {
            if link_url.starts_with("file:///") {
                stripped_file_links += 1;
            }
            // 若链接文案本身是文件名（如 pet_window.rs），在情绪分析里也直接省略避免带入技术名
            let replacement = if link_text.contains('.') && link_text.chars().all(|c| !is_cjk(c)) {
                " "
            } else {
                link_text.as_str()
            };
            s.replace_range(open_b..=close_abs, replacement);
        } else {
            break;
        }
    }
    s = s.replace("**", "").replace("__", "");
    (s, stripped_file_links)
}

/// 整帧宿主系统快照注入守卫（如 DSH 注入的 14KB Runtime Context + SELF 定长自我层、时间采样帧等）。
/// 命中时整条消息直接归为系统注入并静默隔离，绝不让后半段系统文档漏进情绪识别。
fn is_full_frame_host_injection(raw: &str) -> bool {
    let trimmed = raw.trim_start();
    let head: String = trimmed.chars().take(240).collect();
    let head_low = head.to_ascii_lowercase();
    if head_low.starts_with("current runtime context.")
        || head_low.starts_with("this snapshot supersedes earlier")
        || head_low.starts_with("time sampled while preparing turn")
        || head_low.starts_with("the following is a <system_message>")
        || head_low.starts_with("[browser_host_facts")
        || head_low.starts_with("# self · 定长自我层")
    {
        return true;
    }
    let probe: String = trimmed.chars().take(1200).collect();
    let probe_low = probe.to_ascii_lowercase();
    if probe_low.contains("current dsh file policy:")
        && probe_low.contains("approval prompts are disabled")
    {
        return true;
    }
    false
}

/// Layer 0 核心净化函数：剥离代码块、行内代码、工具与堆栈噪声、宿主注入行，仅输出干净自然语言。
pub fn sanitize_for_emotion(raw: &str) -> SanitizedText {
    if raw.trim().is_empty() {
        return SanitizedText::default();
    }

    if is_full_frame_host_injection(raw) {
        return SanitizedText {
            clean: String::new(),
            stripped_code_blocks: 0,
            stripped_inline_code: 0,
            stripped_file_links: 0,
            stripped_noise_lines: raw.lines().count().max(1),
            is_system_injected: true,
            natural_chars: 0,
        };
    }

    // 1. 保留 <USER_REQUEST> 内部正文，剥除其外层标签；彻底移除系统与思考块
    let unwrapped = raw
        .replace("<USER_REQUEST>", "\n")
        .replace("</USER_REQUEST>", "\n");
    let (no_xml, saw_sys_block) = strip_xml_blocks(
        &unwrapped,
        &[
            "thinking",
            "SYSTEM_MESSAGE",
            "CONTEXT_SUMMARY",
            "ADDITIONAL_METADATA",
            "runtime_tail",
            "tool_call",
            "tool_result",
        ],
    );

    // 2. 逐行过滤围栏代码块与工程/宿主噪声
    let mut in_fence = false;
    let mut fence_char = '`';
    let mut stripped_code_blocks = 0usize;
    let mut stripped_inline_code = 0usize;
    let mut stripped_file_links = 0usize;
    let mut stripped_noise_lines = 0usize;
    let mut host_injected_lines = 0usize;
    let mut clean_lines: Vec<String> = Vec::new();

    for raw_line in no_xml.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let ch = trimmed.chars().next().unwrap_or('`');
            if !in_fence {
                in_fence = true;
                fence_char = ch;
                stripped_code_blocks += 1;
            } else if ch == fence_char {
                in_fence = false;
            }
            continue;
        }
        if in_fence {
            continue;
        }

        let low = trimmed.to_ascii_lowercase();
        if low.starts_with("time sampled while preparing turn")
            || low.starts_with("browser time zone for this request")
            || low.starts_with("elapsed since the preceding")
            || low.starts_with("current runtime context.")
            || low.starts_with("this snapshot supersedes earlier")
            || low.starts_with("the current local time is:")
            || low.starts_with("[message] timestamp=")
        {
            host_injected_lines += 1;
            stripped_noise_lines += 1;
            continue;
        }

        if is_host_or_engineering_noise_line(trimmed) {
            stripped_noise_lines += 1;
            continue;
        }

        let (no_inline, inline_cnt) = strip_inline_backticks(trimmed);
        stripped_inline_code += inline_cnt;
        let (no_md, file_link_cnt) = strip_markdown_decorations(&no_inline);
        stripped_file_links += file_link_cnt;
        let no_paths = strip_urls_and_paths(&no_md);
        let compact = no_paths.trim();
        if compact.is_empty() {
            continue;
        }
        // 去掉路径与行内代码后再校验一次是否残余纯标点
        let has_word = compact
            .chars()
            .any(|c| is_cjk(c) || c.is_ascii_alphanumeric());
        if !has_word {
            continue;
        }
        clean_lines.push(compact.to_string());
    }

    let clean = clean_lines.join(" ");
    let natural_chars = clean
        .chars()
        .filter(|c| is_cjk(*c) || c.is_ascii_alphabetic())
        .count();

    let is_system_injected =
        (saw_sys_block || host_injected_lines > 0) && natural_chars < 2;

    SanitizedText {
        clean,
        stripped_code_blocks,
        stripped_inline_code,
        stripped_file_links,
        stripped_noise_lines,
        is_system_injected,
        natural_chars,
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// Layer 1：双段零延迟情绪识别（倾听预热 + 流式句内微标记 + 句尾韵律补帧）
// ──────────────────────────────────────────────────────────────────────────────

fn has_negation_before(text: &str, byte_idx: usize) -> bool {
    let prefix = &text[..byte_idx];
    let window: String = prefix.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    window.contains('不')
        || window.contains('没')
        || window.contains('别')
        || window.contains('非')
        || window.contains("不算")
        || window.contains("谈不上")
}

fn score_lexicon(text: &str, cues: &[(&str, f32)], check_negation: bool) -> (f32, f32) {
    let mut pos = 0.0_f32;
    let mut negated = 0.0_f32;
    for &(kw, weight) in cues {
        let mut search_from = 0usize;
        let mut hits = 0usize;
        while let Some(rel) = text[search_from..].find(kw) {
            let abs = search_from + rel;
            if check_negation && has_negation_before(text, abs) {
                negated += weight * 0.7;
            } else {
                pos += weight;
            }
            hits += 1;
            if hits >= 2 {
                break;
            }
            search_from = abs + kw.len();
        }
    }
    (pos, negated)
}

/// 去除谈论桌宠/立绘部件本身的功能性元语言复合词，防止“修复害羞腮红预乘”误触害羞情绪。
fn mask_metalanguage_feature_terms(text: &str) -> String {
    let mut s = text.to_string();
    for term in &[
        "害羞腮红",
        "害羞动作",
        "害羞表情",
        "害羞贴图",
        "害羞状态",
        "开心动作",
        "开心表情",
        "困倦动作",
        "困倦表情",
        "调侃动作",
        "惊讶动作",
        "轻嗔动作",
        "情绪识别",
        "情绪引擎",
        "情绪标签",
        "动作池",
        "腮红层",
    ] {
        if s.contains(term) {
            s = s.replace(term, " ");
        }
    }
    s
}

/// 判断净化后的片段是否仍属于高密度工程/技术汇报语境（如含源码链接、多处行内代码或密集开发术语）。
fn is_engineering_context(san: &SanitizedText) -> bool {
    if san.stripped_file_links >= 1 || san.stripped_inline_code >= 2 || san.stripped_code_blocks >= 1 {
        return true;
    }
    const ENG_TERMS: &[&str] = &[
        "预乘", "顶点色", "不透明度", "像素", "单测", "单元测试", "编译", "部署",
        "结构体", "函数", "接口", "模块", "配置项", "枚举", "源码", "堆栈",
        "补丁", "回退", "句柄", "穿透", "窗口", "进程", "内存", "帧率",
        "pid", "cpu", "dwm", "alpha", "fps", "harness", "workspace", "subagent",
        "cargo", "rust", "winit", "opengl",
    ];
    let low = san.clean.to_ascii_lowercase();
    let hits = ENG_TERMS.iter().filter(|&&kw| low.contains(kw)).count();
    hits >= 2
}

/// 面向中文日常杂谈的轻量口语情绪评分器（纯 Rust，耗时 < 50 微秒，0 Token）。
///
/// 特别注意：只接受已经过 `sanitize_for_emotion` 净化的自然语言文本。
#[allow(dead_code)]
pub fn classify_natural_utterance(
    clean_text: &str,
    max_intensity: f32,
    source: EmotionSource,
) -> Option<EmotionSignal> {
    let default_profile = EmotionTuningProfile::default();
    classify_natural_utterance_with_profile(clean_text, max_intensity, source, false, &default_profile)
}

pub fn classify_natural_utterance_with_profile(
    clean_text: &str,
    max_intensity: f32,
    source: EmotionSource,
    engineering_ctx: bool,
    profile: &EmotionTuningProfile,
) -> Option<EmotionSignal> {
    let masked = mask_metalanguage_feature_terms(clean_text);
    let t = masked.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();

    let mut scores = [0.0_f32; 10];
    let idx = |e: EmotionKind| -> usize {
        match e {
            EmotionKind::Neutral => 0,
            EmotionKind::Happy => 1,
            EmotionKind::Tease => 2,
            EmotionKind::Warm => 3,
            EmotionKind::Think => 4,
            EmotionKind::Curious => 5,
            EmotionKind::Shock => 6,
            EmotionKind::Shy => 7,
            EmotionKind::Pout => 8,
            EmotionKind::Sleepy => 9,
        }
    };

    // 1. 词簇打分（区分情感可反转词与语气词）
    let (happy_p, happy_neg) = score_lexicon(
        t,
        &[
            ("哈哈", 1.15),
            ("嘿嘿", 0.90),
            ("笑死", 1.10),
            ("开心", 1.00),
            ("太棒", 1.00),
            ("太好", 0.85),
            ("好爽", 0.95),
            ("太爽", 0.95),
            ("漂亮", 0.70),
            ("舒服", 0.70),
            ("喜欢", 0.75),
            ("好耶", 1.10),
            ("绝了", 0.90),
            ("牛逼", 0.90),
            ("厉害", 0.70),
            ("搞定", 0.65),
            ("丝滑", 0.75),
            ("过瘾", 0.85),
            ("哈哈哈", 0.50),
        ],
        true,
    );
    scores[idx(EmotionKind::Happy)] += happy_p;
    if happy_neg > 0.0 {
        scores[idx(EmotionKind::Pout)] += happy_neg * 0.85;
    }
    if lower.contains("nice") || lower.contains("awesome") || lower.contains("lol") || lower.contains("haha") {
        scores[idx(EmotionKind::Happy)] += 0.75;
    }

    let (tease_p, _) = score_lexicon(
        t,
        &[
            ("可真行", 1.10),
            ("小天才", 1.05),
            ("好家伙", 0.95),
            ("你小子", 1.05),
            ("算你狠", 1.00),
            ("就这", 0.95),
            ("呵呵", 0.85),
            ("啧", 0.75),
            ("笑不活", 0.95),
            ("整活", 0.80),
            ("电子榨菜", 0.90),
            ("瞎指挥", 0.75),
            ("摸鱼", 0.85),
            ("坏笑", 1.05),
            ("调侃", 0.85),
        ],
        false,
    );
    scores[idx(EmotionKind::Tease)] += tease_p;

    let (warm_p, _) = score_lexicon(
        t,
        &[
            ("辛苦", 1.05),
            ("谢谢", 0.90),
            ("多谢", 0.85),
            ("晚安", 1.05),
            ("早点睡", 1.05),
            ("早点休息", 1.05),
            ("别硬撑", 1.15),
            ("早点歇", 1.00),
            ("记得休息", 1.00),
            ("抱抱", 1.10),
            ("没事", 0.65),
            ("没关系", 0.75),
            ("别担心", 0.95),
            ("陪你", 0.95),
            ("陪着你", 1.00),
            ("陪我", 0.90),
            ("安心", 0.85),
            ("温柔", 0.90),
            ("加油", 0.80),
            ("慢慢来", 0.85),
            ("挺好", 0.55),
            ("还好有你", 1.15),
            ("长期伙伴", 0.80),
        ],
        false,
    );
    scores[idx(EmotionKind::Warm)] += warm_p;

    let (shock_p, _) = score_lexicon(
        t,
        &[
            ("卧槽", 1.25),
            ("我靠", 1.15),
            ("我擦", 1.10),
            ("天哪", 1.10),
            ("天啊", 1.05),
            ("吓我一跳", 1.25),
            ("吓死", 1.15),
            ("居然", 0.80),
            ("竟然", 0.80),
            ("不会吧", 1.05),
            ("真的假的", 1.05),
            ("离谱", 0.95),
            ("震惊", 1.15),
            ("炸了", 0.85),
            ("啥玩意", 0.95),
            ("啊这", 0.80),
        ],
        false,
    );
    scores[idx(EmotionKind::Shock)] += shock_p;
    if lower.contains("wtf") || lower.contains("whoa") || lower.contains("omg") {
        scores[idx(EmotionKind::Shock)] += 0.95;
    }

    let (shy_p, _) = score_lexicon(
        t,
        &[
            ("害羞", 1.25),
            ("脸红", 1.25),
            ("不好意思", 1.05),
            ("别夸", 1.10),
            ("怪不好意思", 1.15),
            ("羞死", 1.20),
            ("哪有啦", 1.05),
            ("讨厌啦", 1.00),
            ("夸得我", 0.95),
        ],
        false,
    );
    scores[idx(EmotionKind::Shy)] += shy_p;

    let (pout_p, _) = score_lexicon(
        t,
        &[
            ("气死", 1.15),
            ("烦死", 1.15),
            ("好烦", 1.00),
            ("无语", 1.00),
            ("哼", 0.90),
            ("委屈", 1.10),
            ("难受", 0.95),
            ("好惨", 0.95),
            ("心态崩", 1.10),
            ("寄了", 0.90),
            ("头疼", 0.80),
            ("头大", 0.85),
            ("讨厌", 0.95),
            ("不行了", 0.70),
            ("卡死", 0.80),
            ("翻车", 0.85),
            ("坑死了", 1.05),
        ],
        false,
    );
    scores[idx(EmotionKind::Pout)] += pout_p;

    let (sleepy_p, _) = score_lexicon(
        t,
        &[
            ("好困", 1.25),
            ("困死了", 1.30),
            ("困了", 1.15),
            ("想睡", 1.10),
            ("熬夜", 0.95),
            ("打哈欠", 1.20),
            ("睁不开眼", 1.25),
            ("太晚了", 0.85),
            ("先睡", 0.95),
            ("睡觉", 0.80),
            ("睡个好觉", 0.95),
            ("抱小枕头", 0.85),
            ("累了", 0.85),
            ("好累", 0.90),
            ("疲惫", 0.80),
        ],
        false,
    );
    scores[idx(EmotionKind::Sleepy)] += sleepy_p;
    if lower.contains("zzz") {
        scores[idx(EmotionKind::Sleepy)] += 0.95;
    }
    // 语义分流：“你要是困了就别硬撑”是在温柔关心对方，而不是说话者自己在打瞌睡
    if (t.contains("你要是困") || t.contains("要是困了") || t.contains("别硬撑"))
        && !lower.contains("zzz")
    {
        scores[idx(EmotionKind::Warm)] += scores[idx(EmotionKind::Sleepy)] * 0.75;
        scores[idx(EmotionKind::Sleepy)] *= 0.25;
    }

    let (think_p, _) = score_lexicon(
        t,
        &[
            ("想想", 0.85),
            ("琢磨", 0.90),
            ("构思", 0.90),
            ("方案", 0.65),
            ("思路", 0.70),
            ("权衡", 0.85),
            ("仔细一想", 0.95),
            ("细想", 0.85),
            ("推理", 0.80),
            ("原理", 0.65),
            ("研究一下", 0.75),
        ],
        false,
    );
    scores[idx(EmotionKind::Think)] += think_p;

    let (curious_p, _) = score_lexicon(
        t,
        &[
            ("为什么", 0.80),
            ("怎么回事", 0.90),
            ("你觉得", 0.80),
            ("啥意思", 0.90),
            ("怎么样", 0.70),
            ("是不是", 0.65),
            ("有没有可能", 0.85),
            ("好奇", 1.00),
            ("怎么搞", 0.75),
            ("啥情况", 0.85),
        ],
        false,
    );
    scores[idx(EmotionKind::Curious)] += curious_p;

    // 2. 标点韵律叠加（问号、感叹号、省略号、波浪号）
    let q_cnt = t.chars().filter(|&c| c == '?' || c == '？').count();
    let ex_cnt = t.chars().filter(|&c| c == '!' || c == '！').count();
    let tilde_cnt = t.chars().filter(|&c| c == '~' || c == '～').count();
    let has_ellipsis = t.contains("……") || t.contains("...");

    if q_cnt >= 1 {
        scores[idx(EmotionKind::Curious)] += if q_cnt >= 2 { 0.75 } else { 0.42 };
    }
    if ex_cnt >= 2 {
        scores[idx(EmotionKind::Shock)] += 0.40;
        scores[idx(EmotionKind::Happy)] += 0.25;
    } else if ex_cnt == 1 {
        // 单感叹号按已有主导情绪助推，不凭空乱判
        if scores[idx(EmotionKind::Happy)] > 0.3 {
            scores[idx(EmotionKind::Happy)] += 0.20;
        } else if scores[idx(EmotionKind::Pout)] > 0.3 {
            scores[idx(EmotionKind::Pout)] += 0.20;
        }
    }
    if tilde_cnt >= 1 {
        scores[idx(EmotionKind::Warm)] += 0.32;
        if scores[idx(EmotionKind::Tease)] > 0.3 {
            scores[idx(EmotionKind::Tease)] += 0.22;
        }
    }
    if has_ellipsis {
        scores[idx(EmotionKind::Think)] += 0.28;
    }

    // 反讽轻度修正：正面词 + 问号/呵呵/啧 → 倾向 Tease 而不是纯 Happy
    if scores[idx(EmotionKind::Happy)] > 0.5 && (t.contains("呵呵") || t.contains("啧") || t.contains("真行")) {
        scores[idx(EmotionKind::Tease)] += scores[idx(EmotionKind::Happy)] * 0.6;
        scores[idx(EmotionKind::Happy)] *= 0.35;
    }

    // 2.5 应用用户调参倾向中的分情绪灵敏度倍率（在工程门控之前执行，确保工程汇报依旧稳压）
    for &kind in &EmotionKind::ALL[1..] {
        scores[idx(kind)] *= profile.sensitivity(kind);
    }

    // 工程技术说明/汇报语境门控：压低非直抒词的误触发（例如在改代码文档里顺带提到情绪词或技术设问），
    // 仅放行强第一人称日常直抒口语（如“哈哈/卧槽/烦死/晚安/辛苦了/搞定”）或温和思索。
    if engineering_ctx {
        const STRONG_ORAL_CUES: &[&str] = &[
            "哈哈", "笑死", "好耶", "太爽", "牛逼", "丝滑",
            "卧槽", "我靠", "气死", "烦死", "好烦", "心态崩",
            "好困", "困死了", "晚安", "辛苦", "谢谢", "抱抱",
        ];
        let has_strong_oral = STRONG_ORAL_CUES.iter().any(|&kw| t.contains(kw));
        if !has_strong_oral {
            for &emo in &[
                EmotionKind::Happy,
                EmotionKind::Tease,
                EmotionKind::Warm,
                EmotionKind::Shock,
                EmotionKind::Shy,
                EmotionKind::Pout,
                EmotionKind::Sleepy,
            ] {
                scores[idx(emo)] *= 0.25;
            }
            // 技术文档里的编号设问（如“1. 换掉它能不能跑？前者…后者…”）适当压低好奇激动度
            scores[idx(EmotionKind::Curious)] *= 0.50;
        }
    }

    // 3. 选出最高分非 Neutral 情绪
    let mut best_kind = EmotionKind::Neutral;
    let mut best_score = 0.0_f32;
    let mut second_score = 0.0_f32;
    for &kind in &EmotionKind::ALL[1..] {
        let sc = scores[idx(kind)];
        if sc > best_score {
            second_score = best_score;
            best_score = sc;
            best_kind = kind;
        } else if sc > second_score {
            second_score = sc;
        }
    }

    let min_threshold = if engineering_ctx {
        profile.engineering_trigger_threshold
    } else {
        profile.base_trigger_threshold
    };
    if best_score < min_threshold {
        return None;
    }

    let raw_intensity = ((best_score - (min_threshold * 0.62)) / 1.35).clamp(0.18, 1.0);
    let intensity = raw_intensity.min(max_intensity.clamp(0.1, 1.0));
    let margin = (best_score - second_score).max(0.0);
    let confidence = (0.45 + margin * 0.38 + (best_score * 0.12)).clamp(0.35, 0.96);

    Some(EmotionSignal::new(best_kind, intensity, source, confidence))
}

/// 阶段 A：用户刚发完消息、模型首字未到时的 0 Token 倾听预热分析（按默认档案限幅 <= 0.35）。
#[allow(dead_code)]
pub fn analyze_user_message_for_listening(raw_user_text: &str) -> (SanitizedText, Option<EmotionSignal>) {
    let default_profile = EmotionTuningProfile::default();
    analyze_user_message_with_profile(raw_user_text, &default_profile)
}

/// 阶段 A（自定义调参档案版）：结合用户分情绪灵敏度与触发门槛完成倾听预热。
pub fn analyze_user_message_with_profile(
    raw_user_text: &str,
    profile: &EmotionTuningProfile,
) -> (SanitizedText, Option<EmotionSignal>) {
    let sanitized = sanitize_for_emotion(raw_user_text);
    if sanitized.is_empty_for_emotion() {
        return (sanitized, None);
    }
    let eng_ctx = is_engineering_context(&sanitized);
    let sig = classify_natural_utterance_with_profile(
        &sanitized.clean,
        profile.listener_intensity_cap,
        EmotionSource::ListenerPreheat,
        eng_ctx,
        profile,
    );
    (sanitized, sig)
}

/// 阶段 B：流式说话期句内微标记解析器（支持跨 chunk 截断、代码围栏/行内反引号隔离、剥离显示文本与句末补帧）。
///
/// 支持标记语法：
/// - 新版句内微标记：`[e:shock,0.7]`、`[e:tease]`、`[e:happy, 0.85]`
/// - 兼容旧版桌宠标记：`[act:happy]`、`[act:shy]`
#[derive(Debug)]
pub struct StreamingEmotionParser {
    profile: EmotionTuningProfile,
    tag_buf: String,
    in_tag: bool,
    sentence_buf: String,
    inline_tags_in_sentence: usize,
    inline_tags_in_turn: usize,
    // 流式代码隔离状态机：围栏代码块与行内反引号内的文本不解析情绪标签、不送入韵律补帧
    in_code_fence: bool,
    in_inline_code: bool,
    pending_backticks: usize,
    line_only_ws_before_ticks: bool,
}

impl Default for StreamingEmotionParser {
    fn default() -> Self {
        Self {
            profile: EmotionTuningProfile::default(),
            tag_buf: String::new(),
            in_tag: false,
            sentence_buf: String::new(),
            inline_tags_in_sentence: 0,
            inline_tags_in_turn: 0,
            in_code_fence: false,
            in_inline_code: false,
            pending_backticks: 0,
            line_only_ws_before_ticks: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamParseChunk {
    /// 剥离 `[e:...]` / `[act:...]` 后给界面展示的干净文字片段
    pub visible_text: String,
    /// 本 chunk 内实时触发的情绪信号（按出现顺序）
    pub signals: Vec<EmotionSignal>,
    /// 与 `signals` 一一对应的触发原文片段（用于干跑报告与调试追踪）
    pub signal_triggers: Vec<String>,
}

impl StreamingEmotionParser {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_profile(profile: EmotionTuningProfile) -> Self {
        Self {
            profile: profile.normalized(),
            ..Self::default()
        }
    }

    #[allow(dead_code)]
    pub fn set_profile(&mut self, profile: EmotionTuningProfile) {
        self.profile = profile.normalized();
    }

    pub fn reset_turn(&mut self) {
        self.tag_buf.clear();
        self.in_tag = false;
        self.sentence_buf.clear();
        self.inline_tags_in_sentence = 0;
        self.inline_tags_in_turn = 0;
        self.in_code_fence = false;
        self.in_inline_code = false;
        self.pending_backticks = 0;
        self.line_only_ws_before_ticks = true;
    }

    fn try_parse_bracket_tag(content: &str) -> Option<EmotionSignal> {
        let trimmed = content.trim();
        let (prefix, rest) = trimmed.split_once(':')?;
        let p = prefix.trim().to_ascii_lowercase();
        if p != "e" && p != "emo" && p != "emotion" && p != "act" {
            return None;
        }
        let (emo_str, intensity) = if let Some((left, right)) = rest.split_once(',') {
            let val = right.trim().parse::<f32>().ok().unwrap_or(0.72);
            (left.trim(), val.clamp(0.15, 1.0))
        } else {
            (rest.trim(), 0.72)
        };
        let kind = EmotionKind::from_tag_alias(emo_str)?;
        Some(EmotionSignal::new(kind, intensity, EmotionSource::InlineTag, 0.95))
    }

    fn flush_sentence_fallback(&mut self, out: &mut StreamParseChunk) {
        if self.sentence_buf.trim().is_empty() {
            self.sentence_buf.clear();
            self.inline_tags_in_sentence = 0;
            return;
        }
        if self.inline_tags_in_sentence == 0 {
            let san = sanitize_for_emotion(&self.sentence_buf);
            if !san.is_empty_for_emotion() {
                let eng_ctx = is_engineering_context(&san);
                // 如果模型在本轮已经主动给过显式标签，句尾兜底保持极克制（<= 0.18）
                let cap = if self.inline_tags_in_turn > 0 {
                    self.profile.prosody_fallback_cap.min(0.18)
                } else {
                    self.profile.prosody_fallback_cap
                };
                if let Some(sig) = classify_natural_utterance_with_profile(
                    &san.clean,
                    cap,
                    EmotionSource::ProsodyFallback,
                    eng_ctx,
                    &self.profile,
                ) {
                    out.signals.push(sig);
                    out.signal_triggers.push(san.clean);
                }
            }
        }
        self.sentence_buf.clear();
        self.inline_tags_in_sentence = 0;
    }

    fn settle_pending_backticks(&mut self) {
        if self.pending_backticks > 0 {
            if !self.in_code_fence {
                self.in_inline_code = !self.in_inline_code;
                if self.in_inline_code {
                    // 保留成对反引号给单句净化器感知行内代码计数，不透传代码正文
                    self.sentence_buf.push_str(" `` ");
                }
            }
            self.pending_backticks = 0;
        }
    }

    pub fn push_chunk(&mut self, chunk: &str) -> StreamParseChunk {
        let mut res = StreamParseChunk::default();
        for ch in chunk.chars() {
            if self.in_tag {
                if ch == ']' {
                    if let Some(sig) = Self::try_parse_bracket_tag(&self.tag_buf) {
                        self.inline_tags_in_sentence += 1;
                        self.inline_tags_in_turn += 1;
                        res.signals.push(sig);
                        res.signal_triggers.push(format!("[{}]", self.tag_buf));
                    } else {
                        // 不是情绪标记（如普通方括号 `[1]`），原样透出
                        res.visible_text.push('[');
                        res.visible_text.push_str(&self.tag_buf);
                        res.visible_text.push(']');
                        self.sentence_buf.push('[');
                        self.sentence_buf.push_str(&self.tag_buf);
                        self.sentence_buf.push(']');
                    }
                    self.tag_buf.clear();
                    self.in_tag = false;
                } else if ch == '\n' || self.tag_buf.len() >= 32 {
                    // 超长或换行说明不是情绪标签，立即原样吐出不卡字
                    res.visible_text.push('[');
                    res.visible_text.push_str(&self.tag_buf);
                    res.visible_text.push(ch);
                    self.sentence_buf.push('[');
                    self.sentence_buf.push_str(&self.tag_buf);
                    self.sentence_buf.push(ch);
                    self.tag_buf.clear();
                    self.in_tag = false;
                    if ch == '\n' {
                        self.line_only_ws_before_ticks = true;
                        self.flush_sentence_fallback(&mut res);
                    }
                } else {
                    self.tag_buf.push(ch);
                }
                continue;
            }

            // 反引号流式追踪：识别 ``` 围栏与 `inline` 行内代码，绝不吞可见字符
            if ch == '`' {
                res.visible_text.push('`');
                self.pending_backticks += 1;
                if self.pending_backticks == 3 && self.line_only_ws_before_ticks {
                    self.pending_backticks = 0;
                    self.in_inline_code = false;
                    if !self.in_code_fence {
                        self.flush_sentence_fallback(&mut res);
                        self.in_code_fence = true;
                    } else {
                        self.in_code_fence = false;
                    }
                }
                continue;
            }

            self.settle_pending_backticks();

            if ch == '\n' {
                res.visible_text.push('\n');
                self.in_inline_code = false;
                self.line_only_ws_before_ticks = true;
                if !self.in_code_fence {
                    self.flush_sentence_fallback(&mut res);
                }
                continue;
            }

            if !ch.is_whitespace() {
                self.line_only_ws_before_ticks = false;
            }

            // 围栏代码块或行内代码内部：100% 原样透出显示，严禁解析标签或计入情绪
            if self.in_code_fence || self.in_inline_code {
                res.visible_text.push(ch);
                continue;
            }

            if ch == '[' {
                self.in_tag = true;
                self.tag_buf.clear();
                continue;
            }

            res.visible_text.push(ch);
            self.sentence_buf.push(ch);

            if matches!(ch, '。' | '！' | '？' | '!' | '?') {
                self.flush_sentence_fallback(&mut res);
            }
        }
        res
    }

    /// 回合结束时冲刷未闭合的尾巴与最后一句补帧
    pub fn finish_turn(&mut self) -> StreamParseChunk {
        let mut res = StreamParseChunk::default();
        self.settle_pending_backticks();
        if self.in_tag {
            res.visible_text.push('[');
            res.visible_text.push_str(&self.tag_buf);
            self.sentence_buf.push('[');
            self.sentence_buf.push_str(&self.tag_buf);
            self.tag_buf.clear();
            self.in_tag = false;
        }
        if !self.in_code_fence {
            self.flush_sentence_fallback(&mut res);
        }
        res
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// Layer 2 & 3：二维 V/A 临界阻尼状态机 + 确定性受控随机动作编排器 + 平滑微底噪
// ──────────────────────────────────────────────────────────────────────────────

/// 零依赖确定性 64 位 PRNG（SplitMix64），确保单测 100% 可复现
#[derive(Debug, Clone)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    pub fn from_seed(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 返回 `[0.0, 1.0)` 均匀随机浮点数
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    /// 返回 `[min, max]` 区间均匀随机浮点数
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.next_f32()
    }
}

/// 1D 平滑伪随机连续噪声（Hermite 插值），用于待机微晃与眼球微扫视，绝不鬼畜跳变
pub fn smooth_noise_1d(x: f32, seed: u64) -> f32 {
    let xi = x.floor() as i64;
    let frac = x - (xi as f32);
    let u = frac * frac * (3.0 - 2.0 * frac);
    let hash_to_signed = |n: i64| -> f32 {
        let mut z = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let unit = ((z >> 40) as f32) / ((1u32 << 24) as f32);
        unit * 2.0 - 1.0
    };
    let a = hash_to_signed(xi);
    let b = hash_to_signed(xi + 1);
    a + (b - a) * u
}

/// 语义化抽象动作变体（不绑死任何具体模型的骨骼命名）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionClipId {
    IdleBreathSettle,
    IdleSoftGlance,
    HappyTiltSmile,
    HappyGiggleNod,
    HappyCheerBounce,
    HappyEyeBeam,
    TeaseSmirkTilt,
    TeaseCheekyGlance,
    TeasePlayfulShrug,
    WarmGentleNod,
    WarmSoftLean,
    WarmComfortSway,
    ThinkChinPonder,
    ThinkLookUpDrift,
    ThinkSlowTilt,
    CuriousHeadTilt,
    CuriousLeanIn,
    CuriousBlinkPerk,
    ShockStartleBack,
    ShockWideEyes,
    ShockQuickGasp,
    ShyLookAwayBlush,
    ShyFidgetTilt,
    ShyHideSmile,
    PoutCheekTurn,
    PoutSighDrop,
    PoutMildShake,
    SleepySlowNod,
    SleepyYawnSway,
    SleepyHeavyBlink,
}

impl MotionClipId {
    pub fn pool_for(emotion: EmotionKind) -> &'static [MotionClipId] {
        match emotion {
            EmotionKind::Neutral => &[Self::IdleBreathSettle, Self::IdleSoftGlance],
            EmotionKind::Happy => &[
                Self::HappyTiltSmile,
                Self::HappyGiggleNod,
                Self::HappyCheerBounce,
                Self::HappyEyeBeam,
            ],
            EmotionKind::Tease => &[
                Self::TeaseSmirkTilt,
                Self::TeaseCheekyGlance,
                Self::TeasePlayfulShrug,
            ],
            EmotionKind::Warm => &[
                Self::WarmGentleNod,
                Self::WarmSoftLean,
                Self::WarmComfortSway,
            ],
            EmotionKind::Think => &[
                Self::ThinkChinPonder,
                Self::ThinkLookUpDrift,
                Self::ThinkSlowTilt,
            ],
            EmotionKind::Curious => &[
                Self::CuriousHeadTilt,
                Self::CuriousLeanIn,
                Self::CuriousBlinkPerk,
            ],
            EmotionKind::Shock => &[
                Self::ShockStartleBack,
                Self::ShockWideEyes,
                Self::ShockQuickGasp,
            ],
            EmotionKind::Shy => &[
                Self::ShyLookAwayBlush,
                Self::ShyFidgetTilt,
                Self::ShyHideSmile,
            ],
            EmotionKind::Pout => &[
                Self::PoutCheekTurn,
                Self::PoutSighDrop,
                Self::PoutMildShake,
            ],
            EmotionKind::Sleepy => &[
                Self::SleepySlowNod,
                Self::SleepyYawnSway,
                Self::SleepyHeavyBlink,
            ],
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::IdleBreathSettle => "平稳呼吸",
            Self::IdleSoftGlance => "轻扫视线",
            Self::HappyTiltSmile => "浅笑歪头",
            Self::HappyGiggleNod => "轻笑点头",
            Self::HappyCheerBounce => "雀跃微晃",
            Self::HappyEyeBeam => "眯眼灿笑",
            Self::TeaseSmirkTilt => "歪头坏笑",
            Self::TeaseCheekyGlance => "斜眼调侃",
            Self::TeasePlayfulShrug => "俏皮耸肩",
            Self::WarmGentleNod => "温柔轻点",
            Self::WarmSoftLean => "微倾倾听",
            Self::WarmComfortSway => "柔和轻摆",
            Self::ThinkChinPonder => "托腮琢磨",
            Self::ThinkLookUpDrift => "眼神上飘",
            Self::ThinkSlowTilt => "慢速歪头思索",
            Self::CuriousHeadTilt => "好奇歪头",
            Self::CuriousLeanIn => "凑近关注",
            Self::CuriousBlinkPerk => "眨眼提神",
            Self::ShockStartleBack => "后仰一惊",
            Self::ShockWideEyes => "瞪眼惊讶",
            Self::ShockQuickGasp => "轻颤惊叹",
            Self::ShyLookAwayBlush => "害羞移目",
            Self::ShyFidgetTilt => "扭捏微偏",
            Self::ShyHideSmile => "低头偷笑",
            Self::PoutCheekTurn => "轻嗔偏头",
            Self::PoutSighDrop => "叹气微垂",
            Self::PoutMildShake => "无奈轻摇",
            Self::SleepySlowNod => "困倦轻点",
            Self::SleepyYawnSway => "慵懒微晃",
            Self::SleepyHeavyBlink => "犯困慢眨",
        }
    }
}

/// 单次被去重动作池 + 有界抖动采样出来的瞬时动作实例
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveMotionInstance {
    pub clip: MotionClipId,
    pub emotion: EmotionKind,
    /// 随机方向极性 `-1.0`（左）或 `+1.0`（右）
    pub direction: f32,
    /// 有界幅度抖动系数 `0.80..=1.22`
    pub amp_scale: f32,
    /// 有效强度 `intensity * amp_scale`
    pub effective_strength: f32,
    /// 持续总时长（秒）
    pub duration_sec: f32,
    /// 起势占比 `0.22..=0.36`
    pub rise_ratio: f32,
    pub elapsed_sec: f32,
}

impl ActiveMotionInstance {
    /// 光滑起落包络 `0.0..=1.0`（正弦起势 + 余弦舒缓回落，零尖角抽搐）
    pub fn envelope(&self) -> f32 {
        if self.duration_sec <= 0.001 || self.elapsed_sec >= self.duration_sec {
            return 0.0;
        }
        let u = (self.elapsed_sec / self.duration_sec).clamp(0.0, 1.0);
        let rise = self.rise_ratio.clamp(0.15, 0.45);
        if u < rise {
            let t = u / rise;
            0.5 - 0.5 * (t * std::f32::consts::PI).cos()
        } else {
            let t = (u - rise) / (1.0 - rise).max(0.01);
            0.5 + 0.5 * (t * std::f32::consts::PI).cos()
        }
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed_sec >= self.duration_sec
    }
}

/// Layer 4 输出：与具体模型解耦的标准化抽象骨骼/表情参数帧（60fps 驱动）
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigParameterFrame {
    /// 头部左右转 `-30.0..=30.0` 度
    pub head_yaw: f32,
    /// 头部上下仰俯 `-25.0..=25.0` 度
    pub head_pitch: f32,
    /// 头部左右歪头 `-24.0..=24.0` 度
    pub head_roll: f32,
    /// 身体随动微摆 `-12.0..=12.0` 度
    pub body_sway: f32,
    /// 眼球水平注视 `-1.0..=1.0`
    pub eye_x: f32,
    /// 眼球垂直注视 `-1.0..=1.0`
    pub eye_y: f32,
    /// 笑眼弯度 `0.0..=1.0`
    pub eye_smile: f32,
    /// 眉毛高低 `-1.0..=1.0`
    pub brow_y: f32,
    /// 眨眼闭合度 `0.0`（睁眼）..=`1.0`（闭眼）
    pub blink: f32,
    /// 嘴部张开度 `0.0..=1.0`
    pub mouth_open: f32,
    /// 嘴角微笑/撇嘴形态 `-1.0..=1.0`
    pub mouth_form: f32,
    /// 脸红强度 `0.0..=1.0`
    pub blush: f32,
    /// 当前连续情绪愉悦度 `-1.0..=1.0`
    pub valence: f32,
    /// 当前连续情绪激动度 `0.0..=1.0`
    pub arousal: f32,
}

/// 未来对接外部 Live2D 绑骨运行时的唯一扩展接口
#[allow(dead_code)]
pub trait ModelParameterAdapter {
    fn apply_rig_frame(&mut self, frame: &RigParameterFrame);
}

/// 完整的纯 Rust 舞台情绪导演引擎（聚合 Layer 1~4 状态与个性化调参档案）
#[derive(Debug, Clone)]
pub struct StageDirector {
    pub stage_mode: StageMode,
    profile: EmotionTuningProfile,
    rng: DeterministicRng,
    noise_seed: u64,
    time_sec: f32,

    // Layer 2：二维 V/A 临界阻尼弹簧状态
    valence: f32,
    valence_vel: f32,
    target_valence: f32,
    arousal: f32,
    arousal_vel: f32,
    target_arousal: f32,
    blush_level: f32,
    target_blush: f32,
    current_emotion: EmotionKind,

    // Layer 3：去重动作池权重表与当前瞬时动作（双轨交叉防硬切）
    clip_weights: HashMap<MotionClipId, f32>,
    active_motion: Option<ActiveMotionInstance>,
    prev_motion: Option<ActiveMotionInstance>,
    prev_fade: f32,

    // 自然不规则眨眼时钟（含低概率双连眨）
    blink_timer: f32,
    blink_phase: f32,
    blink_active: bool,
    pending_double_blink: bool,

    // 嘴型平滑包络
    mouth_open: f32,

    // Phase 1：显式双脑模式与绑骨仪式感切换过渡状态
    brain_mode: BrainModeKind,
    mode_transition: Option<ModeTransition>,
}

impl StageDirector {
    #[allow(dead_code)]
    pub fn new(seed: u64) -> Self {
        Self::with_profile(seed, EmotionTuningProfile::default())
    }

    pub fn with_profile(seed: u64, profile: EmotionTuningProfile) -> Self {
        let mut rng = DeterministicRng::from_seed(seed);
        let first_blink = rng.range_f32(2.4, 5.2);
        let noise_seed = rng.next_u64();
        Self {
            stage_mode: StageMode::TalkLive,
            profile: profile.normalized(),
            rng,
            noise_seed,
            time_sec: 0.0,
            valence: 0.0,
            valence_vel: 0.0,
            target_valence: 0.0,
            arousal: 0.18,
            arousal_vel: 0.0,
            target_arousal: 0.18,
            blush_level: 0.0,
            target_blush: 0.0,
            current_emotion: EmotionKind::Neutral,
            clip_weights: HashMap::new(),
            active_motion: None,
            prev_motion: None,
            prev_fade: 0.0,
            blink_timer: first_blink,
            blink_phase: 0.0,
            blink_active: false,
            pending_double_blink: false,
            mouth_open: 0.0,
            brain_mode: BrainModeKind::RouteA,
            mode_transition: None,
        }
    }

    #[allow(dead_code)]
    pub fn profile(&self) -> &EmotionTuningProfile {
        &self.profile
    }

    #[allow(dead_code)]
    pub fn set_profile(&mut self, profile: EmotionTuningProfile) {
        self.profile = profile.normalized();
    }

    /// 显式切换双机位模式（仅由用户开关触发，永不自动猜测）
    #[allow(dead_code)]
    pub fn set_stage_mode(&mut self, mode: StageMode) {
        self.stage_mode = mode;
    }

    /// 查询当前显式双脑模式（路线 A 伴随委派 / 路线 B 专注附身）。
    #[allow(dead_code)]
    pub fn brain_mode(&self) -> BrainModeKind {
        self.brain_mode
    }

    /// 由用户显式切换双脑模式时触发：记录 `ModeTransition` 与 `rig_cue` 仪式感标签，
    /// 同时推入一帧温和的姿态情绪信号以驱动当前占位渲染器。
    pub fn start_mode_transition(&mut self, next: BrainModeKind) -> Option<ModeTransition> {
        self.start_mode_transition_with_cue(next, None)
    }

    /// Phase 3：支持由角色包 `AvatarCeremonyCuesDto` 覆盖默认 `rig_cue` 的双脑模式显式切换入口。
    pub fn start_mode_transition_with_cue(
        &mut self,
        next: BrainModeKind,
        custom_cue: Option<String>,
    ) -> Option<ModeTransition> {
        let from = self.brain_mode;
        self.brain_mode = next;
        if from == next {
            return None;
        }
        let resolved_cue = custom_cue
            .and_then(|s| {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            })
            .unwrap_or_else(|| next.rig_ceremony_cue().to_string());
        let transition = ModeTransition {
            from_mode: from,
            to_mode: next,
            progress: 0.0,
            duration_sec: 0.65,
            rig_cue: Some(resolved_cue),
        };
        self.mode_transition = Some(transition.clone());
        let ceremony_sig = match next {
            BrainModeKind::RouteB => {
                EmotionSignal::new(EmotionKind::Think, 0.58, EmotionSource::ExplicitEvent, 0.95)
            }
            BrainModeKind::RouteA => {
                EmotionSignal::new(EmotionKind::Warm, 0.52, EmotionSource::ExplicitEvent, 0.95)
            }
        };
        let _ = self.push_emotion_signal(&ceremony_sig);
        Some(transition)
    }

    /// 推进双脑模式仪式感切换进度；完成后自动清空 `active_transition`（对非有限 NaN/Inf 免疫）。
    pub fn tick_transition(&mut self, dt: f32) -> Option<&ModeTransition> {
        let step_dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let finished = if let Some(tr) = self.mode_transition.as_mut() {
            if !tr.progress.is_finite() || !tr.duration_sec.is_finite() {
                tr.progress = 1.0;
                true
            } else {
                let dur = tr.duration_sec.max(0.05);
                tr.progress = (tr.progress + step_dt / dur).clamp(0.0, 1.0);
                tr.progress >= 1.0
            }
        } else {
            false
        };
        if finished {
            self.mode_transition = None;
        }
        self.mode_transition.as_ref()
    }

    /// 读取当前正在进行的双脑模式过渡状态（供渲染器与未来绑骨插件消费 `rig_cue` 与 `progress`）。
    pub fn active_transition(&self) -> Option<&ModeTransition> {
        self.mode_transition.as_ref()
    }

    /// Phase 3：纯计算输出当前过渡态的仪式感动画帧（无过渡时返回 `None`）。
    #[allow(dead_code)]
    pub fn ceremony_frame(&self) -> Option<ModeTransitionCeremonyFrame> {
        self.mode_transition
            .as_ref()
            .map(ModeTransitionCeremonyFrame::from_transition)
    }

    /// 直接消费来自 `delegate_to_backend` / `companion_action` 的全部 10 类 `EmotionKind` 代码并驱动表情与活力。
    pub fn push_delegated_emotion(
        &mut self,
        raw_emotion: &str,
        intensity: f32,
    ) -> (EmotionSignal, ActiveMotionInstance) {
        let kind = EmotionKind::from_tag_alias(raw_emotion).unwrap_or(EmotionKind::Neutral);
        let sig = EmotionSignal::new(
            kind,
            intensity.clamp(0.15, 1.0),
            EmotionSource::ExplicitEvent,
            0.95,
        );
        let inst = self.push_emotion_signal(&sig);
        (sig, inst)
    }

    #[allow(dead_code)]
    pub fn current_emotion(&self) -> EmotionKind {
        self.current_emotion
    }

    #[allow(dead_code)]
    pub fn current_va(&self) -> (f32, f32) {
        (self.valence, self.arousal)
    }

    /// 去重加权动作池抽样：结合该情绪的灵敏度与活力基线决定动作随机幅度区间与节奏，杜绝连续复读。
    pub fn sample_motion_from_pool(&mut self, emotion: EmotionKind, intensity: f32) -> ActiveMotionInstance {
        let pool = MotionClipId::pool_for(emotion);
        let mut total_w = 0.0_f32;
        for &clip in pool {
            let w = *self.clip_weights.get(&clip).unwrap_or(&1.0);
            total_w += w.max(0.05);
        }

        let mut pick = self.rng.next_f32() * total_w;
        let mut chosen = pool[0];
        for &clip in pool {
            let w = self.clip_weights.get(&clip).copied().unwrap_or(1.0).max(0.05);
            if pick <= w {
                chosen = clip;
                break;
            }
            pick -= w;
        }

        // 更新去重权重：刚演过的压低，其余变体恢复
        let decay = self.profile.anti_repeat_decay;
        for &clip in pool {
            let entry = self.clip_weights.entry(clip).or_insert(1.0);
            if clip == chosen {
                *entry = (*entry * decay).max(0.06);
            } else {
                *entry = (*entry + 0.40).min(1.0);
            }
        }

        // 三重受控随机：方向极性 + 灵敏度联动幅度随机区间 + 节奏时长抖动
        let band = self.profile.motion_band_for(emotion);
        let direction = if self.rng.next_f32() < 0.52 { -1.0 } else { 1.0 };
        let amp_scale = self.rng.range_f32(band.amp_min, band.amp_max);
        let base_dur = match emotion {
            EmotionKind::Shock => self.rng.range_f32(0.65, 1.05),
            EmotionKind::Sleepy | EmotionKind::Think => self.rng.range_f32(1.05, 1.65),
            _ => self.rng.range_f32(0.75, 1.38),
        } * band.duration_scale;
        let rise_ratio = self.rng.range_f32(0.22, 0.36);

        ActiveMotionInstance {
            clip: chosen,
            emotion,
            direction,
            amp_scale,
            effective_strength: (intensity.clamp(0.15, 1.0) * amp_scale).clamp(0.15, 1.55),
            duration_sec: base_dur.clamp(0.50, 2.10),
            rise_ratio,
            elapsed_sec: 0.0,
        }
    }

    /// 注入一条情绪信号：更新目标 V/A 坐标，并按需从去重动作池抽取带随机抖动的动作变体。
    pub fn push_emotion_signal(&mut self, sig: &EmotionSignal) -> ActiveMotionInstance {
        let (anchor_v, anchor_a) = sig.emotion.valence_arousal_anchor();
        let blend = (0.35 + sig.intensity * 0.65).clamp(0.25, 1.0);
        self.target_valence = (anchor_v * blend).clamp(-1.0, 1.0);
        self.target_arousal = (0.18 + (anchor_a - 0.18) * blend).clamp(0.04, 1.0);
        self.current_emotion = sig.emotion;

        self.target_blush = match sig.emotion {
            EmotionKind::Shy => (0.55 + sig.intensity * 0.45).clamp(0.0, 1.0),
            EmotionKind::Happy | EmotionKind::Warm if sig.intensity > 0.6 => {
                (sig.intensity * 0.32).clamp(0.0, 0.4)
            }
            _ => self.target_blush * 0.5,
        };

        let next_motion = self.sample_motion_from_pool(sig.emotion, sig.intensity);
        // 把正在演的旧动作挪入 prev_motion 做 0.22s 短交叉淡出，消除动作切换跳变
        if let Some(old) = self.active_motion.take() {
            if !old.is_finished() {
                self.prev_motion = Some(old);
                self.prev_fade = 1.0;
            }
        }
        self.active_motion = Some(next_motion.clone());
        next_motion
    }

    /// 二阶临界阻尼弹簧步进（平滑无过冲抖动）
    fn step_critical_spring(val: &mut f32, vel: &mut f32, target: f32, omega: f32, dt: f32) {
        let f = 1.0 + 2.0 * dt * omega;
        let oo = omega * omega;
        let hoo = dt * oo;
        let hhoo = dt * hoo;
        let det_inv = 1.0 / (f + hhoo);
        let det_x = f * (*val) + dt * (*vel) + hhoo * target;
        let det_v = (*vel) + hoo * (target - (*val));
        *val = det_x * det_inv;
        *vel = det_v * det_inv;
    }

    /// 评估单个动作变体在 `(head_yaw, head_pitch, head_roll, body_sway, eye_x, eye_y, eye_smile, brow_y)` 上的参数贡献
    fn eval_motion_pose(m: &ActiveMotionInstance) -> [f32; 8] {
        let env = m.envelope() * m.effective_strength;
        if env <= 0.0005 {
            return [0.0; 8];
        }
        let d = m.direction;
        let wave = (m.elapsed_sec * 6.5).sin();
        match m.clip {
            MotionClipId::IdleBreathSettle => [0.0, 1.5 * env, 1.2 * d * env, 0.8 * d * env, 0.0, 0.0, 0.05 * env, 0.0],
            MotionClipId::IdleSoftGlance => [4.5 * d * env, 0.0, 1.5 * d * env, 0.5 * d * env, 0.35 * d * env, 0.05 * env, 0.0, 0.0],
            MotionClipId::HappyTiltSmile => [4.0 * d * env, 3.0 * env, 10.5 * d * env, 3.2 * d * env, 0.08 * d * env, 0.06 * env, 0.72 * env, 0.25 * env],
            MotionClipId::HappyGiggleNod => [2.0 * d * env, (5.5 * wave.abs() - 1.5) * env, 5.0 * d * env, 2.5 * d * env, 0.0, 0.05 * env, 0.80 * env, 0.20 * env],
            MotionClipId::HappyCheerBounce => [5.0 * d * env, 4.5 * env, 8.0 * d * env, 5.5 * d * env * wave, 0.1 * d * env, 0.1 * env, 0.78 * env, 0.35 * env],
            MotionClipId::HappyEyeBeam => [2.5 * d * env, 2.0 * env, 6.5 * d * env, 2.0 * d * env, 0.0, 0.0, 0.95 * env, 0.30 * env],
            MotionClipId::TeaseSmirkTilt => [7.5 * d * env, -2.0 * env, 12.0 * d * env, 3.5 * d * env, -0.35 * d * env, 0.08 * env, 0.45 * env, 0.18 * d * env],
            MotionClipId::TeaseCheekyGlance => [10.0 * d * env, 1.5 * env, 6.0 * d * env, 2.0 * d * env, -0.55 * d * env, 0.05 * env, 0.50 * env, 0.25 * env],
            MotionClipId::TeasePlayfulShrug => [4.0 * d * env, -1.5 * env, 9.0 * d * env, 5.0 * d * env, -0.20 * d * env, 0.0, 0.38 * env, 0.30 * env],
            MotionClipId::WarmGentleNod => [1.5 * d * env, -5.5 * env, 4.5 * d * env, 1.8 * d * env, 0.0, -0.05 * env, 0.55 * env, 0.10 * env],
            MotionClipId::WarmSoftLean => [3.0 * d * env, 3.5 * env, 6.0 * d * env, 2.5 * d * env, 0.0, 0.05 * env, 0.50 * env, 0.12 * env],
            MotionClipId::WarmComfortSway => [2.0 * d * env, 1.5 * env, 7.0 * d * env, 4.0 * d * env, 0.0, 0.0, 0.60 * env, 0.08 * env],
            MotionClipId::ThinkChinPonder => [8.0 * d * env, -4.5 * env, 7.5 * d * env, 1.5 * d * env, 0.40 * d * env, 0.28 * env, 0.0, -0.18 * env],
            MotionClipId::ThinkLookUpDrift => [6.5 * d * env, 5.5 * env, 5.0 * d * env, 1.2 * d * env, 0.45 * d * env, 0.48 * env, 0.0, 0.10 * env],
            MotionClipId::ThinkSlowTilt => [3.5 * d * env, -2.0 * env, 10.0 * d * env, 2.0 * d * env, 0.25 * d * env, 0.15 * env, 0.0, -0.10 * env],
            MotionClipId::CuriousHeadTilt => [4.0 * d * env, 2.5 * env, 13.5 * d * env, 2.8 * d * env, 0.12 * d * env, 0.10 * env, 0.15 * env, 0.35 * env],
            MotionClipId::CuriousLeanIn => [2.5 * d * env, 4.5 * env, 7.0 * d * env, 3.0 * d * env, 0.0, 0.10 * env, 0.18 * env, 0.30 * env],
            MotionClipId::CuriousBlinkPerk => [3.0 * d * env, 3.0 * env, 8.5 * d * env, 2.2 * d * env, 0.15 * d * env, 0.12 * env, 0.20 * env, 0.40 * env],
            MotionClipId::ShockStartleBack => [3.0 * d * env, 7.5 * env, 4.5 * d * env, -4.0 * d * env, 0.0, 0.15 * env, 0.0, 0.85 * env],
            MotionClipId::ShockWideEyes => [2.0 * d * env, 5.0 * env, 3.0 * d * env, -2.0 * d * env, 0.0, 0.10 * env, 0.0, 0.90 * env],
            MotionClipId::ShockQuickGasp => [4.5 * d * env, 6.0 * env, 6.0 * d * env, -3.0 * d * env, 0.1 * d * env, 0.12 * env, 0.0, 0.78 * env],
            MotionClipId::ShyLookAwayBlush => [12.0 * d * env, -6.5 * env, 8.0 * d * env, 2.8 * d * env, 0.65 * d * env, -0.22 * env, 0.35 * env, -0.12 * env],
            MotionClipId::ShyFidgetTilt => [7.5 * d * env, -4.0 * env, 11.0 * d * env, 4.2 * d * env, 0.45 * d * env, -0.18 * env, 0.40 * env, -0.08 * env],
            MotionClipId::ShyHideSmile => [5.5 * d * env, -8.0 * env, 6.0 * d * env, 2.0 * d * env, 0.35 * d * env, -0.28 * env, 0.55 * env, -0.05 * env],
            MotionClipId::PoutCheekTurn => [11.0 * d * env, -3.5 * env, 7.5 * d * env, 2.5 * d * env, -0.45 * d * env, 0.0, 0.0, -0.52 * env],
            MotionClipId::PoutSighDrop => [2.5 * d * env, -7.5 * env, 5.0 * d * env, 1.5 * d * env, 0.0, -0.25 * env, 0.0, -0.48 * env],
            MotionClipId::PoutMildShake => [8.0 * d * env * wave, -2.5 * env, 5.5 * d * env, 2.0 * d * env, -0.20 * d * env, 0.0, 0.0, -0.45 * env],
            MotionClipId::SleepySlowNod => [1.5 * d * env, -9.5 * env, 6.0 * d * env, 2.2 * d * env, 0.0, -0.30 * env, 0.15 * env, -0.25 * env],
            MotionClipId::SleepyYawnSway => [3.0 * d * env, 3.0 * env, 8.5 * d * env, 3.5 * d * env, 0.0, -0.20 * env, 0.25 * env, -0.18 * env],
            MotionClipId::SleepyHeavyBlink => [1.0 * d * env, -5.0 * env, 4.5 * d * env, 1.5 * d * env, 0.0, -0.35 * env, 0.10 * env, -0.30 * env],
        }
    }

    /// 60fps 推进一帧，产出四层调音台混合后的抽象骨骼/表情参数帧。
    pub fn tick(&mut self, dt_raw: f32, speaking_energy: f32) -> RigParameterFrame {
        let dt = dt_raw.clamp(0.001, 0.05);
        self.time_sec += dt;

        // 1. 非对称情绪余韵衰减（随调参档案控制，默认激动度 6s 较快平复，愉悦度 22s 温和留温）
        let arousal_decay = (-dt / self.profile.arousal_decay_sec).exp();
        let valence_decay = (-dt / self.profile.valence_decay_sec).exp();
        let blush_decay = (-dt / 9.0).exp();
        self.target_arousal = 0.18 + (self.target_arousal - 0.18) * arousal_decay;
        self.target_valence *= valence_decay;
        self.target_blush *= blush_decay;

        // 2. 二阶临界阻尼弹簧平滑追踪（无阶跃、无振铃过冲）
        Self::step_critical_spring(&mut self.valence, &mut self.valence_vel, self.target_valence, 5.5, dt);
        Self::step_critical_spring(&mut self.arousal, &mut self.arousal_vel, self.target_arousal, 6.2, dt);
        self.blush_level += (self.target_blush - self.blush_level) * (1.0 - (-dt * 4.5).exp());

        // 3. 推进瞬时动作与旧动作交叉淡出
        if let Some(m) = self.active_motion.as_mut() {
            m.elapsed_sec += dt;
        }
        if self.active_motion.as_ref().map(|m| m.is_finished()).unwrap_or(false) {
            self.active_motion = None;
        }
        if let Some(pm) = self.prev_motion.as_mut() {
            pm.elapsed_sec += dt;
            self.prev_fade = (self.prev_fade - dt * 4.5).max(0.0);
            if self.prev_fade <= 0.001 || pm.is_finished() {
                self.prev_motion = None;
                self.prev_fade = 0.0;
            }
        }

        // 4. 不规则自然眨眼状态机（2.4s~6.2s 伪随机间隔，18% 概率自然双连眨）
        let mut blink_val = 0.0_f32;
        if self.blink_active {
            self.blink_phase += dt / 0.17;
            if self.blink_phase >= 1.0 {
                self.blink_active = false;
                self.blink_phase = 0.0;
                if self.pending_double_blink {
                    self.pending_double_blink = false;
                    self.blink_timer = self.rng.range_f32(0.08, 0.15);
                } else {
                    self.blink_timer = self.rng.range_f32(2.4, 6.2);
                }
            } else {
                blink_val = (self.blink_phase * std::f32::consts::PI).sin();
            }
        } else {
            self.blink_timer -= dt;
            if self.blink_timer <= 0.0 {
                self.blink_active = true;
                self.blink_phase = 0.0;
                self.pending_double_blink = self.rng.next_f32() < 0.18;
            }
        }

        // 5. Layer A：低频平滑连续底噪（呼吸微晃 + 眼球缓慢扫视弹幕区/镜头）
        let t = self.time_sec;
        let idle_yaw = smooth_noise_1d(t * 0.28, self.noise_seed ^ 0x11) * 3.8;
        let idle_pitch = smooth_noise_1d(t * 0.22, self.noise_seed ^ 0x22) * 2.2
            + (t * 1.45).sin() * 0.9; // 呼吸起伏
        let idle_roll = smooth_noise_1d(t * 0.24, self.noise_seed ^ 0x33) * 2.8;
        let idle_sway = smooth_noise_1d(t * 0.19, self.noise_seed ^ 0x44) * 2.1;
        let idle_eye_x = smooth_noise_1d(t * 0.42, self.noise_seed ^ 0x55) * 0.26;
        let idle_eye_y = smooth_noise_1d(t * 0.35, self.noise_seed ^ 0x66) * 0.14;

        // 6. Layer B：连续 V/A 基础表情底色
        let va_eye_smile = self.valence.max(0.0) * 0.55;
        let va_brow_y = (self.valence * 0.32 + (self.arousal - 0.25) * 0.35).clamp(-0.7, 0.7);
        let va_mouth_form = self.valence.clamp(-1.0, 1.0);
        let sleepy_lid = if self.arousal < 0.14 {
            ((0.14 - self.arousal) / 0.14) * 0.32
        } else {
            0.0
        };

        // 7. Layer C：瞬时随机动作冲量叠加（随 StageMode 缩放）
        let mut mot = [0.0_f32; 8];
        if let Some(m) = self.active_motion.as_ref() {
            let cur = Self::eval_motion_pose(m);
            for i in 0..8 {
                mot[i] += cur[i];
            }
        }
        if let Some(pm) = self.prev_motion.as_ref() {
            let prev = Self::eval_motion_pose(pm);
            for i in 0..8 {
                mot[i] += prev[i] * self.prev_fade;
            }
        }
        let mode_scale = self.stage_mode.motion_scale();
        for v in &mut mot {
            *v *= mode_scale;
        }

        // 7.5 双脑模式仪式感过渡叠加（专注态沉稳微颔首，伴随态轻快舒展微倾）
        if let Some(tr) = self.mode_transition.as_ref() {
            let bell = (tr.eased_progress() * std::f32::consts::PI).sin();
            match tr.to_mode {
                BrainModeKind::RouteB => {
                    mot[1] += -4.5 * bell;
                    mot[2] += 3.2 * bell;
                    mot[3] += -1.8 * bell;
                }
                BrainModeKind::RouteA => {
                    mot[1] += 3.2 * bell;
                    mot[2] += -4.2 * bell;
                    mot[3] += 2.4 * bell;
                    mot[6] += 0.25 * bell;
                }
            }
        }

        // 8. Layer D：音节口型包络（快速跨越半透重影区）
        let target_mouth = speaking_energy.clamp(0.0, 1.0);
        let mouth_rate = if target_mouth > self.mouth_open { 24.0 } else { 18.0 };
        self.mouth_open += (target_mouth - self.mouth_open) * (1.0 - (-dt * mouth_rate).exp());

        RigParameterFrame {
            head_yaw: (idle_yaw + mot[0]).clamp(-30.0, 30.0),
            head_pitch: (idle_pitch + mot[1]).clamp(-25.0, 25.0),
            head_roll: (idle_roll + mot[2]).clamp(-24.0, 24.0),
            body_sway: (idle_sway + mot[3]).clamp(-12.0, 12.0),
            eye_x: (idle_eye_x + mot[4]).clamp(-1.0, 1.0),
            eye_y: (idle_eye_y + mot[5]).clamp(-1.0, 1.0),
            eye_smile: (va_eye_smile + mot[6]).clamp(0.0, 1.0),
            brow_y: (va_brow_y + mot[7]).clamp(-1.0, 1.0),
            blink: (blink_val.max(sleepy_lid)).clamp(0.0, 1.0),
            mouth_open: self.mouth_open.clamp(0.0, 1.0),
            mouth_form: va_mouth_form,
            blush: self.blush_level.clamp(0.0, 1.0),
            valence: self.valence.clamp(-1.0, 1.0),
            arousal: self.arousal.clamp(0.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizer_strips_code_tools_host_injections_and_prevents_false_emotions() {
        // 1. 纯宿主时间与运行时上下文注入帧必须被彻底屏蔽
        let host_injected = "Time sampled while preparing turn 126, step 1: 2026-10-29T00:38:08+08:00[Asia/Hong_Kong]\nBrowser time zone for this request: Asia/Hong_Kong.\nElapsed since the preceding model-visible message: 24s";
        let (san, sig) = analyze_user_message_for_listening(host_injected);
        assert!(san.is_empty_for_emotion());
        assert!(sig.is_none());

        let runtime_ctx = concat!(
            "Current runtime context. This snapshot supersedes earlier runtime-context snapshots.\n\n",
            "Current working directory: \"C:\\\\workspace\\\\demo\".\n\n",
            "Current DSH file policy: danger-full-access.\n",
            "Approval prompts are disabled in this session.\n\n",
            "# SELF · 定长自我层（测试角色）\n",
            "晚安 哈哈 好困 害羞\n",
        );
        let (san_rt, sig_rt) = analyze_user_message_for_listening(runtime_ctx);
        assert!(san_rt.is_system_injected, "整帧宿主快照应整体隔离，不漏入后半段自我层");
        assert!(san_rt.is_empty_for_emotion());
        assert!(sig_rt.is_none());

        // 1b. 工程汇报句里提到“害羞腮红”或源码链接：绝不误判成角色害羞
        let eng_report = "- 在 [live2d.rs](file:///H:/project/src/live2d.rs#L10-L20) 为透明桌宠单独实现了 `draw_deformed_grid_texture_pet`，改用线性预乘顶点色（`R = G = B = A = alpha`），同时将害羞腮红也统一为线性预乘。";
        let (san_rep, sig_rep) = analyze_user_message_for_listening(eng_report);
        assert_eq!(san_rep.stripped_file_links, 1);
        assert!(
            sig_rep.as_ref().map(|s| s.emotion) != Some(EmotionKind::Shy),
            "汇报修复害羞腮红预乘绝不应误判为害羞: {sig_rep:?}"
        );

        // 1c. “你要是困了就别硬撑”应归入温柔关切而非角色自己打瞌睡
        let (_, care_sig) = analyze_user_message_for_listening("你要是困了就别硬撑，早点休息吧");
        assert_eq!(
            care_sig.as_ref().map(|s| s.emotion),
            Some(EmotionKind::Warm),
            "劝对方早睡应为温柔关切而非自己犯困: {care_sig:?}"
        );

        // 2. 夹带报错代码块、堆栈、路径与行内代码的工程消息：绝不把 panic/fatal/error 误判为惊恐或委屈
        let eng_msg = concat!(
            "帮我看一下这里：\n",
            "```rust\n",
            "panic!(\"fatal error: 炸了 崩溃了\");\n",
            "```\n",
            "报错在 `fatal_crash.rs` C:\\demo\\src\\main.rs\n",
            "thread 'main' panicked at src/main.rs:10\n",
            "{\"ok\": false, \"error\": \"fatal\"}\n",
        );
        let (san2, sig2) = analyze_user_message_for_listening(eng_msg);
        assert_eq!(san2.stripped_code_blocks, 1);
        assert!(san2.stripped_inline_code >= 1);
        assert!(san2.stripped_noise_lines >= 2);
        assert!(sig2.is_none(), "纯工程代码上下文不应触发情绪: {sig2:?}");

        // 3. 混合消息中的人类口语部分仍能被干净提取
        let mixed = "哈哈终于搞定啦！\n```js\nthrow new Error('fatal');\n```\n太丝滑了";
        let (san3, sig3) = analyze_user_message_for_listening(mixed);
        assert!(san3.clean.contains("终于搞定"));
        assert!(!san3.clean.contains("fatal"));
        let s3 = sig3.expect("口语开心情绪应保留");
        assert_eq!(s3.emotion, EmotionKind::Happy);
        assert!(s3.intensity <= 0.35, "倾听预热强度必须限幅 <=0.35");
    }

    #[test]
    fn negation_and_sarcasm_do_not_trigger_naive_happy() {
        let (_, neg_sig) = analyze_user_message_for_listening("今天一点都不开心，好难受");
        let ns = neg_sig.expect("应识别出低落/轻嗔");
        assert_eq!(ns.emotion, EmotionKind::Pout);

        let (_, tease_sig) = analyze_user_message_for_listening("呵呵你可真行，真是个小天才");
        let ts = tease_sig.expect("反讽应识别为调侃坏笑");
        assert_eq!(ts.emotion, EmotionKind::Tease);
    }

    #[test]
    fn streaming_parser_handles_split_inline_tags_and_sentence_fallback() {
        let mut parser = StreamingEmotionParser::new();
        let chunks = [
            "[e:sh",
            "ock,0.75]哎呀这可把我吓一跳！",
            "[e:think,0.5]不过仔细一想，",
            "[e:tease,0.82]你这操作其实还挺好笑的哈哈！",
        ];
        let mut visible = String::new();
        let mut signals = Vec::new();
        for ch in chunks {
            let out = parser.push_chunk(ch);
            visible.push_str(&out.visible_text);
            signals.extend(out.signals);
        }
        let tail = parser.finish_turn();
        visible.push_str(&tail.visible_text);
        signals.extend(tail.signals);

        assert_eq!(
            visible,
            "哎呀这可把我吓一跳！不过仔细一想，你这操作其实还挺好笑的哈哈！"
        );
        assert_eq!(signals.len(), 3);
        assert_eq!(signals[0].emotion, EmotionKind::Shock);
        assert_eq!(signals[1].emotion, EmotionKind::Think);
        assert_eq!(signals[2].emotion, EmotionKind::Tease);

        // 无标签纯文本应触发轻量句末补帧
        parser.reset_turn();
        let out = parser.push_chunk("今天辛苦啦，早点休息吧~");
        let tail2 = parser.finish_turn();
        let all_fb: Vec<_> = out.signals.into_iter().chain(tail2.signals).collect();
        assert_eq!(all_fb.len(), 1);
        assert_eq!(all_fb[0].emotion, EmotionKind::Warm);
        assert_eq!(all_fb[0].source, EmotionSource::ProsodyFallback);
        assert!(all_fb[0].intensity <= 0.30);

        // 围栏代码块与行内反引号中的 `[e:shock]` / `[act:shy]` 与注释绝不触发情绪，且 100% 原样透出显示
        parser.reset_turn();
        let code_doc = "示例用法为 `[act:shy]` 与 `[e:shock,0.9]`：\n```rust\n// 哈哈 卧槽 害羞\nlet tag = \"[e:happy,0.9]\";\n```\n";
        let mut vis_code = String::new();
        let mut sigs_code = Vec::new();
        for chunk in code_doc.as_bytes().chunks(7) {
            // 按 UTF-8 安全切分验证跨 chunk 边界
            let _ = chunk;
        }
        let mut pos = 0usize;
        while pos < code_doc.len() {
            let mut end = (pos + 9).min(code_doc.len());
            while end < code_doc.len() && !code_doc.is_char_boundary(end) {
                end += 1;
            }
            let r = parser.push_chunk(&code_doc[pos..end]);
            vis_code.push_str(&r.visible_text);
            sigs_code.extend(r.signals);
            pos = end;
        }
        let r_end = parser.finish_turn();
        vis_code.push_str(&r_end.visible_text);
        sigs_code.extend(r_end.signals);
        assert_eq!(vis_code, code_doc, "代码块与行内代码中的标签示例必须原样展示不剥离");
        assert!(
            sigs_code.is_empty(),
            "代码块与行内代码绝不应触发情绪信号: {sigs_code:?}"
        );
    }

    #[test]
    fn va_spring_is_smooth_and_controlled_random_avoids_repeats() {
        let mut dir = StageDirector::new(20261205);
        assert_eq!(dir.stage_mode, StageMode::TalkLive);

        // 1. 去重动作池压测：连续触发 40 次 Happy，连续重复率应显著低于纯随机（4 选 1 纯随机约 25%）
        let mut consecutive_dups = 0usize;
        let mut prev_clip = None;
        let mut pos_dirs = 0usize;
        let mut neg_dirs = 0usize;
        let happy_band = dir.profile().motion_band_for(EmotionKind::Happy);
        for _ in 0..40 {
            let inst = dir.push_emotion_signal(&EmotionSignal::new(
                EmotionKind::Happy,
                0.8,
                EmotionSource::InlineTag,
                0.95,
            ));
            assert!(
                (happy_band.amp_min..=happy_band.amp_max).contains(&inst.amp_scale),
                "amp_scale={} 应落在情绪灵敏度区间 [{}, {}]",
                inst.amp_scale,
                happy_band.amp_min,
                happy_band.amp_max
            );
            if inst.direction > 0.0 {
                pos_dirs += 1;
            } else {
                neg_dirs += 1;
            }
            if prev_clip == Some(inst.clip) {
                consecutive_dups += 1;
            }
            prev_clip = Some(inst.clip);
        }
        assert!(
            consecutive_dups <= 5,
            "去重动作池应强抑制连续重复，实际 consecutive_dups={consecutive_dups}"
        );
        assert!(pos_dirs >= 10 && neg_dirs >= 10, "左右方向应自然均衡: +{pos_dirs} / -{neg_dirs}");

        // 2. 60fps 平滑度与非对称余韵验证
        dir.push_emotion_signal(&EmotionSignal::new(
            EmotionKind::Shock,
            0.95,
            EmotionSource::InlineTag,
            0.95,
        ));
        let mut prev = dir.tick(1.0 / 60.0, 0.5);
        let mut max_d_roll = 0.0_f32;
        let mut max_d_val = 0.0_f32;
        for _ in 0..300 {
            let cur = dir.tick(1.0 / 60.0, 0.2);
            max_d_roll = max_d_roll.max((cur.head_roll - prev.head_roll).abs());
            max_d_val = max_d_val.max((cur.valence - prev.valence).abs());
            prev = cur;
        }
        assert!(max_d_roll < 2.2, "60fps 单帧歪头跳变应平滑: {max_d_roll}");
        assert!(max_d_val < 0.08, "60fps 单帧愉悦度跳变应平滑: {max_d_val}");

        // 3. 显式双机位切换不影响情绪，只收敛动作幅度
        dir.set_stage_mode(StageMode::WorkScreenShare);
        assert_eq!(dir.stage_mode, StageMode::WorkScreenShare);
        assert!(dir.stage_mode.motion_scale() < StageMode::TalkLive.motion_scale());
    }

    #[test]
    fn sensitivity_allocation_shifts_recognition_and_motion_random_bands() {
        let balanced = EmotionTuningProfile::from_preset(TuningBiasPreset::Balanced);
        let lively = EmotionTuningProfile::from_preset(TuningBiasPreset::Lively);
        let calm = EmotionTuningProfile::from_preset(TuningBiasPreset::Calm);

        // 1. 活泼情绪与高灵敏度会把动作幅度随机区间上移到更大数值，低灵敏度则收敛
        let b_happy = balanced.motion_band_for(EmotionKind::Happy);
        let l_happy = lively.motion_band_for(EmotionKind::Happy);
        let c_happy = calm.motion_band_for(EmotionKind::Happy);
        let b_sleepy = balanced.motion_band_for(EmotionKind::Sleepy);
        assert!(l_happy.amp_min > b_happy.amp_min && l_happy.amp_max > b_happy.amp_max);
        assert!(b_happy.amp_max > c_happy.amp_max);
        assert!(b_happy.amp_max > b_sleepy.amp_max, "更活泼的开心区间应大于慵懒困倦");
        assert!(l_happy.amp_max <= 1.62, "高灵敏度动作幅度仍需严守防穿模红线");

        // 2. 实际 50 次采样均值随灵敏度单调抬升
        let mut dir_lively = StageDirector::with_profile(20261205, lively.clone());
        let mut dir_calm = StageDirector::with_profile(20261205, calm.clone());
        let sig = EmotionSignal::new(EmotionKind::Happy, 0.75, EmotionSource::InlineTag, 0.95);
        let avg_lively: f32 = (0..50).map(|_| dir_lively.push_emotion_signal(&sig).amp_scale).sum::<f32>() / 50.0;
        let avg_calm: f32 = (0..50).map(|_| dir_calm.push_emotion_signal(&sig).amp_scale).sum::<f32>() / 50.0;
        assert!(avg_lively > avg_calm + 0.30, "活泼倾向采样均值({avg_lively})应显著高于沉静({avg_calm})");

        // 3. 分情绪灵敏度分配同样能影响轻口语识别与解析中文覆盖字符串
        let overrides = parse_sensitivity_overrides("开心=1.6, 温柔=0.5, shock=0.4").expect("应支持中英文覆盖");
        let mut custom = EmotionTuningProfile::default();
        custom.apply_sensitivity_overrides(&overrides);
        assert!((custom.sensitivity(EmotionKind::Happy) - 1.6).abs() < 0.001);
        assert!((custom.sensitivity(EmotionKind::Warm) - 0.5).abs() < 0.001);
        assert!((custom.sensitivity(EmotionKind::Shock) - 0.4).abs() < 0.001);

        // 4. 非法极端 JSON 值归一化时强制落回安全边界
        let mut wild = EmotionTuningProfile::default();
        wild.base_trigger_threshold = -9.0;
        wild.global_amp_scale = 99.0;
        wild.set_sensitivity(EmotionKind::Happy, 99.0);
        let safe = wild.normalized();
        assert!((0.24..=0.72).contains(&safe.base_trigger_threshold));
        assert!((0.65..=1.35).contains(&safe.global_amp_scale));
        assert!((0.30..=2.00).contains(&safe.sensitivity(EmotionKind::Happy)));
    }

    #[test]
    fn phase1_mode_transition_lifecycle_and_all_ten_delegated_emotions() {
        let mut dir = StageDirector::new(20261205);
        assert_eq!(dir.brain_mode(), BrainModeKind::RouteA);
        assert!(dir.active_transition().is_none());

        // 同模式重复调用不产生多余过渡
        assert!(dir.start_mode_transition(BrainModeKind::RouteA).is_none());

        // 1. 显式切至专注（路线B）：生成 switch_to_focus_ceremony 仪式感提示并平稳推进至完成
        let tr = dir
            .start_mode_transition(BrainModeKind::RouteB)
            .expect("RouteA -> RouteB 应创建 ModeTransition");
        assert_eq!(dir.brain_mode(), BrainModeKind::RouteB);
        assert_eq!(tr.from_mode, BrainModeKind::RouteA);
        assert_eq!(tr.to_mode, BrainModeKind::RouteB);
        assert_eq!(tr.progress, 0.0);
        assert_eq!(tr.rig_cue.as_deref(), Some("switch_to_focus_ceremony"));
        assert!(dir.active_transition().is_some());

        // 中段推进：progress 严格在 (0, 1) 且 rig 参数有限平滑
        let mid = dir.tick_transition(0.20).expect("中段过渡应保持活跃");
        assert!(mid.progress > 0.2 && mid.progress < 0.5);
        assert!(mid.eased_progress() > 0.0 && mid.eased_progress() < 1.0);
        let frame_mid = dir.tick(1.0 / 60.0, 0.0);
        assert!(frame_mid.head_pitch.is_finite() && frame_mid.head_roll.is_finite());

        // 继续推进直至过渡完成并自动清空
        for _ in 0..8 {
            let _ = dir.tick_transition(0.10);
        }
        assert!(dir.active_transition().is_none(), "完成后 active_transition 应归位 None");

        // 2. 切回伴随（路线A）：产出 switch_to_companion_ceremony
        let tr_back = dir
            .start_mode_transition(BrainModeKind::RouteA)
            .expect("RouteB -> RouteA 应创建 ModeTransition");
        assert_eq!(
            tr_back.rig_cue.as_deref(),
            Some("switch_to_companion_ceremony")
        );

        // 3. 覆盖全部 10 类来自 delegate_to_backend 的 EmotionKind 代码
        for &kind in &EmotionKind::ALL {
            let (sig, inst) = dir.push_delegated_emotion(kind.code(), 0.78);
            assert_eq!(sig.emotion, kind);
            assert_eq!(inst.emotion, kind);
            assert_eq!(dir.current_emotion(), kind);
            let mut last_frame = RigParameterFrame::default();
            for _ in 0..10 {
                last_frame = dir.tick(1.0 / 60.0, 0.35);
            }
            assert!(last_frame.valence.is_finite() && (-1.0..=1.0).contains(&last_frame.valence));
            assert!(last_frame.arousal.is_finite() && (0.0..=1.0).contains(&last_frame.arousal));
            assert!(last_frame.blush.is_finite() && (0.0..=1.0).contains(&last_frame.blush));
            if kind == EmotionKind::Shy {
                assert!(last_frame.blush > 0.15, "Shy 情绪应显著驱动脸红参数: {}", last_frame.blush);
            }
        }
    }

    #[test]
    fn phase3_ceremony_frame_enter_leave_focus_and_custom_cue_override() {
        let mut dir = StageDirector::new(20261206);
        assert!(dir.ceremony_frame().is_none());

        // 1. EnterFocus: 默认 switch_to_focus_ceremony，钟形包络起止为 0、中点峰值 1，星环由 1.25 收敛至 0.52
        let tr_enter = dir
            .start_mode_transition(BrainModeKind::RouteB)
            .expect("RouteA -> RouteB should start transition");
        assert_eq!(tr_enter.direction(), ModeTransitionDirection::EnterFocus);

        let f0 = dir.ceremony_frame().expect("ceremony frame at start");
        assert_eq!(f0.direction, ModeTransitionDirection::EnterFocus);
        assert_eq!(f0.rig_cue, "switch_to_focus_ceremony");
        assert!(f0.envelope.abs() < 1e-5);
        assert!(f0.aura_ring_alpha.abs() < 1e-5);
        assert!((f0.aura_ring_radius_norm - 1.25).abs() < 1e-4);

        // 推进到中点（duration_sec = 0.65 -> ~0.325s）
        let _ = dir.tick_transition(0.20);
        let _ = dir.tick_transition(0.125);
        let f_mid = dir.ceremony_frame().expect("ceremony frame at mid");
        assert!(f_mid.envelope > 0.99, "envelope at midpoint={}", f_mid.envelope);
        assert!(f_mid.aura_ring_alpha > 0.70 && f_mid.aura_ring_alpha <= 0.72);
        assert!(
            f_mid.aura_ring_radius_norm < f0.aura_ring_radius_norm
                && f_mid.aura_ring_radius_norm > 0.52,
            "EnterFocus 星环应平滑收敛: {}",
            f_mid.aura_ring_radius_norm
        );
        assert!(f_mid.head_nod_deg < 0.0, "EnterFocus 应呈沉稳颔首");

        // 直接评估 progress=1.0 终帧：包络与光环透明度回落至 0，星环半径落定 0.52
        let tr_end = ModeTransition {
            progress: 1.0,
            ..tr_enter
        };
        let f_end = ModeTransitionCeremonyFrame::from_transition(&tr_end);
        assert!(f_end.envelope.abs() < 1e-5);
        assert!(f_end.aura_ring_alpha.abs() < 1e-5);
        assert!((f_end.aura_ring_radius_norm - 0.52).abs() < 1e-4);

        // 2. LeaveFocus: 默认 switch_to_companion_ceremony，星环由 0.48 舒展至 1.32，轻盈上浮
        let tr_leave = dir
            .start_mode_transition(BrainModeKind::RouteA)
            .expect("RouteB -> RouteA should start transition");
        assert_eq!(tr_leave.direction(), ModeTransitionDirection::LeaveFocus);
        let l0 = dir.ceremony_frame().expect("leave start frame");
        assert_eq!(l0.rig_cue, "switch_to_companion_ceremony");
        assert!((l0.aura_ring_radius_norm - 0.48).abs() < 1e-4);

        let _ = dir.tick_transition(0.20);
        let _ = dir.tick_transition(0.125);
        let l_mid = dir.ceremony_frame().expect("leave mid frame");
        assert!(l_mid.aura_ring_radius_norm > l0.aura_ring_radius_norm);
        assert!(l_mid.body_lift_px < -7.5, "LeaveFocus 中点应轻盈上浮: {}", l_mid.body_lift_px);
        assert!(l_mid.scale_pulse > 1.02, "LeaveFocus 中点应轻盈微胀: {}", l_mid.scale_pulse);

        let l_end = ModeTransitionCeremonyFrame::from_transition(&ModeTransition {
            progress: 1.0,
            ..tr_leave
        });
        assert!((l_end.aura_ring_radius_norm - 1.32).abs() < 1e-4);
        assert!(l_end.envelope.abs() < 1e-5);

        // 3. 自定义 rig_cue 覆盖与空白回退
        let tr_custom = dir
            .start_mode_transition_with_cue(
                BrainModeKind::RouteB,
                Some("  custom_focus_rig_cue  ".to_string()),
            )
            .expect("custom cue EnterFocus");
        assert_eq!(tr_custom.rig_cue.as_deref(), Some("custom_focus_rig_cue"));
        let fc = dir.ceremony_frame().expect("custom ceremony frame");
        assert_eq!(fc.rig_cue, "custom_focus_rig_cue");

        let tr_blank = dir
            .start_mode_transition_with_cue(BrainModeKind::RouteA, Some("   ".to_string()))
            .expect("blank cue should fall back");
        assert_eq!(
            tr_blank.rig_cue.as_deref(),
            Some("switch_to_companion_ceremony")
        );

        // 4. MEDIUM-3 回归：非有限 progress / dt（NaN / Inf）绝不产出 NaN 且不卡死过渡
        let tr_nan = ModeTransition {
            progress: f32::NAN,
            ..tr_blank.clone()
        };
        assert!(tr_nan.is_finished(), "NaN progress 必须视为已完成防止永久卡死");
        assert!(tr_nan.eased_progress().is_finite());
        let f_nan = ModeTransitionCeremonyFrame::from_transition(&tr_nan);
        assert!(f_nan.eased.is_finite());
        assert!(f_nan.envelope.is_finite());
        assert!(f_nan.aura_ring_alpha.is_finite());
        assert!(f_nan.aura_ring_radius_norm.is_finite());
        assert!(f_nan.scale_pulse.is_finite());
        assert!(f_nan.body_lift_px.is_finite());
        assert!(f_nan.head_nod_deg.is_finite());

        let _ = dir.tick_transition(f32::NAN);
        let _ = dir.tick_transition(f32::INFINITY);
        if let Some(cf) = dir.ceremony_frame() {
            assert!(cf.eased.is_finite() && cf.aura_ring_alpha.is_finite() && cf.scale_pulse.is_finite());
        }
    }
}
