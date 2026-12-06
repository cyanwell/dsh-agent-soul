//! AgentSoulNative v2.2 临界阻尼弹簧动效引擎 (`SpringPool`)。
//!
//! 特性：
//! - 二阶阻尼弹簧亚步积分（Semi-Implicit Euler with sub-stepping），`dt` 强制钳制在 `[0.0, 0.05]` 秒，
//!   防止窗口切后台或单帧卡顿时数值爆炸；
//! - 严守 **0% CPU 空闲休眠铁律**：仅当任意活跃弹簧满足 `|x - target| > 0.002 || |v| > 0.01` 时
//!   才向 `egui::Context` 请求重绘；所有弹簧落稳后自动 snap 并停帧。
//! - 提供 `SNAPPY` / `SMOOTH` / `GENTLE` / `BOUNCY` 四档物理预设，供工作台抽屉、侧栏、弹层与徽章直接调用。

use std::collections::HashMap;

/// 弹簧静止收敛阈值（位移）
pub const SPRING_EPSILON_POS: f32 = 0.002;
/// 弹簧静止收敛阈值（速度）
pub const SPRING_EPSILON_VEL: f32 = 0.01;
/// 单帧最大允许积分步长（防止切后台唤醒后数值爆炸）
pub const SPRING_MAX_FRAME_DT: f32 = 0.05;
/// 亚步积分步长上限（保证高刚度弹簧绝对数值稳定）
const SPRING_SUBSTEP_DT: f32 = 0.008;

/// 二阶弹簧物理参数配置（刚度 `stiffness` 与阻尼比 `damping_ratio`，1.0 = 严格临界阻尼无过冲）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping_ratio: f32,
}

#[allow(dead_code)]
impl SpringConfig {
    /// 干脆利落（按钮反馈、胶囊切换、键帽微弹）— 严格临界阻尼
    pub const SNAPPY: Self = Self {
        stiffness: 320.0,
        damping_ratio: 1.0,
    };

    /// 丝滑从容（侧栏展开、抽屉过渡、面板显现）— 严格临界阻尼
    pub const SMOOTH: Self = Self {
        stiffness: 180.0,
        damping_ratio: 1.0,
    };

    /// 舒缓轻柔（背景氛围、大尺寸淡入移位）— 严格临界阻尼
    pub const GENTLE: Self = Self {
        stiffness: 110.0,
        damping_ratio: 1.0,
    };

    /// 轻微回弹（提示徽章、浮窗轻盈入场）— 欠阻尼微回弹
    pub const BOUNCY: Self = Self {
        stiffness: 260.0,
        damping_ratio: 0.78,
    };

    #[inline]
    pub fn damping_coeff(self) -> f32 {
        let k = self.stiffness.max(1.0);
        let z = self.damping_ratio.clamp(0.1, 4.0);
        2.0 * z * k.sqrt()
    }
}

impl Default for SpringConfig {
    fn default() -> Self {
        Self::SMOOTH
    }
}

/// 单个命名 `f32` 弹簧的实时物理状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringState {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub config: SpringConfig,
    pub settled: bool,
}

impl SpringState {
    pub fn new(initial: f32, target: f32, config: SpringConfig) -> Self {
        let init = sanitize_f32(initial, 0.0);
        let tgt = sanitize_f32(target, init);
        let settled = (init - tgt).abs() <= SPRING_EPSILON_POS;
        Self {
            value: if settled { tgt } else { init },
            velocity: 0.0,
            target: tgt,
            config,
            settled,
        }
    }

    /// 仅当位移或速度超过静止阈值时返回 `true`。
    #[inline]
    pub fn is_active(&self) -> bool {
        if self.settled {
            return false;
        }
        (self.value - self.target).abs() > SPRING_EPSILON_POS
            || self.velocity.abs() > SPRING_EPSILON_VEL
    }

    /// 设定新目标值；若目标偏离当前位置超出阈值则自动唤醒弹簧。
    pub fn set_target(&mut self, target: f32) {
        let tgt = sanitize_f32(target, self.target);
        self.target = tgt;
        if (self.value - self.target).abs() > SPRING_EPSILON_POS
            || self.velocity.abs() > SPRING_EPSILON_VEL
        {
            self.settled = false;
        } else {
            self.value = self.target;
            self.velocity = 0.0;
            self.settled = true;
        }
    }

