//! SoulRig 中立中间表示（IR）核心数据模型。
//!
//! 参考 Cubism 5 心智模型（参数 / keyform / Warp / Rotation）的自研中立 IR：
//! - 8 核心实体：`CanvasMeta`, `TextureAsset`, `ParameterDef`, `DeformerNode` (`Warp`/`Rotation`),
//!   `ArtMesh` (`KeyGrid` + `BlendBinding(BlendLimit)`), `RenderGroup`, `PhysicsGroup`,
//!   `ExpressionDef` & `BehaviorConfig`。
//! - 画布坐标约定：左上角 `(0.0, 0.0)`，右下角 `(canvas.width, canvas.height)`，X 向右，Y 向下。
//! - 角色左右约定（行业标准）：观众视角面对角色正面时，角色左侧（`Left` / `L`）在画面右侧 `x > cx`，
//!   角色右侧（`Right` / `R`）在画面左侧 `x < cx`。

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

pub const SOULRIG_SCHEMA_VERSION: &str = "soulrig.ir.v1";

// ============================================================================
// 标准参数 ID 常量（大部分沿用行业常见命名惯例，部分为 SoulRig 扩展）
// ============================================================================

pub const PARAM_ANGLE_X: &str = "ParamAngleX";
pub const PARAM_ANGLE_Y: &str = "ParamAngleY";
pub const PARAM_ANGLE_Z: &str = "ParamAngleZ";

pub const PARAM_EYE_L_OPEN: &str = "ParamEyeLOpen";
pub const PARAM_EYE_R_OPEN: &str = "ParamEyeROpen";
pub const PARAM_EYE_L_SMILE: &str = "ParamEyeLSmile";
pub const PARAM_EYE_R_SMILE: &str = "ParamEyeRSmile";
pub const PARAM_EYE_BALL_X: &str = "ParamEyeBallX";
pub const PARAM_EYE_BALL_Y: &str = "ParamEyeBallY";
pub const PARAM_EYE_PUPIL_SCALE: &str = "ParamEyePupilScale";

pub const PARAM_BROW_L_Y: &str = "ParamBrowLY";
pub const PARAM_BROW_R_Y: &str = "ParamBrowRY";
pub const PARAM_BROW_L_ANGLE: &str = "ParamBrowLAngle";
pub const PARAM_BROW_R_ANGLE: &str = "ParamBrowRAngle";

pub const PARAM_CHEEK_BLUSH: &str = "ParamCheekBlush";

pub const PARAM_MOUTH_OPEN_Y: &str = "ParamMouthOpenY";
pub const PARAM_MOUTH_FORM: &str = "ParamMouthForm";
pub const PARAM_MOUTH_PUCKER: &str = "ParamMouthPucker";

pub const PARAM_BODY_ANGLE_X: &str = "ParamBodyAngleX";
pub const PARAM_BODY_ANGLE_Y: &str = "ParamBodyAngleY";
pub const PARAM_BODY_ANGLE_Z: &str = "ParamBodyAngleZ";
pub const PARAM_BODY_POS_X: &str = "ParamBodyPosX";
pub const PARAM_BODY_POS_Y: &str = "ParamBodyPosY";
pub const PARAM_BODY_SCALE: &str = "ParamBodyScale";
pub const PARAM_BREATH: &str = "ParamBreath";

pub const PARAM_ARM_L_SHOULDER: &str = "ParamArmLShoulder";
pub const PARAM_ARM_R_SHOULDER: &str = "ParamArmRShoulder";
pub const PARAM_ARM_L_ELBOW: &str = "ParamArmLElbow";
pub const PARAM_ARM_R_ELBOW: &str = "ParamArmRElbow";
pub const PARAM_ARM_L_WRIST: &str = "ParamArmLWrist";
pub const PARAM_ARM_R_WRIST: &str = "ParamArmRWrist";
pub const PARAM_HAND_L_GESTURE: &str = "ParamHandLGesture";
pub const PARAM_HAND_R_GESTURE: &str = "ParamHandRGesture";
pub const PARAM_ARM_L_IK_X: &str = "ParamArmLIKX";
pub const PARAM_ARM_L_IK_Y: &str = "ParamArmLIKY";
pub const PARAM_ARM_L_IK_WEIGHT: &str = "ParamArmLIKWeight";
pub const PARAM_ARM_R_IK_X: &str = "ParamArmRIKX";
pub const PARAM_ARM_R_IK_Y: &str = "ParamArmRIKY";
pub const PARAM_ARM_R_IK_WEIGHT: &str = "ParamArmRIKWeight";

pub const PARAM_EYE_HIGHLIGHT_X: &str = "ParamEyeHighlightX";
pub const PARAM_EYE_HIGHLIGHT_Y: &str = "ParamEyeHighlightY";
pub const PARAM_CHEEK_PUFF: &str = "ParamCheekPuff";

pub const PARAM_HAIR_FRONT: &str = "ParamHairFront";
pub const PARAM_HAIR_FRONT_Y: &str = "ParamHairFrontY";
pub const PARAM_HAIR_SIDE_L: &str = "ParamHairSideL";
pub const PARAM_HAIR_SIDE_L_TIP: &str = "ParamHairSideLTip";
pub const PARAM_HAIR_SIDE_R: &str = "ParamHairSideR";
pub const PARAM_HAIR_SIDE_R_TIP: &str = "ParamHairSideRTip";
pub const PARAM_HAIR_BACK_L: &str = "ParamHairBackL";
pub const PARAM_HAIR_BACK_L_TIP: &str = "ParamHairBackLTip";
pub const PARAM_HAIR_BACK_C: &str = "ParamHairBackC";
pub const PARAM_HAIR_BACK_C_TIP: &str = "ParamHairBackCTip";
pub const PARAM_HAIR_BACK_R: &str = "ParamHairBackR";
pub const PARAM_HAIR_BACK_R_TIP: &str = "ParamHairBackRTip";
pub const PARAM_ACCESSORY_SWAY: &str = "ParamAccessorySway";
pub const PARAM_ACCESSORY_CHAIN: &str = "ParamAccessoryChain";
pub const PARAM_SLEEVE_CUFF_L: &str = "ParamSleeveCuffL";
pub const PARAM_SLEEVE_CUFF_R: &str = "ParamSleeveCuffR";
pub const PARAM_SKIRT_SWAY: &str = "ParamSkirtSway";
pub const PARAM_SKIRT_SWAY_Y: &str = "ParamSkirtSwayY";

// ============================================================================
// 基础类型与序列化工具
// ============================================================================

pub type Point2 = [f32; 2];

pub mod serde_bytes_b64 {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(deserializer)?;
        if s.is_empty() {
            return Ok(Vec::new());
        }
        STANDARD.decode(s.as_bytes()).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
}

