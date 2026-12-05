//! SoulRig 零递归拓扑求值引擎 (`RigRuntime`)。
//!
//! 职责：
//! - 对 `DeformerNode`（`Warp` / `Rotation`）与 `ArtMesh` 采样 `KeyGrid` 并叠加 `BlendBinding(BlendLimit)`；
//! - 零递归迭代沿父子链求值：`Warp` 采用双线性插值 + 越界仿射平滑外推，`Rotation` 采用切向刚性旋转；
//! - 合成 `RenderGroup` 不透明度/调色、`opacity_grid`、`draw_order_grid` 并按 `draw_order` 稳定排序。

use std::collections::HashMap;

use crate::ir::*;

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
}

impl RigRuntime {
    pub fn from_document(doc: &SoulRigDocument) -> Self {
        Self {
            params: doc.default_param_map(),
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

    /// 零递归拓扑求值：使用传入 `params` 表对整份模型计算最终渲染帧数据。
    pub fn evaluate_with_params(
        doc: &SoulRigDocument,
        params: &HashMap<String, f32>,
        physics_chains: Vec<PhysicsChainDebug>,
    ) -> EvaluatedFrame {
        let default_params = doc.default_param_map();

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
                        key_grid.sample(params, &default_params, rest_points, |a, b, t| {
                            lerp_point_vec(a, b, t)
                        })
                    };
                    for bb in blend_bindings {
                        let w = bb.evaluate_weight(params, &default_params);
                        add_weighted_point_vec(&mut target, &bb.delta, w);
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
                        }
                    }
                    let rad = (pose.angle_deg - *rest_angle_deg).to_radians();
                    let sx = pose.scale[0] / rest_scale[0].abs().max(1e-5);
                    let sy = pose.scale[1] / rest_scale[1].abs().max(1e-5);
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

        // 4. 求值所有 ArtMesh（先自身 KeyGrid + BlendBinding，再沿父 Deformer 链向上求值）
        let mut out_meshes: Vec<EvaluatedMesh> = Vec::with_capacity(doc.meshes.len());
        for mesh in &doc.meshes {
            let mut verts = if mesh.key_grid.is_empty() {
                mesh.positions.clone()
            } else {
                mesh.key_grid
                    .sample(params, &default_params, &mesh.positions, |a, b, t| {
                        lerp_point_vec(a, b, t)
                    })
            };
            for bb in &mesh.blend_bindings {
                let w = bb.evaluate_weight(params, &default_params);
                add_weighted_point_vec(&mut verts, &bb.delta, w);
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

            // 透明度与绘制顺序求值
            let mut opacity = mesh.opacity;
            if let Some(op_grid) = &mesh.opacity_grid {
                let factor = op_grid.sample(params, &default_params, &1.0, |a, b, t| {
                    a + (b - a) * t
                });
                opacity *= factor.clamp(0.0, 1.0);
            }
            let mut draw_order = mesh.draw_order as f32;
            if let Some(do_grid) = &mesh.draw_order_grid {
                draw_order = do_grid.sample(params, &default_params, &draw_order, |a, b, t| {
                    a + (b - a) * t
                });
            }

            let mut mul = mesh.multiply_color;
            let mut scr = mesh.screen_color;
            let mut masks = mesh.mask_meshes.clone();
            let mut inv_mask = mesh.invert_mask;

            if let Some(rg_id) = &mesh.render_group_id {
                if let Some(rg) = rg_map.get(rg_id.as_str()) {
                    opacity *= rg.opacity;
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
            });
        }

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
        Self::evaluate_with_params(doc, &self.params, physics_chains)
    }
}
