//! `soul-stage` 路线 B：二游级精品微动立绘引擎 (`MicroMotionActor`)。
//!
//! 同时支持两种生产形态：
//! 1. **单图即刻高定微动 (`MicroMotionActor::from_single_portrait_png`)**：
//!    对任意零白边透明立绘 (`portraits/<theme>.png` 或 `stage-mascot.png`) 零拆分直接挂载
//!    `12x16` 非对称胸廓柔和呼吸网格 + 鼠标 2.5D 伪深度轻视差 + 脚底锚定锁死 + 底部柔和羽化 + 环境光色乘；
//! 2. **完整 `.microrig` 目录或单文件自校验容器**：
//!    在 `master` 主呼吸视差网格之上，叠加**亚像素同坐标锁位**的局部羽化差分贴片
//!    (`eye_closed`, `eye_smile`, `mouth_closed`, `mouth_half`, `mouth_open`, `mouth_smile`, `cheek_blush`)
//!    以及由二阶阻尼弹簧 (`SecondOrderSpring2D`) 驱动的外延悬挂部件（飘逸发绺 / 晶蝶发饰 / 大肥鱼鲸尾）。

use std::collections::{BTreeMap, HashMap};
use std::f32::consts::TAU;
use std::path::Path;
use std::sync::{Arc, Mutex};

use eframe::glow::HasContext;
use egui::{vec2, Painter};
use serde::{Deserialize, Serialize};

use super::gl_common::{
    build_stage_ortho_mvp, compile_gl_program, crc32_ieee, decode_image_to_premultiplied_rgba8,
    estimate_rgba8_vram_bytes, f32_slice_as_bytes, glow, read_file_no_symlink,
    sanitize_triangle_indices, u32_slice_as_bytes, upload_premultiplied_rgba8_texture,
    verify_path_no_symlink, GlInitCleanupGuard, StageGlStateGuard, StageGlViewport,
};
use super::{
    ActorCapabilities, ActorKind, BottomFeather, StageActor, StageAffectiveInput, StageAmbientTint,
    StageHitOutcome, StageRenderViewport,
};
use crate::affective::AffectiveState;
use crate::live2d::Live2DAction;

/// `.microrig` 单文件二进制容器魔数。
pub const MICRORIG_MAGIC: &[u8; 8] = b"MICRORIG";
/// `.microrig` 单文件容器版本。
pub const MICRORIG_CONTAINER_VERSION: u16 = 1;
/// `.microrig` 单文件容器最大图像块数量（v4 提升至 1024 以支持 6 姿势双向过渡帧）。
pub const MAX_BLOB_COUNT: usize = 1024;
/// 单张图像或容器最大安全体积（64 MiB）。
const MAX_MICRORIG_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// 清单 JSON 最大安全体积（1 MiB）。
const MAX_MANIFEST_JSON_BYTES: u64 = 1024 * 1024;
/// OpenGL 单槽流式过渡帧纹理保留键名（避免与静态贴图键冲突）。
const CLIP_STREAM_TEX_KEY: &str = "__microrig_clip_stream__";
/// 过渡动画切片首尾无缝交接羽化帧数。
const CLIP_SEAM_FEATHER_FRAMES: f32 = 2.0;

/// 主立绘呼吸视差网格列数（12 列 -> 13 列顶点）。
pub const GRID_COLS: usize = 12;
/// 主立绘呼吸视差网格行数（16 行 -> 17 行顶点）。
pub const GRID_ROWS: usize = 16;
/// 局部差分贴片与外延部件细分网格阶数（4x4 -> 25 顶点，精确贴合主网格曲面）。
const PATCH_SUBDIV: usize = 4;
/// 多姿势平滑交叉淡入淡出时长（秒，280ms 零黑闪过渡）。
pub const POSE_CROSSFADE_DURATION_SEC: f32 = 0.28;
/// 交互或动作触发的临时姿势保持时长（秒）。
const INTERACTION_POSE_HOLD_SEC: f32 = 2.8;

fn default_schema_version() -> u32 {
    1
}
fn default_master_image() -> String {
    "master.png".to_string()
}
fn default_breath_amp_y() -> f32 {
    0.0052
}
fn default_breath_amp_x() -> f32 {
    0.0065
}
fn default_breath_period_sec() -> f32 {
    3.8
}
fn default_parallax_px() -> [f32; 2] {
    [13.5, 8.5]
}
fn default_feather_uv() -> f32 {
    0.085
}
fn default_spring_freq_hz() -> f32 {
    1.75
}
fn default_spring_damping() -> f32 {
    0.38
}
fn default_wind_amp_deg() -> f32 {
    6.5
}
fn default_parallax_scale() -> f32 {
    1.15
}
fn default_tip_dir() -> [f32; 2] {
    [0.0, 1.0]
}
fn default_clip_fps() -> f32 {
    24.0
}
fn sanitize_clip_fps(fps: f32) -> f32 {
    if fps.is_finite() && fps > 0.0 {
        fps.clamp(1.0, 120.0)
    } else {
        default_clip_fps()
    }
}

/// 局部差分 ROI 贴片语义角色（v2 扩展：支持眼白衬底、左右追视虹膜与半闭眼柔化）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoiPatchRole {
    EyeSclera,
    EyeIrisL,
    EyeIrisR,
    EyeHalf,
    EyeClosed,
    EyeSmile,
    MouthClosed,
    MouthHalf,
    MouthOpen,
    MouthSmile,
    CheekBlush,
    Custom,
}

/// 同坐标锁位局部羽化差分贴片定义。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoiPatchSpec {
    pub id: String,
    pub role: RoiPatchRole,
    pub image: String,
    /// 在原画布像素坐标系中的精确包围盒 `[x, y, width, height]`
    #[serde(alias = "rectPx")]
    pub rect_px: [u32; 4],
    /// UV 边缘柔和羽化带宽（`0.0..=0.45`）
    #[serde(default = "default_feather_uv", alias = "featherUv")]
    pub feather_uv: f32,
    #[serde(default, alias = "zOrder")]
    pub z_order: i32,
    /// 虹膜安全追视像素范围 `[max_x, max_y]`（当 `role` 为 `EyeIrisL`/`EyeIrisR` 且全为 0 时默认使用 `[6.0, 3.5]`）
    #[serde(default, alias = "gazeShiftPx")]
    pub gaze_shift_px: [f32; 2],
}

/// 外延二阶弹簧悬挂部件定义（飘逸长发绺 / 晶蝶发饰 / 深海鲸尾）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpringAppendageSpec {
    pub id: String,
    pub image: String,
    /// 在原画布像素坐标系中的包围盒 `[x, y, width, height]`
    pub rect_px: [u32; 4],
    /// 部件根部旋转锚点（原画布像素坐标 `[px, py]`）
    pub pivot_px: [f32; 2],
    /// 从锚点指向摆动末端的归一化主轴方向（如垂发 `[0.0, 1.0]`，斜出鲸尾 `[0.8, -0.6]`）
    #[serde(default = "default_tip_dir")]
    pub tip_dir: [f32; 2],
    /// 固有振动频率（Hz）
    #[serde(default = "default_spring_freq_hz")]
    pub freq_hz: f32,
    /// 阻尼比 `zeta`（`< 1.0` 为欠阻尼灵动回弹）
    #[serde(default = "default_spring_damping")]
    pub damping_ratio: f32,
    /// 自然微风与脉冲最大摆角（度）
    #[serde(default = "default_wind_amp_deg")]
    pub wind_amp_deg: f32,
    /// 相对主网格的额外视差放大倍率
    #[serde(default = "default_parallax_scale")]
    pub parallax_scale: f32,
    /// `< 0` 绘制在身体底层（如后发/鲸尾），`>= 0` 绘制在身体上层（如晶蝶/前发）
    #[serde(default)]
    pub z_order: i32,
}

/// 过渡动画切片定义（MicroRig v4：进入/退出动作的单次 WebP/PNG 序列帧）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TransitionClipSpec {
    #[serde(default = "default_clip_fps")]
    pub fps: f32,
    pub frames: Vec<String>,
}

/// 多姿势差分变体定义（Visual Novel / 二游差分立绘平滑交叉淡入淡出 + v4 过渡动画切片）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PoseVariantSpec {
    pub id: String,
    /// 规范动作键：`"happy" | "think" | "focus" | "alert" | "shy" | "sleepy" | "speaking" | "idle"`
    pub action: String,
    /// 相对图像路径（如 `"poses/happy.png"`），存储于 `.microrig` 目录或单文件容器内
    pub image: String,
    #[serde(default)]
    pub label: String,
    /// 可选关联动作 ID（如 `"wink_playful"`, `"shy_fidget"`, `"wave_hello"`, `"butterfly_twirl"`）
    #[serde(default, alias = "motionIds")]
    pub motion_ids: Vec<String>,
    /// 可选进入动作过渡切片（Idle -> Pose）
    #[serde(default, alias = "enterClip")]
    pub enter_clip: Option<TransitionClipSpec>,
    /// 可选退出动作过渡切片（Pose -> Idle；缺省时自动倒放 `enter_clip`）
    #[serde(default, alias = "exitClip")]
    pub exit_clip: Option<TransitionClipSpec>,
}

/// 归一化触控交互热点。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MicroHitRegion {
    pub id: String,
    pub label: String,
    /// 归一化包围盒 `[x0, y0, x1, y1]` (`0.0..=1.0`)
    pub rect: [f32; 4],
    #[serde(default)]
    pub motion_id: Option<String>,
    #[serde(default)]
    pub whispers: Vec<String>,
}

/// `.microrig` 清单结构（原生双向兼容 `snake_case` 与 Creative Studio v4.3 `camelCase` `microrig.json`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MicroRigManifest {
    #[serde(default = "default_schema_version", alias = "schemaVersion")]
    pub schema_version: u32,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, alias = "canvasWidth")]
    pub canvas_width: u32,
    #[serde(default, alias = "canvasHeight")]
    pub canvas_height: u32,
    #[serde(
        default = "default_master_image",
        alias = "masterFile",
        alias = "masterImage"
    )]
    pub master_image: String,
    #[serde(default = "default_breath_amp_y", alias = "breathAmpY")]
    pub breath_amp_y: f32,
    #[serde(default = "default_breath_amp_x", alias = "breathAmpX")]
    pub breath_amp_x: f32,
    #[serde(default = "default_breath_period_sec", alias = "breathPeriodSec")]
    pub breath_period_sec: f32,
    #[serde(default = "default_parallax_px", alias = "parallaxPx")]
    pub parallax_px: [f32; 2],
    #[serde(default, alias = "roiPatches")]
    pub roi_patches: Vec<RoiPatchSpec>,
    #[serde(default, alias = "springAppendages")]
    pub spring_appendages: Vec<SpringAppendageSpec>,
    #[serde(default, alias = "hitRegions")]
    pub hit_regions: Vec<MicroHitRegion>,
    #[serde(default, alias = "poseVariants")]
    pub pose_variants: Vec<PoseVariantSpec>,
}

impl MicroRigManifest {
    pub fn normalize_studio_compat(&mut self, fallback_id: &str) {
        if self.name.trim().is_empty() {
            self.name = if !self.id.trim().is_empty() {
                self.id.clone()
            } else {
                fallback_id.to_string()
            };
        }
        if self.id.trim().is_empty() {
            self.id = self.name.clone();
        }
        if self.hit_regions.is_empty() {
            self.hit_regions = default_portrait_hit_regions();
        }
    }
    pub fn single_portrait_default(id: impl Into<String>, width: u32, height: u32) -> Self {
        let id_str = id.into();
        Self {
            schema_version: 1,
            name: id_str.clone(),
            id: id_str,
            canvas_width: width,
            canvas_height: height,
            master_image: "master.png".to_string(),
            breath_amp_y: default_breath_amp_y(),
            breath_amp_x: default_breath_amp_x(),
            breath_period_sec: default_breath_period_sec(),
            parallax_px: default_parallax_px(),
            roi_patches: Vec::new(),
            spring_appendages: Vec::new(),
            hit_regions: default_portrait_hit_regions(),
            pose_variants: Vec::new(),
        }
    }
}

fn default_portrait_hit_regions() -> Vec<MicroHitRegion> {
    vec![
        MicroHitRegion {
            id: "head_pat".to_string(),
            label: "头顶轻抚".to_string(),
            rect: [0.26, 0.04, 0.68, 0.22],
            motion_id: Some("shy_fidget".to_string()),
            whispers: vec![
                "收到轻抚互动，微风与呼吸节律已共鸣。".to_string(),
                "星潮轻拂发梢，随时听候调度。".to_string(),
            ],
        },
        MicroHitRegion {
            id: "hairpin_butterfly".to_string(),
            label: "晶蝶发饰".to_string(),
            rect: [0.68, 0.05, 0.88, 0.24],
            motion_id: Some("butterfly_twirl".to_string()),
            whispers: vec!["银蝶发饰轻颤，流苏已随微风起舞。".to_string()],
        },
        MicroHitRegion {
            id: "cheek_poke".to_string(),
            label: "轻戳脸颊".to_string(),
            rect: [0.32, 0.22, 0.68, 0.36],
            motion_id: Some("wink_playful".to_string()),
            whispers: vec!["视线已锁定，正在专注倾听。".to_string()],
        },
        MicroHitRegion {
            id: "shoulder_tap".to_string(),
            label: "肩侧轻拍".to_string(),
            rect: [0.20, 0.36, 0.80, 0.68],
            motion_id: Some("happy_cheer".to_string()),
            whispers: vec!["状态满格，随时准备出发。".to_string()],
        },
    ]
}

#[inline]
fn role_default_draw_rank(role: RoiPatchRole) -> i32 {
    match role {
        RoiPatchRole::EyeSclera => 10,
        RoiPatchRole::EyeIrisL | RoiPatchRole::EyeIrisR => 20,
        RoiPatchRole::CheekBlush => 25,
        RoiPatchRole::EyeHalf => 30,
        RoiPatchRole::EyeClosed => 40,
        RoiPatchRole::EyeSmile => 50,
        RoiPatchRole::MouthClosed
        | RoiPatchRole::MouthHalf
        | RoiPatchRole::MouthOpen
        | RoiPatchRole::MouthSmile => 60,
        RoiPatchRole::Custom => 70,
    }
}

/// 校验 `.microrig` 内部资源相对路径，严格禁止绝对路径、盘符前缀、空字节与 `..` 路径穿越。
fn validate_microrig_rel_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() || rel.len() > u16::MAX as usize {
        return Err(format!("非法 microrig 资源路径长度: '{rel}'"));
    }
    if rel.contains('\0') || rel.contains(':') {
        return Err(format!("安全限制：microrig 资源路径含非法字符 '{rel}'"));
    }
    if rel.starts_with('/') || rel.starts_with('\\') {
        return Err(format!("安全限制：microrig 资源路径禁止绝对路径 '{rel}'"));
    }
    for seg in rel.split(['/', '\\']) {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("安全限制：microrig 资源路径含非法片段 '{rel}'"));
        }
    }
    for comp in Path::new(rel).components() {
        if !matches!(comp, std::path::Component::Normal(_)) {
            return Err(format!("安全限制：microrig 资源路径禁止目录穿越 '{rel}'"));
        }
    }
    Ok(())
}

fn validate_manifest_asset_paths(manifest: &MicroRigManifest) -> Result<(), String> {
    validate_microrig_rel_path(&manifest.master_image)?;
    for patch in &manifest.roi_patches {
        validate_microrig_rel_path(&patch.image)?;
    }
    for app in &manifest.spring_appendages {
        validate_microrig_rel_path(&app.image)?;
    }
    for pose in &manifest.pose_variants {
        validate_microrig_rel_path(&pose.image)?;
        if let Some(clip) = &pose.enter_clip {
            for frame_path in &clip.frames {
                validate_microrig_rel_path(frame_path)?;
            }
        }
        if let Some(clip) = &pose.exit_clip {
            for frame_path in &clip.frames {
                validate_microrig_rel_path(frame_path)?;
            }
        }
    }
    Ok(())
}

