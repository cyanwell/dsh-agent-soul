//! SoulRig v4 生命自然度数学内核：`SecondOrderDynamics` (t3ssel8r 二阶弹簧阻尼器)、
//! 3-Octave 1D Gradient/Simplex fBm 生物微动噪声与 80ms 手势平滑 Cross-Fader。
//!
//! 100% 纯 Rust Clean-room 原创实现，零外部依赖。

use std::f32::consts::{PI, TAU};

/// t3ssel8r 经典二阶弹簧阻尼动力学系统 $(f, \zeta, r)$。
///
/// 微分方程：
/// $$y + k_1 \dot{y} + k_2 \ddot{y} = x + k_3 \dot{x}$$
/// 其中：
/// - $f$：固有频率（Hz），决定系统响应速度；
/// - $\zeta$：阻尼比（$<1$ 欠阻尼过冲回弹，$=1$ 临界阻尼，$>1$ 过阻尼沉稳）；
/// - $r$：初始响应因子（$<0$ 产生预备反冲 Anticipation，$0$ 缓启动，$>1$ 过激前冲）。
///
/// 内部采用半隐式欧拉 + 稳态夹紧 $k_{2,\text{stable}} = \max(k_2,\ T^2/2 + T k_1/2,\ T k_1)$，
/// 保证任意大帧间隔 `dt` 下数值绝对稳定、绝不发散或产生 NaN。
#[derive(Debug, Clone)]
pub struct SecondOrderDynamics {
    /// 目标上一帧位置
    xp: f32,
    /// 当前输出位置
    y: f32,
    /// 当前输出速度
    yd: f32,
    /// 动力学系数
    k1: f32,
    k2: f32,
    k3: f32,
}

impl SecondOrderDynamics {
    /// 构造二阶动力学滤波器：
    /// - `f`: 固有频率 (Hz, 自动保护 `>= 0.05`)
    /// - `zeta`: 阻尼比 (自动保护 `>= 0.05`)
    /// - `r`: 初始响应系数（可为负以启用预备反冲 Anticipation）
    /// - `x0`: 初始位置
    pub fn new(f: f32, zeta: f32, r: f32, x0: f32) -> Self {
        let x0_safe = if x0.is_finite() { x0 } else { 0.0 };
        let mut s = Self {
            xp: x0_safe,
            y: x0_safe,
            yd: 0.0,
            k1: 0.0,
            k2: 0.0,
            k3: 0.0,
        };
        s.reconfigure(f, zeta, r);
        s
    }

    /// 热更新 $(f, \zeta, r)$ 参数而保留当前位置与速度状态。
    pub fn reconfigure(&mut self, f: f32, zeta: f32, r: f32) {
        let f_safe = if f.is_finite() { f.max(0.05) } else { 1.0 };
        let z_safe = if zeta.is_finite() { zeta.max(0.05) } else { 0.8 };
        let r_safe = if r.is_finite() { r.clamp(-8.0, 8.0) } else { 0.0 };
        self.k1 = z_safe / (PI * f_safe);
        self.k2 = 1.0 / ((TAU * f_safe) * (TAU * f_safe));
        self.k3 = (r_safe * z_safe) / (TAU * f_safe);
    }

    /// 立即重置到静止位置 `x0`。
    pub fn reset(&mut self, x0: f32) {
        let x0 = if x0.is_finite() { x0 } else { 0.0 };
        self.xp = x0;
        self.y = x0;
        self.yd = 0.0;
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.y
    }

    #[inline]
    pub fn velocity(&self) -> f32 {
        self.yd
    }

