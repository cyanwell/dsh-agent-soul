//! SoulRig 零递归拓扑求值引擎 (`RigRuntime`)。
//!
//! 职责：
//! - 对 `DeformerNode`（`Warp` / `Rotation`）与 `ArtMesh` 采样 `KeyGrid` 并叠加 `BlendBinding(BlendLimit)`；
//! - 零递归迭代沿父子链求值：`Warp` 采用双线性插值 + 越界仿射平滑外推，`Rotation` 采用切向刚性旋转；
//! - 合成 `RenderGroup` 不透明度/调色、`opacity_grid`、`draw_order_grid` 并按 `draw_order` 稳定排序。

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Mutex;

use crate::ik::IkChainDef;
use crate::ir::*;
use crate::skinning::{compute_bone_world_transforms, deform_mesh_dcs};

#[derive(Debug, Clone)]
pub struct PhysicsChainDebug {
    pub group_id: String,
    pub group_name: String,
    pub points: Vec<Point2>,
}

#[derive(Debug, Clone)]
pub enum EvaluatedDeformer {
    Warp {
        cols: usize,
        rows: usize,
        points: Vec<Point2>,
    },
    Rotation {
        origin: Point2,
        angle_deg: f32,
        scale: [f32; 2],
    },
}

#[derive(Debug, Clone)]
pub struct EvaluatedMesh {
    pub mesh_id: String,
    pub name: String,
    pub texture_id: String,
    pub positions: Vec<Point2>,
    pub uvs: Vec<Point2>,
    pub indices: Vec<u32>,
    pub draw_order: f32,
    pub opacity: f32,
    pub multiply_color: [f32; 4],
    pub screen_color: [f32; 4],
    pub blend_mode: BlendMode,
    pub mask_meshes: Vec<String>,
    pub invert_mask: bool,
    pub visible: bool,
    /// SoulRig v5：所属 RenderGroup ID 透传（供离屏 Isolated FBO 渲染组使用）
    pub render_group_id: Option<String>,
    /// SoulRig v5：所属 RenderGroup 模式（`PassThrough` / `Isolated`）
    pub render_group_mode: RenderGroupMode,
    /// SoulRig v5：所属 RenderGroup 不透明度
    pub render_group_opacity: f32,
    /// SoulRig v5：有效深度偏置（`view_depth_bias` + 3D 代理壳平均相对 Z 深度贡献）
    pub depth_bias: f32,
    /// SoulRig v5：当前帧头部三轴角度 `[ParamAngleX, ParamAngleY, ParamAngleZ]`（供 2.5D 光照/法线着色器使用）
    pub head_angles: [f32; 3],
    /// SoulRig v5：可选法线贴图纹理 ID 透传
    pub normal_texture_id: Option<String>,
    /// SoulRig v5：可选辅助贴图纹理 ID 透传
    pub aux_texture_id: Option<String>,
}

/// 单个 ArtMesh 的 `draw_order_grid` 施密特触发迟滞缓存状态。
#[derive(Debug, Clone)]
pub struct DrawOrderHysteresisState {
    pub latched_params: Vec<f32>,
    pub latched_order: f32,
}

#[derive(Default)]
struct HysteresisCache(Mutex<HashMap<String, DrawOrderHysteresisState>>);

impl std::fmt::Debug for HysteresisCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = self.0.lock().map(|g| g.len()).unwrap_or(0);
        f.debug_struct("HysteresisCache").field("entries", &len).finish()
    }
}

impl Clone for HysteresisCache {
    fn clone(&self) -> Self {
        let map = self
            .0
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        Self(Mutex::new(map))
    }
}

#[derive(Debug, Clone)]
pub struct EvaluatedFrame {
    /// 按 `draw_order` 稳定升序排布的可渲染网格列表
    pub meshes: Vec<EvaluatedMesh>,
    /// `mesh_id -> meshes 索引`，用于遮罩查找
    pub mesh_index_by_id: HashMap<String, usize>,
    /// 各 Deformer 世界空间求值态（供调试线框叠加显示）
    pub deformers: HashMap<String, EvaluatedDeformer>,
    /// 物理摆锤关节坐标（供调试叠加显示）
    pub physics_chains: Vec<PhysicsChainDebug>,
}

enum LocalDeformerEval {
    Warp {
        cols: usize,
        rows: usize,
        x0: f32,
        y0: f32,
        inv_w: f32,
        inv_h: f32,
        target: Vec<Point2>,
    },
    Rotation {
        rest_origin: Point2,
        origin_offset: Point2,
        cos: f32,
        sin: f32,
        scale_x: f32,
        scale_y: f32,
        angle_deg: f32,
    },
    Disabled,
}

