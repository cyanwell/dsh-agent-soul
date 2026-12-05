//! SoulRig 自然行为驱动引擎 (`BehaviorEngine`)。
//!
//! 功能：
//! - 自然眨眼状态机（随机间隔、平滑缓入闭眼与缓出睁眼、偶发双眨眼）；
//! - 正弦胸腔呼吸；
//! - 鼠标/注视目标平滑追视（眼球快、头部中、身体慢三层滞后耦合）；
//! - 音频振幅 / PCM `f32` RMS 口型同步（`drive_lip_sync_from_pcm_f32` / `set_lip_sync_level`）。

use std::collections::HashMap;
use std::f32::consts::TAU;

use crate::ir::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlinkPhase {
    Idle,
    Closing,
    Closed,
    Opening,
}

#[derive(Debug, Clone)]
pub struct BehaviorEngine {
    pub config: BehaviorConfig,
    rng_state: u64,
    elapsed: f32,

    // 眨眼状态
    blink_phase: BlinkPhase,
    blink_timer: f32,
    next_blink_wait: f32,
    blink_open: f32,

    // 追视目标与平滑状态
    target_gaze: [f32; 2],
    cur_eye: [f32; 2],
    cur_head: [f32; 2],
    cur_body: [f32; 2],

    // 口型包络与多元音谱质心（ZCR）状态
    lip_target: f32,
    lip_envelope: f32,
    lip_active: bool,
    lip_vowel_active: bool,
    lip_pucker_target: f32,
    lip_pucker_env: f32,
    lip_form_target: f32,
    lip_form_env: f32,
    saved_mouth_form: Option<f32>,
    saved_mouth_pucker: Option<f32>,
}

impl Default for BehaviorEngine {
    fn default() -> Self {
        Self::new(BehaviorConfig::default(), 0x50A1_716E_2026_1204)
    }
}

impl BehaviorEngine {
    pub fn new(config: BehaviorConfig, seed: u64) -> Self {
        let mut engine = Self {
            config,
            rng_state: seed.max(1),
            elapsed: 0.0,
            blink_phase: BlinkPhase::Idle,
            blink_timer: 0.0,
            next_blink_wait: 2.8,
            blink_open: 1.0,
            target_gaze: [0.0, 0.0],
            cur_eye: [0.0, 0.0],
            cur_head: [0.0, 0.0],
            cur_body: [0.0, 0.0],
            lip_target: 0.0,
            lip_envelope: 0.0,
            lip_active: false,
            lip_vowel_active: false,
            lip_pucker_target: 0.0,
            lip_pucker_env: 0.0,
            lip_form_target: 0.3,
            lip_form_env: 0.3,
            saved_mouth_form: None,
            saved_mouth_pucker: None,
        };
        engine.next_blink_wait = engine.sample_blink_interval();
        engine
    }

