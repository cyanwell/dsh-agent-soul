//! SoulRig Phase 2：纯 Rust 单图自动拆层与端云协同配准引擎 (`decompose.rs`)。
//!
//! 完整三阶段流水线（100% 原创 MIT 纯 Rust，零外部网络/重型运行时依赖）：
//! - **Stage 1**：安全尺寸校验 → 前景透明检测或边缘泛洪 Lab 软抠图 → 边缘颜色去溢净化 →
//!   动漫面部解剖定位 (`detect_anime_face_landmarks`)，兼容全身/半身露肩立绘与大头特写；
//! - **Stage 2**：生成 4 路定向云端补全提示词 (`build_cloud_inpaint_prompts`)，支持 `HybridCloud`
//!   消费云端 `face_clean`/`eyes_sclera_clean`/`mouth_open_ref`/`hair_back_clean` 或 `LocalFast` 本地修补；
//! - **Stage 3**：3 级金字塔 Sobel 梯度 NCC 亚像素刚性配准 (`align_auxiliary_to_source`) +
//!   低相关度自动拒收防重影 + Reinhard 局部色彩校准 + 零破坏高颜值 16–21 层 Cubism 标准分层提取 →
//!   写出标准 PSD 并直通 `auto_rig_from_layers` 产出完整 `SoulRigDocument`。

use std::collections::VecDeque;
use std::io::Cursor;

use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder, ImageReader, Rgba, RgbaImage, imageops};
use serde::{Deserialize, Serialize};

use crate::autorig::{AutoRigOptions, auto_rig_from_layers};
use crate::ir::{BlendMode, SoulRigDocument};
use crate::plugins::RigPluginHost;
use crate::psd::{PsdDocument, PsdLayer, psd_key_from_blend_mode, write_psd};
use crate::{Result, RigError};

/// 输入原图最大允许单边尺寸（像素，防图片解码 OOM 炸弹）
pub const MAX_DECOMPOSE_INPUT_DIM: u32 = 8192;
/// 输入原图最大允许像素总量（64M px）
pub const MAX_DECOMPOSE_INPUT_PIXELS: usize = 64_000_000;
/// 标准化拆层画布最大允许单边尺寸（像素）
pub const MAX_DECOMPOSE_TARGET_DIM: u32 = 2048;
/// 标准化拆层画布最小允许单边尺寸（像素）
pub const MIN_DECOMPOSE_TARGET_DIM: u32 = 128;
/// 云端补全图配准接受的最低 Sobel 梯度 NCC 阈值（低于此值拒收并回退本地修复器防重影）
pub const MIN_CLOUD_ALIGN_NCC: f32 = 0.25;