impl LocalDeformerEval {
    #[inline]
    fn transform_point(&self, p: Point2) -> Point2 {
        match self {
            LocalDeformerEval::Disabled => p,
            LocalDeformerEval::Warp {
                cols,
                rows,
                x0,
                y0,
                inv_w,
                inv_h,
                target,
            } => {
                if *cols < 2
                    || *rows < 2
                    || cols
                        .checked_mul(*rows)
                        .is_none_or(|needed| target.len() < needed)
                {
                    return p;
                }
                let max_gx = (*cols - 1) as f32;
                let max_gy = (*rows - 1) as f32;
                let gx = (p[0] - *x0) * *inv_w * max_gx;
                let gy = (p[1] - *y0) * *inv_h * max_gy;

                let cgx = gx.clamp(0.0, max_gx);
                let cgy = gy.clamp(0.0, max_gy);
                let ox = gx - cgx;
                let oy = gy - cgy;

                let ix = (cgx.floor() as usize).min(*cols - 2);
                let iy = (cgy.floor() as usize).min(*rows - 2);
                let tx = (cgx - ix as f32).clamp(0.0, 1.0);
                let ty = (cgy - iy as f32).clamp(0.0, 1.0);

                let p00 = target[iy * *cols + ix];
                let p10 = target[iy * *cols + ix + 1];
                let p01 = target[(iy + 1) * *cols + ix];
                let p11 = target[(iy + 1) * *cols + ix + 1];

                // 双线性插值基准点
                let top = [
                    p00[0] + (p10[0] - p00[0]) * tx,
                    p00[1] + (p10[1] - p00[1]) * tx,
                ];
                let bot = [
                    p01[0] + (p11[0] - p01[0]) * tx,
                    p01[1] + (p11[1] - p01[1]) * tx,
                ];
                let base = [
                    top[0] + (bot[0] - top[0]) * ty,
                    top[1] + (bot[1] - top[1]) * ty,
                ];

                if ox == 0.0 && oy == 0.0 {
                    return base;
                }

                // 越界平滑一阶仿射外推（局部雅可比偏导）
                let du = [
                    (p10[0] - p00[0]) * (1.0 - ty) + (p11[0] - p01[0]) * ty,
                    (p10[1] - p00[1]) * (1.0 - ty) + (p11[1] - p01[1]) * ty,
                ];
                let dv = [
                    (p01[0] - p00[0]) * (1.0 - tx) + (p11[0] - p10[0]) * tx,
                    (p01[1] - p00[1]) * (1.0 - tx) + (p11[1] - p10[1]) * tx,
                ];
                [
                    base[0] + du[0] * ox + dv[0] * oy,
                    base[1] + du[1] * ox + dv[1] * oy,
                ]
            }
            LocalDeformerEval::Rotation {
                rest_origin,
                origin_offset,
                cos,
                sin,
                scale_x,
                scale_y,
                ..
            } => {
                let lx = (p[0] - rest_origin[0]) * *scale_x;
                let ly = (p[1] - rest_origin[1]) * *scale_y;
                let rx = lx * *cos - ly * *sin;
                let ry = lx * *sin + ly * *cos;
                [
                    rest_origin[0] + origin_offset[0] + rx,
                    rest_origin[1] + origin_offset[1] + ry,
                ]
            }
        }
    }
}

/// SoulRig 零递归拓扑求值运行时。
#[derive(Debug, Clone, Default)]
pub struct RigRuntime {
    /// 当前参数值表
    pub params: HashMap<String, f32>,
    /// `draw_order_grid` 施密特触发迟滞防闪烁缓存（内部互斥锁保证 `Send + Sync` 与 `&self` 兼容）
    hysteresis_cache: HysteresisCache,
}

impl RigRuntime {
    pub fn from_document(doc: &SoulRigDocument) -> Self {
        Self {
            params: doc.default_param_map(),
            hysteresis_cache: HysteresisCache::default(),
        }
    }

    /// 清空 `draw_order_grid` 迟滞缓存（如切换模型或重置姿态时调用）。
    pub fn reset_hysteresis_cache(&self) {
        if let Ok(mut g) = self.hysteresis_cache.0.lock() {
            g.clear();
        }
    }

    pub fn set_param(&mut self, doc: &SoulRigDocument, param_id: &str, value: f32) {
        let clamped = doc
            .parameter_def(param_id)
            .map(|p| p.clamp(value))
            .unwrap_or(value);
        self.params.insert(param_id.to_string(), clamped);
    }

    pub fn get_param(&self, doc: &SoulRigDocument, param_id: &str) -> f32 {
        self.params
            .get(param_id)
            .copied()
            .or_else(|| doc.parameter_def(param_id).map(|p| p.default))
            .unwrap_or(0.0)
    }

    /// 施加表情覆盖/混合到当前参数表（支持权重 `weight ∈ [0..1]`）
    pub fn apply_expression(&mut self, doc: &SoulRigDocument, expr: &ExpressionDef, weight: f32) {
        let w = weight.clamp(0.0, 1.0);
        if w <= 1e-5 {
            return;
        }
        for ep in &expr.params {
            let cur = self.get_param(doc, &ep.param_id);
            let next = match ep.blend {
                ExpressionBlend::Overwrite => cur + (ep.value - cur) * w,
                ExpressionBlend::Add => cur + ep.value * w,
                ExpressionBlend::Multiply => cur * (1.0 + (ep.value - 1.0) * w),
            };
            self.set_param(doc, &ep.param_id, next);
        }
    }