/// 将 `MicroRigManifest` 与命名图像字节映射打包为单文件 `.microrig` 自校验容器。
pub fn pack_microrig_container(
    manifest: &MicroRigManifest,
    blobs: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<u8>, String> {
    validate_manifest_asset_paths(manifest)?;
    let manifest_bytes =
        serde_json::to_vec(manifest).map_err(|e| format!("序列化 microrig 清单失败: {e}"))?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_JSON_BYTES {
        return Err("microrig 清单体积超出安全上限".to_string());
    }
    if blobs.len() > MAX_BLOB_COUNT {
        return Err(format!("microrig 图像块数量超出上限 ({MAX_BLOB_COUNT})"));
    }

    let mut out = Vec::new();
    out.extend_from_slice(MICRORIG_MAGIC);
    out.extend_from_slice(&MICRORIG_CONTAINER_VERSION.to_le_bytes());
    out.extend_from_slice(&(blobs.len() as u16).to_le_bytes());
    out.extend_from_slice(&(manifest_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32_ieee(&manifest_bytes).to_le_bytes());
    out.extend_from_slice(&manifest_bytes);

    for (name, data) in blobs {
        validate_microrig_rel_path(name)?;
        if data.is_empty() || (data.len() as u64) > MAX_MICRORIG_FILE_BYTES {
            return Err(format!("图像块 '{name}' 体积非法 ({} 字节)", data.len()));
        }
        let name_bytes = name.as_bytes();
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc32_ieee(data).to_le_bytes());
        out.extend_from_slice(data);
    }
    Ok(out)
}

/// 解包并校验单文件 `.microrig` 二进制容器。
pub fn unpack_microrig_container(
    bytes: &[u8],
) -> Result<(MicroRigManifest, HashMap<String, Vec<u8>>), String> {
    if bytes.len() < 20 || &bytes[0..8] != MICRORIG_MAGIC {
        return Err("无效的 .microrig 容器头".to_string());
    }
    let version = u16::from_le_bytes([bytes[8], bytes[9]]);
    if version != MICRORIG_CONTAINER_VERSION {
        return Err(format!("不支持的 .microrig 容器版本: {version}"));
    }
    let blob_count = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
    if blob_count > MAX_BLOB_COUNT {
        return Err(format!(
            "容器图像块数量超过安全上限 ({blob_count} > {MAX_BLOB_COUNT})"
        ));
    }
    let manifest_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let manifest_crc = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if manifest_len == 0 || (manifest_len as u64) > MAX_MANIFEST_JSON_BYTES {
        return Err("容器清单长度非法".to_string());
    }
    let mut cursor = 20usize;
    let manifest_end = cursor
        .checked_add(manifest_len)
        .ok_or_else(|| "容器清单偏移溢出".to_string())?;
    if manifest_end > bytes.len() {
        return Err("容器清单数据截断".to_string());
    }
    let manifest_slice = &bytes[cursor..manifest_end];
    if crc32_ieee(manifest_slice) != manifest_crc {
        return Err("容器清单 CRC32 校验失败".to_string());
    }
    let manifest: MicroRigManifest = serde_json::from_slice(manifest_slice)
        .map_err(|e| format!("解析容器清单 JSON 失败: {e}"))?;
    validate_manifest_asset_paths(&manifest)?;
    cursor = manifest_end;

    let mut blobs = HashMap::with_capacity(blob_count);
    for idx in 0..blob_count {
        if cursor.saturating_add(2) > bytes.len() {
            return Err(format!("图像块 #{idx} 名称长度截断"));
        }
        let name_len = u16::from_le_bytes([bytes[cursor], bytes[cursor + 1]]) as usize;
        cursor += 2;
        let meta_end = cursor
            .checked_add(name_len)
            .and_then(|v| v.checked_add(8))
            .ok_or_else(|| "图像块元数据溢出".to_string())?;
        if meta_end > bytes.len() {
            return Err(format!("图像块 #{idx} 元数据截断"));
        }
        let name = std::str::from_utf8(&bytes[cursor..cursor + name_len])
            .map_err(|e| format!("图像块名称 UTF-8 非法: {e}"))?
            .to_string();
        validate_microrig_rel_path(&name)?;
        cursor += name_len;
        let data_len = u32::from_le_bytes([
            bytes[cursor],
            bytes[cursor + 1],
            bytes[cursor + 2],
            bytes[cursor + 3],
        ]) as usize;
        if data_len == 0 || (data_len as u64) > MAX_MICRORIG_FILE_BYTES {
            return Err(format!("图像块 '{name}' 体积超出安全限制"));
        }
        let expected_crc = u32::from_le_bytes([
            bytes[cursor + 4],
            bytes[cursor + 5],
            bytes[cursor + 6],
            bytes[cursor + 7],
        ]);
        cursor += 8;
        let data_end = cursor
            .checked_add(data_len)
            .ok_or_else(|| "图像块长度溢出".to_string())?;
        if data_end > bytes.len() {
            return Err(format!("图像块 '{name}' 数据截断"));
        }
        let payload = &bytes[cursor..data_end];
        if crc32_ieee(payload) != expected_crc {
            return Err(format!("图像块 '{name}' CRC32 校验失败"));
        }
        blobs.insert(name, payload.to_vec());
        cursor = data_end;
    }

    Ok((manifest, blobs))
}

/// 二阶阻尼弹簧振子（固定最大子步积分，任意低帧率下 100% 数值稳定不发散）。
#[derive(Debug, Clone, Copy)]
pub struct SecondOrderSpring2D {
    pub pos: [f32; 2],
    pub vel: [f32; 2],
    freq_hz: f32,
    damping_ratio: f32,
}

impl SecondOrderSpring2D {
    pub fn new(freq_hz: f32, damping_ratio: f32) -> Self {
        Self {
            pos: [0.0, 0.0],
            vel: [0.0, 0.0],
            freq_hz: freq_hz.clamp(0.25, 12.0),
            damping_ratio: damping_ratio.clamp(0.08, 2.0),
        }
    }

    pub fn inject_impulse(&mut self, vx: f32, vy: f32) {
        self.vel[0] = (self.vel[0] + vx).clamp(-45.0, 45.0);
        self.vel[1] = (self.vel[1] + vy).clamp(-45.0, 45.0);
    }

    pub fn step(&mut self, target: [f32; 2], dt_raw: f32) {
        if !dt_raw.is_finite() || dt_raw <= 0.0 {
            return;
        }
        let total_dt = dt_raw.clamp(0.0005, 0.10);
        let omega = TAU * self.freq_hz;
        let k = omega * omega;
        let c = 2.0 * self.damping_ratio * omega;

        // 自动分子步保证 omega * sub_dt < 0.45，半隐式欧拉严格稳定
        let substeps = ((total_dt / 0.008).ceil() as usize).clamp(1, 16);
        let h = total_dt / substeps as f32;
        for _ in 0..substeps {
            for axis in 0..2 {
                let force = k * (target[axis] - self.pos[axis]) - c * self.vel[axis];
                self.vel[axis] += force * h;
                self.pos[axis] += self.vel[axis] * h;
            }
        }
    }

    pub fn kinetic_energy(&self) -> f32 {
        self.vel[0] * self.vel[0] + self.vel[1] * self.vel[1]
    }
}

#[derive(Clone)]
struct DecodedPremulImage {
    id: String,
    width: u32,
    height: u32,
    premul_rgba: Arc<Vec<u8>>,
    estimated_vram: u64,
}

#[derive(Clone)]
struct DrawBatch {
    tex_key: String,
    /// 交错 `[x, y, u, v]` 顶点数据（画布像素坐标）
    vertices_xyuv: Vec<f32>,
    indices: Vec<u32>,
    opacity: f32,
    feather_uv: f32,
    apply_bottom_feather: bool,
}

#[derive(Clone)]
struct EvaluatedMicroScene {
    canvas_w: u32,
    canvas_h: u32,
    batches: Vec<DrawBatch>,
    ambient: StageAmbientTint,
    bottom_feather: BottomFeather,
    clip_frame: Option<Arc<DecodedPremulImage>>,
    clip_frame_seq: u64,
    clip_opacity: f32,
    clip_edge_bg_tex_key: Option<String>,
    clip_edge_bg_opacity: f32,
}

struct RuntimeRoiLayer {
    spec: RoiPatchSpec,
    tex_key: String,
}

struct RuntimeAppendage {
    spec: SpringAppendageSpec,
    tex_key: String,
    spring: SecondOrderSpring2D,
}

struct RuntimePoseVariant {
    spec: PoseVariantSpec,
    tex_key: String,
    id_lower: String,
    action_lower: String,
    motion_ids_lower: Vec<String>,
    enter_clip_blobs: Vec<Arc<Vec<u8>>>,
    enter_clip_fps: f32,
    exit_clip_blobs: Vec<Arc<Vec<u8>>>,
    exit_clip_fps: f32,
}

/// 活跃中的单次过渡动画切片播放状态机（零显存爆炸流式解码驱动）。
#[derive(Debug, Clone)]
struct ActiveClipPlayback {
    pose_idx: usize,
    is_exit: bool,
    reversed: bool,
    fps: f32,
    elapsed_sec: f32,
    frame_count: usize,
    speed_scale: f32,
    from_pose: Option<usize>,
    to_pose: Option<usize>,
    chained_next_pose: Option<usize>,
}

impl ActiveClipPlayback {
    #[inline]
    fn effective_fps(&self) -> f32 {
        (self.fps * self.speed_scale).max(1.0)
    }

    #[inline]
    fn total_duration_sec(&self) -> f32 {
        (self.frame_count.max(1) as f32) / self.effective_fps()
    }

    #[inline]
    fn frame_pos_f32(&self) -> f32 {
        (self.elapsed_sec * self.effective_fps()).clamp(0.0, self.frame_count.max(1) as f32)
    }

    #[inline]
    fn progress_fraction(&self) -> f32 {
        let dur = self.total_duration_sec().max(1e-5);
        (self.elapsed_sec / dur).clamp(0.0, 1.0)
    }

    #[inline]
    fn current_frame_index(&self) -> usize {
        if self.frame_count == 0 {
            return 0;
        }
        let forward_idx = (self.frame_pos_f32().floor() as usize).min(self.frame_count - 1);
        if self.reversed {
            self.frame_count - 1 - forward_idx
        } else {
            forward_idx
        }
    }

    #[inline]
    fn final_target(&self) -> Option<usize> {
        self.chained_next_pose.or(self.to_pose)
    }
}

// ============================================================================
// OpenGL 3.3 微动立绘着色器与 GPU 渲染器
// ============================================================================

const MICRO_VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_pos;
layout (location = 1) in vec2 a_uv;
uniform mat4 u_mvp;
out vec2 v_uv;
out vec2 v_canvas_pos;
void main() {
    v_uv = a_uv;
    v_canvas_pos = a_pos;
    gl_Position = u_mvp * vec4(a_pos, 0.0, 1.0);
}
"#;

const MICRO_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
in vec2 v_canvas_pos;
uniform sampler2D u_tex;
uniform float u_opacity;
uniform float u_patch_feather;
uniform vec3 u_ambient_multiply;
uniform vec3 u_ambient_screen;
uniform vec2 u_bottom_fade;
uniform vec2 u_canvas_size;
out vec4 frag_color;
void main() {
    vec4 pm = texture(u_tex, v_uv);
    if (pm.a <= 0.0002) discard;

    vec3 straight = clamp(pm.rgb / pm.a, 0.0, 1.0);
    straight *= u_ambient_multiply;
    straight = straight + u_ambient_screen - straight * u_ambient_screen;

    float alpha = pm.a * u_opacity;
    if (u_patch_feather > 0.0005) {
        float edge_dist = min(min(v_uv.x, 1.0 - v_uv.x), min(v_uv.y, 1.0 - v_uv.y));
        alpha *= smoothstep(0.0, u_patch_feather, edge_dist);
    }

    if (u_bottom_fade.y > u_bottom_fade.x + 0.0001) {
        float y_norm = clamp(v_canvas_pos.y / max(u_canvas_size.y, 1.0), 0.0, 1.0);
        alpha *= (1.0 - smoothstep(u_bottom_fade.x, u_bottom_fade.y, y_norm));
    }

    if (alpha <= 0.0002) discard;
    frag_color = vec4(straight * alpha, alpha);
}
"#;

struct MicroGlUniforms {
    mvp: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
    patch_feather: Option<glow::UniformLocation>,
    ambient_multiply: Option<glow::UniformLocation>,
    ambient_screen: Option<glow::UniformLocation>,
    bottom_fade: Option<glow::UniformLocation>,
    canvas_size: Option<glow::UniformLocation>,
}

struct UploadedTex {
    handle: glow::Texture,
    vram_bytes: u64,
}

struct MicroMotionGlRenderer {
    program: glow::Program,
    uniforms: MicroGlUniforms,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    textures: HashMap<String, UploadedTex>,
    clip_tex: Option<(glow::Texture, u32, u32)>,
    clip_tex_vram_bytes: u64,
    last_clip_seq: u64,
}

impl MicroMotionGlRenderer {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let _guard = StageGlStateGuard::capture(gl);
            let mut cleanup = GlInitCleanupGuard::new(gl);

            let program = compile_gl_program(gl, MICRO_VERT_SRC, MICRO_FRAG_SRC)?;
            cleanup.programs.push(program);

            let uniforms = MicroGlUniforms {
                mvp: gl.get_uniform_location(program, "u_mvp"),
                tex: gl.get_uniform_location(program, "u_tex"),
                opacity: gl.get_uniform_location(program, "u_opacity"),
                patch_feather: gl.get_uniform_location(program, "u_patch_feather"),
                ambient_multiply: gl.get_uniform_location(program, "u_ambient_multiply"),
                ambient_screen: gl.get_uniform_location(program, "u_ambient_screen"),
                bottom_fade: gl.get_uniform_location(program, "u_bottom_fade"),
                canvas_size: gl.get_uniform_location(program, "u_canvas_size"),
            };

            let vao = gl
                .create_vertex_array()
                .map_err(|e| format!("create MicroMotion VAO failed: {e}"))?;
            cleanup.vaos.push(vao);
            let vbo = gl
                .create_buffer()
                .map_err(|e| format!("create MicroMotion VBO failed: {e}"))?;
            cleanup.buffers.push(vbo);
            let ebo = gl
                .create_buffer()
                .map_err(|e| format!("create MicroMotion EBO failed: {e}"))?;
            cleanup.buffers.push(ebo);

            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
            let stride = 4 * std::mem::size_of::<f32>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(
                1,
                2,
                glow::FLOAT,
                false,
                stride,
                2 * std::mem::size_of::<f32>() as i32,
            );

            cleanup.disarm();
            Ok(Self {
                program,
                uniforms,
                vao,
                vbo,
                ebo,
                textures: HashMap::new(),
                clip_tex: None,
                clip_tex_vram_bytes: 0,
                last_clip_seq: 0,
            })
        }
    }

    #[inline]
    fn total_vram_bytes(&self) -> u64 {
        self.textures
            .values()
            .map(|t| t.vram_bytes)
            .sum::<u64>()
            .saturating_add(self.clip_tex_vram_bytes)
    }

    unsafe fn ensure_clip_texture(
        &mut self,
        gl: &glow::Context,
        frame: &DecodedPremulImage,
        frame_seq: u64,
    ) -> Result<(), String> {
        let w = frame.width;
        let h = frame.height;
        let expected = (w as usize)
            .checked_mul(h as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "过渡帧 RGBA8 纹理尺寸溢出".to_string())?;
        if frame.premul_rgba.len() != expected {
            return Err(format!(
                "过渡帧 RGBA8 缓冲长度不匹配: 期望 {expected}，实际 {}",
                frame.premul_rgba.len()
            ));
        }

        if let Some((_, cur_w, cur_h)) = self.clip_tex {
            if cur_w == w && cur_h == h && self.last_clip_seq == frame_seq {
                return Ok(());
            }
        }

        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);

            match self.clip_tex {
                Some((handle, cur_w, cur_h)) if cur_w == w && cur_h == h => {
                    gl.bind_texture(glow::TEXTURE_2D, Some(handle));
                    gl.tex_sub_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        0,
                        0,
                        w as i32,
                        h as i32,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(&frame.premul_rgba)),
                    );
                }
                Some((handle, _, _)) => {
                    gl.bind_texture(glow::TEXTURE_2D, Some(handle));
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_MIN_FILTER,
                        glow::LINEAR as i32,
                    );
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_MAG_FILTER,
                        glow::LINEAR as i32,
                    );
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_S,
                        glow::CLAMP_TO_EDGE as i32,
                    );
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_T,
                        glow::CLAMP_TO_EDGE as i32,
                    );
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA8 as i32,
                        w as i32,
                        h as i32,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(&frame.premul_rgba)),
                    );
                    self.clip_tex = Some((handle, w, h));
                    self.clip_tex_vram_bytes = estimate_rgba8_vram_bytes(w, h, false);
                }
                None => {
                    let handle = gl
                        .create_texture()
                        .map_err(|e| format!("create reusable clip texture failed: {e}"))?;
                    gl.bind_texture(glow::TEXTURE_2D, Some(handle));
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_MIN_FILTER,
                        glow::LINEAR as i32,
                    );
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_MAG_FILTER,
                        glow::LINEAR as i32,
                    );
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_S,
                        glow::CLAMP_TO_EDGE as i32,
                    );
                    gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_T,
                        glow::CLAMP_TO_EDGE as i32,
                    );
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA8 as i32,
                        w as i32,
                        h as i32,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(Some(&frame.premul_rgba)),
                    );
                    self.clip_tex = Some((handle, w, h));
                    self.clip_tex_vram_bytes = estimate_rgba8_vram_bytes(w, h, false);
                }
            }
            self.last_clip_seq = frame_seq;
        }
        Ok(())
    }

    unsafe fn ensure_textures(
        &mut self,
        gl: &glow::Context,
        images: &[DecodedPremulImage],
    ) -> Result<u64, String> {
        for img in images {
            if self.textures.contains_key(&img.id) {
                continue;
            }
            unsafe {
                let tex = gl
                    .create_texture()
                    .map_err(|e| format!("create texture '{}' failed: {e}", img.id))?;
                gl.active_texture(glow::TEXTURE0);
                match upload_premultiplied_rgba8_texture(
                    gl,
                    tex,
                    img.width,
                    img.height,
                    &img.premul_rgba,
                    true,
                ) {
                    Ok(vram_bytes) => {
                        self.textures.insert(
                            img.id.clone(),
                            UploadedTex {
                                handle: tex,
                                vram_bytes,
                            },
                        );
                    }
                    Err(err) => {
                        gl.delete_texture(tex);
                        return Err(err);
                    }
                }
            }
        }
        Ok(self.textures.values().map(|t| t.vram_bytes).sum())
    }

    unsafe fn render_scene(
        &mut self,
        gl: &glow::Context,
        images: &[DecodedPremulImage],
        scene: &EvaluatedMicroScene,
        vp: StageGlViewport,
        pan_px: [f32; 2],
        zoom: f32,
    ) -> Result<u64, String> {
        if !vp.is_valid() {
            return Ok(self.total_vram_bytes());
        }
        unsafe {
            let guard = StageGlStateGuard::capture(gl);
            let _ = self.ensure_textures(gl, images)?;
            if let Some(clip_frame) = scene.clip_frame.as_deref() {
                self.ensure_clip_texture(gl, clip_frame, scene.clip_frame_seq)?;
            }
            let vram = self.total_vram_bytes();

            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, guard.target_draw_fbo());
            gl.viewport(vp.x, vp.y, vp.width, vp.height);
            gl.color_mask(true, true, true, true);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
            gl.blend_func_separate(
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );

            let mvp = build_stage_ortho_mvp(
                scene.canvas_w as f32,
                scene.canvas_h as f32,
                vp.width as f32,
                vp.height as f32,
                pan_px,
                zoom,
            );

            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(self.uniforms.mvp.as_ref(), false, &mvp);
            gl.uniform_1_i32(self.uniforms.tex.as_ref(), 0);
            gl.uniform_3_f32_slice(
                self.uniforms.ambient_multiply.as_ref(),
                &scene.ambient.multiply,
            );
            gl.uniform_3_f32_slice(self.uniforms.ambient_screen.as_ref(), &scene.ambient.screen);
            gl.uniform_2_f32(
                self.uniforms.canvas_size.as_ref(),
                scene.canvas_w.max(1) as f32,
                scene.canvas_h.max(1) as f32,
            );
            gl.bind_vertex_array(Some(self.vao));

            let mut clean_indices = Vec::new();
            for batch in &scene.batches {
                if batch.opacity <= 0.001 || batch.vertices_xyuv.len() < 12 {
                    continue;
                }
                let tex_handle = if batch.tex_key == CLIP_STREAM_TEX_KEY {
                    match self.clip_tex {
                        Some((handle, _, _)) => handle,
                        None => continue,
                    }
                } else {
                    match self.textures.get(&batch.tex_key) {
                        Some(tex) => tex.handle,
                        None => continue,
                    }
                };
                let vertex_count = batch.vertices_xyuv.len() / 4;
                sanitize_triangle_indices(&batch.indices, vertex_count, &mut clean_indices);
                if clean_indices.is_empty() {
                    continue;
                }

                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(tex_handle));
                gl.uniform_1_f32(
                    self.uniforms.opacity.as_ref(),
                    (batch.opacity * scene.ambient.opacity).clamp(0.0, 1.0),
                );
                gl.uniform_1_f32(self.uniforms.patch_feather.as_ref(), batch.feather_uv);
                if batch.apply_bottom_feather && scene.bottom_feather.is_enabled() {
                    gl.uniform_2_f32(
                        self.uniforms.bottom_fade.as_ref(),
                        scene.bottom_feather.start_y,
                        scene.bottom_feather.end_y,
                    );
                } else {
                    gl.uniform_2_f32(self.uniforms.bottom_fade.as_ref(), 1.0, 1.0);
                }

                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    f32_slice_as_bytes(&batch.vertices_xyuv),
                    glow::STREAM_DRAW,
                );
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ebo));
                gl.buffer_data_u8_slice(
                    glow::ELEMENT_ARRAY_BUFFER,
                    u32_slice_as_bytes(&clean_indices),
                    glow::STREAM_DRAW,
                );
                gl.draw_elements(
                    glow::TRIANGLES,
                    clean_indices.len() as i32,
                    glow::UNSIGNED_INT,
                    0,
                );
            }

            Ok(vram)
        }
    }

    fn destroy(self, gl: &glow::Context) {
        unsafe {
            for (_, tex) in self.textures {
                gl.delete_texture(tex.handle);
            }
            if let Some((clip_handle, _, _)) = self.clip_tex {
                gl.delete_texture(clip_handle);
            }
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.vbo);
            gl.delete_buffer(self.ebo);
            gl.delete_program(self.program);
        }
    }
}

// ============================================================================
// 主微动立绘演员 `MicroMotionActor`
// ============================================================================

pub struct MicroMotionActor {
    kind: ActorKind,
    manifest: MicroRigManifest,
    images: Arc<Vec<DecodedPremulImage>>,
    master_tex_key: String,
    roi_layers: Vec<RuntimeRoiLayer>,
    appendages: Vec<RuntimeAppendage>,
    pose_variants: Vec<RuntimePoseVariant>,
    base_indices: Vec<u32>,
    patch_indices: Vec<u32>,

    // 生命律动状态
    breath_phase: f32,
    wind_phase: f32,
    nod_phase: f32,
    talk_phase: f32,
    gaze_smooth: [f32; 2],
    prev_gaze: [f32; 2],
    body_spring: SecondOrderSpring2D,

    // 多姿势平滑交叉淡入淡出与 Anticipation/Overshoot 回弹物理
    curr_pose: Option<usize>,
    prev_pose: Option<usize>,
    pose_blend: f32,
    pose_override: Option<usize>,
    pose_override_timer: f32,
    pose_bounce_spring: SecondOrderSpring2D,
    pose_bounce_y: f32,
    master_weight: f32,

    // MicroRig v4：过渡动画切片单帧流式解码状态机（零显存爆炸）
    active_clip: Option<ActiveClipPlayback>,
    decoded_clip_key: Option<(usize, bool, usize)>,
    decoded_clip_frame: Option<Arc<DecodedPremulImage>>,
    clip_frame_seq: u64,

    // 自然眨眼（含偶发灵动双眨）与表情平滑状态
    blink_value: f32,
    blink_cooldown: f32,
    blink_progress: f32,
    blink_active: bool,
    double_blink_pending: bool,
    rng_seed: u64,
    smile_smooth: f32,
    blush_smooth: f32,
    eye_half_smooth: f32,
    lip_smooth: f32,
    pat_blush_timer: f32,
    pat_smile_timer: f32,
    wink_timer: f32,
    action_smile_timer: f32,
    action_blush_timer: f32,
    action_half_eye_timer: f32,
    active_motion_timer: f32,
    active_motion_name: Option<String>,
    hit_counters: HashMap<String, u32>,

    // 最新求值的主网格 `(GRID_COLS + 1) * (GRID_ROWS + 1)` 变形后坐标缓存（画布像素系）
    master_deformed_pts: Vec<[f32; 2]>,
    latest_scene: Option<Arc<EvaluatedMicroScene>>,

    // OpenGL 状态与显存观测
    gl_renderer: Arc<Mutex<Option<MicroMotionGlRenderer>>>,
    gl_error: Arc<Mutex<Option<String>>>,
    vram_bytes: Arc<std::sync::atomic::AtomicU64>,
}

