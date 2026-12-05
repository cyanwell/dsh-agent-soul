//! SoulRig 工业标准一键自动绑定器 (`auto_rig_from_layers`)。
//!
//! 完整构建：
//! - 6+ 层拓扑排序父子 Deformer 树（`BodyXY → BodyLean → BodyZBreath → HeadRotation
//!   → HeadContainer → FaceNinePose / Eyes / IrisPreserve / EyeGaze / Mouth / Brows
//!   / HairFront / HairSide / HairBack / Accessory`）；
//! - 5 套核心工业参数绑定：
//!   1. 护眼不塌脸 9 点伪 3D 转头（圆柱壳视差 + 近眼平顶保护 + 斜角共享球面投影 + 瞳孔宽补偿 + 后发 40% 防露白）；
//!   2. 抛物线闭眼（保留 `1.2px` 残厚防闪烁 + 自动将眼白设为瞳孔/高光 `mask_meshes`）+ 视线跟随；
//!   3. 口腔遮罩张嘴与微笑曲线（自动将口腔设为牙/舌 `mask_meshes` + 低开度淡出）；
//!   4. 高斯胸腔呼吸；
//!   5. 大块长发 L/C/R 三区错相弧长弯曲 + 蓝蝴蝶发饰轻弹 + Cubism 多段链式摆锤 `PhysicsGroup`。
//! - 自动应用热加载 `RigPluginHost` 中的 `semantic_pack` 与 `rig_preset` 覆盖。

use std::collections::{BTreeMap, HashMap};
use std::io::Cursor;

use chrono::Utc;
use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ir::*;
use crate::mesh::{MeshGenOptions, generate_mesh_for_layer};
use crate::plugins::{RigPluginHost, RigPresetConfig};
use crate::psd::PsdLayer;
use crate::semantic::classify_layers;
use crate::{Result, RigError};

/// 针对单层的手工语义/左右/可见性覆盖，在自动绑定生成前直接生效至 Deformer 与遮罩关联。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LayerSemanticOverride {
    #[serde(default)]
    pub semantic: Option<SemanticPart>,
    #[serde(default)]
    pub side: Option<BodySide>,
    #[serde(default)]
    pub visible: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct AutoRigOptions {
    pub project_name: String,
    pub mesh: MeshGenOptions,
    /// 指定使用的 `rig_preset` 插件 ID；为 `None` 时若宿主存在启用预设则自动采用
    pub preset_id: Option<String>,
    /// 直接传入的预设覆盖（若同时提供了插件，显式覆盖字段优先）
    pub preset_override: Option<RigPresetConfig>,
    /// 手工层语义/左右/可见性覆盖（键支持 `mesh_XX`、PSD `layer_id` 字符串或图层名）
    pub layer_overrides: HashMap<String, LayerSemanticOverride>,
    /// 闭嘴态（`ParamMouthOpenY = 0`）是否完全隐藏 `MouthInterior`（`opacity = 0.0`）。
    /// 默认 `false` 保持标准分层 PSD 与内置 16 层 Demo 角色静息态有嘴；
    /// 单图自动拆层因原画脸层已带闭口微笑线，置为 `true` 隐去合成口腔并在张嘴时丝滑浮现牙舌。
    pub hide_mouth_interior_when_closed: bool,
    /// 工业双态嘴型开关：静息态由 `MouthLip` 呈现原画闭口微笑线并隐藏 `MouthInterior`，
    /// 张嘴时 `MouthLip` 平滑淡出并由 `MouthInterior + Teeth + Tongue` 接管（默认 `false` 保持传统 PSD 兼容）。
    pub industrial_dual_mouth: bool,
}