    /// 零递归拓扑求值：使用传入 `params` 表对整份模型计算最终渲染帧数据（无状态静态入口）。
    ///
    /// SoulRig v5 求值管线：
    /// 1. 2-Bone Analytical Soft-IK 融合（`ParamArmLIKWeight / ParamArmRIKWeight > 0` 时与 FK 平滑混合）；
    /// 2. Deformer 本级 `KeyGrid`（支持 `Linear` / `SphericalArc` 抗弦长萎缩弧线插值）+ `BlendBinding`；
    /// 3. ArtMesh 本级形变 + 2D Dual-Complex 蒙皮 + 零递归祖先链传递 + 3D `ProxyHeadShell` 弱透视投影叠加；
    /// 4. `RenderGroup`、`opacity_grid`、`draw_order_grid`（支持 ±1.5° 施密特迟滞防闪烁）合成与稳定排序。
    pub fn evaluate_with_params(
        doc: &SoulRigDocument,
        params: &HashMap<String, f32>,
        physics_chains: Vec<PhysicsChainDebug>,
    ) -> EvaluatedFrame {
        Self::evaluate_internal(doc, params, physics_chains, None)
    }

    /// 带外部 `draw_order_grid` 施密特触发迟滞缓存的求值入口。
    pub fn evaluate_with_params_cached(
        doc: &SoulRigDocument,
        params: &HashMap<String, f32>,
        physics_chains: Vec<PhysicsChainDebug>,
        hysteresis_cache: &mut HashMap<String, DrawOrderHysteresisState>,
    ) -> EvaluatedFrame {
        Self::evaluate_internal(doc, params, physics_chains, Some(hysteresis_cache))
    }