impl MicroMotionActor {
    /// **核心即刻微动入口**：将单张透明 PNG/WebP 立绘直接包装为 `12x16` 非对称胸廓呼吸 + 鼠标 2.5D 轻视差 + 底部羽化活体。
    pub fn from_single_portrait_png(
        actor_id: impl Into<String>,
        png_bytes: &[u8],
    ) -> Result<Self, String> {
        let id_str = actor_id.into();
        let (w, h, premul) = decode_image_to_premultiplied_rgba8(png_bytes)?;
        let manifest = MicroRigManifest::single_portrait_default(id_str, w, h);
        let master_img = DecodedPremulImage {
            id: "master".to_string(),
            width: w,
            height: h,
            premul_rgba: Arc::new(premul),
            estimated_vram: estimate_rgba8_vram_bytes(w, h, true),
        };
        Self::build_internal(
            ActorKind::SinglePortraitMicro,
            manifest,
            vec![master_img],
            "master".to_string(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    /// 从磁盘上的单张透明立绘文件（`.png` / `.webp` / `.jpg`）构建单图高定呼吸微动 Actor。
    pub fn from_single_portrait_file(path: &Path) -> Result<Self, String> {
        let bytes = read_file_no_symlink(path, MAX_MICRORIG_FILE_BYTES)?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("portrait")
            .to_string();
        Self::from_single_portrait_png(stem, &bytes)
    }

    /// 从 `.microrig` 松散目录加载全部清单与图像资产（强制防路径穿越与单文件体积上限校验）。
    pub fn load_from_dir(path: &Path) -> Result<Self, String> {
        let meta = verify_path_no_symlink(path)?;
        if !meta.is_dir() {
            return Err(format!("目标路径不是目录: {}", path.display()));
        }
        let fallback_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("microrig");
        let manifest_path = path.join("microrig.json");
        let manifest_raw = read_file_no_symlink(&manifest_path, MAX_MANIFEST_JSON_BYTES)?;
        let mut manifest: MicroRigManifest = serde_json::from_slice(&manifest_raw)
            .map_err(|e| format!("解析 {} 失败: {e}", manifest_path.display()))?;
        manifest.normalize_studio_compat(fallback_id);
        validate_manifest_asset_paths(&manifest)?;

        let mut blobs = HashMap::new();
        let mut load_rel = |rel: &str| -> Result<(), String> {
            validate_microrig_rel_path(rel)?;
            if !blobs.contains_key(rel) {
                let p = path.join(rel);
                blobs.insert(
                    rel.to_string(),
                    read_file_no_symlink(&p, MAX_MICRORIG_FILE_BYTES)?,
                );
            }
            Ok(())
        };
        load_rel(&manifest.master_image)?;
        for patch in &manifest.roi_patches {
            load_rel(&patch.image)?;
        }
        for app in &manifest.spring_appendages {
            load_rel(&app.image)?;
        }
        for pose in &manifest.pose_variants {
            load_rel(&pose.image)?;
            if let Some(clip) = &pose.enter_clip {
                for frame_path in &clip.frames {
                    load_rel(frame_path)?;
                }
            }
            if let Some(clip) = &pose.exit_clip {
                for frame_path in &clip.frames {
                    load_rel(frame_path)?;
                }
            }
        }
        Self::from_manifest_and_blobs(manifest, blobs)
    }

    /// 从单文件 `.microrig` 二进制容器解包并构建完整微动立绘演员。
    pub fn load_from_container(path: &Path) -> Result<Self, String> {
        let raw = read_file_no_symlink(path, MAX_MICRORIG_FILE_BYTES)?;
        let (mut manifest, blobs) = unpack_microrig_container(&raw)?;
        let fallback_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("microrig");
        manifest.normalize_studio_compat(fallback_id);
        Self::from_manifest_and_blobs(manifest, blobs)
    }

    /// 从路径自动识别并加载：支持 `.microrig` 松散目录、`.microrig` 二进制容器或单张立绘文件。
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let meta = verify_path_no_symlink(path)?;
        if meta.is_dir() {
            return Self::load_from_dir(path);
        }

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "microrig" {
            return Self::load_from_container(path);
        }

        Self::from_single_portrait_file(path)
    }

    /// 从内存中的 `MicroRigManifest` 与图像块集合构建完整 `.microrig` 演员。
    pub fn from_manifest_and_blobs(
        mut manifest: MicroRigManifest,
        blobs: HashMap<String, Vec<u8>>,
    ) -> Result<Self, String> {
        validate_manifest_asset_paths(&manifest)?;
        let master_bytes = blobs
            .get(&manifest.master_image)
            .ok_or_else(|| format!("缺少主立绘图像块 '{}'", manifest.master_image))?;
        let (mw, mh, m_premul) = decode_image_to_premultiplied_rgba8(master_bytes)?;
        if manifest.canvas_width == 0 {
            manifest.canvas_width = mw;
        }
        if manifest.canvas_height == 0 {
            manifest.canvas_height = mh;
        }
        if manifest.hit_regions.is_empty() {
            manifest.hit_regions = default_portrait_hit_regions();
        }

        let mut decoded_images = Vec::new();
        let mut loaded_keys = HashMap::new();
        let master_key = format!("tex:{}", manifest.master_image);
        decoded_images.push(DecodedPremulImage {
            id: master_key.clone(),
            width: mw,
            height: mh,
            premul_rgba: Arc::new(m_premul),
            estimated_vram: estimate_rgba8_vram_bytes(mw, mh, true),
        });
        loaded_keys.insert(manifest.master_image.clone(), master_key.clone());

        let mut roi_layers = Vec::with_capacity(manifest.roi_patches.len());
        for spec in &manifest.roi_patches {
            if spec.rect_px[2] == 0 || spec.rect_px[3] == 0 {
                continue;
            }
            let key = Self::decode_named_blob(
                &spec.image,
                &blobs,
                &mut decoded_images,
                &mut loaded_keys,
            )?;
            roi_layers.push(RuntimeRoiLayer {
                spec: spec.clone(),
                tex_key: key,
            });
        }
        roi_layers.sort_by_key(|l| (l.spec.z_order, role_default_draw_rank(l.spec.role)));

        let mut appendages = Vec::with_capacity(manifest.spring_appendages.len());
        for spec in &manifest.spring_appendages {
            if spec.rect_px[2] == 0 || spec.rect_px[3] == 0 {
                continue;
            }
            let key = Self::decode_named_blob(
                &spec.image,
                &blobs,
                &mut decoded_images,
                &mut loaded_keys,
            )?;
            appendages.push(RuntimeAppendage {
                spring: SecondOrderSpring2D::new(spec.freq_hz, spec.damping_ratio),
                spec: spec.clone(),
                tex_key: key,
            });
        }
        appendages.sort_by_key(|a| a.spec.z_order);

        let mut pose_variants = Vec::with_capacity(manifest.pose_variants.len());
        let mut raw_clip_cache: HashMap<String, Arc<Vec<u8>>> = HashMap::new();
        for spec in &manifest.pose_variants {
            let key = Self::decode_named_blob(
                &spec.image,
                &blobs,
                &mut decoded_images,
                &mut loaded_keys,
            )?;
            let (enter_clip_blobs, enter_clip_fps) = match &spec.enter_clip {
                Some(clip) => (
                    Self::collect_compressed_clip_blobs(&clip.frames, &blobs, &mut raw_clip_cache)?,
                    sanitize_clip_fps(clip.fps),
                ),
                None => (Vec::new(), default_clip_fps()),
            };
            let (exit_clip_blobs, exit_clip_fps) = match &spec.exit_clip {
                Some(clip) => (
                    Self::collect_compressed_clip_blobs(&clip.frames, &blobs, &mut raw_clip_cache)?,
                    sanitize_clip_fps(clip.fps),
                ),
                None => (Vec::new(), default_clip_fps()),
            };
            pose_variants.push(RuntimePoseVariant {
                id_lower: spec.id.trim().to_ascii_lowercase(),
                action_lower: spec.action.trim().to_ascii_lowercase(),
                motion_ids_lower: spec
                    .motion_ids
                    .iter()
                    .map(|m| m.trim().to_ascii_lowercase())
                    .filter(|m| !m.is_empty())
                    .collect(),
                spec: spec.clone(),
                tex_key: key,
                enter_clip_blobs,
                enter_clip_fps,
                exit_clip_blobs,
                exit_clip_fps,
            });
        }

        Self::build_internal(
            ActorKind::MicroRig,
            manifest,
            decoded_images,
            master_key,
            roi_layers,
            appendages,
            pose_variants,
        )
    }

    /// 仅保存原始压缩字节（WebP/PNG），严禁在加载阶段预解码为 RGBA8，确保零显存爆炸。
    fn collect_compressed_clip_blobs(
        frame_paths: &[String],
        blobs: &HashMap<String, Vec<u8>>,
        raw_cache: &mut HashMap<String, Arc<Vec<u8>>>,
    ) -> Result<Vec<Arc<Vec<u8>>>, String> {
        let mut out = Vec::with_capacity(frame_paths.len());
        for frame_path in frame_paths {
            validate_microrig_rel_path(frame_path)?;
            if let Some(cached) = raw_cache.get(frame_path) {
                out.push(Arc::clone(cached));
                continue;
            }
            let raw = blobs
                .get(frame_path)
                .ok_or_else(|| format!("缺少 microrig 过渡帧图像块 '{frame_path}'"))?;
            if raw.is_empty() {
                return Err(format!("microrig 过渡帧图像块为空 '{frame_path}'"));
            }
            let shared = Arc::new(raw.clone());
            raw_cache.insert(frame_path.clone(), Arc::clone(&shared));
            out.push(shared);
        }
        Ok(out)
    }

    fn decode_named_blob(
        image_name: &str,
        blobs: &HashMap<String, Vec<u8>>,
        decoded_images: &mut Vec<DecodedPremulImage>,
        loaded_keys: &mut HashMap<String, String>,
    ) -> Result<String, String> {
        if let Some(existing) = loaded_keys.get(image_name) {
            return Ok(existing.clone());
        }
        let raw = blobs
            .get(image_name)
            .ok_or_else(|| format!("缺少 microrig 引用图像块 '{image_name}'"))?;
        let (w, h, premul) = decode_image_to_premultiplied_rgba8(raw)?;
        let key = format!("tex:{image_name}");
        decoded_images.push(DecodedPremulImage {
            id: key.clone(),
            width: w,
            height: h,
            premul_rgba: Arc::new(premul),
            estimated_vram: estimate_rgba8_vram_bytes(w, h, true),
        });
        loaded_keys.insert(image_name.to_string(), key.clone());
        Ok(key)
    }

    fn build_internal(
        kind: ActorKind,
        manifest: MicroRigManifest,
        images: Vec<DecodedPremulImage>,
        master_tex_key: String,
        roi_layers: Vec<RuntimeRoiLayer>,
        appendages: Vec<RuntimeAppendage>,
        pose_variants: Vec<RuntimePoseVariant>,
    ) -> Result<Self, String> {
        let initial_vram: u64 = images.iter().map(|i| i.estimated_vram).sum();
        let base_indices = build_grid_indices(GRID_COLS, GRID_ROWS);
        let patch_indices = build_grid_indices(PATCH_SUBDIV, PATCH_SUBDIV);
        let cw = manifest.canvas_width.max(1) as f32;
        let ch = manifest.canvas_height.max(1) as f32;
        let mut master_pts = Vec::with_capacity((GRID_COLS + 1) * (GRID_ROWS + 1));
        for r in 0..=GRID_ROWS {
            let v = r as f32 / GRID_ROWS as f32;
            for c in 0..=GRID_COLS {
                let u = c as f32 / GRID_COLS as f32;
                master_pts.push([u * cw, v * ch]);
            }
        }

        let mut actor = Self {
            kind,
            manifest,
            images: Arc::new(images),
            master_tex_key,
            roi_layers,
            appendages,
            pose_variants,
            base_indices,
            patch_indices,
            breath_phase: 0.0,
            wind_phase: 0.0,
            nod_phase: 0.0,
            talk_phase: 0.0,
            gaze_smooth: [0.0, 0.0],
            prev_gaze: [0.0, 0.0],
            body_spring: SecondOrderSpring2D::new(2.1, 0.45),
            curr_pose: None,
            prev_pose: None,
            pose_blend: 1.0,
            pose_override: None,
            pose_override_timer: 0.0,
            pose_bounce_spring: SecondOrderSpring2D::new(3.6, 0.34),
            pose_bounce_y: 0.0,
            master_weight: 1.0,
            active_clip: None,
            decoded_clip_key: None,
            decoded_clip_frame: None,
            clip_frame_seq: 0,
            blink_value: 0.0,
            blink_cooldown: 2.8,
            blink_progress: 0.0,
            blink_active: false,
            double_blink_pending: false,
            rng_seed: 0x517C_C1B7_2722_0A95,
            smile_smooth: 0.0,
            blush_smooth: 0.0,
            eye_half_smooth: 0.0,
            lip_smooth: 0.0,
            pat_blush_timer: 0.0,
            pat_smile_timer: 0.0,
            wink_timer: 0.0,
            action_smile_timer: 0.0,
            action_blush_timer: 0.0,
            action_half_eye_timer: 0.0,
            active_motion_timer: 0.0,
            active_motion_name: None,
            hit_counters: HashMap::new(),
            master_deformed_pts: master_pts,
            latest_scene: None,
            gl_renderer: Arc::new(Mutex::new(None)),
            gl_error: Arc::new(Mutex::new(None)),
            vram_bytes: Arc::new(std::sync::atomic::AtomicU64::new(initial_vram)),
        };
        actor.step(&StageAffectiveInput::default());
        Ok(actor)
    }

    pub fn manifest(&self) -> &MicroRigManifest {
        &self.manifest
    }

    /// 返回当前帧主立绘 `12x16` 网格的全部 `(13 * 17 = 221)` 个交错顶点 `[x, y, u, v]`（供离线测试核验变形与底边锚定）。
    pub fn evaluate_master_vertices_cpu(&self) -> Vec<[f32; 4]> {
        let mut out = Vec::with_capacity((GRID_COLS + 1) * (GRID_ROWS + 1));
        for r in 0..=GRID_ROWS {
            let v = r as f32 / GRID_ROWS as f32;
            for c in 0..=GRID_COLS {
                let u = c as f32 / GRID_COLS as f32;
                let p = self.master_deformed_pts[r * (GRID_COLS + 1) + c];
                out.push([p[0], p[1], u, v]);
            }
        }
        out
    }

    /// 在当前帧变形后的 `12x16` 主网格上按原画布像素坐标 `(px, py)` 做精确双线性插值采样，
    /// 确保所有局部眼/口差分贴片与主图 100% 亚像素同坐标锁位跟随！
    pub fn sample_master_deformed_point(&self, px: f32, py: f32) -> [f32; 2] {
        let cw = self.manifest.canvas_width.max(1) as f32;
        let ch = self.manifest.canvas_height.max(1) as f32;
        let u = (px / cw).clamp(0.0, 1.0);
        let v = (py / ch).clamp(0.0, 1.0);

        let gx = u * GRID_COLS as f32;
        let gy = v * GRID_ROWS as f32;
        let c0 = (gx.floor() as usize).min(GRID_COLS - 1);
        let r0 = (gy.floor() as usize).min(GRID_ROWS - 1);
        let tx = (gx - c0 as f32).clamp(0.0, 1.0);
        let ty = (gy - r0 as f32).clamp(0.0, 1.0);

        let stride = GRID_COLS + 1;
        let p00 = self.master_deformed_pts[r0 * stride + c0];
        let p10 = self.master_deformed_pts[r0 * stride + c0 + 1];
        let p01 = self.master_deformed_pts[(r0 + 1) * stride + c0];
        let p11 = self.master_deformed_pts[(r0 + 1) * stride + c0 + 1];

        let top_x = p00[0] + (p10[0] - p00[0]) * tx;
        let top_y = p00[1] + (p10[1] - p00[1]) * tx;
        let bot_x = p01[0] + (p11[0] - p01[0]) * tx;
        let bot_y = p01[1] + (p11[1] - p01[1]) * tx;

        [top_x + (bot_x - top_x) * ty, top_y + (bot_y - top_y) * ty]
    }

    /// 返回指定外延悬挂部件当前的二阶弹簧偏移向量（供单测核验物理弹性）。
    pub fn appendage_spring_offset(&self, id: &str) -> Option<[f32; 2]> {
        self.appendages
            .iter()
            .find(|a| a.spec.id == id)
            .map(|a| a.spring.pos)
    }

    #[inline]
    pub fn pat_blush_timer(&self) -> f32 {
        self.pat_blush_timer
    }

    #[inline]
    pub fn pat_smile_timer(&self) -> f32 {
        self.pat_smile_timer
    }

    #[inline]
    pub fn wink_timer(&self) -> f32 {
        self.wink_timer
    }

    #[inline]
    pub fn effective_smile(&self) -> f32 {
        self.smile_smooth
    }

    #[inline]
    pub fn effective_blush(&self) -> f32 {
        self.blush_smooth
    }

    #[inline]
    pub fn effective_eye_half(&self) -> f32 {
        self.eye_half_smooth
    }

    #[inline]
    pub fn pose_variant_count(&self) -> usize {
        self.pose_variants.len()
    }

    #[inline]
    pub fn active_pose_id(&self) -> Option<&str> {
        self.curr_pose
            .and_then(|idx| self.pose_variants.get(idx))
            .map(|p| p.spec.id.as_str())
    }

    #[inline]
    pub fn prev_pose_id(&self) -> Option<&str> {
        self.prev_pose
            .and_then(|idx| self.pose_variants.get(idx))
            .map(|p| p.spec.id.as_str())
    }

    #[inline]
    pub fn pose_blend(&self) -> f32 {
        self.pose_blend
    }

    #[inline]
    pub fn master_weight(&self) -> f32 {
        self.master_weight
    }

    #[inline]
    pub fn pose_bounce_y(&self) -> f32 {
        self.pose_bounce_y
    }

    #[inline]
    pub fn is_playing_transition_clip(&self) -> bool {
        self.active_clip.is_some()
    }

    #[inline]
    pub fn active_clip_frame_index(&self) -> Option<usize> {
        self.active_clip.as_ref().map(|c| c.current_frame_index())
    }

    #[inline]
    pub fn transition_clip_count(&self) -> usize {
        self.pose_variants
            .iter()
            .map(|p| {
                usize::from(!p.enter_clip_blobs.is_empty())
                    + usize::from(!p.exit_clip_blobs.is_empty())
            })
            .sum()
    }

    #[inline]
    fn pose_has_enter_clip(&self, idx: usize) -> bool {
        self.pose_variants
            .get(idx)
            .is_some_and(|p| !p.enter_clip_blobs.is_empty())
    }

    #[inline]
    fn pose_has_exit_clip(&self, idx: usize) -> bool {
        self.pose_variants
            .get(idx)
            .is_some_and(|p| !p.exit_clip_blobs.is_empty())
    }

    #[inline]
    fn pose_can_exit_with_clip(&self, idx: usize) -> bool {
        self.pose_has_exit_clip(idx) || self.pose_has_enter_clip(idx)
    }

    fn make_enter_clip(
        &self,
        pose_idx: usize,
        from_pose: Option<usize>,
        speed_scale: f32,
        chained_next_pose: Option<usize>,
    ) -> Option<ActiveClipPlayback> {
        let variant = self.pose_variants.get(pose_idx)?;
        if variant.enter_clip_blobs.is_empty() {
            return None;
        }
        Some(ActiveClipPlayback {
            pose_idx,
            is_exit: false,
            reversed: false,
            fps: variant.enter_clip_fps,
            elapsed_sec: 0.0,
            frame_count: variant.enter_clip_blobs.len(),
            speed_scale: speed_scale.max(0.1),
            from_pose,
            to_pose: Some(pose_idx),
            chained_next_pose,
        })
    }

    fn make_exit_clip(
        &self,
        pose_idx: usize,
        to_pose: Option<usize>,
        speed_scale: f32,
        chained_next_pose: Option<usize>,
    ) -> Option<ActiveClipPlayback> {
        let variant = self.pose_variants.get(pose_idx)?;
        if !variant.exit_clip_blobs.is_empty() {
            Some(ActiveClipPlayback {
                pose_idx,
                is_exit: true,
                reversed: false,
                fps: variant.exit_clip_fps,
                elapsed_sec: 0.0,
                frame_count: variant.exit_clip_blobs.len(),
                speed_scale: speed_scale.max(0.1),
                from_pose: Some(pose_idx),
                to_pose,
                chained_next_pose,
            })
        } else if !variant.enter_clip_blobs.is_empty() {
            Some(ActiveClipPlayback {
                pose_idx,
                is_exit: false,
                reversed: true,
                fps: variant.enter_clip_fps,
                elapsed_sec: 0.0,
                frame_count: variant.enter_clip_blobs.len(),
                speed_scale: speed_scale.max(0.1),
                from_pose: Some(pose_idx),
                to_pose,
                chained_next_pose,
            })
        } else {
            None
        }
    }

    fn clear_active_clip(&mut self) {
        self.active_clip = None;
        self.decoded_clip_key = None;
        self.decoded_clip_frame = None;
    }

    /// 处理目标姿势变化：优先驱动 v4 过渡切片与链式衔接，无切片时无缝回退至 v3 280ms crossfade。
    /// 返回 `true` 表示本帧刚刚启动了新的 `ActiveClipPlayback`（应先展示首帧再从下一帧推进时间）。
    fn handle_pose_target_change(&mut self, next_pose: Option<usize>) -> bool {
        if let Some(clip) = self.active_clip.as_mut() {
            if next_pose == clip.final_target() {
                return false;
            }
            // 1) 目标直接变为当前切片的直接落地态（如退出途中取消链式跳转）
            if next_pose == clip.to_pose {
                clip.chained_next_pose = None;
                return false;
            }
            // 2) 当前正在退回 Idle，中途切到另一个新姿势 -> 顺滑改写链式下一姿势
            if clip.to_pose.is_none() && next_pose.is_some() && next_pose != clip.from_pose {
                clip.chained_next_pose = next_pose;
                return false;
            }
            // 3) 中途折返起点姿势 -> 原地倒放当前切片，保持画面零跳变
            if next_pose == clip.from_pose {
                let frac = clip.progress_fraction();
                clip.reversed = !clip.reversed;
                std::mem::swap(&mut clip.from_pose, &mut clip.to_pose);
                clip.chained_next_pose = None;
                clip.speed_scale = 1.0;
                let dur = clip.total_duration_sec();
                clip.elapsed_sec = ((1.0 - frac) * dur).clamp(0.0, dur);
                return false;
            }
            // 4) 正在从 Idle 进入 pose B，用户快速改点 pose C -> 原地加速退回 Idle 并链接 pose C
            if clip.from_pose.is_none() && next_pose.is_some() {
                let frac = clip.progress_fraction();
                clip.reversed = !clip.reversed;
                std::mem::swap(&mut clip.from_pose, &mut clip.to_pose);
                clip.chained_next_pose = next_pose;
                clip.speed_scale = 1.45;
                let dur = clip.total_duration_sec();
                clip.elapsed_sec = ((1.0 - frac) * dur).clamp(0.0, dur);
                return false;
            }
            // 5) 其他复杂改目标（例如 pose A 直接进 pose B 中途切 pose C 或 Idle）：安全收束并重启动
            let anchor = clip.to_pose;
            self.clear_active_clip();
            self.curr_pose = anchor;
            self.prev_pose = anchor;
            self.pose_blend = 1.0;
        }

        if next_pose == self.curr_pose {
            return false;
        }

        let started_clip = match (self.curr_pose, next_pose) {
            (None, Some(b)) => self.make_enter_clip(b, None, 1.0, None),
            (Some(a), None) => self.make_exit_clip(a, None, 1.0, None),
            (Some(a), Some(b)) => {
                if self.pose_can_exit_with_clip(a) && self.pose_has_enter_clip(b) {
                    self.make_exit_clip(a, None, 1.45, Some(b))
                } else if !self.pose_can_exit_with_clip(a) && self.pose_has_enter_clip(b) {
                    self.make_enter_clip(b, Some(a), 1.0, None)
                } else {
                    None
                }
            }
            (None, None) => None,
        };

        if let Some(clip) = started_clip {
            self.prev_pose = self.curr_pose;
            self.pose_blend = 1.0;
            self.active_clip = Some(clip);
            true
        } else {
            // 无过渡切片时 100% 回退至既有 v3 280ms smoothstep 交叉淡入 + 回弹物理
            self.prev_pose = self.curr_pose;
            self.curr_pose = next_pose;
            self.pose_blend = 0.0;
            self.pose_bounce_spring.inject_impulse(0.0, 34.0);
            false
        }
    }

    fn advance_active_clip(&mut self, dt: f32, just_started: bool) {
        if just_started {
            return;
        }
        let finished_opt = if let Some(clip) = self.active_clip.as_mut() {
            clip.elapsed_sec += dt;
            if clip.elapsed_sec >= clip.total_duration_sec() {
                self.active_clip.take()
            } else {
                None
            }
        } else {
            None
        };

        if let Some(finished) = finished_opt {
            if let Some(next_b) = finished.chained_next_pose {
                if let Some(enter_b) = self.make_enter_clip(next_b, finished.to_pose, 1.25, None) {
                    self.curr_pose = finished.to_pose;
                    self.prev_pose = finished.to_pose;
                    self.pose_blend = 1.0;
                    self.active_clip = Some(enter_b);
                    return;
                }
                self.decoded_clip_key = None;
                self.decoded_clip_frame = None;
                self.prev_pose = finished.to_pose;
                self.curr_pose = Some(next_b);
                self.pose_blend = 0.0;
                self.pose_bounce_spring.inject_impulse(0.0, 34.0);
                return;
            }
            self.decoded_clip_key = None;
            self.decoded_clip_frame = None;
            self.curr_pose = finished.to_pose;
            self.prev_pose = finished.to_pose;
            self.pose_blend = 1.0;
        }
    }

    /// 仅在 `(pose_idx, is_exit, frame_idx)` 变化时按需解码单帧至 Premultiplied RGBA8。
    fn ensure_decoded_active_clip_frame(&mut self) -> Option<Arc<DecodedPremulImage>> {
        let clip = self.active_clip.as_ref()?;
        let frame_idx = clip.current_frame_index();
        let key = (clip.pose_idx, clip.is_exit, frame_idx);
        if self.decoded_clip_key == Some(key) {
            return self.decoded_clip_frame.clone();
        }
        let variant = self.pose_variants.get(clip.pose_idx)?;
        let blob_arc = if clip.is_exit {
            variant.exit_clip_blobs.get(frame_idx)
        } else {
            variant.enter_clip_blobs.get(frame_idx)
        }?;
        match decode_image_to_premultiplied_rgba8(blob_arc) {
            Ok((w, h, premul)) => {
                let decoded = Arc::new(DecodedPremulImage {
                    id: CLIP_STREAM_TEX_KEY.to_string(),
                    width: w,
                    height: h,
                    premul_rgba: Arc::new(premul),
                    estimated_vram: estimate_rgba8_vram_bytes(w, h, false),
                });
                self.decoded_clip_key = Some(key);
                self.decoded_clip_frame = Some(Arc::clone(&decoded));
                self.clip_frame_seq = self.clip_frame_seq.saturating_add(1);
                Some(decoded)
            }
            Err(_) => {
                // 保留上一帧已解码的过渡帧（而非清空回落到旧静态姿势），杜绝单帧回闪
                self.decoded_clip_frame.clone()
            }
        }
    }

    fn pose_tex_key(&self, pose: Option<usize>) -> &str {
        pose.and_then(|idx| self.pose_variants.get(idx))
            .map(|p| p.tex_key.as_str())
            .unwrap_or(&self.master_tex_key)
    }

    fn find_pose_by_action(&self, action_key: &str) -> Option<usize> {
        if self.pose_variants.is_empty() {
            return None;
        }
        let key = action_key.trim().to_ascii_lowercase();
        if key.is_empty() {
            return None;
        }
        self.pose_variants
            .iter()
            .position(|p| p.action_lower == key || p.id_lower == key)
    }

    fn find_pose_by_motion(&self, motion_key: &str) -> Option<usize> {
        if self.pose_variants.is_empty() {
            return None;
        }
        let key = motion_key.trim().to_ascii_lowercase();
        if key.is_empty() {
            return None;
        }
        if let Some(idx) = self
            .pose_variants
            .iter()
            .position(|p| p.motion_ids_lower.iter().any(|m| m == &key))
        {
            return Some(idx);
        }
        if let Some(idx) = self
            .pose_variants
            .iter()
            .position(|p| p.id_lower == key || p.action_lower == key)
        {
            return Some(idx);
        }
        match key.as_str() {
            "head_pat" | "head" => self
                .find_pose_by_action("shy")
                .or_else(|| self.find_pose_by_action("happy")),
            "cheek_poke" | "cheek" | "face" | "wink_playful" | "wink" => self
                .find_pose_by_action("shy")
                .or_else(|| self.find_pose_by_action("happy")),
            "hairpin_butterfly" | "hairpin" | "butterfly_twirl" | "butterfly" => self
                .find_pose_by_action("happy")
                .or_else(|| self.find_pose_by_action("shy")),
            "happy_cheer" | "wave_hello" => self.find_pose_by_action("happy"),
            "shy_fidget" => self.find_pose_by_action("shy"),
            "think_chin" => self.find_pose_by_action("think"),
            "sleepy_yawn" => self.find_pose_by_action("sleepy"),
            "focus" => self.find_pose_by_action("focus"),
            "alert" => self.find_pose_by_action("alert"),
            _ => None,
        }
    }

    fn activate_pose_override_for_key(&mut self, key: &str, hold_sec: f32) -> bool {
        if let Some(idx) = self.find_pose_by_motion(key) {
            self.pose_override = Some(idx);
            self.pose_override_timer = hold_sec;
            true
        } else {
            false
        }
    }

    fn resolve_target_pose(&self, input: &StageAffectiveInput) -> Option<usize> {
        if self.pose_variants.is_empty() || input.zen_mode {
            return None;
        }
        if self.pose_override_timer > 0.0 {
            if let Some(idx) = self.pose_override {
                if idx < self.pose_variants.len() {
                    return Some(idx);
                }
            }
        }
        if input.speaking && input.action == Live2DAction::Idle {
            return None;
        }
        match input.action {
            Live2DAction::Happy => self.find_pose_by_action("happy"),
            Live2DAction::Think => self.find_pose_by_action("think"),
            Live2DAction::Focus => self.find_pose_by_action("focus"),
            Live2DAction::Alert => self.find_pose_by_action("alert"),
            Live2DAction::Sleepy => self.find_pose_by_action("sleepy"),
            Live2DAction::Butterfly => self
                .find_pose_by_motion("butterfly_twirl")
                .or_else(|| self.find_pose_by_action("happy")),
            Live2DAction::Idle => None,
        }
    }

    #[inline]
    fn compute_iris_gaze_offset_px(&self, spec: &RoiPatchSpec) -> [f32; 2] {
        let [sx_raw, sy_raw] = spec.gaze_shift_px;
        let max_x = if sx_raw.abs() > 1e-3 {
            sx_raw.abs()
        } else {
            6.0
        };
        let max_y = if sy_raw.abs() > 1e-3 {
            sy_raw.abs()
        } else {
            3.5
        };
        let gx = self.gaze_smooth[0].clamp(-1.0, 1.0);
        let gy = self.gaze_smooth[1].clamp(-1.0, 1.0);
        // 安全椭圆归一化，防止对角斜向视线叠加冲出眼眶边界
        let mag = gx.hypot(gy);
        let (ex, ey) = if mag > 1.0 {
            (gx / mag, gy / mag)
        } else {
            (gx, gy)
        };
        // 画布 Y 轴向下，gaze_smooth[1] > 0 表示视线向上，因此纵向偏移为 -ey * max_y
        [ex * max_x, -ey * max_y]
    }

    fn next_rand_unit(&mut self) -> f32 {
        // xorshift64*
        let mut x = self.rng_seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_seed = x;
        let r = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((r >> 40) as u32 as f32) / ((1u32 << 24) as f32)
    }

    fn update_blink(&mut self, dt: f32) {
        if self.blink_active {
            // 一次自然眨眼约 150ms（快闭慢睁非对称曲线）
            self.blink_progress += dt / 0.155;
            if self.blink_progress >= 1.0 {
                self.blink_active = false;
                self.blink_progress = 0.0;
                self.blink_value = 0.0;
                if self.double_blink_pending {
                    self.double_blink_pending = false;
                    self.blink_cooldown = 0.11;
                } else {
                    let r = self.next_rand_unit();
                    self.double_blink_pending = r < 0.22;
                    self.blink_cooldown = 2.4 + self.next_rand_unit() * 2.8;
                }
            } else if self.blink_progress < 0.36 {
                let t = self.blink_progress / 0.36;
                self.blink_value = smoothstep01(t);
            } else {
                let t = (self.blink_progress - 0.36) / 0.64;
                self.blink_value = 1.0 - smoothstep01(t);
            }
        } else {
            self.blink_value = 0.0;
            self.blink_cooldown -= dt;
            if self.blink_cooldown <= 0.0 {
                self.blink_active = true;
                self.blink_progress = 0.0;
            }
        }
    }

    fn roi_layer_opacity(&self, role: RoiPatchRole, action: Live2DAction) -> f32 {
        // 使用平滑追踪后的 `smile_smooth`（`step()` 在 Happy/Butterfly 态已将目标设为 0.82），
        // 避免切入/退出动作首帧从 0.0 瞬跳 0.75 造成眼/口贴片闪烁
        let effective_smile = self.smile_smooth.clamp(0.0, 1.0);

        let sleepy_floor = if action == Live2DAction::Sleepy {
            0.52
        } else {
            0.0
        };
        let blink_val = self.blink_value.clamp(0.0, 1.0);
        let blink_closed = blink_val.max(sleepy_floor);
        let wink_active_k = smoothstep_range(0.0, 0.22, self.wink_timer);

        match role {
            RoiPatchRole::EyeSclera => {
                // 净眼白底板：睁眼态不透明度 1.0 - blink_closed，笑眼闭弯时同样平滑退让
                let open_eye = (1.0 - blink_closed).clamp(0.0, 1.0);
                let smile_hide = 1.0 - smoothstep_range(0.32, 0.65, effective_smile);
                (open_eye * smile_hide).clamp(0.0, 1.0)
            }
            RoiPatchRole::EyeIrisL => {
                // 左虹膜：眨眼 blink_val > 0.55 或笑眼 smile_eye > 0.45 平滑淡出至 0，100% 不穿透眼皮
                let blink_vis = 1.0 - smoothstep_range(0.32, 0.55, blink_val);
                let smile_vis = 1.0 - smoothstep_range(0.22, 0.45, effective_smile);
                (blink_vis * smile_vis).clamp(0.0, 1.0)
            }
            RoiPatchRole::EyeIrisR => {
                // 右虹膜：同左虹膜防穿帮；俏皮 wink 期间平滑淡隐呈现单眼眨眼感
                let blink_vis = 1.0 - smoothstep_range(0.32, 0.55, blink_val);
                let smile_vis = 1.0 - smoothstep_range(0.22, 0.45, effective_smile);
                let wink_vis = 1.0 - wink_active_k * 0.92;
                (blink_vis * smile_vis * wink_vis).clamp(0.0, 1.0)
            }
            RoiPatchRole::EyeHalf => {
                // 半闭眼：服务 Sleepy / Think / Reasoning 微眯 + 眨眼中间帧柔化过渡
                let blink_mid_bell = if blink_val > 0.12 && blink_val < 0.78 {
                    let t = ((blink_val - 0.12) / 0.66).clamp(0.0, 1.0);
                    (t * std::f32::consts::PI).sin() * 0.68
                } else {
                    0.0
                };
                let base_half = self.eye_half_smooth.max(blink_mid_bell);
                let full_close_hide = 1.0 - smoothstep_range(0.72, 0.92, blink_val);
                let smile_hide = 1.0 - smoothstep_range(0.45, 0.75, effective_smile);
                (base_half * full_close_hide * smile_hide).clamp(0.0, 1.0)
            }
            RoiPatchRole::EyeSmile => effective_smile,
            RoiPatchRole::EyeClosed => {
                (blink_closed * (1.0 - effective_smile * 0.85)).clamp(0.0, 1.0)
            }
            RoiPatchRole::MouthOpen => smoothstep_range(0.32, 0.72, self.lip_smooth),
            RoiPatchRole::MouthHalf => {
                let up = smoothstep_range(0.06, 0.30, self.lip_smooth);
                let down = 1.0 - smoothstep_range(0.45, 0.78, self.lip_smooth);
                (up * down).clamp(0.0, 1.0)
            }
            RoiPatchRole::MouthSmile => {
                if self.lip_smooth < 0.12 {
                    effective_smile
                } else {
                    (effective_smile * (1.0 - self.lip_smooth)).clamp(0.0, 1.0)
                }
            }
            RoiPatchRole::MouthClosed => {
                (1.0 - smoothstep_range(0.05, 0.22, self.lip_smooth) - effective_smile * 0.5)
                    .clamp(0.0, 1.0)
            }
            RoiPatchRole::CheekBlush => self.blush_smooth.clamp(0.0, 1.0),
            RoiPatchRole::Custom => 1.0,
        }
    }

    fn build_roi_batch(&self, layer: &RuntimeRoiLayer, opacity: f32) -> DrawBatch {
        let [rx, ry, rw, rh] = layer.spec.rect_px;
        let x0 = rx as f32;
        let y0 = ry as f32;
        let w = rw as f32;
        let h = rh as f32;

        let offset_px = match layer.spec.role {
            RoiPatchRole::EyeIrisL | RoiPatchRole::EyeIrisR => {
                self.compute_iris_gaze_offset_px(&layer.spec)
            }
            _ => [0.0, 0.0],
        };

        let mut verts = Vec::with_capacity((PATCH_SUBDIV + 1) * (PATCH_SUBDIV + 1) * 4);
        for r in 0..=PATCH_SUBDIV {
            let lv = r as f32 / PATCH_SUBDIV as f32;
            for c in 0..=PATCH_SUBDIV {
                let lu = c as f32 / PATCH_SUBDIV as f32;
                let deformed = self.sample_master_deformed_point(x0 + lu * w, y0 + lv * h);
                verts.extend_from_slice(&[
                    deformed[0] + offset_px[0],
                    deformed[1] + offset_px[1],
                    lu,
                    lv,
                ]);
            }
        }

        DrawBatch {
            tex_key: layer.tex_key.clone(),
            vertices_xyuv: verts,
            indices: self.patch_indices.clone(),
            opacity,
            feather_uv: layer.spec.feather_uv.clamp(0.0, 0.45),
            apply_bottom_feather: false,
        }
    }

    fn build_appendage_batch(&self, app: &RuntimeAppendage, opacity: f32) -> DrawBatch {
        let [rx, ry, rw, rh] = app.spec.rect_px;
        let x0 = rx as f32;
        let y0 = ry as f32;
        let w = rw as f32;
        let h = rh as f32;

        let anchor_orig = app.spec.pivot_px;
        let anchor_def = self.sample_master_deformed_point(anchor_orig[0], anchor_orig[1]);
        let anchor_delta = [
            anchor_def[0] - anchor_orig[0],
            anchor_def[1] - anchor_orig[1],
        ];

        // 归一化摆动主轴与法线
        let dir_len = app.spec.tip_dir[0].hypot(app.spec.tip_dir[1]).max(1e-4);
        let axis_x = app.spec.tip_dir[0] / dir_len;
        let axis_y = app.spec.tip_dir[1] / dir_len;
        let max_span = w.hypot(h).max(16.0);

        let angle_rad = app.spring.pos[0].to_radians();
        let cos_a = angle_rad.cos();
        let sin_a = angle_rad.sin();
        let tip_bend_px = app.spring.pos[1];

        let mut verts = Vec::with_capacity((PATCH_SUBDIV + 1) * (PATCH_SUBDIV + 1) * 4);
        for r in 0..=PATCH_SUBDIV {
            let lv = r as f32 / PATCH_SUBDIV as f32;
            for c in 0..=PATCH_SUBDIV {
                let lu = c as f32 / PATCH_SUBDIV as f32;
                let px = x0 + lu * w;
                let py = y0 + lv * h;
                let rel_x = px - anchor_orig[0];
                let rel_y = py - anchor_orig[1];
                let along = ((rel_x * axis_x + rel_y * axis_y) / max_span).clamp(0.0, 1.0);
                // 根部锚定刚性跟随主网格，越往发梢/尾尖摆角与二次谐波弯曲越柔和舒展
                let flex = along.powf(1.35);
                let eff_ang = angle_rad * flex;
                let (ec, es) = (eff_ang.cos(), eff_ang.sin());
                let _ = (cos_a, sin_a);
                let rot_x = rel_x * ec - rel_y * es;
                let rot_y = rel_x * es + rel_y * ec;

                let normal_x = -axis_y;
                let normal_y = axis_x;
                let fx = anchor_orig[0]
                    + anchor_delta[0] * app.spec.parallax_scale
                    + rot_x
                    + normal_x * tip_bend_px * flex * flex;
                let fy = anchor_orig[1]
                    + anchor_delta[1] * app.spec.parallax_scale
                    + rot_y
                    + normal_y * tip_bend_px * flex * flex;
                verts.extend_from_slice(&[fx, fy, lu, lv]);
            }
        }

        DrawBatch {
            tex_key: app.tex_key.clone(),
            vertices_xyuv: verts,
            indices: self.patch_indices.clone(),
            opacity: opacity.clamp(0.0, 1.0),
            feather_uv: 0.02,
            apply_bottom_feather: true,
        }
    }
}

impl StageActor for MicroMotionActor {
    fn actor_id(&self) -> &str {
        &self.manifest.id
    }

    fn display_name(&self) -> &str {
        &self.manifest.name
    }

    fn kind(&self) -> ActorKind {
        self.kind
    }

    fn capabilities(&self) -> ActorCapabilities {
        let has_mouth = self.roi_layers.iter().any(|l| {
            matches!(
                l.spec.role,
                RoiPatchRole::MouthOpen | RoiPatchRole::MouthHalf
            )
        });
        let has_blink = self.roi_layers.iter().any(|l| {
            matches!(
                l.spec.role,
                RoiPatchRole::EyeClosed | RoiPatchRole::EyeHalf | RoiPatchRole::EyeSclera
            )
        });
        ActorCapabilities {
            kind: Some(self.kind),
            supports_gaze_follow: true,
            supports_lip_sync: has_mouth || true, // 单图也支持轻柔下颌说话律动
            supports_blink: has_blink,
            supports_motions: true,
            supports_hit_regions: !self.manifest.hit_regions.is_empty(),
            supports_transparent_companion: true,
            prefers_60fps_when_idle: false,
        }
    }

    fn canvas_size(&self) -> [u32; 2] {
        [
            self.manifest.canvas_width.max(1),
            self.manifest.canvas_height.max(1),
        ]
    }

    fn estimated_vram_bytes(&self) -> u64 {
        self.vram_bytes.load(std::sync::atomic::Ordering::Acquire)
    }

    fn needs_continuous_60fps(&self) -> bool {
        if crate::theme::active_motion_mode() == crate::theme::MotionMode::Off {
            // 动效关闭模式：仅在说话口型或过渡切片播放时唤醒，静止后 0% CPU 休眠
            return self.active_clip.is_some() || self.lip_smooth > 0.02 || self.pose_blend < 0.999;
        }
        self.active_clip.is_some()
            || self.blink_active
            || self.blink_value > 0.001
            || (self.double_blink_pending && self.blink_cooldown <= 0.25)
            || self.lip_smooth > 0.02
            || self.active_motion_timer > 0.01
            || self.pat_blush_timer > 0.01
            || self.pat_smile_timer > 0.01
            || self.wink_timer > 0.01
            || self.action_smile_timer > 0.01
            || self.action_blush_timer > 0.01
            || self.action_half_eye_timer > 0.01
            || self.pose_blend < 0.999
            || self.pose_override_timer > 0.01
            || self.pose_bounce_spring.kinetic_energy() > 0.02
            || self.body_spring.kinetic_energy() > 0.02
            || self
                .appendages
                .iter()
                .any(|a| a.spring.kinetic_energy() > 0.03)
    }

    fn step(&mut self, input: &StageAffectiveInput) {
        let dt = if input.dt.is_finite() && input.dt > 0.0 {
            input.dt.clamp(0.001, 0.05)
        } else {
            1.0 / 60.0
        };

        let motion_scale = match input.motion_mode {
            crate::theme::MotionMode::Full => 1.0_f32,
            crate::theme::MotionMode::Reduced => 0.35_f32,
            crate::theme::MotionMode::Off => 0.0_f32,
        };

        let period = match input.action {
            Live2DAction::Sleepy => self.manifest.breath_period_sec * 1.35,
            Live2DAction::Happy | Live2DAction::Butterfly => self.manifest.breath_period_sec * 0.84,
            _ => self.manifest.breath_period_sec,
        }
        .clamp(1.6, 8.0);

        let zen_scale = if input.zen_mode { 0.45 } else { 1.0 };
        if motion_scale > 0.0 {
            self.breath_phase = (self.breath_phase + (TAU / period) * dt) % TAU;
            self.wind_phase = (self.wind_phase + 1.35 * dt) % (TAU * 4.0);
        }
        if input.modulation.nod_intensity > 0.01 {
            self.nod_phase = (self.nod_phase + 3.5 * dt) % TAU;
        }
        if input.speaking || input.lip_energy > 0.02 {
            self.talk_phase = (self.talk_phase + 9.2 * dt) % TAU;
        }
        if self.active_motion_timer > 0.0 {
            self.active_motion_timer = (self.active_motion_timer - dt).max(0.0);
            if self.active_motion_timer == 0.0 {
                self.active_motion_name = None;
            }
        }
        // 内部交互表情计时器随 dt 平滑衰减
        if self.pat_blush_timer > 0.0 {
            self.pat_blush_timer = (self.pat_blush_timer - dt).max(0.0);
        }
        if self.pat_smile_timer > 0.0 {
            self.pat_smile_timer = (self.pat_smile_timer - dt).max(0.0);
        }
        if self.wink_timer > 0.0 {
            self.wink_timer = (self.wink_timer - dt).max(0.0);
        }
        if self.action_smile_timer > 0.0 {
            self.action_smile_timer = (self.action_smile_timer - dt).max(0.0);
        }
        if self.action_blush_timer > 0.0 {
            self.action_blush_timer = (self.action_blush_timer - dt).max(0.0);
        }
        if self.action_half_eye_timer > 0.0 {
            self.action_half_eye_timer = (self.action_half_eye_timer - dt).max(0.0);
        }
        if self.pose_override_timer > 0.0 {
            self.pose_override_timer = (self.pose_override_timer - dt).max(0.0);
            if self.pose_override_timer == 0.0 {
                self.pose_override = None;
            }
        }

        // 多姿势目标判定：v4 过渡动画切片（含链式退出->进入与中途改向）+ v3 280ms 零黑闪交叉淡入回退
        let next_pose = self.resolve_target_pose(input);
        let clip_just_started = self.handle_pose_target_change(next_pose);
        self.advance_active_clip(dt, clip_just_started);
        if self.active_clip.is_none() {
            if self.pose_blend < 1.0 {
                self.pose_blend = (self.pose_blend + dt / POSE_CROSSFADE_DURATION_SEC).min(1.0);
            }
            if self.pose_blend >= 1.0 {
                self.prev_pose = self.curr_pose;
            }
        }
        self.pose_bounce_spring.step([0.0, 0.0], dt);

        // 平滑追视 + Affective 视线偏置
        let target_gx =
            ((input.gaze_xy[0] + input.modulation.gaze_bias[0]) * zen_scale).clamp(-1.0, 1.0);
        let target_gy =
            ((input.gaze_xy[1] + input.modulation.gaze_bias[1]) * zen_scale).clamp(-1.0, 1.0);
        let gaze_k = 1.0 - (-8.5 * dt).exp();
        self.prev_gaze = self.gaze_smooth;
        self.gaze_smooth[0] += (target_gx - self.gaze_smooth[0]) * gaze_k;
        self.gaze_smooth[1] += (target_gy - self.gaze_smooth[1]) * gaze_k;
        let gaze_vel_x = (self.gaze_smooth[0] - self.prev_gaze[0]) / dt;

        self.body_spring
            .step([self.gaze_smooth[0] * 0.65, self.gaze_smooth[1] * 0.45], dt);

        // 眨眼与表情连续调制（完整联动 AffectiveModulation、Live2DAction 与交互表情状态机）
        if !input.zen_mode {
            self.update_blink(dt);
        } else {
            self.blink_value = 0.0;
            self.blink_active = false;
        }
        let exp_k = 1.0 - (-10.0 * dt).exp();
        let target_smile = if input.zen_mode {
            0.0
        } else {
            let from_mod = input.modulation.smile_boost.clamp(0.0, 1.0);
            let from_pat = smoothstep_range(0.0, 0.55, self.pat_smile_timer);
            let from_act_timer = smoothstep_range(0.0, 0.45, self.action_smile_timer) * 0.92;
            let from_action =
                if matches!(input.action, Live2DAction::Happy | Live2DAction::Butterfly) {
                    0.82
                } else {
                    0.0
                };
            from_mod
                .max(from_pat)
                .max(from_act_timer)
                .max(from_action)
                .clamp(0.0, 1.0)
        };
        let target_blush = if input.zen_mode {
            0.0
        } else {
            let from_mod = input.modulation.blush_boost.clamp(0.0, 1.0);
            let from_pat = smoothstep_range(0.0, 0.65, self.pat_blush_timer);
            let from_act_timer = smoothstep_range(0.0, 0.50, self.action_blush_timer) * 0.85;
            from_mod.max(from_pat).max(from_act_timer).clamp(0.0, 1.0)
        };
        let target_eye_half = if input.zen_mode {
            0.0_f32
        } else {
            let from_action: f32 = match input.action {
                Live2DAction::Sleepy => 0.74,
                Live2DAction::Think => 0.46,
                _ => 0.0,
            };
            let from_affective: f32 = if input.affective_state == AffectiveState::Reasoning {
                0.48
            } else {
                0.0
            };
            let from_act_timer: f32 =
                smoothstep_range(0.0, 0.45, self.action_half_eye_timer) * 0.80;
            from_action
                .max(from_affective)
                .max(from_act_timer)
                .clamp(0.0, 1.0)
        };

        self.smile_smooth += (target_smile - self.smile_smooth) * exp_k;
        self.blush_smooth += (target_blush - self.blush_smooth) * exp_k;
        self.eye_half_smooth += (target_eye_half - self.eye_half_smooth) * exp_k;
        let target_lip = if input.speaking || input.lip_energy > 0.01 {
            input.lip_energy.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let lip_k = 1.0 - (-16.0 * dt).exp();
        self.lip_smooth += (target_lip - self.lip_smooth) * lip_k;

        // 非对称自然胸廓呼吸波形（严格乘 motion_scale：Reduced 0.35x / Off 0.0x 冻结周期呼吸）
        let raw_sin = (self.breath_phase - 0.24 * self.breath_phase.sin()).sin();
        let breath_wave = raw_sin * zen_scale * motion_scale;

        let cw = self.manifest.canvas_width.max(1) as f32;
        let ch = self.manifest.canvas_height.max(1) as f32;
        let px_amp_x = self.manifest.parallax_px[0] * motion_scale;
        let px_amp_y = self.manifest.parallax_px[1] * motion_scale;
        let bounce_scale_px = (ch * 0.0055).clamp(4.4, 6.2) * motion_scale;
        self.pose_bounce_y = self.pose_bounce_spring.pos[1] * bounce_scale_px * zen_scale;

        let nod_offset_y = if input.modulation.nod_intensity > 0.01 {
            input.modulation.nod_intensity * (ch * 0.0038) * self.nod_phase.sin()
        } else {
            0.0
        };
        let talk_jaw_dy = if self.lip_smooth > 0.02 {
            self.lip_smooth * (ch * 0.0022) * (0.5 + 0.5 * self.talk_phase.sin())
        } else {
            0.0
        };
        let motion_sway_x = if self.active_motion_timer > 0.0 {
            let env = (self.active_motion_timer / 1.4).clamp(0.0, 1.0);
            (self.wind_phase * 3.2).sin() * (cw * 0.008) * env
        } else {
            0.0
        };

        // 计算 12x16 主网格变形后坐标
        let mut master_batch_verts = Vec::with_capacity((GRID_COLS + 1) * (GRID_ROWS + 1) * 4);
        for r in 0..=GRID_ROWS {
            let v = r as f32 / GRID_ROWS as f32;
            // 底边 v in [0.86, 1.0] 平滑锚定到 0 位移，保证立绘 100% 稳固落地不漂移
            let pin_bottom = 1.0 - smoothstep_range(0.86, 1.0, v);
            // 胸肩呼吸纵向包络（峰值位于 v = 0.34）
            let dv_chest = (v - 0.34) / 0.19;
            let chest_v_env = (-dv_chest * dv_chest).exp();
            // 头部上段权重（v < 0.32）
            let head_env = 1.0 - smoothstep_range(0.10, 0.36, v);
            // 下颌微律动区（v in [0.18, 0.32]）
            let dv_jaw = (v - 0.24) / 0.055;
            let jaw_env = (-dv_jaw * dv_jaw).exp();

            for c in 0..=GRID_COLS {
                let u = c as f32 / GRID_COLS as f32;
                // 略带侧身美感的胸廓横向高斯包络（中心 u = 0.49）
                let du_chest = (u - 0.49) / 0.28;
                let chest_u_env = (-du_chest * du_chest).exp();
                let chest_w = chest_v_env * chest_u_env;

                // 四周边缘柔和衰减防视差拉扯画布外框
                let border_soft = 0.45 + 0.55 * (4.0 * u * (1.0 - u)).clamp(0.0, 1.0).sqrt();

                // 1) 非对称胸廓呼吸：吸气微提肩 + 横向轻扩胸 + 头部极柔和联动上浮
                let dx_breath =
                    (u - 0.49) * cw * self.manifest.breath_amp_x * chest_w * breath_wave;
                let dy_breath = -ch
                    * self.manifest.breath_amp_y
                    * (0.78 * chest_w + 0.32 * head_env)
                    * breath_wave;

                // 2) 鼠标 2.5D 伪深度轻视差 + 二阶弹簧微倾
                let depth_focus = (0.35
                    + 0.65 * (1.0 - ((u - 0.5).hypot((v - 0.28) * 0.8)).min(1.0)))
                    * border_soft;
                let dx_parallax = (self.gaze_smooth[0] * 0.65 + self.body_spring.pos[0] * 0.55)
                    * px_amp_x
                    * depth_focus;
                let dy_parallax = -(self.gaze_smooth[1] * 0.65 + self.body_spring.pos[1] * 0.55)
                    * px_amp_y
                    * depth_focus;
                let head_tilt_dx =
                    (0.34 - v).max(0.0) * self.gaze_smooth[0] * (cw * 0.008) * border_soft;

                let total_dx = (dx_breath + dx_parallax + head_tilt_dx + motion_sway_x * head_env)
                    * pin_bottom;
                let total_dy = (dy_breath
                    + dy_parallax
                    + nod_offset_y * head_env
                    + talk_jaw_dy * jaw_env * chest_u_env
                    + self.pose_bounce_y)
                    * pin_bottom;

                let fx = u * cw + total_dx;
                let fy = v * ch + total_dy;
                self.master_deformed_pts[r * (GRID_COLS + 1) + c] = [fx, fy];
                master_batch_verts.extend_from_slice(&[fx, fy, u, v]);
            }
        }

        // 更新外延悬挂物二阶动力学弹簧
        for (idx, app) in self.appendages.iter_mut().enumerate() {
            let phase_off = idx as f32 * 1.17;
            let breeze = (self.wind_phase + phase_off).sin() * 0.65
                + ((self.wind_phase * 1.93) + phase_off).sin() * 0.35;
            let target_deg = breeze * app.spec.wind_amp_deg * zen_scale
                - gaze_vel_x * 1.8 * app.spec.wind_amp_deg.signum();
            let target_bend = breeze * 3.5 * zen_scale - self.gaze_smooth[0] * 2.5;
            app.spring.step([target_deg, target_bend], dt);
        }

        // 按需解码当前过渡切片单帧（若正在播放过渡动画）
        let active_clip_snapshot = self.active_clip.clone();
        let active_clip_frame = if active_clip_snapshot.is_some() {
            self.ensure_decoded_active_clip_frame()
        } else {
            None
        };

        // 计算当前帧主立绘权重（过渡切片播放期间严格为 0.0，避免 master ROI 与外延部件鬼影）
        let pose_t = smoothstep01(self.pose_blend);
        let master_weight = if active_clip_snapshot.is_some() {
            0.0
        } else if self.prev_pose == self.curr_pose {
            if self.curr_pose.is_none() {
                1.0
            } else {
                0.0
            }
        } else {
            let w_prev = if self.prev_pose.is_none() {
                1.0 - pose_t
            } else {
                0.0
            };
            let w_curr = if self.curr_pose.is_none() {
                pose_t
            } else {
                0.0
            };
            (w_prev + w_curr).clamp(0.0, 1.0)
        };
        self.master_weight = master_weight;
        let appendage_opacity = if self.pose_variants.is_empty() {
            1.0
        } else {
            master_weight
        };

        // 按层次组装绘制批次：底层外延 (z < 0) -> 过渡切片 / 主图多姿势交叉淡入 -> 锁位局部 ROI -> 顶层外延 (z >= 0)
        let mut batches = Vec::with_capacity(2 + self.roi_layers.len() + self.appendages.len());
        let mut scene_clip_frame: Option<Arc<DecodedPremulImage>> = None;
        let mut scene_clip_seq: u64 = 0;
        let mut scene_clip_opacity: f32 = 0.0;
        let mut scene_clip_edge_bg_tex_key: Option<String> = None;
        let mut scene_clip_edge_bg_opacity: f32 = 0.0;

        if appendage_opacity > 0.004 {
            for app in self.appendages.iter().filter(|a| a.spec.z_order < 0) {
                batches.push(self.build_appendage_batch(app, appendage_opacity));
            }
        }
        if let (Some(clip), Some(decoded_frame)) =
            (active_clip_snapshot.as_ref(), active_clip_frame)
        {
            let total_f = clip.frame_count.max(1) as f32;
            let seam_f = CLIP_SEAM_FEATHER_FRAMES.min((total_f * 0.45).max(0.5));
            let pos_f = clip.frame_pos_f32();

            let (clip_op, edge_bg_key, edge_bg_op, draw_bg_under) = if pos_f < seam_f {
                let t = smoothstep01(pos_f / seam_f);
                (
                    t,
                    Some(self.pose_tex_key(clip.from_pose).to_string()),
                    conserved_under_alpha(t),
                    true,
                )
            } else if pos_f > total_f - seam_f {
                let t = smoothstep01((pos_f - (total_f - seam_f)) / seam_f);
                (
                    conserved_under_alpha(t),
                    Some(self.pose_tex_key(clip.to_pose).to_string()),
                    t,
                    false,
                )
            } else {
                (1.0, None, 0.0, true)
            };

            scene_clip_frame = Some(decoded_frame);
            scene_clip_seq = self.clip_frame_seq;
            scene_clip_opacity = clip_op;
            scene_clip_edge_bg_tex_key = edge_bg_key.clone();
            scene_clip_edge_bg_opacity = edge_bg_op;

            if draw_bg_under {
                if let Some(bg_key) = edge_bg_key {
                    if edge_bg_op > 0.001 {
                        batches.push(DrawBatch {
                            tex_key: bg_key,
                            vertices_xyuv: master_batch_verts.clone(),
                            indices: self.base_indices.clone(),
                            opacity: edge_bg_op,
                            feather_uv: 0.0,
                            apply_bottom_feather: true,
                        });
                    }
                }
                if clip_op > 0.001 {
                    batches.push(DrawBatch {
                        tex_key: CLIP_STREAM_TEX_KEY.to_string(),
                        vertices_xyuv: master_batch_verts,
                        indices: self.base_indices.clone(),
                        opacity: clip_op,
                        feather_uv: 0.0,
                        apply_bottom_feather: true,
                    });
                }
            } else {
                if clip_op > 0.001 {
                    batches.push(DrawBatch {
                        tex_key: CLIP_STREAM_TEX_KEY.to_string(),
                        vertices_xyuv: master_batch_verts.clone(),
                        indices: self.base_indices.clone(),
                        opacity: clip_op,
                        feather_uv: 0.0,
                        apply_bottom_feather: true,
                    });
                }
                if let Some(bg_key) = edge_bg_key {
                    if edge_bg_op > 0.001 {
                        batches.push(DrawBatch {
                            tex_key: bg_key,
                            vertices_xyuv: master_batch_verts,
                            indices: self.base_indices.clone(),
                            opacity: edge_bg_op,
                            feather_uv: 0.0,
                            apply_bottom_feather: true,
                        });
                    }
                }
            }
        } else if self.prev_pose != self.curr_pose && pose_t < 0.999 {
            let prev_opacity = conserved_under_alpha(pose_t);
            let curr_opacity = pose_t.clamp(0.0, 1.0);
            if prev_opacity > 0.001 {
                batches.push(DrawBatch {
                    tex_key: self.pose_tex_key(self.prev_pose).to_string(),
                    vertices_xyuv: master_batch_verts.clone(),
                    indices: self.base_indices.clone(),
                    opacity: prev_opacity,
                    feather_uv: 0.0,
                    apply_bottom_feather: true,
                });
            }
            if curr_opacity > 0.001 {
                batches.push(DrawBatch {
                    tex_key: self.pose_tex_key(self.curr_pose).to_string(),
                    vertices_xyuv: master_batch_verts,
                    indices: self.base_indices.clone(),
                    opacity: curr_opacity,
                    feather_uv: 0.0,
                    apply_bottom_feather: true,
                });
            }
        } else {
            batches.push(DrawBatch {
                tex_key: self.pose_tex_key(self.curr_pose).to_string(),
                vertices_xyuv: master_batch_verts,
                indices: self.base_indices.clone(),
                opacity: 1.0,
                feather_uv: 0.0,
                apply_bottom_feather: true,
            });
        }
        if master_weight > 0.004 {
            for layer in &self.roi_layers {
                let op = self.roi_layer_opacity(layer.spec.role, input.action) * master_weight;
                if op > 0.004 {
                    batches.push(self.build_roi_batch(layer, op));
                }
            }
        }
        if appendage_opacity > 0.004 {
            for app in self.appendages.iter().filter(|a| a.spec.z_order >= 0) {
                batches.push(self.build_appendage_batch(app, appendage_opacity));
            }
        }

        self.latest_scene = Some(Arc::new(EvaluatedMicroScene {
            canvas_w: self.manifest.canvas_width.max(1),
            canvas_h: self.manifest.canvas_height.max(1),
            batches,
            ambient: input.ambient,
            bottom_feather: input.bottom_feather,
            clip_frame: scene_clip_frame,
            clip_frame_seq: scene_clip_seq,
            clip_opacity: scene_clip_opacity,
            clip_edge_bg_tex_key: scene_clip_edge_bg_tex_key,
            clip_edge_bg_opacity: scene_clip_edge_bg_opacity,
        }));
    }

    fn paint_gl(
        &mut self,
        painter: &Painter,
        viewport: StageRenderViewport,
        input: &StageAffectiveInput,
    ) -> bool {
        if self.gl_error.lock().ok().is_some_and(|e| e.is_some()) {
            return false;
        }
        let Some(base_scene) = self.latest_scene.as_ref() else {
            return false;
        };
        // 若同帧跨视口（如主舞台 vs 悬浮桌宠/Chat 右翼）请求不同 bottom_feather，轻量覆写而不重复步进物理
        let scene_arc = if base_scene.bottom_feather == input.bottom_feather {
            Arc::clone(base_scene)
        } else {
            let mut cloned = (**base_scene).clone();
            cloned.bottom_feather = input.bottom_feather;
            Arc::new(cloned)
        };

        let pad_x = (viewport.draw_rect.width() * 0.16).clamp(8.0, 96.0);
        let pad_y = (viewport.draw_rect.height() * 0.06).clamp(6.0, 40.0);
        let callback_rect = viewport
            .draw_rect
            .expand2(vec2(pad_x, pad_y))
            .intersect(viewport.clip_rect);
        if callback_rect.width() < 4.0 || callback_rect.height() < 4.0 {
            return false;
        }

        let cw = scene_arc.canvas_w as f32;
        let ch = scene_arc.canvas_h as f32;
        let fit_scale = (callback_rect.width() / cw).min(callback_rect.height() / ch);
        let target_scale = (viewport.draw_rect.width() / cw).min(viewport.draw_rect.height() / ch);
        let pip_boost = if viewport.is_pip { 1.16 } else { 1.0 };
        let zoom = if fit_scale > 1e-5 {
            ((target_scale / fit_scale) * pip_boost).clamp(0.05, 16.0)
        } else {
            pip_boost
        };
        let offset = viewport.draw_rect.center() - callback_rect.center();
        let pip_shift_y = if viewport.is_pip {
            viewport.draw_rect.height() * 0.10
        } else {
            0.0
        };
        let pan_logical = [offset.x, offset.y + pip_shift_y];

        let images_arc = Arc::clone(&self.images);
        let renderer_arc = Arc::clone(&self.gl_renderer);
        let err_arc = Arc::clone(&self.gl_error);
        let vram_arc = Arc::clone(&self.vram_bytes);

        let callback = egui::PaintCallback {
            rect: callback_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let vp = info.viewport_in_pixels();
                    let gl_vp = StageGlViewport {
                        x: vp.left_px,
                        y: vp.from_bottom_px,
                        width: vp.width_px,
                        height: vp.height_px,
                    };
                    if !gl_vp.is_valid() {
                        return;
                    }
                    let Ok(mut guard) = renderer_arc.lock() else {
                        return;
                    };
                    if guard.is_none() {
                        match unsafe { MicroMotionGlRenderer::new(gl) } {
                            Ok(r) => *guard = Some(r),
                            Err(err) => {
                                if let Ok(mut slot) = err_arc.lock() {
                                    *slot = Some(err);
                                }
                                return;
                            }
                        }
                    }
                    if let Some(renderer) = guard.as_mut() {
                        let pan_px = [
                            pan_logical[0] * info.pixels_per_point,
                            pan_logical[1] * info.pixels_per_point,
                        ];
                        match unsafe {
                            renderer.render_scene(gl, &images_arc, &scene_arc, gl_vp, pan_px, zoom)
                        } {
                            Ok(vram) => {
                                vram_arc.store(vram, std::sync::atomic::Ordering::Release);
                            }
                            Err(err) => {
                                if let Ok(mut slot) = err_arc.lock() {
                                    *slot = Some(err);
                                }
                            }
                        }
                    }
                },
            )),
        };

        painter.add(callback);
        true
    }

