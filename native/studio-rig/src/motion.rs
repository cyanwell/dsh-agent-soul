//! SoulRig v4 五层实时动画混合器与商业级编舞时间轴引擎 (`motion.rs`)。
//!
//! 特性：
//! - 纯 Rust `MotionClip` / `MotionTrack` / `MotionKeyframe` / `EasingMode`（全字段 `serde(default)` 兼容）；
//! - 支持 `Linear` / `EaseInOut` / `EaseOutCubic` / `EaseInCubic` / `Spring` / **`CubicBezier(x1, y1, x2, y2)`**
//!   （牛顿-拉夫逊法 + 二分兜底反解，原生支持预备反冲与过冲弹动曲线）；
//! - **5 层实时动画混合器**（`BaseIdle` / `BehaviorGaze` / `GestureAction` / `ExpressionOverlay` / `PhysicsSecondary`）
//!   支持局部 **通道遮罩 (`ChannelMask`)** 与 `Overwrite` / `Blend` / `Additive` 三种混合模式：
//!   播放挥手/托腮/比心/指点动作时只控制目标肢体与表情通道，绝不吞噬鼠标追视与基础呼吸！
//! - 内置 **13 套**商业级 3D 生命力编舞动作（升级原有 10 套注入预备反冲、错相延迟跟拍、CubicBezier 与手腕/手势联动
//!   + 新增 3 套自由双臂多手势旗舰动作：`heart_hands`、`point_explain`、`gentle_stretch`）。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::ir::*;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EasingMode {
    Linear,
    #[default]
    EaseInOut,
    EaseOutCubic,
    EaseInCubic,
    Spring,
    /// CSS/AfterEffects 标准三次贝塞尔缓动 `(x1, y1, x2, y2)`（牛顿法反解，支持 `y` 超出 `[0, 1]` 表达反冲/过冲）
    CubicBezier(f32, f32, f32, f32),
    /// 阶跃（对应 Cubism motion3 的 Stepped 段）：整段保持上一个关键帧的值，到本关键帧时刻才跳到本帧的值。
    /// 用于手势槽号这类离散参数：插值会依次经过中间的槽。
    Stepped,
    /// 反阶跃（对应 Cubism motion3 的 InverseStepped 段）：一进入本段就跳到本关键帧的值。
    InverseStepped,
}

impl EasingMode {
    #[inline]
    pub fn apply(self, t: f32) -> f32 {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            EasingMode::Linear => t,
            EasingMode::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
                }
            }
            EasingMode::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            EasingMode::EaseInCubic => t * t * t,
            EasingMode::Spring => {
                if t <= 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else {
                    let omega = std::f32::consts::PI * 2.5;
                    let raw = 1.0 - (-6.0 * t).exp() * (omega * t).cos();
                    let end_val = 1.0 - (-6.0f32).exp() * omega.cos();
                    if end_val.abs() > 1e-5 {
                        raw / end_val
                    } else {
                        t
                    }
                }
            }
            EasingMode::CubicBezier(x1, y1, x2, y2) => eval_cubic_bezier(t, x1, y1, x2, y2),
            EasingMode::Stepped => {
                if t >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
            EasingMode::InverseStepped => {
                if t > 0.0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// 标准三次贝塞尔缓动求解：给定时间 $t \in [0, 1]$，用牛顿-拉夫逊法（带区间二分兜底）反解 $B_x(u) = t$，再求 $B_y(u)$。
fn eval_cubic_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let x1 = if x1.is_finite() { x1.clamp(0.0, 1.0) } else { 0.25 } as f64;
    let x2 = if x2.is_finite() { x2.clamp(0.0, 1.0) } else { 0.75 } as f64;
    let y1 = if y1.is_finite() { y1.clamp(-2.5, 3.5) } else { 0.0 } as f64;
    let y2 = if y2.is_finite() { y2.clamp(-2.5, 3.5) } else { 1.0 } as f64;

    // 多项式系数：B(u) = ((a*u + b)*u + c)*u
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;

    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;

    let sample_x = |u: f64| ((ax * u + bx) * u + cx) * u;
    let sample_dx = |u: f64| (3.0 * ax * u + 2.0 * bx) * u + cx;
    let sample_y = |u: f64| ((ay * u + by) * u + cy) * u;

    let target = t as f64;
    let mut u = target;
    let mut lo = 0.0f64;
    let mut hi = 1.0f64;

    // 牛顿-拉夫逊迭代 8 轮，同步收紧二分包围区间以保证绝对收敛
    for _ in 0..8 {
        let err = sample_x(u) - target;
        if err.abs() < 1e-6 {
            break;
        }
        if err < 0.0 {
            lo = lo.max(u);
        } else {
            hi = hi.min(u);
        }
        let d = sample_dx(u);
        if d.abs() > 1e-6 {
            let cand = u - err / d;
            if cand > lo && cand < hi {
                u = cand;
                continue;
            }
        }
        u = 0.5 * (lo + hi);
    }

    // 若仍未达精度，二分兜底精化
    if (sample_x(u) - target).abs() > 1e-5 {
        for _ in 0..16 {
            let mid = 0.5 * (lo + hi);
            let err = sample_x(mid) - target;
            if err.abs() < 1e-6 {
                u = mid;
                break;
            }
            if err < 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
            u = mid;
        }
    }

    sample_y(u.clamp(0.0, 1.0)) as f32
}

/// 5 层实时动画混合器槽位（按枚举值由低到高依次求值叠加）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MotionLayerSlot {
    /// 第 0 层：基础待机与呼吸律动
    BaseIdle = 0,
    /// 第 1 层：实时追视与微动
    BehaviorGaze = 1,
    /// 第 2 层：局部肢体与手势表演（默认主播放槽）
    #[default]
    GestureAction = 2,
    /// 第 3 层：表情叠加/覆盖
    ExpressionOverlay = 3,
    /// 第 4 层：次级物理修正叠加
    PhysicsSecondary = 4,
}

impl MotionLayerSlot {
    pub const ALL: [Self; 5] = [
        Self::BaseIdle,
        Self::BehaviorGaze,
        Self::GestureAction,
        Self::ExpressionOverlay,
        Self::PhysicsSecondary,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// 动画层与底层实时参数之间的混合模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MotionBlendMode {
    /// 传统覆写混合（从入场快照 Cross-Fade 至轨道值，100% 兼容旧版）
    #[default]
    Overwrite,
    /// 实时权重混合（相对当前帧已有参数值按权重平滑插值）
    Blend,
    /// 增量叠加（按 `(sample - param_default) * weight` 叠加至当前帧参数，绝不覆盖鼠标追视！）
    Additive,
}

/// 局部参数通道遮罩（用于让挥手/托腮/比心动作只驱动指定部位，保护鼠标追视和基础呼吸不被吞噬）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChannelMask(pub u32);

impl Default for ChannelMask {
    fn default() -> Self {
        Self::ALL
    }
}

impl ChannelMask {
    pub const HEAD: Self = Self(1 << 0);
    pub const EYES: Self = Self(1 << 1);
    pub const GAZE: Self = Self(1 << 2);
    pub const BROWS: Self = Self(1 << 3);
    pub const MOUTH: Self = Self(1 << 4);
    pub const BODY: Self = Self(1 << 5);
    pub const BREATH: Self = Self(1 << 6);
    pub const ARM_L: Self = Self(1 << 7);
    pub const ARM_R: Self = Self(1 << 8);
    pub const HANDS: Self = Self(1 << 9);
    pub const EXPRESSION: Self = Self(1 << 10);
    pub const PHYSICS: Self = Self(1 << 11);

    pub const ALL: Self = Self(0x0FFF);

    /// 局部动作推荐遮罩：驱动双臂/手势/表情/嘴/眉/眼睑/头身姿态，**严格放行鼠标追视 (`GAZE`) 与基础呼吸 (`BREATH`)**！
    pub const GESTURE_PRESERVE_GAZE: Self = Self(
        Self::HEAD.0
            | Self::EYES.0
            | Self::BROWS.0
            | Self::MOUTH.0
            | Self::BODY.0
            | Self::ARM_L.0
            | Self::ARM_R.0
            | Self::HANDS.0
            | Self::EXPRESSION.0,
    );

    /// 纯双臂与手势局部遮罩（完全保留头部、表情、追视与呼吸）。
    pub const ARMS_AND_HANDS: Self = Self(Self::ARM_L.0 | Self::ARM_R.0 | Self::HANDS.0);

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    #[inline]
    pub const fn contains(self, bit: Self) -> bool {
        (self.0 & bit.0) == bit.0
    }

