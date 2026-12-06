//! Cubism 语义多段链式摆锤定长子步物理求解器 (`PhysicsSolver`)。
//!
//! 特性：
//! - 固定子步 `1 / 120s` + PBD 风格定长球面约束投影，确保任意帧率下绝对稳定、无拉伸爆炸、无 NaN；
//! - 支持多输入归一化（`X` / `Y` / `Angle` + `reflect`）、可调环境风力、每组重力与阻尼；
//! - `stabilize()` 一键稳态收敛，加载/切表情后零炸毛；
//! - 输出 `debug_chains()` 画布空间摆锤关节坐标，供 OpenGL 调试层实时渲染。

use std::collections::HashMap;

use crate::eval::PhysicsChainDebug;
use crate::ir::*;

#[derive(Debug, Clone)]
struct ParticleState {
    pos: Point2,
    vel: Point2,
}

#[derive(Debug, Clone)]
struct GroupState {
    group_id: String,
    particles: Vec<ParticleState>,
    prev_anchor: Point2,
    prev_in_x: f32,
    prev_in_y: f32,
    y_bounce_pos: f32,
    y_bounce_vel: f32,
    initialized: bool,
}

#[derive(Debug, Clone)]
pub struct PhysicsSolver {
    groups: Vec<GroupState>,
    /// 外部叠加风力（如微风吹拂，默认 `[0.0, 0.0]`）
    pub global_wind: [f32; 2],
    /// 内部固定积分步长（秒）
    pub fixed_dt: f32,
    /// 累积时间余量
    accumulator: f32,
    /// 运行总时间（用于微风柔和脉动）
    elapsed: f32,
}

impl Default for PhysicsSolver {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            global_wind: [0.0, 0.0],
            fixed_dt: 1.0 / 120.0,
            accumulator: 0.0,
            elapsed: 0.0,
        }
    }
}

impl PhysicsSolver {
    pub fn from_document(doc: &SoulRigDocument) -> Self {
        let mut solver = Self::default();
        solver.rebuild_from_document(doc);
        solver
    }

    pub fn rebuild_from_document(&mut self, doc: &SoulRigDocument) {
        self.groups.clear();
        for g in &doc.physics_groups {
            let grav = normalize_or_down(g.gravity);
            let mut particles = Vec::with_capacity(g.particles.len().max(1));
            let mut cursor = g.anchor_canvas;
            if g.particles.is_empty() {
                particles.push(ParticleState {
                    pos: cursor,
                    vel: [0.0, 0.0],
                });
            } else {
                for (i, p) in g.particles.iter().enumerate() {
                    if i > 0 {
                        let r = p.radius.max(2.0);
                        cursor = [cursor[0] + grav[0] * r, cursor[1] + grav[1] * r];
                    }
                    particles.push(ParticleState {
                        pos: cursor,
                        vel: [0.0, 0.0],
                    });
                }
            }
            self.groups.push(GroupState {
                group_id: g.id.clone(),
                particles,
                prev_anchor: g.anchor_canvas,
                prev_in_x: 0.0,
                prev_in_y: 0.0,
                y_bounce_pos: 0.0,
                y_bounce_vel: 0.0,
                initialized: true,
            });
        }
        self.accumulator = 0.0;
    }

    pub fn set_wind(&mut self, wx: f32, wy: f32) {
        self.global_wind = [wx, wy];
    }

    /// 瞬时静态稳态化：清零速度、沿重力方向静态对齐并执行少量收敛步，消除启动抖动。
    pub fn stabilize(&mut self, doc: &SoulRigDocument, params: &mut HashMap<String, f32>) {
        if self.groups.len() != doc.physics_groups.len() {
            self.rebuild_from_document(doc);
        }
        for (gi, g) in doc.physics_groups.iter().enumerate() {
            let (in_x, in_y, in_angle) = evaluate_group_inputs(doc, g, params);
            let anchor = [
                g.anchor_canvas[0] + in_x * 26.0,
                g.anchor_canvas[1] + in_y * 18.0,
            ];
            let grav = normalize_or_down(g.gravity);
            let rest_dir = rotate_vec(grav, -in_angle * 0.45);

            let state = &mut self.groups[gi];
            state.prev_anchor = anchor;
            state.prev_in_x = in_x;
            state.prev_in_y = in_y;
            state.y_bounce_pos = 0.0;
            state.y_bounce_vel = 0.0;
            let mut cursor = anchor;
            for (pi, p) in g.particles.iter().enumerate() {
                if pi > 0 {
                    let r = p.radius.max(2.0);
                    cursor = [cursor[0] + rest_dir[0] * r, cursor[1] + rest_dir[1] * r];
                }
                if pi < state.particles.len() {
                    state.particles[pi].pos = cursor;
                    state.particles[pi].vel = [0.0, 0.0];
                }
            }
            state.initialized = true;
        }
        self.accumulator = 0.0;
        // 执行短暂收敛写入初始物理输出参数
        for _ in 0..12 {
            self.substep(doc, params, self.fixed_dt);
        }
        // 清零微小残余速度与弹跳态
        for st in &mut self.groups {
            for p in &mut st.particles {
                p.vel = [0.0, 0.0];
            }
            st.y_bounce_pos = 0.0;
            st.y_bounce_vel = 0.0;
        }
    }