    fn trigger_motion(&mut self, motion_id: &str) -> bool {
        let trimmed = motion_id.trim();
        if trimmed.is_empty() {
            return false;
        }
        let key = trimmed.to_ascii_lowercase();
        self.active_motion_name = Some(trimmed.to_string());
        if matches!(key.as_str(), "idle" | "reset") {
            self.pose_override = None;
            self.pose_override_timer = 0.0;
        } else {
            let _ = self.activate_pose_override_for_key(&key, INTERACTION_POSE_HOLD_SEC);
        }

        match key.as_str() {
            "happy_cheer" | "happy" | "wave_hello" => {
                self.active_motion_timer = 2.0;
                self.action_smile_timer = self.action_smile_timer.max(2.6);
                self.action_blush_timer = self.action_blush_timer.max(1.8);
                self.body_spring.inject_impulse(2.1, -1.5);
                for (idx, app) in self.appendages.iter_mut().enumerate() {
                    let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                    app.spring.inject_impulse(sign * 24.0, sign * 10.0);
                }
            }
            "shy_fidget" | "shy" => {
                self.active_motion_timer = 2.2;
                self.pat_blush_timer = self.pat_blush_timer.max(2.8);
                self.pat_smile_timer = self.pat_smile_timer.max(2.4);
                self.body_spring.inject_impulse(-1.45, -0.65);
                for (idx, app) in self.appendages.iter_mut().enumerate() {
                    let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                    app.spring.inject_impulse(sign * 15.0, sign * 6.0);
                }
            }
            "think_chin" | "think" => {
                self.active_motion_timer = 1.8;
                self.action_half_eye_timer = self.action_half_eye_timer.max(2.6);
                self.body_spring.inject_impulse(0.95, 0.80);
                for (idx, app) in self.appendages.iter_mut().enumerate() {
                    let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                    app.spring.inject_impulse(sign * 10.0, sign * 4.0);
                }
            }
            "sleepy_yawn" | "sleepy" => {
                self.active_motion_timer = 2.5;
                self.action_half_eye_timer = self.action_half_eye_timer.max(3.2);
                self.blink_active = true;
                self.blink_progress = 0.0;
                self.body_spring.inject_impulse(0.45, -0.95);
                for (idx, app) in self.appendages.iter_mut().enumerate() {
                    let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                    app.spring.inject_impulse(sign * 7.5, sign * 3.5);
                }
            }
            "butterfly_twirl" | "butterfly" => {
                self.active_motion_timer = 2.2;
                self.action_smile_timer = self.action_smile_timer.max(2.4);
                self.body_spring.inject_impulse(1.6, -1.1);
                for (idx, app) in self.appendages.iter_mut().enumerate() {
                    let id_low = app.spec.id.to_ascii_lowercase();
                    let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                    if id_low.contains("butterfly")
                        || id_low.contains("tassel")
                        || id_low.contains("hairpin")
                    {
                        app.spring.inject_impulse(sign * 36.0, sign * 15.0);
                    } else {
                        app.spring.inject_impulse(sign * 20.0, sign * 8.5);
                    }
                }
            }
            "wink_playful" | "wink" => {
                self.active_motion_timer = 1.5;
                self.wink_timer = self.wink_timer.max(1.4);
                self.action_smile_timer = self.action_smile_timer.max(1.8);
                self.action_blush_timer = self.action_blush_timer.max(1.5);
                self.body_spring.inject_impulse(1.55, -0.85);
                for (idx, app) in self.appendages.iter_mut().enumerate() {
                    let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                    app.spring.inject_impulse(sign * 14.0, sign * 6.0);
                }
            }
            _ => {
                self.active_motion_timer = 1.4;
                self.blink_active = true;
                self.blink_progress = 0.0;
                self.body_spring.inject_impulse(1.8, -1.2);
                for (idx, app) in self.appendages.iter_mut().enumerate() {
                    let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                    app.spring.inject_impulse(sign * 22.0, sign * 9.0);
                }
            }
        }
        true
    }