    fn evaluate_internal(
        doc: &SoulRigDocument,
        params: &HashMap<String, f32>,
        physics_chains: Vec<PhysicsChainDebug>,
        mut hysteresis_cache: Option<&mut HashMap<String, DrawOrderHysteresisState>>,
    ) -> EvaluatedFrame {
        let default_params = doc.default_param_map();

        // 0. 2-Bone Analytical Soft-IK 融合（仅当存在权重 > 0 的激活 IK 链时拷贝参数表，否则零拷贝）
        let eff_params: Cow<'_, HashMap<String, f32>> =
            resolve_soft_ik_params(doc, params, &default_params);
        let params = eff_params.as_ref();

        let param_or_default = |pid: &str| -> f32 {
            params
                .get(pid)
                .copied()
                .filter(|v| v.is_finite())
                .or_else(|| default_params.get(pid).copied())
                .unwrap_or(0.0)
        };
        let head_angles = [
            param_or_default(PARAM_ANGLE_X),
            param_or_default(PARAM_ANGLE_Y),
            param_or_default(PARAM_ANGLE_Z),
        ];

        // 1. 建立 Deformer 索引与父指针表
        let def_count = doc.deformers.len();
        let mut def_idx_map: HashMap<&str, usize> = HashMap::with_capacity(def_count);
        for (i, d) in doc.deformers.iter().enumerate() {
            def_idx_map.insert(d.id.as_str(), i);
        }
        let mut parent_indices: Vec<Option<usize>> = Vec::with_capacity(def_count);
        for d in &doc.deformers {
            let p = d
                .parent_id
                .as_deref()
                .and_then(|pid| def_idx_map.get(pid).copied());
            parent_indices.push(p);
        }

        // 2. 求值所有 Deformer 本级局部形变
        let mut local_evals: Vec<LocalDeformerEval> = Vec::with_capacity(def_count);
        // 同步缓存每个 Rotation Deformer 的相对旋转弧度与位移，供 Dual-Complex 骨骼蒙皮直读
        let mut rot_local_delta: HashMap<&str, (f32, [f32; 2])> = HashMap::new();
        for d in &doc.deformers {
            if !d.enabled {
                local_evals.push(LocalDeformerEval::Disabled);
                continue;
            }
            match &d.kind {
                DeformerKind::Warp {
                    cols,
                    rows,
                    rest_points,
                    key_grid,
                    blend_bindings,
                } => {
                    let mut target = if key_grid.is_empty() {
                        rest_points.clone()
                    } else {
                        key_grid.sample_points(params, &default_params, rest_points)
                    };
                    for bb in blend_bindings {
                        let w = bb.evaluate_weight(params, &default_params);
                        add_weighted_point_vec(&mut target, &bb.delta, w);
                        if let Some(qd) = &bb.quad_delta {
                            add_weighted_point_vec(&mut target, qd, w * w);
                        }
                    }
                    let (x0, y0, inv_w, inv_h) = if let (Some(first), Some(last)) =
                        (rest_points.first(), rest_points.last())
                    {
                        let span_x = (last[0] - first[0]).abs().max(1e-4);
                        let span_y = (last[1] - first[1]).abs().max(1e-4);
                        (first[0], first[1], 1.0 / span_x, 1.0 / span_y)
                    } else {
                        (0.0, 0.0, 1.0, 1.0)
                    };
                    local_evals.push(LocalDeformerEval::Warp {
                        cols: *cols,
                        rows: *rows,
                        x0,
                        y0,
                        inv_w,
                        inv_h,
                        target,
                    });
                }
                DeformerKind::Rotation {
                    rest_origin,
                    rest_angle_deg,
                    rest_scale,
                    key_grid,
                    blend_bindings,
                } => {
                    let base = RotationPose {
                        origin_offset: [0.0, 0.0],
                        angle_deg: *rest_angle_deg,
                        scale: *rest_scale,
                    };
                    let mut pose = if key_grid.is_empty() {
                        base
                    } else {
                        key_grid.sample(params, &default_params, &base, RotationPose::lerp)
                    };
                    for bb in blend_bindings {
                        let w = bb.evaluate_weight(params, &default_params);
                        if w.abs() > 1e-6 {
                            pose.add_weighted(&bb.delta, w);
                            if let Some(qd) = &bb.quad_delta {
                                pose.add_weighted(qd, w * w);
                            }
                        }
                    }
                    let rad = (pose.angle_deg - *rest_angle_deg).to_radians();
                    let sx = pose.scale[0] / rest_scale[0].abs().max(1e-5);
                    let sy = pose.scale[1] / rest_scale[1].abs().max(1e-5);
                    rot_local_delta.insert(d.id.as_str(), (rad, pose.origin_offset));
                    local_evals.push(LocalDeformerEval::Rotation {
                        rest_origin: *rest_origin,
                        origin_offset: pose.origin_offset,
                        cos: rad.cos(),
                        sin: rad.sin(),
                        scale_x: sx,
                        scale_y: sy,
                        angle_deg: pose.angle_deg,
                    });
                }
            }
        }

        // 零递归辅助闭包：沿祖先链依次变换一个点（防环护栏）
        let apply_chain = |mut pt: Point2, start_def: Option<usize>| -> Point2 {
            let mut cur = start_def;
            let mut hops = 0usize;
            while let Some(di) = cur {
                if hops > def_count {
                    break;
                }
                pt = local_evals[di].transform_point(pt);
                cur = parent_indices[di];
                hops += 1;
            }
            pt
        };

        // 3. 计算各 Deformer 自身在世界空间的调试形态
        let mut evaluated_deformers: HashMap<String, EvaluatedDeformer> =
            HashMap::with_capacity(def_count);
        for (i, d) in doc.deformers.iter().enumerate() {
            match &local_evals[i] {
                LocalDeformerEval::Warp {
                    cols, rows, target, ..
                } => {
                    let world_pts: Vec<Point2> = target
                        .iter()
                        .map(|&p| apply_chain(p, parent_indices[i]))
                        .collect();
                    evaluated_deformers.insert(
                        d.id.clone(),
                        EvaluatedDeformer::Warp {
                            cols: *cols,
                            rows: *rows,
                            points: world_pts,
                        },
                    );
                }
                LocalDeformerEval::Rotation {
                    rest_origin,
                    origin_offset,
                    angle_deg,
                    scale_x,
                    scale_y,
                    ..
                } => {
                    let origin = apply_chain(
                        [
                            rest_origin[0] + origin_offset[0],
                            rest_origin[1] + origin_offset[1],
                        ],
                        parent_indices[i],
                    );
                    evaluated_deformers.insert(
                        d.id.clone(),
                        EvaluatedDeformer::Rotation {
                            origin,
                            angle_deg: *angle_deg,
                            scale: [*scale_x, *scale_y],
                        },
                    );
                }
                LocalDeformerEval::Disabled => {}
            }
        }

        // RenderGroup 查找表
        let rg_map: HashMap<&str, &RenderGroup> = doc
            .render_groups
            .iter()
            .map(|rg| (rg.id.as_str(), rg))
            .collect();

        // 4. 求值所有 ArtMesh（先自身 KeyGrid + BlendBinding，再沿父 Deformer 链向上求值 + 3D ProxyHeadShell 弱透视叠加）
        let active_shell = doc.proxy_head_shell.as_ref().filter(|s| s.enabled);
        let head_rot_idx = def_idx_map.get("def_head_rotation").copied();

        let mut out_meshes: Vec<EvaluatedMesh> = Vec::with_capacity(doc.meshes.len());
        for mesh in &doc.meshes {
            let mut verts = if mesh.key_grid.is_empty() {
                mesh.positions.clone()
            } else {
                mesh.key_grid
                    .sample_points(params, &default_params, &mesh.positions)
            };
            for bb in &mesh.blend_bindings {
                let w = bb.evaluate_weight(params, &default_params);
                add_weighted_point_vec(&mut verts, &bb.delta, w);
                if let Some(qd) = &bb.quad_delta {
                    add_weighted_point_vec(&mut verts, qd, w * w);
                }
            }

            // 若网格绑定了 2D Dual-Complex 调和骨骼蒙皮，先在局部骨骼空间完成零撕裂蒙皮形变
            if let Some(sb) = &mesh.skin_binding {
                if !sb.is_empty() {
                    let mut local_angles = Vec::with_capacity(sb.bones.len());
                    let mut local_offsets = Vec::with_capacity(sb.bones.len());
                    for bone in &sb.bones {
                        if let Some(did) = &bone.deformer_id {
                            if let Some(&(ang, off)) = rot_local_delta.get(did.as_str()) {
                                local_angles.push(ang);
                                local_offsets.push(off);
                                continue;
                            }
                        }
                        if let Some(pid) = &bone.param_id {
                            let def_v = default_params.get(pid).copied().unwrap_or(0.0);
                            let cur_v = params.get(pid).copied().unwrap_or(def_v);
                            local_angles.push(((cur_v - def_v) * bone.angle_scale).to_radians());
                            local_offsets.push([0.0, 0.0]);
                        } else {
                            local_angles.push(0.0);
                            local_offsets.push([0.0, 0.0]);
                        }
                    }
                    let bone_world =
                        compute_bone_world_transforms(&sb.bones, &local_angles, &local_offsets);
                    verts = deform_mesh_dcs(&verts, sb, &bone_world);
                }
            }

            let start_def = mesh
                .parent_deformer_id
                .as_deref()
                .and_then(|did| def_idx_map.get(did).copied());
            if start_def.is_some() {
                for v in &mut verts {
                    *v = apply_chain(*v, start_def);
                }
            }

            // SoulRig v5：3D 代理壳弱透视投影驱动（`f / (f - z)` 近大远小）与 2D 美学形变叠加
            let mut dynamic_z_bias = 0.0f32;
            if let Some(shell) = active_shell {
                if mesh.depth_weight > 1e-5
                    && mesh.vertex_z.len() == verts.len()
                    && !verts.is_empty()
                {
                    // 判断该网格是否挂在 def_head_rotation 子树下，若是则把 3D 代理壳增量随歪头/身体链做切向刚体传递
                    let rigid_chain_start = if let Some(hri) = head_rot_idx {
                        let mut cur = start_def;
                        let mut found = false;
                        let mut hops = 0usize;
                        while let Some(di) = cur {
                            if hops > def_count {
                                break;
                            }
                            if di == hri {
                                found = true;
                                break;
                            }
                            cur = parent_indices[di];
                            hops += 1;
                        }
                        if found { Some(hri) } else { None }
                    } else {
                        None
                    };
                    dynamic_z_bias = apply_proxy_head_shell_overlay(
                        &mut verts,
                        &mesh.positions,
                        &mesh.vertex_z,
                        mesh.depth_weight,
                        shell,
                        head_angles[0],
                        head_angles[1],
                        |pt| apply_chain(pt, rigid_chain_start),
                    );
                }
            }

            // 透明度与绘制顺序求值（支持 ±draw_order_hysteresis 施密特触发迟滞防闪烁）
            let mut opacity = mesh.opacity;
            if let Some(op_grid) = &mesh.opacity_grid {
                let factor = op_grid.sample(params, &default_params, &1.0, |a, b, t| {
                    a + (b - a) * t
                });
                opacity *= factor.clamp(0.0, 1.0);
            }
            let mut draw_order = mesh.draw_order as f32;
            if let Some(do_grid) = &mesh.draw_order_grid {
                let candidate = do_grid.sample(params, &default_params, &draw_order, |a, b, t| {
                    a + (b - a) * t
                });
                if mesh.draw_order_hysteresis > 1e-4 && !do_grid.param_ids.is_empty() {
                    if let Some(cache) = hysteresis_cache.as_deref_mut() {
                        let cur_vals: Vec<f32> = do_grid
                            .param_ids
                            .iter()
                            .map(|pid| param_or_default(pid))
                            .collect();
                        if let Some(st) = cache.get_mut(&mesh.id) {
                            let same_dim = st.latched_params.len() == cur_vals.len();
                            let max_diff = if same_dim {
                                cur_vals
                                    .iter()
                                    .zip(st.latched_params.iter())
                                    .map(|(a, b)| (a - b).abs())
                                    .fold(0.0f32, f32::max)
                            } else {
                                f32::INFINITY
                            };
                            if max_diff >= mesh.draw_order_hysteresis {
                                st.latched_params = cur_vals;
                                st.latched_order = candidate;
                                draw_order = candidate;
                            } else {
                                draw_order = st.latched_order;
                            }
                        } else {
                            cache.insert(
                                mesh.id.clone(),
                                DrawOrderHysteresisState {
                                    latched_params: cur_vals,
                                    latched_order: candidate,
                                },
                            );
                            draw_order = candidate;
                        }
                    } else {
                        draw_order = candidate;
                    }
                } else {
                    draw_order = candidate;
                }
            }

            let mut mul = mesh.multiply_color;
            let mut scr = mesh.screen_color;
            let mut masks = mesh.mask_meshes.clone();
            let mut inv_mask = mesh.invert_mask;
            let mut rg_mode = RenderGroupMode::PassThrough;
            let mut rg_opacity = 1.0f32;

            if let Some(rg_id) = &mesh.render_group_id {
                if let Some(rg) = rg_map.get(rg_id.as_str()) {
                    rg_mode = rg.mode;
                    rg_opacity = rg.opacity.clamp(0.0, 1.0);
                    // PassThrough 模式按传统方式把组透明度乘入子网格；Isolated 模式交由离屏 FBO 统一合成避免双乘
                    if rg.mode == RenderGroupMode::PassThrough {
                        opacity *= rg.opacity;
                    }
                    for c in 0..4 {
                        mul[c] *= rg.multiply_color[c];
                        scr[c] = (scr[c] + rg.screen_color[c] - scr[c] * rg.screen_color[c])
                            .clamp(0.0, 1.0);
                    }
                    if masks.is_empty() && !rg.mask_meshes.is_empty() {
                        masks = rg.mask_meshes.clone();
                        inv_mask = rg.invert_mask;
                    }
                }
            }

            out_meshes.push(EvaluatedMesh {
                mesh_id: mesh.id.clone(),
                name: mesh.name.clone(),
                texture_id: mesh.texture_id.clone(),
                positions: verts,
                uvs: mesh.uvs.clone(),
                indices: mesh.indices.clone(),
                draw_order,
                opacity: opacity.clamp(0.0, 1.0),
                multiply_color: mul,
                screen_color: scr,
                blend_mode: mesh.blend_mode,
                mask_meshes: masks,
                invert_mask: inv_mask,
                visible: mesh.visible,
                render_group_id: mesh.render_group_id.clone(),
                render_group_mode: rg_mode,
                render_group_opacity: rg_opacity,
                depth_bias: mesh.view_depth_bias + dynamic_z_bias,
                head_angles,
                normal_texture_id: mesh.normal_texture_id.clone(),
                aux_texture_id: mesh.aux_texture_id.clone(),
            });
        }

        // 4.5 SoulRig v6：Cubism-5 级跨网格接缝焊接（在 Deformer/Skinning/ProxyHeadShell 全部求值之后执行）
        apply_glue_bindings(doc, &mut out_meshes);

        // 5. 按 draw_order 稳定升序排序（保留相同 draw_order 时的原始声明顺序）
        out_meshes.sort_by(|a, b| a.draw_order.total_cmp(&b.draw_order));

        let mut mesh_index_by_id = HashMap::with_capacity(out_meshes.len());
        for (i, m) in out_meshes.iter().enumerate() {
            mesh_index_by_id.insert(m.mesh_id.clone(), i);
        }

        EvaluatedFrame {
            meshes: out_meshes,
            mesh_index_by_id,
            deformers: evaluated_deformers,
            physics_chains,
        }
    }