/// 安全浮点区间夹紧：自动防御动态上下界倒置（`lo > hi`）及非有限值导致的运行时 panic。
#[inline]
fn safe_clamp(val: f32, lo: f32, hi: f32) -> f32 {
    let lo = if lo.is_finite() { lo } else { 0.0 };
    let hi = if hi.is_finite() { hi.max(lo) } else { lo };
    if !val.is_finite() {
        return lo;
    }
    val.clamp(lo, hi)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DecomposeMode {
    IndustrialV3,
    #[default]
    HybridCloud,
    LocalFast,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimeFaceLandmarks {
    pub canvas_width: u32,
    pub canvas_height: u32,
    /// 前景紧致包围盒 `[x0, y0, x1, y1]`
    pub fg_bbox: [f32; 4],
    /// 含头发的头部包围盒 `[x0, y0, x1, y1]`
    pub head_bbox: [f32; 4],
    /// 脸颊至下巴的脸廓包围盒 `[x0, y0, x1, y1]`（严格切离颈肩）
    pub face_bbox: [f32; 4],
    /// 角色左眼框（正面观众视角右侧）`[x0, y0, x1, y1]`
    pub left_eye_box: [f32; 4],
    /// 角色右眼框（正面观众视角左侧）`[x0, y0, x1, y1]`
    pub right_eye_box: [f32; 4],
    /// 角色左瞳孔中心（画面右侧）`[cx, cy]`
    pub left_pupil: [f32; 2],
    /// 角色右瞳孔中心（画面左侧）`[cx, cy]`
    pub right_pupil: [f32; 2],
    /// 嘴巴中心 `[cx, cy]`
    pub mouth_center: [f32; 2],
    /// 嘴巴宽度（像素）
    pub mouth_width: f32,
    /// 颈部包围盒 `[x0, y0, x1, y1]`
    pub neck_box: [f32; 4],
    /// 肩线 Y 坐标
    pub shoulder_y: f32,
    /// 检测到的头侧异色发饰包围盒列表（如蓝紫晶蝶）
    #[serde(default)]
    pub accessory_boxes: Vec<[f32; 4]>,
}

impl AnimeFaceLandmarks {
    pub fn validate(&self) -> Result<()> {
        if self.canvas_width == 0 || self.canvas_height == 0 {
            return Err(RigError::AutoRig("landmarks canvas size must be positive".into()));
        }
        let cw = self.canvas_width as f32;
        let ch = self.canvas_height as f32;

        let check_box = |name: &str, b: [f32; 4]| -> Result<()> {
            if !b.iter().all(|v| v.is_finite()) {
                return Err(RigError::AutoRig(format!("landmarks.{name} has non-finite coords")));
            }
            if b[2] <= b[0] || b[3] <= b[1] {
                return Err(RigError::AutoRig(format!(
                    "landmarks.{name} has invalid dimensions {b:?}"
                )));
            }
            if b[0] < -cw * 0.2 || b[2] > cw * 1.2 || b[1] < -ch * 0.2 || b[3] > ch * 1.2 {
                return Err(RigError::AutoRig(format!(
                    "landmarks.{name} out of canvas bounds {b:?}"
                )));
            }
            Ok(())
        };

        check_box("fg_bbox", self.fg_bbox)?;
        check_box("head_bbox", self.head_bbox)?;
        check_box("face_bbox", self.face_bbox)?;
        check_box("left_eye_box", self.left_eye_box)?;
        check_box("right_eye_box", self.right_eye_box)?;
        check_box("neck_box", self.neck_box)?;

        for (i, &ab) in self.accessory_boxes.iter().enumerate() {
            check_box(&format!("accessory_boxes[{i}]"), ab)?;
        }

        if !self.left_pupil.iter().all(|v| v.is_finite())
            || !self.right_pupil.iter().all(|v| v.is_finite())
            || !self.mouth_center.iter().all(|v| v.is_finite())
            || !self.mouth_width.is_finite()
            || !self.shoulder_y.is_finite()
        {
            return Err(RigError::AutoRig("landmarks contain non-finite scalars".into()));
        }
        if self.left_pupil[0] <= self.right_pupil[0] {
            return Err(RigError::AutoRig(format!(
                "invalid eye order: character left_pupil ({:?}) must be right of right_pupil ({:?}) in image space",
                self.left_pupil, self.right_pupil
            )));
        }
        if self.mouth_width <= 1.0 {
            return Err(RigError::AutoRig("landmarks.mouth_width must be > 1px".into()));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CloudInpaintSet {
    pub face_clean: Option<Vec<u8>>,
    pub eyes_sclera_clean: Option<Vec<u8>>,
    pub mouth_open_ref: Option<Vec<u8>>,
    pub hair_back_clean: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudInpaintPromptSpec {
    pub slot: String,
    pub prompt: String,
    pub negative_hint: String,
    pub focus_bbox: [f32; 4],
}

/// SoulRig v3 工业 31 层拆件 5 路遮挡完整底板规格。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndustrialPlatePromptSpec {
    pub slot: String,
    pub filename: String,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecomposeOptions {
    pub project_name: String,
    #[serde(default)]
    pub mode: DecomposeMode,
    #[serde(default = "default_target_max_dim")]
    pub target_max_dim: u32,
    #[serde(default)]
    pub manual_landmarks: Option<AnimeFaceLandmarks>,
    #[serde(default)]
    pub preset_id: Option<String>,
    /// 若调用方传入的 `image_bytes` 已经过 Stage 1 (`prepare_standardized_source`) 标准化预处理，
    /// 置为 `true` 以跳过重复缩放、重复去背与重复去溢，避免前景轮廓被二次腐蚀。
    #[serde(default)]
    pub source_already_standardized: bool,
    /// 云端辅助图配准接受的最低 Sobel 梯度 NCC 阈值（默认 `MIN_CLOUD_ALIGN_NCC = 0.25`）。
    #[serde(default = "default_min_align_ncc")]
    pub min_align_ncc: f32,
}

fn default_target_max_dim() -> u32 {
    1024
}

fn default_min_align_ncc() -> f32 {
    MIN_CLOUD_ALIGN_NCC
}

impl Default for DecomposeOptions {
    fn default() -> Self {
        Self {
            project_name: "SoulRig Decomposed Character".to_string(),
            mode: DecomposeMode::HybridCloud,
            target_max_dim: default_target_max_dim(),
            manual_landmarks: None,
            preset_id: None,
            source_already_standardized: false,
            min_align_ncc: default_min_align_ncc(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuxiliaryAlignReport {
    pub slot: String,
    /// `"cloud_aligned"` / `"local_fallback"` / `"cloud_rejected_fallback"`
    pub source: String,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub ncc_score: f32,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecomposeReport {
    pub width: u32,
    pub height: u32,
    pub had_transparent_bg: bool,
    pub layer_count: usize,
    pub landmarks: AnimeFaceLandmarks,
    pub aux_reports: Vec<AuxiliaryAlignReport>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DecomposeOutput {
    pub psd_doc: PsdDocument,
    pub psd_bytes: Vec<u8>,
    pub rig_doc: SoulRigDocument,
    pub report: DecomposeReport,
}

// ============================================================================
// 公共顶层 API
// ============================================================================

/// 生成 4 路定向云端盲区补全编辑提示词，供服务端并行调度图像编辑模型。
pub fn build_cloud_inpaint_prompts(landmarks: &AnimeFaceLandmarks) -> Vec<CloudInpaintPromptSpec> {
    let common_lock = "STRICTLY preserve exact camera framing, canvas resolution, character silhouette, pose, lighting, art style, and color palette pixel-for-pixel outside the edited region. Keep transparent or clean uniform background unchanged.";
    let common_neg = "no pose change, no camera zoom, no crop shift, no style change, no extra limbs, no text, no watermark";

    vec![
        CloudInpaintPromptSpec {
            slot: "face_clean".to_string(),
            prompt: format!(
                "{common_lock} Live2D texture inpainting pass: gently brush away ONLY the front bangs hair strands covering the forehead, eyebrows, and upper cheeks so the full clean forehead skin, complete delicate eyebrows, and upper face contour are clearly visible underneath. Keep the eyes, nose, mouth, chin, neck, shoulders, clothing, and outer hair untouched."
            ),
            negative_hint: format!("{common_neg}, no bangs on forehead, no eye redesign"),
            focus_bbox: landmarks.face_bbox,
        },
        CloudInpaintPromptSpec {
            slot: "eyes_sclera_clean".to_string(),
            prompt: format!(
                "{common_lock} Live2D eye-sclera separation pass: keep the entire character, face, bangs, upper eyelashes, and eyelid shape completely identical, ONLY remove both colored irises, pupils, and specular highlights inside the left and right eye openings, filling each eye interior with smooth clean white anime sclera and subtle soft upper-eyelid shadow."
            ),
            negative_hint: format!("{common_neg}, no irises, no pupils, no closed eyes"),
            focus_bbox: [
                landmarks.right_eye_box[0].min(landmarks.left_eye_box[0]),
                landmarks.right_eye_box[1].min(landmarks.left_eye_box[1]),
                landmarks.right_eye_box[2].max(landmarks.left_eye_box[2]),
                landmarks.right_eye_box[3].max(landmarks.left_eye_box[3]),
            ],
        },
        CloudInpaintPromptSpec {
            slot: "mouth_open_ref".to_string(),
            prompt: format!(
                "{common_lock} Live2D open-mouth reference pass: keep everything above the nose and outside the mouth identical, ONLY open the character's mouth into a gentle happy anime smile revealing a clean dark-rose oral cavity, neat white upper teeth row, and soft pink tongue."
            ),
            negative_hint: format!("{common_neg}, no closed mouth, no distorted jaw"),
            focus_bbox: [
                landmarks.mouth_center[0] - landmarks.mouth_width * 0.9,
                landmarks.mouth_center[1] - landmarks.mouth_width * 0.6,
                landmarks.mouth_center[0] + landmarks.mouth_width * 0.9,
                landmarks.mouth_center[1] + landmarks.mouth_width * 0.8,
            ],
        },
        CloudInpaintPromptSpec {
            slot: "hair_back_clean".to_string(),
            prompt: format!(
                "{common_lock} Live2D back-hair inpainting pass: preserve the exact outer silhouette and flowing waves of the long back hair, cleanly continuing the inner back hair behind the neck and upper shoulders so rotating the head never exposes blank gaps."
            ),
            negative_hint: format!("{common_neg}, no hair silhouette change, no color shift"),
            focus_bbox: [
                landmarks.fg_bbox[0],
                landmarks.head_bbox[1],
                landmarks.fg_bbox[2],
                landmarks.fg_bbox[3].min(landmarks.shoulder_y + (landmarks.fg_bbox[3] - landmarks.fg_bbox[1]) * 0.5),
            ],
        },
    ]
}

/// 生成 SoulRig v3 工业 31 层拆件所需的 5 路遮挡完整底板提示词与标准文件名。
///
/// 槽位与文件名严格对齐 `seethrough-industrial-v3/plugin.json` 与
/// `soulrig_v3_industrial_decomposer.py`：
/// 1. `hair_back_complete`  -> `01_hair_back.png`
/// 2. `head_clean_base`     -> `02_head_clean_base.png`
/// 3. `torso_armless_clean` -> `03_torso_armless_clean.png`
/// 4. `sclera_openmouth`    -> `04_sclera_openmouth.png`
/// 5. `front_side_hair`     -> `05_front_side_hair.png`
pub fn build_industrial_v3_plate_prompts() -> Vec<IndustrialPlatePromptSpec> {
    vec![
        IndustrialPlatePromptSpec {
            slot: "hair_back_complete".to_string(),
            filename: "01_hair_back.png".to_string(),
            prompt: "Live2D Cubism industrial parts-separation layer: BACK HAIR ONLY PLATE. \
Keep the EXACT same canvas framing, camera angle, scale, hair silhouette, crisp anime lineart, and hair colors as the reference image. \
COMPLETELY REMOVE the face, eyes, ears, neck, torso, clothes, sleeves, arms, hands, front bangs, cheek side-locks, and hairclips. \
Paint ONLY ONE complete, solid, continuous sheet of long back hair flowing smoothly from the crown down, fully and naturally inpainting \
all hair strands and shadows across the middle area previously occluded by the head, body, and arms. \
Zero white holes inside the hair mass, zero ghost outlines of clothes or arms, isolated cleanly on a pure flat #FFFFFF white background."
                .to_string(),
        },
        IndustrialPlatePromptSpec {
            slot: "head_clean_base".to_string(),
            filename: "02_head_clean_base.png".to_string(),
            prompt: "Live2D Cubism industrial parts-separation layer: CLEAN BALD FACELESS HEAD, EARS, NECK & CLAVICLE BASE PLATE. \
Keep the EXACT same canvas framing, character pose, head position, jawline, ear positions, shoulders, clothes, sleeves, arms, and hands \
in identical pixel positions for strict alignment, in identical anime art style. \
COMPLETELY REMOVE ALL HAIR (front bangs, side locks, crown hair, back hair) and hair accessories so the head is completely smooth and bald \
with a clean forehead, full scalp, and both ears completely visible. ALSO COMPLETELY ERASE the eyebrows, eyes, eyelashes, nose, and mouth \
from the face so the entire face is a smooth, blank, uniform skin base with clean neck shadow extending smoothly into the collarbones and shoulders. \
Pure flat #FFFFFF white background."
                .to_string(),
        },
        IndustrialPlatePromptSpec {
            slot: "torso_armless_clean".to_string(),
            filename: "03_torso_armless_clean.png".to_string(),
            prompt: "Live2D Cubism industrial parts-separation layer: CLEAN HAIRLESS ARMLESS TORSO & DRESS BASE PLATE. \
Keep the EXACT same canvas framing, torso position, neck, shoulders, outfit bodice, waist, and skirt/lower wear in identical pixel alignment \
and art style as the reference image. COMPLETELY REMOVE ALL HAIR (no front hair, no side locks on chest/shoulders, no back hair behind torso) \
and COMPLETELY REMOVE BOTH SLEEVES, ARMS, AND HANDS from the shoulder joints outward. Cleanly complete bare shoulders, collarbones, \
the outer torso/outfit edges, and skirt silhouette with zero hair strands and zero sleeve artifacts. Keep the bald head/face eyes & brows \
cleanly unobstructed in the exact same position for registration. Pure flat #FFFFFF white background."
                .to_string(),
        },
        IndustrialPlatePromptSpec {
            slot: "sclera_openmouth".to_string(),
            filename: "04_sclera_openmouth.png".to_string(),
            prompt: "Live2D Cubism industrial parts-separation layer: CLEAN SCLERA (EYEBALL WHITES WITHOUT IRIS) & OPEN SMILE MOUTH REFERENCE PLATE. \
Keep the EXACT same canvas framing, pose, hair, accessories, clothes, face contour, eyebrows, and upper/lower eyelash shapes in identical pixel-exact positions. \
Make ONLY TWO surgical edits: (1) Inside BOTH eyes, completely erase the irises, pupils, and eye highlights, filling each open eye interior cleanly \
with smooth pale-white sclera and subtle upper eyelid shadow while keeping crisp eyelashes unchanged. \
(2) Replace the closed mouth with a cute open smiling anime mouth at the exact same mouth position, showing clean pink mouth interior, \
tidy white upper teeth band, soft pink tongue, and crisp thin lip outline. Pure flat #FFFFFF white background."
                .to_string(),
        },
        IndustrialPlatePromptSpec {
            slot: "front_side_hair".to_string(),
            filename: "05_front_side_hair.png".to_string(),
            prompt: "Live2D Cubism industrial parts-separation layer: FRONT BANGS, CHEEK SIDE LOCKS & HAIR ACCESSORIES ONLY PLATE. \
Keep the EXACT same canvas framing, scale, hair position, crisp anime lineart, and hair colors as the reference image. \
COMPLETELY REMOVE the face, eyes, ears, neck, shoulders, torso, outfit, sleeves, arms, hands, AND COMPLETELY REMOVE the wide flowing long back hair \
behind the shoulders and arms. Paint ONLY the foreground hair layers sitting IN FRONT of the face and chest: crown top hair, front bangs over forehead, \
left and right cheek-framing side locks draping onto the collarbones/chest, and hair accessories. Every hair tip must end naturally with pointed tips, \
zero hard crop lines, isolated cleanly on a pure flat #FFFFFF white background."
                .to_string(),
        },
    ]
}

/// 为 SoulRig v3 工业 31 层产线准备标准化白底主图 (`00_master.png`)：
/// 安全解码（防 OOM）→ 等比缩放到 `<= max_dim`（最高支持 2048）→ 透明背景与纯白 `#FFFFFF` 合成 → 无损 PNG。
pub fn prepare_industrial_master_png(
    image_bytes: &[u8],
    max_dim: u32,
) -> Result<(Vec<u8>, u32, u32, bool)> {
    let clamped_max = max_dim.clamp(MIN_DECOMPOSE_TARGET_DIM, MAX_DECOMPOSE_TARGET_DIM);
    let (mut img, had_transparent_bg) = decode_and_standardize(image_bytes, clamped_max)?;
    if had_transparent_bg {
        // See-through 工业拆件脚本以纯白 #FFFFFF 作为统一白幕参考，将透明背景铺白防止 RGB 转换变黑底
        for px in img.pixels_mut() {
            let a = px[3] as f32 / 255.0;
            let inv = 1.0 - a;
            px[0] = (px[0] as f32 * a + 255.0 * inv).clamp(0.0, 255.0).round() as u8;
            px[1] = (px[1] as f32 * a + 255.0 * inv).clamp(0.0, 255.0).round() as u8;
            px[2] = (px[2] as f32 * a + 255.0 * inv).clamp(0.0, 255.0).round() as u8;
            px[3] = 255;
        }
    }
    let png = encode_rgba_png(&img)?;
    let (w, h) = img.dimensions();
    Ok((png, w, h, had_transparent_bg))
}

/// Stage 1 标准化源图预处理：
/// 解码并做防 OOM 尺寸硬校验 → 等比缩放到 `<= max_dim` → 透明背景检测或纯 Rust 边缘泛洪 Lab 软抠图 →
/// 半透明边缘颜色去溢净化 → 动漫面部解剖定位 → 输出标准化无损 RGBA PNG + 地标。
pub fn prepare_standardized_source(
    image_bytes: &[u8],
    max_dim: u32,
) -> Result<(Vec<u8>, u32, u32, bool, AnimeFaceLandmarks)> {
    let clamped_max = max_dim.clamp(MIN_DECOMPOSE_TARGET_DIM, MAX_DECOMPOSE_TARGET_DIM);
    let (mut img, had_transparent_bg) = decode_and_standardize(image_bytes, clamped_max)?;
    if had_transparent_bg {
        decontaminate_alpha_fringe(&mut img);
    } else {
        remove_opaque_background_lab(&mut img);
        decontaminate_alpha_fringe(&mut img);
    }
    let landmarks = detect_anime_face_landmarks(&img)?;
    let png = encode_rgba_png(&img)?;
    let (w, h) = img.dimensions();
    Ok((png, w, h, had_transparent_bg, landmarks))
}

/// 端到端单图自动拆层与一键绑定入口（支持 `HybridCloud` 与 `LocalFast`）。
pub fn decompose_image_with_inpaint(
    image_bytes: &[u8],
    cloud: &CloudInpaintSet,
    options: &DecomposeOptions,
    plugins: Option<&RigPluginHost>,
) -> Result<DecomposeOutput> {
    if options.target_max_dim < MIN_DECOMPOSE_TARGET_DIM
        || options.target_max_dim > MAX_DECOMPOSE_TARGET_DIM
    {
        return Err(RigError::AutoRig(format!(
            "target_max_dim {} out of allowed range {}..={}",
            options.target_max_dim, MIN_DECOMPOSE_TARGET_DIM, MAX_DECOMPOSE_TARGET_DIM
        )));
    }

    let (src, had_transparent_bg) = if options.source_already_standardized {
        let img = decode_safe_rgba(image_bytes)?;
        let had_tr = has_transparent_background(&img);
        (img, had_tr)
    } else {
        let (mut img, had_tr) = decode_and_standardize(image_bytes, options.target_max_dim)?;
        if had_tr {
            decontaminate_alpha_fringe(&mut img);
        } else {
            remove_opaque_background_lab(&mut img);
            decontaminate_alpha_fringe(&mut img);
        }
        (img, had_tr)
    };

    let (w, h) = src.dimensions();
    let mut warnings = Vec::new();
    let landmarks = if let Some(manual) = &options.manual_landmarks {
        manual.validate()?;
        if manual.canvas_width != w || manual.canvas_height != h {
            rescale_landmarks(manual, w, h)
        } else {
            manual.clone()
        }
    } else {
        detect_anime_face_landmarks(&src)?
    };
    landmarks.validate()?;

    // Stage 2 & 3：对各路云端补全图执行多尺度亚像素配准 + Reinhard 色彩校准 + 低 NCC 防重影熔断
    let mut aux_reports = Vec::with_capacity(4);
    let use_cloud = matches!(
        options.mode,
        DecomposeMode::HybridCloud | DecomposeMode::IndustrialV3
    );
    let min_align_ncc = if options.min_align_ncc.is_finite() {
        options.min_align_ncc.clamp(0.0, 1.0)
    } else {
        MIN_CLOUD_ALIGN_NCC
    };

    let mut align_slot = |slot: &str, bytes_opt: Option<&Vec<u8>>| -> Option<RgbaImage> {
        if !use_cloud {
            aux_reports.push(AuxiliaryAlignReport {
                slot: slot.to_string(),
                source: "local_fallback".to_string(),
                dx: 0.0,
                dy: 0.0,
                scale: 1.0,
                ncc_score: 0.0,
                note: "local_fast mode enabled".to_string(),
            });
            return None;
        }
        let Some(raw) = bytes_opt else {
            aux_reports.push(AuxiliaryAlignReport {
                slot: slot.to_string(),
                source: "local_fallback".to_string(),
                dx: 0.0,
                dy: 0.0,
                scale: 1.0,
                ncc_score: 0.0,
                note: "no cloud auxiliary image supplied".to_string(),
            });
            return None;
        };
        match decode_safe_rgba(raw) {
            Ok(aux_raw) => {
                let (aligned, rep) = align_auxiliary_to_source_with_threshold(
                    &src,
                    &aux_raw,
                    &landmarks,
                    slot,
                    min_align_ncc,
                );
                if rep.source == "cloud_rejected_fallback" {
                    warnings.push(format!(
                        "cloud slot '{}' rejected due to low alignment NCC ({:.3} < {:.2}), fell back to local inpainter",
                        slot, rep.ncc_score, min_align_ncc
                    ));
                }
                aux_reports.push(rep);
                aligned
            }
            Err(e) => {
                warnings.push(format!("cloud slot '{slot}' decode failed: {e}"));
                aux_reports.push(AuxiliaryAlignReport {
                    slot: slot.to_string(),
                    source: "local_fallback".to_string(),
                    dx: 0.0,
                    dy: 0.0,
                    scale: 1.0,
                    ncc_score: 0.0,
                    note: format!("decode error: {e}"),
                });
                None
            }
        }
    };

    let aligned_face = align_slot("face_clean", cloud.face_clean.as_ref());
    let aligned_sclera = align_slot("eyes_sclera_clean", cloud.eyes_sclera_clean.as_ref());
    let aligned_mouth = align_slot("mouth_open_ref", cloud.mouth_open_ref.as_ref());
    let aligned_hair_back = align_slot("hair_back_clean", cloud.hair_back_clean.as_ref());

    // 构建高颜值 16–21 层 Cubism 标准分层 PSD
    let layers = build_decomposed_layers(
        &src,
        &landmarks,
        aligned_face.as_ref(),
        aligned_sclera.as_ref(),
        aligned_mouth.as_ref(),
        aligned_hair_back.as_ref(),
    );

    let layer_count = layers.len();
    let psd_doc = PsdDocument {
        width: w,
        height: h,
        layers,
    };
    let psd_bytes = write_psd(&psd_doc)?;

    let auto_opts = AutoRigOptions {
        project_name: options.project_name.clone(),
        preset_id: options.preset_id.clone(),
        hide_mouth_interior_when_closed: true,
        ..Default::default()
    };
    let rig_doc = auto_rig_from_layers(&psd_doc.layers, w, h, &auto_opts, plugins)?;

    let report = DecomposeReport {
        width: w,
        height: h,
        had_transparent_bg,
        layer_count,
        landmarks,
        aux_reports,
        warnings,
    };

    Ok(DecomposeOutput {
        psd_doc,
        psd_bytes,
        rig_doc,
        report,
    })
}

// ============================================================================
// Stage 1：安全解码、标准化缩放、Lab 软抠图 & 边缘去溢净化
// ============================================================================

fn decode_safe_rgba(bytes: &[u8]) -> Result<RgbaImage> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| RigError::Image(format!("guess image format failed: {e}")))?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| RigError::Image(format!("read image dimensions failed: {e}")))?;
    if w == 0 || h == 0 || w > MAX_DECOMPOSE_INPUT_DIM || h > MAX_DECOMPOSE_INPUT_DIM {
        return Err(RigError::Image(format!(
            "input image dimensions {w}x{h} out of allowed range 1..={MAX_DECOMPOSE_INPUT_DIM}"
        )));
    }
    let px = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| RigError::Image("input image pixel count overflow".into()))?;
    if px > MAX_DECOMPOSE_INPUT_PIXELS {
        return Err(RigError::Image(format!(
            "input image pixel count {px} exceeds budget {MAX_DECOMPOSE_INPUT_PIXELS}"
        )));
    }

    let dyn_img = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| RigError::Image(format!("reopen image format failed: {e}")))?
        .decode()
        .map_err(|e| RigError::Image(format!("decode image failed: {e}")))?;
    Ok(dyn_img.to_rgba8())
}

fn has_transparent_background(img: &RgbaImage) -> bool {
    let total = (img.width() as usize) * (img.height() as usize);
    if total == 0 {
        return false;
    }
    let transparent_px = img.pixels().filter(|p| p[3] <= 16).count();
    (transparent_px as f32 / total as f32) >= 0.08
}

fn decode_and_standardize(bytes: &[u8], target_max_dim: u32) -> Result<(RgbaImage, bool)> {
    let mut img = decode_safe_rgba(bytes)?;
    let (w, h) = img.dimensions();
    if w.max(h) > target_max_dim {
        let scale = target_max_dim as f32 / (w.max(h) as f32);
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        img = imageops::resize(&img, nw, nh, imageops::FilterType::Lanczos3);
    }

    let had_transparent_bg = has_transparent_background(&img);
    Ok((img, had_transparent_bg))
}

fn encode_rgba_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let enc = PngEncoder::new(Cursor::new(&mut out));
    enc.write_image(
        img.as_raw(),
        img.width(),
        img.height(),
        ColorType::Rgba8.into(),
    )
    .map_err(|e| RigError::Image(format!("encode standardized PNG failed: {e}")))?;
    Ok(out)
}

/// 邻域不透明前景颜色扩散去溢：清除半透明抠图边缘（`0 < a < 245`）的白边/黑边杂色。
fn decontaminate_alpha_fringe(img: &mut RgbaImage) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let src = img.clone();
    let raw_src = src.as_raw();
    let raw_dst = img.as_mut();

    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let a = raw_src[idx + 3];
            if a == 0 || a >= 245 {
                continue;
            }
            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_w = 0.0f32;
            for dy in -2..=2 {
                let ny = y + dy;
                if ny < 0 || ny >= h {
                    continue;
                }
                for dx in -2..=2 {
                    let nx = x + dx;
                    if nx < 0 || nx >= w {
                        continue;
                    }
                    let nidx = ((ny * w + nx) * 4) as usize;
                    let na = raw_src[nidx + 3];
                    if na >= 240 {
                        let dist2 = (dx * dx + dy * dy) as f32;
                        let wt = (na as f32 / 255.0) / (1.0 + dist2);
                        sum_r += raw_src[nidx] as f32 * wt;
                        sum_g += raw_src[nidx + 1] as f32 * wt;
                        sum_b += raw_src[nidx + 2] as f32 * wt;
                        sum_w += wt;
                    }
                }
            }
            if sum_w > 1e-4 {
                raw_dst[idx] = (sum_r / sum_w).clamp(0.0, 255.0).round() as u8;
                raw_dst[idx + 1] = (sum_g / sum_w).clamp(0.0, 255.0).round() as u8;
                raw_dst[idx + 2] = (sum_b / sum_w).clamp(0.0, 255.0).round() as u8;
            }
        }
    }
}

/// 纯 Rust 边缘泛洪 + CIE Lab 软抠图（用于不透明纯色/浅渐变背景单图自动去背）。
fn remove_opaque_background_lab(img: &mut RgbaImage) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w < 4 || h < 4 {
        return;
    }

    // 1. 采样四边与四角的不透明像素估算主背景 Lab 颜色（严格跳过 alpha < 40 的已透明像素，防止误判为黑背景）
    let mut border_labs: Vec<[f32; 3]> = Vec::new();
    let step_x = (w / 32).max(1);
    let step_y = (h / 32).max(1);
    let inset_max_y = (h / 12).clamp(1, 16);
    let inset_max_x = (w / 12).clamp(1, 16);
    for x in (0..w).step_by(step_x) {
        for dy in 0..inset_max_y {
            let p_top = img.get_pixel(x as u32, dy as u32);
            if p_top[3] >= 40 {
                border_labs.push(rgb_to_lab(p_top[0], p_top[1], p_top[2]));
                break;
            }
        }
        for dy in 0..inset_max_y {
            let p_bot = img.get_pixel(x as u32, (h - 1 - dy) as u32);
            if p_bot[3] >= 40 {
                border_labs.push(rgb_to_lab(p_bot[0], p_bot[1], p_bot[2]));
                break;
            }
        }
    }
    for y in (0..h).step_by(step_y) {
        for dx in 0..inset_max_x {
            let p_l = img.get_pixel(dx as u32, y as u32);
            if p_l[3] >= 40 {
                border_labs.push(rgb_to_lab(p_l[0], p_l[1], p_l[2]));
                break;
            }
        }
        for dx in 0..inset_max_x {
            let p_r = img.get_pixel((w - 1 - dx) as u32, y as u32);
            if p_r[3] >= 40 {
                border_labs.push(rgb_to_lab(p_r[0], p_r[1], p_r[2]));
                break;
            }
        }
    }
    if border_labs.is_empty() {
        return;
    }
    let bg_lab = median_lab(&border_labs);
    let bg_chroma = bg_lab[1].hypot(bg_lab[2]);
    let mut border_dists: Vec<f32> = border_labs.iter().map(|&c| lab_dist(c, bg_lab)).collect();
    border_dists.sort_by(|a, b| a.total_cmp(b));
    let p75_spread = border_dists[(border_dists.len() * 3) / 4];
    let clean_white_studio = bg_lab[0] >= 92.0 && bg_chroma <= 4.5 && p75_spread <= 4.0;

    // 2. 从四条外边界（含已透明外缘及与主背景相近的像素）发起 BFS 泛洪，保护角色内部眼白/浅肤/浅发高光
    let mut visited = vec![false; w * h];
    let mut bg_mask = vec![false; w * h];
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
    let (flood_thresh, step_thresh, max_cap, feather_radius, feather_lo, feather_hi) =
        if clean_white_studio {
            // 纯白/棚拍白底：收紧 Lab 阈值并校验低彩度，彻底避免误伤浅色锁骨/手指与冰蓝发丝高光
            (3.8f32, 2.2f32, 5.2f32, 1i32, 2.0f32, 6.5f32)
        } else {
            (19.0f32, 12.0f32, 19.0f32 * 1.45, 2i32, 14.0f32, 32.0f32)
        };

    let is_bg_pixel = |lab: [f32; 3], clab: Option<[f32; 3]>| -> bool {
        let d_bg = lab_dist(lab, bg_lab);
        if clean_white_studio {
            let chroma = lab[1].hypot(lab[2]);
            if lab[0] < 94.5 || chroma > 4.2 {
                return false;
            }
        }
        match clab {
            None => d_bg <= flood_thresh,
            Some(prev) => {
                (d_bg <= flood_thresh || lab_dist(lab, prev) <= step_thresh) && d_bg <= max_cap
            }
        }
    };

    let mut try_seed = |x: usize, y: usize| {
        let idx = y * w + x;
        if visited[idx] {
            return;
        }
        let px = img.get_pixel(x as u32, y as u32);
        if px[3] < 40 {
            visited[idx] = true;
            bg_mask[idx] = true;
            queue.push_back((x, y));
            return;
        }
        let lab = rgb_to_lab(px[0], px[1], px[2]);
        if is_bg_pixel(lab, None) {
            visited[idx] = true;
            bg_mask[idx] = true;
            queue.push_back((x, y));
        }
    };
    for x in 0..w {
        try_seed(x, 0);
        try_seed(x, h - 1);
    }
    for y in 0..h {
        try_seed(0, y);
        try_seed(w - 1, y);
    }

    while let Some((cx, cy)) = queue.pop_front() {
        let cpx = img.get_pixel(cx as u32, cy as u32);
        let c_is_transparent = cpx[3] < 40;
        let clab = if c_is_transparent {
            None
        } else {
            Some(rgb_to_lab(cpx[0], cpx[1], cpx[2]))
        };
        let neighbors = [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ];
        for (nx, ny) in neighbors {
            if nx >= w || ny >= h {
                continue;
            }
            let nidx = ny * w + nx;
            if visited[nidx] {
                continue;
            }
            let npx = img.get_pixel(nx as u32, ny as u32);
            if npx[3] < 40 {
                visited[nidx] = true;
                bg_mask[nidx] = true;
                queue.push_back((nx, ny));
                continue;
            }
            let nlab = rgb_to_lab(npx[0], npx[1], npx[2]);
            if is_bg_pixel(nlab, clab) {
                visited[nidx] = true;
                bg_mask[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }

    // 3. 边缘柔和羽化：紧邻背景的过渡带按 Lab 色差做 smoothstep 软透明
    let mut near_bg = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if bg_mask[idx] {
                continue;
            }
            let mut touches = false;
            'nbr: for dy in -feather_radius..=feather_radius {
                let ny = y as i32 + dy;
                if ny < 0 || ny >= h as i32 {
                    continue;
                }
                for dx in -feather_radius..=feather_radius {
                    let nx = x as i32 + dx;
                    if nx < 0 || nx >= w as i32 {
                        continue;
                    }
                    if bg_mask[(ny as usize) * w + (nx as usize)] {
                        touches = true;
                        break 'nbr;
                    }
                }
            }
            near_bg[idx] = touches;
        }
    }

    let raw = img.as_mut();
    for i in 0..(w * h) {
        if bg_mask[i] {
            raw[i * 4 + 3] = 0;
        } else if near_bg[i] {
            let lab = rgb_to_lab(raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2]);
            let d = lab_dist(lab, bg_lab);
            let a = smoothstep(feather_lo, feather_hi, d);
            raw[i * 4 + 3] = ((raw[i * 4 + 3] as f32) * a).clamp(0.0, 255.0).round() as u8;
        }
    }
}

// ============================================================================
// Stage 1.5：动漫面部解剖定位 (`detect_anime_face_landmarks`)
// ============================================================================

/// 在标准化 RGBA 角色图上自动定位完整动漫面部与头部解剖地标。
/// 兼容全身/半身露肩立绘（精准切离颈部与锁骨/裸肩）和大头特写头像。
pub fn detect_anime_face_landmarks(img: &RgbaImage) -> Result<AnimeFaceLandmarks> {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w < 32 || h < 32 {
        return Err(RigError::AutoRig(format!(
            "image too small ({w}x{h}) for anime landmark detection"
        )));
    }
    let raw = img.as_raw();

    // 1. 前景紧致包围盒
    let mut fx0 = w;
    let mut fy0 = h;
    let mut fx1 = 0usize;
    let mut fy1 = 0usize;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            if raw[(row + x) * 4 + 3] > 16 {
                fx0 = fx0.min(x);
                fy0 = fy0.min(y);
                fx1 = fx1.max(x + 1);
                fy1 = fy1.max(y + 1);
            }
        }
    }
    if fx0 >= fx1 || fy0 >= fy1 {
        return Err(RigError::AutoRig(
            "no opaque foreground character found in source image".into(),
        ));
    }
    let fg_bbox = [fx0 as f32, fy0 as f32, fx1 as f32, fy1 as f32];
    let fg_w = (fx1 - fx0) as f32;
    let fg_h = (fy1 - fy0) as f32;
    let fg_cx = (fx0 + fx1) as f32 * 0.5;

    // 2. 动漫暖肤色掩码（严格区分暖肤 vs 冰蓝/紫发、白眼白与深黑服饰）
    let mut skin_mask = vec![false; w * h];
    for y in fy0..fy1 {
        let row = y * w;
        for x in fx0..fx1 {
            let p = (row + x) * 4;
            if raw[p + 3] > 120 && is_anime_skin(raw[p], raw[p + 1], raw[p + 2]) {
                skin_mask[row + x] = true;
            }
        }
    }

    // 3. 在前景中上部搜索脸部主导暖肤色连通域
    let search_y1 = (fy0 as f32 + fg_h * 0.62).ceil().min(fy1 as f32) as usize;
    let search_x0 = (fx0 as f32 + fg_w * 0.12).floor().max(fx0 as f32) as usize;
    let search_x1 = (fx1 as f32 - fg_w * 0.12).ceil().min(fx1 as f32) as usize;

    let mut comp_id = vec![0u32; w * h];
    let mut best_comp: Option<(u32, f32, usize, usize, usize, usize)> = None;
    let mut next_cid = 1u32;
    let mut queue = VecDeque::new();

    for sy in fy0..search_y1 {
        for sx in search_x0..search_x1 {
            let sidx = sy * w + sx;
            if !skin_mask[sidx] || comp_id[sidx] != 0 {
                continue;
            }
            let cid = next_cid;
            next_cid += 1;
            comp_id[sidx] = cid;
            queue.push_back((sx, sy));

            let mut area = 0usize;
            let mut min_x = sx;
            let mut max_x = sx + 1;
            let mut min_y = sy;
            let mut max_y = sy + 1;
            let mut top_sum_x = 0.0f64;
            let mut top_cnt = 0usize;

            while let Some((cx, cy)) = queue.pop_front() {
                area += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx + 1);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy + 1);
                if cy <= min_y + (fg_h * 0.25) as usize {
                    top_sum_x += cx as f64;
                    top_cnt += 1;
                }
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < fx0 || nx >= fx1 || ny < fy0 || ny >= fy1 {
                        continue;
                    }
                    let nidx = ny * w + nx;
                    if skin_mask[nidx] && comp_id[nidx] == 0 {
                        comp_id[nidx] = cid;
                        queue.push_back((nx, ny));
                    }
                }
            }

            if area < 48 {
                continue;
            }
            let cx_top = if top_cnt > 0 {
                (top_sum_x / top_cnt as f64) as f32
            } else {
                (min_x + max_x) as f32 * 0.5
            };
            let center_bias = (1.0 - ((cx_top - fg_cx).abs() / (fg_w * 0.45))).clamp(0.1, 1.0);
            let top_bias = (1.0 - ((min_y - fy0) as f32 / (fg_h * 0.55))).clamp(0.1, 1.0);
            // 优先居中且靠上的脸部连通域（避免选到下方手臂）
            let score = (area as f32).sqrt() * center_bias * center_bias * (0.45 + 0.55 * top_bias);
            if best_comp.is_none_or(|b| score > b.1) {
                best_comp = Some((cid, score, min_x, min_y, max_x, max_y));
            }
        }
    }

    // 4. 基于水平投影与颈部收窄点精确切出 face_bbox（不吞入裸肩/锁骨）
    let (face_bbox, neck_box, shoulder_y) = if let Some((cid, _, _, c_y0, _, c_y1)) = best_comp {
        let comp_h = (c_y1 - c_y0).max(1);
        let mut row_w = vec![0.0f32; comp_h];
        let mut row_solid_w = vec![0.0f32; comp_h];
        let mut row_cx = vec![fg_cx; comp_h];
        let mut row_x0 = vec![fg_cx; comp_h];
        let mut row_x1 = vec![fg_cx; comp_h];

        // 为防止刘海在脸部上部将肤色劈成左右两片，取该行连通域最左到最右的跨度（但剔除偏离中轴过远的离群手臂像素）
        // 同时记录实心填充率 >= 0.45 的行宽 row_solid_w，避免空气刘海缝里稀疏透出的几颗额头像素被误判为「脸颊峰」
        let max_face_half = (fg_w * 0.42).max(24.0);
        let mut solid_rows_total = 0usize;
        for ry in 0..comp_h {
            let y = c_y0 + ry;
            let mut lx = w;
            let mut rx = 0usize;
            let mut cnt = 0usize;
            let mut sx = 0.0f64;
            for x in fx0..fx1 {
                if comp_id[y * w + x] == cid && (x as f32 - fg_cx).abs() <= max_face_half {
                    lx = lx.min(x);
                    rx = rx.max(x + 1);
                    cnt += 1;
                    sx += x as f64;
                }
            }
            if cnt >= 4 && rx > lx {
                let span = (rx - lx) as f32;
                let fill = (cnt as f32) / span;
                row_w[ry] = span;
                row_cx[ry] = (sx / cnt as f64) as f32;
                row_x0[ry] = lx as f32;
                row_x1[ry] = rx as f32;
                if fill >= 0.45 && cnt >= 10 {
                    row_solid_w[ry] = span;
                    solid_rows_total += 1;
                }
            }
        }

        // 若上部存在实心脸颊/颈部行，则优先基于实心行平滑宽度曲线；否则平滑回退到原始跨度
        let active_w = if solid_rows_total >= 8 {
            &row_solid_w
        } else {
            &row_w
        };

        // 平滑行宽度曲线（半径 2 均值）
        let smooth_w: Vec<f32> = (0..comp_h)
            .map(|i| {
                let lo = i.saturating_sub(2);
                let hi = (i + 2).min(comp_h - 1);
                let mut sum = 0.0f32;
                let mut n = 0usize;
                for &v in &active_w[lo..=hi] {
                    if v > 0.0 {
                        sum += v;
                        n += 1;
                    }
                }
                if n > 0 { sum / n as f32 } else { 0.0 }
            })
            .collect();

        // 寻找最上方的“真实脸颊宽峰”：必须出现持续收窄至 < 0.64 * peak（至少连续 6 行或 0.12*peak_w）才判定进入颈部，
        // 彻底免疫刘海/大眼睛造成的短暂 3~6 行瞬时收窄，同时避免被下方更宽的露肩/锁骨误导
        let mut peak_w = 0.0f32;
        let mut peak_ry = 0usize;
        let mut narrow_streak = 0usize;
        let cheek_scan_limit = comp_h.min(((fg_h * 0.42) as usize).max(24));
        for ry in 0..cheek_scan_limit {
            let sw = smooth_w[ry];
            if sw <= 0.0 {
                continue;
            }
            if sw > peak_w {
                peak_w = sw;
                peak_ry = ry;
                narrow_streak = 0;
            } else if peak_w > 16.0 && ry > peak_ry + 4 && sw < peak_w * 0.64 {
                narrow_streak += 1;
                let min_neck_streak = (peak_w * 0.12).round().clamp(5.0, 14.0) as usize;
                if narrow_streak >= min_neck_streak {
                    break;
                }
            } else if sw >= peak_w * 0.72 {
                narrow_streak = 0;
            }
        }
        if peak_w < 12.0 {
            peak_w = (fg_w * 0.30).max(24.0);
        }

        // 估计脸颊水平中轴（峰值附近 9 行中位数）
        let mut cx_samples = Vec::new();
        for ry in peak_ry.saturating_sub(4)..=(peak_ry + 4).min(comp_h - 1) {
            if row_w[ry] > peak_w * 0.5 {
                cx_samples.push(row_cx[ry]);
            }
        }
        let face_cx = if cx_samples.is_empty() {
            fg_cx
        } else {
            median_f32(&mut cx_samples)
        };

        // 从脸颊峰向下寻找颈部收窄极小值（及后续展宽的肩线）
        let mut neck_min_w = peak_w;
        let mut neck_min_ry = (peak_ry + ((peak_w * 0.55) as usize).max(6)).min(comp_h - 1);
        let mut found_narrow = false;
        let mut shoulder_ry_opt: Option<usize> = None;

        for ry in (peak_ry + 2)..comp_h {
            let sw = smooth_w[ry];
            if sw <= 1.0 {
                if found_narrow {
                    shoulder_ry_opt = Some(ry);
                    break;
                }
                continue;
            }
            if sw < neck_min_w {
                neck_min_w = sw;
                neck_min_ry = ry;
                if neck_min_w < peak_w * 0.72 {
                    found_narrow = true;
                }
            } else if found_narrow && sw > neck_min_w * 1.38 {
                // 宽度突然展宽 => 碰到锁骨与露肩！
                shoulder_ry_opt = Some(ry);
                break;
            }
        }

        // 精确定位下巴尖 chin_y：在 [peak_ry, neck_min_ry] 之间找脸颊收束且中轴暗轮廓梯度最强处
        let mut chin_ry = if found_narrow {
            // 默认取宽度首次降到 neck_min_w * 1.18 以下的前一行
            let mut c_r = neck_min_ry;
            for ry in (peak_ry + 2)..=neck_min_ry {
                if smooth_w[ry] > 0.0 && smooth_w[ry] <= (neck_min_w * 1.16).max(peak_w * 0.42) {
                    c_r = ry;
                    break;
                }
            }
            c_r
        } else {
            // 无明显颈部（如大头特写截到下巴或高领紧贴下巴）：取连通域底部
            (comp_h - 1).min(peak_ry + (peak_w * 0.65) as usize)
        };

        // 利用下巴线条垂直亮度梯度在 chin_ry ± 0.14*peak_w 窗口内微调锁定真实下巴线
        let grad_rad = (peak_w * 0.14).round().clamp(3.0, 22.0) as usize;
        let g_lo = chin_ry.saturating_sub(grad_rad).max(peak_ry + 2);
        let g_hi = (chin_ry + grad_rad).min(comp_h.saturating_sub(2));
        let mut best_chin_grad = -1.0f32;
        let mut best_chin_cand = chin_ry;
        let cx_i = face_cx.round() as i32;
        let half_probe = (peak_w * 0.08).round().clamp(2.0, 10.0) as i32;
        for ry in g_lo..=g_hi {
            let y = (c_y0 + ry) as i32;
            if y <= 1 || y >= h as i32 - 2 {
                continue;
            }
            // 下巴线特征：上方亮脸肤色 -> 下巴暗线/颈影（亮到暗垂直跳变）
            let mut g_sum = 0.0f32;
            let mut n = 0;
            for dx in -half_probe..=half_probe {
                let x = (cx_i + dx).clamp(0, w as i32 - 1) as usize;
                let lu = luma_at(raw, w, x, (y - 2) as usize);
                let lc = luma_at(raw, w, x, y as usize);
                let ld = luma_at(raw, w, x, (y + 2) as usize);
                // 线条或下颌阴影：中心暗于上方，或上方显著亮于下方
                let edge = (lu - lc).max(0.0) * 1.4 + (lu - ld).max(0.0);
                g_sum += edge;
                n += 1;
            }
            if n > 0 {
                let g_avg = g_sum / n as f32;
                if g_avg > best_chin_grad {
                    best_chin_grad = g_avg;
                    best_chin_cand = ry;
                }
            }
        }
        if best_chin_grad > 0.055 {
            chin_ry = best_chin_cand;
        }

        let chin_y = (c_y0 + chin_ry) as f32;
        let face_w = safe_clamp(peak_w, fg_w * 0.14, fg_w * 0.72).max(16.0);
        // 动漫标准脸高约为脸颊宽的 1.08~1.14 倍（补偿额头被刘海遮挡部分）
        let face_h = (face_w * 1.12).max(chin_y - c_y0 as f32).min(fg_h * 0.75).max(16.0);
        let face_y0 = (chin_y - face_h)
            .max(fy0 as f32 + fg_h * 0.03)
            .min((chin_y - 8.0).max(0.0));
        let face_x0 = (face_cx - face_w * 0.52).max(fx0 as f32);
        let face_x1 = (face_cx + face_w * 0.52).min(fx1 as f32).max(face_x0 + 8.0);

        let neck_w = if found_narrow {
            safe_clamp(neck_min_w, face_w * 0.28, face_w * 0.62)
        } else {
            face_w * 0.42
        };
        let shoulder_y_raw = shoulder_ry_opt
            .map(|r| (c_y0 + r) as f32)
            .unwrap_or_else(|| (chin_y + face_h * 0.34).min(fy1 as f32));
        let shoulder_lo = (chin_y + face_h * 0.16).min(fy1 as f32);
        let shoulder_hi = (chin_y + face_h * 0.62).min(fy1 as f32);
        let shoulder_y = safe_clamp(shoulder_y_raw, shoulder_lo, shoulder_hi);
        let neck_x0 = (face_cx - neck_w * 0.58).max(fx0 as f32);
        let neck_x1 = (face_cx + neck_w * 0.58).min(fx1 as f32).max(neck_x0 + 2.0);
        let neck_y0 = (chin_y - face_h * 0.06).max(face_y0);
        let neck_y1 = (shoulder_y + face_h * 0.10).min(fy1 as f32).max(neck_y0 + 2.0);
        let neck_box = [neck_x0, neck_y0, neck_x1, neck_y1];

        ([face_x0, face_y0, face_x1, chin_y.max(face_y0 + 8.0)], neck_box, shoulder_y)
    } else {
        // 极罕见非暖肤角色回退几何先验
        let head_h = (fg_h * 0.34).min(fg_w * 0.95).max(16.0);
        let face_w = (head_h * 0.62).min(fg_w * 0.55).max(16.0);
        let face_h = (face_w * 1.10).max(16.0);
        let face_y0 = fy0 as f32 + head_h * 0.25;
        let chin_y = (face_y0 + face_h).min(fy1 as f32 - 4.0).max(face_y0 + 8.0);
        let shoulder_y = (chin_y + face_h * 0.32).min(fy1 as f32).max(chin_y);
        let face_x0 = (fg_cx - face_w * 0.5).max(fx0 as f32);
        let face_x1 = (fg_cx + face_w * 0.5).min(fx1 as f32).max(face_x0 + 8.0);
        let neck_y0 = (chin_y - 4.0).max(face_y0);
        let neck_y1 = shoulder_y.max(neck_y0 + 2.0);
        (
            [face_x0, face_y0, face_x1, chin_y],
            [
                fg_cx - face_w * 0.24,
                neck_y0,
                fg_cx + face_w * 0.24,
                neck_y1,
            ],
            shoulder_y,
        )
    };

    let face_w = (face_bbox[2] - face_bbox[0]).max(16.0);
    let face_h = (face_bbox[3] - face_bbox[1]).max(16.0);
    let face_cx = (face_bbox[0] + face_bbox[2]) * 0.5;
    let chin_y = face_bbox[3];

    // 估算主发色中位 Lab（用于排除额头浅色刘海干扰眼睛，以及检测异色发饰）
    let hair_lab = estimate_dominant_hair_lab(raw, w, h, fg_bbox, face_bbox);

    // 5. 脸内对称双峰定位左右眼框与瞳孔中心
    let (right_eye_box, left_eye_box, right_pupil, left_pupil) =
        detect_symmetric_eyes(raw, w, h, face_bbox, hair_lab);

    // 6. 嘴巴位置定位（在双瞳下方与下巴之间结合暖红唇线梯度与黄金比例）
    let eye_mid_y = (right_pupil[1] + left_pupil[1]) * 0.5;
    let inter_eye = (left_pupil[0] - right_pupil[0]).max(face_w * 0.24);
    let mouth_prior_y = eye_mid_y + (chin_y - eye_mid_y) * 0.56;
    let mouth_y_lo = (eye_mid_y + (chin_y - eye_mid_y) * 0.40).round() as usize;
    let mouth_y_hi = (chin_y - (chin_y - eye_mid_y) * 0.16).round() as usize;
    let mouth_x_lo = (face_cx - inter_eye * 0.22).max(0.0).round() as usize;
    let mouth_x_hi = (face_cx + inter_eye * 0.22).min((w - 1) as f32).round() as usize;

    let mut best_mouth_y = mouth_prior_y;
    let mut best_mouth_score = 0.0f32;
    if mouth_y_lo < mouth_y_hi && mouth_x_lo < mouth_x_hi {
        for y in mouth_y_lo.max(2)..mouth_y_hi.min(h.saturating_sub(2)) {
            let mut row_score = 0.0f32;
            for x in mouth_x_lo..=mouth_x_hi {
                let p = (y * w + x) * 4;
                if raw[p + 3] < 160 {
                    continue;
                }
                let lu = luma_at(raw, w, x, y - 2);
                let lc = luma_at(raw, w, x, y);
                let ld = luma_at(raw, w, x, y + 2);
                // 唇线通常是上下皮肤均较亮、中间一条微暗微暖红的横弧
                let valley = ((lu + ld) * 0.5 - lc).max(0.0);
                let r = raw[p] as f32 / 255.0;
                let g = raw[p + 1] as f32 / 255.0;
                let warm_lip = (r - g).max(0.0);
                row_score += valley * (1.0 + warm_lip * 2.0);
            }
            let dist_prior = ((y as f32 - mouth_prior_y) / (face_h * 0.14)).abs();
            let weighted = row_score * (-0.5 * dist_prior * dist_prior).exp();
            if weighted > best_mouth_score {
                best_mouth_score = weighted;
                best_mouth_y = y as f32;
            }
        }
    }
    let mouth_y = if best_mouth_score > 0.12 {
        best_mouth_y * 0.72 + mouth_prior_y * 0.28
    } else {
        mouth_prior_y
    };
    let eye_to_chin = (chin_y - eye_mid_y).max(2.0);
    let mouth_lo = eye_mid_y + (eye_to_chin * 0.25).clamp(1.0, 6.0);
    let mouth_hi = (chin_y - (eye_to_chin * 0.15).clamp(1.0, 4.0)).max(mouth_lo);
    let mouth_center = [face_cx, safe_clamp(mouth_y, mouth_lo, mouth_hi)];
    let mouth_w_hi = (face_w * 0.36).max(3.0);
    let mouth_w_lo = (face_w * 0.20).clamp(2.0, 14.0).min(mouth_w_hi);
    let mouth_width = safe_clamp(inter_eye * 0.42, mouth_w_lo, mouth_w_hi);

    // 7. 头部总框（发顶至下巴下方少许）
    let head_y0 = fy0 as f32;
    let head_y1 = (chin_y + face_h * 0.08).min(fy1 as f32);
    let mut head_x0 = face_bbox[0];
    let mut head_x1 = face_bbox[2];
    for y in (head_y0 as usize)..(head_y1 as usize).min(h) {
        let row = y * w;
        for x in fx0..fx1 {
            if raw[(row + x) * 4 + 3] > 32 && (x as f32 - face_cx).abs() <= face_w * 1.15 {
                head_x0 = head_x0.min(x as f32);
                head_x1 = head_x1.max((x + 1) as f32);
            }
        }
    }
    let head_bbox = [head_x0, head_y0, head_x1, head_y1];

    // 8. 检测头侧异色发饰（如晶蝶、发卡、丝带；严格限制在肩线以上头部区域，绝不误切衣领/荷叶边）
    let accessory_boxes =
        detect_head_accessories(raw, w, h, head_bbox, face_bbox, shoulder_y, hair_lab);

    let lm = AnimeFaceLandmarks {
        canvas_width: w as u32,
        canvas_height: h as u32,
        fg_bbox,
        head_bbox,
        face_bbox,
        left_eye_box,
        right_eye_box,
        left_pupil,
        right_pupil,
        mouth_center,
        mouth_width,
        neck_box,
        shoulder_y,
        accessory_boxes,
    };
    lm.validate()?;
    Ok(lm)
}