/// 统一实时环境光融合与底部羽化配置（OpenGL 3.3 与 CPU 软光栅共用）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AmbientLightConfig {
    /// 全局正片叠底环境色（默认 `[1.0, 1.0, 1.0]` 中性无染色）
    #[serde(default = "default_rgb_one")]
    pub multiply: [f32; 3],
    /// 全局滤色提亮环境色（默认 `[0.0, 0.0, 0.0]` 无提亮）
    #[serde(default)]
    pub screen: [f32; 3],
    /// 底部羽化起始归一化画布 Y 坐标（`0.0..=1.0`，默认 `1.0` 关闭）
    #[serde(default = "default_one")]
    pub bottom_fade_start: f32,
    /// 底部羽化结束归一化画布 Y 坐标（`0.0..=1.0`，默认 `1.0` 关闭）
    #[serde(default = "default_one")]
    pub bottom_fade_end: f32,
    /// 柔和缘光 `[r, g, b, strength]`（默认全 0 关闭）
    #[serde(default)]
    pub rim_color: [f32; 4],
}

fn default_rgb_one() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

impl Default for AmbientLightConfig {
    fn default() -> Self {
        Self {
            multiply: [1.0, 1.0, 1.0],
            screen: [0.0, 0.0, 0.0],
            bottom_fade_start: 1.0,
            bottom_fade_end: 1.0,
            rim_color: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

impl AmbientLightConfig {
    pub fn is_neutral(&self) -> bool {
        (self.multiply[0] - 1.0).abs() < 1e-4
            && (self.multiply[1] - 1.0).abs() < 1e-4
            && (self.multiply[2] - 1.0).abs() < 1e-4
            && self.screen[0].abs() < 1e-4
            && self.screen[1].abs() < 1e-4
            && self.screen[2].abs() < 1e-4
            && self.bottom_fade_end <= self.bottom_fade_start + 1e-4
            && self.rim_color[3].abs() < 1e-4
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SemanticPart {
    HairBack,
    HairBackLeft,
    HairBackCenter,
    HairBackRight,
    HairSide,
    HairSideLeft,
    HairSideRight,
    HairSideInner,
    HairSideInnerLeft,
    HairSideInnerRight,
    HairSideOuter,
    HairSideOuterLeft,
    HairSideOuterRight,
    HairFront,
    HairFrontCenter,
    HairFrontLeft,
    HairFrontRight,
    Ahoge,
    HairShadow,
    Accessory,
    AccessoryChain,
    Body,
    ShoulderCap,
    ShoulderCapLeft,
    ShoulderCapRight,
    ArmUpper,
    ArmUpperLeft,
    ArmUpperRight,
    ArmForearm,
    ArmForearmLeft,
    ArmForearmRight,
    SleeveCuff,
    SleeveCuffLeft,
    SleeveCuffRight,
    ArmWrist,
    ArmWristLeft,
    ArmWristRight,
    Hand,
    HandLeft,
    HandRight,
    HandGestureSlot {
        side: BodySide,
        slot_index: u8,
    },
    Skirt,
    Neck,
    NeckShadow,
    Ear,
    EarLeft,
    EarRight,
    Face,
    Eyebrow,
    EyebrowLeft,
    EyebrowRight,
    EyeWhite,
    EyeWhiteLeft,
    EyeWhiteRight,
    EyeScleraShadow,
    EyeScleraShadowLeft,
    EyeScleraShadowRight,
    EyeIris,
    EyeIrisLeft,
    EyeIrisRight,
    EyePupil,
    EyePupilLeft,
    EyePupilRight,
    EyeHighlight,
    EyeHighlightLeft,
    EyeHighlightRight,
    EyeLash,
    EyeLashLeft,
    EyeLashRight,
    EyeLashLower,
    EyeLashLowerLeft,
    EyeLashLowerRight,
    EyelidSkinUpper,
    EyelidSkinUpperLeft,
    EyelidSkinUpperRight,
    EyelidSkinLower,
    EyelidSkinLowerLeft,
    EyelidSkinLowerRight,
    EyelidCrease,
    EyelidCreaseLeft,
    EyelidCreaseRight,
    Nose,
    Blush,
    MouthInterior,
    MouthUpperSkin,
    MouthLowerSkin,
    Teeth,
    TeethUpper,
    TeethLower,
    Tongue,
    MouthLip,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodySide {
    /// 角色左侧（正面观众视角右侧）
    Left,
    /// 角色右侧（正面观众视角左侧）
    Right,
    /// 中轴或双侧合层
    Center,
}

impl SemanticPart {
    /// 将对称部位按 `BodySide` 规范化至对应的单侧或双侧语义。
    pub fn with_side(self, side: BodySide) -> Self {
        match (self, side) {
            (Self::HairBack | Self::HairBackLeft | Self::HairBackRight | Self::HairBackCenter, BodySide::Left) => {
                Self::HairBackLeft
            }
            (Self::HairBack | Self::HairBackLeft | Self::HairBackRight | Self::HairBackCenter, BodySide::Right) => {
                Self::HairBackRight
            }
            (Self::HairBack | Self::HairBackLeft | Self::HairBackRight | Self::HairBackCenter, BodySide::Center) => {
                Self::HairBackCenter
            }
            (Self::HairFront | Self::HairFrontLeft | Self::HairFrontRight | Self::HairFrontCenter, BodySide::Left) => {
                Self::HairFrontLeft
            }
            (Self::HairFront | Self::HairFrontLeft | Self::HairFrontRight | Self::HairFrontCenter, BodySide::Right) => {
                Self::HairFrontRight
            }
            (Self::HairFront | Self::HairFrontLeft | Self::HairFrontRight | Self::HairFrontCenter, BodySide::Center) => {
                Self::HairFrontCenter
            }
            (Self::HairSide | Self::HairSideLeft | Self::HairSideRight, BodySide::Left) => {
                Self::HairSideLeft
            }
            (Self::HairSide | Self::HairSideLeft | Self::HairSideRight, BodySide::Right) => {
                Self::HairSideRight
            }
            (Self::HairSide | Self::HairSideLeft | Self::HairSideRight, BodySide::Center) => {
                Self::HairSide
            }
            (Self::HairSideInner | Self::HairSideInnerLeft | Self::HairSideInnerRight, BodySide::Left) => {
                Self::HairSideInnerLeft
            }
            (Self::HairSideInner | Self::HairSideInnerLeft | Self::HairSideInnerRight, BodySide::Right) => {
                Self::HairSideInnerRight
            }
            (Self::HairSideInner | Self::HairSideInnerLeft | Self::HairSideInnerRight, BodySide::Center) => {
                Self::HairSideInner
            }
            (Self::HairSideOuter | Self::HairSideOuterLeft | Self::HairSideOuterRight, BodySide::Left) => {
                Self::HairSideOuterLeft
            }
            (Self::HairSideOuter | Self::HairSideOuterLeft | Self::HairSideOuterRight, BodySide::Right) => {
                Self::HairSideOuterRight
            }
            (Self::HairSideOuter | Self::HairSideOuterLeft | Self::HairSideOuterRight, BodySide::Center) => {
                Self::HairSideOuter
            }
            (Self::Ear | Self::EarLeft | Self::EarRight, BodySide::Left) => Self::EarLeft,
            (Self::Ear | Self::EarLeft | Self::EarRight, BodySide::Right) => Self::EarRight,
            (Self::Ear | Self::EarLeft | Self::EarRight, BodySide::Center) => Self::Ear,
            (Self::Eyebrow | Self::EyebrowLeft | Self::EyebrowRight, BodySide::Left) => {
                Self::EyebrowLeft
            }
            (Self::Eyebrow | Self::EyebrowLeft | Self::EyebrowRight, BodySide::Right) => {
                Self::EyebrowRight
            }
            (Self::Eyebrow | Self::EyebrowLeft | Self::EyebrowRight, BodySide::Center) => {
                Self::Eyebrow
            }
            (Self::EyeWhite | Self::EyeWhiteLeft | Self::EyeWhiteRight, BodySide::Left) => {
                Self::EyeWhiteLeft
            }
            (Self::EyeWhite | Self::EyeWhiteLeft | Self::EyeWhiteRight, BodySide::Right) => {
                Self::EyeWhiteRight
            }
            (Self::EyeWhite | Self::EyeWhiteLeft | Self::EyeWhiteRight, BodySide::Center) => {
                Self::EyeWhite
            }
            (Self::EyeScleraShadow | Self::EyeScleraShadowLeft | Self::EyeScleraShadowRight, BodySide::Left) => {
                Self::EyeScleraShadowLeft
            }
            (Self::EyeScleraShadow | Self::EyeScleraShadowLeft | Self::EyeScleraShadowRight, BodySide::Right) => {
                Self::EyeScleraShadowRight
            }
            (Self::EyeScleraShadow | Self::EyeScleraShadowLeft | Self::EyeScleraShadowRight, BodySide::Center) => {
                Self::EyeScleraShadow
            }
            (Self::EyeIris | Self::EyeIrisLeft | Self::EyeIrisRight, BodySide::Left) => {
                Self::EyeIrisLeft
            }
            (Self::EyeIris | Self::EyeIrisLeft | Self::EyeIrisRight, BodySide::Right) => {
                Self::EyeIrisRight
            }
            (Self::EyeIris | Self::EyeIrisLeft | Self::EyeIrisRight, BodySide::Center) => {
                Self::EyeIris
            }
            (Self::EyePupil | Self::EyePupilLeft | Self::EyePupilRight, BodySide::Left) => {
                Self::EyePupilLeft
            }
            (Self::EyePupil | Self::EyePupilLeft | Self::EyePupilRight, BodySide::Right) => {
                Self::EyePupilRight
            }
            (Self::EyePupil | Self::EyePupilLeft | Self::EyePupilRight, BodySide::Center) => {
                Self::EyePupil
            }
            (
                Self::EyeHighlight | Self::EyeHighlightLeft | Self::EyeHighlightRight,
                BodySide::Left,
            ) => Self::EyeHighlightLeft,
            (
                Self::EyeHighlight | Self::EyeHighlightLeft | Self::EyeHighlightRight,
                BodySide::Right,
            ) => Self::EyeHighlightRight,
            (
                Self::EyeHighlight | Self::EyeHighlightLeft | Self::EyeHighlightRight,
                BodySide::Center,
            ) => Self::EyeHighlight,
            (Self::EyeLash | Self::EyeLashLeft | Self::EyeLashRight, BodySide::Left) => {
                Self::EyeLashLeft
            }
            (Self::EyeLash | Self::EyeLashLeft | Self::EyeLashRight, BodySide::Right) => {
                Self::EyeLashRight
            }
            (Self::EyeLash | Self::EyeLashLeft | Self::EyeLashRight, BodySide::Center) => {
                Self::EyeLash
            }
            (Self::EyeLashLower | Self::EyeLashLowerLeft | Self::EyeLashLowerRight, BodySide::Left) => {
                Self::EyeLashLowerLeft
            }
            (Self::EyeLashLower | Self::EyeLashLowerLeft | Self::EyeLashLowerRight, BodySide::Right) => {
                Self::EyeLashLowerRight
            }
            (Self::EyeLashLower | Self::EyeLashLowerLeft | Self::EyeLashLowerRight, BodySide::Center) => {
                Self::EyeLashLower
            }
            (Self::EyelidSkinUpper | Self::EyelidSkinUpperLeft | Self::EyelidSkinUpperRight, BodySide::Left) => {
                Self::EyelidSkinUpperLeft
            }
            (Self::EyelidSkinUpper | Self::EyelidSkinUpperLeft | Self::EyelidSkinUpperRight, BodySide::Right) => {
                Self::EyelidSkinUpperRight
            }
            (Self::EyelidSkinUpper | Self::EyelidSkinUpperLeft | Self::EyelidSkinUpperRight, BodySide::Center) => {
                Self::EyelidSkinUpper
            }
            (Self::EyelidSkinLower | Self::EyelidSkinLowerLeft | Self::EyelidSkinLowerRight, BodySide::Left) => {
                Self::EyelidSkinLowerLeft
            }
            (Self::EyelidSkinLower | Self::EyelidSkinLowerLeft | Self::EyelidSkinLowerRight, BodySide::Right) => {
                Self::EyelidSkinLowerRight
            }
            (Self::EyelidSkinLower | Self::EyelidSkinLowerLeft | Self::EyelidSkinLowerRight, BodySide::Center) => {
                Self::EyelidSkinLower
            }
            (Self::EyelidCrease | Self::EyelidCreaseLeft | Self::EyelidCreaseRight, BodySide::Left) => {
                Self::EyelidCreaseLeft
            }
            (Self::EyelidCrease | Self::EyelidCreaseLeft | Self::EyelidCreaseRight, BodySide::Right) => {
                Self::EyelidCreaseRight
            }
            (Self::EyelidCrease | Self::EyelidCreaseLeft | Self::EyelidCreaseRight, BodySide::Center) => {
                Self::EyelidCrease
            }
            (Self::ShoulderCap | Self::ShoulderCapLeft | Self::ShoulderCapRight, BodySide::Left) => {
                Self::ShoulderCapLeft
            }
            (Self::ShoulderCap | Self::ShoulderCapLeft | Self::ShoulderCapRight, BodySide::Right) => {
                Self::ShoulderCapRight
            }
            (Self::ShoulderCap | Self::ShoulderCapLeft | Self::ShoulderCapRight, BodySide::Center) => {
                Self::ShoulderCap
            }
            (Self::ArmUpper | Self::ArmUpperLeft | Self::ArmUpperRight, BodySide::Left) => {
                Self::ArmUpperLeft
            }
            (Self::ArmUpper | Self::ArmUpperLeft | Self::ArmUpperRight, BodySide::Right) => {
                Self::ArmUpperRight
            }
            (Self::ArmUpper | Self::ArmUpperLeft | Self::ArmUpperRight, BodySide::Center) => {
                Self::ArmUpper
            }
            (Self::ArmForearm | Self::ArmForearmLeft | Self::ArmForearmRight, BodySide::Left) => {
                Self::ArmForearmLeft
            }
            (Self::ArmForearm | Self::ArmForearmLeft | Self::ArmForearmRight, BodySide::Right) => {
                Self::ArmForearmRight
            }
            (
                Self::ArmForearm | Self::ArmForearmLeft | Self::ArmForearmRight,
                BodySide::Center,
            ) => Self::ArmForearm,
            (Self::SleeveCuff | Self::SleeveCuffLeft | Self::SleeveCuffRight, BodySide::Left) => {
                Self::SleeveCuffLeft
            }
            (Self::SleeveCuff | Self::SleeveCuffLeft | Self::SleeveCuffRight, BodySide::Right) => {
                Self::SleeveCuffRight
            }
            (Self::SleeveCuff | Self::SleeveCuffLeft | Self::SleeveCuffRight, BodySide::Center) => {
                Self::SleeveCuff
            }
            (Self::ArmWrist | Self::ArmWristLeft | Self::ArmWristRight, BodySide::Left) => {
                Self::ArmWristLeft
            }
            (Self::ArmWrist | Self::ArmWristLeft | Self::ArmWristRight, BodySide::Right) => {
                Self::ArmWristRight
            }
            (Self::ArmWrist | Self::ArmWristLeft | Self::ArmWristRight, BodySide::Center) => {
                Self::ArmWrist
            }
            (Self::Hand | Self::HandLeft | Self::HandRight, BodySide::Left) => Self::HandLeft,
            (Self::Hand | Self::HandLeft | Self::HandRight, BodySide::Right) => Self::HandRight,
            (Self::Hand | Self::HandLeft | Self::HandRight, BodySide::Center) => Self::Hand,
            (Self::HandGestureSlot { slot_index, .. }, s) => Self::HandGestureSlot {
                side: s,
                slot_index,
            },
            _ => self,
        }
    }

    pub fn is_shoulder_cap(self) -> bool {
        matches!(
            self,
            Self::ShoulderCap | Self::ShoulderCapLeft | Self::ShoulderCapRight
        )
    }

    pub fn is_arm_upper(self) -> bool {
        matches!(self, Self::ArmUpper | Self::ArmUpperLeft | Self::ArmUpperRight)
    }

    pub fn is_arm_forearm(self) -> bool {
        matches!(
            self,
            Self::ArmForearm | Self::ArmForearmLeft | Self::ArmForearmRight
        )
    }

    pub fn is_sleeve_cuff(self) -> bool {
        matches!(
            self,
            Self::SleeveCuff | Self::SleeveCuffLeft | Self::SleeveCuffRight
        )
    }

    pub fn is_arm_wrist(self) -> bool {
        matches!(self, Self::ArmWrist | Self::ArmWristLeft | Self::ArmWristRight)
    }

    pub fn is_hand(self) -> bool {
        matches!(
            self,
            Self::Hand | Self::HandLeft | Self::HandRight | Self::HandGestureSlot { .. }
        )
    }

    pub fn is_arm(self) -> bool {
        self.is_shoulder_cap()
            || self.is_arm_upper()
            || self.is_arm_forearm()
            || self.is_sleeve_cuff()
            || self.is_arm_wrist()
            || self.is_hand()
    }

    pub fn is_skirt(self) -> bool {
        matches!(self, Self::Skirt)
    }

    pub fn is_eye_white(self) -> bool {
        matches!(self, Self::EyeWhite | Self::EyeWhiteLeft | Self::EyeWhiteRight)
    }

    pub fn is_eye_sclera_shadow(self) -> bool {
        matches!(
            self,
            Self::EyeScleraShadow | Self::EyeScleraShadowLeft | Self::EyeScleraShadowRight
        )
    }

    pub fn is_eye_iris(self) -> bool {
        matches!(self, Self::EyeIris | Self::EyeIrisLeft | Self::EyeIrisRight)
    }

    pub fn is_eye_pupil(self) -> bool {
        matches!(self, Self::EyePupil | Self::EyePupilLeft | Self::EyePupilRight)
    }

    pub fn is_eye_highlight(self) -> bool {
        matches!(
            self,
            Self::EyeHighlight | Self::EyeHighlightLeft | Self::EyeHighlightRight
        )
    }

    pub fn is_eye_lash(self) -> bool {
        matches!(
            self,
            Self::EyeLash
                | Self::EyeLashLeft
                | Self::EyeLashRight
                | Self::EyeLashLower
                | Self::EyeLashLowerLeft
                | Self::EyeLashLowerRight
        )
    }

    pub fn is_eyelid_skin(self) -> bool {
        matches!(
            self,
            Self::EyelidSkinUpper
                | Self::EyelidSkinUpperLeft
                | Self::EyelidSkinUpperRight
                | Self::EyelidSkinLower
                | Self::EyelidSkinLowerLeft
                | Self::EyelidSkinLowerRight
        )
    }

    pub fn is_eyelid_crease(self) -> bool {
        matches!(
            self,
            Self::EyelidCrease | Self::EyelidCreaseLeft | Self::EyelidCreaseRight
        )
    }

    pub fn is_eyebrow(self) -> bool {
        matches!(self, Self::Eyebrow | Self::EyebrowLeft | Self::EyebrowRight)
    }

    pub fn is_hair_front(self) -> bool {
        matches!(
            self,
            Self::HairFront
                | Self::HairFrontCenter
                | Self::HairFrontLeft
                | Self::HairFrontRight
                | Self::Ahoge
        )
    }

    pub fn is_hair_side(self) -> bool {
        matches!(
            self,
            Self::HairSide
                | Self::HairSideLeft
                | Self::HairSideRight
                | Self::HairSideInner
                | Self::HairSideInnerLeft
                | Self::HairSideInnerRight
                | Self::HairSideOuter
                | Self::HairSideOuterLeft
                | Self::HairSideOuterRight
        )
    }

    pub fn is_hair_back(self) -> bool {
        matches!(
            self,
            Self::HairBack | Self::HairBackLeft | Self::HairBackCenter | Self::HairBackRight
        )
    }

    pub fn is_ear(self) -> bool {
        matches!(self, Self::Ear | Self::EarLeft | Self::EarRight)
    }

    pub fn is_mouth_skin(self) -> bool {
        matches!(self, Self::MouthUpperSkin | Self::MouthLowerSkin)
    }

    pub fn is_teeth(self) -> bool {
        matches!(self, Self::Teeth | Self::TeethUpper | Self::TeethLower)
    }

    pub fn is_shadow_multiply(self) -> bool {
        matches!(self, Self::HairShadow | Self::NeckShadow) || self.is_eye_sclera_shadow()
    }

    pub fn is_known(self) -> bool {
        !matches!(self, Self::Unknown)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub folder_path: Vec<String>,
    /// `[left, top, right, bottom]` 画布像素坐标
    pub bounds: [i32; 4],
    pub opacity: f32,
    pub visible: bool,
    pub clipping: bool,
    #[serde(default)]
    pub clip_base_id: Option<String>,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub semantic: SemanticPart,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub source_layer_id: Option<u32>,
}

// ============================================================================
// 实体 1 & 2：CanvasMeta & TextureAsset
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasMeta {
    pub width: u32,
    pub height: u32,
    /// Pixels per world unit（默认 100.0）
    #[serde(default = "default_ppu")]
    pub ppu: f32,
    /// 画布中心锚点（像素坐标）
    pub origin: Point2,
}

fn default_ppu() -> f32 {
    100.0
}

impl CanvasMeta {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            ppu: 100.0,
            origin: [width as f32 * 0.5, height as f32 * 0.5],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextureAsset {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// PNG 编码字节（在 `.soulrig` 容器中被提取为独立纹理块；JSON 模式下自动 Base64 编解码）
    #[serde(default, skip_serializing_if = "Vec::is_empty", with = "serde_bytes_b64")]
    pub png_bytes: Vec<u8>,
}

// ============================================================================
// 实体 3：ParameterDef
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParameterDef {
    pub id: String,
    pub name: String,
    pub min: f32,
    pub default: f32,
    pub max: f32,
    #[serde(default)]
    pub repeat: bool,
    #[serde(default)]
    pub group: String,
}

impl ParameterDef {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        min: f32,
        default: f32,
        max: f32,
        group: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            min,
            default,
            max,
            repeat: false,
            group: group.into(),
        }
    }

    pub fn clamp(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return if self.default.is_finite() {
                self.default
            } else {
                0.0
            };
        }
        let lo = self.min.min(self.max);
        let hi = self.min.max(self.max);
        if self.repeat && hi > lo {
            let span = hi - lo;
            let mut v = (value - lo) % span;
            if v < 0.0 {
                v += span;
            }
            lo + v
        } else {
            value.clamp(lo, hi)
        }
    }
}

// ============================================================================
// 稀疏 N 轴多线性插值 KeyGrid<T> & BlendBinding<T> (含 BlendLimit)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyGridEntry<T> {
    /// 每个轴上的格点下标，长度与 `KeyGrid::param_ids.len()` 相等
    pub coords: Vec<usize>,
    pub value: T,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyGrid<T> {
    #[serde(default)]
    pub param_ids: Vec<String>,
    /// 每个参数轴已排序的 key 值数组
    #[serde(default)]
    pub axes: Vec<Vec<f32>>,
    #[serde(default)]
    pub entries: Vec<KeyGridEntry<T>>,
}

impl<T> Default for KeyGrid<T> {
    fn default() -> Self {
        Self {
            param_ids: Vec::new(),
            axes: Vec::new(),
            entries: Vec::new(),
        }
    }
}

impl<T: Clone> KeyGrid<T> {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.param_ids.is_empty() || self.entries.is_empty()
    }

    pub fn new(param_ids: Vec<String>, axes: Vec<Vec<f32>>) -> Self {
        Self {
            param_ids,
            axes,
            entries: Vec::new(),
        }
    }

    pub fn insert(&mut self, coords: Vec<usize>, value: T) {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.coords == coords) {
            existing.value = value;
        } else {
            self.entries.push(KeyGridEntry { coords, value });
        }
    }

    /// 查找指定格点；若稀疏缺失则回退至曼哈顿距离最近的格点，最后回退 `fallback`。
    fn lookup_or_nearest<'a>(&'a self, coords: &[usize], fallback: &'a T) -> &'a T {
        if let Some(hit) = self.entries.iter().find(|e| e.coords.as_slice() == coords) {
            return &hit.value;
        }
        let mut best: Option<(usize, &'a T)> = None;
        for entry in &self.entries {
            if entry.coords.len() != coords.len() {
                continue;
            }
            let dist: usize = entry
                .coords
                .iter()
                .zip(coords.iter())
                .map(|(&a, &b)| a.abs_diff(b))
                .sum();
            match best {
                None => best = Some((dist, &entry.value)),
                Some((best_d, _)) if dist < best_d => best = Some((dist, &entry.value)),
                _ => {}
            }
        }
        best.map(|(_, v)| v).unwrap_or(fallback)
    }

    /// 稀疏 N 轴多线性插值求值（支持 1D / 2D / 3D / 任意 N 轴，零 panic）。
    pub fn sample<F>(
        &self,
        params: &HashMap<String, f32>,
        default_params: &HashMap<String, f32>,
        fallback: &T,
        lerp: F,
    ) -> T
    where
        F: Fn(&T, &T, f32) -> T,
    {
        if self.is_empty() || self.param_ids.len() != self.axes.len() {
            return fallback.clone();
        }
        let dims = self.param_ids.len();
        // 对每个维度定位 bracketing index (i0, i1) 与插值权重 t ∈ [0, 1]
        let mut brackets: Vec<(usize, usize, f32)> = Vec::with_capacity(dims);
        for d in 0..dims {
            let axis = &self.axes[d];
            if axis.is_empty() {
                return fallback.clone();
            }
            let pid = &self.param_ids[d];
            let val = params
                .get(pid)
                .copied()
                .or_else(|| default_params.get(pid).copied())
                .unwrap_or(axis[0]);
            if axis.len() == 1 || val <= axis[0] {
                brackets.push((0, 0, 0.0));
            } else if val >= axis[axis.len() - 1] {
                let last = axis.len() - 1;
                brackets.push((last, last, 0.0));
            } else {
                let mut i0 = 0usize;
                for idx in 0..(axis.len() - 1) {
                    if val >= axis[idx] && val <= axis[idx + 1] {
                        i0 = idx;
                        break;
                    }
                }
                let i1 = i0 + 1;
                let span = (axis[i1] - axis[i0]).abs();
                let t = if span > 1e-6 {
                    ((val - axis[i0]) / (axis[i1] - axis[i0])).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                brackets.push((i0, i1, t));
            }
        }

        // 维度过多时保护性限制到 12 维以内（实际 1..4 维）
        let active_dims: Vec<usize> = (0..dims)
            .filter(|&d| brackets[d].0 != brackets[d].1 && brackets[d].2 > 0.0)
            .take(12)
            .collect();

        if active_dims.is_empty() {
            let coords: Vec<usize> = brackets.iter().map(|&(i0, _, _)| i0).collect();
            return self.lookup_or_nearest(&coords, fallback).clone();
        }

        // 收集超立方体 2^k 顶点
        let k = active_dims.len();
        let corner_count = 1usize << k;
        let mut vals: Vec<T> = Vec::with_capacity(corner_count);
        let mut coords = vec![0usize; dims];
        for corner in 0..corner_count {
            for d in 0..dims {
                coords[d] = brackets[d].0;
            }
            for (bit, &d) in active_dims.iter().enumerate() {
                if (corner & (1 << bit)) != 0 {
                    coords[d] = brackets[d].1;
                }
            }
            vals.push(self.lookup_or_nearest(&coords, fallback).clone());
        }

        // 逐维折叠多线性插值
        for (bit, &d) in active_dims.iter().enumerate() {
            let t = brackets[d].2;
            let stride = 1usize << bit;
            let mut next = Vec::with_capacity(vals.len() / 2);
            let mut i = 0;
            while i < vals.len() {
                next.push(lerp(&vals[i], &vals[i + 1], t));
                i += 2;
            }
            let _ = stride;
            vals = next;
        }
        vals.into_iter().next().unwrap_or_else(|| fallback.clone())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BlendLimit {
    pub min: f32,
    pub max: f32,
}

impl Default for BlendLimit {
    fn default() -> Self {
        Self { min: 0.0, max: 1.0 }
    }
}

impl BlendLimit {
    pub fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// 上下界都是有限数，且 `min <= max`。
    pub fn is_valid(self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min <= self.max
    }

    /// 把权重夹进限位。任何输入都不 panic：
    /// - 上下界写反（`min > max`）时先交换；
    /// - 上下界不是有限数时退回默认的 `0..=1`；
    /// - 权重不是有限数时取下界。
    ///
    /// `f32::clamp` 在 `min > max` 或任一界为 NaN 时会 panic，而 `.soulrig` 里的限位来自文件，不能信任。
    pub fn clamp(self, weight: f32) -> f32 {
        let (mut lo, mut hi) = if self.min.is_finite() && self.max.is_finite() {
            (self.min, self.max)
        } else {
            (0.0, 1.0)
        };
        if lo > hi {
            std::mem::swap(&mut lo, &mut hi);
        }
        if !weight.is_finite() {
            return lo;
        }
        weight.clamp(lo, hi)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlendBinding<T> {
    pub id: String,
    pub param_id: String,
    /// 权重为 0 时的参数基准值
    pub ref_value: f32,
    /// 权重为 1 时的参数峰值
    pub peak_value: f32,
    #[serde(default)]
    pub limit: BlendLimit,
    /// 当权重 = 1.0 时叠加的线性增量（乘以 `w`）
    pub delta: T,
    /// 可选对称二次项增量（乘以 `w * w`，用于物理左右摆动的精确对称圆弧收起补偿，向后兼容）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quad_delta: Option<T>,
}

impl<T> BlendBinding<T> {
    pub fn evaluate_weight(
        &self,
        params: &HashMap<String, f32>,
        default_params: &HashMap<String, f32>,
    ) -> f32 {
        let span = self.peak_value - self.ref_value;
        if span.abs() < 1e-6 {
            return 0.0;
        }
        let val = params
            .get(&self.param_id)
            .copied()
            .or_else(|| default_params.get(&self.param_id).copied())
            .unwrap_or(self.ref_value);
        let raw = (val - self.ref_value) / span;
        self.limit.clamp(raw)
    }
}

// ============================================================================
// 实体 4：DeformerNode（扁平拓扑排序 Warp / Rotation）
// ============================================================================

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RotationPose {
    pub origin_offset: Point2,
    pub angle_deg: f32,
    pub scale: [f32; 2],
}

impl Default for RotationPose {
    fn default() -> Self {
        Self {
            origin_offset: [0.0, 0.0],
            angle_deg: 0.0,
            scale: [1.0, 1.0],
        }
    }
}

impl RotationPose {
    pub fn lerp(a: &Self, b: &Self, t: f32) -> Self {
        Self {
            origin_offset: [
                a.origin_offset[0] + (b.origin_offset[0] - a.origin_offset[0]) * t,
                a.origin_offset[1] + (b.origin_offset[1] - a.origin_offset[1]) * t,
            ],
            angle_deg: a.angle_deg + (b.angle_deg - a.angle_deg) * t,
            scale: [
                a.scale[0] + (b.scale[0] - a.scale[0]) * t,
                a.scale[1] + (b.scale[1] - a.scale[1]) * t,
            ],
        }
    }

    pub fn add_weighted(&mut self, delta: &Self, weight: f32) {
        self.origin_offset[0] += delta.origin_offset[0] * weight;
        self.origin_offset[1] += delta.origin_offset[1] * weight;
        self.angle_deg += delta.angle_deg * weight;
        self.scale[0] += delta.scale[0] * weight;
        self.scale[1] += delta.scale[1] * weight;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeformerKind {
    Warp {
        cols: usize,
        rows: usize,
        /// `cols * rows` 行主序控制点（画布像素坐标）
        rest_points: Vec<Point2>,
        #[serde(default)]
        key_grid: KeyGrid<Vec<Point2>>,
        #[serde(default)]
        blend_bindings: Vec<BlendBinding<Vec<Point2>>>,
    },
    Rotation {
        rest_origin: Point2,
        rest_angle_deg: f32,
        rest_scale: [f32; 2],
        #[serde(default)]
        key_grid: KeyGrid<RotationPose>,
        #[serde(default)]
        blend_bindings: Vec<BlendBinding<RotationPose>>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeformerNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub depth: usize,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub kind: DeformerKind,
}

fn default_true() -> bool {
    true
}

// ============================================================================
// 实体 5：ArtMesh
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtMesh {
    pub id: String,
    pub name: String,
    pub texture_id: String,
    #[serde(default)]
    pub parent_deformer_id: Option<String>,
    #[serde(default)]
    pub render_group_id: Option<String>,
    #[serde(default)]
    pub semantic: SemanticPart,
    /// 画布像素坐标系下的休息位顶点
    pub positions: Vec<Point2>,
    /// 对应 `texture_id` 的归一化纹理坐标 `[0..1, 0..1]`
    pub uvs: Vec<Point2>,
    /// 三角形索引列表（长度必为 3 的倍数）
    pub indices: Vec<u32>,
    #[serde(default)]
    pub key_grid: KeyGrid<Vec<Point2>>,
    #[serde(default)]
    pub blend_bindings: Vec<BlendBinding<Vec<Point2>>>,
    pub draw_order: i32,
    #[serde(default)]
    pub draw_order_grid: Option<KeyGrid<f32>>,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default)]
    pub opacity_grid: Option<KeyGrid<f32>>,
    #[serde(default = "default_white")]
    pub multiply_color: [f32; 4],
    #[serde(default = "default_black_zero")]
    pub screen_color: [f32; 4],
    #[serde(default)]
    pub blend_mode: BlendMode,
    /// 作为 Alpha Coverage 柔边遮罩的 ArtMesh ID 列表
    #[serde(default)]
    pub mask_meshes: Vec<String>,
    #[serde(default)]
    pub invert_mask: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    /// 可选 2D 对偶复数蒙皮绑定（关节零撕裂，向后兼容旧版 `.soulrig`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_binding: Option<crate::skinning::SkinBinding>,
}

fn default_one() -> f32 {
    1.0
}

fn default_white() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_black_zero() -> [f32; 4] {
    [0.0, 0.0, 0.0, 0.0]
}

// ============================================================================
// 实体 6：RenderGroup
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RenderGroupMode {
    #[default]
    PassThrough,
    Isolated,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mode: RenderGroupMode,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default = "default_white")]
    pub multiply_color: [f32; 4],
    #[serde(default = "default_black_zero")]
    pub screen_color: [f32; 4],
    pub draw_order: i32,
    #[serde(default)]
    pub mask_meshes: Vec<String>,
    #[serde(default)]
    pub invert_mask: bool,
}

// ============================================================================
// 实体 7：PhysicsGroup（Cubism 语义多段链式摆锤）
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicsInputType {
    X,
    Y,
    Angle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicsOutputType {
    Angle,
    X,
    Y,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsInput {
    pub param_id: String,
    pub weight: f32,
    pub input_type: PhysicsInputType,
    #[serde(default)]
    pub reflect: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsOutput {
    pub param_id: String,
    pub vertex_index: usize,
    pub scale: f32,
    pub weight: f32,
    pub output_type: PhysicsOutputType,
    #[serde(default)]
    pub reflect: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsParticle {
    /// 柔韧活动度（0..2）
    pub mobility: f32,
    /// 延迟系数（越大越柔和滞后）
    pub delay: f32,
    /// 响应加速度倍率
    pub acceleration: f32,
    /// 与上一质点之间的定长摆杆半径（像素）
    pub radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsGroup {
    pub id: String,
    pub name: String,
    /// 重力方向向量（画布坐标下默认 `[0.0, 1.0]` 向下）
    pub gravity: [f32; 2],
    /// 基础风力向量
    #[serde(default)]
    pub wind: [f32; 2],
    /// 空气阻尼系数（每秒衰减率，典型 3.0..10.0）
    #[serde(default = "default_damping")]
    pub damping: f32,
    /// 锚点在画布中的参考位置（用于调试可视化）
    #[serde(default)]
    pub anchor_canvas: Point2,
    #[serde(default)]
    pub inputs: Vec<PhysicsInput>,
    #[serde(default)]
    pub outputs: Vec<PhysicsOutput>,
    #[serde(default)]
    pub particles: Vec<PhysicsParticle>,
    /// 单节最大偏转角限位（弧度，默认 `1.15` ≈ 66°，防高速甩动爆震穿透）
    #[serde(default = "default_max_angle_rad")]
    pub max_angle_rad: f32,
    /// Y 轴弹性弹跳刚度（默认 `0.0` 向后兼容旧资产；`> 0` 启用真实垂直弹跳谐振）
    #[serde(default)]
    pub y_bounce_stiffness: f32,
    /// Y 轴弹跳阻尼系数（默认 `7.0`）
    #[serde(default = "default_y_bounce_damping")]
    pub y_bounce_damping: f32,
}

fn default_damping() -> f32 {
    5.5
}

fn default_max_angle_rad() -> f32 {
    1.15
}

fn default_y_bounce_damping() -> f32 {
    7.0
}

// ============================================================================
// 实体 8：ExpressionDef & BehaviorConfig
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionBlend {
    #[default]
    Add,
    Multiply,
    Overwrite,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpressionParam {
    pub param_id: String,
    pub value: f32,
    #[serde(default)]
    pub blend: ExpressionBlend,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpressionDef {
    pub id: String,
    pub name: String,
    #[serde(default = "default_fade")]
    pub fade_in_sec: f32,
    #[serde(default = "default_fade")]
    pub fade_out_sec: f32,
    #[serde(default)]
    pub params: Vec<ExpressionParam>,
}

fn default_fade() -> f32 {
    0.25
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BehaviorConfig {
    pub blink_enabled: bool,
    pub blink_min_interval_sec: f32,
    pub blink_max_interval_sec: f32,
    pub blink_closing_sec: f32,
    pub blink_closed_sec: f32,
    pub blink_opening_sec: f32,
    pub breath_enabled: bool,
    pub breath_period_sec: f32,
    pub gaze_follow_enabled: bool,
    pub gaze_smooth_speed: f32,
    pub head_follow_speed: f32,
    pub body_follow_speed: f32,
    pub lip_sync_gain: f32,
    pub lip_sync_noise_gate: f32,
    pub lip_sync_attack: f32,
    pub lip_sync_release: f32,
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            blink_enabled: true,
            blink_min_interval_sec: 2.6,
            blink_max_interval_sec: 5.8,
            blink_closing_sec: 0.065,
            blink_closed_sec: 0.045,
            blink_opening_sec: 0.11,
            breath_enabled: true,
            breath_period_sec: 3.6,
            gaze_follow_enabled: true,
            gaze_smooth_speed: 14.0,
            head_follow_speed: 6.5,
            body_follow_speed: 3.2,
            lip_sync_gain: 4.5,
            lip_sync_noise_gate: 0.015,
            lip_sync_attack: 26.0,
            lip_sync_release: 11.0,
        }
    }
}

// ============================================================================
// 顶层文档 SoulRigDocument
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoulRigDocument {
    #[serde(default = "default_schema_version")]
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub canvas: CanvasMeta,
    #[serde(default)]
    pub textures: Vec<TextureAsset>,
    #[serde(default)]
    pub parameters: Vec<ParameterDef>,
    #[serde(default)]
    pub deformers: Vec<DeformerNode>,
    #[serde(default)]
    pub meshes: Vec<ArtMesh>,
    #[serde(default)]
    pub render_groups: Vec<RenderGroup>,
    #[serde(default)]
    pub physics_groups: Vec<PhysicsGroup>,
    #[serde(default)]
    pub expressions: Vec<ExpressionDef>,
    #[serde(default)]
    pub behavior: BehaviorConfig,
    #[serde(default)]
    pub layers: Vec<LayerMeta>,
    /// 可选 2-Bone Analytical Soft-IK 链定义（向后兼容旧版 `.soulrig`）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ik_chains: Vec<crate::ik::IkChainDef>,
    #[serde(default)]
    pub metadata: BTreeMap<String, serde_json::Value>,
}

fn default_schema_version() -> String {
    SOULRIG_SCHEMA_VERSION.to_string()
}

impl SoulRigDocument {
    pub fn default_param_map(&self) -> HashMap<String, f32> {
        self.parameters
            .iter()
            .map(|p| (p.id.clone(), p.default))
            .collect()
    }

    pub fn parameter_def(&self, id: &str) -> Option<&ParameterDef> {
        self.parameters.iter().find(|p| p.id == id)
    }

    pub fn mesh_by_id(&self, id: &str) -> Option<&ArtMesh> {
        self.meshes.iter().find(|m| m.id == id)
    }

    pub fn texture_by_id(&self, id: &str) -> Option<&TextureAsset> {
        self.textures.iter().find(|t| t.id == id)
    }

    /// 校验文档结构完整性（抵御损坏/恶意篡改 JSON 导致的越界索引、整数溢出或 GPU UB）。
    pub fn validate(&self) -> crate::Result<()> {
        if self.canvas.width == 0 || self.canvas.height == 0 {
            return Err(crate::RigError::Container(format!(
                "invalid canvas dimensions {}x{}",
                self.canvas.width, self.canvas.height
            )));
        }

        let check_limits = |owner: &str, id: &str, limits: &mut dyn Iterator<Item = (&str, BlendLimit)>| {
            for (binding_id, limit) in limits {
                if !limit.is_valid() {
                    return Err(crate::RigError::Container(format!(
                        "{owner} '{id}' blend binding '{binding_id}' has invalid limit {}..{} (need finite min <= max)",
                        limit.min, limit.max
                    )));
                }
            }
            Ok(())
        };
        for def in &self.deformers {
            match &def.kind {
                DeformerKind::Warp { blend_bindings, .. } => check_limits(
                    "deformer",
                    &def.id,
                    &mut blend_bindings.iter().map(|b| (b.id.as_str(), b.limit)),
                )?,
                DeformerKind::Rotation { blend_bindings, .. } => check_limits(
                    "deformer",
                    &def.id,
                    &mut blend_bindings.iter().map(|b| (b.id.as_str(), b.limit)),
                )?,
            }
        }
        for mesh in &self.meshes {
            check_limits(
                "mesh",
                &mesh.id,
                &mut mesh.blend_bindings.iter().map(|b| (b.id.as_str(), b.limit)),
            )?;
        }

        for def in &self.deformers {
            if let DeformerKind::Warp {
                cols,
                rows,
                rest_points,
                key_grid,
                ..
            } = &def.kind
            {
                if *cols < 2 || *rows < 2 {
                    return Err(crate::RigError::Container(format!(
                        "warp deformer '{}' has invalid grid {}x{} (min 2x2)",
                        def.id, cols, rows
                    )));
                }
                let expected = cols.checked_mul(*rows).ok_or_else(|| {
                    crate::RigError::Container(format!(
                        "warp deformer '{}' grid {}x{} overflows usize",
                        def.id, cols, rows
                    ))
                })?;
                if rest_points.len() != expected {
                    return Err(crate::RigError::Container(format!(
                        "warp deformer '{}' rest_points len {} != {}x{}",
                        def.id,
                        rest_points.len(),
                        cols,
                        rows
                    )));
                }
                for entry in &key_grid.entries {
                    if entry.value.len() != expected {
                        return Err(crate::RigError::Container(format!(
                            "warp deformer '{}' key_grid entry len {} != {}",
                            def.id,
                            entry.value.len(),
                            expected
                        )));
                    }
                }
            }
        }

        for mesh in &self.meshes {
            if mesh.positions.len() != mesh.uvs.len() {
                return Err(crate::RigError::Container(format!(
                    "mesh '{}' positions len {} != uvs len {}",
                    mesh.id,
                    mesh.positions.len(),
                    mesh.uvs.len()
                )));
            }
            if mesh.indices.len() % 3 != 0 {
                return Err(crate::RigError::Container(format!(
                    "mesh '{}' indices len {} is not a multiple of 3",
                    mesh.id,
                    mesh.indices.len()
                )));
            }
            let vlen = mesh.positions.len();
            for &idx in &mesh.indices {
                if (idx as usize) >= vlen {
                    return Err(crate::RigError::Container(format!(
                        "mesh '{}' index {} out of bounds (vertex count {})",
                        mesh.id, idx, vlen
                    )));
                }
            }
            if let Some(sb) = &mesh.skin_binding {
                if !sb.weights.is_empty() && sb.weights.len() != vlen {
                    return Err(crate::RigError::Container(format!(
                        "mesh '{}' skin_binding weights len {} != vertex count {}",
                        mesh.id,
                        sb.weights.len(),
                        vlen
                    )));
                }
                let b_len = sb.bones.len();
                for (vi, vw) in sb.weights.iter().enumerate() {
                    for &(bi, w) in &vw.influences {
                        if (bi as usize) >= b_len {
                            return Err(crate::RigError::Container(format!(
                                "mesh '{}' skin weight vertex {} references bone {} >= {}",
                                mesh.id, vi, bi, b_len
                            )));
                        }
                        if !w.is_finite() {
                            return Err(crate::RigError::Container(format!(
                                "mesh '{}' skin weight vertex {} has non-finite weight",
                                mesh.id, vi
                            )));
                        }
                    }
                }
            }
        }

        Ok(())
    }
}

/// 便捷工具：插值两个点阵
pub fn lerp_point_vec(a: &[Point2], b: &[Point2], t: f32) -> Vec<Point2> {
    let n = a.len().min(b.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push([
            a[i][0] + (b[i][0] - a[i][0]) * t,
            a[i][1] + (b[i][1] - a[i][1]) * t,
        ]);
    }
    out
}

/// 便捷工具：按权重累加点阵增量
pub fn add_weighted_point_vec(dst: &mut [Point2], delta: &[Point2], weight: f32) {
    if weight.abs() < 1e-7 {
        return;
    }
    let n = dst.len().min(delta.len());
    for i in 0..n {
        dst[i][0] += delta[i][0] * weight;
        dst[i][1] += delta[i][1] * weight;
    }
}

#[cfg(test)]
mod blend_limit_tests {
    use super::*;

    #[test]
    fn clamp_never_panics_on_bad_limits() {
        // 上下界写反：先交换再夹
        assert_eq!(BlendLimit::new(1.0, 0.0).clamp(0.5), 0.5);
        assert_eq!(BlendLimit::new(1.0, 0.0).clamp(2.0), 1.0);
        // 非有限上下界：退回 0..=1
        assert_eq!(BlendLimit::new(f32::NAN, 1.0).clamp(0.3), 0.3);
        assert_eq!(BlendLimit::new(0.0, f32::INFINITY).clamp(5.0), 1.0);
        // 非有限权重：取下界
        assert_eq!(BlendLimit::new(0.2, 0.8).clamp(f32::NAN), 0.2);
        // 正常限位行为不变
        assert_eq!(BlendLimit::new(0.0, 1.0).clamp(-0.5), 0.0);
        assert_eq!(BlendLimit::new(0.0, 1.0).clamp(0.25), 0.25);
    }

    #[test]
    fn validate_rejects_invalid_blend_limits() {
        let mut doc = crate::create_demo_rig("limit-test", None).unwrap().0;
        assert!(doc.validate().is_ok());
        let mesh = doc.meshes.first_mut().expect("demo rig has meshes");
        mesh.blend_bindings.push(BlendBinding {
            id: "bad_limit".into(),
            param_id: "ParamAngleX".into(),
            ref_value: 0.0,
            peak_value: 30.0,
            limit: BlendLimit::new(1.0, 0.0),
            delta: vec![[0.0, 0.0]; mesh.positions.len()],
            quad_delta: None,
        });
        let err = doc.validate().expect_err("min > max must be rejected");
        assert!(format!("{err}").contains("bad_limit"), "{err}");
    }
}