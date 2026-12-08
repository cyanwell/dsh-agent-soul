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

use crate::ik::IkChainDef;
use crate::ir::*;
use crate::mesh::{MeshGenOptions, generate_mesh_for_layer_with_semantic};
use crate::plugins::{RigPluginHost, RigPresetConfig};
use crate::psd::PsdLayer;
use crate::semantic::classify_layers;
use crate::skinning::{BoneDef, SkinBinding, compute_harmonic_weights};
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
        ParameterDef::new(PARAM_ANGLE_X, "头部左右转 Angle X", -50.0, 0.0, 50.0, "Head"),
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
        ParameterDef::new(PARAM_CHEEK_PUFF, "脸颊鼓气 Cheek Puff", 0.0, 0.0, 1.0, "Face"),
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
        ParameterDef::new(PARAM_ARM_L_WRIST, "左腕扭转 ArmL Wrist", -60.0, 0.0, 60.0, "Limbs"),
        ParameterDef::new(PARAM_ARM_R_WRIST, "右腕扭转 ArmR Wrist", -60.0, 0.0, 60.0, "Limbs"),
        ParameterDef::new(PARAM_HAND_L_GESTURE, "左手势槽 HandL Gesture", 0.0, 0.0, 5.0, "Limbs"),
        ParameterDef::new(PARAM_HAND_R_GESTURE, "右手势槽 HandR Gesture", 0.0, 0.0, 5.0, "Limbs"),
        ParameterDef::new(PARAM_ARM_L_IK_X, "左臂 IK 目标 X", -1.0, 0.0, 1.0, "IK"),
        ParameterDef::new(PARAM_ARM_L_IK_Y, "左臂 IK 目标 Y", -1.0, 0.0, 1.0, "IK"),
        ParameterDef::new(PARAM_ARM_L_IK_WEIGHT, "左臂 IK 权重", 0.0, 0.0, 1.0, "IK"),
        ParameterDef::new(PARAM_ARM_R_IK_X, "右臂 IK 目标 X", -1.0, 0.0, 1.0, "IK"),
        ParameterDef::new(PARAM_ARM_R_IK_Y, "右臂 IK 目标 Y", -1.0, 0.0, 1.0, "IK"),
        ParameterDef::new(PARAM_ARM_R_IK_WEIGHT, "右臂 IK 权重", 0.0, 0.0, 1.0, "IK"),
        ParameterDef::new(PARAM_EYE_HIGHLIGHT_X, "果冻眼高光 X", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_EYE_HIGHLIGHT_Y, "果冻眼高光 Y", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_FRONT, "前发摆动 Hair Front", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_FRONT_Y, "前发弹跳 Hair Front Y", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_SIDE_L, "左侧发摆动 Hair Side L", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_SIDE_L_TIP, "左侧发梢甩尾 Hair Side L Tip", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_SIDE_R, "右侧发摆动 Hair Side R", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_SIDE_R_TIP, "右侧发梢甩尾 Hair Side R Tip", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_L, "后发左区 Hair Back L", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_L_TIP, "后发左梢 Hair Back L Tip", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_C, "后发中区 Hair Back C", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_C_TIP, "后发中梢 Hair Back C Tip", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_R, "后发右区 Hair Back R", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_HAIR_BACK_R_TIP, "后发右梢 Hair Back R Tip", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_ACCESSORY_SWAY, "发饰弹动 Accessory", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_ACCESSORY_CHAIN, "吊链摆动 Accessory Chain", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SLEEVE_CUFF_L, "左袖口飘摆 Sleeve Cuff L", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SLEEVE_CUFF_R, "右袖口飘摆 Sleeve Cuff R", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SKIRT_SWAY, "裙摆飘动 Skirt Sway", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SKIRT_SWAY_Y, "裙摆弹跳 Skirt Sway Y", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_CAT_EAR_L, "左猫耳灵动 CatEar L", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_CAT_EAR_R, "右猫耳灵动 CatEar R", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_TAIL_SWAY_1, "尾巴根摆动 Tail Sway 1", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_TAIL_SWAY_2, "尾巴中摆动 Tail Sway 2", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_TAIL_SWAY_3, "尾巴梢甩尾 Tail Sway 3", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SKIRT_RUFFLE_OUTER, "外层荷叶边 Skirt Ruffle Outer", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SKIRT_RUFFLE_MID, "中层荷叶边 Skirt Ruffle Mid", -1.0, 0.0, 1.0, "Physics"),
        ParameterDef::new(PARAM_SKIRT_RUFFLE_INNER, "内层荷叶边 Skirt Ruffle Inner", -1.0, 0.0, 1.0, "Physics"),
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
    let mut explicit_vis_overrides: Vec<bool> = vec![false; layers.len()];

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
                    explicit_vis_overrides[idx] = true;
                }
            }
        }
    }

    // 互斥手势槽（HandGestureSlot 0..=5）在 PSD 中非默认槽常置为 hidden，
    // 自动绑定阶段启用可见性并完全交由 `opacity_grid` 互斥控制（除非用户手工覆写隐藏）。
    for (idx, sm) in semantic_matches.iter().enumerate() {
        if matches!(sm.part, SemanticPart::HandGestureSlot { .. }) && !explicit_vis_overrides[idx] {
            layer_visibilities[idx] = true;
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
            SemanticPart::EyeLashLower,
            SemanticPart::EyeLashLowerLeft,
            SemanticPart::EyeLashLowerRight,
            SemanticPart::EyelidSkinUpper,
            SemanticPart::EyelidSkinUpperLeft,
            SemanticPart::EyelidSkinUpperRight,
            SemanticPart::EyelidSkinLower,
            SemanticPart::EyelidSkinLowerLeft,
            SemanticPart::EyelidSkinLowerRight,
            SemanticPart::EyelidCrease,
            SemanticPart::EyelidCreaseLeft,
            SemanticPart::EyelidCreaseRight,
            SemanticPart::EyeScleraShadow,
            SemanticPart::EyeScleraShadowLeft,
            SemanticPart::EyeScleraShadowRight,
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
            SemanticPart::MouthUpperSkin,
            SemanticPart::MouthLowerSkin,
            SemanticPart::Teeth,
            SemanticPart::TeethUpper,
            SemanticPart::TeethLower,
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

    let hair_front_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::HairFront,
            SemanticPart::HairFrontCenter,
            SemanticPart::HairFrontLeft,
            SemanticPart::HairFrontRight,
            SemanticPart::Ahoge,
        ],
    )
    .unwrap_or_else(|| RectF::new(face_rect.x0 - 20.0, face_rect.y0 - 60.0, face_rect.x1 + 20.0, eyes_rect.y1));

    let hair_side_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::HairSide,
            SemanticPart::HairSideLeft,
            SemanticPart::HairSideRight,
            SemanticPart::HairSideInner,
            SemanticPart::HairSideInnerLeft,
            SemanticPart::HairSideInnerRight,
            SemanticPart::HairSideOuter,
            SemanticPart::HairSideOuterLeft,
            SemanticPart::HairSideOuterRight,
        ],
    )
    .unwrap_or_else(|| RectF::new(face_rect.x0 - 40.0, face_rect.y0, face_rect.x1 + 40.0, body_rect.y0 + 100.0));

    let hair_back_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::HairBack,
            SemanticPart::HairBackLeft,
            SemanticPart::HairBackCenter,
            SemanticPart::HairBackRight,
        ],
    )
    .unwrap_or_else(|| RectF::new(face_rect.x0 - 60.0, face_rect.y0 - 70.0, face_rect.x1 + 60.0, ch * 0.94));

    let accessory_rect = part_bounds
        .get(&SemanticPart::Accessory)
        .copied()
        .unwrap_or_else(|| RectF::new(face_rect.x1 - 30.0, face_rect.y0 - 30.0, face_rect.x1 + 50.0, face_rect.y0 + 50.0));
    // SoulRig v6：独立左右丸子头/发饰头锚定检测（绝不把左右双发饰合并成一个大蝴蝶在 z=1.12 乱飞）
    let mut accessory_side_by_idx: Vec<Option<BodySide>> = vec![None; layers.len()];
    let mut accessory_l_rect: Option<RectF> = None;
    let mut accessory_r_rect: Option<RectF> = None;
    for (idx, sm) in semantic_matches.iter().enumerate() {
        if sm.part != SemanticPart::Accessory {
            continue;
        }
        let Some(r) = layer_rects[idx] else {
            continue;
        };
        let low = layers[idx].name.to_lowercase();
        let explicit_l = low.ends_with("_l") || low.contains("_l_") || low.contains("left") || low.contains('左');
        let explicit_r = low.ends_with("_r") || low.contains("_r_") || low.contains("right") || low.contains('右');
        let side = if explicit_l && !explicit_r {
            Some(BodySide::Left)
        } else if explicit_r && !explicit_l {
            Some(BodySide::Right)
        } else if r.x0 > face_rect.cx() + face_rect.width() * 0.08 {
            Some(BodySide::Left)
        } else if r.x1 < face_rect.cx() - face_rect.width() * 0.08 {
            Some(BodySide::Right)
        } else {
            None
        };
        accessory_side_by_idx[idx] = side;
        match side {
            Some(BodySide::Left) => {
                accessory_l_rect = Some(match accessory_l_rect {
                    None => r,
                    Some(prev) => prev.union(r),
                });
            }
            Some(BodySide::Right) => {
                accessory_r_rect = Some(match accessory_r_rect {
                    None => r,
                    Some(prev) => prev.union(r),
                });
            }
            _ => {}
        }
    }
    let accessory_chain_rect = part_bounds.get(&SemanticPart::AccessoryChain).copied();
    let nose_rect = part_bounds.get(&SemanticPart::Nose).copied();
    let ear_l_rect = part_bounds.get(&SemanticPart::EarLeft).copied();
    let ear_r_rect = part_bounds.get(&SemanticPart::EarRight).copied();
    let cat_ear_l_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::CatEarLeft,
            SemanticPart::CatEarBackLeft,
            SemanticPart::CatEarTuftLeft,
        ],
    );
    let cat_ear_r_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::CatEarRight,
            SemanticPart::CatEarBackRight,
            SemanticPart::CatEarTuftRight,
        ],
    );
    let tail_root_rect = part_bounds.get(&SemanticPart::TailRoot).copied();
    let tail_mid_rect = part_bounds.get(&SemanticPart::TailMid).copied();
    let tail_tip_rect = part_bounds.get(&SemanticPart::TailTip).copied();
    let tail_union_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::TailRoot,
            SemanticPart::TailMid,
            SemanticPart::TailTip,
        ],
    );
    let skirt_ruffle_outer_rect = part_bounds.get(&SemanticPart::SkirtRuffleOuter).copied();
    let skirt_ruffle_mid_rect = part_bounds.get(&SemanticPart::SkirtRuffleMid).copied();
    let skirt_ruffle_inner_rect = part_bounds.get(&SemanticPart::SkirtRuffleInner).copied();

    let mut head_union = face_rect
        .union(hair_front_rect)
        .union(hair_side_rect)
        .union(hair_back_rect)
        .union(accessory_rect);
    if let Some(cel) = cat_ear_l_rect {
        head_union = head_union.union(cel);
    }
    if let Some(cer) = cat_ear_r_rect {
        head_union = head_union.union(cer);
    }
    let head_union = head_union.expand(16.0, 16.0);

    // 探测四肢全层级部件、裙摆、商业遮罩层与左右瞳孔精确中心
    let arm_upper_l_only_rect = part_bounds.get(&SemanticPart::ArmUpperLeft).copied();
    let arm_upper_l_rect = union_parts(
        &part_bounds,
        &[SemanticPart::ArmUpperLeft, SemanticPart::ShoulderCapLeft],
    );
    let arm_forearm_l_rect = part_bounds.get(&SemanticPart::ArmForearmLeft).copied();
    let sleeve_cuff_l_rect = part_bounds.get(&SemanticPart::SleeveCuffLeft).copied();
    let hand_l_rect = union_side_hands(&part_bounds, BodySide::Left);

    let arm_upper_r_only_rect = part_bounds.get(&SemanticPart::ArmUpperRight).copied();
    let arm_upper_r_rect = union_parts(
        &part_bounds,
        &[SemanticPart::ArmUpperRight, SemanticPart::ShoulderCapRight],
    );
    let arm_forearm_r_rect = part_bounds.get(&SemanticPart::ArmForearmRight).copied();
    let sleeve_cuff_r_rect = part_bounds.get(&SemanticPart::SleeveCuffRight).copied();
    let hand_r_rect = union_side_hands(&part_bounds, BodySide::Right);

    // 基于真实图层非透明像素交叠质心精算肩 / 肘 / 腕枢轴（零硬编码，球形关节 1px 级贴合）
    let find_layer_by_sem = |target: SemanticPart| -> Option<&PsdLayer> {
        semantic_matches
            .iter()
            .enumerate()
            .find(|&(_, sm)| sm.part == target)
            .map(|(i, _)| &layers[i])
    };
    let left_pivots = compute_precise_arm_pivots(
        true,
        find_layer_by_sem(SemanticPart::Body),
        find_layer_by_sem(SemanticPart::ShoulderCapLeft),
        find_layer_by_sem(SemanticPart::ArmUpperLeft),
        find_layer_by_sem(SemanticPart::ArmForearmLeft),
        find_layer_by_sem(SemanticPart::ArmWristLeft),
        find_layer_by_sem(SemanticPart::HandLeft).or_else(|| {
            find_layer_by_sem(SemanticPart::HandGestureSlot {
                side: BodySide::Left,
                slot_index: 0,
            })
        }),
    );
    let right_pivots = compute_precise_arm_pivots(
        false,
        find_layer_by_sem(SemanticPart::Body),
        find_layer_by_sem(SemanticPart::ShoulderCapRight),
        find_layer_by_sem(SemanticPart::ArmUpperRight),
        find_layer_by_sem(SemanticPart::ArmForearmRight),
        find_layer_by_sem(SemanticPart::ArmWristRight),
        find_layer_by_sem(SemanticPart::HandRight).or_else(|| {
            find_layer_by_sem(SemanticPart::HandGestureSlot {
                side: BodySide::Right,
                slot_index: 0,
            })
        }),
    );

    let skirt_rect = union_parts(
        &part_bounds,
        &[
            SemanticPart::Skirt,
            SemanticPart::SkirtRuffleOuter,
            SemanticPart::SkirtRuffleMid,
            SemanticPart::SkirtRuffleInner,
        ],
    );

    // SoulRig v4 Bug3 修复：BodyPosScale 与 BodyLean 枢轴 Y 坐标取全身最底缘（优先 Skirt / 最低可见图层 y1）
    let mut visible_max_y1 = body_rect.y1;
    for (idx, rect_opt) in layer_rects.iter().enumerate() {
        if layer_visibilities[idx] {
            if let Some(r) = rect_opt {
                visible_max_y1 = visible_max_y1.max(r.y1);
            }
        }
    }
    let full_body_bottom_y = skirt_rect
        .map(|s| s.y1.max(visible_max_y1))
        .unwrap_or(visible_max_y1)
        .min(ch * 0.99);

    let has_left_arm = arm_upper_l_rect.is_some()
        || arm_forearm_l_rect.is_some()
        || sleeve_cuff_l_rect.is_some()
        || hand_l_rect.is_some();
    let has_right_arm = arm_upper_r_rect.is_some()
        || arm_forearm_r_rect.is_some()
        || sleeve_cuff_r_rect.is_some()
        || hand_r_rect.is_some();
    let has_skirt = skirt_rect.is_some();
    let has_neck = part_bounds.contains_key(&SemanticPart::Neck)
        || part_bounds.contains_key(&SemanticPart::NeckShadow);
    let has_nose = nose_rect.is_some();
    let has_ear_l = ear_l_rect.is_some();
    let has_ear_r = ear_r_rect.is_some();
    let has_cat_ear_l = cat_ear_l_rect.is_some();
    let has_cat_ear_r = cat_ear_r_rect.is_some();
    let has_tail = tail_union_rect.is_some();
    let has_skirt_ruffle_outer = skirt_ruffle_outer_rect.is_some();
    let has_skirt_ruffle_mid = skirt_ruffle_mid_rect.is_some();
    let has_skirt_ruffle_inner = skirt_ruffle_inner_rect.is_some();
    let has_accessory_chain = accessory_chain_rect.is_some();

    // SoulRig v5：构建 3D 头部代理壳与解剖学 2.5D 胶囊碰撞体
    let proxy_head_shell = build_proxy_head_shell(face_rect);
    let colliders = build_anatomy_colliders(face_rect, body_rect, left_pivots, right_pivots);

    let has_eyelid_skin_l = part_bounds.contains_key(&SemanticPart::EyelidSkinUpperLeft)
        || part_bounds.contains_key(&SemanticPart::EyelidSkinLowerLeft)
        || part_bounds.contains_key(&SemanticPart::EyelidSkinUpper)
        || part_bounds.contains_key(&SemanticPart::EyelidSkinLower);
    let has_eyelid_skin_r = part_bounds.contains_key(&SemanticPart::EyelidSkinUpperRight)
        || part_bounds.contains_key(&SemanticPart::EyelidSkinLowerRight)
        || part_bounds.contains_key(&SemanticPart::EyelidSkinUpper)
        || part_bounds.contains_key(&SemanticPart::EyelidSkinLower);
    let has_mouth_skin = part_bounds.contains_key(&SemanticPart::MouthUpperSkin)
        || part_bounds.contains_key(&SemanticPart::MouthLowerSkin);

    // SoulRig v6：修复 has_mouth_skin 短路 bug——当显式启用 industrial_dual_mouth 时，
    // 即使外部 PSD 恰好携带 Mouth_Upper_Skin/Mouth_Lower_Skin，只要开启 hide_mouth_interior_when_closed 仍保持双态嘴型生效。
    let dual_mouth_mode = options.industrial_dual_mouth
        && (!has_mouth_skin || options.hide_mouth_interior_when_closed)
        && match (
            part_bounds.get(&SemanticPart::MouthInterior),
            part_bounds.get(&SemanticPart::MouthLip),
        ) {
            (Some(mi), Some(ml)) => ml.height() < mi.height() * 0.85,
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

    // 4. 构建 10+ 层拓扑排序 Deformer 树（父节点严格位于子节点之前，零递归无环）
    let turn = preset.head_turn_scale.clamp(0.4, 2.0);
    let hair_amp = preset.hair_amplitude.clamp(0.3, 2.5);
    let acc_amp = preset.accessory_bounce.clamp(0.3, 2.5);
    let breath_amp = preset.breath_amplitude.clamp(0.3, 2.5);

    let mut deformers: Vec<DeformerNode> = Vec::with_capacity(34);
    let mut ik_chains: Vec<IkChainDef> = Vec::new();

    // Depth 0: deformer_body_pos_scale (全身平移/弹性轻跳/前后缩放根，底部锚点取全角色最底缘)
    let def_body_pos_scale = build_body_pos_scale_deformer(body_rect, full_body_bottom_y, cw, ch);
    deformers.push(def_body_pos_scale);

    // Depth 1: BodyXY (拓宽至 ±15°)
    let def_body_xy = build_body_xy_deformer(canvas_rect.expand(24.0, 24.0));
    deformers.push(def_body_xy);

    // Depth 2: BodyLean (绕全角色最底缘倾身，彻底杜绝下半身/裙摆反向甩飞)
    let def_body_lean = DeformerNode {
        id: "def_body_lean".into(),
        name: "BodyLean".into(),
        parent_id: Some("def_body_xy".into()),
        depth: 2,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: [body_rect.cx(), full_body_bottom_y],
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

    // Depth 4, 5, 6: 商业自由手臂多段层级链（ShoulderCap半权重跟随 + Upper -> Elbow(Forearm) -> SleeveCuff(物理) & Wrist(Hand/Gestures) + 2-Bone Soft-IK）
    let mut left_arm_ik: Option<IkChainDef> = None;
    let mut right_arm_ik: Option<IkChainDef> = None;
    if has_left_arm {
        let (sh_cap, sh, el, wr, cuff, ik) = build_arm_chain_deformers(
            true,
            arm_upper_l_only_rect.or(arm_upper_l_rect),
            arm_forearm_l_rect,
            sleeve_cuff_l_rect,
            hand_l_rect,
            left_pivots,
            body_rect,
            hair_amp,
        );
        deformers.push(sh_cap);
        deformers.push(sh);
        deformers.push(el);
        deformers.push(wr);
        deformers.push(cuff);
        left_arm_ik = Some(ik.clone());
        ik_chains.push(ik);
    }
    if has_right_arm {
        let (sh_cap, sh, el, wr, cuff, ik) = build_arm_chain_deformers(
            false,
            arm_upper_r_only_rect.or(arm_upper_r_rect),
            arm_forearm_r_rect,
            sleeve_cuff_r_rect,
            hand_r_rect,
            right_pivots,
            body_rect,
            hair_amp,
        );
        deformers.push(sh_cap);
        deformers.push(sh);
        deformers.push(el);
        deformers.push(wr);
        deformers.push(cuff);
        right_arm_ik = Some(ik.clone());
        ik_chains.push(ik);
    }

    // Depth 4: 裙摆物理 Warp（腰线钉死不动、下摆对称圆弧摆动 + Y 弹跳）+ 多层荷叶边错相二级 Warp
    if let Some(s_rect) = skirt_rect {
        let def_skirt = build_skirt_sway_deformer(s_rect.expand(14.0, 10.0), hair_amp);
        deformers.push(def_skirt);
    }
    if let Some(r_out) = skirt_ruffle_outer_rect {
        deformers.push(build_skirt_ruffle_deformer(
            "deformer_skirt_ruffle_outer",
            "SkirtRuffleOuter",
            if has_skirt { "deformer_skirt_sway" } else { "def_body_breath" },
            if has_skirt { 5 } else { 4 },
            r_out.expand(12.0, 8.0),
            PARAM_SKIRT_RUFFLE_OUTER,
            14.0 * hair_amp,
            0.65,
        ));
    }
    if let Some(r_mid) = skirt_ruffle_mid_rect {
        deformers.push(build_skirt_ruffle_deformer(
            "deformer_skirt_ruffle_mid",
            "SkirtRuffleMid",
            if has_skirt { "deformer_skirt_sway" } else { "def_body_breath" },
            if has_skirt { 5 } else { 4 },
            r_mid.expand(12.0, 8.0),
            PARAM_SKIRT_RUFFLE_MID,
            12.2 * hair_amp,
            0.58,
        ));
    }
    if let Some(r_in) = skirt_ruffle_inner_rect {
        deformers.push(build_skirt_ruffle_deformer(
            "deformer_skirt_ruffle_inner",
            "SkirtRuffleInner",
            if has_skirt { "deformer_skirt_sway" } else { "def_body_breath" },
            if has_skirt { 5 } else { 4 },
            r_in.expand(12.0, 8.0),
            PARAM_SKIRT_RUFFLE_INNER,
            10.5 * hair_amp,
            0.50,
        ));
    }

    // Depth 4..6: 蓬松大尾巴三段级联 Deformer（Root -> Mid -> Tip）
    if let Some(t_union) = tail_union_rect {
        let t_root = tail_root_rect.unwrap_or(t_union);
        let t_mid = tail_mid_rect.unwrap_or(t_union);
        let t_tip = tail_tip_rect.unwrap_or(t_union);
        let (d_root, d_mid, d_tip) = build_tail_chain_deformers(t_root, t_mid, t_tip, hair_amp);
        deformers.push(d_root);
        deformers.push(d_mid);
        deformers.push(d_tip);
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
                quad_delta: None,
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

    // Depth 6: 独立深度视差 Nose & Ear_Left / Ear_Right（转头鼻尖立面微突出、远耳隐入脑后/近耳外露）
    if let Some(nr) = nose_rect {
        let def_nose = build_nose_parallax_deformer(nr.expand(14.0, 12.0), face_rect, turn);
        deformers.push(def_nose);
    }
    if let Some(elr) = ear_l_rect {
        let def_ear_l = build_ear_parallax_deformer(
            "def_ear_left_parallax",
            "EarLeftParallax",
            elr.expand(14.0, 12.0),
            face_rect,
            true,
            turn,
        );
        deformers.push(def_ear_l);
    }
    if let Some(err) = ear_r_rect {
        let def_ear_r = build_ear_parallax_deformer(
            "def_ear_right_parallax",
            "EarRightParallax",
            err.expand(14.0, 12.0),
            face_rect,
            false,
            turn,
        );
        deformers.push(def_ear_r);
    }

    // Depth 6: EyesRoot + Depth 7: 真实激活 IrisPreserve + Depth 8: EyeGaze + Depth 9: 果冻眼 EyeHighlightJelly
    let def_eyes_root = build_eyes_root_deformer(eyes_rect.expand(18.0, 14.0), face_rect, turn);
    deformers.push(def_eyes_root);

    let def_iris_preserve = build_iris_preserve_deformer(
        eyes_rect.expand(16.0, 14.0),
        iris_l_center,
        iris_r_center,
        turn,
    );
    deformers.push(def_iris_preserve);

    let def_eye_gaze = build_eye_gaze_deformer(eyes_rect.expand(16.0, 14.0));
    deformers.push(def_eye_gaze);

    let def_eye_highlight_jelly = build_eye_highlight_jelly_deformer(eyes_rect.expand(16.0, 14.0));
    deformers.push(def_eye_highlight_jelly);

    // Depth 6: MouthGroup（SoulRig v6：z_depth=0.84 紧贴 FaceNinePose 脸廓曲面，±40° 转头绝不滑脸！）
    let def_mouth_group = build_facial_feature_parallax_deformer(
        "def_mouth_group",
        "MouthGroup",
        "def_head_container",
        mouth_rect.expand(16.0, 14.0),
        face_rect,
        0.84,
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

    // Depth 6: HairFront / HairSide / HairBack / Accessory / AccessoryChain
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

    if let Some(alr) = accessory_l_rect {
        deformers.push(build_side_accessory_deformer(
            "def_accessory_l",
            "AccessoryLeft",
            alr.expand(12.0, 12.0),
            face_rect,
            true,
            turn,
            acc_amp,
        ));
    }
    if let Some(arr) = accessory_r_rect {
        deformers.push(build_side_accessory_deformer(
            "def_accessory_r",
            "AccessoryRight",
            arr.expand(12.0, 12.0),
            face_rect,
            false,
            turn,
            acc_amp,
        ));
    }

    if let Some(acr) = accessory_chain_rect {
        let def_chain = build_accessory_chain_deformer(acr.expand(12.0, 12.0), face_rect, turn, acc_amp);
        deformers.push(def_chain);
    }
    if let Some(cel) = cat_ear_l_rect {
        deformers.push(build_cat_ear_deformer(
            "def_cat_ear_l",
            "CatEarLeft",
            cel.expand(14.0, 14.0),
            face_rect,
            true,
            turn,
            acc_amp,
        ));
    }
    if let Some(cer) = cat_ear_r_rect {
        deformers.push(build_cat_ear_deformer(
            "def_cat_ear_r",
            "CatEarRight",
            cer.expand(14.0, 14.0),
            face_rect,
            false,
            turn,
            acc_amp,
        ));
    }

    // 5. 生成纹理、网格、LayerMeta、以及网格级形变/动态层级/手势槽/遮罩装配
    let mut textures: Vec<TextureAsset> = Vec::new();
    let mut meshes: Vec<ArtMesh> = Vec::new();
    let mut layer_metas: Vec<LayerMeta> = Vec::new();

    // 记录语义与最近非剪贴基层的 mesh_id，供自动配置 mask_meshes
    let mut eye_white_mesh_ids: HashMap<SemanticPart, String> = HashMap::new();
    let mut mouth_interior_mesh_id: Option<String> = None;
    let mut face_mesh_id: Option<String> = None;
    let mut neck_mesh_id: Option<String> = None;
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

        // 阴影层默认提升为 BlendMode::Multiply（若 PSD 未显式指定加色/滤色）
        let effective_blend = if sem.is_shadow_multiply() && layer.blend_mode == BlendMode::Normal {
            BlendMode::Multiply
        } else {
            layer.blend_mode
        };

        layer_metas.push(LayerMeta {
            id: mesh_id.clone(),
            name: layer.name.clone(),
            folder_path: layer.folder_path.clone(),
            bounds: layer.bounds(),
            opacity: layer.opacity as f32 / 255.0,
            visible: effective_visible,
            clipping: layer.clipping,
            clip_base_id: clip_base.clone(),
            blend_mode: effective_blend,
            semantic: sem,
            confidence: sem_match.confidence,
            source_layer_id: layer.layer_id,
        });

        if layer.width == 0 || layer.height == 0 || layer.rgba.is_empty() {
            continue;
        }

        // SoulRig v4：按语义自动加密眼睑、嘴唇、肘部、小五官采样密度并启用最小角平滑
        let mut mesh_opt = options.mesh.clone();
        if sem.is_eye_white()
            || sem.is_eye_lash()
            || sem.is_eyelid_skin()
            || sem.is_eyelid_crease()
            || sem.is_eye_iris()
            || sem.is_eye_pupil()
            || sem.is_eye_highlight()
            || sem.is_eyebrow()
            || sem.is_mouth_skin()
            || sem.is_teeth()
            || matches!(
                sem,
                SemanticPart::MouthInterior
                    | SemanticPart::MouthLip
                    | SemanticPart::Tongue
            )
        {
            mesh_opt.grid_step = mesh_opt.grid_step.min(10.0);
            mesh_opt.simplify_epsilon = mesh_opt.simplify_epsilon.min(1.2);
        }

        let generated = generate_mesh_for_layer_with_semantic(layer, &mesh_opt, sem);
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

        // 挂载到拓扑 Deformer 树对应节点（SoulRig v6：左右独立丸子头/发饰挂各自头锚定 Deformer）
        let parent_deformer_id = if sem == SemanticPart::Accessory {
            match accessory_side_by_idx[idx] {
                Some(BodySide::Left) if accessory_l_rect.is_some() => Some("def_accessory_l".to_string()),
                Some(BodySide::Right) if accessory_r_rect.is_some() => Some("def_accessory_r".to_string()),
                _ => Some("def_accessory".to_string()),
            }
        } else {
            Some(
                select_parent_deformer(
                    sem,
                    has_left_arm,
                    has_right_arm,
                    has_skirt,
                    has_skirt_ruffle_outer,
                    has_skirt_ruffle_mid,
                    has_skirt_ruffle_inner,
                    has_neck,
                    has_nose,
                    has_ear_l,
                    has_ear_r,
                    has_cat_ear_l,
                    has_cat_ear_r,
                    has_tail,
                    has_accessory_chain,
                )
                .to_string(),
            )
        };

        let base_draw_order = (idx as i32 + 1) * 10;
        let (vertex_z, depth_weight, view_depth_bias) =
            compute_mesh_3d_depth_profile(sem, &generated.positions, face_rect, &proxy_head_shell);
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
            draw_order: base_draw_order,
            draw_order_grid: None,
            opacity: layer.opacity as f32 / 255.0,
            opacity_grid: None,
            multiply_color: [1.0, 1.0, 1.0, 1.0],
            screen_color: [0.0, 0.0, 0.0, 0.0],
            blend_mode: effective_blend,
            mask_meshes: Vec::new(),
            invert_mask: false,
            visible: effective_visible,
            skin_binding: None,
            vertex_z,
            depth_weight,
            view_depth_bias,
            draw_order_hysteresis: 0.0,
            normal_texture_id: None,
            aux_texture_id: None,
        };

        // 登记遮罩基准网格
        if sem.is_eye_white() {
            eye_white_mesh_ids.insert(sem, mesh_id.clone());
        }
        if sem == SemanticPart::MouthInterior {
            mouth_interior_mesh_id = Some(mesh_id.clone());
        }
        if sem == SemanticPart::Face {
            face_mesh_id = Some(mesh_id.clone());
        }
        if sem == SemanticPart::Neck {
            let is_collar = layer.name.to_lowercase().contains("collar");
            if neck_mesh_id.is_none() || !is_collar {
                neck_mesh_id = Some(mesh_id.clone());
            }
        }

        // 网格级参数绑定（商业眼睑遮罩、商业唇遮罩、手势槽 80ms Cross-Fade + 1.04x 挤压拉伸、鼓脸颊等）
        apply_mesh_level_bindings(
            &mut mesh,
            face_rect,
            eyes_rect,
            mouth_rect,
            iris_l_center,
            iris_r_center,
            options.hide_mouth_interior_when_closed || dual_mouth_mode,
            dual_mouth_mode,
            has_eyelid_skin_l,
            has_eyelid_skin_r,
            has_mouth_skin,
        );

        // 动态层级 draw_order_grid：耳朵转头穿插切换 & 前臂/袖口/手掌抬臂越过躯干与侧发
        let max_base_draw_order = (layers.len() as i32 + 1) * 10;
        apply_dynamic_draw_order(&mut mesh, base_draw_order, max_base_draw_order);

        // SoulRig v6：连续整臂网格跨越肘关节时（兼容自然垂臂与 A-pose 外伸臂），自动激活 2D Dual-Complex 调和蒙皮！
        let maybe_ik = match sem {
            SemanticPart::ArmUpperLeft if arm_forearm_l_rect.is_none() => left_arm_ik.as_ref(),
            SemanticPart::ArmUpperRight if arm_forearm_r_rect.is_none() => right_arm_ik.as_ref(),
            _ => None,
        };
        if let Some(chain) = maybe_ik {
            let se_x = chain.rest_elbow[0] - chain.rest_shoulder[0];
            let se_y = chain.rest_elbow[1] - chain.rest_shoulder[1];
            let se_len = se_x.hypot(se_y).max(1.0);
            let ux = se_x / se_len;
            let uy = se_y / se_len;
            let max_proj = mesh
                .positions
                .iter()
                .map(|p| (p[0] - chain.rest_shoulder[0]) * ux + (p[1] - chain.rest_shoulder[1]) * uy)
                .fold(0.0f32, f32::max);
            let vertical_cross = layer_rects[idx]
                .map(|r| r.y1 > chain.rest_elbow[1] + 6.0)
                .unwrap_or(false);
            if max_proj > se_len + 4.0 || vertical_cross {
                // 改为挂于呼吸根下，由 Dual-Complex Skinning 直接读肩/肘角度进行零撕裂蒙皮
                mesh.parent_deformer_id = Some("def_body_breath".into());
                attach_arm_dual_complex_skinning(&mut mesh, chain);
            }
        }

        // 若 PSD 标记了 clipping 且存在明确基层，先记录基层（稍后也会按语义精确补齐眼白/口腔/阴影遮罩）
        if layer.clipping {
            if let Some(base_id) = clip_base {
                mesh.mask_meshes.push(base_id);
            }
        }

        meshes.push(mesh);
    }

    // 6. 自动将眼白设为瞳孔/高光/巩膜阴影的 mask_meshes、口腔设为牙/舌的 mask_meshes、脸/颈设为阴影的 mask_meshes
    for mesh in &mut meshes {
        match mesh.semantic {
            SemanticPart::EyeIrisLeft
            | SemanticPart::EyePupilLeft
            | SemanticPart::EyeHighlightLeft
            | SemanticPart::EyeScleraShadowLeft => {
                if let Some(w_id) = eye_white_mesh_ids
                    .get(&SemanticPart::EyeWhiteLeft)
                    .or_else(|| eye_white_mesh_ids.get(&SemanticPart::EyeWhite))
                {
                    mesh.mask_meshes = vec![w_id.clone()];
                }
            }
            SemanticPart::EyeIrisRight
            | SemanticPart::EyePupilRight
            | SemanticPart::EyeHighlightRight
            | SemanticPart::EyeScleraShadowRight => {
                if let Some(w_id) = eye_white_mesh_ids
                    .get(&SemanticPart::EyeWhiteRight)
                    .or_else(|| eye_white_mesh_ids.get(&SemanticPart::EyeWhite))
                {
                    mesh.mask_meshes = vec![w_id.clone()];
                }
            }
            SemanticPart::EyeIris
            | SemanticPart::EyePupil
            | SemanticPart::EyeHighlight
            | SemanticPart::EyeScleraShadow => {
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
            SemanticPart::Teeth
            | SemanticPart::TeethUpper
            | SemanticPart::TeethLower
            | SemanticPart::Tongue => {
                if let Some(m_id) = &mouth_interior_mesh_id {
                    mesh.mask_meshes = vec![m_id.clone()];
                }
            }
            SemanticPart::HairShadow => {
                if mesh.mask_meshes.is_empty() {
                    if let Some(f_id) = &face_mesh_id {
                        mesh.mask_meshes = vec![f_id.clone()];
                    }
                }
            }
            SemanticPart::NeckShadow => {
                if mesh.mask_meshes.is_empty() {
                    if let Some(n_id) = &neck_mesh_id {
                        mesh.mask_meshes = vec![n_id.clone()];
                    }
                }
            }
            _ => {}
        }
    }

    // 6.5 SoulRig v6：自动生成 Cubism-5 级跨网格接缝焊接绑定 (`GlueBinding`)
    let glue_bindings = build_auto_glue_bindings(&meshes);

    // 7. 构建 RenderGroup 与 Cubism 5 级独立多段链式摆锤 PhysicsGroup（叠加 rig_preset 覆盖）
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
        eyes_rect,
        hair_front_rect,
        hair_side_rect,
        hair_back_rect,
        accessory_rect,
        accessory_chain_rect,
        skirt_rect,
        skirt_ruffle_outer_rect,
        skirt_ruffle_mid_rect,
        skirt_ruffle_inner_rect,
        cat_ear_l_rect,
        cat_ear_r_rect,
        tail_union_rect,
        has_left_arm,
        has_right_arm,
        sleeve_cuff_l_rect.or(arm_forearm_l_rect),
        sleeve_cuff_r_rect.or(arm_forearm_r_rect),
        &preset,
    );

    let now = Utc::now().to_rfc3339();
    let mut metadata = BTreeMap::new();
    metadata.insert("generator".into(), serde_json::json!("studio-rig.autorig.v5"));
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
        ik_chains,
        proxy_head_shell: Some(proxy_head_shell),
        colliders,
        glue_bindings,
        expressions: build_default_expressions(),
        behavior: BehaviorConfig::default(),
        layers: layer_metas,
        metadata,
    })
}