fn detect_symmetric_eyes(
    raw: &[u8],
    w: usize,
    h: usize,
    face_bbox: [f32; 4],
    hair_lab: [f32; 3],
) -> ([f32; 4], [f32; 4], [f32; 2], [f32; 2]) {
    let fw = (face_bbox[2] - face_bbox[0]).max(16.0);
    let fh = (face_bbox[3] - face_bbox[1]).max(16.0);
    let face_cx = (face_bbox[0] + face_bbox[2]) * 0.5;

    let band_x0 = (face_bbox[0] + fw * 0.05).floor().max(0.0) as usize;
    let band_x1 = (face_bbox[2] - fw * 0.05).ceil().min(w as f32) as usize;
    let band_y0 = (face_bbox[1] + fh * 0.30).floor().max(0.0) as usize;
    let band_y1 = (face_bbox[1] + fh * 0.68).ceil().min(h as f32) as usize;

    let bw = band_x1.saturating_sub(band_x0);
    let bh = band_y1.saturating_sub(band_y0);
    if bw < 16 || bh < 8 {
        return fallback_eyes(face_bbox);
    }

    // 计算眼部显著度图（暗睫毛 + 彩瞳色 + 垂直强边，抑制暖肤与浅主发色）
    let mut score_map = vec![0.0f32; bw * bh];
    for by in 0..bh {
        let y = band_y0 + by;
        for bx in 0..bw {
            let x = band_x0 + bx;
            let p = (y * w + x) * 4;
            if raw[p + 3] < 160 {
                continue;
            }
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            if is_anime_skin(r, g, b) {
                continue;
            }
            let (sat, val) = rgb_sat_val(r, g, b);
            let lab = rgb_to_lab(r, g, b);
            let d_hair = lab_dist(lab, hair_lab);

            // 若像素非常接近头顶主发色且偏亮低饱和（浅色刘海），显著降权避免误认刘海为眼睛
            let hair_damp = if d_hair < 16.0 && val > 0.55 {
                0.08
            } else if d_hair < 24.0 && val > 0.65 {
                0.28
            } else {
                1.0
            };

            let dark_lash_pupil = (0.58 - val).max(0.0) * 2.4;
            let colored_iris = if val < 0.85 && sat > 0.16 {
                sat * 1.9
            } else {
                0.0
            };
            let vgrad = if y > 0 && y + 1 < h {
                (luma_at(raw, w, x, y - 1) - luma_at(raw, w, x, y + 1)).abs() * 1.2
            } else {
                0.0
            };
            let total = (dark_lash_pupil + colored_iris + vgrad) * hair_damp;
            score_map[by * bw + bx] = total;
        }
    }

    // 积分图加速滑窗响应
    let iw = bw + 1;
    let ih = bh + 1;
    let mut integral = vec![0.0f32; iw * ih];
    for by in 0..bh {
        let mut row_acc = 0.0f32;
        for bx in 0..bw {
            row_acc += score_map[by * bw + bx];
            integral[(by + 1) * iw + (bx + 1)] = integral[by * iw + (bx + 1)] + row_acc;
        }
    }
    let rect_sum = |x0: usize, y0: usize, x1: usize, y1: usize| -> f32 {
        let x0 = x0.min(bw);
        let x1 = x1.min(bw);
        let y0 = y0.min(bh);
        let y1 = y1.min(bh);
        if x1 <= x0 || y1 <= y0 {
            return 0.0;
        }
        integral[y1 * iw + x1] - integral[y0 * iw + x1] - integral[y1 * iw + x0]
            + integral[y0 * iw + x0]
    };

    let win_w_hi = ((bw as f32) * 0.42).max(2.0);
    let win_w_lo = 10.0f32.min(win_w_hi).max(2.0);
    let win_w = (safe_clamp((fw * 0.25).round(), win_w_lo, win_w_hi) as usize).max(2);
    let win_h_hi = ((bh as f32) * 0.65).max(2.0);
    let win_h_lo = 8.0f32.min(win_h_hi).max(2.0);
    let win_h = (safe_clamp((fh * 0.16).round(), win_h_lo, win_h_hi) as usize).max(2);
    let hw = win_w / 2;
    let hh = win_h / 2;

    // 联合对称双峰搜索（右眼在画面左 face_cx - dx，左眼在画面右 face_cx + dx）
    let dx_min = (fw * 0.17).round() as usize;
    let dx_max = (fw * 0.34).round() as usize;
    let mut best_pair_score = -1.0f32;
    let mut best_r_center = [face_cx - fw * 0.25, face_bbox[1] + fh * 0.48];
    let mut best_l_center = [face_cx + fw * 0.25, face_bbox[1] + fh * 0.48];

    let step = ((fw / 80.0).floor() as usize).max(1);
    for by in (hh..bh.saturating_sub(hh)).step_by(step) {
        let cy = (band_y0 + by) as f32;
        // 轻微先验偏置：典型动漫眼睛位于 face_y0 + 0.47 * fh 附近
        let y_rel = (cy - face_bbox[1]) / fh;
        let y_prior = (-((y_rel - 0.48) / 0.16).powi(2)).exp();

        for dx in (dx_min..=dx_max).step_by(step) {
            let rx_abs = face_cx - dx as f32;
            let lx_abs = face_cx + dx as f32;
            if rx_abs < band_x0 as f32 + hw as f32 || lx_abs > band_x1 as f32 - hw as f32 {
                continue;
            }
            let rbx = (rx_abs - band_x0 as f32).round() as usize;
            let lbx = (lx_abs - band_x0 as f32).round() as usize;

            let s_r = rect_sum(rbx.saturating_sub(hw), by.saturating_sub(hh), rbx + hw, by + hh);
            let s_l = rect_sum(lbx.saturating_sub(hw), by.saturating_sub(hh), lbx + hw, by + hh);
            if s_r <= 0.1 || s_l <= 0.1 {
                continue;
            }
            // 使用几何平均奖励左右强对称双峰（抑制单侧噪声）
            let pair_score = (s_r * s_l).sqrt() * (0.65 + 0.35 * y_prior);
            if pair_score > best_pair_score {
                best_pair_score = pair_score;
                best_r_center = [rx_abs, cy];
                best_l_center = [lx_abs, cy];
            }
        }
    }

    if best_pair_score <= 0.5 {
        return fallback_eyes(face_bbox);
    }

    // 各自在最佳窗内精细计算瞳孔加权质心与规范眼框尺寸
    let eye_pair_half_gap = ((best_l_center[0] - best_r_center[0]) * 0.45).max(2.0);
    let refine_eye = |center: [f32; 2]| -> ([f32; 4], [f32; 2]) {
        let half_w = (fw * 0.155).max(4.0).min(eye_pair_half_gap);
        let half_h = (fh * 0.105).max(4.0);
        let ex0 = (center[0] - half_w).floor().max(0.0) as usize;
        let ex1 = (center[0] + half_w).ceil().min(w as f32) as usize;
        let ey0 = (center[1] - half_h).floor().max(0.0) as usize;
        let ey1 = (center[1] + half_h).ceil().min(h as f32) as usize;

        // 瞳孔质心：聚焦于眼框垂直中下 75%（避开最顶部上睫毛弧线）的高饱和/深色虹膜
        let p_y0 = ey0 + ((ey1.saturating_sub(ey0)) as f32 * 0.22) as usize;
        let mut sum_x = 0.0f64;
        let mut sum_y = 0.0f64;
        let mut sum_w = 0.0f64;
        let mut min_ex = ex1;
        let mut max_ex = ex0;
        let mut min_ey = ey1;
        let mut max_ey = ey0;

        for y in ey0..ey1 {
            for x in ex0..ex1 {
                let p = (y * w + x) * 4;
                if raw[p + 3] < 160 {
                    continue;
                }
                let r = raw[p];
                let g = raw[p + 1];
                let b = raw[p + 2];
                if is_anime_skin(r, g, b) {
                    continue;
                }
                let (sat, val) = rgb_sat_val(r, g, b);
                let lab = rgb_to_lab(r, g, b);
                if lab_dist(lab, hair_lab) < 14.0 && val > 0.62 {
                    continue;
                }
                let is_feature = val < 0.62 || (sat > 0.18 && val < 0.88);
                if is_feature {
                    min_ex = min_ex.min(x);
                    max_ex = max_ex.max(x + 1);
                    min_ey = min_ey.min(y);
                    max_ey = max_ey.max(y + 1);
                }
                if y >= p_y0 && (sat > 0.18 || val < 0.45) {
                    let wt = (sat * 2.2 + (0.65 - val).max(0.0) * 1.8) as f64;
                    sum_x += (x as f64 + 0.5) * wt;
                    sum_y += (y as f64 + 0.5) * wt;
                    sum_w += wt;
                }
            }
        }

        let pupil = if sum_w > 1.0 {
            [(sum_x / sum_w) as f32, (sum_y / sum_w) as f32]
        } else {
            center
        };

        let box_w = if max_ex > min_ex {
            safe_clamp((max_ex - min_ex) as f32 * 1.12, fw * 0.21, fw * 0.34)
        } else {
            fw * 0.26
        };
        let box_h = if max_ey > min_ey {
            safe_clamp((max_ey - min_ey) as f32 * 1.12, fh * 0.13, fh * 0.24)
        } else {
            fh * 0.17
        };

        let bx0 = (pupil[0] - box_w * 0.5).max(face_bbox[0]);
        let by0 = (pupil[1] - box_h * 0.54).max(face_bbox[1]);
        let bx1 = (pupil[0] + box_w * 0.5).min(face_bbox[2]).max(bx0 + 2.0);
        let by1 = (pupil[1] + box_h * 0.46).min(face_bbox[3]).max(by0 + 2.0);
        ([bx0, by0, bx1, by1], pupil)
    };

    let (r_box, r_pupil) = refine_eye(best_r_center);
    let (l_box, l_pupil) = refine_eye(best_l_center);
    if l_pupil[0] <= r_pupil[0] + 1.0 {
        return fallback_eyes(face_bbox);
    }
    (r_box, l_box, r_pupil, l_pupil)
}

fn fallback_eyes(face_bbox: [f32; 4]) -> ([f32; 4], [f32; 4], [f32; 2], [f32; 2]) {
    let fw = face_bbox[2] - face_bbox[0];
    let fh = face_bbox[3] - face_bbox[1];
    let cx = (face_bbox[0] + face_bbox[2]) * 0.5;
    let ey = face_bbox[1] + fh * 0.48;
    let dx = fw * 0.25;
    let ew = fw * 0.25;
    let eh = fh * 0.16;
    let rp = [cx - dx, ey];
    let lp = [cx + dx, ey];
    let rb = [rp[0] - ew * 0.5, rp[1] - eh * 0.5, rp[0] + ew * 0.5, rp[1] + eh * 0.5];
    let lb = [lp[0] - ew * 0.5, lp[1] - eh * 0.5, lp[0] + ew * 0.5, lp[1] + eh * 0.5];
    (rb, lb, rp, lp)
}

fn estimate_dominant_hair_lab(
    raw: &[u8],
    w: usize,
    h: usize,
    fg_bbox: [f32; 4],
    face_bbox: [f32; 4],
) -> [f32; 3] {
    let y0 = fg_bbox[1].max(0.0) as usize;
    let y1 = (face_bbox[1] + (face_bbox[3] - face_bbox[1]) * 0.45)
        .min(h as f32)
        .max(y0 as f32 + 1.0) as usize;
    let x0 = (face_bbox[0] - (face_bbox[2] - face_bbox[0]) * 0.45).max(0.0) as usize;
    let x1 = (face_bbox[2] + (face_bbox[2] - face_bbox[0]) * 0.45).min(w as f32) as usize;

    let mut samples = Vec::new();
    let step = (((x1 - x0) / 40).max(1)).min(4);
    for y in (y0..y1).step_by(step) {
        for x in (x0..x1).step_by(step) {
            let p = (y * w + x) * 4;
            if raw[p + 3] < 200 {
                continue;
            }
            if is_anime_skin(raw[p], raw[p + 1], raw[p + 2]) {
                continue;
            }
            samples.push(rgb_to_lab(raw[p], raw[p + 1], raw[p + 2]));
        }
    }
    if samples.is_empty() {
        [60.0, 0.0, 0.0]
    } else {
        median_lab(&samples)
    }
}

/// 检测头侧异色发饰连通域（如晶蝶发饰及其下方相连的精致流苏链，严格限制在肩线以上）。
fn detect_head_accessories(
    raw: &[u8],
    w: usize,
    h: usize,
    head_bbox: [f32; 4],
    face_bbox: [f32; 4],
    shoulder_y: f32,
    hair_lab: [f32; 3],
) -> Vec<[f32; 4]> {
    let hx0 = head_bbox[0].floor().max(0.0) as usize;
    let hy0 = head_bbox[1].floor().max(0.0) as usize;
    let hx1 = head_bbox[2].ceil().min(w as f32) as usize;
    let hy1 = (head_bbox[3] + (face_bbox[3] - face_bbox[1]) * 0.15)
        .min((shoulder_y - 4.0).max(head_bbox[1] + 16.0))
        .ceil()
        .min(h as f32) as usize;
    let rw = hx1.saturating_sub(hx0);
    let rh = hy1.saturating_sub(hy0);
    if rw < 16 || rh < 16 {
        return Vec::new();
    }

    let fw = face_bbox[2] - face_bbox[0];
    let fh = face_bbox[3] - face_bbox[1];
    // 内脸核心区（排除双眼/嘴/腮红被误识别成发饰）
    let inner_face = [
        face_bbox[0] + fw * 0.04,
        face_bbox[1] + fh * 0.24,
        face_bbox[2] - fw * 0.04,
        face_bbox[3] + fh * 0.05,
    ];

    let mut acc_mask = vec![false; rw * rh];
    for ry in 0..rh {
        let y = hy0 + ry;
        for rx in 0..rw {
            let x = hx0 + rx;
            let xf = x as f32;
            let yf = y as f32;
            if xf >= inner_face[0]
                && xf <= inner_face[2]
                && yf >= inner_face[1]
                && yf <= inner_face[3]
            {
                continue;
            }
            let p = (y * w + x) * 4;
            if raw[p + 3] < 160 {
                continue;
            }
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            if is_anime_skin(r, g, b) {
                continue;
            }
            let lab = rgb_to_lab(r, g, b);
            let de = lab_dist(lab, hair_lab);
            let chroma = lab[1].hypot(lab[2]);
            let (sat, val) = rgb_sat_val(r, g, b);
            // 高饱和异色核心（如晶蝶宝蓝/紫翼）或伴随高饱和色的极深黑紫描边
            let vivid_outlier = de > 25.0 && chroma > 32.0 && sat > 0.34 && val > 0.18;
            let dark_ornament_rim = de > 42.0 && val < 0.24;
            if vivid_outlier || dark_ornament_rim {
                acc_mask[ry * rw + rx] = true;
            }
        }
    }

    // 1 次轻度形态学膨胀粘合蝴蝶翼与外框描边
    let mut dilated = acc_mask.clone();
    for ry in 1..rh.saturating_sub(1) {
        for rx in 1..rw.saturating_sub(1) {
            if acc_mask[ry * rw + rx] {
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        dilated[((ry as i32 + dy) as usize) * rw + ((rx as i32 + dx) as usize)] =
                            true;
                    }
                }
            }
        }
    }

    let head_area = (rw * rh) as f32;
    let min_area = ((fw * 0.11).powi(2)).max(42.0);
    let max_area = head_area * 0.22;

    let mut visited = vec![false; rw * rh];
    let mut q = VecDeque::new();
    let mut candidates: Vec<(f32, [f32; 4])> = Vec::new();

    for sy in 0..rh {
        for sx in 0..rw {
            let sidx = sy * rw + sx;
            if !dilated[sidx] || visited[sidx] {
                continue;
            }
            visited[sidx] = true;
            q.push_back((sx, sy));
            let mut raw_cnt = 0usize;
            let mut vivid_cnt = 0usize;
            let mut x0 = sx;
            let mut y0 = sy;
            let mut x1 = sx + 1;
            let mut y1 = sy + 1;

            while let Some((cx, cy)) = q.pop_front() {
                if acc_mask[cy * rw + cx] {
                    raw_cnt += 1;
                    let gx = hx0 + cx;
                    let gy = hy0 + cy;
                    let p = (gy * w + gx) * 4;
                    let (sat, val) = rgb_sat_val(raw[p], raw[p + 1], raw[p + 2]);
                    if sat > 0.34 && val > 0.20 {
                        vivid_cnt += 1;
                    }
                }
                x0 = x0.min(cx);
                y0 = y0.min(cy);
                x1 = x1.max(cx + 1);
                y1 = y1.max(cy + 1);
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx >= rw || ny >= rh {
                        continue;
                    }
                    let nidx = ny * rw + nx;
                    if dilated[nidx] && !visited[nidx] {
                        visited[nidx] = true;
                        q.push_back((nx, ny));
                    }
                }
            }

            let area_f = raw_cnt as f32;
            let gy0_cand = (hy0 + y0) as f32;
            // 必须包含显著比例的高饱和色彩翼，且主体顶部位于头部中上区（过滤颈/衣领/胸口服饰误检）
            if area_f >= min_area
                && area_f <= max_area
                && vivid_cnt as f32 >= area_f * 0.28
                && gy0_cand <= face_bbox[1] + fh * 0.68
            {
                let mut gx0 = (hx0 + x0) as f32;
                let gy0 = gy0_cand;
                let mut gx1 = (hx0 + x1) as f32;
                let mut gy1 = (hy0 + y1) as f32;

                // 若发饰位于头部上侧，向下轻度检查是否有紧连的细垂星链流苏并纳入发饰框（绝不越过肩线侵入上衣！）
                let tassel_max_y = (gy1 + fh * 0.85)
                    .min((shoulder_y - 4.0).max(gy1))
                    .min(h as f32);
                let mut tassel_bottom = gy1;
                let mut miss_rows = 0usize;
                for ty in (gy1 as usize)..(tassel_max_y as usize) {
                    let mut hit_row = false;
                    for tx in (gx0 as usize)..(gx1 as usize).min(w) {
                        let p = (ty * w + tx) * 4;
                        if raw[p + 3] < 160 || is_anime_skin(raw[p], raw[p + 1], raw[p + 2]) {
                            continue;
                        }
                        let lab = rgb_to_lab(raw[p], raw[p + 1], raw[p + 2]);
                        // 流苏金属链/白星点：与背景发色存在局部高边缘对比或显著亮度偏离
                        let edge = if tx > 0 && tx + 1 < w {
                            (luma_at(raw, w, tx - 1, ty) - luma_at(raw, w, tx + 1, ty)).abs()
                        } else {
                            0.0
                        };
                        if lab_dist(lab, hair_lab) > 17.0 && edge > 0.10 {
                            hit_row = true;
                            break;
                        }
                    }
                    if hit_row {
                        tassel_bottom = (ty + 2) as f32;
                        miss_rows = 0;
                    } else {
                        miss_rows += 1;
                        if miss_rows > 10 {
                            break;
                        }
                    }
                }
                gy1 = tassel_bottom.min(h as f32);
                gx0 = (gx0 - 3.0).max(0.0);
                gx1 = (gx1 + 3.0).min(w as f32);
                candidates.push((area_f, [gx0, (gy0 - 3.0).max(0.0), gx1, gy1]));
            }
        }
    }

    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    candidates.into_iter().take(2).map(|(_, b)| b).collect()
}

// ============================================================================
// Stage 2 & 3：多尺度 Sobel 梯度 NCC 亚像素刚性配准 + Reinhard 色彩校准
// ============================================================================

/// 对云端辅助补全图执行 1/4 → 1/2 → 1/1 金字塔刚性配准 `(dx, dy, scale)`、
/// 低 NCC 防重影熔断（使用默认阈值 `MIN_CLOUD_ALIGN_NCC`）与非遮挡公共锚区 Reinhard 色彩校准。
pub fn align_auxiliary_to_source(
    src: &RgbaImage,
    aux_raw: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
    slot: &str,
) -> (Option<RgbaImage>, AuxiliaryAlignReport) {
    align_auxiliary_to_source_with_threshold(src, aux_raw, landmarks, slot, MIN_CLOUD_ALIGN_NCC)
}

/// 带自定义最低 Sobel 梯度 NCC 阈值 `min_align_ncc` 的多尺度亚像素刚性配准与色彩校准。
pub fn align_auxiliary_to_source_with_threshold(
    src: &RgbaImage,
    aux_raw: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
    slot: &str,
    min_align_ncc: f32,
) -> (Option<RgbaImage>, AuxiliaryAlignReport) {
    let (w, h) = src.dimensions();
    let (aw, ah) = aux_raw.dimensions();
    if w < 2 || h < 2 || aw < 2 || ah < 2 {
        return (
            None,
            AuxiliaryAlignReport {
                slot: slot.to_string(),
                source: "cloud_rejected_fallback".to_string(),
                dx: 0.0,
                dy: 0.0,
                scale: 1.0,
                ncc_score: 0.0,
                note: format!(
                    "rejected cloud image due to tiny dimensions (src={}x{}, aux={}x{})",
                    w, h, aw, ah
                ),
            },
        );
    }

    let threshold = if min_align_ncc.is_finite() {
        min_align_ncc.clamp(0.0, 1.0)
    } else {
        MIN_CLOUD_ALIGN_NCC
    };

    let aux = if (aw, ah) != (w, h) {
        imageops::resize(aux_raw, w, h, imageops::FilterType::Lanczos3)
    } else {
        aux_raw.clone()
    };

    // 构建避开云端有意修改区域的非遮挡锚区掩码
    let anchor_mask = build_alignment_anchor_mask(src, landmarks, slot);
    let src_grad = compute_sobel_magnitude(src);
    let aux_grad = compute_sobel_magnitude(&aux);

    // 3 级金字塔：1/4 -> 1/2 -> 1/1
    let (g_src_4, m_4, w4, h4) = downsample_field(&src_grad, &anchor_mask, w as usize, h as usize, 4);
    let (g_aux_4, _, _, _) = downsample_field(&aux_grad, &anchor_mask, w as usize, h as usize, 4);

    let (g_src_2, m_2, w2, h2) = downsample_field(&src_grad, &anchor_mask, w as usize, h as usize, 2);
    let (g_aux_2, _, _, _) = downsample_field(&aux_grad, &anchor_mask, w as usize, h as usize, 2);

    // 1/4 粗搜：scale ∈ [0.94, 1.06] (step 0.02), dx/dy ∈ [-32, 32] (step 4px => 1/4 图 step 1px)
    let mut best_dx = 0.0f32;
    let mut best_dy = 0.0f32;
    let mut best_scale = 1.0f32;
    let mut best_ncc = -1.0f32;

    for si in -3i32..=3 {
        let sc = 1.0 + si as f32 * 0.02;
        for dy4 in -8i32..=8 {
            for dx4 in -8i32..=8 {
                let ncc = eval_grad_ncc(
                    &g_src_4,
                    &m_4,
                    &g_aux_4,
                    w4,
                    h4,
                    dx4 as f32,
                    dy4 as f32,
                    sc,
                );
                if ncc > best_ncc {
                    best_ncc = ncc;
                    best_dx = dx4 as f32 * 4.0;
                    best_dy = dy4 as f32 * 4.0;
                    best_scale = sc;
                }
            }
        }
    }

    // 1/2 中精搜：scale ± 0.02 (step 0.005), dx/dy ± 6px (step 2px => 1/2 图 step 1px)
    let (c_dx, c_dy, c_sc) = (best_dx, best_dy, best_scale);
    best_ncc = -1.0;
    for si in -4i32..=4 {
        let sc = (c_sc + si as f32 * 0.005).clamp(0.92, 1.08);
        for ddy in -3i32..=3 {
            for ddx in -3i32..=3 {
                let dx = c_dx + ddx as f32 * 2.0;
                let dy = c_dy + ddy as f32 * 2.0;
                let ncc = eval_grad_ncc(&g_src_2, &m_2, &g_aux_2, w2, h2, dx * 0.5, dy * 0.5, sc);
                if ncc > best_ncc {
                    best_ncc = ncc;
                    best_dx = dx;
                    best_dy = dy;
                    best_scale = sc;
                }
            }
        }
    }

    // 1/1 亚像素精搜：scale ± 0.006 (step 0.003), dx/dy ± 2.0px (step 0.5px)
    let (m_dx, m_dy, m_sc) = (best_dx, best_dy, best_scale);
    best_ncc = -1.0;
    for si in -2i32..=2 {
        let sc = (m_sc + si as f32 * 0.003).clamp(0.92, 1.08);
        for ddy in -4i32..=4 {
            for ddx in -4i32..=4 {
                let dx = m_dx + ddx as f32 * 0.5;
                let dy = m_dy + ddy as f32 * 0.5;
                let ncc = eval_grad_ncc(
                    &src_grad,
                    &anchor_mask,
                    &aux_grad,
                    w as usize,
                    h as usize,
                    dx,
                    dy,
                    sc,
                );
                if ncc > best_ncc {
                    best_ncc = ncc;
                    best_dx = dx;
                    best_dy = dy;
                    best_scale = sc;
                }
            }
        }
    }

    if !best_ncc.is_finite() || best_ncc < threshold {
        return (
            None,
            AuxiliaryAlignReport {
                slot: slot.to_string(),
                source: "cloud_rejected_fallback".to_string(),
                dx: best_dx,
                dy: best_dy,
                scale: best_scale,
                ncc_score: if best_ncc.is_finite() { best_ncc } else { 0.0 },
                note: format!(
                    "rejected cloud image (NCC {:.3} < threshold {:.2}) to prevent ghosting",
                    best_ncc, threshold
                ),
            },
        );
    }

    // 按最佳刚性参数双线性重采样到原画坐标系 + 非遮挡公共锚区 Reinhard 色彩校准
    let mut warped = warp_rigid_bilinear(&aux, best_dx, best_dy, best_scale);
    reinhard_color_match_anchor(src, &mut warped, &anchor_mask);

    (
        Some(warped),
        AuxiliaryAlignReport {
            slot: slot.to_string(),
            source: "cloud_aligned".to_string(),
            dx: best_dx,
            dy: best_dy,
            scale: best_scale,
            ncc_score: best_ncc,
            note: format!(
                "aligned via 3-level Sobel NCC (dx={:.2}, dy={:.2}, scale={:.4}, ncc={:.3}) + Reinhard color match",
                best_dx, best_dy, best_scale, best_ncc
            ),
        },
    )
}

fn build_alignment_anchor_mask(
    src: &RgbaImage,
    lm: &AnimeFaceLandmarks,
    slot: &str,
) -> Vec<bool> {
    let w = src.width() as usize;
    let h = src.height() as usize;
    let raw = src.as_raw();
    let mut mask = vec![false; w * h];

    let fb = lm.face_bbox;
    let fw = fb[2] - fb[0];
    let fh = fb[3] - fb[1];
    let hb = lm.head_bbox;

    // 锚区范围覆盖头/脸/上肩轮廓，精准剔除对应 slot 云端会修改的局部编辑区
    let roi = [
        (hb[0] - fw * 0.35).max(0.0),
        (hb[1] - fh * 0.10).max(0.0),
        (hb[2] + fw * 0.35).min(w as f32),
        (lm.shoulder_y + fh * 0.65).min(h as f32),
    ];

    let x0 = roi[0].floor() as usize;
    let y0 = roi[1].floor() as usize;
    let x1 = roi[2].ceil().min(w as f32) as usize;
    let y1 = roi[3].ceil().min(h as f32) as usize;

    for y in y0..y1 {
        let yf = y as f32;
        for x in x0..x1 {
            let xf = x as f32;
            if raw[(y * w + x) * 4 + 3] < 80 {
                continue;
            }
            let excluded = match slot {
                "face_clean" => {
                    // 排除额头和眉区刘海被掀开的编辑带
                    xf >= fb[0] - fw * 0.08
                        && xf <= fb[2] + fw * 0.08
                        && yf >= hb[1]
                        && yf <= fb[1] + fh * 0.42
                }
                "eyes_sclera_clean" => {
                    point_in_expanded_box(xf, yf, lm.left_eye_box, 2.0)
                        || point_in_expanded_box(xf, yf, lm.right_eye_box, 2.0)
                }
                "mouth_open_ref" => {
                    (xf - lm.mouth_center[0]).abs() <= lm.mouth_width * 0.85
                        && (yf - lm.mouth_center[1]).abs() <= lm.mouth_width * 0.65
                }
                "hair_back_clean" => {
                    // 排除中心脸部与前胸，重点对齐头廓与外围长发波浪轮廓
                    xf >= fb[0] && xf <= fb[2] && yf >= fb[1] && yf <= lm.shoulder_y + fh * 0.3
                }
                _ => false,
            };
            if !excluded {
                mask[y * w + x] = true;
            }
        }
    }
    mask
}

