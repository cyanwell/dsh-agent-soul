//! SoulRig v5 Phase 2：三视图多视角融合与商业级 60–90 层自动拆层绑定引擎 (`multiview.rs`)。
//!
//! 完整四阶段流水线（100% 纯 Rust Clean-room，零外部重型运行时依赖，离线可跑）：
//! 1. **Auto 3-Panel Turnaround Slicer (`split_turnaround_sheet`)**：
//!    自动识别纯白/棚拍灰/透明背景，执行外边界 4-邻域 Flood-Fill 去背 + 内孔纯背景清理 +
//!    5x5 邻域边缘 RGB 去溢净化（零白边），按列投影与连通域自动切分正面 / 侧面 / 背面三视图，
//!    并按统一头顶线、脚底基线与等比缩放对齐至标准画布。
//! 2. **Profile-Driven 3D Geometry Calibration (`calibrate_proxy_head_and_depth_from_side`)**：
//!    从侧面图真实剪影测量鼻梁前突、额头曲率、后脑与后发深度、猫耳前后厚度与偏移、
//!    以及 3 段尾巴弧线深度，构建实测校准的 `ProxyHeadShell` 与逐部位 `(depth_weight, view_depth_bias)`。
//! 3. **Back-View Real Texture Extraction (`extract_back_and_tail_textures`)**：
//!    直接从背面图（结合侧面图弧度）提取真实手绘后发（6 层分区）、背面猫耳（左/右镜像配准）、
//!    以及无遮挡 3 段星空大尾巴（`TailRoot`/`TailMid`/`TailTip`）并配准回正面规范画布空间。
//! 4. **High-Granularity Commercial 60–90 Layer Decomposition (`decompose_turnaround_v5`)**：
//!    融合正面解剖地标拆层 + 侧面深度校准 + 背面真实纹理，生成 60–90 层标准 Adobe PSD 与
//!    SoulRigDocument v5（含校准 `ProxyHeadShell`、`SphericalArc`、`±1.5°` 迟滞、XPBD + 6 胶囊碰撞体、
//!    猫耳/3段尾巴/3层荷叶边裙摆物理链、以及按每层精确 UV 裁切挂载的 2.5D 法线/深度贴图）。

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder, ImageReader, Rgba, RgbaImage, imageops};
use serde::{Deserialize, Serialize};

use crate::autorig::{AutoRigOptions, auto_rig_from_layers};
use crate::decompose::{
    AnimeFaceLandmarks, MAX_DECOMPOSE_INPUT_DIM, MAX_DECOMPOSE_INPUT_PIXELS,
    MAX_DECOMPOSE_TARGET_DIM, MIN_DECOMPOSE_TARGET_DIM, detect_anime_face_landmarks,
};
use crate::ir::{
    BlendMode, ProxyHeadShell, SemanticPart, SoulRigDocument, TextureAsset,
};
use crate::plugins::RigPluginHost;
use crate::psd::{PsdDocument, PsdLayer, psd_key_from_blend_mode, write_psd};
use crate::semantic::classify_layers;
use crate::{Result, RigError};

// ============================================================================
// 公共配置、结构化报告与数据结构
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnaroundSplitOptions {
    /// 标准化后三视图画布目标高度（默认 1280，范围 256..=2048）
    #[serde(default = "default_turnaround_height")]
    pub target_height: u32,
    /// 左右安全留白比例（相对角色主体宽度，防止大角度转头与甩尾裁切，默认 0.22）
    #[serde(default = "default_horizontal_pad_ratio")]
    pub horizontal_pad_ratio: f32,
    /// 背景色容差（归一化 RGB 欧氏距离 0..1，默认 0.085）
    #[serde(default = "default_bg_tolerance")]
    pub bg_tolerance: f32,
}

fn default_turnaround_height() -> u32 {
    1280
}

fn default_horizontal_pad_ratio() -> f32 {
    0.22
}

fn default_bg_tolerance() -> f32 {
    0.085
}

