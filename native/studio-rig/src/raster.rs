//! SoulRig 纯 Rust CPU 软光栅渲染器与多帧循环动画 GIF 导出器。
//!
//! 特性：
//! - Premultiplied Alpha 纹理双线性采样，彻底杜绝半透明边缘黑边/白边；
//! - 单通道 `f32` Alpha Coverage 柔边遮罩缓冲（同组自动复用 + `invert_mask` 支持）；
//! - 完整支持 `Normal` / `Add` / `Multiply` / `Screen` 混合模式、`RenderGroupMode::Isolated` 离屏组合成、
//!   `multiply_color` / `screen_color` 调色、`AmbientLightConfig` 环境光与 `Cpu25DPreviewConfig` 2.5D 法线/边缘光预览；
//! - 导出透明 PNG 单帧、RGBA 原始帧、以及由物理摆锤驱动的循环演示动画 GIF (`export_preview_gif`)。

use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;
use std::io::Cursor;
use std::sync::OnceLock;

use image::codecs::gif::{GifEncoder, Repeat};
use image::codecs::png::PngEncoder;
use image::{ColorType, Delay, Frame, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::behavior::BehaviorEngine;
use crate::eval::{EvaluatedFrame, EvaluatedMesh, RigRuntime};
use crate::ir::*;
use crate::motion::{MotionClip, MotionPlayer};
use crate::physics::PhysicsSolver;
use crate::{Result, RigError};

/// CPU 软光栅最大允许单边尺寸（像素）
pub const MAX_RASTER_DIM: u32 = 8192;
/// 循环动画 GIF 导出最大允许单边尺寸（像素）
pub const MAX_GIF_DIM: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MotionPreset {
    /// 全能演示：优雅转头 + 自然眨眼 + 温柔微笑张嘴 + 胸腔呼吸 + 长发/蝴蝶物理摆动
    #[default]
    Showcase,
    /// 9 点伪 3D 转头与后发防露白演示
    HeadTurn,
    /// 自然眨眼与微笑表情演示
    BlinkSmile,
    /// 模拟语流节奏口型开合演示
    TalkLipSync,
    /// 静息呼吸与微风发丝飘动
    IdleBreath,
}

/// CPU 软光栅 2.5D 法线/Toon 侧光/屏幕空间深度边缘光预览配置（与 OpenGL 管线语义对齐）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cpu25DPreviewConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_cpu_light_azimuth")]
    pub light_azimuth_deg: f32,
    #[serde(default = "default_cpu_light_elevation")]
    pub light_elevation_deg: f32,
    #[serde(default = "default_cpu_toon_strength")]
    pub toon_strength: f32,
    #[serde(default = "default_cpu_toon_softness")]
    pub toon_softness: f32,
    #[serde(default = "default_cpu_shadow_tint")]
    pub shadow_tint: [f32; 3],
    #[serde(default = "default_cpu_rim_strength")]
    pub rim_strength: f32,
    #[serde(default = "default_cpu_rim_color_rgb")]
    pub rim_color_rgb: [f32; 3],
    #[serde(default = "default_cpu_rim_radius_px")]
    pub rim_radius_px: f32,
    #[serde(default = "default_cpu_hair_angel_ring_strength")]
    pub hair_angel_ring_strength: f32,
    #[serde(default = "default_cpu_iris_cornea_gloss")]
    pub iris_cornea_gloss: f32,
    #[serde(default = "default_cpu_true")]
    pub isolated_groups_enabled: bool,
    #[serde(default)]
    pub head_angles_deg: [f32; 3],
    /// 二次元脸部 SDF 阴影图强度（`0.0..=1.0`，默认 `0.55`）
    #[serde(default = "default_cpu_face_sdf_strength")]
    pub face_sdf_strength: f32,
    /// 二次元脸部 SDF 阴影交界柔和度（默认 `0.08`）
    #[serde(default = "default_cpu_face_sdf_softness")]
    pub face_sdf_softness: f32,
    /// 动态发丝投脸与下巴投脖阴影强度（`0.0..=1.0`，默认 `0.42`）
    #[serde(default = "default_cpu_cast_shadow_strength")]
    pub cast_shadow_strength: f32,
    /// 发丝投影画布像素基准偏移 `[dx, dy]`（默认 `[5.0, 9.0]`）
    #[serde(default = "default_cpu_cast_shadow_offset_px")]
    pub cast_shadow_offset_px: [f32; 2],
    /// 刘海覆眼区 Stencil 柔和透眼透明度（`0.15..=1.0`，默认 `0.78`）
    #[serde(default = "default_cpu_hair_eye_stencil_alpha")]
    pub hair_eye_stencil_alpha: f32,
}

fn default_cpu_true() -> bool {
    true
}
fn default_cpu_light_azimuth() -> f32 {
    -32.0
}
fn default_cpu_light_elevation() -> f32 {
    34.0
}
fn default_cpu_toon_strength() -> f32 {
    0.38
}
fn default_cpu_toon_softness() -> f32 {
    0.18
}
fn default_cpu_shadow_tint() -> [f32; 3] {
    [0.83, 0.82, 0.94]
}
fn default_cpu_rim_strength() -> f32 {
    0.52
}
fn default_cpu_rim_color_rgb() -> [f32; 3] {
    [0.95, 0.97, 1.0]
}
fn default_cpu_rim_radius_px() -> f32 {
    2.2
}
fn default_cpu_hair_angel_ring_strength() -> f32 {
    0.45
}
fn default_cpu_iris_cornea_gloss() -> f32 {
    0.48
}
fn default_cpu_face_sdf_strength() -> f32 {
    0.55
}
fn default_cpu_face_sdf_softness() -> f32 {
    0.08
}
fn default_cpu_cast_shadow_strength() -> f32 {
    0.42
}
fn default_cpu_cast_shadow_offset_px() -> [f32; 2] {
    [5.0, 9.0]
}
fn default_cpu_hair_eye_stencil_alpha() -> f32 {
    0.78
}

impl Default for Cpu25DPreviewConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            light_azimuth_deg: default_cpu_light_azimuth(),
            light_elevation_deg: default_cpu_light_elevation(),
            toon_strength: default_cpu_toon_strength(),
            toon_softness: default_cpu_toon_softness(),
            shadow_tint: default_cpu_shadow_tint(),
            rim_strength: default_cpu_rim_strength(),
            rim_color_rgb: default_cpu_rim_color_rgb(),
            rim_radius_px: default_cpu_rim_radius_px(),
            hair_angel_ring_strength: default_cpu_hair_angel_ring_strength(),
            iris_cornea_gloss: default_cpu_iris_cornea_gloss(),
            isolated_groups_enabled: true,
            head_angles_deg: [0.0; 3],
            face_sdf_strength: default_cpu_face_sdf_strength(),
            face_sdf_softness: default_cpu_face_sdf_softness(),
            cast_shadow_strength: default_cpu_cast_shadow_strength(),
            cast_shadow_offset_px: default_cpu_cast_shadow_offset_px(),
            hair_eye_stencil_alpha: default_cpu_hair_eye_stencil_alpha(),
        }
    }
}

impl Cpu25DPreviewConfig {
    pub fn disabled() -> Self {
        Self::default()
    }

    pub fn is_shading_active(&self) -> bool {
        self.enabled
            && (self.toon_strength > 1e-4
                || self.rim_strength > 1e-4
                || self.hair_angel_ring_strength > 1e-4
                || self.iris_cornea_gloss > 1e-4
                || self.face_sdf_strength > 1e-4
                || self.cast_shadow_strength > 1e-4)
    }