fn compute_sobel_magnitude(img: &RgbaImage) -> Vec<f32> {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let raw = img.as_raw();
    let mut lum = vec![0.0f32; w * h];
    for i in 0..(w * h) {
        let a = raw[i * 4 + 3] as f32 / 255.0;
        let l = (0.299 * raw[i * 4] as f32
            + 0.587 * raw[i * 4 + 1] as f32
            + 0.114 * raw[i * 4 + 2] as f32)
            / 255.0;
        lum[i] = l * a;
    }

    let mut grad = vec![0.0f32; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let tl = lum[(y - 1) * w + (x - 1)];
            let tc = lum[(y - 1) * w + x];
            let tr = lum[(y - 1) * w + (x + 1)];
            let ml = lum[y * w + (x - 1)];
            let mr = lum[y * w + (x + 1)];
            let bl = lum[(y + 1) * w + (x - 1)];
            let bc = lum[(y + 1) * w + x];
            let br = lum[(y + 1) * w + (x + 1)];
            let gx = -tl + tr - 2.0 * ml + 2.0 * mr - bl + br;
            let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
            grad[y * w + x] = gx.hypot(gy);
        }
    }
    grad
}

fn downsample_field(
    field: &[f32],
    mask: &[bool],
    w: usize,
    h: usize,
    factor: usize,
) -> (Vec<f32>, Vec<bool>, usize, usize) {
    let nw = (w / factor).max(1);
    let nh = (h / factor).max(1);
    let mut out_f = vec![0.0f32; nw * nh];
    let mut out_m = vec![false; nw * nh];
    for ny in 0..nh {
        for nx in 0..nw {
            let mut sum = 0.0f32;
            let mut cnt = 0usize;
            let mut m_cnt = 0usize;
            for dy in 0..factor {
                let sy = ny * factor + dy;
                if sy >= h {
                    continue;
                }
                for dx in 0..factor {
                    let sx = nx * factor + dx;
                    if sx >= w {
                        continue;
                    }
                    sum += field[sy * w + sx];
                    cnt += 1;
                    if mask[sy * w + sx] {
                        m_cnt += 1;
                    }
                }
            }
            if cnt > 0 {
                out_f[ny * nw + nx] = sum / cnt as f32;
                out_m[ny * nw + nx] = m_cnt * 2 >= cnt;
            }
        }
    }
    (out_f, out_m, nw, nh)
}

#[allow(clippy::too_many_arguments)]
fn eval_grad_ncc(
    src_g: &[f32],
    mask: &[bool],
    aux_g: &[f32],
    w: usize,
    h: usize,
    dx: f32,
    dy: f32,
    scale: f32,
) -> f32 {
    if w < 2 || h < 2 || src_g.len() < w * h || mask.len() < w * h || aux_g.len() < w * h {
        return 0.0;
    }
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let wf = (w - 1) as f32;
    let hf = (h - 1) as f32;

    let mut sum_a = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut sum_aa = 0.0f64;
    let mut sum_bb = 0.0f64;
    let mut sum_ab = 0.0f64;
    let mut count = 0usize;

    // 在大分辨率 1/1 层隔点采样（步长 2）兼顾速度与亚像素精度
    let stride = if w * h > 300_000 { 2 } else { 1 };
    for y in (1..h.saturating_sub(1)).step_by(stride) {
        let sy = (y as f32 - cy) * scale + cy + dy;
        if sy < 0.0 || sy >= hf {
            continue;
        }
        let y0 = sy.floor() as usize;
        let ty = sy - y0 as f32;
        let row = y * w;
        for x in (1..w.saturating_sub(1)).step_by(stride) {
            if !mask[row + x] {
                continue;
            }
            let sx = (x as f32 - cx) * scale + cx + dx;
            if sx < 0.0 || sx >= wf {
                continue;
            }
            let x0 = sx.floor() as usize;
            let tx = sx - x0 as f32;

            let v00 = aux_g[y0 * w + x0];
            let v10 = aux_g[y0 * w + x0 + 1];
            let v01 = aux_g[(y0 + 1) * w + x0];
            let v11 = aux_g[(y0 + 1) * w + x0 + 1];
            let b = ((v00 * (1.0 - tx) + v10 * tx) * (1.0 - ty)
                + (v01 * (1.0 - tx) + v11 * tx) * ty) as f64;
            let a = src_g[row + x] as f64;

            sum_a += a;
            sum_b += b;
            sum_aa += a * a;
            sum_bb += b * b;
            sum_ab += a * b;
            count += 1;
        }
    }

    if count < 32 {
        return 0.0;
    }
    let n = count as f64;
    let var_a = (sum_aa - (sum_a * sum_a) / n).max(0.0);
    let var_b = (sum_bb - (sum_b * sum_b) / n).max(0.0);
    let denom = (var_a * var_b).sqrt();
    if denom < 1e-8 {
        return 0.0;
    }
    let cov = sum_ab - (sum_a * sum_b) / n;
    (cov / denom).clamp(-1.0, 1.0) as f32
}

fn warp_rigid_bilinear(img: &RgbaImage, dx: f32, dy: f32, scale: f32) -> RgbaImage {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let raw = img.as_raw();
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let mut out = RgbaImage::new(w as u32, h as u32);
    let out_raw = out.as_mut();

    for y in 0..h {
        let sy = (y as f32 - cy) * scale + cy + dy;
        for x in 0..w {
            let sx = (x as f32 - cx) * scale + cx + dx;
            let px = sample_rgba_bilinear(raw, w, h, sx, sy);
            let oi = (y * w + x) * 4;
            out_raw[oi] = px[0];
            out_raw[oi + 1] = px[1];
            out_raw[oi + 2] = px[2];
            out_raw[oi + 3] = px[3];
        }
    }
    out
}

fn reinhard_color_match_anchor(src: &RgbaImage, aligned: &mut RgbaImage, anchor_mask: &[bool]) {
    let w = src.width() as usize;
    let h = src.height() as usize;
    let s_raw = src.as_raw();
    let a_raw = aligned.as_raw();

    let mut s_sum = [0.0f64; 3];
    let mut a_sum = [0.0f64; 3];
    let mut s_sq = [0.0f64; 3];
    let mut a_sq = [0.0f64; 3];
    let mut cnt = 0usize;

    for i in 0..(w * h) {
        if !anchor_mask[i] {
            continue;
        }
        if s_raw[i * 4 + 3] < 200 || a_raw[i * 4 + 3] < 200 {
            continue;
        }
        for c in 0..3 {
            let sv = s_raw[i * 4 + c] as f64;
            let av = a_raw[i * 4 + c] as f64;
            s_sum[c] += sv;
            a_sum[c] += av;
            s_sq[c] += sv * sv;
            a_sq[c] += av * av;
        }
        cnt += 1;
    }

    if cnt < 64 {
        return;
    }
    let n = cnt as f64;
    let mut mean_s = [0.0f32; 3];
    let mut mean_a = [0.0f32; 3];
    let mut gain = [1.0f32; 3];
    for c in 0..3 {
        let ms = s_sum[c] / n;
        let ma = a_sum[c] / n;
        let ss = ((s_sq[c] / n) - ms * ms).max(1.0).sqrt();
        let sa = ((a_sq[c] / n) - ma * ma).max(1.0).sqrt();
        mean_s[c] = ms as f32;
        mean_a[c] = ma as f32;
        gain[c] = ((ss / sa) as f32).clamp(0.75, 1.35);
    }

    let dst = aligned.as_mut();
    for px in dst.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        for c in 0..3 {
            let v = (px[c] as f32 - mean_a[c]) * gain[c] + mean_s[c];
            px[c] = v.clamp(0.0, 255.0).round() as u8;
        }
    }
}

// ============================================================================
// Stage 3：零破坏高颜值 16–21 层 Cubism 标准分层提取与盲区修补
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn build_decomposed_layers(
    src: &RgbaImage,
    lm: &AnimeFaceLandmarks,
    face_clean: Option<&RgbaImage>,
    sclera_clean: Option<&RgbaImage>,
    mouth_open_ref: Option<&RgbaImage>,
    hair_back_clean: Option<&RgbaImage>,
) -> Vec<PsdLayer> {
    let w = src.width() as usize;
    let h = src.height() as usize;
    let raw = src.as_raw();

    let fb = lm.face_bbox;
    let fw = (fb[2] - fb[0]).max(16.0);
    let fh = (fb[3] - fb[1]).max(16.0);
    let face_cx = (fb[0] + fb[2]) * 0.5;
    let chin_y = fb[3];
    let hb = lm.head_bbox;

    // 1. 估算代表肤色与主发色（用于精确语义软分割与本地扩散补全）
    let skin_rgb = sample_representative_skin_rgb(raw, w, h, fb, lm.right_eye_box, lm.left_eye_box);
    let hair_lab = estimate_dominant_hair_lab(raw, w, h, lm.fg_bbox, fb);
    let hair_rgb = sample_representative_hair_rgb(raw, w, h, lm.fg_bbox, fb);

    // 仅当检测到的主发色本身属于冷浅色（较高明度 L* > 52 且冷色调 b* < 4）时，
    // 启用冷浅发高光丝带/冰蓝渐紫识别，避免黑发/暖发角色穿浅蓝白衣误判。
    let dominant_hair_is_cool_light = hair_lab[0] > 52.0 && hair_lab[2] < 4.0;

    // 2. 构建精密解剖区域浮点掩码（全部采用平滑羽化，杜绝生硬锯齿）
    let mut accessory_alpha = vec![0.0f32; w * h];
    for &ab in &lm.accessory_boxes {
        extract_accessory_mask(raw, w, h, ab, hair_lab, &mut accessory_alpha);
    }
    // 发饰扣除掩码：在发饰外缘外扩 1.5px 柔边羽化，避免蝴蝶发饰摆动时头发层露出淡淡双影
    let accessory_cutout = build_accessory_cutout_mask(&accessory_alpha, w, h);

    // 肩线以下躯干+双袖+双臂+双手+裙摆完整连通域掩码（零矩形硬切，且吸收外沿非发抗锯齿边杜绝幽灵轮廓！）
    let (body_mask, near_hair_below_shoulder, garment_lab) =
        build_torso_body_mask(raw, w, h, lm, hair_lab, dominant_hair_is_cool_light);

    // 眼眶解剖分解：左右眼各自拆出 (眼白, 虹膜瞳孔, 高光, 睫毛)
    let r_eye = extract_eye_parts(raw, w, h, lm.right_eye_box, lm.right_pupil, sclera_clean, skin_rgb);
    let l_eye = extract_eye_parts(raw, w, h, lm.left_eye_box, lm.left_pupil, sclera_clean, skin_rgb);

    // 脸廓平滑椭蛋掩码（上圆润 + 下巴自然收尖贴合原画轮廓）
    let mut face_oval = vec![0.0f32; w * h];
    let face_cy = fb[1] + fh * 0.48;
    for y in 0..h {
        let yf = y as f32 + 0.5;
        let dy = yf - face_cy;
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let dx = xf - face_cx;
            let nx = dx / (fw * 0.51);
            let ny = if dy < 0.0 {
                dy / (fh * 0.52)
            } else {
                dy / (fh * 0.53)
            };
            let taper_x = if dy > 0.0 {
                let t = (dy / (fh * 0.53)).clamp(0.0, 1.2);
                nx / (1.0 - 0.32 * t.powf(1.8)).max(0.45)
            } else {
                nx
            };
            let r = taper_x.hypot(ny);
            let cov = smoothstep(1.04, 0.94, r);
            if cov > 0.0 {
                face_oval[y * w + x] = cov;
            }
        }
    }

    // 3. 逐像素划分原画表层主归属（前发 / 左侧发 / 右侧发 / 眉毛 / 脸 / 颈 / 躯干 / 后发）
    let mut layer_hair_back = vec![0u8; w * h * 4];
    let mut layer_body = vec![0u8; w * h * 4];
    let mut layer_neck = vec![0u8; w * h * 4];
    let mut layer_face = vec![0u8; w * h * 4];
    let mut layer_brow_r = vec![0u8; w * h * 4];
    let mut layer_brow_l = vec![0u8; w * h * 4];
    let mut layer_hair_side_r = vec![0u8; w * h * 4];
    let mut layer_hair_side_l = vec![0u8; w * h * 4];
    let mut layer_hair_front = vec![0u8; w * h * 4];
    let mut layer_accessory = vec![0u8; w * h * 4];

    // 确定眼眶上方刘海分界线（前发垂至眼上缘，不误切瞳孔）
    let eye_top_y = lm.right_eye_box[1].min(lm.left_eye_box[1]);
    let eye_bot_y = lm.right_eye_box[3].max(lm.left_eye_box[3]);
    let side_hair_top_y = fb[1] + fh * 0.04;
    let side_hair_bottom_y = (lm.shoulder_y + fh * 0.92).min(lm.fg_bbox[3]);
    let side_feather = safe_clamp(fw * 0.06, 6.0, 10.0);

    // 先准备干净底脸缓冲（有对齐后的云端 face_clean 优先取之，且眼眶内部已填平为纯净肤色眼皮底）
    let clean_face_rgba = build_clean_face_underlay(
        src,
        lm,
        &face_oval,
        face_clean,
        skin_rgb,
        hair_lab,
    );

    // 准备后发底层延展缓冲（圆润椭圆柔边纯发色底层，严禁写入脸/肤色/衣物/直角方框）
    let back_hair_underlay = build_back_hair_underlay(
        src,
        lm,
        hair_back_clean,
        hair_rgb,
        hair_lab,
        dominant_hair_is_cool_light,
        garment_lab,
    );

    // 眉区搜索框（左右眼上方）
    let brow_r_box = [
        lm.right_eye_box[0] - fw * 0.03,
        (lm.right_eye_box[1] - fh * 0.14).max(fb[1]),
        lm.right_eye_box[2] + fw * 0.03,
        lm.right_eye_box[1] - 1.0,
    ];
    let brow_l_box = [
        lm.left_eye_box[0] - fw * 0.03,
        (lm.left_eye_box[1] - fh * 0.14).max(fb[1]),
        lm.left_eye_box[2] + fw * 0.03,
        lm.left_eye_box[1] - 1.0,
    ];

    for y in 0..h {
        let yf = y as f32 + 0.5;
        let row = y * w;
        // 侧发外边界随肩线连续平滑收束（无肩线台阶硬折）
        let side_shoulder_t = smoothstep(lm.shoulder_y - fh * 0.12, lm.shoulder_y + fh * 0.26, yf);
        let side_outer_x = fw * (0.90 - 0.12 * side_shoulder_t);
        let side_w_top = smoothstep(side_hair_top_y - side_feather, side_hair_top_y + side_feather, yf);
        let side_w_bot = smoothstep(
            side_hair_bottom_y + side_feather * 0.5,
            side_hair_bottom_y - side_feather * 1.25,
            yf,
        );
        let side_w_y = side_w_top * side_w_bot;

        for x in 0..w {
            let xf = x as f32 + 0.5;
            let idx = row + x;
            let p = idx * 4;
            let sr = raw[p];
            let sg = raw[p + 1];
            let sb = raw[p + 2];
            let sa = raw[p + 3];

            // ---- A. 底层后发补全（头/颈/上肩背后的纯发色柔和防露白层） ----
            let b_a = back_hair_underlay[p + 3];
            if b_a > 0 {
                layer_hair_back[p] = back_hair_underlay[p];
                layer_hair_back[p + 1] = back_hair_underlay[p + 1];
                layer_hair_back[p + 2] = back_hair_underlay[p + 2];
                layer_hair_back[p + 3] = b_a;
            }

            // ---- B. 干净脸底层（完整无刘海且眼眶填平为纯净眼皮肤色的底脸） ----
            let f_cov = face_oval[idx];
            if f_cov > 0.01 && clean_face_rgba[p + 3] > 0 {
                let fa = ((clean_face_rgba[p + 3] as f32) * f_cov)
                    .clamp(0.0, 255.0)
                    .round() as u8;
                if fa > 0 {
                    layer_face[p] = clean_face_rgba[p];
                    layer_face[p + 1] = clean_face_rgba[p + 1];
                    layer_face[p + 2] = clean_face_rgba[p + 2];
                    layer_face[p + 3] = fa;
                }
            }

            if sa == 0 {
                continue;
            }

            // ---- C. 独立发饰层（最高层：精准提取发饰，并以 1.5px 外扩柔边软扣除头发层防双影；严禁切入躯干服饰） ----
            let acc_w = if body_mask[idx] {
                0.0
            } else {
                accessory_alpha[idx]
            };
            if acc_w > 0.01 {
                let aa = ((sa as f32) * acc_w).clamp(0.0, 255.0).round() as u8;
                layer_accessory[p] = sr;
                layer_accessory[p + 1] = sg;
                layer_accessory[p + 2] = sb;
                layer_accessory[p + 3] = aa;
            }
            let rem_after_acc = if body_mask[idx] {
                1.0
            } else {
                (1.0 - accessory_cutout[idx]).clamp(0.0, 1.0)
            };
            if rem_after_acc <= 0.01 {
                continue;
            }

            let is_skin = is_anime_skin(sr, sg, sb);
            let lab = rgb_to_lab(sr, sg, sb);
            let hair_dist = lab_dist(lab, hair_lab);
            let is_below_shoulder_hair = is_clear_hair_below_shoulder(
                sr,
                sg,
                sb,
                lab,
                hair_lab,
                dominant_hair_is_cool_light,
                garment_lab,
            );
            // 严格头发判定：肩线以上允许较宽发丝高光，肩线以下严格排除衣物/一字肩荷叶边/泡泡袖
            let is_hair_color = if yf >= lm.shoulder_y - 4.0 {
                !body_mask[idx] && is_below_shoulder_hair
            } else {
                !is_skin
                    && (hair_dist < 38.0
                        || (dominant_hair_is_cool_light
                            && (sg as i32) >= (sr as i32) - 6
                            && (sb as i32) >= (sr as i32) + 8
                            && (sr as i32 + sg as i32 + sb as i32) > 210))
            };

            // ---- D. 脸部范围内部：区分眼区、眉区、前发刘海、两侧贴颊侧发、脸部皮肤 ----
            let in_r_eye = point_in_expanded_box(xf, yf, lm.right_eye_box, 2.0);
            let in_l_eye = point_in_expanded_box(xf, yf, lm.left_eye_box, 2.0);
            if in_r_eye || in_l_eye {
                // 眼眶内若有垂到上眼眶极边沿的前发微梢，交给前发；其余由 4 层眼部精准承接
                if yf < eye_top_y + 2.0 && is_hair_color && !is_skin {
                    let fa = ((sa as f32) * rem_after_acc * smoothstep(eye_top_y + 2.5, eye_top_y - 2.0, yf))
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    if fa > 0 {
                        layer_hair_front[p] = sr;
                        layer_hair_front[p + 1] = sg;
                        layer_hair_front[p + 2] = sb;
                        layer_hair_front[p + 3] = fa;
                    }
                }
                continue;
            }

            // 眉毛提取（左右眼上方非肤、非极亮发丝的细眉线，或来自 face_clean）
            let in_r_brow = point_in_expanded_box(xf, yf, brow_r_box, 0.0);
            let in_l_brow = point_in_expanded_box(xf, yf, brow_l_box, 0.0);
            let mut is_brow_px = false;
            if in_r_brow || in_l_brow {
                let brow_src = face_clean.map(|fc| fc.as_raw()).unwrap_or(raw);
                let br = brow_src[p];
                let bg = brow_src[p + 1];
                let bb = brow_src[p + 2];
                let ba = brow_src[p + 3];
                if ba > 160 && !is_anime_skin(br, bg, bb) {
                    let b_lum = (0.299 * br as f32 + 0.587 * bg as f32 + 0.114 * bb as f32) / 255.0;
                    let skin_lum = (0.299 * skin_rgb[0] + 0.587 * skin_rgb[1] + 0.114 * skin_rgb[2]) / 255.0;
                    let darkness = (skin_lum - b_lum).max(0.0);
                    let brow_w = smoothstep(0.08, 0.24, darkness);
                    if brow_w > 0.05 {
                        is_brow_px = true;
                        let dst = if in_r_brow { &mut layer_brow_r } else { &mut layer_brow_l };
                        dst[p] = br;
                        dst[p + 1] = bg;
                        dst[p + 2] = bb;
                        dst[p + 3] = (brow_w * 255.0).clamp(0.0, 255.0).round() as u8;
                    }
                }
            }

            // ---- E. 前发刘海（额头与头顶前部，左右柔边过渡 + 头顶发冠后发垫底防转头撕出竖白缝） ----
            let dx_abs = (xf - face_cx).abs();
            let in_front_hair_zone = yf >= hb[1]
                && yf <= eye_top_y + (eye_bot_y - eye_top_y) * 0.22
                && dx_abs <= fw * 0.68;
            if in_front_hair_zone && !is_skin {
                let ref_r = clean_face_rgba[p];
                let ref_g = clean_face_rgba[p + 1];
                let ref_b = clean_face_rgba[p + 2];
                let diff_face = if f_cov > 0.3 && clean_face_rgba[p + 3] > 180 {
                    lab_dist(lab, rgb_to_lab(ref_r, ref_g, ref_b))
                } else {
                    40.0
                };
                let front_y_w = if yf < fb[1] + fh * 0.08 {
                    1.0
                } else {
                    smoothstep(7.0, 22.0, diff_face)
                };
                let front_x_w = smoothstep(fw * 0.68, fw * 0.50, dx_abs);
                let front_w = front_y_w * front_x_w;
                let fa = ((sa as f32) * rem_after_acc * front_w)
                    .clamp(0.0, 255.0)
                    .round() as u8;
                if fa > 0 {
                    layer_hair_front[p] = sr;
                    layer_hair_front[p + 1] = sg;
                    layer_hair_front[p + 2] = sb;
                    layer_hair_front[p + 3] = fa;
                    // 头顶发冠区在后发底层同时顺色垫底，防止大角度转头时前发右滑与后发间出现竖直白色裂口
                    if yf < fb[1] + fh * 0.16 && is_hair_color {
                        let crown_a = ((sa as f32) * rem_after_acc).clamp(0.0, 255.0).round() as u8;
                        if crown_a > layer_hair_back[p + 3] {
                            layer_hair_back[p] = (sr as f32 * 0.92).clamp(0.0, 255.0) as u8;
                            layer_hair_back[p + 1] = (sg as f32 * 0.92).clamp(0.0, 255.0) as u8;
                            layer_hair_back[p + 2] = (sb as f32 * 0.95).clamp(0.0, 255.0) as u8;
                            layer_hair_back[p + 3] = crown_a;
                        }
                    }
                    if front_x_w >= 0.96 {
                        continue;
                    }
                }
            }

            // ---- F. 左侧发 / 右侧发（仅提取真实发束，绝不切入一字肩荷叶边，四边 6–10px 柔边羽化零硬切） ----
            let mut side_written_w = 0.0f32;
            if side_w_y > 0.01 && is_hair_color && !body_mask[idx] && f_cov < 0.80 {
                let w_inner = smoothstep(fw * 0.34 - side_feather * 0.5, fw * 0.34 + side_feather, dx_abs)
                    * smoothstep(0.80, 0.38, f_cov);
                let w_outer = smoothstep(
                    side_outer_x + side_feather * 0.5,
                    side_outer_x - side_feather * 1.25,
                    dx_abs,
                );
                let side_w = side_w_y * w_inner * w_outer;
                if side_w > 0.01 {
                    let sa_out = ((sa as f32) * rem_after_acc * side_w)
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    if sa_out > 0 {
                        let dst = if xf >= face_cx {
                            &mut layer_hair_side_l
                        } else {
                            &mut layer_hair_side_r
                        };
                        dst[p] = sr;
                        dst[p + 1] = sg;
                        dst[p + 2] = sb;
                        dst[p + 3] = sa_out;
                        side_written_w = side_w;
                        // 在肩线以上及头侧发区（非躯干）为底层后发柔和垫一层略深同色发底，
                        // 防止大角度转头时侧发正移、后发反移在太阳穴至肩头拉出白色竖缝！
                        if !body_mask[idx] && yf <= lm.shoulder_y + fh * 0.14 && f_cov < 0.35 {
                            let under_a = ((sa as f32) * rem_after_acc * smoothstep(0.35, 0.05, f_cov))
                                .clamp(0.0, 255.0)
                                .round() as u8;
                            if under_a > layer_hair_back[p + 3] {
                                layer_hair_back[p] = (sr as f32 * 0.88).clamp(0.0, 255.0) as u8;
                                layer_hair_back[p + 1] = (sg as f32 * 0.88).clamp(0.0, 255.0) as u8;
                                layer_hair_back[p + 2] = (sb as f32 * 0.92).clamp(0.0, 255.0) as u8;
                                layer_hair_back[p + 3] = under_a;
                            }
                        }
                        if side_w >= 0.96 {
                            continue;
                        }
                    }
                }
            }

            // ---- G. 脸部非遮挡原画直出（高保真保留原画腮红、鼻影、闭嘴微笑唇线与精致下巴暗线） ----
            if f_cov > 0.35 && side_written_w < 0.5 {
                if is_brow_px {
                    continue;
                }
                let in_inner_lower_face =
                    yf >= eye_bot_y - 2.0 && dx_abs <= fw * 0.40 && f_cov > 0.50;
                if is_skin || !is_hair_color || in_inner_lower_face {
                    let fa = ((sa as f32) * smoothstep(0.35, 0.55, f_cov))
                        .clamp(0.0, 255.0)
                        .round() as u8;
                    if fa > 0 {
                        layer_face[p] = sr;
                        layer_face[p + 1] = sg;
                        layer_face[p + 2] = sb;
                        layer_face[p + 3] = if f_cov >= 0.55 {
                            sa
                        } else {
                            fa.max(layer_face[p + 3])
                        };
                    }
                    continue;
                }
            }

            // ---- H. 颈部（下巴下方至肩线，并向上延展 12px 藏入下巴后防抬头露白） ----
            let in_neck = xf >= lm.neck_box[0] - 4.0
                && xf <= lm.neck_box[2] + 4.0
                && yf >= chin_y - 12.0
                && yf <= lm.shoulder_y + 8.0
                && is_skin;
            if in_neck {
                let top_blend = smoothstep(chin_y - 14.0, chin_y - 2.0, yf);
                let bot_blend = smoothstep(lm.shoulder_y + 10.0, lm.shoulder_y - 4.0, yf);
                let na = ((sa as f32) * top_blend * bot_blend)
                    .clamp(0.0, 255.0)
                    .round() as u8;
                if na > 0 {
                    layer_neck[p] = sr;
                    layer_neck[p + 1] = sg;
                    layer_neck[p + 2] = sb;
                    layer_neck[p + 3] = na;
                }
                if yf < lm.shoulder_y - 2.0 {
                    continue;
                }
            }

            // ---- I. 躯干与服饰（完整保留一字肩+泡泡袖+双臂双手+黑束腰裙，含全部外缘抗锯齿像素，绝不掉入后发产生幽灵轮廓！） ----
            let shoulder_non_hair_edge = yf >= lm.shoulder_y - 4.0 && !near_hair_below_shoulder[idx];
            if body_mask[idx] || shoulder_non_hair_edge {
                let top_soft = smoothstep(lm.shoulder_y - 8.0, lm.shoulder_y + 1.5, yf);
                let ba = ((sa as f32) * rem_after_acc * top_soft)
                    .clamp(0.0, 255.0)
                    .round() as u8;
                if ba > 0 {
                    layer_body[p] = sr;
                    layer_body[p + 1] = sg;
                    layer_body[p + 2] = sb;
                    layer_body[p + 3] = ba;
                }
                continue;
            }

            // ---- J. 其余全部归入后发（头顶外缘与垂落双肩后方的蓬松长卷发，原画高保真！） ----
            // 胸口内侧垂落的侧发底层已被 layer_body 覆盖，严禁把侧发羽化余量渗漏到后发层形成胸口紫块
            if side_written_w > 0.02 && yf >= lm.shoulder_y - 4.0 && dx_abs <= fw * 0.76 {
                continue;
            }
            let rem_after_side = (1.0 - side_written_w * 0.85).clamp(0.0, 1.0);
            let ha = ((sa as f32) * rem_after_acc * rem_after_side)
                .clamp(0.0, 255.0)
                .round() as u8;
            if ha > 0 {
                layer_hair_back[p] = sr;
                layer_hair_back[p + 1] = sg;
                layer_hair_back[p + 2] = sb;
                layer_hair_back[p + 3] = ha;
            }
        }
    }

    // 双保险：对最终组装好的 layer_face 再次平滑填平左右眼眶为纯净眼皮肤色底（确保 Wink/眨眼 100% 闭严零透底）
    inpaint_eyelid_skin_underlay(
        &mut layer_face,
        raw,
        w,
        h,
        lm.right_eye_box,
        skin_rgb,
    );
    inpaint_eyelid_skin_underlay(
        &mut layer_face,
        raw,
        w,
        h,
        lm.left_eye_box,
        skin_rgb,
    );

    // 躯干中若存在被前垂侧发挡住的细长空洞（如锁骨/一字肩荷叶边下方），柔和修补防止侧发晃动漏底
    inpaint_body_behind_side_hair(&mut layer_body, &body_mask, &layer_hair_side_l, &layer_hair_side_r, w, h, lm);

    // 后发在肩线以下向躯干/泡泡袖背后顺色藏边延展，彻底杜绝转头/长发摆动时袖边与后发间露白缝
    extend_back_hair_behind_body(
        &mut layer_hair_back,
        &body_mask,
        raw,
        w,
        h,
        lm,
        hair_lab,
        hair_rgb,
        dominant_hair_is_cool_light,
        garment_lab,
    );

    // 颈部向上藏入下巴后 12px 顺色延展（防抬头时脸下巴与脖子之间出现露白细缝）
    extend_neck_behind_chin(&mut layer_neck, w, h, lm.neck_box, chin_y, skin_rgb);

    // 3.5. SoulRig v2 3D 级分体拆层：
    //   - A-Pose 安全保守四肢分离（arm_upper_l/r + arm_forearm_l/r + 肘部 6-10px 圆弧重叠 + 腋下 10-14px 补底）；
    //   - 全身/3/4 身裙摆分离（skirt_hem，顶部柔羽化衔接）；
    //   - 双颊高斯柔粉动态腮红层（cheek_blush，不破坏原始脸层）；
    //   - 后发与肩袖/双臂交界边缘洁净打磨（去泛白光晕与毛边）。
    let (arm_upper_l, arm_forearm_l, arm_upper_r, arm_forearm_r) =
        separate_apose_arms(&mut layer_body, raw, w, h, lm);
    let layer_skirt_hem = separate_skirt_hem(&mut layer_body, w, h, lm);
    let layer_cheek_blush = build_cheek_blush_layer(w, h, lm, &face_oval, skin_rgb);
    clean_back_hair_halo_and_fringe(&mut layer_hair_back, &body_mask, w, h, lm, hair_lab);

    // 4. 口腔 / 牙齿 / 舌头分层提取（来自对齐的 mouth_open_ref，或本地按嘴宽精准绘制精致动漫张嘴组）
    let (layer_mouth_in, layer_teeth, layer_tongue) =
        build_mouth_layers(w, h, lm, mouth_open_ref);

    // 5. 按自底向上的严格 Cubism DrawOrder 裁剪打包为紧致 `PsdLayer` 列表
    let mut out_layers = Vec::with_capacity(26);
    let mut next_id = 1u32;

    let mut push_if_nonempty = |buf: &[u8],
                                name: &str,
                                folder: &[&str],
                                clipping: bool| {
        if let Some(layer) = trim_canvas_to_psd_layer(
            buf,
            w,
            h,
            name,
            folder,
            clipping,
            BlendMode::Normal,
            next_id,
        ) {
            out_layers.push(layer);
            next_id += 1;
        }
    };

    push_if_nonempty(&layer_hair_back, "后发", &["头发"], false);
    if let Some(ref skirt_buf) = layer_skirt_hem {
        push_if_nonempty(skirt_buf, "skirt_hem", &["身体"], false);
    }
    push_if_nonempty(&layer_body, "躯干", &["身体"], false);
    if let Some(ref buf) = arm_upper_r {
        push_if_nonempty(buf, "arm_upper_r", &["身体", "右臂"], false);
    }
    if let Some(ref buf) = arm_forearm_r {
        push_if_nonempty(buf, "arm_forearm_r", &["身体", "右臂"], false);
    }
    if let Some(ref buf) = arm_upper_l {
        push_if_nonempty(buf, "arm_upper_l", &["身体", "左臂"], false);
    }
    if let Some(ref buf) = arm_forearm_l {
        push_if_nonempty(buf, "arm_forearm_l", &["身体", "左臂"], false);
    }
    push_if_nonempty(&layer_neck, "颈", &["身体"], false);
    push_if_nonempty(&layer_face, "脸", &["头部"], false);
    push_if_nonempty(&layer_cheek_blush, "cheek_blush", &["头部"], false);
    push_if_nonempty(&layer_mouth_in, "口腔", &["头部", "嘴部"], false);
    push_if_nonempty(&layer_teeth, "牙齿", &["头部", "嘴部"], true);
    push_if_nonempty(&layer_tongue, "舌头", &["头部", "嘴部"], true);

    // 右眼 4 层（画面左侧 = 角色右眼）
    push_if_nonempty(&r_eye.white, "右眼白", &["头部", "眼睛"], false);
    push_if_nonempty(&r_eye.iris, "右瞳孔", &["头部", "眼睛"], true);
    push_if_nonempty(&r_eye.highlight, "右眼高光", &["头部", "眼睛"], true);
    push_if_nonempty(&r_eye.lash, "右睫毛", &["头部", "眼睛"], false);

    // 左眼 4 层（画面右侧 = 角色左眼）
    push_if_nonempty(&l_eye.white, "左眼白", &["头部", "眼睛"], false);
    push_if_nonempty(&l_eye.iris, "左瞳孔", &["头部", "眼睛"], true);
    push_if_nonempty(&l_eye.highlight, "左眼高光", &["头部", "眼睛"], true);
    push_if_nonempty(&l_eye.lash, "左睫毛", &["头部", "眼睛"], false);

    // 左右眉毛
    push_if_nonempty(&layer_brow_r, "右眉毛", &["头部", "眉毛"], false);
    push_if_nonempty(&layer_brow_l, "左眉毛", &["头部", "眉毛"], false);

    // 左右侧发 + 前发 + 独立发饰
    push_if_nonempty(&layer_hair_side_r, "右侧发", &["头发"], false);
    push_if_nonempty(&layer_hair_side_l, "左侧发", &["头发"], false);
    push_if_nonempty(&layer_hair_front, "前发", &["头发"], false);
    push_if_nonempty(&layer_accessory, "发饰", &["头发"], false);

    out_layers
}