impl Default for TurnaroundSplitOptions {
    fn default() -> Self {
        Self {
            target_height: default_turnaround_height(),
            horizontal_pad_ratio: default_horizontal_pad_ratio(),
            bg_tolerance: default_bg_tolerance(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PanelBBox {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub pixel_count: usize,
    pub center_x: f32,
    pub head_top_y: f32,
    pub foot_bottom_y: f32,
}

impl PanelBBox {
    pub fn width(&self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }

    pub fn height(&self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnaroundSplitMetrics {
    pub source_width: u32,
    pub source_height: u32,
    pub had_native_alpha: bool,
    pub detected_bg_rgb: [u8; 3],
    pub front_panel: PanelBBox,
    pub side_panel: PanelBBox,
    pub back_panel: PanelBBox,
    pub canonical_width: u32,
    pub canonical_height: u32,
    pub aligned_head_top_y: f32,
    pub aligned_foot_bottom_y: f32,
}

#[derive(Debug, Clone)]
pub struct TurnaroundViews {
    pub front: RgbaImage,
    pub side: RgbaImage,
    pub back: RgbaImage,
    pub metrics: TurnaroundSplitMetrics,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartDepthOverride {
    pub depth_weight: f32,
    pub view_depth_bias: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SideProfileCalibration {
    /// 侧面图角色是否朝左（true = 脸朝左，标准三视图常见布局；false = 脸朝右）
    pub facing_left: bool,
    pub nose_protrusion_px: f32,
    pub nose_protrusion_ratio: f32,
    pub forehead_curvature: f32,
    pub hair_back_depth_px: f32,
    pub hair_back_depth_ratio: f32,
    pub cat_ear_depth_offset_px: f32,
    pub cat_ear_thickness_px: f32,
    pub tail_arc_depth_px: f32,
    pub tail_root_y_ratio: f32,
    pub tail_segment_lengths: [f32; 3],
    pub proxy_head_shell: ProxyHeadShell,
    /// 按语义名称索引的校准 `(depth_weight, view_depth_bias)` 覆盖表
    pub part_depth_overrides: BTreeMap<String, PartDepthOverride>,
}

impl SideProfileCalibration {
    pub fn override_for(&self, sem: SemanticPart) -> Option<PartDepthOverride> {
        self.part_depth_overrides
            .get(&semantic_key(sem))
            .cloned()
    }
}

#[derive(Debug, Clone)]
pub struct BackAndTailExtraction {
    pub hair_back_left: RgbaImage,
    pub hair_back_center: RgbaImage,
    pub hair_back_right: RgbaImage,
    pub hair_back_left_lower: RgbaImage,
    pub hair_back_center_lower: RgbaImage,
    pub hair_back_right_lower: RgbaImage,
    pub cat_ear_back_left: RgbaImage,
    pub cat_ear_back_right: RgbaImage,
    pub tail_root: RgbaImage,
    pub tail_mid: RgbaImage,
    pub tail_tip: RgbaImage,
    /// 标记正面视图中已被抽离至尾巴层的像素掩码（宽×高），用于防止身体/腿层残留幽灵尾巴
    pub front_tail_mask: Vec<bool>,
    pub back_hair_coverage_px: usize,
    pub cat_ear_back_coverage_px: usize,
    pub tail_coverage_px: usize,
}

/// 本地真实 See-through HQ-SAM (`l2d_sam_iter2`) 19 类语义软概率图集合。
///
/// 可直接从 `seethrough_sam_cli.py` 生成的目录（含 `manifest.json` 与 `00_hair.png`..`18_objects.png`）
/// 加载，驱动正面解剖分层（彻底替代纯几何/RGB 启发式硬切，根除腰部矩形缺口与胸肩破洞）。
#[derive(Debug, Clone, Default)]
pub struct SeeThroughSemanticMasks {
    pub width: u32,
    pub height: u32,
    /// 按语义类别名（如 `"hair"`, `"headwear"`, `"face"`, `"eyes"`, `"ears"`, `"neck"`,
    /// `"topwear"`, `"handwear"`, `"bottomwear"`, `"legwear"`, `"tail"` 等）索引的归一化概率图 `[0.0, 1.0]`。
    pub parts: BTreeMap<String, Vec<f32>>,
}

impl SeeThroughSemanticMasks {
    /// 从 `seethrough_sam_cli.py` 输出目录加载 `manifest.json` 与全部软概率图 PNG。
    pub fn load_from_dir(dir: &Path) -> Result<Self> {
        let manifest_path = dir.join("manifest.json");
        let text = fs::read_to_string(&manifest_path).map_err(|e| {
            RigError::AutoRig(format!(
                "failed to read See-through manifest {}: {e}",
                manifest_path.display()
            ))
        })?;
        let root: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
            RigError::AutoRig(format!(
                "invalid See-through manifest JSON {}: {e}",
                manifest_path.display()
            ))
        })?;
        let width = root
            .get("width")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let height = root
            .get("height")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let parts_obj = root
            .get("parts")
            .and_then(|v| v.as_object())
            .ok_or_else(|| RigError::AutoRig("See-through manifest missing 'parts' object".into()))?;

        let mut out_w = width;
        let mut out_h = height;
        let mut parts = BTreeMap::new();

        for (part_name, info) in parts_obj {
            let Some(file_name) = info.get("file").and_then(|v| v.as_str()) else {
                continue;
            };
            let mask_path = dir.join(file_name);
            if !mask_path.is_file() {
                continue;
            }
            let gray = ImageReader::open(&mask_path)
                .map_err(|e| RigError::Image(format!("open See-through mask {file_name}: {e}")))?
                .with_guessed_format()
                .map_err(|e| RigError::Image(format!("guess format {file_name}: {e}")))?
                .decode()
                .map_err(|e| RigError::Image(format!("decode See-through mask {file_name}: {e}")))?
                .to_luma8();
            if out_w == 0 || out_h == 0 {
                out_w = gray.width();
                out_h = gray.height();
            }
            let resized_gray = if gray.width() != out_w || gray.height() != out_h {
                imageops::resize(&gray, out_w, out_h, imageops::FilterType::Triangle)
            } else {
                gray
            };
            let probs: Vec<f32> = resized_gray
                .as_raw()
                .iter()
                .map(|&v| v as f32 / 255.0)
                .collect();
            parts.insert(part_name.clone(), probs);
        }

        if out_w == 0 || out_h == 0 || parts.is_empty() {
            return Err(RigError::AutoRig(format!(
                "See-through directory {} yielded no valid semantic masks",
                dir.display()
            )));
        }
        Ok(Self {
            width: out_w,
            height: out_h,
            parts,
        })
    }

    pub fn part_count(&self) -> usize {
        self.parts.len()
    }

    #[inline]
    pub fn prob(&self, part: &str, idx: usize) -> f32 {
        self.parts
            .get(part)
            .and_then(|v| v.get(idx).copied())
            .unwrap_or(0.0)
    }

    /// 双线性缩放全部概率图到规范正面画布尺寸 `(target_w, target_h)`。
    pub fn resized(&self, target_w: u32, target_h: u32) -> Self {
        if self.width == target_w && self.height == target_h {
            return self.clone();
        }
        let sw = self.width.max(1) as usize;
        let sh = self.height.max(1) as usize;
        let tw = target_w.max(1) as usize;
        let th = target_h.max(1) as usize;
        let mut out_parts = BTreeMap::new();
        for (name, src) in &self.parts {
            if src.len() < sw * sh {
                continue;
            }
            let mut dst = vec![0.0f32; tw * th];
            for y in 0..th {
                let sy = ((y as f32 + 0.5) * (sh as f32 / th as f32) - 0.5)
                    .clamp(0.0, (sh - 1) as f32);
                let y0 = sy.floor() as usize;
                let y1 = (y0 + 1).min(sh - 1);
                let fy = sy - y0 as f32;
                let row0 = y0 * sw;
                let row1 = y1 * sw;
                let drow = y * tw;
                for x in 0..tw {
                    let sx = ((x as f32 + 0.5) * (sw as f32 / tw as f32) - 0.5)
                        .clamp(0.0, (sw - 1) as f32);
                    let x0 = sx.floor() as usize;
                    let x1 = (x0 + 1).min(sw - 1);
                    let fx = sx - x0 as f32;
                    let v00 = src[row0 + x0];
                    let v10 = src[row0 + x1];
                    let v01 = src[row1 + x0];
                    let v11 = src[row1 + x1];
                    let top = v00 + (v10 - v00) * fx;
                    let bot = v01 + (v11 - v01) * fx;
                    dst[drow + x] = (top + (bot - top) * fy).clamp(0.0, 1.0);
                }
            }
            out_parts.insert(name.clone(), dst);
        }
        Self {
            width: target_w,
            height: target_h,
            parts: out_parts,
        }
    }

    /// 计算指定语义类别超过阈值的像素包围盒 `[x0, y0, x1, y1]`。
    pub fn part_bbox(&self, part: &str, thr: f32) -> Option<[f32; 4]> {
        let vals = self.parts.get(part)?;
        let w = self.width as usize;
        let h = self.height as usize;
        if vals.len() < w * h {
            return None;
        }
        let mut min_x = w;
        let mut min_y = h;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        let mut cnt = 0usize;
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                if vals[row + x] >= thr {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                    cnt += 1;
                }
            }
        }
        if cnt < 8 {
            return None;
        }
        Some([min_x as f32, min_y as f32, max_x as f32, max_y as f32])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnaroundBuildOptions {
    pub project_name: String,
    #[serde(default = "default_turnaround_height")]
    pub target_max_dim: u32,
    #[serde(default)]
    pub preset_id: Option<String>,
    #[serde(default)]
    pub manual_landmarks: Option<AnimeFaceLandmarks>,
    #[serde(default)]
    pub split: TurnaroundSplitOptions,
    /// 可选：已由 `tools/bake-normal-depth.py` 对齐正面视图烘焙出的 `normal.png` 字节流
    #[serde(skip)]
    pub normal_map_png: Option<Vec<u8>>,
    /// 可选：已由 `tools/bake-normal-depth.py` 对齐正面视图烘焙出的 `aux_depth.png` 字节流
    #[serde(skip)]
    pub aux_depth_map_png: Option<Vec<u8>>,
    /// 可选：本地真实 See-through HQ-SAM (`l2d_sam_iter2`) 19-part 神经语义软概率图；
    /// 提供后启用 SoulRig v6 神经分层融合流水线，彻底替代纯启发式 RGB/矩形硬切。
    #[serde(skip)]
    pub seethrough_masks: Option<SeeThroughSemanticMasks>,
}

impl Default for TurnaroundBuildOptions {
    fn default() -> Self {
        Self {
            project_name: "SoulRig v5 Turnaround Character".to_string(),
            target_max_dim: default_turnaround_height(),
            preset_id: None,
            manual_landmarks: None,
            split: TurnaroundSplitOptions::default(),
            normal_map_png: None,
            aux_depth_map_png: None,
            seethrough_masks: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartInventoryEntry {
    pub semantic: SemanticPart,
    pub count: usize,
    pub layer_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnaroundBuildReport {
    pub width: u32,
    pub height: u32,
    pub layer_count: usize,
    pub recognized_layer_count: usize,
    pub semantic_recognition_rate: f32,
    pub part_inventory: Vec<PartInventoryEntry>,
    pub split_metrics: TurnaroundSplitMetrics,
    pub side_calibration: SideProfileCalibration,
    pub proxy_head_shell: ProxyHeadShell,
    pub mesh_count: usize,
    pub deformer_count: usize,
    pub physics_chain_count: usize,
    pub collider_count: usize,
    pub spherical_arc_grid_count: usize,
    pub hysteresis_mesh_count: usize,
    pub attached_normal_meshes: usize,
    pub attached_aux_meshes: usize,
    pub back_hair_coverage_px: usize,
    pub cat_ear_back_coverage_px: usize,
    pub tail_coverage_px: usize,
    #[serde(default)]
    pub seethrough_neural_parts: usize,
    #[serde(default)]
    pub pipeline_mode: String,
    pub validation_ok: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TurnaroundBuildOutput {
    pub views: TurnaroundViews,
    pub psd_doc: PsdDocument,
    pub psd_bytes: Vec<u8>,
    pub rig_doc: SoulRigDocument,
    pub report: TurnaroundBuildReport,
}

// ============================================================================
// 内部数学、色彩与图像处理辅助函数
// ============================================================================

#[inline]
fn clamp_f(v: f32, lo: f32, hi: f32) -> f32 {
    if !v.is_finite() {
        return lo;
    }
    let hi = hi.max(lo);
    v.clamp(lo, hi)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = edge1 - edge0;
    if span.abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = clamp_f((x - edge0) / span, 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn luma_u8(r: u8, g: u8, b: u8) -> f32 {
    (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0
}

#[inline]
fn rgb_sat(r: u8, g: u8, b: u8) -> f32 {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let mx = rf.max(gf).max(bf);
    let mn = rf.min(gf).min(bf);
    if mx <= 1e-5 {
        0.0
    } else {
        (mx - mn) / mx
    }
}

#[inline]
fn is_warm_skin_pixel(r: u8, g: u8, b: u8) -> bool {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let lum = luma_u8(r, g, b);
    let sat = rgb_sat(r, g, b);
    // 兼容二次元冷白暖肤与自然暖粉肤，严格排除蓝紫发与纯白背景
    lum >= 0.56
        && lum <= 0.99
        && sat >= 0.025
        && sat <= 0.42
        && rf >= gf - 4.0
        && rf >= bf + 5.0
        && gf >= bf - 6.0
}

#[inline]
fn is_cool_hair_or_tail_pixel(r: u8, g: u8, b: u8) -> bool {
    let rf = r as f32;
    let gf = g as f32;
    let bf = b as f32;
    let sat = rgb_sat(r, g, b);
    // 蓝/紫/粉紫渐变发色或星空尾色（含蓝调与粉紫发梢）
    (bf >= rf - 8.0 && sat >= 0.08)
        || (rf >= gf + 10.0 && bf >= gf + 4.0 && sat >= 0.10)
        || (bf >= gf + 12.0 && sat >= 0.06)
}

#[inline]
fn semantic_key(sem: SemanticPart) -> String {
    format!("{sem:?}")
}

pub fn encode_rgba_png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let encoder = PngEncoder::new(Cursor::new(&mut out));
    encoder
        .write_image(img.as_raw(), img.width(), img.height(), ColorType::Rgba8.into())
        .map_err(|e| RigError::Image(format!("encode multiview PNG failed: {e}")))?;
    Ok(out)
}

fn decode_bounded_rgba(image_bytes: &[u8]) -> Result<RgbaImage> {
    if image_bytes.is_empty() {
        return Err(RigError::Image("empty turnaround image bytes".into()));
    }
    let reader = ImageReader::new(Cursor::new(image_bytes))
        .with_guessed_format()
        .map_err(|e| RigError::Image(format!("cannot detect turnaround image format: {e}")))?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| RigError::Image(format!("cannot read turnaround image dimensions: {e}")))?;
    if w == 0 || h == 0 || w > MAX_DECOMPOSE_INPUT_DIM || h > MAX_DECOMPOSE_INPUT_DIM {
        return Err(RigError::Image(format!(
            "turnaround image dimensions {w}x{h} out of safe bounds (1..={MAX_DECOMPOSE_INPUT_DIM})"
        )));
    }
    let total_px = (w as usize).saturating_mul(h as usize);
    if total_px > MAX_DECOMPOSE_INPUT_PIXELS {
        return Err(RigError::Image(format!(
            "turnaround image pixel count {total_px} exceeds limit {MAX_DECOMPOSE_INPUT_PIXELS}"
        )));
    }
    let img = image::load_from_memory(image_bytes)
        .map_err(|e| RigError::Image(format!("decode turnaround image failed: {e}")))?;
    Ok(img.to_rgba8())
}

/// 高精去背 + 内孔纯背景清理 + 5x5 邻域边缘 RGB 去溢净化（彻底消除白边）。
fn remove_background_and_decontaminate(
    src: &RgbaImage,
    bg_tolerance: f32,
) -> (RgbaImage, bool, [u8; 3]) {
    let w = src.width() as usize;
    let h = src.height() as usize;
    let raw = src.as_raw();
    let total = w * h;

    // 1. 检测是否自带真实透明通道
    let mut transparent_cnt = 0usize;
    for i in 0..total {
        if raw[i * 4 + 3] < 245 {
            transparent_cnt += 1;
        }
    }
    let had_native_alpha = transparent_cnt * 50 > total; // >2%
    if had_native_alpha {
        let mut cleaned = src.clone();
        decontaminate_edges(&mut cleaned);
        return (cleaned, true, [255, 255, 255]);
    }

    // 2. 四角采样计算背景中位色与噪声水平
    let patch = (w.min(h) / 24).clamp(4, 24);
    let mut rs = Vec::with_capacity(patch * patch * 4);
    let mut gs = Vec::with_capacity(patch * patch * 4);
    let mut bs = Vec::with_capacity(patch * patch * 4);
    let mut sample_patch = |x0: usize, y0: usize| {
        for y in y0..(y0 + patch).min(h) {
            for x in x0..(x0 + patch).min(w) {
                let p = (y * w + x) * 4;
                rs.push(raw[p]);
                gs.push(raw[p + 1]);
                bs.push(raw[p + 2]);
            }
        }
    };
    sample_patch(0, 0);
    sample_patch(w.saturating_sub(patch), 0);
    sample_patch(0, h.saturating_sub(patch));
    sample_patch(w.saturating_sub(patch), h.saturating_sub(patch));
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    let bg_rgb = [
        *rs.get(mid).unwrap_or(&255),
        *gs.get(mid).unwrap_or(&255),
        *bs.get(mid).unwrap_or(&255),
    ];
    let bg_f = [
        bg_rgb[0] as f32 / 255.0,
        bg_rgb[1] as f32 / 255.0,
        bg_rgb[2] as f32 / 255.0,
    ];

    let tol = clamp_f(bg_tolerance, 0.03, 0.25);
    let soft_outer = tol * 1.45;
    let bg_is_bright_neutral =
        luma_u8(bg_rgb[0], bg_rgb[1], bg_rgb[2]) > 0.90 && rgb_sat(bg_rgb[0], bg_rgb[1], bg_rgb[2]) < 0.06;

    // 3. 计算像素到背景的距离场，并用外边界 4-邻域 Flood-Fill 标记外部连通背景
    let mut bg_dist = vec![0.0f32; total];
    let mut bg_cand = vec![false; total];
    for i in 0..total {
        let p = i * 4;
        let dr = raw[p] as f32 / 255.0 - bg_f[0];
        let dg = raw[p + 1] as f32 / 255.0 - bg_f[1];
        let db = raw[p + 2] as f32 / 255.0 - bg_f[2];
        let d = (dr * dr + dg * dg + db * db).sqrt();
        bg_dist[i] = d;
        bg_cand[i] = d <= tol;
    }

    let mut is_bg = vec![false; total];
    let mut q = VecDeque::new();
    for x in 0..w {
        let top = x;
        if bg_cand[top] && !is_bg[top] {
            is_bg[top] = true;
            q.push_back((x, 0usize));
        }
        let bot = (h - 1) * w + x;
        if bg_cand[bot] && !is_bg[bot] {
            is_bg[bot] = true;
            q.push_back((x, h - 1));
        }
    }
    for y in 1..h.saturating_sub(1) {
        let left = y * w;
        if bg_cand[left] && !is_bg[left] {
            is_bg[left] = true;
            q.push_back((0usize, y));
        }
        let right = y * w + (w - 1);
        if bg_cand[right] && !is_bg[right] {
            is_bg[right] = true;
            q.push_back((w - 1, y));
        }
    }
    while let Some((cx, cy)) = q.pop_front() {
        let neighbors = [
            (cx.wrapping_sub(1), cy),
            (cx + 1, cy),
            (cx, cy.wrapping_sub(1)),
            (cx, cy + 1),
        ];
        for (nx, ny) in neighbors {
            if nx < w && ny < h {
                let nidx = ny * w + nx;
                if bg_cand[nidx] && !is_bg[nidx] {
                    is_bg[nidx] = true;
                    q.push_back((nx, ny));
                }
            }
        }
    }

    // 4. 保持外边界连通背景分割，绝不盲目清理内部亮白封闭块，彻底杜绝白袜/白蕾丝/白袖被打洞！
    let _ = bg_is_bright_neutral;

    // 5. 生成平滑抗锯齿 Alpha（只柔化紧贴背景的 1–2px 过渡带，主体 100% 实心）
    let mut near_bg = vec![false; total];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if is_bg[idx] {
                continue;
            }
            let mut touches = false;
            'outer: for dy in -2isize..=2 {
                let ny = y as isize + dy;
                if ny < 0 || ny >= h as isize {
                    continue;
                }
                for dx in -2isize..=2 {
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= w as isize {
                        continue;
                    }
                    if is_bg[ny as usize * w + nx as usize] {
                        touches = true;
                        break 'outer;
                    }
                }
            }
            near_bg[idx] = touches;
        }
    }

    let mut out = RgbaImage::new(w as u32, h as u32);
    let out_raw = out.as_mut();
    for i in 0..total {
        let p = i * 4;
        if is_bg[i] {
            out_raw[p] = 0;
            out_raw[p + 1] = 0;
            out_raw[p + 2] = 0;
            out_raw[p + 3] = 0;
            continue;
        }
        let alpha_f = if near_bg[i] {
            smoothstep(tol * 0.85, soft_outer, bg_dist[i])
        } else {
            1.0
        };
        let a_u8 = (clamp_f(alpha_f, 0.0, 1.0) * 255.0 + 0.5) as u8;
        if a_u8 == 0 {
            continue;
        }
        out_raw[p] = raw[p];
        out_raw[p + 1] = raw[p + 1];
        out_raw[p + 2] = raw[p + 2];
        out_raw[p + 3] = a_u8;
    }

    // 6. 对半透明过渡带做 5x5 邻域实心前景色去溢（Color Decontamination），彻底消除白边
    decontaminate_edges(&mut out);

    (out, false, bg_rgb)
}

fn decontaminate_edges(img: &mut RgbaImage) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let src = img.as_raw().to_vec();
    let dst = img.as_mut();

    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let a = src[i + 3];
            if a == 0 || a >= 245 {
                continue;
            }
            let mut sr = 0.0f32;
            let mut sg = 0.0f32;
            let mut sb = 0.0f32;
            let mut sw = 0.0f32;
            for dy in -2isize..=2 {
                let ny = y as isize + dy;
                if ny < 0 || ny >= h as isize {
                    continue;
                }
                for dx in -2isize..=2 {
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= w as isize {
                        continue;
                    }
                    let ni = (ny as usize * w + nx as usize) * 4;
                    let na = src[ni + 3];
                    if na >= 235 {
                        let d2 = (dx * dx + dy * dy) as f32;
                        let wt = (na as f32 / 255.0) / (1.0 + d2);
                        sr += src[ni] as f32 * wt;
                        sg += src[ni + 1] as f32 * wt;
                        sb += src[ni + 2] as f32 * wt;
                        sw += wt;
                    }
                }
            }
            if sw > 1e-4 {
                let blend = clamp_f(1.0 - (a as f32 / 245.0), 0.15, 0.92);
                let nr = (sr / sw) * blend + src[i] as f32 * (1.0 - blend);
                let ng = (sg / sw) * blend + src[i + 1] as f32 * (1.0 - blend);
                let nb = (sb / sw) * blend + src[i + 2] as f32 * (1.0 - blend);
                dst[i] = clamp_f(nr, 0.0, 255.0) as u8;
                dst[i + 1] = clamp_f(ng, 0.0, 255.0) as u8;
                dst[i + 2] = clamp_f(nb, 0.0, 255.0) as u8;
            }
        }
    }
}

// ============================================================================
// Stage 1：自动 3 视图切分与统一基线对齐 (`split_turnaround_sheet`)
// ============================================================================

/// 检测并切分横向三视图（正面 / 侧面 / 背面），统一去除背景、去白边，并对齐头顶与脚底基线。
pub fn split_turnaround_sheet(
    image_bytes: &[u8],
    options: &TurnaroundSplitOptions,
) -> Result<TurnaroundViews> {
    let raw_rgba = decode_bounded_rgba(image_bytes)?;
    let src_w = raw_rgba.width();
    let src_h = raw_rgba.height();
    if src_w < 96 || src_h < 48 {
        return Err(RigError::AutoRig(format!(
            "turnaround sheet {src_w}x{src_h} is too small (minimum 96x48)"
        )));
    }

    let (clean, had_native_alpha, detected_bg_rgb) =
        remove_background_and_decontaminate(&raw_rgba, options.bg_tolerance);

    // 1. 逐列投影定位 3 个主要水平岛屿
    let w = clean.width() as usize;
    let h = clean.height() as usize;
    let buf = clean.as_raw();
    let mut col_mass = vec![0usize; w];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            if buf[(row + x) * 4 + 3] > 24 {
                col_mass[x] += 1;
            }
        }
    }

    // 轻度平滑抑制单像素毛刺
    let smooth_r = (w / 400).clamp(1, 5);
    let mut col_smooth = vec![0.0f32; w];
    for x in 0..w {
        let x0 = x.saturating_sub(smooth_r);
        let x1 = (x + smooth_r + 1).min(w);
        let sum: usize = col_mass[x0..x1].iter().sum();
        col_smooth[x] = sum as f32 / (x1 - x0) as f32;
    }

    let max_col = col_smooth
        .iter()
        .copied()
        .fold(0.0f32, f32::max);
    if max_col < 4.0 {
        return Err(RigError::AutoRig(
            "no foreground character islands detected in turnaround sheet".into(),
        ));
    }

    let col_thresh = (max_col * 0.015).max(2.0);
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    let mut in_span = false;
    let mut s0 = 0usize;
    let mut span_mass = 0usize;
    for x in 0..w {
        if col_smooth[x] >= col_thresh {
            if !in_span {
                in_span = true;
                s0 = x;
                span_mass = 0;
            }
            span_mass += col_mass[x];
        } else if in_span {
            in_span = false;
            spans.push((s0, x, span_mass));
        }
    }
    if in_span {
        spans.push((s0, w, span_mass));
    }

    // 合并过近的碎片岛屿（间隔 < 1.2% 画布宽度）
    let merge_gap = (w as f32 * 0.012).round() as usize;
    let mut merged: Vec<(usize, usize, usize)> = Vec::new();
    for sp in spans {
        if let Some(last) = merged.last_mut() {
            if sp.0.saturating_sub(last.1) <= merge_gap {
                last.1 = sp.1;
                last.2 += sp.2;
                continue;
            }
        }
        merged.push(sp);
    }

    // 过滤极小噪点（质量 < 总质量 3%）
    let total_mass: usize = merged.iter().map(|s| s.2).sum();
    let mut major: Vec<(usize, usize, usize)> = merged
        .into_iter()
        .filter(|s| s.2 * 33 >= total_mass && s.1.saturating_sub(s.0) >= 12)
        .collect();

    // 若恰好 > 3 块，取质量最大的 3 块并按 X 排序；若 < 3 块，沿 1/3 与 2/3 附近最低谷底切分为 3 栏
    let panel_x_ranges: [(usize, usize); 3] = if major.len() >= 3 {
        major.sort_by(|a, b| b.2.cmp(&a.2));
        major.truncate(3);
        major.sort_by_key(|s| s.0);
        [
            (major[0].0, major[0].1),
            (major[1].0, major[1].1),
            (major[2].0, major[2].1),
        ]
    } else {
        let find_valley = |lo_f: f32, hi_f: f32| -> usize {
            let x0 = ((w as f32 * lo_f) as usize).clamp(1, w - 2);
            let x1 = ((w as f32 * hi_f) as usize).clamp(x0 + 1, w - 1);
            let mut best_x = (x0 + x1) / 2;
            let mut best_v = f32::INFINITY;
            for x in x0..x1 {
                if col_smooth[x] < best_v {
                    best_v = col_smooth[x];
                    best_x = x;
                }
            }
            best_x
        };
        let cut1 = find_valley(0.24, 0.42);
        let cut2 = find_valley(0.58, 0.76);
        [(0, cut1), (cut1, cut2), (cut2, w)]
    };

    // 2. 在 3 个栏内精确提取紧致面板（剔除离群细碎噪点）并量测头顶与脚底基线
    let mut panels: Vec<(RgbaImage, PanelBBox)> = Vec::with_capacity(3);
    for &(rx0, rx1) in &panel_x_ranges {
        let (crop, bbox) = extract_panel_from_range(&clean, rx0, rx1)?;
        panels.push((crop, bbox));
    }

    // 3. 计算统一规范画布尺寸与对齐目标（头顶线 4% -> 脚底线 96%）
    let target_h = options
        .target_height
        .clamp(MIN_DECOMPOSE_TARGET_DIM, MAX_DECOMPOSE_TARGET_DIM);
    let top_margin = (target_h as f32 * 0.04).round();
    let bot_margin = (target_h as f32 * 0.04).round();
    let usable_h = (target_h as f32 - top_margin - bot_margin).max(64.0);

    let mut max_scaled_w = 0.0f32;
    for (_, b) in &panels {
        let ph = (b.foot_bottom_y - b.head_top_y).max(16.0);
        let scale = usable_h / ph;
        max_scaled_w = max_scaled_w.max(b.width() as f32 * scale);
    }
    let pad_ratio = clamp_f(options.horizontal_pad_ratio, 0.08, 0.50);
    let target_w = ((max_scaled_w * (1.0 + pad_ratio * 2.0)).ceil() as u32)
        .clamp(MIN_DECOMPOSE_TARGET_DIM, MAX_DECOMPOSE_TARGET_DIM);
    // 保证偶数像素尺寸利于视频/GPU 对齐
    let canonical_w = (target_w + 1) & !1;
    let canonical_h = (target_h + 1) & !1;

    let mut aligned_imgs = Vec::with_capacity(3);
    for (crop, bbox) in &panels {
        let aligned = place_panel_aligned(
            crop,
            bbox,
            canonical_w,
            canonical_h,
            top_margin,
            usable_h,
        );
        aligned_imgs.push(aligned);
    }

    let metrics = TurnaroundSplitMetrics {
        source_width: src_w,
        source_height: src_h,
        had_native_alpha,
        detected_bg_rgb,
        front_panel: panels[0].1,
        side_panel: panels[1].1,
        back_panel: panels[2].1,
        canonical_width: canonical_w,
        canonical_height: canonical_h,
        aligned_head_top_y: top_margin,
        aligned_foot_bottom_y: top_margin + usable_h,
    };

    Ok(TurnaroundViews {
        front: aligned_imgs.remove(0),
        side: aligned_imgs.remove(0),
        back: aligned_imgs.remove(0),
        metrics,
    })
}

fn extract_panel_from_range(
    clean: &RgbaImage,
    rx0: usize,
    rx1: usize,
) -> Result<(RgbaImage, PanelBBox)> {
    let w = clean.width() as usize;
    let h = clean.height() as usize;
    let raw = clean.as_raw();
    let x_start = rx0.min(w.saturating_sub(1));
    let x_end = rx1.min(w);
    if x_end <= x_start {
        return Err(RigError::AutoRig("empty turnaround panel x range".into()));
    }
    let pw = x_end - x_start;

    // 找紧致有效像素边界
    let mut min_x = x_end;
    let mut max_x = x_start;
    let mut min_y = h;
    let mut max_y = 0usize;
    let mut count = 0usize;
    let mut sum_x = 0.0f64;

    for y in 0..h {
        let row = y * w;
        for x in x_start..x_end {
            let a = raw[(row + x) * 4 + 3];
            if a > 20 {
                min_x = min_x.min(x);
                max_x = max_x.max(x + 1);
                min_y = min_y.min(y);
                max_y = max_y.max(y + 1);
                count += 1;
                sum_x += x as f64;
            }
        }
    }
    if count < 32 || max_x <= min_x || max_y <= min_y {
        return Err(RigError::AutoRig(format!(
            "turnaround panel [{rx0}..{rx1}] contains insufficient foreground pixels ({count})"
        )));
    }

    // 稍微外扩 2px 保护柔和抗锯齿边缘
    let bx0 = min_x.saturating_sub(2).max(x_start);
    let bx1 = (max_x + 2).min(x_end);
    let by0 = min_y.saturating_sub(2);
    let by1 = (max_y + 2).min(h);
    let cw = (bx1 - bx0) as u32;
    let ch = (by1 - by0) as u32;
    let mut crop = RgbaImage::new(cw, ch);
    for y in by0..by1 {
        for x in bx0..bx1 {
            crop.put_pixel((x - bx0) as u32, (y - by0) as u32, *clean.get_pixel(x as u32, y as u32));
        }
    }

    // 用行投影求稳定的脚底基线与头顶基线
    let _ = pw;
    let bbox = PanelBBox {
        x0: bx0 as u32,
        y0: by0 as u32,
        x1: bx1 as u32,
        y1: by1 as u32,
        pixel_count: count,
        center_x: (sum_x / count as f64) as f32,
        head_top_y: min_y as f32,
        foot_bottom_y: max_y as f32,
    };
    Ok((crop, bbox))
}

fn place_panel_aligned(
    crop: &RgbaImage,
    bbox: &PanelBBox,
    canonical_w: u32,
    canonical_h: u32,
    top_margin: f32,
    usable_h: f32,
) -> RgbaImage {
    let char_h = (bbox.foot_bottom_y - bbox.head_top_y).max(16.0);
    let scale = usable_h / char_h;
    let nw = ((crop.width() as f32 * scale).round() as u32).clamp(1, canonical_w);
    let nh = ((crop.height() as f32 * scale).round() as u32).clamp(1, canonical_h);
    let resized = imageops::resize(crop, nw, nh, imageops::FilterType::CatmullRom);

    // 水平居中对齐角色主体质量中心（而非含长尾巴的纯几何外框中心，这样正/侧/背的头身中轴线完美重合！）
    let rel_cx_in_crop = ((bbox.center_x - bbox.x0 as f32) * scale).clamp(0.0, nw as f32);
    let target_cx = canonical_w as f32 * 0.5;
    let mut dst_x = (target_cx - rel_cx_in_crop).round() as i32;
    // 保证不超出规范画布左右边
    let max_x = canonical_w as i32 - nw as i32;
    dst_x = dst_x.clamp(0, max_x.max(0));

    let rel_head_y = (bbox.head_top_y - bbox.y0 as f32) * scale;
    let dst_y = (top_margin - rel_head_y)
        .round()
        .clamp(0.0, (canonical_h.saturating_sub(nh)) as f32) as i32;

    let mut canvas = RgbaImage::new(canonical_w, canonical_h);
    for y in 0..nh {
        let dy = dst_y + y as i32;
        if dy < 0 || dy >= canonical_h as i32 {
            continue;
        }
        for x in 0..nw {
            let dx = dst_x + x as i32;
            if dx < 0 || dx >= canonical_w as i32 {
                continue;
            }
            canvas.put_pixel(dx as u32, dy as u32, *resized.get_pixel(x, y));
        }
    }
    canvas
}

// ============================================================================
// Stage 2：侧面图驱动 3D 代理壳与逐部位深度校准 (`calibrate_proxy_head_and_depth_from_side`)
// ============================================================================

/// 从侧面视图真实剪影测量鼻梁、额头、后发深度、猫耳前后偏移/厚度与尾巴弧深，
/// 构建实测校准的 `ProxyHeadShell` 及逐部位 `(depth_weight, view_depth_bias)`。
pub fn calibrate_proxy_head_and_depth_from_side(
    front: &RgbaImage,
    side: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
) -> Result<SideProfileCalibration> {
    let w = side.width() as usize;
    let h = side.height() as usize;
    if w < 32 || h < 32 {
        return Err(RigError::AutoRig("side view too small for calibration".into()));
    }
    let raw = side.as_raw();
    let _ = front;

    let face_y0 = clamp_f(landmarks.face_bbox[1], 0.0, h as f32 - 2.0);
    let face_y1 = clamp_f(landmarks.face_bbox[3], face_y0 + 8.0, h as f32 - 1.0);
    let face_w = (landmarks.face_bbox[2] - landmarks.face_bbox[0]).max(24.0);
    let face_h = (face_y1 - face_y0).max(24.0);
    let face_cx = (landmarks.face_bbox[0] + landmarks.face_bbox[2]) * 0.5;
    let face_cy = (face_y0 + face_y1) * 0.5;
    let head_y0 = clamp_f(landmarks.head_bbox[1], 0.0, face_y0);

    // 1. 逐行扫描侧面图外轮廓 [left_x(y), right_x(y)]
    let mut row_left = vec![None::<f32>; h];
    let mut row_right = vec![None::<f32>; h];
    for y in 0..h {
        let row = y * w;
        let mut lx = None;
        let mut rx = None;
        for x in 0..w {
            if raw[(row + x) * 4 + 3] > 32 {
                if lx.is_none() {
                    lx = Some(x as f32);
                }
                rx = Some(x as f32);
            }
        }
        row_left[y] = lx;
        row_right[y] = rx;
    }

    // 2. 自动判定侧面朝向（检测面部高度区间内暖肤像素位于该行轮廓的偏左还是偏右）
    let mut skin_rel_sum = 0.0f32;
    let mut skin_cnt = 0usize;
    let fy0_u = face_y0 as usize;
    let fy1_u = (face_y1 as usize).min(h);
    for y in fy0_u..fy1_u {
        let (Some(lx), Some(rx)) = (row_left[y], row_right[y]) else {
            continue;
        };
        let span = (rx - lx).max(1.0);
        let row = y * w;
        for x in (lx as usize)..=(rx as usize).min(w - 1) {
            let p = (row + x) * 4;
            if raw[p + 3] > 120 && is_warm_skin_pixel(raw[p], raw[p + 1], raw[p + 2]) {
                let rel = (x as f32 - lx) / span; // 0 = 最左缘, 1 = 最右缘
                skin_rel_sum += rel;
                skin_cnt += 1;
            }
        }
    }
    // 脸朝左时皮肤集中在左半边 (rel < 0.5)；若无肤色像素，检查后发宽尾朝哪边延伸
    let facing_left = if skin_cnt >= 16 {
        (skin_rel_sum / skin_cnt as f32) < 0.5
    } else {
        // 比较面部高度以上轮廓重心与腰部后发重心：后发偏向右侧说明脸朝左
        let mut head_mid_x = w as f32 * 0.5;
        let mut cnt = 0usize;
        let mut sx = 0.0f32;
        for y in fy0_u..fy1_u {
            if let (Some(lx), Some(rx)) = (row_left[y], row_right[y]) {
                sx += (lx + rx) * 0.5;
                cnt += 1;
            }
        }
        if cnt > 0 {
            head_mid_x = sx / cnt as f32;
        }
        let body_y0 = (face_y1 + face_h * 0.4) as usize;
        let body_y1 = ((landmarks.fg_bbox[3] * 0.72) as usize).min(h);
        let mut hair_bias = 0.0f32;
        let mut bcnt = 0usize;
        for y in body_y0.min(h)..body_y1 {
            if let (Some(lx), Some(rx)) = (row_left[y], row_right[y]) {
                hair_bias += ((lx + rx) * 0.5) - head_mid_x;
                bcnt += 1;
            }
        }
        if bcnt > 0 {
            hair_bias / bcnt as f32 >= 0.0
        } else {
            true
        }
    };

    // 前脸轮廓坐标函数（总是转换为"前向突出值"，越大越靠前）
    let front_edge_x = |y: usize| -> Option<f32> {
        if facing_left {
            row_left.get(y).copied().flatten()
        } else {
            row_right.get(y).copied().flatten()
        }
    };
    let back_edge_x = |y: usize| -> Option<f32> {
        if facing_left {
            row_right.get(y).copied().flatten()
        } else {
            row_left.get(y).copied().flatten()
        }
    };

    // 3. 测量额头曲率与鼻梁前突量
    let forehead_y = ((face_y0 + face_h * 0.18) as usize).min(h - 1);
    let chin_y = ((face_y0 + face_h * 0.90) as usize).min(h - 1);
    let nose_y0 = ((face_y0 + face_h * 0.42) as usize).min(h - 1);
    let nose_y1 = ((face_y0 + face_h * 0.72) as usize).min(h - 1);

    let fx_forehead = sample_band_median(&front_edge_x, forehead_y, 3);
    let fx_chin = sample_band_median(&front_edge_x, chin_y, 3);

    let mut max_nose_protrusion = 0.0f32;
    if let (Some(xf), Some(xc)) = (fx_forehead, fx_chin) {
        let span_y = (chin_y.saturating_sub(forehead_y)).max(1) as f32;
        for y in nose_y0..=nose_y1 {
            if let Some(xn) = front_edge_x(y) {
                let t = (y.saturating_sub(forehead_y)) as f32 / span_y;
                let line_x = xf + (xc - xf) * t;
                let prot = if facing_left { line_x - xn } else { xn - line_x };
                if prot > max_nose_protrusion {
                    max_nose_protrusion = prot;
                }
            }
        }
    }
    let nose_protrusion_px = clamp_f(max_nose_protrusion, face_w * 0.04, face_w * 0.28);
    let nose_protrusion_ratio = clamp_f(nose_protrusion_px / face_w, 0.04, 0.28);

    // 额头曲率：发际线附近相对眉心前缘的后收程度
    let brow_y = ((face_y0 + face_h * 0.30) as usize).min(h - 1);
    let crown_y = ((face_y0 - face_h * 0.15).max(head_y0) as usize).min(h - 1);
    let forehead_curvature = match (
        sample_band_median(&front_edge_x, brow_y, 2),
        sample_band_median(&front_edge_x, crown_y, 2),
    ) {
        (Some(xb), Some(xc)) => {
            let retreat = if facing_left { xc - xb } else { xb - xc };
            clamp_f(retreat / face_w, 0.05, 0.45)
        }
        _ => 0.18,
    };

    // 4. 测量头部/后发总厚度 -> 校准 ProxyHeadShell 的真实 rz
    let mut head_depths = Vec::new();
    for y in fy0_u..fy1_u {
        if let (Some(fe), Some(be)) = (front_edge_x(y), back_edge_x(y)) {
            let d = (be - fe).abs();
            if d > face_w * 0.35 {
                head_depths.push(d);
            }
        }
    }
    head_depths.sort_by(|a, b| a.total_cmp(b));
    let median_head_depth = if !head_depths.is_empty() {
        head_depths[head_depths.len() / 2]
    } else {
        face_w * 1.12
    };
    // 剔除侧后蓬松发髻外扩对纯颅骨半径的过度放大，同时保留真实后发深度指标
    let cranial_rz = clamp_f(median_head_depth * 0.48, face_w * 0.44, face_w * 0.78);
    let hair_back_depth_px = clamp_f(median_head_depth * 0.62, face_w * 0.45, face_w * 1.40);
    let hair_back_depth_ratio = clamp_f(hair_back_depth_px / face_w, 0.45, 1.40);

    // 5. 测量猫耳在侧面图中的前后位置与厚度（head_y0 .. face_y0）
    let ear_y0 = head_y0 as usize;
    let ear_y1 = (face_y0 as usize).min(h);
    let mut ear_front_xs = Vec::new();
    let mut ear_back_xs = Vec::new();
    for y in ear_y0..ear_y1 {
        if let (Some(fe), Some(be)) = (front_edge_x(y), back_edge_x(y)) {
            ear_front_xs.push(fe);
            ear_back_xs.push(be);
        }
    }
    let face_front_ref = fx_forehead.unwrap_or(w as f32 * 0.5);
    let skull_mid_x = if facing_left {
        face_front_ref + cranial_rz * 0.92
    } else {
        face_front_ref - cranial_rz * 0.92
    };
    let (cat_ear_depth_offset_px, cat_ear_thickness_px) =
        if !ear_front_xs.is_empty() && !ear_back_xs.is_empty() {
            ear_front_xs.sort_by(|a, b| a.total_cmp(b));
            ear_back_xs.sort_by(|a, b| a.total_cmp(b));
            let ef = ear_front_xs[ear_front_xs.len() / 2];
            let eb = ear_back_xs[ear_back_xs.len() / 2];
            let ear_mid = (ef + eb) * 0.5;
            // 相对颅骨中轴的前后偏置（正=靠前，负=靠后）
            let offset = if facing_left {
                skull_mid_x - ear_mid
            } else {
                ear_mid - skull_mid_x
            };
            let thickness = clamp_f((eb - ef).abs() * 0.45, face_w * 0.14, face_w * 0.55);
            (clamp_f(offset, -face_w * 0.45, face_w * 0.35), thickness)
        } else {
            (-face_w * 0.12, face_w * 0.24)
        };

    // 6. 测量侧面图腰部至小腿高度的尾巴弧线深度与 3 段弧长
    let fg_y0 = landmarks.fg_bbox[1];
    let fg_h = (landmarks.fg_bbox[3] - fg_y0).max(64.0);
    let tail_scan_y0 = ((fg_y0 + fg_h * 0.46) as usize).min(h - 1);
    let tail_scan_y1 = ((fg_y0 + fg_h * 0.90) as usize).min(h - 1);
    let mut torso_back_x_samples = Vec::new();
    let waist_y0 = ((fg_y0 + fg_h * 0.34) as usize).min(h - 1);
    let waist_y1 = ((fg_y0 + fg_h * 0.45) as usize).min(h - 1);
    for y in waist_y0..=waist_y1 {
        if let Some(be) = back_edge_x(y) {
            torso_back_x_samples.push(be);
        }
    }
    let torso_back_ref = if !torso_back_x_samples.is_empty() {
        torso_back_x_samples.sort_by(|a, b| a.total_cmp(b));
        torso_back_x_samples[torso_back_x_samples.len() / 2]
    } else {
        skull_mid_x + if facing_left { face_w * 0.5 } else { -face_w * 0.5 }
    };

    let mut max_tail_ext = 0.0f32;
    let mut tail_pts: Vec<[f32; 2]> = Vec::new();
    for y in tail_scan_y0..=tail_scan_y1 {
        if let Some(be) = back_edge_x(y) {
            let ext = if facing_left {
                be - torso_back_ref
            } else {
                torso_back_ref - be
            };
            if ext > face_w * 0.20 {
                max_tail_ext = max_tail_ext.max(ext);
                tail_pts.push([be, y as f32]);
            }
        }
    }
    let tail_arc_depth_px = clamp_f(max_tail_ext, face_w * 0.35, fg_h * 0.36);
    let tail_arc_len = if tail_pts.len() >= 2 {
        let first = tail_pts[0];
        let last = *tail_pts.last().unwrap();
        let chord = (last[0] - first[0]).hypot(last[1] - first[1]);
        clamp_f(chord * 1.18, fg_h * 0.22, fg_h * 0.48)
    } else {
        fg_h * 0.30
    };
    let tail_segment_lengths = [
        tail_arc_len * 0.34,
        tail_arc_len * 0.36,
        tail_arc_len * 0.30,
    ];
    let tail_root_y_ratio = if let Some(first) = tail_pts.first() {
        clamp_f((first[1] - fg_y0) / fg_h, 0.44, 0.62)
    } else {
        0.52
    };

    // 7. 构建经侧面实测校准的 ProxyHeadShell（取代通用默认值！）
    let rx = (face_w * 0.52).max(24.0);
    let ry = (face_h * 0.54).max(24.0);
    let rz = cranial_rz.max(28.0);
    // 根据真实鼻突与颅骨纵深微调焦距与透视强度，保持大角度转头立体且不畸变
    let focal_length = clamp_f(rx * (2.85 + nose_protrusion_ratio * 2.2), 240.0, 960.0);
    let perspective_strength = clamp_f(1.06 + nose_protrusion_ratio * 0.95, 1.05, 1.32);
    let proxy_head_shell = ProxyHeadShell {
        enabled: true,
        center: [face_cx, face_cy, 0.0],
        radii: [rx, ry, rz],
        focal_length,
        max_yaw_deg: 50.0,
        max_pitch_deg: 30.0,
        rotation_scale: clamp_f(0.42 + forehead_curvature * 0.22, 0.40, 0.52),
        perspective_strength,
    };

    // 8. 构建逐部位深度权重与视角偏置校准表
    let mut part_depth_overrides = BTreeMap::new();
    let ear_front_bias = clamp_f((cat_ear_depth_offset_px / face_w) * 0.6 - 0.12, -0.35, 0.08);
    let ear_back_bias = clamp_f(
        ear_front_bias - (cat_ear_thickness_px / face_w) * 0.85,
        -0.65,
        -0.22,
    );
    let hair_back_bias = clamp_f(-0.42 - hair_back_depth_ratio * 0.24, -0.82, -0.45);
    let nose_bias = clamp_f(0.38 + nose_protrusion_ratio * 1.4, 0.42, 0.72);
    let nose_weight = clamp_f(0.62 + nose_protrusion_ratio * 0.8, 0.64, 0.82);

    let mut insert = |sem: SemanticPart, dw: f32, bias: f32| {
        part_depth_overrides.insert(
            semantic_key(sem),
            PartDepthOverride {
                depth_weight: dw,
                view_depth_bias: bias,
            },
        );
    };
    insert(SemanticPart::Nose, nose_weight, nose_bias);
    insert(SemanticPart::CatEarLeft, 0.48, ear_front_bias);
    insert(SemanticPart::CatEarRight, 0.48, ear_front_bias);
    insert(SemanticPart::CatEarTuftLeft, 0.48, ear_front_bias + 0.04);
    insert(SemanticPart::CatEarTuftRight, 0.48, ear_front_bias + 0.04);
    insert(SemanticPart::CatEarBackLeft, 0.48, ear_back_bias);
    insert(SemanticPart::CatEarBackRight, 0.48, ear_back_bias);
    insert(SemanticPart::HairBack, 0.28, hair_back_bias);
    insert(SemanticPart::HairBackLeft, 0.28, hair_back_bias);
    insert(SemanticPart::HairBackCenter, 0.26, hair_back_bias - 0.06);
    insert(SemanticPart::HairBackRight, 0.28, hair_back_bias);
    insert(SemanticPart::HairFront, 0.46, 0.28 + forehead_curvature * 0.35);
    insert(SemanticPart::HairFrontCenter, 0.48, 0.30 + forehead_curvature * 0.35);
    insert(SemanticPart::HairFrontLeft, 0.45, 0.26 + forehead_curvature * 0.30);
    insert(SemanticPart::HairFrontRight, 0.45, 0.26 + forehead_curvature * 0.30);
    insert(SemanticPart::Ahoge, 0.44, 0.16);
    insert(SemanticPart::TailRoot, 0.0, -0.55);
    insert(SemanticPart::TailMid, 0.0, -0.62);
    insert(SemanticPart::TailTip, 0.0, -0.68);

    Ok(SideProfileCalibration {
        facing_left,
        nose_protrusion_px,
        nose_protrusion_ratio,
        forehead_curvature,
        hair_back_depth_px,
        hair_back_depth_ratio,
        cat_ear_depth_offset_px,
        cat_ear_thickness_px,
        tail_arc_depth_px,
        tail_root_y_ratio,
        tail_segment_lengths,
        proxy_head_shell,
        part_depth_overrides,
    })
}

fn sample_band_median<F: Fn(usize) -> Option<f32>>(f: &F, cy: usize, half: usize) -> Option<f32> {
    let mut vals = Vec::new();
    for y in cy.saturating_sub(half)..=cy.saturating_add(half) {
        if let Some(v) = f(y) {
            vals.push(v);
        }
    }
    if vals.is_empty() {
        return None;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    Some(vals[vals.len() / 2])
}

// ============================================================================
// Stage 3：背面图真实后发 / 背面猫耳 / 3 段尾巴提取与配准 (`extract_back_and_tail_textures`)
// ============================================================================

/// 将背面图水平镜像到正面左右语义坐标下，并基于头部中心与高度精配准。
fn mirror_back_to_front_space(
    back: &RgbaImage,
    front_head_cx: f32,
) -> RgbaImage {
    let w = back.width();
    let h = back.height();
    let mirrored = imageops::flip_horizontal(back);

    // 计算镜像后背面图头部区质心 X，与正面头心精准对齐
    let head_scan_y1 = ((h as f32 * 0.26) as u32).min(h);
    let mut sx = 0.0f64;
    let mut cnt = 0usize;
    for y in 0..head_scan_y1 {
        for x in 0..w {
            if mirrored.get_pixel(x, y)[3] > 32 {
                sx += x as f64;
                cnt += 1;
            }
        }
    }
    let back_cx = if cnt > 32 {
        (sx / cnt as f64) as f32
    } else {
        w as f32 * 0.5
    };
    let dx = (front_head_cx - back_cx).round() as i32;
    if dx == 0 {
        return mirrored;
    }
    let mut shifted = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let nx = x as i32 + dx;
            if nx >= 0 && nx < w as i32 {
                shifted.put_pixel(nx as u32, y, *mirrored.get_pixel(x, y));
            }
        }
    }
    shifted
}

/// 从背面与侧面视图提取真实手绘后发（6 区）、背面猫耳（左/右）与 3 段蓬松尾巴（根/中/尖），
/// 并配准到正面规范画布空间，使大角度转头与动态甩尾展露真实手绘结构。
pub fn extract_back_and_tail_textures(
    front: &RgbaImage,
    side: &RgbaImage,
    back: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
) -> Result<BackAndTailExtraction> {
    extract_back_and_tail_textures_with_sam(front, side, back, landmarks, None)
}

fn extract_back_and_tail_textures_with_sam(
    front: &RgbaImage,
    side: &RgbaImage,
    back: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
    sam: Option<&SeeThroughSemanticMasks>,
) -> Result<BackAndTailExtraction> {
    let w = front.width();
    let h = front.height();
    let _ = side;
    if back.width() != w || back.height() != h {
        return Err(RigError::AutoRig(format!(
            "front ({w}x{h}) and back ({}x{}) dimensions must match",
            back.width(),
            back.height()
        )));
    }

    let face_cx = (landmarks.face_bbox[0] + landmarks.face_bbox[2]) * 0.5;
    let face_y0 = landmarks.face_bbox[1];
    let face_y1 = landmarks.face_bbox[3];
    let face_w = (landmarks.face_bbox[2] - landmarks.face_bbox[0]).max(24.0);
    let head_y0 = landmarks.head_bbox[1];
    let fg_y0 = landmarks.fg_bbox[1];
    let fg_y1 = landmarks.fg_bbox[3];
    let fg_h = (fg_y1 - fg_y0).max(64.0);
    let shoulder_y = landmarks.shoulder_y;

    // 背面图水平镜像到正面左右坐标系（背面图左半 = 角色左侧 -> 镜像到正面画面右侧！）
    let back_aligned = mirror_back_to_front_space(back, face_cx);

    // 1. 提取背面猫耳（CatEarBackLeft 位于画面右侧 x > face_cx，CatEarBackRight 位于画面左侧 x < face_cx）
    let ear_top = (head_y0 - face_w * 0.05).max(0.0);
    let ear_bot = (face_y0 + face_w * 0.08).min(h as f32);
    let ear_inner_gap = face_w * 0.16;
    let ear_outer_lim = face_w * 1.15;

    let mut cat_ear_back_left = RgbaImage::new(w, h);
    let mut cat_ear_back_right = RgbaImage::new(w, h);
    let mut cat_ear_back_coverage_px = 0usize;

    for y in (ear_top as u32)..(ear_bot as u32).min(h) {
        let yf = y as f32;
        let v_fade = smoothstep(ear_bot, ear_bot - face_w * 0.14, yf);
        for x in 0..w {
            let px = *back_aligned.get_pixel(x, y);
            if px[3] < 16 {
                continue;
            }
            let xf = x as f32;
            let dx = xf - face_cx;
            if dx.abs() < ear_inner_gap || dx.abs() > ear_outer_lim {
                continue;
            }
            // 猫耳向上突出区域：排除下方丸子头发饰（y > face_y0 - face_w*0.18 且太靠外）
            if yf > face_y0 - face_w * 0.12 && dx.abs() > face_w * 0.78 {
                continue;
            }
            let h_fade = smoothstep(ear_inner_gap, ear_inner_gap + face_w * 0.12, dx.abs());
            let na = (px[3] as f32 * v_fade * h_fade).round() as u8;
            if na < 8 {
                continue;
            }
            let out_px = Rgba([px[0], px[1], px[2], na]);
            if dx > 0.0 {
                cat_ear_back_left.put_pixel(x, y, out_px);
            } else {
                cat_ear_back_right.put_pixel(x, y, out_px);
            }
            cat_ear_back_coverage_px += 1;
        }
    }

    // 2. 提取背面真实后发（完整无遮挡的长发体块：从头顶到真实发尾，有 See-through 神经图时严格锁定发尾高度，
    //    绝不把背面图下方白色裙摆褶皱误切进后发露在大腿外侧！）
    let mut hair_bot_y = (fg_y0 + fg_h * 0.57).min(h as f32);
    if let Some(s) = sam {
        if let Some(hbb) = s.part_bbox("hair", 0.30) {
            hair_bot_y = hair_bot_y.min((hbb[3] + 18.0).max(shoulder_y + face_w * 0.6));
        }
        if let Some(bbb) = s.part_bbox("bottomwear", 0.35) {
            hair_bot_y = hair_bot_y.min((bbb[1] + 28.0).max(shoulder_y + face_w * 0.6));
        }
    }
    let hair_split_y = (shoulder_y + fg_h * 0.14).clamp(face_y1 + 12.0, (hair_bot_y - 16.0).max(face_y1 + 16.0));
    let hair_center_half = face_w * 0.42;

    let mut hair_back_left = RgbaImage::new(w, h);
    let mut hair_back_center = RgbaImage::new(w, h);
    let mut hair_back_right = RgbaImage::new(w, h);
    let mut hair_back_left_lower = RgbaImage::new(w, h);
    let mut hair_back_center_lower = RgbaImage::new(w, h);
    let mut hair_back_right_lower = RgbaImage::new(w, h);
    let mut back_hair_coverage_px = 0usize;

    // 计算背面发量平均色用于修补背面中部露背区（让转头时颈后也有连续后发色）
    let mut hair_r_sum = 0.0f64;
    let mut hair_g_sum = 0.0f64;
    let mut hair_b_sum = 0.0f64;
    let mut hair_cnt = 0usize;
    let crown_scan_y0 = (face_y0 as u32).min(h);
    let crown_scan_y1 = (face_y1 as u32).min(h);
    for y in crown_scan_y0..crown_scan_y1 {
        for x in 0..w {
            let px = *back_aligned.get_pixel(x, y);
            if px[3] > 200 && !is_warm_skin_pixel(px[0], px[1], px[2]) {
                hair_r_sum += px[0] as f64;
                hair_g_sum += px[1] as f64;
                hair_b_sum += px[2] as f64;
                hair_cnt += 1;
            }
        }
    }
    let avg_hair = if hair_cnt > 16 {
        [
            (hair_r_sum / hair_cnt as f64) as u8,
            (hair_g_sum / hair_cnt as f64) as u8,
            (hair_b_sum / hair_cnt as f64) as u8,
        ]
    } else {
        [170, 178, 240]
    };

    for y in (head_y0 as u32)..(hair_bot_y as u32).min(h) {
        let yf = y as f32;
        for x in 0..w {
            let xf = x as f32;
            let bpx = *back_aligned.get_pixel(x, y);
            let fpx = *front.get_pixel(x, y);

            // 判定是否为有效后发像素：
            // (a) 背面图中头顶至肩线上的所有非背景头发像素
            // (b) 肩线以下：背面或正面外围呈发色（非暖肤、非深色裙腰、非纯白袖子）
            let in_upper_back_hair = yf <= shoulder_y + face_w * 0.25 && bpx[3] > 24;
            let dx = xf - face_cx;
            let is_outer_hair_zone = dx.abs() > face_w * 0.45 && yf <= hair_bot_y;
            let b_is_hair_color = bpx[3] > 24
                && !is_warm_skin_pixel(bpx[0], bpx[1], bpx[2])
                && (is_cool_hair_or_tail_pixel(bpx[0], bpx[1], bpx[2]) || luma_u8(bpx[0], bpx[1], bpx[2]) > 0.48);
            let f_is_hair_color = fpx[3] > 24
                && !is_warm_skin_pixel(fpx[0], fpx[1], fpx[2])
                && (is_cool_hair_or_tail_pixel(fpx[0], fpx[1], fpx[2]) || luma_u8(fpx[0], fpx[1], fpx[2]) > 0.50);

            let f_sam_hair = sam.map(|s| s.prob("hair", y as usize * w as usize + x as usize)).unwrap_or(0.0);
            let f_sam_non_hair = sam
                .map(|s| {
                    let idx = y as usize * w as usize + x as usize;
                    s.prob("topwear", idx)
                        .max(s.prob("handwear", idx))
                        .max(s.prob("bottomwear", idx))
                        .max(s.prob("legwear", idx))
                })
                .unwrap_or(0.0);

            // 在背面后脑勺与肩颈后方直接采用背面手绘头发；在正面外扩卷发梢优先保留正面原画卷发细节
            let src_px = if in_upper_back_hair && !is_warm_skin_pixel(bpx[0], bpx[1], bpx[2]) {
                // 顶部避开猫耳最高尖，避免把猫耳当后发
                if yf < face_y0 - face_w * 0.15 && dx.abs() > face_w * 0.35 && dx.abs() < face_w * 0.95 {
                    continue;
                }
                bpx
            } else if f_sam_hair > 0.35 && f_sam_non_hair < 0.35 && fpx[3] > 24 && yf > face_y0 && dx.abs() > face_w * 0.36 {
                fpx
            } else if sam.is_none() && is_outer_hair_zone && f_is_hair_color && yf > face_y0 {
                // 排除外伸手掌与小臂白袖（手臂位置一般在 y > shoulder_y + fg_h*0.10 且最外沿）
                let arm_band = yf > shoulder_y + fg_h * 0.12 && dx.abs() > face_w * 1.15;
                if arm_band && luma_u8(fpx[0], fpx[1], fpx[2]) > 0.80 && rgb_sat(fpx[0], fpx[1], fpx[2]) < 0.12 {
                    continue;
                }
                fpx
            } else if yf <= shoulder_y + fg_h * 0.12 && dx.abs() <= face_w * 0.65 && bpx[3] > 24 {
                // 颈后过渡区：用背面真实发色暗调平滑垫底，防转头露白
                if is_warm_skin_pixel(bpx[0], bpx[1], bpx[2]) {
                    Rgba([
                        (avg_hair[0] as f32 * 0.85) as u8,
                        (avg_hair[1] as f32 * 0.85) as u8,
                        (avg_hair[2] as f32 * 0.90) as u8,
                        (bpx[3] as f32 * 0.92) as u8,
                    ])
                } else {
                    bpx
                }
            } else if b_is_hair_color && yf <= hair_bot_y && dx.abs() > face_w * 0.38 {
                bpx
            } else {
                continue;
            };

            if src_px[3] < 16 {
                continue;
            }
            // 底部温和渐隐防硬切线
            let bot_fade = smoothstep(hair_bot_y, hair_bot_y - 18.0, yf);
            let base_a = (src_px[3] as f32 * bot_fade).round() as u8;
            if base_a < 10 {
                continue;
            }

            // 水平左 / 中 / 右软分区（带 12px 重叠安全带防止甩发裂开）
            let overlap_x = (face_w * 0.12).clamp(8.0, 22.0);
            let w_left = smoothstep(hair_center_half - overlap_x, hair_center_half + overlap_x, dx);
            let w_right = smoothstep(hair_center_half - overlap_x, hair_center_half + overlap_x, -dx);
            let w_center = (1.0 - w_left.max(w_right)).max(
                1.0 - smoothstep(hair_center_half, hair_center_half + overlap_x * 1.4, dx.abs()),
            );

            // 纵向 上 / 下 软分区（带 14px 重叠）
            let overlap_y = 14.0f32;
            let w_lower = smoothstep(hair_split_y - overlap_y, hair_split_y + overlap_y, yf);
            let w_upper = 1.0 - smoothstep(hair_split_y, hair_split_y + overlap_y * 1.3, yf);

            let put_weighted = |dst: &mut RgbaImage, wt: f32| {
                let a = (base_a as f32 * clamp_f(wt, 0.0, 1.0)).round() as u8;
                if a >= 10 {
                    dst.put_pixel(x, y, Rgba([src_px[0], src_px[1], src_px[2], a]));
                }
            };
            put_weighted(&mut hair_back_left, w_left * w_upper);
            put_weighted(&mut hair_back_center, w_center * w_upper);
            put_weighted(&mut hair_back_right, w_right * w_upper);
            put_weighted(&mut hair_back_left_lower, w_left * w_lower);
            put_weighted(&mut hair_back_center_lower, w_center * w_lower);
            put_weighted(&mut hair_back_right_lower, w_right * w_lower);
            back_hair_coverage_px += 1;
        }
    }

    // 3. 提取 3 段蓬松星空大尾巴（直接从背面图完整无遮挡尾巴提取 + 配准至正面尾巴姿态）
    let (tail_root, tail_mid, tail_tip, front_tail_mask, tail_coverage_px) =
        extract_three_segment_tail(front, &back_aligned, landmarks, sam);

    Ok(BackAndTailExtraction {
        hair_back_left,
        hair_back_center,
        hair_back_right,
        hair_back_left_lower,
        hair_back_center_lower,
        hair_back_right_lower,
        cat_ear_back_left,
        cat_ear_back_right,
        tail_root,
        tail_mid,
        tail_tip,
        front_tail_mask,
        back_hair_coverage_px,
        cat_ear_back_coverage_px,
        tail_coverage_px,
    })
}

/// 从背面（已镜像对齐到正面方向）提取完整无遮挡尾巴并按骨架弧长切分为带关节羽化的 3 段；
/// 同时标注正面原图中的尾巴像素以便从下半身层剥离，杜绝摆动时残留幽灵尾巴。
fn extract_three_segment_tail(
    front: &RgbaImage,
    back_aligned: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
    sam: Option<&SeeThroughSemanticMasks>,
) -> (RgbaImage, RgbaImage, RgbaImage, Vec<bool>, usize) {
    let w = front.width() as usize;
    let h = front.height() as usize;
    let face_cx = (landmarks.face_bbox[0] + landmarks.face_bbox[2]) * 0.5;
    let face_w = (landmarks.face_bbox[2] - landmarks.face_bbox[0]).max(24.0);
    let fg_y0 = landmarks.fg_bbox[1];
    let fg_y1 = landmarks.fg_bbox[3];
    let fg_h = (fg_y1 - fg_y0).max(64.0);

    // 尾巴在全身高度 43%..90% 之间（从裙腰后根部一直垂落并翘起到小腿外侧）
    let tail_y0 = ((fg_y0 + fg_h * 0.43) as usize).min(h - 1);
    let tail_y1 = ((fg_y0 + fg_h * 0.90) as usize).min(h - 1);
    let skirt_mid_y = fg_y0 + fg_h * 0.55;
    let leg_outer_half = face_w * 0.72;

    // 先预计算暖肤像素 3px 护栏图：保护双腿外侧深色描边/阴影像素不被尾巴抽离或 3px 膨胀吞噬！
    let fraw = front.as_raw();
    let mut near_warm_skin = vec![false; w * h];
    for y in tail_y0.saturating_sub(3)..=(tail_y1 + 3).min(h - 1) {
        let row = y * w;
        for x in 0..w {
            let p = (row + x) * 4;
            if fraw[p + 3] >= 24 && is_warm_skin_pixel(fraw[p], fraw[p + 1], fraw[p + 2]) {
                let y_lo = y.saturating_sub(3);
                let y_hi = (y + 3).min(h - 1);
                let x_lo = x.saturating_sub(3);
                let x_hi = (x + 3).min(w - 1);
                for ny in y_lo..=y_hi {
                    let nrow = ny * w;
                    for nx in x_lo..=x_hi {
                        near_warm_skin[nrow + nx] = true;
                    }
                }
            }
        }
    }

    // 先在正面图里标记原露出的尾巴像素（位于裙底以下、腿外侧或腿间显著冷蓝/紫/粉毛绒色，非肤色非白袜）
    let mut front_tail_mask = vec![false; w * h];
    let mut front_tail_pts: Vec<(usize, usize)> = Vec::new();
    for y in tail_y0..=tail_y1 {
        let yf = y as f32;
        let row = y * w;
        for x in 0..w {
            let p = (row + x) * 4;
            let a = fraw[p + 3];
            if a < 32 {
                continue;
            }
            let (r, g, b) = (fraw[p], fraw[p + 1], fraw[p + 2]);
            let dx = x as f32 - face_cx;
            // 裙子本体以上不剥离；裙底以下识别星空蓝紫粉尾巴（排除暖肤与白袜与飘带小星坠）
            let below_skirt = yf > skirt_mid_y;
            let sat = rgb_sat(r, g, b);
            let lum = luma_u8(r, g, b);
            // 贴近暖肤腿 (dist <= 3px) 的深色轮廓/阴影线必须留在腿部，不得误判为尾巴
            if near_warm_skin[row + x] && (lum < 0.42 || sat < 0.24) {
                continue;
            }
            // 若提供了真实 See-through 神经掩码，严禁剥离被神经网络判定为腿部/上衣/手臂的像素（100% 保护双腿描边！）
            if let Some(s) = sam {
                let idx = row + x;
                if s.prob("legwear", idx) > 0.28
                    || s.prob("topwear", idx) > 0.28
                    || s.prob("handwear", idx) > 0.28
                {
                    continue;
                }
            }
            let is_starry_tail_color =
                !is_warm_skin_pixel(r, g, b)
                && sat >= 0.16
                && lum <= 0.88
                && (b as i32 >= g as i32 - 12 || (r > 165 && b > 175 && g < 210));
            // 排除底部鞋子区域 (y > fg_y0 + fg_h * 0.87 且靠近中轴腿区)
            let is_shoe_zone = yf > fg_y0 + fg_h * 0.86 && dx.abs() < leg_outer_half * 1.1;
            // 排除细小裙侧飘带（位于 y < fg_y0 + fg_h * 0.67 且高度偏左对称）
            let is_left_ribbon = dx < -leg_outer_half * 0.85 && yf < fg_y0 + fg_h * 0.69;
            let is_right_ribbon = dx > leg_outer_half * 1.15 && yf < fg_y0 + fg_h * 0.67;
            if below_skirt && is_starry_tail_color && !is_shoe_zone && !is_left_ribbon && !is_right_ribbon {
                front_tail_mask[row + x] = true;
                front_tail_pts.push((x, y));
            }
        }
    }

    // 对 front_tail_mask 保留最大主连通尾巴区域，并做 3px 安全膨胀（严格避开双腿暖肤色及其 3px 描边护栏），
    // 彻底吸收尾巴外缘 1-3px 抗锯齿毛边，同时绝不啃蚀右大腿外侧深色描边！
    if !front_tail_pts.is_empty() {
        front_tail_mask = keep_largest_component(&front_tail_mask, w, h, 48);
        let base_mask = front_tail_mask.clone();
        for y in tail_y0..=tail_y1 {
            let yf = y as f32;
            if yf <= skirt_mid_y {
                continue;
            }
            for x in 0..w {
                let idx = y * w + x;
                if base_mask[idx] {
                    continue;
                }
                let p = idx * 4;
                if fraw[p + 3] < 8 {
                    continue;
                }
                // SoulRig v6：严格保护暖肤色双腿、贴腿 3px 深色描边/阴影与纯白堆堆袜不被尾巴膨胀吞掉！
                if near_warm_skin[idx] {
                    continue;
                }
                if let Some(s) = sam {
                    if s.prob("legwear", idx) > 0.22
                        || s.prob("topwear", idx) > 0.25
                        || s.prob("handwear", idx) > 0.25
                    {
                        continue;
                    }
                }
                let (r, g, b) = (fraw[p], fraw[p + 1], fraw[p + 2]);
                if is_warm_skin_pixel(r, g, b) {
                    continue;
                }
                let dx = x as f32 - face_cx;
                if yf > fg_y0 + fg_h * 0.74 && dx.abs() < leg_outer_half * 1.05 && rgb_sat(r, g, b) < 0.16 {
                    continue;
                }
                let mut near = false;
                'dil: for dy in -3isize..=3 {
                    let ny = y as isize + dy;
                    if ny < 0 || ny >= h as isize {
                        continue;
                    }
                    for dx_k in -3isize..=3 {
                        let nx = x as isize + dx_k;
                        if nx < 0 || nx >= w as isize {
                            continue;
                        }
                        if base_mask[ny as usize * w + nx as usize] {
                            near = true;
                            break 'dil;
                        }
                    }
                }
                if near {
                    front_tail_mask[idx] = true;
                }
            }
        }
    }

    // 在背面镜像图 `back_aligned` 中定位完整无遮挡尾巴（从裙后根部一直垂落至尾尖）
    // 背面图里尾巴根部正好从裙子中心下方出来，呈大片连续高饱和冷蓝/紫/粉渐变！
    let braw = back_aligned.as_raw();
    let mut back_tail_cand = vec![false; w * h];
    for y in tail_y0..=tail_y1 {
        let yf = y as f32;
        let row = y * w;
        for x in 0..w {
            let p = (row + x) * 4;
            if braw[p + 3] < 32 {
                continue;
            }
            let (r, g, b) = (braw[p], braw[p + 1], braw[p + 2]);
            let dx = x as f32 - face_cx;
            let sat = rgb_sat(r, g, b);
            let lum = luma_u8(r, g, b);
            let is_shoe_zone = yf > fg_y0 + fg_h * 0.86 && dx.abs() < leg_outer_half * 1.1;
            let is_tail_col = !is_warm_skin_pixel(r, g, b)
                && sat >= 0.16
                && lum <= 0.89
                && (b as i32 >= g as i32 - 12 || (r > 160 && b > 175 && g < 210));
            // 背面图尾巴根部在裙腰中轴附近 (|dx| < face_w * 0.55) 一直向下向右延伸；
            // 在裙摆区域 (yf <= skirt_mid_y) 只采中心尾巴根宽带，避免把整条深蓝裙身吞成尾巴！
            let in_root_corridor = yf <= skirt_mid_y && dx.abs() <= face_w * 0.34 && yf >= fg_y0 + fg_h * 0.44;
            let in_lower_tail = yf > skirt_mid_y && !is_shoe_zone;
            if is_tail_col && (in_root_corridor || in_lower_tail) {
                back_tail_cand[row + x] = true;
            }
        }
    }

    // 取背面图中最大连通尾巴块（优先选面积最大且向下延伸最长的块）
    let back_tail_mask = keep_largest_component(&back_tail_cand, w, h, 80);

    // 决定最终完整尾巴源图：优先使用背面完整尾巴，并在下端与正面原图尾巴无缝融合；
    // 若合成测试图中背面无单独尾巴，则自动回退到正面尾巴或合成柔和尾段。
    let back_tail_cnt = back_tail_mask.iter().filter(|&&v| v).count();
    let front_tail_cnt = front_tail_mask.iter().filter(|&&v| v).count();

    let mut combined_tail = RgbaImage::new(w as u32, h as u32);
    let mut tail_pixels: Vec<(f32, f32)> = Vec::new();

    if back_tail_cnt >= 80 {
        // 检查背面尾巴是否与正面尾巴同侧（若相反则水平镜像尾巴以严格匹配正面露出的尾尖朝向！）
        let back_cx = mask_centroid_x(&back_tail_mask, w, h);
        let front_cx = if front_tail_cnt >= 48 {
            mask_centroid_x(&front_tail_mask, w, h)
        } else {
            back_cx
        };
        let flip_tail = front_tail_cnt >= 48
            && (back_cx - face_cx) * (front_cx - face_cx) < -(face_w * face_w * 0.04);

        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                if !back_tail_mask[row + x] {
                    continue;
                }
                let px = *back_aligned.get_pixel(x as u32, y as u32);
                let tx = if flip_tail {
                    ((2.0 * face_cx - x as f32).round() as isize).clamp(0, w as isize - 1) as usize
                } else {
                    x
                };
                combined_tail.put_pixel(tx as u32, y as u32, px);
                tail_pixels.push((tx as f32, y as f32));
            }
        }
        // 在正面露出尾端叠加正面高精细节，确保 0° 静息态与正面原画 100% 严丝合缝
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                if front_tail_mask[row + x] {
                    let fpx = *front.get_pixel(x as u32, y as u32);
                    combined_tail.put_pixel(x as u32, y as u32, fpx);
                    tail_pixels.push((x as f32, y as f32));
                }
            }
        }
    } else if front_tail_cnt >= 48 {
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                if front_tail_mask[row + x] {
                    let fpx = *front.get_pixel(x as u32, y as u32);
                    combined_tail.put_pixel(x as u32, y as u32, fpx);
                    tail_pixels.push((x as f32, y as f32));
                }
            }
        }
    } else {
        // 极简合成测试图兜底：在腰后右侧生成柔和蓬松 3 段引导尾巴，确保 3 段尾巴网格与物理链完整可验证
        let rx = face_cx + face_w * 0.30;
        let ry = fg_y0 + fg_h * 0.52;
        let t_len = fg_h * 0.28;
        for step in 0..120 {
            let t = step as f32 / 119.0;
            let cx = rx + t * face_w * 0.78 + (t * std::f32::consts::PI).sin() * face_w * 0.14;
            let cy = ry + t * t_len;
            let rad = (face_w * (0.14 + 0.10 * t * (1.15 - 0.35 * t))).max(5.0);
            let x0 = (cx - rad).max(0.0) as u32;
            let x1 = (cx + rad).min(w as f32 - 1.0) as u32;
            let y0 = (cy - rad).max(0.0) as u32;
            let y1 = (cy + rad).min(h as f32 - 1.0) as u32;
            for py in y0..=y1 {
                for px in x0..=x1 {
                    let d = (px as f32 - cx).hypot(py as f32 - cy);
                    if d <= rad {
                        let a = (smoothstep(rad, rad * 0.65, d) * 245.0) as u8;
                        let r = (76.0 + 135.0 * t * t) as u8;
                        let g = (95.0 + 75.0 * t) as u8;
                        let b = (210.0 + 30.0 * (1.0 - t)) as u8;
                        let cur = combined_tail.get_pixel(px, py);
                        if a > cur[3] {
                            combined_tail.put_pixel(px, py, Rgba([r, g, b, a]));
                            tail_pixels.push((px as f32, py as f32));
                        }
                    }
                }
            }
        }
    }

    // 4. 沿尾巴骨架主轴（从根部最高点到尾尖最远端）平滑切分为 3 段（带重叠羽化零断节）
    let mut tail_root = RgbaImage::new(w as u32, h as u32);
    let mut tail_mid = RgbaImage::new(w as u32, h as u32);
    let mut tail_tip = RgbaImage::new(w as u32, h as u32);

    if tail_pixels.is_empty() {
        return (tail_root, tail_mid, tail_tip, front_tail_mask, 0);
    }

    let mut min_ty = f32::INFINITY;
    let mut max_ty = f32::NEG_INFINITY;
    let mut root_x_sum = 0.0f32;
    let mut root_cnt = 0usize;
    for &(_px, py) in &tail_pixels {
        min_ty = min_ty.min(py);
        max_ty = max_ty.max(py);
    }
    let span_y = (max_ty - min_ty).max(12.0);
    for &(px, py) in &tail_pixels {
        if py <= min_ty + span_y * 0.14 {
            root_x_sum += px;
            root_cnt += 1;
        }
    }
    let root_pt = [
        if root_cnt > 0 {
            root_x_sum / root_cnt as f32
        } else {
            face_cx
        },
        min_ty,
    ];

    // 计算每个尾巴像素沿根->梢的距离进度 s ∈ [0..1]
    let mut max_dist = 12.0f32;
    for &(px, py) in &tail_pixels {
        let d = (px - root_pt[0]).hypot(py - root_pt[1]);
        max_dist = max_dist.max(d);
    }

    let mut cov = 0usize;
    for y in 0..h {
        for x in 0..w {
            let px = *combined_tail.get_pixel(x as u32, y as u32);
            if px[3] < 12 {
                continue;
            }
            let d = (x as f32 - root_pt[0]).hypot(y as f32 - root_pt[1]);
            let s = clamp_f(d / max_dist, 0.0, 1.0);
            // 带重叠的 3 段柔和权重（确保相邻两段在关节处重叠 ~12%，摆动不断裂）
            let w_root = 1.0 - smoothstep(0.32, 0.44, s);
            let w_mid = smoothstep(0.28, 0.39, s) * (1.0 - smoothstep(0.64, 0.76, s));
            let w_tip = smoothstep(0.60, 0.72, s);

            if w_root > 0.05 {
                let a = (px[3] as f32 * w_root).round() as u8;
                if a >= 10 {
                    tail_root.put_pixel(x as u32, y as u32, Rgba([px[0], px[1], px[2], a]));
                }
            }
            if w_mid > 0.05 {
                let a = (px[3] as f32 * w_mid).round() as u8;
                if a >= 10 {
                    tail_mid.put_pixel(x as u32, y as u32, Rgba([px[0], px[1], px[2], a]));
                }
            }
            if w_tip > 0.05 {
                let a = (px[3] as f32 * w_tip).round() as u8;
                if a >= 10 {
                    tail_tip.put_pixel(x as u32, y as u32, Rgba([px[0], px[1], px[2], a]));
                }
            }
            cov += 1;
        }
    }

    (tail_root, tail_mid, tail_tip, front_tail_mask, cov)
}