impl Default for AutoRigOptions {
    fn default() -> Self {
        Self {
            project_name: "SoulRig Character".to_string(),
            mesh: MeshGenOptions::default(),
            preset_id: None,
            preset_override: None,
            layer_overrides: HashMap::new(),
            hide_mouth_interior_when_closed: false,
            industrial_dual_mouth: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct RectF {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl RectF {
    fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self {
            x0: x0.min(x1),
            y0: y0.min(y1),
            x1: x0.max(x1),
            y1: y0.max(y1),
        }
    }

    fn width(self) -> f32 {
        (self.x1 - self.x0).max(1.0)
    }

    fn height(self) -> f32 {
        (self.y1 - self.y0).max(1.0)
    }

    fn cx(self) -> f32 {
        (self.x0 + self.x1) * 0.5
    }

    fn cy(self) -> f32 {
        (self.y0 + self.y1) * 0.5
    }

    fn expand(self, pad_x: f32, pad_y: f32) -> Self {
        Self {
            x0: self.x0 - pad_x,
            y0: self.y0 - pad_y,
            x1: self.x1 + pad_x,
            y1: self.y1 + pad_y,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

fn make_rect_grid(rect: RectF, cols: usize, rows: usize) -> Vec<Point2> {
    let mut pts = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let v = if rows > 1 {
            r as f32 / (rows - 1) as f32
        } else {
            0.5
        };
        let y = rect.y0 + rect.height() * v;
        for c in 0..cols {
            let u = if cols > 1 {
                c as f32 / (cols - 1) as f32
            } else {
                0.5
            };
            let x = rect.x0 + rect.width() * u;
            pts.push([x, y]);
        }
    }
    pts
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let encoder = PngEncoder::new(Cursor::new(&mut out));
    encoder
        .write_image(rgba, width, height, ColorType::Rgba8.into())
        .map_err(|e| RigError::Image(format!("encode texture PNG failed: {e}")))?;
    Ok(out)
}

fn build_standard_parameters() -> Vec<ParameterDef> {
    vec![
        ParameterDef::new(PARAM_ANGLE_X, "头部左右转 Angle X", -40.0, 0.0, 40.0, "Head"),
        ParameterDef::new(PARAM_ANGLE_Y, "头部上下仰俯 Angle Y", -30.0, 0.0, 30.0, "Head"),
        ParameterDef::new(PARAM_ANGLE_Z, "头部歪头 Angle Z", -30.0, 0.0, 30.0, "Head"),
        ParameterDef::new(PARAM_EYE_L_OPEN, "左眼开合 EyeL Open", 0.0, 1.0, 1.0, "Eye"),
        ParameterDef::new(PARAM_EYE_R_OPEN, "右眼开合 EyeR Open", 0.0, 1.0, 1.0, "Eye"),
        ParameterDef::new(PARAM_EYE_L_SMILE, "左眼笑眼 EyeL Smile", 0.0, 0.0, 1.0, "Eye"),
        ParameterDef::new(PARAM_EYE_R_SMILE, "右眼笑眼 EyeR Smile", 0.0, 0.0, 1.0, "Eye"),
        ParameterDef::new(PARAM_EYE_BALL_X, "眼球左右 EyeBall X", -1.0, 0.0, 1.0, "Eye"),
        ParameterDef::new(PARAM_EYE_BALL_Y, "眼球上下 EyeBall Y", -1.0, 0.0, 1.0, "Eye"),
        ParameterDef::new(PARAM_EYE_PUPIL_SCALE, "瞳孔缩放 Pupil Scale", -1.0, 0.0, 1.0, "Eye"),
        ParameterDef::new(PARAM_BROW_L_Y, "左眉上下 BrowL Y", -1.0, 0.0, 1.0, "Brow"),
        ParameterDef::new(PARAM_BROW_R_Y, "右眉上下 BrowR Y", -1.0, 0.0, 1.0, "Brow"),
        ParameterDef::new(PARAM_BROW_L_ANGLE, "左眉倾角 BrowL Angle", -1.0, 0.0, 1.0, "Brow"),
        ParameterDef::new(PARAM_BROW_R_ANGLE, "右眉倾角 BrowR Angle", -1.0, 0.0, 1.0, "Brow"),
        ParameterDef::new(PARAM_CHEEK_BLUSH, "脸颊腮红 Cheek Blush", 0.0, 0.0, 1.0, "Face"),
        ParameterDef::new(PARAM_MOUTH_OPEN_Y, "嘴巴张合 Mouth Open", 0.0, 0.0, 1.0, "Mouth"),
        ParameterDef::new(PARAM_MOUTH_FORM, "嘴型微笑 Mouth Form", -1.0, 0.3, 1.0, "Mouth"),
        ParameterDef::new(PARAM_MOUTH_PUCKER, "嘴型嘟嘴 Mouth Pucker", -1.0, 0.0, 1.0, "Mouth"),
        ParameterDef::new(PARAM_BODY_ANGLE_X, "身体左右 Body X", -15.0, 0.0, 15.0, "Body"),
        ParameterDef::new(PARAM_BODY_ANGLE_Y, "身体上下 Body Y", -15.0, 0.0, 15.0, "Body"),
        ParameterDef::new(PARAM_BODY_ANGLE_Z, "身体摇摆 Body Z", -15.0, 0.0, 15.0, "Body"),
        ParameterDef::new(PARAM_BODY_POS_X, "身体横移 Body Pos X", -1.0, 0.0, 1.0, "Body"),
        ParameterDef::new(PARAM_BODY_POS_Y, "身体轻跳 Body Pos Y", -1.0, 0.0, 1.0, "Body"),
        ParameterDef::new(PARAM_BODY_SCALE, "身体缩放 Body Scale", 0.85, 1.0, 1.15, "Body"),
        ParameterDef::new(PARAM_BREATH, "胸腔呼吸 Breath", 0.0, 0.0, 1.0, "Body"),
        ParameterDef::new(PARAM_ARM_L_SHOULDER, "左肩抬举 ArmL Shoulder", -90.0, 0.0, 120.0, "Limbs"),
        ParameterDef::new(PARAM_ARM_R_SHOULDER, "右肩抬举 ArmR Shoulder", -90.0, 0.0, 120.0, "Limbs"),
        ParameterDef::new(PARAM_ARM_L_ELBOW, "左肘弯曲 ArmL Elbow", -110.0, 0.0, 110.0, "Limbs"),
        ParameterDef::new(PARAM_ARM_R_ELBOW, "右肘弯曲 ArmR Elbow", -110.0, 0.0, 110.0, "Limbs"),
        ParameterDef::new(PARAM_HAIR_FRONT, "前发摆动 Hair Front", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_SIDE_L, "左侧发摆动 Hair Side L", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_SIDE_R, "右侧发摆动 Hair Side R", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_L, "后发左区 Hair Back L", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_C, "后发中区 Hair Back C", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_R, "后发右区 Hair Back R", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_ACCESSORY_SWAY, "发饰弹动 Accessory", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SKIRT_SWAY, "裙摆飘动 Skirt Sway", -1.0, 0.0, 1.0, "Physics"),
    ]
}

fn ep(param_id: &str, value: f32, blend: ExpressionBlend) -> ExpressionParam {
    ExpressionParam {
        param_id: param_id.into(),
        value,
        blend,
    }
}

fn build_default_expressions() -> Vec<ExpressionDef> {
    use ExpressionBlend::*;
    vec![
        ExpressionDef {
            id: "expr_smile".into(),
            name: "温柔微笑".into(),
            fade_in_sec: 0.25,
            fade_out_sec: 0.25,
            params: vec![
                ep(PARAM_MOUTH_FORM, 0.95, Overwrite),
                ep(PARAM_MOUTH_OPEN_Y, 0.35, Overwrite),
                ep(PARAM_EYE_L_SMILE, 0.45, Overwrite),
                ep(PARAM_EYE_R_SMILE, 0.45, Overwrite),
                ep(PARAM_BROW_L_Y, 0.25, Add),
                ep(PARAM_BROW_R_Y, 0.25, Add),
                ep(PARAM_CHEEK_BLUSH, 0.28, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_happy_crescent".into(),
            name: "弯月笑眼".into(),
            fade_in_sec: 0.20,
            fade_out_sec: 0.25,
            params: vec![
                ep(PARAM_EYE_L_OPEN, 0.0, Overwrite),
                ep(PARAM_EYE_R_OPEN, 0.0, Overwrite),
                ep(PARAM_EYE_L_SMILE, 1.0, Overwrite),
                ep(PARAM_EYE_R_SMILE, 1.0, Overwrite),
                ep(PARAM_MOUTH_FORM, 1.0, Overwrite),
                ep(PARAM_MOUTH_OPEN_Y, 0.42, Overwrite),
                ep(PARAM_BROW_L_Y, 0.35, Overwrite),
                ep(PARAM_BROW_R_Y, 0.35, Overwrite),
                ep(PARAM_CHEEK_BLUSH, 0.55, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_wink".into(),
            name: "灵动 Wink".into(),
            fade_in_sec: 0.18,
            fade_out_sec: 0.22,
            params: vec![
                ep(PARAM_EYE_L_OPEN, 0.0, Overwrite),
                ep(PARAM_EYE_L_SMILE, 0.95, Overwrite),
                ep(PARAM_EYE_R_SMILE, 0.35, Overwrite),
                ep(PARAM_MOUTH_FORM, 0.88, Overwrite),
                ep(PARAM_ANGLE_Z, 8.0, Add),
                ep(PARAM_CHEEK_BLUSH, 0.35, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_shy".into(),
            name: "害羞脸红".into(),
            fade_in_sec: 0.28,
            fade_out_sec: 0.30,
            params: vec![
                ep(PARAM_CHEEK_BLUSH, 1.0, Overwrite),
                ep(PARAM_BROW_L_ANGLE, -0.52, Overwrite),
                ep(PARAM_BROW_R_ANGLE, -0.52, Overwrite),
                ep(PARAM_EYE_BALL_X, 0.55, Overwrite),
                ep(PARAM_ANGLE_Z, -8.0, Overwrite),
                ep(PARAM_ANGLE_Y, -10.0, Overwrite),
                ep(PARAM_MOUTH_FORM, 0.15, Overwrite),
                ep(PARAM_MOUTH_PUCKER, 0.28, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_surprised".into(),
            name: "微微惊讶".into(),
            fade_in_sec: 0.15,
            fade_out_sec: 0.25,
            params: vec![
                ep(PARAM_MOUTH_OPEN_Y, 0.85, Overwrite),
                ep(PARAM_MOUTH_FORM, -0.2, Overwrite),
                ep(PARAM_MOUTH_PUCKER, 0.62, Overwrite),
                ep(PARAM_BROW_L_Y, 0.80, Overwrite),
                ep(PARAM_BROW_R_Y, 0.80, Overwrite),
                ep(PARAM_EYE_PUPIL_SCALE, -0.58, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_pout".into(),
            name: "鼓腮嘟嘴".into(),
            fade_in_sec: 0.22,
            fade_out_sec: 0.25,
            params: vec![
                ep(PARAM_MOUTH_PUCKER, 0.88, Overwrite),
                ep(PARAM_MOUTH_FORM, -0.45, Overwrite),
                ep(PARAM_MOUTH_OPEN_Y, 0.0, Overwrite),
                ep(PARAM_BROW_L_ANGLE, -0.35, Overwrite),
                ep(PARAM_BROW_R_ANGLE, -0.35, Overwrite),
                ep(PARAM_BROW_L_Y, -0.25, Overwrite),
                ep(PARAM_BROW_R_Y, -0.25, Overwrite),
                ep(PARAM_CHEEK_BLUSH, 0.55, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_sad".into(),
            name: "委屈落寞".into(),
            fade_in_sec: 0.30,
            fade_out_sec: 0.30,
            params: vec![
                ep(PARAM_BROW_L_ANGLE, -0.85, Overwrite),
                ep(PARAM_BROW_R_ANGLE, -0.85, Overwrite),
                ep(PARAM_BROW_L_Y, -0.32, Overwrite),
                ep(PARAM_BROW_R_Y, -0.32, Overwrite),
                ep(PARAM_EYE_L_OPEN, 0.72, Overwrite),
                ep(PARAM_EYE_R_OPEN, 0.72, Overwrite),
                ep(PARAM_MOUTH_FORM, -0.78, Overwrite),
                ep(PARAM_ANGLE_Y, -9.0, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_focus".into(),
            name: "认真专注".into(),
            fade_in_sec: 0.20,
            fade_out_sec: 0.25,
            params: vec![
                ep(PARAM_BROW_L_ANGLE, 0.45, Overwrite),
                ep(PARAM_BROW_R_ANGLE, 0.45, Overwrite),
                ep(PARAM_BROW_L_Y, -0.22, Overwrite),
                ep(PARAM_BROW_R_Y, -0.22, Overwrite),
                ep(PARAM_EYE_L_OPEN, 0.88, Overwrite),
                ep(PARAM_EYE_R_OPEN, 0.88, Overwrite),
                ep(PARAM_EYE_PUPIL_SCALE, -0.28, Overwrite),
                ep(PARAM_MOUTH_FORM, 0.05, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_sleepy".into(),
            name: "困倦微眯".into(),
            fade_in_sec: 0.35,
            fade_out_sec: 0.35,
            params: vec![
                ep(PARAM_EYE_L_OPEN, 0.28, Overwrite),
                ep(PARAM_EYE_R_OPEN, 0.28, Overwrite),
                ep(PARAM_BROW_L_ANGLE, -0.35, Overwrite),
                ep(PARAM_BROW_R_ANGLE, -0.35, Overwrite),
                ep(PARAM_MOUTH_OPEN_Y, 0.26, Overwrite),
                ep(PARAM_MOUTH_PUCKER, 0.42, Overwrite),
                ep(PARAM_ANGLE_Z, 6.5, Overwrite),
            ],
        },
        ExpressionDef {
            id: "expr_starry".into(),
            name: "星眸心动".into(),
            fade_in_sec: 0.20,
            fade_out_sec: 0.25,
            params: vec![
                ep(PARAM_EYE_PUPIL_SCALE, 0.95, Overwrite),
                ep(PARAM_EYE_L_SMILE, 0.48, Overwrite),
                ep(PARAM_EYE_R_SMILE, 0.48, Overwrite),
                ep(PARAM_BROW_L_Y, 0.45, Overwrite),
                ep(PARAM_BROW_R_Y, 0.45, Overwrite),
                ep(PARAM_MOUTH_FORM, 0.92, Overwrite),
                ep(PARAM_MOUTH_OPEN_Y, 0.32, Overwrite),
                ep(PARAM_CHEEK_BLUSH, 0.68, Overwrite),
            ],
        },
    ]
}

/// 工业标准一键自动绑定入口。
pub fn auto_rig_from_layers(
    layers: &[PsdLayer],
    canvas_width: u32,
    canvas_height: u32,
    options: &AutoRigOptions,
    plugins: Option<&RigPluginHost>,
) -> Result<SoulRigDocument> {
    if canvas_width == 0 || canvas_height == 0 {
        return Err(RigError::AutoRig("canvas dimensions must be positive".into()));
    }

    // 1. 收集热加载插件语义词典与物理预设
    let custom_rules = plugins.map(|h| h.semantic_rules()).unwrap_or_default();
    let (applied_preset_id, preset) = if let Some(ov) = &options.preset_override {
        (Some("inline_override".to_string()), ov.clone())
    } else if let Some(host) = plugins {
        match host.resolve_rig_preset(options.preset_id.as_deref()) {
            Some((id, cfg)) => (Some(id), cfg),
            None => (None, RigPresetConfig::default()),
        }
    } else {
        (None, RigPresetConfig::default())
    };

    // 2. 四语种语义识别 + 应用手工 layer_overrides（直通后续 Deformer/网格/遮罩绑定）
    let mut semantic_matches = classify_layers(layers, canvas_width, &custom_rules);
    let mut layer_visibilities: Vec<bool> = layers.iter().map(|l| l.visible).collect();

    if !options.layer_overrides.is_empty() {
        for (idx, layer) in layers.iter().enumerate() {
            let mesh_id = format!("mesh_{:02}", idx + 1);
            let source_id_key = layer.layer_id.map(|id| id.to_string());
            let found = options
                .layer_overrides
                .get(&mesh_id)
                .or_else(|| {
                    source_id_key
                        .as_deref()
                        .and_then(|k| options.layer_overrides.get(k))
                })
                .or_else(|| options.layer_overrides.get(&layer.name));
            if let Some(ov) = found {
                if let Some(sem) = ov.semantic {
                    semantic_matches[idx].part = sem;
                    semantic_matches[idx].confidence = 1.0;
                    semantic_matches[idx].matched_by = "manual_override".to_string();
                }
                if let Some(side) = ov.side {
                    semantic_matches[idx].part = semantic_matches[idx].part.with_side(side);
                    semantic_matches[idx].matched_by.push_str("+manual_side");
                }
                if let Some(vis) = ov.visible {
                    layer_visibilities[idx] = vis;
                }
            }
        }
    }

    // 3. 估算核心解剖学包围盒（Face / Eyes / Mouth / Body / HairBack / HairSide / HairFront / Accessory）
    let cw = canvas_width as f32;
    let ch = canvas_height as f32;
    let mut part_bounds: HashMap<SemanticPart, RectF> = HashMap::new();
    let mut layer_rects: Vec<Option<RectF>> = Vec::with_capacity(layers.len());

    for (idx, layer) in layers.iter().enumerate() {
        let rect = layer
            .alpha_stats()
            .map(|(x0, y0, x1, y1, _, _, _)| RectF::new(x0, y0, x1, y1));
        layer_rects.push(rect);
        if let Some(r) = rect {
            let sem = semantic_matches[idx].part;
            part_bounds
                .entry(sem)
                .and_modify(|acc| *acc = acc.union(r))
                .or_insert(r);
        }
    }

    let canvas_rect = RectF::new(0.0, 0.0, cw, ch);
    let face_rect = part_bounds
        .get(&SemanticPart::Face)
        .copied()
        .unwrap_or_else(|| RectF::new(cw * 0.28, ch * 0.20, cw * 0.72, ch * 0.60));
    let body_rect = part_bounds
        .get(&SemanticPart::Body)
        .copied()
        .unwrap_or_else(|| RectF::new(cw * 0.18, face_rect.y1, cw * 0.82, ch));
    let neck_rect = part_bounds
        .get(&SemanticPart::Neck)
        .copied()
        .unwrap_or_else(|| RectF::new(face_rect.cx() - 32.0, face_rect.y1 - 12.0, face_rect.cx() + 32.0, body_rect.y0 + 24.0));

    let eyes_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::EyeWhite,
            SemanticPart::EyeWhiteLeft,
            SemanticPart::EyeWhiteRight,
            SemanticPart::EyeLash,
            SemanticPart::EyeLashLeft,
            SemanticPart::EyeLashRight,
        ],
    )
    .unwrap_or_else(|| {
        RectF::new(
            face_rect.x0 + face_rect.width() * 0.16,
            face_rect.y0 + face_rect.height() * 0.34,
            face_rect.x1 - face_rect.width() * 0.16,
            face_rect.y0 + face_rect.height() * 0.56,
        )
    });

    let mouth_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::MouthInterior,
            SemanticPart::MouthLip,
            SemanticPart::Teeth,
            SemanticPart::Tongue,
        ],
    )
    .unwrap_or_else(|| {
        RectF::new(
            face_rect.cx() - face_rect.width() * 0.14,
            face_rect.y0 + face_rect.height() * 0.70,
            face_rect.cx() + face_rect.width() * 0.14,
            face_rect.y0 + face_rect.height() * 0.84,
        )
    });

    let brows_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::Eyebrow,
            SemanticPart::EyebrowLeft,
            SemanticPart::EyebrowRight,
        ],
    )
    .unwrap_or_else(|| {
        RectF::new(
            eyes_rect.x0,
            eyes_rect.y0 - 28.0,
            eyes_rect.x1,
            eyes_rect.y0,
        )
    });

    let hair_front_rect = part_bounds
        .get(&SemanticPart::HairFront)
        .copied()
        .unwrap_or_else(|| RectF::new(face_rect.x0 - 20.0, face_rect.y0 - 60.0, face_rect.x1 + 20.0, eyes_rect.y1));

    let hair_side_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::HairSide,
            SemanticPart::HairSideLeft,
            SemanticPart::HairSideRight,
        ],
    )
    .unwrap_or_else(|| RectF::new(face_rect.x0 - 40.0, face_rect.y0, face_rect.x1 + 40.0, body_rect.y0 + 100.0));

    let hair_back_rect = part_bounds
        .get(&SemanticPart::HairBack)
        .copied()
        .unwrap_or_else(|| RectF::new(face_rect.x0 - 60.0, face_rect.y0 - 70.0, face_rect.x1 + 60.0, ch * 0.94));

    let accessory_rect = part_bounds
        .get(&SemanticPart::Accessory)
        .copied()
        .unwrap_or_else(|| RectF::new(face_rect.x1 - 30.0, face_rect.y0 - 30.0, face_rect.x1 + 50.0, face_rect.y0 + 50.0));

    let head_union = face_rect
        .union(hair_front_rect)
        .union(hair_side_rect)
        .union(hair_back_rect)
        .union(accessory_rect)
        .expand(16.0, 16.0);

    // 探测四肢、裙摆与左右瞳孔精确中心（用于四肢关节锚点、裙摆物理及瞳孔/高光同中心缩放）
    let arm_upper_l_rect = part_bounds.get(&SemanticPart::ArmUpperLeft).copied();
    let arm_forearm_l_rect = part_bounds.get(&SemanticPart::ArmForearmLeft).copied();
    let arm_upper_r_rect = part_bounds.get(&SemanticPart::ArmUpperRight).copied();
    let arm_forearm_r_rect = part_bounds.get(&SemanticPart::ArmForearmRight).copied();
    let skirt_rect = part_bounds.get(&SemanticPart::Skirt).copied();

    let has_left_arm = arm_upper_l_rect.is_some() || arm_forearm_l_rect.is_some();
    let has_right_arm = arm_upper_r_rect.is_some() || arm_forearm_r_rect.is_some();
    let has_skirt = skirt_rect.is_some();
    let has_neck = part_bounds.contains_key(&SemanticPart::Neck);

    // 仅当调用方显式启用工业双态嘴型且图层具备独立 MouthInterior + 细长闭口微笑线 MouthLip 时开启交叉淡出
    let dual_mouth_mode = options.industrial_dual_mouth
        && match (
            part_bounds.get(&SemanticPart::MouthInterior),
            part_bounds.get(&SemanticPart::MouthLip),
        ) {
            (Some(mi), Some(ml)) => ml.height() < mi.height() * 0.78,
            _ => false,
        };

    let iris_l_center = part_bounds
        .get(&SemanticPart::EyeIrisLeft)
        .map(|r| [r.cx(), r.cy()])
        .or_else(|| {
            part_bounds
                .get(&SemanticPart::EyeWhiteLeft)
                .map(|r| [r.cx(), r.cy()])
        });
    let iris_r_center = part_bounds
        .get(&SemanticPart::EyeIrisRight)
        .map(|r| [r.cx(), r.cy()])
        .or_else(|| {
            part_bounds
                .get(&SemanticPart::EyeWhiteRight)
                .map(|r| [r.cx(), r.cy()])
        });

    // 4. 构建 8+ 层拓扑排序 Deformer 树（父节点严格位于子节点之前，零递归无环）
    let turn = preset.head_turn_scale.clamp(0.4, 2.0);
    let hair_amp = preset.hair_amplitude.clamp(0.3, 2.5);
    let acc_amp = preset.accessory_bounce.clamp(0.3, 2.5);
    let breath_amp = preset.breath_amplitude.clamp(0.3, 2.5);

    let mut deformers: Vec<DeformerNode> = Vec::with_capacity(24);

    // Depth 0: deformer_body_pos_scale (全身平移/弹性轻跳/前后缩放根)
    let def_body_pos_scale = build_body_pos_scale_deformer(body_rect, cw, ch);
    deformers.push(def_body_pos_scale);

    // Depth 1: BodyXY (拓宽至 ±15°)
    let def_body_xy = build_body_xy_deformer(canvas_rect.expand(24.0, 24.0));
    deformers.push(def_body_xy);

    // Depth 2: BodyLean (Rotation around lower torso, 拓宽至 ±15°)
    let def_body_lean = DeformerNode {
        id: "def_body_lean".into(),
        name: "BodyLean".into(),
        parent_id: Some("def_body_xy".into()),
        depth: 2,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: [body_rect.cx(), body_rect.y1],
            rest_angle_deg: 0.0,
            rest_scale: [1.0, 1.0],
            key_grid: {
                let mut g = KeyGrid::new(
                    vec![PARAM_BODY_ANGLE_Z.into()],
                    vec![vec![-15.0, 0.0, 15.0]],
                );
                g.insert(
                    vec![0],
                    RotationPose {
                        origin_offset: [0.0, 0.0],
                        angle_deg: -9.5,
                        scale: [1.0, 1.0],
                    },
                );
                g.insert(vec![1], RotationPose::default());
                g.insert(
                    vec![2],
                    RotationPose {
                        origin_offset: [0.0, 0.0],
                        angle_deg: 9.5,
                        scale: [1.0, 1.0],
                    },
                );
                g
            },
            blend_bindings: Vec::new(),
        },
    };
    deformers.push(def_body_lean);

    // Depth 3: BodyZBreath (高斯胸腔呼吸)
    let def_body_breath = build_breath_deformer(
        body_rect.union(neck_rect).expand(30.0, 30.0),
        breath_amp,
    );
    deformers.push(def_body_breath);

    // Depth 4 & 5: 四肢肩→肘关节旋转链（角色左臂在画面右侧、角色右臂在画面左侧）
    if has_left_arm {
        let (sh, el) = build_arm_chain_deformers(
            true,
            arm_upper_l_rect,
            arm_forearm_l_rect,
            body_rect,
        );
        deformers.push(sh);
        deformers.push(el);
    }
    if has_right_arm {
        let (sh, el) = build_arm_chain_deformers(
            false,
            arm_upper_r_rect,
            arm_forearm_r_rect,
            body_rect,
        );
        deformers.push(sh);
        deformers.push(el);
    }

    // Depth 4: 裙摆物理 Warp（腰线钉死不动、下摆弧形摆动与轻微透视翻转）
    if let Some(s_rect) = skirt_rect {
        let def_skirt = build_skirt_sway_deformer(s_rect.expand(14.0, 10.0), hair_amp);
        deformers.push(def_skirt);
    }

    // Depth 4: 颈部柔性跟随 Warp（底部钉死锁骨衣领，顶部藏于下巴后柔和随头微动，转头不断脖）
    if has_neck {
        let def_neck = build_neck_follow_deformer(neck_rect.expand(12.0, 12.0), face_rect, turn);
        deformers.push(def_neck);
    }

    // Depth 4: HeadRotation (绕颈颌交界处歪头)
    let head_pivot = [face_rect.cx(), neck_rect.y0 + neck_rect.height() * 0.25];
    let def_head_rot = DeformerNode {
        id: "def_head_rotation".into(),
        name: "HeadRotation".into(),
        parent_id: Some("def_body_breath".into()),
        depth: 4,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: head_pivot,
            rest_angle_deg: 0.0,
            rest_scale: [1.0, 1.0],
            key_grid: {
                let mut g = KeyGrid::new(
                    vec![PARAM_ANGLE_Z.into()],
                    vec![vec![-30.0, 0.0, 30.0]],
                );
                g.insert(
                    vec![0],
                    RotationPose {
                        origin_offset: [-2.0 * turn, 0.0],
                        angle_deg: -18.0 * turn,
                        scale: [1.0, 1.0],
                    },
                );
                g.insert(vec![1], RotationPose::default());
                g.insert(
                    vec![2],
                    RotationPose {
                        origin_offset: [2.0 * turn, 0.0],
                        angle_deg: 18.0 * turn,
                        scale: [1.0, 1.0],
                    },
                );
                g
            },
            blend_bindings: vec![BlendBinding {
                id: "head_breath_bob".into(),
                param_id: PARAM_BREATH.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(0.0, 1.0),
                delta: RotationPose {
                    origin_offset: [0.0, -2.4 * breath_amp],
                    angle_deg: 0.4 * breath_amp,
                    scale: [0.0, 0.0],
                },
            }],
        },
    };
    deformers.push(def_head_rot);

    // Depth 5: HeadContainer (广角 ±40° 整体头部转头底座)
    let def_head_container = build_head_container_deformer(head_union, face_rect, turn);
    deformers.push(def_head_container);

    // Depth 6: 护眼不塌脸广角 3D 转头 FaceNinePose
    let def_face_nine = build_face_nine_pose_deformer(face_rect.expand(18.0, 18.0), eyes_rect, turn);
    deformers.push(def_face_nine);

    // Depth 6: EyesRoot + Depth 7: IrisPreserve + Depth 8: EyeGaze
    let def_eyes_root = build_eyes_root_deformer(eyes_rect.expand(18.0, 14.0), face_rect, turn);
    deformers.push(def_eyes_root);

    let def_iris_preserve = build_iris_preserve_deformer(eyes_rect.expand(16.0, 14.0), turn);
    deformers.push(def_iris_preserve);

    let def_eye_gaze = build_eye_gaze_deformer(eyes_rect.expand(16.0, 14.0));
    deformers.push(def_eye_gaze);

    // Depth 6: MouthGroup（共享统一 3D 头部球面投影，与下巴/脸颊零漂移且保持自然前景立体视差）
    let def_mouth_group = build_facial_feature_parallax_deformer(
        "def_mouth_group",
        "MouthGroup",
        "def_head_container",
        mouth_rect.expand(16.0, 14.0),
        face_rect,
        1.08,
        turn,
    );
    deformers.push(def_mouth_group);

    // Depth 6: BrowsGroup（共享统一 3D 头部球面投影，与眼眶严格同步）
    let def_brows_group = build_facial_feature_parallax_deformer(
        "def_brows_group",
        "BrowsGroup",
        "def_head_container",
        brows_rect.expand(16.0, 12.0),
        face_rect,
        1.14,
        turn,
    );
    deformers.push(def_brows_group);

    // Depth 6: HairFront / HairSide / HairBack / Accessory
    let def_hair_front = build_hair_front_deformer(
        hair_front_rect.expand(14.0, 14.0),
        face_rect,
        turn,
        hair_amp,
    );
    deformers.push(def_hair_front);

    let def_hair_side = build_hair_side_deformer(
        hair_side_rect.expand(16.0, 16.0),
        face_rect,
        turn,
        hair_amp,
    );
    deformers.push(def_hair_side);

    let def_hair_back = build_hair_back_deformer(
        hair_back_rect.expand(20.0, 18.0),
        face_rect,
        turn,
        hair_amp,
    );
    deformers.push(def_hair_back);

    let def_accessory = build_accessory_deformer(
        accessory_rect.expand(12.0, 12.0),
        face_rect,
        turn,
        acc_amp,
    );
    deformers.push(def_accessory);

    // 5. 生成纹理、网格、LayerMeta、以及网格级闭眼/笑眼/瞳孔缩放/眉角/腮红/张嘴/嘟嘴形变
    let mut textures: Vec<TextureAsset> = Vec::new();
    let mut meshes: Vec<ArtMesh> = Vec::new();
    let mut layer_metas: Vec<LayerMeta> = Vec::new();

    // 记录语义与最近非剪贴基层的 mesh_id，供自动配置 mask_meshes
    let mut eye_white_mesh_ids: HashMap<SemanticPart, String> = HashMap::new();
    let mut mouth_interior_mesh_id: Option<String> = None;
    let mut last_clip_base_mesh_id: Option<String> = None;

    for (idx, layer) in layers.iter().enumerate() {
        let sem_match = &semantic_matches[idx];
        let sem = sem_match.part;
        let mesh_id = format!("mesh_{:02}", idx + 1);
        let tex_id = format!("tex_{:02}", idx + 1);

        let clip_base = if layer.clipping {
            last_clip_base_mesh_id.clone()
        } else {
            last_clip_base_mesh_id = Some(mesh_id.clone());
            None
        };

        let effective_visible = layer_visibilities[idx];

        layer_metas.push(LayerMeta {
            id: mesh_id.clone(),
            name: layer.name.clone(),
            folder_path: layer.folder_path.clone(),
            bounds: layer.bounds(),
            opacity: layer.opacity as f32 / 255.0,
            visible: effective_visible,
            clipping: layer.clipping,
            clip_base_id: clip_base.clone(),
            blend_mode: layer.blend_mode,
            semantic: sem,
            confidence: sem_match.confidence,
            source_layer_id: layer.layer_id,
        });

        if layer.width == 0 || layer.height == 0 || layer.rgba.is_empty() {
            continue;
        }

        // 小五官部件加密网格步长确保抛物线闭眼、弯月笑眼与嘟嘴微笑平滑
        let mut mesh_opt = options.mesh.clone();
        if sem.is_eye_white()
            || sem.is_eye_lash()
            || sem.is_eye_iris()
            || sem.is_eye_highlight()
            || sem.is_eyebrow()
            || matches!(
                sem,
                SemanticPart::MouthInterior
                    | SemanticPart::MouthLip
                    | SemanticPart::Teeth
                    | SemanticPart::Tongue
            )
        {
            mesh_opt.grid_step = mesh_opt.grid_step.min(10.0);
            mesh_opt.simplify_epsilon = mesh_opt.simplify_epsilon.min(1.2);
        }

        let generated = generate_mesh_for_layer(layer, &mesh_opt);
        if generated.indices.is_empty() {
            continue;
        }

        let png_bytes = encode_rgba_png(layer.width, layer.height, &layer.rgba)?;
        textures.push(TextureAsset {
            id: tex_id.clone(),
            name: layer.name.clone(),
            width: layer.width,
            height: layer.height,
            png_bytes,
        });

        // 挂载到拓扑 Deformer 树对应节点
        let parent_deformer_id = Some(
            select_parent_deformer(sem, has_left_arm, has_right_arm, has_skirt, has_neck)
                .to_string(),
        );

        let mut mesh = ArtMesh {
            id: mesh_id.clone(),
            name: layer.name.clone(),
            texture_id: tex_id,
            parent_deformer_id,
            render_group_id: Some(select_render_group(sem).to_string()),
            semantic: sem,
            positions: generated.positions,
            uvs: generated.uvs,
            indices: generated.indices,
            key_grid: KeyGrid::empty(),
            blend_bindings: Vec::new(),
            draw_order: (idx as i32 + 1) * 10,
            draw_order_grid: None,
            opacity: layer.opacity as f32 / 255.0,
            opacity_grid: None,
            multiply_color: [1.0, 1.0, 1.0, 1.0],
            screen_color: [0.0, 0.0, 0.0, 0.0],
            blend_mode: layer.blend_mode,
            mask_meshes: Vec::new(),
            invert_mask: false,
            visible: effective_visible,
        };

        // 登记遮罩基准网格
        if sem.is_eye_white() {
            eye_white_mesh_ids.insert(sem, mesh_id.clone());
        }
        if sem == SemanticPart::MouthInterior {
            mouth_interior_mesh_id = Some(mesh_id.clone());
        }

        // 网格级参数绑定：闭眼、弯月笑眼、瞳孔缩放、眉上下与倾角、腮红、张嘴微笑与嘟嘴
        apply_mesh_level_bindings(
            &mut mesh,
            face_rect,
            eyes_rect,
            mouth_rect,
            iris_l_center,
            iris_r_center,
            options.hide_mouth_interior_when_closed || dual_mouth_mode,
            dual_mouth_mode,
        );

        // 若 PSD 标记了 clipping 且存在明确基层，先记录基层（稍后也会按语义精确补齐眼白/口腔遮罩）
        if layer.clipping {
            if let Some(base_id) = clip_base {
                mesh.mask_meshes.push(base_id);
            }
        }

        meshes.push(mesh);
    }

    // 6. 自动将眼白设为瞳孔/高光的 mask_meshes、将口腔设为牙/舌的 mask_meshes
    for mesh in &mut meshes {
        match mesh.semantic {
            SemanticPart::EyeIrisLeft | SemanticPart::EyeHighlightLeft => {
                if let Some(w_id) = eye_white_mesh_ids
                    .get(&SemanticPart::EyeWhiteLeft)
                    .or_else(|| eye_white_mesh_ids.get(&SemanticPart::EyeWhite))
                {
                    mesh.mask_meshes = vec![w_id.clone()];
                }
            }
            SemanticPart::EyeIrisRight | SemanticPart::EyeHighlightRight => {
                if let Some(w_id) = eye_white_mesh_ids
                    .get(&SemanticPart::EyeWhiteRight)
                    .or_else(|| eye_white_mesh_ids.get(&SemanticPart::EyeWhite))
                {
                    mesh.mask_meshes = vec![w_id.clone()];
                }
            }
            SemanticPart::EyeIris | SemanticPart::EyeHighlight => {
                if let Some(w_id) = eye_white_mesh_ids.get(&SemanticPart::EyeWhite) {
                    mesh.mask_meshes = vec![w_id.clone()];
                } else {
                    let mut whites = Vec::new();
                    if let Some(l) = eye_white_mesh_ids.get(&SemanticPart::EyeWhiteLeft) {
                        whites.push(l.clone());
                    }
                    if let Some(r) = eye_white_mesh_ids.get(&SemanticPart::EyeWhiteRight) {
                        whites.push(r.clone());
                    }
                    if !whites.is_empty() {
                        mesh.mask_meshes = whites;
                    }
                }
            }
            SemanticPart::Teeth | SemanticPart::Tongue => {
                if let Some(m_id) = &mouth_interior_mesh_id {
                    mesh.mask_meshes = vec![m_id.clone()];
                }
            }
            _ => {}
        }
    }

    // 7. 构建 RenderGroup 与多段链式摆锤 PhysicsGroup（叠加 rig_preset 覆盖）
    let render_groups = vec![
        RenderGroup {
            id: "rg_hair_back".into(),
            name: "后发层组".into(),
            mode: RenderGroupMode::PassThrough,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            multiply_color: [1.0; 4],
            screen_color: [0.0; 4],
            draw_order: 10,
            mask_meshes: Vec::new(),
            invert_mask: false,
        },
        RenderGroup {
            id: "rg_body".into(),
            name: "身体层组".into(),
            mode: RenderGroupMode::PassThrough,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            multiply_color: [1.0; 4],
            screen_color: [0.0; 4],
            draw_order: 20,
            mask_meshes: Vec::new(),
            invert_mask: false,
        },
        RenderGroup {
            id: "rg_head".into(),
            name: "头部与五官".into(),
            mode: RenderGroupMode::PassThrough,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            multiply_color: [1.0; 4],
            screen_color: [0.0; 4],
            draw_order: 30,
            mask_meshes: Vec::new(),
            invert_mask: false,
        },
        RenderGroup {
            id: "rg_hair_front".into(),
            name: "前发与发饰".into(),
            mode: RenderGroupMode::PassThrough,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            multiply_color: [1.0; 4],
            screen_color: [0.0; 4],
            draw_order: 40,
            mask_meshes: Vec::new(),
            invert_mask: false,
        },
    ];

    let physics_groups = build_physics_groups(
        face_rect,
        hair_front_rect,
        hair_side_rect,
        hair_back_rect,
        accessory_rect,
        skirt_rect,
        &preset,
    );

    let now = Utc::now().to_rfc3339();
    let mut metadata = BTreeMap::new();
    metadata.insert("generator".into(), serde_json::json!("studio-rig.autorig.v3"));
    if let Some(pid) = applied_preset_id {
        metadata.insert("applied_rig_preset".into(), serde_json::json!(pid));
    }
    metadata.insert(
        "applied_rig_preset_config".into(),
        serde_json::to_value(&preset).unwrap_or(serde_json::Value::Null),
    );

    Ok(SoulRigDocument {
        schema_version: SOULRIG_SCHEMA_VERSION.to_string(),
        id: format!("rig_{}", Uuid::new_v4().simple()),
        name: options.project_name.clone(),
        created_at: now.clone(),
        updated_at: now,
        canvas: CanvasMeta::new(canvas_width, canvas_height),
        textures,
        parameters: build_standard_parameters(),
        deformers,
        meshes,
        render_groups,
        physics_groups,
        expressions: build_default_expressions(),
        behavior: BehaviorConfig::default(),
        layers: layer_metas,
        metadata,
    })
}

fn union_parts(map: &HashMap<SemanticPart, RectF>, parts: &[SemanticPart]) -> Option<RectF> {
    let mut acc: Option<RectF> = None;
    for &p in parts {
        if let Some(&r) = map.get(&p) {
            acc = Some(match acc {
                None => r,
                Some(prev) => prev.union(r),
            });
        }
    }
    acc
}

fn select_parent_deformer(
    sem: SemanticPart,
    has_left_arm: bool,
    has_right_arm: bool,
    has_skirt: bool,
    has_neck: bool,
) -> &'static str {
    match sem {
        SemanticPart::Body | SemanticPart::ArmUpper | SemanticPart::ArmForearm => "def_body_breath",
        SemanticPart::Neck => {
            if has_neck {
                "def_neck_follow"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ArmUpperLeft => {
            if has_left_arm {
                "deformer_arm_l_shoulder"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ArmForearmLeft => {
            if has_left_arm {
                "deformer_arm_l_elbow"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ArmUpperRight => {
            if has_right_arm {
                "deformer_arm_r_shoulder"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ArmForearmRight => {
            if has_right_arm {
                "deformer_arm_r_elbow"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::Skirt => {
            if has_skirt {
                "deformer_skirt_sway"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::Face
        | SemanticPart::Ear
        | SemanticPart::EarLeft
        | SemanticPart::EarRight
        | SemanticPart::Nose
        | SemanticPart::Blush => "def_face_nine_pose",
        SemanticPart::EyeWhite
        | SemanticPart::EyeWhiteLeft
        | SemanticPart::EyeWhiteRight
        | SemanticPart::EyeLash
        | SemanticPart::EyeLashLeft
        | SemanticPart::EyeLashRight => "def_eyes_root",
        SemanticPart::EyeIris
        | SemanticPart::EyeIrisLeft
        | SemanticPart::EyeIrisRight
        | SemanticPart::EyeHighlight
        | SemanticPart::EyeHighlightLeft
        | SemanticPart::EyeHighlightRight => "def_eye_gaze",
        SemanticPart::MouthInterior
        | SemanticPart::Teeth
        | SemanticPart::Tongue
        | SemanticPart::MouthLip => "def_mouth_group",
        SemanticPart::Eyebrow | SemanticPart::EyebrowLeft | SemanticPart::EyebrowRight => {
            "def_brows_group"
        }
        SemanticPart::HairFront => "def_hair_front",
        SemanticPart::HairSide | SemanticPart::HairSideLeft | SemanticPart::HairSideRight => {
            "def_hair_side"
        }
        SemanticPart::HairBack => "def_hair_back",
        SemanticPart::Accessory => "def_accessory",
        SemanticPart::Unknown => "def_head_container",
    }
}

fn select_render_group(sem: SemanticPart) -> &'static str {
    match sem {
        SemanticPart::HairBack => "rg_hair_back",
        SemanticPart::Body
        | SemanticPart::Neck
        | SemanticPart::ArmUpper
        | SemanticPart::ArmUpperLeft
        | SemanticPart::ArmUpperRight
        | SemanticPart::ArmForearm
        | SemanticPart::ArmForearmLeft
        | SemanticPart::ArmForearmRight
        | SemanticPart::Skirt => "rg_body",
        SemanticPart::HairFront
        | SemanticPart::HairSide
        | SemanticPart::HairSideLeft
        | SemanticPart::HairSideRight
        | SemanticPart::Accessory => "rg_hair_front",
        _ => "rg_head",
    }
}

// ============================================================================
// Deformer 构造器
// ============================================================================

/// 广角转头平滑增益曲线：在 `±30°` 内与标准 1:1 对齐，在 `30°..40°` 温和延展防折叠塌脸。
#[inline]
fn wide_angle_x_factor(deg: f32) -> f32 {
    let norm = deg / 30.0;
    let mag = norm.abs();
    let curved = if mag <= 1.0 {
        mag
    } else {
        1.0 + (mag - 1.0) * 0.72
    };
    norm.signum() * curved
}

/// 根部全身位移与缩放 Deformer (`ParamBodyPosX` / `ParamBodyPosY` / `ParamBodyScale`)
fn build_body_pos_scale_deformer(body_rect: RectF, cw: f32, ch: f32) -> DeformerNode {
    let anchor = [body_rect.cx(), body_rect.y1.min(ch * 0.96)];
    let mut scale_grid = KeyGrid::new(vec![PARAM_BODY_SCALE.into()], vec![vec![0.85, 1.0, 1.15]]);
    scale_grid.insert(
        vec![0],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: 0.0,
            scale: [0.85, 0.85],
        },
    );
    scale_grid.insert(vec![1], RotationPose::default());
    scale_grid.insert(
        vec![2],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: 0.0,
            scale: [1.15, 1.15],
        },
    );

    let shift_x = cw * 0.14;
    let shift_y = ch * 0.10;

    DeformerNode {
        id: "deformer_body_pos_scale".into(),
        name: "BodyPosScale".into(),
        parent_id: None,
        depth: 0,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: anchor,
            rest_angle_deg: 0.0,
            rest_scale: [1.0, 1.0],
            key_grid: scale_grid,
            blend_bindings: vec![
                BlendBinding {
                    id: "body_pos_x".into(),
                    param_id: PARAM_BODY_POS_X.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.0, 1.0),
                    delta: RotationPose {
                        origin_offset: [shift_x, 0.0],
                        angle_deg: 0.0,
                        scale: [0.0, 0.0],
                    },
                },
                BlendBinding {
                    id: "body_pos_y".into(),
                    param_id: PARAM_BODY_POS_Y.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.0, 1.0),
                    delta: RotationPose {
                        // 屏幕 Y 向下，ParamBodyPosY > 0 向上轻跳
                        origin_offset: [0.0, -shift_y],
                        angle_deg: 0.0,
                        scale: [0.0, 0.0],
                    },
                },
            ],
        },
    }
}

fn build_body_xy_deformer(rect: RectF) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let mut grid = KeyGrid::new(
        vec![PARAM_BODY_ANGLE_X.into(), PARAM_BODY_ANGLE_Y.into()],
        vec![vec![-15.0, 0.0, 15.0], vec![-15.0, 0.0, 15.0]],
    );

    for (ix, &bx) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
        for (iy, &by) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                // 底部锚定（r == rows-1），上半身向左右/上下轻移
                let weight_y = 1.0 - (r as f32 / (rows - 1) as f32);
                for c in 0..cols {
                    let p = &mut pts[r * cols + c];
                    p[0] += bx * 21.0 * weight_y;
                    p[1] -= by * 12.0 * weight_y;
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: "def_body_xy".into(),
        name: "BodyXY".into(),
        parent_id: Some("deformer_body_pos_scale".into()),
        depth: 1,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

/// 高斯胸腔呼吸 Deformer
fn build_breath_deformer(rect: RectF, amp: f32) -> DeformerNode {
    let cols = 3;
    let rows = 4;
    let rest = make_rect_grid(rect, cols, rows);
    let chest_cx = rect.cx();
    let chest_cy = rect.y0 + rect.height() * 0.34;
    let sx = (rect.width() * 0.42).max(20.0);
    let sy = (rect.height() * 0.30).max(20.0);

    let mut inhale = rest.clone();
    for p in &mut inhale {
        let dx = p[0] - chest_cx;
        let dy = p[1] - chest_cy;
        let gauss = (-((dx * dx) / (2.0 * sx * sx) + (dy * dy) / (2.0 * sy * sy))).exp();
        // 吸气时胸肩轻柔上抬 + 微弱舒张
        p[0] += dx * 0.022 * gauss * amp;
        p[1] -= 5.2 * gauss * amp;
    }

    let mut grid = KeyGrid::new(vec![PARAM_BREATH.into()], vec![vec![0.0, 1.0]]);
    grid.insert(vec![0], rest.clone());
    grid.insert(vec![1], inhale);

    DeformerNode {
        id: "def_body_breath".into(),
        name: "BodyZBreath".into(),
        parent_id: Some("def_body_lean".into()),
        depth: 3,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

/// 构建单侧四肢肩→肘刚性旋转关节链。
///
/// 运动方向直觉约定（画布 X 向右、Y 向下，角色左臂在画面右侧、角色右臂在画面左侧）：
/// - `ParamArm*Shoulder > 0`：向外上方抬起（左臂逆时针 `angle_deg < 0`，右臂顺时针 `angle_deg > 0`）；
/// - `ParamArm*Elbow > 0`：朝身体内侧/脸颊方向弯曲收拢（左肘顺时针 `angle_deg > 0`，右肘逆时针 `angle_deg < 0`）。
fn build_arm_chain_deformers(
    is_char_left: bool,
    upper_rect: Option<RectF>,
    forearm_rect: Option<RectF>,
    body_rect: RectF,
) -> (DeformerNode, DeformerNode) {
    let fallback_upper = if is_char_left {
        RectF::new(
            body_rect.x1 - body_rect.width() * 0.22,
            body_rect.y0 + body_rect.height() * 0.05,
            body_rect.x1 + body_rect.width() * 0.08,
            body_rect.y0 + body_rect.height() * 0.48,
        )
    } else {
        RectF::new(
            body_rect.x0 - body_rect.width() * 0.08,
            body_rect.y0 + body_rect.height() * 0.05,
            body_rect.x0 + body_rect.width() * 0.22,
            body_rect.y0 + body_rect.height() * 0.48,
        )
    };
    let u_rect = upper_rect.unwrap_or(fallback_upper);

    // 肩峰锚点：上臂顶内侧（紧贴躯干肩窝）
    let shoulder_pivot = if is_char_left {
        [
            u_rect.x0 + u_rect.width() * 0.24,
            u_rect.y0 + u_rect.height() * 0.14,
        ]
    } else {
        [
            u_rect.x1 - u_rect.width() * 0.24,
            u_rect.y0 + u_rect.height() * 0.14,
        ]
    };

    // 肘部锚点：上臂与前臂交界中心
    let elbow_pivot = match (upper_rect, forearm_rect) {
        (Some(u), Some(f)) => {
            let ov_x0 = u.x0.max(f.x0);
            let ov_x1 = u.x1.min(f.x1);
            let ex = if ov_x1 > ov_x0 {
                (ov_x0 + ov_x1) * 0.5
            } else {
                (u.cx() + f.cx()) * 0.5
            };
            let ey = (u.y1 + f.y0) * 0.5;
            [ex, ey]
        }
        (Some(u), None) => [u.cx(), u.y1 - u.height() * 0.08],
        (None, Some(f)) => [f.cx(), f.y0 + f.height() * 0.10],
        (None, None) => [u_rect.cx(), u_rect.y1],
    };

    let (sh_id, sh_name, sh_param, el_id, el_name, el_param) = if is_char_left {
        (
            "deformer_arm_l_shoulder",
            "ArmLShoulder",
            PARAM_ARM_L_SHOULDER,
            "deformer_arm_l_elbow",
            "ArmLElbow",
            PARAM_ARM_L_ELBOW,
        )
    } else {
        (
            "deformer_arm_r_shoulder",
            "ArmRShoulder",
            PARAM_ARM_R_SHOULDER,
            "deformer_arm_r_elbow",
            "ArmRElbow",
            PARAM_ARM_R_ELBOW,
        )
    };

    // 角色左臂（画面右侧）向外上抬为逆时针 (-deg)，右臂（画面左侧）为顺时针 (+deg)
    let sh_sign = if is_char_left { -1.0f32 } else { 1.0f32 };
    let mut sh_grid = KeyGrid::new(vec![sh_param.into()], vec![vec![-90.0, 0.0, 120.0]]);
    sh_grid.insert(
        vec![0],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: -90.0 * sh_sign,
            scale: [1.0, 1.0],
        },
    );
    sh_grid.insert(vec![1], RotationPose::default());
    sh_grid.insert(
        vec![2],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: 120.0 * sh_sign,
            scale: [1.0, 1.0],
        },
    );

    // 肘部正向弯曲朝身体内侧收拢：左肘顺时针 (+deg)，右肘逆时针 (-deg)
    let el_sign = if is_char_left { 1.0f32 } else { -1.0f32 };
    let mut el_grid = KeyGrid::new(vec![el_param.into()], vec![vec![-110.0, 0.0, 110.0]]);
    el_grid.insert(
        vec![0],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: -110.0 * el_sign,
            scale: [1.0, 1.0],
        },
    );
    el_grid.insert(vec![1], RotationPose::default());
    el_grid.insert(
        vec![2],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: 110.0 * el_sign,
            scale: [1.0, 1.0],
        },
    );

    let shoulder = DeformerNode {
        id: sh_id.into(),
        name: sh_name.into(),
        parent_id: Some("def_body_breath".into()),
        depth: 4,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: shoulder_pivot,
            rest_angle_deg: 0.0,
            rest_scale: [1.0, 1.0],
            key_grid: sh_grid,
            blend_bindings: Vec::new(),
        },
    };

    let elbow = DeformerNode {
        id: el_id.into(),
        name: el_name.into(),
        parent_id: Some(sh_id.into()),
        depth: 5,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: elbow_pivot,
            rest_angle_deg: 0.0,
            rest_scale: [1.0, 1.0],
            key_grid: el_grid,
            blend_bindings: Vec::new(),
        },
    };

    (shoulder, elbow)
}

/// 裙摆物理 Warp Deformer（顶部腰线钉死不动、下摆随 `ParamSkirtSway` 与 `ParamBodyAngleX` 弧形飘摆）
fn build_skirt_sway_deformer(rect: RectF, amp: f32) -> DeformerNode {
    let cols = 5;
    let rows = 4;
    let rest = make_rect_grid(rect, cols, rows);
    let len_h = rect.height().max(48.0);

    // BodyAngleX 联动：腰线 r==0 钉死不动，下摆轻微弧形透视展开
    let mut grid = KeyGrid::new(vec![PARAM_BODY_ANGLE_X.into()], vec![vec![-15.0, 0.0, 15.0]]);
    for (ix, &bx) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
        let mut pts = rest.clone();
        for r in 0..rows {
            let t = r as f32 / (rows - 1) as f32;
            let curve = t.powf(1.55);
            for c in 0..cols {
                let u = c as f32 / (cols - 1) as f32 - 0.5;
                let p = &mut pts[r * cols + c];
                if r > 0 {
                    p[0] += bx * 14.0 * curve + bx.abs() * u * 10.0 * curve;
                    p[1] -= bx * u * 5.0 * curve;
                }
            }
        }
        grid.insert(vec![ix], pts);
    }

    // ParamSkirtSway 二级物理弧形飘摆与轻微透视翻转（腰线 r==0 严格零位移）
    let sway_px = 34.0 * amp;
    let mut sway_delta = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 1..rows {
        let t = r as f32 / (rows - 1) as f32;
        let curve = t.powf(1.65);
        let dx_base = sway_px * curve;
        let dy_arc = -0.36 * (dx_base * dx_base) / len_h;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32 - 0.5;
            // 随摆向产生微弱前缘抬升/后缘压低透视感
            let persp_y = -u * 7.5 * curve;
            sway_delta[r * cols + c] = [dx_base * (1.0 + 0.14 * u.abs()), dy_arc + persp_y];
        }
    }

    DeformerNode {
        id: "deformer_skirt_sway".into(),
        name: "SkirtSway".into(),
        parent_id: Some("def_body_breath".into()),
        depth: 4,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![BlendBinding {
                id: "skirt_physics_sway".into(),
                param_id: PARAM_SKIRT_SWAY.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.35, 1.35),
                delta: sway_delta,
            }],
        },
    }
}

/// SoulRig v3 共享 3D 头部球面透视投影基准：
/// 让脸颊、眼眶、眉毛、嘴巴、前刘海、侧发发根、月蝶发饰与后发全部服从同一套三维椭球旋转几何，
/// 彻底消除 ±40° 广角转头时各图层「按不同公式各自漂移」导致的碎裂与错位！
#[inline]
fn project_head_sphere(
    p: Point2,
    face_rect: RectF,
    z_depth: f32,
    ax: f32,
    ay: f32,
    turn: f32,
    edge_damp_strength: f32,
) -> Point2 {
    let cx = face_rect.cx();
    let cy = face_rect.cy();
    let rx = (face_rect.width() * 0.52).max(20.0);
    let ry = (face_rect.height() * 0.54).max(20.0);

    let u = (p[0] - cx) / rx;
    let v = (p[1] - cy) / ry;

    let yaw = ax * 0.19 * turn;
    let pitch = ay * 0.145 * turn;

    // 统一 3D 球面旋转：先绕 X (pitch)，再绕 Y (yaw)
    let y1 = v * pitch.cos() - z_depth * pitch.sin();
    let z1 = v * pitch.sin() + z_depth * pitch.cos();
    let x2 = u * yaw.cos() + z1 * yaw.sin();

    // 对宽出脸部边界的外围控制点平滑衰减边缘形变，防止网格反转折叠
    let u_clamped = u.abs().min(1.35);
    let v_clamped = v.abs().min(1.35);
    let edge_damp_x = (1.0 - edge_damp_strength * u_clamped.powi(3) * 0.45).clamp(0.42, 1.0);
    let edge_damp_y = (1.0 - edge_damp_strength * v_clamped.powi(3) * 0.35).clamp(0.50, 1.0);

    let new_u = u + (x2 - u) * edge_damp_x;
    let new_v = v + (y1 - v) * edge_damp_y;
    [cx + new_u * rx, cy + new_v * ry]
}

/// 颈部柔性跟随 Warp（Depth 4，挂于 `def_body_breath` 下）：
/// 底部锚死在锁骨与衣领上，顶部藏于下巴背后随头部转角柔和微动，大角度转头绝不断脖。
fn build_neck_follow_deformer(rect: RectF, face_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 3;
    let rows = 4;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, 0.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );
    let shift_x = face_rect.width() * 0.036 * turn;
    let shift_y = face_rect.height() * 0.022 * turn;

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                // r = 0（下巴背后顶缘）跟随 100%，r = rows - 1（锁骨底缘）严格 0 位移
                let top_w = (1.0 - r as f32 / (rows - 1) as f32).powf(1.45);
                for c in 0..cols {
                    let p = &mut pts[r * cols + c];
                    p[0] += ax * shift_x * top_w;
                    p[1] -= ay * shift_y * top_w;
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    // 歪头时颈部顶端同步轻微侧摆
    let tilt_dx = face_rect.width() * 0.028 * turn;
    let mut tilt_delta = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 0..rows {
        let top_w = (1.0 - r as f32 / (rows - 1) as f32).powf(1.45);
        for c in 0..cols {
            tilt_delta[r * cols + c] = [tilt_dx * top_w, 0.0];
        }
    }

    DeformerNode {
        id: "def_neck_follow".into(),
        name: "NeckFollow".into(),
        parent_id: Some("def_body_breath".into()),
        depth: 4,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![BlendBinding {
                id: "neck_tilt_follow".into(),
                param_id: PARAM_ANGLE_Z.into(),
                ref_value: 0.0,
                peak_value: 30.0,
                limit: BlendLimit::new(-1.0, 1.0),
                delta: tilt_delta,
            }],
        },
    }
}

fn build_head_container_deformer(rect: RectF, face_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );
    let shift_x = face_rect.width() * 0.030 * turn;
    let shift_y = face_rect.height() * 0.028 * turn;

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                let vr = r as f32 / (rows - 1) as f32 - 0.5;
                for c in 0..cols {
                    let ur = c as f32 / (cols - 1) as f32 - 0.5;
                    let p = &mut pts[r * cols + c];
                    p[0] += ax * shift_x - ax * ay * 2.2 * vr * turn;
                    p[1] -= ay * shift_y + ax * ur * 2.8 * turn;
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: "def_head_container".into(),
        name: "HeadContainer".into(),
        parent_id: Some("def_head_rotation".into()),
        depth: 5,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

/// 护眼不塌脸广角 ±40° 伪 3D 转头（SoulRig v3：与五官/前发/侧发完全同源的 3D 半椭球曲面）：
fn build_face_nine_pose_deformer(rect: RectF, eyes_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 5;
    let rows = 5;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );

    let cx = rect.cx();
    let cy = rect.cy();
    let rx = (rect.width() * 0.52).max(20.0);
    let ry = (rect.height() * 0.54).max(20.0);
    let eye_band_y = (eyes_rect.cy() - cy) / ry;

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        let wide_extra = ((deg_x.abs() - 30.0) / 10.0).clamp(0.0, 1.0);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                let u = ((p[0] - cx) / rx).clamp(-1.0, 1.0);
                let v = ((p[1] - cy) / ry).clamp(-1.0, 1.0);
                let z_base = (1.0 - 0.62 * u * u - 0.52 * v * v).max(0.08).sqrt() * 0.78;
                let eye_prox = (-((v - eye_band_y) / 0.30).powi(2)).exp();
                let flat_strength = 0.14 + 0.08 * wide_extra;
                let z = z_base * (1.0 - flat_strength * eye_prox) + 0.78 * flat_strength * eye_prox;
                *p = project_head_sphere(*p, rect, z, ax, ay, turn, 0.52 + 0.15 * wide_extra);
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: "def_face_nine_pose".into(),
        name: "FaceNinePose".into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

/// 眼部视差根 Deformer（SoulRig v3：与 FaceNinePose 共享同一 3D 球面投影，眼白/睫毛/虹膜严格贴脸零错位！）
fn build_eyes_root_deformer(rect: RectF, face_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 5;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );

    let cx = face_rect.cx();
    let rx = (face_rect.width() * 0.52).max(20.0);
    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                let u = ((p[0] - cx) / rx).clamp(-1.0, 1.0);
                // 位于脸颊表面前方 3D 凸面深度 z≈1.14，保持清晰立体前景视差且远侧眼自然收窄不越出脸颊！
                let z_eye = (1.0 - 0.32 * u * u).max(0.62).sqrt() * 1.12 + 0.08;
                *p = project_head_sphere(*p, face_rect, z_eye, ax, ay, turn, 0.14);
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: "def_eyes_root".into(),
        name: "EyesRoot".into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

/// 瞳孔保形 Deformer（SoulRig v3 修复：严禁绕鼻梁中心向外拉伸两眼间距！
/// 保持与 `def_eyes_root` 及 `Eye_White` 100% 零偏移同步，彻底根治 35° 转头右眼瞳孔脱框！）
fn build_iris_preserve_deformer(rect: RectF, _turn: f32) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, 0.0, 40.0];
    let mut grid = KeyGrid::new(vec![PARAM_ANGLE_X.into()], vec![x_axis.clone()]);
    for ix in 0..x_axis.len() {
        grid.insert(vec![ix], rest.clone());
    }

    DeformerNode {
        id: "def_iris_preserve".into(),
        name: "IrisPreserve".into(),
        parent_id: Some("def_eyes_root".into()),
        depth: 7,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

/// 眼球视线跟随 Deformer (`ParamEyeBallX/Y`，按单眼眶尺寸严格限幅，配合 Eye_White Clipping Mask 永不脱框)
fn build_eye_gaze_deformer(rect: RectF) -> DeformerNode {
    let cols = 2;
    let rows = 2;
    let rest = make_rect_grid(rect, cols, rows);
    // 估算单眼宽度（约双眼总宽 30%），将视线移动控制在眼白安全区间内
    let single_eye_w = (rect.width() * 0.30).max(20.0);
    let range_x = (single_eye_w * 0.14).clamp(4.0, 11.0);
    let range_y = (rect.height() * 0.14).clamp(3.0, 8.5);

    let mut grid = KeyGrid::new(
        vec![PARAM_EYE_BALL_X.into(), PARAM_EYE_BALL_Y.into()],
        vec![vec![-1.0, 0.0, 1.0], vec![-1.0, 0.0, 1.0]],
    );
    for (ix, &gx) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
        for (iy, &gy) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                p[0] += gx * range_x;
                p[1] -= gy * range_y; // +1 向上看（屏幕 Y 减小）
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: "def_eye_gaze".into(),
        name: "EyeGaze".into(),
        parent_id: Some("def_iris_preserve".into()),
        depth: 8,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

fn build_facial_feature_parallax_deformer(
    id: &str,
    name: &str,
    parent_id: &str,
    rect: RectF,
    face_rect: RectF,
    z_depth: f32,
    turn: f32,
) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                *p = project_head_sphere(*p, face_rect, z_depth, ax, ay, turn, 0.22);
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: id.into(),
        name: name.into(),
        parent_id: Some(parent_id.into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: Vec::new(),
        },
    }
}

/// 前发刘海 Deformer（SoulRig v3：与头顶和眉眼共享统一 3D 球面投影 + 物理弧长弯曲 `ParamHairFront`）
fn build_hair_front_deformer(rect: RectF, face_rect: RectF, turn: f32, hair_amp: f32) -> DeformerNode {
    let cols = 5;
    let rows = 4;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                let t = r as f32 / (rows - 1) as f32;
                // 头顶冠部 z=0.90（稳贴头皮），额前发梢 z=1.20（恰在眉眼正前方形成柔和 3D 立体纵深！）
                let z = 0.90 + 0.30 * t;
                for c in 0..cols {
                    let p = &mut pts[r * cols + c];
                    *p = project_head_sphere(*p, face_rect, z, ax, ay, turn, 0.24);
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    // 物理弧长弯曲：头顶钉死(t=0)，发梢柔韧摆动且弧长保持
    let sway_px = 16.0 * hair_amp;
    let len_h = rect.height().max(40.0);
    let mut delta_pos = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let dx = sway_px * t.powf(1.65);
        let dy = -0.45 * (dx * dx) / len_h;
        for c in 0..cols {
            delta_pos[r * cols + c] = [dx, dy];
        }
    }

    DeformerNode {
        id: "def_hair_front".into(),
        name: "HairFront".into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![BlendBinding {
                id: "hair_front_sway".into(),
                param_id: PARAM_HAIR_FRONT.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.35, 1.35),
                delta: delta_pos,
            }],
        },
    }
}

/// 侧发 Deformer（SoulRig v3：太阳穴发根与前发严格共享 3D 球面锁死零断层，发梢按重力平滑垂落胸前！）
fn build_hair_side_deformer(rect: RectF, face_rect: RectF, turn: f32, hair_amp: f32) -> DeformerNode {
    let cols = 5;
    let rows = 5;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                let t = r as f32 / (rows - 1) as f32;
                // 顶部发根(t=0)与前发/太阳穴同一球面深度 z=1.04，彻底消灭转头撕裂；
                // 向下垂落至锁骨/胸前(t=1)柔和过渡至 z=0.44（重力下垂感！）
                let z = 1.04 * (1.0 - t) + 0.44 * t;
                for c in 0..cols {
                    let p = &mut pts[r * cols + c];
                    *p = project_head_sphere(*p, face_rect, z, ax, ay, turn, 0.32);
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    // L/R 独立区域权重（角色左在画面右 u > 0.5；角色右在画面左 u < 0.5）
    let sway_px = 26.0 * hair_amp;
    let len_h = rect.height().max(60.0);
    let mut delta_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut delta_r = vec![[0.0f32, 0.0f32]; cols * rows];

    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let dx_base = sway_px * t.powf(1.7);
        let dy_base = -0.45 * (dx_base * dx_base) / len_h;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32;
            let wl = ((u - 0.35) / 0.30).clamp(0.0, 1.0);
            let wr = ((0.65 - u) / 0.30).clamp(0.0, 1.0);
            delta_l[r * cols + c] = [dx_base * wl, dy_base * wl];
            delta_r[r * cols + c] = [dx_base * wr, dy_base * wr];
        }
    }

    DeformerNode {
        id: "def_hair_side".into(),
        name: "HairSide".into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![
                BlendBinding {
                    id: "hair_side_l_sway".into(),
                    param_id: PARAM_HAIR_SIDE_L.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.35, 1.35),
                    delta: delta_l,
                },
                BlendBinding {
                    id: "hair_side_r_sway".into(),
                    param_id: PARAM_HAIR_SIDE_R.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.35, 1.35),
                    delta: delta_r,
                },
            ],
        },
    }
}

/// 后发 Deformer（SoulRig v3：顶部冠点跟头顶球面衔接，中下部反向视差立体摆动，配合实心无洞后发零露白）
fn build_hair_back_deformer(rect: RectF, face_rect: RectF, turn: f32, hair_amp: f32) -> DeformerNode {
    let cols = 5;
    let rows = 5;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );
    let back_shift_x = -face_rect.width() * 0.095 * turn;
    let back_shift_y = -face_rect.height() * 0.055 * turn;

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        let wide_extra = ((deg_x.abs() - 30.0) / 10.0).clamp(0.0, 1.0);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                let t = r as f32 / (rows - 1) as f32;
                // r = 0 顶部发冠微跟头部不脱壳，r > 0 柔和反向视差体现 3D 脑后景深
                let rev_w = 0.45 + 0.55 * (1.0 - t).powf(0.8);
                for c in 0..cols {
                    let u = c as f32 / (cols - 1) as f32 - 0.5;
                    let p = &mut pts[r * cols + c];
                    let anti_gap_expand =
                        ax.abs() * u * rect.width() * (0.03 + 0.02 * wide_extra) * turn;
                    p[0] += ax * back_shift_x * rev_w * 0.42 + anti_gap_expand;
                    p[1] -= ay * back_shift_y * rev_w * 0.42;
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    // L / C / R 三区平滑分区权重，叠加无接缝且自然错相波动
    let sway_px = 38.0 * hair_amp;
    let len_h = rect.height().max(80.0);
    let mut delta_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut delta_c = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut delta_r = vec![[0.0f32, 0.0f32]; cols * rows];

    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let dx_base = sway_px * t.powf(1.75);
        let dy_base = -0.42 * (dx_base * dx_base) / len_h;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32;
            let wr = (1.0 - u * 2.0).clamp(0.0, 1.0);
            let wl = ((u - 0.5) * 2.0).clamp(0.0, 1.0);
            let wc = (1.0 - (u - 0.5).abs() * 2.0).clamp(0.0, 1.0);
            delta_l[r * cols + c] = [dx_base * wl, dy_base * wl];
            delta_c[r * cols + c] = [dx_base * wc, dy_base * wc];
            delta_r[r * cols + c] = [dx_base * wr, dy_base * wr];
        }
    }