struct EyePartsBuf {
    white: Vec<u8>,
    iris: Vec<u8>,
    highlight: Vec<u8>,
    lash: Vec<u8>,
}

/// 将单眼框内的原画精绘像素无损分离为 4 层：眼白（含盲区巩膜补全）、原画真实虹膜、原画高光星点、上睫毛弧线。
fn extract_eye_parts(
    raw: &[u8],
    w: usize,
    h: usize,
    eye_box: [f32; 4],
    pupil: [f32; 2],
    sclera_clean: Option<&RgbaImage>,
    skin_rgb: [f32; 3],
) -> EyePartsBuf {
    let mut white = vec![0u8; w * h * 4];
    let mut iris = vec![0u8; w * h * 4];
    let mut highlight = vec![0u8; w * h * 4];
    let mut lash = vec![0u8; w * h * 4];

    let ew = (eye_box[2] - eye_box[0]).max(8.0);
    let eh = (eye_box[3] - eye_box[1]).max(6.0);
    let ecx = (eye_box[0] + eye_box[2]) * 0.5;
    let ecy = (eye_box[1] + eye_box[3]) * 0.5;

    let x0 = (eye_box[0] - 4.0).floor().max(0.0) as usize;
    let x1 = (eye_box[2] + 4.0).ceil().min(w as f32) as usize;
    let y0 = (eye_box[1] - 6.0).floor().max(0.0) as usize;
    let y1 = (eye_box[3] + 4.0).ceil().min(h as f32) as usize;

    // 采样原画眼白底色（高明度低饱和非皮肤像素）
    let mut scl_r = 0.0f32;
    let mut scl_g = 0.0f32;
    let mut scl_b = 0.0f32;
    let mut scl_n = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = (y * w + x) * 4;
            if raw[p + 3] < 200 {
                continue;
            }
            let (sat, val) = rgb_sat_val(raw[p], raw[p + 1], raw[p + 2]);
            if val > 0.84 && sat < 0.14 && !is_anime_skin(raw[p], raw[p + 1], raw[p + 2]) {
                scl_r += raw[p] as f32;
                scl_g += raw[p + 1] as f32;
                scl_b += raw[p + 2] as f32;
                scl_n += 1;
            }
        }
    }
    let base_sclera = if scl_n >= 4 {
        [scl_r / scl_n as f32, scl_g / scl_n as f32, scl_b / scl_n as f32]
    } else {
        [250.0, 249.0, 253.0]
    };

    let iris_rx = ew * 0.34;
    let iris_ry = eh * 0.48;
    let sclera_raw = sclera_clean.map(|img| img.as_raw());
    let skin_lum = (0.299 * skin_rgb[0] + 0.587 * skin_rgb[1] + 0.114 * skin_rgb[2]) / 255.0;

    // 预估每列真实眼裂的上下包络（结合局部暗线与皮肤边界，减少丹凤眼/半眯眼等异常眼形的眼白外溢）
    let col_cnt = x1.saturating_sub(x0);
    let mut env_top = vec![eye_box[1]; col_cnt];
    let mut env_bot = vec![eye_box[3]; col_cnt];
    let eye_mid_y = ecy + eh * 0.05;
    for (ci, x) in (x0..x1).enumerate() {
        let xf = x as f32 + 0.5;
        let enx = (xf - ecx) / (ew * 0.45);
        let dy_ell = if enx.abs() < 1.0 {
            eh * 0.40 * (1.0 - enx * enx).sqrt()
        } else {
            eh * 0.12
        };
        let default_top = eye_mid_y - dy_ell;
        let default_bot = eye_mid_y + dy_ell;

        // 向上寻找上眼线/皮肤包络（避开虹膜核心）
        let scan_top_start = ((pupil[1] - iris_ry * 0.42).min(eye_mid_y).floor().max(y0 as f32)) as usize;
        let mut found_top = default_top;
        let mut skin_run = 0usize;
        for y in (y0..=scan_top_start.min(y1.saturating_sub(1))).rev() {
            let p = (y * w + x) * 4;
            if raw[p + 3] < 40 {
                continue;
            }
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            let is_sk = is_anime_skin(r, g, b);
            let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
            if is_sk {
                skin_run += 1;
                if skin_run >= 2 {
                    found_top = (y as f32 + 2.0).max(default_top);
                    break;
                }
            } else {
                skin_run = 0;
                if lum < (skin_lum * 0.62).min(0.46) && y > y0 {
                    let p_up = ((y - 1) * w + x) * 4;
                    if raw[p_up + 3] >= 40 && is_anime_skin(raw[p_up], raw[p_up + 1], raw[p_up + 2]) {
                        found_top = (y as f32 + 0.5).max(default_top);
                        break;
                    }
                }
            }
        }
        env_top[ci] = found_top.min(eye_mid_y - eh * 0.10);

        // 向下寻找下眼线/皮肤包络（避开虹膜核心）
        let scan_bot_start = ((pupil[1] + iris_ry * 0.36).max(eye_mid_y).ceil().min(y1 as f32)) as usize;
        let mut found_bot = default_bot;
        skin_run = 0;
        for y in scan_bot_start..y1 {
            let p = (y * w + x) * 4;
            if raw[p + 3] < 40 {
                continue;
            }
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            let is_sk = is_anime_skin(r, g, b);
            let lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
            if is_sk {
                skin_run += 1;
                if skin_run >= 2 {
                    found_bot = (y as f32 - 1.0).min(default_bot);
                    break;
                }
            } else {
                skin_run = 0;
                if lum < (skin_lum * 0.66).min(0.50) && y + 1 < y1 {
                    let p_dn = ((y + 1) * w + x) * 4;
                    if raw[p_dn + 3] >= 40 && is_anime_skin(raw[p_dn], raw[p_dn + 1], raw[p_dn + 2]) {
                        found_bot = (y as f32 + 0.5).min(default_bot);
                        break;
                    }
                }
            }
        }
        env_bot[ci] = found_bot.max(eye_mid_y + eh * 0.14);
    }

    // 对列包络做半径 2 平滑，避免单列噪声造成眼白锯齿
    let smooth_env = |src_env: &[f32]| -> Vec<f32> {
        (0..src_env.len())
            .map(|i| {
                let lo = i.saturating_sub(2);
                let hi = (i + 2).min(src_env.len() - 1);
                let sum: f32 = src_env[lo..=hi].iter().sum();
                sum / (hi - lo + 1) as f32
            })
            .collect()
    };
    let smooth_top = if col_cnt > 0 { smooth_env(&env_top) } else { Vec::new() };
    let smooth_bot = if col_cnt > 0 { smooth_env(&env_bot) } else { Vec::new() };

    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        for x in x0..x1 {
            let xf = x as f32 + 0.5;
            let p = (y * w + x) * 4;
            let sa = raw[p + 3];
            if sa < 40 {
                continue;
            }
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            let (sat, val) = rgb_sat_val(r, g, b);
            let is_skin = is_anime_skin(r, g, b);
            let px_lum = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
            let in_iris_core = ((xf - pupil[0]) / (iris_rx * 0.92))
                .hypot((yf - pupil[1]) / (iris_ry * 0.92))
                < 0.92;

            // 1. 杏仁型眼白柔边掩码（结合局部亮度与暗线包络收敛，完整覆盖虹膜区域且减少异常眼形白边外溢）
            let enx = (xf - ecx) / (ew * 0.48);
            let eny = (yf - eye_mid_y) / (eh * 0.44);
            let e_rad = enx.hypot(eny);
            let base_sclera_cov = smoothstep(1.06, 0.86, e_rad);
            let ci = x - x0;
            let env_cov = if ci < smooth_top.len() {
                smoothstep(smooth_top[ci] - 1.8, smooth_top[ci] + 1.5, yf)
                    * smoothstep(smooth_bot[ci] + 1.8, smooth_bot[ci] - 1.5, yf)
            } else {
                1.0
            };
            let cloud_confirms_sclera = sclera_raw.is_some_and(|sc_raw| {
                if sc_raw[p + 3] <= 180 {
                    return false;
                }
                let (csat, cval) = rgb_sat_val(sc_raw[p], sc_raw[p + 1], sc_raw[p + 2]);
                cval > 0.78 && csat < 0.18 && !is_anime_skin(sc_raw[p], sc_raw[p + 1], sc_raw[p + 2])
            });
            let skin_damp = if is_skin && !in_iris_core && e_rad > 0.60 && !cloud_confirms_sclera {
                smoothstep(0.92, 0.60, e_rad) * 0.25
            } else {
                1.0
            };
            let sclera_cov = (base_sclera_cov * env_cov * skin_damp).clamp(0.0, 1.0);
            if sclera_cov > 0.01 {
                // 若有对齐后的云端 eyes_sclera_clean 优先取用，否则用本地眼白均值+上眼睑淡紫柔影
                let (wr, wg, wb) = if let Some(sc_raw) = sclera_raw {
                    if sc_raw[p + 3] > 180 {
                        (sc_raw[p], sc_raw[p + 1], sc_raw[p + 2])
                    } else {
                        synth_sclera_px(base_sclera, yf, eye_box[1], eh)
                    }
                } else if !is_skin && val > 0.80 && sat < 0.16 {
                    // 原画外露眼白像素直接保真
                    (r, g, b)
                } else {
                    synth_sclera_px(base_sclera, yf, eye_box[1], eh)
                };
                white[p] = wr;
                white[p + 1] = wg;
                white[p + 2] = wb;
                white[p + 3] = (sclera_cov * 255.0).clamp(0.0, 255.0).round() as u8;
            }

            // 2. 上睫毛与眼角浓密主弧线提取（保持紧致垂直包围盒，避免远端下眼线拉高包围盒导致闭眼压扁成虚线！）
            let in_upper_lash_zone =
                yf >= eye_box[1] - eh * 0.24 && yf <= ecy + eh * 0.20 && e_rad <= 1.44;
            let lash_lum_thresh = (skin_lum * 0.74).min(0.62);
            let top_env_y = if ci < smooth_top.len() {
                smooth_top[ci]
            } else {
                eye_box[1] + eh * 0.12
            };
            // 瞳孔正上方的浓密主上睫毛（位于 pupil.y - 0.18*iris_ry 及以上且较暗，或紧贴上眼睑暗线）绝不被 in_iris_core 误踢！
            let is_top_lash_arc = in_upper_lash_zone
                && !is_skin
                && ((yf <= pupil[1] - iris_ry * 0.18 && px_lum < 0.36)
                    || (yf <= top_env_y + 3.0 && px_lum < (skin_lum * 0.66).min(0.52))
                    || (yf <= pupil[1] - iris_ry * 0.38 && px_lum < lash_lum_thresh));
            let is_upper_lash_px = is_top_lash_arc
                || (in_upper_lash_zone
                    && !is_skin
                    && !in_iris_core
                    && px_lum < lash_lum_thresh
                    && (yf <= pupil[1] - iris_ry * 0.32 || e_rad > 0.66));
            if is_upper_lash_px {
                let lw = smoothstep((skin_lum * 0.78).min(0.66), 0.36, px_lum);
                // 适度拉实主上睫毛中脊 alpha，确保闭眼抛物线压扁后仍形成清晰连贯的微笑闭眼睫毛弧线
                let boosted_lw = smoothstep(0.08, 0.42, lw).max(lw);
                lash[p] = r;
                lash[p + 1] = g;
                lash[p + 2] = b;
                lash[p + 3] = ((sa as f32) * boosted_lw).clamp(0.0, 255.0).round() as u8;
                // 若不在虹膜核心区，睫毛独占该像素；若恰好在主上睫毛下沿与虹膜交界，则允许虹膜在底层无缝承接防细缝
                if !in_iris_core || yf <= pupil[1] - iris_ry * 0.30 {
                    continue;
                }
            }

            // 3. 原画真实虹膜 + 高光星点提取（位于瞳孔中心附近椭圆区域内）
            let ir_dist = ((xf - pupil[0]) / iris_rx).hypot((yf - pupil[1]) / iris_ry);
            if ir_dist <= 1.12 && !is_skin {
                // 高光星点：位于虹膜内部的高明度低饱和亮白星点
                if ir_dist <= 0.95 && val > 0.88 && sat < 0.25 {
                    let hw = smoothstep(0.86, 0.95, val);
                    highlight[p] = r;
                    highlight[p + 1] = g;
                    highlight[p + 2] = b;
                    highlight[p + 3] = ((sa as f32) * hw).clamp(0.0, 255.0).round() as u8;
                    // 虹膜层在星点下方柔和保留底色，避免视线微动时星点后现黑孔
                    iris[p] = r;
                    iris[p + 1] = g;
                    iris[p + 2] = b;
                    iris[p + 3] = ((sa as f32) * smoothstep(1.12, 0.92, ir_dist))
                        .clamp(0.0, 255.0)
                        .round() as u8;
                } else if sat > 0.14 || val < 0.74 {
                    // 真实宝石紫/彩眸虹膜与中心瞳仁像素 100% 原画保真！
                    let iw = smoothstep(1.12, 0.90, ir_dist);
                    iris[p] = r;
                    iris[p + 1] = g;
                    iris[p + 2] = b;
                    iris[p + 3] = ((sa as f32) * iw).clamp(0.0, 255.0).round() as u8;
                }
            }
        }
    }

    EyePartsBuf {
        white,
        iris,
        highlight,
        lash,
    }
}

#[inline]
fn synth_sclera_px(base: [f32; 3], y: f32, eye_y0: f32, eye_h: f32) -> (u8, u8, u8) {
    let top_shade = smoothstep(eye_y0 + eye_h * 0.42, eye_y0 + eye_h * 0.06, y);
    let r = (base[0] * (1.0 - 0.12 * top_shade)).clamp(0.0, 255.0) as u8;
    let g = (base[1] * (1.0 - 0.13 * top_shade)).clamp(0.0, 255.0) as u8;
    let b = (base[2] * (1.0 - 0.06 * top_shade)).clamp(0.0, 255.0) as u8;
    (r, g, b)
}

/// 生成干净的完整脸部底层（优先使用对齐校准的 `face_clean`，缺失处用原画非遮挡脸肤色 + 局部平滑修复填充额头底色，
/// 并在返回前将左右眼眶内部彻底填平为纯净肤色眼皮底，杜绝 Wink/眨眼透出睁眼紫瞳）。
fn build_clean_face_underlay(
    src: &RgbaImage,
    lm: &AnimeFaceLandmarks,
    face_oval: &[f32],
    face_clean: Option<&RgbaImage>,
    skin_rgb: [f32; 3],
    hair_lab: [f32; 3],
) -> Vec<u8> {
    let w = src.width() as usize;
    let h = src.height() as usize;
    let raw = src.as_raw();
    let mut out = vec![0u8; w * h * 4];

    if let Some(fc) = face_clean {
        let fc_raw = fc.as_raw();
        for i in 0..(w * h) {
            if face_oval[i] > 0.01 && fc_raw[i * 4 + 3] > 0 {
                out[i * 4] = fc_raw[i * 4];
                out[i * 4 + 1] = fc_raw[i * 4 + 1];
                out[i * 4 + 2] = fc_raw[i * 4 + 2];
                out[i * 4 + 3] = 255;
            }
        }
        // 对于下巴/面颊及下脸非发区域（闭嘴微笑线、鼻影、下颌线），100% 原样保真回填原画像素
        let fb = lm.face_bbox;
        let fh = fb[3] - fb[1];
        for y in 0..h {
            let yf = y as f32 + 0.5;
            for x in 0..w {
                let xf = x as f32 + 0.5;
                let idx = y * w + x;
                if face_oval[idx] < 0.05 {
                    continue;
                }
                let in_eye = point_in_expanded_box(xf, yf, lm.left_eye_box, 2.5)
                    || point_in_expanded_box(xf, yf, lm.right_eye_box, 2.5);
                let p = idx * 4;
                if !in_eye && raw[p + 3] > 200 {
                    let r = raw[p];
                    let g = raw[p + 1];
                    let b = raw[p + 2];
                    let is_skin = is_anime_skin(r, g, b);
                    let is_hair = !is_skin && lab_dist(rgb_to_lab(r, g, b), hair_lab) < 28.0;
                    if (yf >= fb[1] + fh * 0.45 && is_skin) || (yf > fb[1] + fh * 0.56 && !is_hair) {
                        out[p] = r;
                        out[p + 1] = g;
                        out[p + 2] = b;
                        out[p + 3] = 255;
                    }
                }
            }
        }
        // 关键：无论云端 face_clean 是否保留了睁开的眼睛，必须把眼眶内部彻底填平为纯净眼皮肤色底！
        inpaint_eyelid_skin_underlay(&mut out, raw, w, h, lm.right_eye_box, skin_rgb);
        inpaint_eyelid_skin_underlay(&mut out, raw, w, h, lm.left_eye_box, skin_rgb);
        return out;
    }

    // 本地模式：仅在 face_bbox 子区域 (bw, bh) 上使用双 Ping-Pong 缓冲做热扩散，零整图 clone 分配
    let fb = lm.face_bbox;
    let fh = fb[3] - fb[1];

    let x0 = fb[0].floor().max(0.0) as usize;
    let y0 = fb[1].floor().max(0.0) as usize;
    let x1 = fb[2].ceil().min(w as f32) as usize;
    let y1 = fb[3].ceil().min(h as f32) as usize;
    let bw = x1.saturating_sub(x0);
    let bh = y1.saturating_sub(y0);
    if bw == 0 || bh == 0 {
        return out;
    }

    let mut known = vec![false; bw * bh];
    let mut cur = vec![[skin_rgb[0], skin_rgb[1], skin_rgb[2]]; bw * bh];
    let mut prev = vec![[skin_rgb[0], skin_rgb[1], skin_rgb[2]]; bw * bh];

    for ly in 0..bh {
        let y = y0 + ly;
        let yf = y as f32 + 0.5;
        let grow = y * w;
        let lrow = ly * bw;
        for lx in 0..bw {
            let x = x0 + lx;
            let xf = x as f32 + 0.5;
            let gidx = grow + x;
            if face_oval[gidx] <= 0.01 {
                continue;
            }
            let p = gidx * 4;
            let in_eye = point_in_expanded_box(xf, yf, lm.left_eye_box, 2.5)
                || point_in_expanded_box(xf, yf, lm.right_eye_box, 2.5);
            if !in_eye && raw[p + 3] > 200 {
                let r = raw[p];
                let g = raw[p + 1];
                let b = raw[p + 2];
                let is_skin = is_anime_skin(r, g, b);
                let is_hair = !is_skin && lab_dist(rgb_to_lab(r, g, b), hair_lab) < 28.0;
                // 脸下部（含腮红、鼻影、闭嘴微笑线）全部作为已知真实锚点保真
                if is_skin || (yf > fb[1] + fh * 0.56 && !is_hair) {
                    let lidx = lrow + lx;
                    cur[lidx] = [r as f32, g as f32, b as f32];
                    known[lidx] = true;
                }
            }
        }
    }

    // 初始化后同步边界与已知锚点，随后 16 轮 Ping-Pong 热扩散（零堆分配）
    prev.copy_from_slice(&cur);
    if bw >= 3 && bh >= 3 {
        for _ in 0..16 {
            std::mem::swap(&mut cur, &mut prev);
            for ly in 1..(bh - 1) {
                let grow = (y0 + ly) * w;
                let lrow = ly * bw;
                for lx in 1..(bw - 1) {
                    let lidx = lrow + lx;
                    let gidx = grow + (x0 + lx);
                    if face_oval[gidx] <= 0.01 || known[lidx] {
                        cur[lidx] = prev[lidx];
                        continue;
                    }
                    let u = prev[(ly - 1) * bw + lx];
                    let d = prev[(ly + 1) * bw + lx];
                    let l = prev[lidx - 1];
                    let r = prev[lidx + 1];
                    // 轻微拉向代表肤色防止暗色向额头渗漏
                    for c in 0..3 {
                        cur[lidx][c] = (u[c] + d[c] + l[c] + r[c]) * 0.24 + skin_rgb[c] * 0.04;
                    }
                }
            }
        }
    }

    for ly in 0..bh {
        let y = y0 + ly;
        let yf = y as f32 + 0.5;
        // 额顶发际线加极微弱自然发影
        let forehead_shadow = smoothstep(fb[1] + fh * 0.24, fb[1] + fh * 0.04, yf) * 0.08;
        let grow = y * w;
        let lrow = ly * bw;
        for lx in 0..bw {
            let gidx = grow + (x0 + lx);
            if face_oval[gidx] > 0.01 {
                let p = gidx * 4;
                let lidx = lrow + lx;
                let s = 1.0 - forehead_shadow;
                out[p] = (cur[lidx][0] * s).clamp(0.0, 255.0).round() as u8;
                out[p + 1] = (cur[lidx][1] * s).clamp(0.0, 255.0).round() as u8;
                out[p + 2] = (cur[lidx][2] * s).clamp(0.0, 255.0).round() as u8;
                out[p + 3] = 255;
            }
        }
    }

    // 精确平滑填平左右眼眶内部为纯净眼皮肤色底
    inpaint_eyelid_skin_underlay(&mut out, raw, w, h, lm.right_eye_box, skin_rgb);
    inpaint_eyelid_skin_underlay(&mut out, raw, w, h, lm.left_eye_box, skin_rgb);

    out
}