    /// 瞬移锁定到指定值并立即进入休眠。
    pub fn snap(&mut self, value: f32) {
        let v = sanitize_f32(value, 0.0);
        self.value = v;
        self.target = v;
        self.velocity = 0.0;
        self.settled = true;
    }

    /// 以钳制步长推进一帧弹簧物理，返回步进后是否仍处于活跃状态。
    pub fn step(&mut self, raw_dt: f32) -> bool {
        if self.settled {
            return false;
        }
        let dt = sanitize_f32(raw_dt, 0.0).clamp(0.0, SPRING_MAX_FRAME_DT);
        if dt <= 0.0 {
            return self.is_active();
        }

        let k = self.config.stiffness.clamp(1.0, 2000.0);
        let c = self.config.damping_coeff();

        let steps = ((dt / SPRING_SUBSTEP_DT).ceil() as usize).clamp(1, 16);
        let h = dt / steps as f32;

        for _ in 0..steps {
            let disp = self.target - self.value;
            let accel = k * disp - c * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }

        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.value = self.target;
            self.velocity = 0.0;
            self.settled = true;
            return false;
        }

        if (self.value - self.target).abs() <= SPRING_EPSILON_POS
            && self.velocity.abs() <= SPRING_EPSILON_VEL
        {
            self.value = self.target;
            self.velocity = 0.0;
            self.settled = true;
            false
        } else {
            true
        }
    }
}

/// 统一管理全局或面板级命名 `f32` 弹簧的动效池。
#[derive(Debug, Default, Clone)]
pub struct SpringPool {
    springs: HashMap<String, SpringState>,
}

#[allow(dead_code)]
impl SpringPool {
    pub fn new() -> Self {
        Self {
            springs: HashMap::new(),
        }
    }

    /// 更新或创建命名弹簧的目标值（默认使用 `SpringConfig::SMOOTH`，新建时从 `target` 起步以免首帧闪烁）。
    pub fn set_target(&mut self, key: impl Into<String>, target: f32) {
        let key_s = key.into();
        if let Some(st) = self.springs.get_mut(&key_s) {
            st.set_target(target);
        } else {
            self.springs
                .insert(key_s, SpringState::new(target, target, SpringConfig::SMOOTH));
        }
    }

    /// 更新或创建带自定义初值与物理参数的命名弹簧。
    pub fn set_target_with(
        &mut self,
        key: impl Into<String>,
        target: f32,
        initial: f32,
        config: SpringConfig,
    ) {
        let key_s = key.into();
        if let Some(st) = self.springs.get_mut(&key_s) {
            st.config = config;
            st.set_target(target);
        } else {
            self.springs
                .insert(key_s, SpringState::new(initial, target, config));
        }
    }

    /// 一站式便捷接口：设置目标值并返回当前弹簧实时值（适合在 UI 渲染循环内直接调用）。
    pub fn animate(
        &mut self,
        key: &str,
        target: f32,
        initial: f32,
        config: SpringConfig,
    ) -> f32 {
        if let Some(st) = self.springs.get_mut(key) {
            st.config = config;
            st.set_target(target);
            st.value
        } else {
            let st = SpringState::new(initial, target, config);
            let val = st.value;
            self.springs.insert(key.to_string(), st);
            val
        }
    }

    /// 瞬时锁定弹簧值（无过渡动画，立即休眠）。
    pub fn snap(&mut self, key: impl Into<String>, value: f32) {
        let key_s = key.into();
        if let Some(st) = self.springs.get_mut(&key_s) {
            st.snap(value);
        } else {
            self.springs
                .insert(key_s, SpringState::new(value, value, SpringConfig::SMOOTH));
        }
    }

    /// 读取当前弹簧值。
    pub fn get(&self, key: &str) -> Option<f32> {
        self.springs.get(key).map(|s| s.value)
    }

    /// 读取当前弹簧值，不存在时返回 `default`。
    pub fn get_or(&self, key: &str, default: f32) -> f32 {
        self.springs.get(key).map(|s| s.value).unwrap_or(default)
    }