    /// 判定给定参数 ID 所属的语义通道位。
    pub fn bit_for_param(param_id: &str) -> Self {
        match param_id {
            PARAM_ANGLE_X | PARAM_ANGLE_Y | PARAM_ANGLE_Z => Self::HEAD,
            PARAM_EYE_BALL_X | PARAM_EYE_BALL_Y => Self::GAZE,
            PARAM_EYE_L_OPEN
            | PARAM_EYE_R_OPEN
            | PARAM_EYE_L_SMILE
            | PARAM_EYE_R_SMILE
            | PARAM_EYE_PUPIL_SCALE => Self::EYES,
            PARAM_BROW_L_Y | PARAM_BROW_R_Y | PARAM_BROW_L_ANGLE | PARAM_BROW_R_ANGLE => {
                Self::BROWS
            }
            PARAM_MOUTH_OPEN_Y | PARAM_MOUTH_FORM | PARAM_MOUTH_PUCKER => Self::MOUTH,
            PARAM_CHEEK_BLUSH | PARAM_CHEEK_PUFF => Self::EXPRESSION,
            PARAM_BREATH => Self::BREATH,
            PARAM_BODY_ANGLE_X
            | PARAM_BODY_ANGLE_Y
            | PARAM_BODY_ANGLE_Z
            | PARAM_BODY_POS_X
            | PARAM_BODY_POS_Y
            | PARAM_BODY_SCALE => Self::BODY,
            PARAM_ARM_L_SHOULDER
            | PARAM_ARM_L_ELBOW
            | PARAM_ARM_L_WRIST
            | PARAM_ARM_L_IK_X
            | PARAM_ARM_L_IK_Y
            | PARAM_ARM_L_IK_WEIGHT => Self::ARM_L,
            PARAM_ARM_R_SHOULDER
            | PARAM_ARM_R_ELBOW
            | PARAM_ARM_R_WRIST
            | PARAM_ARM_R_IK_X
            | PARAM_ARM_R_IK_Y
            | PARAM_ARM_R_IK_WEIGHT => Self::ARM_R,
            PARAM_HAND_L_GESTURE | PARAM_HAND_R_GESTURE => Self::HANDS,
            PARAM_HAIR_FRONT
            | PARAM_HAIR_FRONT_Y
            | PARAM_HAIR_SIDE_L
            | PARAM_HAIR_SIDE_L_TIP
            | PARAM_HAIR_SIDE_R
            | PARAM_HAIR_SIDE_R_TIP
            | PARAM_HAIR_BACK_L
            | PARAM_HAIR_BACK_L_TIP
            | PARAM_HAIR_BACK_C
            | PARAM_HAIR_BACK_C_TIP
            | PARAM_HAIR_BACK_R
            | PARAM_HAIR_BACK_R_TIP
            | PARAM_ACCESSORY_SWAY
            | PARAM_ACCESSORY_CHAIN
            | PARAM_SLEEVE_CUFF_L
            | PARAM_SLEEVE_CUFF_R
            | PARAM_SKIRT_SWAY
            | PARAM_SKIRT_SWAY_Y
            | PARAM_EYE_HIGHLIGHT_X
            | PARAM_EYE_HIGHLIGHT_Y => Self::PHYSICS,
            _ => Self::EXPRESSION,
        }
    }