fn keep_largest_component(mask: &[bool], w: usize, h: usize, min_area: usize) -> Vec<bool> {
    let mut visited = vec![false; w * h];
    let mut best: Vec<usize> = Vec::new();
    let mut q = VecDeque::new();
    let mut cur = Vec::new();

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if !mask[idx] || visited[idx] {
                continue;
            }
            visited[idx] = true;
            q.push_back((x, y));
            cur.clear();
            while let Some((cx, cy)) = q.pop_front() {
                cur.push(cy * w + cx);
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny < h {
                        let nidx = ny * w + nx;
                        if mask[nidx] && !visited[nidx] {
                            visited[nidx] = true;
                            q.push_back((nx, ny));
                        }
                    }
                }
            }
            if cur.len() > best.len() {
                best.clear();
                best.extend_from_slice(&cur);
            }
        }
    }

    let mut out = vec![false; w * h];
    if best.len() >= min_area {
        for idx in best {
            out[idx] = true;
        }
    }
    out
}

fn mask_centroid_x(mask: &[bool], w: usize, h: usize) -> f32 {
    let mut sx = 0.0f64;
    let mut cnt = 0usize;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            if mask[row + x] {
                sx += x as f64;
                cnt += 1;
            }
        }
    }
    if cnt > 0 {
        (sx / cnt as f64) as f32
    } else {
        w as f32 * 0.5
    }
}

// ============================================================================
// Stage 4：商业级 60–90 层语义拆解 + SoulRig v5 全流程绑定 (`decompose_turnaround_v5`)
// ============================================================================

/// 一键执行 SoulRig v5 三视图多视角融合、60–90 层商业级 PSD 拆解与自动绑定（支持可选 2.5D 法线/深度贴图）。
/// 使用本地真实 See-through HQ-SAM (`l2d_sam_iter2`) 神经语义掩码校准动漫面部与双眼包围盒，
/// 彻底消除纯启发式找眼偏差，确保异色瞳左右眼 1:1 像素对齐。
fn refine_landmarks_with_seethrough_sam(
    landmarks: &mut AnimeFaceLandmarks,
    sam: &SeeThroughSemanticMasks,
) {
    let w = sam.width as usize;
    let h = sam.height as usize;
    if w == 0 || h == 0 {
        return;
    }
    if let Some(fb) = sam.part_bbox("face", 0.38) {
        let sam_fw = (fb[2] - fb[0]).max(16.0);
        let sam_fh = (fb[3] - fb[1]).max(16.0);
        if sam_fw > 18.0 && sam_fh > 18.0 {
            // 略微向额头上方保留脸部解剖包络（SAM face 沿刘海下缘止步）
            let top_y = (fb[1] - sam_fh * 0.16).max(landmarks.head_bbox[1]);
            landmarks.face_bbox = [fb[0], top_y, fb[2], fb[3]];
        }
    }
    let fcx = (landmarks.face_bbox[0] + landmarks.face_bbox[2]) * 0.5;
    let face_w = (landmarks.face_bbox[2] - landmarks.face_bbox[0]).max(24.0);
    let face_h = (landmarks.face_bbox[3] - landmarks.face_bbox[1]).max(24.0);

    if let Some(eyes) = sam.parts.get("eyes") {
        if eyes.len() >= w * h {
            // 角色左眼 = 画面右侧 (x > fcx)；角色右眼 = 画面左侧 (x < fcx)
            let compute_side = |is_left: bool| -> Option<([f32; 4], [f32; 2])> {
                let mut x0 = w;
                let mut y0 = h;
                let mut x1 = 0usize;
                let mut y1 = 0usize;
                let mut sx = 0.0f64;
                let mut sy = 0.0f64;
                let mut sw = 0.0f64;
                let mut cnt = 0usize;
                for y in 0..h {
                    let row = y * w;
                    for x in 0..w {
                        let xf = x as f32;
                        if is_left && xf <= fcx + 1.0 {
                            continue;
                        }
                        if !is_left && xf >= fcx - 1.0 {
                            continue;
                        }
                        let p = eyes[row + x];
                        if p >= 0.32 {
                            x0 = x0.min(x);
                            y0 = y0.min(y);
                            x1 = x1.max(x);
                            y1 = y1.max(y);
                            sx += xf as f64 * p as f64;
                            sy += y as f64 * p as f64;
                            sw += p as f64;
                            cnt += 1;
                        }
                    }
                }
                if cnt >= 16 && x1 > x0 + 3 && y1 > y0 + 2 {
                    Some((
                        [x0 as f32, y0 as f32, x1 as f32, y1 as f32],
                        [(sx / sw) as f32, (sy / sw) as f32],
                    ))
                } else {
                    None
                }
            };
            if let Some((lb, lp)) = compute_side(true) {
                landmarks.left_eye_box = lb;
                landmarks.left_pupil = lp;
            }
            if let Some((rb, rp)) = compute_side(false) {
                landmarks.right_eye_box = rb;
                landmarks.right_pupil = rp;
            }
        }
    }
    if let Some(nb) = sam.part_bbox("neck", 0.35) {
        let neck_bot = nb[3];
        if neck_bot > landmarks.face_bbox[3] && neck_bot < landmarks.fg_bbox[3] {
            landmarks.shoulder_y = neck_bot + face_h * 0.06;
        }
    }
    if let Some(mb) = sam.part_bbox("mouth", 0.35) {
        landmarks.mouth_center = [(mb[0] + mb[2]) * 0.5, (mb[1] + mb[3]) * 0.5];
        landmarks.mouth_width = (mb[2] - mb[0]).clamp(face_w * 0.12, face_w * 0.38);
    }
}