    DeformerNode {
        id: "def_hair_back".into(),
        name: "HairBack".into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![
                BlendBinding {
                    id: "hair_back_l_sway".into(),
                    param_id: PARAM_HAIR_BACK_L.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: delta_l,
                },
                BlendBinding {
                    id: "hair_back_c_sway".into(),
                    param_id: PARAM_HAIR_BACK_C.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: delta_c,
                },
                BlendBinding {
                    id: "hair_back_r_sway".into(),
                    param_id: PARAM_HAIR_BACK_R.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: delta_r,
                },
            ],
        },
    }
}

/// 发饰 Deformer（SoulRig v3：与前发/侧发共享统一 3D 球面位置贴死发丝 + 双翼轻弹 `ParamAccessorySway`）
fn build_accessory_deformer(rect: RectF, face_rect: RectF, turn: f32, acc_amp: f32) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-40.0, -20.0, 0.0, 20.0, 40.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                *p = project_head_sphere(*p, face_rect, 1.12, ax, ay, turn, 0.26);
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    let cx = rect.cx();
    let cy = rect.cy();
    let mut delta = vec![[0.0f32, 0.0f32]; cols * rows];
    for (i, p) in rest.iter().enumerate() {
        let u = (p[0] - cx) / (rect.width() * 0.5);
        let v = (p[1] - cy) / (rect.height() * 0.5);
        let wing = u.abs();
        delta[i] = [
            (7.5 * wing + 4.5 * (1.0 - v) * 0.5) * acc_amp,
            (-6.0 * wing - 2.5 * u) * acc_amp,
        ];
    }

    DeformerNode {
        id: "def_accessory".into(),
        name: "Accessory".into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![BlendBinding {
                id: "accessory_bounce".into(),
                param_id: PARAM_ACCESSORY_SWAY.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.3, 1.3),
                delta,
            }],
        },
    }
}

