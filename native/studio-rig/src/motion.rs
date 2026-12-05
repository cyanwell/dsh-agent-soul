//! SoulRig v2 3D 风格编舞时间轴与动作混合引擎 (`motion.rs`)。
//!
//! 特性：
//! - 纯 Rust `MotionClip` / `MotionTrack` / `MotionKeyframe` / `EasingMode`（全字段 `serde(default)` 兼容）；
//! - 支持 `Linear` / `EaseInOut` / `EaseOutCubic` / `EaseInCubic` / `Spring`（阻尼过冲回弹）五种插值曲线；
//! - `MotionPlayer` 支持从当前参数快照平滑 Cross-Fade 切入（零跳变）、循环/单次播放、结束后平滑交还手动滑块控制权；
//! - 内置 10 套富有 3D 生命力的完整编舞动作，联动头/体/位移缩放/肩/肘/眉/眼/笑眼/瞳孔/嘴/嘟嘴/腮红，自然激发头发/发饰/裙摆二级物理摆锤。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::ir::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EasingMode {
    Linear,
    #[default]
    EaseInOut,
    EaseOutCubic,
    EaseInCubic,
    Spring,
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
        }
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

        // 快速路径：常见递增关键帧表直接定位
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

        // 兜底：若外部反序列化传入了未排序关键帧，按时间定位最近两侧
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

/// 编舞时间轴播放器：支持平滑 Cross-Fade 切入、自然收尾淡出与手动滑块零锁死交还。
#[derive(Debug, Clone)]
pub struct MotionPlayer {
    clip: Option<MotionClip>,
    time_sec: f32,
    fade_in_sec: f32,
    fade_in_elapsed: f32,
    fade_out_sec: f32,
    fade_out_elapsed: f32,
    stopping: bool,
    end_fade_out_sec: f32,
    entry_snapshot: HashMap<String, f32>,
    snapshot_captured: bool,
}

impl Default for MotionPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionPlayer {
    pub fn new() -> Self {
        Self {
            clip: None,
            time_sec: 0.0,
            fade_in_sec: 0.0,
            fade_in_elapsed: 0.0,
            fade_out_sec: 0.0,
            fade_out_elapsed: 0.0,
            stopping: false,
            end_fade_out_sec: 0.25,
            entry_snapshot: HashMap::new(),
            snapshot_captured: false,
        }
    }