    /// 推进物理模拟 `dt` 秒，并把摆锤结果写回 `params`。
    pub fn step(&mut self, doc: &SoulRigDocument, params: &mut HashMap<String, f32>, dt: f32) {
        if doc.physics_groups.is_empty() {
            return;
        }
        if self.groups.len() != doc.physics_groups.len() {
            self.rebuild_from_document(doc);
        }
        if !dt.is_finite() || dt <= 1e-6 {
            return;
        }
        let clamped_dt = dt.clamp(0.0, 0.25);

        let step_dt = if self.fixed_dt.is_finite() {
            self.fixed_dt.clamp(1.0 / 240.0, 1.0 / 30.0)
        } else {
            1.0 / 60.0
        };
        if !self.accumulator.is_finite() {
            self.accumulator = 0.0;
        }
        self.accumulator += clamped_dt;
        let max_substeps = 16usize;
        let mut count = 0usize;

        while self.accumulator >= step_dt && count < max_substeps {
            self.substep(doc, params, step_dt);
            self.accumulator -= step_dt;
            self.elapsed += step_dt;
            count += 1;
        }
        if count == 0 {
            // 小于一个固定步长时仍推进一小步保证高刷流畅度
            let small = self.accumulator;
            self.accumulator = 0.0;
            self.substep(doc, params, small);
            self.elapsed += small;
        }
    }