/// 将 `face_rgba` 中单只眼眶内部椭圆区域平滑渐变填充为纯净眼皮肤色底（上下眼沿采样 + 3px 柔边羽化），
/// 彻底消除眨眼或单眼 Wink 时底脸透出睁开眼白、瞳孔或深睫毛印子的缺陷。
fn inpaint_eyelid_skin_underlay(
    face_rgba: &mut [u8],
    src_raw: &[u8],
    w: usize,
    h: usize,
    eye_box: [f32; 4],
    fallback_skin: [f32; 3],
) {
    if w == 0 || h == 0 {
        return;
    }
    let bx0 = eye_box[0];
    let by0 = eye_box[1];
    let bx1 = eye_box[2];
    let by1 = eye_box[3];
    let ew = (bx1 - bx0).max(6.0);
    let eh = (by1 - by0).max(4.0);
    let ecx = (bx0 + bx1) * 0.5;
    let ecy = (by0 + by1) * 0.5;

    // 环绕眼眶上下外沿采样纯净暖肤色中位数（严格排除深色睫毛、眼白与发丝）
    let sample_band = |band_y0: f32, band_y1: f32| -> Option<[f32; 3]> {
        let sx0 = (bx0 - ew * 0.06).floor().max(0.0) as usize;
        let sx1 = (bx1 + ew * 0.06).ceil().min(w as f32) as usize;
        let sy0 = band_y0.floor().max(0.0) as usize;
        let sy1 = band_y1.ceil().min(h as f32) as usize;
        if sx0 >= sx1 || sy0 >= sy1 {
            return None;
        }
        let mut rs = Vec::new();
        let mut gs = Vec::new();
        let mut bs = Vec::new();
        for y in sy0..sy1 {
            let row = y * w;
            for x in sx0..sx1 {
                let p = (row + x) * 4;
                // 优先取已清理刘海的 face_rgba 皮肤像素，不足时退回 src_raw
                let (r, g, b, a) = if face_rgba[p + 3] > 180
                    && is_anime_skin(face_rgba[p], face_rgba[p + 1], face_rgba[p + 2])
                {
                    (face_rgba[p], face_rgba[p + 1], face_rgba[p + 2], face_rgba[p + 3])
                } else {
                    (src_raw[p], src_raw[p + 1], src_raw[p + 2], src_raw[p + 3])
                };
                if a <= 180 || !is_anime_skin(r, g, b) {
                    continue;
                }
                let (_, val) = rgb_sat_val(r, g, b);
                if val >= 0.65 {
                    rs.push(r as f32);
                    gs.push(g as f32);
                    bs.push(b as f32);
                }
            }
        }
        if rs.len() >= 4 {
            Some([median_f32(&mut rs), median_f32(&mut gs), median_f32(&mut bs)])
        } else {
            None
        }
    };

    let upper_opt = sample_band(by0 - 7.0, by0 - 0.5)
        .or_else(|| sample_band(by0 - 11.0, by0));
    let lower_opt = sample_band(by1 + 0.5, by1 + 7.0)
        .or_else(|| sample_band(by1, by1 + 11.0));

    let upper_skin = upper_opt.or(lower_opt).unwrap_or(fallback_skin);
    let lower_skin = lower_opt.or(upper_opt).unwrap_or(fallback_skin);

    // 椭圆覆盖范围：横向包覆整条眼裂与眼角，纵向包覆上睫毛至下眼睑，外沿留 3px 柔边羽化
    let rx = ew * 0.54;
    let ry = eh * 0.56;
    let feather_px = 3.0f32;
    let min_axis = rx.min(ry).max(4.0);
    let feather_norm = (feather_px / min_axis).clamp(0.08, 0.45);
    let outer_lim = 1.0 + feather_norm;
    let inner_lim = (1.0 - feather_norm * 0.25).max(0.65);

    let px0 = (ecx - rx * outer_lim - 1.0).floor().max(0.0) as usize;
    let px1 = (ecx + rx * outer_lim + 1.0).ceil().min(w as f32) as usize;
    let py0 = (ecy - ry * outer_lim - 1.0).floor().max(0.0) as usize;
    let py1 = (ecy + ry * outer_lim + 1.0).ceil().min(h as f32) as usize;

    for y in py0..py1 {
        let yf = y as f32 + 0.5;
        let ny = (yf - ecy) / ry;
        let ty = ((yf - (ecy - ry)) / (2.0 * ry)).clamp(0.0, 1.0);
        let grad_t = smoothstep(0.0, 1.0, ty);
        let row = y * w;
        for x in px0..px1 {
            let p = (row + x) * 4;
            if face_rgba[p + 3] == 0 {
                continue;
            }
            let xf = x as f32 + 0.5;
            let nx = (xf - ecx) / rx;
            let dist = nx.hypot(ny);
            if dist >= outer_lim {
                continue;
            }
            let cov = smoothstep(outer_lim, inner_lim, dist);
            if cov <= 0.01 {
                continue;
            }

            // 垂直平滑皮肤渐变 + 极淡柔和自然眼窝弧影（绝不留任何睁眼眼白/瞳孔/睫毛暗印）
            let mut tr = upper_skin[0] + (lower_skin[0] - upper_skin[0]) * grad_t;
            let mut tg = upper_skin[1] + (lower_skin[1] - upper_skin[1]) * grad_t;
            let mut tb = upper_skin[2] + (lower_skin[2] - upper_skin[2]) * grad_t;
            let lid_shade = (-((ty - 0.34) / 0.22).powi(2)).exp()
                * (1.0 - (nx * nx).min(1.0))
                * 0.04;
            tr *= 1.0 - lid_shade;
            tg *= 1.0 - lid_shade * 1.15;
            tb *= 1.0 - lid_shade * 1.05;

            let inv = 1.0 - cov;
            face_rgba[p] = (face_rgba[p] as f32 * inv + tr * cov).clamp(0.0, 255.0).round() as u8;
            face_rgba[p + 1] =
                (face_rgba[p + 1] as f32 * inv + tg * cov).clamp(0.0, 255.0).round() as u8;
            face_rgba[p + 2] =
                (face_rgba[p + 2] as f32 * inv + tb * cov).clamp(0.0, 255.0).round() as u8;
        }
    }
}

/// 为发饰扣除构建外扩 `1.5px` 柔边羽化掩码，确保蝴蝶发饰等装饰摆动时头发层不露淡淡双影。
fn build_accessory_cutout_mask(acc_alpha: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut cutout = vec![0.0f32; w * h];
    if w == 0 || h == 0 || acc_alpha.len() < w * h {
        return cutout;
    }
    let wi = w as i32;
    let hi = h as i32;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let a = acc_alpha[row + x];
            if a <= 0.02 {
                continue;
            }
            // 核心发饰羽化提浓，确保半透明描边也能从底层头发干净扣净
            let core = smoothstep(0.16, 0.50, a).max(a);
            let xi = x as i32;
            let yi = y as i32;
            for dy in -2i32..=2 {
                let ny = yi + dy;
                if ny < 0 || ny >= hi {
                    continue;
                }
                let nrow = (ny as usize) * w;
                for dx in -2i32..=2 {
                    let nx = xi + dx;
                    if nx < 0 || nx >= wi {
                        continue;
                    }
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    if d > 2.05 {
                        continue;
                    }
                    // 半径 <= 1.0 全权重，1.0..2.0 线性过渡（约 1.5px 柔边外扩）
                    let wt = if d <= 1.0 {
                        1.0
                    } else {
                        smoothstep(2.05, 1.0, d)
                    };
                    let val = (core * wt).clamp(0.0, 1.0);
                    let nidx = nrow + (nx as usize);
                    if val > cutout[nidx] {
                        cutout[nidx] = val;
                    }
                }
            }
        }
    }
    cutout
}

/// 精确判定肩线以下某像素是否属于明确头发发丝（严格排除暖肤、无彩度浅灰白外轮廓光晕与一字肩/泡泡袖灰紫布料）。
#[inline]
fn is_clear_hair_below_shoulder(
    r: u8,
    g: u8,
    b: u8,
    lab: [f32; 3],
    hair_lab: [f32; 3],
    dominant_hair_is_cool_light: bool,
    garment_lab: Option<[f32; 3]>,
) -> bool {
    if is_anime_skin(r, g, b) {
        return false;
    }
    let (sat, val) = rgb_sat_val(r, g, b);
    let hair_chroma = hair_lab[1].hypot(hair_lab[2]);
    let px_chroma = lab[1].hypot(lab[2]);
    // 当主发本身具明显彩度（如冰蓝/紫/金/粉发）时，排除手掌/黑裙外沿无彩度浅灰白抗锯齿光晕（如 RGB=214,212,221）
    if hair_chroma >= 10.0 && sat < 0.11 && px_chroma < 8.5 {
        return false;
    }

    let d_hair = lab_dist(lab, hair_lab);
    let near_garment = garment_lab.is_some_and(|g_lab| {
        let dg = lab_dist(lab, g_lab);
        dg <= 13.5 && val <= 0.83 && dg + 4.0 < d_hair
    });

    // 1. 明显贴近头顶主发色（排除浅发角色穿深黑衣裙以及紧邻上衣核心色）
    if d_hair <= 18.0 && !(hair_lab[0] > 50.0 && val < 0.30) && !near_garment {
        return true;
    }

    // 2. 冷浅发系（如冰蓝渐紫长卷发）：区分冰蓝发丝 & 高明度/高彩度渐紫卷发 vs 低中明度灰紫泡泡袖
    if dominant_hair_is_cool_light {
        if near_garment {
            return false;
        }
        let ri = r as i32;
        let gi = g as i32;
        let bi = b as i32;
        // 冰蓝发丝（G 接近或高于 R，且显著偏蓝亮，泡泡袖均为 R > G + 10 绝不误命中）
        if gi >= ri - 4 && bi >= ri + 12 && val > 0.56 && lab[2] < -8.0 {
            return true;
        }
        // 高明度亮紫长卷发尾（B >= 216, val >= 0.84, 蓝紫偏色远强于灰紫上衣）
        if bi >= 216 && val >= 0.84 && (bi - ri) >= 34 && (bi - gi) >= 48 {
            return true;
        }
        // 较深渐变紫卷发外束（强蓝紫偏色且远离上衣灰紫核心色）
        if bi >= 150
            && (bi - ri) >= 40
            && (bi - gi) >= 58
            && lab[2] < -24.0
            && !garment_lab.is_some_and(|g_lab| lab_dist(lab, g_lab) <= 13.0 && val <= 0.82)
        {
            return true;
        }
        return false;
    }

    // 3. 通用非冷浅发角色（黑发/深蓝发/棕发/粉发等）
    d_hair <= 24.0
        && !garment_lab.is_some_and(|g_lab| {
            let dg = lab_dist(lab, g_lab);
            dg <= 16.0 || dg < d_hair
        })
}

/// 基于原画前景构建肩线以下完整躯干+双袖+双臂+双手+裙摆连通域掩码（零矩形硬切！）。
/// 返回 `(body_mask, near_hair_below_shoulder, garment_lab)`：
/// 从裸肩/锁骨/双臂/双手暖肤与胸口中轴/黑裙核心双向 BFS 生长，执行闭运算填洞与外轮廓 3px 描边吸收，
/// 并计算肩线以下紧邻真头发的 `near_hair` 掩码，彻底杜绝将泡泡袖或手掌/黑裙外沿抗锯齿边误切进 `layer_hair_back`！
fn build_torso_body_mask(
    raw: &[u8],
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
    hair_lab: [f32; 3],
    dominant_hair_is_cool_light: bool,
) -> (Vec<bool>, Vec<bool>, Option<[f32; 3]>) {
    let mut mask = vec![false; w * h];
    let mut near_hair = vec![false; w * h];
    let body_y0 = (lm.shoulder_y - 6.0).floor().max(0.0) as usize;
    if w == 0 || h == 0 || body_y0 >= h {
        return (mask, near_hair, None);
    }

    let fb = lm.face_bbox;
    let fw = (fb[2] - fb[0]).max(16.0);
    let fh = (fb[3] - fb[1]).max(16.0);
    let face_cx = (fb[0] + fb[2]) * 0.5;

    // 1. 在胸口中轴区估算上衣主体织物代表 Lab 色（用于保护同色系泡泡袖不被头发误切）
    let gx0 = (face_cx - fw * 0.38).floor().max(0.0) as usize;
    let gx1 = (face_cx + fw * 0.38).ceil().min(w as f32) as usize;
    let gy0 = (lm.shoulder_y + fh * 0.32).floor().max(body_y0 as f32).min(h as f32) as usize;
    let gy1 = (lm.shoulder_y + fh * 1.45)
        .min(lm.fg_bbox[3])
        .ceil()
        .min(h as f32) as usize;
    let mut garment_samples = Vec::new();
    if gx0 < gx1 && gy0 < gy1 {
        for y in (gy0..gy1).step_by(2) {
            let row = y * w;
            for x in (gx0..gx1).step_by(2) {
                let p = (row + x) * 4;
                if raw[p + 3] < 200 {
                    continue;
                }
                let r = raw[p];
                let g = raw[p + 1];
                let b = raw[p + 2];
                if is_anime_skin(r, g, b) {
                    continue;
                }
                let (_, val) = rgb_sat_val(r, g, b);
                if val < 0.28 {
                    continue;
                }
                let lab = rgb_to_lab(r, g, b);
                if lab_dist(lab, hair_lab) <= 18.0 {
                    continue;
                }
                if dominant_hair_is_cool_light {
                    let ri = r as i32;
                    let gi = g as i32;
                    let bi = b as i32;
                    if (gi >= ri - 4 && bi >= ri + 12 && val > 0.56)
                        || (bi >= 216 && val >= 0.84 && (bi - ri) >= 34 && (bi - gi) >= 48)
                    {
                        continue;
                    }
                }
                garment_samples.push(lab);
            }
        }
    }
    let garment_lab = if garment_samples.len() >= 24 {
        Some(median_lab(&garment_samples))
    } else {
        None
    };

    // 2. 预计算肩线以下清晰头发墙与可生长躯干/衣物通道
    let mut clear_hair = vec![false; w * h];
    let mut growable = vec![false; w * h];
    for y in body_y0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let p = idx * 4;
            let a = raw[p + 3];
            if a <= 16 {
                continue;
            }
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            let is_skin = is_anime_skin(r, g, b);
            let lab = rgb_to_lab(r, g, b);
            let is_hair = is_clear_hair_below_shoulder(
                r,
                g,
                b,
                lab,
                hair_lab,
                dominant_hair_is_cool_light,
                garment_lab,
            );
            clear_hair[idx] = is_hair;
            if a > 40 && !is_hair {
                let dx_abs = (x as f32 + 0.5 - face_cx).abs();
                // 防止外侧发束内部高紫暗缝线把 BFS 引漏到外侧卷发中
                let outer_hair_seam = dominant_hair_is_cool_light
                    && !is_skin
                    && dx_abs > fw * 0.60
                    && (b as i32 - r as i32) >= 38
                    && (b as i32 - g as i32) >= 54
                    && !garment_lab.is_some_and(|gl| lab_dist(lab, gl) <= 12.0);
                if !outer_hair_seam {
                    growable[idx] = true;
                }
            }
        }
    }

    // 2.5 连通域净化 clear_hair：剔除手掌/袖口/裙摆/大腿外沿孤立细碎灰白边与胸口零星微斑，
    // 仅保留成片连续的真实长发区域，彻底杜绝转头时手掌和裙边外侧飞出幽灵轮廓！
    let min_hair_comp_area = ((fw * 0.14).powi(2)).clamp(36.0, 220.0) as usize;
    let mut hair_vis = vec![false; w * h];
    let mut hq = VecDeque::new();
    let mut comp_pts: Vec<usize> = Vec::new();
    for sy in body_y0..h {
        let srow = sy * w;
        for sx in 0..w {
            let sidx = srow + sx;
            if !clear_hair[sidx] || hair_vis[sidx] {
                continue;
            }
            hair_vis[sidx] = true;
            hq.push_back((sx, sy));
            comp_pts.clear();
            let mut min_y = sy;
            let mut max_dx_abs = 0.0f32;
            while let Some((cx, cy)) = hq.pop_front() {
                let cidx = cy * w + cx;
                comp_pts.push(cidx);
                min_y = min_y.min(cy);
                max_dx_abs = max_dx_abs.max((cx as f32 + 0.5 - face_cx).abs());
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx >= w || ny < body_y0 || ny >= h {
                        continue;
                    }
                    let nidx = ny * w + nx;
                    if clear_hair[nidx] && !hair_vis[nidx] {
                        hair_vis[nidx] = true;
                        hq.push_back((nx, ny));
                    }
                }
            }
            // 判定是否为真实大片长发（或从肩线顶部垂落的真实胸前侧发束）
            let anchored_to_shoulder = min_y <= body_y0 + 18;
            let lower_body_stray =
                min_y as f32 > lm.shoulder_y + fh * 2.2 && comp_pts.len() < min_hair_comp_area * 3;
            let keep = (comp_pts.len() >= min_hair_comp_area || (anchored_to_shoulder && comp_pts.len() >= 24))
                && !lower_body_stray
                && !(comp_pts.len() < min_hair_comp_area * 2 && max_dx_abs < fw * 0.48 && !anchored_to_shoulder);
            if !keep {
                for &pidx in &comp_pts {
                    clear_hair[pidx] = false;
                    if raw[pidx * 4 + 3] > 20 {
                        growable[pidx] = true;
                    }
                }
            }
        }
    }

    // 3. 多锚点双向种子：裸肩/锁骨/双臂/双手/双腿暖肤 + 躯干中轴核心 + 下身深色裙摆
    let mut queue = VecDeque::new();
    let core_y0 = (lm.shoulder_y + fh * 0.14).floor().max(body_y0 as f32) as usize;
    let skirt_y0 = (lm.shoulder_y + fh * 1.60).floor().max(body_y0 as f32) as usize;

    for y in body_y0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            if !growable[idx] {
                continue;
            }
            let p = idx * 4;
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            let a = raw[p + 3];
            let dx_abs = (x as f32 + 0.5 - face_cx).abs();
            let (_, val) = rgb_sat_val(r, g, b);

            let skin_seed = a > 120 && is_anime_skin(r, g, b);
            let torso_core_seed = y >= core_y0 && dx_abs <= fw * 0.44;
            let lower_dark_garment_seed = y >= skirt_y0
                && dx_abs <= fw * 1.45
                && val < 0.35
                && !(hair_lab[0] <= 40.0 && lab_dist(rgb_to_lab(r, g, b), hair_lab) <= 18.0);

            if skin_seed || torso_core_seed || lower_dark_garment_seed {
                mask[idx] = true;
                queue.push_back((x, y));
            }
        }
    }

    // 极端兜底（若极罕见角色整身与发色几乎完全重合，确保中轴躯干保底非空）
    if queue.is_empty() {
        for y in core_y0.min(h)..h {
            let row = y * w;
            for x in 0..w {
                let idx = row + x;
                if raw[idx * 4 + 3] > 40 && (x as f32 + 0.5 - face_cx).abs() <= fw * 0.40 {
                    mask[idx] = true;
                    queue.push_back((x, y));
                }
            }
        }
    }

    // 4. 4-邻域连通域生长（完整连起一字肩 + 两只泡泡袖 + 双臂双手 + 黑束腰裙）
    while let Some((cx, cy)) = queue.pop_front() {
        let nbrs = [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ];
        for (nx, ny) in nbrs {
            if nx >= w || ny < body_y0 || ny >= h {
                continue;
            }
            let nidx = ny * w + nx;
            if growable[nidx] && !mask[nidx] {
                mask[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }

    // 5. 半径 3px 轻度形态学闭运算填补袖子/衣物内部衣褶暗缝与微洞（分离行/列扫描 O(W*H)，绝不吃入明确亮发丝）
    let mut dil_h = vec![false; w * h];
    let r_close = 3usize;
    for y in body_y0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(r_close);
            let x1 = (x + r_close).min(w - 1);
            let mut hit = false;
            for sx in x0..=x1 {
                if mask[row + sx] {
                    hit = true;
                    break;
                }
            }
            dil_h[row + x] = hit;
        }
    }
    let mut dilated = vec![false; w * h];
    for y in body_y0..h {
        let y0 = y.saturating_sub(r_close).max(body_y0);
        let y1 = (y + r_close).min(h - 1);
        let row = y * w;
        for x in 0..w {
            let mut hit = false;
            for sy in y0..=y1 {
                if dil_h[sy * w + x] {
                    hit = true;
                    break;
                }
            }
            dilated[row + x] = hit;
        }
    }
    let mut ero_h = vec![false; w * h];
    for y in body_y0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(r_close);
            let x1 = (x + r_close).min(w - 1);
            let mut all = true;
            for sx in x0..=x1 {
                if !dilated[row + sx] {
                    all = false;
                    break;
                }
            }
            ero_h[row + x] = all;
        }
    }
    for y in body_y0..h {
        let y0 = y.saturating_sub(r_close).max(body_y0);
        let y1 = (y + r_close).min(h - 1);
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            if mask[idx] || raw[idx * 4 + 3] <= 16 || clear_hair[idx] {
                continue;
            }
            let mut all = true;
            for sy in y0..=y1 {
                if !ero_h[sy * w + x] {
                    all = false;
                    break;
                }
            }
            if all {
                mask[idx] = true;
            }
        }
    }

    // 6. 紧贴袖子/手臂/手腕/手掌/裙摆外缘 3px 吸收所有非亮发轮廓描边与半透明抗锯齿边（alpha > 0！）
    let base_mask = mask.clone();
    let wi = w as i32;
    let hi = h as i32;
    for y in body_y0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            if base_mask[idx] || raw[idx * 4 + 3] == 0 || clear_hair[idx] {
                continue;
            }
            let xi = x as i32;
            let yi = y as i32;
            let mut touches_body = false;
            'nbr: for dy in -3i32..=3 {
                let ny = yi + dy;
                if ny < body_y0 as i32 || ny >= hi {
                    continue;
                }
                let nrow = (ny as usize) * w;
                for dx in -3i32..=3 {
                    let nx = xi + dx;
                    if nx < 0 || nx >= wi {
                        continue;
                    }
                    if dx * dx + dy * dy <= 10 && base_mask[nrow + nx as usize] {
                        touches_body = true;
                        break 'nbr;
                    }
                }
            }
            if touches_body {
                mask[idx] = true;
            }
        }
    }

    // 7. 构建肩线以下紧邻真头发的 3px 掩码（手掌/黑裙/大腿外围绝不靠近真头发，杜绝任何幽灵轮廓漏进后发！）
    let mut nh_h = vec![false; w * h];
    let r_hair = 3usize;
    for y in body_y0..h {
        let row = y * w;
        for x in 0..w {
            let x0 = x.saturating_sub(r_hair);
            let x1 = (x + r_hair).min(w - 1);
            let mut hit = false;
            for sx in x0..=x1 {
                if clear_hair[row + sx] {
                    hit = true;
                    break;
                }
            }
            nh_h[row + x] = hit;
        }
    }
    for y in body_y0..h {
        let y0 = y.saturating_sub(r_hair).max(body_y0);
        let y1 = (y + r_hair).min(h - 1);
        let row = y * w;
        for x in 0..w {
            let mut hit = false;
            for sy in y0..=y1 {
                if nh_h[sy * w + x] {
                    hit = true;
                    break;
                }
            }
            near_hair[row + x] = hit;
        }
    }

    (mask, near_hair, garment_lab)
}

/// 修补躯干层中被前垂细侧发挡住的窄竖空洞（左右均被 `layer_body` 夹住时，以左右稳定内部实色平滑插值填充），
/// 保证侧发随头轻摆时下方露出的锁骨皮肤与一字肩荷叶边平滑连贯、绝不外溢到透明画布或出现灰白边线。
fn inpaint_body_behind_side_hair(
    layer_body: &mut [u8],
    body_mask: &[bool],
    side_l: &[u8],
    side_r: &[u8],
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
) {
    let y0 = (lm.shoulder_y - 4.0).floor().max(0.0) as usize;
    let fh = (lm.face_bbox[3] - lm.face_bbox[1]).max(16.0);
    let y1 = (lm.shoulder_y + fh * 1.05).ceil().min(h as f32) as usize;
    if y0 >= y1 || w < 8 {
        return;
    }
    let max_span = ((lm.face_bbox[2] - lm.face_bbox[0]) * 0.22).round().clamp(10.0, 32.0) as usize;
    let snap = layer_body.to_vec();

    for y in y0..y1 {
        let row = y * w;
        for x in 1..(w - 1) {
            let idx = row + x;
            let p = idx * 4;
            if snap[p + 3] >= 220 || body_mask[idx] {
                continue;
            }
            if side_l[p + 3] <= 16 && side_r[p + 3] <= 16 {
                continue;
            }
            // 向左、向右各寻找最近的实心 layer_body 像素，并向内退 2px 取稳定色彩避免采到侧发灰紫抗锯齿边
            let mut left_x: Option<usize> = None;
            for step in 1..=max_span {
                if x < step {
                    break;
                }
                let lx = x - step;
                if snap[(row + lx) * 4 + 3] >= 245 {
                    let stable_lx = if lx >= 2 && snap[(row + lx - 2) * 4 + 3] >= 245 {
                        lx - 2
                    } else {
                        lx
                    };
                    left_x = Some(stable_lx);
                    break;
                }
            }
            let Some(lx) = left_x else {
                continue;
            };
            let mut right_x: Option<usize> = None;
            for step in 1..=max_span {
                let rx = x + step;
                if rx >= w {
                    break;
                }
                if snap[(row + rx) * 4 + 3] >= 245 {
                    let stable_rx = if rx + 2 < w && snap[(row + rx + 2) * 4 + 3] >= 245 {
                        rx + 2
                    } else {
                        rx
                    };
                    right_x = Some(stable_rx);
                    break;
                }
            }
            let Some(rx) = right_x else {
                continue;
            };
            if rx <= lx || (rx - lx) > max_span * 2 + 4 {
                continue;
            }
            let t = ((x as f32 - lx as f32) / (rx - lx) as f32).clamp(0.0, 1.0);
            let lp = (row + lx) * 4;
            let rp = (row + rx) * 4;
            layer_body[p] = (snap[lp] as f32 * (1.0 - t) + snap[rp] as f32 * t)
                .clamp(0.0, 255.0)
                .round() as u8;
            layer_body[p + 1] = (snap[lp + 1] as f32 * (1.0 - t) + snap[rp + 1] as f32 * t)
                .clamp(0.0, 255.0)
                .round() as u8;
            layer_body[p + 2] = (snap[lp + 2] as f32 * (1.0 - t) + snap[rp + 2] as f32 * t)
                .clamp(0.0, 255.0)
                .round() as u8;
            layer_body[p + 3] = 255;
        }
    }
}

/// 将肩线以下外侧后发发色向 `body_mask` 背后藏边延展 `14px`（仅写入纯发色，完全藏在 `layer_body` 之下），
/// 确保转头或长发飘动时，泡泡袖外沿与后发之间 1000% 永不露白缝。
#[allow(clippy::too_many_arguments)]
fn extend_back_hair_behind_body(
    layer_hair_back: &mut [u8],
    body_mask: &[bool],
    raw: &[u8],
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
    hair_lab: [f32; 3],
    hair_rgb: [f32; 3],
    dominant_hair_is_cool_light: bool,
    garment_lab: Option<[f32; 3]>,
) {
    let y0 = (lm.shoulder_y - 6.0).floor().max(0.0) as usize;
    if w == 0 || h == 0 || y0 >= h {
        return;
    }
    let max_dist: u8 = 10;
    let mut dist = vec![u8::MAX; w * h];
    let mut col = vec![[hair_rgb[0] as u8, hair_rgb[1] as u8, hair_rgb[2] as u8]; w * h];
    let mut q: VecDeque<(usize, usize)> = VecDeque::new();

    // 仅从肩线以下真实且色彩饱满的后发发色像素起播（严格排除交界暗描边或无彩度浅灰白边）
    let hair_chroma = hair_lab[1].hypot(hair_lab[2]);
    for y in y0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            if body_mask[idx] {
                continue;
            }
            let p = idx * 4;
            if layer_hair_back[p + 3] < 220 {
                continue;
            }
            let r = layer_hair_back[p];
            let g = layer_hair_back[p + 1];
            let b = layer_hair_back[p + 2];
            let (sat, val) = rgb_sat_val(r, g, b);
            if val < 0.45 || (hair_chroma >= 10.0 && sat < 0.14) {
                continue;
            }
            let lab = rgb_to_lab(r, g, b);
            if is_clear_hair_below_shoulder(
                r,
                g,
                b,
                lab,
                hair_lab,
                dominant_hair_is_cool_light,
                garment_lab,
            ) {
                // 只把紧邻 body_mask 的后发边界像素入队，极大减少 BFS 工作量
                let touches_body = (x > 0 && body_mask[idx - 1])
                    || (x + 1 < w && body_mask[idx + 1])
                    || (y > y0 && body_mask[idx - w])
                    || (y + 1 < h && body_mask[idx + w]);
                if touches_body {
                    dist[idx] = 0;
                    col[idx] = [
                        (r as f32 * 0.90).clamp(0.0, 255.0) as u8,
                        (g as f32 * 0.90).clamp(0.0, 255.0) as u8,
                        (b as f32 * 0.93).clamp(0.0, 255.0) as u8,
                    ];
                    q.push_back((x, y));
                }
            }
        }
    }

    while let Some((cx, cy)) = q.pop_front() {
        let cidx = cy * w + cx;
        let cd = dist[cidx];
        if cd >= max_dist {
            continue;
        }
        let nd = cd + 1;
        let c_rgb = col[cidx];
        for (nx, ny) in [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ] {
            if nx >= w || ny < y0 || ny >= h {
                continue;
            }
            let nidx = ny * w + nx;
            // 仅向 body_mask 背后（原画前景内部）藏边延展，绝不向外鼓出透明画布背景！
            if !body_mask[nidx] || raw[nidx * 4 + 3] < 40 || dist[nidx] <= nd {
                continue;
            }
            dist[nidx] = nd;
            col[nidx] = c_rgb;
            q.push_back((nx, ny));
        }
    }

    for y in y0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let d = dist[idx];
            if d == 0 || d > max_dist {
                continue;
            }
            let cov = smoothstep(max_dist as f32 + 0.5, 4.0, d as f32);
            let out_a = (cov * 255.0).clamp(0.0, 255.0).round() as u8;
            let p = idx * 4;
            if out_a > layer_hair_back[p + 3] {
                layer_hair_back[p] = col[idx][0];
                layer_hair_back[p + 1] = col[idx][1];
                layer_hair_back[p + 2] = col[idx][2];
                layer_hair_back[p + 3] = out_a;
            }
        }
    }
}