fn union_side_hands(map: &HashMap<SemanticPart, RectF>, side: BodySide) -> Option<RectF> {
    let mut acc: Option<RectF> = None;
    for (&sem, &r) in map {
        let matches_side = match (sem, side) {
            (SemanticPart::ArmWristLeft | SemanticPart::HandLeft, BodySide::Left) => true,
            (SemanticPart::ArmWristRight | SemanticPart::HandRight, BodySide::Right) => true,
            (SemanticPart::HandGestureSlot { side: s, .. }, target) if s == target => true,
            _ => false,
        };
        if matches_side {
            acc = Some(match acc {
                None => r,
                Some(prev) => prev.union(r),
            });
        }
    }
    acc
}

/// 为跨关节手臂网格自动附加 2D 余切拉普拉斯调和权重 + 2D 对偶复数蒙皮 (`SkinBinding`)。
pub fn attach_arm_dual_complex_skinning(mesh: &mut ArtMesh, chain: &IkChainDef) {
    let sh_sign = if chain.is_char_left { -1.0 } else { 1.0 };
    let el_sign = if chain.is_char_left { 1.0 } else { -1.0 };
    let bones = vec![
        BoneDef {
            id: format!("{}_upper", chain.id),
            name: "UpperArm".into(),
            parent_bone_index: None,
            head: chain.rest_shoulder,
            tail: chain.rest_elbow,
            param_id: Some(chain.shoulder_param.clone()),
            angle_scale: sh_sign,
            deformer_id: Some(chain.shoulder_deformer_id.clone()),
        },
        BoneDef {
            id: format!("{}_forearm", chain.id),
            name: "Forearm".into(),
            parent_bone_index: Some(0),
            head: chain.rest_elbow,
            tail: chain.rest_wrist,
            param_id: Some(chain.elbow_param.clone()),
            angle_scale: el_sign,
            deformer_id: Some(chain.elbow_deformer_id.clone()),
        },
    ];
    let weights = compute_harmonic_weights(&mesh.positions, &mesh.indices, &bones);
    mesh.skin_binding = Some(SkinBinding {
        bones,
        weights,
        use_dual_complex: true,
    });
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

#[allow(clippy::too_many_arguments)]
fn select_parent_deformer(
    sem: SemanticPart,
    has_left_arm: bool,
    has_right_arm: bool,
    has_skirt: bool,
    has_skirt_ruffle_outer: bool,
    has_skirt_ruffle_mid: bool,
    has_skirt_ruffle_inner: bool,
    has_neck: bool,
    has_nose: bool,
    has_ear_l: bool,
    has_ear_r: bool,
    has_cat_ear_l: bool,
    has_cat_ear_r: bool,
    has_tail: bool,
    has_accessory_chain: bool,
) -> &'static str {
    match sem {
        SemanticPart::Body
        | SemanticPart::ShoulderCap
        | SemanticPart::ArmUpper
        | SemanticPart::ArmForearm
        | SemanticPart::SleeveCuff
        | SemanticPart::ArmWrist
        | SemanticPart::Hand => "def_body_breath",
        SemanticPart::Neck | SemanticPart::NeckShadow => {
            if has_neck {
                "def_neck_follow"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ShoulderCapLeft => {
            if has_left_arm {
                "deformer_shoulder_cap_l"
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
        SemanticPart::SleeveCuffLeft => {
            if has_left_arm {
                "deformer_sleeve_cuff_l"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ArmWristLeft
        | SemanticPart::HandLeft
        | SemanticPart::HandGestureSlot {
            side: BodySide::Left,
            ..
        } => {
            if has_left_arm {
                "deformer_arm_l_wrist"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ShoulderCapRight => {
            if has_right_arm {
                "deformer_shoulder_cap_r"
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
        SemanticPart::SleeveCuffRight => {
            if has_right_arm {
                "deformer_sleeve_cuff_r"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::ArmWristRight
        | SemanticPart::HandRight
        | SemanticPart::HandGestureSlot {
            side: BodySide::Right,
            ..
        } => {
            if has_right_arm {
                "deformer_arm_r_wrist"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::HandGestureSlot {
            side: BodySide::Center,
            ..
        } => "def_body_breath",
        SemanticPart::Skirt => {
            if has_skirt {
                "deformer_skirt_sway"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::SkirtRuffleOuter => {
            if has_skirt_ruffle_outer {
                "deformer_skirt_ruffle_outer"
            } else if has_skirt {
                "deformer_skirt_sway"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::SkirtRuffleMid => {
            if has_skirt_ruffle_mid {
                "deformer_skirt_ruffle_mid"
            } else if has_skirt {
                "deformer_skirt_sway"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::SkirtRuffleInner => {
            if has_skirt_ruffle_inner {
                "deformer_skirt_ruffle_inner"
            } else if has_skirt {
                "deformer_skirt_sway"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::TailRoot => {
            if has_tail {
                "def_tail_root"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::TailMid => {
            if has_tail {
                "def_tail_mid"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::TailTip => {
            if has_tail {
                "def_tail_tip"
            } else {
                "def_body_breath"
            }
        }
        SemanticPart::CatEarLeft | SemanticPart::CatEarBackLeft | SemanticPart::CatEarTuftLeft => {
            if has_cat_ear_l {
                "def_cat_ear_l"
            } else {
                "def_head_container"
            }
        }
        SemanticPart::CatEarRight
        | SemanticPart::CatEarBackRight
        | SemanticPart::CatEarTuftRight => {
            if has_cat_ear_r {
                "def_cat_ear_r"
            } else {
                "def_head_container"
            }
        }
        SemanticPart::Nose => {
            if has_nose {
                "def_nose_parallax"
            } else {
                "def_face_nine_pose"
            }
        }
        SemanticPart::EarLeft => {
            if has_ear_l {
                "def_ear_left_parallax"
            } else {
                "def_face_nine_pose"
            }
        }
        SemanticPart::EarRight => {
            if has_ear_r {
                "def_ear_right_parallax"
            } else {
                "def_face_nine_pose"
            }
        }
        SemanticPart::Face
        | SemanticPart::Ear
        | SemanticPart::Blush
        | SemanticPart::HairShadow => "def_face_nine_pose",
        SemanticPart::EyeWhite
        | SemanticPart::EyeWhiteLeft
        | SemanticPart::EyeWhiteRight
        | SemanticPart::EyeScleraShadow
        | SemanticPart::EyeScleraShadowLeft
        | SemanticPart::EyeScleraShadowRight
        | SemanticPart::EyeLash
        | SemanticPart::EyeLashLeft
        | SemanticPart::EyeLashRight
        | SemanticPart::EyeLashLower
        | SemanticPart::EyeLashLowerLeft
        | SemanticPart::EyeLashLowerRight
        | SemanticPart::EyelidSkinUpper
        | SemanticPart::EyelidSkinUpperLeft
        | SemanticPart::EyelidSkinUpperRight
        | SemanticPart::EyelidSkinLower
        | SemanticPart::EyelidSkinLowerLeft
        | SemanticPart::EyelidSkinLowerRight
        | SemanticPart::EyelidCrease
        | SemanticPart::EyelidCreaseLeft
        | SemanticPart::EyelidCreaseRight => "def_eyes_root",
        SemanticPart::EyeIris
        | SemanticPart::EyeIrisLeft
        | SemanticPart::EyeIrisRight
        | SemanticPart::EyePupil
        | SemanticPart::EyePupilLeft
        | SemanticPart::EyePupilRight => "def_eye_gaze",
        SemanticPart::EyeHighlight
        | SemanticPart::EyeHighlightLeft
        | SemanticPart::EyeHighlightRight => "def_eye_highlight_jelly",
        SemanticPart::MouthInterior
        | SemanticPart::MouthUpperSkin
        | SemanticPart::MouthLowerSkin
        | SemanticPart::Teeth
        | SemanticPart::TeethUpper
        | SemanticPart::TeethLower
        | SemanticPart::Tongue
        | SemanticPart::MouthLip => "def_mouth_group",
        SemanticPart::Eyebrow | SemanticPart::EyebrowLeft | SemanticPart::EyebrowRight => {
            "def_brows_group"
        }
        SemanticPart::HairFront
        | SemanticPart::HairFrontCenter
        | SemanticPart::HairFrontLeft
        | SemanticPart::HairFrontRight
        | SemanticPart::Ahoge => "def_hair_front",
        SemanticPart::HairSide
        | SemanticPart::HairSideLeft
        | SemanticPart::HairSideRight
        | SemanticPart::HairSideInner
        | SemanticPart::HairSideInnerLeft
        | SemanticPart::HairSideInnerRight
        | SemanticPart::HairSideOuter
        | SemanticPart::HairSideOuterLeft
        | SemanticPart::HairSideOuterRight => "def_hair_side",
        SemanticPart::HairBack
        | SemanticPart::HairBackLeft
        | SemanticPart::HairBackCenter
        | SemanticPart::HairBackRight => "def_hair_back",
        SemanticPart::Accessory => "def_accessory",
        SemanticPart::AccessoryChain => {
            if has_accessory_chain {
                "def_accessory_chain"
            } else {
                "def_accessory"
            }
        }
        SemanticPart::Unknown => "def_head_container",
    }
}

fn select_render_group(sem: SemanticPart) -> &'static str {
    if sem.is_hair_back() || sem.is_tail() {
        return "rg_hair_back";
    }
    if sem.is_arm()
        || sem.is_skirt()
        || matches!(
            sem,
            SemanticPart::Body | SemanticPart::Neck | SemanticPart::NeckShadow
        )
    {
        return "rg_body";
    }
    if sem.is_hair_front()
        || sem.is_hair_side()
        || matches!(
            sem,
            SemanticPart::Accessory
                | SemanticPart::AccessoryChain
                | SemanticPart::CatEarLeft
                | SemanticPart::CatEarRight
                | SemanticPart::CatEarTuftLeft
                | SemanticPart::CatEarTuftRight
        )
    {
        return "rg_hair_front";
    }
    "rg_head"
}

// ============================================================================
// SoulRig v5：3D 头部代理壳、顶点深度剖面与 2.5D 解剖学胶囊碰撞体生成
// ============================================================================

fn build_proxy_head_shell(face_rect: RectF) -> ProxyHeadShell {
    let rx = (face_rect.width() * 0.52).max(24.0);
    let ry = (face_rect.height() * 0.54).max(24.0);
    let rz = (rx * 1.05).max(28.0);
    ProxyHeadShell {
        enabled: true,
        center: [face_rect.cx(), face_rect.cy(), 0.0],
        radii: [rx, ry, rz],
        focal_length: (rx * 3.1).max(240.0),
        max_yaw_deg: 50.0,
        max_pitch_deg: 30.0,
        rotation_scale: 0.44,
        perspective_strength: 1.15,
    }
}

/// 按语义为头部相关网格生成 3D 代理壳每顶点深度 `vertex_z` 与 `(depth_weight, view_depth_bias)`。
/// 关键一致性：眼白/虹膜/瞳孔/高光/睫毛全部共享同一套眼眶前景凸面公式与权重，
/// 既保证 ±50° 近远眼透视缩放比 ≥ 1.18，又保证瞳孔与眼白严格零脱框！
fn compute_mesh_3d_depth_profile(
    sem: SemanticPart,
    positions: &[Point2],
    face_rect: RectF,
    shell: &ProxyHeadShell,
) -> (Vec<f32>, f32, f32) {
    let cx = shell.center[0];
    let cy = shell.center[1];
    let rx = shell.radii[0].max(20.0);
    let ry = shell.radii[1].max(20.0);
    let rz = shell.radii[2].max(20.0);

    // 身体/四肢/裙摆/尾巴/颈部不受头部 3D 代理壳驱动
    if sem.is_arm()
        || sem.is_skirt()
        || sem.is_tail()
        || matches!(
            sem,
            SemanticPart::Body | SemanticPart::Neck | SemanticPart::NeckShadow
        )
    {
        return (Vec::new(), 0.0, 0.0);
    }

    let is_eye_family = sem.is_eye_white()
        || sem.is_eye_sclera_shadow()
        || sem.is_eye_iris()
        || sem.is_eye_pupil()
        || sem.is_eye_highlight()
        || sem.is_eye_lash()
        || sem.is_eyelid_skin()
        || sem.is_eyelid_crease()
        || sem.is_eyebrow();

    let (depth_weight, view_depth_bias) = if is_eye_family {
        (0.78, 0.25)
    } else if sem == SemanticPart::Nose {
        (0.65, 0.45)
    } else if sem.is_mouth_skin()
        || sem.is_teeth()
        || matches!(
            sem,
            SemanticPart::MouthInterior | SemanticPart::MouthLip | SemanticPart::Tongue
        )
    {
        // SoulRig v6：与 Face (0.34) 紧密对齐至 0.40，大角度转头嘴巴绝不滑出脸廓
        (0.40, 0.14)
    } else if matches!(
        sem,
        SemanticPart::Face | SemanticPart::Blush | SemanticPart::HairShadow
    ) {
        (0.34, 0.0)
    } else if sem.is_hair_front() {
        (0.45, 0.30)
    } else if sem.is_hair_side() {
        (0.35, 0.15)
    } else if matches!(sem, SemanticPart::Accessory | SemanticPart::AccessoryChain) {
        (0.42, 0.35)
    } else if matches!(
        sem,
        SemanticPart::CatEarBackLeft | SemanticPart::CatEarBackRight
    ) {
        (0.45, -0.32)
    } else if sem.is_ear() || sem.is_cat_ear() {
        (0.45, -0.15)
    } else if sem.is_hair_back() {
        (0.25, -0.50)
    } else {
        (0.0, 0.0)
    };

    if depth_weight <= 1e-5 {
        return (Vec::new(), 0.0, 0.0);
    }

    let face_h = face_rect.height().max(24.0);
    let mut vz = Vec::with_capacity(positions.len());
    for &p in positions {
        let u = ((p[0] - cx) / rx).clamp(-1.35, 1.35);
        let v = ((p[1] - cy) / ry).clamp(-1.35, 1.35);
        let dome = (1.0 - 0.62 * (u * u).min(1.4) - 0.50 * (v * v).min(1.4))
            .max(0.08)
            .sqrt();
        let z = if is_eye_family {
            // 眼眶凸面：近眼/远眼在不同 x 上具有清晰 Z 梯度，弱透视放大近眼、收敛远眼
            let eye_dome = (1.0 - 0.55 * (u * u).min(1.3)).max(0.18).sqrt();
            rz * (0.95 * eye_dome + 0.14)
        } else if sem == SemanticPart::Nose {
            let nose_t = ((p[1] - face_rect.y0) / face_h).clamp(0.0, 1.0);
            rz * (1.05 + 0.25 * nose_t)
        } else if sem.is_mouth_skin()
            || sem.is_teeth()
            || matches!(
                sem,
                SemanticPart::MouthInterior | SemanticPart::MouthLip | SemanticPart::Tongue
            )
        {
            rz * (0.82 * dome + 0.06)
        } else if matches!(
            sem,
            SemanticPart::Face | SemanticPart::Blush | SemanticPart::HairShadow
        ) {
            rz * 0.80 * dome
        } else if sem.is_hair_front() {
            rz * (0.82 * dome + 0.18)
        } else if sem.is_hair_side() {
            rz * (0.58 * dome)
        } else if matches!(sem, SemanticPart::Accessory | SemanticPart::AccessoryChain) {
            rz * (0.76 * dome + 0.16)
        } else if matches!(
            sem,
            SemanticPart::CatEarBackLeft | SemanticPart::CatEarBackRight
        ) {
            -rz * 0.35
        } else if sem.is_ear() || sem.is_cat_ear() {
            -rz * 0.15
        } else if sem.is_hair_back() {
            -rz * (0.55 + 0.15 * dome)
        } else {
            0.0
        };
        vz.push(z);
    }

    (vz, depth_weight, view_depth_bias)
}

/// 自动构建 6 个 2.5D 解剖学胶囊碰撞体（头颅、左颊、右颊、左肩、右肩、躯干），防止头发/尾巴/裙摆穿模。
fn build_anatomy_colliders(
    face_rect: RectF,
    body_rect: RectF,
    left_pivots: PreciseArmPivots,
    right_pivots: PreciseArmPivots,
) -> Vec<CapsuleCollider2D> {
    let fcx = face_rect.cx();
    let fcy = face_rect.cy();
    let fw = face_rect.width().max(32.0);
    let fh = face_rect.height().max(32.0);
    let bcx = body_rect.cx();
    let bw = body_rect.width().max(48.0);
    let bh = body_rect.height().max(64.0);

    let sh_l = left_pivots
        .shoulder
        .unwrap_or([bcx + bw * 0.28, body_rect.y0 + bh * 0.14]);
    let sh_r = right_pivots
        .shoulder
        .unwrap_or([bcx - bw * 0.28, body_rect.y0 + bh * 0.14]);

    vec![
        // 1. 头颅核心胶囊（紧致内收以防顶偏静息刘海与侧发锚点）
        CapsuleCollider2D {
            id: "col_head_core".into(),
            name: "头颅碰撞胶囊".into(),
            p0: [fcx, face_rect.y0 + fh * 0.30],
            p1: [fcx, face_rect.y1 - fh * 0.24],
            radius: (fw * 0.26).clamp(12.0, 76.0),
            layer_mask: COLLIDER_MASK_HEAD,
            z_depth: 0.2,
            follow: ColliderFollow::Head,
        },
        // 2. 角色左颊（画面右侧）防侧发穿透脸颊
        CapsuleCollider2D {
            id: "col_cheek_l".into(),
            name: "左颊碰撞胶囊".into(),
            p0: [fcx + fw * 0.20, fcy + fh * 0.06],
            p1: [fcx + fw * 0.16, face_rect.y1 - fh * 0.16],
            radius: (fw * 0.13).clamp(8.0, 42.0),
            layer_mask: COLLIDER_MASK_HEAD,
            z_depth: 0.35,
            follow: ColliderFollow::Head,
        },
        // 3. 角色右颊（画面左侧）防侧发穿透脸颊
        CapsuleCollider2D {
            id: "col_cheek_r".into(),
            name: "右颊碰撞胶囊".into(),
            p0: [fcx - fw * 0.20, fcy + fh * 0.06],
            p1: [fcx - fw * 0.16, face_rect.y1 - fh * 0.16],
            radius: (fw * 0.13).clamp(8.0, 42.0),
            layer_mask: COLLIDER_MASK_HEAD,
            z_depth: 0.35,
            follow: ColliderFollow::Head,
        },
        // 4. 角色左肩（画面右侧）防披发穿肩
        CapsuleCollider2D {
            id: "col_shoulder_l".into(),
            name: "左肩碰撞胶囊".into(),
            p0: [bcx + bw * 0.10, sh_l[1]],
            p1: [sh_l[0], sh_l[1] + 10.0],
            radius: (bw * 0.11).clamp(10.0, 44.0),
            layer_mask: COLLIDER_MASK_SHOULDER,
            z_depth: 0.0,
            follow: ColliderFollow::Body,
        },
        // 5. 角色右肩（画面左侧）防披发穿肩
        CapsuleCollider2D {
            id: "col_shoulder_r".into(),
            name: "右肩碰撞胶囊".into(),
            p0: [bcx - bw * 0.10, sh_r[1]],
            p1: [sh_r[0], sh_r[1] + 10.0],
            radius: (bw * 0.11).clamp(10.0, 44.0),
            layer_mask: COLLIDER_MASK_SHOULDER,
            z_depth: 0.0,
            follow: ColliderFollow::Body,
        },
        // 6. 躯干核心胶囊（胸腔至腰腹，防长发/尾巴/裙摆穿身）
        CapsuleCollider2D {
            id: "col_torso".into(),
            name: "躯干碰撞胶囊".into(),
            p0: [bcx, body_rect.y0 + bh * 0.20],
            p1: [bcx, body_rect.y0 + bh * 0.68],
            radius: (bw * 0.18).clamp(14.0, 72.0),
            layer_mask: COLLIDER_MASK_BODY,
            z_depth: -0.1,
            follow: ColliderFollow::Body,
        },
    ]
}

// ============================================================================
// Deformer 构造器
// ============================================================================

/// 广角转头平滑增益曲线（SoulRig v5 拓宽至 ±50°）：在 `±30°` 内与标准 1:1 对齐，
/// 在 `30°..50°` 温和延展防折叠塌脸。
#[inline]
fn wide_angle_x_factor(deg: f32) -> f32 {
    let norm = deg / 30.0;
    let mag = norm.abs();
    let curved = if mag <= 1.0 {
        mag
    } else {
        1.0 + (mag - 1.0) * 0.64
    };
    norm.signum() * curved
}

/// 根部全身位移与缩放 Deformer (`ParamBodyPosX` / `ParamBodyPosY` / `ParamBodyScale`)
/// SoulRig v4：底部锚点取全角色最底缘 (`full_body_bottom_y`)，缩放与倾斜时双脚/裙摆稳固不漂移。
fn build_body_pos_scale_deformer(
    body_rect: RectF,
    full_body_bottom_y: f32,
    cw: f32,
    ch: f32,
) -> DeformerNode {
    let anchor = [body_rect.cx(), full_body_bottom_y.min(ch * 0.99)];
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
                    quad_delta: None,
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
                    quad_delta: None,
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

#[derive(Debug, Clone, Copy, Default)]
struct PreciseArmPivots {
    shoulder: Option<Point2>,
    elbow: Option<Point2>,
    wrist: Option<Point2>,
}

/// 计算两张图层在画布世界坐标下非透明像素（`alpha > 16`）交叠区域的加权质心。
fn compute_overlap_alpha_centroid(a: &PsdLayer, b: &PsdLayer) -> Option<Point2> {
    let x0 = a.left.max(b.left);
    let y0 = a.top.max(b.top);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let aw = a.width as usize;
    let bw = b.width as usize;
    if aw == 0 || bw == 0 || a.rgba.len() < aw * a.height as usize * 4 || b.rgba.len() < bw * b.height as usize * 4 {
        return None;
    }
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let mut w_sum = 0.0f64;
    for y in y0..y1 {
        let ay = (y - a.top) as usize;
        let by = (y - b.top) as usize;
        let a_row = ay * aw;
        let b_row = by * bw;
        for x in x0..x1 {
            let ax = (x - a.left) as usize;
            let bx = (x - b.left) as usize;
            let aa = a.rgba[(a_row + ax) * 4 + 3];
            if aa <= 16 {
                continue;
            }
            let ba = b.rgba[(b_row + bx) * 4 + 3];
            if ba <= 16 {
                continue;
            }
            let wt = (aa.min(ba) as f64) / 255.0;
            sum_x += (x as f64 + 0.5) * wt;
            sum_y += (y as f64 + 0.5) * wt;
            w_sum += wt;
        }
    }
    if w_sum > 4.0 {
        Some([(sum_x / w_sum) as f32, (sum_y / w_sum) as f32])
    } else {
        None
    }
}

/// 计算单张图层在垂直子区间 `[frac_y0, frac_y1]` 内的非透明像素质心。
fn compute_layer_band_centroid(layer: &PsdLayer, frac_y0: f32, frac_y1: f32) -> Option<Point2> {
    let (_, min_y, _, max_y, _, _, _) = layer.alpha_stats()?;
    let h = (max_y - min_y).max(1.0);
    let band_y0 = min_y + h * frac_y0;
    let band_y1 = min_y + h * frac_y1;
    let w = layer.width as usize;
    let lh = layer.height as usize;
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    let mut w_sum = 0.0f64;
    for y in 0..lh {
        let gy = layer.top as f32 + y as f32 + 0.5;
        if gy < band_y0 || gy > band_y1 {
            continue;
        }
        let row = y * w;
        for x in 0..w {
            let a = layer.rgba[(row + x) * 4 + 3];
            if a <= 16 {
                continue;
            }
            let wt = a as f64 / 255.0;
            sum_x += (layer.left as f64 + x as f64 + 0.5) * wt;
            sum_y += gy as f64 * wt;
            w_sum += wt;
        }
    }
    if w_sum > 2.0 {
        Some([(sum_x / w_sum) as f32, (sum_y / w_sum) as f32])
    } else {
        None
    }
}

/// 基于真实图层像素交叠质心精准定位单侧肩 / 肘 / 腕关节枢轴。
fn compute_precise_arm_pivots(
    _is_char_left: bool,
    body_layer: Option<&PsdLayer>,
    shoulder_cap_layer: Option<&PsdLayer>,
    upper_layer: Option<&PsdLayer>,
    forearm_layer: Option<&PsdLayer>,
    wrist_layer: Option<&PsdLayer>,
    hand_layer: Option<&PsdLayer>,
) -> PreciseArmPivots {
    // 1. 腕部：若存在独立圆形手腕关节层 ArmWrist*，其真实像素质心即为 1px 级精准腕枢轴；
    // 否则在连体臂模式下取上臂与手掌交叠质心，在分段模式下取前臂与手掌交叠质心。
    let wrist = wrist_layer
        .and_then(|l| l.alpha_stats().map(|(_, _, _, _, cx, cy, _)| [cx, cy]))
        .or_else(|| match (forearm_layer, hand_layer) {
            (Some(f), Some(h)) => compute_overlap_alpha_centroid(f, h),
            _ => None,
        })
        .or_else(|| match (upper_layer, forearm_layer, hand_layer) {
            (Some(u), None, Some(h)) => compute_overlap_alpha_centroid(u, h),
            _ => None,
        });

    // 2. 肘部：上臂与前臂球形关节圆帽的重叠区域加权质心即为精准球心
    let elbow = match (upper_layer, forearm_layer) {
        (Some(u), Some(f)) => compute_overlap_alpha_centroid(u, f),
        _ => None,
    };

    // 3. 肩部：优先取上臂顶段 (10%..36%) 与肩帽/躯干交界处的真实像素质心
    let shoulder = upper_layer.and_then(|u| {
        let cap_ov = shoulder_cap_layer.and_then(|sc| compute_overlap_alpha_centroid(u, sc));
        let body_ov = body_layer.and_then(|b| compute_overlap_alpha_centroid(u, b));
        let top_band = compute_layer_band_centroid(u, 0.12, 0.34);
        match (cap_ov, body_ov, top_band) {
            (Some(co), _, Some(tb)) => Some([co[0] * 0.45 + tb[0] * 0.55, co[1] * 0.45 + tb[1] * 0.55]),
            (None, Some(bo), Some(tb)) => Some([bo[0] * 0.45 + tb[0] * 0.55, bo[1] * 0.45 + tb[1] * 0.55]),
            (Some(co), _, None) => Some(co),
            (None, Some(bo), None) => Some(bo),
            (None, None, tb) => tb,
        }
    });

    PreciseArmPivots {
        shoulder,
        elbow,
        wrist,
    }
}

/// 构建商业级单侧自由手臂多段层级链（肩 → 肘 → 腕 + 独立物理袖口 + 2-Bone Soft-IK 链定义）。
///
/// 运动方向直觉约定（画布 X 向右、Y 向下，角色左臂在画面右侧、角色右臂在画面左侧）：
/// - `ParamArm*Shoulder > 0`：向外上方抬起（左臂逆时针 `angle_deg < 0`，右臂顺时针 `angle_deg > 0`）；
/// - `ParamArm*Elbow > 0`：朝身体内侧/脸颊方向弯曲收拢（左肘顺时针 `angle_deg > 0`，右肘逆时针 `angle_deg < 0`）；
/// - `ParamArm*Wrist > 0`：手腕柔和向内轻翘（左腕顺时针，右腕逆时针），并随手势切换叠加轻微腕部弹性扭转。
#[allow(clippy::too_many_arguments)]
fn build_arm_chain_deformers(
    is_char_left: bool,
    upper_rect: Option<RectF>,
    forearm_rect: Option<RectF>,
    cuff_rect: Option<RectF>,
    hand_rect: Option<RectF>,
    precise_pivots: PreciseArmPivots,
    body_rect: RectF,
    hair_amp: f32,
) -> (
    DeformerNode,
    DeformerNode,
    DeformerNode,
    DeformerNode,
    DeformerNode,
    IkChainDef,
) {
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

    // 肩峰锚点：优先像素级交叠质心，兜底取上臂顶内侧（紧贴躯干肩窝）
    let shoulder_pivot = precise_pivots.shoulder.unwrap_or_else(|| {
        if is_char_left {
            [
                u_rect.x0 + u_rect.width() * 0.34,
                u_rect.y0 + u_rect.height() * 0.18,
            ]
        } else {
            [
                u_rect.x1 - u_rect.width() * 0.34,
                u_rect.y0 + u_rect.height() * 0.18,
            ]
        }
    });

    // 腕部锚点（先于连体臂肘部精算，确保无独立前臂层时肘部落在肩→腕自然中点）
    let wrist_pivot = precise_pivots.wrist.unwrap_or_else(|| match (forearm_rect, hand_rect) {
        (Some(f), Some(h)) => {
            let ov_x0 = f.x0.max(h.x0);
            let ov_x1 = f.x1.min(h.x1);
            let wx = if ov_x1 > ov_x0 {
                (ov_x0 + ov_x1) * 0.5
            } else {
                (f.cx() + h.cx()) * 0.5
            };
            let wy = (f.y1 + h.y0) * 0.5;
            [wx, wy]
        }
        (Some(f), None) => [f.cx(), f.y1 - f.height() * 0.06],
        (None, Some(h)) => {
            if let Some(u) = upper_rect {
                let ov_x0 = u.x0.max(h.x0);
                let ov_x1 = u.x1.min(h.x1);
                let ov_y0 = u.y0.max(h.y0);
                let ov_y1 = u.y1.min(h.y1);
                if ov_x1 > ov_x0 && ov_y1 > ov_y0 {
                    [(ov_x0 + ov_x1) * 0.5, (ov_y0 + ov_y1) * 0.5]
                } else {
                    [h.cx(), h.y0 + h.height() * 0.20]
                }
            } else {
                [h.cx(), h.y0 + h.height() * 0.14]
            }
        }
        (None, None) => {
            let far_x = if is_char_left {
                u_rect.x1 - u_rect.width() * 0.12
            } else {
                u_rect.x0 + u_rect.width() * 0.12
            };
            [far_x, u_rect.y1 - u_rect.height() * 0.10]
        }
    });

    // 肘部锚点：优先上臂∩前臂球形关节真实像素质心；连续整臂模式下精准取肩→腕连线中点，驱动零撕裂 DCS 弯曲
    let elbow_pivot = precise_pivots.elbow.unwrap_or_else(|| match (upper_rect, forearm_rect) {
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
        (Some(u), None) => {
            if hand_rect.is_some() {
                [
                    (shoulder_pivot[0] + wrist_pivot[0]) * 0.5,
                    (shoulder_pivot[1] + wrist_pivot[1]) * 0.5,
                ]
            } else {
                let far_x = if is_char_left {
                    u.x1 - u.width() * 0.14
                } else {
                    u.x0 + u.width() * 0.14
                };
                let far_y = u.y1 - u.height() * 0.12;
                [
                    shoulder_pivot[0] + (far_x - shoulder_pivot[0]) * 0.52,
                    shoulder_pivot[1] + (far_y - shoulder_pivot[1]) * 0.52,
                ]
            }
        }
        (None, Some(f)) => [f.cx(), f.y0 + f.height() * 0.10],
        (None, None) => [u_rect.cx(), u_rect.y1],
    });

    let effective_cuff_rect = cuff_rect
        .or(forearm_rect)
        .unwrap_or_else(|| {
            RectF::new(
                wrist_pivot[0] - 28.0,
                wrist_pivot[1] - 36.0,
                wrist_pivot[0] + 28.0,
                wrist_pivot[1] + 24.0,
            )
        })
        .expand(10.0, 10.0);

    let (
        sh_id,
        sh_name,
        sh_param,
        el_id,
        el_name,
        el_param,
        wr_id,
        wr_name,
        wr_param,
        gesture_param,
        cuff_id,
        cuff_name,
        cuff_param,
        ik_id,
        ik_name,
        ik_x_param,
        ik_y_param,
        ik_w_param,
    ) = if is_char_left {
        (
            "deformer_arm_l_shoulder",
            "ArmLShoulder",
            PARAM_ARM_L_SHOULDER,
            "deformer_arm_l_elbow",
            "ArmLElbow",
            PARAM_ARM_L_ELBOW,
            "deformer_arm_l_wrist",
            "ArmLWrist",
            PARAM_ARM_L_WRIST,
            PARAM_HAND_L_GESTURE,
            "deformer_sleeve_cuff_l",
            "SleeveCuffL",
            PARAM_SLEEVE_CUFF_L,
            "ik_arm_l",
            "LeftArmSoftIK",
            PARAM_ARM_L_IK_X,
            PARAM_ARM_L_IK_Y,
            PARAM_ARM_L_IK_WEIGHT,
        )
    } else {
        (
            "deformer_arm_r_shoulder",
            "ArmRShoulder",
            PARAM_ARM_R_SHOULDER,
            "deformer_arm_r_elbow",
            "ArmRElbow",
            PARAM_ARM_R_ELBOW,
            "deformer_arm_r_wrist",
            "ArmRWrist",
            PARAM_ARM_R_WRIST,
            PARAM_HAND_R_GESTURE,
            "deformer_sleeve_cuff_r",
            "SleeveCuffR",
            PARAM_SLEEVE_CUFF_R,
            "ik_arm_r",
            "RightArmSoftIK",
            PARAM_ARM_R_IK_X,
            PARAM_ARM_R_IK_Y,
            PARAM_ARM_R_IK_WEIGHT,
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

    // 手腕 Rotation（[-60, 0, 60] + 手势切换时腕部微扭转）
    let mut wr_grid = KeyGrid::new(vec![wr_param.into()], vec![vec![-60.0, 0.0, 60.0]]);
    wr_grid.insert(
        vec![0],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: -60.0 * el_sign,
            scale: [1.0, 1.0],
        },
    );
    wr_grid.insert(vec![1], RotationPose::default());
    wr_grid.insert(
        vec![2],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: 60.0 * el_sign,
            scale: [1.0, 1.0],
        },
    );

    // 肩帽半权重跟随 Deformer（跟随肩旋转角 28%，高举双臂时荷叶袖头紧贴肩窝、绝不倒插胸口）
    let (cap_id, cap_name) = if is_char_left {
        ("deformer_shoulder_cap_l", "ShoulderCapL")
    } else {
        ("deformer_shoulder_cap_r", "ShoulderCapR")
    };
    let mut cap_grid = KeyGrid::new(vec![sh_param.into()], vec![vec![-90.0, 0.0, 120.0]]);
    cap_grid.insert(
        vec![0],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: -22.0 * sh_sign,
            scale: [1.0, 1.0],
        },
    );
    cap_grid.insert(vec![1], RotationPose::default());
    cap_grid.insert(
        vec![2],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: 32.0 * sh_sign,
            scale: [1.0, 1.0],
        },
    );
    let shoulder_cap = DeformerNode {
        id: cap_id.into(),
        name: cap_name.into(),
        parent_id: Some("def_body_breath".into()),
        depth: 4,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: shoulder_pivot,
            rest_angle_deg: 0.0,
            rest_scale: [1.0, 1.0],
            key_grid: cap_grid,
            blend_bindings: Vec::new(),
        },
    };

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

    // 腕部微扭转叠加：在手势槽过渡切换期间提供柔和的腕部扭转韵律
    let wrist = DeformerNode {
        id: wr_id.into(),
        name: wr_name.into(),
        parent_id: Some(el_id.into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Rotation {
            rest_origin: wrist_pivot,
            rest_angle_deg: 0.0,
            rest_scale: [1.0, 1.0],
            key_grid: wr_grid,
            blend_bindings: vec![BlendBinding {
                id: format!("{wr_id}_gesture_micro_twist"),
                param_id: gesture_param.into(),
                ref_value: 0.0,
                peak_value: 5.0,
                limit: BlendLimit::new(0.0, 1.0),
                delta: RotationPose {
                    origin_offset: [0.0, 0.0],
                    angle_deg: 4.5 * el_sign,
                    scale: [0.0, 0.0],
                },
                quad_delta: None,
            }],
        },
    };

    // 袖口独立物理 Warp（顶部衔接前臂锚死，底部荷叶边由 ParamSleeveCuffL/R 驱动对称弧长摆动）
    let cuff_cols = 3;
    let cuff_rows = 4;
    let cuff_rest = make_rect_grid(effective_cuff_rect, cuff_cols, cuff_rows);
    let cuff_len = effective_cuff_rect.height().max(24.0);
    let cuff_sway_px = 18.0 * hair_amp;
    let mut cuff_delta = vec![[0.0f32, 0.0f32]; cuff_cols * cuff_rows];
    let mut cuff_quad = vec![[0.0f32, 0.0f32]; cuff_cols * cuff_rows];
    for r in 1..cuff_rows {
        let t = r as f32 / (cuff_rows - 1) as f32;
        let curve = t.powf(1.65);
        let dx = cuff_sway_px * curve;
        let dy_arc = -0.40 * (dx * dx) / cuff_len;
        for c in 0..cuff_cols {
            let u = c as f32 / (cuff_cols - 1) as f32 - 0.5;
            cuff_delta[r * cuff_cols + c] = [dx * (1.0 + 0.16 * u.abs()), 0.0];
            cuff_quad[r * cuff_cols + c] = [0.0, dy_arc];
        }
    }
    let cuff = DeformerNode {
        id: cuff_id.into(),
        name: cuff_name.into(),
        parent_id: Some(el_id.into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols: cuff_cols,
            rows: cuff_rows,
            rest_points: cuff_rest,
            key_grid: KeyGrid::empty(),
            blend_bindings: vec![BlendBinding {
                id: format!("{cuff_id}_sway"),
                param_id: cuff_param.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.35, 1.35),
                delta: cuff_delta,
                quad_delta: Some(cuff_quad),
            }],
        },
    };

    let l1 = (elbow_pivot[0] - shoulder_pivot[0]).hypot(elbow_pivot[1] - shoulder_pivot[1]);
    let l2 = (wrist_pivot[0] - elbow_pivot[0]).hypot(wrist_pivot[1] - elbow_pivot[1]);
    let ik_chain = IkChainDef {
        id: ik_id.into(),
        name: ik_name.into(),
        is_char_left,
        shoulder_deformer_id: sh_id.into(),
        elbow_deformer_id: el_id.into(),
        rest_shoulder: shoulder_pivot,
        rest_elbow: elbow_pivot,
        rest_wrist: wrist_pivot,
        // 屏幕 Y 向下：角色左臂（画面右侧）抬手时肘关节朝外下方 (pole=-1.0)，角色右臂（画面左侧）朝外下方 (pole=+1.0)
        pole_sign: if is_char_left { -1.0 } else { 1.0 },
        soft_ratio: 0.92,
        target_x_param: ik_x_param.into(),
        target_y_param: ik_y_param.into(),
        weight_param: ik_w_param.into(),
        shoulder_param: sh_param.into(),
        elbow_param: el_param.into(),
        workspace_radius: ((l1 + l2) * 0.95).max(32.0),
    };

    (shoulder_cap, shoulder, elbow, wrist, cuff, ik_chain)
}

/// 裙摆物理 Warp Deformer（顶部腰线钉死不动、下摆随 `ParamSkirtSway` 对称弧长飘摆 + `ParamSkirtSwayY` 垂直轻弹）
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

    // SoulRig v4 Bug2 修复：水平摆动放线性 delta，向上弧长收起放对称二次项 quad_delta (w²)，
    // 保证向左摆 (w < 0) 与向右摆 (w > 0) 裙摆均严格沿圆弧向上收起！
    let sway_px = 34.0 * amp;
    let mut sway_delta = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut sway_quad = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut bounce_y_delta = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 1..rows {
        let t = r as f32 / (rows - 1) as f32;
        let curve = t.powf(1.65);
        let dx_base = sway_px * curve;
        let dy_arc = -0.36 * (dx_base * dx_base) / len_h;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32 - 0.5;
            let persp_y = -u * 7.5 * curve;
            sway_delta[r * cols + c] = [dx_base * (1.0 + 0.14 * u.abs()), persp_y];
            sway_quad[r * cols + c] = [0.0, dy_arc];
            // Y 轴弹跳：轻跳时裙摆下缘柔和展开微浮
            bounce_y_delta[r * cols + c] = [u * 8.0 * curve, 9.0 * curve * amp];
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
            blend_bindings: vec![
                BlendBinding {
                    id: "skirt_physics_sway".into(),
                    param_id: PARAM_SKIRT_SWAY.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.35, 1.35),
                    delta: sway_delta,
                    quad_delta: Some(sway_quad),
                },
                BlendBinding {
                    id: "skirt_physics_bounce_y".into(),
                    param_id: PARAM_SKIRT_SWAY_Y.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.2, 1.2),
                    delta: bounce_y_delta,
                    quad_delta: None,
                },
            ],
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
    let x_axis = vec![-50.0, 0.0, 50.0];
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
                quad_delta: None,
            }],
        },
    }
}

fn build_head_container_deformer(rect: RectF, face_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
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

/// 护眼不塌脸广角 ±50° 伪 3D 转头（SoulRig v5：`SphericalArc` 抗弦塌陷 + 3D 代理壳弱透视叠加）：
fn build_face_nine_pose_deformer(rect: RectF, eyes_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 5;
    let rows = 5;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(InterpolationMode::SphericalArc, Some([rect.cx(), rect.cy()]));

    let cx = rect.cx();
    let cy = rect.cy();
    let rx = (rect.width() * 0.52).max(20.0);
    let ry = (rect.height() * 0.54).max(20.0);
    let eye_band_y = (eyes_rect.cy() - cy) / ry;

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        let wide_extra = ((deg_x.abs() - 30.0) / 20.0).clamp(0.0, 1.0);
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

/// 眼部视差根 Deformer（SoulRig v5：与 `ProxyHeadShell` 协同工作，2D 美学微调 + 3D 弱透视近远眼缩放比 ≥ 1.18！）
fn build_eyes_root_deformer(rect: RectF, face_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 5;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );

    let cx = face_rect.cx();
    let rx = (face_rect.width() * 0.52).max(20.0);
    // 主 3D 弱透视由 ProxyHeadShell 承载，此处保留 0.55x 温和 2D 美学微调，确保双眼跨度不塌陷且近远眼透视饱满
    let aesthetic_turn = turn * 0.55;
    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                let u = ((p[0] - cx) / rx).clamp(-1.0, 1.0);
                let z_eye = (1.0 - 0.32 * u * u).max(0.62).sqrt() * 1.12 + 0.08;
                *p = project_head_sphere(*p, face_rect, z_eye, ax, ay, aesthetic_turn, 0.14);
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

/// 鼻尖独立前景深度视差 Deformer（SoulRig v4：`z_depth = 1.42` 显著前凸于脸颊，转头时鼻梁立体突显）
fn build_nose_parallax_deformer(rect: RectF, face_rect: RectF, turn: f32) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                let t = r as f32 / (rows - 1) as f32;
                // 鼻根 z=1.18 -> 鼻尖 z=1.48，使转头时鼻尖相对脸颊中心呈现真实立体微突出
                let z = 1.18 + 0.30 * t;
                for c in 0..cols {
                    let p = &mut pts[r * cols + c];
                    *p = project_head_sphere(*p, face_rect, z, ax, ay, turn, 0.10);
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: "def_nose_parallax".into(),
        name: "NoseParallax".into(),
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

/// 单侧耳朵独立脑后深度视差 Deformer（SoulRig v4：`z_depth = -0.22`，转头时远侧耳隐入脑后、近侧耳外露）
fn build_ear_parallax_deformer(
    id: &str,
    name: &str,
    rect: RectF,
    face_rect: RectF,
    is_char_left: bool,
    turn: f32,
) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );
    let side_sign = if is_char_left { 1.0f32 } else { -1.0f32 };
    let ear_w = rect.width().max(10.0);

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        // 当 ax * side_sign > 0 时该侧耳为远侧耳（应向脸内收窄隐入）；< 0 时为近侧耳（舒展外露）
        let is_far = (ax * side_sign).clamp(-1.3, 1.3);
        let cx = rect.cx();
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                let mut q = project_head_sphere(*p, face_rect, -0.22, ax, ay, turn, 0.25);
                // 远侧耳水平轻微压薄、近侧耳微展宽
                let width_scale = (1.0 - 0.22 * is_far).clamp(0.65, 1.18);
                q[0] = cx + (q[0] - cx) * width_scale - is_far * ear_w * 0.08 * side_sign;
                *p = q;
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    DeformerNode {
        id: id.into(),
        name: name.into(),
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

/// 瞳孔保形 Deformer（SoulRig v4 激活：绕每只眼各自眼眶中心做局部角膜透视保形补偿，
/// 在大角度转头时抵消眼眶水平透视压扁、保持瞳孔饱满圆润，同时严格锁定单眼中心零脱框！）
fn build_iris_preserve_deformer(
    rect: RectF,
    iris_l_center: Option<Point2>,
    iris_r_center: Option<Point2>,
    turn: f32,
) -> DeformerNode {
    let cols = 5;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    );

    let mid_x = rect.cx();
    let cl = iris_l_center.unwrap_or([rect.x0 + rect.width() * 0.76, rect.cy()]);
    let cr = iris_r_center.unwrap_or([rect.x0 + rect.width() * 0.24, rect.cy()]);
    let single_eye_hw = (rect.width() * 0.16).max(12.0);
    let single_eye_hh = (rect.height() * 0.45).max(8.0);

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        let mag_x = ax.abs();
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                // 仅绕各自眼眶中心做局部保形缩放（不拉宽两眼间距，中心漂移严格控制在 < 0.4px 内！）
                let is_left_eye = p[0] >= mid_x;
                let eye_c = if is_left_eye { cl } else { cr };
                let dx_local = p[0] - eye_c[0];
                let dy_local = p[1] - eye_c[1];
                let nx = (dx_local / single_eye_hw).clamp(-1.2, 1.2);
                let ny = (dy_local / single_eye_hh).clamp(-1.2, 1.2);

                // 转头时远侧眼适度逆压缩保圆（+11%），近侧眼轻微稳定（+4%），中线列 (u=0) 归零平滑过渡
                let side_sign = if is_left_eye { 1.0 } else { -1.0 };
                let far_boost = if ax * side_sign > 0.0 { 0.11 } else { 0.045 };
                let mid_fade = ((p[0] - mid_x).abs() / (rect.width() * 0.18).max(8.0)).clamp(0.0, 1.0);
                let expand_x = dx_local * (far_boost * mag_x * turn) * mid_fade;
                // 俯仰时微弱纵向椭圆保形 + 角膜穹顶极微景深补偿（不超过 0.35px，绝不脱框）
                let expand_y = dy_local * (0.045 * ay.abs() * turn) * mid_fade;
                let corneal_dx = ax * 0.25 * turn * (1.0 - 0.5 * nx * nx).max(0.0) * mid_fade;
                let corneal_dy = -ay * 0.22 * turn * (1.0 - 0.5 * ny * ny).max(0.0) * mid_fade;

                p[0] += expand_x + corneal_dx;
                p[1] += expand_y + corneal_dy;
            }
            grid.insert(vec![ix, iy], pts);
        }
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

/// 果冻眼高光独立物理弹跳 Deformer（Depth 9，挂于 `def_eye_gaze` 下，响应 `ParamEyeHighlightX/Y`）
fn build_eye_highlight_jelly_deformer(rect: RectF) -> DeformerNode {
    let cols = 2;
    let rows = 2;
    let rest = make_rect_grid(rect, cols, rows);
    let single_eye_w = (rect.width() * 0.30).max(20.0);
    let amp_x = (single_eye_w * 0.075).clamp(2.2, 6.2);
    let amp_y = (rect.height() * 0.090).clamp(2.0, 5.5);

    DeformerNode {
        id: "def_eye_highlight_jelly".into(),
        name: "EyeHighlightJelly".into(),
        parent_id: Some("def_eye_gaze".into()),
        depth: 9,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: KeyGrid::empty(),
            blend_bindings: vec![
                BlendBinding {
                    id: "eye_highlight_jelly_x".into(),
                    param_id: PARAM_EYE_HIGHLIGHT_X.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.3, 1.3),
                    delta: vec![[amp_x, 0.0]; cols * rows],
                    quad_delta: None,
                },
                BlendBinding {
                    id: "eye_highlight_jelly_y".into(),
                    param_id: PARAM_EYE_HIGHLIGHT_Y.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.3, 1.3),
                    delta: vec![[0.0, -amp_y]; cols * rows],
                    quad_delta: None,
                },
            ],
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
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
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
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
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

    // SoulRig v4：对称弧长弯曲（线性 dx 放 delta，向上弧长补偿 dy_arc 放 quad_delta）+ Y 弹跳
    let sway_px = 16.0 * hair_amp;
    let len_h = rect.height().max(40.0);
    let mut delta_pos = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad_pos = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut delta_y = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let dx = sway_px * t.powf(1.65);
        let dy_arc = -0.45 * (dx * dx) / len_h;
        let bounce_y = 6.5 * hair_amp * t.powf(1.4);
        for c in 0..cols {
            delta_pos[r * cols + c] = [dx, 0.0];
            quad_pos[r * cols + c] = [0.0, dy_arc];
            delta_y[r * cols + c] = [0.0, bounce_y];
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
            blend_bindings: vec![
                BlendBinding {
                    id: "hair_front_sway".into(),
                    param_id: PARAM_HAIR_FRONT.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.35, 1.35),
                    delta: delta_pos,
                    quad_delta: Some(quad_pos),
                },
                BlendBinding {
                    id: "hair_front_bounce_y".into(),
                    param_id: PARAM_HAIR_FRONT_Y.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.2, 1.2),
                    delta: delta_y,
                    quad_delta: None,
                },
            ],
        },
    }
}

/// 侧发 Deformer（SoulRig v4：太阳穴发根与前发严格共享 3D 球面锁死零断层 + 对称圆弧摆动 + 发梢 S-curve 二阶甩尾）
fn build_hair_side_deformer(rect: RectF, face_rect: RectF, turn: f32, hair_amp: f32) -> DeformerNode {
    let cols = 5;
    let rows = 5;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                let t = r as f32 / (rows - 1) as f32;
                let z = 1.04 * (1.0 - t) + 0.44 * t;
                for c in 0..cols {
                    let p = &mut pts[r * cols + c];
                    *p = project_head_sphere(*p, face_rect, z, ax, ay, turn, 0.32);
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    // L/R 独立区域权重 + 对称二次项 quad_delta + 发梢 S-curve 甩尾
    let sway_px = 26.0 * hair_amp;
    let tip_px = 14.0 * hair_amp;
    let len_h = rect.height().max(60.0);
    let mut delta_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut delta_r = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad_r = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_l_q = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_r = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_r_q = vec![[0.0f32, 0.0f32]; cols * rows];

    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let dx_base = sway_px * t.powf(1.7);
        let dy_arc = -0.45 * (dx_base * dx_base) / len_h;
        let dx_tip = tip_px * t.powf(2.6);
        let dy_tip_arc = -0.35 * (dx_tip * dx_tip) / len_h;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32;
            let wl = ((u - 0.35) / 0.30).clamp(0.0, 1.0);
            let wr = ((0.65 - u) / 0.30).clamp(0.0, 1.0);
            let idx = r * cols + c;
            delta_l[idx] = [dx_base * wl, 0.0];
            quad_l[idx] = [0.0, dy_arc * wl];
            delta_r[idx] = [dx_base * wr, 0.0];
            quad_r[idx] = [0.0, dy_arc * wr];
            tip_l[idx] = [dx_tip * wl, 0.0];
            tip_l_q[idx] = [0.0, dy_tip_arc * wl];
            tip_r[idx] = [dx_tip * wr, 0.0];
            tip_r_q[idx] = [0.0, dy_tip_arc * wr];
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
                    quad_delta: Some(quad_l),
                },
                BlendBinding {
                    id: "hair_side_l_tip".into(),
                    param_id: PARAM_HAIR_SIDE_L_TIP.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.35, 1.35),
                    delta: tip_l,
                    quad_delta: Some(tip_l_q),
                },
                BlendBinding {
                    id: "hair_side_r_sway".into(),
                    param_id: PARAM_HAIR_SIDE_R.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.35, 1.35),
                    delta: delta_r,
                    quad_delta: Some(quad_r),
                },
                BlendBinding {
                    id: "hair_side_r_tip".into(),
                    param_id: PARAM_HAIR_SIDE_R_TIP.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.35, 1.35),
                    delta: tip_r,
                    quad_delta: Some(tip_r_q),
                },
            ],
        },
    }
}

/// 后发 Deformer（SoulRig v4：顶部发冠贴合 + 对称圆弧摆动 + L/C/R 三区独立 S-curve 发梢甩尾）
fn build_hair_back_deformer(rect: RectF, face_rect: RectF, turn: f32, hair_amp: f32) -> DeformerNode {
    let cols = 5;
    let rows = 5;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );
    let back_shift_x = -face_rect.width() * 0.095 * turn;
    let back_shift_y = -face_rect.height() * 0.055 * turn;

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        let wide_extra = ((deg_x.abs() - 30.0) / 20.0).clamp(0.0, 1.0);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                let t = r as f32 / (rows - 1) as f32;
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

    // L / C / R 三区平滑分区权重 + 对称二次项弧长收起 + 发梢二阶 S-curve 甩尾
    let sway_px = 38.0 * hair_amp;
    let tip_px = 18.0 * hair_amp;
    let len_h = rect.height().max(80.0);
    let mut delta_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut delta_c = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad_c = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut delta_r = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad_r = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_l = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_l_q = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_c = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_c_q = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_r = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut tip_r_q = vec![[0.0f32, 0.0f32]; cols * rows];

    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let dx_base = sway_px * t.powf(1.75);
        let dy_arc = -0.42 * (dx_base * dx_base) / len_h;
        let dx_tip = tip_px * t.powf(2.55);
        let dy_tip_arc = -0.34 * (dx_tip * dx_tip) / len_h;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32;
            let wr = (1.0 - u * 2.0).clamp(0.0, 1.0);
            let wl = ((u - 0.5) * 2.0).clamp(0.0, 1.0);
            let wc = (1.0 - (u - 0.5).abs() * 2.0).clamp(0.0, 1.0);
            let idx = r * cols + c;
            delta_l[idx] = [dx_base * wl, 0.0];
            quad_l[idx] = [0.0, dy_arc * wl];
            delta_c[idx] = [dx_base * wc, 0.0];
            quad_c[idx] = [0.0, dy_arc * wc];
            delta_r[idx] = [dx_base * wr, 0.0];
            quad_r[idx] = [0.0, dy_arc * wr];
            tip_l[idx] = [dx_tip * wl, 0.0];
            tip_l_q[idx] = [0.0, dy_tip_arc * wl];
            tip_c[idx] = [dx_tip * wc, 0.0];
            tip_c_q[idx] = [0.0, dy_tip_arc * wc];
            tip_r[idx] = [dx_tip * wr, 0.0];
            tip_r_q[idx] = [0.0, dy_tip_arc * wr];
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
                    quad_delta: Some(quad_l),
                },
                BlendBinding {
                    id: "hair_back_l_tip".into(),
                    param_id: PARAM_HAIR_BACK_L_TIP.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: tip_l,
                    quad_delta: Some(tip_l_q),
                },
                BlendBinding {
                    id: "hair_back_c_sway".into(),
                    param_id: PARAM_HAIR_BACK_C.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: delta_c,
                    quad_delta: Some(quad_c),
                },
                BlendBinding {
                    id: "hair_back_c_tip".into(),
                    param_id: PARAM_HAIR_BACK_C_TIP.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: tip_c,
                    quad_delta: Some(tip_c_q),
                },
                BlendBinding {
                    id: "hair_back_r_sway".into(),
                    param_id: PARAM_HAIR_BACK_R.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: delta_r,
                    quad_delta: Some(quad_r),
                },
                BlendBinding {
                    id: "hair_back_r_tip".into(),
                    param_id: PARAM_HAIR_BACK_R_TIP.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta: tip_r,
                    quad_delta: Some(tip_r_q),
                },
            ],
        },
    }
}

/// 发饰 Deformer（SoulRig v4：与前发/侧发共享统一 3D 球面位置贴死发丝 + 双翼对称弹性轻颤）
fn build_accessory_deformer(rect: RectF, face_rect: RectF, turn: f32, acc_amp: f32) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                *p = project_head_sphere(*p, face_rect, 0.86, ax, ay, turn, 0.22);
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    let cx = rect.cx();
    let cy = rect.cy();
    let mut delta = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad = vec![[0.0f32, 0.0f32]; cols * rows];
    for (i, p) in rest.iter().enumerate() {
        let u = (p[0] - cx) / (rect.width() * 0.5);
        let v = (p[1] - cy) / (rect.height() * 0.5);
        let wing = u.abs();
        delta[i] = [
            (4.5 * wing + 2.8 * (1.0 - v) * 0.5) * acc_amp,
            (-1.8 * u) * acc_amp,
        ];
        quad[i] = [0.0, -3.2 * wing * acc_amp];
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
                quad_delta: Some(quad),
            }],
        },
    }
}