// ============================================================================
// 网格级形变绑定：饱满微拱闭眼（2.4px 残厚）、弯月笑眼、瞳孔缩放、眉角、腮红、张嘴微笑与嘟嘴
// ============================================================================

fn apply_mesh_level_bindings(
    mesh: &mut ArtMesh,
    face_rect: RectF,
    eyes_rect: RectF,
    mouth_rect: RectF,
    iris_l_center: Option<Point2>,
    iris_r_center: Option<Point2>,
    hide_mouth_interior_when_closed: bool,
    dual_mouth_mode: bool,
) {
    let face_cx = face_rect.cx();
    match mesh.semantic {
        SemanticPart::EyeWhiteLeft | SemanticPart::EyeLashLeft => {
            bind_single_eye_parabolic_close(mesh, PARAM_EYE_L_OPEN, mesh.semantic.is_eye_white());
            bind_single_eye_smile_crescent(mesh, PARAM_EYE_L_SMILE);
        }
        SemanticPart::EyeWhiteRight | SemanticPart::EyeLashRight => {
            bind_single_eye_parabolic_close(mesh, PARAM_EYE_R_OPEN, mesh.semantic.is_eye_white());
            bind_single_eye_smile_crescent(mesh, PARAM_EYE_R_SMILE);
        }
        SemanticPart::EyeWhite | SemanticPart::EyeLash => {
            bind_bilateral_eye_parabolic_close(mesh, face_cx, mesh.semantic.is_eye_white());
            bind_bilateral_eye_smile_crescent(mesh, face_cx);
        }
        SemanticPart::EyeIrisLeft | SemanticPart::EyeHighlightLeft => {
            bind_single_pupil_scale(mesh, iris_l_center);
        }
        SemanticPart::EyeIrisRight | SemanticPart::EyeHighlightRight => {
            bind_single_pupil_scale(mesh, iris_r_center);
        }
        SemanticPart::EyeIris | SemanticPart::EyeHighlight => {
            bind_bilateral_pupil_scale(mesh, face_cx, iris_l_center, iris_r_center);
        }
        SemanticPart::MouthInterior => {
            bind_mouth_open_and_smile(
                mesh,
                mouth_rect,
                true,
                hide_mouth_interior_when_closed,
                dual_mouth_mode,
            );
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::MouthLip => {
            if dual_mouth_mode {
                bind_closed_smile_lip_crossfade(mesh, mouth_rect);
            } else {
                bind_mouth_open_and_smile(mesh, mouth_rect, false, false, false);
            }
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::Teeth => {
            bind_mouth_inner_part(mesh, mouth_rect, -2.5);
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::Tongue => {
            bind_mouth_inner_part(mesh, mouth_rect, 2.5);
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::EyebrowLeft => {
            bind_single_brow_move(mesh, PARAM_BROW_L_Y, eyes_rect.height());
            bind_single_brow_angle(mesh, PARAM_BROW_L_ANGLE, true);
        }
        SemanticPart::EyebrowRight => {
            bind_single_brow_move(mesh, PARAM_BROW_R_Y, eyes_rect.height());
            bind_single_brow_angle(mesh, PARAM_BROW_R_ANGLE, false);
        }
        SemanticPart::Eyebrow => {
            bind_bilateral_brow_move(mesh, face_cx, eyes_rect.height());
            bind_bilateral_brow_angle(mesh, face_cx);
        }
        SemanticPart::Blush => {
            bind_cheek_blush_opacity(mesh);
        }
        _ => {}
    }
}

/// 计算单眼顶点集合在闭合态（保留 2.4px 饱满残厚并轻微拱弧）的抛物线收拢位置
fn compute_eye_closed_positions(
    positions: &[Point2],
    predicate: impl Fn(Point2) -> bool,
) -> Vec<Point2> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &p in positions {
        if predicate(p) {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }
    if !min_x.is_finite() || max_y - min_y < 1.5 {
        return positions.to_vec();
    }

    let cx = (min_x + max_x) * 0.5;
    let half_w = ((max_x - min_x) * 0.5).max(4.0);
    let height = (max_y - min_y).max(2.0);
    // 上眼睑下压为主：闭合基准线位于眼高 64% 偏下处
    let y_close = min_y + height * 0.64;
    // 分辨率自适应残厚：标准画布(eye height <= 52px)维持 1.2px(总残厚 ~4.8px 紧致贴合)；
    // 2K 高清画布(eye height > 52px)平滑加厚至 2.4..3.8px，缩图渲染时弯月闭合睫毛依旧漆黑饱满不断线！
    let min_half_thick = if height > 52.0 {
        (height * 0.056).clamp(2.2, 3.8)
    } else {
        1.2f32
    };

    let mut out = positions.to_vec();
    for p in &mut out {
        if !predicate(*p) {
            continue;
        }
        let nx = ((p[0] - cx) / half_w).clamp(-1.0, 1.0);
        // 轻微向上柔和拱弧曲线：中间微拱、眼角顺滑收口
        let arch = if height > 52.0 {
            (height * 0.075).clamp(2.4, 4.6)
        } else {
            (height * 0.068).clamp(1.6, 3.0)
        } * (1.0 - nx * nx);
        let target_line = y_close - arch;
        // 将原有垂直坐标按比例压缩至 `±min_half_thick`
        let rel = ((p[1] - min_y) / height) * 2.0 - 1.0; // -1..+1
        p[1] = target_line + rel * min_half_thick;
    }
    out
}

/// 计算单眼弯月笑眼变形增量（中间上拱、下眼睑托起、眼角微挑）
fn compute_eye_smile_delta(
    positions: &[Point2],
    predicate: impl Fn(Point2) -> bool,
) -> Vec<Point2> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &p in positions {
        if predicate(p) {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }
    if !min_x.is_finite() || max_y - min_y < 1.5 {
        return vec![[0.0, 0.0]; positions.len()];
    }

    let cx = (min_x + max_x) * 0.5;
    let half_w = ((max_x - min_x) * 0.5).max(4.0);
    let height = (max_y - min_y).max(2.0);
    let arch_amp = (height * 0.22).clamp(4.5, 10.5);
    let lower_amp = (height * 0.26).clamp(5.0, 12.0);
    let corner_amp = (height * 0.05).clamp(1.0, 2.4);

    positions
        .iter()
        .map(|&p| {
            if !predicate(p) {
                return [0.0, 0.0];
            }
            let nx = ((p[0] - cx) / half_w).clamp(-1.0, 1.0);
            let ny = ((p[1] - min_y) / height).clamp(0.0, 1.0);
            let arch_up = -arch_amp * (1.0 - nx * nx);
            let lower_lift = if ny > 0.45 {
                -lower_amp * ((ny - 0.45) / 0.55) * (1.0 - 0.55 * nx * nx)
            } else {
                0.0
            };
            let corner_lift = -corner_amp * (nx * nx);
            let dx = (p[0] - cx) * 0.04;
            [dx, arch_up + lower_lift + corner_lift]
        })
        .collect()
}

fn bind_single_eye_smile_crescent(mesh: &mut ArtMesh, param_id: &str) {
    let delta = compute_eye_smile_delta(&mesh.positions, |_| true);
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_smile_crescent", mesh.id),
        param_id: param_id.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta,
    });
}

fn bind_bilateral_eye_smile_crescent(mesh: &mut ArtMesh, face_cx: f32) {
    let delta_l = compute_eye_smile_delta(&mesh.positions, |p| p[0] >= face_cx);
    let delta_r = compute_eye_smile_delta(&mesh.positions, |p| p[0] < face_cx);
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_smile_crescent_l", mesh.id),
        param_id: PARAM_EYE_L_SMILE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_l,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_smile_crescent_r", mesh.id),
        param_id: PARAM_EYE_R_SMILE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_r,
    });
}