    pub fn evaluate(
        &self,
        doc: &SoulRigDocument,
        physics_chains: Vec<PhysicsChainDebug>,
    ) -> EvaluatedFrame {
        if let Ok(mut guard) = self.hysteresis_cache.0.lock() {
            Self::evaluate_internal(doc, &self.params, physics_chains, Some(&mut guard))
        } else {
            Self::evaluate_internal(doc, &self.params, physics_chains, None)
        }
    }
}

/// SoulRig v6：Cubism-5 级跨网格接缝焊接。
/// 对每条 `GlueBinding` 中的 `(vertex_a, vertex_b)`，计算 `target = pos_a * w + pos_b * (1 - w)`
/// 并按 `intensity.clamp(0.0, 1.0)` 将两侧顶点平滑焊合至同一目标点，彻底消除大角度运动接缝；
/// 同时防御性跳过 NaN/Inf、越界索引与未知网格 ID。
pub fn apply_glue_bindings(doc: &SoulRigDocument, evaluated_meshes: &mut [EvaluatedMesh]) {
    if doc.glue_bindings.is_empty() || evaluated_meshes.len() < 2 {
        return;
    }
    let id_to_idx: HashMap<String, usize> = evaluated_meshes
        .iter()
        .enumerate()
        .map(|(i, m)| (m.mesh_id.clone(), i))
        .collect();

    for binding in &doc.glue_bindings {
        if !binding.intensity.is_finite() || binding.pairs.is_empty() {
            continue;
        }
        let intensity = binding.intensity.clamp(0.0, 1.0);
        if intensity <= 1e-6 {
            continue;
        }
        let Some(&idx_a) = id_to_idx.get(binding.mesh_a.as_str()) else {
            continue;
        };
        let Some(&idx_b) = id_to_idx.get(binding.mesh_b.as_str()) else {
            continue;
        };
        if idx_a == idx_b {
            continue;
        }

        let (mesh_a, mesh_b) = if idx_a < idx_b {
            let (left, right) = evaluated_meshes.split_at_mut(idx_b);
            (&mut left[idx_a], &mut right[0])
        } else {
            let (left, right) = evaluated_meshes.split_at_mut(idx_a);
            (&mut right[0], &mut left[idx_b])
        };

        let len_a = mesh_a.positions.len();
        let len_b = mesh_b.positions.len();

        for pair in &binding.pairs {
            if !pair.weight_a.is_finite() {
                continue;
            }
            let va = pair.vertex_a as usize;
            let vb = pair.vertex_b as usize;
            if va >= len_a || vb >= len_b {
                continue;
            }
            let pa = mesh_a.positions[va];
            let pb = mesh_b.positions[vb];
            if !pa[0].is_finite() || !pa[1].is_finite() || !pb[0].is_finite() || !pb[1].is_finite() {
                continue;
            }
            let w = pair.weight_a.clamp(0.0, 1.0);
            let tx = pa[0] * w + pb[0] * (1.0 - w);
            let ty = pa[1] * w + pb[1] * (1.0 - w);
            if !tx.is_finite() || !ty.is_finite() {
                continue;
            }
            mesh_a.positions[va] = [
                pa[0] + (tx - pa[0]) * intensity,
                pa[1] + (ty - pa[1]) * intensity,
            ];
            mesh_b.positions[vb] = [
                pb[0] + (tx - pb[0]) * intensity,
                pb[1] + (ty - pb[1]) * intensity,
            ];
        }
    }
}