    fn substep(&mut self, doc: &SoulRigDocument, params: &mut HashMap<String, f32>, dt: f32) {
        let mut pending_outputs: HashMap<String, (f32, f32)> = HashMap::new();

        for (gi, g) in doc.physics_groups.iter().enumerate() {
            if g.particles.len() < 2 {
                continue;
            }
            let (in_x, in_y, in_angle) = evaluate_group_inputs(doc, g, params);
            let state = &mut self.groups[gi];
            if state.particles.len() != g.particles.len() {
                continue;
            }

            // 锚点随输入参数移动，从而驱动下方摆锤链产生真实惯性拖尾
            let target_anchor = [
                g.anchor_canvas[0] + in_x * 26.0,
                g.anchor_canvas[1] + in_y * 18.0,
            ];
            let anchor_blend = (1.0 - (-30.0 * dt).exp()).clamp(0.0, 1.0);
            let new_anchor = [
                state.particles[0].pos[0] + (target_anchor[0] - state.particles[0].pos[0]) * anchor_blend,
                state.particles[0].pos[1] + (target_anchor[1] - state.particles[0].pos[1]) * anchor_blend,
            ];
            state.particles[0].vel = [
                (new_anchor[0] - state.prev_anchor[0]) / dt.max(1e-5),
                (new_anchor[1] - state.prev_anchor[1]) / dt.max(1e-5),
            ];
            state.particles[0].pos = new_anchor;
            state.prev_anchor = new_anchor;

            // Y 轴独立弹跳谐振分量（由垂直输入变化率 + 水平甩动耦合激发，带软阻尼防爆）
            let in_vx = ((in_x - state.prev_in_x) / dt.max(1e-5)).clamp(-40.0, 40.0);
            let in_vy = ((in_y - state.prev_in_y) / dt.max(1e-5)).clamp(-40.0, 40.0);
            state.prev_in_x = in_x;
            state.prev_in_y = in_y;
            if g.y_bounce_stiffness > 1e-3 {
                let k = g.y_bounce_stiffness.clamp(5.0, 600.0);
                let c = g.y_bounce_damping.clamp(1.0, 60.0);
                // 垂直运动惯性反冲 + 水平急甩时的轻微垂向浮颤
                let drive = (-in_vy * 0.16 + in_vx.abs() * 0.035).clamp(-12.0, 12.0);
                let acc_y = -k * state.y_bounce_pos - c * state.y_bounce_vel + drive * k.sqrt();
                state.y_bounce_vel = (state.y_bounce_vel + acc_y * dt).clamp(-24.0, 24.0);
                state.y_bounce_pos = (state.y_bounce_pos + state.y_bounce_vel * dt).clamp(-1.5, 1.5);
                if !state.y_bounce_pos.is_finite() || !state.y_bounce_vel.is_finite() {
                    state.y_bounce_pos = 0.0;
                    state.y_bounce_vel = 0.0;
                }
            }

            // 重力方向叠加头歪旋转与柔和风力
            let base_grav = normalize_or_down(g.gravity);
            let grav_mag = (g.gravity[0].hypot(g.gravity[1])).max(0.15) * 920.0;
            let eff_grav_dir = rotate_vec(base_grav, -in_angle * 0.55);
            let max_ang = if g.max_angle_rad.is_finite() && g.max_angle_rad > 0.1 {
                g.max_angle_rad.clamp(0.25, 2.8)
            } else {
                1.15
            };

            // 自然微风（组风 + 全局风）
            let wind_x = (g.wind[0] + self.global_wind[0]) * 420.0;
            let wind_y = (g.wind[1] + self.global_wind[1]) * 420.0;

            let mut prev_seg_dir = eff_grav_dir;
            for i in 1..g.particles.len() {
                let spec = &g.particles[i];
                let radius = spec.radius.max(2.0);
                let mobility = spec.mobility.clamp(0.05, 3.0);
                let delay = spec.delay.clamp(0.25, 3.0);
                let accel = spec.acceleration.clamp(0.2, 4.0);

                let parent_pos = state.particles[i - 1].pos;
                let prev_pos = state.particles[i].pos;
                let mut vel = state.particles[i].vel;

                // 重力 + 风力加速度（mobility 作用于柔韧响应灵敏度，绝不放大已有速度以保证李雅普诺夫能量严格耗散）
                let resp = (accel * mobility.sqrt()) / delay;
                let ax = (eff_grav_dir[0] * grav_mag + wind_x) * resp;
                let ay = (eff_grav_dir[1] * grav_mag + wind_y) * resp;

                vel[0] += ax * dt;
                vel[1] += ay * dt;

                // 指数空气阻尼 + 软饱和防爆速度阻尼（高速急甩时平滑耗散动能）
                let damp_factor = (-g.damping.max(0.5) * dt / delay.sqrt()).exp();
                vel[0] *= damp_factor;
                vel[1] *= damp_factor;
                vel = soft_cap_vel(vel, 1500.0);

                // 自由预测位置（严格按 dt 积分，零自激能量增益）
                let pred = [prev_pos[0] + vel[0] * dt, prev_pos[1] + vel[1] * dt];

                // 定长球面约束投影（PBD）
                let dx = pred[0] - parent_pos[0];
                let dy = pred[1] - parent_pos[1];
                let dist = dx.hypot(dy);
                let mut dir = if dist > 1e-5 {
                    [dx / dist, dy / dist]
                } else {
                    prev_seg_dir
                };

                // 单节最大偏转角限位（相对参考垂向 / 上一节方向，防止高速摆动翻折穿透）
                let ref_dir = if i == 1 { eff_grav_dir } else { prev_seg_dir };
                let cross = ref_dir[0] * dir[1] - ref_dir[1] * dir[0];
                let dot = ref_dir[0] * dir[0] + ref_dir[1] * dir[1];
                let seg_ang = cross.atan2(dot);
                let mut hit_angle_limit = false;
                if seg_ang.abs() > max_ang {
                    dir = rotate_vec(ref_dir, seg_ang.clamp(-max_ang, max_ang));
                    hit_angle_limit = true;
                }
                prev_seg_dir = dir;

                let constrained = [
                    parent_pos[0] + dir[0] * radius,
                    parent_pos[1] + dir[1] * radius,
                ];

                // 从约束后真实切向位移反推速度，触及角限位时额外柔和阻尼防弹爆
                let limit_damp = if hit_angle_limit { 0.65 } else { 1.0 };
                let new_vel = soft_cap_vel(
                    [
                        ((constrained[0] - prev_pos[0]) / dt) * limit_damp,
                        ((constrained[1] - prev_pos[1]) / dt) * limit_damp,
                    ],
                    1600.0,
                );

                state.particles[i].pos = constrained;
                state.particles[i].vel = new_vel;
            }

            // 收集本组全部输出
            for out in &g.outputs {
                let vi = out.vertex_index.clamp(1, state.particles.len() - 1);
                let p_parent = state.particles[vi - 1].pos;
                let p_curr = state.particles[vi].pos;
                let seg = [p_curr[0] - p_parent[0], p_curr[1] - p_parent[1]];
                let seg_len = seg[0].hypot(seg[1]).max(1e-5);
                let seg_dir = [seg[0] / seg_len, seg[1] / seg_len];

                let raw_val = match out.output_type {
                    PhysicsOutputType::Angle => {
                        // 相对基础重力方向的有符号偏转角（弧度）
                        let cross = base_grav[0] * seg_dir[1] - base_grav[1] * seg_dir[0];
                        let dot = base_grav[0] * seg_dir[0] + base_grav[1] * seg_dir[1];
                        cross.atan2(dot)
                    }
                    PhysicsOutputType::X => seg_dir[0] - base_grav[0],
                    PhysicsOutputType::Y => {
                        (seg_dir[1] - base_grav[1]) + state.y_bounce_pos * 0.45
                    }
                };
                let sign = if out.reflect { -1.0 } else { 1.0 };
                let scaled = raw_val * out.scale * sign;
                let entry = pending_outputs
                    .entry(out.param_id.clone())
                    .or_insert((0.0, 0.0));
                entry.0 += scaled * out.weight;
                entry.1 += out.weight;
            }
        }

        // 写回输出参数（严格 clamp 到 ParameterDef 区间）
        for (pid, (weighted_sum, total_w)) in pending_outputs {
            if total_w <= 1e-6 {
                continue;
            }
            let val = weighted_sum / total_w;
            let clamped = doc
                .parameter_def(&pid)
                .map(|p| p.clamp(val))
                .unwrap_or(val.clamp(-1.0, 1.0));
            params.insert(pid, clamped);
        }
    }