/// SoulRig v6：单侧独立头锚定丸子头/发饰 Deformer（独立 L/R 锚点贴紧脑侧，绝不合并为跨头蝶翼）。
fn build_side_accessory_deformer(
    id: &str,
    name: &str,
    rect: RectF,
    face_rect: RectF,
    is_char_left: bool,
    turn: f32,
    acc_amp: f32,
) -> DeformerNode {
    let cols = 3;
    let rows = 3;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                *p = project_head_sphere(*p, face_rect, 0.76, ax, ay, turn, 0.18);
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    // 内侧（贴近头部一侧）钉紧不动，外缘柔和弹性微颤
    let side_sign = if is_char_left { 1.0 } else { -1.0 };
    let mut delta = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 0..rows {
        let tv = r as f32 / (rows - 1) as f32;
        for c in 0..cols {
            let u_raw = c as f32 / (cols - 1) as f32;
            let outer_t = if is_char_left { u_raw } else { 1.0 - u_raw };
            let flex = outer_t * outer_t * (0.45 + 0.55 * tv);
            delta[r * cols + c] = [4.2 * flex * acc_amp, -2.0 * side_sign * flex * acc_amp];
            quad[r * cols + c] = [0.0, -2.2 * flex * acc_amp];
        }
    }

    DeformerNode {
        id: id.into(),
        name: name.into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![BlendBinding {
                id: format!("{id}_bounce"),
                param_id: PARAM_ACCESSORY_SWAY.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.1, 1.1),
                delta,
                quad_delta: Some(quad),
            }],
        },
    }
}