fn centroid_of_subset(positions: &[Point2], predicate: impl Fn(Point2) -> bool) -> Option<Point2> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &p in positions {
        if predicate(p) {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }
    if min_x.is_finite() {
        Some([(min_x + max_x) * 0.5, (min_y + max_y) * 0.5])
    } else {
        None
    }
}

/// 瞳孔与高光局部中心等比缩放 (`ParamEyePupilScale`: `-1.0 -> 0.86x`, `+1.0 -> 1.16x`)
fn bind_single_pupil_scale(mesh: &mut ArtMesh, ref_center: Option<Point2>) {
    let Some(center) = ref_center.or_else(|| centroid_of_subset(&mesh.positions, |_| true)) else {
        return;
    };
    let delta_expand: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|&p| [(p[0] - center[0]) * 0.16, (p[1] - center[1]) * 0.16])
        .collect();
    let delta_shrink: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|&p| [-(p[0] - center[0]) * 0.14, -(p[1] - center[1]) * 0.14])
        .collect();
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pupil_expand", mesh.id),
        param_id: PARAM_EYE_PUPIL_SCALE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_expand,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pupil_shrink", mesh.id),
        param_id: PARAM_EYE_PUPIL_SCALE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_shrink,
    });
}

fn bind_bilateral_pupil_scale(
    mesh: &mut ArtMesh,
    face_cx: f32,
    iris_l_center: Option<Point2>,
    iris_r_center: Option<Point2>,
) {
    let cl = iris_l_center
        .or_else(|| centroid_of_subset(&mesh.positions, |p| p[0] >= face_cx))
        .unwrap_or([face_cx, 0.0]);
    let cr = iris_r_center
        .or_else(|| centroid_of_subset(&mesh.positions, |p| p[0] < face_cx))
        .unwrap_or([face_cx, 0.0]);
    let delta_expand: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|&p| {
            let c = if p[0] >= face_cx { cl } else { cr };
            [(p[0] - c[0]) * 0.16, (p[1] - c[1]) * 0.16]
        })
        .collect();
    let delta_shrink: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|&p| {
            let c = if p[0] >= face_cx { cl } else { cr };
            [-(p[0] - c[0]) * 0.14, -(p[1] - c[1]) * 0.14]
        })
        .collect();
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pupil_expand", mesh.id),
        param_id: PARAM_EYE_PUPIL_SCALE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_expand,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pupil_shrink", mesh.id),
        param_id: PARAM_EYE_PUPIL_SCALE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_shrink,
    });
}