    /// 读取完整状态快照。
    pub fn state(&self, key: &str) -> Option<SpringState> {
        self.springs.get(key).copied()
    }

    /// 当前是否仍有至少一个未收敛的活跃弹簧。
    pub fn is_active(&self) -> bool {
        self.springs.values().any(SpringState::is_active)
    }

    /// 当前未收敛的活跃弹簧数量。
    pub fn active_count(&self) -> usize {
        self.springs.values().filter(|s| s.is_active()).count()
    }

    /// 推进全部弹簧一帧，返回是否仍需要下一帧重绘。
    pub fn tick(&mut self, raw_dt: f32) -> bool {
        let dt = sanitize_f32(raw_dt, 0.0).clamp(0.0, SPRING_MAX_FRAME_DT);
        let mut any_active = false;
        for st in self.springs.values_mut() {
            if st.step(dt) {
                any_active = true;
            }
        }
        any_active
    }

    /// 推进弹簧并在且仅在仍有活跃弹簧时请求 `egui::Context` 重绘（静止时 0% CPU 休眠）。
    pub fn tick_and_request_repaint(&mut self, ctx: &egui::Context, raw_dt: f32) -> bool {
        let active = self.tick(raw_dt);
        if active {
            ctx.request_repaint();
        }
        active
    }

    pub fn remove(&mut self, key: &str) {
        self.springs.remove(key);
    }

    pub fn clear(&mut self) {
        self.springs.clear();
    }

    pub fn len(&self) -> usize {
        self.springs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.springs.is_empty()
    }
}

#[inline]
fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_critically_damped_converges_without_overshoot_and_sleeps() {
        let mut pool = SpringPool::new();
        pool.set_target_with("drawer_w", 280.0, 0.0, SpringConfig::SNAPPY);
        assert!(pool.is_active());
        assert_eq!(pool.active_count(), 1);

        let mut max_val = 0.0_f32;
        let mut settled_at = None;
        for frame in 0..240 {
            let active = pool.tick(1.0 / 60.0);
            let v = pool.get("drawer_w").unwrap();
            assert!(v.is_finite());
            max_val = max_val.max(v);
            if !active {
                settled_at = Some(frame);
                break;
            }
        }

        assert!(
            settled_at.is_some(),
            "critically damped spring must converge within 4 seconds"
        );
        assert!(
            max_val <= 280.5,
            "critically damped spring should not meaningfully overshoot target: max_val={max_val}"
        );
        assert_eq!(pool.get("drawer_w"), Some(280.0));
        assert!(!pool.is_active(), "settled spring must go idle (0% CPU)");
        assert_eq!(pool.active_count(), 0);
        // 再次 tick 仍然返回 false，绝不无故唤醒
        assert!(!pool.tick(1.0 / 60.0));
    }

    #[test]
    fn spring_clamps_huge_dt_after_background_resume() {
        let mut pool = SpringPool::new();
        pool.set_target_with("panel_alpha", 1.0, 0.0, SpringConfig::SNAPPY);
        // 模拟切后台 30 秒后唤醒，或传入 NaN/负值
        let _ = pool.tick(30.0);
        let v1 = pool.get("panel_alpha").unwrap();
        assert!(v1.is_finite() && (0.0..=1.1).contains(&v1), "v1={v1}");

        let _ = pool.tick(f32::NAN);
        let _ = pool.tick(-5.0);
        let v2 = pool.get("panel_alpha").unwrap();
        assert!(v2.is_finite(), "NaN/negative dt must not poison spring");
    }

    #[test]
    fn spring_zero_wakeup_when_already_at_target_or_snapped() {
        let mut pool = SpringPool::new();
        pool.set_target("idle_key", 1.0);
        assert!(!pool.is_active());
        assert!(!pool.tick(0.016));

        pool.set_target_with("snap_key", 100.0, 0.0, SpringConfig::SMOOTH);
        assert!(pool.is_active());
        pool.snap("snap_key", 100.0);
        assert!(!pool.is_active());
        assert!(!pool.tick(0.016));
    }
}