    pub fn light_dir(&self) -> [f32; 3] {
        let az = self.light_azimuth_deg.clamp(-180.0, 180.0).to_radians();
        let el = self.light_elevation_deg.clamp(-85.0, 85.0).to_radians();
        let c = el.cos();
        let v = [az.sin() * c, el.sin(), az.cos() * c];
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

#[cfg(feature = "gl-renderer")]
impl From<&crate::gl_renderer::Render25DState> for Cpu25DPreviewConfig {
    fn from(s: &crate::gl_renderer::Render25DState) -> Self {
        let c = s.config;
        Self {
            enabled: c.enabled,
            light_azimuth_deg: c.light_azimuth_deg,
            light_elevation_deg: c.light_elevation_deg,
            toon_strength: c.toon_strength,
            toon_softness: c.toon_softness,
            shadow_tint: c.shadow_tint,
            rim_strength: c.rim_strength,
            rim_color_rgb: c.rim_color_rgb(),
            rim_radius_px: c.rim_radius_px,
            hair_angel_ring_strength: c.hair_angel_ring_strength,
            iris_cornea_gloss: c.iris_cornea_gloss,
            isolated_groups_enabled: c.isolated_groups_enabled,
            head_angles_deg: s.head_angles_deg,
            face_sdf_strength: c.face_sdf_strength,
            face_sdf_softness: c.face_sdf_softness,
            cast_shadow_strength: c.cast_shadow_strength,
            cast_shadow_offset_px: c.cast_shadow_offset_px,
            hair_eye_stencil_alpha: c.hair_eye_stencil_alpha,
        }
    }
}

// ============================================================================
// 纹理预处理公共工具（4px Color Alpha-Bleed、Normal/Aux 非预乘扩张与程序化 Face SDF）
// ============================================================================

/// 程序化二次元脸部 SDF 阴影图边长（256×256 单通道 R8）
pub const FACE_SDF_SIZE: usize = 256;

/// 收集文档中所有被网格引用为法线贴图或辅助贴图的纹理 ID 集合 `(normal_ids, aux_ids)`。
/// 这些线性数据纹理必须跳过 Alpha 预乘，防止透明边界法线被乘零弯向 `(-1, -1, -1)` 黑色伪影。
pub fn collect_linear_data_texture_ids(
    doc: &SoulRigDocument,
) -> (HashSet<String>, HashSet<String>) {
    let mut normal_ids = HashSet::new();
    let mut aux_ids = HashSet::new();
    for m in &doc.meshes {
        if let Some(id) = m.normal_texture_id.as_deref() {
            if !id.is_empty() {
                normal_ids.insert(id.to_owned());
            }
        }
        if let Some(id) = m.aux_texture_id.as_deref() {
            if !id.is_empty() {
                aux_ids.insert(id.to_owned());
            }
        }
    }
    (normal_ids, aux_ids)
}

/// 快速 4px（或 `radius_px`）彩色纹理 Alpha Bleed（Color Dilation）：
/// 向 `alpha == 0` 的透明边缘像素拷贝最近有效邻域的 RGB 颜色，**严格保持原始 Alpha 通道不变**，
/// 从源头消除双线性过滤与 Mipmap 产生的黑边/白边接缝。
pub fn dilate_color_rgba8(raw: &mut [u8], width: usize, height: usize, radius_px: usize) {
    let pixel_count = width.saturating_mul(height);
    if pixel_count == 0 || radius_px == 0 || raw.len() < pixel_count * 4 {
        return;
    }

    let mut valid = vec![false; pixel_count];
    let mut any_valid = false;
    let mut any_empty = false;
    for i in 0..pixel_count {
        if raw[i * 4 + 3] > 0 {
            valid[i] = true;
            any_valid = true;
        } else {
            any_empty = true;
        }
    }
    if !any_valid || !any_empty {
        return;
    }

    let mut next_valid = valid.clone();
    let mut scratch = raw[..pixel_count * 4].to_vec();

    const OFFSETS: [(isize, isize); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];

    let w_i = width as isize;
    let h_i = height as isize;

    for _ in 0..radius_px {
        let mut changed = false;
        for y in 0..height {
            let row = y * width;
            for x in 0..width {
                let idx = row + x;
                if valid[idx] {
                    continue;
                }
                let mut sum_r = 0u32;
                let mut sum_g = 0u32;
                let mut sum_b = 0u32;
                let mut count = 0u32;

                // 优先 4-邻域，若无再检查 4 个对角邻域
                for (oi, &(dx, dy)) in OFFSETS.iter().enumerate() {
                    if oi == 4 && count > 0 {
                        break;
                    }
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx < 0 || ny < 0 || nx >= w_i || ny >= h_i {
                        continue;
                    }
                    let nidx = (ny as usize) * width + (nx as usize);
                    if valid[nidx] {
                        sum_r += raw[nidx * 4] as u32;
                        sum_g += raw[nidx * 4 + 1] as u32;
                        sum_b += raw[nidx * 4 + 2] as u32;
                        count += 1;
                    }
                }

                if count > 0 {
                    let half = count / 2;
                    scratch[idx * 4] = ((sum_r + half) / count) as u8;
                    scratch[idx * 4 + 1] = ((sum_g + half) / count) as u8;
                    scratch[idx * 4 + 2] = ((sum_b + half) / count) as u8;
                    // 严格保持原始 alpha == 0 不变
                    next_valid[idx] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
        raw[..pixel_count * 4].copy_from_slice(&scratch);
        valid.copy_from_slice(&next_valid);
    }
}

/// 快速 4px（或 `radius_px`）法线/辅助贴图边缘扩张（**严禁 Premultiply Alpha**）：
/// 1. 对 `alpha == 0` 透明边框沿 8-邻域传播最近有效法线/深度 RGB 值；
/// 2. 扩张半径之外的远端空白背景填充中性默认值（法线 `[128, 128, 255, 255]` / 辅助 `[0, 255, 128, 255]`）；
/// 3. 全图 Alpha 统一置为 `255`，保证 GPU 双线性过滤与 Mipmap 永不把法线拉向黑边 `(-1, -1, -1)`。
pub fn dilate_normal_or_aux_rgba8(
    raw: &mut [u8],
    width: usize,
    height: usize,
    radius_px: usize,
    default_rgba: [u8; 4],
) {
    let pixel_count = width.saturating_mul(height);
    if pixel_count == 0 || raw.len() < pixel_count * 4 {
        return;
    }

    let mut valid = vec![false; pixel_count];
    let mut any_empty = false;
    for i in 0..pixel_count {
        if raw[i * 4 + 3] > 0 {
            valid[i] = true;
        } else {
            any_empty = true;
        }
    }

    if any_empty && radius_px > 0 {
        let mut next_valid = valid.clone();
        let mut scratch = raw[..pixel_count * 4].to_vec();
        const OFFSETS: [(isize, isize); 8] = [
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ];
        let w_i = width as isize;
        let h_i = height as isize;

        for _ in 0..radius_px {
            let mut changed = false;
            for y in 0..height {
                let row = y * width;
                for x in 0..width {
                    let idx = row + x;
                    if valid[idx] {
                        continue;
                    }
                    let mut sum_r = 0u32;
                    let mut sum_g = 0u32;
                    let mut sum_b = 0u32;
                    let mut count = 0u32;
                    for (oi, &(dx, dy)) in OFFSETS.iter().enumerate() {
                        if oi == 4 && count > 0 {
                            break;
                        }
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx < 0 || ny < 0 || nx >= w_i || ny >= h_i {
                            continue;
                        }
                        let nidx = (ny as usize) * width + (nx as usize);
                        if valid[nidx] {
                            sum_r += raw[nidx * 4] as u32;
                            sum_g += raw[nidx * 4 + 1] as u32;
                            sum_b += raw[nidx * 4 + 2] as u32;
                            count += 1;
                        }
                    }
                    if count > 0 {
                        let half = count / 2;
                        scratch[idx * 4] = ((sum_r + half) / count) as u8;
                        scratch[idx * 4 + 1] = ((sum_g + half) / count) as u8;
                        scratch[idx * 4 + 2] = ((sum_b + half) / count) as u8;
                        scratch[idx * 4 + 3] = 255;
                        next_valid[idx] = true;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
            raw[..pixel_count * 4].copy_from_slice(&scratch);
            valid.copy_from_slice(&next_valid);
        }
    }

    // 远端空像素填入中性默认值，并确保全图 alpha = 255
    for i in 0..pixel_count {
        if !valid[i] {
            raw[i * 4] = default_rgba[0];
            raw[i * 4 + 1] = default_rgba[1];
            raw[i * 4 + 2] = default_rgba[2];
        }
        raw[i * 4 + 3] = 255;
    }
}

/// 原地将 Straight RGBA8 像素转换为 Premultiplied Alpha RGBA8。
#[inline]
pub fn premultiply_rgba8_in_place(raw: &mut [u8]) {
    for chunk in raw.chunks_exact_mut(4) {
        let a = chunk[3] as u32;
        chunk[0] = ((chunk[0] as u32 * a + 127) / 255) as u8;
        chunk[1] = ((chunk[1] as u32 * a + 127) / 255) as u8;
        chunk[2] = ((chunk[2] as u32 * a + 127) / 255) as u8;
    }
}

/// 程序化生成 256×256 原神/终末地级对称二次元脸部 SDF 阴影阈值图（单通道 `R8`）。
///
/// 约定：
/// - 基准方向为“主光来自左侧（`u=0` 侧最先受光，`u=1` 侧最后受光）”，值域 `[0, 255]`；
/// - 满足精确镜像互补对称：`sdf(x, y) + sdf(255 - x, y) == 255`，因此光从右侧打来时直接水平翻转 `u -> 1 - u`
///   即可获得 100% 左右完全对称的动漫二分脸影；
/// - 额头与下颌自带柔和蛋形弧线收拢，鼻梁中段微凸形成清爽二次元鼻影，眼窝平缓过渡杜绝发脏。
pub fn generate_anime_face_sdf_map() -> Vec<u8> {
    let mut map = vec![0u8; FACE_SDF_SIZE * FACE_SDF_SIZE];
    let inv_size = 1.0 / FACE_SDF_SIZE as f32;

    for py in 0..FACE_SDF_SIZE {
        let v = (py as f32 + 0.5) * inv_size;
        let y = (v - 0.5) * 2.0; // -1 (额头顶) .. +1 (下巴底)

        // 蛋形脸轮廓调制（关于 x 偶对称）：额头与下颌柔和收弧，颧骨饱满圆润
        let forehead_taper = (-y - 0.28).max(0.0).powi(2) * 0.42;
        let chin_taper = (y - 0.18).max(0.0).powi(2) * 0.72;
        let cheek_fullness = (-((y - 0.06) / 0.34).powi(2)).exp() * 0.10;
        let width_scale = (1.0 + forehead_taper + chin_taper - cheek_fullness).clamp(0.82, 1.85);

        // 鼻梁中段微折线（集中在脸中偏下 y ≈ 0.12），眼窝区域 (y ≈ -0.16) 轻度平滑
        let nose_y = (-((y - 0.12) / 0.22).powi(2)).exp();
        let eye_socket_soft = 1.0 - 0.08 * (-((y + 0.16) / 0.18).powi(2)).exp();

        let row = py * FACE_SDF_SIZE;
        for px in 0..FACE_SDF_SIZE {
            let u = (px as f32 + 0.5) * inv_size;
            let x = (u - 0.5) * 2.0; // -1 (左脸颊) .. +1 (右脸颊)

            let x_shaped = x * width_scale * eye_socket_soft;
            let nose_ridge = nose_y
                * 0.14
                * (x_shaped * 3.8).tanh()
                * (-(x_shaped / 0.36).powi(2)).exp();

            let signed_field = (x_shaped * 0.88 + nose_ridge).clamp(-1.0, 1.0);
            let shaped =
                signed_field * 0.78 + 0.22 * (signed_field * std::f32::consts::FRAC_PI_2).sin();
            // 左受光侧趋近 1.0 (255)，中心鼻梁为 0.5 (128)，右背光侧趋近 0.0 (0)
            let sdf_01 = (0.5 - 0.5 * shaped).clamp(0.0, 1.0);
            map[row + px] = (sdf_01 * 255.0).round() as u8;
        }
    }
    map
}

/// 获取全局共享缓存的 256×256 二次元脸部 SDF 阴影图（零重复计算）。
pub fn cached_anime_face_sdf_map() -> &'static [u8] {
    static FACE_SDF: OnceLock<Vec<u8>> = OnceLock::new();
    FACE_SDF.get_or_init(generate_anime_face_sdf_map).as_slice()
}

/// 根据主光源方向计算画布空间内的动态发丝投影偏移 `[dx, dy]`（Y 向下）。
#[inline]
pub fn compute_cast_shadow_offset_canvas(
    light_dir: [f32; 3],
    base_offset_px: [f32; 2],
) -> [f32; 2] {
    let bx = base_offset_px[0].abs().clamp(0.0, 48.0);
    let by = base_offset_px[1].abs().clamp(0.0, 64.0);
    // 光从左侧来 (light_dir[0] < 0) 时阴影自然落向右方 (+X)；光从上方来 (light_dir[1] > 0) 时阴影落向下方 (+Y)
    let dx = (-light_dir[0]).clamp(-1.0, 1.0) * bx * 1.45;
    let dy = (0.35 + light_dir[1].clamp(-0.25, 1.0) * 0.95) * by;
    [dx, dy]
}

#[inline]
fn sample_face_sdf_bilinear(sdf: &[u8], u: f32, v: f32) -> f32 {
    if sdf.len() < FACE_SDF_SIZE * FACE_SDF_SIZE {
        return 0.5;
    }
    let size = FACE_SDF_SIZE;
    let fx = (u.clamp(0.0, 1.0) * size as f32 - 0.5).clamp(0.0, (size - 1) as f32);
    let fy = (v.clamp(0.0, 1.0) * size as f32 - 0.5).clamp(0.0, (size - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(size - 1);
    let y1 = (y0 + 1).min(size - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let s00 = sdf[y0 * size + x0] as f32;
    let s10 = sdf[y0 * size + x1] as f32;
    let s01 = sdf[y1 * size + x0] as f32;
    let s11 = sdf[y1 * size + x1] as f32;

    let top = s00 + (s10 - s00) * tx;
    let bot = s01 + (s11 - s01) * tx;
    ((top + (bot - top) * ty) / 255.0).clamp(0.0, 1.0)
}

/// 解码并预扩张的非预乘线性数据纹理（专供切线空间法线与深度/AO 辅助贴图双线性采样）。
#[derive(Debug, Clone)]
pub struct LinearTexture {
    pub width: usize,
    pub height: usize,
    /// Straight Non-Premultiplied RGBA f32 (`width * height`)
    pub pixels: Vec<[f32; 4]>,
}

impl LinearTexture {
    pub fn from_png_bytes(bytes: &[u8], default_rgba: [u8; 4]) -> Result<Self> {
        let img = image::load_from_memory(bytes)
            .map_err(|e| RigError::Image(format!("decode linear map PNG failed: {e}")))?
            .to_rgba8();
        let w = img.width() as usize;
        let h = img.height() as usize;
        let mut raw = img.into_raw();
        dilate_normal_or_aux_rgba8(&mut raw, w, h, 4, default_rgba);
        let mut pixels = Vec::with_capacity(w * h);
        for chunk in raw.chunks_exact(4) {
            pixels.push([
                chunk[0] as f32 / 255.0,
                chunk[1] as f32 / 255.0,
                chunk[2] as f32 / 255.0,
                chunk[3] as f32 / 255.0,
            ]);
        }
        Ok(Self {
            width: w,
            height: h,
            pixels,
        })
    }

    #[inline]
    pub fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.5, 0.5, 1.0, 1.0];
        }
        let fx = (u.clamp(0.0, 1.0) * (self.width as f32) - 0.5)
            .clamp(0.0, (self.width - 1) as f32);
        let fy = (v.clamp(0.0, 1.0) * (self.height as f32) - 0.5)
            .clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let p00 = self.pixels[y0 * self.width + x0];
        let p10 = self.pixels[y0 * self.width + x1];
        let p01 = self.pixels[y1 * self.width + x0];
        let p11 = self.pixels[y1 * self.width + x1];

        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;
        [
            p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11,
            p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11,
            p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11,
            p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11,
        ]
    }
}

/// 解码并预转换为 Premultiplied RGBA f32 的纹理，供软光栅高速双线性采样。
#[derive(Debug, Clone)]
pub struct PremulTexture {
    pub width: usize,
    pub height: usize,
    /// Premultiplied RGBA f32 (`width * height`)
    pub pixels: Vec<[f32; 4]>,
}

impl PremulTexture {
    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self> {
        let img = image::load_from_memory(bytes)
            .map_err(|e| RigError::Image(format!("decode texture PNG failed: {e}")))?
            .to_rgba8();
        let w = img.width() as usize;
        let h = img.height() as usize;
        let mut raw = img.into_raw();
        // 4px Color Dilation (Alpha Bleed) before premultiplying to eliminate dark/white seam fringes
        dilate_color_rgba8(&mut raw, w, h, 4);
        let mut pixels = Vec::with_capacity(w * h);
        for i in 0..(w * h) {
            let a = raw[i * 4 + 3] as f32 / 255.0;
            let r = (raw[i * 4] as f32 / 255.0) * a;
            let g = (raw[i * 4 + 1] as f32 / 255.0) * a;
            let b = (raw[i * 4 + 2] as f32 / 255.0) * a;
            pixels.push([r, g, b, a]);
        }
        Ok(Self {
            width: w,
            height: h,
            pixels,
        })
    }

    #[inline]
    pub fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 4];
        }
        let fx = (u.clamp(0.0, 1.0) * (self.width as f32) - 0.5)
            .clamp(0.0, (self.width - 1) as f32);
        let fy = (v.clamp(0.0, 1.0) * (self.height as f32) - 0.5)
            .clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let p00 = self.pixels[y0 * self.width + x0];
        let p10 = self.pixels[y0 * self.width + x1];
        let p01 = self.pixels[y1 * self.width + x0];
        let p11 = self.pixels[y1 * self.width + x1];

        let mut out = [0.0f32; 4];
        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;
        for c in 0..4 {
            out[c] = p00[c] * w00 + p10[c] * w10 + p01[c] * w01 + p11[c] * w11;
        }
        out
    }
}

/// CPU 软光栅上下文（跨多帧复用已解码 Premultiplied 色彩纹理与非预乘 Normal/Aux 线性纹理）。
#[derive(Debug, Default)]
pub struct CpuRasterizer {
    textures: HashMap<String, PremulTexture>,
    linear_textures: HashMap<String, LinearTexture>,
}

impl CpuRasterizer {
    pub fn from_document(doc: &SoulRigDocument) -> Result<Self> {
        let (normal_ids, aux_ids) = collect_linear_data_texture_ids(doc);
        let color_ids: HashSet<&str> = doc
            .meshes
            .iter()
            .map(|m| m.texture_id.as_str())
            .collect();

        let mut textures = HashMap::with_capacity(doc.textures.len());
        let mut linear_textures = HashMap::new();

        for t in &doc.textures {
            if t.png_bytes.is_empty() {
                continue;
            }
            let is_normal = normal_ids.contains(&t.id);
            let is_aux = aux_ids.contains(&t.id);
            if is_normal || is_aux {
                let default_rgba = if is_normal {
                    [128, 128, 255, 255]
                } else {
                    [0, 255, 128, 255]
                };
                let lin = LinearTexture::from_png_bytes(&t.png_bytes, default_rgba)?;
                linear_textures.insert(t.id.clone(), lin);
                // 仅在某纹理同时作为 Color 被引用时才额外保留 Premul 版本
                if color_ids.contains(t.id.as_str()) {
                    let pm = PremulTexture::from_png_bytes(&t.png_bytes)?;
                    textures.insert(t.id.clone(), pm);
                }
            } else {
                let pm = PremulTexture::from_png_bytes(&t.png_bytes)?;
                textures.insert(t.id.clone(), pm);
            }
        }
        Ok(Self {
            textures,
            linear_textures,
        })
    }

    /// 读取已解码的非预乘线性纹理（Normal / Aux），供测试与外部检验使用。
    pub fn linear_texture(&self, id: &str) -> Option<&LinearTexture> {
        self.linear_textures.get(id)
    }

    /// 渲染一帧到 Straight RGBA8 缓冲区（`background = None` 输出透明底）。
    pub fn render_rgba(
        &self,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        width: u32,
        height: u32,
        background: Option<[u8; 4]>,
    ) -> Result<Vec<u8>> {
        self.render_rgba_with_ambient(
            doc,
            evaluated,
            width,
            height,
            background,
            AmbientLightConfig::default(),
        )
    }

    /// 渲染一帧到 Straight RGBA8 缓冲区，并应用统一环境光融合与底部羽化 (`AmbientLightConfig`)。
    pub fn render_rgba_with_ambient(
        &self,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        width: u32,
        height: u32,
        background: Option<[u8; 4]>,
        ambient: AmbientLightConfig,
    ) -> Result<Vec<u8>> {
        self.render_rgba_with_25d(
            doc,
            evaluated,
            width,
            height,
            background,
            ambient,
            Cpu25DPreviewConfig::disabled(),
        )
    }

    /// 渲染一帧到 Straight RGBA8 缓冲区：完整支持 `RenderGroupMode::Isolated` 离屏组合成、
    /// 基础法线/Toon 侧光/屏幕空间深度边缘光 2.5D 预览与环境光融合。
    #[allow(clippy::too_many_arguments)]
    pub fn render_rgba_with_25d(
        &self,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        width: u32,
        height: u32,
        background: Option<[u8; 4]>,
        ambient: AmbientLightConfig,
        preview_25d: Cpu25DPreviewConfig,
    ) -> Result<Vec<u8>> {
        if width == 0 || height == 0 || width > MAX_RASTER_DIM || height > MAX_RASTER_DIM {
            return Err(RigError::Render(format!(
                "output dimensions {width}x{height} out of valid range 1..={MAX_RASTER_DIM}"
            )));
        }
        let w = width as usize;
        let h = height as usize;
        let pixel_count = w
            .checked_mul(h)
            .ok_or_else(|| RigError::Render("raster pixel count overflow".into()))?;
        let out_bytes_len = pixel_count
            .checked_mul(4)
            .ok_or_else(|| RigError::Render("raster RGBA buffer length overflow".into()))?;

        let use_ambient = !ambient.is_neutral();
        let use_25d = preview_25d.is_shading_active();
        let need_fg_layer = use_ambient || (use_25d && preview_25d.rim_strength > 1e-4);
        let bg_px = match background {
            Some([r, g, b, a]) => {
                let af = a as f32 / 255.0;
                [
                    (r as f32 / 255.0) * af,
                    (g as f32 / 255.0) * af,
                    (b as f32 / 255.0) * af,
                    af,
                ]
            }
            None => [0.0, 0.0, 0.0, 0.0],
        };
        // 若启用了环境光/底部羽化或屏幕空间深度边缘光，先在透明前景缓冲上完整合成角色再叠背景
        let init_px = if need_fg_layer { [0.0; 4] } else { bg_px };
        let mut color_buf = vec![init_px; pixel_count];
        let mut mask_buf = vec![0.0f32; pixel_count];
        let mut depth_buf = if use_25d && preview_25d.rim_strength > 1e-4 {
            vec![0.0f32; pixel_count]
        } else {
            Vec::new()
        };
        let mut rim_protect_buf = if use_25d && preview_25d.rim_strength > 1e-4 {
            vec![false; pixel_count]
        } else {
            Vec::new()
        };
        let mut iso_buf: Vec<[f32; 4]> = Vec::new();
        let mut cached_mask_key: Option<Vec<String>> = None;

        // 等比缩放居中映射：画布坐标 -> 输出像素坐标
        let cw = doc.canvas.width.max(1) as f32;
        let ch = doc.canvas.height.max(1) as f32;
        let scale = (w as f32 / cw).min(h as f32 / ch);
        let off_x = (w as f32 - cw * scale) * 0.5;
        let off_y = (h as f32 - ch * scale) * 0.5;

        let art_by_id: HashMap<&str, &ArtMesh> = doc
            .meshes
            .iter()
            .map(|m| (m.id.as_str(), m))
            .collect();
        let iso_groups: HashMap<&str, &RenderGroup> = if preview_25d.isolated_groups_enabled {
            doc.render_groups
                .iter()
                .filter(|rg| rg.mode == RenderGroupMode::Isolated)
                .map(|rg| (rg.id.as_str(), rg))
                .collect()
        } else {
            HashMap::new()
        };

        let total_meshes = evaluated.meshes.len().max(1);
        let light_dir = preview_25d.light_dir();
        let head_rot = [
            preview_25d.head_angles_deg[0].clamp(-45.0, 45.0).to_radians(),
            preview_25d.head_angles_deg[1].clamp(-45.0, 45.0).to_radians(),
            preview_25d.head_angles_deg[2].clamp(-45.0, 45.0).to_radians(),
        ];

        // 2.5D 脸部 SDF 阴影图（全局共享缓存）+ 动态发丝投脸/下巴投脖投影缓冲 + 眼部 Stencil 透眼保护
        let face_sdf = if use_25d && preview_25d.face_sdf_strength > 1e-4 {
            Some(cached_anime_face_sdf_map())
        } else {
            None
        };
        let need_cast_shadow = use_25d && preview_25d.cast_shadow_strength > 1e-4;
        let mut hair_cast_buf: Vec<f32> = Vec::new();
        let mut chin_cast_buf: Vec<f32> = Vec::new();
        if need_cast_shadow {
            let [cs_dx, cs_dy] =
                compute_cast_shadow_offset_canvas(light_dir, preview_25d.cast_shadow_offset_px);
            let hair_off_x = off_x + cs_dx * scale;
            let hair_off_y = off_y + cs_dy * scale;
            let chin_off_x = off_x + cs_dx * 0.35 * scale;
            let chin_off_y = off_y + (cs_dy.abs() * 0.85 + 6.0) * scale;

            for mesh in &evaluated.meshes {
                if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                    continue;
                }
                let semantic = art_by_id
                    .get(mesh.mesh_id.as_str())
                    .map(|a| a.semantic)
                    .unwrap_or(SemanticPart::Unknown);
                let Some(mtex) = self.textures.get(&mesh.texture_id) else {
                    continue;
                };
                if semantic.is_hair_front() {
                    if hair_cast_buf.is_empty() {
                        hair_cast_buf.resize(pixel_count, 0.0);
                    }
                    rasterize_mesh_mask(
                        mesh,
                        mtex,
                        scale,
                        hair_off_x,
                        hair_off_y,
                        w,
                        h,
                        &mut hair_cast_buf,
                    );
                } else if semantic == SemanticPart::Face {
                    if chin_cast_buf.is_empty() {
                        chin_cast_buf.resize(pixel_count, 0.0);
                    }
                    rasterize_mesh_mask(
                        mesh,
                        mtex,
                        scale,
                        chin_off_x,
                        chin_off_y,
                        w,
                        h,
                        &mut chin_cast_buf,
                    );
                }
            }
        }
        let mut eye_stencil_buf = if use_25d && preview_25d.hair_eye_stencil_alpha < 0.999 {
            vec![false; pixel_count]
        } else {
            Vec::new()
        };

        let mut cursor = 0usize;
        while cursor < evaluated.meshes.len() {
            let first = &evaluated.meshes[cursor];
            let first_iso = art_by_id
                .get(first.mesh_id.as_str())
                .and_then(|a| a.render_group_id.as_deref())
                .and_then(|gid| iso_groups.get(gid).copied());

            if let Some(rg) = first_iso {
                let start = cursor;
                let mut end = cursor + 1;
                while end < evaluated.meshes.len() {
                    let next_gid = art_by_id
                        .get(evaluated.meshes[end].mesh_id.as_str())
                        .and_then(|a| a.render_group_id.as_deref());
                    if next_gid == Some(rg.id.as_str()) {
                        end += 1;
                    } else {
                        break;
                    }
                }
                cursor = end;

                if rg.opacity <= 1e-4 {
                    continue;
                }
                if iso_buf.len() != pixel_count {
                    iso_buf.resize(pixel_count, [0.0; 4]);
                } else {
                    iso_buf.fill([0.0; 4]);
                }

                for idx in start..end {
                    let mesh = &evaluated.meshes[idx];
                    if !mesh.visible || mesh.indices.len() < 3 {
                        continue;
                    }
                    let Some(tex) = self.textures.get(&mesh.texture_id) else {
                        continue;
                    };
                    let art = art_by_id.get(mesh.mesh_id.as_str()).copied();
                    let (child_op, child_mul, child_scr, child_masks, child_inv_mask) =
                        resolve_cpu_isolated_child(mesh, art, rg);
                    if child_op <= 1e-4 {
                        continue;
                    }
                    let use_mask = !child_masks.is_empty();
                    if use_mask {
                        update_cpu_mask_buf(
                            self,
                            evaluated,
                            &child_masks,
                            scale,
                            off_x,
                            off_y,
                            w,
                            h,
                            &mut mask_buf,
                            &mut cached_mask_key,
                        );
                    }
                    let semantic = art.map(|a| a.semantic).unwrap_or(SemanticPart::Unknown);
                    let depth_base = 0.12 + 0.80 * (idx as f32 / total_meshes as f32);
                    let normal_tex = mesh
                        .normal_texture_id
                        .as_deref()
                        .and_then(|id| self.linear_textures.get(id));
                    let aux_tex = mesh
                        .aux_texture_id
                        .as_deref()
                        .and_then(|id| self.linear_textures.get(id));
                    rasterize_mesh_color_ext(
                        mesh,
                        tex,
                        normal_tex,
                        aux_tex,
                        scale,
                        off_x,
                        off_y,
                        w,
                        h,
                        if use_mask { Some(&mask_buf) } else { None },
                        child_inv_mask,
                        child_op,
                        child_mul,
                        child_scr,
                        semantic,
                        use_25d,
                        preview_25d,
                        light_dir,
                        head_rot,
                        depth_base,
                        face_sdf,
                        if hair_cast_buf.is_empty() {
                            None
                        } else {
                            Some(&hair_cast_buf)
                        },
                        if chin_cast_buf.is_empty() {
                            None
                        } else {
                            Some(&chin_cast_buf)
                        },
                        if eye_stencil_buf.is_empty() {
                            None
                        } else {
                            Some(&mut eye_stencil_buf)
                        },
                        if depth_buf.is_empty() {
                            None
                        } else {
                            Some(&mut depth_buf)
                        },
                        if rim_protect_buf.is_empty() {
                            None
                        } else {
                            Some(&mut rim_protect_buf)
                        },
                        &mut iso_buf,
                    );
                }

                // 将整张离屏组缓冲按组级参数一次性合成到主 color_buf
                let rg_use_mask = !rg.mask_meshes.is_empty();
                if rg_use_mask {
                    update_cpu_mask_buf(
                        self,
                        evaluated,
                        &rg.mask_meshes,
                        scale,
                        off_x,
                        off_y,
                        w,
                        h,
                        &mut mask_buf,
                        &mut cached_mask_key,
                    );
                }
                composite_isolated_buffer(
                    &iso_buf,
                    &mut color_buf,
                    rg,
                    if rg_use_mask { Some(&mask_buf) } else { None },
                );
            } else {
                let idx = cursor;
                cursor += 1;
                let mesh = &evaluated.meshes[idx];
                if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                    continue;
                }
                let Some(tex) = self.textures.get(&mesh.texture_id) else {
                    continue;
                };
                let use_mask = !mesh.mask_meshes.is_empty();
                if use_mask {
                    update_cpu_mask_buf(
                        self,
                        evaluated,
                        &mesh.mask_meshes,
                        scale,
                        off_x,
                        off_y,
                        w,
                        h,
                        &mut mask_buf,
                        &mut cached_mask_key,
                    );
                }
                let semantic = art_by_id
                    .get(mesh.mesh_id.as_str())
                    .map(|a| a.semantic)
                    .unwrap_or(SemanticPart::Unknown);
                let depth_base = 0.12 + 0.80 * (idx as f32 / total_meshes as f32);
                let normal_tex = mesh
                    .normal_texture_id
                    .as_deref()
                    .and_then(|id| self.linear_textures.get(id));
                let aux_tex = mesh
                    .aux_texture_id
                    .as_deref()
                    .and_then(|id| self.linear_textures.get(id));
                rasterize_mesh_color_ext(
                    mesh,
                    tex,
                    normal_tex,
                    aux_tex,
                    scale,
                    off_x,
                    off_y,
                    w,
                    h,
                    if use_mask { Some(&mask_buf) } else { None },
                    mesh.invert_mask,
                    mesh.opacity,
                    mesh.multiply_color,
                    mesh.screen_color,
                    semantic,
                    use_25d,
                    preview_25d,
                    light_dir,
                    head_rot,
                    depth_base,
                    face_sdf,
                    if hair_cast_buf.is_empty() {
                        None
                    } else {
                        Some(&hair_cast_buf)
                    },
                    if chin_cast_buf.is_empty() {
                        None
                    } else {
                        Some(&chin_cast_buf)
                    },
                    if eye_stencil_buf.is_empty() {
                        None
                    } else {
                        Some(&mut eye_stencil_buf)
                    },
                    if depth_buf.is_empty() {
                        None
                    } else {
                        Some(&mut depth_buf)
                    },
                    if rim_protect_buf.is_empty() {
                        None
                    } else {
                        Some(&mut rim_protect_buf)
                    },
                    &mut color_buf,
                );
            }
        }

        // 屏幕空间深度边缘光后处理（仅在实心外轮廓或大层次落差叠加，严格保护眼睛/五官免受内部白边洗白）
        if !depth_buf.is_empty() && preview_25d.rim_strength > 1e-4 {
            let lxy_len = light_dir[0].hypot(light_dir[1]).max(1e-4);
            let step_x = (light_dir[0] / lxy_len) * preview_25d.rim_radius_px.clamp(0.5, 6.0);
            // 画布 Y 向下、光源 Y 向上，因此需要翻转 Y 偏移方向
            let step_y = -(light_dir[1] / lxy_len) * preview_25d.rim_radius_px.clamp(0.5, 6.0);
            let rim_rgb = preview_25d.rim_color_rgb;
            let rim_str = preview_25d.rim_strength.clamp(0.0, 1.5);
            for py in 0..h {
                let sy = ((py as f32 + step_y).round() as isize).clamp(0, h as isize - 1) as usize;
                let row_off = py * w;
                let srow_off = sy * w;
                for px in 0..w {
                    let idx = row_off + px;
                    if !rim_protect_buf.is_empty() && rim_protect_buf[idx] {
                        continue;
                    }
                    let fg = color_buf[idx];
                    if fg[3] <= 0.55 {
                        continue;
                    }
                    let cur_d = depth_buf[idx];
                    if cur_d <= 1e-4 {
                        continue;
                    }
                    let sx = ((px as f32 + step_x).round() as isize).clamp(0, w as isize - 1) as usize;
                    let nb_d = depth_buf[srow_off + sx];
                    let drop = cur_d - nb_d;
                    // 外部剪影边缘 (nb_d <= 0.02) 允许完整边缘光；角色内部相邻图层间严格提高门槛并收敛，杜绝脸部/衣物内部白雾
                    let is_outer_silhouette = nb_d <= 0.02;
                    let min_drop = if is_outer_silhouette { 0.015 } else { 0.18 };
                    let inner_scale = if is_outer_silhouette { 1.0 } else { 0.28 };
                    if drop > min_drop {
                        let solid_gate = smoothstep_f32(0.55, 0.92, fg[3]);
                        let edge = smoothstep_f32(min_drop, min_drop + 0.12, drop);
                        let rw = (edge * solid_gate * rim_str * 0.52 * inner_scale).clamp(0.0, 0.78);
                        if rw > 1e-4 {
                            let inv_a = 1.0 / fg[3];
                            let sr = (fg[0] * inv_a).clamp(0.0, 1.0);
                            let sg = (fg[1] * inv_a).clamp(0.0, 1.0);
                            let sb = (fg[2] * inv_a).clamp(0.0, 1.0);
                            let nr = (sr + rim_rgb[0] * rw * (1.0 - sr)).clamp(0.0, 1.0);
                            let ng = (sg + rim_rgb[1] * rw * (1.0 - sg)).clamp(0.0, 1.0);
                            let nb = (sb + rim_rgb[2] * rw * (1.0 - sb)).clamp(0.0, 1.0);
                            color_buf[idx] = [nr * fg[3], ng * fg[3], nb * fg[3], fg[3]];
                        }
                    }
                }
            }
        }

        if need_fg_layer {
            let fade_span = ambient.bottom_fade_end - ambient.bottom_fade_start;
            let rim_str = ambient.rim_color[3].clamp(0.0, 1.0);
            for py in 0..h {
                let canvas_y_norm = ((py as f32 + 0.5 - off_y) / (ch * scale)).clamp(0.0, 1.0);
                let fade = if use_ambient && fade_span > 1e-4 {
                    let t = ((canvas_y_norm - ambient.bottom_fade_start) / fade_span).clamp(0.0, 1.0);
                    let smooth = t * t * (3.0 - 2.0 * t);
                    1.0 - smooth
                } else {
                    1.0
                };
                let row_off = py * w;
                for px in 0..w {
                    let idx = row_off + px;
                    let mut fg = color_buf[idx];
                    if use_ambient && fg[3] > 1e-5 {
                        let inv_a = 1.0 / fg[3];
                        let mut r = (fg[0] * inv_a) * ambient.multiply[0];
                        let mut g = (fg[1] * inv_a) * ambient.multiply[1];
                        let mut b = (fg[2] * inv_a) * ambient.multiply[2];
                        r = (r + ambient.screen[0] - r * ambient.screen[0]).clamp(0.0, 1.0);
                        g = (g + ambient.screen[1] - g * ambient.screen[1]).clamp(0.0, 1.0);
                        b = (b + ambient.screen[2] - b * ambient.screen[2]).clamp(0.0, 1.0);
                        if rim_str > 1e-4 {
                            // 仅对实心内部顶部叠加柔和天光，与 OpenGL 着色器对齐
                            let interior = smoothstep_f32(0.65, 0.98, fg[3]);
                            let rw = rim_str * interior * (1.0 - canvas_y_norm) * 0.12;
                            r = (r + ambient.rim_color[0] * rw * (1.0 - r)).clamp(0.0, 1.0);
                            g = (g + ambient.rim_color[1] * rw * (1.0 - g)).clamp(0.0, 1.0);
                            b = (b + ambient.rim_color[2] * rw * (1.0 - b)).clamp(0.0, 1.0);
                        }
                        let na = (fg[3] * fade).clamp(0.0, 1.0);
                        fg = [r * na, g * na, b * na, na];
                    }
                    let inv_fa = 1.0 - fg[3];
                    color_buf[idx] = [
                        fg[0] + bg_px[0] * inv_fa,
                        fg[1] + bg_px[1] * inv_fa,
                        fg[2] + bg_px[2] * inv_fa,
                        fg[3] + bg_px[3] * inv_fa,
                    ];
                }
            }
        }

        // 转回 Straight RGBA8
        let mut out = vec![0u8; out_bytes_len];
        for (i, pm) in color_buf.into_iter().enumerate() {
            let a = pm[3].clamp(0.0, 1.0);
            if a > 1e-5 {
                let r = (pm[0] / a).clamp(0.0, 1.0);
                let g = (pm[1] / a).clamp(0.0, 1.0);
                let b = (pm[2] / a).clamp(0.0, 1.0);
                out[i * 4] = (r * 255.0 + 0.5) as u8;
                out[i * 4 + 1] = (g * 255.0 + 0.5) as u8;
                out[i * 4 + 2] = (b * 255.0 + 0.5) as u8;
                out[i * 4 + 3] = (a * 255.0 + 0.5) as u8;
            }
        }
        Ok(out)
    }
}

#[inline]
fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[allow(clippy::too_many_arguments)]
fn update_cpu_mask_buf(
    raster: &CpuRasterizer,
    evaluated: &EvaluatedFrame,
    mask_ids: &[String],
    scale: f32,
    off_x: f32,
    off_y: f32,
    w: usize,
    h: usize,
    mask_buf: &mut [f32],
    cached_mask_key: &mut Option<Vec<String>>,
) {
    let mut key = mask_ids.to_vec();
    key.sort();
    if cached_mask_key.as_ref() == Some(&key) {
        return;
    }
    mask_buf.fill(0.0);
    for mask_id in mask_ids {
        if let Some(&mi) = evaluated.mesh_index_by_id.get(mask_id) {
            let mask_mesh = &evaluated.meshes[mi];
            if mask_mesh.visible && mask_mesh.opacity > 1e-4 {
                if let Some(mtex) = raster.textures.get(&mask_mesh.texture_id) {
                    rasterize_mesh_mask(mask_mesh, mtex, scale, off_x, off_y, w, h, mask_buf);
                }
            }
        }
    }
    *cached_mask_key = Some(key);
}

fn resolve_cpu_isolated_child(
    mesh: &EvaluatedMesh,
    art: Option<&ArtMesh>,
    rg: &RenderGroup,
) -> (f32, [f32; 4], [f32; 4], Vec<String>, bool) {
    let opacity = if rg.opacity > 1e-4 && (rg.opacity - 1.0).abs() > 1e-4 {
        let already_premultiplied = art.is_none_or(|a| {
            a.opacity_grid.is_some()
                || (mesh.opacity - a.opacity * rg.opacity).abs()
                    <= (mesh.opacity - a.opacity).abs() + 1e-4
        });
        if already_premultiplied {
            (mesh.opacity / rg.opacity).clamp(0.0, 1.0)
        } else {
            mesh.opacity.clamp(0.0, 1.0)
        }
    } else {
        mesh.opacity.clamp(0.0, 1.0)
    };
    let mul = art.map(|a| a.multiply_color).unwrap_or(mesh.multiply_color);
    let scr = art.map(|a| a.screen_color).unwrap_or(mesh.screen_color);
    let (masks, inv_mask) = if let Some(a) = art {
        (a.mask_meshes.clone(), a.invert_mask)
    } else if !rg.mask_meshes.is_empty() && mesh.mask_meshes == rg.mask_meshes {
        (Vec::new(), false)
    } else {
        (mesh.mask_meshes.clone(), mesh.invert_mask)
    };
    (opacity, mul, scr, masks, inv_mask)
}

fn composite_isolated_buffer(
    iso_buf: &[[f32; 4]],
    dst_buf: &mut [[f32; 4]],
    rg: &RenderGroup,
    mask_buf: Option<&[f32]>,
) {
    let op = rg.opacity.clamp(0.0, 1.0);
    let mul = rg.multiply_color;
    let scr = rg.screen_color;
    let has_tint = (mul[0] - 1.0).abs() > 1e-4
        || (mul[1] - 1.0).abs() > 1e-4
        || (mul[2] - 1.0).abs() > 1e-4
        || (mul[3] - 1.0).abs() > 1e-4
        || scr[0].abs() > 1e-4
        || scr[1].abs() > 1e-4
        || scr[2].abs() > 1e-4;

    for (idx, &src_raw) in iso_buf.iter().enumerate() {
        if src_raw[3] <= 1e-5 {
            continue;
        }
        let mask_cov = match mask_buf {
            Some(mb) => {
                let cov = mb[idx];
                let eff = if rg.invert_mask { 1.0 - cov } else { cov };
                if eff <= 1e-4 {
                    continue;
                }
                eff
            }
            None => 1.0,
        };
        let mut src = src_raw;
        if has_tint {
            let inv_a = 1.0 / src[3];
            let mut sr = (src[0] * inv_a) * mul[0];
            let mut sg = (src[1] * inv_a) * mul[1];
            let mut sb = (src[2] * inv_a) * mul[2];
            sr = sr + scr[0] - sr * scr[0];
            sg = sg + scr[1] - sg * scr[1];
            sb = sb + scr[2] - sb * scr[2];
            let na = (src[3] * mul[3]).clamp(0.0, 1.0);
            src = [sr * na, sg * na, sb * na, na];
        }
        let factor = op * mask_cov;
        let sr = src[0] * factor;
        let sg = src[1] * factor;
        let sb = src[2] * factor;
        let sa = (src[3] * factor).clamp(0.0, 1.0);
        if sa <= 1e-5 {
            continue;
        }
        dst_buf[idx] = blend_premul(dst_buf[idx], [sr, sg, sb, sa], rg.blend_mode);
    }
}

#[inline]
fn blend_premul(dst: [f32; 4], src: [f32; 4], mode: BlendMode) -> [f32; 4] {
    let [sr, sg, sb, sa] = src;
    let inv_sa = 1.0 - sa;
    match mode {
        BlendMode::Normal => [
            sr + dst[0] * inv_sa,
            sg + dst[1] * inv_sa,
            sb + dst[2] * inv_sa,
            sa + dst[3] * inv_sa,
        ],
        BlendMode::Add => [
            (dst[0] + sr).min(1.0),
            (dst[1] + sg).min(1.0),
            (dst[2] + sb).min(1.0),
            (dst[3] + sa * (1.0 - dst[3])).min(1.0),
        ],
        BlendMode::Multiply => [
            (sr * dst[0] + dst[0] * inv_sa).clamp(0.0, 1.0),
            (sg * dst[1] + dst[1] * inv_sa).clamp(0.0, 1.0),
            (sb * dst[2] + dst[2] * inv_sa).clamp(0.0, 1.0),
            dst[3],
        ],
        BlendMode::Screen => [
            (sr + dst[0] - sr * dst[0]).clamp(0.0, 1.0),
            (sg + dst[1] - sg * dst[1]).clamp(0.0, 1.0),
            (sb + dst[2] - sb * dst[2]).clamp(0.0, 1.0),
            (sa + dst[3] * inv_sa).clamp(0.0, 1.0),
        ],
    }
}

#[inline]
fn rotate_normal_head(n: [f32; 3], rot: [f32; 3]) -> [f32; 3] {
    let (cy, sy) = (rot[0].cos(), rot[0].sin());
    let (cp, sp) = (rot[1].cos(), rot[1].sin());
    let (cz, sz) = (rot[2].cos(), rot[2].sin());
    // Ry
    let x1 = cy * n[0] + sy * n[2];
    let y1 = n[1];
    let z1 = -sy * n[0] + cy * n[2];
    // Rx
    let x2 = x1;
    let y2 = cp * y1 - sp * z1;
    let z2 = sp * y1 + cp * z1;
    // Rz
    let x3 = cz * x2 - sz * y2;
    let y3 = sz * x2 + cz * y2;
    let z3 = z2;
    let len = (x3 * x3 + y3 * y3 + z3 * z3).sqrt().max(1e-6);
    [x3 / len, y3 / len, z3 / len]
}

#[inline]
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

#[allow(clippy::too_many_arguments)]
fn rasterize_mesh_mask(
    mesh: &EvaluatedMesh,
    tex: &PremulTexture,
    scale: f32,
    off_x: f32,
    off_y: f32,
    w: usize,
    h: usize,
    mask_buf: &mut [f32],
) {
    let vlen = mesh.positions.len().min(mesh.uvs.len());
    let tri_count = mesh.indices.len() / 3;
    for t in 0..tri_count {
        let i0 = mesh.indices[t * 3] as usize;
        let i1 = mesh.indices[t * 3 + 1] as usize;
        let i2 = mesh.indices[t * 3 + 2] as usize;
        if i0 >= vlen || i1 >= vlen || i2 >= vlen {
            continue;
        }
        let p0 = [
            mesh.positions[i0][0] * scale + off_x,
            mesh.positions[i0][1] * scale + off_y,
        ];
        let p1 = [
            mesh.positions[i1][0] * scale + off_x,
            mesh.positions[i1][1] * scale + off_y,
        ];
        let p2 = [
            mesh.positions[i2][0] * scale + off_x,
            mesh.positions[i2][1] * scale + off_y,
        ];
        let uv0 = mesh.uvs[i0];
        let uv1 = mesh.uvs[i1];
        let uv2 = mesh.uvs[i2];

        let mut area = edge_fn(p0[0], p0[1], p1[0], p1[1], p2[0], p2[1]);
        if area.abs() <= 1e-5 {
            continue;
        }
        let (a, b, c, ua, ub, uc) = if area > 0.0 {
            (p0, p1, p2, uv0, uv1, uv2)
        } else {
            area = -area;
            (p0, p2, p1, uv0, uv2, uv1)
        };
        let inv_area = 1.0 / area;

        let min_x = (a[0].min(b[0]).min(c[0]).floor() as isize).max(0) as usize;
        let max_x = (a[0].max(b[0]).max(c[0]).ceil() as isize).min(w as isize - 1).max(0) as usize;
        let min_y = (a[1].min(b[1]).min(c[1]).floor() as isize).max(0) as usize;
        let max_y = (a[1].max(b[1]).max(c[1]).ceil() as isize).min(h as isize - 1).max(0) as usize;
        if min_x > max_x || min_y > max_y {
            continue;
        }

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            let row_off = py * w;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let w0 = edge_fn(b[0], b[1], c[0], c[1], fx, fy);
                if w0 < -1e-4 {
                    continue;
                }
                let w1 = edge_fn(c[0], c[1], a[0], a[1], fx, fy);
                if w1 < -1e-4 {
                    continue;
                }
                let w2 = edge_fn(a[0], a[1], b[0], b[1], fx, fy);
                if w2 < -1e-4 {
                    continue;
                }
                let l0 = w0 * inv_area;
                let l1 = w1 * inv_area;
                let l2 = w2 * inv_area;
                let u = ua[0] * l0 + ub[0] * l1 + uc[0] * l2;
                let v = ua[1] * l0 + ub[1] * l1 + uc[1] * l2;
                let src_a = tex.sample_bilinear(u, v)[3] * mesh.opacity;
                if src_a > 1e-5 {
                    let idx = row_off + px;
                    mask_buf[idx] = (mask_buf[idx] + src_a * (1.0 - mask_buf[idx])).clamp(0.0, 1.0);
                }
            }
        }
    }
}