    fn hit_test_and_interact(&mut self, nx: f32, ny: f32) -> Option<StageHitOutcome> {
        if !nx.is_finite() || !ny.is_finite() {
            return None;
        }
        let region = self
            .manifest
            .hit_regions
            .iter()
            .find(|r| {
                let x0 = r.rect[0].min(r.rect[2]);
                let x1 = r.rect[0].max(r.rect[2]);
                let y0 = r.rect[1].min(r.rect[3]);
                let y1 = r.rect[1].max(r.rect[3]);
                nx >= x0 && nx <= x1 && ny >= y0 && ny <= y1
            })?
            .clone();

        let count = self
            .hit_counters
            .entry(region.id.clone())
            .and_modify(|c| *c = c.saturating_add(1))
            .or_insert(1);
        let whisper = if region.whispers.is_empty() {
            None
        } else {
            Some(region.whispers[(*count as usize - 1) % region.whispers.len()].clone())
        };

        let rid_low = region.id.to_ascii_lowercase();
        let mut custom_handled = false;
        if rid_low.contains("head_pat") || rid_low == "head" {
            self.pat_blush_timer = 2.8;
            self.pat_smile_timer = 2.6;
            self.active_motion_timer = self.active_motion_timer.max(2.2);
            self.active_motion_name = Some("head_pat".to_string());
            let matched_mid = region.motion_id.as_deref().is_some_and(|mid| {
                self.activate_pose_override_for_key(mid, INTERACTION_POSE_HOLD_SEC)
            });
            if !matched_mid {
                let _ = self.activate_pose_override_for_key("head_pat", INTERACTION_POSE_HOLD_SEC);
            }
            // 头颈轻柔微歪 + 全发丝弹簧柔和回弹脉冲
            self.body_spring.inject_impulse(1.35, -0.75);
            for (idx, app) in self.appendages.iter_mut().enumerate() {
                let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                app.spring.inject_impulse(sign * 16.0, sign * 6.5);
            }
            custom_handled = true;
        } else if rid_low.contains("cheek_poke")
            || rid_low.contains("cheek")
            || rid_low.contains("face")
        {
            self.pat_blush_timer = self.pat_blush_timer.max(2.0);
            self.wink_timer = 1.4;
            self.active_motion_timer = self.active_motion_timer.max(1.5);
            self.active_motion_name = Some("cheek_poke".to_string());
            let matched_mid = region.motion_id.as_deref().is_some_and(|mid| {
                self.activate_pose_override_for_key(mid, INTERACTION_POSE_HOLD_SEC)
            });
            if !matched_mid {
                let _ =
                    self.activate_pose_override_for_key("cheek_poke", INTERACTION_POSE_HOLD_SEC);
            }
            self.body_spring.inject_impulse(-1.4, -0.55);
            for (idx, app) in self.appendages.iter_mut().enumerate() {
                let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                app.spring.inject_impulse(sign * 12.0, sign * 5.0);
            }
            custom_handled = true;
        } else if rid_low.contains("hairpin_butterfly")
            || rid_low.contains("hairpin")
            || rid_low.contains("butterfly")
        {
            self.active_motion_timer = self.active_motion_timer.max(1.8);
            self.active_motion_name = Some("hairpin_butterfly".to_string());
            let matched_mid = region.motion_id.as_deref().is_some_and(|mid| {
                self.activate_pose_override_for_key(mid, INTERACTION_POSE_HOLD_SEC)
            });
            if !matched_mid {
                let _ = self
                    .activate_pose_override_for_key("hairpin_butterfly", INTERACTION_POSE_HOLD_SEC);
            }
            self.body_spring.inject_impulse(0.75, -0.35);
            for (idx, app) in self.appendages.iter_mut().enumerate() {
                let id_low = app.spec.id.to_ascii_lowercase();
                let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                if id_low.contains("butterfly") || id_low.contains("tassel") {
                    // 定向高频微颤脉冲
                    app.spring.inject_impulse(sign * 38.0, sign * 16.0);
                } else {
                    app.spring.inject_impulse(sign * 5.0, sign * 2.0);
                }
            }
            custom_handled = true;
        }

        if !custom_handled {
            if let Some(mid) = &region.motion_id {
                let _ = self.trigger_motion(mid);
            } else {
                let _ = self.trigger_motion("interact_pulse");
            }
        }

        Some(StageHitOutcome {
            region_id: region.id,
            label: region.label,
            motion_id: region.motion_id,
            whisper,
        })
    }