/// SoulRig v5 3D 代理壳弱透视投影驱动（`f / (f - z)` 近大远小）：
/// 以休息位 `(rest_x, rest_y, vertex_z)` 在椭球坐标系中执行 3D Pitch+Yaw 旋转并施加弱透视缩放，
/// 将增量通过头部刚体父链切向映射后叠加到 2D 美学形变结果上，保证静息态严格零漂移、歪头缩放同步。
#[allow(clippy::too_many_arguments)]
fn apply_proxy_head_shell_overlay<F>(
    verts: &mut [Point2],
    rest_positions: &[Point2],
    vertex_z: &[f32],
    depth_weight: f32,
    shell: &ProxyHeadShell,
    yaw_deg: f32,
    pitch_deg: f32,
    rigid_map: F,
) -> f32
where
    F: Fn(Point2) -> Point2,
{
    let w = depth_weight.clamp(0.0, 1.5);
    if w <= 1e-5 || verts.len() != rest_positions.len() || verts.len() != vertex_z.len() {
        return 0.0;
    }
    let max_yaw = shell.max_yaw_deg.abs().max(1.0);
    let max_pitch = shell.max_pitch_deg.abs().max(1.0);
    let clamped_yaw = yaw_deg.clamp(-max_yaw, max_yaw);
    let clamped_pitch = pitch_deg.clamp(-max_pitch, max_pitch);

    let rot_scale = shell.rotation_scale.clamp(0.05, 1.5);
    let yaw = (clamped_yaw * rot_scale).to_radians();
    let pitch = (clamped_pitch * rot_scale).to_radians();

    if yaw.abs() <= 1e-6 && pitch.abs() <= 1e-6 {
        return 0.0;
    }

    let (sin_y, cos_y) = yaw.sin_cos();
    let (sin_p, cos_p) = pitch.sin_cos();

    let cx = shell.center[0];
    let cy = shell.center[1];
    let cz = shell.center[2];
    let rz = shell.radii[2].abs().max(20.0);
    let focal = shell.focal_length.max(rz * 1.8).max(120.0);
    let persp_k = shell.perspective_strength.clamp(0.0, 2.5);

    let mut z_delta_sum = 0.0f32;
    let count = verts.len() as f32;

    for i in 0..verts.len() {
        let rp = rest_positions[i];
        let x0 = rp[0] - cx;
        let y0 = rp[1] - cy;
        let z0 = vertex_z[i] - cz;

        // 静息态透视系数 s0，保证 0° 时 scale_ratio 严格为 1.0
        let denom0 = (focal - z0).max(focal * 0.25);
        let s0 = focal / denom0;

        // 先绕 X 轴俯仰（Pitch，正抬头使前景上移 -Y），再绕 Y 轴偏航（Yaw，正右转使前景右移 +X）
        let y1 = y0 * cos_p - z0 * sin_p;
        let z1 = y0 * sin_p + z0 * cos_p;
        let x2 = x0 * cos_y + z1 * sin_y;
        let z2 = -x0 * sin_y + z1 * cos_y;
        let y2 = y1;

        let denom2 = (focal - z2).max(focal * 0.25);
        let s2 = focal / denom2;
        let scale_ratio = (1.0 + (s2 / s0 - 1.0) * persp_k).clamp(0.55, 1.65);

        let dx_3d = (x2 * scale_ratio - x0) * w;
        let dy_3d = (y2 * scale_ratio - y0) * w;

        // 通过头部刚体父链映射增量，使 3D 弱透视位移随歪头 Z 与身体缩放自然同步
        let base_mapped = rigid_map(rp);
        let shifted_mapped = rigid_map([rp[0] + dx_3d, rp[1] + dy_3d]);
        let world_dx = shifted_mapped[0] - base_mapped[0];
        let world_dy = shifted_mapped[1] - base_mapped[1];

        if world_dx.is_finite() && world_dy.is_finite() {
            verts[i][0] += world_dx;
            verts[i][1] += world_dy;
        }
        z_delta_sum += (z2 - z0) / rz;
    }

    (z_delta_sum / count.max(1.0)) * w
}