    /// 播放指定动作，从当前参数快照在 `fade_in_sec` 秒内平滑 Cross-Fade 进入（零跳变）。
    pub fn play(&mut self, clip: MotionClip, fade_in_sec: f32) {
        self.clip = Some(clip);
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

    /// 在 `fade_out_sec` 秒内平滑淡出停止动作并交还手动滑块控制权。
    pub fn stop(&mut self, fade_out_sec: f32) {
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
    }

    pub fn is_playing(&self) -> bool {
        self.clip.is_some()
    }

    pub fn active_clip_id(&self) -> Option<&str> {
        self.clip.as_ref().map(|c| c.id.as_str())
    }

    pub fn active_clip(&self) -> Option<&MotionClip> {
        self.clip.as_ref()
    }

    pub fn drives_param(&self, param_id: &str) -> bool {
        self.clip
            .as_ref()
            .is_some_and(|c| c.drives_param(param_id))
    }

    /// 返回当前播放进度 `[0.0, 1.0]`；未播放时返回 `0.0`。
    pub fn progress(&self) -> f32 {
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

    /// 推进时间轴 `dt` 秒并向 `params` 写入安全限幅后的混合参数。
    /// 返回 `true` 表示动作仍处于活跃播放/淡出态，`false` 表示已停止并完全交还控制权。
    pub fn update(
        &mut self,
        doc: &SoulRigDocument,
        params: &mut HashMap<String, f32>,
        dt: f32,
    ) -> bool {
        let Some(clip) = self.clip.as_ref() else {
            return false;
        };

        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };

        // 首帧捕获所有受驱动参数的进入快照，确保 Cross-Fade 绝不跳变
        if !self.snapshot_captured {
            self.entry_snapshot.clear();
            for track in &clip.tracks {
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

        let weight = (fade_in_w * fade_out_w).clamp(0.0, 1.0);
        let sample_t = if clip.looping {
            self.time_sec.rem_euclid(duration)
        } else {
            self.time_sec.min(duration)
        };

        for track in &clip.tracks {
            let Some(target) = track.sample(sample_t) else {
                continue;
            };
            let base = self
                .entry_snapshot
                .get(&track.param_id)
                .copied()
                .or_else(|| doc.parameter_def(&track.param_id).map(|p| p.default))
                .unwrap_or(0.0);
            let blended = base + (target - base) * weight;
            let clamped = doc
                .parameter_def(&track.param_id)
                .map(|p| p.clamp(blended))
                .unwrap_or(blended);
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

/// 按 ID 查找内置 3D 编舞动作。
pub fn find_builtin_motion(id: &str) -> Option<MotionClip> {
    builtin_motion_clips().into_iter().find(|c| c.id == id)
}

/// 返回全部 10 套内置 3D 风格完整编舞动作。
pub fn builtin_motion_clips() -> Vec<MotionClip> {
    use EasingMode::*;
    vec![
        // 1. 灵动呼吸待机（循环 5.0s）
        MotionClip {
            id: "free_idle".into(),
            name: "灵动呼吸待机".into(),
            description: "自然轻柔的呼吸律动、微幅转头环视、双臂放松微摆与柔和微笑，无缝循环。".into(),
            duration_sec: 5.0,
            looping: true,
            category: "idle".into(),
            tracks: vec![
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, EaseInOut),
                    (1.25, 7.5, EaseInOut),
                    (2.5, 1.5, EaseInOut),
                    (3.75, -7.0, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, EaseInOut),
                    (1.5, 4.2, EaseInOut),
                    (3.0, -3.2, EaseInOut),
                    (4.2, 2.5, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, EaseInOut),
                    (1.3, 4.8, EaseInOut),
                    (2.6, -1.2, EaseInOut),
                    (3.8, -4.5, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, EaseInOut),
                    (1.3, 2.8, EaseInOut),
                    (3.7, -2.6, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, EaseInOut),
                    (1.4, 2.2, EaseInOut),
                    (3.8, -2.2, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, EaseInOut),
                    (1.25, 0.045, EaseInOut),
                    (2.5, 0.0, EaseInOut),
                    (3.75, 0.045, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 2.0, EaseInOut),
                    (1.4, 6.0, EaseInOut),
                    (3.6, -2.0, EaseInOut),
                    (5.0, 2.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 2.0, EaseInOut),
                    (1.4, -2.0, EaseInOut),
                    (3.6, 6.0, EaseInOut),
                    (5.0, 2.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 6.0, EaseInOut),
                    (2.5, 11.0, EaseInOut),
                    (5.0, 6.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 6.0, EaseInOut),
                    (2.5, 11.0, EaseInOut),
                    (5.0, 6.0, EaseInOut),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, EaseInOut),
                    (1.2, 0.35, EaseInOut),
                    (2.5, 0.0, EaseInOut),
                    (3.8, -0.32, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_BALL_Y, &[
                    (0.0, 0.0, EaseInOut),
                    (1.6, 0.16, EaseInOut),
                    (3.4, -0.10, EaseInOut),
                    (5.0, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.12, EaseInOut),
                    (2.5, 0.24, EaseInOut),
                    (5.0, 0.12, EaseInOut),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.12, EaseInOut),
                    (2.5, 0.24, EaseInOut),
                    (5.0, 0.12, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.38, EaseInOut),
                    (2.5, 0.56, EaseInOut),
                    (5.0, 0.38, EaseInOut),
                ]),
            ],
        },
        // 2. 元气挥手问好（2.8s）
        MotionClip {
            id: "wave_hello".into(),
            name: "元气挥手问好".into(),
            description: "高抬左臂肩部 95°-104° 并高节奏挥动前臂，搭配俏皮歪头、弯月笑眼与元气微笑。".into(),
            duration_sec: 2.8,
            looping: false,
            category: "greeting".into(),
            tracks: vec![
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.50, 102.0, Spring),
                    (1.05, 96.0, EaseInOut),
                    (1.60, 104.0, EaseInOut),
                    (2.10, 98.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.50, -58.0, EaseOutCubic),
                    (0.82, -16.0, EaseInOut),
                    (1.14, -64.0, EaseInOut),
                    (1.46, -14.0, EaseInOut),
                    (1.78, -62.0, EaseInOut),
                    (2.10, -22.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.55, 16.0, EaseOutCubic),
                    (2.05, 12.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.55, 18.0, EaseOutCubic),
                    (2.10, 14.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.48, 15.0, Spring),
                    (1.40, 11.0, EaseInOut),
                    (2.15, 14.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.50, -10.0, EaseOutCubic),
                    (1.35, 8.0, EaseInOut),
                    (2.10, -6.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.50, 7.0, EaseOutCubic),
                    (2.10, 5.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.55, -5.5, EaseOutCubic),
                    (1.45, 4.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.55, 4.5, EaseOutCubic),
                    (2.10, 3.5, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.14, Spring),
                    (1.40, 0.06, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.40, 0.92, EaseOutCubic),
                    (2.15, 0.85, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.40, 0.92, EaseOutCubic),
                    (2.15, 0.85, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.45, 0.82, EaseInOut),
                    (2.15, 0.86, EaseInOut),
                    (2.80, 1.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.45, 0.82, EaseInOut),
                    (2.15, 0.86, EaseInOut),
                    (2.80, 1.0, EaseInOut),
                ]),
                tr(PARAM_BROW_L_Y, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.35, EaseOutCubic),
                    (2.15, 0.28, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_R_Y, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.35, EaseOutCubic),
                    (2.15, 0.28, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.40, 0.98, EaseOutCubic),
                    (2.15, 0.92, EaseInOut),
                    (2.80, 0.3, EaseInOut),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.45, EaseOutCubic),
                    (1.10, 0.22, EaseInOut),
                    (1.65, 0.38, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.55, 0.42, EaseOutCubic),
                    (2.15, 0.35, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
            ],
        },
        // 3. 托腮思索（3.2s）
        MotionClip {
            id: "think_chin".into(),
            name: "托腮思索".into(),
            description: "右臂轻收屈肘托向脸颊，偏头微仰、眉角微挑、眼神上移若有所思。".into(),
            duration_sec: 3.2,
            looping: false,
            category: "expression".into(),
            tracks: vec![
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.65, -20.0, EaseOutCubic),
                    (2.35, -18.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.70, 106.0, EaseOutCubic),
                    (2.35, 102.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.70, -8.0, EaseInOut),
                    (2.35, -6.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.70, 26.0, EaseInOut),
                    (2.35, 22.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.70, -14.0, EaseOutCubic),
                    (1.75, -11.0, EaseInOut),
                    (2.40, -13.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.75, 16.0, EaseOutCubic),
                    (2.30, 12.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.75, 12.0, EaseOutCubic),
                    (2.30, 10.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.80, 5.0, EaseInOut),
                    (2.35, 4.0, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.55, EaseOutCubic),
                    (1.80, 0.42, EaseInOut),
                    (2.45, 0.50, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_BALL_Y, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.70, EaseOutCubic),
                    (2.40, 0.62, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_L_Y, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.48, EaseOutCubic),
                    (2.40, 0.42, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_R_Y, &[
                    (0.0, 0.0, Linear),
                    (0.65, -0.12, EaseOutCubic),
                    (2.40, -0.10, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_L_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.42, EaseOutCubic),
                    (2.40, 0.36, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_R_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.65, -0.28, EaseOutCubic),
                    (2.40, -0.24, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.65, -0.12, EaseInOut),
                    (2.40, -0.05, EaseInOut),
                    (3.20, 0.3, EaseInOut),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.42, EaseOutCubic),
                    (2.40, 0.36, EaseInOut),
                    (3.20, 0.0, EaseInOut),
                ]),
            ],
        },
        // 4. 开心欢呼轻跳（2.6s）
        MotionClip {
            id: "happy_cheer".into(),
            name: "开心欢呼轻跳".into(),
            description: "双臂欢快高举、身体弹性轻跳两次，搭配灿烂弯月笑眼与泛起红晕。".into(),
            duration_sec: 2.6,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.20, -10.0, EaseInCubic),
                    (0.55, 114.0, Spring),
                    (1.05, 96.0, EaseInOut),
                    (1.45, 116.0, Spring),
                    (1.95, 98.0, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.20, -10.0, EaseInCubic),
                    (0.55, 112.0, Spring),
                    (1.05, 94.0, EaseInOut),
                    (1.45, 114.0, Spring),
                    (1.95, 96.0, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.55, -24.0, EaseOutCubic),
                    (1.05, -8.0, EaseInOut),
                    (1.45, -28.0, EaseOutCubic),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.55, -24.0, EaseOutCubic),
                    (1.05, -8.0, EaseInOut),
                    (1.45, -28.0, EaseOutCubic),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.20, -0.14, EaseInCubic),
                    (0.55, 0.56, Spring),
                    (0.95, -0.06, EaseInCubic),
                    (1.38, 0.44, Spring),
                    (1.85, 0.0, EaseOutCubic),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.20, 0.98, EaseInCubic),
                    (0.55, 1.06, Spring),
                    (1.00, 1.01, EaseInOut),
                    (1.40, 1.05, Spring),
                    (2.60, 1.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.55, 6.0, EaseOutCubic),
                    (1.40, -6.0, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.55, 13.0, Spring),
                    (1.40, 11.0, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.55, 10.0, EaseOutCubic),
                    (1.40, -10.0, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.35, 1.0, EaseOutCubic),
                    (2.00, 0.95, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.35, 1.0, EaseOutCubic),
                    (2.00, 0.95, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.38, 0.12, EaseOutCubic),
                    (1.95, 0.16, EaseInOut),
                    (2.60, 1.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.38, 0.12, EaseOutCubic),
                    (1.95, 0.16, EaseInOut),
                    (2.60, 1.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.40, 0.76, EaseOutCubic),
                    (1.40, 0.65, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.35, 1.0, EaseOutCubic),
                    (2.00, 0.95, EaseInOut),
                    (2.60, 0.3, EaseInOut),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.78, EaseOutCubic),
                    (2.05, 0.62, EaseInOut),
                    (2.60, 0.0, EaseInOut),
                ]),
            ],
        },
        // 5. 俏皮眨眼歪头（2.2s）
        MotionClip {
            id: "wink_playful".into(),
            name: "俏皮眨眼歪头".into(),
            description: "左眼完全闭合弯月笑，俏皮歪头 18° 并轻扬单臂微笑。".into(),
            duration_sec: 2.2,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.26, 0.0, EaseOutCubic),
                    (1.55, 0.0, Linear),
                    (2.20, 1.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (2.20, 1.0, Linear),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.28, 1.0, EaseOutCubic),
                    (1.55, 1.0, Linear),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.32, 0.42, EaseOutCubic),
                    (1.55, 0.38, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_PUPIL_SCALE, &[
                    (0.0, 0.0, Linear),
                    (0.35, 0.38, Spring),
                    (1.55, 0.32, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.45, 18.0, Spring),
                    (1.55, 16.5, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.45, -13.0, EaseOutCubic),
                    (1.55, -10.0, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.48, 6.5, EaseOutCubic),
                    (1.55, 5.5, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.45, 58.0, Spring),
                    (1.55, 52.0, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.45, -42.0, EaseOutCubic),
                    (1.55, -36.0, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.35, 0.96, EaseOutCubic),
                    (1.55, 0.92, EaseInOut),
                    (2.20, 0.3, EaseInOut),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.38, 0.24, EaseOutCubic),
                    (1.55, 0.18, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.45, 0.48, EaseOutCubic),
                    (1.55, 0.42, EaseInOut),
                    (2.20, 0.0, EaseInOut),
                ]),
            ],
        },
        // 6. 害羞脸红扭捏（3.0s）
        MotionClip {
            id: "shy_fidget".into(),
            name: "害羞脸红扭捏".into(),
            description: "双颊泛起满格红晕，轻低头斜瞥眼神、身体含蓄摇曳、双臂微收。".into(),
            duration_sec: 3.0,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (0.55, 1.0, EaseOutCubic),
                    (2.25, 1.0, Linear),
                    (3.00, 0.20, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.55, -16.0, EaseOutCubic),
                    (1.55, -12.0, EaseInOut),
                    (2.30, -14.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.65, -20.0, EaseInOut),
                    (1.55, 14.0, EaseInOut),
                    (2.30, -10.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.65, -10.0, EaseInOut),
                    (1.55, 9.0, EaseInOut),
                    (2.30, -7.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.78, EaseOutCubic),
                    (1.55, -0.62, EaseInOut),
                    (2.30, 0.45, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_BALL_Y, &[
                    (0.0, 0.0, Linear),
                    (0.60, -0.25, EaseInOut),
                    (2.30, -0.18, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.75, -7.5, EaseInOut),
                    (1.65, 7.5, EaseInOut),
                    (2.35, -4.5, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.75, -6.0, EaseInOut),
                    (1.65, 6.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.65, 0.96, EaseOutCubic),
                    (2.30, 0.97, EaseInOut),
                    (3.00, 1.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.60, -16.0, EaseOutCubic),
                    (2.30, -12.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.60, -16.0, EaseOutCubic),
                    (2.30, -12.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.60, 56.0, EaseOutCubic),
                    (2.30, 48.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.60, 56.0, EaseOutCubic),
                    (2.30, 48.0, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_L_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.55, -0.52, EaseOutCubic),
                    (2.30, -0.45, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_R_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (0.55, -0.52, EaseOutCubic),
                    (2.30, -0.45, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.60, 0.12, EaseInOut),
                    (1.65, 0.42, EaseInOut),
                    (3.00, 0.3, EaseInOut),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.30, EaseOutCubic),
                    (2.30, 0.22, EaseInOut),
                    (3.00, 0.0, EaseInOut),
                ]),
            ],
        },
        // 7. 惊讶后仰（2.0s）
        MotionClip {
            id: "surprised_recoil".into(),
            name: "惊讶后仰".into(),
            description: "身体微缩后仰、瞳孔紧缩再脉冲回弹、张口成 O 状、抬眉且双臂惊起微张。".into(),
            duration_sec: 2.0,
            looping: false,
            category: "emotion".into(),
            tracks: vec![
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.22, 0.90, EaseOutCubic),
                    (1.05, 0.93, EaseInOut),
                    (2.00, 1.0, EaseInOut),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.18, 0.20, EaseOutCubic),
                    (0.50, -0.05, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.24, 10.5, EaseOutCubic),
                    (1.10, 7.5, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.24, 15.0, EaseOutCubic),
                    (1.10, 10.0, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_PUPIL_SCALE, &[
                    (0.0, 0.0, Linear),
                    (0.18, -0.78, EaseOutCubic),
                    (0.65, -0.55, EaseInOut),
                    (1.15, 0.30, Spring),
                    (2.00, 0.0, EaseInOut),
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
                    (0.20, 0.90, EaseOutCubic),
                    (1.10, 0.72, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.22, 0.72, EaseOutCubic),
                    (1.10, 0.58, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.22, -0.25, EaseOutCubic),
                    (1.15, -0.15, EaseInOut),
                    (2.00, 0.3, EaseInOut),
                ]),
                tr(PARAM_BROW_L_Y, &[
                    (0.0, 0.0, Linear),
                    (0.20, 0.95, EaseOutCubic),
                    (1.10, 0.80, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_R_Y, &[
                    (0.0, 0.0, Linear),
                    (0.20, 0.95, EaseOutCubic),
                    (1.10, 0.80, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.24, 48.0, Spring),
                    (1.10, 36.0, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.24, 48.0, Spring),
                    (1.10, 36.0, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.24, 38.0, EaseOutCubic),
                    (1.10, 26.0, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.24, 38.0, EaseOutCubic),
                    (1.10, 26.0, EaseInOut),
                    (2.00, 0.0, EaseInOut),
                ]),
            ],
        },
        // 8. 优雅欠身致意（2.8s）
        MotionClip {
            id: "bow_greet".into(),
            name: "优雅欠身致意".into(),
            description: "上身温柔前倾俯首致意、轻闭双目含笑，片刻后从容起身复原。".into(),
            duration_sec: 2.8,
            looping: false,
            category: "greeting".into(),
            tracks: vec![
                tr(PARAM_BODY_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.90, -14.5, EaseInOut),
                    (1.65, -14.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.95, -24.0, EaseInOut),
                    (1.70, -23.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.95, -0.24, EaseInOut),
                    (1.65, -0.22, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (0.95, 1.045, EaseInOut),
                    (1.65, 1.04, EaseInOut),
                    (2.80, 1.0, EaseInOut),
                ]),
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.65, 0.0, EaseInOut),
                    (1.85, 0.0, Linear),
                    (2.45, 1.0, EaseOutCubic),
                    (2.80, 1.0, Linear),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.65, 0.0, EaseInOut),
                    (1.85, 0.0, Linear),
                    (2.45, 1.0, EaseOutCubic),
                    (2.80, 1.0, Linear),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.70, 0.88, EaseOutCubic),
                    (1.85, 0.85, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.70, 0.88, EaseOutCubic),
                    (1.85, 0.85, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.75, 0.88, EaseInOut),
                    (1.85, 0.85, EaseInOut),
                    (2.80, 0.3, EaseInOut),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.90, -12.0, EaseInOut),
                    (1.70, -10.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.90, -12.0, EaseInOut),
                    (1.70, -10.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.90, 38.0, EaseInOut),
                    (1.70, 34.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.90, 38.0, EaseInOut),
                    (1.70, 34.0, EaseInOut),
                    (2.80, 0.0, EaseInOut),
                ]),
            ],
        },
        // 9. 月蝶旋身秀（3.6s）
        MotionClip {
            id: "butterfly_twirl".into(),
            name: "月蝶旋身秀".into(),
            description: "广角 ±34° 左右转头与 ±13° 立体扭腰，双臂舒展轻舞，充分激发裙摆与长发大弧度飘逸。".into(),
            duration_sec: 3.6,
            looping: false,
            category: "dance".into(),
            tracks: vec![
                tr(PARAM_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.85, -34.0, EaseInOut),
                    (2.15, 34.0, EaseInOut),
                    (2.95, -12.0, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (0.85, 10.0, EaseInOut),
                    (1.50, -6.0, EaseInOut),
                    (2.20, 12.0, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.85, -14.0, EaseInOut),
                    (2.15, 14.0, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_X, &[
                    (0.0, 0.0, Linear),
                    (0.90, -13.0, EaseInOut),
                    (2.20, 13.0, EaseInOut),
                    (3.00, -4.0, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (0.90, -10.5, EaseInOut),
                    (2.20, 10.5, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_POS_X, &[
                    (0.0, 0.0, Linear),
                    (0.90, -0.26, EaseInOut),
                    (2.20, 0.26, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_POS_Y, &[
                    (0.0, 0.0, Linear),
                    (0.85, 0.16, EaseOutCubic),
                    (1.50, 0.03, EaseInOut),
                    (2.20, 0.18, EaseOutCubic),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_SCALE, &[
                    (0.0, 1.0, Linear),
                    (1.50, 1.05, EaseInOut),
                    (2.70, 1.03, EaseInOut),
                    (3.60, 1.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.85, 82.0, Spring),
                    (2.15, 48.0, EaseInOut),
                    (2.85, 88.0, EaseOutCubic),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (0.85, 48.0, EaseOutCubic),
                    (2.15, 84.0, Spring),
                    (2.85, 58.0, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_L_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.85, -20.0, EaseInOut),
                    (2.15, 22.0, EaseInOut),
                    (2.85, -18.0, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (0.85, 22.0, EaseInOut),
                    (2.15, -20.0, EaseInOut),
                    (2.85, 16.0, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_BALL_X, &[
                    (0.0, 0.0, Linear),
                    (0.85, -0.58, EaseInOut),
                    (2.15, 0.58, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_L_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.75, 0.68, EaseOutCubic),
                    (2.70, 0.78, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_SMILE, &[
                    (0.0, 0.0, Linear),
                    (0.75, 0.68, EaseOutCubic),
                    (2.70, 0.78, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (0.80, 0.92, EaseOutCubic),
                    (2.80, 0.88, EaseInOut),
                    (3.60, 0.3, EaseInOut),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (1.50, 0.28, EaseInOut),
                    (2.50, 0.34, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
                tr(PARAM_CHEEK_BLUSH, &[
                    (0.0, 0.0, Linear),
                    (1.20, 0.40, EaseOutCubic),
                    (2.80, 0.35, EaseInOut),
                    (3.60, 0.0, EaseInOut),
                ]),
            ],
        },
        // 10. 困倦打哈欠（3.4s）
        MotionClip {
            id: "sleepy_yawn".into(),
            name: "困倦打哈欠".into(),
            description: "双眼慵懒微眯、缓缓张口嘟嘴打哈欠并轻晃身体，最后柔和复原。".into(),
            duration_sec: 3.4,
            looping: false,
            category: "idle".into(),
            tracks: vec![
                tr(PARAM_EYE_L_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.60, 0.30, EaseInOut),
                    (1.65, 0.14, EaseInOut),
                    (2.45, 0.38, EaseInOut),
                    (3.40, 1.0, EaseInOut),
                ]),
                tr(PARAM_EYE_R_OPEN, &[
                    (0.0, 1.0, Linear),
                    (0.60, 0.30, EaseInOut),
                    (1.65, 0.14, EaseInOut),
                    (2.45, 0.38, EaseInOut),
                    (3.40, 1.0, EaseInOut),
                ]),
                tr(PARAM_MOUTH_OPEN_Y, &[
                    (0.0, 0.0, Linear),
                    (0.60, 0.16, EaseInOut),
                    (1.55, 0.92, EaseInOut),
                    (2.15, 0.82, EaseInOut),
                    (2.90, 0.0, EaseOutCubic),
                    (3.40, 0.0, Linear),
                ]),
                tr(PARAM_MOUTH_PUCKER, &[
                    (0.0, 0.0, Linear),
                    (0.65, 0.25, EaseInOut),
                    (1.55, 0.78, EaseInOut),
                    (2.15, 0.68, EaseInOut),
                    (2.95, 0.0, EaseOutCubic),
                    (3.40, 0.0, Linear),
                ]),
                tr(PARAM_MOUTH_FORM, &[
                    (0.0, 0.3, Linear),
                    (1.55, -0.22, EaseInOut),
                    (2.55, 0.12, EaseInOut),
                    (3.40, 0.3, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Y, &[
                    (0.0, 0.0, Linear),
                    (1.50, 15.0, EaseInOut),
                    (2.50, -8.5, EaseInOut),
                    (3.40, 0.0, EaseInOut),
                ]),
                tr(PARAM_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (1.10, 9.5, EaseInOut),
                    (2.35, -8.0, EaseInOut),
                    (3.40, 0.0, EaseInOut),
                ]),
                tr(PARAM_BODY_ANGLE_Z, &[
                    (0.0, 0.0, Linear),
                    (1.15, 5.0, EaseInOut),
                    (2.35, -4.5, EaseInOut),
                    (3.40, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_L_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (1.40, -0.45, EaseInOut),
                    (2.60, -0.25, EaseInOut),
                    (3.40, 0.0, EaseInOut),
                ]),
                tr(PARAM_BROW_R_ANGLE, &[
                    (0.0, 0.0, Linear),
                    (1.40, -0.45, EaseInOut),
                    (2.60, -0.25, EaseInOut),
                    (3.40, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_SHOULDER, &[
                    (0.0, 0.0, Linear),
                    (1.00, -14.0, EaseInOut),
                    (2.20, -10.0, EaseInOut),
                    (3.40, 0.0, EaseInOut),
                ]),
                tr(PARAM_ARM_R_ELBOW, &[
                    (0.0, 0.0, Linear),
                    (1.05, 86.0, EaseOutCubic),
                    (2.20, 74.0, EaseInOut),
                    (3.40, 0.0, EaseInOut),
                ]),
            ],
        },
    ]
}
