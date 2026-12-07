//! SoulRig v4 生命自然度行为驱动引擎 (`BehaviorEngine`)。
//!
//! 特性：
//! - **t3ssel8r 二阶弹簧阻尼器** (`SecondOrderDynamics`) 驱动眼球/头部/身体三层滞后耦合（支持预备反冲与自然落位）；
//! - **3-Octave 1D Simplex fBm 噪声** 驱动非对称呼吸（40% 快而圆吸气 / 60% 缓而沉呼气）+ 异步双肩微沉 + 重心微漂；
//! - **生物级眼球 Micro-Saccade（微扫视）**，彻底消除凝视僵硬蜡像感；
//! - **Log-Normal 随机眨眼**（12% 概率连续双眨眼 + 眨眼联动微降眉/扩瞳 + 快速转头前庭反射眨眼）；
//! - **60ms 前瞻协同发音 LipSync**（RMS + ZCR 多元音驱动 + 下颌/脸颊微耦合 + 结束自动无损交还控制权）。

use std::collections::{HashMap, VecDeque};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub use crate::dynamics::{
    GestureCrossfader, SecondOrderDynamics, SecondOrderDynamics2D, SimplexNoise1D,
};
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
    /// 累计运行秒数。用 f64：f32 在 60Hz 下约 6 天（2¹⁹ 秒）后 1/60 就加不上去，头部微摆等噪声随之冻结。
    elapsed: f64,

    // 1D Simplex fBm 生命微动噪声
    noise: SimplexNoise1D,
    breath_phase: f32,
    prev_shoulder_l_drift: f32,
    prev_shoulder_r_drift: f32,
    prev_cog_x_drift: f32,

    // Log-Normal 眨眼 + 前庭反射眨眼 + 眉/瞳联动
    blink_phase: BlinkPhase,
    blink_timer: f32,
    next_blink_wait: f32,
    blink_open: f32,
    since_last_blink: f32,
    pending_double_blink: bool,
    blink_count: u32,
    prev_head_angle_x: Option<f32>,
    prev_blink_brow_delta: f32,
    prev_blink_pupil_delta: f32,

    // 追视目标与二阶动力学三层状态
    target_gaze: [f32; 2],
    eye_dyn: SecondOrderDynamics2D,
    head_dyn: SecondOrderDynamics2D,
    body_dyn: SecondOrderDynamics2D,

    // 眼球 Micro-Saccade（微扫视）
    saccade_target: [f32; 2],
    saccade_dyn: SecondOrderDynamics2D,
    saccade_timer: f32,
    next_saccade_wait: f32,

    // 60ms 前瞻协同发音 LipSync 与多元音谱质心（ZCR）
    lip_target: f32,
    lip_envelope: f32,
    lip_active: bool,
    lip_vowel_active: bool,
    lip_pucker_target: f32,
    lip_pucker_env: f32,
    lip_form_target: f32,
    lip_form_env: f32,
    lip_lookahead_queue: VecDeque<(f32, f32)>, // (remaining_delay_sec, target_level)
    prev_lip_cheek_delta: f32,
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
        let eye_f = (config.gaze_smooth_speed * 0.30).clamp(2.4, 7.0);
        let head_f = (config.head_follow_speed * 0.26).clamp(1.2, 4.0);
        let body_f = (config.body_follow_speed * 0.28).clamp(0.75, 2.4);

        let mut engine = Self {
            config,
            rng_state: seed.max(1),
            elapsed: 0.0,
            noise: SimplexNoise1D::new((seed as u32) ^ 0xA5A5_5A5A),
            breath_phase: 0.0,
            prev_shoulder_l_drift: 0.0,
            prev_shoulder_r_drift: 0.0,
            prev_cog_x_drift: 0.0,
            blink_phase: BlinkPhase::Idle,
            blink_timer: 0.0,
            next_blink_wait: 2.8,
            blink_open: 1.0,
            since_last_blink: 10.0,
            pending_double_blink: false,
            blink_count: 0,
            prev_head_angle_x: None,
            prev_blink_brow_delta: 0.0,
            prev_blink_pupil_delta: 0.0,
            target_gaze: [0.0, 0.0],
            eye_dyn: SecondOrderDynamics2D::new(eye_f, 0.78, 0.35, [0.0, 0.0]),
            head_dyn: SecondOrderDynamics2D::new(head_f, 0.84, 0.0, [0.0, 0.0]),
            body_dyn: SecondOrderDynamics2D::new(body_f, 0.92, -0.20, [0.0, 0.0]),
            saccade_target: [0.0, 0.0],
            saccade_dyn: SecondOrderDynamics2D::new(7.5, 0.72, 0.45, [0.0, 0.0]),
            saccade_timer: 0.0,
            next_saccade_wait: 0.55,
            lip_target: 0.0,
            lip_envelope: 0.0,
            lip_active: false,
            lip_vowel_active: false,
            lip_pucker_target: 0.0,
            lip_pucker_env: 0.0,
            lip_form_target: 0.3,
            lip_form_env: 0.3,
            lip_lookahead_queue: VecDeque::new(),
            prev_lip_cheek_delta: 0.0,
            saved_mouth_form: None,
            saved_mouth_pucker: None,
        };
        engine.next_blink_wait = engine.sample_blink_interval();
        engine
    }

    fn next_rand_f32(&mut self) -> f32 {
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 40) as f32) / ((1u32 << 24) as f32)
    }

    /// 标准正态采样（Box-Muller 变换），供 Log-Normal 眨眼间隔使用。
    fn next_standard_normal(&mut self) -> f32 {
        let u1 = self.next_rand_f32().clamp(1e-6, 1.0 - 1e-6);
        let u2 = self.next_rand_f32();
        (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos()
    }

    /// 生物级 Log-Normal 眨眼间隔采样（12% 概率连续双眨眼）。
    fn sample_blink_interval(&mut self) -> f32 {
        if self.pending_double_blink {
            self.pending_double_blink = false;
            return 0.18 + 0.07 * self.next_rand_f32();
        }
        let min_i = self.config.blink_min_interval_sec.max(0.4);
        let max_i = self.config.blink_max_interval_sec.max(min_i + 0.1);
        // 12% 概率预定下一次完成后紧接一次双眨眼
        if self.next_rand_f32() < 0.12 {
            self.pending_double_blink = true;
        }
        let median = (min_i * max_i).sqrt().max(0.5);
        let mu = median.ln();
        let sigma = 0.36f32;
        let z = self.next_standard_normal().clamp(-2.5, 2.5);
        (mu + sigma * z).exp().clamp(min_i, max_i)
    }

    /// 设置归一化注视目标（`nx, ny ∈ [-1.0, 1.0]`，`+x` 向右看，`+y` 向上看）。
    pub fn set_look_target(&mut self, nx: f32, ny: f32) {
        self.target_gaze = [nx.clamp(-1.0, 1.0), ny.clamp(-1.0, 1.0)];
    }

    /// 主动触发一次眨眼。
    pub fn trigger_blink(&mut self) {
        if self.blink_phase == BlinkPhase::Idle {
            self.blink_phase = BlinkPhase::Closing;
            self.blink_timer = 0.0;
            self.since_last_blink = 0.0;
            self.blink_count = self.blink_count.saturating_add(1);
        }
    }

    /// 返回累计触发的眨眼次数（含自然、双眨眼与快速转头前庭反射眨眼）。
    pub fn blink_count(&self) -> u32 {
        self.blink_count
    }

    /// 返回当前微扫视偏移（用于测试与调试观察）。
    pub fn current_micro_saccade(&self) -> [f32; 2] {
        self.saccade_dyn.value()
    }

    /// 排入 60ms 前瞻协同发音口型事件（用于在音频真正出声前 60ms 预备张口协同过渡）。
    pub fn push_lip_sync_lookahead(&mut self, level: f32, lookahead_sec: f32) {
        let clamped = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let delay = if lookahead_sec.is_finite() {
            lookahead_sec.clamp(0.0, 0.25)
        } else {
            0.06
        };
        if delay <= 1e-4 {
            self.set_lip_sync_level(clamped);
        } else {
            self.lip_lookahead_queue.push_back((delay, clamped));
            if clamped > 0.01 {
                // 前瞻预备：提前轻微激活协同开口，消除“声音出来嘴还没动”的延迟感
                self.lip_active = true;
                self.lip_target = self.lip_target.max(clamped * 0.35);
            }
        }
    }

    /// 直接设置归一化口型振幅目标 (`0.0..=1.0`)。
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

    /// 立即停止口型驱动并归零内部包络，把口型参数控制权完全交还手动滑块/表情/动作播放器。
    pub fn stop_lip_sync(&mut self) {
        self.lip_active = false;
        self.lip_target = 0.0;
        self.lip_envelope = 0.0;
        self.lip_vowel_active = false;
        self.lip_pucker_target = 0.0;
        self.lip_pucker_env = 0.0;
        self.lip_form_target = 0.3;
        self.lip_form_env = 0.3;
        self.lip_lookahead_queue.clear();
        self.prev_lip_cheek_delta = 0.0;
        self.saved_mouth_form = None;
        self.saved_mouth_pucker = None;
    }

    pub fn is_lip_sync_active(&self) -> bool {
        self.lip_active
    }

    /// 从一段单声道/交错 PCM `f32` 计算 RMS 能量与归一化过零率（ZCR），
    /// 平滑推导出张口度与多元音辅助口型目标（低 ZCR 圆润 O/U 驱动 `ParamMouthPucker`，
    /// 高 ZCR 亮音 E/I 驱动 `ParamMouthForm`）。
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
        // NaN.clamp(..) 仍是 NaN，下面的 `dt <= 1e-6` 也拦不住；一次 NaN 时间步会让全部内部计时变成 NaN，
        // 眨眼、呼吸、微扫视从此永久冻结。非有限时间步直接丢弃。
        if !dt.is_finite() {
            return;
        }
        let dt = dt.clamp(0.0, 0.25);
        if dt <= 1e-6 {
            return;
        }
        self.elapsed += dt as f64;
        self.since_last_blink += dt;

        // 0. 快速转头前庭反射眨眼（监测 AngleX 瞬时角速度 > 95°/s 自动反射眨眼）
        if self.config.blink_enabled {
            let cur_ax = params.get(PARAM_ANGLE_X).copied().unwrap_or(0.0);
            if let Some(prev_ax) = self.prev_head_angle_x {
                let ang_vel = (cur_ax - prev_ax).abs() / dt;
                if ang_vel > 95.0
                    && self.blink_phase == BlinkPhase::Idle
                    && self.since_last_blink > 0.45
                {
                    self.trigger_blink();
                }
            }
            self.prev_head_angle_x = Some(cur_ax);
        }

        // 1. Log-Normal 自然眨眼 + 眨眼联动微降眉与睁眼瞳孔微弹
        if self.config.blink_enabled {
            self.step_blink(dt);
            let l_open = params.get(PARAM_EYE_L_OPEN).copied().unwrap_or(1.0);
            let r_open = params.get(PARAM_EYE_R_OPEN).copied().unwrap_or(1.0);
            set_clamped(doc, params, PARAM_EYE_L_OPEN, l_open.min(self.blink_open));
            set_clamped(doc, params, PARAM_EYE_R_OPEN, r_open.min(self.blink_open));

            // 差量联动（绝不覆写手动或表情设置的眉毛/瞳孔基准）
            let closed_amt = (1.0 - self.blink_open).clamp(0.0, 1.0);
            let brow_delta = -0.075 * closed_amt;
            let brow_step = brow_delta - self.prev_blink_brow_delta;
            if brow_step.abs() > 1e-5 {
                apply_delta_clamped(doc, params, PARAM_BROW_L_Y, brow_step);
                apply_delta_clamped(doc, params, PARAM_BROW_R_Y, brow_step);
                self.prev_blink_brow_delta = brow_delta;
            }
            let pupil_delta = if self.blink_phase == BlinkPhase::Opening {
                0.055 * (1.0 - closed_amt) * closed_amt * 4.0
            } else {
                0.0
            };
            let pupil_step = pupil_delta - self.prev_blink_pupil_delta;
            if pupil_step.abs() > 1e-5 {
                apply_delta_clamped(doc, params, PARAM_EYE_PUPIL_SCALE, pupil_step);
                self.prev_blink_pupil_delta = pupil_delta;
            }
        }

        // 2. 非对称呼吸（40% 快而圆吸气 / 60% 缓而沉呼气）+ 3-Octave fBm 有机节律与异步双肩/重心微漂
        if self.config.breath_enabled {
            let period = self.config.breath_period_sec.max(0.8);
            // fBm 轻微调制呼吸周期速度（±6%），打破机械正弦重复感
            let rate_mod = 1.0 + 0.06 * self.noise.fbm3_f64(self.elapsed * 0.22);
            self.breath_phase = (self.breath_phase + (dt * rate_mod) / period).rem_euclid(1.0);
            let asym = asymmetric_breath_wave(self.breath_phase);
            let organic = (asym + 0.03 * self.noise.fbm3_f64(self.elapsed * 0.45 + 7.1)).clamp(0.0, 1.0);
            set_clamped(doc, params, PARAM_BREATH, organic);

            // 异步双肩微沉（仅在参数存在且采用差量叠加，绝不锁死手动滑块）
            let sh_l = 1.15 * self.noise.fbm3_f64(self.elapsed * 0.28 + 13.7) - 0.85 * organic;
            let sh_r = 1.15 * self.noise.fbm3_f64(self.elapsed * 0.26 + 41.3) - 0.85 * organic;
            let d_sh_l = sh_l - self.prev_shoulder_l_drift;
            let d_sh_r = sh_r - self.prev_shoulder_r_drift;
            if d_sh_l.abs() > 1e-5 && doc.parameter_def(PARAM_ARM_L_SHOULDER).is_some() {
                apply_delta_clamped(doc, params, PARAM_ARM_L_SHOULDER, d_sh_l);
                self.prev_shoulder_l_drift = sh_l;
            }
            if d_sh_r.abs() > 1e-5 && doc.parameter_def(PARAM_ARM_R_SHOULDER).is_some() {
                apply_delta_clamped(doc, params, PARAM_ARM_R_SHOULDER, d_sh_r);
                self.prev_shoulder_r_drift = sh_r;
            }

            // 极温和重心微漂（差量叠加）
            let cog_x = 0.018 * self.noise.fbm3_f64(self.elapsed * 0.17 + 91.2);
            let d_cog = cog_x - self.prev_cog_x_drift;
            if d_cog.abs() > 1e-5 && doc.parameter_def(PARAM_BODY_POS_X).is_some() {
                apply_delta_clamped(doc, params, PARAM_BODY_POS_X, d_cog);
                self.prev_cog_x_drift = cog_x;
            }
        }

        // 3. 生物级眼球 Micro-Saccade + t3ssel8r 二阶动力学三层追视（眼球快、头部中、身体慢带预备反冲）
        if self.config.gaze_follow_enabled {
            self.saccade_timer += dt;
            if self.saccade_timer >= self.next_saccade_wait {
                self.saccade_timer = 0.0;
                self.next_saccade_wait = 0.38 + 0.95 * self.next_rand_f32();
                // 生物微扫视幅度：水平 ±0.055、垂直 ±0.035，赋予真实活人凝视微颤
                self.saccade_target = [
                    (self.next_rand_f32() * 2.0 - 1.0) * 0.055,
                    (self.next_rand_f32() * 2.0 - 1.0) * 0.035,
                ];
            }
            let sac = self.saccade_dyn.update(dt, self.saccade_target);
            let eye_goal = [
                (self.target_gaze[0] + sac[0]).clamp(-1.0, 1.0),
                (self.target_gaze[1] + sac[1]).clamp(-1.0, 1.0),
            ];
            let cur_eye = self.eye_dyn.update(dt, eye_goal);
            let cur_head = self.head_dyn.update(dt, self.target_gaze);
            let cur_body = self.body_dyn.update(dt, self.target_gaze);

            // 叠加极轻微头部 fBm 呼吸活感微摆
            let head_micro_x = 0.45 * self.noise.fbm3_f64(self.elapsed * 0.31 + 3.7);
            let head_micro_y = 0.35 * self.noise.fbm3_f64(self.elapsed * 0.29 + 19.3);

            set_clamped(doc, params, PARAM_EYE_BALL_X, cur_eye[0]);
            set_clamped(doc, params, PARAM_EYE_BALL_Y, cur_eye[1]);
            set_clamped(doc, params, PARAM_ANGLE_X, cur_head[0] * 24.0 + head_micro_x);
            set_clamped(doc, params, PARAM_ANGLE_Y, cur_head[1] * 18.0 + head_micro_y);
            set_clamped(doc, params, PARAM_ANGLE_Z, -cur_head[0] * 6.5);
            set_clamped(doc, params, PARAM_BODY_ANGLE_X, cur_body[0] * 6.5);
            set_clamped(doc, params, PARAM_BODY_ANGLE_Y, cur_body[1] * 4.5);
            set_clamped(doc, params, PARAM_BODY_ANGLE_Z, -cur_body[0] * 4.0);
        }

        // 4. 60ms 前瞻队列推进与协同发音 LipSync（带下颌/脸颊微耦合，结束自动释放恢复前值）
        while let Some((rem, _)) = self.lip_lookahead_queue.front_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                if let Some((_, lvl)) = self.lip_lookahead_queue.pop_front() {
                    self.set_lip_sync_level(lvl);
                }
            } else {
                break;
            }
        }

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

            if self.lip_target <= 0.0
                && self.lip_envelope < 0.002
                && self.lip_lookahead_queue.is_empty()
            {
                self.lip_envelope = 0.0;
                self.lip_active = false;
                set_clamped(doc, params, PARAM_MOUTH_OPEN_Y, 0.0);
                if self.prev_lip_cheek_delta.abs() > 1e-5 {
                    apply_delta_clamped(doc, params, PARAM_CHEEK_PUFF, -self.prev_lip_cheek_delta);
                    self.prev_lip_cheek_delta = 0.0;
                }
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
                // 发声时脸颊微耦合（仅在存在 ParamCheekPuff 且以差量施加）
                if doc.parameter_def(PARAM_CHEEK_PUFF).is_some() {
                    let cheek_d = (self.lip_pucker_env * 0.14 + self.lip_envelope * 0.05).min(0.15);
                    let step = cheek_d - self.prev_lip_cheek_delta;
                    if step.abs() > 1e-5 {
                        apply_delta_clamped(doc, params, PARAM_CHEEK_PUFF, step);
                        self.prev_lip_cheek_delta = cheek_d;
                    }
                }
                if self.lip_vowel_active {
                    let vowel_alpha = 1.0 - (-16.0 * dt).exp();
                    let saved_form = self.saved_mouth_form.unwrap_or(0.3);
                    let saved_pucker = self.saved_mouth_pucker.unwrap_or(0.0);
                    let active_blend = (self.lip_envelope * 1.45).clamp(0.0, 1.0);
                    let target_form =
                        saved_form + (self.lip_form_target - saved_form) * active_blend;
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
                    self.since_last_blink = 0.0;
                    self.blink_count = self.blink_count.saturating_add(1);
                }
            }
            BlinkPhase::Closing => {
                let dur = self.config.blink_closing_sec.max(0.02);
                let t = (self.blink_timer / dur).clamp(0.0, 1.0);
                // 拟生二次加速闭眼（上眼睑快落）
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
                // 柔和缓出睁眼
                let inv = 1.0 - t;
                self.blink_open = 1.0 - inv * inv * inv;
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

/// 非对称生理呼吸波形：`phase ∈ [0, 1)`，前 40% 吸气快而圆润，后 60% 呼气缓而深沉。
#[inline]
pub fn asymmetric_breath_wave(phase: f32) -> f32 {
    let p = phase.rem_euclid(1.0);
    if p < 0.40 {
        let u = p / 0.40;
        // 快而圆润升至胸腔最高点
        (FRAC_PI_2 * u).sin().powf(1.25)
    } else {
        let u = (p - 0.40) / 0.60;
        // 缓慢深沉回落
        (0.5 * (1.0 + (PI * u).cos())).powf(1.20)
    }
}

fn set_clamped(doc: &SoulRigDocument, params: &mut HashMap<String, f32>, id: &str, val: f32) {
    let clamped = doc.parameter_def(id).map(|p| p.clamp(val)).unwrap_or(val);
    params.insert(id.to_string(), clamped);
}

fn apply_delta_clamped(
    doc: &SoulRigDocument,
    params: &mut HashMap<String, f32>,
    id: &str,
    delta: f32,
) {
    let cur = params
        .get(id)
        .copied()
        .or_else(|| doc.parameter_def(id).map(|p| p.default))
        .unwrap_or(0.0);
    set_clamped(doc, params, id, cur + delta);
}

#[cfg(test)]
mod non_finite_dt_tests {
    use super::*;

    fn blinks_in(seconds: f32, poison_first: bool) -> u32 {
        let doc = crate::create_demo_rig("behavior-nan-test", None).unwrap().0;
        let mut eng = BehaviorEngine::new(doc.behavior.clone(), 7);
        let base = doc.default_param_map();
        if poison_first {
            let mut p = base.clone();
            eng.update(&doc, &mut p, f32::NAN);
            eng.update(&doc, &mut p, f32::INFINITY);
        }
        let before = eng.blink_count();
        for _ in 0..(seconds * 60.0) as usize {
            let mut p = base.clone();
            eng.update(&doc, &mut p, 1.0 / 60.0);
        }
        eng.blink_count() - before
    }

    #[test]
    fn nan_dt_does_not_freeze_life_layer() {
        let control = blinks_in(20.0, false);
        assert!(control > 0, "对照组 20 秒内应该眨过眼");
        assert_eq!(blinks_in(20.0, true), control, "喂过 NaN/Inf 时间步之后应与对照组完全一致");
    }
}
#[cfg(test)]
mod long_run_tests {
    use super::*;

    #[test]
    fn head_micro_motion_survives_two_weeks_of_uptime() {
        let doc = crate::create_demo_rig("behavior-long-run-test", None).unwrap().0;
        let base = doc.default_param_map();
        for fps in [60.0f32, 240.0] {
            let mut eng = BehaviorEngine::new(doc.behavior.clone(), 7);
            eng.elapsed = 14.0 * 86_400.0; // 模拟已连续运行 14 天
            let t0 = eng.elapsed;
            let mut ax = Vec::new();
            for _ in 0..(2.0 * fps) as usize {
                let mut p = base.clone();
                eng.update(&doc, &mut p, 1.0 / fps);
                ax.push(p.get(PARAM_ANGLE_X).copied().unwrap_or(0.0));
            }
            assert!((eng.elapsed - t0 - 2.0).abs() < 1e-6, "{fps}Hz：2 秒后计时应正好前进 2 秒，实际 {}", eng.elapsed - t0);
            let (lo, hi) = ax.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            assert!(hi - lo > 1e-4, "{fps}Hz：运行 14 天后头部微摆不应冻结（2 秒内 AngleX 范围 {}）", hi - lo);
        }
    }
}