#[inline]
fn sample_cast_shadow_5tap(buf: &[f32], px: usize, py: usize, w: usize, h: usize) -> f32 {
    let xm = px.saturating_sub(2);
    let xp = (px + 2).min(w - 1);
    let ym = py.saturating_sub(2);
    let yp = (py + 2).min(h - 1);
    let c0 = buf[py * w + px];
    let c1 = buf[py * w + xm];
    let c2 = buf[py * w + xp];
    let c3 = buf[ym * w + px];
    let c4 = buf[yp * w + px];
    (c0 * 0.4 + (c1 + c2 + c3 + c4) * 0.15).clamp(0.0, 1.0)
}

#[allow(clippy::too_many_arguments)]
fn rasterize_mesh_color_ext(
    mesh: &EvaluatedMesh,
    tex: &PremulTexture,
    normal_tex: Option<&LinearTexture>,
    aux_tex: Option<&LinearTexture>,
    scale: f32,
    off_x: f32,
    off_y: f32,
    w: usize,
    h: usize,
    mask_buf: Option<&[f32]>,
    invert_mask: bool,
    mesh_opacity: f32,
    mul: [f32; 4],
    scr: [f32; 4],
    semantic: SemanticPart,
    use_25d: bool,
    cfg_25d: Cpu25DPreviewConfig,
    light_dir: [f32; 3],
    head_rot: [f32; 3],
    depth_base: f32,
    face_sdf: Option<&[u8]>,
    hair_cast_buf: Option<&[f32]>,
    chin_cast_buf: Option<&[f32]>,
    mut eye_stencil_buf: Option<&mut [bool]>,
    mut depth_buf: Option<&mut [f32]>,
    mut rim_protect_buf: Option<&mut [bool]>,
    color_buf: &mut [[f32; 4]],
) {
    let has_tint = (mul[0] - 1.0).abs() > 1e-4
        || (mul[1] - 1.0).abs() > 1e-4
        || (mul[2] - 1.0).abs() > 1e-4
        || (mul[3] - 1.0).abs() > 1e-4
        || scr[0].abs() > 1e-4
        || scr[1].abs() > 1e-4
        || scr[2].abs() > 1e-4;
    let mesh_25d = use_25d && !matches!(mesh.blend_mode, BlendMode::Add | BlendMode::Multiply);
    let is_face = semantic == SemanticPart::Face;
    let is_neck = semantic == SemanticPart::Neck;
    let is_hair = semantic.is_hair_front() || semantic.is_hair_side() || semantic.is_hair_back();
    let is_hair_front_bang = semantic.is_hair_front() && semantic != SemanticPart::Ahoge;
    let is_iris = semantic.is_eye_iris() || semantic.is_eye_pupil();
    let is_eye_white = semantic.is_eye_white() || semantic.is_eye_sclera_shadow();
    let marks_eye_stencil = is_iris || is_eye_white || semantic.is_eye_highlight();
    let is_facial_detail_no_rim = is_iris
        || is_eye_white
        || semantic.is_eye_lash()
        || semantic.is_eye_highlight()
        || semantic.is_eyebrow()
        || semantic.is_eyelid_skin()
        || semantic.is_eyelid_crease()
        || semantic.is_mouth_skin()
        || semantic.is_teeth()
        || matches!(
            semantic,
            SemanticPart::Blush
                | SemanticPart::Nose
                | SemanticPart::MouthInterior
                | SemanticPart::MouthLip
                | SemanticPart::Tongue
        );
    let preserve_vivid_pigment = is_iris
        || semantic.is_eye_highlight()
        || semantic.is_eye_lash()
        || semantic == SemanticPart::Blush;
    let is_skin = matches!(
        semantic,
        SemanticPart::Face
            | SemanticPart::Neck
            | SemanticPart::Nose
            | SemanticPart::Blush
            | SemanticPart::MouthUpperSkin
            | SemanticPart::MouthLowerSkin
    ) || semantic.is_ear()
        || semantic.is_eyelid_skin()
        || semantic.is_hand();
    let receives_cast_shadow =
        matches!(semantic, SemanticPart::Face | SemanticPart::Neck | SemanticPart::Blush | SemanticPart::Nose);
    let use_face_sdf =
        mesh_25d && is_face && face_sdf.is_some() && cfg_25d.face_sdf_strength > 1e-4;

    // 预计算头部水平局部空间光照向量（与 GLSL Face SDF 公式严格一致）
    let (cy_yaw, sy_yaw) = (head_rot[0].cos(), head_rot[0].sin());
    let lxz_raw = [
        light_dir[0] * cy_yaw - light_dir[2] * sy_yaw,
        light_dir[0] * sy_yaw + light_dir[2] * cy_yaw,
    ];
    let lxz_len = (lxz_raw[0] * lxz_raw[0] + lxz_raw[1] * lxz_raw[1]).sqrt().max(1e-4);
    let light_xz = [lxz_raw[0] / lxz_len, lxz_raw[1] / lxz_len];
    let sdf_threshold = (0.5 - light_xz[1] * 0.54).clamp(-0.06, 0.98);
    let sdf_soft = cfg_25d.face_sdf_softness.clamp(0.015, 0.35);
    let face_sdf_str = cfg_25d.face_sdf_strength.clamp(0.0, 1.0);
    let cast_shadow_str = cfg_25d.cast_shadow_strength.clamp(0.0, 1.0);
    let hair_eye_alpha = cfg_25d.hair_eye_stencil_alpha.clamp(0.15, 1.0);

    let vlen = mesh.positions.len().min(mesh.uvs.len());
    let tri_count = mesh.indices.len() / 3;
    for t in 0..tri_count {
        let i0 = mesh.indices[t * 3] as usize;
        let i1 = mesh.indices[t * 3 + 1] as usize;
        let i2 = mesh.indices[t * 3 + 2] as usize;
        if i0 >= vlen || i1 >= vlen || i2 >= vlen {
            continue;
        }
        let p0 = [
            mesh.positions[i0][0] * scale + off_x,
            mesh.positions[i0][1] * scale + off_y,
        ];
        let p1 = [
            mesh.positions[i1][0] * scale + off_x,
            mesh.positions[i1][1] * scale + off_y,
        ];
        let p2 = [
            mesh.positions[i2][0] * scale + off_x,
            mesh.positions[i2][1] * scale + off_y,
        ];
        let uv0 = mesh.uvs[i0];
        let uv1 = mesh.uvs[i1];
        let uv2 = mesh.uvs[i2];

        let mut area = edge_fn(p0[0], p0[1], p1[0], p1[1], p2[0], p2[1]);
        if area.abs() <= 1e-5 {
            continue;
        }
        let (a, b, c, ua, ub, uc) = if area > 0.0 {
            (p0, p1, p2, uv0, uv1, uv2)
        } else {
            area = -area;
            (p0, p2, p1, uv0, uv2, uv1)
        };
        let inv_area = 1.0 / area;

        let min_x = (a[0].min(b[0]).min(c[0]).floor() as isize).max(0) as usize;
        let max_x = (a[0].max(b[0]).max(c[0]).ceil() as isize).min(w as isize - 1).max(0) as usize;
        let min_y = (a[1].min(b[1]).min(c[1]).floor() as isize).max(0) as usize;
        let max_y = (a[1].max(b[1]).max(c[1]).ceil() as isize).min(h as isize - 1).max(0) as usize;
        if min_x > max_x || min_y > max_y {
            continue;
        }

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            let row_off = py * w;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let w0 = edge_fn(b[0], b[1], c[0], c[1], fx, fy);
                if w0 < -1e-4 {
                    continue;
                }
                let w1 = edge_fn(c[0], c[1], a[0], a[1], fx, fy);
                if w1 < -1e-4 {
                    continue;
                }
                let w2 = edge_fn(a[0], a[1], b[0], b[1], fx, fy);
                if w2 < -1e-4 {
                    continue;
                }

                let idx = row_off + px;
                let mask_cov = match mask_buf {
                    Some(mb) => {
                        let cov = mb[idx];
                        let eff = if invert_mask { 1.0 - cov } else { cov };
                        if eff <= 1e-4 {
                            continue;
                        }
                        eff
                    }
                    None => 1.0,
                };

                let l0 = w0 * inv_area;
                let l1 = w1 * inv_area;
                let l2 = w2 * inv_area;
                let u = ua[0] * l0 + ub[0] * l1 + uc[0] * l2;
                let v = ua[1] * l0 + ub[1] * l1 + uc[1] * l2;

                let mut src = tex.sample_bilinear(u, v);
                if src[3] <= 1e-5 {
                    continue;
                }

                let mut aux_depth_h = None;
                if has_tint || mesh_25d {
                    let inv_a = 1.0 / src[3];
                    let mut sr = (src[0] * inv_a) * mul[0];
                    let mut sg = (src[1] * inv_a) * mul[1];
                    let mut sb = (src[2] * inv_a) * mul[2];
                    if has_tint {
                        sr = sr + scr[0] - sr * scr[0];
                        sg = sg + scr[1] - sg * scr[1];
                        sb = sb + scr[2] - sb * scr[2];
                    }
                    if mesh_25d {
                        let ucx = (u - 0.5) * 2.0;
                        let ucy = (v - 0.5) * 2.0;
                        let r2 = (ucx * ucx + ucy * ucy).min(1.8);
                        let nz = (1.0 - (r2 * 0.45).min(0.80)).max(0.20).sqrt();
                        let nlen = ((ucx * 0.62).powi(2) + (-ucy * 0.56).powi(2) + nz * nz)
                            .sqrt()
                            .max(1e-6);
                        let mut n_tangent =
                            [(ucx * 0.62) / nlen, (-ucy * 0.56) / nlen, nz / nlen];
                        if let Some(ntex) = normal_tex {
                            let s = ntex.sample_bilinear(u, v);
                            let mx = s[0] * 2.0 - 1.0;
                            let my = s[1] * 2.0 - 1.0;
                            let mz = s[2] * 2.0 - 1.0;
                            let mlen = (mx * mx + my * my + mz * mz).sqrt();
                            if mlen > 0.05 {
                                let nm = [mx / mlen, my / mlen, mz / mlen];
                                let sm = if is_skin { 0.58 } else { 0.18 };
                                let bx = nm[0] * (1.0 - sm) + n_tangent[0] * sm;
                                let by = nm[1] * (1.0 - sm) + n_tangent[1] * sm;
                                let bz = nm[2] * (1.0 - sm) + n_tangent[2] * sm;
                                let blen = (bx * bx + by * by + bz * bz).sqrt().max(1e-6);
                                n_tangent = [bx / blen, by / blen, bz / blen];
                            }
                        }
                        let mut ao = 1.0f32;
                        let mut spec_w = 1.0f32;
                        if let Some(atex) = aux_tex {
                            let s = atex.sample_bilinear(u, v);
                            aux_depth_h = Some(s[0] * 0.06);
                            ao = 0.65 + 0.35 * s[1];
                            spec_w = 0.35 + 0.90 * s[2];
                        }

                        let n = rotate_normal_head(n_tangent, head_rot);
                        let ndotl = n[0] * light_dir[0] + n[1] * light_dir[1] + n[2] * light_dir[2];

                        if use_face_sdf {
                            if let Some(sdf) = face_sdf {
                                let sdf_u = if light_xz[0] >= 0.0 { 1.0 - u } else { u };
                                let sdf_val = sample_face_sdf_bilinear(sdf, sdf_u, v);
                                let sdf_lit = smoothstep_f32(
                                    sdf_threshold - sdf_soft,
                                    sdf_threshold + sdf_soft,
                                    sdf_val,
                                ) * ao;
                                // Face SDF 仅对暗面施加通透柔影，严格不抬亮/不漂白受光侧肤色与腮红！
                                // 当光源靠近正前方向时自然收敛，确保 0° 正面 100% 还原原画质感。
                                let side_light_gate = smoothstep_f32(0.18, 0.72, light_xz[0].abs());
                                let eff_sdf_str = face_sdf_str * (0.25 + 0.75 * side_light_gate);
                                let edge_d = (sdf_val - sdf_threshold) / (sdf_soft * 1.45).max(0.02);
                                let sss_band = (-edge_d * edge_d).exp();
                                let st = cfg_25d.shadow_tint;
                                let f_tint = [
                                    st[0] * 0.65 + 0.905 * 0.35,
                                    st[1] * 0.65 + 0.800 * 0.35,
                                    st[2] * 0.65 + 0.865 * 0.35,
                                ];
                                let sss_rgb = [0.99, 0.91, 0.88];
                                let sss_w = sss_band * 0.22 * eff_sdf_str;
                                let apply_face = |val: f32, ft: f32, sss_c: f32| -> f32 {
                                    let sh = val * (1.0 + (ft - 1.0) * 0.75);
                                    let lt = val;
                                    let mut res = sh + (lt - sh) * sdf_lit;
                                    res = res * (1.0 - sss_w) + (res * sss_c).min(val) * sss_w;
                                    (val + (res.clamp(0.0, 1.0) - val) * eff_sdf_str)
                                        .clamp(0.0, 1.0)
                                };
                                sr = apply_face(sr, f_tint[0], sss_rgb[0]);
                                sg = apply_face(sg, f_tint[1], sss_rgb[1]);
                                sb = apply_face(sb, f_tint[2], sss_rgb[2]);
                            }
                        } else if !preserve_vivid_pigment {
                            let toon_str = cfg_25d.toon_strength.clamp(0.0, 1.0);
                            if toon_str > 1e-4 {
                                let soft = cfg_25d.toon_softness.max(0.03);
                                let mat_scale = if is_eye_white {
                                    0.25
                                } else if is_skin {
                                    0.65
                                } else {
                                    0.85
                                };
                                let ramp = smoothstep_f32(-soft, soft, ndotl + 0.06) * ao;
                                let st = cfg_25d.shadow_tint;
                                // 皮肤与眼白受光面严格不抬亮 (1.0)，避免白皙肌肤/腮红冲白失真
                                let lift = if is_skin || is_eye_white {
                                    1.0
                                } else {
                                    1.0 + 0.04 * ndotl.max(0.0)
                                };
                                let blend = toon_str * mat_scale;
                                let shade_c = |val: f32, tint: f32| -> f32 {
                                    let sh = val * (1.0 + (tint - 1.0) * 0.80);
                                    let lt = (val * lift).clamp(0.0, 1.0);
                                    let res = sh + (lt - sh) * ramp;
                                    (val + (res - val) * blend).clamp(0.0, 1.0)
                                };
                                sr = shade_c(sr, st[0]);
                                sg = shade_c(sg, st[1]);
                                sb = shade_c(sb, st[2]);
                            }
                        }

                        // 动态 Hair-to-Face & Chin-to-Neck 5-tap 软投影（绝不弄脏眼部虹膜/瞳孔）
                        if receives_cast_shadow && cast_shadow_str > 1e-4 {
                            let hair_m = hair_cast_buf
                                .map(|b| sample_cast_shadow_5tap(b, px, py, w, h))
                                .unwrap_or(0.0);
                            let chin_m = if is_neck {
                                chin_cast_buf
                                    .map(|b| sample_cast_shadow_5tap(b, px, py, w, h))
                                    .unwrap_or(0.0)
                            } else {
                                0.0
                            };
                            let shadow_mask = hair_m.max(chin_m);
                            if shadow_mask > 1e-4 {
                                let w_cs = (shadow_mask * cast_shadow_str).clamp(0.0, 0.85);
                                let st = cfg_25d.shadow_tint;
                                let ct_r = st[0] * 0.55 + 0.76 * 0.45;
                                let ct_g = st[1] * 0.55 + 0.70 * 0.45;
                                let ct_b = st[2] * 0.55 + 0.86 * 0.45;
                                sr = (sr * (1.0 + (ct_r - 1.0) * w_cs)).clamp(0.0, 1.0);
                                sg = (sg * (1.0 + (ct_g - 1.0) * w_cs)).clamp(0.0, 1.0);
                                sb = (sb * (1.0 + (ct_b - 1.0) * w_cs)).clamp(0.0, 1.0);
                            }
                        }

                        if is_hair && cfg_25d.hair_angel_ring_strength > 1e-4 {
                            let wave = 0.045 * (u * 26.0 + 0.7).sin();
                            let ring_c = (0.30 - light_dir[1] * 0.14).clamp(0.10, 0.80);
                            let dv = (v - (ring_c + wave)) / 0.10;
                            let band = (-dv * dv).exp();
                            let w_ring = (band
                                * cfg_25d.hair_angel_ring_strength
                                * spec_w
                                * 0.45
                                * (ndotl + 0.45).clamp(0.0, 1.0))
                            .clamp(0.0, 0.75);
                            sr = (sr + (1.0 - sr) * w_ring).clamp(0.0, 1.0);
                            sg = (sg + (1.0 - sg) * w_ring).clamp(0.0, 1.0);
                            sb = (sb + (1.0 - sb) * w_ring).clamp(0.0, 1.0);
                        }
                        if is_iris && cfg_25d.iris_cornea_gloss > 1e-4 {
                            // 同色相克制下弧透明折射：严禁混入泛青白雾洗白玫瑰粉/金瞳饱和度！
                            let lower_arc = smoothstep_f32(0.28, 0.82, ucy)
                                * smoothstep_f32(0.95, 0.45, r2.sqrt());
                            let gw =
                                (lower_arc * cfg_25d.iris_cornea_gloss * 0.14).clamp(0.0, 0.18);
                            sr = (sr + sr * (1.0 - sr) * gw).clamp(0.0, 1.0);
                            sg = (sg + sg * (1.0 - sg) * gw).clamp(0.0, 1.0);
                            sb = (sb + sb * (1.0 - sb) * gw).clamp(0.0, 1.0);
                        }
                    }
                    let new_a = src[3] * mul[3];
                    src = [sr * new_a, sg * new_a, sb * new_a, new_a];
                }

                let mut factor = mesh_opacity * mask_cov;
                if let Some(eye_st) = eye_stencil_buf.as_deref_mut() {
                    if marks_eye_stencil && src[3] * factor > 0.25 {
                        eye_st[idx] = true;
                    } else if is_hair_front_bang && eye_st[idx] {
                        factor *= (hair_eye_alpha * 0.72).clamp(0.15, 0.62);
                    }
                }
                let sr = src[0] * factor;
                let sg = src[1] * factor;
                let sb = src[2] * factor;
                let sa = (src[3] * factor).clamp(0.0, 1.0);
                if sa <= 1e-5 {
                    continue;
                }

                if let Some(rp) = rim_protect_buf.as_deref_mut() {
                    if sa >= 0.35 && !matches!(mesh.blend_mode, BlendMode::Add | BlendMode::Multiply) {
                        rp[idx] = is_facial_detail_no_rim;
                    }
                }

                if let Some(db) = depth_buf.as_deref_mut() {
                    if sa >= 0.45 && !matches!(mesh.blend_mode, BlendMode::Add | BlendMode::Multiply) {
                        let local_h = aux_depth_h.unwrap_or_else(|| {
                            let ucx = (u - 0.5) * 2.0;
                            let ucy = (v - 0.5) * 2.0;
                            let dome = (1.0 - (ucx * ucx + ucy * ucy) * 0.55).clamp(0.0, 1.0);
                            dome * 0.04
                        });
                        db[idx] = (depth_base + local_h).clamp(0.05, 0.995);
                    }
                }

                color_buf[idx] = blend_premul(color_buf[idx], [sr, sg, sb, sa], mesh.blend_mode);
            }
        }
    }
}