/// 为后发在头/颈背后铺设顺色防露白延展底（优先用对齐后的 `hair_back_clean`）。
/// 严格仅写入纯发色像素并使用圆润椭圆外轮廓柔边衰减，严禁写入脸蛋/眼睛/肤色/衣物或直角方框！
#[allow(clippy::too_many_arguments)]
fn build_back_hair_underlay(
    src: &RgbaImage,
    lm: &AnimeFaceLandmarks,
    hair_back_clean: Option<&RgbaImage>,
    hair_rgb: [f32; 3],
    hair_lab: [f32; 3],
    dominant_hair_is_cool_light: bool,
    garment_lab: Option<[f32; 3]>,
) -> Vec<u8> {
    let w = src.width() as usize;
    let h = src.height() as usize;
    let mut out = vec![0u8; w * h * 4];
    let fb = lm.face_bbox;
    let fw = (fb[2] - fb[0]).max(16.0);
    let fh = (fb[3] - fb[1]).max(16.0);
    let cx = (fb[0] + fb[2]) * 0.5;

    let x0 = (fb[0] - fw * 0.42).floor().max(0.0) as usize;
    let x1 = (fb[2] + fw * 0.42).ceil().min(w as f32) as usize;
    let y0 = lm.head_bbox[1].floor().max(0.0) as usize;
    let y1 = (lm.shoulder_y + fh * 0.55).ceil().min(h as f32) as usize;
    let raw = src.as_raw();

    // 圆润椭圆轮廓参数：覆盖头顶、头后、颈后与上肩背后，彻底告别直角方框裁边与头顶转头露白
    let ell_cy = (y0 as f32 + y1 as f32) * 0.5;
    let ell_rx = ((x1.saturating_sub(x0)) as f32 * 0.5).max(8.0);
    let ell_ry = ((y1.saturating_sub(y0)) as f32 * 0.5).max(8.0);
    let shade = [
        (hair_rgb[0] * 0.80).clamp(0.0, 255.0).round() as u8,
        (hair_rgb[1] * 0.80).clamp(0.0, 255.0).round() as u8,
        (hair_rgb[2] * 0.84).clamp(0.0, 255.0).round() as u8,
    ];

    // 校验像素是否为可安全写入后发的纯净发色（严禁写入肤色、眼睛紫瞳、发饰蝴蝶、嘴部或衣物色）
    let is_safe_hair_px = |xf: f32, yf: f32, r: u8, g: u8, b: u8| -> bool {
        if is_anime_skin(r, g, b) {
            return false;
        }
        let in_eye_or_acc = point_in_expanded_box(xf, yf, lm.left_eye_box, 6.0)
            || point_in_expanded_box(xf, yf, lm.right_eye_box, 6.0)
            || lm
                .accessory_boxes
                .iter()
                .any(|&ab| point_in_expanded_box(xf, yf, ab, 6.0));
        let lab = rgb_to_lab(r, g, b);
        let d_hair = lab_dist(lab, hair_lab);
        let (sat, val) = rgb_sat_val(r, g, b);
        if in_eye_or_acc {
            // 眼眶与发饰范围内仅接受严格贴近头顶主发色且低饱和的纯净发丝，绝不复制紫瞳或蝴蝶翼！
            return d_hair <= 18.0 && sat <= 0.30 && val >= 0.45;
        }
        if is_clear_hair_below_shoulder(
            r,
            g,
            b,
            lab,
            hair_lab,
            dominant_hair_is_cool_light,
            garment_lab,
        ) {
            return true;
        }
        d_hair <= 24.0
            && !(hair_lab[0] > 50.0 && val < 0.35)
            && !garment_lab.is_some_and(|gl| lab_dist(lab, gl) <= 14.0 && lab_dist(lab, gl) < d_hair)
    };

    if let Some(hb_img) = hair_back_clean {
        // 云端返回的 hair_back_clean 普遍带不透明纯色背景：若透明像素占比 < 8%，必须先执行 Lab 去背与边缘去溢！
        let owned_clean: Option<RgbaImage> = if !has_transparent_background(hb_img) {
            let mut cleaned = hb_img.clone();
            remove_opaque_background_lab(&mut cleaned);
            decontaminate_alpha_fringe(&mut cleaned);
            Some(cleaned)
        } else {
            None
        };
        let hb_raw = owned_clean.as_ref().unwrap_or(hb_img).as_raw();

        // 约束在原画前景外轮廓轻度膨胀软遮罩 + 圆润椭圆柔边内，严禁在透明背景区写实心方块或写入脸/衣
        let dilate_r = safe_clamp((fw * 0.025).round(), 2.0, 4.0) as i32;
        let dilate_r_f = dilate_r as f32;

        for y in y0..y1 {
            let yf = y as f32 + 0.5;
            let eny = (yf - ell_cy) / ell_ry;
            for x in x0..x1 {
                let xf = x as f32 + 0.5;
                let enx = (xf - cx) / ell_rx;
                let ell_r = enx.hypot(eny);
                let ell_soft = smoothstep(1.02, 0.78, ell_r);
                if ell_soft <= 0.01 {
                    continue;
                }

                let p = (y * w + x) * 4;
                let hb_a = hb_raw[p + 3];
                if hb_a <= 16 {
                    continue;
                }

                let fg_soft = if raw[p + 3] >= 40 {
                    1.0f32
                } else {
                    let mut min_d2 = (dilate_r * dilate_r + 1) as i32;
                    let xi = x as i32;
                    let yi = y as i32;
                    for dy in -dilate_r..=dilate_r {
                        let ny = yi + dy;
                        if ny < 0 || ny >= h as i32 {
                            continue;
                        }
                        let nrow = (ny as usize) * w;
                        for dx in -dilate_r..=dilate_r {
                            let nx = xi + dx;
                            if nx < 0 || nx >= w as i32 {
                                continue;
                            }
                            let d2 = dx * dx + dy * dy;
                            if d2 >= min_d2 {
                                continue;
                            }
                            if raw[(nrow + nx as usize) * 4 + 3] >= 40 {
                                min_d2 = d2;
                            }
                        }
                    }
                    if min_d2 <= dilate_r * dilate_r {
                        smoothstep(dilate_r_f + 0.5, 0.0, (min_d2 as f32).sqrt())
                    } else {
                        0.0
                    }
                };
                if fg_soft <= 0.01 {
                    continue;
                }

                let hr = hb_raw[p];
                let hg = hb_raw[p + 1];
                let hb = hb_raw[p + 2];
                // 仅当云端像素确实是纯净发色时直接取用；若含脸蛋/紫瞳/蝴蝶/皮肤/衣服，绝不复制，改为纯柔和背影发色！
                let (cr, cg, cb) = if is_safe_hair_px(xf, yf, hr, hg, hb) {
                    (hr, hg, hb)
                } else if raw[p + 3] >= 40 {
                    (shade[0], shade[1], shade[2])
                } else {
                    continue;
                };

                let out_a = ((hb_a as f32) * fg_soft * ell_soft)
                    .clamp(0.0, 255.0)
                    .round() as u8;
                if out_a > 0 {
                    out[p] = cr;
                    out[p + 1] = cg;
                    out[p + 2] = cb;
                    out[p + 3] = out_a;
                }
            }
        }
        return out;
    }

    // 本地后发顺色延展：圆润椭圆柔边内、仅限原画角色轮廓内部铺垫比主发略深 18% 的柔和背影发色
    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        let eny = (yf - ell_cy) / ell_ry;
        let t = ((yf - y0 as f32) / ((y1 - y0).max(1) as f32)).clamp(0.0, 1.0);
        let local_rx = (fw * (0.64 + 0.22 * t)).min(ell_rx);
        for x in x0..x1 {
            let p = (y * w + x) * 4;
            // 仅在原画角色轮廓内部铺垫，绝不向外鼓出破坏原画轮廓或写方框
            if raw[p + 3] < 40 {
                continue;
            }
            let xf = x as f32 + 0.5;
            let enx = (xf - cx) / local_rx.max(8.0);
            let ell_r = enx.hypot(eny);
            let cov = smoothstep(1.02, 0.78, ell_r);
            if cov > 0.01 {
                out[p] = shade[0];
                out[p + 1] = shade[1];
                out[p + 2] = shade[2];
                out[p + 3] = (cov * 255.0).clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    out
}

fn extend_neck_behind_chin(
    neck_buf: &mut [u8],
    w: usize,
    h: usize,
    neck_box: [f32; 4],
    chin_y: f32,
    skin_rgb: [f32; 3],
) {
    let x0 = neck_box[0].floor().max(0.0) as usize;
    let x1 = neck_box[2].ceil().min(w as f32) as usize;
    let y0 = (chin_y - 14.0).floor().max(0.0) as usize;
    let y1 = (chin_y + 2.0).ceil().min(h as f32) as usize;
    let cx = (neck_box[0] + neck_box[2]) * 0.5;
    let hw = ((neck_box[2] - neck_box[0]) * 0.45).max(6.0);

    let shadow_skin = [
        (skin_rgb[0] * 0.88).clamp(0.0, 255.0) as u8,
        (skin_rgb[1] * 0.84).clamp(0.0, 255.0) as u8,
        (skin_rgb[2] * 0.84).clamp(0.0, 255.0) as u8,
    ];
    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        let vt = smoothstep(chin_y - 14.0, chin_y - 4.0, yf);
        for x in x0..x1 {
            let xf = x as f32 + 0.5;
            let p = (y * w + x) * 4;
            if neck_buf[p + 3] > 200 {
                continue;
            }
            let ht = smoothstep(1.0, 0.72, (xf - cx).abs() / hw);
            let a = (vt * ht * 255.0).clamp(0.0, 255.0).round() as u8;
            if a > neck_buf[p + 3] {
                neck_buf[p] = shadow_skin[0];
                neck_buf[p + 1] = shadow_skin[1];
                neck_buf[p + 2] = shadow_skin[2];
                neck_buf[p + 3] = a;
            }
        }
    }
}

/// 针对 RGBA 原始字节缓冲执行邻域不透明像素色扩散去溢（消除半透明外缘泛白/灰边）。
fn decontaminate_buffer_fringe(buf: &mut [u8], w: usize, h: usize) {
    if w < 3 || h < 3 || buf.len() < w * h * 4 {
        return;
    }
    let snap = buf.to_vec();
    let wi = w as i32;
    let hi = h as i32;
    for y in 0..hi {
        for x in 0..wi {
            let idx = ((y * wi + x) * 4) as usize;
            let a = snap[idx + 3];
            if a == 0 || a >= 242 {
                continue;
            }
            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_w = 0.0f32;
            for dy in -2i32..=2 {
                let ny = y + dy;
                if ny < 0 || ny >= hi {
                    continue;
                }
                for dx in -2i32..=2 {
                    let nx = x + dx;
                    if nx < 0 || nx >= wi {
                        continue;
                    }
                    let nidx = ((ny * wi + nx) * 4) as usize;
                    let na = snap[nidx + 3];
                    if na >= 235 {
                        let wt = (na as f32 / 255.0) / (1.0 + (dx * dx + dy * dy) as f32);
                        sum_r += snap[nidx] as f32 * wt;
                        sum_g += snap[nidx + 1] as f32 * wt;
                        sum_b += snap[nidx + 2] as f32 * wt;
                        sum_w += wt;
                    }
                }
            }
            if sum_w > 1e-4 {
                buf[idx] = (sum_r / sum_w).clamp(0.0, 255.0).round() as u8;
                buf[idx + 1] = (sum_g / sum_w).clamp(0.0, 255.0).round() as u8;
                buf[idx + 2] = (sum_b / sum_w).clamp(0.0, 255.0).round() as u8;
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ArmSepRow {
    y: usize,
    torso_edge: usize,
    arm_x0: usize,
    arm_x1: usize,
}

/// A-Pose 四肢安全保守自动分离：
/// 仅在肩线以下 `shoulder_y..waist_y` 检测到与主躯干之间存在清晰透明分离空隙的独立外展手臂时，
/// 才切出 `arm_upper_l/r` 与 `arm_forearm_l/r`（肘部保留 6–10px 柔和圆弧重叠，腋下/肩窝做 10–14px
/// 躯干安全补底）；紧贴身体的立绘安全跳过，绝不误切。
#[allow(clippy::type_complexity)]
fn separate_apose_arms(
    layer_body: &mut [u8],
    raw: &[u8],
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
) -> (Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>) {
    if w < 32 || h < 32 || layer_body.len() < w * h * 4 {
        return (None, None, None, None);
    }
    let fb = lm.face_bbox;
    let fw = (fb[2] - fb[0]).max(16.0);
    let fh = (fb[3] - fb[1]).max(16.0);
    let face_cx = (fb[0] + fb[2]) * 0.5;

    if lm.fg_bbox[3] - lm.shoulder_y < fh * 0.85 {
        return (None, None, None, None);
    }

    let fg_h = (lm.fg_bbox[3] - lm.fg_bbox[1]).max(fh * 2.0);
    let scan_y0 = (lm.shoulder_y + fh * 0.32).floor().max(0.0) as usize;
    let scan_y1 = (lm.shoulder_y + fh * 4.2)
        .max(lm.shoulder_y + fg_h * 0.52)
        .min(lm.fg_bbox[3])
        .ceil()
        .min(h as f32) as usize;
    if scan_y0 >= scan_y1 {
        return (None, None, None, None);
    }

    let gap_min = (fw * 0.045).round().clamp(4.0, 12.0) as usize;
    let min_arm_w = (fw * 0.065).round().clamp(4.0, 22.0) as usize;
    let min_torso_w = (fw * 0.65).round().clamp(10.0, 180.0) as usize;
    let cx_i = face_cx.round().clamp(0.0, (w - 1) as f32) as usize;

    let mut sep_l_rows: Vec<ArmSepRow> = Vec::new();
    let mut sep_r_rows: Vec<ArmSepRow> = Vec::new();
    let mut runs: Vec<(usize, usize)> = Vec::with_capacity(8);

    for y in scan_y0..scan_y1 {
        let row = y * w;
        runs.clear();
        let mut x = 0usize;
        while x < w {
            // 使用 >= 128 过滤头发拆层后残留的半透明淡色发丝，防止它们伪装成手臂导致 row_guard 跳变
            while x < w && layer_body[(row + x) * 4 + 3] < 128 {
                x += 1;
            }
            if x >= w {
                break;
            }
            let x0 = x;
            while x < w && layer_body[(row + x) * 4 + 3] >= 128 {
                x += 1;
            }
            let x1 = x - 1;
            if x1 - x0 + 1 >= 3 {
                runs.push((x0, x1));
            }
        }
        if runs.is_empty() {
            continue;
        }
        // 查找覆盖躯干中轴且宽度足够的主躯干段（防细发丝/衣褶造成胸口误切）
        let Some(&(torso_l, torso_r)) = runs.iter().find(|&&(rx0, rx1)| {
            rx0 <= cx_i.saturating_add((fw * 0.14) as usize)
                && rx1.saturating_add((fw * 0.14) as usize) >= cx_i
                && (rx1 - rx0 + 1) >= min_torso_w
        }) else {
            if y as f32 > lm.shoulder_y + fh * 1.65 {
                break;
            }
            continue;
        };

        // 角色左臂（画面右侧 x > torso_r，且必须明确位于胸廓外侧）
        if let Some(&(ax0, ax1)) = runs.iter().find(|&&(rx0, rx1)| {
            rx0 >= torso_r.saturating_add(gap_min)
                && (rx0 as f32) >= face_cx + fw * 0.50
                && (rx1 - rx0 + 1) >= min_arm_w
                && (rx0 as f32) < face_cx + fw * 3.8
        }) {
            sep_l_rows.push(ArmSepRow {
                y,
                torso_edge: torso_r,
                arm_x0: ax0,
                arm_x1: ax1,
            });
        }

        // 角色右臂（画面左侧 x < torso_l，且必须明确位于胸廓外侧）
        if let Some(&(ax0, ax1)) = runs.iter().rev().find(|&&(rx0, rx1)| {
            rx1.saturating_add(gap_min) <= torso_l
                && (rx1 as f32) <= face_cx - fw * 0.50
                && (rx1 - rx0 + 1) >= min_arm_w
                && (rx1 as f32) > face_cx - fw * 3.8
        }) {
            sep_r_rows.push(ArmSepRow {
                y,
                torso_edge: torso_l,
                arm_x0: ax0,
                arm_x1: ax1,
            });
        }
    }

    let min_sep_rows = (fh * 0.18).round().clamp(10.0, 48.0) as usize;
    let clean_l_rows = select_true_arm_sep_rows(&sep_l_rows, face_cx, fw, true);
    let clean_r_rows = select_true_arm_sep_rows(&sep_r_rows, face_cx, fw, false);
    let (upper_l, forearm_l) = if clean_l_rows.len() >= min_sep_rows {
        extract_single_apose_arm(layer_body, raw, w, h, lm, true, &clean_l_rows)
    } else {
        (None, None)
    };
    let (upper_r, forearm_r) = if clean_r_rows.len() >= min_sep_rows {
        extract_single_apose_arm(layer_body, raw, w, h, lm, false, &clean_r_rows)
    } else {
        (None, None)
    };

    (upper_l, forearm_l, upper_r, forearm_r)
}

/// 从候选腋下分离行中过滤「胸+袖尚粘连却抓到外侧漂浮发丝」以及「肩部细缝伪分离」噪点，
/// 仅保留真正的连续腋下→前臂主分离段。
fn select_true_arm_sep_rows(
    rows: &[ArmSepRow],
    face_cx: f32,
    fw: f32,
    is_char_left: bool,
) -> Vec<ArmSepRow> {
    if rows.is_empty() {
        return Vec::new();
    }
    // 1. 估算真实腰/胸廓半宽（取下四分位数，免疫胸+袖合并时的异常宽行）
    let mut half_ws: Vec<f32> = rows
        .iter()
        .map(|r| {
            if is_char_left {
                (r.torso_edge as f32 - face_cx).max(0.0)
            } else {
                (face_cx - r.torso_edge as f32).max(0.0)
            }
        })
        .collect();
    half_ws.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let q25_hw = half_ws[half_ws.len() / 4];
    let max_valid_torso_hw = (q25_hw * 1.25 + fw * 0.10).max(fw * 0.85);

    let filtered: Vec<ArmSepRow> = rows
        .iter()
        .copied()
        .filter(|r| {
            let hw = if is_char_left {
                (r.torso_edge as f32 - face_cx).max(0.0)
            } else {
                (face_cx - r.torso_edge as f32).max(0.0)
            };
            hw <= max_valid_torso_hw
        })
        .collect();
    if filtered.is_empty() {
        return Vec::new();
    }

    // 2. 按 Y 与躯干边缘连续性聚类（允许行间 <= 8px 细小缺口，但 torso_edge 单步水平骤跳 > 0.24*fw 必为胸+袖粘连假段，强制断开）
    let max_edge_jump = (fw * 0.24).max(16.0);
    let mut best_start = 0usize;
    let mut best_end = 1usize;
    let mut cur_start = 0usize;
    for i in 1..filtered.len() {
        let y_gap = filtered[i].y > filtered[i - 1].y + 8;
        let edge_jump = (filtered[i].torso_edge as f32 - filtered[i - 1].torso_edge as f32).abs()
            > max_edge_jump;
        if y_gap || edge_jump {
            if i - cur_start > best_end - best_start {
                best_start = cur_start;
                best_end = i;
            }
            cur_start = i;
        }
    }
    if filtered.len() - cur_start > best_end - best_start {
        best_start = cur_start;
        best_end = filtered.len();
    }

    filtered[best_start..best_end].to_vec()
}

#[allow(clippy::too_many_arguments)]
fn extract_single_apose_arm(
    layer_body: &mut [u8],
    raw: &[u8],
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
    is_char_left: bool,
    sep_rows: &[ArmSepRow],
) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let Some(first_sep) = sep_rows.first() else {
        return (None, None);
    };
    let fb = lm.face_bbox;
    let fw = (fb[2] - fb[0]).max(16.0);
    let fh = (fb[3] - fb[1]).max(16.0);
    let face_cx = (fb[0] + fb[2]) * 0.5;

    let armpit_y = first_sep.y;
    // 取腋下前 <= 8 行的中位数空隙中心，抗单行衣褶波动
    let mut top_mids: Vec<f32> = sep_rows
        .iter()
        .take(8)
        .map(|sr| {
            if is_char_left {
                (sr.torso_edge as f32 + sr.arm_x0 as f32) * 0.5
            } else {
                (sr.torso_edge as f32 + sr.arm_x1 as f32) * 0.5
            }
        })
        .collect();
    top_mids.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let armpit_x = top_mids[top_mids.len() / 2];

    // 构建连续平滑的逐行躯干护栏（sep_rows 间的小空隙线性插值，严禁跳回默认值造成手臂拦腰断层）
    let mut row_guard = vec![armpit_x.round().clamp(0.0, (w - 1) as f32) as usize; h];
    let last_sep = sep_rows.last().copied().unwrap_or(*first_sep);
    let mid_of = |sr: &ArmSepRow| -> usize {
        if is_char_left {
            (sr.torso_edge + sr.arm_x0) / 2
        } else {
            (sr.torso_edge + sr.arm_x1) / 2
        }
    };
    for i in 0..sep_rows.len() {
        let g0 = mid_of(&sep_rows[i]);
        row_guard[sep_rows[i].y] = g0;
        if i + 1 < sep_rows.len() {
            let y0 = sep_rows[i].y;
            let y1 = sep_rows[i + 1].y;
            if y1 > y0 + 1 {
                let g1 = mid_of(&sep_rows[i + 1]);
                let span = (y1 - y0) as f32;
                for y in (y0 + 1)..y1 {
                    let t = (y - y0) as f32 / span;
                    row_guard[y] = (g0 as f32 + (g1 as f32 - g0 as f32) * t)
                        .round()
                        .clamp(0.0, (w - 1) as f32) as usize;
                }
            }
        }
    }
    let tail_guard = if is_char_left {
        mid_of(&last_sep).max((face_cx + fw * 0.42) as usize)
    } else {
        mid_of(&last_sep).min((face_cx - fw * 0.42).max(0.0) as usize)
    };
    for y in (last_sep.y + 1)..h {
        row_guard[y] = tail_guard;
    }

    let fg_h = (lm.fg_bbox[3] - lm.fg_bbox[1]).max(fh * 2.0);
    let max_hand_y = ((lm.shoulder_y + fh * 5.2)
        .max(lm.shoulder_y + fg_h * 0.65)
        .min(lm.fg_bbox[3])
        .ceil() as usize)
        .min(h - 1);

    let sh_y = (lm.shoulder_y - 3.0).max(0.0);
    let sh_y_u = sh_y.floor() as usize;
    // 肩线切面沿天然袖笼线从肩窝微外倾过渡到腋下，绝不向胸口/锁骨内侧乱切
    let shoulder_cut_x = if is_char_left {
        (armpit_x + fw * 0.06).max(face_cx + fw * 0.56)
    } else {
        (armpit_x - fw * 0.06).min(face_cx - fw * 0.56)
    };
    let cut_feather = safe_clamp(fw * 0.055, 4.0, 9.0);
    let cut_x_at = |y: usize| -> f32 {
        if y < armpit_y {
            let yf = y as f32 + 0.5;
            let t = ((yf - sh_y) / (armpit_y as f32 - sh_y).max(1.0)).clamp(0.0, 1.0);
            shoulder_cut_x + (armpit_x - shoulder_cut_x) * t
        } else {
            row_guard[y] as f32
        }
    };

    // 1. 从纯净主分离段向全臂（含上方肩帽/上袖与下方灯笼袖口/指尖）做统一受限 4-邻域 BFS
    let mut arm_conn_mask = vec![false; w * h];
    let mut q: VecDeque<(usize, usize)> = VecDeque::new();
    for sr in sep_rows {
        let row = sr.y * w;
        for x in sr.arm_x0..=sr.arm_x1.min(w - 1) {
            let idx = row + x;
            if layer_body[idx * 4 + 3] >= 96 && !arm_conn_mask[idx] {
                arm_conn_mask[idx] = true;
                q.push_back((x, sr.y));
            }
        }
    }

    while let Some((cx, cy)) = q.pop_front() {
        for (nx, ny) in [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ] {
            if nx >= w || ny < sh_y_u || ny > max_hand_y {
                continue;
            }
            let guard_x = cut_x_at(ny);
            if ny < armpit_y {
                if is_char_left && (nx as f32) < guard_x - cut_feather {
                    continue;
                }
                if !is_char_left && (nx as f32) > guard_x + cut_feather {
                    continue;
                }
            } else {
                if is_char_left && nx <= row_guard[ny] {
                    continue;
                }
                if !is_char_left && nx >= row_guard[ny] {
                    continue;
                }
            }
            let nidx = ny * w + nx;
            if !arm_conn_mask[nidx] && layer_body[nidx * 4 + 3] >= 16 {
                arm_conn_mask[nidx] = true;
                q.push_back((nx, ny));
            }
        }
    }

    // 2. 构建平滑整臂权重图（仅作用于连通手臂区域，肩部柔和羽化、臂身与指尖 100% 完整）
    let mut arm_w = vec![0.0f32; w * h];
    let mut arm_top_y = max_hand_y as f32;
    let mut hand_bot_y = armpit_y as f32;
    let mut arm_pixel_count = 0usize;

    for y in sh_y_u..=max_hand_y {
        let yf = y as f32 + 0.5;
        let row = y * w;
        let cut_x = cut_x_at(y);
        for x in 0..w {
            let idx = row + x;
            if !arm_conn_mask[idx] {
                continue;
            }
            let a = layer_body[idx * 4 + 3];
            if a == 0 {
                continue;
            }
            let xf = x as f32 + 0.5;
            let w_val = if y >= armpit_y {
                1.0
            } else if is_char_left {
                smoothstep(cut_x - cut_feather, cut_x + cut_feather, xf)
            } else {
                smoothstep(cut_x + cut_feather, cut_x - cut_feather, xf)
            };
            if w_val > 0.01 {
                arm_w[idx] = w_val;
                if w_val > 0.45 && a >= 64 {
                    arm_top_y = arm_top_y.min(yf);
                    hand_bot_y = hand_bot_y.max(yf);
                    arm_pixel_count += 1;
                }
            }
        }
    }

    if arm_pixel_count < 80 || (hand_bot_y - arm_top_y) < 24.0 {
        return (None, None);
    }

    // 3. 肘部分界（按真实臂长 48% 切分，保留 14-26px 宽裕圆弧重叠，大角度抬臂/屈肘绝不露缝）
    let arm_len = (hand_bot_y - arm_top_y).max(24.0);
    let elbow_y = arm_top_y + arm_len * 0.48;
    let elbow_overlap = safe_clamp(arm_len * 0.085, 12.0, 26.0);

    // 估算肘部附近手臂水平中心与半宽，用于构造自然向下的柔和圆弧分界线
    let eb_y0 = (elbow_y - elbow_overlap).floor().max(0.0) as usize;
    let eb_y1 = (elbow_y + elbow_overlap).ceil().min(h as f32) as usize;
    let mut eb_min_x = f32::INFINITY;
    let mut eb_max_x = f32::NEG_INFINITY;
    for y in eb_y0..eb_y1 {
        let row = y * w;
        for x in 0..w {
            if arm_w[row + x] > 0.5 && layer_body[(row + x) * 4 + 3] >= 64 {
                let xf = x as f32 + 0.5;
                eb_min_x = eb_min_x.min(xf);
                eb_max_x = eb_max_x.max(xf);
            }
        }
    }
    let (elbow_cx, elbow_hw) = if eb_min_x.is_finite() {
        (
            (eb_min_x + eb_max_x) * 0.5,
            ((eb_max_x - eb_min_x) * 0.5).max(8.0),
        )
    } else {
        (armpit_x, (fw * 0.16).max(8.0))
    };

    let mut upper_buf = vec![0u8; w * h * 4];
    let mut forearm_buf = vec![0u8; w * h * 4];
    let mut upper_px = 0usize;
    let mut forearm_px = 0usize;

    for y in sh_y_u..=max_hand_y {
        let yf = y as f32 + 0.5;
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let aw = arm_w[idx];
            if aw <= 0.01 {
                continue;
            }
            let p = idx * 4;
            let sa = layer_body[p + 3];
            if sa == 0 {
                continue;
            }
            let xf = x as f32 + 0.5;
            let nx = ((xf - elbow_cx) / elbow_hw).clamp(-1.0, 1.0);
            let arc_y = elbow_y + elbow_overlap * 0.35 * (1.0 - nx * nx);

            let uw = aw * smoothstep(arc_y + elbow_overlap, arc_y - elbow_overlap * 0.55, yf);
            let fw_wt = aw * smoothstep(arc_y - elbow_overlap, arc_y + elbow_overlap * 0.55, yf);

            let ua = ((sa as f32) * uw).clamp(0.0, 255.0).round() as u8;
            if ua > 0 {
                upper_buf[p] = layer_body[p];
                upper_buf[p + 1] = layer_body[p + 1];
                upper_buf[p + 2] = layer_body[p + 2];
                upper_buf[p + 3] = ua;
                if ua >= 48 {
                    upper_px += 1;
                }
            }
            let fa = ((sa as f32) * fw_wt).clamp(0.0, 255.0).round() as u8;
            if fa > 0 {
                forearm_buf[p] = layer_body[p];
                forearm_buf[p + 1] = layer_body[p + 1];
                forearm_buf[p + 2] = layer_body[p + 2];
                forearm_buf[p + 3] = fa;
                if fa >= 48 {
                    forearm_px += 1;
                }
            }
        }
    }

    if upper_px < 36 || forearm_px < 36 {
        return (None, None);
    }

    // 4. 在 layer_body 中温和擦除已分离出去的外侧臂部，并沿肩窝/腋下交界处做 12px 内向躯干安全补底
    for y in sh_y_u..=max_hand_y {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let aw = arm_w[idx];
            if aw <= 0.01 {
                continue;
            }
            let p = idx * 4;
            let keep = if y >= armpit_y {
                0.0
            } else {
                (1.0 - aw).clamp(0.0, 1.0)
            };
            layer_body[p + 3] = ((layer_body[p + 3] as f32) * keep).clamp(0.0, 255.0).round() as u8;
        }
    }

    // 腋下/肩窝 28px 内向安全延展补底（严格限制在原图前景上臂覆盖区内，静止 100% 隐藏、抬臂防露白底！）
    let patch_y1 = (armpit_y + 18).min(h - 1);
    let max_patch_dist: u8 = 28;
    let mut dist = vec![u8::MAX; w * h];
    let mut pcol = vec![[0u8; 3]; w * h];
    let mut pq: VecDeque<(usize, usize)> = VecDeque::new();

    for y in sh_y_u..=patch_y1 {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let p = idx * 4;
            if layer_body[p + 3] < 210 {
                continue;
            }
            let touches_cut = (x > 0 && arm_w[idx - 1] > 0.20)
                || (x + 1 < w && arm_w[idx + 1] > 0.20)
                || (y > sh_y_u && arm_w[idx - w] > 0.20)
                || (y + 1 <= patch_y1 && arm_w[idx + w] > 0.20);
            if touches_cut {
                dist[idx] = 0;
                pcol[idx] = [layer_body[p], layer_body[p + 1], layer_body[p + 2]];
                pq.push_back((x, y));
            }
        }
    }

    while let Some((cx, cy)) = pq.pop_front() {
        let cidx = cy * w + cx;
        let cd = dist[cidx];
        if cd >= max_patch_dist {
            continue;
        }
        let nd = cd + 1;
        let rgb = pcol[cidx];
        for (nx, ny) in [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ] {
            if nx >= w || ny < sh_y_u || ny > patch_y1 {
                continue;
            }
            let nidx = ny * w + nx;
            // 仅在被切出的肩窝原前景内部补底
            if arm_w[nidx] <= 0.15 || raw[nidx * 4 + 3] < 32 || dist[nidx] <= nd {
                continue;
            }
            dist[nidx] = nd;
            pcol[nidx] = rgb;
            pq.push_back((nx, ny));
        }
    }

    for y in sh_y_u..=patch_y1 {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let d = dist[idx];
            if d == 0 || d > max_patch_dist {
                continue;
            }
            let cov = smoothstep(max_patch_dist as f32 + 0.5, 5.0, d as f32);
            let out_a = (cov * 255.0).clamp(0.0, 255.0).round() as u8;
            let p = idx * 4;
            if out_a > layer_body[p + 3] {
                layer_body[p] = pcol[idx][0];
                layer_body[p + 1] = pcol[idx][1];
                layer_body[p + 2] = pcol[idx][2];
                layer_body[p + 3] = out_a;
            }
        }
    }

    decontaminate_buffer_fringe(&mut upper_buf, w, h);
    decontaminate_buffer_fringe(&mut forearm_buf, w, h);

    (Some(upper_buf), Some(forearm_buf))
}