    fn next_rand_f32(&mut self) -> f32 {
        // SplitMix64 轻量化确定性 PRNG
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn sample_blink_interval(&mut self) -> f32 {
        let min_i = self.config.blink_min_interval_sec.max(0.4);
        let max_i = self.config.blink_max_interval_sec.max(min_i + 0.1);
        let r = self.next_rand_f32();
        // 15% 概率触发短间隔自然双眨眼
        if r < 0.15 {
            0.22
        } else {
            min_i + (max_i - min_i) * self.next_rand_f32()
        }
    }

    /// 设置归一化注视目标（`nx, ny ∈ [-1.0, 1.0]`，`+x` 向右看，`+y` 向上看）。
    pub fn set_look_target(&mut self, nx: f32, ny: f32) {
        self.target_gaze = [nx.clamp(-1.0, 1.0), ny.clamp(-1.0, 1.0)];
    }

    /// 主动触发一次眨眼。
    pub fn trigger_blink(&mut self) {
        self.blink_phase = BlinkPhase::Closing;
        self.blink_timer = 0.0;
    }

    /// 直接设置归一化口型振幅目标 (`0.0..=1.0`)。
    ///
    /// 当当前口型已静止归零且传入 `0.0` 时，不会抢占手动 `ParamMouthOpenY` 控制权；
    /// 当处于说话态传入 `0.0` 时，平滑衰减归零后自动交还手动参数控制。
    pub fn set_lip_sync_level(&mut self, level: f32) {
        let clamped = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.lip_target = clamped;
        if clamped > 0.0 || self.lip_envelope >= 0.002 {
            self.lip_active = true;
        }
    }

    /// 立即停止口型驱动并归零内部包络，把 `ParamMouthOpenY` / `ParamMouthForm` / `ParamMouthPucker`
    /// 控制权完全交还手动滑块/表情/动作播放器。
    pub fn stop_lip_sync(&mut self) {
        self.lip_active = false;
        self.lip_target = 0.0;
        self.lip_envelope = 0.0;
        self.lip_vowel_active = false;
        self.lip_pucker_target = 0.0;
        self.lip_pucker_env = 0.0;
        self.lip_form_target = 0.3;
        self.lip_form_env = 0.3;
        self.saved_mouth_form = None;
        self.saved_mouth_pucker = None;
    }

    pub fn is_lip_sync_active(&self) -> bool {
        self.lip_active
    }

    /// 从一段单声道/交错 PCM `f32`（典型范围 `[-1.0, 1.0]`）同时计算 RMS 能量与归一化过零率（ZCR，
    /// 近似高频/低频谱质心），平滑推导出张口度与多元音辅助口型目标（低 ZCR 圆润 O/U 感驱动
    /// `ParamMouthPucker ∈ [0.0, 0.55]`，高 ZCR 亮音 E/I 感驱动 `ParamMouthForm ∈ [0.25, 0.75]`）。
    /// 返回本次估算出的张口目标开度 `[0.0, 1.0]`。
    pub fn drive_lip_sync_from_pcm_f32(&mut self, samples: &[f32]) -> f32 {
        if samples.is_empty() {
            self.lip_pucker_target = 0.0;
            self.set_lip_sync_level(0.0);
            return 0.0;
        }
        let mut sum_sq = 0.0f64;
        let mut crossings = 0usize;
        let mut prev_valid: Option<f32> = None;

        for &s in samples {
            let v = if s.is_finite() { s } else { 0.0 };
            sum_sq += (v as f64) * (v as f64);
            if let Some(prev) = prev_valid {
                if (prev >= 0.0) != (v >= 0.0) && (v - prev).abs() > 1e-4 {
                    crossings += 1;
                }
            }
            prev_valid = Some(v);
        }

        let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
        let gate = self.config.lip_sync_noise_gate.max(0.0);
        let level = if rms <= gate {
            0.0
        } else {
            ((rms - gate) * self.config.lip_sync_gain).clamp(0.0, 1.0)
        };

        let denom = samples.len().saturating_sub(1).max(1) as f32;
        let zcr = (crossings as f32 / denom).clamp(0.0, 1.0);

        if level > 0.01 {
            // 低过零率圆润音 (O/U) -> ParamMouthPucker [0.0, 0.55]
            // 高过零率亮音 (E/I)   -> ParamMouthForm   [0.25, 0.75]
            let zcr_mid = 0.11f32;
            if zcr < zcr_mid {
                let round_w = ((zcr_mid - zcr) / 0.09).clamp(0.0, 1.0);
                self.lip_pucker_target = (round_w * level * 0.55).clamp(0.0, 0.55);
                self.lip_form_target = (0.25 + (1.0 - round_w) * 0.10).clamp(0.25, 0.75);
            } else {
                let bright_w = ((zcr - zcr_mid) / 0.16).clamp(0.0, 1.0);
                self.lip_pucker_target = 0.0;
                self.lip_form_target = (0.25 + bright_w * level * 0.50).clamp(0.25, 0.75);
            }
            self.lip_vowel_active = true;
        } else {
            self.lip_pucker_target = 0.0;
        }

        self.set_lip_sync_level(level);
        level
    }

    pub fn current_blink_open(&self) -> f32 {
        self.blink_open
    }

    pub fn current_lip_envelope(&self) -> f32 {
        self.lip_envelope
    }

    pub fn current_lip_pucker(&self) -> f32 {
        self.lip_pucker_env
    }

    pub fn current_lip_form(&self) -> f32 {
        self.lip_form_env
    }

    /// 推进自然行为 `dt` 秒并将输出平滑写入 `params`。
    pub fn update(&mut self, doc: &SoulRigDocument, params: &mut HashMap<String, f32>, dt: f32) {
        let dt = dt.clamp(0.0, 0.25);
        if dt <= 1e-6 {
            return;
        }
        self.elapsed += dt;

        // 1. 自然眨眼
        if self.config.blink_enabled {
            self.step_blink(dt);
            let l_open = params.get(PARAM_EYE_L_OPEN).copied().unwrap_or(1.0);
            let r_open = params.get(PARAM_EYE_R_OPEN).copied().unwrap_or(1.0);
            // 与手动眼开度取较小值（确保 Wink 或表情闭眼不会被冲开）
            set_clamped(doc, params, PARAM_EYE_L_OPEN, l_open.min(self.blink_open));
            set_clamped(doc, params, PARAM_EYE_R_OPEN, r_open.min(self.blink_open));
        }

        // 2. 正弦胸腔呼吸
        if self.config.breath_enabled {
            let period = self.config.breath_period_sec.max(0.8);
            let breath = 0.5 + 0.5 * (TAU * self.elapsed / period - std::f32::consts::FRAC_PI_2).sin();
            set_clamped(doc, params, PARAM_BREATH, breath);
        }

        // 3. 平滑追视与头身三层滞后耦合
        if self.config.gaze_follow_enabled {
            let ke = 1.0 - (-self.config.gaze_smooth_speed.max(1.0) * dt).exp();
            let kh = 1.0 - (-self.config.head_follow_speed.max(0.5) * dt).exp();
            let kb = 1.0 - (-self.config.body_follow_speed.max(0.5) * dt).exp();

            self.cur_eye[0] += (self.target_gaze[0] - self.cur_eye[0]) * ke;
            self.cur_eye[1] += (self.target_gaze[1] - self.cur_eye[1]) * ke;

            self.cur_head[0] += (self.target_gaze[0] - self.cur_head[0]) * kh;
            self.cur_head[1] += (self.target_gaze[1] - self.cur_head[1]) * kh;

            self.cur_body[0] += (self.target_gaze[0] - self.cur_body[0]) * kb;
            self.cur_body[1] += (self.target_gaze[1] - self.cur_body[1]) * kb;

            set_clamped(doc, params, PARAM_EYE_BALL_X, self.cur_eye[0]);
            set_clamped(doc, params, PARAM_EYE_BALL_Y, self.cur_eye[1]);
            set_clamped(doc, params, PARAM_ANGLE_X, self.cur_head[0] * 24.0);
            set_clamped(doc, params, PARAM_ANGLE_Y, self.cur_head[1] * 18.0);
            set_clamped(doc, params, PARAM_ANGLE_Z, -self.cur_head[0] * 6.5);
            set_clamped(doc, params, PARAM_BODY_ANGLE_X, self.cur_body[0] * 6.5);
            set_clamped(doc, params, PARAM_BODY_ANGLE_Y, self.cur_body[1] * 4.5);
            set_clamped(doc, params, PARAM_BODY_ANGLE_Z, -self.cur_body[0] * 4.0);
        }

        // 4. 口型快起慢落包络平滑与多元音辅助分量（归零衰减至阈值以下后恢复前值并自动交还控制权，绝不锁死滑块/动作）
        if self.lip_active {
            if self.lip_vowel_active && self.saved_mouth_form.is_none() {
                let cur_form = params
                    .get(PARAM_MOUTH_FORM)
                    .copied()
                    .or_else(|| doc.parameter_def(PARAM_MOUTH_FORM).map(|p| p.default))
                    .unwrap_or(0.3);
                let cur_pucker = params
                    .get(PARAM_MOUTH_PUCKER)
                    .copied()
                    .or_else(|| doc.parameter_def(PARAM_MOUTH_PUCKER).map(|p| p.default))
                    .unwrap_or(0.0);
                self.saved_mouth_form = Some(cur_form);
                self.saved_mouth_pucker = Some(cur_pucker);
                self.lip_form_env = cur_form;
                self.lip_pucker_env = cur_pucker;
            }

            let speed = if self.lip_target > self.lip_envelope {
                self.config.lip_sync_attack.max(1.0)
            } else {
                self.config.lip_sync_release.max(1.0)
            };
            let alpha = 1.0 - (-speed * dt).exp();
            self.lip_envelope += (self.lip_target - self.lip_envelope) * alpha;

            if self.lip_target <= 0.0 && self.lip_envelope < 0.002 {
                self.lip_envelope = 0.0;
                self.lip_active = false;
                set_clamped(doc, params, PARAM_MOUTH_OPEN_Y, 0.0);
                if self.lip_vowel_active {
                    if let Some(prev_form) = self.saved_mouth_form.take() {
                        set_clamped(doc, params, PARAM_MOUTH_FORM, prev_form);
                    }
                    if let Some(prev_pucker) = self.saved_mouth_pucker.take() {
                        set_clamped(doc, params, PARAM_MOUTH_PUCKER, prev_pucker);
                    }
                    self.lip_vowel_active = false;
                    self.lip_pucker_target = 0.0;
                    self.lip_pucker_env = 0.0;
                }
            } else {
                set_clamped(doc, params, PARAM_MOUTH_OPEN_Y, self.lip_envelope);
                if self.lip_vowel_active {
                    let vowel_alpha = 1.0 - (-16.0 * dt).exp();
                    let saved_form = self.saved_mouth_form.unwrap_or(0.3);
                    let saved_pucker = self.saved_mouth_pucker.unwrap_or(0.0);
                    let active_blend = (self.lip_envelope * 1.45).clamp(0.0, 1.0);
                    let target_form = saved_form + (self.lip_form_target - saved_form) * active_blend;
                    let target_pucker =
                        saved_pucker + (self.lip_pucker_target - saved_pucker) * active_blend;
                    self.lip_form_env += (target_form - self.lip_form_env) * vowel_alpha;
                    self.lip_pucker_env += (target_pucker - self.lip_pucker_env) * vowel_alpha;
                    set_clamped(doc, params, PARAM_MOUTH_FORM, self.lip_form_env);
                    set_clamped(doc, params, PARAM_MOUTH_PUCKER, self.lip_pucker_env);
                }
            }
        }
    }

    fn step_blink(&mut self, dt: f32) {
        self.blink_timer += dt;
        match self.blink_phase {
            BlinkPhase::Idle => {
                self.blink_open = 1.0;
                if self.blink_timer >= self.next_blink_wait {
                    self.blink_phase = BlinkPhase::Closing;
                    self.blink_timer = 0.0;
                }
            }
            BlinkPhase::Closing => {
                let dur = self.config.blink_closing_sec.max(0.02);
                let t = (self.blink_timer / dur).clamp(0.0, 1.0);
                // 二次加速闭眼
                self.blink_open = 1.0 - t * t;
                if t >= 1.0 {
                    self.blink_phase = BlinkPhase::Closed;
                    self.blink_timer = 0.0;
                    self.blink_open = 0.0;
                }
            }
            BlinkPhase::Closed => {
                self.blink_open = 0.0;
                if self.blink_timer >= self.config.blink_closed_sec.max(0.01) {
                    self.blink_phase = BlinkPhase::Opening;
                    self.blink_timer = 0.0;
                }
            }
            BlinkPhase::Opening => {
                let dur = self.config.blink_opening_sec.max(0.03);
                let t = (self.blink_timer / dur).clamp(0.0, 1.0);
                // 缓出睁眼
                let inv = 1.0 - t;
                self.blink_open = 1.0 - inv * inv;
                if t >= 1.0 {
                    self.blink_phase = BlinkPhase::Idle;
                    self.blink_timer = 0.0;
                    self.blink_open = 1.0;
                    self.next_blink_wait = self.sample_blink_interval();
                }
            }
        }
    }
}

fn set_clamped(doc: &SoulRigDocument, params: &mut HashMap<String, f32>, id: &str, val: f32) {
    let clamped = doc.parameter_def(id).map(|p| p.clamp(val)).unwrap_or(val);
    params.insert(id.to_string(), clamped);
}