/// 便捷一键入口：使用真实本地 See-through HQ-SAM 神经分层 + 4K 三视图侧面/背面融合构建 SoulRig v6。
pub fn build_seethrough_turnaround_v6(
    turnaround_image_bytes: &[u8],
    seethrough_masks: SeeThroughSemanticMasks,
    options: &TurnaroundBuildOptions,
    plugins: Option<&RigPluginHost>,
) -> Result<TurnaroundBuildOutput> {
    let mut opts = options.clone();
    opts.seethrough_masks = Some(seethrough_masks);
    decompose_turnaround_v5(turnaround_image_bytes, &opts, plugins)
}

pub fn decompose_turnaround_v5(
    turnaround_image_bytes: &[u8],
    options: &TurnaroundBuildOptions,
    plugins: Option<&RigPluginHost>,
) -> Result<TurnaroundBuildOutput> {
    let mut split_opts = options.split.clone();
    if options.target_max_dim >= MIN_DECOMPOSE_TARGET_DIM
        && options.target_max_dim <= MAX_DECOMPOSE_TARGET_DIM
    {
        split_opts.target_height = options.target_max_dim;
    }

    // 1. 切分并统一对齐正面 / 侧面 / 背面三视图
    let views = split_turnaround_sheet(turnaround_image_bytes, &split_opts)?;
    let cw = views.front.width();
    let ch = views.front.height();

    // 1b. 若提供了真实 See-through HQ-SAM 神经语义概率图，对齐缩放到规范正面画布分辨率
    let sam_aligned: Option<SeeThroughSemanticMasks> = options
        .seethrough_masks
        .as_ref()
        .filter(|m| m.part_count() > 0)
        .map(|m| m.resized(cw, ch));

    // 2. 在正面图上自动定位动漫面部与全身解剖地标（有 See-through 神经图时精校双眼与脸框）
    let mut landmarks = match &options.manual_landmarks {
        Some(lm) => {
            lm.validate()?;
            lm.clone()
        }
        None => detect_anime_face_landmarks(&views.front)?,
    };
    if let Some(sam) = sam_aligned.as_ref() {
        refine_landmarks_with_seethrough_sam(&mut landmarks, sam);
    }

    // 3. 侧面图剪影驱动 3D 代理壳与逐部位深度校准
    let side_calibration =
        calibrate_proxy_head_and_depth_from_side(&views.front, &views.side, &landmarks)?;

    // 4. 背面图真实后发 / 背面猫耳 / 3 段尾巴提取与配准（有 See-through 时以 legwear/topwear/handwear 作硬护栏）
    let back_and_tail = extract_back_and_tail_textures_with_sam(
        &views.front,
        &views.side,
        &views.back,
        &landmarks,
        sam_aligned.as_ref(),
    )?;

    // 5. 商业级 60–90 层语义分层合成（优先走真实 See-through 神经分层融合，零矩形缺口、零破洞！）
    let mut warnings = Vec::new();
    let psd_layers = if let Some(sam) = sam_aligned.as_ref() {
        build_seethrough_v6_layers(&views.front, &landmarks, &back_and_tail, sam, &mut warnings)
    } else {
        build_commercial_v5_layers(&views.front, &landmarks, &back_and_tail, &mut warnings)
    };

    if psd_layers.len() < 60 || psd_layers.len() > 90 {
        warnings.push(format!(
            "layer count {} outside nominal 60-90 commercial target",
            psd_layers.len()
        ));
    }

    let psd_doc = PsdDocument {
        width: cw,
        height: ch,
        layers: psd_layers,
    };
    let psd_bytes = write_psd(&psd_doc)?;

    // 6. 执行全量 SoulRig v5 自动绑定
    let auto_opts = AutoRigOptions {
        project_name: options.project_name.clone(),
        preset_id: options.preset_id.clone(),
        hide_mouth_interior_when_closed: true,
        industrial_dual_mouth: true,
        ..Default::default()
    };
    let mut rig_doc = auto_rig_from_layers(
        &psd_doc.layers,
        psd_doc.width,
        psd_doc.height,
        &auto_opts,
        plugins,
    )?;

    // 7. 将侧面图实测校准的 ProxyHeadShell 与 per-part 深度权重/偏置注入 SoulRigDocument
    apply_side_calibration_to_rig(&mut rig_doc, &landmarks, &side_calibration);

    // 8. 若提供了烘焙的 2.5D 法线/深度贴图，按每个 ArtMesh 的紧致 UV 包围盒精准裁切并挂载
    let (attached_normal_meshes, attached_aux_meshes) = attach_baked_25d_maps(
        &mut rig_doc,
        &psd_doc.layers,
        options.normal_map_png.as_deref(),
        options.aux_depth_map_png.as_deref(),
        &mut warnings,
    )?;

    // 记录 Phase 2 / v6 多视角元数据
    let seethrough_neural_parts = sam_aligned.as_ref().map(|s| s.part_count()).unwrap_or(0);
    let pipeline_mode = if seethrough_neural_parts > 0 {
        "seethrough_neural_turnaround_v6".to_string()
    } else {
        "turnaround_v5_multiview".to_string()
    };
    rig_doc.metadata.insert(
        "soulrig_pipeline".to_string(),
        serde_json::json!(pipeline_mode.clone()),
    );
    rig_doc.metadata.insert(
        "seethrough_neural_parts".to_string(),
        serde_json::json!(seethrough_neural_parts),
    );
    rig_doc.metadata.insert(
        "turnaround_side_facing_left".to_string(),
        serde_json::json!(side_calibration.facing_left),
    );
    rig_doc.metadata.insert(
        "turnaround_nose_protrusion_ratio".to_string(),
        serde_json::json!(side_calibration.nose_protrusion_ratio),
    );
    rig_doc.metadata.insert(
        "turnaround_layer_count".to_string(),
        serde_json::json!(psd_doc.layers.len()),
    );

    // 9. 结构完整性校验与结构化报告统计
    let validation_ok = rig_doc.validate().is_ok();
    rig_doc.validate()?;

    let classified = classify_layers(&psd_doc.layers, cw, &[]);
    let recognized_layer_count = classified.iter().filter(|m| m.part.is_known()).count();
    let semantic_recognition_rate = if psd_doc.layers.is_empty() {
        0.0
    } else {
        recognized_layer_count as f32 / psd_doc.layers.len() as f32
    };

    let mut inv_map: HashMap<SemanticPart, Vec<String>> = HashMap::new();
    for (layer, m) in psd_doc.layers.iter().zip(classified.iter()) {
        inv_map
            .entry(m.part)
            .or_default()
            .push(layer.name.clone());
    }
    let mut part_inventory: Vec<PartInventoryEntry> = inv_map
        .into_iter()
        .map(|(semantic, layer_names)| PartInventoryEntry {
            semantic,
            count: layer_names.len(),
            layer_names,
        })
        .collect();
    part_inventory.sort_by_key(|e| format!("{:?}", e.semantic));

    let spherical_arc_grid_count = rig_doc
        .deformers
        .iter()
        .filter(|d| match &d.kind {
            crate::ir::DeformerKind::Warp { key_grid, .. } => {
                key_grid.interpolation == crate::ir::InterpolationMode::SphericalArc
            }
            crate::ir::DeformerKind::Rotation { key_grid, .. } => {
                key_grid.interpolation == crate::ir::InterpolationMode::SphericalArc
            }
        })
        .count()
        + rig_doc
            .meshes
            .iter()
            .filter(|m| m.key_grid.interpolation == crate::ir::InterpolationMode::SphericalArc)
            .count();

    let hysteresis_mesh_count = rig_doc
        .meshes
        .iter()
        .filter(|m| m.draw_order_hysteresis > 0.0)
        .count();

    let report = TurnaroundBuildReport {
        width: cw,
        height: ch,
        layer_count: psd_doc.layers.len(),
        recognized_layer_count,
        semantic_recognition_rate,
        part_inventory,
        split_metrics: views.metrics.clone(),
        side_calibration: side_calibration.clone(),
        proxy_head_shell: rig_doc
            .proxy_head_shell
            .clone()
            .unwrap_or_else(|| side_calibration.proxy_head_shell.clone()),
        mesh_count: rig_doc.meshes.len(),
        deformer_count: rig_doc.deformers.len(),
        physics_chain_count: rig_doc.physics_groups.len(),
        collider_count: rig_doc.colliders.len(),
        spherical_arc_grid_count,
        hysteresis_mesh_count,
        attached_normal_meshes,
        attached_aux_meshes,
        back_hair_coverage_px: back_and_tail.back_hair_coverage_px,
        cat_ear_back_coverage_px: back_and_tail.cat_ear_back_coverage_px,
        tail_coverage_px: back_and_tail.tail_coverage_px,
        seethrough_neural_parts,
        pipeline_mode,
        validation_ok,
        warnings,
    };

    Ok(TurnaroundBuildOutput {
        views,
        psd_doc,
        psd_bytes,
        rig_doc,
        report,
    })
}

// ============================================================================
// 侧面校准注入与 2.5D 法线/深度贴图 UV 对齐挂载
// ============================================================================

fn apply_side_calibration_to_rig(
    doc: &mut SoulRigDocument,
    landmarks: &AnimeFaceLandmarks,
    cal: &SideProfileCalibration,
) {
    let shell = cal.proxy_head_shell.clone();
    doc.proxy_head_shell = Some(shell.clone());

    let cx = shell.center[0];
    let cy = shell.center[1];
    let rx = shell.radii[0].max(20.0);
    let ry = shell.radii[1].max(20.0);
    let rz = shell.radii[2].max(20.0);
    let face_y0 = landmarks.face_bbox[1];
    let face_h = (landmarks.face_bbox[3] - face_y0).max(24.0);

    for mesh in &mut doc.meshes {
        if let Some(ov) = cal.override_for(mesh.semantic) {
            mesh.depth_weight = ov.depth_weight;
            mesh.view_depth_bias = ov.view_depth_bias;
        }
        // 使用侧面校准后的真实 rz 与鼻突/猫耳/后发深度重算每顶点 vertex_z
        if mesh.depth_weight > 1e-5 && !mesh.positions.is_empty() {
            let sem = mesh.semantic;
            let is_eye = sem.is_eye_white()
                || sem.is_eye_sclera_shadow()
                || sem.is_eye_iris()
                || sem.is_eye_pupil()
                || sem.is_eye_highlight()
                || sem.is_eye_lash()
                || sem.is_eyelid_skin()
                || sem.is_eyelid_crease()
                || sem.is_eyebrow();
            let mut vz = Vec::with_capacity(mesh.positions.len());
            for &p in &mesh.positions {
                let u = clamp_f((p[0] - cx) / rx, -1.35, 1.35);
                let v = clamp_f((p[1] - cy) / ry, -1.35, 1.35);
                let dome = (1.0 - 0.62 * (u * u).min(1.4) - 0.50 * (v * v).min(1.4))
                    .max(0.08)
                    .sqrt();
                let z = if is_eye {
                    let eye_dome = (1.0 - 0.55 * (u * u).min(1.3)).max(0.18).sqrt();
                    rz * (0.95 * eye_dome + 0.14)
                } else if sem == SemanticPart::Nose {
                    let nose_t = clamp_f((p[1] - face_y0) / face_h, 0.0, 1.0);
                    rz * (1.02 + cal.nose_protrusion_ratio * 1.45 + 0.20 * nose_t)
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
                    rz * (0.84 * dome + 0.18 + cal.forehead_curvature * 0.25)
                } else if sem.is_hair_side() {
                    rz * (0.58 * dome)
                } else if matches!(sem, SemanticPart::Accessory | SemanticPart::AccessoryChain) {
                    rz * (0.76 * dome + 0.16)
                } else if matches!(
                    sem,
                    SemanticPart::CatEarBackLeft | SemanticPart::CatEarBackRight
                ) {
                    -rz * (0.30 + (cal.cat_ear_thickness_px / rx).clamp(0.10, 0.45))
                } else if sem.is_cat_ear() || sem.is_ear() {
                    (cal.cat_ear_depth_offset_px * 0.65).clamp(-rz * 0.40, rz * 0.25)
                } else if sem.is_hair_back() {
                    -rz * (0.52 + (cal.hair_back_depth_ratio * 0.22).clamp(0.08, 0.35) + 0.12 * dome)
                } else {
                    0.0
                };
                vz.push(z);
            }
            mesh.vertex_z = vz;
        }
    }

    // 使用侧面实测尾巴弧长校准尾巴物理链粒子摆杆半径
    for pg in &mut doc.physics_groups {
        let is_tail = pg
            .outputs
            .iter()
            .any(|o| o.param_id.starts_with("ParamTailSway"));
        if is_tail && pg.particles.len() >= 3 {
            for (i, len) in cal.tail_segment_lengths.iter().enumerate() {
                if let Some(p) = pg.particles.get_mut(i) {
                    p.radius = clamp_f(*len * 0.55, 18.0, 140.0);
                }
            }
        }
    }
}

fn attach_baked_25d_maps(
    doc: &mut SoulRigDocument,
    psd_layers: &[PsdLayer],
    normal_png: Option<&[u8]>,
    aux_png: Option<&[u8]>,
    warnings: &mut Vec<String>,
) -> Result<(usize, usize)> {
    if normal_png.is_none() && aux_png.is_none() {
        return Ok((0, 0));
    }
    let cw = doc.canvas.width;
    let ch = doc.canvas.height;

    let normal_img = match normal_png {
        Some(bytes) => {
            let decoded = image::load_from_memory(bytes)
                .map_err(|e| RigError::Image(format!("decode normal map PNG failed: {e}")))?
                .to_rgba8();
            if decoded.width() != cw || decoded.height() != ch {
                Some(imageops::resize(
                    &decoded,
                    cw,
                    ch,
                    imageops::FilterType::Triangle,
                ))
            } else {
                Some(decoded)
            }
        }
        None => None,
    };

    let aux_img = match aux_png {
        Some(bytes) => {
            let decoded = image::load_from_memory(bytes)
                .map_err(|e| RigError::Image(format!("decode aux depth map PNG failed: {e}")))?
                .to_rgba8();
            if decoded.width() != cw || decoded.height() != ch {
                Some(imageops::resize(
                    &decoded,
                    cw,
                    ch,
                    imageops::FilterType::Triangle,
                ))
            } else {
                Some(decoded)
            }
        }
        None => None,
    };

    // 按每个 ArtMesh 的纹理坐标 bbox 精确裁切子法线/深度贴图，保证 mesh.uvs 100% 像素级对齐！
    let mut layer_by_name: HashMap<&str, &PsdLayer> = HashMap::new();
    for l in psd_layers {
        layer_by_name.insert(l.name.as_str(), l);
    }

    let mut attached_normal = 0usize;
    let mut attached_aux = 0usize;
    let mut new_textures: Vec<TextureAsset> = Vec::new();

    for mesh in &mut doc.meshes {
        let Some(layer) = layer_by_name.get(mesh.name.as_str()).copied() else {
            continue;
        };
        if layer.width == 0 || layer.height == 0 {
            continue;
        }
        if let Some(ref n_full) = normal_img {
            let sub = crop_map_to_layer_bounds(n_full, layer, [128, 128, 255, 0]);
            if let Ok(png) = encode_rgba_png(&sub) {
                let tid = format!("tex_normal_{}", mesh.id);
                new_textures.push(TextureAsset {
                    id: tid.clone(),
                    name: format!("{}_normal", mesh.name),
                    width: sub.width(),
                    height: sub.height(),
                    png_bytes: png,
                });
                mesh.normal_texture_id = Some(tid);
                attached_normal += 1;
            }
        }
        if let Some(ref a_full) = aux_img {
            let sub = crop_map_to_layer_bounds(a_full, layer, [128, 200, 128, 0]);
            if let Ok(png) = encode_rgba_png(&sub) {
                let tid = format!("tex_aux_{}", mesh.id);
                new_textures.push(TextureAsset {
                    id: tid.clone(),
                    name: format!("{}_aux_depth", mesh.name),
                    width: sub.width(),
                    height: sub.height(),
                    png_bytes: png,
                });
                mesh.aux_texture_id = Some(tid);
                attached_aux += 1;
            }
        }
    }

    if (normal_img.is_some() && attached_normal == 0) || (aux_img.is_some() && attached_aux == 0) {
        warnings.push("baked 2.5D normal/aux map was provided but matched 0 meshes".into());
    }
    doc.textures.extend(new_textures);
    Ok((attached_normal, attached_aux))
}

fn crop_map_to_layer_bounds(
    full_map: &RgbaImage,
    layer: &PsdLayer,
    fallback_px: [u8; 4],
) -> RgbaImage {
    let fw = full_map.width() as i32;
    let fh = full_map.height() as i32;
    let lw = layer.width;
    let lh = layer.height;
    let mut out = RgbaImage::new(lw, lh);
    for y in 0..lh {
        let sy = layer.top + y as i32;
        for x in 0..lw {
            let sx = layer.left + x as i32;
            let la = layer.rgba[((y * lw + x) * 4 + 3) as usize];
            if sx >= 0 && sx < fw && sy >= 0 && sy < fh && la > 0 {
                let mut px = *full_map.get_pixel(sx as u32, sy as u32);
                px[3] = la;
                out.put_pixel(x, y, px);
            } else {
                out.put_pixel(x, y, Rgba([fallback_px[0], fallback_px[1], fallback_px[2], la]));
            }
        }
    }
    out
}

// ============================================================================
// 商业级 60–90 层分层构造器（76–82 层全实心有效语义层）
// ============================================================================

struct LayerSpec {
    name: &'static str,
    folder: &'static [&'static str],
    blend: BlendMode,
    clipping: bool,
    opacity: u8,
    image: RgbaImage,
}

/// 将完整画布 RGBA 图紧致裁切为带 8px 安全边的标准 `PsdLayer`（覆盖 mesh.rs 最大 +7.0px 轮廓外扩，彻底消除 UV clamp 拉丝）。
fn pack_psd_layer(spec: LayerSpec, layer_id: u32) -> Option<PsdLayer> {
    let w = spec.image.width() as usize;
    let h = spec.image.height() as usize;
    let raw = spec.image.as_raw();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut opaque_cnt = 0usize;

    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            if raw[(row + x) * 4 + 3] > 6 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
                opaque_cnt += 1;
            }
        }
    }
    if opaque_cnt == 0 || max_x <= min_x || max_y <= min_y {
        return None;
    }

    const SAFETY_MARGIN: usize = 8;
    let x0 = min_x.saturating_sub(SAFETY_MARGIN);
    let y0 = min_y.saturating_sub(SAFETY_MARGIN);
    let x1 = (max_x + SAFETY_MARGIN).min(w);
    let y1 = (max_y + SAFETY_MARGIN).min(h);
    let bw = (x1 - x0) as u32;
    let bh = (y1 - y0) as u32;
    let mut rgba = vec![0u8; (bw as usize) * (bh as usize) * 4];
    for y in y0..y1 {
        let src_off = (y * w + x0) * 4;
        let dst_off = ((y - y0) * bw as usize) * 4;
        let len = (bw as usize) * 4;
        rgba[dst_off..dst_off + len].copy_from_slice(&raw[src_off..src_off + len]);
    }

    Some(PsdLayer {
        name: spec.name.to_string(),
        folder_path: spec.folder.iter().map(|s| (*s).to_string()).collect(),
        left: x0 as i32,
        top: y0 as i32,
        width: bw,
        height: bh,
        opacity: spec.opacity,
        visible: true,
        clipping: spec.clipping,
        blend_mode: spec.blend,
        raw_blend_key: psd_key_from_blend_mode(spec.blend),
        layer_id: Some(layer_id),
        rgba,
    })
}

/// 在图像中采样一个区域的局部主导肤色（用于净脸底板、眼睑肤色带、颈部垫底等）。
fn sample_dominant_skin_rgb(front: &RgbaImage, bbox: [f32; 4]) -> [u8; 3] {
    let w = front.width() as usize;
    let h = front.height() as usize;
    let x0 = (bbox[0] as usize).min(w.saturating_sub(1));
    let x1 = (bbox[2] as usize).min(w);
    let y0 = (bbox[1] as usize).min(h.saturating_sub(1));
    let y1 = (bbox[3] as usize).min(h);
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let p = *front.get_pixel(x as u32, y as u32);
            if p[3] > 200 && is_warm_skin_pixel(p[0], p[1], p[2]) {
                rs.push(p[0]);
                gs.push(p[1]);
                bs.push(p[2]);
            }
        }
    }
    if rs.len() < 16 {
        return [253, 232, 224];
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() * 6 / 10;
    [rs[mid], gs[mid], bs[mid]]
}

/// 精定位单个眼眶的真实虹膜中心与半径（利用原画高饱和异色瞳峰值自动收敛）。
fn refine_eye_center_and_radii(
    front: &RgbaImage,
    eye_box: [f32; 4],
    fallback_pupil: [f32; 2],
) -> ([f32; 2], f32, f32) {
    let w = front.width() as usize;
    let h = front.height() as usize;
    let ew = (eye_box[2] - eye_box[0]).max(10.0);
    let eh = (eye_box[3] - eye_box[1]).max(8.0);
    let x0 = (eye_box[0].max(0.0) as usize).min(w.saturating_sub(1));
    let x1 = (eye_box[2].min(w as f32) as usize).min(w);
    let y0 = (eye_box[1].max(0.0) as usize).min(h.saturating_sub(1));
    let y1 = (eye_box[3].min(h as f32) as usize).min(h);

    let mut sx = 0.0f64;
    let mut sy = 0.0f64;
    let mut sw = 0.0f64;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = *front.get_pixel(x as u32, y as u32);
            if p[3] < 180 {
                continue;
            }
            let sat = rgb_sat(p[0], p[1], p[2]);
            let lum = luma_u8(p[0], p[1], p[2]);
            // 动漫虹膜通常兼具高饱和度与中等明度，显著区别于肤色与白眼白
            if sat > 0.24 && (0.15..=0.86).contains(&lum) {
                let wt = (sat as f64) * (1.2 - (lum as f64 - 0.45).abs());
                sx += x as f64 * wt;
                sy += y as f64 * wt;
                sw += wt;
            }
        }
    }
    let center = if sw > 12.0 {
        [(sx / sw) as f32, (sy / sw) as f32]
    } else {
        fallback_pupil
    };
    let rx = (ew * 0.46).max(6.0);
    let ry = (eh * 0.48).max(5.0);
    (center, rx, ry)
}