/// 便捷单帧渲染接口（透明背景 Straight RGBA8）。
pub fn render_frame_rgba(
    doc: &SoulRigDocument,
    evaluated: &EvaluatedFrame,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    let raster = CpuRasterizer::from_document(doc)?;
    raster.render_rgba(doc, evaluated, width, height, None)
}

/// 便捷单帧透明 PNG 导出接口。
pub fn render_frame_png(
    doc: &SoulRigDocument,
    evaluated: &EvaluatedFrame,
    width: u32,
    height: u32,
    background: Option<[u8; 4]>,
) -> Result<Vec<u8>> {
    let raster = CpuRasterizer::from_document(doc)?;
    let rgba = raster.render_rgba(doc, evaluated, width, height, background)?;
    let mut out = Vec::new();
    let enc = PngEncoder::new(Cursor::new(&mut out));
    enc.write_image(&rgba, width, height, ColorType::Rgba8.into())
        .map_err(|e| RigError::Image(format!("encode rendered PNG failed: {e}")))?;
    Ok(out)
}

/// 按动作预设生成一帧参数快照（`phase ∈ [0.0, 1.0)`，首尾完美闭环循环）。
pub fn sample_motion_preset_params(
    doc: &SoulRigDocument,
    preset: MotionPreset,
    phase: f32,
    params: &mut HashMap<String, f32>,
) {
    let p = phase.rem_euclid(1.0);
    let theta = p * TAU;

    // 重置非物理控制参数到默认基准（保留物理输出参数由 PhysicsSolver 写入）
    let set = |params: &mut HashMap<String, f32>, id: &str, val: f32| {
        let clamped = doc.parameter_def(id).map(|d| d.clamp(val)).unwrap_or(val);
        params.insert(id.to_string(), clamped);
    };

    // 默认正弦呼吸
    let breath = 0.5 + 0.5 * (theta * 2.0 - std::f32::consts::FRAC_PI_2).sin();
    set(params, PARAM_BREATH, breath);

    match preset {
        MotionPreset::Showcase => {
            // 优雅左右+上下转头、歪头、视线追随、两次眨眼、温柔微笑说话
            set(params, PARAM_ANGLE_X, theta.sin() * 24.0);
            set(params, PARAM_ANGLE_Y, (theta * 2.0).sin() * 14.0);
            set(params, PARAM_ANGLE_Z, (theta + 0.4).sin() * 9.5);
            set(params, PARAM_BODY_ANGLE_X, theta.sin() * 5.0);
            set(params, PARAM_BODY_ANGLE_Z, theta.sin() * 3.5);
            set(params, PARAM_EYE_BALL_X, (theta + 0.25).sin() * 0.72);
            set(params, PARAM_EYE_BALL_Y, (theta * 2.0).sin() * 0.38);

            // 在 phase 0.24 与 0.72 处自然眨眼
            let blink1 = smooth_blink_pulse(p, 0.24, 0.055);
            let blink2 = smooth_blink_pulse(p, 0.72, 0.055);
            let eye_open = (1.0 - blink1.max(blink2)).clamp(0.0, 1.0);
            set(params, PARAM_EYE_L_OPEN, eye_open);
            set(params, PARAM_EYE_R_OPEN, eye_open);

            // 在后半段自然温柔张嘴说话 + 微笑弧
            let talk_gate = ((p - 0.35) / 0.10).clamp(0.0, 1.0)
                * ((0.88 - p) / 0.10).clamp(0.0, 1.0);
            let mouth_open = talk_gate * (0.25 + 0.65 * (theta * 6.0).sin().abs());
            set(params, PARAM_MOUTH_OPEN_Y, mouth_open);
            set(params, PARAM_MOUTH_FORM, 0.45 + 0.45 * (theta).cos());
            set(params, PARAM_BROW_L_Y, 0.25 * (theta * 2.0).sin());
            set(params, PARAM_BROW_R_Y, 0.25 * (theta * 2.0).sin());
        }
        MotionPreset::HeadTurn => {
            set(params, PARAM_ANGLE_X, theta.sin() * 28.0);
            set(params, PARAM_ANGLE_Y, (theta * 2.0).sin() * 22.0);
            set(params, PARAM_ANGLE_Z, theta.cos() * 12.0);
            set(params, PARAM_EYE_BALL_X, theta.sin() * 0.65);
            set(params, PARAM_EYE_BALL_Y, (theta * 2.0).sin() * 0.45);
            set(params, PARAM_EYE_L_OPEN, 1.0);
            set(params, PARAM_EYE_R_OPEN, 1.0);
            set(params, PARAM_MOUTH_OPEN_Y, 0.15);
            set(params, PARAM_MOUTH_FORM, 0.55);
        }
        MotionPreset::BlinkSmile => {
            set(params, PARAM_ANGLE_X, theta.sin() * 8.0);
            set(params, PARAM_ANGLE_Z, theta.sin() * 6.0);
            let blink = smooth_blink_pulse(p, 0.30, 0.07);
            let wink = smooth_blink_pulse(p, 0.72, 0.10);
            set(params, PARAM_EYE_L_OPEN, (1.0 - blink.max(wink)).clamp(0.0, 1.0));
            set(params, PARAM_EYE_R_OPEN, (1.0 - blink).clamp(0.0, 1.0));
            set(params, PARAM_MOUTH_FORM, 0.2 + 0.8 * (theta * 0.5).sin().abs());
            set(params, PARAM_MOUTH_OPEN_Y, 0.35 * (theta).sin().max(0.0));
        }
        MotionPreset::TalkLipSync => {
            set(params, PARAM_ANGLE_X, theta.sin() * 10.0);
            set(params, PARAM_ANGLE_Y, (theta * 3.0).sin() * 6.0);
            let blink = smooth_blink_pulse(p, 0.50, 0.06);
            set(params, PARAM_EYE_L_OPEN, 1.0 - blink);
            set(params, PARAM_EYE_R_OPEN, 1.0 - blink);
            let syllables = ((theta * 5.0).sin() * 0.5 + 0.5)
                * (0.4 + 0.6 * (theta * 3.0 + 0.7).cos().abs());
            set(params, PARAM_MOUTH_OPEN_Y, syllables.clamp(0.0, 1.0));
            set(params, PARAM_MOUTH_FORM, 0.35 + 0.35 * (theta * 2.0).sin());
        }
        MotionPreset::IdleBreath => {
            set(params, PARAM_ANGLE_X, theta.sin() * 4.5);
            set(params, PARAM_ANGLE_Y, (theta).cos() * 3.5);
            set(params, PARAM_ANGLE_Z, theta.sin() * 2.5);
            let blink = smooth_blink_pulse(p, 0.55, 0.06);
            set(params, PARAM_EYE_L_OPEN, 1.0 - blink);
            set(params, PARAM_EYE_R_OPEN, 1.0 - blink);
            set(params, PARAM_MOUTH_OPEN_Y, 0.0);
            set(params, PARAM_MOUTH_FORM, 0.45);
        }
    }
}