/// 嘟嘴变形 (`ParamMouthPucker`: `+1.0` 水平收敛 + 轻微纵向圆润，`-1.0` 水平微横展 + 纵向微收)
fn bind_mouth_pucker(mesh: &mut ArtMesh, mouth_rect: RectF) {
    let cx = mouth_rect.cx();
    let cy = mouth_rect.cy();
    let delta_pos: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|&p| [-(p[0] - cx) * 0.34, (p[1] - cy) * 0.22])
        .collect();
    let delta_neg: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|&p| [(p[0] - cx) * 0.16, -(p[1] - cy) * 0.10])
        .collect();
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pucker_pos", mesh.id),
        param_id: PARAM_MOUTH_PUCKER.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_pos,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pucker_neg", mesh.id),
        param_id: PARAM_MOUTH_PUCKER.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_neg,
    });
}

/// 动态腮红不透明度绑定 (`ParamCheekBlush`: `0.0 -> 0.18` 保留微红气色，`1.0 -> 1.0` 满红害羞)
fn bind_cheek_blush_opacity(mesh: &mut ArtMesh) {
    let mut op = KeyGrid::new(vec![PARAM_CHEEK_BLUSH.into()], vec![vec![0.0, 1.0]]);
    op.insert(vec![0], 0.18);
    op.insert(vec![1], 1.0);
    mesh.opacity_grid = Some(op);
}