/// 银吊链/流苏独立物理 Deformer（顶部挂点锁死，下垂链节随 `ParamAccessoryChain` 对称弧长摇摆）
fn build_accessory_chain_deformer(
    rect: RectF,
    face_rect: RectF,
    turn: f32,
    acc_amp: f32,
) -> DeformerNode {
    let cols = 3;
    let rows = 5;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for p in &mut pts {
                *p = project_head_sphere(*p, face_rect, 1.14, ax, ay, turn, 0.22);
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    let len_h = rect.height().max(32.0);
    let sway_px = 22.0 * acc_amp;
    let mut delta = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 1..rows {
        let t = r as f32 / (rows - 1) as f32;
        let dx = sway_px * t.powf(1.8);
        let dy_arc = -0.46 * (dx * dx) / len_h;
        for c in 0..cols {
            delta[r * cols + c] = [dx, 0.0];
            quad[r * cols + c] = [0.0, dy_arc];
        }
    }

    DeformerNode {
        id: "def_accessory_chain".into(),
        name: "AccessoryChain".into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![BlendBinding {
                id: "accessory_chain_sway".into(),
                param_id: PARAM_ACCESSORY_CHAIN.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.4, 1.4),
                delta,
                quad_delta: Some(quad),
            }],
        },
    }
}