    /// 导出全部物理摆锤链在画布空间的当前关节坐标（供调试叠加与单元测试）。
    pub fn debug_chains(&self, doc: &SoulRigDocument) -> Vec<PhysicsChainDebug> {
        self.groups
            .iter()
            .enumerate()
            .map(|(i, st)| {
                let name = doc
                    .physics_groups
                    .get(i)
                    .map(|g| g.name.clone())
                    .unwrap_or_else(|| st.group_id.clone());
                PhysicsChainDebug {
                    group_id: st.group_id.clone(),
                    group_name: name,
                    points: st.particles.iter().map(|p| p.pos).collect(),
                }
            })
            .collect()
    }
}

fn evaluate_group_inputs(
    doc: &SoulRigDocument,
    g: &PhysicsGroup,
    params: &HashMap<String, f32>,
) -> (f32, f32, f32) {
    let mut sum_x = 0.0f32;
    let mut sum_y = 0.0f32;
    let mut sum_angle = 0.0f32;

    for inp in &g.inputs {
        let pdef = doc.parameter_def(&inp.param_id);
        let raw = params
            .get(&inp.param_id)
            .copied()
            .filter(|v| v.is_finite())
            .or_else(|| pdef.map(|p| p.default).filter(|v| v.is_finite()))
            .unwrap_or(0.0);
        if !inp.weight.is_finite() {
            continue;
        }
        let norm = if let Some(p) = pdef {
            let half = ((p.max - p.min) * 0.5).max(1e-4);
            let n = (raw - p.default) / half;
            if n.is_finite() {
                n.clamp(-1.5, 1.5)
            } else {
                0.0
            }
        } else {
            raw.clamp(-1.5, 1.5)
        };
        let signed = if inp.reflect { -norm } else { norm };
        match inp.input_type {
            PhysicsInputType::X => sum_x += signed * inp.weight,
            PhysicsInputType::Y => sum_y += signed * inp.weight,
            PhysicsInputType::Angle => sum_angle += signed * inp.weight * 0.52, // ~30 deg
        }
    }
    (sum_x, sum_y, sum_angle)
}

#[inline]
fn normalize_or_down(v: [f32; 2]) -> [f32; 2] {
    let len = v[0].hypot(v[1]);
    if len > 1e-5 {
        [v[0] / len, v[1] / len]
    } else {
        [0.0, 1.0]
    }
}