fn compute_brow_angle_delta(
    positions: &[Point2],
    is_char_left: bool,
    tilt_deg: f32,
    predicate: impl Fn(Point2) -> bool,
) -> Vec<Point2> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &p in positions {
        if predicate(p) {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }
    if !min_x.is_finite() {
        return vec![[0.0, 0.0]; positions.len()];
    }
    let w = (max_x - min_x).max(4.0);
    // 眉心锚点：角色左眉在画面右侧（眉心偏左端），角色右眉在画面左侧（眉心偏右端）
    let pivot = if is_char_left {
        [min_x + w * 0.18, (min_y + max_y) * 0.5]
    } else {
        [max_x - w * 0.18, (min_y + max_y) * 0.5]
    };
    // tilt_deg > 0 表示眉尾上扬：左眉逆时针 (-deg)，右眉顺时针 (+deg)
    let signed_deg = if is_char_left { -tilt_deg } else { tilt_deg };
    let rad = signed_deg.to_radians();
    let (s, c) = rad.sin_cos();

    positions
        .iter()
        .map(|&p| {
            if !predicate(p) {
                return [0.0, 0.0];
            }
            let dx = p[0] - pivot[0];
            let dy = p[1] - pivot[1];
            let rx = dx * c - dy * s;
            let ry = dx * s + dy * c;
            [rx - dx, ry - dy]
        })
        .collect()
}

fn bind_single_brow_angle(mesh: &mut ArtMesh, param_id: &str, is_char_left: bool) {
    let delta_up = compute_brow_angle_delta(&mesh.positions, is_char_left, 15.0, |_| true);
    let delta_down = compute_brow_angle_delta(&mesh.positions, is_char_left, -15.0, |_| true);
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_angle_up", mesh.id),
        param_id: param_id.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_up,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_angle_down", mesh.id),
        param_id: param_id.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_down,
    });
}

fn bind_bilateral_brow_angle(mesh: &mut ArtMesh, face_cx: f32) {
    let l_up = compute_brow_angle_delta(&mesh.positions, true, 15.0, |p| p[0] >= face_cx);
    let l_down = compute_brow_angle_delta(&mesh.positions, true, -15.0, |p| p[0] >= face_cx);
    let r_up = compute_brow_angle_delta(&mesh.positions, false, 15.0, |p| p[0] < face_cx);
    let r_down = compute_brow_angle_delta(&mesh.positions, false, -15.0, |p| p[0] < face_cx);

    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_l_angle_up", mesh.id),
        param_id: PARAM_BROW_L_ANGLE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: l_up,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_l_angle_down", mesh.id),
        param_id: PARAM_BROW_L_ANGLE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: l_down,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_r_angle_up", mesh.id),
        param_id: PARAM_BROW_R_ANGLE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: r_up,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_r_angle_down", mesh.id),
        param_id: PARAM_BROW_R_ANGLE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: r_down,
    });
}

fn bind_single_eye_parabolic_close(mesh: &mut ArtMesh, param_id: &str, is_white: bool) {
    let open_pos = mesh.positions.clone();
    let closed_pos = compute_eye_closed_positions(&open_pos, |_| true);
    let mut grid = KeyGrid::new(vec![param_id.to_string()], vec![vec![0.0, 1.0]]);
    grid.insert(vec![0], closed_pos);
    grid.insert(vec![1], open_pos);
    mesh.key_grid = grid;

    if is_white {
        let mut op = KeyGrid::new(vec![param_id.to_string()], vec![vec![0.0, 0.08, 1.0]]);
        op.insert(vec![0], 0.0);
        op.insert(vec![1], 1.0);
        op.insert(vec![2], 1.0);
        mesh.opacity_grid = Some(op);
    }
}

/// 双眼合层：通过 `BlendBinding` 分别让角色左眼（`x >= face_cx`）响应 `ParamEyeLOpen`，
/// 角色右眼（`x < face_cx`）响应 `ParamEyeROpen`，完美支持单眼 Wink 与双眼同步眨眼！
fn bind_bilateral_eye_parabolic_close(mesh: &mut ArtMesh, face_cx: f32, is_white: bool) {
    let open_pos = mesh.positions.clone();
    let closed_l = compute_eye_closed_positions(&open_pos, |p| p[0] >= face_cx);
    let closed_r = compute_eye_closed_positions(&open_pos, |p| p[0] < face_cx);

    let delta_l: Vec<Point2> = open_pos
        .iter()
        .zip(closed_l.iter())
        .map(|(o, c)| [c[0] - o[0], c[1] - o[1]])
        .collect();
    let delta_r: Vec<Point2> = open_pos
        .iter()
        .zip(closed_r.iter())
        .map(|(o, c)| [c[0] - o[0], c[1] - o[1]])
        .collect();

    // 当 ParamEyeLOpen 从 1.0 -> 0.0 时，weight 从 0.0 -> 1.0，平滑应用左眼闭眼增量
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_close_l", mesh.id),
        param_id: PARAM_EYE_L_OPEN.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_l,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_close_r", mesh.id),
        param_id: PARAM_EYE_R_OPEN.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_r,
    });

    if is_white {
        // 双眼同时闭合时淡出眼白；单眼 Wink 时另一只眼保持清晰，闭合眼靠 1.2px 残厚 + 睫毛覆盖
        let mut op = KeyGrid::new(
            vec![PARAM_EYE_L_OPEN.into(), PARAM_EYE_R_OPEN.into()],
            vec![vec![0.0, 0.08, 1.0], vec![0.0, 0.08, 1.0]],
        );
        for il in 0..3 {
            for ir in 0..3 {
                let val = if il == 0 && ir == 0 { 0.0 } else { 1.0 };
                op.insert(vec![il, ir], val);
            }
        }
        mesh.opacity_grid = Some(op);
    }
}

/// 工业双态闭口微笑线绑定：静息态 (`open = 0`) 100% 清晰展现原画微笑线并响应 `ParamMouthForm`，
/// 张嘴 (`open = 0.06..0.22`) 时丝滑交叉淡出让位于完整手绘张口口腔，杜绝双嘴重影。
fn bind_closed_smile_lip_crossfade(mesh: &mut ArtMesh, mouth_rect: RectF) {
    let base = mesh.positions.clone();
    let cx = mouth_rect.cx();
    let half_w = (mouth_rect.width() * 0.5).max(8.0);
    let mut grid = KeyGrid::new(vec![PARAM_MOUTH_FORM.into()], vec![vec![-1.0, 0.0, 1.0]]);
    for (iform, &form) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
        let mut pts = base.clone();
        for p in &mut pts {
            let nx = ((p[0] - cx) / half_w).clamp(-1.0, 1.0);
            let width_scale = 1.0 + 0.14 * form;
            let corner_lift = -form * (half_w * 0.20).clamp(2.5, 6.5) * (nx * nx);
            p[0] = cx + (p[0] - cx) * width_scale;
            p[1] += corner_lift;
        }
        grid.insert(vec![iform], pts);
    }
    mesh.key_grid = grid;

    let mut op = KeyGrid::new(
        vec![PARAM_MOUTH_OPEN_Y.into()],
        vec![vec![0.0, 0.06, 0.20, 1.0]],
    );
    op.insert(vec![0], 1.0);
    op.insert(vec![1], 0.65);
    op.insert(vec![2], 0.0);
    op.insert(vec![3], 0.0);
    mesh.opacity_grid = Some(op);
}