    fn take_gl_cleanup(&mut self) -> Option<Box<dyn FnOnce(&glow::Context) + Send + 'static>> {
        let renderer = self.gl_renderer.lock().ok()?.take()?;
        Some(Box::new(move |gl: &glow::Context| {
            renderer.destroy(gl);
        }))
    }

    fn destroy_gl(&mut self, gl: &glow::Context) {
        if let Ok(mut guard) = self.gl_renderer.lock() {
            if let Some(r) = guard.take() {
                r.destroy(gl);
            }
        }
    }
}

fn build_grid_indices(cols: usize, rows: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(cols * rows * 6);
    let stride = (cols + 1) as u32;
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let i00 = r * stride + c;
            let i10 = i00 + 1;
            let i01 = (r + 1) * stride + c;
            let i11 = i01 + 1;
            out.extend_from_slice(&[i00, i01, i10, i10, i01, i11]);
        }
    }
    out
}

#[inline]
fn smoothstep01(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
fn smoothstep_range(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    smoothstep01((x - edge0) / (edge1 - edge0))
}

/// Porter-Duff Premultiplied `SRC_OVER` (`ONE, ONE_MINUS_SRC_ALPHA`) 守恒底层不透明度：
/// 在双层交叉淡入期间消除线性 `(1-t) + t*(1-(1-t)) = 0.75` 的 25% 全身透底暗闪，
/// 使重叠主体合成总 Alpha 全程稳定 `>= 0.96`，同时在 `over_t -> 1.0` 时平滑归零杜绝轮廓突跳。
#[inline]
pub(crate) fn conserved_under_alpha(over_t: f32) -> f32 {
    let t = over_t.clamp(0.0, 1.0);
    if t >= 0.9999 {
        return 0.0;
    }
    ((1.0 - t) / (1.0 - 0.96 * t).max(1e-4)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_synthetic_rgba_png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba(color));
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
            .expect("encode test png");
        buf
    }

    #[test]
    fn test_single_portrait_12x16_breathing_parallax_and_grounded_pin() {
        let png = make_synthetic_rgba_png(256, 512, [90, 160, 230, 255]);
        let mut actor = MicroMotionActor::from_single_portrait_png("abyssal-whale", &png)
            .expect("create actor");
        assert_eq!(actor.kind(), ActorKind::SinglePortraitMicro);
        assert_eq!(actor.canvas_size(), [256, 512]);
        assert!(actor.estimated_vram_bytes() >= 256 * 512 * 4);

        let v0 = actor.evaluate_master_vertices_cpu();
        assert_eq!(v0.len(), (GRID_COLS + 1) * (GRID_ROWS + 1));

        // 推进呼吸与鼠标视差：胸廓中心必须产生平滑位移，而底边 v == 1.0 全部 13 个顶点严格锚定不动
        let mut input = StageAffectiveInput {
            frame_id: 2,
            dt: 1.0 / 30.0,
            gaze_xy: [0.85, -0.45],
            lip_energy: 0.65,
            speaking: true,
            ..Default::default()
        };
        for f in 0..24 {
            input.frame_id = 10 + f;
            actor.step(&input);
        }
        let v1 = actor.evaluate_master_vertices_cpu();
        let chest_idx = 5 * (GRID_COLS + 1) + 6;
        let chest_shift =
            (v1[chest_idx][0] - v0[chest_idx][0]).hypot(v1[chest_idx][1] - v0[chest_idx][1]);
        assert!(
            chest_shift > 1.2,
            "chest vertex should respond to breathing and 2.5D parallax, got {chest_shift}"
        );

        for c in 0..=GRID_COLS {
            let bot_idx = GRID_ROWS * (GRID_COLS + 1) + c;
            let expected_x = (c as f32 / GRID_COLS as f32) * 256.0;
            assert!(
                (v1[bot_idx][0] - expected_x).abs() < 1e-4 && (v1[bot_idx][1] - 512.0).abs() < 1e-4,
                "bottom row vertex #{c} must stay strictly pinned at y=512: {:?}",
                v1[bot_idx]
            );
        }
    }

    #[test]
    fn test_microrig_container_roi_lock_and_spring_appendage() {
        let master_png = make_synthetic_rgba_png(300, 500, [80, 120, 200, 255]);
        let eye_png = make_synthetic_rgba_png(60, 24, [40, 60, 100, 255]);
        let mouth_png = make_synthetic_rgba_png(40, 24, [210, 90, 110, 255]);
        let tail_png = make_synthetic_rgba_png(90, 120, [50, 190, 220, 255]);

        let manifest = MicroRigManifest {
            schema_version: 1,
            id: "abyssal-biolume".to_string(),
            name: "深海鲸歌微动体".to_string(),
            canvas_width: 300,
            canvas_height: 500,
            master_image: "master.png".to_string(),
            breath_amp_y: 0.006,
            breath_amp_x: 0.007,
            breath_period_sec: 3.6,
            parallax_px: [14.0, 9.0],
            roi_patches: vec![
                RoiPatchSpec {
                    id: "eyes_closed".to_string(),
                    role: RoiPatchRole::EyeClosed,
                    image: "eye_closed.png".to_string(),
                    rect_px: [120, 110, 60, 24],
                    feather_uv: 0.09,
                    z_order: 1,
                    gaze_shift_px: [0.0, 0.0],
                },
                RoiPatchSpec {
                    id: "mouth_open".to_string(),
                    role: RoiPatchRole::MouthOpen,
                    image: "mouth_open.png".to_string(),
                    rect_px: [130, 155, 40, 24],
                    feather_uv: 0.08,
                    z_order: 2,
                    gaze_shift_px: [0.0, 0.0],
                },
            ],
            spring_appendages: vec![SpringAppendageSpec {
                id: "whale_tail".to_string(),
                image: "tail.png".to_string(),
                rect_px: [180, 310, 90, 120],
                pivot_px: [190.0, 340.0],
                tip_dir: [0.8, 0.6],
                freq_hz: 1.9,
                damping_ratio: 0.35,
                wind_amp_deg: 8.0,
                parallax_scale: 1.1,
                z_order: -1,
            }],
            hit_regions: default_portrait_hit_regions(),
            pose_variants: Vec::new(),
        };

        let mut blobs = BTreeMap::new();
        blobs.insert("master.png".to_string(), master_png);
        blobs.insert("eye_closed.png".to_string(), eye_png);
        blobs.insert("mouth_open.png".to_string(), mouth_png);
        blobs.insert("tail.png".to_string(), tail_png);

        let container_bytes = pack_microrig_container(&manifest, &blobs).expect("pack microrig");
        let (unpacked_m, unpacked_blobs) =
            unpack_microrig_container(&container_bytes).expect("unpack microrig");
        assert_eq!(unpacked_m.id, "abyssal-biolume");

        let mut actor =
            MicroMotionActor::from_manifest_and_blobs(unpacked_m, unpacked_blobs).expect("load");
        assert_eq!(actor.kind(), ActorKind::MicroRig);
        assert!(actor.capabilities().supports_blink);

        // 触发触控脉冲，验证鲸尾二阶弹簧起振并在之后阻尼收敛
        let hit = actor
            .hit_test_and_interact(0.50, 0.12)
            .expect("hit head_pat region");
        assert_eq!(hit.region_id, "head_pat");

        let mut peak_tail_deg = 0.0f32;
        let mut input = StageAffectiveInput {
            dt: 1.0 / 60.0,
            gaze_xy: [0.6, 0.3],
            lip_energy: 0.85,
            speaking: true,
            ..Default::default()
        };
        for f in 0..60 {
            input.frame_id = 100 + f;
            actor.step(&input);
            let off = actor.appendage_spring_offset("whale_tail").unwrap();
            peak_tail_deg = peak_tail_deg.max(off[0].abs());
        }
        assert!(
            peak_tail_deg > 1.5,
            "whale_tail spring should oscillate after impulse, peak={peak_tail_deg}"
        );

        // 验证 mouth_open 贴片左上角与主网格采样点 100% 同坐标锁位零漂移
        let scene = actor.latest_scene.as_ref().unwrap();
        let mouth_batch = scene
            .batches
            .iter()
            .find(|b| b.tex_key == "tex:mouth_open.png")
            .expect("mouth_open batch should be active while speaking");
        let expected_corner = actor.sample_master_deformed_point(130.0, 155.0);
        assert!((mouth_batch.vertices_xyuv[0] - expected_corner[0]).abs() < 1e-5);
        assert!((mouth_batch.vertices_xyuv[1] - expected_corner[1]).abs() < 1e-5);
    }

    #[test]
    fn test_studio_v43_microrig_camel_case_manifest_compat() {
        let studio_json = r#"{
            "schema": "soulrig.microrig.v1",
            "name": "高定微动立绘测试",
            "createdAt": "2026-12-07T06:00:00Z",
            "canvasWidth": 1536,
            "canvasHeight": 2048,
            "layerCount": 14,
            "masterFile": "master_clean.png"
        }"#
        .as_bytes();
        let mut m: MicroRigManifest =
            serde_json::from_slice(studio_json).expect("parse studio microrig.json");
        m.normalize_studio_compat("fallback-id");
        assert_eq!(m.id, "高定微动立绘测试");
        assert_eq!(m.canvas_width, 1536);
        assert_eq!(m.canvas_height, 2048);
        assert_eq!(m.master_image, "master_clean.png");
        assert!(!m.hit_regions.is_empty());
    }

    #[test]
    fn test_microrig_v2_iris_gaze_blink_smile_occlusion_and_interactive_timers() {
        let master_png = make_synthetic_rgba_png(300, 500, [80, 120, 200, 255]);
        let patch_png = make_synthetic_rgba_png(40, 24, [180, 140, 235, 255]);
        let hair_png = make_synthetic_rgba_png(60, 100, [90, 100, 180, 255]);

        let make_roi =
            |id: &str, role: RoiPatchRole, img: &str, rect_px: [u32; 4], gaze: [f32; 2]| {
                RoiPatchSpec {
                    id: id.to_string(),
                    role,
                    image: img.to_string(),
                    rect_px,
                    feather_uv: 0.06,
                    z_order: 0,
                    gaze_shift_px: gaze,
                }
            };

        let manifest = MicroRigManifest {
            schema_version: 2,
            id: "v2-live-test".to_string(),
            name: "活体测试".to_string(),
            canvas_width: 300,
            canvas_height: 500,
            master_image: "master.png".to_string(),
            breath_amp_y: 0.005,
            breath_amp_x: 0.006,
            breath_period_sec: 3.6,
            parallax_px: [10.0, 6.0],
            roi_patches: vec![
                make_roi(
                    "sclera",
                    RoiPatchRole::EyeSclera,
                    "sclera.png",
                    [110, 100, 80, 26],
                    [0.0, 0.0],
                ),
                make_roi(
                    "iris_l",
                    RoiPatchRole::EyeIrisL,
                    "iris_l.png",
                    [118, 104, 24, 20],
                    [0.0, 0.0],
                ),
                make_roi(
                    "iris_r",
                    RoiPatchRole::EyeIrisR,
                    "iris_r.png",
                    [158, 104, 24, 20],
                    [8.0, 4.0],
                ),
                make_roi(
                    "eye_half",
                    RoiPatchRole::EyeHalf,
                    "eye_half.png",
                    [110, 100, 80, 26],
                    [0.0, 0.0],
                ),
                make_roi(
                    "eye_closed",
                    RoiPatchRole::EyeClosed,
                    "eye_closed.png",
                    [110, 100, 80, 26],
                    [0.0, 0.0],
                ),
                make_roi(
                    "eye_smile",
                    RoiPatchRole::EyeSmile,
                    "eye_smile.png",
                    [110, 100, 80, 26],
                    [0.0, 0.0],
                ),
                make_roi(
                    "blush",
                    RoiPatchRole::CheekBlush,
                    "blush.png",
                    [105, 130, 90, 22],
                    [0.0, 0.0],
                ),
            ],
            spring_appendages: vec![
                SpringAppendageSpec {
                    id: "butterfly_hairpin".to_string(),
                    image: "hair.png".to_string(),
                    rect_px: [190, 60, 50, 50],
                    pivot_px: [200.0, 85.0],
                    tip_dir: [1.0, -0.3],
                    freq_hz: 3.2,
                    damping_ratio: 0.30,
                    wind_amp_deg: 6.0,
                    parallax_scale: 1.1,
                    z_order: 2,
                },
                SpringAppendageSpec {
                    id: "silver_tassel_chain".to_string(),
                    image: "hair.png".to_string(),
                    rect_px: [195, 95, 36, 90],
                    pivot_px: [205.0, 95.0],
                    tip_dir: [0.0, 1.0],
                    freq_hz: 2.6,
                    damping_ratio: 0.28,
                    wind_amp_deg: 8.0,
                    parallax_scale: 1.15,
                    z_order: 2,
                },
                SpringAppendageSpec {
                    id: "hair_back_l".to_string(),
                    image: "hair.png".to_string(),
                    rect_px: [60, 100, 60, 120],
                    pivot_px: [90.0, 100.0],
                    tip_dir: [0.0, 1.0],
                    freq_hz: 1.4,
                    damping_ratio: 0.42,
                    wind_amp_deg: 5.0,
                    parallax_scale: 1.0,
                    z_order: -1,
                },
            ],
            hit_regions: default_portrait_hit_regions(),
            pose_variants: Vec::new(),
        };

        let mut blobs = HashMap::new();
        blobs.insert("master.png".to_string(), master_png);
        for k in [
            "sclera.png",
            "iris_l.png",
            "iris_r.png",
            "eye_half.png",
            "eye_closed.png",
            "eye_smile.png",
            "blush.png",
        ] {
            blobs.insert(k.to_string(), patch_png.clone());
        }
        blobs.insert("hair.png".to_string(), hair_png);

        let mut actor =
            MicroMotionActor::from_manifest_and_blobs(manifest, blobs).expect("load v2");
        assert!(actor.capabilities().supports_blink);

        // 1. 虹膜追视位移：gaze=[1.0, 0.0] 时 EyeIrisL 默认向右偏移约 +6px，EyeIrisR 自定义向右偏移约 +8px
        let mut inp = StageAffectiveInput {
            dt: 1.0 / 30.0,
            gaze_xy: [1.0, 0.0],
            ..Default::default()
        };
        for f in 1..=35 {
            inp.frame_id = f;
            actor.blink_value = 0.0;
            actor.blink_active = false;
            actor.blink_cooldown = 9.0;
            actor.step(&inp);
        }
        let scene = actor.latest_scene.as_ref().unwrap();
        let iris_l = scene
            .batches
            .iter()
            .find(|b| b.tex_key == "tex:iris_l.png")
            .expect("iris_l must be active when eyes open");
        let iris_r = scene
            .batches
            .iter()
            .find(|b| b.tex_key == "tex:iris_r.png")
            .expect("iris_r must be active when eyes open");
        let base_l = actor.sample_master_deformed_point(118.0, 104.0);
        let base_r = actor.sample_master_deformed_point(158.0, 104.0);
        let dx_l = iris_l.vertices_xyuv[0] - base_l[0];
        let dx_r = iris_r.vertices_xyuv[0] - base_r[0];
        assert!(
            dx_l > 5.0 && dx_l <= 6.05,
            "default iris_l shift_x expected ~6.0, got {dx_l}"
        );
        assert!(
            dx_r > 6.8 && dx_r <= 8.05,
            "custom iris_r shift_x expected ~8.0, got {dx_r}"
        );

        // 2. 闭眼与笑眼零穿帮门禁：blink > 0.55 或 smile > 0.45 时虹膜不透明度必须严格为 0.0
        actor.blink_value = 0.62;
        assert_eq!(
            actor.roi_layer_opacity(RoiPatchRole::EyeIrisL, Live2DAction::Idle),
            0.0
        );
        assert_eq!(
            actor.roi_layer_opacity(RoiPatchRole::EyeIrisR, Live2DAction::Idle),
            0.0
        );
        assert!(
            actor.roi_layer_opacity(RoiPatchRole::EyeSclera, Live2DAction::Idle) < 0.40,
            "sclera should dim while blinking"
        );
        actor.blink_value = 0.0;
        actor.smile_smooth = 0.52;
        assert_eq!(
            actor.roi_layer_opacity(RoiPatchRole::EyeIrisL, Live2DAction::Idle),
            0.0
        );
        assert_eq!(
            actor.roi_layer_opacity(RoiPatchRole::EyeIrisR, Live2DAction::Idle),
            0.0
        );
        actor.smile_smooth = 0.0;

        // 3. 摸头 head_pat 注入 2.8s 红晕 + 2.6s 笑眼，并随 dt 平滑衰减
        let hit_head = actor
            .hit_test_and_interact(0.48, 0.12)
            .expect("hit head_pat");
        assert_eq!(hit_head.region_id, "head_pat");
        assert!((actor.pat_blush_timer() - 2.8).abs() < 1e-4);
        assert!((actor.pat_smile_timer() - 2.6).abs() < 1e-4);
        for f in 50..62 {
            inp.frame_id = f;
            actor.step(&inp);
        }
        assert!(
            actor.effective_blush() > 0.75,
            "head_pat must lift blush_smooth"
        );
        assert!(
            actor.effective_smile() > 0.75,
            "head_pat must lift smile_smooth"
        );
        assert!(
            actor.pat_blush_timer() < 2.6,
            "pat_blush_timer must decay with dt"
        );

        // 4. 戳脸 cheek_poke 注入 wink_timer = 1.4，点击晶蝶发饰 hairpin_butterfly 定向注入高频弹簧脉冲
        let hit_cheek = actor
            .hit_test_and_interact(0.50, 0.28)
            .expect("hit cheek_poke");
        assert_eq!(hit_cheek.region_id, "cheek_poke");
        assert!((actor.wink_timer() - 1.4).abs() < 1e-4);
        assert!(actor.pat_blush_timer() >= 2.0);

        // 先静置弹簧，再点击发饰核验定向脉冲
        for app in &mut actor.appendages {
            app.spring.pos = [0.0, 0.0];
            app.spring.vel = [0.0, 0.0];
        }
        let hit_pin = actor
            .hit_test_and_interact(0.75, 0.12)
            .expect("hit hairpin_butterfly");
        assert_eq!(hit_pin.region_id, "hairpin_butterfly");
        let pin_vel = actor
            .appendages
            .iter()
            .find(|a| a.spec.id == "butterfly_hairpin")
            .unwrap()
            .spring
            .vel[0]
            .abs();
        let tassel_vel = actor
            .appendages
            .iter()
            .find(|a| a.spec.id == "silver_tassel_chain")
            .unwrap()
            .spring
            .vel[0]
            .abs();
        let back_vel = actor
            .appendages
            .iter()
            .find(|a| a.spec.id == "hair_back_l")
            .unwrap()
            .spring
            .vel[0]
            .abs();
        assert!(
            pin_vel > back_vel * 4.0 && tassel_vel > back_vel * 4.0,
            "pin={pin_vel}, tassel={tassel_vel}, back={back_vel}"
        );

        // 5. trigger_motion 全 6 组互动表情驱动
        for mid in [
            "happy_cheer",
            "shy_fidget",
            "think_chin",
            "sleepy_yawn",
            "butterfly_twirl",
            "wink_playful",
        ] {
            assert!(actor.trigger_motion(mid), "motion {mid} must be accepted");
        }
        assert!(actor.trigger_motion("sleepy_yawn"));
        for f in 80..95 {
            inp.frame_id = f;
            inp.action = Live2DAction::Sleepy;
            actor.step(&inp);
        }
        assert!(
            actor.effective_eye_half() > 0.5,
            "sleepy_yawn / Sleepy must drive EyeHalf opacity"
        );
    }

    #[test]
    fn test_pose_variants_pack_unpack_dir_and_backward_compat() {
        let master_png = make_synthetic_rgba_png(240, 420, [70, 120, 210, 255]);
        let happy_png = make_synthetic_rgba_png(240, 420, [110, 210, 180, 255]);
        let think_png = make_synthetic_rgba_png(240, 420, [140, 130, 225, 255]);
        let shy_png = make_synthetic_rgba_png(240, 420, [225, 145, 175, 255]);

        let manifest = MicroRigManifest {
            schema_version: 2,
            id: "pose-pack-roundtrip".to_string(),
            name: "多姿势立绘测试".to_string(),
            canvas_width: 240,
            canvas_height: 420,
            master_image: "master.png".to_string(),
            breath_amp_y: 0.005,
            breath_amp_x: 0.006,
            breath_period_sec: 3.8,
            parallax_px: [12.0, 7.0],
            roi_patches: Vec::new(),
            spring_appendages: Vec::new(),
            hit_regions: default_portrait_hit_regions(),
            pose_variants: vec![
                PoseVariantSpec {
                    id: "happy".to_string(),
                    action: "happy".to_string(),
                    image: "poses/happy.png".to_string(),
                    label: "开心挥手".to_string(),
                    motion_ids: vec!["wave_hello".to_string(), "butterfly_twirl".to_string()],
                    enter_clip: None,
                    exit_clip: None,
                },
                PoseVariantSpec {
                    id: "think".to_string(),
                    action: "think".to_string(),
                    image: "poses/think.png".to_string(),
                    label: "托腮思考".to_string(),
                    motion_ids: vec!["think_chin".to_string()],
                    enter_clip: None,
                    exit_clip: None,
                },
                PoseVariantSpec {
                    id: "shy".to_string(),
                    action: "shy".to_string(),
                    image: "poses/shy.png".to_string(),
                    label: "轻羞微偏".to_string(),
                    motion_ids: vec!["shy_fidget".to_string(), "wink_playful".to_string()],
                    enter_clip: None,
                    exit_clip: None,
                },
            ],
        };

        let mut blobs = BTreeMap::new();
        blobs.insert("master.png".to_string(), master_png.clone());
        blobs.insert("poses/happy.png".to_string(), happy_png.clone());
        blobs.insert("poses/think.png".to_string(), think_png.clone());
        blobs.insert("poses/shy.png".to_string(), shy_png.clone());

        let container = pack_microrig_container(&manifest, &blobs).expect("pack with poses");
        let (unpacked_m, unpacked_blobs) =
            unpack_microrig_container(&container).expect("unpack with poses");
        assert_eq!(unpacked_m.pose_variants.len(), 3);
        assert_eq!(unpacked_m.pose_variants[0].image, "poses/happy.png");
        assert_eq!(unpacked_blobs.len(), 4);

        // 同时核验目录加载与单文件容器加载
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_root = std::env::temp_dir().join(format!("soul_stage_pose_test_{uniq}"));
        let dir_pack = tmp_root.join("rig_dir");
        let poses_dir = dir_pack.join("poses");
        std::fs::create_dir_all(&poses_dir).expect("create pose dir");
        std::fs::write(
            dir_pack.join("microrig.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(dir_pack.join("master.png"), &master_png).unwrap();
        std::fs::write(poses_dir.join("happy.png"), &happy_png).unwrap();
        std::fs::write(poses_dir.join("think.png"), &think_png).unwrap();
        std::fs::write(poses_dir.join("shy.png"), &shy_png).unwrap();

        let container_file = tmp_root.join("test_actor.microrig");
        std::fs::write(&container_file, &container).unwrap();

        let actor_dir = MicroMotionActor::from_path(&dir_pack).expect("load from dir");
        let actor_bin = MicroMotionActor::from_path(&container_file).expect("load from container");
        assert_eq!(actor_dir.pose_variant_count(), 3);
        assert_eq!(actor_bin.pose_variant_count(), 3);

        // VRAM 必须精确计入 master + 3 张 pose 纹理
        let single_tex_vram = estimate_rgba8_vram_bytes(240, 420, true);
        assert_eq!(actor_bin.estimated_vram_bytes(), single_tex_vram * 4);
        assert_eq!(actor_dir.estimated_vram_bytes(), single_tex_vram * 4);

        // 100% 向后兼容：不含 pose_variants 的旧 v1/v2 JSON 清单照常解析
        let legacy_json = r#"{
            "schema_version": 1,
            "id": "legacy-abyssal",
            "name": "旧版容器",
            "canvas_width": 240,
            "canvas_height": 420,
            "master_image": "master.png"
        }"#;
        let legacy_m: MicroRigManifest =
            serde_json::from_str(legacy_json).expect("legacy manifest must parse");
        assert!(legacy_m.pose_variants.is_empty());

        // 路径穿越拦截门禁
        let mut bad_manifest = manifest.clone();
        bad_manifest.pose_variants[0].image = "../escape.png".to_string();
        assert!(
            pack_microrig_container(&bad_manifest, &blobs).is_err(),
            "path traversal in pose_variants must be rejected"
        );
        let mut bad_blobs = blobs.clone();
        bad_blobs.insert("../evil.png".to_string(), master_png);
        assert!(
            pack_microrig_container(&manifest, &bad_blobs).is_err(),
            "path traversal in blob key must be rejected"
        );

        let _ = std::fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn test_pose_variants_crossfade_bounce_and_roi_suppression() {
        let master_png = make_synthetic_rgba_png(300, 500, [80, 120, 200, 255]);
        let happy_png = make_synthetic_rgba_png(300, 500, [110, 210, 175, 255]);
        let think_png = make_synthetic_rgba_png(300, 500, [145, 130, 230, 255]);
        let shy_png = make_synthetic_rgba_png(300, 500, [230, 150, 185, 255]);
        let mouth_png = make_synthetic_rgba_png(40, 24, [215, 95, 115, 255]);
        let tail_png = make_synthetic_rgba_png(80, 110, [60, 195, 225, 255]);

        let manifest = MicroRigManifest {
            schema_version: 2,
            id: "pose-crossfade-test".to_string(),
            name: "交叉淡入测试".to_string(),
            canvas_width: 300,
            canvas_height: 500,
            master_image: "master.png".to_string(),
            breath_amp_y: 0.005,
            breath_amp_x: 0.006,
            breath_period_sec: 3.8,
            parallax_px: [12.0, 8.0],
            roi_patches: vec![RoiPatchSpec {
                id: "mouth_open".to_string(),
                role: RoiPatchRole::MouthOpen,
                image: "mouth_open.png".to_string(),
                rect_px: [130, 155, 40, 24],
                feather_uv: 0.08,
                z_order: 2,
                gaze_shift_px: [0.0, 0.0],
            }],
            spring_appendages: vec![SpringAppendageSpec {
                id: "whale_tail".to_string(),
                image: "tail.png".to_string(),
                rect_px: [180, 310, 80, 110],
                pivot_px: [190.0, 340.0],
                tip_dir: [0.8, 0.6],
                freq_hz: 1.9,
                damping_ratio: 0.35,
                wind_amp_deg: 8.0,
                parallax_scale: 1.1,
                z_order: -1,
            }],
            hit_regions: default_portrait_hit_regions(),
            pose_variants: vec![
                PoseVariantSpec {
                    id: "happy".to_string(),
                    action: "happy".to_string(),
                    image: "poses/happy.png".to_string(),
                    label: "开心".to_string(),
                    motion_ids: vec!["wave_hello".to_string()],
                    enter_clip: None,
                    exit_clip: None,
                },
                PoseVariantSpec {
                    id: "think".to_string(),
                    action: "think".to_string(),
                    image: "poses/think.png".to_string(),
                    label: "思考".to_string(),
                    motion_ids: vec!["think_chin".to_string()],
                    enter_clip: None,
                    exit_clip: None,
                },
                PoseVariantSpec {
                    id: "shy".to_string(),
                    action: "shy".to_string(),
                    image: "poses/shy.png".to_string(),
                    label: "害羞".to_string(),
                    motion_ids: vec!["shy_fidget".to_string()],
                    enter_clip: None,
                    exit_clip: None,
                },
            ],
        };

        let mut blobs = HashMap::new();
        blobs.insert("master.png".to_string(), master_png);
        blobs.insert("poses/happy.png".to_string(), happy_png);
        blobs.insert("poses/think.png".to_string(), think_png);
        blobs.insert("poses/shy.png".to_string(), shy_png);
        blobs.insert("mouth_open.png".to_string(), mouth_png);
        blobs.insert("tail.png".to_string(), tail_png);

        let mut actor =
            MicroMotionActor::from_manifest_and_blobs(manifest, blobs).expect("load pose actor");
        assert_eq!(actor.active_pose_id(), None);
        assert!((actor.master_weight() - 1.0).abs() < 1e-5);

        // 1. Idle -> Happy: 验证 0.28s 平滑过渡（零黑闪 prev+curr=1）、回弹曲线与 ROI 渐隐
        let dt = 0.02;
        let mut inp = StageAffectiveInput {
            dt,
            action: Live2DAction::Happy,
            speaking: true,
            lip_energy: 0.9,
            gaze_xy: [0.5, -0.2],
            ..Default::default()
        };

        let mut max_down_bounce = 0.0f32;
        let mut min_up_overshoot = 0.0f32;
        let mut saw_mid_crossfade = false;

        for f in 1..=25u64 {
            inp.frame_id = f;
            actor.step(&inp);
            max_down_bounce = max_down_bounce.max(actor.pose_bounce_y());
            min_up_overshoot = min_up_overshoot.min(actor.pose_bounce_y());

            // 第 7 帧约为 0.14s，正好处于 0.28s 交叉淡入中点
            if f == 7 {
                assert!(
                    actor.pose_blend() > 0.35 && actor.pose_blend() < 0.65,
                    "mid crossfade blend expected ~0.5, got {}",
                    actor.pose_blend()
                );
                assert!(actor.needs_continuous_60fps());
                let scene = actor.latest_scene.as_ref().unwrap();
                let master_b = scene
                    .batches
                    .iter()
                    .find(|b| b.tex_key == "tex:master.png")
                    .expect("prev master batch should be present mid-crossfade");
                let happy_b = scene
                    .batches
                    .iter()
                    .find(|b| b.tex_key == "tex:poses/happy.png")
                    .expect("curr happy batch should be present mid-crossfade");
                let combined_alpha =
                    happy_b.opacity + master_b.opacity * (1.0 - happy_b.opacity);
                assert!(
                    combined_alpha >= 0.96 && combined_alpha <= 1.001,
                    "Porter-Duff SRC_OVER combined crossfade alpha must stay >= 0.96 (no 25% dip flash): under={} over={} combined={combined_alpha}",
                    master_b.opacity,
                    happy_b.opacity
                );
                // 两个姿势必须共享同一套 12x16 呼吸与视差变形网格
                assert_eq!(master_b.vertices_xyuv, happy_b.vertices_xyuv);
                saw_mid_crossfade = true;
            }
        }
        assert!(saw_mid_crossfade);
        assert!(
            max_down_bounce > 2.5,
            "pose switch must produce anticipation dip, got {max_down_bounce}"
        );
        assert!(
            min_up_overshoot < -0.4,
            "pose switch must produce damped overshoot rebound, got {min_up_overshoot}"
        );
        assert_eq!(actor.active_pose_id(), Some("happy"));
        assert!((actor.pose_blend() - 1.0).abs() < 1e-5);
        assert!(
            actor.master_weight().abs() < 1e-5,
            "master_weight must be 0.0 once full-body happy pose finishes"
        );

        // 全身姿势活跃期间，master ROI 贴片与外延挂件不得鬼影叠加
        let scene_happy = actor.latest_scene.as_ref().unwrap();
        assert!(
            !scene_happy
                .batches
                .iter()
                .any(|b| b.tex_key == "tex:mouth_open.png"),
            "master mouth_open ROI must be suppressed during full-body pose"
        );
        assert!(
            !scene_happy
                .batches
                .iter()
                .any(|b| b.tex_key == "tex:tail.png"),
            "master spring appendage must be suppressed during full-body pose"
        );

        // 2. Happy -> Think: 两个全身姿势之间交叉淡入，全程 master_weight == 0.0
        inp.action = Live2DAction::Think;
        for f in 30..=50u64 {
            inp.frame_id = f;
            actor.step(&inp);
            assert!(
                actor.master_weight().abs() < 1e-5,
                "master_weight must remain 0.0 between alternate poses"
            );
            let sc = actor.latest_scene.as_ref().unwrap();
            assert!(!sc.batches.iter().any(|b| b.tex_key == "tex:mouth_open.png"));
        }
        assert_eq!(actor.active_pose_id(), Some("think"));
        assert!((actor.pose_blend() - 1.0).abs() < 1e-5);

        // 3. Think -> Idle (speaking): 0.28s 淡回 master，mouth_open ROI 恢复清晰
        inp.action = Live2DAction::Idle;
        inp.speaking = true;
        inp.lip_energy = 0.9;
        for f in 60..=85u64 {
            inp.frame_id = f;
            actor.step(&inp);
        }
        assert_eq!(actor.active_pose_id(), None);
        assert!((actor.master_weight() - 1.0).abs() < 1e-5);
        let scene_idle = actor.latest_scene.as_ref().unwrap();
        assert!(
            scene_idle
                .batches
                .iter()
                .any(|b| b.tex_key == "tex:mouth_open.png"),
            "mouth_open ROI must return cleanly once back on master"
        );

        // 4. 摸头互动触发临时 shy 姿势 (~2.8s)，计时结束后自动淡回 master
        let hit = actor
            .hit_test_and_interact(0.48, 0.12)
            .expect("hit head_pat");
        assert_eq!(hit.region_id, "head_pat");
        inp.speaking = false;
        inp.lip_energy = 0.0;
        for f in 90..=115u64 {
            inp.frame_id = f;
            actor.step(&inp);
        }
        assert_eq!(actor.active_pose_id(), Some("shy"));
        assert!((actor.pose_blend() - 1.0).abs() < 1e-5);

        // 推进超过 2.8s + 0.28s 淡出，验证自动恢复 master
        let mut frame = 200u64;
        for _ in 0..170 {
            inp.frame_id = frame;
            frame += 1;
            actor.step(&inp);
        }
        assert_eq!(actor.active_pose_id(), None);
        assert!((actor.master_weight() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_microrig_v4_container_roundtrip_lazy_clip_vram_and_path_gate() {
        assert_eq!(MAX_BLOB_COUNT, 1024);
        let master_png = make_synthetic_rgba_png(240, 360, [60, 120, 210, 255]);
        let happy_png = make_synthetic_rgba_png(240, 360, [110, 210, 170, 255]);
        let clip_frame_png = make_synthetic_rgba_png(120, 180, [180, 160, 240, 255]);

        let enter_frames: Vec<String> = (0..6)
            .map(|i| format!("clips/happy_enter/f{i:02}.png"))
            .collect();
        let exit_frames: Vec<String> = (0..5)
            .map(|i| format!("clips/happy_exit/f{i:02}.png"))
            .collect();

        let manifest = MicroRigManifest {
            schema_version: 4,
            id: "v4-roundtrip".to_string(),
            name: "微动四代容器测试".to_string(),
            canvas_width: 240,
            canvas_height: 360,
            master_image: "master.png".to_string(),
            breath_amp_y: 0.005,
            breath_amp_x: 0.006,
            breath_period_sec: 3.8,
            parallax_px: [10.0, 6.0],
            roi_patches: Vec::new(),
            spring_appendages: Vec::new(),
            hit_regions: default_portrait_hit_regions(),
            pose_variants: vec![PoseVariantSpec {
                id: "happy".to_string(),
                action: "happy".to_string(),
                image: "poses/happy.png".to_string(),
                label: "开心挥手".to_string(),
                motion_ids: vec!["wave_hello".to_string()],
                enter_clip: Some(TransitionClipSpec {
                    fps: 24.0,
                    frames: enter_frames.clone(),
                }),
                exit_clip: Some(TransitionClipSpec {
                    fps: 24.0,
                    frames: exit_frames.clone(),
                }),
            }],
        };

        let mut blobs = BTreeMap::new();
        blobs.insert("master.png".to_string(), master_png.clone());
        blobs.insert("poses/happy.png".to_string(), happy_png.clone());
        for f in enter_frames.iter().chain(exit_frames.iter()) {
            blobs.insert(f.clone(), clip_frame_png.clone());
        }

        let container = pack_microrig_container(&manifest, &blobs).expect("pack v4 container");
        let (unpacked_m, unpacked_blobs) =
            unpack_microrig_container(&container).expect("unpack v4 container");
        assert_eq!(unpacked_blobs.len(), 2 + 6 + 5);
        assert_eq!(
            unpacked_m.pose_variants[0]
                .enter_clip
                .as_ref()
                .map(|c| c.frames.len()),
            Some(6)
        );
        assert_eq!(
            unpacked_m.pose_variants[0]
                .exit_clip
                .as_ref()
                .map(|c| c.frames.len()),
            Some(5)
        );

        let actor =
            MicroMotionActor::from_manifest_and_blobs(unpacked_m, unpacked_blobs).expect("load v4");
        assert_eq!(actor.transition_clip_count(), 2);
        // 关键门禁：11 帧过渡动画绝不在加载期预解码进常驻图像表，VRAM 仅含 master + happy 两张静态图！
        assert_eq!(
            actor.images.len(),
            2,
            "transition clip frames must NOT be eagerly decoded into images vec"
        );
        let expected_static_vram = estimate_rgba8_vram_bytes(240, 360, true) * 2;
        assert_eq!(actor.estimated_vram_bytes(), expected_static_vram);

        // 校验超过 256 块（如 270 块）也能顺畅打包解包
        let mut many_blobs = blobs.clone();
        for i in 0..260 {
            many_blobs.insert(format!("extra/f{i:03}.png"), clip_frame_png.clone());
        }
        let big_container =
            pack_microrig_container(&manifest, &many_blobs).expect("pack >256 blobs");
        let (_, big_unpacked) =
            unpack_microrig_container(&big_container).expect("unpack >256 blobs");
        assert_eq!(big_unpacked.len(), many_blobs.len());

        // 校验 camelCase 别名与默认 24fps 兼容
        let camel_json = r#"{
            "schemaVersion": 4,
            "id": "camel-v4",
            "masterImage": "master.png",
            "poseVariants": [{
                "id": "happy",
                "action": "happy",
                "image": "poses/happy.png",
                "enterClip": { "frames": ["clips/a.png"] },
                "exitClip": { "fps": 30.0, "frames": ["clips/b.png"] }
            }]
        }"#;
        let parsed: MicroRigManifest =
            serde_json::from_str(camel_json).expect("camelCase v4 manifest");
        assert_eq!(
            parsed.pose_variants[0].enter_clip.as_ref().unwrap().fps,
            24.0
        );
        assert_eq!(
            parsed.pose_variants[0].exit_clip.as_ref().unwrap().fps,
            30.0
        );

        // 路径穿越门禁：enter_clip / exit_clip 中的非法路径必须被拒绝
        let mut bad_enter = manifest.clone();
        bad_enter.pose_variants[0]
            .enter_clip
            .as_mut()
            .unwrap()
            .frames[0] = "../escape.png".to_string();
        assert!(pack_microrig_container(&bad_enter, &blobs).is_err());

        let mut bad_exit = manifest.clone();
        bad_exit.pose_variants[0].exit_clip.as_mut().unwrap().frames[0] = "C:/abs.png".to_string();
        assert!(pack_microrig_container(&bad_exit, &blobs).is_err());
    }

    #[test]
    fn test_microrig_v4_full_transition_lifecycle_chained_and_retarget() {
        let master_png = make_synthetic_rgba_png(240, 360, [70, 120, 210, 255]);
        let happy_png = make_synthetic_rgba_png(240, 360, [110, 215, 175, 255]);
        let think_png = make_synthetic_rgba_png(240, 360, [145, 130, 230, 255]);
        let mouth_png = make_synthetic_rgba_png(40, 24, [215, 95, 115, 255]);
        let tail_png = make_synthetic_rgba_png(60, 90, [60, 195, 225, 255]);

        let make_frame = |r: u8, g: u8, b: u8| make_synthetic_rgba_png(120, 180, [r, g, b, 255]);

        let happy_enter: Vec<String> = (0..8)
            .map(|i| format!("clips/happy_enter/f{i:02}.png"))
            .collect();
        let happy_exit: Vec<String> = (0..6)
            .map(|i| format!("clips/happy_exit/f{i:02}.png"))
            .collect();
        let think_enter: Vec<String> = (0..8)
            .map(|i| format!("clips/think_enter/f{i:02}.png"))
            .collect();
        let think_exit: Vec<String> = (0..6)
            .map(|i| format!("clips/think_exit/f{i:02}.png"))
            .collect();

        let manifest = MicroRigManifest {
            schema_version: 4,
            id: "v4-lifecycle".to_string(),
            name: "过渡动画全生命周期测试".to_string(),
            canvas_width: 240,
            canvas_height: 360,
            master_image: "master.png".to_string(),
            breath_amp_y: 0.005,
            breath_amp_x: 0.006,
            breath_period_sec: 3.8,
            parallax_px: [10.0, 6.0],
            roi_patches: vec![RoiPatchSpec {
                id: "mouth_open".to_string(),
                role: RoiPatchRole::MouthOpen,
                image: "mouth_open.png".to_string(),
                rect_px: [100, 110, 40, 24],
                feather_uv: 0.08,
                z_order: 2,
                gaze_shift_px: [0.0, 0.0],
            }],
            spring_appendages: vec![SpringAppendageSpec {
                id: "whale_tail".to_string(),
                image: "tail.png".to_string(),
                rect_px: [150, 220, 60, 90],
                pivot_px: [160.0, 240.0],
                tip_dir: [0.8, 0.6],
                freq_hz: 1.9,
                damping_ratio: 0.35,
                wind_amp_deg: 8.0,
                parallax_scale: 1.1,
                z_order: -1,
            }],
            hit_regions: default_portrait_hit_regions(),
            pose_variants: vec![
                PoseVariantSpec {
                    id: "happy".to_string(),
                    action: "happy".to_string(),
                    image: "poses/happy.png".to_string(),
                    label: "开心".to_string(),
                    motion_ids: vec!["wave_hello".to_string()],
                    enter_clip: Some(TransitionClipSpec {
                        fps: 24.0,
                        frames: happy_enter.clone(),
                    }),
                    exit_clip: Some(TransitionClipSpec {
                        fps: 24.0,
                        frames: happy_exit.clone(),
                    }),
                },
                PoseVariantSpec {
                    id: "think".to_string(),
                    action: "think".to_string(),
                    image: "poses/think.png".to_string(),
                    label: "思考".to_string(),
                    motion_ids: vec!["think_chin".to_string()],
                    enter_clip: Some(TransitionClipSpec {
                        fps: 24.0,
                        frames: think_enter.clone(),
                    }),
                    exit_clip: Some(TransitionClipSpec {
                        fps: 24.0,
                        frames: think_exit.clone(),
                    }),
                },
            ],
        };

        let mut blobs = HashMap::new();
        blobs.insert("master.png".to_string(), master_png);
        blobs.insert("poses/happy.png".to_string(), happy_png);
        blobs.insert("poses/think.png".to_string(), think_png);
        blobs.insert("mouth_open.png".to_string(), mouth_png);
        blobs.insert("tail.png".to_string(), tail_png);
        for (i, f) in happy_enter.iter().enumerate() {
            blobs.insert(f.clone(), make_frame(100 + i as u8 * 10, 200, 160));
        }
        for (i, f) in happy_exit.iter().enumerate() {
            blobs.insert(f.clone(), make_frame(180 - i as u8 * 10, 180, 160));
        }
        for (i, f) in think_enter.iter().enumerate() {
            blobs.insert(f.clone(), make_frame(130, 120 + i as u8 * 10, 220));
        }
        for (i, f) in think_exit.iter().enumerate() {
            blobs.insert(f.clone(), make_frame(130, 200 - i as u8 * 10, 220));
        }

        let mut actor =
            MicroMotionActor::from_manifest_and_blobs(manifest, blobs).expect("load v4 lifecycle");
        assert_eq!(actor.transition_clip_count(), 4);
        assert!(!actor.is_playing_transition_clip());
        assert_eq!(actor.active_clip_frame_index(), None);
        assert!((actor.master_weight() - 1.0).abs() < 1e-5);

        let dt = 1.0 / 60.0;
        let mut frame_id = 10u64;
        let mut inp = StageAffectiveInput {
            dt,
            action: Live2DAction::Happy,
            speaking: true,
            lip_energy: 0.9,
            ..Default::default()
        };

        // 1. Idle -> Happy (enter_clip: 8 frames @ 24fps = 0.333s ~= 20 steps @ 60fps)
        let mut enter_indices = Vec::new();
        let mut saw_start_seam = false;
        let mut saw_mid_full = false;
        let mut saw_end_seam = false;
        for _ in 0..30 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
            if actor.is_playing_transition_clip() {
                assert!(actor.needs_continuous_60fps());
                assert!(
                    actor.master_weight().abs() < 1e-5,
                    "master_weight must stay 0.0 during transition clip"
                );
                let idx = actor.active_clip_frame_index().expect("frame idx");
                enter_indices.push(idx);
                let sc = actor.latest_scene.as_ref().unwrap();
                assert!(sc.clip_frame.is_some());
                assert!(
                    !sc.batches.iter().any(|b| b.tex_key == "tex:mouth_open.png"),
                    "master ROI must be suppressed during clip playback"
                );
                assert!(
                    !sc.batches.iter().any(|b| b.tex_key == "tex:tail.png"),
                    "master appendage must be suppressed during clip playback"
                );
                if sc.clip_edge_bg_tex_key.as_deref() == Some("tex:master.png") {
                    saw_start_seam = true;
                }
                if sc.clip_edge_bg_tex_key.is_none() && (sc.clip_opacity - 1.0).abs() < 1e-4 {
                    saw_mid_full = true;
                }
                if sc.clip_edge_bg_tex_key.as_deref() == Some("tex:poses/happy.png") {
                    saw_end_seam = true;
                }
            } else {
                break;
            }
        }
        assert!(saw_start_seam, "first 2 frames should feather from master");
        assert!(
            saw_mid_full,
            "middle frames should draw clip at opacity 1.0"
        );
        assert!(saw_end_seam, "last 2 frames should feather into happy pose");
        assert_eq!(enter_indices.first().copied(), Some(0));
        assert_eq!(enter_indices.last().copied(), Some(7));
        assert!(!actor.is_playing_transition_clip());
        assert_eq!(actor.active_pose_id(), Some("happy"));
        assert!(actor.master_weight().abs() < 1e-5);

        // 2. Happy Hold: 保持在 happy 静态姿势，不触发任何过渡切片
        for _ in 0..5 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
            assert!(!actor.is_playing_transition_clip());
            assert_eq!(actor.active_pose_id(), Some("happy"));
        }

        // 3. Happy -> Think: 链式 exit(happy) @ 1.45x -> enter(think) @ 1.25x
        inp.action = Live2DAction::Think;
        let mut saw_exit_happy = false;
        let mut saw_enter_think = false;
        for _ in 0..45 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
            if let Some(clip) = actor.active_clip.as_ref() {
                assert!(actor.master_weight().abs() < 1e-5);
                assert!(actor.needs_continuous_60fps());
                if clip.pose_idx == 0 && clip.is_exit {
                    saw_exit_happy = true;
                    assert!((clip.speed_scale - 1.45).abs() < 1e-4);
                    assert_eq!(clip.chained_next_pose, Some(1));
                } else if clip.pose_idx == 1 && !clip.is_exit {
                    saw_enter_think = true;
                    assert!((clip.speed_scale - 1.25).abs() < 1e-4);
                    assert_eq!(clip.chained_next_pose, None);
                }
            } else {
                break;
            }
        }
        assert!(
            saw_exit_happy,
            "chained transition must play exit(happy) first"
        );
        assert!(
            saw_enter_think,
            "chained transition must seamlessly start enter(think) immediately after exit(happy)"
        );
        assert!(!actor.is_playing_transition_clip());
        assert_eq!(actor.active_pose_id(), Some("think"));
        assert!(actor.master_weight().abs() < 1e-5);

        // 4. Think -> Idle (exit_clip): 播完后平稳落回 Idle，master_weight == 1.0 且 ROI 恢复
        inp.action = Live2DAction::Idle;
        inp.speaking = true;
        inp.lip_energy = 0.9;
        let mut exit_frames_seen = 0usize;
        for _ in 0..30 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
            if actor.is_playing_transition_clip() {
                exit_frames_seen += 1;
                assert!(actor.master_weight().abs() < 1e-5);
            } else {
                break;
            }
        }
        assert!(exit_frames_seen > 0);
        assert!(!actor.is_playing_transition_clip());
        assert_eq!(actor.active_pose_id(), None);
        assert!((actor.master_weight() - 1.0).abs() < 1e-5);
        let sc_idle = actor.latest_scene.as_ref().unwrap();
        assert!(
            sc_idle
                .batches
                .iter()
                .any(|b| b.tex_key == "tex:mouth_open.png"),
            "mouth_open ROI should return once settled back on Idle"
        );

        // 5. 中途快速改目标：Idle -> Happy 播放到一半立即切回 Idle，验证原地平滑倒放回 Idle
        inp.action = Live2DAction::Happy;
        for _ in 0..8 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
        }
        assert!(actor.is_playing_transition_clip());
        inp.action = Live2DAction::Idle;
        inp.frame_id = frame_id;
        frame_id += 1;
        actor.step(&inp);
        assert!(
            actor
                .active_clip
                .as_ref()
                .is_some_and(|c| c.reversed && c.to_pose.is_none()),
            "retargeting back to from_pose mid-clip should reverse playback smoothly"
        );
        for _ in 0..30 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
            if !actor.is_playing_transition_clip() {
                break;
            }
        }
        assert!(!actor.is_playing_transition_clip());
        assert_eq!(actor.active_pose_id(), None);
        assert!((actor.master_weight() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_microrig_v4_reversed_enter_clip_fallback_when_exit_missing() {
        let master_png = make_synthetic_rgba_png(200, 300, [70, 120, 210, 255]);
        let happy_png = make_synthetic_rgba_png(200, 300, [225, 145, 185, 255]);
        let enter_frames: Vec<String> = (0..6)
            .map(|i| format!("clips/happy_enter/f{i:02}.png"))
            .collect();

        let manifest = MicroRigManifest {
            schema_version: 4,
            id: "v4-reverse-fallback".to_string(),
            name: "缺省退出倒放测试".to_string(),
            canvas_width: 200,
            canvas_height: 300,
            master_image: "master.png".to_string(),
            breath_amp_y: 0.005,
            breath_amp_x: 0.006,
            breath_period_sec: 3.8,
            parallax_px: [10.0, 6.0],
            roi_patches: Vec::new(),
            spring_appendages: Vec::new(),
            hit_regions: default_portrait_hit_regions(),
            pose_variants: vec![PoseVariantSpec {
                id: "happy".to_string(),
                action: "happy".to_string(),
                image: "poses/happy.png".to_string(),
                label: "开心".to_string(),
                motion_ids: Vec::new(),
                enter_clip: Some(TransitionClipSpec {
                    fps: 24.0,
                    frames: enter_frames.clone(),
                }),
                exit_clip: None,
            }],
        };

        let mut blobs = HashMap::new();
        blobs.insert("master.png".to_string(), master_png);
        blobs.insert("poses/happy.png".to_string(), happy_png);
        for (i, f) in enter_frames.iter().enumerate() {
            blobs.insert(
                f.clone(),
                make_synthetic_rgba_png(100, 150, [100 + i as u8 * 20, 150, 200, 255]),
            );
        }

        let mut actor =
            MicroMotionActor::from_manifest_and_blobs(manifest, blobs).expect("load reverse actor");
        assert_eq!(actor.transition_clip_count(), 1);

        let dt = 1.0 / 60.0;
        let mut frame_id = 1u64;
        let mut inp = StageAffectiveInput {
            dt,
            action: Live2DAction::Happy,
            ..Default::default()
        };

        // 先正放进入 Happy 并落定
        for _ in 0..30 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
            if !actor.is_playing_transition_clip() {
                break;
            }
        }
        assert_eq!(actor.active_pose_id(), Some("happy"));

        // 切回 Idle：因为 exit_clip 为 None，必须自动倒放 enter_clip（帧索引从 5 递减到 0）
        inp.action = Live2DAction::Idle;
        let mut reversed_seq = Vec::new();
        for _ in 0..30 {
            inp.frame_id = frame_id;
            frame_id += 1;
            actor.step(&inp);
            if let Some(clip) = actor.active_clip.as_ref() {
                assert!(
                    clip.reversed,
                    "exit fallback must play enter_clip in reverse"
                );
                assert!(!clip.is_exit);
                assert!(actor.master_weight().abs() < 1e-5);
                let idx = actor.active_clip_frame_index().unwrap();
                if reversed_seq.last().copied() != Some(idx) {
                    reversed_seq.push(idx);
                }
            } else {
                break;
            }
        }
        assert_eq!(
            reversed_seq,
            vec![5, 4, 3, 2, 1, 0],
            "reversed enter_clip must traverse frame indices 5 -> 0"
        );
        assert!(!actor.is_playing_transition_clip());
        assert_eq!(actor.active_pose_id(), None);
        assert!((actor.master_weight() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_issue65_conserved_crossfade_clip_seam_and_double_blink_no_flicker() {
        // 1. Porter-Duff SRC_OVER 合成总 Alpha 在全 [0, 1] 区间绝不跌破 0.96（彻底根治 0.75 暗闪）
        for step in 0..=100 {
            let t = step as f32 / 100.0;
            let under = conserved_under_alpha(t);
            let combined = t + under * (1.0 - t);
            assert!(
                combined >= 0.96 && combined <= 1.0001,
                "t={t}: under={under}, combined={combined} must stay >= 0.96"
            );
        }
        assert_eq!(conserved_under_alpha(1.0), 0.0);
        assert!((conserved_under_alpha(0.0) - 1.0).abs() < 1e-5);

        // 2. 双眨眼间隔期 needs_continuous_60fps 必须保持 true，防止第二眨卡帧闪烁
        let png = make_synthetic_rgba_png(128, 192, [80, 120, 210, 255]);
        let mut actor =
            MicroMotionActor::from_single_portrait_png("starcat-issue65", &png).unwrap();
        actor.blink_active = false;
        actor.blink_value = 0.0;
        actor.double_blink_pending = true;
        actor.blink_cooldown = 0.11;
        assert!(
            actor.needs_continuous_60fps(),
            "double-blink inter-blink gap must stay at 60fps"
        );

        // 3. 切换至 Happy 首帧未步进前，EyeSmile 不透明度不得从 0.0 瞬跳至 0.75 造成表情闪跳
        actor.smile_smooth = 0.0;
        assert_eq!(
            actor.roi_layer_opacity(RoiPatchRole::EyeSmile, Live2DAction::Happy),
            0.0,
            "Happy ROI smile must ramp via smile_smooth instead of hard jumping to 0.75"
        );
    }
}