/// SoulRig v5：单侧猫耳立体视差 + 灵动压耳/弹性颤动 Deformer（底部耳根贴紧头顶，耳尖弧形摆动）。
fn build_cat_ear_deformer(
    id: &str,
    name: &str,
    rect: RectF,
    face_rect: RectF,
    is_char_left: bool,
    turn: f32,
    acc_amp: f32,
) -> DeformerNode {
    let cols = 3;
    let rows = 4;
    let rest = make_rect_grid(rect, cols, rows);
    let x_axis = vec![-50.0, -25.0, 0.0, 25.0, 50.0];
    let y_axis = vec![-30.0, 0.0, 30.0];
    let mut grid = KeyGrid::new(
        vec![PARAM_ANGLE_X.into(), PARAM_ANGLE_Y.into()],
        vec![x_axis.clone(), y_axis],
    )
    .with_interpolation(
        InterpolationMode::SphericalArc,
        Some([face_rect.cx(), face_rect.cy()]),
    );
    let side_sign = if is_char_left { 1.0f32 } else { -1.0f32 };

    for (ix, &deg_x) in x_axis.iter().enumerate() {
        let ax = wide_angle_x_factor(deg_x);
        for (iy, &ay) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = rest.clone();
            for r in 0..rows {
                // r = 0 为耳尖，r = rows - 1 为耳根
                let tip_w = (1.0 - r as f32 / (rows - 1) as f32).powf(1.3);
                let z = 0.20 + 0.18 * tip_w;
                for c in 0..cols {
                    let p = &mut pts[r * cols + c];
                    *p = project_head_sphere(*p, face_rect, z, ax, ay, turn, 0.24);
                }
            }
            grid.insert(vec![ix, iy], pts);
        }
    }

    // 物理弹性摆动 + 压耳弧线（耳根 r == rows-1 钉死不动）
    let sway_px = 18.0 * acc_amp;
    let len_h = rect.height().max(28.0);
    let mut delta = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 0..rows {
        let tip_w = (1.0 - r as f32 / (rows - 1) as f32).powf(1.5);
        let dx = sway_px * tip_w;
        let dy_press = 0.35 * (dx * dx) / len_h + 4.0 * tip_w * acc_amp;
        for c in 0..cols {
            let idx = r * cols + c;
            delta[idx] = [dx * side_sign, 5.5 * tip_w * acc_amp];
            quad[idx] = [0.0, dy_press];
        }
    }

    let param_id = if is_char_left {
        PARAM_CAT_EAR_L
    } else {
        PARAM_CAT_EAR_R
    };
    DeformerNode {
        id: id.into(),
        name: name.into(),
        parent_id: Some("def_head_container".into()),
        depth: 6,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: grid,
            blend_bindings: vec![BlendBinding {
                id: format!("{id}_twitch"),
                param_id: param_id.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.35, 1.35),
                delta,
                quad_delta: Some(quad),
            }],
        },
    }
}

/// SoulRig v5：蓬松大尾巴三段级联 Deformer（`def_tail_root -> def_tail_mid -> def_tail_tip`）。
fn build_tail_chain_deformers(
    root_rect: RectF,
    mid_rect: RectF,
    tip_rect: RectF,
    amp: f32,
) -> (DeformerNode, DeformerNode, DeformerNode) {
    let make_seg = |id: &str,
                    name: &str,
                    parent: &str,
                    depth: usize,
                    rect: RectF,
                    param: &str,
                    sway_px: f32|
     -> DeformerNode {
        let cols = 3;
        let rows = 4;
        let rest = make_rect_grid(rect.expand(12.0, 12.0), cols, rows);
        let len_h = rect.height().max(36.0);
        let mut delta = vec![[0.0f32, 0.0f32]; cols * rows];
        let mut quad = vec![[0.0f32, 0.0f32]; cols * rows];
        for r in 0..rows {
            let t = r as f32 / (rows - 1) as f32;
            let curve = t.powf(1.45);
            let dx = sway_px * curve;
            let dy_arc = -0.38 * (dx * dx) / len_h;
            for c in 0..cols {
                delta[r * cols + c] = [dx, 0.0];
                quad[r * cols + c] = [0.0, dy_arc];
            }
        }
        DeformerNode {
            id: id.into(),
            name: name.into(),
            parent_id: Some(parent.into()),
            depth,
            enabled: true,
            kind: DeformerKind::Warp {
                cols,
                rows,
                rest_points: rest,
                key_grid: KeyGrid::empty(),
                blend_bindings: vec![BlendBinding {
                    id: format!("{id}_sway"),
                    param_id: param.into(),
                    ref_value: 0.0,
                    peak_value: 1.0,
                    limit: BlendLimit::new(-1.4, 1.4),
                    delta,
                    quad_delta: Some(quad),
                }],
            },
        }
    };

    let d_root = make_seg(
        "def_tail_root",
        "TailRoot",
        "def_body_breath",
        4,
        root_rect,
        PARAM_TAIL_SWAY_1,
        24.0 * amp,
    );
    let d_mid = make_seg(
        "def_tail_mid",
        "TailMid",
        "def_tail_root",
        5,
        mid_rect,
        PARAM_TAIL_SWAY_2,
        34.0 * amp,
    );
    let d_tip = make_seg(
        "def_tail_tip",
        "TailTip",
        "def_tail_mid",
        6,
        tip_rect,
        PARAM_TAIL_SWAY_3,
        42.0 * amp,
    );
    (d_root, d_mid, d_tip)
}

/// SoulRig v5：多层荷叶边裙摆错相二级 Warp Deformer（腰线钉死，下摆波浪飘摆 + 对称弧长收起）。
#[allow(clippy::too_many_arguments)]
fn build_skirt_ruffle_deformer(
    id: &str,
    name: &str,
    parent_id: &str,
    depth: usize,
    rect: RectF,
    param_id: &str,
    sway_px: f32,
    wave_gain: f32,
) -> DeformerNode {
    let cols = 5;
    let rows = 4;
    let rest = make_rect_grid(rect, cols, rows);
    let len_h = rect.height().max(32.0);
    let mut delta = vec![[0.0f32, 0.0f32]; cols * rows];
    let mut quad = vec![[0.0f32, 0.0f32]; cols * rows];
    for r in 1..rows {
        let t = r as f32 / (rows - 1) as f32;
        let curve = t.powf(1.65);
        let dx_base = sway_px * curve;
        let dy_arc = -0.36 * (dx_base * dx_base) / len_h;
        for c in 0..cols {
            let u = c as f32 / (cols - 1) as f32 - 0.5;
            let flutter_y = -(u * std::f32::consts::PI).sin() * 2.6 * wave_gain * curve;
            delta[r * cols + c] = [dx_base * (1.0 + 0.10 * u.abs()), flutter_y];
            quad[r * cols + c] = [0.0, dy_arc];
        }
    }
    DeformerNode {
        id: id.into(),
        name: name.into(),
        parent_id: Some(parent_id.into()),
        depth,
        enabled: true,
        kind: DeformerKind::Warp {
            cols,
            rows,
            rest_points: rest,
            key_grid: KeyGrid::empty(),
            blend_bindings: vec![BlendBinding {
                id: format!("{id}_sway"),
                param_id: param_id.into(),
                ref_value: 0.0,
                peak_value: 1.0,
                limit: BlendLimit::new(-1.35, 1.35),
                delta,
                quad_delta: Some(quad),
            }],
        },
    }
}