fn smooth_blink_pulse(phase: f32, center: f32, half_width: f32) -> f32 {
    let d = ((phase - center).abs() / half_width).clamp(0.0, 1.0);
    let t = 1.0 - d;
    t * t * (3.0 - 2.0 * t)
}

/// 渲染并导出真实多帧循环动画 GIF（内置物理求解 + CPU 软光栅 + Alpha Coverage 遮罩）。
pub fn export_preview_gif(
    doc: &SoulRigDocument,
    preset: MotionPreset,
    width: u32,
    height: u32,
    frames: usize,
    delay_ms: u16,
) -> Result<Vec<u8>> {
    if width == 0 || height == 0 || width > MAX_GIF_DIM || height > MAX_GIF_DIM {
        return Err(RigError::Render(format!(
            "GIF dimensions {width}x{height} out of valid range 1..={MAX_GIF_DIM}"
        )));
    }
    let frame_count = frames.clamp(2, 180);
    let delay = delay_ms.max(20);
    let dt = delay as f32 / 1000.0;

    let raster = CpuRasterizer::from_document(doc)?;
    let mut params = doc.default_param_map();
    let mut physics = PhysicsSolver::from_document(doc);
    if preset == MotionPreset::IdleBreath {
        physics.set_wind(0.18, 0.0);
    }

    // 初始化首帧动作并稳态化物理，再预热半个周期让循环衔接丝滑
    sample_motion_preset_params(doc, preset, 0.0, &mut params);
    physics.stabilize(doc, &mut params);
    let warmup = (frame_count / 3).max(4);
    for w_idx in 0..warmup {
        let ph = (w_idx as f32) / (frame_count as f32);
        sample_motion_preset_params(doc, preset, ph, &mut params);
        physics.step(doc, &mut params, dt);
    }

    let mut gif_bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| RigError::Image(format!("set GIF repeat failed: {e}")))?;

        // 柔和清雅浅色背景，彻底避免 GIF 1-bit 透明黑锯齿
        let bg = Some([244u8, 246, 252, 255]);

        for f_idx in 0..frame_count {
            let phase = f_idx as f32 / frame_count as f32;
            sample_motion_preset_params(doc, preset, phase, &mut params);
            physics.step(doc, &mut params, dt);
            let evaluated = RigRuntime::evaluate_with_params(
                doc,
                &params,
                physics.debug_chains(doc),
            );
            let rgba = raster.render_rgba(doc, &evaluated, width, height, bg)?;
            let img = RgbaImage::from_raw(width, height, rgba)
                .ok_or_else(|| RigError::Render("failed to construct RGBA frame image".into()))?;
            let frame = Frame::from_parts(
                img,
                0,
                0,
                Delay::from_numer_denom_ms(delay as u32, 1),
            );
            encoder
                .encode_frame(frame)
                .map_err(|e| RigError::Image(format!("encode GIF frame {f_idx} failed: {e}")))?;
        }
    }

    Ok(gif_bytes)
}