    /// 推进一步 `dt` 秒（可自动由前后目标估算目标速度 `xd`）。
    pub fn update(&mut self, dt: f32, x: f32, xd_override: Option<f32>) -> f32 {
        if !dt.is_finite() || dt <= 1e-6 || !x.is_finite() {
            return self.y;
        }
        let t = dt.min(0.5);
        let xd = match xd_override {
            Some(v) if v.is_finite() => v,
            _ => (x - self.xp) / t,
        };
        self.xp = x;

        // t3ssel8r 稳态夹紧：k2_stable = max(k2, dt^2/2 + dt*k1/2, dt*k1)
        let k2_stable = self
            .k2
            .max(t * t * 0.5 + t * self.k1 * 0.5)
            .max(t * self.k1)
            .max(1e-7);

        self.y += t * self.yd;
        let acc = (x + self.k3 * xd - self.y - self.k1 * self.yd) / k2_stable;
        self.yd += t * acc;

        if !self.y.is_finite() || !self.yd.is_finite() {
            self.y = x;
            self.yd = 0.0;
        }
        self.y
    }
}

/// 2D 向量版二阶弹簧阻尼动力学系统。
#[derive(Debug, Clone)]
pub struct SecondOrderDynamics2D {
    pub x: SecondOrderDynamics,
    pub y: SecondOrderDynamics,
}

impl SecondOrderDynamics2D {
    pub fn new(f: f32, zeta: f32, r: f32, p0: [f32; 2]) -> Self {
        Self {
            x: SecondOrderDynamics::new(f, zeta, r, p0[0]),
            y: SecondOrderDynamics::new(f, zeta, r, p0[1]),
        }
    }

    pub fn reconfigure(&mut self, f: f32, zeta: f32, r: f32) {
        self.x.reconfigure(f, zeta, r);
        self.y.reconfigure(f, zeta, r);
    }

    pub fn reset(&mut self, p0: [f32; 2]) {
        self.x.reset(p0[0]);
        self.y.reset(p0[1]);
    }

    #[inline]
    pub fn value(&self) -> [f32; 2] {
        [self.x.value(), self.y.value()]
    }

    pub fn update(&mut self, dt: f32, target: [f32; 2]) -> [f32; 2] {
        [
            self.x.update(dt, target[0], None),
            self.y.update(dt, target[1], None),
        ]
    }
}

/// 1D Gradient / Simplex 连续平滑噪声发生器（3-Octave fBm），
/// 用于驱动非机械呼吸微扰、异步双肩沉浮与自然重心微漂。
#[derive(Debug, Clone, Copy)]
pub struct SimplexNoise1D {
    seed: u32,
}

impl Default for SimplexNoise1D {
    fn default() -> Self {
        Self { seed: 0x50A1_716E }
    }
}

impl SimplexNoise1D {
    pub const fn new(seed: u32) -> Self {
        Self { seed }
    }

    #[inline]
    fn grad1(&self, i: i32) -> f32 {
        let mut h = (i as u32).wrapping_mul(0x27D4_EB2D) ^ self.seed;
        h ^= h >> 15;
        h = h.wrapping_mul(0x85EB_CA6B);
        h ^= h >> 13;
        // 映射到 [-1.0, 1.0] 连续梯度
        let norm = (h & 0xFFFF) as f32 / 32767.5 - 1.0;
        norm
    }

    /// 1D Simplex/Gradient 基噪声（$C^2$ 连续，范围约 `[-1.0, 1.0]`）。
    #[inline]
    pub fn noise(&self, x: f32) -> f32 {
        let i0 = x.floor() as i32;
        self.noise_cell(i0, x - i0 as f32)
    }

    /// 与 [`Self::noise`] 相同，但输入是 f64：格点下标和格内小数都在 f64 里算，
    /// 输入到 10⁷ 量级仍能分辨毫秒级的变化（f32 在 2¹⁹ ≈ 52 万以上，1/60 就加不上去了）。
    /// 格点下标按 i32 环绕取哈希，所以和 f32 版在可表示范围内给出相同的噪声。
    #[inline]
    pub fn noise_f64(&self, x: f64) -> f32 {
        let fl = x.floor();
        let i0 = if fl.is_finite() { fl as i64 as i32 } else { 0 };
        let x0 = if fl.is_finite() { (x - fl) as f32 } else { 0.0 };
        self.noise_cell(i0, x0)
    }

