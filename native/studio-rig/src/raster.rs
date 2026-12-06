//! SoulRig 纯 Rust CPU 软光栅渲染器与多帧循环动画 GIF 导出器。
//!
//! 特性：
//! - Premultiplied Alpha 纹理双线性采样，彻底杜绝半透明边缘黑边/白边；
//! - 单通道 `f32` Alpha Coverage 柔边遮罩缓冲（同组自动复用 + `invert_mask` 支持）；
//! - 完整支持 `Normal` / `Add` / `Multiply` / `Screen` 混合模式、`multiply_color` / `screen_color` 调色
//!   与 `AmbientLightConfig` 实时环境光融合/底部羽化；
//! - 导出透明 PNG 单帧、RGBA 原始帧、以及由物理摆锤驱动的循环演示动画 GIF (`export_preview_gif`)。

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::io::Cursor;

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
        let raw = img.as_raw();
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

/// CPU 软光栅上下文（跨多帧复用已解码 Premultiplied 纹理与遮罩缓冲）。
#[derive(Debug, Default)]
pub struct CpuRasterizer {
    textures: HashMap<String, PremulTexture>,
}

impl CpuRasterizer {
    pub fn from_document(doc: &SoulRigDocument) -> Result<Self> {
        let mut textures = HashMap::with_capacity(doc.textures.len());
        for t in &doc.textures {
            if !t.png_bytes.is_empty() {
                let pm = PremulTexture::from_png_bytes(&t.png_bytes)?;
                textures.insert(t.id.clone(), pm);
            }
        }
        Ok(Self { textures })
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
        // 若启用了环境光/底部羽化，先在透明前景缓冲上完整合成角色，再做后处理并与背景合成，避免污染背景
        let init_px = if use_ambient { [0.0; 4] } else { bg_px };
        let mut color_buf = vec![init_px; pixel_count];
        let mut mask_buf = vec![0.0f32; pixel_count];
        let mut cached_mask_key: Option<Vec<String>> = None;

        // 等比缩放居中映射：画布坐标 -> 输出像素坐标
        let cw = doc.canvas.width.max(1) as f32;
        let ch = doc.canvas.height.max(1) as f32;
        let scale = (w as f32 / cw).min(h as f32 / ch);
        let off_x = (w as f32 - cw * scale) * 0.5;
        let off_y = (h as f32 - ch * scale) * 0.5;

        for mesh in &evaluated.meshes {
            if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                continue;
            }
            let Some(tex) = self.textures.get(&mesh.texture_id) else {
                continue;
            };

            let use_mask = !mesh.mask_meshes.is_empty();
            if use_mask {
                let mut key = mesh.mask_meshes.clone();
                key.sort();
                if cached_mask_key.as_ref() != Some(&key) {
                    mask_buf.fill(0.0);
                    for mask_id in &mesh.mask_meshes {
                        if let Some(&mi) = evaluated.mesh_index_by_id.get(mask_id) {
                            let mask_mesh = &evaluated.meshes[mi];
                            if mask_mesh.visible && mask_mesh.opacity > 1e-4 {
                                if let Some(mtex) = self.textures.get(&mask_mesh.texture_id) {
                                    rasterize_mesh_mask(
                                        mask_mesh,
                                        mtex,
                                        scale,
                                        off_x,
                                        off_y,
                                        w,
                                        h,
                                        &mut mask_buf,
                                    );
                                }
                            }
                        }
                    }
                    cached_mask_key = Some(key);
                }
            }

            rasterize_mesh_color(
                mesh,
                tex,
                scale,
                off_x,
                off_y,
                w,
                h,
                if use_mask { Some(&mask_buf) } else { None },
                mesh.invert_mask,
                &mut color_buf,
            );
        }

        if use_ambient {
            let fade_span = ambient.bottom_fade_end - ambient.bottom_fade_start;
            let rim_str = ambient.rim_color[3].clamp(0.0, 1.0);
            for py in 0..h {
                let canvas_y_norm = ((py as f32 + 0.5 - off_y) / (ch * scale)).clamp(0.0, 1.0);
                let fade = if fade_span > 1e-4 {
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
                    if fg[3] > 1e-5 {
                        let inv_a = 1.0 / fg[3];
                        let mut r = (fg[0] * inv_a) * ambient.multiply[0];
                        let mut g = (fg[1] * inv_a) * ambient.multiply[1];
                        let mut b = (fg[2] * inv_a) * ambient.multiply[2];
                        r = (r + ambient.screen[0] - r * ambient.screen[0]).clamp(0.0, 1.0);
                        g = (g + ambient.screen[1] - g * ambient.screen[1]).clamp(0.0, 1.0);
                        b = (b + ambient.screen[2] - b * ambient.screen[2]).clamp(0.0, 1.0);
                        if rim_str > 1e-4 {
                            // 轮廓柔和缘光：按半透明边缘与顶部偏置叠加
                            let edge_w = (1.0 - fg[3]).clamp(0.0, 1.0).max((1.0 - canvas_y_norm) * 0.25);
                            let rw = rim_str * edge_w;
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

#[allow(clippy::too_many_arguments)]
fn rasterize_mesh_color(
    mesh: &EvaluatedMesh,
    tex: &PremulTexture,
    scale: f32,
    off_x: f32,
    off_y: f32,
    w: usize,
    h: usize,
    mask_buf: Option<&[f32]>,
    invert_mask: bool,
    color_buf: &mut [[f32; 4]],
) {
    let mul = mesh.multiply_color;
    let scr = mesh.screen_color;
    let has_tint = (mul[0] - 1.0).abs() > 1e-4
        || (mul[1] - 1.0).abs() > 1e-4
        || (mul[2] - 1.0).abs() > 1e-4
        || (mul[3] - 1.0).abs() > 1e-4
        || scr[0].abs() > 1e-4
        || scr[1].abs() > 1e-4
        || scr[2].abs() > 1e-4;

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

                if has_tint {
                    let inv_a = 1.0 / src[3];
                    let mut sr = (src[0] * inv_a) * mul[0];
                    let mut sg = (src[1] * inv_a) * mul[1];
                    let mut sb = (src[2] * inv_a) * mul[2];
                    sr = sr + scr[0] - sr * scr[0];
                    sg = sg + scr[1] - sg * scr[1];
                    sb = sb + scr[2] - sb * scr[2];
                    let new_a = src[3] * mul[3];
                    src = [sr * new_a, sg * new_a, sb * new_a, new_a];
                }

                let factor = mesh.opacity * mask_cov;
                let sr = src[0] * factor;
                let sg = src[1] * factor;
                let sb = src[2] * factor;
                let sa = (src[3] * factor).clamp(0.0, 1.0);
                if sa <= 1e-5 {
                    continue;
                }

                let dst = color_buf[idx];
                let inv_sa = 1.0 - sa;
                color_buf[idx] = match mesh.blend_mode {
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
                        // 透明底安全版 Premultiplied Multiply（与 OpenGL DST_COLOR / ONE_MINUS_SRC_ALPHA / ZERO / ONE 精确等价）
                        // dst = [da*D, da], src = [sa*S, sa] -> da * D * (sa*S + 1 - sa)，透明底保持透明不产生黑污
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
                };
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