/// 渲染单条 `MotionClip` 为循环动画 GIF（联动 `MotionPlayer` + `BehaviorEngine` 呼吸/自然眨眼 + `PhysicsSolver` 二级物理）。
pub fn render_motion_gif(
    doc: &SoulRigDocument,
    clip: &MotionClip,
    width: u32,
    height: u32,
    fps: u16,
) -> Result<Vec<u8>> {
    if width == 0 || height == 0 || width > MAX_GIF_DIM || height > MAX_GIF_DIM {
        return Err(RigError::Render(format!(
            "GIF dimensions {width}x{height} out of valid range 1..={MAX_GIF_DIM}"
        )));
    }
    let fps_clamped = fps.clamp(5, 30);
    let delay_ms = (1000u32 / fps_clamped as u32).max(20);
    let dt = 1.0 / fps_clamped as f32;
    let dur = if clip.duration_sec.is_finite() {
        clip.duration_sec.clamp(0.4, 15.0)
    } else {
        2.5
    };
    let frame_count = ((dur * fps_clamped as f32).round() as usize).clamp(4, 240);

    let raster = CpuRasterizer::from_document(doc)?;
    let mut params = doc.default_param_map();
    let mut physics = PhysicsSolver::from_document(doc);
    let mut behavior_cfg = doc.behavior.clone();
    behavior_cfg.gaze_follow_enabled = false;
    let mut behavior = BehaviorEngine::new(behavior_cfg, 0x50A1_2026_0001);
    let mut player = MotionPlayer::new();

    if clip.looping {
        physics.set_wind(0.12, 0.0);
    }

    let fade_in = if clip.looping { 0.0 } else { 0.12 };
    player.play(clip.clone(), fade_in);
    player.update(doc, &mut params, 0.0);
    physics.stabilize(doc, &mut params);

    // 循环动作预热物理摆锤，使首尾衔接顺畅自然
    if clip.looping {
        let warmup_frames = (fps_clamped as usize / 2).clamp(4, 16);
        for _ in 0..warmup_frames {
            step_motion_frame(doc, &mut player, &mut behavior, &mut physics, &mut params, dt);
        }
    }

    let mut gif_bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| RigError::Image(format!("set GIF repeat failed: {e}")))?;
        let bg = Some([244u8, 246, 252, 255]);

        for f_idx in 0..frame_count {
            if f_idx > 0 {
                step_motion_frame(doc, &mut player, &mut behavior, &mut physics, &mut params, dt);
            }
            let evaluated =
                RigRuntime::evaluate_with_params(doc, &params, physics.debug_chains(doc));
            let rgba = raster.render_rgba(doc, &evaluated, width, height, bg)?;
            let img = RgbaImage::from_raw(width, height, rgba)
                .ok_or_else(|| RigError::Render("failed to construct RGBA frame image".into()))?;
            let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
            encoder
                .encode_frame(frame)
                .map_err(|e| RigError::Image(format!("encode motion GIF frame {f_idx} failed: {e}")))?;
        }
    }

    Ok(gif_bytes)
}