    /// 给定格点 `i0` 和格内小数 `x0`（0..1）求噪声。
    #[inline]
    fn noise_cell(&self, i0: i32, x0: f32) -> f32 {
        let x1 = x0 - 1.0;

        let t0 = 1.0 - x0 * x0;
        let n0 = if t0 > 0.0 {
            let t2 = t0 * t0;
            t2 * t2 * self.grad1(i0) * x0
        } else {
            0.0
        };

        let t1 = 1.0 - x1 * x1;
        let n1 = if t1 > 0.0 {
            let t2 = t1 * t1;
            t2 * t2 * self.grad1(i0.wrapping_add(1)) * x1
        } else {
            0.0
        };

        // 缩放至约 [-1, 1]
        (0.395 * (n0 + n1) * 6.4).clamp(-1.0, 1.0)
    }

    /// 3-Octave 分形布朗运动（fBm）生命微动噪声，输出严格归一化至 `[-1.0, 1.0]`。
    pub fn fbm3(&self, x: f32) -> f32 {
        let mut sum = 0.0f32;
        let mut amp = 1.0f32;
        let mut freq = 1.0f32;
        let mut norm = 0.0f32;
        for oct in 0..3 {
            let shift = oct as f32 * 31.73;
            sum += amp * self.noise(x * freq + shift);
            norm += amp;
            amp *= 0.5;
            freq *= 2.03;
        }
        if norm > 1e-6 {
            (sum / norm).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }

    /// [`Self::fbm3`] 的 f64 输入版：各八度的 `x * freq + shift` 在 f64 里算。
    /// 给长时间运行的计时器用（例如 `BehaviorEngine` 的累计秒数）。
    pub fn fbm3_f64(&self, x: f64) -> f32 {
        let mut sum = 0.0f32;
        let mut amp = 1.0f32;
        let mut freq = 1.0f64;
        let mut norm = 0.0f32;
        for oct in 0..3 {
            let shift = oct as f64 * 31.73;
            sum += amp * self.noise_f64(x * freq + shift);
            norm += amp;
            amp *= 0.5;
            freq *= 2.03;
        }
        if norm > 1e-6 {
            (sum / norm).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }
}

/// 互斥手势槽 80ms 平滑 Cross-Fade 过渡器（附带过渡峰值的微挤压拉伸因子 1.04x 与腕部扭转脉冲）。
#[derive(Debug, Clone)]
pub struct GestureCrossfader {
    current: f32,
    from: f32,
    target: f32,
    elapsed: f32,
    duration_sec: f32,
    active: bool,
}

impl Default for GestureCrossfader {
    fn default() -> Self {
        Self::new(0.0, 0.08)
    }
}

impl GestureCrossfader {
    /// 默认 80ms (`0.08s`) 商业级手势切换 Cross-Fade。
    pub fn new(initial_slot: f32, duration_sec: f32) -> Self {
        let slot = if initial_slot.is_finite() {
            initial_slot.clamp(0.0, 5.0)
        } else {
            0.0
        };
        let dur = if duration_sec.is_finite() {
            duration_sec.clamp(0.01, 1.0)
        } else {
            0.08
        };
        Self {
            current: slot,
            from: slot,
            target: slot,
            elapsed: 0.0,
            duration_sec: dur,
            active: false,
        }
    }

    pub fn set_target_slot(&mut self, slot: f32) {
        if !slot.is_finite() {
            return;
        }
        let s = slot.clamp(0.0, 5.0);
        if (s - self.target).abs() > 1e-3 {
            self.from = self.current;
            self.target = s;
            self.elapsed = 0.0;
            self.active = true;
        }
    }

    /// 推进 `dt` 秒，返回 `(当前平滑手势值, 瞬时挤压拉伸倍率 [1.0..=1.04], 腕部微扭转脉冲 deg)`。
    pub fn update(&mut self, dt: f32) -> (f32, f32, f32) {
        if !self.active || !dt.is_finite() || dt <= 0.0 {
            return (self.current, 1.0, 0.0);
        }
        self.elapsed += dt.clamp(0.0, 0.25);
        let t = (self.elapsed / self.duration_sec).clamp(0.0, 1.0);
        let smooth = t * t * (3.0 - 2.0 * t);
        self.current = self.from + (self.target - self.from) * smooth;

        // 过渡中点 t=0.5 处达到峰值 1.04x 轻弹性挤压拉伸与 ±4.5° 腕部微扭转
        let bell = (PI * t).sin().max(0.0);
        let squash_scale = 1.0 + 0.04 * bell;
        let dir = (self.target - self.from).signum();
        let wrist_twist_deg = dir * 4.5 * bell;

        if t >= 1.0 {
            self.current = self.target;
            self.active = false;
            return (self.current, 1.0, 0.0);
        }
        (self.current, squash_scale, wrist_twist_deg)
    }

    pub fn current_value(&self) -> f32 {
        self.current
    }

    pub fn is_transitioning(&self) -> bool {
        self.active
    }
}

#[cfg(test)]
mod nan_guard_tests {
    use super::*;

    #[test]
    fn second_order_dynamics_and_crossfader_resist_nan_inputs() {
        let mut sod = SecondOrderDynamics::new(f32::NAN, f32::NAN, f32::INFINITY, f32::NAN);
        assert!(sod.value().is_finite());
        assert!(sod.velocity().is_finite());
        assert!(sod.update(f32::NAN, 10.0, None).is_finite());
        assert!(sod.update(1.0 / 60.0, f32::NAN, Some(f32::NAN)).is_finite());
        let stepped = sod.update(1.0 / 60.0, 5.0, None);
        assert!(stepped.is_finite());

        let mut cf = GestureCrossfader::new(f32::NAN, f32::NAN);
        assert!(cf.current_value().is_finite());
        cf.set_target_slot(f32::NAN);
        assert!(!cf.is_transitioning());
        cf.set_target_slot(2.0);
        let (v_nan, sq_nan, tw_nan) = cf.update(f32::NAN);
        assert!(v_nan.is_finite() && sq_nan.is_finite() && tw_nan.is_finite());
        assert!(cf.is_transitioning(), "NaN dt must not poison or abort transition");
        let (v_ok, sq_ok, tw_ok) = cf.update(0.04);
        assert!(v_ok.is_finite() && sq_ok.is_finite() && tw_ok.is_finite());
        assert!(v_ok > 0.5 && v_ok < 1.5);
    }
}

#[cfg(test)]
mod noise_f64_tests {
    use super::*;

    #[test]
    fn fbm3_f64_matches_f32_version_in_f32_range() {
        let n = SimplexNoise1D::new(0x1234_5678);
        let mut x = 0.0f32;
        while x < 300.0 {
            let a = n.fbm3(x);
            let b = n.fbm3_f64(x as f64);
            assert!((a - b).abs() < 1e-4, "x={x}: f32={a} f64={b}");
            x += 0.371;
        }
    }

    #[test]
    fn fbm3_f64_keeps_moving_where_f32_freezes() {
        let n = SimplexNoise1D::default();
        // 60Hz 下第 14 天左右的相位（0.31 频率），每帧前进 0.31/60
        let x = 1_209_600.0f64 * 0.31;
        let step = 0.31 / 60.0;
        // f32：相位约 37.5 万，一帧的增量小于 ulp，输入根本没变
        assert_eq!((x as f32) + step as f32, x as f32);
        // f64：60 帧里输出持续变化
        let vals: Vec<f32> = (0..60).map(|i| n.fbm3_f64(x + step * i as f64)).collect();
        let distinct = vals.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(distinct >= 55, "f64 输入下噪声应逐帧变化，实际变化 {distinct}/59 帧");
    }
}