// ============================================================================
// 网格级形变绑定：饱满微拱闭眼（2.4px 残厚）、弯月笑眼、瞳孔缩放、眉角、腮红、张嘴微笑与嘟嘴
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn apply_mesh_level_bindings(
    mesh: &mut ArtMesh,
    face_rect: RectF,
    eyes_rect: RectF,
    mouth_rect: RectF,
    iris_l_center: Option<Point2>,
    iris_r_center: Option<Point2>,
    hide_mouth_interior_when_closed: bool,
    dual_mouth_mode: bool,
    has_eyelid_skin_l: bool,
    has_eyelid_skin_r: bool,
    has_mouth_skin: bool,
) {
    let face_cx = face_rect.cx();
    match mesh.semantic {
        SemanticPart::Face => {
            bind_face_cheek_puff(mesh, face_rect);
        }
        SemanticPart::EyeWhiteLeft | SemanticPart::EyeLashLeft => {
            if mesh.semantic.is_eye_white() && has_eyelid_skin_l {
                bind_single_eye_soft_occlusion_white(mesh, PARAM_EYE_L_OPEN);
            } else if !mesh.semantic.is_eye_white() && has_eyelid_skin_l {
                bind_single_eye_lash_occlusion_close(mesh, PARAM_EYE_L_OPEN, eyes_rect.height());
            } else {
                bind_single_eye_parabolic_close(mesh, PARAM_EYE_L_OPEN, mesh.semantic.is_eye_white());
            }
            bind_single_eye_smile_crescent(mesh, PARAM_EYE_L_SMILE);
        }
        SemanticPart::EyeWhiteRight | SemanticPart::EyeLashRight => {
            if mesh.semantic.is_eye_white() && has_eyelid_skin_r {
                bind_single_eye_soft_occlusion_white(mesh, PARAM_EYE_R_OPEN);
            } else if !mesh.semantic.is_eye_white() && has_eyelid_skin_r {
                bind_single_eye_lash_occlusion_close(mesh, PARAM_EYE_R_OPEN, eyes_rect.height());
            } else {
                bind_single_eye_parabolic_close(mesh, PARAM_EYE_R_OPEN, mesh.semantic.is_eye_white());
            }
            bind_single_eye_smile_crescent(mesh, PARAM_EYE_R_SMILE);
        }
        SemanticPart::EyeWhite | SemanticPart::EyeLash => {
            bind_bilateral_eye_parabolic_close(mesh, face_cx, mesh.semantic.is_eye_white());
            bind_bilateral_eye_smile_crescent(mesh, face_cx);
        }
        SemanticPart::EyelidSkinUpperLeft | SemanticPart::EyelidCreaseLeft => {
            bind_eyelid_upper_occlusion(mesh, PARAM_EYE_L_OPEN, eyes_rect.height());
        }
        SemanticPart::EyelidSkinUpperRight | SemanticPart::EyelidCreaseRight => {
            bind_eyelid_upper_occlusion(mesh, PARAM_EYE_R_OPEN, eyes_rect.height());
        }
        SemanticPart::EyelidSkinUpper | SemanticPart::EyelidCrease => {
            bind_bilateral_eyelid_upper_occlusion(mesh, face_cx, eyes_rect.height());
        }
        SemanticPart::EyelidSkinLowerLeft | SemanticPart::EyeLashLowerLeft => {
            bind_eyelid_lower_occlusion(mesh, PARAM_EYE_L_OPEN, PARAM_EYE_L_SMILE, eyes_rect.height());
        }
        SemanticPart::EyelidSkinLowerRight | SemanticPart::EyeLashLowerRight => {
            bind_eyelid_lower_occlusion(mesh, PARAM_EYE_R_OPEN, PARAM_EYE_R_SMILE, eyes_rect.height());
        }
        SemanticPart::EyelidSkinLower | SemanticPart::EyeLashLower => {
            bind_bilateral_eyelid_lower_occlusion(mesh, face_cx, eyes_rect.height());
        }
        SemanticPart::EyeIrisLeft | SemanticPart::EyePupilLeft | SemanticPart::EyeHighlightLeft => {
            bind_single_pupil_scale(mesh, iris_l_center);
        }
        SemanticPart::EyeIrisRight | SemanticPart::EyePupilRight | SemanticPart::EyeHighlightRight => {
            bind_single_pupil_scale(mesh, iris_r_center);
        }
        SemanticPart::EyeIris | SemanticPart::EyePupil | SemanticPart::EyeHighlight => {
            bind_bilateral_pupil_scale(mesh, face_cx, iris_l_center, iris_r_center);
        }
        SemanticPart::MouthInterior => {
            let fade_low_open = !has_mouth_skin || hide_mouth_interior_when_closed || dual_mouth_mode;
            bind_mouth_open_and_smile(
                mesh,
                mouth_rect,
                fade_low_open,
                hide_mouth_interior_when_closed,
                dual_mouth_mode || has_mouth_skin,
            );
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::MouthUpperSkin => {
            bind_mouth_skin_occlusion(mesh, mouth_rect, true);
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::MouthLowerSkin => {
            bind_mouth_skin_occlusion(mesh, mouth_rect, false);
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::MouthLip => {
            if dual_mouth_mode || has_mouth_skin {
                bind_closed_smile_lip_crossfade(mesh, mouth_rect);
            } else {
                bind_mouth_open_and_smile(mesh, mouth_rect, false, false, false);
            }
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::Teeth | SemanticPart::TeethUpper => {
            bind_mouth_inner_part(mesh, mouth_rect, -2.5);
            bind_mouth_pucker(mesh, mouth_rect);
        }
        SemanticPart::TeethLower => {
            bind_mouth_inner_part(mesh, mouth_rect, 3.2);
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
        SemanticPart::HandGestureSlot { side, slot_index } => {
            bind_hand_gesture_slot_crossfade(mesh, side, slot_index);
        }
        _ => {}
    }
}

/// 动态层级切换 (`draw_order_grid`)：
/// - `EarLeft` / `EarRight` 随 `ParamAngleX` 在转头时前后穿插切换；
/// - 前臂/袖口/腕部/手掌/手势槽在手臂抬举或大幅屈肘时整体越过胸口衣领与垂落侧发，并严格保持同侧相对前后顺序。
fn apply_dynamic_draw_order(mesh: &mut ArtMesh, base_order: i32, max_base_draw_order: i32) {
    let lifted_arm_z = |sem: SemanticPart, side_bias: i32| -> i32 {
        let local_rel = match sem {
            SemanticPart::ArmForearmLeft | SemanticPart::ArmForearmRight => 10,
            SemanticPart::ArmWristLeft | SemanticPart::ArmWristRight => 20,
            SemanticPart::HandLeft
            | SemanticPart::HandRight
            | SemanticPart::HandGestureSlot { .. } => 30,
            SemanticPart::SleeveCuffLeft | SemanticPart::SleeveCuffRight => 40,
            _ => 0,
        };
        (max_base_draw_order + 20 + side_bias + local_rel).max(base_order + 80)
    };
    match mesh.semantic {
        SemanticPart::EarLeft
        | SemanticPart::CatEarLeft
        | SemanticPart::CatEarBackLeft
        | SemanticPart::CatEarTuftLeft => {
            let mut g = KeyGrid::new(vec![PARAM_ANGLE_X.into()], vec![vec![-50.0, 0.0, 50.0]]);
            g.insert(vec![0], (base_order + 18) as f32); // 右转头，角色左耳(画面右)露出到前景
            g.insert(vec![1], base_order as f32);
            g.insert(vec![2], (base_order - 28).max(1) as f32); // 左转头，角色左耳退到脑后
            mesh.draw_order_grid = Some(g);
            mesh.draw_order_hysteresis = 1.5;
        }
        SemanticPart::EarRight
        | SemanticPart::CatEarRight
        | SemanticPart::CatEarBackRight
        | SemanticPart::CatEarTuftRight => {
            let mut g = KeyGrid::new(vec![PARAM_ANGLE_X.into()], vec![vec![-50.0, 0.0, 50.0]]);
            g.insert(vec![0], (base_order - 28).max(1) as f32); // 右转头，角色右耳退到脑后
            g.insert(vec![1], base_order as f32);
            g.insert(vec![2], (base_order + 18) as f32); // 左转头，角色右耳(画面左)露出到前景
            mesh.draw_order_grid = Some(g);
            mesh.draw_order_hysteresis = 1.5;
        }
        SemanticPart::ArmForearmLeft
        | SemanticPart::SleeveCuffLeft
        | SemanticPart::ArmWristLeft
        | SemanticPart::HandLeft
        | SemanticPart::HandGestureSlot {
            side: BodySide::Left,
            ..
        } => {
            let sh_axis = vec![-30.0, 22.0, 42.0, 90.0];
            let el_axis = vec![-100.0, -58.0, -25.0, 25.0, 58.0, 100.0];
            let mut g = KeyGrid::new(
                vec![PARAM_ARM_L_SHOULDER.into(), PARAM_ARM_L_ELBOW.into()],
                vec![sh_axis.clone(), el_axis.clone()],
            );
            let target_z = lifted_arm_z(mesh.semantic, 0);
            for (ish, &sh) in sh_axis.iter().enumerate() {
                for (iel, &el) in el_axis.iter().enumerate() {
                    let z = if sh >= 40.0 || el.abs() >= 55.0 {
                        target_z
                    } else {
                        base_order
                    };
                    g.insert(vec![ish, iel], z as f32);
                }
            }
            mesh.draw_order_grid = Some(g);
            mesh.draw_order_hysteresis = 1.5;
        }
        SemanticPart::ArmForearmRight
        | SemanticPart::SleeveCuffRight
        | SemanticPart::ArmWristRight
        | SemanticPart::HandRight
        | SemanticPart::HandGestureSlot {
            side: BodySide::Right,
            ..
        } => {
            let sh_axis = vec![-30.0, 22.0, 42.0, 90.0];
            let el_axis = vec![-100.0, -58.0, -25.0, 25.0, 58.0, 100.0];
            let mut g = KeyGrid::new(
                vec![PARAM_ARM_R_SHOULDER.into(), PARAM_ARM_R_ELBOW.into()],
                vec![sh_axis.clone(), el_axis.clone()],
            );
            let target_z = lifted_arm_z(mesh.semantic, 50);
            for (ish, &sh) in sh_axis.iter().enumerate() {
                for (iel, &el) in el_axis.iter().enumerate() {
                    let z = if sh >= 40.0 || el.abs() >= 55.0 {
                        target_z
                    } else {
                        base_order
                    };
                    g.insert(vec![ish, iel], z as f32);
                }
            }
            mesh.draw_order_grid = Some(g);
            mesh.draw_order_hysteresis = 1.5;
        }
        _ => {}
    }
}

/// 脸颊鼓气绑定 (`ParamCheekPuff`)：仅在脸部中下两颊柔和向外圆润鼓胀
fn bind_face_cheek_puff(mesh: &mut ArtMesh, face_rect: RectF) {
    let cx = face_rect.cx();
    let cy = face_rect.y0 + face_rect.height() * 0.66;
    let hw = (face_rect.width() * 0.5).max(16.0);
    let hh = (face_rect.height() * 0.5).max(16.0);
    let puff_amp = (face_rect.width() * 0.048).clamp(5.0, 22.0);
    let delta: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|&p| {
            let nx = (p[0] - cx) / hw;
            let ny = (p[1] - cy) / (hh * 0.52);
            let cheek_band = (-ny * ny).exp();
            let side_w = ((nx.abs() - 0.18) / 0.55).clamp(0.0, 1.0);
            let w = cheek_band * side_w;
            [nx.signum() * puff_amp * w, puff_amp * 0.18 * w]
        })
        .collect();
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_cheek_puff", mesh.id),
        param_id: PARAM_CHEEK_PUFF.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta,
        quad_delta: None,
    });
}

/// 手势槽交叉淡化时允许「背后透出」的上限，取自 Cubism Pose 部件切换的做法（背景透出不超过 15%）。
const GESTURE_BACK_OPACITY_MAX: f32 = 0.15;

/// 相邻两槽交叉淡化时，距离本槽 `dist`（0..=1）处本槽的不透明度。
///
/// 先取 smoothstep，使两槽之和为 1；如果这样两槽重叠处透出的背景 `(1-a)(1-b)` 超过
/// [`GESTURE_BACK_OPACITY_MAX`]，就把两槽对称地抬高到正好等于上限。对 `dist` 和 `1 - dist`
/// 计算结果互补，所以相邻两槽在任何位置都满足同一个覆盖下限，过渡中点约 61%/61%（覆盖 85%）。
fn gesture_slot_opacity(dist: f32) -> f32 {
    if dist >= 1.0 {
        return 0.0;
    }
    let u = 1.0 - dist.max(0.0);
    let a = u * u * (3.0 - 2.0 * u);
    let back = (1.0 - a) * a; // 另一槽是 1 - a
    if back <= GESTURE_BACK_OPACITY_MAX {
        return a;
    }
    let k = (GESTURE_BACK_OPACITY_MAX / back).sqrt();
    1.0 - (1.0 - a) * k
}

/// 互斥手势槽 Cross-Fade + 1.04× 体积守恒挤压拉伸绑定。
/// 在槽位整数 `slot_index` 处 `opacity = 1.0` 且形变归零；
/// 在 `slot_index ± 1` 内与相邻槽交叉淡化（见 [`gesture_slot_opacity`]），中间任何位置都不会出现
/// 所有槽同时透明的空档，并在过渡中点叠加 `1.04x` 纵向拉伸 / `1/1.04` 横向挤压。
fn bind_hand_gesture_slot_crossfade(mesh: &mut ArtMesh, side: BodySide, slot_index: u8) {
    let param_id = match side {
        BodySide::Right => PARAM_HAND_R_GESTURE,
        BodySide::Left | BodySide::Center => PARAM_HAND_L_GESTURE,
    };
    let s = (slot_index as f32).clamp(0.0, 5.0);
    // 构建严格单调轴（保证所有关键点严格递增且无重复）。
    // 每 0.125 一个关键点：不透明度在关键点之间线性插值，点越密，覆盖下限保持得越好。
    let mut raw_axis = vec![0.0f32, 5.0];
    for step in -8i32..=8 {
        let v = (s + step as f32 * 0.125).clamp(0.0, 5.0);
        raw_axis.push(v);
    }
    raw_axis.sort_by(|a, b| a.total_cmp(b));
    let mut axis: Vec<f32> = Vec::with_capacity(raw_axis.len());
    for v in raw_axis {
        if axis.last().is_none_or(|&prev| (v - prev).abs() > 1e-4) {
            axis.push(v);
        }
    }

    let mut op_grid = KeyGrid::new(vec![param_id.into()], vec![axis.clone()]);
    let mut pos_grid = KeyGrid::new(vec![param_id.into()], vec![axis.clone()]);

    let center = centroid_of_subset(&mesh.positions, |_| true).unwrap_or([0.0, 0.0]);
    for (idx, &val) in axis.iter().enumerate() {
        let dist = (val - s).abs();
        op_grid.insert(vec![idx], gesture_slot_opacity(dist));

        // 过渡中点 (dist ≈ 0.5) 触发 1.04x 体积守恒挤压拉伸
        let bell = if dist < 1.0 {
            (dist * std::f32::consts::PI).sin()
        } else {
            0.0
        };
        let sy = 1.0 + 0.04 * bell;
        let sx = 1.0 / sy;
        let pts: Vec<Point2> = mesh
            .positions
            .iter()
            .map(|&p| [center[0] + (p[0] - center[0]) * sx, center[1] + (p[1] - center[1]) * sy])
            .collect();
        pos_grid.insert(vec![idx], pts);
    }

    mesh.opacity_grid = Some(op_grid);
    mesh.key_grid = pos_grid;
}

/// 商业物理遮挡法：存在 `EyelidSkinUpper*` 时，眼白仅温和收窄并主要依靠上眼睑皮肤物理覆盖。
fn bind_single_eye_soft_occlusion_white(mesh: &mut ArtMesh, param_id: &str) {
    let open_pos = mesh.positions.clone();
    let closed_full = compute_eye_closed_positions(&open_pos, |_| true);
    let soft_closed: Vec<Point2> = open_pos
        .iter()
        .zip(closed_full.iter())
        .map(|(o, c)| [o[0] + (c[0] - o[0]) * 0.55, o[1] + (c[1] - o[1]) * 0.55])
        .collect();
    let mut grid = KeyGrid::new(vec![param_id.to_string()], vec![vec![0.0, 1.0]]);
    grid.insert(vec![0], soft_closed);
    grid.insert(vec![1], open_pos);
    mesh.key_grid = grid;

    let mut op = KeyGrid::new(vec![param_id.to_string()], vec![vec![0.0, 0.06, 1.0]]);
    op.insert(vec![0], 0.0);
    op.insert(vec![1], 1.0);
    op.insert(vec![2], 1.0);
    mesh.opacity_grid = Some(op);
}

/// 商业物理遮挡法：存在 `EyelidSkinUpper*` 时，独立上睫毛在闭眼 (`open: 1 -> 0`) 随上眼睑下移至眼中部
/// （彻底脱离前刘海遮挡），并保留饱满清晰的弧线厚度，叠加笑眼时呈现甜美弯月弧线！
fn bind_single_eye_lash_occlusion_close(mesh: &mut ArtMesh, param_id: &str, eye_h: f32) {
    let open_pos = mesh.positions.clone();
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &p in &open_pos {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let closed_pos = if min_x.is_finite() && max_y - min_y >= 1.5 {
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        let half_w = ((max_x - min_x) * 0.5).max(4.0);
        let drop = (eye_h * 0.34).clamp(8.0, 26.0);
        let arch_amp = (eye_h * 0.08).clamp(2.0, 6.0);
        open_pos
            .iter()
            .map(|&p| {
                let nx = ((p[0] - cx) / half_w).clamp(-1.0, 1.0);
                // 保持 74% 饱满睫毛厚度不断线，两端柔顺收口、中间微拱
                let target_cy = cy + drop - arch_amp * (1.0 - nx * nx);
                let dy_rel = (p[1] - cy) * 0.74;
                [p[0], target_cy + dy_rel]
            })
            .collect()
    } else {
        open_pos.clone()
    };

    let mut grid = KeyGrid::new(vec![param_id.to_string()], vec![vec![0.0, 1.0]]);
    grid.insert(vec![0], closed_pos);
    grid.insert(vec![1], open_pos);
    mesh.key_grid = grid;
}

/// 上眼睑肉色遮罩 / 双眼皮褶皱：闭眼 (`open: 1 -> 0`) 时向下滑移物理盖住眼白。
fn bind_eyelid_upper_occlusion(mesh: &mut ArtMesh, param_id: &str, eye_h: f32) {
    let drop = (eye_h * 0.50).clamp(10.0, 42.0);
    let delta: Vec<Point2> = vec![[0.0, drop]; mesh.positions.len()];
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_eyelid_upper_close", mesh.id),
        param_id: param_id.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta,
        quad_delta: None,
    });
}

fn bind_bilateral_eyelid_upper_occlusion(mesh: &mut ArtMesh, face_cx: f32, eye_h: f32) {
    let drop = (eye_h * 0.50).clamp(10.0, 42.0);
    let delta_l: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|p| if p[0] >= face_cx { [0.0, drop] } else { [0.0, 0.0] })
        .collect();
    let delta_r: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|p| if p[0] < face_cx { [0.0, drop] } else { [0.0, 0.0] })
        .collect();
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_eyelid_upper_close_l", mesh.id),
        param_id: PARAM_EYE_L_OPEN.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_l,
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_eyelid_upper_close_r", mesh.id),
        param_id: PARAM_EYE_R_OPEN.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_r,
        quad_delta: None,
    });
}

/// 下眼睑肉色遮罩 / 下睫毛：闭眼或笑眼时向上轻托卧蚕，且独立下睫毛在完全闭眼时平滑淡出杜绝底缘灰影。
fn bind_eyelid_lower_occlusion(mesh: &mut ArtMesh, open_param: &str, smile_param: &str, eye_h: f32) {
    let lift_close = -(eye_h * 0.24).clamp(4.0, 18.0);
    let lift_smile = -(eye_h * 0.28).clamp(5.0, 20.0);
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_eyelid_lower_close", mesh.id),
        param_id: open_param.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: vec![[0.0, lift_close]; mesh.positions.len()],
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_eyelid_lower_smile", mesh.id),
        param_id: smile_param.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: vec![[0.0, lift_smile]; mesh.positions.len()],
        quad_delta: None,
    });
    if matches!(
        mesh.semantic,
        SemanticPart::EyeLashLower | SemanticPart::EyeLashLowerLeft | SemanticPart::EyeLashLowerRight
    ) {
        let mut op = KeyGrid::new(vec![open_param.into()], vec![vec![0.0, 0.25, 1.0]]);
        op.insert(vec![0], 0.0);
        op.insert(vec![1], 1.0);
        op.insert(vec![2], 1.0);
        mesh.opacity_grid = Some(op);
    }
}

fn bind_bilateral_eyelid_lower_occlusion(mesh: &mut ArtMesh, face_cx: f32, eye_h: f32) {
    let lift = -(eye_h * 0.24).clamp(4.0, 18.0);
    let delta_l: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|p| if p[0] >= face_cx { [0.0, lift] } else { [0.0, 0.0] })
        .collect();
    let delta_r: Vec<Point2> = mesh
        .positions
        .iter()
        .map(|p| if p[0] < face_cx { [0.0, lift] } else { [0.0, 0.0] })
        .collect();
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_eyelid_lower_close_l", mesh.id),
        param_id: PARAM_EYE_L_OPEN.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_l,
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_eyelid_lower_close_r", mesh.id),
        param_id: PARAM_EYE_R_OPEN.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_r,
        quad_delta: None,
    });
}