/// 将多条 `MotionClip` 通过平滑 Cross-Fade 串联渲染为一段连续 3D 动作展示串烧 GIF。
pub fn render_motion_reel_gif(
    doc: &SoulRigDocument,
    clips: &[MotionClip],
    width: u32,
    height: u32,
    fps: u16,
) -> Result<Vec<u8>> {
    if clips.is_empty() {
        return Err(RigError::Render(
            "render_motion_reel_gif requires at least one MotionClip".into(),
        ));
    }
    if width == 0 || height == 0 || width > MAX_GIF_DIM || height > MAX_GIF_DIM {
        return Err(RigError::Render(format!(
            "GIF dimensions {width}x{height} out of valid range 1..={MAX_GIF_DIM}"
        )));
    }
    let fps_clamped = fps.clamp(5, 30);
    let delay_ms = (1000u32 / fps_clamped as u32).max(20);
    let dt = 1.0 / fps_clamped as f32;

    let raster = CpuRasterizer::from_document(doc)?;
    let mut params = doc.default_param_map();
    let mut physics = PhysicsSolver::from_document(doc);
    let mut behavior_cfg = doc.behavior.clone();
    behavior_cfg.gaze_follow_enabled = false;
    let mut behavior = BehaviorEngine::new(behavior_cfg, 0x50A1_2026_0002);
    let mut player = MotionPlayer::new();

    physics.stabilize(doc, &mut params);

    let max_total_frames = 480usize;
    let mut encoded_frames = 0usize;
    let mut gif_bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| RigError::Image(format!("set GIF repeat failed: {e}")))?;
        let bg = Some([244u8, 246, 252, 255]);

        for (ci, clip) in clips.iter().enumerate() {
            if encoded_frames >= max_total_frames {
                break;
            }
            let fade_in = if ci == 0 { 0.10 } else { 0.22 };
            player.play(clip.clone(), fade_in);
            let dur = if clip.duration_sec.is_finite() {
                clip.duration_sec.clamp(0.4, 12.0)
            } else {
                2.5
            };
            let clip_frames = ((dur * fps_clamped as f32).round() as usize)
                .clamp(4, 180)
                .min(max_total_frames - encoded_frames);

            for _ in 0..clip_frames {
                step_motion_frame(doc, &mut player, &mut behavior, &mut physics, &mut params, dt);
                let evaluated =
                    RigRuntime::evaluate_with_params(doc, &params, physics.debug_chains(doc));
                let rgba = raster.render_rgba(doc, &evaluated, width, height, bg)?;
                let img = RgbaImage::from_raw(width, height, rgba)
                    .ok_or_else(|| RigError::Render("failed to construct RGBA frame image".into()))?;
                let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
                encoder.encode_frame(frame).map_err(|e| {
                    RigError::Image(format!("encode motion reel GIF frame {encoded_frames} failed: {e}"))
                })?;
                encoded_frames += 1;
            }
        }
    }

    Ok(gif_bytes)
}