/// 当 `ParamArmLIKWeight / ParamArmRIKWeight > 0`（或文档声明的自定义 IK 链激活）时，
/// 通过 2-Bone Analytical Soft-IK 解析计算肩/肘角度并与 FK 角度按权重平滑混合。
fn resolve_soft_ik_params<'a>(
    doc: &SoulRigDocument,
    params: &'a HashMap<String, f32>,
    default_params: &HashMap<String, f32>,
) -> Cow<'a, HashMap<String, f32>> {
    let get_val = |pid: &str| -> f32 {
        params
            .get(pid)
            .copied()
            .or_else(|| default_params.get(pid).copied())
            .unwrap_or(0.0)
    };

    // 优先使用文档持久化的 ik_chains；若旧版模型无 ik_chains 且调用方启用了左右臂 IK 权重则自动推断
    let inferred: Vec<IkChainDef>;
    let chains: &[IkChainDef] = if !doc.ik_chains.is_empty() {
        &doc.ik_chains
    } else {
        let lw = get_val(PARAM_ARM_L_IK_WEIGHT);
        let rw = get_val(PARAM_ARM_R_IK_WEIGHT);
        if lw <= 1e-4 && rw <= 1e-4 {
            return Cow::Borrowed(params);
        }
        inferred = infer_arm_ik_chains_from_deformers(doc);
        &inferred
    };

    let any_active = chains
        .iter()
        .any(|c| get_val(&c.weight_param).clamp(0.0, 1.0) > 1e-4);
    if !any_active {
        return Cow::Borrowed(params);
    }

    let mut merged = params.clone();
    for chain in chains {
        let w = get_val(&chain.weight_param).clamp(0.0, 1.0);
        if w <= 1e-4 {
            continue;
        }
        let nx = get_val(&chain.target_x_param);
        let ny = get_val(&chain.target_y_param);
        let (ik_sh, ik_el, _) = chain.solve_to_param_degrees(nx, ny);

        let fk_sh = get_val(&chain.shoulder_param);
        let fk_el = get_val(&chain.elbow_param);
        let blend_sh = fk_sh + (ik_sh - fk_sh) * w;
        let blend_el = fk_el + (ik_el - fk_el) * w;

        let clamped_sh = doc
            .parameter_def(&chain.shoulder_param)
            .map(|p| p.clamp(blend_sh))
            .unwrap_or(blend_sh);
        let clamped_el = doc
            .parameter_def(&chain.elbow_param)
            .map(|p| p.clamp(blend_el))
            .unwrap_or(blend_el);
        merged.insert(chain.shoulder_param.clone(), clamped_sh);
        merged.insert(chain.elbow_param.clone(), clamped_el);
    }

    Cow::Owned(merged)
}