    #[inline]
    pub fn allows_param(self, param_id: &str) -> bool {
        let bit = Self::bit_for_param(param_id);
        (self.0 & bit.0) != 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionKeyframe {
    pub time_sec: f32,
    pub value: f32,
    #[serde(default)]
    pub easing: EasingMode,
}

impl MotionKeyframe {
    pub fn new(time_sec: f32, value: f32, easing: EasingMode) -> Self {
        Self {
            time_sec,
            value,
            easing,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionTrack {
    pub param_id: String,
    #[serde(default)]
    pub keyframes: Vec<MotionKeyframe>,
}

impl MotionTrack {
    pub fn new(param_id: impl Into<String>, keyframes: Vec<MotionKeyframe>) -> Self {
        Self {
            param_id: param_id.into(),
            keyframes,
        }
    }

    /// 按时间采样单条参数轨道（零 panic，兼容乱序、空轨道与单关键帧）。
    pub fn sample(&self, time_sec: f32) -> Option<f32> {
        if self.keyframes.is_empty() {
            return None;
        }
        let t = if time_sec.is_finite() { time_sec } else { 0.0 };
        if self.keyframes.len() == 1 {
            return Some(self.keyframes[0].value);
        }

        let first = &self.keyframes[0];
        if t <= first.time_sec {
            return Some(first.value);
        }
        let last = &self.keyframes[self.keyframes.len() - 1];
        if t >= last.time_sec {
            return Some(last.value);
        }

        for pair in self.keyframes.windows(2) {
            let k0 = &pair[0];
            let k1 = &pair[1];
            if t >= k0.time_sec && t <= k1.time_sec {
                let span = k1.time_sec - k0.time_sec;
                if span <= 1e-6 {
                    return Some(k1.value);
                }
                let local_t = ((t - k0.time_sec) / span).clamp(0.0, 1.0);
                let e = k1.easing.apply(local_t);
                return Some(k0.value + (k1.value - k0.value) * e);
            }
        }

        let mut prev: Option<&MotionKeyframe> = None;
        let mut next: Option<&MotionKeyframe> = None;
        for kf in &self.keyframes {
            if kf.time_sec <= t && prev.is_none_or(|p| kf.time_sec >= p.time_sec) {
                prev = Some(kf);
            }
            if kf.time_sec >= t && next.is_none_or(|n| kf.time_sec <= n.time_sec) {
                next = Some(kf);
            }
        }
        match (prev, next) {
            (Some(k0), Some(k1)) => {
                let span = k1.time_sec - k0.time_sec;
                if span <= 1e-6 {
                    Some(k1.value)
                } else {
                    let local_t = ((t - k0.time_sec) / span).clamp(0.0, 1.0);
                    let e = k1.easing.apply(local_t);
                    Some(k0.value + (k1.value - k0.value) * e)
                }
            }
            (Some(k0), None) => Some(k0.value),
            (None, Some(k1)) => Some(k1.value),
            (None, None) => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionClip {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub duration_sec: f32,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub tracks: Vec<MotionTrack>,
}

impl MotionClip {
    /// 判断本动作是否显式包含指定参数轨道。
    pub fn drives_param(&self, param_id: &str) -> bool {
        self.tracks.iter().any(|t| t.param_id == param_id)
    }
}

#[derive(Debug, Clone)]
struct LayerPlaybackState {
    clip: Option<MotionClip>,
    mask: ChannelMask,
    blend_mode: MotionBlendMode,
    layer_weight: f32,
    time_sec: f32,
    fade_in_sec: f32,
    fade_in_elapsed: f32,
    fade_out_sec: f32,
    fade_out_elapsed: f32,
    stopping: bool,
    end_fade_out_sec: f32,
    entry_snapshot: HashMap<String, f32>,
    snapshot_captured: bool,
    /// 同层换播时被替换的旧动作：在新动作的淡入时间内淡出，避免旧动作的贡献在换播当帧消失
    outgoing: Option<Box<LayerPlaybackState>>,
}

impl Default for LayerPlaybackState {
    fn default() -> Self {
        Self {
            clip: None,
            mask: ChannelMask::ALL,
            blend_mode: MotionBlendMode::Overwrite,
            layer_weight: 1.0,
            time_sec: 0.0,
            fade_in_sec: 0.0,
            fade_in_elapsed: 0.0,
            fade_out_sec: 0.0,
            fade_out_elapsed: 0.0,
            stopping: false,
            end_fade_out_sec: 0.25,
            entry_snapshot: HashMap::new(),
            snapshot_captured: false,
            outgoing: None,
        }
    }
}

impl LayerPlaybackState {
    fn play(
        &mut self,
        clip: MotionClip,
        fade_in_sec: f32,
        mask: ChannelMask,
        blend_mode: MotionBlendMode,
        layer_weight: f32,
    ) {
        // 同层换播：旧动作不直接丢弃，而是在新动作的淡入时间内淡出（淡入为 0 时仍按原行为立即切换）
        let fade = if fade_in_sec.is_finite() { fade_in_sec.max(0.0) } else { 0.0 };
        if self.clip.is_some() && fade > 1e-4 {
            let mut old = std::mem::take(self);
            // 已经在淡出的旧动作保持原进度，不重新开始淡出（否则权重会跳回 1）：
            // 包括被 stop 的，和非循环动作播完后正在走结尾淡出的
            let in_end_tail = old
                .clip
                .as_ref()
                .is_some_and(|c| !c.looping && old.time_sec >= c.duration_sec.max(1e-4));
            if !old.stopping && !in_end_tail {
                old.stop(fade);
            }
            self.outgoing = Some(Box::new(old));
            // 链深度上限：更深的那层最老、剩余权重最小，直接丢掉，避免宿主高频换播时递归无限加深
            let mut depth = 1;
            let mut cur = self.outgoing.as_mut();
            while let Some(node) = cur {
                if depth >= MAX_OUTGOING_DEPTH {
                    node.outgoing = None;
                    break;
                }
                depth += 1;
                cur = node.outgoing.as_mut();
            }
        } else {
            self.outgoing = None;
        }
        self.clip = Some(clip);
        self.mask = mask;
        self.blend_mode = blend_mode;
        self.layer_weight = if layer_weight.is_finite() {
            layer_weight.clamp(0.0, 2.0)
        } else {
            1.0
        };
        self.time_sec = 0.0;
        self.fade_in_sec = if fade_in_sec.is_finite() {
            fade_in_sec.max(0.0)
        } else {
            0.0
        };
        self.fade_in_elapsed = 0.0;
        self.fade_out_sec = 0.0;
        self.fade_out_elapsed = 0.0;
        self.stopping = false;
        self.entry_snapshot.clear();
        self.snapshot_captured = false;
    }

    fn stop(&mut self, fade_out_sec: f32) {
        if self.clip.is_none() {
            return;
        }
        let dur = if fade_out_sec.is_finite() {
            fade_out_sec.max(0.0)
        } else {
            0.0
        };
        if dur <= 1e-4 {
            self.clear();
        } else if self.stopping {
            // 已经在淡出：保持现有进度。若重新从 0 开始，权重会跳回 1，连点两次「停止」画面就会跳一下
        } else {
            self.stopping = true;
            self.fade_out_sec = dur;
            self.fade_out_elapsed = 0.0;
        }
    }

    fn clear(&mut self) {
        self.clip = None;
        self.time_sec = 0.0;
        self.fade_in_sec = 0.0;
        self.fade_in_elapsed = 0.0;
        self.fade_out_sec = 0.0;
        self.fade_out_elapsed = 0.0;
        self.stopping = false;
        self.entry_snapshot.clear();
        self.snapshot_captured = false;
        self.outgoing = None;
    }

    fn drives_param(&self, param_id: &str) -> bool {
        self.clip.as_ref().is_some_and(|c| {
            self.mask.allows_param(param_id) && c.drives_param(param_id)
        })
    }

    fn progress(&self) -> f32 {
        let Some(clip) = &self.clip else {
            return 0.0;
        };
        let dur = clip.duration_sec.max(1e-4);
        if clip.looping {
            (self.time_sec.rem_euclid(dur) / dur).clamp(0.0, 1.0)
        } else {
            (self.time_sec / dur).clamp(0.0, 1.0)
        }
    }

    fn update(
        &mut self,
        doc: &SoulRigDocument,
        params: &mut HashMap<String, f32>,
        dt: f32,
    ) -> bool {
        // 先推进被替换的旧动作，让新动作的混合基准（Blend 的实时值、Overwrite 的开播快照）包含旧动作的当前贡献
        let mut outgoing_active = false;
        if let Some(old) = self.outgoing.as_mut() {
            outgoing_active = old.update(doc, params, dt);
            if !outgoing_active {
                self.outgoing = None;
            }
        }
        let Some(clip) = self.clip.as_ref() else {
            return outgoing_active;
        };

        if !self.snapshot_captured {
            self.entry_snapshot.clear();
            for track in &clip.tracks {
                if !self.mask.allows_param(&track.param_id) {
                    continue;
                }
                let current = params
                    .get(&track.param_id)
                    .copied()
                    .or_else(|| doc.parameter_def(&track.param_id).map(|p| p.default))
                    .unwrap_or(0.0);
                self.entry_snapshot.insert(track.param_id.clone(), current);
            }
            self.snapshot_captured = true;
        }

        let duration = clip.duration_sec.max(1e-4);
        self.time_sec += dt;
        self.fade_in_elapsed += dt;

        let fade_in_w = if self.fade_in_sec > 1e-4 {
            smooth01((self.fade_in_elapsed / self.fade_in_sec).clamp(0.0, 1.0))
        } else {
            1.0
        };

        let mut finish_after_apply = false;
        let fade_out_w = if self.stopping {
            self.fade_out_elapsed += dt;
            let prog = (self.fade_out_elapsed / self.fade_out_sec.max(1e-4)).clamp(0.0, 1.0);
            if prog >= 1.0 {
                finish_after_apply = true;
            }
            1.0 - smooth01(prog)
        } else if clip.looping {
            self.time_sec = self.time_sec.rem_euclid(duration);
            1.0
        } else if self.time_sec >= duration {
            let tail = self.end_fade_out_sec.max(0.0);
            if tail <= 1e-4 {
                finish_after_apply = true;
                0.0
            } else {
                let over = self.time_sec - duration;
                let prog = (over / tail).clamp(0.0, 1.0);
                if prog >= 1.0 {
                    finish_after_apply = true;
                }
                1.0 - smooth01(prog)
            }
        } else {
            1.0
        };

        let weight = (fade_in_w * fade_out_w * self.layer_weight).clamp(0.0, 1.0);
        let sample_t = if clip.looping {
            self.time_sec.rem_euclid(duration)
        } else {
            self.time_sec.min(duration)
        };

        for track in &clip.tracks {
            if !self.mask.allows_param(&track.param_id) {
                continue;
            }
            let Some(target) = track.sample(sample_t) else {
                continue;
            };
            let def_val = doc
                .parameter_def(&track.param_id)
                .map(|p| p.default)
                .unwrap_or(0.0);
            let cur_live = params.get(&track.param_id).copied().unwrap_or(def_val);

            // 手势槽号这类离散参数，按权重插值会依次经过中间的槽；改成权重过半时一次切换
            let discrete = is_discrete_param(&track.param_id);
            let step = |x: f32| if x >= 0.5 { 1.0 } else { 0.0 };
            // 过半判断只看淡入淡出进度，不含层权重：层权重 <0.5 的层也能切换离散参数，只要权重不为 0
            let w = if discrete {
                if self.layer_weight > 1e-4 { step(fade_in_w * fade_out_w) } else { 0.0 }
            } else {
                weight
            };

            let out_val = match self.blend_mode {
                MotionBlendMode::Overwrite => {
                    let base = self
                        .entry_snapshot
                        .get(&track.param_id)
                        .copied()
                        .unwrap_or(cur_live);
                    base + (target - base) * w
                }
                MotionBlendMode::Blend => cur_live + (target - cur_live) * w,
                MotionBlendMode::Additive => cur_live + (target - def_val) * w,
            };

            let clamped = doc
                .parameter_def(&track.param_id)
                .map(|p| p.clamp(out_val))
                .unwrap_or(out_val);
            params.insert(track.param_id.clone(), clamped);
        }

        if finish_after_apply {
            self.clear();
            false
        } else {
            true
        }
    }
}

/// 5 层实时编舞时间轴混合播放器：
/// - 100% 向后兼容旧版单槽 API（`play` / `stop` / `update` / `is_playing` / `active_clip_id`）；
/// - 原生支持 5 个优先级图层 + `ChannelMask` 局部通道遮罩 + `Overwrite / Blend / Additive` 混合。
#[derive(Debug, Clone)]
pub struct MotionPlayer {
    layers: [LayerPlaybackState; 5],
}

impl Default for MotionPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionPlayer {
    pub fn new() -> Self {
        Self {
            layers: std::array::from_fn(|_| LayerPlaybackState::default()),
        }
    }

    /// 播放指定动作到主表演层（`GestureAction`），从当前参数快照在 `fade_in_sec` 秒内平滑 Cross-Fade 进入。
    pub fn play(&mut self, clip: MotionClip, fade_in_sec: f32) {
        self.layers[MotionLayerSlot::GestureAction.index()].play(
            clip,
            fade_in_sec,
            ChannelMask::ALL,
            MotionBlendMode::Overwrite,
            1.0,
        );
    }

    /// 以指定局部通道遮罩与混合模式在主表演层播放动作（例如 `ChannelMask::GESTURE_PRESERVE_GAZE` + `Additive/Blend`，
    /// 绝不吞噬鼠标追视和基础呼吸！）。
    pub fn play_masked(
        &mut self,
        clip: MotionClip,
        fade_in_sec: f32,
        mask: ChannelMask,
        blend_mode: MotionBlendMode,
    ) {
        self.layers[MotionLayerSlot::GestureAction.index()].play(
            clip,
            fade_in_sec,
            mask,
            blend_mode,
            1.0,
        );
    }

    /// 在指定 5 层槽位播放动作（完整指定遮罩、混合模式与层权重）。
    pub fn play_on_layer(
        &mut self,
        slot: MotionLayerSlot,
        clip: MotionClip,
        fade_in_sec: f32,
        mask: ChannelMask,
        blend_mode: MotionBlendMode,
        layer_weight: f32,
    ) {
        self.layers[slot.index()].play(clip, fade_in_sec, mask, blend_mode, layer_weight);
    }

    /// 平滑淡出停止指定层。
    pub fn stop_layer(&mut self, slot: MotionLayerSlot, fade_out_sec: f32) {
        self.layers[slot.index()].stop(fade_out_sec);
    }

    /// 在 `fade_out_sec` 秒内平滑淡出停止全部活跃动作并交还手动滑块控制权。
    pub fn stop(&mut self, fade_out_sec: f32) {
        for layer in &mut self.layers {
            layer.stop(fade_out_sec);
        }
    }

    pub fn is_layer_playing(&self, slot: MotionLayerSlot) -> bool {
        self.layers[slot.index()].clip.is_some()
    }

    pub fn active_layer_count(&self) -> usize {
        self.layers.iter().filter(|l| l.clip.is_some()).count()
    }

    pub fn active_clip_on_layer(&self, slot: MotionLayerSlot) -> Option<&MotionClip> {
        self.layers[slot.index()].clip.as_ref()
    }

    pub fn is_playing(&self) -> bool {
        self.layers.iter().any(|l| l.clip.is_some())
    }

    pub fn active_clip_id(&self) -> Option<&str> {
        self.active_clip().map(|c| c.id.as_str())
    }

    pub fn active_clip(&self) -> Option<&MotionClip> {
        // 优先返回主表演层 GestureAction，其次返回最高优先级活跃层
        if let Some(c) = &self.layers[MotionLayerSlot::GestureAction.index()].clip {
            return Some(c);
        }
        self.layers.iter().rev().find_map(|l| l.clip.as_ref())
    }

    pub fn drives_param(&self, param_id: &str) -> bool {
        self.layers.iter().any(|l| l.drives_param(param_id))
    }

    /// 返回当前主活跃层的播放进度 `[0.0, 1.0]`；未播放时返回 `0.0`。
    pub fn progress(&self) -> f32 {
        let g = &self.layers[MotionLayerSlot::GestureAction.index()];
        if g.clip.is_some() {
            return g.progress();
        }
        self.layers
            .iter()
            .rev()
            .find(|l| l.clip.is_some())
            .map_or(0.0, |l| l.progress())
    }

    /// 按 5 层优先级顺序推进全部活跃层 `dt` 秒，并向 `params` 写入安全限幅后的混合参数。
    pub fn update(
        &mut self,
        doc: &SoulRigDocument,
        params: &mut HashMap<String, f32>,
        dt: f32,
    ) -> bool {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let mut any_active = false;
        for layer in &mut self.layers {
            if layer.update(doc, params, dt) {
                any_active = true;
            }
        }
        any_active
    }
}

/// 同层换播时保留的旧动作链最大深度
const MAX_OUTGOING_DEPTH: usize = 3;

/// 离散参数：取值是槽号而不是连续量（目前只有左右手势槽）。动作层混合时不做数值插值，按淡入淡出进度过半切换。
fn is_discrete_param(param_id: &str) -> bool {
    matches!(param_id, PARAM_HAND_L_GESTURE | PARAM_HAND_R_GESTURE)
}

#[inline]
fn smooth01(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn kf(t: f32, v: f32, easing: EasingMode) -> MotionKeyframe {
    MotionKeyframe::new(t, v, easing)
}

fn tr(param_id: &str, keys: &[(f32, f32, EasingMode)]) -> MotionTrack {
    MotionTrack::new(
        param_id,
        keys.iter().map(|&(t, v, e)| kf(t, v, e)).collect(),
    )
}

/// 专业动画曲线预设（基于 `CubicBezier`）：
/// - `CB_ANTICIPATE`: 先轻微反冲蓄力再迅捷到位
/// - `CB_OVERSHOOT`: 欠阻尼轻弹性过冲落位
/// - `CB_SILK`: 电影级丝滑缓入缓出
/// - `CB_SNAPPY`: 快起柔收
const CB_ANTICIPATE: EasingMode = EasingMode::CubicBezier(0.36, -0.26, 0.22, 1.06);
const CB_OVERSHOOT: EasingMode = EasingMode::CubicBezier(0.34, 1.32, 0.64, 1.0);
const CB_SILK: EasingMode = EasingMode::CubicBezier(0.42, 0.0, 0.20, 1.0);
const CB_SNAPPY: EasingMode = EasingMode::CubicBezier(0.18, 0.95, 0.30, 1.0);

/// 按 ID 查找内置 3D 编舞动作。
pub fn find_builtin_motion(id: &str) -> Option<MotionClip> {
    builtin_motion_clips().into_iter().find(|c| c.id == id)
}

/// 返回全部 **13 套**内置商业级 3D 编舞动作（原有 10 套全面升级 + 3 套自由双臂多手势旗舰动作）。
pub fn builtin_motion_clips() -> Vec<MotionClip> {
    use EasingMode::*;
    vec![
        // 1. 灵动呼吸待机（循环 5.0s）
        MotionClip {
            id: "free_idle".into(),
            name: "灵动呼吸待机".into(),
            description: "自然轻柔的非对称呼吸律动、微幅转头环视、双臂放松微摆与手腕柔和跟拍，无缝循环。".into(),
            duration_sec: 5.0,
            looping: true,
            category: "idle".into(),
            tracks: vec![
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, CB_SILK),
                    (1.25, 7.5, CB_SILK),
                    (2.5, 1.5, CB_SILK),
                    (3.75, -7.0, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, CB_SILK),
                    (1.5, 4.2, CB_SILK),
                    (3.0, -3.2, CB_SILK),
                    (4.2, 2.5, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, CB_SILK),
                    (1.38, 4.8, CB_SILK), // 错相 80ms 跟拍
                    (2.65, -1.2, CB_SILK),
                    (3.88, -4.5, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, CB_SILK),
                    (1.35, 2.8, CB_SILK),
                    (3.75, -2.6, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, CB_SILK),
                    (1.45, 2.2, CB_SILK),
                    (3.85, -2.2, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, CB_SILK),
                    (1.10, 0.048, CB_SILK), // 40% 快吸气
                    (2.50, 0.0, CB_SILK),   // 60% 缓呼气
                    (3.60, 0.045, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 2.0, CB_SILK),
                    (1.42, 6.2, CB_SILK),
                    (3.62, -2.2, CB_SILK),
                    (5.0, 2.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 2.0, CB_SILK),
                    (1.48, -2.2, CB_SILK),
                    (3.68, 6.2, CB_SILK),
                    (5.0, 2.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 6.0, CB_SILK),
                    (2.58, 11.2, CB_SILK),
                    (5.0, 6.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 6.0, CB_SILK),
                    (2.62, 11.2, CB_SILK),
                    (5.0, 6.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, CB_SILK),
                    (1.55, 6.0, CB_SILK),
                    (3.80, -5.0, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, CB_SILK),
                    (1.60, -5.0, CB_SILK),
                    (3.85, 6.0, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, CB_SILK),
                    (1.2, 0.35, CB_SNAPPY),
                    (2.5, 0.0, CB_SILK),
                    (3.8, -0.32, CB_SNAPPY),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_BALL_Y, &[
                    (0.0, 0.0, CB_SILK),
                    (1.6, 0.16, CB_SILK),
                    (3.4, -0.10, CB_SILK),
                    (5.0, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.12, CB_SILK),
                    (2.5, 0.24, CB_SILK),
                    (5.0, 0.12, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.12, CB_SILK),
                    (2.5, 0.24, CB_SILK),
                    (5.0, 0.12, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.38, CB_SILK),
                    (2.5, 0.56, CB_SILK),
                    (5.0, 0.38, CB_SILK),
                ]),
            ],
        },
        // 2. 元气挥手问好（2.8s，含预备反冲 + 肘腕 70ms 错相挥动 + 舒张手势槽 1）
        MotionClip {
            id: "wave_hello".into(),
            name: "元气挥手问好".into(),
            description: "预备微沉蓄力后向外上方高抬左臂 95°+ 至脸侧耳高处错相挥动肘腕，切换张开问好手势，搭配俏皮歪头与弯月笑眼。".into(),
            duration_sec: 2.8,
            looping: false,
            category: "greeting".into(),
            tracks: vec![
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.14, -10.0, EaseInCubic),   // 预备反冲蓄力
                    (0.50, 96.0, CB_OVERSHOOT),   // 弹性外上抬臂至耳侧
                    (1.05, 92.0, CB_SILK),
                    (1.60, 98.0, CB_SILK),
                    (2.10, 94.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.18, 10.0, EaseInCubic),    // 错相跟拍预备
                    (0.54, -44.0, CB_SNAPPY),     // 前臂向上轻弯展开挥手
                    (0.86, -16.0, CB_SILK),
                    (1.18, -48.0, CB_SILK),
                    (1.50, -14.0, CB_SILK),
                    (1.82, -46.0, CB_SILK),
                    (2.14, -20.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.60, -24.0, CB_OVERSHOOT),  // 腕部滞后 60ms 随动摇摆
                    (0.92, 20.0, CB_SILK),
                    (1.24, -22.0, CB_SILK),
                    (1.56, 22.0, CB_SILK),
                    (1.88, -20.0, CB_SILK),
                    (2.20, 12.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_L_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.26, 0.0, Linear),
                    (0.34, 1.0, CB_SNAPPY),       // 80ms 平滑 Cross-Fade 切至舒张挥手手势槽 1
                    (2.25, 1.0, Linear),
                    (2.33, 0.0, CB_SILK),
                    (2.80, 0.0, Linear),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.55, 16.0, CB_SNAPPY),
                    (2.05, 12.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.55, 18.0, CB_SNAPPY),
                    (2.10, 14.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.14, -4.0, EaseInCubic),    // 头部轻反冲
                    (0.48, 15.0, CB_OVERSHOOT),
                    (1.40, 11.0, CB_SILK),
                    (2.15, 14.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.50, -10.0, CB_SNAPPY),
                    (1.35, 8.0, CB_SILK),
                    (2.10, -6.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.50, 7.0, CB_SNAPPY),
                    (2.10, 5.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.55, -5.5, CB_SNAPPY),
                    (1.45, 4.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.55, 4.5, CB_SNAPPY),
                    (2.10, 3.5, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.15, -0.05, EaseInCubic),
                    (0.45, 0.14, CB_OVERSHOOT),
                    (1.40, 0.06, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.40, 0.92, CB_SNAPPY),
                    (2.15, 0.85, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.40, 0.92, CB_SNAPPY),
                    (2.15, 0.85, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.45, 0.82, CB_SILK),
                    (2.15, 0.86, CB_SILK),
                    (2.80, 1.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.45, 0.82, CB_SILK),
                    (2.15, 0.86, CB_SILK),
                    (2.80, 1.0, CB_SILK),
                ]),
                tr(PARAM_BROW_L_Y, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.35, CB_SNAPPY),
                    (2.15, 0.28, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_R_Y, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.35, CB_SNAPPY),
                    (2.15, 0.28, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.40, 0.98, CB_SNAPPY),
                    (2.15, 0.92, CB_SILK),
                    (2.80, 0.3, CB_SILK),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.45, CB_SNAPPY),
                    (1.10, 0.22, CB_SILK),
                    (1.65, 0.38, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.55, 0.42, CB_SNAPPY),
                    (2.15, 0.35, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
            ],
        },
        // 3. 托腮思索（3.2s，含腕部轻承与思索手势槽 5）
        MotionClip {
            id: "think_chin".into(),
            name: "托腮思索".into(),
            description: "右臂轻抬屈肘将手腕精准送至下巴侧下方，切换指尖托腮手势，偏头微仰、眉角微挑、眼神上移。".into(),
            duration_sec: 3.2,
            looping: false,
            category: "expression".into(),
            tracks: vec![
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.16, -6.0, EaseInCubic),
                    (0.65, 82.0, CB_SNAPPY),      // 外抬上臂让前臂有足够空间折回下颌
                    (2.35, 80.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.72, -108.0, CB_OVERSHOOT), // 向上内侧大幅屈肘，精准送腕至下巴侧下方
                    (2.35, -106.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.78, -14.0, CB_SILK),       // 轻承下颌微调手掌倾角
                    (2.35, -12.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_R_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.40, 0.0, Linear),
                    (0.44, 5.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势（原：80ms 平滑切至托腮手势槽 5 (ChinRest)）
                    (0.48, 5.0, Linear),
                    (2.45, 5.0, Linear),
                    (2.49, 0.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (2.53, 0.0, Linear),
                    (3.20, 0.0, Linear),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.70, -8.0, CB_SILK),
                    (2.35, -6.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.70, 26.0, CB_SILK),
                    (2.35, 22.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.70, -14.0, CB_ANTICIPATE),
                    (1.75, -11.0, CB_SILK),
                    (2.40, -13.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.75, 16.0, CB_SNAPPY),
                    (2.30, 12.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.75, 12.0, CB_SNAPPY),
                    (2.30, 10.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.80, 5.0, CB_SILK),
                    (2.35, 4.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.55, CB_SNAPPY),
                    (1.80, 0.42, CB_SILK),
                    (2.45, 0.50, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_BALL_Y, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.70, CB_SNAPPY),
                    (2.40, 0.62, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_L_Y, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.48, CB_SNAPPY),
                    (2.40, 0.42, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_R_Y, &[
                    (0.0, 0.0, Linear),
                    (0.65, -0.12, CB_SNAPPY),
                    (2.40, -0.10, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_L_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.42, CB_SNAPPY),
                    (2.40, 0.36, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_R_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.65, -0.28, CB_SNAPPY),
                    (2.40, -0.24, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.65, -0.12, CB_SILK),
                    (2.40, -0.05, CB_SILK),
                    (3.20, 0.3, CB_SILK),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.42, CB_SNAPPY),
                    (2.40, 0.36, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
            ],
        },
        // 4. 开心欢呼轻跳（2.6s）
        MotionClip {
            id: "happy_cheer".into(),
            name: "开心欢呼轻跳".into(),
            description: "蓄力微蹲后双臂欢快高举与手腕弹振，身体弹性轻跳两次，搭配灿烂弯月笑眼与红晕。".into(),
            duration_sec: 2.6,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.20, -14.0, EaseInCubic),
                    (0.55, 106.0, CB_OVERSHOOT),
                    (1.05, 94.0, CB_SILK),
                    (1.45, 108.0, CB_OVERSHOOT),
                    (1.95, 96.0, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.20, -14.0, EaseInCubic),
                    (0.57, 104.0, CB_OVERSHOOT),
                    (1.07, 92.0, CB_SILK),
                    (1.47, 106.0, CB_OVERSHOOT),
                    (1.97, 94.0, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.58, -24.0, CB_SNAPPY),
                    (1.08, -8.0, CB_SILK),
                    (1.48, -28.0, CB_SNAPPY),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.60, -24.0, CB_SNAPPY),
                    (1.10, -8.0, CB_SILK),
                    (1.50, -28.0, CB_SNAPPY),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.62, -22.0, CB_OVERSHOOT),
                    (1.52, -26.0, CB_OVERSHOOT),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.64, 22.0, CB_OVERSHOOT),
                    (1.54, 26.0, CB_OVERSHOOT),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_L_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.28, 0.0, Linear),
                    (0.32, 3.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势（原：80ms 平滑切至轻握小拳手势槽 3 (Fist)）
                    (0.36, 3.0, Linear),
                    (2.05, 3.0, Linear),
                    (2.09, 0.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (2.13, 0.0, Linear),
                    (2.60, 0.0, Linear),
                ]),
                tr(PARAM_HAND_R_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.28, 0.0, Linear),
                    (0.32, 3.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (0.36, 3.0, Linear),
                    (2.05, 3.0, Linear),
                    (2.09, 0.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (2.13, 0.0, Linear),
                    (2.60, 0.0, Linear),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.20, -0.14, EaseInCubic),
                    (0.55, 0.56, CB_OVERSHOOT),
                    (0.95, -0.06, EaseInCubic),
                    (1.38, 0.44, CB_OVERSHOOT),
                    (1.85, 0.0, CB_SNAPPY),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.20, 0.98, EaseInCubic),
                    (0.55, 1.06, CB_OVERSHOOT),
                    (1.00, 1.01, CB_SILK),
                    (1.40, 1.05, CB_OVERSHOOT),
                    (2.60, 1.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.55, 6.0, CB_SNAPPY),
                    (1.40, -6.0, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.55, 13.0, CB_OVERSHOOT),
                    (1.40, 11.0, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.55, 10.0, CB_SNAPPY),
                    (1.40, -10.0, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.35, 1.0, CB_SNAPPY),
                    (2.00, 0.95, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.35, 1.0, CB_SNAPPY),
                    (2.00, 0.95, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.38, 0.12, CB_SNAPPY),
                    (1.95, 0.16, CB_SILK),
                    (2.60, 1.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.38, 0.12, CB_SNAPPY),
                    (1.95, 0.16, CB_SILK),
                    (2.60, 1.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.40, 0.76, CB_SNAPPY),
                    (1.40, 0.65, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.35, 1.0, CB_SNAPPY),
                    (2.00, 0.95, CB_SILK),
                    (2.60, 0.3, CB_SILK),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.78, CB_SNAPPY),
                    (2.05, 0.62, CB_SILK),
                    (2.60, 0.0, CB_SILK),
                ]),
            ],
        },
        // 5. 俏皮眨眼歪头（2.2s）
        MotionClip {
            id: "wink_playful".into(),
            name: "俏皮眨眼歪头".into(),
            description: "左眼完全闭合弯月笑，俏皮歪头 18° 并轻扬单臂摆出剪刀/元气手势微笑。".into(),
            duration_sec: 2.2,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.26, 0.0, CB_SNAPPY),
                    (1.55, 0.0, Linear),
                    (2.20, 1.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (2.20, 1.0, Linear),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.28, 1.0, CB_SNAPPY),
                    (1.55, 1.0, Linear),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.32, 0.42, CB_SNAPPY),
                    (1.55, 0.38, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_PUPIL_SCALE, &[
                    (0.0, 0.0, Linear),
                    (0.35, 0.38, CB_OVERSHOOT),
                    (1.55, 0.32, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.12, -3.5, EaseInCubic),
                    (0.45, 18.0, CB_OVERSHOOT),
                    (1.55, 16.5, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.45, -13.0, CB_SNAPPY),
                    (1.55, -10.0, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.48, 6.5, CB_SNAPPY),
                    (1.55, 5.5, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.45, 58.0, CB_OVERSHOOT),
                    (1.55, 52.0, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.50, -42.0, CB_SNAPPY),
                    (1.55, -36.0, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.54, -18.0, CB_OVERSHOOT),
                    (1.55, -14.0, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_L_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.30, 0.0, Linear),
                    (0.34, 3.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (0.38, 3.0, Linear),
                    (1.65, 3.0, Linear),
                    (1.69, 0.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (1.73, 0.0, Linear),
                    (2.20, 0.0, Linear),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.35, 0.96, CB_SNAPPY),
                    (1.55, 0.92, CB_SILK),
                    (2.20, 0.3, CB_SILK),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.38, 0.24, CB_SNAPPY),
                    (1.55, 0.18, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.48, CB_SNAPPY),
                    (1.55, 0.42, CB_SILK),
                    (2.20, 0.0, CB_SILK),
                ]),
            ],
        },
        // 6. 害羞脸红扭捏（3.0s）
        MotionClip {
            id: "shy_fidget".into(),
            name: "害羞脸红扭捏".into(),
            description: "双颊泛起满格红晕，轻低头斜瞥眼神、身体含蓄摇曳、双臂与手腕轻收。".into(),
            duration_sec: 3.0,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.55, 1.0, CB_SNAPPY),
                    (2.25, 1.0, Linear),
                    (3.00, 0.20, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.55, -16.0, CB_SNAPPY),
                    (1.55, -12.0, CB_SILK),
                    (2.30, -14.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.65, -20.0, CB_SILK),
                    (1.55, 14.0, CB_SILK),
                    (2.30, -10.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.65, -10.0, CB_SILK),
                    (1.55, 9.0, CB_SILK),
                    (2.30, -7.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.78, CB_SNAPPY),
                    (1.55, -0.62, CB_SILK),
                    (2.30, 0.45, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_BALL_Y, &[
                    (0.0, 0.0, Linear),
                    (0.60, -0.25, CB_SILK),
                    (2.30, -0.18, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.75, -7.5, CB_SILK),
                    (1.65, 7.5, CB_SILK),
                    (2.35, -4.5, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.75, -6.0, CB_SILK),
                    (1.65, 6.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.65, 0.96, CB_SNAPPY),
                    (2.30, 0.97, CB_SILK),
                    (3.00, 1.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.60, -16.0, CB_SNAPPY),
                    (2.30, -12.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.60, -16.0, CB_SNAPPY),
                    (2.30, -12.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.65, 56.0, CB_SNAPPY),
                    (2.30, 48.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.65, 56.0, CB_SNAPPY),
                    (2.30, 48.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.72, 16.0, CB_SILK),
                    (2.30, 12.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.72, -16.0, CB_SILK),
                    (2.30, -12.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_L_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.55, -0.52, CB_SNAPPY),
                    (2.30, -0.45, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_R_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.55, -0.52, CB_SNAPPY),
                    (2.30, -0.45, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.60, 0.12, CB_SILK),
                    (1.65, 0.42, CB_SILK),
                    (3.00, 0.3, CB_SILK),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.30, CB_SNAPPY),
                    (2.30, 0.22, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
            ],
        },
        // 7. 惊讶后仰（2.0s）
        MotionClip {
            id: "surprised_recoil".into(),
            name: "惊讶后仰".into(),
            description: "身体急缩后仰、瞳孔紧缩再脉冲回弹、张口成 O 状、抬眉且双臂惊起张手。".into(),
            duration_sec: 2.0,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.22, 0.90, CB_SNAPPY),
                    (1.05, 0.93, CB_SILK),
                    (2.00, 1.0, CB_SILK),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.18, 0.20, CB_OVERSHOOT),
                    (0.50, -0.05, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.24, 10.5, CB_SNAPPY),
                    (1.10, 7.5, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.24, 15.0, CB_SNAPPY),
                    (1.10, 10.0, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_PUPIL_SCALE, &[
                    (0.0, 0.0, Linear),
                    (0.18, -0.78, CB_SNAPPY),
                    (0.65, -0.55, CB_SILK),
                    (1.15, 0.30, CB_OVERSHOOT),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (2.00, 1.0, Linear),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (2.00, 1.0, Linear),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.20, 0.90, CB_SNAPPY),
                    (1.10, 0.72, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.22, 0.72, CB_SNAPPY),
                    (1.10, 0.58, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.22, -0.25, CB_SNAPPY),
                    (1.15, -0.15, CB_SILK),
                    (2.00, 0.3, CB_SILK),
                ]),
                tr(PARAM_BROW_L_Y, &[
                    (0.0, 0.0, Linear),
                    (0.20, 0.95, CB_OVERSHOOT),
                    (1.10, 0.80, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_R_Y, &[
                    (0.0, 0.0, Linear),
                    (0.20, 0.95, CB_OVERSHOOT),
                    (1.10, 0.80, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.24, 48.0, CB_OVERSHOOT),
                    (1.10, 36.0, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.24, 48.0, CB_OVERSHOOT),
                    (1.10, 36.0, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.28, 38.0, CB_SNAPPY),
                    (1.10, 26.0, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.28, 38.0, CB_SNAPPY),
                    (1.10, 26.0, CB_SILK),
                    (2.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_L_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.16, 1.0, CB_SNAPPY),
                    (1.25, 1.0, Linear),
                    (1.33, 0.0, CB_SILK),
                    (2.00, 0.0, Linear),
                ]),
                tr(PARAM_HAND_R_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.16, 1.0, CB_SNAPPY),
                    (1.25, 1.0, Linear),
                    (1.33, 0.0, CB_SILK),
                    (2.00, 0.0, Linear),
                ]),
            ],
        },
        // 8. 优雅欠身致意（2.8s）
        MotionClip {
            id: "bow_greet".into(),
            name: "优雅欠身致意".into(),
            description: "微抬胸蓄气后上身温柔前倾俯首致意、轻闭双目含笑，片刻后从容起身复原。".into(),
            duration_sec: 2.8,
            looping: false,
            category: "greeting".into(),
            tracks: vec![
                tr(PARAM_BODY_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.22, 2.5, EaseInCubic),
                    (0.90, -14.5, CB_SILK),
                    (1.65, -14.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.24, 3.0, EaseInCubic),
                    (0.98, -24.0, CB_SILK),
                    (1.72, -23.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.95, -0.24, CB_SILK),
                    (1.65, -0.22, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.95, 1.045, CB_SILK),
                    (1.65, 1.04, CB_SILK),
                    (2.80, 1.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.65, 0.0, CB_SILK),
                    (1.85, 0.0, Linear),
                    (2.45, 1.0, CB_SNAPPY),
                    (2.80, 1.0, Linear),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.65, 0.0, CB_SILK),
                    (1.85, 0.0, Linear),
                    (2.45, 1.0, CB_SNAPPY),
                    (2.80, 1.0, Linear),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.70, 0.88, CB_SNAPPY),
                    (1.85, 0.85, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.70, 0.88, CB_SNAPPY),
                    (1.85, 0.85, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.75, 0.88, CB_SILK),
                    (1.85, 0.85, CB_SILK),
                    (2.80, 0.3, CB_SILK),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.90, -12.0, CB_SILK),
                    (1.70, -10.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.90, -12.0, CB_SILK),
                    (1.70, -10.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.95, 38.0, CB_SILK),
                    (1.70, 34.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.95, 38.0, CB_SILK),
                    (1.70, 34.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.98, 12.0, CB_SILK),
                    (1.70, 10.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.98, -12.0, CB_SILK),
                    (1.70, -10.0, CB_SILK),
                    (2.80, 0.0, CB_SILK),
                ]),
            ],
        },
        // 9. 月蝶旋身秀（3.6s）
        MotionClip {
            id: "butterfly_twirl".into(),
            name: "月蝶旋身秀".into(),
            description: "广角 ±34° 左右转头与 ±13° 立体扭腰，双臂舒展轻舞与手腕错相柔摆，充分激发长发与裙摆飘逸。".into(),
            duration_sec: 3.6,
            looping: false,
            category: "dance".into(),
            tracks: vec![
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.85, -34.0, CB_SILK),
                    (2.15, 34.0, CB_SILK),
                    (2.95, -12.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.85, 10.0, CB_SILK),
                    (1.50, -6.0, CB_SILK),
                    (2.20, 12.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.88, -14.0, CB_SILK),
                    (2.18, 14.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.90, -13.0, CB_SILK),
                    (2.20, 13.0, CB_SILK),
                    (3.00, -4.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.90, -10.5, CB_SILK),
                    (2.20, 10.5, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_POS_X, &[
                    (0.0, 0.0, Linear),
                    (0.90, -0.26, CB_SILK),
                    (2.20, 0.26, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.85, 0.16, CB_SNAPPY),
                    (1.50, 0.03, CB_SILK),
                    (2.20, 0.18, CB_SNAPPY),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (1.50, 1.05, CB_SILK),
                    (2.70, 1.03, CB_SILK),
                    (3.60, 1.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.85, 82.0, CB_OVERSHOOT),
                    (2.15, 48.0, CB_SILK),
                    (2.85, 88.0, CB_SNAPPY),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.85, 48.0, CB_SNAPPY),
                    (2.15, 84.0, CB_OVERSHOOT),
                    (2.85, 58.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.92, -20.0, CB_SILK),
                    (2.22, 22.0, CB_SILK),
                    (2.92, -18.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.92, 22.0, CB_SILK),
                    (2.22, -20.0, CB_SILK),
                    (2.92, 16.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.98, -28.0, CB_SILK),
                    (2.28, 22.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.98, 22.0, CB_SILK),
                    (2.28, -28.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, Linear),
                    (0.85, -0.58, CB_SILK),
                    (2.15, 0.58, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.75, 0.68, CB_SNAPPY),
                    (2.70, 0.78, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.75, 0.68, CB_SNAPPY),
                    (2.70, 0.78, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.80, 0.92, CB_SNAPPY),
                    (2.80, 0.88, CB_SILK),
                    (3.60, 0.3, CB_SILK),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (1.50, 0.28, CB_SILK),
                    (2.50, 0.34, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (1.20, 0.40, CB_SNAPPY),
                    (2.80, 0.35, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
            ],
        },
        // 10. 困倦打哈欠（3.4s）
        MotionClip {
            id: "sleepy_yawn".into(),
            name: "困倦打哈欠".into(),
            description: "双眼慵懒微眯、轻掩嘴打哈欠并柔晃身体，最后柔和复原。".into(),
            duration_sec: 3.4,
            looping: false,
            category: "idle".into(),
            tracks: vec![
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.60, 0.30, CB_SILK),
                    (1.65, 0.14, CB_SILK),
                    (2.45, 0.38, CB_SILK),
                    (3.40, 1.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.60, 0.30, CB_SILK),
                    (1.65, 0.14, CB_SILK),
                    (2.45, 0.38, CB_SILK),
                    (3.40, 1.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.16, CB_SILK),
                    (1.55, 0.92, CB_SILK),
                    (2.15, 0.82, CB_SILK),
                    (2.90, 0.0, CB_SNAPPY),
                    (3.40, 0.0, Linear),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.25, CB_SILK),
                    (1.55, 0.78, CB_SILK),
                    (2.15, 0.68, CB_SILK),
                    (2.95, 0.0, CB_SNAPPY),
                    (3.40, 0.0, Linear),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (1.55, -0.22, CB_SILK),
                    (2.55, 0.12, CB_SILK),
                    (3.40, 0.3, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (1.50, 15.0, CB_SILK),
                    (2.50, -8.5, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (1.10, 9.5, CB_SILK),
                    (2.35, -8.0, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (1.15, 5.0, CB_SILK),
                    (2.35, -4.5, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_L_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (1.40, -0.45, CB_SILK),
                    (2.60, -0.25, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_R_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (1.40, -0.45, CB_SILK),
                    (2.60, -0.25, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (1.00, -14.0, CB_SILK),
                    (2.20, -10.0, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (1.05, 86.0, CB_SNAPPY),
                    (2.20, 74.0, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (1.12, 18.0, CB_SILK),
                    (2.20, 14.0, CB_SILK),
                    (3.40, 0.0, CB_SILK),
                ]),
            ],
        },
        // 11. 【v4 旗舰】双手比心（3.2s，双臂对称高抬于胸前锁骨下方汇合 + 比心手势槽 2 + 弯月红晕）
        MotionClip {
            id: "heart_hands".into(),
            name: "双手比心".into(),
            description: "蓄力微沉后双臂对称抬举并于胸前锁骨下方汇合，腕部柔美微旋切换比心手势，搭配弯月笑眼与温暖红晕。".into(),
            duration_sec: 3.2,
            looping: false,
            category: "gesture".into(),
            tracks: vec![
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.18, -10.0, EaseInCubic),
                    (0.68, 86.0, CB_OVERSHOOT),   // 对称抬肩让双肘置于胸侧舒展弧位
                    (1.50, 90.0, CB_SILK),
                    (2.35, 86.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.18, -10.0, EaseInCubic),
                    (0.70, 86.0, CB_OVERSHOOT),
                    (1.52, 90.0, CB_SILK),
                    (2.35, 86.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.75, -106.0, CB_OVERSHOOT), // 向上内折令双腕于锁骨下方对称汇合
                    (1.50, -108.0, CB_SILK),
                    (2.35, -104.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.77, -106.0, CB_OVERSHOOT),
                    (1.52, -108.0, CB_SILK),
                    (2.35, -104.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.82, -48.0, CB_OVERSHOOT),  // 双腕向下内扣，令两只比心手在锁骨下指尖轻触拼出清晰桃心
                    (2.35, -44.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.84, -48.0, CB_OVERSHOOT),
                    (2.35, -44.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_L_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.42, 0.0, Linear),
                    (0.46, 2.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势（原：80ms 平滑切至比心手势槽 2）
                    (0.50, 2.0, Linear),
                    (2.42, 2.0, Linear),
                    (2.46, 0.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (2.50, 0.0, Linear),
                    (3.20, 0.0, Linear),
                ]),
                tr(PARAM_HAND_R_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.42, 0.0, Linear),
                    (0.46, 2.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (0.50, 2.0, Linear),
                    (2.42, 2.0, Linear),
                    (2.46, 0.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (2.50, 0.0, Linear),
                    (3.20, 0.0, Linear),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.18, 0.985, EaseInCubic),
                    (0.72, 1.03, CB_OVERSHOOT),
                    (2.35, 1.025, CB_SILK),
                    (3.20, 1.0, CB_SILK),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.18, -0.05, EaseInCubic),
                    (0.70, 0.08, CB_OVERSHOOT),
                    (2.35, 0.05, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.75, 11.0, CB_OVERSHOOT),
                    (1.65, -9.0, CB_SILK),
                    (2.40, 8.0, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.55, 0.95, CB_SNAPPY),
                    (2.40, 0.90, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.55, 0.95, CB_SNAPPY),
                    (2.40, 0.90, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.60, 0.25, CB_SNAPPY),
                    (2.35, 0.30, CB_SILK),
                    (3.20, 1.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.60, 0.25, CB_SNAPPY),
                    (2.35, 0.30, CB_SILK),
                    (3.20, 1.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.50, 1.0, CB_SNAPPY),
                    (2.40, 0.95, CB_SILK),
                    (3.20, 0.3, CB_SILK),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.85, CB_SNAPPY),
                    (2.40, 0.72, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                ]),
            ],
        },
        // 12. 【v4 旗舰】单手优雅指点解说（3.0s，右臂胸侧微屈上抬 + 指点手势槽 4 + 节奏点头解说）
        MotionClip {
            id: "point_explain".into(),
            name: "单手优雅指点解说".into(),
            description: "右臂轻抬并自然屈肘令前臂斜向上偏外 45°，切换指点手势槽落于安全黄金区，配合腕部节奏微扬、头部轻点解说。".into(),
            duration_sec: 3.0,
            looping: false,
            category: "gesture".into(),
            tracks: vec![
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.14, -8.0, EaseInCubic),
                    (0.55, 42.0, CB_OVERSHOOT),   // 回收肩角确保整条臂与食指100%在安全画布内
                    (1.30, 48.0, CB_SILK),
                    (2.05, 42.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.60, -82.0, CB_SNAPPY),     // 优雅向上屈肘，前臂斜向上偏外 45°
                    (1.15, -72.0, CB_OVERSHOOT),  // 强调重点轻点前伸
                    (1.65, -86.0, CB_SILK),
                    (2.15, -74.0, CB_OVERSHOOT),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (0.66, 16.0, CB_OVERSHOOT),
                    (1.22, -6.0, CB_SNAPPY),
                    (1.72, 14.0, CB_SILK),
                    (2.22, -4.0, CB_SNAPPY),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_R_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.32, 0.0, Linear),
                    (0.36, 4.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势（原：80ms 切换至指点手势槽 4 (Point)）
                    (0.40, 4.0, Linear),
                    (2.35, 4.0, Linear),
                    (2.39, 0.0, Stepped), // 跨多槽：在过渡中点阶跃切换（Cubism motion3 的 Stepped 段）；手势槽号插值会依次闪过中间的手势
                    (2.43, 0.0, Linear),
                    (3.00, 0.0, Linear),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.60, -8.0, CB_SILK),
                    (2.25, -6.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.65, 32.0, CB_SILK),
                    (2.25, 26.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.55, -12.0, CB_SNAPPY),
                    (1.40, 6.0, CB_SILK),
                    (2.20, -8.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.55, 6.0, CB_SNAPPY),
                    (1.10, -5.0, CB_SNAPPY), // 解说节奏轻点头
                    (1.65, 5.0, CB_SILK),
                    (2.15, -4.0, CB_SNAPPY),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.60, -8.5, CB_SILK),
                    (2.20, -6.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.62, -5.0, CB_SILK),
                    (2.20, -4.0, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_L_Y, &[
                    (0.0, 0.0, Linear),
                    (0.55, 0.36, CB_SNAPPY),
                    (2.20, 0.25, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_BROW_R_Y, &[
                    (0.0, 0.0, Linear),
                    (0.55, 0.36, CB_SNAPPY),
                    (2.20, 0.25, CB_SILK),
                    (3.00, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.45, 0.72, CB_SNAPPY),
                    (2.30, 0.68, CB_SILK),
                    (3.00, 0.3, CB_SILK),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.34, CB_SNAPPY),
                    (1.10, 0.14, CB_SILK),
                    (1.55, 0.42, CB_SNAPPY),
                    (2.15, 0.18, CB_SILK),
                    (2.65, 0.0, CB_SILK),
                    (3.00, 0.0, Linear),
                ]),
            ],
        },
        // 13. 【v4 旗舰】自然舒展伸懒腰（3.6s，先微俯蓄力 -> 双臂高举伸展 + 舒张手势槽 1 + 惬意闭眼）
        MotionClip {
            id: "gentle_stretch".into(),
            name: "自然舒展伸懒腰".into(),
            description: "先微俯身收臂蓄力，再双臂舒展高举过肩、手腕外展张手、胸腔深吸气上挺并惬意闭眼微笑。".into(),
            duration_sec: 3.6,
            looping: false,
            category: "idle".into(),
            tracks: vec![
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.32, -16.0, EaseInCubic),    // 预备反冲收肩
                    (1.25, 118.0, CB_OVERSHOOT),   // 双臂尽情高举舒展
                    (2.20, 112.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.32, -16.0, EaseInCubic),
                    (1.30, 116.0, CB_OVERSHOOT),
                    (2.25, 110.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.35, 36.0, EaseInCubic),
                    (1.35, -18.0, CB_SILK),
                    (2.25, -12.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.35, 36.0, EaseInCubic),
                    (1.40, -18.0, CB_SILK),
                    (2.30, -12.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_L_WRIST, &[
                    (0.0, 0.0, Linear),
                    (1.40, -32.0, CB_OVERSHOOT),
                    (2.30, -24.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ARM_R_WRIST, &[
                    (0.0, 0.0, Linear),
                    (1.45, 32.0, CB_OVERSHOOT),
                    (2.35, 24.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_HAND_L_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.0, Linear),
                    (0.73, 1.0, CB_SNAPPY),
                    (2.50, 1.0, Linear),
                    (2.58, 0.0, CB_SILK),
                    (3.60, 0.0, Linear),
                ]),
                tr(PARAM_HAND_R_GESTURE, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.0, Linear),
                    (0.73, 1.0, CB_SNAPPY),
                    (2.50, 1.0, Linear),
                    (2.58, 0.0, CB_SILK),
                    (3.60, 0.0, Linear),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.32, -0.10, EaseInCubic),
                    (1.30, 0.28, CB_SILK),
                    (2.25, 0.22, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.32, -5.0, EaseInCubic),
                    (1.35, 11.0, CB_SILK),
                    (2.25, 9.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (1.25, 5.5, CB_SILK),
                    (2.15, -5.5, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.32, -6.0, EaseInCubic),
                    (1.38, 16.0, CB_SILK),
                    (2.30, 12.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (1.30, 8.0, CB_SILK),
                    (2.20, -8.0, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.90, 0.0, CB_SILK),
                    (2.35, 0.0, Linear),
                    (3.10, 1.0, CB_SNAPPY),
                    (3.60, 1.0, Linear),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.90, 0.0, CB_SILK),
                    (2.35, 0.0, Linear),
                    (3.10, 1.0, CB_SNAPPY),
                    (3.60, 1.0, Linear),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.95, 0.85, CB_SILK),
                    (2.40, 0.80, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.95, 0.85, CB_SILK),
                    (2.40, 0.80, CB_SILK),
                    (3.60, 0.0, CB_SILK),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (1.00, 0.85, CB_SILK),
                    (2.50, 0.78, CB_SILK),
                    (3.60, 0.3, CB_SILK),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (1.30, 0.32, CB_SILK),
                    (2.35, 0.16, CB_SILK),
                    (3.20, 0.0, CB_SILK),
                    (3.60, 0.0, Linear),
                ]),
            ],
        },
    ]
}