fn step_motion_frame(
    doc: &SoulRigDocument,
    player: &mut MotionPlayer,
    behavior: &mut BehaviorEngine,
    physics: &mut PhysicsSolver,
    params: &mut HashMap<String, f32>,
    dt: f32,
) {
    let drives_eye_l = player.drives_param(PARAM_EYE_L_OPEN);
    let drives_eye_r = player.drives_param(PARAM_EYE_R_OPEN);
    if !drives_eye_l {
        params.insert(PARAM_EYE_L_OPEN.into(), 1.0);
    }
    if !drives_eye_r {
        params.insert(PARAM_EYE_R_OPEN.into(), 1.0);
    }

    player.update(doc, params, dt);

    let saved_eye_l = if drives_eye_l {
        params.get(PARAM_EYE_L_OPEN).copied()
    } else {
        None
    };
    let saved_eye_r = if drives_eye_r {
        params.get(PARAM_EYE_R_OPEN).copied()
    } else {
        None
    };

    behavior.update(doc, params, dt);

    // 保留动作时间轴明确指定的眼开度（不覆盖 Wink / 闭眼笑 / 困倦微眯）
    if let Some(v) = saved_eye_l {
        params.insert(PARAM_EYE_L_OPEN.into(), v);
    }
    if let Some(v) = saved_eye_r {
        params.insert(PARAM_EYE_R_OPEN.into(), v);
    }

    physics.step(doc, params, dt);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn make_solid_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut raw = vec![0u8; (w * h * 4) as usize];
        for px in raw.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        let mut out = Vec::new();
        let enc = PngEncoder::new(Cursor::new(&mut out));
        enc.write_image(&raw, w, h, ColorType::Rgba8.into())
            .expect("encode test png");
        out
    }

    fn make_quad_mesh(
        id: &str,
        tex_id: &str,
        rect: [f32; 4],
        draw_order: i32,
        group_id: Option<&str>,
        semantic: SemanticPart,
    ) -> ArtMesh {
        let [x0, y0, x1, y1] = rect;
        ArtMesh {
            id: id.into(),
            name: id.into(),
            texture_id: tex_id.into(),
            parent_deformer_id: None,
            render_group_id: group_id.map(str::to_owned),
            semantic,
            positions: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            indices: vec![0, 1, 2, 0, 2, 3],
            key_grid: KeyGrid::empty(),
            blend_bindings: vec![],
            draw_order,
            draw_order_grid: None,
            opacity: 1.0,
            opacity_grid: None,
            multiply_color: [1.0, 1.0, 1.0, 1.0],
            screen_color: [0.0, 0.0, 0.0, 0.0],
            blend_mode: BlendMode::Normal,
            mask_meshes: vec![],
            invert_mask: false,
            visible: true,
            skin_binding: None,
            vertex_z: vec![],
            depth_weight: 0.0,
            view_depth_bias: 0.0,
            draw_order_hysteresis: 0.0,
            normal_texture_id: None,
            aux_texture_id: None,
        }
    }

    #[test]
    fn test_isolated_render_group_composites_without_overlap_ghosting() {
        let png_r = make_solid_png(16, 16, [220, 60, 60, 255]);
        let png_b = make_solid_png(16, 16, [60, 100, 220, 255]);

        let make_doc = |mode: RenderGroupMode| SoulRigDocument {
            schema_version: SOULRIG_SCHEMA_VERSION.into(),
            id: "iso_test".into(),
            name: "iso_test".into(),
            created_at: String::new(),
            updated_at: String::new(),
            canvas: CanvasMeta::new(64, 64),
            textures: vec![
                TextureAsset {
                    id: "t_r".into(),
                    name: "r".into(),
                    width: 16,
                    height: 16,
                    png_bytes: png_r.clone(),
                },
                TextureAsset {
                    id: "t_b".into(),
                    name: "b".into(),
                    width: 16,
                    height: 16,
                    png_bytes: png_b.clone(),
                },
            ],
            parameters: vec![],
            deformers: vec![],
            meshes: vec![
                make_quad_mesh("m1", "t_r", [8.0, 8.0, 48.0, 48.0], 10, Some("rg_iso"), SemanticPart::HairFront),
                make_quad_mesh("m2", "t_b", [16.0, 16.0, 56.0, 56.0], 11, Some("rg_iso"), SemanticPart::HairFront),
            ],
            render_groups: vec![RenderGroup {
                id: "rg_iso".into(),
                name: "Isolated Half Opacity".into(),
                mode,
                opacity: 0.5,
                blend_mode: BlendMode::Normal,
                multiply_color: [1.0, 1.0, 1.0, 1.0],
                screen_color: [0.0, 0.0, 0.0, 0.0],
                draw_order: 10,
                mask_meshes: vec![],
                invert_mask: false,
            }],
            physics_groups: vec![],
            expressions: vec![],
            behavior: BehaviorConfig::default(),
            layers: vec![],
            ik_chains: vec![],
            proxy_head_shell: None,
            colliders: vec![],
            glue_bindings: vec![],
            metadata: BTreeMap::new(),
        };

        // 1. Isolated 模式：重叠内部非对角线像素 (30, 34) Alpha 严格保持 ~0.5 (128)，绝不重影变成 0.75 (191)
        let doc_iso = make_doc(RenderGroupMode::Isolated);
        let eval_iso = RigRuntime::evaluate_with_params(&doc_iso, &HashMap::new(), vec![]);
        let raster_iso = CpuRasterizer::from_document(&doc_iso).unwrap();
        let rgba_iso = raster_iso.render_rgba(&doc_iso, &eval_iso, 64, 64, None).unwrap();
        let center_idx = (34 * 64 + 30) * 4;
        let iso_alpha = rgba_iso[center_idx + 3];
        assert!(
            (iso_alpha as i32 - 128).abs() <= 2,
            "Isolated group overlap alpha must be ~128 (0.5), got {iso_alpha}"
        );
        // 顶层蓝块在组内完全遮住底红块，因此合成色纯蓝而非红蓝混色
        assert!(rgba_iso[center_idx + 2] > 200 && rgba_iso[center_idx] < 80);

        // 2. PassThrough 对照：重叠内部像素 Alpha 叠加为 0.5 + 0.5*0.5 = 0.75 (~191)
        let doc_pt = make_doc(RenderGroupMode::PassThrough);
        let eval_pt = RigRuntime::evaluate_with_params(&doc_pt, &HashMap::new(), vec![]);
        let raster_pt = CpuRasterizer::from_document(&doc_pt).unwrap();
        let rgba_pt = raster_pt.render_rgba(&doc_pt, &eval_pt, 64, 64, None).unwrap();
        let pt_alpha = rgba_pt[center_idx + 3];
        assert!(
            (pt_alpha as i32 - 191).abs() <= 3,
            "PassThrough group overlap alpha should be ~191 (0.75), got {pt_alpha}"
        );
    }

    #[test]
    fn test_cpu_25d_preview_applies_toon_shading_and_depth_rim() {
        let png = make_solid_png(32, 32, [170, 150, 145, 255]);
        let doc = SoulRigDocument {
            schema_version: SOULRIG_SCHEMA_VERSION.into(),
            id: "cpu_25d".into(),
            name: "cpu_25d".into(),
            created_at: String::new(),
            updated_at: String::new(),
            canvas: CanvasMeta::new(64, 64),
            textures: vec![TextureAsset {
                id: "t1".into(),
                name: "face".into(),
                width: 32,
                height: 32,
                png_bytes: png,
            }],
            parameters: vec![],
            deformers: vec![],
            meshes: vec![make_quad_mesh(
                "face",
                "t1",
                [12.0, 12.0, 52.0, 52.0],
                10,
                None,
                SemanticPart::Face,
            )],
            render_groups: vec![],
            physics_groups: vec![],
            expressions: vec![],
            behavior: BehaviorConfig::default(),
            layers: vec![],
            ik_chains: vec![],
            proxy_head_shell: None,
            colliders: vec![],
            glue_bindings: vec![],
            metadata: BTreeMap::new(),
        };
        let eval = RigRuntime::evaluate_with_params(&doc, &HashMap::new(), vec![]);
        let raster = CpuRasterizer::from_document(&doc).unwrap();
        let cfg = Cpu25DPreviewConfig {
            enabled: true,
            light_azimuth_deg: -65.0,
            light_elevation_deg: 20.0,
            toon_strength: 0.75,
            rim_strength: 0.9,
            rim_radius_px: 2.0,
            ..Default::default()
        };
        let rgba = raster
            .render_rgba_with_25d(&doc, &eval, 64, 64, None, AmbientLightConfig::default(), cfg)
            .unwrap();
        // 光从左侧 (-65°) 照来：左受光区 (18, 32) 应明显亮于右背光区 (46, 32)
        let left_px = &rgba[(32 * 64 + 18) * 4..(32 * 64 + 18) * 4 + 4];
        let right_px = &rgba[(32 * 64 + 46) * 4..(32 * 64 + 46) * 4 + 4];
        let luma = |px: &[u8]| px[0] as f32 * 0.3 + px[1] as f32 * 0.59 + px[2] as f32 * 0.11;
        assert!(
            luma(left_px) > luma(right_px) + 8.0,
            "lit left side ({:?}) must be noticeably brighter than shadowed right side ({:?})",
            left_px,
            right_px
        );
        // 紧贴左边缘像素 (13, 32) 命中深度台阶产生 SS Rim Light，亮于偏内像素 (22, 32)
        let rim_px = &rgba[(32 * 64 + 13) * 4..(32 * 64 + 13) * 4 + 4];
        let mid_px = &rgba[(32 * 64 + 22) * 4..(32 * 64 + 22) * 4 + 4];
        assert!(
            luma(rim_px) > luma(mid_px) + 5.0,
            "left depth silhouette ({:?}) should receive SS rim light over interior ({:?})",
            rim_px,
            mid_px
        );
    }

    #[test]
    fn test_cpu_25d_face_sdf_cast_shadow_and_non_premul_normal_parity() {
        // 构造含 Face + HairFront + EyeIris + 带透明边框法线贴图的完整场景
        let face_png = make_solid_png(32, 32, [242, 212, 198, 255]);
        let hair_png = make_solid_png(32, 32, [64, 58, 92, 255]);
        let eye_png = make_solid_png(16, 16, [80, 190, 235, 255]);

        // 带透明边框的法线图：中间 6..10 为有效法线，近邻 4px 自动扩张继承法线，远端角落 (>4px) 保持中性 (128,128,255,255)
        let mut n_raw = vec![0u8; 16 * 16 * 4];
        for y in 6..10 {
            for x in 6..10 {
                let i = (y * 16 + x) * 4;
                n_raw[i..i + 4].copy_from_slice(&[148, 128, 252, 255]);
            }
        }
        let mut n_png = Vec::new();
        PngEncoder::new(Cursor::new(&mut n_png))
            .write_image(&n_raw, 16, 16, ColorType::Rgba8.into())
            .unwrap();

        let mut face_mesh = make_quad_mesh(
            "face",
            "t_face",
            [8.0, 8.0, 56.0, 56.0],
            10,
            None,
            SemanticPart::Face,
        );
        face_mesh.normal_texture_id = Some("t_face_normal".into());

        let eye_mesh = make_quad_mesh(
            "eye_l",
            "t_eye",
            [18.0, 24.0, 30.0, 36.0],
            20,
            None,
            SemanticPart::EyeIrisLeft,
        );
        let hair_mesh = make_quad_mesh(
            "bang",
            "t_hair",
            [10.0, 4.0, 54.0, 22.0],
            30,
            None,
            SemanticPart::HairFront,
        );

        let doc = SoulRigDocument {
            schema_version: SOULRIG_SCHEMA_VERSION.into(),
            id: "v6_parity".into(),
            name: "v6_parity".into(),
            created_at: String::new(),
            updated_at: String::new(),
            canvas: CanvasMeta::new(64, 64),
            textures: vec![
                TextureAsset {
                    id: "t_face".into(),
                    name: "face".into(),
                    width: 32,
                    height: 32,
                    png_bytes: face_png,
                },
                TextureAsset {
                    id: "t_hair".into(),
                    name: "hair".into(),
                    width: 32,
                    height: 32,
                    png_bytes: hair_png,
                },
                TextureAsset {
                    id: "t_eye".into(),
                    name: "eye".into(),
                    width: 16,
                    height: 16,
                    png_bytes: eye_png,
                },
                TextureAsset {
                    id: "t_face_normal".into(),
                    name: "face_normal".into(),
                    width: 16,
                    height: 16,
                    png_bytes: n_png,
                },
            ],
            parameters: vec![],
            deformers: vec![],
            meshes: vec![face_mesh, eye_mesh, hair_mesh],
            render_groups: vec![],
            physics_groups: vec![],
            expressions: vec![],
            behavior: BehaviorConfig::default(),
            layers: vec![],
            ik_chains: vec![],
            proxy_head_shell: None,
            colliders: vec![],
            glue_bindings: vec![],
            metadata: BTreeMap::new(),
        };

        let raster = CpuRasterizer::from_document(&doc).unwrap();
        // 1. 验证法线纹理走非预乘线性通道且远端角落保持中性 [0.5, 0.5, 1.0, 1.0]，绝非黑边
        let lin_norm = raster
            .linear_texture("t_face_normal")
            .expect("normal texture must load into linear_textures");
        let corner = lin_norm.sample_bilinear(0.0, 0.0);
        assert!(
            (corner[0] - 0.5).abs() < 0.02 && corner[2] > 0.98 && corner[3] > 0.99,
            "normal corner must stay neutral (128,128,255,255), got {corner:?}"
        );

        let eval = RigRuntime::evaluate_with_params(&doc, &HashMap::new(), vec![]);
        let cfg_with_cs = Cpu25DPreviewConfig {
            enabled: true,
            light_azimuth_deg: -32.0,
            light_elevation_deg: 34.0,
            face_sdf_strength: 0.65,
            face_sdf_softness: 0.08,
            cast_shadow_strength: 0.65,
            cast_shadow_offset_px: [3.0, 8.0],
            hair_eye_stencil_alpha: 0.78,
            ..Default::default()
        };
        let cfg_no_cs = Cpu25DPreviewConfig {
            cast_shadow_strength: 0.0,
            ..cfg_with_cs
        };
        let rgba_with_cs = raster
            .render_rgba_with_25d(&doc, &eval, 64, 64, None, AmbientLightConfig::default(), cfg_with_cs)
            .unwrap();
        let rgba_no_cs = raster
            .render_rgba_with_25d(&doc, &eval, 64, 64, None, AmbientLightConfig::default(), cfg_no_cs)
            .unwrap();

        // 2. 刘海下方额头/脸颊处 (x=36, y=25) 应明显收到 Hair-to-Face Cast Shadow 变暗
        let luma = |px: &[u8]| px[0] as f32 * 0.3 + px[1] as f32 * 0.59 + px[2] as f32 * 0.11;
        let idx_under_bang = (25 * 64 + 36) * 4;
        let px_cs = &rgba_with_cs[idx_under_bang..idx_under_bang + 4];
        let px_no = &rgba_no_cs[idx_under_bang..idx_under_bang + 4];
        assert!(
            luma(px_cs) < luma(px_no) - 6.0,
            "face beneath bangs must receive dynamic cast shadow: with={px_cs:?}, without={px_no:?}"
        );

        // 3. 眼睛虹膜像素 (x=24, y=30) 绝不被发丝投影弄脏
        let idx_eye = (30 * 64 + 24) * 4;
        assert_eq!(
            &rgba_with_cs[idx_eye..idx_eye + 4],
            &rgba_no_cs[idx_eye..idx_eye + 4],
            "eye iris must never be muddied by hair cast shadow"
        );

        // 4. Face SDF 左右打光对称且无黑边伪影：正左侧光 (-70°) 下左颊亮于右颊
        let cfg_side = Cpu25DPreviewConfig {
            light_azimuth_deg: -70.0,
            cast_shadow_strength: 0.0,
            ..cfg_with_cs
        };
        let rgba_side = raster
            .render_rgba_with_25d(&doc, &eval, 64, 64, None, AmbientLightConfig::default(), cfg_side)
            .unwrap();
        let left_cheek = &rgba_side[(42 * 64 + 16) * 4..(42 * 64 + 16) * 4 + 4];
        let right_cheek = &rgba_side[(42 * 64 + 48) * 4..(42 * 64 + 48) * 4 + 4];
        assert!(
            luma(left_cheek) > luma(right_cheek) + 8.0,
            "Face SDF must smoothly shade left cheek ({left_cheek:?}) brighter than right cheek ({right_cheek:?})"
        );
        // 脸部边缘无发黑炸裂
        assert!(right_cheek[0] > 120 && right_cheek[3] == 255);
    }
}