/// 商业上下唇肉色物理遮罩（Pin-Outer-Edge Peel 外缘锚定内卷法）：
/// - 闭嘴 (`open = 0`)：严丝合缝覆盖底层口腔与牙舌；
/// - 张嘴 (`open: 0 -> 1`)：上唇遮罩顶缘贴鼻下锚死、下缘上卷；下唇遮罩底缘贴下巴锚死、上缘下卷露出完整口腔与上下牙，
///   彻底杜绝大张口时上遮鼻尖或下戳出下巴尖穿帮！
fn bind_mouth_skin_occlusion(mesh: &mut ArtMesh, mouth_rect: RectF, is_upper: bool) {
    let base = mesh.positions.clone();
    let cx = mouth_rect.cx();
    let half_w = (mouth_rect.width() * 0.5).max(8.0);
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &p in &base {
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let skin_h = (max_y - min_y).max(4.0);
    let peel_shift = if is_upper {
        -(skin_h * 0.78).clamp(4.0, 26.0)
    } else {
        (skin_h * 0.80).clamp(6.0, 34.0)
    };
    let mut grid = KeyGrid::new(
        vec![PARAM_MOUTH_OPEN_Y.into(), PARAM_MOUTH_FORM.into()],
        vec![vec![0.0, 0.5, 1.0], vec![-1.0, 0.0, 1.0]],
    );
    for (io, &open) in [0.0f32, 0.5, 1.0].iter().enumerate() {
        for (iform, &form) in [-1.0f32, 0.0, 1.0].iter().enumerate() {
            let mut pts = base.clone();
            for p in &mut pts {
                let nx = ((p[0] - cx) / half_w).clamp(-1.0, 1.0);
                let ty = ((p[1] - min_y) / skin_h).clamp(0.0, 1.0);
                // 外缘锁死权重：上唇底缘(ty=1)移动 100%、顶缘(ty=0)几乎不动；
                // 下唇顶缘(ty=0)移动 100%、底缘(ty=1)严锁下巴不动！
                let peel_w = if is_upper {
                    0.06 + 0.94 * ty
                } else {
                    0.96 * (1.0 - ty)
                };
                let arch = 0.65 + 0.35 * (1.0 - nx * nx);
                let corner_lift = -form * (half_w * 0.12).clamp(1.5, 4.5) * (nx * nx) * peel_w;
                let open_curve = open.powf(0.84);
                p[0] = cx + (p[0] - cx) * (1.0 + 0.08 * form);
                p[1] += open_curve * peel_shift * arch * peel_w + corner_lift;
            }
            grid.insert(vec![io, iform], pts);
        }
    }
    mesh.key_grid = grid;

    // 大张口 (open > 0.65) 时将已收卷至边缘的肉色薄带平滑淡出，杜绝硬边残留
    let mut op = KeyGrid::new(
        vec![PARAM_MOUTH_OPEN_Y.into()],
        vec![vec![0.0, 0.60, 0.88, 1.0]],
    );
    op.insert(vec![0], 1.0);
    op.insert(vec![1], 1.0);
    op.insert(vec![2], 0.25);
    op.insert(vec![3], 0.0);
    mesh.opacity_grid = Some(op);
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
    // 分辨率自适应残厚：标准画布维持紧致贴合，2K 画布避免过薄断线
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
        quad_delta: None,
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_smile_crescent_r", mesh.id),
        param_id: PARAM_EYE_R_SMILE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_r,
        quad_delta: None,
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pupil_shrink", mesh.id),
        param_id: PARAM_EYE_PUPIL_SCALE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_shrink,
        quad_delta: None,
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pupil_shrink", mesh.id),
        param_id: PARAM_EYE_PUPIL_SCALE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_shrink,
        quad_delta: None,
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_pucker_neg", mesh.id),
        param_id: PARAM_MOUTH_PUCKER.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_neg,
        quad_delta: None,
    });
}

/// 动态腮红不透明度绑定 (`ParamCheekBlush`: `0.0 -> 0.18` 保留微红气色，`1.0 -> 1.0` 满红害羞)
fn bind_cheek_blush_opacity(mesh: &mut ArtMesh) {
    mesh.opacity = mesh.opacity.max(0.95);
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_angle_down", mesh.id),
        param_id: param_id.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_down,
        quad_delta: None,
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_l_angle_down", mesh.id),
        param_id: PARAM_BROW_L_ANGLE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: l_down,
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_r_angle_up", mesh.id),
        param_id: PARAM_BROW_R_ANGLE.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: r_up,
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_r_angle_down", mesh.id),
        param_id: PARAM_BROW_R_ANGLE.into(),
        ref_value: 0.0,
        peak_value: -1.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: r_down,
        quad_delta: None,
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_close_r", mesh.id),
        param_id: PARAM_EYE_R_OPEN.into(),
        ref_value: 1.0,
        peak_value: 0.0,
        limit: BlendLimit::new(0.0, 1.0),
        delta: delta_r,
        quad_delta: None,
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
        quad_delta: None,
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
        quad_delta: None,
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
        quad_delta: None,
    });
    mesh.blend_bindings.push(BlendBinding {
        id: format!("{}_brow_r", mesh.id),
        param_id: PARAM_BROW_R_Y.into(),
        ref_value: 0.0,
        peak_value: 1.0,
        limit: BlendLimit::new(-1.0, 1.0),
        delta: delta_r,
        quad_delta: None,
    });
}

// ============================================================================
// SoulRig v4 Cubism 5 级独立多段链式摆锤 PhysicsGroup 自动生成
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn build_physics_groups(
    face_rect: RectF,
    eyes_rect: RectF,
    hair_front_rect: RectF,
    hair_side_rect: RectF,
    hair_back_rect: RectF,
    accessory_rect: RectF,
    accessory_chain_rect: Option<RectF>,
    skirt_rect: Option<RectF>,
    skirt_ruffle_outer_rect: Option<RectF>,
    skirt_ruffle_mid_rect: Option<RectF>,
    skirt_ruffle_inner_rect: Option<RectF>,
    cat_ear_l_rect: Option<RectF>,
    cat_ear_r_rect: Option<RectF>,
    tail_rect: Option<RectF>,
    has_left_arm: bool,
    has_right_arm: bool,
    sleeve_cuff_l_rect: Option<RectF>,
    sleeve_cuff_r_rect: Option<RectF>,
    preset: &RigPresetConfig,
) -> Vec<PhysicsGroup> {
    let flex = preset.hair_flexibility.clamp(0.3, 2.5);
    let damp = preset.hair_damping.clamp(0.3, 2.5);
    let grav = preset.gravity_scale.clamp(0.3, 2.5);
    let acc_b = preset.accessory_bounce.clamp(0.3, 2.5);

    let pin = |param_id: &str, weight: f32, input_type: PhysicsInputType, reflect: bool| PhysicsInput {
        param_id: param_id.into(),
        weight,
        input_type,
        reflect,
    };
    let pout = |param_id: &str, vertex_index: usize, scale: f32, output_type: PhysicsOutputType| PhysicsOutput {
        param_id: param_id.into(),
        vertex_index,
        scale,
        weight: 1.0,
        output_type,
        reflect: false,
    };

    let mut groups = vec![
        // 1. 前发 2 段轻柔摆锤 + Y 轴弹性轻跳
        PhysicsGroup {
            id: "phys_hair_front".into(),
            name: "前发物理摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 6.8 * damp,
            max_angle_rad: 1.05,
            y_bounce_stiffness: 34.0,
            y_bounce_damping: 6.2 * damp,
            bending_compliance: 0.65,
            rest_angles: Vec::new(),
            collision_mask: 0,
            anchor_canvas: [hair_front_rect.cx(), hair_front_rect.y0 + 18.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.65, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Y, 0.55, PhysicsInputType::Y, false),
                pin(PARAM_ANGLE_Z, 0.85, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_ANGLE_X, 0.40, PhysicsInputType::X, false),
                pin(PARAM_BODY_POS_X, 0.45, PhysicsInputType::X, false),
                pin(PARAM_BODY_POS_Y, 0.70, PhysicsInputType::Y, false),
            ],
            outputs: vec![
                pout(PARAM_HAIR_FRONT, 2, 1.8 * flex, PhysicsOutputType::Angle),
                pout(PARAM_HAIR_FRONT_Y, 2, 1.2 * flex, PhysicsOutputType::Y),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.90 * flex, delay: 0.85, acceleration: 1.25, radius: 18.0 },
                PhysicsParticle { mobility: 1.05 * flex, delay: 0.95, acceleration: 1.35, radius: 20.0 },
            ],
        },
        // 2a. 左侧发完全独立 3 段串联摆锤（接入左肩/左肘，输出根中 + 发梢二阶 S-curve 甩尾）
        PhysicsGroup {
            id: "phys_hair_side_l".into(),
            name: "左侧发独立物理链".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 5.2 * damp,
            max_angle_rad: 1.15,
            y_bounce_stiffness: 28.0,
            y_bounce_damping: 5.4 * damp,
            bending_compliance: 0.55,
            rest_angles: Vec::new(),
            collision_mask: COLLIDER_MASK_HEAD | COLLIDER_MASK_SHOULDER,
            anchor_canvas: [hair_side_rect.x0 + hair_side_rect.width() * 0.78, hair_side_rect.y0 + 24.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.85, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Z, 1.00, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_ANGLE_Z, 0.65, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 0.55, PhysicsInputType::X, false),
                pin(PARAM_ARM_L_SHOULDER, 0.42, PhysicsInputType::X, false),
                pin(PARAM_ARM_L_ELBOW, 0.28, PhysicsInputType::Angle, false),
            ],
            outputs: vec![
                pout(PARAM_HAIR_SIDE_L, 2, 1.95 * flex, PhysicsOutputType::Angle),
                pout(PARAM_HAIR_SIDE_L_TIP, 3, 2.30 * flex, PhysicsOutputType::Angle),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.94 * flex, delay: 0.88, acceleration: 1.20, radius: 21.0 },
                PhysicsParticle { mobility: 1.06 * flex, delay: 1.02, acceleration: 1.32, radius: 24.0 },
                PhysicsParticle { mobility: 1.18 * flex, delay: 1.16, acceleration: 1.44, radius: 26.0 },
            ],
        },
        // 2b. 右侧发完全独立 3 段串联摆锤（微差阻尼与节长避免机械镜像 + 接入右肩/右肘）
        PhysicsGroup {
            id: "phys_hair_side_r".into(),
            name: "右侧发独立物理链".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 5.6 * damp,
            max_angle_rad: 1.15,
            y_bounce_stiffness: 26.5,
            y_bounce_damping: 5.8 * damp,
            bending_compliance: 0.55,
            rest_angles: Vec::new(),
            collision_mask: COLLIDER_MASK_HEAD | COLLIDER_MASK_SHOULDER,
            anchor_canvas: [hair_side_rect.x0 + hair_side_rect.width() * 0.22, hair_side_rect.y0 + 24.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.88, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Z, 1.02, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_ANGLE_Z, 0.62, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 0.55, PhysicsInputType::X, false),
                pin(PARAM_ARM_R_SHOULDER, 0.42, PhysicsInputType::X, true),
                pin(PARAM_ARM_R_ELBOW, 0.28, PhysicsInputType::Angle, true),
            ],
            outputs: vec![
                pout(PARAM_HAIR_SIDE_R, 2, 2.05 * flex, PhysicsOutputType::Angle),
                pout(PARAM_HAIR_SIDE_R_TIP, 3, 2.40 * flex, PhysicsOutputType::Angle),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.96 * flex, delay: 0.92, acceleration: 1.24, radius: 22.0 },
                PhysicsParticle { mobility: 1.08 * flex, delay: 1.08, acceleration: 1.36, radius: 25.0 },
                PhysicsParticle { mobility: 1.20 * flex, delay: 1.22, acceleration: 1.48, radius: 27.0 },
            ],
        },
        // 3a. 后发左区独立 4 段摆锤（接入左肩/左肘 + 根中/发梢双输出）
        PhysicsGroup {
            id: "phys_hair_back_l".into(),
            name: "后发左区独立物理链".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 4.3 * damp,
            max_angle_rad: 1.22,
            y_bounce_stiffness: 22.0,
            y_bounce_damping: 4.8 * damp,
            bending_compliance: 0.85,
            rest_angles: Vec::new(),
            collision_mask: COLLIDER_MASK_SHOULDER,
            anchor_canvas: [hair_back_rect.x0 + hair_back_rect.width() * 0.76, face_rect.y0 + 30.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.92, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Z, 1.05, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_ANGLE_X, 0.85, PhysicsInputType::X, false),
                pin(PARAM_BODY_ANGLE_Z, 0.78, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 0.72, PhysicsInputType::X, false),
                pin(PARAM_ARM_L_SHOULDER, 0.50, PhysicsInputType::X, false),
                pin(PARAM_ARM_L_ELBOW, 0.30, PhysicsInputType::Angle, false),
            ],
            outputs: vec![
                pout(PARAM_HAIR_BACK_L, 3, 2.10 * flex, PhysicsOutputType::Angle),
                pout(PARAM_HAIR_BACK_L_TIP, 4, 2.45 * flex, PhysicsOutputType::Angle),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.94 * flex, delay: 0.86, acceleration: 1.16, radius: 25.0 },
                PhysicsParticle { mobility: 1.05 * flex, delay: 1.00, acceleration: 1.26, radius: 29.0 },
                PhysicsParticle { mobility: 1.16 * flex, delay: 1.14, acceleration: 1.36, radius: 32.0 },
                PhysicsParticle { mobility: 1.26 * flex, delay: 1.28, acceleration: 1.46, radius: 34.0 },
            ],
        },
        // 3b. 后发中区独立 4 段厚重摆锤
        PhysicsGroup {
            id: "phys_hair_back_c".into(),
            name: "后发中区独立物理链".into(),
            gravity: [0.0, 1.05 * grav],
            wind: [0.0, 0.0],
            damping: 4.8 * damp,
            max_angle_rad: 1.18,
            y_bounce_stiffness: 20.0,
            y_bounce_damping: 5.0 * damp,
            bending_compliance: 1.0,
            rest_angles: Vec::new(),
            collision_mask: 0,
            anchor_canvas: [hair_back_rect.cx(), face_rect.y0 + 26.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.96, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Z, 1.02, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_ANGLE_X, 0.88, PhysicsInputType::X, false),
                pin(PARAM_BODY_ANGLE_Z, 0.72, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 0.70, PhysicsInputType::X, false),
                pin(PARAM_ARM_L_SHOULDER, 0.18, PhysicsInputType::X, false),
                pin(PARAM_ARM_R_SHOULDER, 0.18, PhysicsInputType::X, true),
            ],
            outputs: vec![
                pout(PARAM_HAIR_BACK_C, 3, 1.85 * flex, PhysicsOutputType::Angle),
                pout(PARAM_HAIR_BACK_C_TIP, 4, 2.20 * flex, PhysicsOutputType::Angle),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.90 * flex, delay: 0.92, acceleration: 1.12, radius: 27.0 },
                PhysicsParticle { mobility: 1.02 * flex, delay: 1.06, acceleration: 1.22, radius: 31.0 },
                PhysicsParticle { mobility: 1.12 * flex, delay: 1.20, acceleration: 1.32, radius: 33.0 },
                PhysicsParticle { mobility: 1.22 * flex, delay: 1.34, acceleration: 1.42, radius: 36.0 },
            ],
        },
        // 3c. 后发右区独立 4 段摆锤（接入右肩/右肘 + 根中/发梢双输出）
        PhysicsGroup {
            id: "phys_hair_back_r".into(),
            name: "后发右区独立物理链".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 4.5 * damp,
            max_angle_rad: 1.22,
            y_bounce_stiffness: 23.0,
            y_bounce_damping: 4.9 * damp,
            bending_compliance: 0.85,
            rest_angles: Vec::new(),
            collision_mask: COLLIDER_MASK_SHOULDER,
            anchor_canvas: [hair_back_rect.x0 + hair_back_rect.width() * 0.24, face_rect.y0 + 30.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.94, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Z, 1.08, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_ANGLE_X, 0.84, PhysicsInputType::X, false),
                pin(PARAM_BODY_ANGLE_Z, 0.76, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 0.72, PhysicsInputType::X, false),
                pin(PARAM_ARM_R_SHOULDER, 0.50, PhysicsInputType::X, true),
                pin(PARAM_ARM_R_ELBOW, 0.30, PhysicsInputType::Angle, true),
            ],
            outputs: vec![
                pout(PARAM_HAIR_BACK_R, 3, 2.20 * flex, PhysicsOutputType::Angle),
                pout(PARAM_HAIR_BACK_R_TIP, 4, 2.55 * flex, PhysicsOutputType::Angle),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.96 * flex, delay: 0.90, acceleration: 1.18, radius: 26.0 },
                PhysicsParticle { mobility: 1.08 * flex, delay: 1.04, acceleration: 1.28, radius: 30.0 },
                PhysicsParticle { mobility: 1.18 * flex, delay: 1.18, acceleration: 1.38, radius: 33.0 },
                PhysicsParticle { mobility: 1.28 * flex, delay: 1.32, acceleration: 1.48, radius: 35.0 },
            ],
        },
        // 4. 果冻眼高光独立高频弹性物理链（由视线、眨眼与转头驱动 ParamEyeHighlightX/Y）
        PhysicsGroup {
            id: "phys_eye_highlight_jelly".into(),
            name: "果冻眼高光物理链".into(),
            gravity: [0.0, 1.15 * grav],
            wind: [0.0, 0.0],
            damping: 8.6 * damp,
            max_angle_rad: 0.85,
            y_bounce_stiffness: 68.0,
            y_bounce_damping: 7.2 * damp,
            bending_compliance: 0.0,
            rest_angles: Vec::new(),
            collision_mask: 0,
            anchor_canvas: [eyes_rect.cx(), eyes_rect.cy()],
            inputs: vec![
                pin(PARAM_EYE_BALL_X, 1.35, PhysicsInputType::X, false),
                pin(PARAM_EYE_BALL_Y, 1.25, PhysicsInputType::Y, false),
                pin(PARAM_EYE_L_OPEN, 0.95, PhysicsInputType::Y, false),
                pin(PARAM_EYE_R_OPEN, 0.95, PhysicsInputType::Y, false),
                pin(PARAM_ANGLE_X, 0.45, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Y, 0.45, PhysicsInputType::Y, false),
            ],
            outputs: vec![
                pout(PARAM_EYE_HIGHLIGHT_X, 2, 2.6 * acc_b, PhysicsOutputType::X),
                pout(PARAM_EYE_HIGHLIGHT_Y, 2, 2.2 * acc_b, PhysicsOutputType::Y),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 1.15 * acc_b, delay: 0.55, acceleration: 2.2, radius: 10.0 },
                PhysicsParticle { mobility: 1.30 * acc_b, delay: 0.65, acceleration: 2.5, radius: 12.0 },
            ],
        },
        // 5. 发饰 2 段弹性轻颤摆锤
        PhysicsGroup {
            id: "phys_accessory".into(),
            name: "发饰弹动摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 7.4 * damp,
            max_angle_rad: 0.95,
            y_bounce_stiffness: 42.0,
            y_bounce_damping: 6.8 * damp,
            bending_compliance: 0.18,
            rest_angles: Vec::new(),
            collision_mask: 0,
            anchor_canvas: [accessory_rect.cx(), accessory_rect.cy()],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.70, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Y, 0.85, PhysicsInputType::Y, false),
                pin(PARAM_ANGLE_Z, 1.10, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_Y, 0.80, PhysicsInputType::Y, true),
            ],
            outputs: vec![pout(PARAM_ACCESSORY_SWAY, 2, 2.4 * acc_b, PhysicsOutputType::Angle)],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 1.0 * acc_b, delay: 0.70, acceleration: 1.6, radius: 14.0 },
                PhysicsParticle { mobility: 1.15 * acc_b, delay: 0.80, acceleration: 1.8, radius: 16.0 },
            ],
        },
    ];

    // 6. 蝶翼银吊链/流苏独立物理链
    if let Some(acr) = accessory_chain_rect {
        groups.push(PhysicsGroup {
            id: "phys_accessory_chain".into(),
            name: "蝶翼银吊链独立物理链".into(),
            gravity: [0.0, 1.1 * grav],
            wind: [0.0, 0.0],
            damping: 3.9 * damp,
            max_angle_rad: 1.25,
            y_bounce_stiffness: 32.0,
            y_bounce_damping: 4.5 * damp,
            bending_compliance: 1.2,
            rest_angles: Vec::new(),
            collision_mask: COLLIDER_MASK_HEAD,
            anchor_canvas: [acr.cx(), acr.y0 + 6.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 1.05, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Z, 1.20, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 0.75, PhysicsInputType::X, false),
                pin(PARAM_BODY_POS_Y, 0.75, PhysicsInputType::Y, false),
            ],
            outputs: vec![pout(PARAM_ACCESSORY_CHAIN, 3, 2.45 * acc_b, PhysicsOutputType::Angle)],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 1.00 * acc_b, delay: 0.76, acceleration: 1.4, radius: 16.0 },
                PhysicsParticle { mobility: 1.15 * acc_b, delay: 0.90, acceleration: 1.55, radius: 18.0 },
                PhysicsParticle { mobility: 1.28 * acc_b, delay: 1.05, acceleration: 1.7, radius: 20.0 },
            ],
        });
    }

    // 7. 左右袖口荷叶边独立物理链（直接由肩/肘/腕动作驱动次级飘摆）
    if has_left_arm {
        let cr = sleeve_cuff_l_rect.unwrap_or(face_rect);
        groups.push(PhysicsGroup {
            id: "phys_sleeve_cuff_l".into(),
            name: "左袖口独立物理链".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 5.5 * damp,
            max_angle_rad: 1.10,
            y_bounce_stiffness: 30.0,
            y_bounce_damping: 5.5 * damp,
            bending_compliance: 0.35,
            rest_angles: Vec::new(),
            collision_mask: 0,
            anchor_canvas: [cr.cx(), cr.y0 + 8.0],
            inputs: vec![
                pin(PARAM_ARM_L_SHOULDER, 1.25, PhysicsInputType::Angle, false),
                pin(PARAM_ARM_L_ELBOW, 1.15, PhysicsInputType::X, false),
                pin(PARAM_ARM_L_WRIST, 0.70, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 0.55, PhysicsInputType::X, false),
            ],
            outputs: vec![pout(PARAM_SLEEVE_CUFF_L, 2, 2.15 * flex, PhysicsOutputType::Angle)],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.98 * flex, delay: 0.78, acceleration: 1.35, radius: 16.0 },
                PhysicsParticle { mobility: 1.15 * flex, delay: 0.92, acceleration: 1.50, radius: 18.0 },
            ],
        });
    }
    if has_right_arm {
        let cr = sleeve_cuff_r_rect.unwrap_or(face_rect);
        groups.push(PhysicsGroup {
            id: "phys_sleeve_cuff_r".into(),
            name: "右袖口独立物理链".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 5.7 * damp,
            max_angle_rad: 1.10,
            y_bounce_stiffness: 30.0,
            y_bounce_damping: 5.7 * damp,
            bending_compliance: 0.35,
            rest_angles: Vec::new(),
            collision_mask: 0,
            anchor_canvas: [cr.cx(), cr.y0 + 8.0],
            inputs: vec![
                pin(PARAM_ARM_R_SHOULDER, 1.25, PhysicsInputType::Angle, true),
                pin(PARAM_ARM_R_ELBOW, 1.15, PhysicsInputType::X, true),
                pin(PARAM_ARM_R_WRIST, 0.70, PhysicsInputType::Angle, true),
                pin(PARAM_BODY_POS_X, 0.55, PhysicsInputType::X, false),
            ],
            outputs: vec![pout(PARAM_SLEEVE_CUFF_R, 2, 2.15 * flex, PhysicsOutputType::Angle)],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.98 * flex, delay: 0.80, acceleration: 1.35, radius: 16.0 },
                PhysicsParticle { mobility: 1.15 * flex, delay: 0.94, acceleration: 1.50, radius: 18.0 },
            ],
        });
    }

    // 8. 裙摆 3 段柔韧二级物理摆锤（接入 Body + 双臂肩举挥动耦合 + Y 弹跳）
    if let Some(sr) = skirt_rect {
        groups.push(PhysicsGroup {
            id: "phys_skirt".into(),
            name: "裙摆物理摆锤".into(),
            gravity: [0.0, 1.0 * grav],
            wind: [0.0, 0.0],
            damping: 4.8 * damp,
            max_angle_rad: 1.15,
            y_bounce_stiffness: 24.0,
            y_bounce_damping: 5.0 * damp,
            bending_compliance: 0.42,
            rest_angles: Vec::new(),
            collision_mask: 0,
            anchor_canvas: [sr.cx(), sr.y0 + 12.0],
            inputs: vec![
                pin(PARAM_BODY_ANGLE_X, 1.15, PhysicsInputType::X, false),
                pin(PARAM_BODY_POS_X, 1.25, PhysicsInputType::X, false),
                pin(PARAM_BODY_POS_Y, 0.95, PhysicsInputType::Y, false),
                pin(PARAM_BODY_ANGLE_Z, 0.85, PhysicsInputType::Angle, false),
                pin(PARAM_ARM_L_SHOULDER, 0.34, PhysicsInputType::X, false),
                pin(PARAM_ARM_R_SHOULDER, 0.34, PhysicsInputType::X, true),
            ],
            outputs: vec![
                pout(PARAM_SKIRT_SWAY, 3, 2.25 * flex, PhysicsOutputType::Angle),
                pout(PARAM_SKIRT_SWAY_Y, 3, 1.45 * flex, PhysicsOutputType::Y),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.92 * flex, delay: 0.85, acceleration: 1.25, radius: 22.0 },
                PhysicsParticle { mobility: 1.08 * flex, delay: 1.00, acceleration: 1.35, radius: 26.0 },
                PhysicsParticle { mobility: 1.20 * flex, delay: 1.12, acceleration: 1.45, radius: 28.0 },
            ],
        });
    }

    // 9. SoulRig v5：猫耳左右独立 XPBD 高弹性弯曲物理链
    if let Some(cel) = cat_ear_l_rect {
        groups.push(PhysicsGroup {
            id: "phys_cat_ear_l".into(),
            name: "左猫耳 XPBD 弹性物理链".into(),
            gravity: [0.0, -0.85 * grav],
            wind: [0.0, 0.0],
            damping: 6.4 * damp,
            max_angle_rad: 0.75,
            y_bounce_stiffness: 48.0,
            y_bounce_damping: 6.2 * damp,
            bending_compliance: 0.04,
            rest_angles: vec![0.0, 0.14, 0.08],
            collision_mask: 0,
            anchor_canvas: [cel.cx(), cel.y1 - 6.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.85, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Y, 0.90, PhysicsInputType::Y, false),
                pin(PARAM_ANGLE_Z, 1.15, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_Y, 0.95, PhysicsInputType::Y, false),
            ],
            outputs: vec![pout(PARAM_CAT_EAR_L, 2, 2.3 * acc_b, PhysicsOutputType::Angle)],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 1.05 * acc_b, delay: 0.65, acceleration: 1.75, radius: 16.0 },
                PhysicsParticle { mobility: 1.20 * acc_b, delay: 0.78, acceleration: 1.95, radius: 18.0 },
            ],
        });
    }
    if let Some(cer) = cat_ear_r_rect {
        groups.push(PhysicsGroup {
            id: "phys_cat_ear_r".into(),
            name: "右猫耳 XPBD 弹性物理链".into(),
            gravity: [0.0, -0.85 * grav],
            wind: [0.0, 0.0],
            damping: 6.7 * damp,
            max_angle_rad: 0.75,
            y_bounce_stiffness: 46.0,
            y_bounce_damping: 6.5 * damp,
            bending_compliance: 0.04,
            rest_angles: vec![0.0, -0.14, -0.08],
            collision_mask: 0,
            anchor_canvas: [cer.cx(), cer.y1 - 6.0],
            inputs: vec![
                pin(PARAM_ANGLE_X, 0.88, PhysicsInputType::X, false),
                pin(PARAM_ANGLE_Y, 0.90, PhysicsInputType::Y, false),
                pin(PARAM_ANGLE_Z, 1.18, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_Y, 0.95, PhysicsInputType::Y, false),
            ],
            outputs: vec![pout(PARAM_CAT_EAR_R, 2, 2.35 * acc_b, PhysicsOutputType::Angle)],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 1.05 * acc_b, delay: 0.68, acceleration: 1.75, radius: 16.0 },
                PhysicsParticle { mobility: 1.22 * acc_b, delay: 0.80, acceleration: 1.95, radius: 18.0 },
            ],
        });
    }

    // 10. SoulRig v5：蓬松大尾巴 4 段 XPBD 高回弹弯曲 + 躯干防穿模物理链
    if let Some(tr) = tail_rect {
        groups.push(PhysicsGroup {
            id: "phys_tail".into(),
            name: "蓬松大尾巴 XPBD 物理链".into(),
            gravity: [0.0, 0.75 * grav],
            wind: [0.0, 0.0],
            damping: 4.2 * damp,
            max_angle_rad: 1.10,
            y_bounce_stiffness: 32.0,
            y_bounce_damping: 5.0 * damp,
            bending_compliance: 0.08,
            rest_angles: vec![0.0, 0.22, 0.18, -0.12],
            collision_mask: COLLIDER_MASK_BODY,
            anchor_canvas: [tr.cx(), tr.y0 + 16.0],
            inputs: vec![
                pin(PARAM_BODY_ANGLE_X, 1.25, PhysicsInputType::X, false),
                pin(PARAM_BODY_ANGLE_Z, 1.05, PhysicsInputType::Angle, false),
                pin(PARAM_BODY_POS_X, 1.15, PhysicsInputType::X, false),
                pin(PARAM_BODY_POS_Y, 0.90, PhysicsInputType::Y, false),
            ],
            outputs: vec![
                pout(PARAM_TAIL_SWAY_1, 1, 1.85 * flex, PhysicsOutputType::Angle),
                pout(PARAM_TAIL_SWAY_2, 2, 2.15 * flex, PhysicsOutputType::Angle),
                pout(PARAM_TAIL_SWAY_3, 3, 2.45 * flex, PhysicsOutputType::Angle),
            ],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 0.95 * flex, delay: 0.78, acceleration: 1.35, radius: 28.0 },
                PhysicsParticle { mobility: 1.12 * flex, delay: 0.94, acceleration: 1.50, radius: 32.0 },
                PhysicsParticle { mobility: 1.28 * flex, delay: 1.12, acceleration: 1.65, radius: 34.0 },
            ],
        });
    }

    // 11. SoulRig v6：多层荷叶边（外/中/内）同相微延迟 XPBD 物理组（收紧振幅与相位差，杜绝撕裂成三条悬空横带）
    for (rect_opt, id, name, param_id, damp_mul, comp, delay_off) in [
        (
            skirt_ruffle_outer_rect,
            "phys_skirt_ruffle_outer",
            "外层荷叶边物理链",
            PARAM_SKIRT_RUFFLE_OUTER,
            5.2,
            0.26,
            0.0,
        ),
        (
            skirt_ruffle_mid_rect,
            "phys_skirt_ruffle_mid",
            "中层荷叶边物理链",
            PARAM_SKIRT_RUFFLE_MID,
            5.5,
            0.30,
            0.04,
        ),
        (
            skirt_ruffle_inner_rect,
            "phys_skirt_ruffle_inner",
            "内层荷叶边物理链",
            PARAM_SKIRT_RUFFLE_INNER,
            5.8,
            0.34,
            0.08,
        ),
    ] {
        if let Some(rr) = rect_opt {
            groups.push(PhysicsGroup {
                id: id.into(),
                name: name.into(),
                gravity: [0.0, 1.0 * grav],
                wind: [0.0, 0.0],
                damping: damp_mul * damp,
                max_angle_rad: 0.78,
                y_bounce_stiffness: 24.0,
                y_bounce_damping: 5.8 * damp,
                bending_compliance: comp,
                rest_angles: Vec::new(),
                collision_mask: 0,
                anchor_canvas: [rr.cx(), rr.y0 + 10.0],
                inputs: vec![
                    pin(PARAM_BODY_ANGLE_X, 1.00, PhysicsInputType::X, false),
                    pin(PARAM_BODY_POS_X, 1.05, PhysicsInputType::X, false),
                    pin(PARAM_BODY_POS_Y, 0.75, PhysicsInputType::Y, false),
                    pin(PARAM_BODY_ANGLE_Z, 0.75, PhysicsInputType::Angle, false),
                ],
                outputs: vec![pout(param_id, 2, 1.55 * flex, PhysicsOutputType::Angle)],
                particles: vec![
                    PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                    PhysicsParticle { mobility: 0.85 * flex, delay: 0.86 + delay_off, acceleration: 1.22, radius: 20.0 },
                    PhysicsParticle { mobility: 0.98 * flex, delay: 0.98 + delay_off, acceleration: 1.32, radius: 24.0 },
                ],
            });
        }
    }

    groups
}