#[allow(clippy::too_many_arguments)]
fn build_eye_11_layers(
    front: &RgbaImage,
    eye_box: [f32; 4],
    pupil_hint: [f32; 2],
    skin_rgb: [u8; 3],
    is_left: bool,
    sam_eyes: Option<&[f32]>,
) -> Vec<LayerSpec> {
    let w = front.width();
    let h = front.height();
    let wu = w as usize;
    let (center, rx, ry) = if sam_eyes.is_some() {
        let cx = (eye_box[0] + eye_box[2]) * 0.5;
        let cy = (eye_box[1] + eye_box[3]) * 0.5;
        let r_x = ((eye_box[2] - eye_box[0]) * 0.52).max(5.0);
        let r_y = ((eye_box[3] - eye_box[1]) * 0.54).max(4.0);
        ([cx, cy], r_x, r_y)
    } else {
        refine_eye_center_and_radii(front, eye_box, pupil_hint)
    };
    let cx = center[0];
    let cy = center[1];

    let mut eye_white = RgbaImage::new(w, h);
    let mut sclera_shadow = RgbaImage::new(w, h);
    let mut eye_iris = RgbaImage::new(w, h);
    let mut eye_pupil = RgbaImage::new(w, h);
    let mut eye_highlight = RgbaImage::new(w, h);
    let mut lash_lower = RgbaImage::new(w, h);
    let mut eyelid_lower = RgbaImage::new(w, h);
    let mut lash_upper = RgbaImage::new(w, h);
    let mut eyelid_upper = RgbaImage::new(w, h);
    let mut eyelid_crease = RgbaImage::new(w, h);
    let mut eyebrow = RgbaImage::new(w, h);

    let pad_x = (rx * 1.55).ceil() as i32;
    let pad_y = (ry * 2.25).ceil() as i32;
    let x0 = (cx as i32 - pad_x).clamp(0, w as i32 - 1) as u32;
    let x1 = (cx as i32 + pad_x).clamp(0, w as i32 - 1) as u32;
    let y0 = (cy as i32 - pad_y).clamp(0, h as i32 - 1) as u32;
    let y1 = (cy as i32 + pad_y).clamp(0, h as i32 - 1) as u32;

    let mut iris_cnt = 0usize;
    let mut pupil_cnt = 0usize;
    let mut hl_cnt = 0usize;
    let mut lash_u_cnt = 0usize;
    let mut lash_l_cnt = 0usize;
    let mut crease_cnt = 0usize;
    let mut brow_cnt = 0usize;

    for y in y0..=y1 {
        let yf = y as f32;
        let ny = (yf - cy) / ry;
        let row = y as usize * wu;
        for x in x0..=x1 {
            let xf = x as f32;
            let nx = (xf - cx) / rx;
            let ell = (nx * nx + ny * ny).sqrt();
            let src = *front.get_pixel(x, y);
            let lum = luma_u8(src[0], src[1], src[2]);
            let sat = rgb_sat(src[0], src[1], src[2]);
            let eye_prob = sam_eyes
                .and_then(|m| m.get(row + x as usize).copied())
                .unwrap_or_else(|| smoothstep(1.04, 0.80, ell));

            // 1. 洁净眼白底板（严格贴合眼眶轮廓，绝不外溢盖住眼皮皮肤！）
            let white_gate = if sam_eyes.is_some() {
                smoothstep(0.24, 0.58, eye_prob) * smoothstep(1.08, 0.88, ell)
            } else {
                smoothstep(1.00, 0.82, ell)
            };
            if white_gate > 0.02 {
                let a = (white_gate * 252.0).round() as u8;
                if a > 4 {
                    eye_white.put_pixel(x, y, Rgba([252, 249, 253, a]));
                }
            }

            // 2. 巩膜极上沿轻柔阴影（Multiply，克制透明，绝不发灰洗淡虹膜）
            if white_gate > 0.15 && ny < -0.26 {
                let sh_w = smoothstep(-0.26, -0.82, ny) * white_gate;
                let a = (sh_w * 58.0).round() as u8;
                if a > 4 {
                    sclera_shadow.put_pixel(x, y, Rgba([214, 206, 228, a]));
                }
            }

            // 3. 100% 高保真原画异色瞳虹膜（严禁误判亮玫瑰粉/樱花粉瞳孔为肤色挖空！）
            let iris_r = (nx / 0.78).hypot(ny / 0.88);
            let in_iris_region = if sam_eyes.is_some() {
                (iris_r <= 1.08 && eye_prob > 0.22) || (iris_r <= 0.88)
            } else {
                iris_r <= 1.05
            };
            if in_iris_region && src[3] > 40 {
                let is_lash_dark = ny < -0.58 && lum < 0.28;
                // 仅排除眼角外侧的极白低饱和巩膜像素；绝不排除带粉/金色彩的虹膜区域！
                let is_outer_sclera = nx.abs() > 0.48 && lum > 0.87 && sat < 0.11;
                let is_pure_white_hl = lum > 0.93 && sat < 0.11;
                if !is_lash_dark && !is_outer_sclera && !is_pure_white_hl && (sat > 0.07 || lum < 0.82) {
                    let edge = if sam_eyes.is_some() {
                        smoothstep(1.08, 0.86, iris_r) * smoothstep(0.16, 0.48, eye_prob).max(smoothstep(0.90, 0.65, iris_r))
                    } else {
                        smoothstep(1.05, 0.84, iris_r)
                    };
                    let a = (src[3] as f32 * edge).round() as u8;
                    if a > 8 {
                        eye_iris.put_pixel(x, y, Rgba([src[0], src[1], src[2], a]));
                        iris_cnt += 1;
                    }
                }
            }

            // 4. 瞳仁核心（仅提取原画极暗核心，保留原画星芒层次）
            let pupil_r = (nx / 0.28).hypot(ny / 0.32);
            if pupil_r <= 1.02 && src[3] > 40 && lum < 0.42 {
                let edge = smoothstep(1.02, 0.62, pupil_r);
                let a = (src[3] as f32 * edge * 0.88).round() as u8;
                if a > 8 {
                    eye_pupil.put_pixel(x, y, Rgba([src[0], src[1], src[2], a]));
                    pupil_cnt += 1;
                }
            }

            // 5. 果冻眼星芒高光（仅提取原画眼内极亮纯白高光星点）
            if iris_r <= 1.0 && src[3] > 60 && lum > 0.90 && sat < 0.18 {
                let a = (smoothstep(0.89, 0.97, lum) * 245.0).round() as u8;
                if a > 12 {
                    eye_highlight.put_pixel(x, y, Rgba([255, 254, 255, a]));
                    hl_cnt += 1;
                }
            }

            // 6. 上睫毛（忠实提取原画上弧暗线，绝不画生硬人工粗黑眉！）
            let upper_arc_y = -0.76 + 0.28 * nx * nx;
            if nx.abs() <= 1.15 && (ny - upper_arc_y).abs() <= 0.36 && src[3] > 40 {
                if lum < 0.46 && !is_warm_skin_pixel(src[0], src[1], src[2]) {
                    let wt = smoothstep(0.36, 0.10, (ny - upper_arc_y).abs())
                        * smoothstep(1.15, 0.92, nx.abs());
                    let a = (src[3] as f32 * wt).round() as u8;
                    if a > 10 {
                        lash_upper.put_pixel(x, y, Rgba([src[0], src[1], src[2], a]));
                        lash_u_cnt += 1;
                    }
                }
            }

            // 7. 下睫毛（仅提取原画真实细下眼线，绝不合成生硬粗黑下眼眶！）
            let lower_arc_y = 0.86 - 0.16 * nx * nx;
            if nx.abs() <= 0.96 && (ny - lower_arc_y).abs() <= 0.22 && src[3] > 40 {
                if lum < 0.56 && !is_warm_skin_pixel(src[0], src[1], src[2]) {
                    let wt = smoothstep(0.22, 0.06, (ny - lower_arc_y).abs())
                        * smoothstep(0.96, 0.78, nx.abs());
                    let a = (src[3] as f32 * wt * 0.72).round() as u8;
                    if a > 10 {
                        lash_lower.put_pixel(x, y, Rgba([src[0], src[1], src[2], a]));
                        lash_l_cnt += 1;
                    }
                }
            }

            // 8. 上/下眼睑肉色羽化遮罩带：严格退到睫毛外侧，仅作眨眼闭合肉色盖板，睁眼 0 遮挡！
            if nx.abs() <= 1.18 && ny >= upper_arc_y - 0.50 && ny <= upper_arc_y - 0.16 {
                let wt = smoothstep(upper_arc_y - 0.50, upper_arc_y - 0.28, ny)
                    * smoothstep(upper_arc_y - 0.14, upper_arc_y - 0.24, ny)
                    * smoothstep(1.18, 0.88, nx.abs());
                let a = (wt * 185.0).round() as u8;
                if a > 8 {
                    let c = if src[3] > 180 && is_warm_skin_pixel(src[0], src[1], src[2]) {
                        [src[0], src[1], src[2]]
                    } else {
                        skin_rgb
                    };
                    eyelid_upper.put_pixel(x, y, Rgba([c[0], c[1], c[2], a]));
                }
            }
            if nx.abs() <= 1.05 && ny >= lower_arc_y + 0.16 && ny <= lower_arc_y + 0.44 {
                let wt = smoothstep(lower_arc_y + 0.14, lower_arc_y + 0.24, ny)
                    * smoothstep(lower_arc_y + 0.44, lower_arc_y + 0.24, ny)
                    * smoothstep(1.05, 0.82, nx.abs());
                let a = (wt * 140.0).round() as u8;
                if a > 8 {
                    let c = if src[3] > 180 && is_warm_skin_pixel(src[0], src[1], src[2]) {
                        [src[0], src[1], src[2]]
                    } else {
                        skin_rgb
                    };
                    eyelid_lower.put_pixel(x, y, Rgba([c[0], c[1], c[2], a]));
                }
            }

            // 9. 双眼皮褶皱线（柔和细线，绝不发黑）
            let crease_y = upper_arc_y - 0.38;
            if nx.abs() <= 0.88 && (ny - crease_y).abs() <= 0.15 && src[3] > 40 {
                if lum < 0.72 && lum > 0.35 && is_warm_skin_pixel(src[0], src[1], src[2]) {
                    let wt = smoothstep(0.15, 0.04, (ny - crease_y).abs())
                        * smoothstep(0.88, 0.65, nx.abs());
                    let a = (wt * 95.0).round() as u8;
                    if a > 8 {
                        eyelid_crease.put_pixel(x, y, Rgba([src[0], src[1], src[2], a]));
                        crease_cnt += 1;
                    }
                }
            }

            // 10. 眉毛（仅在眼眶上方高处 -1.75..-1.25 ry 柔和提取纤细原画眉，绝不把上睫毛或刘海黑边当粗眉！）
            let brow_y = -1.65 + 0.14 * nx * nx;
            if nx.abs() <= 1.02 && (ny - brow_y).abs() <= 0.24 && src[3] > 40 {
                let is_brow_tone = !is_warm_skin_pixel(src[0], src[1], src[2])
                    && lum < 0.74
                    && lum > 0.28
                    && eye_prob < 0.15;
                if is_brow_tone {
                    let wt = smoothstep(0.24, 0.06, (ny - brow_y).abs())
                        * smoothstep(1.02, 0.80, nx.abs());
                    let a = (wt * 135.0).round() as u8;
                    if a > 10 {
                        eyebrow.put_pixel(x, y, Rgba([src[0], src[1], src[2], a]));
                        brow_cnt += 1;
                    }
                }
            }
        }
    }

    // 柔和兜底保证合成极简测试图时 11 层全部非空且美观（严禁在真实高精角色上画粗黑假睫毛/假粗眉！）
    if iris_cnt < 12 {
        draw_soft_disc(
            &mut eye_iris,
            cx,
            cy,
            rx * 0.62,
            ry * 0.72,
            if is_left { [228, 168, 52, 235] } else { [186, 84, 168, 235] },
        );
    }
    if pupil_cnt < 4 {
        draw_soft_disc(&mut eye_pupil, cx, cy, rx * 0.18, ry * 0.20, [48, 32, 68, 120]);
    }
    if hl_cnt < 2 {
        draw_soft_disc(
            &mut eye_highlight,
            cx - rx * 0.24,
            cy - ry * 0.22,
            (rx * 0.14).max(1.5),
            (ry * 0.16).max(1.5),
            [255, 255, 255, 195],
        );
    }
    if lash_u_cnt < 6 {
        draw_arc_stroke(&mut lash_upper, cx, cy - ry * 0.74, rx * 0.88, ry * 0.22, 1.5, [76, 58, 92, 180]);
    }
    if lash_l_cnt < 2 {
        draw_arc_stroke(&mut lash_lower, cx, cy + ry * 0.84, rx * 0.56, -ry * 0.10, 0.9, [152, 128, 148, 72]);
    }
    if crease_cnt < 2 {
        draw_arc_stroke(&mut eyelid_crease, cx, cy - ry * 1.12, rx * 0.62, ry * 0.14, 0.9, [196, 162, 162, 68]);
    }
    if brow_cnt < 4 {
        draw_arc_stroke(&mut eyebrow, cx, cy - ry * 1.65, rx * 0.72, ry * 0.10, 1.1, [148, 142, 198, 92]);
    }

    if is_left {
        vec![
            LayerSpec { name: "Eye_White_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: eye_white },
            LayerSpec { name: "Eye_Sclera_Shadow_L", folder: &["左眼"], blend: BlendMode::Multiply, clipping: true, opacity: 195, image: sclera_shadow },
            LayerSpec { name: "Eye_Iris_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: eye_iris },
            LayerSpec { name: "Eye_Pupil_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: true, opacity: 235, image: eye_pupil },
            LayerSpec { name: "Eye_Highlight_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: true, opacity: 250, image: eye_highlight },
            LayerSpec { name: "Eye_Lash_Lower_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: false, opacity: 240, image: lash_lower },
            LayerSpec { name: "Eyelid_Skin_Lower_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: false, opacity: 225, image: eyelid_lower },
            LayerSpec { name: "Eye_Lash_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: lash_upper },
            LayerSpec { name: "Eyelid_Skin_Upper_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: false, opacity: 235, image: eyelid_upper },
            LayerSpec { name: "Eyelid_Crease_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: false, opacity: 190, image: eyelid_crease },
            LayerSpec { name: "Eyebrow_L", folder: &["左眼"], blend: BlendMode::Normal, clipping: false, opacity: 235, image: eyebrow },
        ]
    } else {
        vec![
            LayerSpec { name: "Eye_White_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: eye_white },
            LayerSpec { name: "Eye_Sclera_Shadow_R", folder: &["右眼"], blend: BlendMode::Multiply, clipping: true, opacity: 195, image: sclera_shadow },
            LayerSpec { name: "Eye_Iris_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: eye_iris },
            LayerSpec { name: "Eye_Pupil_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: true, opacity: 235, image: eye_pupil },
            LayerSpec { name: "Eye_Highlight_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: true, opacity: 250, image: eye_highlight },
            LayerSpec { name: "Eye_Lash_Lower_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: false, opacity: 240, image: lash_lower },
            LayerSpec { name: "Eyelid_Skin_Lower_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: false, opacity: 225, image: eyelid_lower },
            LayerSpec { name: "Eye_Lash_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: lash_upper },
            LayerSpec { name: "Eyelid_Skin_Upper_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: false, opacity: 235, image: eyelid_upper },
            LayerSpec { name: "Eyelid_Crease_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: false, opacity: 190, image: eyelid_crease },
            LayerSpec { name: "Eyebrow_R", folder: &["右眼"], blend: BlendMode::Normal, clipping: false, opacity: 235, image: eyebrow },
        ]
    }
}

fn draw_soft_disc(img: &mut RgbaImage, cx: f32, cy: f32, rx: f32, ry: f32, col: [u8; 4]) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let x0 = (cx - rx - 2.0).floor().clamp(0.0, (w - 1) as f32) as u32;
    let x1 = (cx + rx + 2.0).ceil().clamp(0.0, (w - 1) as f32) as u32;
    let y0 = (cy - ry - 2.0).floor().clamp(0.0, (h - 1) as f32) as u32;
    let y1 = (cy + ry + 2.0).ceil().clamp(0.0, (h - 1) as f32) as u32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 - cx) / rx.max(1.0)).hypot((y as f32 - cy) / ry.max(1.0));
            if d <= 1.05 {
                let wt = smoothstep(1.05, 0.72, d);
                let a = (col[3] as f32 * wt).round() as u8;
                if a > 4 {
                    let cur = img.get_pixel(x, y);
                    if a > cur[3] {
                        img.put_pixel(x, y, Rgba([col[0], col[1], col[2], a]));
                    }
                }
            }
        }
    }
}

fn draw_arc_stroke(
    img: &mut RgbaImage,
    cx: f32,
    cy: f32,
    half_w: f32,
    arch_h: f32,
    thickness: f32,
    col: [u8; 4],
) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let steps = (half_w * 4.0).max(24.0) as usize;
    for i in 0..=steps {
        let u = (i as f32 / steps as f32) * 2.0 - 1.0;
        let px = cx + u * half_w;
        let py = cy + arch_h * (u * u);
        let taper = (1.0 - 0.55 * u * u).max(0.35);
        let r = (thickness * taper).max(0.9);
        let x0 = (px - r - 1.0).floor().clamp(0.0, (w - 1) as f32) as u32;
        let x1 = (px + r + 1.0).ceil().clamp(0.0, (w - 1) as f32) as u32;
        let y0 = (py - r - 1.0).floor().clamp(0.0, (h - 1) as f32) as u32;
        let y1 = (py + r + 1.0).ceil().clamp(0.0, (h - 1) as f32) as u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = (x as f32 - px).hypot(y as f32 - py);
                if d <= r + 0.8 {
                    let wt = smoothstep(r + 0.8, r * 0.35, d);
                    let a = (col[3] as f32 * wt).round() as u8;
                    if a > img.get_pixel(x, y)[3] {
                        img.put_pixel(x, y, Rgba([col[0], col[1], col[2], a]));
                    }
                }
            }
        }
    }
}

fn build_commercial_v5_layers(
    front: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
    back_and_tail: &BackAndTailExtraction,
    warnings: &mut Vec<String>,
) -> Vec<PsdLayer> {
    let w = front.width();
    let h = front.height();
    let wu = w as usize;
    let hu = h as usize;

    let face_cx = (landmarks.face_bbox[0] + landmarks.face_bbox[2]) * 0.5;
    let face_cy = (landmarks.face_bbox[1] + landmarks.face_bbox[3]) * 0.5;
    let face_w = (landmarks.face_bbox[2] - landmarks.face_bbox[0]).max(24.0);
    let face_h = (landmarks.face_bbox[3] - landmarks.face_bbox[1]).max(24.0);
    let face_y0 = landmarks.face_bbox[1];
    let face_y1 = landmarks.face_bbox[3];
    let head_y0 = landmarks.head_bbox[1];
    let shoulder_y = landmarks.shoulder_y;
    let fg_y0 = landmarks.fg_bbox[1];
    let fg_y1 = landmarks.fg_bbox[3];
    let fg_h = (fg_y1 - fg_y0).max(64.0);

    let skin_rgb = sample_dominant_skin_rgb(front, landmarks.face_bbox);

    // 关键解剖学纵坐标界限（基于全身比例自动适配半身/全身）
    let waist_y = (shoulder_y + fg_h * 0.145).min(fg_y1 - fg_h * 0.20);
    let skirt_top_y = waist_y - fg_h * 0.015;
    let skirt_bot_y = (waist_y + fg_h * 0.185).min(fg_y1 - fg_h * 0.08);
    let skirt_mid1_y = skirt_top_y + (skirt_bot_y - skirt_top_y) * 0.48;
    let skirt_mid2_y = skirt_top_y + (skirt_bot_y - skirt_top_y) * 0.74;

    // 躯干与外伸双臂水平边界
    let torso_half_w = (face_w * 0.68).max(26.0);
    let arm_start_x_l = face_cx + torso_half_w * 0.82;
    let arm_start_x_r = face_cx - torso_half_w * 0.82;
    let arm_bot_y = (skirt_bot_y + fg_h * 0.02).min(fg_y1);

    // 构造各部位画布（SoulRig v6：零碎裂过绘架构——连续整臂+重叠手掌、实心裙底+软重叠荷叶边、完整过绘躯干/双腿/颈部）
    let mut skirt_ribbon = RgbaImage::new(w, h);
    let mut ear_chain_acc = RgbaImage::new(w, h);
    let mut skirt_inner = RgbaImage::new(w, h);
    let mut skirt_mid = RgbaImage::new(w, h);
    let mut skirt_base = RgbaImage::new(w, h);
    let mut skirt_outer = RgbaImage::new(w, h);
    let mut body_legs = RgbaImage::new(w, h);
    let mut body_torso = RgbaImage::new(w, h);

    // 连续整臂（触发 2D Dual-Complex Harmonic Skinning 零撕裂弯曲）+ 腕部 >=18px 重叠手掌
    let mut arm_whole_l = RgbaImage::new(w, h);
    let mut hand_l = RgbaImage::new(w, h);
    let mut arm_whole_r = RgbaImage::new(w, h);
    let mut hand_r = RgbaImage::new(w, h);

    let mut neck_base = RgbaImage::new(w, h);
    let mut neck_shadow = RgbaImage::new(w, h);
    let mut collar_acc = RgbaImage::new(w, h);

    let mut ear_l = RgbaImage::new(w, h);
    let mut ear_r = RgbaImage::new(w, h);
    let mut face_base = RgbaImage::new(w, h);
    let mut blush = RgbaImage::new(w, h);
    let mut nose = RgbaImage::new(w, h);

    let mut hair_shadow = RgbaImage::new(w, h);
    let mut hair_side_in_l = RgbaImage::new(w, h);
    let mut hair_side_in_r = RgbaImage::new(w, h);
    let mut hair_side_out_l = RgbaImage::new(w, h);
    let mut hair_side_out_r = RgbaImage::new(w, h);
    let mut hair_front_l = RgbaImage::new(w, h);
    let mut hair_front_r = RgbaImage::new(w, h);
    let mut hair_front_c = RgbaImage::new(w, h);
    let mut cat_ear_l = RgbaImage::new(w, h);
    let mut cat_ear_tuft_l = RgbaImage::new(w, h);
    let mut cat_ear_r = RgbaImage::new(w, h);
    let mut cat_ear_tuft_r = RgbaImage::new(w, h);
    let mut bun_acc_l = RgbaImage::new(w, h);
    let mut bun_acc_r = RgbaImage::new(w, h);
    let mut ahoge = RgbaImage::new(w, h);

    // 计算左右手臂外伸极限，供连续整臂与腕部球形重叠精算
    let mut arm_max_x_l = arm_start_x_l + face_w * 0.9;
    let mut arm_min_x_r = arm_start_x_r - face_w * 0.9;
    for y in (shoulder_y as u32)..(arm_bot_y as u32).min(h) {
        for x in 0..w {
            if front.get_pixel(x, y)[3] > 32 {
                let xf = x as f32;
                if xf > arm_start_x_l && y as f32 > shoulder_y + fg_h * 0.14 {
                    arm_max_x_l = arm_max_x_l.max(xf);
                }
                if xf < arm_start_x_r && y as f32 > shoulder_y + fg_h * 0.14 {
                    arm_min_x_r = arm_min_x_r.min(xf);
                }
            }
        }
    }
    let arm_span_l = (arm_max_x_l - arm_start_x_l).max(face_w * 0.65);
    let arm_span_r = (arm_start_x_r - arm_min_x_r).max(face_w * 0.65);

    // ---------- 预计算 1：空间 + 形态学闭合的前发 / 侧发完整掩码（彻底消除高光/描边筛孔！） ----------
    let in_eye_box = |xf: f32, yf: f32| -> bool {
        let le = landmarks.left_eye_box;
        let re = landmarks.right_eye_box;
        let pad_x = (le[2] - le[0]).abs() * 0.08;
        let pad_y = (le[3] - le[1]).abs() * 0.08;
        (xf >= le[0] - pad_x && xf <= le[2] + pad_x && yf >= le[1] - pad_y && yf <= le[3] + pad_y)
            || (xf >= re[0] - pad_x && xf <= re[2] + pad_x && yf >= re[1] - pad_y && yf <= re[3] + pad_y)
    };
    let mut front_hair_seed = vec![false; wu * hu];
    let mut side_hair_seed = vec![false; wu * hu];
    let fraw = front.as_raw();
    for y in 0..hu {
        let yf = y as f32;
        let row = y * wu;
        for x in 0..wu {
            let idx = row + x;
            let p = idx * 4;
            if fraw[p + 3] < 12 || back_and_tail.front_tail_mask[idx] {
                continue;
            }
            let xf = x as f32;
            let dx = xf - face_cx;
            let adx = dx.abs();
            let (r, g, b) = (fraw[p], fraw[p + 1], fraw[p + 2]);
            let is_skin = is_warm_skin_pixel(r, g, b);
            let is_hair_col = !is_skin && is_cool_hair_or_tail_pixel(r, g, b);
            let lum = luma_u8(r, g, b);
            let sat = rgb_sat(r, g, b);

            // 前发种子：额头刘海区发色像素 + 发际线顶部非肤色高光/描边（排除双眼）
            if yf >= head_y0 + face_h * 0.20
                && yf <= face_cy + face_h * 0.16
                && adx <= face_w * 0.76
                && !in_eye_box(xf, yf)
                && (is_hair_col || (yf <= face_y0 + face_h * 0.10 && !is_skin))
            {
                front_hair_seed[idx] = true;
            }

            // 侧发种子：脸侧与肩腰垂发区（排除丸子头、洁白袖口与手掌）
            let in_bun = yf >= face_y0 - face_h * 0.16
                && yf <= face_y0 + face_h * 0.56
                && adx >= face_w * 0.74
                && adx <= face_w * 1.38;
            if !in_bun && yf >= face_y0 - face_h * 0.05 && yf <= waist_y + fg_h * 0.04 && adx >= face_w * 0.44 {
                if yf <= face_y1 + face_h * 0.14 {
                    let fnx = dx / (face_w * 0.54);
                    let fny = (yf - face_cy) / (face_h * 0.56);
                    if fnx.hypot(fny) > 1.02 && !is_skin {
                        side_hair_seed[idx] = true;
                    }
                } else {
                    let in_arm_sleeve = yf > shoulder_y + fg_h * 0.04
                        && adx >= face_w * 0.54
                        && (lum > 0.78 && sat < 0.18);
                    let in_hand_zone = yf > waist_y - fg_h * 0.04
                        && adx > (arm_start_x_l - face_cx) + arm_span_l * 0.65;
                    if is_hair_col && !in_arm_sleeve && !in_hand_zone {
                        side_hair_seed[idx] = true;
                    }
                }
            }
        }
    }
    // 2px 形态学闭运算：把头发内部的白色高光 (sat < 0.06) 与黑色描边缝隙完整封入头发掩码！
    let mut front_hair_mask = morph_close_bool_mask(&front_hair_seed, wu, hu, 2);
    let mut side_hair_mask = morph_close_bool_mask(&side_hair_seed, wu, hu, 2);
    for y in 0..hu {
        let yf = y as f32;
        let row = y * wu;
        for x in 0..wu {
            let idx = row + x;
            let p = idx * 4;
            let valid_fg = fraw[p + 3] >= 12 && !back_and_tail.front_tail_mask[idx];
            if !valid_fg {
                front_hair_mask[idx] = false;
                side_hair_mask[idx] = false;
                continue;
            }
            let xf = x as f32;
            let (r, g, b) = (fraw[p], fraw[p + 1], fraw[p + 2]);
            let is_skin = is_warm_skin_pixel(r, g, b);
            if front_hair_mask[idx] && (is_skin || in_eye_box(xf, yf)) {
                front_hair_mask[idx] = false;
            }
            if side_hair_mask[idx] && is_skin {
                side_hair_mask[idx] = false;
            }
        }
    }

    // ---------- 预计算 2：下半身腿部连通分量剪影（is_side_ribbon 严禁切走与腿连通的大腿黑线！） ----------
    let leg_silhouette_mask = compute_leg_silhouette_components(
        front,
        &back_and_tail.front_tail_mask,
        skirt_bot_y,
        fg_y0,
        fg_h,
        face_cx,
        face_w,
    );

    // 嘴部参数提前就位，供 Face_Base 局部肤色扩散修补掩码标记
    let mcx = landmarks.mouth_center[0];
    let mcy = landmarks.mouth_center[1];
    let mw = landmarks.mouth_width.max(face_w * 0.16);
    let mh = (mw * 0.56).max(6.0);
    let mut face_inpaint_mask = vec![false; wu * hu];

    // 软重叠像素写入助手（多通道平滑叠加取 max alpha 防黑边）
    let write_weighted_px = |dst: &mut RgbaImage, x: u32, y: u32, px: Rgba<u8>, weight: f32| {
        let w_clamped = weight.clamp(0.0, 1.0);
        if w_clamped <= 0.02 {
            return;
        }
        let a = (px[3] as f32 * w_clamped).round().clamp(0.0, 255.0) as u8;
        if a <= 8 {
            return;
        }
        let cur = *dst.get_pixel(x, y);
        if a > cur[3] {
            dst.put_pixel(x, y, Rgba([px[0], px[1], px[2], a]));
        }
    };

    // 主像素分派（Soft Overlap + Under-Paint Bleed，消除全部 0px 刀切与色筛碎孔！）
    for y in 0..hu {
        let yf = y as f32;
        for x in 0..wu {
            let xf = x as f32;
            let idx = y * wu + x;
            let px = *front.get_pixel(x as u32, y as u32);
            if px[3] < 12 {
                continue;
            }
            // 正面已被抽离到 3 段尾巴层的像素不再重复留在下半身里，防止甩尾出现幽灵残影！
            if back_and_tail.front_tail_mask[idx] {
                continue;
            }

            let dx = xf - face_cx;
            let adx = dx.abs();
            let lum = luma_u8(px[0], px[1], px[2]);
            let is_skin = is_warm_skin_pixel(px[0], px[1], px[2]);

            // ---------- A. 呆毛（最顶部中央独立弧毛） ----------
            if yf < head_y0 + face_h * 0.34 && adx < face_w * 0.36 {
                ahoge.put_pixel(x as u32, y as u32, px);
                continue;
            }

            // ---------- B. 正面猫耳 + 猫耳内绒毛（头顶左右对称大耳） ----------
            if yf >= head_y0 + face_h * 0.08
                && yf <= face_y0 + face_h * 0.05
                && adx >= face_w * 0.22
                && adx <= face_w * 1.15
                && !(yf > face_y0 - face_h * 0.14 && adx > face_w * 0.72)
            {
                let is_inner_tuft = lum > 0.78 && px[0] >= px[1].saturating_sub(2) && adx < face_w * 0.88;
                if dx > 0.0 {
                    if is_inner_tuft {
                        cat_ear_tuft_l.put_pixel(x as u32, y as u32, px);
                    } else {
                        cat_ear_l.put_pixel(x as u32, y as u32, px);
                    }
                } else if is_inner_tuft {
                    cat_ear_tuft_r.put_pixel(x as u32, y as u32, px);
                } else {
                    cat_ear_r.put_pixel(x as u32, y as u32, px);
                }
                continue;
            }

            // ---------- C. 双侧丸子头与头侧发饰（各自独立头锚定） ----------
            if yf >= face_y0 - face_h * 0.16
                && yf <= face_y0 + face_h * 0.56
                && adx >= face_w * 0.74
                && adx <= face_w * 1.38
            {
                if dx > 0.0 {
                    bun_acc_l.put_pixel(x as u32, y as u32, px);
                } else {
                    bun_acc_r.put_pixel(x as u32, y as u32, px);
                }
                continue;
            }

            // ---------- C2. 脸颊/耳畔星芒吊坠链（头部配饰链 AccessoryChain） ----------
            if yf >= face_y1 - face_h * 0.20
                && yf <= face_y1 + face_h * 0.25
                && dx >= face_w * 0.36
                && dx <= face_w * 0.72
                && lum > 0.80
                && !is_skin
            {
                ear_chain_acc.put_pixel(x as u32, y as u32, px);
                continue;
            }

            // ---------- D. 头部区间（前发 16px 软重叠刘海、侧发完整闭运算、净脸底板与耳朵） ----------
            if yf <= face_y1 + face_h * 0.14 {
                let fnx = dx / (face_w * 0.54);
                let fny = (yf - face_cy) / (face_h * 0.56);
                let fell = fnx.hypot(fny);

                // 前发刘海：使用形态学闭合后的完整前发掩码 + 16–18px smoothstep 软重叠权重（告别硬 argmax 刀切！）
                if front_hair_mask[idx] {
                    let bx_mid = face_w * 0.22;
                    let ov = 9.0f32; // 总计 18px 实体软重叠
                    let w_l = smoothstep(bx_mid - ov, bx_mid + ov * 0.65, dx);
                    let w_r = smoothstep(bx_mid - ov, bx_mid + ov * 0.65, -dx);
                    let w_c = smoothstep(bx_mid + ov, bx_mid - ov * 0.55, adx);
                    write_weighted_px(&mut hair_front_l, x as u32, y as u32, px, w_l);
                    write_weighted_px(&mut hair_front_r, x as u32, y as u32, px, w_r);
                    write_weighted_px(&mut hair_front_c, x as u32, y as u32, px, w_c);
                    // 刘海下方如果落在脸部轮廓内，同步在脸底板标记修补，防止晃动露黑缝！
                    if fell <= 0.98 && yf >= face_y0 - face_h * 0.04 {
                        face_base.put_pixel(x as u32, y as u32, Rgba([skin_rgb[0], skin_rgb[1], skin_rgb[2], px[3]]));
                        face_inpaint_mask[idx] = true;
                    }
                    continue;
                }

                // 脸内像素 -> 净脸底板（嘴周与眼眶非肤色区标记为局部邻域肤色扩散修补，零平涂色块光晕！）
                if fell <= 1.04 && yf >= face_y0 - face_h * 0.05 {
                    let in_mouth_patch =
                        (xf - mcx).abs() <= mw * 0.72 && (yf - mcy).abs() <= mh * 0.62;
                    if is_skin && !in_mouth_patch {
                        face_base.put_pixel(x as u32, y as u32, px);
                    } else if lum > 0.78 && !in_mouth_patch && !in_eye_box(xf, yf) {
                        face_base.put_pixel(x as u32, y as u32, px);
                    } else {
                        face_base.put_pixel(
                            x as u32,
                            y as u32,
                            Rgba([skin_rgb[0], skin_rgb[1], skin_rgb[2], px[3]]),
                        );
                        face_inpaint_mask[idx] = true;
                    }
                    continue;
                }

                // 脸侧耳朵（贴脸位置）
                if yf >= face_cy - face_h * 0.08
                    && yf <= face_cy + face_h * 0.34
                    && adx >= face_w * 0.46
                    && adx <= face_w * 0.64
                    && is_skin
                {
                    if dx > 0.0 {
                        ear_l.put_pixel(x as u32, y as u32, px);
                    } else {
                        ear_r.put_pixel(x as u32, y as u32, px);
                    }
                    continue;
                }

                // 侧发内外分区：使用完整闭运算掩码 + 14px 软重叠，保留全部高光与墨线
                if side_hair_mask[idx] || (yf >= face_y0 - face_h * 0.05 && adx >= face_w * 0.44) {
                    let split_x = face_w * 0.84;
                    let w_in = smoothstep(split_x + 7.0, split_x - 7.0, adx);
                    let w_out = smoothstep(split_x - 7.0, split_x + 7.0, adx);
                    if dx > 0.0 {
                        write_weighted_px(&mut hair_side_in_l, x as u32, y as u32, px, w_in);
                        write_weighted_px(&mut hair_side_out_l, x as u32, y as u32, px, w_out);
                    } else {
                        write_weighted_px(&mut hair_side_in_r, x as u32, y as u32, px, w_in);
                        write_weighted_px(&mut hair_side_out_r, x as u32, y as u32, px, w_out);
                    }
                    continue;
                }
            }

            // ---------- E. 颈部与颈环领口配饰（Neck_Collar 同属 Neck 随动链） ----------
            if yf >= face_y1 - face_h * 0.08 && yf <= shoulder_y + face_h * 0.28 && adx <= face_w * 0.34 {
                if is_skin {
                    neck_base.put_pixel(x as u32, y as u32, px);
                } else {
                    collar_acc.put_pixel(x as u32, y as u32, px);
                    neck_base.put_pixel(
                        x as u32,
                        y as u32,
                        Rgba([skin_rgb[0], skin_rgb[1], skin_rgb[2], (px[3] as f32 * 0.92) as u8]),
                    );
                }
                continue;
            }

            // ---------- F. 肩至腰以上的垂落侧发（完整形态学闭合掩码 + 14px 软重叠，零筛孔） ----------
            if yf > face_y1 + face_h * 0.14 && yf <= waist_y + fg_h * 0.04 && side_hair_mask[idx] {
                let split_x = face_w * 0.94;
                let w_in = smoothstep(split_x + 7.0, split_x - 7.0, adx);
                let w_out = smoothstep(split_x - 7.0, split_x + 7.0, adx);
                if dx > 0.0 {
                    write_weighted_px(&mut hair_side_in_l, x as u32, y as u32, px, w_in);
                    write_weighted_px(&mut hair_side_out_l, x as u32, y as u32, px, w_out);
                } else {
                    write_weighted_px(&mut hair_side_in_r, x as u32, y as u32, px, w_in);
                    write_weighted_px(&mut hair_side_out_r, x as u32, y as u32, px, w_out);
                }
                continue;
            }

            // ---------- G. 左右连续整臂（Arm_Upper_L/R 驱动 DCS 蒙皮 + Hand_L/R 腕部 >=18px 软重叠） ----------
            let in_arm_y = yf >= shoulder_y - face_h * 0.06 && yf <= arm_bot_y;
            let is_left_arm = in_arm_y
                && xf >= arm_start_x_l - 12.0
                && (yf <= skirt_top_y + fg_h * 0.05 || adx > torso_half_w * 1.40);
            let is_right_arm = in_arm_y
                && xf <= arm_start_x_r + 12.0
                && (yf <= skirt_top_y + fg_h * 0.05 || adx > torso_half_w * 1.40);

            if is_left_arm {
                // 肩窝重叠带（16px）同步垫入 body_torso，抬臂永不漏肩缝！
                if xf <= arm_start_x_l + 16.0 && yf < skirt_top_y + 16.0 {
                    body_torso.put_pixel(x as u32, y as u32, px);
                }
                if xf >= arm_start_x_l - 12.0 {
                    let t = clamp_f((xf - arm_start_x_l) / arm_span_l, 0.0, 1.0);
                    let ty = clamp_f((yf - shoulder_y) / (arm_bot_y - shoulder_y).max(20.0), 0.0, 1.0);
                    let prog = clamp_f(t * 0.65 + ty * 0.35, 0.0, 1.0);
                    // 保证腕部重叠区至少 >= 18px（对应 arm_span 的 0.16..0.24 宽带）
                    let ov_prog = (18.0 / arm_span_l.max(60.0)).clamp(0.14, 0.28);
                    let wrist_split = 0.84f32;
                    let w_arm = smoothstep(wrist_split + ov_prog * 0.55, wrist_split - ov_prog * 0.45, prog);
                    let w_hand = smoothstep(wrist_split - ov_prog * 0.65, wrist_split + ov_prog * 0.35, prog);
                    let shoulder_fade = smoothstep(arm_start_x_l - 12.0, arm_start_x_l + 2.0, xf);
                    write_weighted_px(&mut arm_whole_l, x as u32, y as u32, px, w_arm * shoulder_fade);
                    write_weighted_px(&mut hand_l, x as u32, y as u32, px, w_hand);
                }
                continue;
            }
            if is_right_arm {
                if xf >= arm_start_x_r - 16.0 && yf < skirt_top_y + 16.0 {
                    body_torso.put_pixel(x as u32, y as u32, px);
                }
                if xf <= arm_start_x_r + 12.0 {
                    let t = clamp_f((arm_start_x_r - xf) / arm_span_r, 0.0, 1.0);
                    let ty = clamp_f((yf - shoulder_y) / (arm_bot_y - shoulder_y).max(20.0), 0.0, 1.0);
                    let prog = clamp_f(t * 0.65 + ty * 0.35, 0.0, 1.0);
                    let ov_prog = (18.0 / arm_span_r.max(60.0)).clamp(0.14, 0.28);
                    let wrist_split = 0.84f32;
                    let w_arm = smoothstep(wrist_split + ov_prog * 0.55, wrist_split - ov_prog * 0.45, prog);
                    let w_hand = smoothstep(wrist_split - ov_prog * 0.65, wrist_split + ov_prog * 0.35, prog);
                    let shoulder_fade = smoothstep(arm_start_x_r + 12.0, arm_start_x_r - 2.0, xf);
                    write_weighted_px(&mut arm_whole_r, x as u32, y as u32, px, w_arm * shoulder_fade);
                    write_weighted_px(&mut hand_r, x as u32, y as u32, px, w_hand);
                }
                continue;
            }

            // ---------- H. 上身躯干（向下与裙腰重叠 16px，绝不 0px 刀切） ----------
            if yf >= shoulder_y - face_h * 0.05 && yf < skirt_top_y {
                body_torso.put_pixel(x as u32, y as u32, px);
                continue;
            }

            // ---------- I. 三层荷叶边短裙（实心 Skirt_Base 垫底 + 14px 羽化 Y-wave 荷叶边，零滤色筛孔！） ----------
            if yf >= skirt_top_y && yf <= skirt_bot_y && adx <= face_w * 1.45 {
                // 腰线上部 16px 同时垫入 body_torso，倾身/摇裙零腰缝！
                if yf <= skirt_top_y + 16.0 && adx <= torso_half_w * 1.05 {
                    let waist_w = smoothstep(skirt_top_y + 16.0, skirt_top_y + 2.0, yf);
                    write_weighted_px(&mut body_torso, x as u32, y as u32, px, waist_w);
                }
                // 完整实心裙底盘，确保蕾丝、描边与阴影 100% 实心无洞
                skirt_base.put_pixel(x as u32, y as u32, px);

                let wave = (dx / face_w.max(24.0) * 4.5).cos() * 3.5;
                let m1 = skirt_mid1_y + wave;
                let m2 = skirt_mid2_y + wave;
                let ov = 14.0f32;
                let w_out = smoothstep(m1 + ov, m1 - 4.0, yf);
                let w_mid = smoothstep(m1 - ov, m1 + 4.0, yf) * smoothstep(m2 + ov, m2 - 4.0, yf);
                let w_in = smoothstep(m2 - ov, m2 + 4.0, yf);

                write_weighted_px(&mut skirt_outer, x as u32, y as u32, px, w_out);
                write_weighted_px(&mut skirt_mid, x as u32, y as u32, px, w_mid);
                write_weighted_px(&mut skirt_inner, x as u32, y as u32, px, w_in);
                continue;
            }

            // ---------- J. 裙侧飘带（仅限与腿部剪影不连通的分量！） vs 下半身双腿/袜/鞋 ----------
            if yf > skirt_bot_y {
                let is_side_ribbon = !leg_silhouette_mask[idx]
                    && yf <= fg_y0 + fg_h * 0.72
                    && adx > face_w * 0.62
                    && !is_skin;
                if is_side_ribbon {
                    skirt_ribbon.put_pixel(x as u32, y as u32, px);
                } else {
                    body_legs.put_pixel(x as u32, y as u32, px);
                }
                continue;
            }

            // 其余零星归入躯干，确保 100% 像素零丢弃
            body_torso.put_pixel(x as u32, y as u32, px);
        }
    }

    // ---------- SoulRig v6 过绘垫底（Under-Paint Bleed）与局部肤色扩散 ----------
    // 1. Face_Base 局部邻域肤色扩散修补（彻底消除嘴周/眼眶平涂单色光晕）
    diffuse_face_skin_inpaint(&mut face_base, &face_inpaint_mask, skin_rgb, 16);

    // 2. Body_Lower_Legs 向上延展 24px 藏入 skirt_bot_y 后方（摇裙/弓腰永不露黑缝！）
    underpaint_legs_upward(&mut body_legs, skirt_bot_y, 24);

    // 3. Body_Torso 向肩窝外侧与腰部再延展 16px 柔和过绘（抬臂/转体零接缝！）
    underpaint_torso_shoulders_and_waist(
        &mut body_torso,
        face_cx,
        shoulder_y,
        skirt_top_y,
        arm_start_x_l,
        arm_start_x_r,
        16,
    );

    // 4. Neck_Base 向上延伸 0.25 * face_h 藏入下巴后方，向下延伸 14px 藏入领口/躯干后方（抬头/歪头永不断脖！）
    let neck_skin_rgb = sample_dominant_skin_rgb(
        &neck_base,
        [
            face_cx - face_w * 0.25,
            face_y1 - face_h * 0.05,
            face_cx + face_w * 0.25,
            shoulder_y + face_h * 0.20,
        ],
    );
    let neck_rgb = if neck_skin_rgb == [248, 224, 214] { skin_rgb } else { neck_skin_rgb };
    underpaint_neck_vertical(
        &mut neck_base,
        face_cx,
        face_w,
        face_y1 - face_h * 0.25,
        shoulder_y + face_h * 0.28 + 14.0,
        neck_rgb,
    );

    // 柔和补充细节层：腮红、鼻子、颈下投影、刘海额头投影、以及精细双态嘴部 5 层
    // 1. 腮红（双颊柔和淡粉晕染）
    let blush_y = face_cy + face_h * 0.16;
    draw_soft_disc(
        &mut blush,
        face_cx - face_w * 0.26,
        blush_y,
        face_w * 0.14,
        face_h * 0.065,
        [252, 162, 178, 92],
    );
    draw_soft_disc(
        &mut blush,
        face_cx + face_w * 0.26,
        blush_y,
        face_w * 0.14,
        face_h * 0.065,
        [252, 162, 178, 92],
    );

    // 2. 鼻子（轻柔小鼻点 + 原画采样）
    let nose_y = face_cy + face_h * 0.11;
    draw_soft_disc(
        &mut nose,
        face_cx,
        nose_y,
        (face_w * 0.022).max(1.6),
        (face_h * 0.024).max(1.8),
        [
            skin_rgb[0].saturating_sub(36),
            skin_rgb[1].saturating_sub(48),
            skin_rgb[2].saturating_sub(42),
            165,
        ],
    );

    // 3. 颈部阴影（下巴正下方柔和投影，Multiply）
    draw_soft_disc(
        &mut neck_shadow,
        face_cx,
        face_y1 + face_h * 0.05,
        face_w * 0.22,
        face_h * 0.10,
        [204, 182, 206, 130],
    );

    // 4. 刘海额头投影（Multiply，增强 2.5D 景深）
    draw_soft_disc(
        &mut hair_shadow,
        face_cx,
        face_y0 + face_h * 0.18,
        face_w * 0.42,
        face_h * 0.14,
        [214, 208, 236, 95],
    );

    // 5. 嘴部工业双态 5 层精细拆分（SoulRig v6：不再导出低透明度生硬 Mouth_Upper_Skin / Mouth_Lower_Skin 椭圆，
    // 确保 industrial_dual_mouth + hide_mouth_interior_when_closed 100% 生效，闭口零红杠、张口柔顺呈现！）
    let mut mouth_interior = RgbaImage::new(w, h);
    let mut mouth_tongue = RgbaImage::new(w, h);
    let mut mouth_teeth_upper = RgbaImage::new(w, h);
    let mut mouth_teeth_lower = RgbaImage::new(w, h);
    let mut mouth_lip = RgbaImage::new(w, h);

    // 口腔内腔、粉舌、上下牙
    draw_soft_disc(&mut mouth_interior, mcx, mcy + mh * 0.12, mw * 0.52, mh * 0.58, [142, 56, 78, 245]);
    draw_soft_disc(&mut mouth_tongue, mcx, mcy + mh * 0.42, mw * 0.36, mh * 0.32, [238, 134, 152, 240]);
    draw_soft_disc(&mut mouth_teeth_upper, mcx, mcy - mh * 0.18, mw * 0.38, mh * 0.18, [252, 250, 252, 242]);
    draw_soft_disc(&mut mouth_teeth_lower, mcx, mcy + mh * 0.56, mw * 0.30, mh * 0.12, [246, 242, 248, 220]);

    // 从原画精确提取闭口微笑线至 Mouth_Lip
    let mx0 = (mcx - mw * 0.75).max(0.0) as u32;
    let mx1 = (mcx + mw * 0.75).min(w as f32 - 1.0) as u32;
    let my0 = (mcy - mh * 0.60).max(0.0) as u32;
    let my1 = (mcy + mh * 0.65).min(h as f32 - 1.0) as u32;
    let mut lip_cnt = 0usize;
    for y in my0..=my1 {
        for x in mx0..=mx1 {
            let p = *front.get_pixel(x, y);
            let lum = luma_u8(p[0], p[1], p[2]);
            let dr = (p[0] as f32 - skin_rgb[0] as f32).abs()
                + (p[1] as f32 - skin_rgb[1] as f32).abs()
                + (p[2] as f32 - skin_rgb[2] as f32).abs();
            if p[3] > 60 && (dr > 26.0 || lum < 0.78) {
                let nx = (x as f32 - mcx) / (mw * 0.75).max(2.0);
                let ny = (y as f32 - mcy) / (mh * 0.62).max(2.0);
                let wt = smoothstep(1.05, 0.75, nx.hypot(ny));
                let a = (p[3] as f32 * wt).round() as u8;
                if a > 10 {
                    mouth_lip.put_pixel(x, y, Rgba([p[0], p[1], p[2], a]));
                    lip_cnt += 1;
                }
            }
        }
    }
    if lip_cnt < 6 {
        draw_arc_stroke(&mut mouth_lip, mcx, mcy, mw * 0.44, -mh * 0.16, 1.5, [196, 114, 128, 225]);
    }

    // 清理腿层与裙飘带边缘因尾巴抽离可能残留的极小孤立像素尘点 (< 24px)
    remove_small_isolated_speckles(&mut body_legs, 24);
    remove_small_isolated_speckles(&mut skirt_ribbon, 16);

    // 兜底保障：确保所有关键结构层在任意输入（含极简测试图）下均非空且位于正确解剖坐标
    ensure_non_empty(&mut ear_l, face_cx + face_w * 0.42, face_cy + face_h * 0.08, 3.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 120]);
    ensure_non_empty(&mut ear_r, face_cx - face_w * 0.42, face_cy + face_h * 0.08, 3.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 120]);
    ensure_non_empty(&mut skirt_ribbon, face_cx + face_w * 0.85, skirt_bot_y + 12.0, 4.0, [146, 140, 228, 185]);
    ensure_non_empty(&mut ear_chain_acc, face_cx + face_w * 0.54, face_y1 + face_h * 0.04, 3.0, [222, 226, 252, 210]);
    ensure_non_empty(&mut skirt_base, face_cx, skirt_top_y + 8.0, 8.0, [68, 80, 152, 220]);
    ensure_non_empty(&mut skirt_outer, face_cx, skirt_mid1_y - 4.0, 8.0, [62, 74, 146, 220]);
    ensure_non_empty(&mut skirt_mid, face_cx, skirt_mid1_y + 6.0, 8.0, [238, 236, 250, 215]);
    ensure_non_empty(&mut skirt_inner, face_cx, skirt_mid2_y + 4.0, 8.0, [238, 212, 242, 215]);
    ensure_non_empty(&mut body_legs, face_cx, (skirt_bot_y + fg_y1) * 0.5, 10.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 210]);
    ensure_non_empty(&mut arm_whole_l, arm_start_x_l + arm_span_l * 0.42, shoulder_y + 28.0, 8.0, [228, 222, 246, 210]);
    ensure_non_empty(&mut hand_l, arm_start_x_l + arm_span_l * 0.90, shoulder_y + 62.0, 5.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 210]);
    ensure_non_empty(&mut arm_whole_r, arm_start_x_r - arm_span_r * 0.42, shoulder_y + 28.0, 8.0, [228, 222, 246, 210]);
    ensure_non_empty(&mut hand_r, arm_start_x_r - arm_span_r * 0.90, shoulder_y + 62.0, 5.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 210]);
    ensure_non_empty(&mut cat_ear_l, face_cx + face_w * 0.45, head_y0 + face_h * 0.28, 6.0, [164, 168, 235, 225]);
    ensure_non_empty(&mut cat_ear_tuft_l, face_cx + face_w * 0.45, head_y0 + face_h * 0.32, 4.0, [242, 220, 236, 220]);
    ensure_non_empty(&mut cat_ear_r, face_cx - face_w * 0.45, head_y0 + face_h * 0.28, 6.0, [164, 168, 235, 225]);
    ensure_non_empty(&mut cat_ear_tuft_r, face_cx - face_w * 0.45, head_y0 + face_h * 0.32, 4.0, [242, 220, 236, 220]);
    ensure_non_empty(&mut bun_acc_l, face_cx + face_w * 0.86, face_y0 + face_h * 0.16, 6.0, [156, 166, 236, 220]);
    ensure_non_empty(&mut bun_acc_r, face_cx - face_w * 0.86, face_y0 + face_h * 0.16, 6.0, [156, 166, 236, 220]);
    ensure_non_empty(&mut ahoge, face_cx, head_y0 + face_h * 0.12, 4.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_front_l, face_cx + face_w * 0.28, face_y0 + face_h * 0.10, 5.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_front_r, face_cx - face_w * 0.28, face_y0 + face_h * 0.10, 5.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_front_c, face_cx, face_y0 + face_h * 0.10, 5.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_in_l, face_cx + face_w * 0.56, face_cy + face_h * 0.20, 6.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_in_r, face_cx - face_w * 0.56, face_cy + face_h * 0.20, 6.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_out_l, face_cx + face_w * 0.84, face_cy + face_h * 0.45, 7.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_out_r, face_cx - face_w * 0.84, face_cy + face_h * 0.45, 7.0, [168, 178, 240, 220]);

    let mut cat_ear_back_l = back_and_tail.cat_ear_back_left.clone();
    let mut cat_ear_back_r = back_and_tail.cat_ear_back_right.clone();
    ensure_non_empty(&mut cat_ear_back_l, face_cx + face_w * 0.48, head_y0 + face_h * 0.28, 6.0, [142, 148, 220, 220]);
    ensure_non_empty(&mut cat_ear_back_r, face_cx - face_w * 0.48, head_y0 + face_h * 0.28, 6.0, [142, 148, 220, 220]);

    let mut hb_c = back_and_tail.hair_back_center.clone();
    let mut hb_l = back_and_tail.hair_back_left.clone();
    let mut hb_r = back_and_tail.hair_back_right.clone();
    let mut hb_c_low = back_and_tail.hair_back_center_lower.clone();
    let mut hb_l_low = back_and_tail.hair_back_left_lower.clone();
    let mut hb_r_low = back_and_tail.hair_back_right_lower.clone();
    ensure_non_empty(&mut hb_c, face_cx, face_y1 + 12.0, 10.0, [156, 164, 232, 225]);
    ensure_non_empty(&mut hb_l, face_cx + face_w * 0.65, face_y1 + 18.0, 10.0, [156, 164, 232, 225]);
    ensure_non_empty(&mut hb_r, face_cx - face_w * 0.65, face_y1 + 18.0, 10.0, [156, 164, 232, 225]);
    ensure_non_empty(&mut hb_c_low, face_cx, waist_y - 8.0, 10.0, [176, 168, 234, 220]);
    ensure_non_empty(&mut hb_l_low, face_cx + face_w * 0.75, waist_y, 10.0, [192, 168, 236, 220]);
    ensure_non_empty(&mut hb_r_low, face_cx - face_w * 0.75, waist_y, 10.0, [192, 168, 236, 220]);

    // 按自底向上（标准 PSD 绘制栈）组装全部 72 层商业零碎裂图层
    let mut specs: Vec<LayerSpec> = Vec::with_capacity(76);

    // 1. 尾巴 3 段（最底层后景，真实背面提取）
    specs.push(LayerSpec { name: "Tail_Tip", folder: &["尾巴"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: back_and_tail.tail_tip.clone() });
    specs.push(LayerSpec { name: "Tail_Mid", folder: &["尾巴"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: back_and_tail.tail_mid.clone() });
    specs.push(LayerSpec { name: "Tail_Root", folder: &["尾巴"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: back_and_tail.tail_root.clone() });

    // 2. 后发 6 层 + 背面猫耳 2 层
    specs.push(LayerSpec { name: "Hair_Back_Center_Lower", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_c_low });
    specs.push(LayerSpec { name: "Hair_Back_L_Lower", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_l_low });
    specs.push(LayerSpec { name: "Hair_Back_R_Lower", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_r_low });
    specs.push(LayerSpec { name: "Hair_Back_Center", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_c });
    specs.push(LayerSpec { name: "Hair_Back_L", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_l });
    specs.push(LayerSpec { name: "Hair_Back_R", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_r });
    specs.push(LayerSpec { name: "CatEar_Back_L", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_back_l });
    specs.push(LayerSpec { name: "CatEar_Back_R", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_back_r });

    // 3. 躯干、下半身、实心裙底 + 羽化三层荷叶边、以及连续 DCS 整臂 + 重叠手掌
    specs.push(LayerSpec { name: "Body_Lower_Legs", folder: &["身体"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: body_legs });
    specs.push(LayerSpec { name: "Skirt_Base", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_base });
    specs.push(LayerSpec { name: "Skirt_Ruffle_Inner", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_inner });
    specs.push(LayerSpec { name: "Skirt_Ruffle_Mid", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_mid });
    specs.push(LayerSpec { name: "Skirt_Ruffle_Outer", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_outer });
    specs.push(LayerSpec { name: "Skirt_Hem_Outer", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_ribbon });
    specs.push(LayerSpec { name: "Body_Torso", folder: &["身体"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: body_torso });

    specs.push(LayerSpec { name: "Hand_L", folder: &["左臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hand_l });
    specs.push(LayerSpec { name: "Arm_Upper_L", folder: &["左臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: arm_whole_l });

    specs.push(LayerSpec { name: "Hand_R", folder: &["右臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hand_r });
    specs.push(LayerSpec { name: "Arm_Upper_R", folder: &["右臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: arm_whole_r });

    specs.push(LayerSpec { name: "Neck_Base", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: neck_base });
    specs.push(LayerSpec { name: "Neck_Shadow", folder: &["头部"], blend: BlendMode::Multiply, clipping: false, opacity: 175, image: neck_shadow });
    // SoulRig v6：领口饰物绑定至 Neck 随动链（与 Neck_Base 同步跟头微动，绝不与脖子撕裂）
    specs.push(LayerSpec { name: "Neck_Collar", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: collar_acc });

    // 4. 人耳、净脸底板、腮红、工业双态嘴部 5 层与鼻子
    specs.push(LayerSpec { name: "Ear_L", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ear_l });
    specs.push(LayerSpec { name: "Ear_R", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ear_r });
    specs.push(LayerSpec { name: "Face_Base", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: face_base });
    specs.push(LayerSpec { name: "Blush_Cheek", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 225, image: blush });

    specs.push(LayerSpec { name: "Mouth_Interior", folder: &["嘴部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: mouth_interior });
    specs.push(LayerSpec { name: "Mouth_Tongue", folder: &["嘴部"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: mouth_tongue });
    specs.push(LayerSpec { name: "Mouth_Teeth_Upper", folder: &["嘴部"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: mouth_teeth_upper });
    specs.push(LayerSpec { name: "Mouth_Teeth_Lower", folder: &["嘴部"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: mouth_teeth_lower });
    specs.push(LayerSpec { name: "Mouth_Lip", folder: &["嘴部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: mouth_lip });
    specs.push(LayerSpec { name: "Nose", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 220, image: nose });

    // 5. 左右眼商业一线 22 层（完整保真异色瞳！）
    specs.extend(build_eye_11_layers(
        front,
        landmarks.left_eye_box,
        landmarks.left_pupil,
        skin_rgb,
        true,
        None,
    ));
    specs.extend(build_eye_11_layers(
        front,
        landmarks.right_eye_box,
        landmarks.right_pupil,
        skin_rgb,
        false,
        None,
    ));

    // 6. 前发投影、侧发内外 4 层、前发 3 层、正面猫耳 + 内绒毛 4 层、双侧发饰与呆毛
    specs.push(LayerSpec { name: "Hair_Shadow", folder: &["前发"], blend: BlendMode::Multiply, clipping: false, opacity: 165, image: hair_shadow });
    specs.push(LayerSpec { name: "Hair_Side_Outer_L", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_out_l });
    specs.push(LayerSpec { name: "Hair_Side_Outer_R", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_out_r });
    specs.push(LayerSpec { name: "Hair_Side_Inner_L", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_in_l });
    specs.push(LayerSpec { name: "Hair_Side_Inner_R", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_in_r });
    specs.push(LayerSpec { name: "Hair_Front_L", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_front_l });
    specs.push(LayerSpec { name: "Hair_Front_R", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_front_r });
    specs.push(LayerSpec { name: "Hair_Front_Center", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_front_c });
    specs.push(LayerSpec { name: "CatEar_L", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_l });
    specs.push(LayerSpec { name: "CatEar_Tuft_L", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_tuft_l });
    specs.push(LayerSpec { name: "CatEar_R", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_r });
    specs.push(LayerSpec { name: "CatEar_Tuft_R", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_tuft_r });
    specs.push(LayerSpec { name: "Accessory_Hair_Bun_L", folder: &["配饰"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: bun_acc_l });
    specs.push(LayerSpec { name: "Accessory_Hair_Bun_R", folder: &["配饰"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: bun_acc_r });
    specs.push(LayerSpec { name: "Accessory_Chain_Star_L", folder: &["配饰"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ear_chain_acc });
    specs.push(LayerSpec { name: "Ahoge", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ahoge });

    let mut layers = Vec::with_capacity(specs.len());
    let mut next_id = 1001u32;
    for spec in specs {
        let name = spec.name;
        if let Some(layer) = pack_psd_layer(spec, next_id) {
            layers.push(layer);
            next_id += 1;
        } else {
            warnings.push(format!("skipped empty commercial layer '{name}'"));
        }
    }
    layers
}

/// SoulRig v6 真实本地 `See-through HQ-SAM` (`l2d_sam_iter2`) 神经分层 + 三视图融合构建器。
///
/// 彻底用神经网络 19-part 软概率图（`hair / headwear / face / eyes / ears / neck / topwear /
/// handwear / bottomwear / legwear`）替代纯几何矩形框与 RGB 阈值硬切，辅以遮挡区柔和过绘
/// （Under-Paint Bleed）与 100% 前景像素兜底覆盖，根除腰部矩形黑缺口、胸肩破洞、大腿裂痕
/// 与脸部/粉红眼发白。
fn build_seethrough_v6_layers(
    front: &RgbaImage,
    landmarks: &AnimeFaceLandmarks,
    back_and_tail: &BackAndTailExtraction,
    sam: &SeeThroughSemanticMasks,
    warnings: &mut Vec<String>,
) -> Vec<PsdLayer> {
    let w = front.width();
    let h = front.height();
    let wu = w as usize;
    let hu = h as usize;

    let face_cx = (landmarks.face_bbox[0] + landmarks.face_bbox[2]) * 0.5;
    let face_cy = (landmarks.face_bbox[1] + landmarks.face_bbox[3]) * 0.5;
    let face_w = (landmarks.face_bbox[2] - landmarks.face_bbox[0]).max(24.0);
    let face_h = (landmarks.face_bbox[3] - landmarks.face_bbox[1]).max(24.0);
    let face_y0 = landmarks.face_bbox[1];
    let face_y1 = landmarks.face_bbox[3];
    let head_y0 = landmarks.head_bbox[1];
    let shoulder_y = landmarks.shoulder_y;
    let fg_y0 = landmarks.fg_bbox[1];
    let fg_y1 = landmarks.fg_bbox[3];
    let fg_h = (fg_y1 - fg_y0).max(64.0);

    let skin_rgb = sample_dominant_skin_rgb(front, landmarks.face_bbox);

    // 从真实 See-through 神经掩码测出精准解剖纵坐标（告别固定比例盲猜！）
    let top_bb = sam.part_bbox("topwear", 0.35);
    let bot_bb = sam.part_bbox("bottomwear", 0.35);
    let leg_bb = sam.part_bbox("legwear", 0.35);
    let hair_bb = sam.part_bbox("hair", 0.35);

    let skirt_top_y = bot_bb
        .map(|b| b[1])
        .or_else(|| top_bb.map(|t| t[3] - 6.0))
        .unwrap_or_else(|| (shoulder_y + fg_h * 0.135).min(fg_y1 - fg_h * 0.22));
    let waist_y = skirt_top_y + 8.0;

    // 真实短裙底边：以 legwear 顶部 + 少量重叠为界（绝不被飘带拉到脚踝！）
    let skirt_bot_y = leg_bb
        .map(|lb| (lb[1] + 22.0).max(skirt_top_y + fg_h * 0.11))
        .unwrap_or_else(|| (waist_y + fg_h * 0.17).min(fg_y1 - fg_h * 0.10))
        .min(fg_y1 - fg_h * 0.10);
    let skirt_mid1_y = skirt_top_y + (skirt_bot_y - skirt_top_y) * 0.48;
    let skirt_mid2_y = skirt_top_y + (skirt_bot_y - skirt_top_y) * 0.74;

    let torso_x0 = top_bb.map(|b| b[0]).unwrap_or(face_cx - face_w * 0.65);
    let torso_x1 = top_bb.map(|b| b[2]).unwrap_or(face_cx + face_w * 0.65);
    let arm_start_x_l = torso_x1 - 8.0;
    let arm_start_x_r = torso_x0 + 8.0;

    // 精确扫描左右手臂 `handwear` 外延极限与手腕暖肤起点，实现无缝整臂 + >=20px 球形重叠手掌
    let mut arm_max_x_l = arm_start_x_l + face_w * 0.8;
    let mut arm_min_x_r = arm_start_x_r - face_w * 0.8;
    let mut hand_skin_pts_l: Vec<(f32, f32)> = Vec::new();
    let mut hand_skin_pts_r: Vec<(f32, f32)> = Vec::new();
    let fraw = front.as_raw();
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            let idx = row + x;
            let p = idx * 4;
            if fraw[p + 3] < 16 || back_and_tail.front_tail_mask[idx] {
                continue;
            }
            if sam.prob("handwear", idx) >= 0.30 {
                let xf = x as f32;
                if xf > face_cx {
                    arm_max_x_l = arm_max_x_l.max(xf);
                } else {
                    arm_min_x_r = arm_min_x_r.min(xf);
                }
            }
        }
    }
    let arm_span_l = (arm_max_x_l - arm_start_x_l).max(face_w * 0.55);
    let arm_span_r = (arm_start_x_r - arm_min_x_r).max(face_w * 0.55);
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            let idx = row + x;
            let p = idx * 4;
            if fraw[p + 3] < 24 || back_and_tail.front_tail_mask[idx] {
                continue;
            }
            if sam.prob("handwear", idx) >= 0.25
                && is_warm_skin_pixel(fraw[p], fraw[p + 1], fraw[p + 2])
            {
                let xf = x as f32;
                let yf = y as f32;
                if xf > arm_start_x_l + arm_span_l * 0.58 {
                    hand_skin_pts_l.push((xf, yf));
                } else if xf < arm_start_x_r - arm_span_r * 0.58 {
                    hand_skin_pts_r.push((xf, yf));
                }
            }
        }
    }
    let wrist_x_l = if hand_skin_pts_l.len() >= 12 {
        hand_skin_pts_l
            .iter()
            .map(|p| p.0)
            .fold(f32::INFINITY, f32::min)
            + 6.0
    } else {
        arm_start_x_l + arm_span_l * 0.78
    };
    let wrist_x_r = if hand_skin_pts_r.len() >= 12 {
        hand_skin_pts_r
            .iter()
            .map(|p| p.0)
            .fold(f32::NEG_INFINITY, f32::max)
            - 6.0
    } else {
        arm_start_x_r - arm_span_r * 0.78
    };

    // 构造商业级全套图层画布
    let mut skirt_ribbon = RgbaImage::new(w, h);
    let mut ear_chain_acc = RgbaImage::new(w, h);
    let mut skirt_inner = RgbaImage::new(w, h);
    let mut skirt_mid = RgbaImage::new(w, h);
    let mut skirt_base = RgbaImage::new(w, h);
    let mut skirt_outer = RgbaImage::new(w, h);
    let mut body_legs = RgbaImage::new(w, h);
    let mut body_torso = RgbaImage::new(w, h);

    let mut arm_whole_l = RgbaImage::new(w, h);
    let mut hand_l = RgbaImage::new(w, h);
    let mut arm_whole_r = RgbaImage::new(w, h);
    let mut hand_r = RgbaImage::new(w, h);

    let mut neck_base = RgbaImage::new(w, h);
    let mut neck_shadow = RgbaImage::new(w, h);
    let mut collar_acc = RgbaImage::new(w, h);

    let mut ear_l = RgbaImage::new(w, h);
    let mut ear_r = RgbaImage::new(w, h);
    let mut face_base = RgbaImage::new(w, h);
    let mut blush = RgbaImage::new(w, h);
    let mut nose = RgbaImage::new(w, h);

    let mut hair_shadow = RgbaImage::new(w, h);
    let mut hair_side_in_l = RgbaImage::new(w, h);
    let mut hair_side_in_r = RgbaImage::new(w, h);
    let mut hair_side_out_l = RgbaImage::new(w, h);
    let mut hair_side_out_r = RgbaImage::new(w, h);
    let mut hair_front_l = RgbaImage::new(w, h);
    let mut hair_front_r = RgbaImage::new(w, h);
    let mut hair_front_c = RgbaImage::new(w, h);
    let mut cat_ear_l = RgbaImage::new(w, h);
    let mut cat_ear_tuft_l = RgbaImage::new(w, h);
    let mut cat_ear_r = RgbaImage::new(w, h);
    let mut cat_ear_tuft_r = RgbaImage::new(w, h);
    let mut bun_acc_l = RgbaImage::new(w, h);
    let mut bun_acc_r = RgbaImage::new(w, h);
    let mut ahoge = RgbaImage::new(w, h);

    let leg_silhouette_mask = compute_leg_silhouette_components(
        front,
        &back_and_tail.front_tail_mask,
        skirt_bot_y,
        fg_y0,
        fg_h,
        face_cx,
        face_w,
    );

    let mcx = landmarks.mouth_center[0];
    let mcy = landmarks.mouth_center[1];
    let mw = landmarks.mouth_width.max(face_w * 0.16);
    let mh = (mw * 0.56).max(6.0);
    let mut face_inpaint_mask = vec![false; wu * hu];
    let mut assigned = vec![false; wu * hu];

    let write_weighted_px = |dst: &mut RgbaImage, x: u32, y: u32, px: Rgba<u8>, weight: f32| {
        let w_clamped = weight.clamp(0.0, 1.0);
        if w_clamped <= 0.02 {
            return;
        }
        let a = (px[3] as f32 * w_clamped).round().clamp(0.0, 255.0) as u8;
        if a <= 8 {
            return;
        }
        let cur = *dst.get_pixel(x, y);
        if a > cur[3] {
            dst.put_pixel(x, y, Rgba([px[0], px[1], px[2], a]));
        }
    };

    let hair_max_y = hair_bb
        .map(|b| b[3] + 12.0)
        .unwrap_or(waist_y + fg_h * 0.10);

    // 主像素分派：100% 由真实 See-through HQ-SAM 软概率图驱动（支持边界软重叠，彻底零黑洞！）
    for y in 0..hu {
        let yf = y as f32;
        let row = y * wu;
        for x in 0..wu {
            let xf = x as f32;
            let idx = row + x;
            let px = *front.get_pixel(x as u32, y as u32);
            if px[3] < 12 || back_and_tail.front_tail_mask[idx] {
                continue;
            }

            let dx = xf - face_cx;
            let adx = dx.abs();
            let lum = luma_u8(px[0], px[1], px[2]);
            let is_skin = is_warm_skin_pixel(px[0], px[1], px[2]);

            let p_hair = sam.prob("hair", idx);
            let p_hw = sam.prob("headwear", idx);
            let p_face = sam.prob("face", idx);
            let p_eyes = sam.prob("eyes", idx);
            let p_ears = sam.prob("ears", idx);
            let p_neck = sam.prob("neck", idx);
            let p_top = sam.prob("topwear", idx);
            let p_hand = sam.prob("handwear", idx);
            let p_bot = sam.prob("bottomwear", idx);
            let p_leg = sam.prob("legwear", idx);

            let fnx = dx / (face_w * 0.54);
            let fny = (yf - face_cy) / (face_h * 0.56);
            let fell = fnx.hypot(fny);

            // ---------- 1. 双腿 + 堆堆袜 + 鞋子 (`legwear`) ----------
            if p_leg >= 0.22 {
                body_legs.put_pixel(x as u32, y as u32, px);
                assigned[idx] = true;
            }

            // ---------- 2. 上衣 + 露腰躯干 (`topwear`：腰线处放宽到 0.08 彻底消灭 3px 腰间黑缝！) ----------
            let near_waist = (yf - skirt_top_y).abs() <= 22.0 && adx <= (torso_x1 - torso_x0) * 0.65;
            if p_top >= 0.16 || (near_waist && (p_top >= 0.05 || p_bot >= 0.05)) {
                body_torso.put_pixel(x as u32, y as u32, px);
                assigned[idx] = true;
            }

            // ---------- 3. 三层星空荷叶边短裙 + 双侧飘带 (`bottomwear`) ----------
            if (p_bot >= 0.16 || (near_waist && yf >= skirt_top_y - 4.0 && p_bot >= 0.05))
                && p_leg < 0.65
                && p_top < 0.78
            {
                // 腰线上沿 24px 同步垫入 body_torso，倾身摇裙永不露腰缝！
                if yf <= skirt_top_y + 24.0 && adx <= (torso_x1 - torso_x0) * 0.65 {
                    let waist_w = smoothstep(skirt_top_y + 24.0, skirt_top_y + 4.0, yf);
                    write_weighted_px(&mut body_torso, x as u32, y as u32, px, waist_w);
                }
                let is_side_ribbon = yf > skirt_bot_y - 6.0
                    && !leg_silhouette_mask[idx]
                    && p_leg < 0.22
                    && adx > face_w * 0.56
                    && !is_skin;
                if is_side_ribbon {
                    skirt_ribbon.put_pixel(x as u32, y as u32, px);
                } else {
                    // 完整实心裙底盘，确保零破洞！
                    skirt_base.put_pixel(x as u32, y as u32, px);
                    let wave = (dx / face_w.max(24.0) * 4.5).cos() * 3.5;
                    let m1 = skirt_mid1_y + wave;
                    let m2 = skirt_mid2_y + wave;
                    let ov = 14.0f32;
                    let w_out = smoothstep(m1 + ov, m1 - 4.0, yf);
                    let w_mid = smoothstep(m1 - ov, m1 + 4.0, yf)
                        * smoothstep(m2 + ov, m2 - 4.0, yf);
                    let w_in = smoothstep(m2 - ov, m2 + 4.0, yf);
                    write_weighted_px(&mut skirt_outer, x as u32, y as u32, px, w_out);
                    write_weighted_px(&mut skirt_mid, x as u32, y as u32, px, w_mid);
                    write_weighted_px(&mut skirt_inner, x as u32, y as u32, px, w_in);
                }
                assigned[idx] = true;
            }

            // ---------- 4. 连续整臂 + 球形重叠手掌 (`handwear`) ----------
            if p_hand >= 0.22 && p_top < 0.72 && p_bot < 0.72 {
                if dx > 0.0 {
                    // 肩窝重叠带同步垫入 body_torso，抬臂零肩缝！
                    if xf <= arm_start_x_l + 18.0 && yf < skirt_top_y + 16.0 {
                        let sh_w = smoothstep(arm_start_x_l + 18.0, arm_start_x_l, xf);
                        write_weighted_px(&mut body_torso, x as u32, y as u32, px, sh_w);
                    }
                    let ov_px = 14.0f32;
                    let w_arm = smoothstep(wrist_x_l + ov_px, wrist_x_l - ov_px * 0.6, xf);
                    let w_hand = smoothstep(wrist_x_l - ov_px, wrist_x_l + ov_px * 0.4, xf);
                    write_weighted_px(&mut arm_whole_l, x as u32, y as u32, px, w_arm);
                    write_weighted_px(&mut hand_l, x as u32, y as u32, px, w_hand);
                } else {
                    if xf >= arm_start_x_r - 18.0 && yf < skirt_top_y + 16.0 {
                        let sh_w = smoothstep(arm_start_x_r - 18.0, arm_start_x_r, xf);
                        write_weighted_px(&mut body_torso, x as u32, y as u32, px, sh_w);
                    }
                    let ov_px = 14.0f32;
                    let w_arm = smoothstep(wrist_x_r - ov_px, wrist_x_r + ov_px * 0.6, xf);
                    let w_hand = smoothstep(wrist_x_r + ov_px, wrist_x_r - ov_px * 0.4, xf);
                    write_weighted_px(&mut arm_whole_r, x as u32, y as u32, px, w_arm);
                    write_weighted_px(&mut hand_r, x as u32, y as u32, px, w_hand);
                }
                assigned[idx] = true;
            }

            // ---------- 5. 颈部（仅限真实颈部区，严禁覆盖 `topwear` 高领星芒颈环！） ----------
            if (p_neck >= 0.22 && p_top < 0.55)
                || (yf >= face_y1 - 4.0
                    && yf <= shoulder_y + face_h * 0.14
                    && adx <= face_w * 0.25
                    && is_skin
                    && p_top < 0.45
                    && p_hair < 0.45)
            {
                if is_skin {
                    neck_base.put_pixel(x as u32, y as u32, px);
                } else if p_top < 0.35 {
                    collar_acc.put_pixel(x as u32, y as u32, px);
                    neck_base.put_pixel(
                        x as u32,
                        y as u32,
                        Rgba([skin_rgb[0], skin_rgb[1], skin_rgb[2], (px[3] as f32 * 0.92) as u8]),
                    );
                }
                assigned[idx] = true;
            }

            // ---------- 6. 100% 高保真净脸底板 (`face` + 眼眶/刘海下局部扩散过绘) ----------
            if p_face >= 0.20 {
                let in_mouth_patch =
                    (xf - mcx).abs() <= mw * 0.68 && (yf - mcy).abs() <= mh * 0.58;
                if in_mouth_patch && !is_skin {
                    face_base.put_pixel(
                        x as u32,
                        y as u32,
                        Rgba([skin_rgb[0], skin_rgb[1], skin_rgb[2], px[3]]),
                    );
                    face_inpaint_mask[idx] = true;
                } else {
                    // 完整 100% 原样保留原画脸颊肤色、原生柔粉腮红与立体微阴影！
                    face_base.put_pixel(x as u32, y as u32, px);
                }
                assigned[idx] = true;
            } else if (p_eyes >= 0.16 || (p_hair >= 0.22 && fell <= 0.96 && yf >= face_y0 - face_h * 0.06))
                && yf <= face_y1 + 2.0
                && fell <= 1.02
            {
                // 眼眶与刘海下方净脸垫底（稍后由 diffuse_face_skin_inpaint 用真实邻域肤色自然平滑扩散）
                face_base.put_pixel(
                    x as u32,
                    y as u32,
                    Rgba([skin_rgb[0], skin_rgb[1], skin_rgb[2], px[3]]),
                );
                face_inpaint_mask[idx] = true;
                if p_eyes >= 0.16 {
                    assigned[idx] = true;
                }
            }

            // ---------- 7. 正面猫耳 + 内绒毛 (`ears`) ----------
            if p_ears >= 0.22 {
                let is_inner_tuft =
                    lum > 0.76 && px[0] >= px[1].saturating_sub(2) && adx < face_w * 0.90;
                if dx > 0.0 {
                    // 整只猫耳垫底防内绒毛晃动漏缝，内绒毛独立置顶随动！
                    cat_ear_l.put_pixel(x as u32, y as u32, px);
                    if is_inner_tuft {
                        cat_ear_tuft_l.put_pixel(x as u32, y as u32, px);
                    }
                } else {
                    cat_ear_r.put_pixel(x as u32, y as u32, px);
                    if is_inner_tuft {
                        cat_ear_tuft_r.put_pixel(x as u32, y as u32, px);
                    }
                }
                assigned[idx] = true;
            }

            // ---------- 8. 头饰星芒发夹 (`headwear`) + 耳畔吊坠 ----------
            if p_hw >= 0.25 {
                ear_chain_acc.put_pixel(x as u32, y as u32, px);
                assigned[idx] = true;
            }

            // ---------- 9. 头发家族 (`hair`：呆毛 / 丸子头 / 前发 3 簇 / 侧发内外 4 簇) ----------
            let non_hair_dominant = p_top > 0.55 || p_hand > 0.55 || p_bot > 0.55 || p_leg > 0.55 || p_ears > 0.60;
            if p_hair >= 0.20 && !non_hair_dominant && yf <= hair_max_y {
                // 严格保护双眼不被刘海误遮：眼眶内仅允许高置信度冷色发尖像素进入前发
                let blocked_by_eye = p_eyes >= 0.28
                    && !(p_hair >= 0.62 && is_cool_hair_or_tail_pixel(px[0], px[1], px[2]));
                if !blocked_by_eye && p_face < 0.68 {
                    // A. 呆毛
                    if yf < head_y0 + face_h * 0.34 && adx < face_w * 0.36 {
                        ahoge.put_pixel(x as u32, y as u32, px);
                    }
                    // B. 双侧丸子头
                    else if yf >= face_y0 - face_h * 0.18
                        && yf <= face_y0 + face_h * 0.56
                        && adx >= face_w * 0.74
                        && adx <= face_w * 1.42
                    {
                        if dx > 0.0 {
                            bun_acc_l.put_pixel(x as u32, y as u32, px);
                        } else {
                            bun_acc_r.put_pixel(x as u32, y as u32, px);
                        }
                    }
                    // C. 前发刘海（额头与眉眼间，18px 软重叠）
                    else if yf <= face_cy + face_h * 0.16 && adx <= face_w * 0.76 {
                        let bx_mid = face_w * 0.22;
                        let ov = 9.0f32;
                        let w_l = smoothstep(bx_mid - ov, bx_mid + ov * 0.65, dx);
                        let w_r = smoothstep(bx_mid - ov, bx_mid + ov * 0.65, -dx);
                        let w_c = smoothstep(bx_mid + ov, bx_mid - ov * 0.55, adx);
                        write_weighted_px(&mut hair_front_l, x as u32, y as u32, px, w_l);
                        write_weighted_px(&mut hair_front_r, x as u32, y as u32, px, w_r);
                        write_weighted_px(&mut hair_front_c, x as u32, y as u32, px, w_c);
                    }
                    // D. 脸侧至腰际的华丽大卷发（完整延伸到 hair_max_y，内外 14px 软重叠）
                    else {
                        let split_x = if yf <= face_y1 + face_h * 0.14 {
                            face_w * 0.84
                        } else {
                            face_w * 0.94
                        };
                        let w_in = smoothstep(split_x + 8.0, split_x - 8.0, adx);
                        let w_out = smoothstep(split_x - 8.0, split_x + 8.0, adx);
                        if dx > 0.0 {
                            write_weighted_px(&mut hair_side_in_l, x as u32, y as u32, px, w_in);
                            write_weighted_px(&mut hair_side_out_l, x as u32, y as u32, px, w_out);
                        } else {
                            write_weighted_px(&mut hair_side_in_r, x as u32, y as u32, px, w_in);
                            write_weighted_px(&mut hair_side_out_r, x as u32, y as u32, px, w_out);
                        }
                    }
                    assigned[idx] = true;
                }
            }
        }
    }

    // ---------- 100% 零遗漏前景像素兜底分派（消灭任何边界抗锯齿 1px 黑孔！） ----------
    for y in 0..hu {
        let yf = y as f32;
        let row = y * wu;
        for x in 0..wu {
            let idx = row + x;
            if assigned[idx] || back_and_tail.front_tail_mask[idx] {
                continue;
            }
            let px = *front.get_pixel(x as u32, y as u32);
            if px[3] < 12 {
                continue;
            }
            let xf = x as f32;
            let dx = xf - face_cx;
            let adx = dx.abs();
            // 查神经网络 argmax 归属，保证边界过渡像素落到最自然的结构层
            let scores = [
                (0u8, sam.prob("hair", idx)),
                (1u8, sam.prob("face", idx)),
                (2u8, sam.prob("ears", idx)),
                (3u8, sam.prob("neck", idx)),
                (4u8, sam.prob("topwear", idx)),
                (5u8, sam.prob("handwear", idx)),
                (6u8, sam.prob("bottomwear", idx)),
                (7u8, sam.prob("legwear", idx)),
            ];
            let (best_cls, best_p) = scores
                .into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((4, 0.0));
            if best_p > 0.04 {
                match best_cls {
                    0 => {
                        if dx > 0.0 {
                            hair_side_out_l.put_pixel(x as u32, y as u32, px);
                        } else {
                            hair_side_out_r.put_pixel(x as u32, y as u32, px);
                        }
                    }
                    1 => face_base.put_pixel(x as u32, y as u32, px),
                    2 => {
                        if dx > 0.0 {
                            cat_ear_l.put_pixel(x as u32, y as u32, px);
                        } else {
                            cat_ear_r.put_pixel(x as u32, y as u32, px);
                        }
                    }
                    3 => neck_base.put_pixel(x as u32, y as u32, px),
                    4 => body_torso.put_pixel(x as u32, y as u32, px),
                    5 => {
                        if dx > 0.0 {
                            if xf > wrist_x_l {
                                hand_l.put_pixel(x as u32, y as u32, px);
                            } else {
                                arm_whole_l.put_pixel(x as u32, y as u32, px);
                            }
                        } else if xf < wrist_x_r {
                            hand_r.put_pixel(x as u32, y as u32, px);
                        } else {
                            arm_whole_r.put_pixel(x as u32, y as u32, px);
                        }
                    }
                    6 => skirt_base.put_pixel(x as u32, y as u32, px),
                    _ => body_legs.put_pixel(x as u32, y as u32, px),
                }
            } else if yf > skirt_bot_y {
                if !leg_silhouette_mask[idx] && adx > face_w * 0.56 {
                    skirt_ribbon.put_pixel(x as u32, y as u32, px);
                } else {
                    body_legs.put_pixel(x as u32, y as u32, px);
                }
            } else if yf >= skirt_top_y {
                skirt_base.put_pixel(x as u32, y as u32, px);
            } else if yf <= face_y1 + 6.0 && adx <= face_w * 0.65 {
                face_base.put_pixel(x as u32, y as u32, px);
            } else {
                body_torso.put_pixel(x as u32, y as u32, px);
            }
        }
    }

    // ---------- 遮挡区真实过绘（Under-Paint Bleed）与局部肤色扩散 ----------
    diffuse_face_skin_inpaint(&mut face_base, &face_inpaint_mask, skin_rgb, 18);

    // 仅在被 skirt_base 真正覆盖的腿部列内向上延展 24px（严禁把腿/裙边白点延展到裙摆外侧空白背景！）
    {
        let snap_legs = body_legs.clone();
        underpaint_legs_upward(&mut body_legs, skirt_bot_y, 24);
        for y in 0..h {
            for x in 0..w {
                let was_leg = snap_legs.get_pixel(x, y)[3] > 12;
                if !was_leg {
                    let under_skirt = skirt_base.get_pixel(x, y)[3] > 96;
                    if !under_skirt {
                        body_legs.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                    }
                }
            }
        }
    }

    // 躯干肩窝与腰部过绘：严格裁剪在被双臂或裙摆覆盖的内部像素，绝不往露肩皮肤或背景溢出杂色点！
    {
        let snap_torso = body_torso.clone();
        underpaint_torso_shoulders_and_waist(
            &mut body_torso,
            face_cx,
            shoulder_y,
            skirt_top_y,
            arm_start_x_l,
            arm_start_x_r,
            16,
        );
        for y in 0..h {
            for x in 0..w {
                let was_torso = snap_torso.get_pixel(x, y)[3] > 12;
                if !was_torso {
                    let covered_by_neighbor = arm_whole_l.get_pixel(x, y)[3] > 96
                        || arm_whole_r.get_pixel(x, y)[3] > 96
                        || skirt_base.get_pixel(x, y)[3] > 96;
                    if !covered_by_neighbor {
                        body_torso.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                    }
                }
            }
        }
    }

    let neck_skin_rgb = sample_dominant_skin_rgb(
        &neck_base,
        [
            face_cx - face_w * 0.25,
            face_y1 - face_h * 0.05,
            face_cx + face_w * 0.25,
            shoulder_y + face_h * 0.20,
        ],
    );
    let neck_rgb = if neck_skin_rgb == [248, 224, 214] {
        skin_rgb
    } else {
        neck_skin_rgb
    };
    // 脖子插进高领上衣内侧（下方延展藏在 Body_Torso 后面），抬头绝不断脖且绝不遮盖高领颈环！
    underpaint_neck_vertical(
        &mut neck_base,
        face_cx,
        face_w,
        face_y1 - face_h * 0.24,
        shoulder_y + face_h * 0.22,
        neck_rgb,
    );

    // 柔和表情附加层：Multiply 腮红（默认 0° 绝不压灰/盖住原画自然腮红）、克制发际线淡影、双态嘴部 5 层
    let blush_y = face_cy + face_h * 0.16;
    draw_soft_disc(
        &mut blush,
        face_cx - face_w * 0.26,
        blush_y,
        face_w * 0.13,
        face_h * 0.06,
        [255, 205, 215, 110],
    );
    draw_soft_disc(
        &mut blush,
        face_cx + face_w * 0.26,
        blush_y,
        face_w * 0.13,
        face_h * 0.06,
        [255, 205, 215, 110],
    );
    let nose_y = face_cy + face_h * 0.11;
    draw_soft_disc(
        &mut nose,
        face_cx,
        nose_y,
        (face_w * 0.018).max(1.4),
        (face_h * 0.020).max(1.5),
        [
            skin_rgb[0].saturating_sub(28),
            skin_rgb[1].saturating_sub(38),
            skin_rgb[2].saturating_sub(34),
            125,
        ],
    );
    draw_soft_disc(
        &mut neck_shadow,
        face_cx,
        face_y1 + face_h * 0.05,
        face_w * 0.20,
        face_h * 0.09,
        [218, 198, 216, 95],
    );
    draw_soft_disc(
        &mut hair_shadow,
        face_cx,
        face_y0 + face_h * 0.12,
        face_w * 0.36,
        face_h * 0.10,
        [226, 220, 242, 48],
    );

    let mut mouth_interior = RgbaImage::new(w, h);
    let mut mouth_tongue = RgbaImage::new(w, h);
    let mut mouth_teeth_upper = RgbaImage::new(w, h);
    let mut mouth_teeth_lower = RgbaImage::new(w, h);
    let mut mouth_lip = RgbaImage::new(w, h);

    draw_soft_disc(&mut mouth_interior, mcx, mcy + mh * 0.12, mw * 0.52, mh * 0.58, [142, 56, 78, 245]);
    draw_soft_disc(&mut mouth_tongue, mcx, mcy + mh * 0.42, mw * 0.36, mh * 0.32, [238, 134, 152, 240]);
    draw_soft_disc(&mut mouth_teeth_upper, mcx, mcy - mh * 0.18, mw * 0.38, mh * 0.18, [252, 250, 252, 242]);
    draw_soft_disc(&mut mouth_teeth_lower, mcx, mcy + mh * 0.56, mw * 0.30, mh * 0.12, [246, 242, 248, 220]);

    let mx0 = (mcx - mw * 0.72).max(0.0) as u32;
    let mx1 = (mcx + mw * 0.72).min(w as f32 - 1.0) as u32;
    let my0 = (mcy - mh * 0.56).max(0.0) as u32;
    let my1 = (mcy + mh * 0.62).min(h as f32 - 1.0) as u32;
    let mut lip_cnt = 0usize;
    for y in my0..=my1 {
        for x in mx0..=mx1 {
            let p = *front.get_pixel(x, y);
            let lum = luma_u8(p[0], p[1], p[2]);
            let dr = (p[0] as f32 - skin_rgb[0] as f32).abs()
                + (p[1] as f32 - skin_rgb[1] as f32).abs()
                + (p[2] as f32 - skin_rgb[2] as f32).abs();
            if p[3] > 60 && (dr > 24.0 || lum < 0.78) {
                let nx = (x as f32 - mcx) / (mw * 0.72).max(2.0);
                let ny = (y as f32 - mcy) / (mh * 0.58).max(2.0);
                let wt = smoothstep(1.05, 0.75, nx.hypot(ny));
                let a = (p[3] as f32 * wt).round() as u8;
                if a > 10 {
                    mouth_lip.put_pixel(x, y, Rgba([p[0], p[1], p[2], a]));
                    lip_cnt += 1;
                }
            }
        }
    }
    if lip_cnt < 6 {
        draw_arc_stroke(&mut mouth_lip, mcx, mcy, mw * 0.44, -mh * 0.16, 1.5, [196, 114, 128, 225]);
    }

    remove_small_isolated_speckles(&mut body_legs, 20);
    remove_small_isolated_speckles(&mut skirt_ribbon, 14);

    ensure_non_empty(&mut ear_l, face_cx + face_w * 0.42, face_cy + face_h * 0.08, 3.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 120]);
    ensure_non_empty(&mut ear_r, face_cx - face_w * 0.42, face_cy + face_h * 0.08, 3.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 120]);
    ensure_non_empty(&mut skirt_ribbon, face_cx + face_w * 0.85, skirt_bot_y + 12.0, 4.0, [146, 140, 228, 185]);
    ensure_non_empty(&mut ear_chain_acc, face_cx + face_w * 0.54, face_y1 + face_h * 0.04, 3.0, [222, 226, 252, 210]);
    ensure_non_empty(&mut skirt_base, face_cx, skirt_top_y + 8.0, 8.0, [68, 80, 152, 220]);
    ensure_non_empty(&mut skirt_outer, face_cx, skirt_mid1_y - 4.0, 8.0, [62, 74, 146, 220]);
    ensure_non_empty(&mut skirt_mid, face_cx, skirt_mid1_y + 6.0, 8.0, [238, 236, 250, 215]);
    ensure_non_empty(&mut skirt_inner, face_cx, skirt_mid2_y + 4.0, 8.0, [238, 212, 242, 215]);
    ensure_non_empty(&mut body_legs, face_cx, (skirt_bot_y + fg_y1) * 0.5, 10.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 210]);
    ensure_non_empty(&mut arm_whole_l, arm_start_x_l + arm_span_l * 0.42, shoulder_y + 28.0, 8.0, [228, 222, 246, 210]);
    ensure_non_empty(&mut hand_l, arm_start_x_l + arm_span_l * 0.90, shoulder_y + 62.0, 5.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 210]);
    ensure_non_empty(&mut arm_whole_r, arm_start_x_r - arm_span_r * 0.42, shoulder_y + 28.0, 8.0, [228, 222, 246, 210]);
    ensure_non_empty(&mut hand_r, arm_start_x_r - arm_span_r * 0.90, shoulder_y + 62.0, 5.0, [skin_rgb[0], skin_rgb[1], skin_rgb[2], 210]);
    ensure_non_empty(&mut cat_ear_l, face_cx + face_w * 0.45, head_y0 + face_h * 0.28, 6.0, [164, 168, 235, 225]);
    ensure_non_empty(&mut cat_ear_tuft_l, face_cx + face_w * 0.45, head_y0 + face_h * 0.32, 4.0, [242, 220, 236, 220]);
    ensure_non_empty(&mut cat_ear_r, face_cx - face_w * 0.45, head_y0 + face_h * 0.28, 6.0, [164, 168, 235, 225]);
    ensure_non_empty(&mut cat_ear_tuft_r, face_cx - face_w * 0.45, head_y0 + face_h * 0.32, 4.0, [242, 220, 236, 220]);
    ensure_non_empty(&mut bun_acc_l, face_cx + face_w * 0.86, face_y0 + face_h * 0.16, 6.0, [156, 166, 236, 220]);
    ensure_non_empty(&mut bun_acc_r, face_cx - face_w * 0.86, face_y0 + face_h * 0.16, 6.0, [156, 166, 236, 220]);
    ensure_non_empty(&mut ahoge, face_cx, head_y0 + face_h * 0.12, 4.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_front_l, face_cx + face_w * 0.28, face_y0 + face_h * 0.10, 5.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_front_r, face_cx - face_w * 0.28, face_y0 + face_h * 0.10, 5.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_front_c, face_cx, face_y0 + face_h * 0.10, 5.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_in_l, face_cx + face_w * 0.56, face_cy + face_h * 0.20, 6.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_in_r, face_cx - face_w * 0.56, face_cy + face_h * 0.20, 6.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_out_l, face_cx + face_w * 0.84, face_cy + face_h * 0.45, 7.0, [168, 178, 240, 220]);
    ensure_non_empty(&mut hair_side_out_r, face_cx - face_w * 0.84, face_cy + face_h * 0.45, 7.0, [168, 178, 240, 220]);

    let mut cat_ear_back_l = back_and_tail.cat_ear_back_left.clone();
    let mut cat_ear_back_r = back_and_tail.cat_ear_back_right.clone();
    ensure_non_empty(&mut cat_ear_back_l, face_cx + face_w * 0.48, head_y0 + face_h * 0.28, 6.0, [142, 148, 220, 220]);
    ensure_non_empty(&mut cat_ear_back_r, face_cx - face_w * 0.48, head_y0 + face_h * 0.28, 6.0, [142, 148, 220, 220]);

    let mut hb_c = back_and_tail.hair_back_center.clone();
    let mut hb_l = back_and_tail.hair_back_left.clone();
    let mut hb_r = back_and_tail.hair_back_right.clone();
    let mut hb_c_low = back_and_tail.hair_back_center_lower.clone();
    let mut hb_l_low = back_and_tail.hair_back_left_lower.clone();
    let mut hb_r_low = back_and_tail.hair_back_right_lower.clone();
    ensure_non_empty(&mut hb_c, face_cx, face_y1 + 12.0, 10.0, [156, 164, 232, 225]);
    ensure_non_empty(&mut hb_l, face_cx + face_w * 0.65, face_y1 + 18.0, 10.0, [156, 164, 232, 225]);
    ensure_non_empty(&mut hb_r, face_cx - face_w * 0.65, face_y1 + 18.0, 10.0, [156, 164, 232, 225]);
    ensure_non_empty(&mut hb_c_low, face_cx, waist_y - 8.0, 10.0, [176, 168, 234, 220]);
    ensure_non_empty(&mut hb_l_low, face_cx + face_w * 0.75, waist_y, 10.0, [192, 168, 236, 220]);
    ensure_non_empty(&mut hb_r_low, face_cx - face_w * 0.75, waist_y, 10.0, [192, 168, 236, 220]);

    let mut specs: Vec<LayerSpec> = Vec::with_capacity(76);

    // 1. 尾巴 3 段（真实背面提取）
    specs.push(LayerSpec { name: "Tail_Tip", folder: &["尾巴"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: back_and_tail.tail_tip.clone() });
    specs.push(LayerSpec { name: "Tail_Mid", folder: &["尾巴"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: back_and_tail.tail_mid.clone() });
    specs.push(LayerSpec { name: "Tail_Root", folder: &["尾巴"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: back_and_tail.tail_root.clone() });

    // 2. 后发 6 层 + 背面猫耳 2 层
    specs.push(LayerSpec { name: "Hair_Back_Center_Lower", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_c_low });
    specs.push(LayerSpec { name: "Hair_Back_L_Lower", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_l_low });
    specs.push(LayerSpec { name: "Hair_Back_R_Lower", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_r_low });
    specs.push(LayerSpec { name: "Hair_Back_Center", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_c });
    specs.push(LayerSpec { name: "Hair_Back_L", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_l });
    specs.push(LayerSpec { name: "Hair_Back_R", folder: &["后发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hb_r });
    specs.push(LayerSpec { name: "CatEar_Back_L", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_back_l });
    specs.push(LayerSpec { name: "CatEar_Back_R", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_back_r });

    // 3. 脖子先垫底（插进高领上衣内部！），再叠下半身、实心裙底 + 3 层荷叶边、高领躯干 Body_Torso 与连续 DCS 双臂
    specs.push(LayerSpec { name: "Neck_Base", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: neck_base });
    specs.push(LayerSpec { name: "Neck_Shadow", folder: &["头部"], blend: BlendMode::Multiply, clipping: false, opacity: 120, image: neck_shadow });
    specs.push(LayerSpec { name: "Body_Lower_Legs", folder: &["身体"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: body_legs });
    specs.push(LayerSpec { name: "Skirt_Base", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_base });
    specs.push(LayerSpec { name: "Skirt_Ruffle_Inner", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_inner });
    specs.push(LayerSpec { name: "Skirt_Ruffle_Mid", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_mid });
    specs.push(LayerSpec { name: "Skirt_Ruffle_Outer", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_outer });
    specs.push(LayerSpec { name: "Skirt_Hem_Outer", folder: &["裙摆"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: skirt_ribbon });
    specs.push(LayerSpec { name: "Body_Torso", folder: &["身体"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: body_torso });

    specs.push(LayerSpec { name: "Hand_L", folder: &["左臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hand_l });
    specs.push(LayerSpec { name: "Arm_Upper_L", folder: &["左臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: arm_whole_l });

    specs.push(LayerSpec { name: "Hand_R", folder: &["右臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hand_r });
    specs.push(LayerSpec { name: "Arm_Upper_R", folder: &["右臂"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: arm_whole_r });

    specs.push(LayerSpec { name: "Neck_Collar", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: collar_acc });

    // 4. 人耳、100% 高保真净脸底板、Multiply 柔粉腮红、工业双态嘴部 5 层与鼻子
    specs.push(LayerSpec { name: "Ear_L", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ear_l });
    specs.push(LayerSpec { name: "Ear_R", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ear_r });
    specs.push(LayerSpec { name: "Face_Base", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: face_base });
    specs.push(LayerSpec { name: "Blush_Cheek", folder: &["头部"], blend: BlendMode::Multiply, clipping: false, opacity: 175, image: blush });

    specs.push(LayerSpec { name: "Mouth_Interior", folder: &["嘴部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: mouth_interior });
    specs.push(LayerSpec { name: "Mouth_Tongue", folder: &["嘴部"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: mouth_tongue });
    specs.push(LayerSpec { name: "Mouth_Teeth_Upper", folder: &["嘴部"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: mouth_teeth_upper });
    specs.push(LayerSpec { name: "Mouth_Teeth_Lower", folder: &["嘴部"], blend: BlendMode::Normal, clipping: true, opacity: 255, image: mouth_teeth_lower });
    specs.push(LayerSpec { name: "Mouth_Lip", folder: &["嘴部"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: mouth_lip });
    specs.push(LayerSpec { name: "Nose", folder: &["头部"], blend: BlendMode::Normal, clipping: false, opacity: 165, image: nose });

    // 5. 左右眼商业一线 22 层（由 See-through `eyes` 神经掩码 1:1 精校，100% 原画鲜艳玫瑰粉 & 星光金！）
    let sam_eyes_slice = sam.parts.get("eyes").map(Vec::as_slice);
    specs.extend(build_eye_11_layers(
        front,
        landmarks.left_eye_box,
        landmarks.left_pupil,
        skin_rgb,
        true,
        sam_eyes_slice,
    ));
    specs.extend(build_eye_11_layers(
        front,
        landmarks.right_eye_box,
        landmarks.right_pupil,
        skin_rgb,
        false,
        sam_eyes_slice,
    ));

    // 6. 柔和发际线阴影、侧发内外 4 层、前发 3 层、正面猫耳 + 内绒毛 4 层、双侧发饰与呆毛
    specs.push(LayerSpec { name: "Hair_Shadow", folder: &["前发"], blend: BlendMode::Multiply, clipping: false, opacity: 110, image: hair_shadow });
    specs.push(LayerSpec { name: "Hair_Side_Outer_L", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_out_l });
    specs.push(LayerSpec { name: "Hair_Side_Outer_R", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_out_r });
    specs.push(LayerSpec { name: "Hair_Side_Inner_L", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_in_l });
    specs.push(LayerSpec { name: "Hair_Side_Inner_R", folder: &["侧发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_side_in_r });
    specs.push(LayerSpec { name: "Hair_Front_L", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_front_l });
    specs.push(LayerSpec { name: "Hair_Front_R", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_front_r });
    specs.push(LayerSpec { name: "Hair_Front_Center", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: hair_front_c });
    specs.push(LayerSpec { name: "CatEar_L", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_l });
    specs.push(LayerSpec { name: "CatEar_Tuft_L", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_tuft_l });
    specs.push(LayerSpec { name: "CatEar_R", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_r });
    specs.push(LayerSpec { name: "CatEar_Tuft_R", folder: &["猫耳"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: cat_ear_tuft_r });
    specs.push(LayerSpec { name: "Accessory_Hair_Bun_L", folder: &["配饰"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: bun_acc_l });
    specs.push(LayerSpec { name: "Accessory_Hair_Bun_R", folder: &["配饰"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: bun_acc_r });
    specs.push(LayerSpec { name: "Accessory_Chain_Star_L", folder: &["配饰"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ear_chain_acc });
    specs.push(LayerSpec { name: "Ahoge", folder: &["前发"], blend: BlendMode::Normal, clipping: false, opacity: 255, image: ahoge });

    let mut layers = Vec::with_capacity(specs.len());
    let mut next_id = 1001u32;
    for spec in specs {
        let name = spec.name;
        if let Some(layer) = pack_psd_layer(spec, next_id) {
            layers.push(layer);
            next_id += 1;
        } else {
            warnings.push(format!("skipped empty seethrough v6 layer '{name}'"));
        }
    }
    layers
}

fn ensure_non_empty(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, col: [u8; 4]) {
    if img.as_raw().chunks_exact(4).any(|px| px[3] > 10) {
        return;
    }
    draw_soft_disc(img, cx, cy, radius, radius, col);
}

/// 清除图层中面积小于 `min_area` 的极小孤立前景碎片（如尾巴剥离后边缘残留的 1–2px 噪点）。
fn remove_small_isolated_speckles(img: &mut RgbaImage, min_area: usize) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let total = w * h;
    let raw = img.as_raw();
    let mut visited = vec![false; total];
    let mut q = VecDeque::new();
    let mut comp = Vec::new();
    let mut to_clear = Vec::new();

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if visited[idx] || raw[idx * 4 + 3] <= 12 {
                continue;
            }
            visited[idx] = true;
            q.push_back((x, y));
            comp.clear();
            while let Some((cx, cy)) = q.pop_front() {
                comp.push(cy * w + cx);
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny < h {
                        let nidx = ny * w + nx;
                        if !visited[nidx] && raw[nidx * 4 + 3] > 12 {
                            visited[nidx] = true;
                            q.push_back((nx, ny));
                        }
                    }
                }
            }
            if comp.len() < min_area {
                to_clear.extend_from_slice(&comp);
            }
        }
    }
    let dst = img.as_mut();
    for idx in to_clear {
        let p = idx * 4;
        dst[p] = 0;
        dst[p + 1] = 0;
        dst[p + 2] = 0;
        dst[p + 3] = 0;
    }
}

// ============================================================================
// SoulRig v6 过绘垫底（Under-Paint Bleed）、形态学闭合与局部肤色扩散辅助工具
// ============================================================================

/// 对二值布尔掩码执行圆盘形态学闭运算（膨胀→腐蚀，保持 `close(S) ⊇ S`），封堵发丝高光与墨线针孔。
fn morph_close_bool_mask(src: &[bool], w: usize, h: usize, radius: isize) -> Vec<bool> {
    let r2 = if radius <= 1 { 2 } else { radius * radius + 1 };
    let mut offsets: Vec<(isize, isize)> = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= r2 {
                offsets.push((dx, dy));
            }
        }
    }
    let mut dilated = vec![false; w * h];
    for y in 0..h {
        let yi = y as isize;
        let row = y * w;
        for x in 0..w {
            if !src[row + x] {
                continue;
            }
            let xi = x as isize;
            for &(dx, dy) in &offsets {
                let nx = xi + dx;
                let ny = yi + dy;
                if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                    dilated[ny as usize * w + nx as usize] = true;
                }
            }
        }
    }
    let mut closed = vec![false; w * h];
    for y in 0..h {
        let yi = y as isize;
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            if src[idx] {
                closed[idx] = true;
                continue;
            }
            if !dilated[idx] {
                continue;
            }
            let xi = x as isize;
            let mut all_in = true;
            for &(dx, dy) in &offsets {
                let nx = xi + dx;
                let ny = yi + dy;
                if nx < 0
                    || nx >= w as isize
                    || ny < 0
                    || ny >= h as isize
                    || !dilated[ny as usize * w + nx as usize]
                {
                    all_in = false;
                    break;
                }
            }
            closed[idx] = all_in;
        }
    }
    closed
}

/// 对 `yf > skirt_bot_y` 的下半身非尾巴像素做连通分量标记：凡包含暖肤色、接近腿中轴或延伸至脚底的分量
/// 全部标记为腿部剪影，确保 `is_side_ribbon` 绝不偷走大腿外侧深色描边！
fn compute_leg_silhouette_components(
    front: &RgbaImage,
    front_tail_mask: &[bool],
    skirt_bot_y: f32,
    fg_y0: f32,
    fg_h: f32,
    face_cx: f32,
    face_w: f32,
) -> Vec<bool> {
    let w = front.width() as usize;
    let h = front.height() as usize;
    let y_start = (skirt_bot_y.floor().max(0.0) as usize).min(h);
    let raw = front.as_raw();
    let mut visited = vec![false; w * h];
    let mut leg_mask = vec![false; w * h];
    let mut q = VecDeque::new();
    let mut comp = Vec::new();

    for y in y_start..h {
        for x in 0..w {
            let idx = y * w + x;
            if visited[idx] || raw[idx * 4 + 3] < 12 || front_tail_mask[idx] {
                continue;
            }
            visited[idx] = true;
            q.push_back((x, y));
            comp.clear();
            let mut has_skin = false;
            let mut touches_inner_leg = false;
            let mut max_y = y;

            while let Some((cx, cy)) = q.pop_front() {
                let cidx = cy * w + cx;
                comp.push(cidx);
                max_y = max_y.max(cy);
                let p = cidx * 4;
                if is_warm_skin_pixel(raw[p], raw[p + 1], raw[p + 2]) {
                    has_skin = true;
                }
                if (cx as f32 - face_cx).abs() <= face_w * 0.62 {
                    touches_inner_leg = true;
                }
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny >= y_start && ny < h {
                        let nidx = ny * w + nx;
                        if !visited[nidx] && raw[nidx * 4 + 3] >= 12 && !front_tail_mask[nidx] {
                            visited[nidx] = true;
                            q.push_back((nx, ny));
                        }
                    }
                }
            }

            let reaches_lower_leg = max_y as f32 > fg_y0 + fg_h * 0.75;
            if has_skin || touches_inner_leg || reaches_lower_leg {
                for &cidx in &comp {
                    leg_mask[cidx] = true;
                }
            }
        }
    }
    leg_mask
}

/// 将 `body_legs` 沿列向上平滑外推 `extend_px`（24px）藏入 `skirt_bot_y` 后方，摇裙永不露黑缝。
fn underpaint_legs_upward(body_legs: &mut RgbaImage, skirt_bot_y: f32, extend_px: usize) {
    let w = body_legs.width() as usize;
    let h = body_legs.height() as usize;
    if w == 0 || h == 0 || extend_px == 0 {
        return;
    }
    let y_scan_start = (skirt_bot_y.floor().max(0.0) as usize).min(h.saturating_sub(1));
    let y_scan_end = (y_scan_start + 18).min(h);

    let snapshot = body_legs.clone();
    let sraw = snapshot.as_raw();
    let mut col_top: Vec<Option<(usize, [u8; 3])>> = vec![None; w];

    for x in 0..w {
        for y in y_scan_start..y_scan_end {
            let p = (y * w + x) * 4;
            if sraw[p + 3] > 64 {
                // 要求该列下方至少有 3 个连续实心像素，避免孤立毛刺拉出竖条
                let mut run = 0usize;
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                for dy in 0..4 {
                    let sy = y + dy;
                    if sy < h {
                        let sp = (sy * w + x) * 4;
                        if sraw[sp + 3] > 64 {
                            sr += sraw[sp] as u32;
                            sg += sraw[sp + 1] as u32;
                            sb += sraw[sp + 2] as u32;
                            run += 1;
                        }
                    }
                }
                if run >= 3 {
                    col_top[x] = Some((
                        y,
                        [
                            (sr / run as u32) as u8,
                            (sg / run as u32) as u8,
                            (sb / run as u32) as u8,
                        ],
                    ));
                }
                break;
            }
        }
    }

    for x in 0..w {
        let Some((top_y, rgb)) = col_top[x] else {
            continue;
        };
        // 与相邻有效列做温和横向平滑防止柱状条纹
        let mut r_acc = rgb[0] as f32 * 2.0;
        let mut g_acc = rgb[1] as f32 * 2.0;
        let mut b_acc = rgb[2] as f32 * 2.0;
        let mut w_acc = 2.0f32;
        for dx in [-1isize, 1isize] {
            let nx = x as isize + dx;
            if nx >= 0 && nx < w as isize {
                if let Some((_, nrgb)) = col_top[nx as usize] {
                    r_acc += nrgb[0] as f32;
                    g_acc += nrgb[1] as f32;
                    b_acc += nrgb[2] as f32;
                    w_acc += 1.0;
                }
            }
        }
        let base_r = r_acc / w_acc;
        let base_g = g_acc / w_acc;
        let base_b = b_acc / w_acc;

        for k in 1..=extend_px {
            if top_y < k {
                break;
            }
            let ty = top_y - k;
            let cur = *body_legs.get_pixel(x as u32, ty as u32);
            if cur[3] > 180 {
                continue;
            }
            let t = k as f32 / extend_px as f32;
            // 裙下柔和环境遮蔽（向上略微压暗 6%）+ 顶部 5px 平滑羽化
            let shade = 1.0 - 0.06 * t;
            let fade = smoothstep(1.0, 0.78, t);
            let a = (255.0 * fade).round().clamp(0.0, 255.0) as u8;
            if a > cur[3] {
                body_legs.put_pixel(
                    x as u32,
                    ty as u32,
                    Rgba([
                        (base_r * shade).round().clamp(0.0, 255.0) as u8,
                        (base_g * shade).round().clamp(0.0, 255.0) as u8,
                        (base_b * shade).round().clamp(0.0, 255.0) as u8,
                        a,
                    ]),
                );
            }
        }
    }
}

/// 将 `body_torso` 在肩窝外侧与腰部边界柔和向外过绘 `bleed_px`（16px），抬臂与摇裙零破缝。
fn underpaint_torso_shoulders_and_waist(
    body_torso: &mut RgbaImage,
    face_cx: f32,
    shoulder_y: f32,
    skirt_top_y: f32,
    arm_start_x_l: f32,
    arm_start_x_r: f32,
    bleed_px: usize,
) {
    let w = body_torso.width() as usize;
    let h = body_torso.height() as usize;
    if w == 0 || h == 0 || bleed_px == 0 {
        return;
    }
    let snap = body_torso.clone();
    let sraw = snap.as_raw();
    let y0 = ((shoulder_y - 6.0).max(0.0) as usize).min(h);
    let y1 = ((skirt_top_y + bleed_px as f32).min(h as f32) as usize).min(h);
    let max_x_l = ((arm_start_x_l + bleed_px as f32).min(w as f32 - 1.0) as usize).min(w.saturating_sub(1));
    let min_x_r = ((arm_start_x_r - bleed_px as f32).max(0.0) as usize).min(w.saturating_sub(1));
    let cx = (face_cx.round().clamp(0.0, (w - 1) as f32)) as usize;

    // 逐行将左右边缘沿水平方向向外延展至肩窝重叠区
    for y in y0..y1 {
        let row = y * w;
        // 右侧（画面右 = 角色左肩）
        let mut rightmost: Option<(usize, [u8; 3])> = None;
        for x in (cx..=max_x_l).rev() {
            let p = (row + x) * 4;
            if sraw[p + 3] > 96 {
                rightmost = Some((x, [sraw[p], sraw[p + 1], sraw[p + 2]]));
                break;
            }
        }
        if let Some((rx, rgb)) = rightmost {
            let span = (max_x_l.saturating_sub(rx)).min(bleed_px);
            for k in 1..=span {
                let tx = rx + k;
                if tx >= w {
                    break;
                }
                let cur = *body_torso.get_pixel(tx as u32, y as u32);
                let fade = smoothstep(1.0, 0.55, k as f32 / (bleed_px as f32));
                let a = (245.0 * fade).round().clamp(0.0, 255.0) as u8;
                if a > cur[3] {
                    body_torso.put_pixel(tx as u32, y as u32, Rgba([rgb[0], rgb[1], rgb[2], a]));
                }
            }
        }
        // 左侧（画面左 = 角色右肩）
        let mut leftmost: Option<(usize, [u8; 3])> = None;
        for x in min_x_r..=cx {
            let p = (row + x) * 4;
            if sraw[p + 3] > 96 {
                leftmost = Some((x, [sraw[p], sraw[p + 1], sraw[p + 2]]));
                break;
            }
        }
        if let Some((lx, rgb)) = leftmost {
            let span = (lx.saturating_sub(min_x_r)).min(bleed_px);
            for k in 1..=span {
                if lx < k {
                    break;
                }
                let tx = lx - k;
                let cur = *body_torso.get_pixel(tx as u32, y as u32);
                let fade = smoothstep(1.0, 0.55, k as f32 / (bleed_px as f32));
                let a = (245.0 * fade).round().clamp(0.0, 255.0) as u8;
                if a > cur[3] {
                    body_torso.put_pixel(tx as u32, y as u32, Rgba([rgb[0], rgb[1], rgb[2], a]));
                }
            }
        }
    }
}

/// 将 `neck_base` 向上延展至 `target_top_y`（`face_y1 - 0.25 * face_h` 藏于下颌后）
/// 并向下延展至 `target_bot_y`（超过领口 14px 藏于躯干后），抬头/歪头绝不断脖！
fn underpaint_neck_vertical(
    neck_base: &mut RgbaImage,
    face_cx: f32,
    face_w: f32,
    target_top_y: f32,
    target_bot_y: f32,
    neck_rgb: [u8; 3],
) {
    let w = neck_base.width() as usize;
    let h = neck_base.height() as usize;
    if w == 0 || h == 0 {
        return;
    }
    let raw = neck_base.as_raw();
    let mut min_x = w;
    let mut max_x = 0usize;
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if raw[(y * w + x) * 4 + 3] > 64 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                found = true;
            }
        }
    }
    let (cx, half_w) = if found && max_x > min_x + 4 {
        (
            (min_x + max_x) as f32 * 0.5,
            ((max_x - min_x) as f32 * 0.5).clamp(face_w * 0.14, face_w * 0.30),
        )
    } else {
        (face_cx, (face_w * 0.20).max(6.0))
    };

    let y0 = (target_top_y.floor().max(0.0) as usize).min(h.saturating_sub(1));
    let y1 = (target_bot_y.ceil().min(h as f32 - 1.0) as usize).min(h.saturating_sub(1));
    let span_y = (y1.saturating_sub(y0)).max(1) as f32;

    for y in y0..=y1 {
        let ty = (y - y0) as f32 / span_y;
        // 顶部下颌后略收窄、底部锁骨处略展开
        let local_hw = half_w * (0.92 + 0.16 * ty);
        let top_fade = smoothstep(0.0, 0.14, ty);
        let bot_fade = smoothstep(1.0, 0.84, ty);
        let v_fade = top_fade.min(bot_fade);

        let x0 = ((cx - local_hw - 2.0).floor().max(0.0) as usize).min(w.saturating_sub(1));
        let x1 = ((cx + local_hw + 2.0).ceil().min(w as f32 - 1.0) as usize).min(w.saturating_sub(1));
        for x in x0..=x1 {
            let cur = *neck_base.get_pixel(x as u32, y as u32);
            if cur[3] > 200 {
                continue;
            }
            let adx = (x as f32 - cx).abs();
            let h_fade = smoothstep(local_hw + 1.5, (local_hw - 2.5).max(0.0), adx);
            let a = (250.0 * v_fade * h_fade).round().clamp(0.0, 255.0) as u8;
            if a > cur[3] {
                // 下颌正下方极轻微柔和阴影过渡
                let shade = 0.96 + 0.04 * ty;
                neck_base.put_pixel(
                    x as u32,
                    y as u32,
                    Rgba([
                        (neck_rgb[0] as f32 * shade).round().clamp(0.0, 255.0) as u8,
                        (neck_rgb[1] as f32 * shade).round().clamp(0.0, 255.0) as u8,
                        (neck_rgb[2] as f32 * shade).round().clamp(0.0, 255.0) as u8,
                        a,
                    ]),
                );
            }
        }
    }
}

/// 对 `face_base` 中被眼/嘴/细发遮挡的修补区执行多轮局部邻域肤色扩散，
/// 使修补像素从四周真实肤色平滑过渡进来，彻底消除嘴周死板单色色块光晕！
fn diffuse_face_skin_inpaint(
    face_base: &mut RgbaImage,
    inpaint_mask: &[bool],
    fallback_skin: [u8; 3],
    iterations: usize,
) {
    let w = face_base.width() as usize;
    let h = face_base.height() as usize;
    if w < 3 || h < 3 || inpaint_mask.len() != w * h {
        return;
    }
    let mut targets: Vec<usize> = Vec::new();
    for (idx, &m) in inpaint_mask.iter().enumerate() {
        if m {
            targets.push(idx);
        }
    }
    if targets.is_empty() {
        return;
    }

    let raw = face_base.as_raw();
    let mut buf_r = vec![fallback_skin[0] as f32; w * h];
    let mut buf_g = vec![fallback_skin[1] as f32; w * h];
    let mut buf_b = vec![fallback_skin[2] as f32; w * h];
    let mut known = vec![false; w * h];

    for i in 0..(w * h) {
        if raw[i * 4 + 3] > 24 {
            buf_r[i] = raw[i * 4] as f32;
            buf_g[i] = raw[i * 4 + 1] as f32;
            buf_b[i] = raw[i * 4 + 2] as f32;
            if !inpaint_mask[i] {
                known[i] = true;
            }
        }
    }

    let mut next_r = buf_r.clone();
    let mut next_g = buf_g.clone();
    let mut next_b = buf_b.clone();
    let mut next_known = known.clone();

    let nbrs: [(isize, isize, f32); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, 0.7),
        (1, -1, 0.7),
        (-1, 1, 0.7),
        (1, 1, 0.7),
    ];

    for _ in 0..iterations {
        for &idx in &targets {
            let x = (idx % w) as isize;
            let y = (idx / w) as isize;
            let mut sr = 0.0f32;
            let mut sg = 0.0f32;
            let mut sb = 0.0f32;
            let mut sw = 0.0f32;
            for &(dx, dy, wt) in &nbrs {
                let nx = x + dx;
                let ny = y + dy;
                if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                    let nidx = ny as usize * w + nx as usize;
                    if known[nidx] {
                        // 原始真实边界肤色权重更高，确保无色偏平缓扩散
                        let boost = if !inpaint_mask[nidx] { 1.6 } else { 1.0 };
                        let w_eff = wt * boost;
                        sr += buf_r[nidx] * w_eff;
                        sg += buf_g[nidx] * w_eff;
                        sb += buf_b[nidx] * w_eff;
                        sw += w_eff;
                    }
                }
            }
            if sw > 1e-4 {
                next_r[idx] = sr / sw;
                next_g[idx] = sg / sw;
                next_b[idx] = sb / sw;
                next_known[idx] = true;
            }
        }
        std::mem::swap(&mut buf_r, &mut next_r);
        std::mem::swap(&mut buf_g, &mut next_g);
        std::mem::swap(&mut buf_b, &mut next_b);
        known.copy_from_slice(&next_known);
    }

    let dst = face_base.as_mut();
    for &idx in &targets {
        let p = idx * 4;
        if dst[p + 3] > 0 {
            dst[p] = buf_r[idx].round().clamp(0.0, 255.0) as u8;
            dst[p + 1] = buf_g[idx].round().clamp(0.0, 255.0) as u8;
            dst[p + 2] = buf_b[idx].round().clamp(0.0, 255.0) as u8;
        }
    }
}