/// 口腔张合与微笑弧线 (`ParamMouthOpenY × ParamMouthForm`)
fn bind_mouth_open_and_smile(
    mesh: &mut ArtMesh,
    mouth_rect: RectF,
    fade_low_open: bool,
    hide_mouth_interior_when_closed: bool,
    dual_mouth_mode: bool,
) {
    let base = mesh.positions.clone();
    let cx = mouth_rect.cx();
    let cy = mouth_rect.cy();
    let half_w = (mouth_rect.width() * 0.5).max(8.0);
    let half_h = (mouth_rect.height() * 0.5).max(4.0);

    let mut grid = KeyGrid::new(
        vec![PARAM_MOUTH_OPEN_Y.into(), PARAM_MOUTH_FORM.into()],
        vec![vec![0.0, 0.5, 1.0], vec![-1.0, 0.0, 1.0]],
    );

    for (io, &open) in [0.0f32, 0.5, 1.0].iter().enumerate() {
        for (iform, &form) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = base.clone();
            for p in &mut pts {
                let nx = ((p[0] - cx) / half_w).clamp(-1.0, 1.0);
                let ny = ((p[1] - cy) / half_h).clamp(-1.0, 1.0);

                // 微笑时嘴角上扬并微展宽，撇嘴时嘴角下弯并微收窄（按嘴宽自适应分辨率）
                let width_scale = 1.0 + 0.14 * form - 0.06 * open;
                let corner_lift = -form * (half_w * 0.20).clamp(2.5, 6.5) * (nx * nx);

                // 工业双态模式下 Mouth_Interior 本身已是完整手绘张口画幅，按自然幅度舒展防过度拉扯
                let target_half_h = if open <= 0.01 {
                    0.65
                } else if dual_mouth_mode {
                    half_h * (0.36 + 0.72 * open)
                } else {
                    half_h * (0.25 + 1.25 * open)
                };
                let jaw_drop = if dual_mouth_mode {
                    open * (half_h * 0.16).clamp(1.5, 4.5)
                } else {
                    open * (half_h * 0.45).clamp(3.0, 9.0)
                };

                p[0] = cx + (p[0] - cx) * width_scale;
                p[1] = cy + jaw_drop + corner_lift + ny * target_half_h;
            }
            grid.insert(vec![io, iform], pts);
        }
    }
    mesh.key_grid = grid;

    if fade_low_open {
        let mut op = KeyGrid::new(
            vec![PARAM_MOUTH_OPEN_Y.into()],
            vec![vec![0.0, 0.06, 0.20, 1.0]],
        );
        if hide_mouth_interior_when_closed {
            op.insert(vec![0], 0.0);
            op.insert(vec![1], 0.55);
            op.insert(vec![2], 1.0);
            op.insert(vec![3], 1.0);
        } else {
            op.insert(vec![0], 0.85);
            op.insert(vec![1], 0.92);
            op.insert(vec![2], 1.0);
            op.insert(vec![3], 1.0);
        }
        mesh.opacity_grid = Some(op);
    }
}

/// 牙齿/舌头低开度淡出与随动
fn bind_mouth_inner_part(mesh: &mut ArtMesh, _mouth_rect: RectF, y_shift_at_open: f32) {
    let base = mesh.positions.clone();
    let delta: Vec<Point2> = vec![[0.0, y_shift_at_open]; base.len()];
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_open_shift", mesh.id),
        param_id: PARAM_MOUTH_OPEN_Y.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta,
    });

    let mut op = KeyGrid::new(
        vec![PARAM_MOUTH_OPEN_Y.into()],
        vec![vec![0.0, 0.15, 0.35, 1.0]],
    );
    op.insert(vec![0], 0.0);
    op.insert(vec![1], 0.25);
    op.insert(vec![2], 1.0);
    op.insert(vec![3], 1.0);
    mesh.opacity_grid = Some(op);
}

fn bind_single_brow_move(mesh: &mut ArtMesh, param_id: &str, eye_h: f32) {
    let shift = (eye_h * 0.28).clamp(6.0, 14.0);
    let delta = vec![[0.0, -shift]; mesh.positions.len()];
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_y", mesh.id),
        param_id: param_id.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(-1.0, 1.0),
        delta,
    });
}

fn bind_bilateral_brow_move(mesh: &mut ArtMesh, face_cx: f32, eye_h: f32) {
    let shift = (eye_h * 0.28).clamp(6.0, 14.0);
    let delta_l: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|p| if p[0] >= face_cx { [0.0, -shift] } else { [0.0, 0.0] })
        .collect();
    let delta_r: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|p| if p[0] < face_cx { [0.0, -shift] } else { [0.0, 0.0] })
        .collect();
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_l", mesh.id),
        param_id: PARAM_BROW_L_Y.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(-1.0, 1.0),
        delta: delta_l,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_r", mesh.id),
        param_id: PARAM_BROW_R_Y.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(-1.0, 1.0),
        delta: delta_r,
    });
}

// ============================================================================
// 多段链式摆锤 PhysicsGroup 自动生成（支持 rig_preset 覆盖）
// ============================================================================

fn build_physics_groups(
    face_rect: RectF,
    hair_front_rect: RectF,
    hair_side_rect: RectF,
    hair_back_rect: RectF,
    accessory_rect: RectF,
    skirt_rect: Option<RectF>,
    preset: &RigPresetConfig,
) -> Vec<PhysicsGroup> {
    let flex = preset.hair_flexibility.clamp(0.3, 2.5);
    let damp = preset.hair_damping.clamp(0.3, 2.5);
    let grav = preset.gravity_scale.clamp(0.3, 2.5);
    let acc_b = preset.accessory_bounce.clamp(0.3, 2.5);

    let mut groups = vec![
        // 1. 前发 2 段轻柔摆锤
        PhysicsGroup {
            id: "phys_hair_front".into(),
            name: "前发物理摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 6.8 * damp,
            anchor_canvas: [hair_front_rect.cx(), hair_front_rect.y0 + 18.0],
            inputs: vec![
                PhysicsInput {
                    param_id: PARAM_ANGLE_X.into(),
                    weight: 0.65,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_ANGLE_Z.into(),
                    weight: 0.85,
                    input_type: PhysicsInputType::Angle,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_ANGLE_X.into(),
                    weight: 0.40,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_POS_X.into(),
                    weight: 0.45,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
            ],
            outputs: vec![PhysicsOutput {
                param_id: PARAM_HAIR_FRONT.into(),
                vertex_index: 2,
                scale: 1.8 * flex,
                weight: 1.0,
                output_type: PhysicsOutputType::Angle,
                reflect: false,
            }],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.90 * flex, delay: 0.85, acceleration: 1.25, radius: 18.0 },
                PhysicsParticle { mobility: 1.05 * flex, delay: 0.95, acceleration: 1.35, radius: 20.0 },
            ],
        },
        // 2. 侧发 3 段错相摆锤（L / R 双输出）
        PhysicsGroup {
            id: "phys_hair_side".into(),
            name: "侧发物理摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 5.4 * damp,
            anchor_canvas: [hair_side_rect.cx(), hair_side_rect.y0 + 24.0],
            inputs: vec![
                PhysicsInput {
                    param_id: PARAM_ANGLE_X.into(),
                    weight: 0.85,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_ANGLE_Z.into(),
                    weight: 1.0,
                    input_type: PhysicsInputType::Angle,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_ANGLE_Z.into(),
                    weight: 0.65,
                    input_type: PhysicsInputType::Angle,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_POS_X.into(),
                    weight: 0.55,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
            ],
            outputs: vec![
                PhysicsOutput {
                    param_id: PARAM_HAIR_SIDE_L.into(),
                    vertex_index: 2,
                    scale: 2.0 * flex,
                    weight: 1.0,
                    output_type: PhysicsOutputType::Angle,
                    reflect: false,
                },
                PhysicsOutput {
                    param_id: PARAM_HAIR_SIDE_R.into(),
                    vertex_index: 3,
                    scale: 2.2 * flex,
                    weight: 1.0,
                    output_type: PhysicsOutputType::Angle,
                    reflect: false,
                },
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.95 * flex, delay: 0.90, acceleration: 1.2, radius: 22.0 },
                PhysicsParticle { mobility: 1.05 * flex, delay: 1.05, acceleration: 1.3, radius: 24.0 },
                PhysicsParticle { mobility: 1.15 * flex, delay: 1.15, acceleration: 1.4, radius: 26.0 },
            ],
        },
        // 3. 后发 4 段大块飘逸摆锤（L / C / R 三区错相输出）
        PhysicsGroup {
            id: "phys_hair_back".into(),
            name: "后发三区物理摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 4.5 * damp,
            anchor_canvas: [hair_back_rect.cx(), face_rect.y0 + 28.0],
            inputs: vec![
                PhysicsInput {
                    param_id: PARAM_ANGLE_X.into(),
                    weight: 0.95,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_ANGLE_Z.into(),
                    weight: 1.05,
                    input_type: PhysicsInputType::Angle,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_ANGLE_X.into(),
                    weight: 0.85,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_ANGLE_Z.into(),
                    weight: 0.75,
                    input_type: PhysicsInputType::Angle,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_POS_X.into(),
                    weight: 0.70,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
            ],
            outputs: vec![
                PhysicsOutput {
                    param_id: PARAM_HAIR_BACK_C.into(),
                    vertex_index: 2,
                    scale: 1.75 * flex,
                    weight: 1.0,
                    output_type: PhysicsOutputType::Angle,
                    reflect: false,
                },
                PhysicsOutput {
                    param_id: PARAM_HAIR_BACK_L.into(),
                    vertex_index: 3,
                    scale: 2.15 * flex,
                    weight: 1.0,
                    output_type: PhysicsOutputType::Angle,
                    reflect: false,
                },
                PhysicsOutput {
                    param_id: PARAM_HAIR_BACK_R.into(),
                    vertex_index: 4,
                    scale: 2.35 * flex,
                    weight: 1.0,
                    output_type: PhysicsOutputType::Angle,
                    reflect: false,
                },
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.95 * flex, delay: 0.88, acceleration: 1.15, radius: 26.0 },
                PhysicsParticle { mobility: 1.05 * flex, delay: 1.02, acceleration: 1.25, radius: 30.0 },
                PhysicsParticle { mobility: 1.15 * flex, delay: 1.15, acceleration: 1.35, radius: 32.0 },
                PhysicsParticle { mobility: 1.25 * flex, delay: 1.28, acceleration: 1.45, radius: 34.0 },
            ],
        },
        // 4. 发饰 2 段弹性轻颤摆锤
        PhysicsGroup {
            id: "phys_accessory".into(),
            name: "发饰弹动摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 7.4 * damp,
            anchor_canvas: [accessory_rect.cx(), accessory_rect.cy()],
            inputs: vec![
                PhysicsInput {
                    param_id: PARAM_ANGLE_X.into(),
                    weight: 0.70,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_ANGLE_Y.into(),
                    weight: 0.85,
                    input_type: PhysicsInputType::Y,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_ANGLE_Z.into(),
                    weight: 1.10,
                    input_type: PhysicsInputType::Angle,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_POS_Y.into(),
                    weight: 0.80,
                    input_type: PhysicsInputType::Y,
                    reflect: true,
                },
            ],
            outputs: vec![PhysicsOutput {
                param_id: PARAM_ACCESSORY_SWAY.into(),
                vertex_index: 2,
                scale: 2.4 * acc_b,
                weight: 1.0,
                output_type: PhysicsOutputType::Angle,
                reflect: false,
            }],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 1.0 * acc_b, delay: 0.70, acceleration: 1.6, radius: 14.0 },
                PhysicsParticle { mobility: 1.15 * acc_b, delay: 0.80, acceleration: 1.8, radius: 16.0 },
            ],
        },
    ];

    // 5. 若存在裙摆图层，追加 3 段柔韧裙摆二级物理摆锤（由 BodyAngleX + BodyPosX + BodyAngleZ 驱动 ParamSkirtSway）
    if let Some(sr) = skirt_rect {
        groups.push(PhysicsGroup {
            id: "phys_skirt".into(),
            name: "裙摆物理摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 4.8 * damp,
            anchor_canvas: [sr.cx(), sr.y0 + 12.0],
            inputs: vec![
                PhysicsInput {
                    param_id: PARAM_BODY_ANGLE_X.into(),
                    weight: 1.15,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_POS_X.into(),
                    weight: 1.25,
                    input_type: PhysicsInputType::X,
                    reflect: false,
                },
                PhysicsInput {
                    param_id: PARAM_BODY_ANGLE_Z.into(),
                    weight: 0.85,
                    input_type: PhysicsInputType::Angle,
                    reflect: false,
                },
            ],
            outputs: vec![PhysicsOutput {
                param_id: PARAM_SKIRT_SWAY.into(),
                vertex_index: 3,
                scale: 2.25 * flex,
                weight: 1.0,
                output_type: PhysicsOutputType::Angle,
                reflect: false,
            }],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.92 * flex, delay: 0.85, acceleration: 1.25, radius: 22.0 },
                PhysicsParticle { mobility: 1.08 * flex, delay: 1.00, acceleration: 1.35, radius: 26.0 },
                PhysicsParticle { mobility: 1.20 * flex, delay: 1.12, acceleration: 1.45, radius: 28.0 },
            ],
        });
    }

    groups
}