// ============================================================================
// SoulRig v6：自动跨网格接缝焊接生成 (`build_auto_glue_bindings`)
// ============================================================================

/// 提取三角网格轮廓边界顶点索引集合（仅归属 1 个三角形的边端点 = 真实外/内轮廓顶点）。
fn extract_mesh_boundary_vertices(mesh: &ArtMesh) -> Vec<u32> {
    let mut edge_counts: HashMap<(u32, u32), u32> = HashMap::with_capacity(mesh.indices.len());
    for tri in mesh.indices.chunks_exact(3) {
        let edges = [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])];
        for (a, b) in edges {
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut is_boundary = vec![false; mesh.positions.len()];
    for ((a, b), cnt) in edge_counts {
        if cnt == 1 {
            if (a as usize) < is_boundary.len() {
                is_boundary[a as usize] = true;
            }
            if (b as usize) < is_boundary.len() {
                is_boundary[b as usize] = true;
            }
        }
    }
    let mut out: Vec<u32> = is_boundary
        .iter()
        .enumerate()
        .filter_map(|(i, &b)| if b { Some(i as u32) } else { None })
        .collect();
    // 兜底：若网格极简或无单边（如全闭合退化），退回全部顶点
    if out.is_empty() {
        out = (0..mesh.positions.len() as u32).collect();
    }
    out
}

fn mesh_aabb(mesh: &ArtMesh) -> Option<RectF> {
    if mesh.positions.is_empty() {
        return None;
    }
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    for p in &mesh.positions {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    Some(RectF::new(x0, y0, x1, y1))
}

/// 判定一对语义是否构成需要 Cubism-5 级 `GlueBinding` 焊接的相邻关键接缝。
/// 返回 `Some((seam_threshold_px, intensity, weight_a))`。
fn glue_seam_rule(a: SemanticPart, b: SemanticPart) -> Option<(f32, f32, f32)> {
    use SemanticPart::*;
    match (a, b) {
        // 脸 ↔ 颈：脸部下颌占主导（0.75），把颈顶牢牢贴死在下巴后缘
        (Face, Neck) => Some((16.0, 0.92, 0.75)),
        // 颈 ↔ 躯干：躯干锁骨占主导（0.25 给 Neck），颈底焊紧躯干
        (Neck, Body) => Some((16.0, 0.92, 0.25)),
        // 躯干 ↔ 裙摆：腰线焊紧躯干（0.76）
        (Body, Skirt | SkirtRuffleOuter) => Some((16.0, 0.88, 0.76)),
        // 躯干 ↔ 上臂 / 肩帽：肩窝柔和焊接，防抬臂漏黑缝
        (Body, ArmUpperLeft | ArmUpperRight | ShoulderCapLeft | ShoulderCapRight) => {
            Some((14.0, 0.76, 0.74))
        }
        // 脸 / 前发 ↔ 猫耳：耳根紧贴头顶曲面
        (Face | HairFront | HairFrontLeft | HairFrontRight | HairFrontCenter, CatEarLeft | CatEarRight) => {
            Some((18.0, 0.86, 0.74))
        }
        // 前发 ↔ 侧发 / 前发分区衔接：防转头和刘海摆动裂开黑缝
        (HairFrontCenter, HairFrontLeft | HairFrontRight) => Some((14.0, 0.82, 0.50)),
        (HairFrontLeft, HairSideLeft | HairSideInnerLeft)
        | (HairFrontRight, HairSideRight | HairSideInnerRight)
        | (HairFront, HairSide | HairSideLeft | HairSideRight | HairSideInnerLeft | HairSideInnerRight) => {
            Some((14.0, 0.80, 0.52))
        }
        _ => None,
    }
}

/// 自动为整份模型生成关键相邻接缝的 Cubism-5 `GlueBinding` 列表。
fn build_auto_glue_bindings(meshes: &[ArtMesh]) -> Vec<GlueBinding> {
    if meshes.len() < 2 {
        return Vec::new();
    }
    let boundaries: Vec<Vec<u32>> = meshes.iter().map(extract_mesh_boundary_vertices).collect();
    let aabbs: Vec<Option<RectF>> = meshes.iter().map(mesh_aabb).collect();

    let mut bindings = Vec::new();

    for i in 0..meshes.len() {
        let Some(ba) = aabbs[i] else { continue };
        for j in (i + 1)..meshes.len() {
            let Some(bb) = aabbs[j] else { continue };

            // 检查 (i, j) 或反向 (j, i) 是否命中接缝规则
            let (idx_a, idx_b, thresh, intensity, weight_a) =
                if let Some((t, inten, wa)) = glue_seam_rule(meshes[i].semantic, meshes[j].semantic) {
                    (i, j, t, inten, wa)
                } else if let Some((t, inten, wa)) = glue_seam_rule(meshes[j].semantic, meshes[i].semantic) {
                    (j, i, t, inten, wa)
                } else {
                    continue;
                };

            let (ra, rb) = (if idx_a == i { ba } else { bb }, if idx_b == j { bb } else { ba });
            if ra.x1 + thresh < rb.x0
                || rb.x1 + thresh < ra.x0
                || ra.y1 + thresh < rb.y0
                || rb.y1 + thresh < ra.y0
            {
                continue;
            }

            let ma = &meshes[idx_a];
            let mb = &meshes[idx_b];
            // 分段刚体手臂（无 DCS 蒙皮）抬臂时需严格保持刚体长度：令 Body 肩窝边缘单向贴合手臂肩根 (weight_a = 0.0)，
            // 既无缝消除肩窝撕裂，又严格保持刚体上臂零拉伸；DCS 蒙皮整臂则使用双向柔顺焊合。
            let eff_weight_a = if ma.semantic == SemanticPart::Body
                && matches!(
                    mb.semantic,
                    SemanticPart::ArmUpperLeft
                        | SemanticPart::ArmUpperRight
                        | SemanticPart::ShoulderCapLeft
                        | SemanticPart::ShoulderCapRight
                )
                && mb.skin_binding.is_none()
            {
                0.0
            } else {
                weight_a
            };
            let bverts_a = &boundaries[idx_a];
            let bverts_b = &boundaries[idx_b];
            let thresh_sq = thresh * thresh;

            // 寻找距离 <= thresh 的候选边对，按距离升序做 1-to-1 去重避免多点塌缩
            let mut candidates: Vec<(f32, u32, u32)> = Vec::new();
            for &va in bverts_a {
                let pa = ma.positions[va as usize];
                let mut best_d2 = thresh_sq;
                let mut best_vb: Option<u32> = None;
                for &vb in bverts_b {
                    let pb = mb.positions[vb as usize];
                    let dx = pa[0] - pb[0];
                    let dy = pa[1] - pb[1];
                    let d2 = dx * dx + dy * dy;
                    if d2 <= best_d2 {
                        best_d2 = d2;
                        best_vb = Some(vb);
                    }
                }
                if let Some(vb) = best_vb {
                    candidates.push((best_d2, va, vb));
                }
            }

            if candidates.is_empty() {
                continue;
            }
            candidates.sort_by(|x, y| x.0.total_cmp(&y.0));

            let mut used_a: HashMap<u32, bool> = HashMap::new();
            let mut used_b: HashMap<u32, bool> = HashMap::new();
            let mut pairs: Vec<GlueVertexPair> = Vec::new();
            for (_d2, va, vb) in candidates {
                if used_a.contains_key(&va) || used_b.contains_key(&vb) {
                    continue;
                }
                used_a.insert(va, true);
                used_b.insert(vb, true);
                pairs.push(GlueVertexPair {
                    vertex_a: va,
                    vertex_b: vb,
                    weight_a: eff_weight_a,
                });
                if pairs.len() >= 64 {
                    break;
                }
            }

            if !pairs.is_empty() {
                bindings.push(GlueBinding {
                    id: format!("glue_{}_{}", ma.id, mb.id),
                    mesh_a: ma.id.clone(),
                    mesh_b: mb.id.clone(),
                    intensity,
                    pairs,
                });
            }
        }
    }

    bindings
}

#[cfg(test)]
mod gesture_slot_tests {
    use super::*;
    use crate::eval::RigRuntime;
    use crate::psd::{generate_demo_character_layers, PsdLayer};

    fn slot_layer(name: &str, id: u32) -> PsdLayer {
        let (w, h) = (60u32, 70u32);
        PsdLayer {
            name: name.into(),
            folder_path: vec![],
            left: 60,
            top: 440,
            width: w,
            height: h,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: Some(id),
            rgba: [240u8, 210, 190, 255].repeat((w * h) as usize),
        }
    }

    #[test]
    fn gesture_slots_have_no_dead_band_and_keep_coverage() {
        let base = generate_demo_character_layers();
        let mut layers = base.layers.clone();
        for k in 0..6u32 {
            layers.push(slot_layer(&format!("Hand_R_{k}"), 800 + k));
        }
        let doc = auto_rig_from_layers(&layers, base.width, base.height, &AutoRigOptions::default(), None).unwrap();
        let (mut min_cov, mut at) = (f32::MAX, 0.0f32);
        for i in 0..=500 {
            let g = i as f32 * 0.01;
            let mut rt = RigRuntime::from_document(&doc);
            rt.set_param(&doc, PARAM_HAND_R_GESTURE, g);
            let f = rt.evaluate(&doc, vec![]);
            let ops: Vec<f32> = (0..6)
                .map(|k| f.meshes.iter().find(|m| m.name == format!("Hand_R_{k}")).expect("slot mesh").opacity)
                .collect();
            // 叠在一起时还剩多少背景透出：Π(1 - op)
            let back: f32 = ops.iter().map(|o| 1.0 - o).product();
            if 1.0 - back < min_cov {
                min_cov = 1.0 - back;
                at = g;
            }
            if (g - g.round()).abs() < 1e-4 {
                let k = g.round() as usize;
                assert!((ops[k] - 1.0).abs() < 1e-4, "整数槽位 {k} 应完全不透明：{ops:?}");
            }
        }
        eprintln!("手势槽叠合覆盖最低 {min_cov:.4}（手势值 {at:.2}）");
        // 原实现在 k±0.45..0.55 之间所有槽都是 0（覆盖 0）
        assert!(min_cov >= 0.84, "手势值 {at} 处叠合覆盖只有 {min_cov}");
    }
}