#[cfg(test)]
mod stepped_easing_tests {
    use super::*;

    #[test]
    fn stepped_and_inverse_stepped_follow_cubism_semantics() {
        for t in [0.0f32, 0.3, 0.999] {
            assert_eq!(EasingMode::Stepped.apply(t), 0.0, "Stepped 在段内保持前值（t={t}）");
        }
        assert_eq!(EasingMode::Stepped.apply(1.0), 1.0);
        assert_eq!(EasingMode::InverseStepped.apply(0.0), 0.0);
        for t in [0.001f32, 0.5, 1.0] {
            assert_eq!(EasingMode::InverseStepped.apply(t), 1.0, "InverseStepped 一进段就跳到本帧值（t={t}）");
        }
        let tr = MotionTrack::new(
            "ParamHandRGesture",
            vec![
                MotionKeyframe::new(0.0, 0.0, EasingMode::Linear),
                MotionKeyframe::new(1.0, 5.0, EasingMode::Stepped),
            ],
        );
        assert_eq!(tr.sample(0.5), Some(0.0));
        assert_eq!(tr.sample(0.999), Some(0.0));
        assert_eq!(tr.sample(1.0), Some(5.0));
    }

    #[test]
    fn builtin_gesture_tracks_never_interpolate_across_slots() {
        for clip in builtin_motion_clips() {
            for track in clip.tracks.iter().filter(|t| t.param_id.contains("Gesture")) {
                for w in track.keyframes.windows(2) {
                    let jump = (w[1].value - w[0].value).abs();
                    let stepped = matches!(w[1].easing, EasingMode::Stepped | EasingMode::InverseStepped);
                    assert!(
                        jump <= 1.0 + 1e-4 || stepped,
                        "{} 的 {} 在 {}s→{}s 从 {} 插值到 {}，会依次闪过中间的手势槽",
                        clip.id, track.param_id, w[0].time_sec, w[1].time_sec, w[0].value, w[1].value
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod layer_crossfade_tests {
    //! 同层换播交叉淡出、重复停播、离散参数切换的回归测试。
    use super::*;
    use crate::autorig::{auto_rig_from_layers, AutoRigOptions};
    use crate::psd::generate_demo_character_layers;

    fn demo() -> SoulRigDocument {
        let base = generate_demo_character_layers();
        auto_rig_from_layers(&base.layers, base.width, base.height, &AutoRigOptions::default(), None).unwrap()
    }

    /// 宿主每帧从默认值重建参数表（AgentSoul 桌面端的用法），推进一帧并返回结果
    fn frame(p: &mut MotionPlayer, doc: &SoulRigDocument) -> HashMap<String, f32> {
        let mut ps = doc.default_param_map();
        p.update(doc, &mut ps, 1.0 / 60.0);
        ps
    }

    fn play(p: &mut MotionPlayer, id: &str) {
        p.play_masked(find_builtin_motion(id).unwrap(), 0.22, ChannelMask::GESTURE_PRESERVE_GAZE, MotionBlendMode::Blend);
    }

    #[test]
    fn same_layer_replace_keeps_continuous_params() {
        let doc = demo();
        let mut p = MotionPlayer::new();
        play(&mut p, "wave_hello");
        let mut prev = HashMap::new();
        for _ in 0..45 {
            prev = frame(&mut p, &doc);
        }
        play(&mut p, "think_chin");
        let cur = frame(&mut p, &doc);
        let jump = prev
            .iter()
            .filter(|(k, _)| !k.contains("Gesture"))
            .map(|(k, v)| (cur.get(k).copied().unwrap_or(*v) - v).abs())
            .fold(0.0f32, f32::max);
        assert!(jump < 10.0, "换播当帧连续参数跳变 {jump}，旧动作的贡献不应在这一帧消失");
    }

    #[test]
    fn repeated_stop_keeps_fade_progress() {
        let doc = demo();
        let mut p = MotionPlayer::new();
        play(&mut p, "wave_hello");
        for _ in 0..45 {
            frame(&mut p, &doc);
        }
        p.stop(0.22);
        for _ in 0..6 {
            frame(&mut p, &doc);
        }
        let slot = MotionLayerSlot::GestureAction.index();
        let before = p.layers[slot].fade_out_elapsed;
        assert!(before > 0.05, "停播后应已在淡出：{before}");
        p.stop(0.22);
        assert_eq!(p.layers[slot].fade_out_elapsed, before, "再次 stop 不应把淡出进度清零");
    }

    #[test]
    fn gesture_slot_never_takes_intermediate_values_on_stop_or_replace() {
        let doc = demo();
        for next in [None, Some("happy_cheer")] {
            let mut p = MotionPlayer::new();
            play(&mut p, "think_chin");
            for _ in 0..60 {
                frame(&mut p, &doc); // 1.0s，think_chin 的右手已保持在 5 号槽
            }
            match next {
                None => p.stop(0.22),
                Some(id) => play(&mut p, id),
            }
            for i in 0..15 {
                let g = frame(&mut p, &doc).get(PARAM_HAND_R_GESTURE).copied().unwrap_or(0.0);
                assert!(
                    (g - 0.0).abs() < 1e-3 || (g - 5.0).abs() < 1e-3,
                    "{next:?} 后第 {i} 帧手势值 {g}，不应经过中间槽"
                );
            }
        }
    }
}