fn infer_arm_ik_chains_from_deformers(doc: &SoulRigDocument) -> Vec<IkChainDef> {
    let find_rot_origin = |id: &str| -> Option<Point2> {
        doc.deformers.iter().find_map(|d| {
            if d.id == id {
                if let DeformerKind::Rotation { rest_origin, .. } = d.kind {
                    return Some(rest_origin);
                }
            }
            None
        })
    };

    let mut chains = Vec::new();
    for (is_left, sh_id, el_id, wr_id, tx_p, ty_p, w_p, sh_p, el_p) in [
        (
            true,
            "deformer_arm_l_shoulder",
            "deformer_arm_l_elbow",
            "deformer_arm_l_wrist",
            PARAM_ARM_L_IK_X,
            PARAM_ARM_L_IK_Y,
            PARAM_ARM_L_IK_WEIGHT,
            PARAM_ARM_L_SHOULDER,
            PARAM_ARM_L_ELBOW,
        ),
        (
            false,
            "deformer_arm_r_shoulder",
            "deformer_arm_r_elbow",
            "deformer_arm_r_wrist",
            PARAM_ARM_R_IK_X,
            PARAM_ARM_R_IK_Y,
            PARAM_ARM_R_IK_WEIGHT,
            PARAM_ARM_R_SHOULDER,
            PARAM_ARM_R_ELBOW,
        ),
    ] {
        if let (Some(sh), Some(el)) = (find_rot_origin(sh_id), find_rot_origin(el_id)) {
            let wrist = find_rot_origin(wr_id).unwrap_or_else(|| {
                let dx = el[0] - sh[0];
                let dy = el[1] - sh[1];
                [el[0] + dx * 0.92, el[1] + dy * 0.92]
            });
            let l1 = (el[0] - sh[0]).hypot(el[1] - sh[1]).max(10.0);
            let l2 = (wrist[0] - el[0]).hypot(wrist[1] - el[1]).max(10.0);
            chains.push(IkChainDef {
                id: if is_left { "ik_arm_l".into() } else { "ik_arm_r".into() },
                name: if is_left { "Left Arm Soft-IK".into() } else { "Right Arm Soft-IK".into() },
                is_char_left: is_left,
                shoulder_deformer_id: sh_id.into(),
                elbow_deformer_id: el_id.into(),
                rest_shoulder: sh,
                rest_elbow: el,
                rest_wrist: wrist,
                // 屏幕 Y 向下：角色左臂（画面右侧）抬手时肘朝外下 (-1.0)，右臂朝外下 (+1.0)
                pole_sign: if is_left { -1.0 } else { 1.0 },
                soft_ratio: 0.92,
                target_x_param: tx_p.into(),
                target_y_param: ty_p.into(),
                weight_param: w_p.into(),
                shoulder_param: sh_p.into(),
                elbow_param: el_p.into(),
                workspace_radius: (l1 + l2) * 0.96,
            });
        }
    }
    chains
}