/// 全身 / 3/4 身人物裙摆自动分离 (`skirt_hem`)：
/// 当人物总前景高度显著超过头肩高度 (`fg_h > head_h * 2.4`) 时，在腰线以下切出独立裙摆层，
/// 顶部带柔和羽化与上衣衔接，并自动获得 `ParamSkirtSway` 二级物理飘动。
fn separate_skirt_hem(
    layer_body: &mut [u8],
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
) -> Option<Vec<u8>> {
    if w < 16 || h < 16 || layer_body.len() < w * h * 4 {
        return None;
    }
    let fb = lm.face_bbox;
    let fh = (fb[3] - fb[1]).max(16.0);
    let head_h = (lm.head_bbox[3] - lm.head_bbox[1]).max(fh);
    let fg_h = lm.fg_bbox[3] - lm.fg_bbox[1];

    if fg_h <= head_h * 2.4 {
        return None;
    }

    let waist_y = (lm.shoulder_y + fh * 1.85).max(lm.fg_bbox[1] + fg_h * 0.54);
    if lm.fg_bbox[3] - waist_y < fh * 0.35 {
        return None;
    }

    let feather = safe_clamp(fh * 0.08, 6.0, 14.0);
    let y0 = (waist_y - feather).floor().max(0.0) as usize;
    let y1 = (lm.fg_bbox[3].ceil() as usize).min(h);
    if y0 >= y1 {
        return None;
    }

    let mut skirt_buf = vec![0u8; w * h * 4];
    let mut skirt_px = 0usize;

    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        let skirt_w = smoothstep(waist_y - feather, waist_y + feather * 0.55, yf);
        if skirt_w <= 0.01 {
            continue;
        }
        let row = y * w;
        for x in 0..w {
            let p = (row + x) * 4;
            let ba = layer_body[p + 3];
            if ba == 0 {
                continue;
            }
            let sa = ((ba as f32) * skirt_w).clamp(0.0, 255.0).round() as u8;
            if sa > 0 {
                skirt_buf[p] = layer_body[p];
                skirt_buf[p + 1] = layer_body[p + 1];
                skirt_buf[p + 2] = layer_body[p + 2];
                skirt_buf[p + 3] = sa;
                if sa >= 48 {
                    skirt_px += 1;
                }
            }
        }
    }

    if skirt_px < 64 {
        return None;
    }

    // 躯干保留腰线下方柔和过渡，再平滑衰减退出避免与裙摆重影
    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        let torso_keep = smoothstep(waist_y + feather * 1.05, waist_y - feather * 0.15, yf);
        if torso_keep >= 0.999 {
            continue;
        }
        let row = y * w;
        for x in 0..w {
            let p = (row + x) * 4;
            if layer_body[p + 3] > 0 {
                layer_body[p + 3] = ((layer_body[p + 3] as f32) * torso_keep)
                    .clamp(0.0, 255.0)
                    .round() as u8;
            }
        }
    }

    decontaminate_buffer_fringe(&mut skirt_buf, w, h);
    Some(skirt_buf)
}

/// 在左右眼正下方双颊解剖坐标合成细腻的高斯柔粉透明腮红层 (`cheek_blush`)，
/// 严格以 `face_oval` 裁剪且避开眼眶，绝不破坏原始脸层。
fn build_cheek_blush_layer(
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
    face_oval: &[f32],
    skin_rgb: [f32; 3],
) -> Vec<u8> {
    let mut blush = vec![0u8; w * h * 4];
    if w == 0 || h == 0 || face_oval.len() < w * h {
        return blush;
    }

    let fb = lm.face_bbox;
    let fw = (fb[2] - fb[0]).max(16.0);
    let fh = (fb[3] - fb[1]).max(16.0);

    // 柔和玫瑰粉，融合角色肤色基调使其自然贴脸
    let blush_r = (skin_rgb[0] * 0.18 + 248.0 * 0.82).clamp(0.0, 255.0).round() as u8;
    let blush_g = (skin_rgb[1] * 0.18 + 124.0 * 0.82).clamp(0.0, 255.0).round() as u8;
    let blush_b = (skin_rgb[2] * 0.18 + 148.0 * 0.82).clamp(0.0, 255.0).round() as u8;

    let cheeks = [
        [lm.right_pupil[0] - fw * 0.04, lm.right_eye_box[3] + fh * 0.12],
        [lm.left_pupil[0] + fw * 0.04, lm.left_eye_box[3] + fh * 0.12],
    ];
    let rx = (fw * 0.135).clamp(4.0, 48.0);
    let ry = (fh * 0.068).clamp(2.5, 24.0);

    for &[cx, cy] in &cheeks {
        let x0 = (cx - rx * 1.9).floor().max(0.0) as usize;
        let x1 = (cx + rx * 1.9).ceil().min(w as f32) as usize;
        let y0 = (cy - ry * 1.9).floor().max(0.0) as usize;
        let y1 = (cy + ry * 1.9).ceil().min(h as f32) as usize;
        for y in y0..y1 {
            let yf = y as f32 + 0.5;
            let ny = (yf - cy) / ry;
            let row = y * w;
            for x in x0..x1 {
                let xf = x as f32 + 0.5;
                if point_in_expanded_box(xf, yf, lm.right_eye_box, 1.0)
                    || point_in_expanded_box(xf, yf, lm.left_eye_box, 1.0)
                {
                    continue;
                }
                let f_cov = face_oval[row + x];
                if f_cov <= 0.15 {
                    continue;
                }
                let nx = (xf - cx) / rx;
                let r2 = nx * nx + ny * ny;
                if r2 > 3.6 {
                    continue;
                }
                let g = (-r2 * 1.45).exp() * smoothstep(0.15, 0.65, f_cov);
                let out_a = (g * 142.0).clamp(0.0, 255.0).round() as u8;
                let p = (row + x) * 4;
                if out_a > blush[p + 3] {
                    blush[p] = blush_r;
                    blush[p + 1] = blush_g;
                    blush[p + 2] = blush_b;
                    blush[p + 3] = out_a;
                }
            }
        }
    }

    blush
}

/// 边缘洁净打磨：收紧 `layer_hair_back` 与肩袖/双臂交界及外轮廓处的半透明泛白毛边与光晕。
fn clean_back_hair_halo_and_fringe(
    layer_hair_back: &mut [u8],
    body_mask: &[bool],
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
    hair_lab: [f32; 3],
) {
    if w < 3 || h < 3 || layer_hair_back.len() < w * h * 4 || body_mask.len() < w * h {
        return;
    }
    let y0 = (lm.shoulder_y - 10.0).floor().max(0.0) as usize;
    let hair_is_dark_or_chroma = hair_lab[0] < 78.0 || hair_lab[1].hypot(hair_lab[2]) > 8.0;

    for y in y0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            let p = idx * 4;
            let a = layer_hair_back[p + 3];
            if a == 0 || a >= 180 {
                continue;
            }
            // 在肩袖交界外沿收紧极淡半透明泛白毛边
            if a < 36 && !body_mask[idx] {
                let (sat, val) = rgb_sat_val(
                    layer_hair_back[p],
                    layer_hair_back[p + 1],
                    layer_hair_back[p + 2],
                );
                if hair_is_dark_or_chroma && val > 0.86 && sat < 0.10 {
                    layer_hair_back[p + 3] = 0;
                    continue;
                }
            }
            if a < 20 && !body_mask[idx] {
                layer_hair_back[p + 3] = ((a as f32) * 0.5).round() as u8;
            }
        }
    }

    decontaminate_buffer_fringe(layer_hair_back, w, h);
}

/// 生成口腔、上齿、舌头 3 个标准嘴部图层（优先从对齐后的 `mouth_open_ref` 提取，或按 `mouth_center/width` 绘制）。
fn build_mouth_layers(
    w: usize,
    h: usize,
    lm: &AnimeFaceLandmarks,
    mouth_open_ref: Option<&RgbaImage>,
) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut interior = vec![0u8; w * h * 4];
    let mut teeth = vec![0u8; w * h * 4];
    let mut tongue = vec![0u8; w * h * 4];

    let mcx = lm.mouth_center[0];
    let mcy = lm.mouth_center[1];
    let rx = (lm.mouth_width * 0.52).max(7.0);
    let ry = (rx * 0.56).max(5.0);

    let x0 = (mcx - rx * 1.4).floor().max(0.0) as usize;
    let x1 = (mcx + rx * 1.4).ceil().min(w as f32) as usize;
    let y0 = (mcy - ry * 1.5).floor().max(0.0) as usize;
    let y1 = (mcy + ry * 1.6).ceil().min(h as f32) as usize;

    let ref_raw = mouth_open_ref.map(|img| img.as_raw());

    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        for x in x0..x1 {
            let xf = x as f32 + 0.5;
            let dx = xf - mcx;
            let curve = (dx * dx) / (rx * rx * 1.2).max(1.0) * (ry * 0.25);
            let nx = dx / rx;
            let ny = (yf - (mcy - curve)) / ry;
            let d = nx.hypot(ny);
            let cov = smoothstep(1.04, 0.86, d);
            if cov <= 0.01 {
                continue;
            }
            let p = (y * w + x) * 4;
            let a = (cov * 255.0).clamp(0.0, 255.0).round() as u8;

            // 口腔底色：如有 mouth_open_ref 中深玫瑰腔色则采样，否则用温柔动漫玫瑰暗红渐变
            if let Some(rr) = ref_raw {
                let r = rr[p];
                let g = rr[p + 1];
                let b = rr[p + 2];
                let (sat, val) = rgb_sat_val(r, g, b);
                if rr[p + 3] > 180 && !is_anime_skin(r, g, b) && val < 0.72 && r >= b {
                    interior[p] = r;
                    interior[p + 1] = g;
                    interior[p + 2] = b;
                    interior[p + 3] = a;
                } else {
                    let ty = ((ny + 1.0) * 0.5).clamp(0.0, 1.0);
                    interior[p] = (118.0 + 48.0 * ty) as u8;
                    interior[p + 1] = (42.0 + 28.0 * ty) as u8;
                    interior[p + 2] = (58.0 + 26.0 * ty) as u8;
                    interior[p + 3] = a;
                }
                let _ = sat;
            } else {
                let ty = ((ny + 1.0) * 0.5).clamp(0.0, 1.0);
                interior[p] = (118.0 + 48.0 * ty) as u8;
                interior[p + 1] = (42.0 + 28.0 * ty) as u8;
                interior[p + 2] = (58.0 + 26.0 * ty) as u8;
                interior[p + 3] = a;
            }

            // 上排洁白小齿
            let t_d = (dx / (rx * 0.92)).hypot((yf - (mcy - ry * 0.65)) / (ry * 0.52));
            let t_cov = smoothstep(1.04, 0.85, t_d);
            if t_cov > 0.01 {
                teeth[p] = 252;
                teeth[p + 1] = 250;
                teeth[p + 2] = 252;
                teeth[p + 3] = (t_cov * 255.0).clamp(0.0, 255.0).round() as u8;
            }

            // 柔粉小舌
            let tg_d = (dx / (rx * 0.80)).hypot((yf - (mcy + ry * 0.68)) / (ry * 0.62));
            let tg_cov = smoothstep(1.04, 0.84, tg_d);
            if tg_cov > 0.01 {
                tongue[p] = 242;
                tongue[p + 1] = 148;
                tongue[p + 2] = 160;
                tongue[p + 3] = (tg_cov * 255.0).clamp(0.0, 255.0).round() as u8;
            }
        }
    }

    (interior, teeth, tongue)
}

fn extract_accessory_mask(
    raw: &[u8],
    w: usize,
    h: usize,
    acc_box: [f32; 4],
    hair_lab: [f32; 3],
    out_alpha: &mut [f32],
) {
    let x0 = acc_box[0].floor().max(0.0) as usize;
    let y0 = acc_box[1].floor().max(0.0) as usize;
    let x1 = acc_box[2].ceil().min(w as f32) as usize;
    let y1 = acc_box[3].ceil().min(h as f32) as usize;
    let bw = (acc_box[2] - acc_box[0]).max(4.0);
    let bh = (acc_box[3] - acc_box[1]).max(4.0);
    let bcx = (acc_box[0] + acc_box[2]) * 0.5;
    let bcy = (acc_box[1] + acc_box[3]) * 0.5;

    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        for x in x0..x1 {
            let xf = x as f32 + 0.5;
            let idx = y * w + x;
            let p = idx * 4;
            if raw[p + 3] < 80 {
                continue;
            }
            let r = raw[p];
            let g = raw[p + 1];
            let b = raw[p + 2];
            if is_anime_skin(r, g, b) {
                continue;
            }
            let lab = rgb_to_lab(r, g, b);
            let de = lab_dist(lab, hair_lab);
            let (sat, val) = rgb_sat_val(r, g, b);
            // 在发饰包围盒内，以相对主发色差 + 饱和度/深描边做柔和软掩码提取，确保不把周围浅发带进发饰层
            let color_sig = smoothstep(16.0, 30.0, de);
            let edge_boost = if sat > 0.30 || val < 0.30 { 1.0 } else { 0.65 };
            let box_fade = smoothstep(
                1.08,
                0.88,
                ((xf - bcx).abs() / (bw * 0.52)).max((yf - bcy).abs() / (bh * 0.52)),
            );
            let w_acc = (color_sig * edge_boost * box_fade).clamp(0.0, 1.0);
            if w_acc > out_alpha[idx] {
                out_alpha[idx] = w_acc;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn trim_canvas_to_psd_layer(
    rgba_full: &[u8],
    w: usize,
    h: usize,
    name: &str,
    folder_path: &[&str],
    clipping: bool,
    blend_mode: BlendMode,
    layer_id: u32,
) -> Option<PsdLayer> {
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut solid_cnt = 0usize;

    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            if rgba_full[(row + x) * 4 + 3] > 2 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                solid_cnt += 1;
            }
        }
    }
    if solid_cnt < 4 || min_x > max_x || min_y > max_y {
        return None;
    }

    let pad = 2usize;
    let x0 = min_x.saturating_sub(pad);
    let y0 = min_y.saturating_sub(pad);
    let x1 = (max_x + pad + 1).min(w);
    let y1 = (max_y + pad + 1).min(h);
    let tw = x1 - x0;
    let th = y1 - y0;

    let mut rgba = vec![0u8; tw * th * 4];
    for y in 0..th {
        let src_start = ((y0 + y) * w + x0) * 4;
        let dst_start = y * tw * 4;
        rgba[dst_start..dst_start + tw * 4]
            .copy_from_slice(&rgba_full[src_start..src_start + tw * 4]);
    }

    Some(PsdLayer {
        name: name.to_string(),
        folder_path: folder_path.iter().map(|s| (*s).to_string()).collect(),
        left: x0 as i32,
        top: y0 as i32,
        width: tw as u32,
        height: th as u32,
        opacity: 255,
        visible: true,
        clipping,
        blend_mode,
        raw_blend_key: psd_key_from_blend_mode(blend_mode),
        layer_id: Some(layer_id),
        rgba,
    })
}

// ============================================================================
// 色彩空间与几何辅助函数
// ============================================================================

fn rescale_landmarks(lm: &AnimeFaceLandmarks, nw: u32, nh: u32) -> AnimeFaceLandmarks {
    let sx = nw as f32 / lm.canvas_width.max(1) as f32;
    let sy = nh as f32 / lm.canvas_height.max(1) as f32;
    let sb = |b: [f32; 4]| [b[0] * sx, b[1] * sy, b[2] * sx, b[3] * sy];
    let sp = |p: [f32; 2]| [p[0] * sx, p[1] * sy];
    AnimeFaceLandmarks {
        canvas_width: nw,
        canvas_height: nh,
        fg_bbox: sb(lm.fg_bbox),
        head_bbox: sb(lm.head_bbox),
        face_bbox: sb(lm.face_bbox),
        left_eye_box: sb(lm.left_eye_box),
        right_eye_box: sb(lm.right_eye_box),
        left_pupil: sp(lm.left_pupil),
        right_pupil: sp(lm.right_pupil),
        mouth_center: sp(lm.mouth_center),
        mouth_width: lm.mouth_width * sx,
        neck_box: sb(lm.neck_box),
        shoulder_y: lm.shoulder_y * sy,
        accessory_boxes: lm.accessory_boxes.iter().map(|&b| sb(b)).collect(),
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn point_in_expanded_box(x: f32, y: f32, b: [f32; 4], pad: f32) -> bool {
    x >= b[0] - pad && x <= b[2] + pad && y >= b[1] - pad && y <= b[3] + pad
}

#[inline]
fn rgb_sat_val(r: u8, g: u8, b: u8) -> (f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max_c = rf.max(gf).max(bf);
    let min_c = rf.min(gf).min(bf);
    let sat = if max_c > 1e-5 {
        (max_c - min_c) / max_c
    } else {
        0.0
    };
    (sat, max_c)
}

/// 动漫暖肤色判定（含白皙透亮肌、桃粉腮红与柔暖肤影，排除冷蓝发/紫衣/纯灰白眼白）。
#[inline]
fn is_anime_skin(r: u8, g: u8, b: u8) -> bool {
    if r < 148 || g < 108 || b < 92 {
        return false;
    }
    if r < g || r <= b {
        return false;
    }
    let rb = (r as i32) - (b as i32);
    if rb < 4 {
        return false;
    }
    // 排除纯黄/橙绿：g 不能显著低于 b 太多（防紫色衣服误入），且 r-g 不宜过度离谱
    if (b as i32) - (g as i32) > 10 {
        return false;
    }
    let (sat, val) = rgb_sat_val(r, g, b);
    sat <= 0.48 && val >= 0.56
}

#[inline]
fn luma_at(raw: &[u8], w: usize, x: usize, y: usize) -> f32 {
    let p = (y * w + x) * 4;
    (0.299 * raw[p] as f32 + 0.587 * raw[p + 1] as f32 + 0.114 * raw[p + 2] as f32) / 255.0
}

fn rgb_to_lab(r: u8, g: u8, b: u8) -> [f32; 3] {
    let lin = |u: u8| -> f32 {
        let c = u as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let rl = lin(r);
    let gl = lin(g);
    let bl = lin(b);

    let x = (0.4124564 * rl + 0.3575761 * gl + 0.1804375 * bl) / 0.95047;
    let y = 0.2126729 * rl + 0.7151522 * gl + 0.0721750 * bl;
    let z = (0.0193339 * rl + 0.1191920 * gl + 0.9503041 * bl) / 1.08883;

    let f = |t: f32| -> f32 {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let fx = f(x);
    let fy = f(y);
    let fz = f(z);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

#[inline]
fn lab_dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn median_f32(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    vals[vals.len() / 2]
}

fn median_lab(samples: &[[f32; 3]]) -> [f32; 3] {
    if samples.is_empty() {
        return [50.0, 0.0, 0.0];
    }
    let mut ls: Vec<f32> = samples.iter().map(|s| s[0]).collect();
    let mut as_: Vec<f32> = samples.iter().map(|s| s[1]).collect();
    let mut bs: Vec<f32> = samples.iter().map(|s| s[2]).collect();
    [median_f32(&mut ls), median_f32(&mut as_), median_f32(&mut bs)]
}

fn sample_representative_skin_rgb(
    raw: &[u8],
    w: usize,
    h: usize,
    fb: [f32; 4],
    r_eye: [f32; 4],
    l_eye: [f32; 4],
) -> [f32; 3] {
    let x0 = fb[0].floor().max(0.0) as usize;
    let y0 = (fb[1] + (fb[3] - fb[1]) * 0.45).floor().max(0.0) as usize;
    let x1 = fb[2].ceil().min(w as f32) as usize;
    let y1 = fb[3].ceil().min(h as f32) as usize;

    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            if point_in_expanded_box(x as f32, y as f32, r_eye, 2.0)
                || point_in_expanded_box(x as f32, y as f32, l_eye, 2.0)
            {
                continue;
            }
            let p = (y * w + x) * 4;
            if raw[p + 3] > 200 && is_anime_skin(raw[p], raw[p + 1], raw[p + 2]) {
                rs.push(raw[p] as f32);
                gs.push(raw[p + 1] as f32);
                bs.push(raw[p + 2] as f32);
            }
        }
    }
    if rs.is_empty() {
        [252.0, 232.0, 224.0]
    } else {
        [median_f32(&mut rs), median_f32(&mut gs), median_f32(&mut bs)]
    }
}

fn sample_representative_hair_rgb(
    raw: &[u8],
    w: usize,
    h: usize,
    fg_bbox: [f32; 4],
    fb: [f32; 4],
) -> [f32; 3] {
    let y0 = fg_bbox[1].max(0.0) as usize;
    let y1 = (fb[1] + (fb[3] - fb[1]) * 0.35).min(h as f32).max(y0 as f32 + 1.0) as usize;
    let x0 = (fb[0] - (fb[2] - fb[0]) * 0.4).max(0.0) as usize;
    let x1 = (fb[2] + (fb[2] - fb[0]) * 0.4).min(w as f32) as usize;
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            let p = (y * w + x) * 4;
            if raw[p + 3] > 200 && !is_anime_skin(raw[p], raw[p + 1], raw[p + 2]) {
                rs.push(raw[p] as f32);
                gs.push(raw[p + 1] as f32);
                bs.push(raw[p + 2] as f32);
            }
        }
    }
    if rs.is_empty() {
        [170.0, 195.0, 235.0]
    } else {
        [median_f32(&mut rs), median_f32(&mut gs), median_f32(&mut bs)]
    }
}

fn sample_rgba_bilinear(raw: &[u8], w: usize, h: usize, sx: f32, sy: f32) -> [u8; 4] {
    if w == 0 || h == 0 || sx < -0.5 || sy < -0.5 || sx > (w as f32 - 0.5) || sy > (h as f32 - 0.5) {
        return [0, 0, 0, 0];
    }
    let fx = safe_clamp(sx, 0.0, (w - 1) as f32);
    let fy = safe_clamp(sy, 0.0, (h - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let idx = |x: usize, y: usize| (y * w + x) * 4;
    let i00 = idx(x0, y0);
    let i10 = idx(x1, y0);
    let i01 = idx(x0, y1);
    let i11 = idx(x1, y1);

    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;

    // Premultiplied 双线性采样防边缘色溢
    let mut pm = [0.0f32; 4];
    for &(ii, wt) in &[(i00, w00), (i10, w10), (i01, w01), (i11, w11)] {
        let a = raw[ii + 3] as f32 / 255.0;
        pm[0] += raw[ii] as f32 * a * wt;
        pm[1] += raw[ii + 1] as f32 * a * wt;
        pm[2] += raw[ii + 2] as f32 * a * wt;
        pm[3] += a * wt;
    }
    let a = pm[3].clamp(0.0, 1.0);
    if a <= 1e-4 {
        return [0, 0, 0, 0];
    }
    [
        (pm[0] / a).clamp(0.0, 255.0).round() as u8,
        (pm[1] / a).clamp(0.0, 255.0).round() as u8,
        (pm[2] / a).clamp(0.0, 255.0).round() as u8,
        (a * 255.0).clamp(0.0, 255.0).round() as u8,
    ]
}

/// 便捷工具：应用指定刚性偏移生成测试/仿真辅助图（也可供预览对比）。
pub fn apply_rigid_transform_for_test(img: &RgbaImage, dx: f32, dy: f32, scale: f32) -> RgbaImage {
    // 若想把原图点 (x, y) 移动到新图中的 ((x-cx)*scale + cx + dx, (y-cy)*scale + cy + dy)，
    // 则新图 (u, v) 应采样原图 ((u - cx - dx) / scale + cx, (v - cy - dy) / scale + cy)
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 {
        return RgbaImage::new(w as u32, h as u32);
    }
    let raw = img.as_raw();
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let inv_s = 1.0 / scale.max(1e-4);
    let mut out = RgbaImage::from_pixel(w as u32, h as u32, Rgba([0, 0, 0, 0]));
    let out_raw = out.as_mut();
    for y in 0..h {
        let sy = (y as f32 - cy - dy) * inv_s + cy;
        for x in 0..w {
            let sx = (x as f32 - cx - dx) * inv_s + cx;
            let px = sample_rgba_bilinear(raw, w, h, sx, sy);
            let oi = (y * w + x) * 4;
            out_raw[oi] = px[0];
            out_raw[oi + 1] = px[1];
            out_raw[oi + 2] = px[2];
            out_raw[oi + 3] = px[3];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn industrial_v3_mode_serde_and_five_plate_prompts_match_contract() {
        let mode_json = serde_json::to_string(&DecomposeMode::IndustrialV3).unwrap();
        assert_eq!(mode_json, "\"industrial_v3\"");
        let parsed: DecomposeMode = serde_json::from_str("\"industrial_v3\"").unwrap();
        assert_eq!(parsed, DecomposeMode::IndustrialV3);

        let prompts = build_industrial_v3_plate_prompts();
        assert_eq!(prompts.len(), 5);
        let pairs: Vec<(&str, &str)> = prompts
            .iter()
            .map(|p| (p.slot.as_str(), p.filename.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("hair_back_complete", "01_hair_back.png"),
                ("head_clean_base", "02_head_clean_base.png"),
                ("torso_armless_clean", "03_torso_armless_clean.png"),
                ("sclera_openmouth", "04_sclera_openmouth.png"),
                ("front_side_hair", "05_front_side_hair.png"),
            ]
        );
        for spec in &prompts {
            assert!(
                spec.prompt.contains("#FFFFFF"),
                "slot {} prompt must lock pure white background",
                spec.slot
            );
        }
    }

    #[test]
    fn prepare_industrial_master_png_supports_2048_and_flattens_alpha_to_white() {
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0]));
        for y in 20..44 {
            for x in 20..44 {
                img.put_pixel(x, y, Rgba([40, 80, 160, 255]));
            }
        }
        let raw = encode_rgba_png(&img).unwrap();
        let (out_png, w, h, had_tr) = prepare_industrial_master_png(&raw, 2048).unwrap();
        assert_eq!((w, h), (64, 64));
        assert!(had_tr);
        let decoded = decode_safe_rgba(&out_png).unwrap();
        assert_eq!(*decoded.get_pixel(0, 0), Rgba([255, 255, 255, 255]));
        assert_eq!(*decoded.get_pixel(32, 32), Rgba([40, 80, 160, 255]));
    }
}