#[inline]
fn rotate_vec(v: [f32; 2], rad: f32) -> [f32; 2] {
    let (s, c) = rad.sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

#[inline]
fn soft_cap_vel(v: [f32; 2], max_speed: f32) -> [f32; 2] {
    let sp = v[0].hypot(v[1]);
    if sp <= max_speed * 0.5 || !sp.is_finite() {
        if sp.is_finite() {
            v
        } else {
            [0.0, 0.0]
        }
    } else {
        let capped = max_speed * (sp / max_speed).tanh();
        let scale = capped / sp;
        [v[0] * scale, v[1] * scale]
    }
}

#[cfg(test)]
mod nan_guard_tests {
    use super::*;
    use crate::ir::{CanvasMeta, ParameterDef, PhysicsInput, PhysicsOutput, PhysicsParticle};
    use std::collections::BTreeMap;

    #[test]
    fn physics_solver_ignores_nan_dt_and_nan_inputs_without_poisoning_accumulator() {
        let doc = SoulRigDocument {
            schema_version: crate::ir::SOULRIG_SCHEMA_VERSION.into(),
            id: "phys_nan_test".into(),
            name: "PhysNanTest".into(),
            created_at: String::new(),
            updated_at: String::new(),
            canvas: CanvasMeta::new(512, 512),
            textures: Vec::new(),
            parameters: vec![
                ParameterDef::new(crate::ir::PARAM_ANGLE_X, "AngleX", -40.0, 0.0, 40.0, "head"),
                ParameterDef::new(crate::ir::PARAM_HAIR_FRONT, "HairFront", -1.5, 0.0, 1.5, "physics"),
            ],
            deformers: Vec::new(),
            meshes: Vec::new(),
            render_groups: Vec::new(),
            physics_groups: vec![PhysicsGroup {
                id: "hair_front".into(),
                name: "HairFront".into(),
                anchor_canvas: [256.0, 120.0],
                gravity: [0.0, 1.0],
                wind: [0.0, 0.0],
                damping: 5.5,
                inputs: vec![PhysicsInput {
                    param_id: crate::ir::PARAM_ANGLE_X.into(),
                    input_type: PhysicsInputType::X,
                    weight: 1.0,
                    reflect: false,
                }],
                outputs: vec![PhysicsOutput {
                    param_id: crate::ir::PARAM_HAIR_FRONT.into(),
                    vertex_index: 1,
                    scale: 1.5,
                    weight: 1.0,
                    output_type: PhysicsOutputType::Angle,
                    reflect: false,
                }],
                particles: vec![
                    PhysicsParticle {
                        mobility: 0.0,
                        delay: 1.0,
                        acceleration: 1.0,
                        radius: 0.0,
                    },
                    PhysicsParticle {
                        mobility: 1.0,
                        delay: 0.9,
                        acceleration: 1.5,
                        radius: 40.0,
                    },
                ],
                max_angle_rad: 1.1,
                y_bounce_stiffness: 80.0,
                y_bounce_damping: 8.0,
            }],
            ik_chains: Vec::new(),
            expressions: Vec::new(),
            behavior: Default::default(),
            layers: Vec::new(),
            metadata: BTreeMap::new(),
        };

        let mut solver = PhysicsSolver::from_document(&doc);
        let mut params = doc.default_param_map();
        params.insert(crate::ir::PARAM_ANGLE_X.into(), f32::NAN);

        // 传入 NaN / Inf / 负 dt 不得毒化 accumulator 或写出 NaN 参数
        solver.step(&doc, &mut params, f32::NAN);
        solver.step(&doc, &mut params, f32::INFINITY);
        solver.step(&doc, &mut params, -0.1);
        assert!(solver.accumulator.is_finite());
        assert_eq!(solver.accumulator, 0.0);

        // 紧接着切换正常输入并步进，必须恢复真实摆动且全量参数有限
        params.insert(crate::ir::PARAM_ANGLE_X.into(), 30.0);
        for _ in 0..10 {
            solver.step(&doc, &mut params, 1.0 / 60.0);
        }
        assert!(solver.accumulator.is_finite());
        assert!(solver.elapsed > 0.0 && solver.elapsed.is_finite());
        let out = params[crate::ir::PARAM_HAIR_FRONT];
        assert!(out.is_finite(), "expected finite hair output, got {out}");
        assert!(out.abs() > 1e-4, "solver must keep advancing after NaN dt, got {out}");
    }
}
