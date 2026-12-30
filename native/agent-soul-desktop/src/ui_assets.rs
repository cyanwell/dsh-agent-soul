//! AgentSoulNative v2.3 图形资产引擎：真圆角图片 UV Mesh + 有界 LRU 显存纹理池 + 公私三级皮肤装配 + 16 枚 Sprite Atlas 立体徽章。
//!
//! 职责：
//! - `build_rounded_image_mesh` / `paint_rounded_image`：使用纯 CPU ~32 顶点凸扇形 UV `epaint::Mesh`
//!   绘制抗锯齿真圆角图片，100% 解决 egui 默认 `painter.image()` 直角刺穿圆角边框的问题；
//! - `TextureLruCache`：默认 160 MiB 显存预算，可常驻 8–10 张 2K 壁纸无切换卡顿，按帧号淘汰最久未使用的 GPU 纹理句柄并同步清理元数据；
//! - `V22AssetLocator`：支持新目录规范 `assets/v22/themes/<slug>/{backdrop-2k.webp,stage-mascot.png}`
//!   及本机私享目录 `<soulRoot>/51-形象/皮肤资产/agentsoul-v23-yanqing/`（无缝兼容 `v22-yanqing` 与公开大肥鱼回退，
//!   源码零硬编码任何个人用户名或私密路径）；
//! - `SpriteAtlasMetadata::uv_for_strict` + `paint_context_atlas_badge`：盘活全部 16 枚高定立体材质徽章，
//!   支持 `whale_core <-> crystal_butterfly`、`cinnabar_seal_hun <-> cinnabar_seal_mo`、`crescent_wave_moon <-> lotus_moon` 双向同义解析。

use crate::config::{discover_app_root, load_embedded_app_icon_color_image, resolve_code_dir};
use crate::theme::{normalize_p3r_cast_id, ThemeId};
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, Color32, ColorImage, Context, CornerRadius, Id, Painter, Pos2, Rect, Shape, Stroke,
    TextureHandle, TextureId, TextureOptions,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

/// 默认显存预算上限：160 MiB（常驻 8–10 张 2K 壁纸热切无卡顿，大幅压降 VRAM 峰值）
pub const DEFAULT_TEXTURE_LRU_BUDGET_BYTES: usize = 160 * 1024 * 1024;
/// P3R 全图壁纸后台解码最长边上限：2560px（2560×1440 下 1:1 像素锐利，单张壁纸 VRAM 省 36%）
pub const P3R_FULL_WALLPAPER_MAX_EDGE_PX: u32 = 2560;
/// 失败键缓存上限：超出时淘汰最旧记录，防止长期运行产生小内存慢泄漏
pub const MAX_TEXTURE_FAILED_KEYS: usize = 128;
/// 每帧最多从后台解码通道上传至 GPU 的纹理数，杜绝单帧 GPU 上传卡顿
pub const ASYNC_TEX_MAX_UPLOADS_PER_FRAME: usize = 2;
/// 每个圆角的扇形分段数（4 角 × (7 + 1) = 32 圆周顶点 + 1 中心点 = 33 顶点）
pub const ROUNDED_IMAGE_CORNER_SEGMENTS: usize = 7;

/// 全部 16 枚标准徽章槽位 ID（4x4 Sprite Atlas，公私双轨 100% 覆盖零闲置）。
#[allow(dead_code)]
pub const ALL_CANONICAL_BADGE_IDS: [&str; 16] = [
    "whale_core",
    "astral_study",
    "ru_celadon",
    "kinetic_monolith",
    "deep_whale_song",
    "cinnabar_seal_hun",
    "echo_constellation",
    "obsidian_inkstone",
    "agent_fleet",
    "inspiration_spark",
    "security_shield",
    "compass_astrolabe",
    "jade_pendant",
    "lantern_warmth",
    "ink_brush_quill",
    "crescent_wave_moon",
];

/// 构建严格圆角裁剪的纹理 `epaint::Mesh`（纯 CPU ~32 圆周顶点凸三角扇 + 精确 UV 线性映射）。
pub fn build_rounded_image_mesh(
    rect: Rect,
    tex_id: TextureId,
    uv: Rect,
    rounding: f32,
    tint: Color32,
) -> Mesh {
    let mut mesh = Mesh::with_texture(tex_id);
    let w = rect.width();
    let h = rect.height();
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return mesh;
    }

    let r = rounding.max(0.0).min(w * 0.5).min(h * 0.5);

    let map_uv = |p: Pos2| -> Pos2 {
        let tx = ((p.x - rect.left()) / w).clamp(0.0, 1.0);
        let ty = ((p.y - rect.top()) / h).clamp(0.0, 1.0);
        pos2(uv.left() + tx * uv.width(), uv.top() + ty * uv.height())
    };

    if r <= 0.5 {
        let pts = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
        for pt in pts {
            mesh.vertices.push(Vertex {
                pos: pt,
                uv: map_uv(pt),
                color: tint,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        return mesh;
    }

    let segs = ROUNDED_IMAGE_CORNER_SEGMENTS;
    let mut perimeter = Vec::with_capacity(4 * (segs + 1));
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2, 0.0_f32),
        (
            pos2(rect.right() - r, rect.bottom() - r),
            0.0_f32,
            FRAC_PI_2,
        ),
        (pos2(rect.left() + r, rect.bottom() - r), FRAC_PI_2, PI),
        (pos2(rect.left() + r, rect.top() + r), PI, PI + FRAC_PI_2),
    ];

    for (cc, a0, a1) in corners {
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = a0 + (a1 - a0) * t;
            perimeter.push(pos2(cc.x + a.cos() * r, cc.y + a.sin() * r));
        }
    }

    let center = rect.center();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: map_uv(center),
        color: tint,
    });
    for pt in &perimeter {
        mesh.vertices.push(Vertex {
            pos: *pt,
            uv: map_uv(*pt),
            color: tint,
        });
    }

    let n = perimeter.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }

    mesh
}

/// 在 `egui::Painter` 上绘制真圆角纹理图（零四角刺穿边框）。
pub fn paint_rounded_image(
    painter: &Painter,
    rect: Rect,
    tex_id: TextureId,
    uv: Rect,
    rounding: f32,
    tint: Color32,
) {
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let mesh = build_rounded_image_mesh(rect, tex_id, uv, rounding, tint);
    if !mesh.indices.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// 在指定矩形上平铺低透明无缝微纹理 Overlay（宣纸纤维 / 星尘噪点 / 碳黑磨砂颗粒）。
#[allow(dead_code)]
pub fn paint_micro_texture_overlay(
    painter: &Painter,
    rect: Rect,
    tex_id: TextureId,
    tile_px: f32,
    alpha: u8,
) {
    if alpha == 0 || rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let tile = tile_px.max(16.0);
    let uv = Rect::from_min_max(
        pos2(0.0, 0.0),
        pos2(rect.width() / tile, rect.height() / tile),
    );
    painter.image(
        tex_id,
        rect,
        uv,
        Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
    );
}

/// 以 cover 模式计算等比裁切 UV（类似 CSS `object-fit: cover`），并支持横向焦点锚点 `focus_x` (`0.0..=1.0`)。
pub fn compute_cover_uv(rect: Rect, img_size: [usize; 2], focus_x: f32, focus_y: f32) -> Rect {
    let iw = img_size[0].max(1) as f32;
    let ih = img_size[1].max(1) as f32;
    let rw = rect.width().max(1.0);
    let rh = rect.height().max(1.0);
    let img_ar = iw / ih;
    let rect_ar = rw / rh;
    if (img_ar - rect_ar).abs() < 0.005 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    if img_ar > rect_ar {
        let vis_w = (rect_ar / img_ar).clamp(0.05, 1.0);
        let u0 = ((1.0 - vis_w) * focus_x.clamp(0.0, 1.0)).clamp(0.0, 1.0 - vis_w);
        Rect::from_min_max(pos2(u0, 0.0), pos2(u0 + vis_w, 1.0))
    } else {
        let vis_h = (img_ar / rect_ar).clamp(0.05, 1.0);
        let v0 = ((1.0 - vis_h) * focus_y.clamp(0.0, 1.0)).clamp(0.0, 1.0 - vis_h);
        Rect::from_min_max(pos2(0.0, v0), pos2(1.0, v0 + vis_h))
    }
}

/// 以 contain 模式计算居中完整容纳的渲染矩形（类似 CSS `object-fit: contain`），
/// 100% 保留原图顶部发丝/头冠与全身构图，绝不裁切任何 1 像素。
pub fn compute_contain_rect(bounds: Rect, img_size: [usize; 2]) -> Rect {
    let iw = img_size[0].max(1) as f32;
    let ih = img_size[1].max(1) as f32;
    let bw = bounds.width().max(1.0);
    let bh = bounds.height().max(1.0);
    let img_ar = iw / ih;
    let box_ar = bw / bh;
    if (img_ar - box_ar).abs() < 0.005 {
        return bounds;
    }
    if img_ar > box_ar {
        let h = (bw / img_ar).clamp(1.0, bh);
        let y0 = bounds.top() + (bh - h) * 0.5;
        Rect::from_min_max(pos2(bounds.left(), y0), pos2(bounds.right(), y0 + h))
    } else {
        let w = (bh * img_ar).clamp(1.0, bw);
        let x0 = bounds.left() + (bw - w) * 0.5;
        Rect::from_min_max(pos2(x0, bounds.top()), pos2(x0 + w, bounds.bottom()))
    }
}

/// 计算背景图的防裁头 cover UV：当画风为负空间竖图（或原图高 > 宽）时强制 `focus_y = 0.0`（绝对贴顶零裁头），
/// 确保人物头冠与发丝完整留在画面内，只从底部轻微裁切。
pub fn compute_backdrop_cover_uv(
    rect: Rect,
    img_size: [usize; 2],
    portrait_top_anchor: bool,
) -> Rect {
    let is_portrait = portrait_top_anchor || img_size[1] > img_size[0];
    let focus_y = if is_portrait { 0.0 } else { 0.5 };
    compute_cover_uv(rect, img_size, 0.5, focus_y)
}

/// P3R 负空间竖版立绘左右边缘平滑羽化比例（3.2%，消除 1 色阶接缝且绝不伤及龙翼/飘逸衣袖）
pub const P3R_NEGATIVE_SPACE_FEATHER_LR: f32 = 0.032;
/// P3R 负空间竖版立绘顶边缘平滑羽化比例（2.0%，底部保持 1.0 贴底落地防切断线）
pub const P3R_NEGATIVE_SPACE_FEATHER_TOP: f32 = 0.020;

/// 负空间立绘全身构图场景枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NegativeSpaceScene {
    /// 禅意全屏桌面壁纸（零 UI 遮挡，人物对称居中，占视口高度 97%）
    ZenWallpaper,
    /// 对话 / 记忆 / 事件 / 设置等常规工作台（占视口高度 96%，略偏右 center_x = 0.52 贴合主工作区）
    Workspace,
    /// 灵境舞台页（占视口高度 91%，动态中廊定位同时避让左侧星轨卡片与右侧前景 Live2D 活体）
    StageWithActor,
}

/// P3R 全图壁纸可视化描述符（随双线程异步缓存原子返回，杜绝切换托底期间样式/底色错配）。
#[derive(Debug, Clone, Copy)]
pub struct P3rWallpaperVisual {
    pub tex_id: TextureId,
    pub size: [usize; 2],
    pub edge_bg_color: Option<Color32>,
    pub is_portrait: bool,
}

/// 计算 sRGB 颜色的感知相对亮度 (`0.0..=1.0`)，用于亮底负空间角色（如白龙/千问/小C）自适应读字暗纱。
#[inline]
pub fn relative_luminance_srgb(color: Color32) -> f32 {
    (0.2126 * color.r() as f32 + 0.7152 * color.g() as f32 + 0.0722 * color.b() as f32) / 255.0
}

/// 自动采样图像左边缘、右边缘与顶边缘多点像素的中位 RGB，零色差还原负空间壁纸原生高纯度单调底色。
pub fn sample_edge_median_rgb(rgba: &image::RgbaImage) -> Color32 {
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Color32::from_rgb(8, 18, 46);
    }

    let mut rs: Vec<u8> = Vec::with_capacity(512);
    let mut gs: Vec<u8> = Vec::with_capacity(512);
    let mut bs: Vec<u8> = Vec::with_capacity(512);

    let mut push_px = |x: u32, y: u32| {
        let p = rgba.get_pixel(x.min(w - 1), y.min(h - 1));
        if p[3] >= 16 {
            rs.push(p[0]);
            gs.push(p[1]);
            bs.push(p[2]);
        }
    };

    if w < 6 || h < 6 {
        for x in 0..w {
            push_px(x, 0);
        }
        for y in 0..h {
            push_px(0, y);
            push_px(w - 1, y);
        }
    } else {
        let band = (w / 200).clamp(2, 8).min(w / 3);
        let step_y = (h / 96).max(1);
        let step_x = (w / 64).max(1);
        let y0 = ((h as f32) * 0.04) as u32;
        let y1 = (((h as f32) * 0.96) as u32).max(y0 + 1).min(h);
        let x0 = ((w as f32) * 0.04) as u32;
        let x1 = (((w as f32) * 0.96) as u32).max(x0 + 1).min(w);

        let mut y = y0;
        while y < y1 {
            for dx in 1..=band {
                push_px(dx, y);
                push_px(w.saturating_sub(1 + dx), y);
            }
            y = y.saturating_add(step_y);
        }
        let mut x = x0;
        while x < x1 {
            for dy in 1..=band {
                push_px(x, dy);
            }
            x = x.saturating_add(step_x);
        }
    }

    if rs.is_empty() {
        return Color32::from_rgb(8, 18, 46);
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    Color32::from_rgb(rs[mid], gs[mid], bs[mid])
}

/// 对负空间竖版立绘的左右边缘与顶边缘施加 smoothstep 渐变羽化，彻底消除任何 1 个色阶的接缝线；
/// 底部保持满不透明度，保证贴底裙摆类角色（如白龙/千问/青鸾）与视口底边严丝合缝零切断线。
pub fn feather_portrait_edges_rgba(rgba: &mut image::RgbaImage, lr_ratio: f32, top_ratio: f32) {
    let (w, h) = rgba.dimensions();
    if w < 4 || h < 4 {
        return;
    }
    let lr_px = ((w as f32 * lr_ratio.clamp(0.0, 0.15)).round() as u32)
        .max(if lr_ratio > 0.0 { 2 } else { 0 })
        .min(w / 4);
    let top_px = ((h as f32 * top_ratio.clamp(0.0, 0.15)).round() as u32)
        .max(if top_ratio > 0.0 { 2 } else { 0 })
        .min(h / 4);

    if lr_px == 0 && top_px == 0 {
        return;
    }

    let smooth = |t: f32| -> f32 {
        let c = t.clamp(0.0, 1.0);
        c * c * (3.0 - 2.0 * c)
    };

    let mut fx = vec![1.0_f32; w as usize];
    if lr_px > 0 {
        let denom = (lr_px.saturating_sub(1)).max(1) as f32;
        for i in 0..lr_px {
            let s = smooth(i as f32 / denom);
            fx[i as usize] = s;
            fx[(w - 1 - i) as usize] = s;
        }
    }

    let mut fy = vec![1.0_f32; h as usize];
    if top_px > 0 {
        let denom = (top_px.saturating_sub(1)).max(1) as f32;
        for j in 0..top_px {
            fy[j as usize] = smooth(j as f32 / denom);
        }
    }

    let raw = rgba.as_mut();
    let stride = w as usize;
    for y in 0..(h as usize) {
        let my = fy[y];
        let row_off = y * stride * 4;
        if my >= 0.9999 {
            // 仅处理左右羽化条带，跳过中间 93%+ 像素，极致省 CPU
            let edge_w = lr_px as usize;
            for x in 0..edge_w {
                let idx = row_off + x * 4 + 3;
                raw[idx] = ((raw[idx] as f32) * fx[x]).round().clamp(0.0, 255.0) as u8;
            }
            for x in (stride.saturating_sub(edge_w))..stride {
                let idx = row_off + x * 4 + 3;
                raw[idx] = ((raw[idx] as f32) * fx[x]).round().clamp(0.0, 255.0) as u8;
            }
        } else {
            for x in 0..stride {
                let idx = row_off + x * 4 + 3;
                let factor = my * fx[x];
                raw[idx] = ((raw[idx] as f32) * factor).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// 灵境页动态黄金中廊横坐标：精确计算左侧星轨甲板右边缘 (`min(0.425*W, 526)`) 与右侧前景活体之间的无碰撞中点。
#[inline]
pub fn compute_negative_space_stage_center_x(viewport_width: f32) -> f32 {
    if !viewport_width.is_finite() || viewport_width < 860.0 {
        return 0.50;
    }
    let deck_right_frac = 0.425_f32.min((28.0 + 498.0) / viewport_width);
    (((deck_right_frac + 0.04) + 0.59) * 0.5).clamp(0.445, 0.485)
}

/// 计算负空间竖版立绘的全身 `contain` 黄金构图矩形：
/// - 100% 保持原图纵横比、零放大裁头、全身轮廓与裙摆完整展示；
/// - 底部贴齐视口底边、顶部保留呼吸空间，按场景自动匹配黄金水平中心（灵境页智能避让右侧活体与左侧星轨卡片）。
pub fn compute_negative_space_portrait_rect(
    viewport: Rect,
    img_size: [usize; 2],
    scene: NegativeSpaceScene,
) -> Rect {
    let vw = viewport.width().max(1.0);
    let vh = viewport.height().max(1.0);
    let iw = img_size[0].max(1) as f32;
    let ih = img_size[1].max(1) as f32;
    let img_ar = iw / ih;

    let (height_frac, center_x_frac) = match scene {
        NegativeSpaceScene::ZenWallpaper => (0.94_f32, 0.685_f32),
        NegativeSpaceScene::Workspace => (0.96_f32, 0.52_f32),
        NegativeSpaceScene::StageWithActor => (0.91_f32, compute_negative_space_stage_center_x(vw)),
    };

    let mut target_h = (vh * height_frac).clamp(1.0, vh);
    let mut target_w = target_h * img_ar;
    if target_w > vw {
        target_w = vw;
        target_h = (target_w / img_ar).clamp(1.0, vh);
    }

    let raw_x0 = viewport.left() + vw * center_x_frac - target_w * 0.5;
    let x0 = raw_x0.clamp(
        viewport.left(),
        (viewport.right() - target_w).max(viewport.left()),
    );
    let y0 = (viewport.bottom() - target_h).max(viewport.top());
    Rect::from_min_max(pos2(x0, y0), pos2(x0 + target_w, y0 + target_h))
}

/// 以「原生高纯度负空间纯色延展 + 全身 contain 黄金构图 + 克制 P3R 对角几何层次」渲染竖版负空间壁纸。
#[allow(clippy::too_many_arguments)]
pub fn paint_negative_space_wallpaper(
    painter: &Painter,
    viewport: Rect,
    tex_id: TextureId,
    img_size: [usize; 2],
    edge_bg_color: Color32,
    scene: NegativeSpaceScene,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    if op <= 0.004 || viewport.width() < 2.0 || viewport.height() < 2.0 {
        return;
    }

    // 1. 全视口原生边缘高纯度纯色无缝铺底
    let bg_a = (255.0 * op).round().clamp(0.0, 255.0) as u8;
    let fill_col = Color32::from_rgba_unmultiplied(
        edge_bg_color.r(),
        edge_bg_color.g(),
        edge_bg_color.b(),
        bg_a,
    );
    painter.rect_filled(viewport, CornerRadius::ZERO, fill_col);

    // 2. 全身 contain 完整绘制（左右+顶部已在后台解码线程完成平滑羽化，0 像素接缝）
    let portrait_rect = compute_negative_space_portrait_rect(viewport, img_size, scene);
    let depth_mul = match scene {
        NegativeSpaceScene::ZenWallpaper => 1.0_f32,
        NegativeSpaceScene::Workspace => 0.94_f32,
        NegativeSpaceScene::StageWithActor => 0.88_f32,
    };
    let img_a = (255.0 * op * depth_mul).round().clamp(0.0, 255.0) as u8;
    painter.image(
        tex_id,
        portrait_rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
    );

    // 3. 极克制的 P3R 四角对角几何层次（仅位于画面最外侧，绝不喧宾夺主、增强主机级海报纵深感）
    let lum = relative_luminance_srgb(edge_bg_color);
    let polish_strength = match scene {
        NegativeSpaceScene::ZenWallpaper => 0.95_f32,
        NegativeSpaceScene::StageWithActor => 0.85_f32,
        NegativeSpaceScene::Workspace => 0.78_f32,
    } * op;

    let hi_alpha = ((if lum < 0.55 { 8.0 } else { 7.0 }) * polish_strength)
        .round()
        .clamp(0.0, 255.0) as u8;
    let lo_alpha = ((if lum < 0.55 { 13.0 } else { 10.0 }) * polish_strength)
        .round()
        .clamp(0.0, 255.0) as u8;

    let l = viewport.left();
    let t = viewport.top();
    let r = viewport.right();
    let b = viewport.bottom();
    let w = viewport.width();
    let h = viewport.height();

    if hi_alpha > 0 {
        let hi_col = if lum < 0.55 {
            Color32::from_rgba_unmultiplied(255, 255, 255, hi_alpha)
        } else {
            Color32::from_rgba_unmultiplied(12, 24, 52, hi_alpha)
        };
        painter.add(Shape::convex_polygon(
            vec![
                pos2(l, t + h * 0.06),
                pos2(l + w * 0.21, t),
                pos2(l + w * 0.30, t),
                pos2(l, t + h * 0.22),
            ],
            hi_col,
            Stroke::NONE,
        ));
    }

    if lo_alpha > 0 {
        let lo_col = if lum < 0.55 {
            Color32::from_rgba_unmultiplied(4, 8, 22, lo_alpha)
        } else {
            Color32::from_rgba_unmultiplied(16, 28, 60, lo_alpha)
        };
        painter.add(Shape::convex_polygon(
            vec![
                pos2(l + w * 0.80, b),
                pos2(r, t + h * 0.68),
                pos2(r, t + h * 0.87),
                pos2(l + w * 0.91, b),
            ],
            lo_col,
            Stroke::NONE,
        ));
    }
}

/// 按 P3R 壁纸画风计算全屏防裁头 cover UV（负空间立绘强制 `uv.min.y == 0.0` 贴顶保护）。
#[allow(dead_code)]
pub fn compute_p3r_wallpaper_cover_uv(
    rect: Rect,
    img_size: [usize; 2],
    style: P3rWallpaperStyle,
) -> Rect {
    compute_backdrop_cover_uv(rect, img_size, style == P3rWallpaperStyle::Portrait)
}

// ═════════════════════════════════════════════════════════════════════════════
// 公私双轨皮肤清单 Schema & Sprite Atlas 元数据
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinAppIconManifest {
    #[serde(default)]
    pub master1024: Option<String>,
    #[serde(default)]
    pub ico: Option<String>,
    #[serde(default)]
    pub sizes: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinBadgeAtlasManifest {
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub metadata: String,
    #[serde(default)]
    pub primary_core_badge_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinAssetsSection {
    #[serde(default)]
    pub app_icon: Option<SkinAppIconManifest>,
    #[serde(default)]
    pub welcome_heroes: HashMap<String, String>,
    #[serde(default)]
    pub badge_atlas: Option<SkinBadgeAtlasManifest>,
    #[serde(default)]
    pub stage_backgrounds: HashMap<String, String>,
    #[serde(default)]
    pub stage_mascots: HashMap<String, String>,
    #[serde(default)]
    pub portraits: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinAssetsManifest {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub skin_id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub fallback_skin_id: Option<String>,
    #[serde(default)]
    pub assets: SkinAssetsSection,
}

#[derive(Debug, Clone)]
pub struct DiscoveredSkinOverride {
    pub base_dir: PathBuf,
    pub fallback_base_dir: Option<PathBuf>,
    pub manifest: SkinAssetsManifest,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpriteEntryMeta {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub label_zh: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub x: u32,
    #[serde(default)]
    pub y: u32,
    #[serde(default)]
    pub w: u32,
    #[serde(default)]
    pub h: u32,
    #[serde(default)]
    pub u0: f32,
    #[serde(default)]
    pub v0: f32,
    #[serde(default)]
    pub u1: f32,
    #[serde(default)]
    pub v1: f32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpriteAtlasMetadata {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub edition: String,
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub rows: u32,
    #[serde(default)]
    pub cols: u32,
    #[serde(default)]
    pub sprites: Vec<SpriteEntryMeta>,
    #[serde(skip)]
    pub primary_core_badge_id: Option<String>,
}

impl SpriteAtlasMetadata {
    fn entry_to_uv(&self, entry: &SpriteEntryMeta) -> Option<Rect> {
        if entry.u1 > entry.u0 && entry.v1 > entry.v0 {
            Some(Rect::from_min_max(
                pos2(entry.u0, entry.v0),
                pos2(entry.u1, entry.v1),
            ))
        } else if self.width > 0 && self.height > 0 && entry.w > 0 && entry.h > 0 {
            let wf = self.width as f32;
            let hf = self.height as f32;
            Some(Rect::from_min_max(
                pos2(entry.x as f32 / wf, entry.y as f32 / hf),
                pos2(
                    (entry.x + entry.w) as f32 / wf,
                    (entry.y + entry.h) as f32 / hf,
                ),
            ))
        } else {
            None
        }
    }

    /// 严格 UV 查找：仅命中精确 ID 或公私双向同义徽章别名（`brand_core/whale_core/crystal_butterfly`、
    /// `cinnabar_seal/cinnabar_seal_hun/cinnabar_seal_mo`、`crescent_wave_moon/lotus_moon/moon_lotus`）。
    /// 未定义的乱写短名（如 `"vital"`）严格返回 `None`，防止误画重复大肥鱼。
    pub fn uv_for_strict(&self, id: &str) -> Option<Rect> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return None;
        }
        let find_exact = |target: &str| -> Option<&SpriteEntryMeta> {
            self.sprites
                .iter()
                .find(|s| s.id.eq_ignore_ascii_case(target))
        };
        let lower = trimmed.to_ascii_lowercase();
        let entry = find_exact(trimmed).or_else(|| match lower.as_str() {
            "brand_core" | "whale_core" | "crystal_butterfly" => self
                .primary_core_badge_id
                .as_deref()
                .and_then(find_exact)
                .or_else(|| find_exact("crystal_butterfly"))
                .or_else(|| find_exact("whale_core")),
            "cinnabar_seal" | "cinnabar_seal_hun" | "cinnabar_seal_mo" => {
                find_exact("cinnabar_seal_mo").or_else(|| find_exact("cinnabar_seal_hun"))
            }
            "crescent_wave_moon" | "lotus_moon" | "moon_lotus" => {
                find_exact("lotus_moon").or_else(|| find_exact("crescent_wave_moon"))
            }
            _ => None,
        })?;
        self.entry_to_uv(entry)
    }

    /// 查找指定 ID 或回退别名的 UV 矩形（若均未命中则回退核心徽章或第 0 格 UV）。
    #[allow(dead_code)]
    pub fn uv_for(&self, id: &str) -> Option<Rect> {
        if let Some(strict_uv) = self.uv_for_strict(id) {
            return Some(strict_uv);
        }
        let find_exact = |target: &str| -> Option<&SpriteEntryMeta> {
            self.sprites
                .iter()
                .find(|s| s.id.eq_ignore_ascii_case(target))
        };
        let fallback_entry = self
            .primary_core_badge_id
            .as_deref()
            .and_then(find_exact)
            .or_else(|| self.sprites.first())?;
        self.entry_to_uv(fallback_entry)
    }
}

/// 从 Sprite Atlas 精准切片绘制单枚高定材质徽章（优先严格匹配，兼容回退）。
#[allow(dead_code)]
pub fn paint_atlas_badge(
    painter: &Painter,
    rect: Rect,
    tex_id: TextureId,
    atlas: &SpriteAtlasMetadata,
    badge_id: &str,
    rounding: f32,
    tint: Color32,
) -> bool {
    let Some(uv) = atlas.uv_for(badge_id) else {
        return false;
    };
    paint_rounded_image(painter, rect, tex_id, uv, rounding, tint);
    true
}

/// 严格切片绘制单枚高定材质徽章：仅当 `uv_for_strict(badge_id)` 命中时绘制并返回 `true`。
pub fn paint_atlas_badge_strict(
    painter: &Painter,
    rect: Rect,
    tex_id: TextureId,
    atlas: &SpriteAtlasMetadata,
    badge_id: &str,
    rounding: f32,
    tint: Color32,
) -> bool {
    let Some(uv) = atlas.uv_for_strict(badge_id) else {
        return false;
    };
    paint_rounded_image(painter, rect, tex_id, uv, rounding, tint);
    true
}

#[derive(Clone)]
struct GlobalContextAtlasSlot {
    loaded: Option<(TextureHandle, Arc<SpriteAtlasMetadata>)>,
}

/// 基于 `egui::Context` 全局单次懒加载的立体材质徽章绘制辅助器：
/// 整个进程生命周期仅探测并解码一次 `atlas-badges`，供 `ui_kit::workspace_header`、
/// 顶栏导航、皮肤画廊等无 `&mut TextureLruCache` 参数的组件零开销调用。
pub fn paint_context_atlas_badge(
    ctx: &Context,
    painter: &Painter,
    rect: Rect,
    badge_id: &str,
    rounding: f32,
    tint: Color32,
) -> bool {
    let slot_id = Id::new("as_v23_global_badge_atlas_slot");
    let cached: Option<GlobalContextAtlasSlot> = ctx.data(|d| d.get_temp(slot_id));
    let slot = match cached {
        Some(s) => s,
        None => {
            let loaded = load_global_badge_atlas_once(ctx);
            let s = GlobalContextAtlasSlot { loaded };
            ctx.data_mut(|d| d.insert_temp(slot_id, s.clone()));
            s
        }
    };
    let Some((ref handle, ref meta)) = slot.loaded else {
        return false;
    };
    paint_atlas_badge_strict(painter, rect, handle.id(), meta, badge_id, rounding, tint)
}

fn load_global_badge_atlas_once(
    ctx: &Context,
) -> Option<(TextureHandle, Arc<SpriteAtlasMetadata>)> {
    let app_root = discover_app_root();
    let locator = V22AssetLocator::discover(app_root.as_deref());
    let (img_path, meta_path, primary_id) = locator.resolve_badge_atlas()?;
    let bytes = fs::read(&img_path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let mut rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    defringe_rgba_in_place(rgba.as_mut(), w as usize, h as usize, 0.75);
    let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
    let handle = ctx.load_texture("v23_global_badge_atlas", color_img, TextureOptions::LINEAR);
    let raw = fs::read_to_string(&meta_path).ok()?;
    let mut parsed: SpriteAtlasMetadata =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    parsed.primary_core_badge_id = primary_id;
    Some((handle, Arc::new(parsed)))
}

// ═════════════════════════════════════════════════════════════════════════════
// 有界显存 LRU 追踪器与纹理池（默认 160 MiB 预算，按帧号淘汰）
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone)]
struct LruEntry<V> {
    value: V,
    bytes: usize,
    last_used_frame: u64,
}

/// 通用有界字节预算 LRU 缓存内核（可在无 GPU 环境下直接进行单元测试）。
#[derive(Debug, Clone)]
pub struct LruBudgetCache<V> {
    max_bytes: usize,
    total_bytes: usize,
    frame: u64,
    entries: HashMap<String, LruEntry<V>>,
    recency: BTreeSet<(u64, String)>,
}

#[allow(dead_code)]
impl<V> LruBudgetCache<V> {
    pub fn with_budget_bytes(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1024),
            total_bytes: 0,
            frame: 0,
            entries: HashMap::new(),
            recency: BTreeSet::new(),
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame = self.frame.saturating_add(1);
    }

    pub fn current_frame(&self) -> u64 {
        self.frame
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn get(&mut self, key: &str) -> Option<&V> {
        let now = self.frame;
        let old_frame = self.entries.get(key)?.last_used_frame;
        if old_frame != now {
            self.recency.remove(&(old_frame, key.to_string()));
            self.recency.insert((now, key.to_string()));
            if let Some(entry) = self.entries.get_mut(key) {
                entry.last_used_frame = now;
            }
        }
        self.entries.get(key).map(|entry| &entry.value)
    }

    pub fn insert(&mut self, key: String, value: V, bytes: usize) -> usize {
        self.insert_returning_evicted(key, value, bytes).len()
    }

    pub fn insert_returning_evicted(&mut self, key: String, value: V, bytes: usize) -> Vec<String> {
        let now = self.frame;
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
            self.recency.remove(&(old.last_used_frame, key.clone()));
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.entries.insert(
            key.clone(),
            LruEntry {
                value,
                bytes,
                last_used_frame: now,
            },
        );
        self.recency.insert((now, key.clone()));
        self.evict_over_budget(&key)
    }

    fn evict_over_budget(&mut self, protected_key: &str) -> Vec<String> {
        let mut evicted = Vec::new();
        while self.total_bytes > self.max_bytes && self.entries.len() > 1 {
            let mut oldest = self.recency.iter();
            let first = oldest.next();
            let victim = match first {
                Some((_, key)) if key.as_str() == protected_key => oldest.next().cloned(),
                Some(entry) => Some(entry.clone()),
                None => None,
            };
            let Some((frame, vk)) = victim else {
                break;
            };
            self.recency.remove(&(frame, vk.clone()));
            if let Some(removed) = self.entries.remove(&vk) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                evicted.push(vk);
            }
        }
        evicted
    }

    pub fn remove(&mut self, key: &str) -> Option<V> {
        let removed = self.entries.remove(key)?;
        self.recency.remove(&(removed.last_used_frame, key.to_string()));
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        Some(removed.value)
    }

    pub fn remove_keys_with_prefix(&mut self, prefix: &str) -> Vec<String> {
        let keys: Vec<String> = self
            .entries
            .keys()
            .filter(|key| key.starts_with(prefix))
            .cloned()
            .collect();
        for key in &keys {
            self.remove(key);
        }
        keys
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.recency.clear();
        self.total_bytes = 0;
    }
}

#[derive(Debug, Clone)]
struct AsyncImageJob {
    key: String,
    path: PathBuf,
    max_edge: u32,
    options: TextureOptions,
    full_gen: u64,
    feather_negative_space: bool,
}

enum AsyncDecodeResult {
    Ready {
        key: String,
        color_image: ColorImage,
        options: TextureOptions,
        is_full_wallpaper: bool,
        full_gen: u64,
        edge_bg_color: Option<Color32>,
    },
    Skipped {
        key: String,
        is_full_wallpaper: bool,
        full_gen: u64,
    },
    Failed {
        key: String,
        is_full_wallpaper: bool,
        full_gen: u64,
    },
}

/// 依据本机逻辑核心数计算有界后台缩略图解码线程数（`[2, 4]`），避免单核串行阻塞画廊或线程风暴。
pub(crate) fn bounded_thumb_worker_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(2, 4)
}

struct AsyncImageDecoder {
    thumb_tx: mpsc::Sender<AsyncImageJob>,
    full_tx: mpsc::Sender<AsyncImageJob>,
    rx: mpsc::Receiver<AsyncDecodeResult>,
    repaint_ctx: Arc<Mutex<Option<Context>>>,
    latest_full_gen: Arc<AtomicU64>,
    #[cfg(test)]
    thumb_workers: usize,
}

/// JOUSKA SOP #1 0.75px 透明边缘去白管线（`defringeAlpha`）：
/// - 对完全不透明贴图（所有像素 `a >= 250`，例如壁纸）O(N) 零分配直接跳过；
/// - 对含透明通道的立绘/头像/徽章/桌宠贴图：
///   1) `a == 0` 的全透明像素清零 RGB，杜绝双线性滤波采样隐藏白底；
///   2) `0 < a < 235` 的半透明边缘向 3×3 内部更高不透明度邻域（`a_n > a + 18`）加权混色
///      `blend = min(0.85, strength * (1 - a / 255))`，根除暗色主题下的白边光晕；
///   3) `a < 18` 的极淡外缘做轻羽化收敛。
pub fn defringe_rgba_in_place(rgba: &mut [u8], width: usize, height: usize, strength: f32) {
    let pixel_count = width.saturating_mul(height);
    if pixel_count == 0 || strength <= 0.0 || rgba.len() < pixel_count.saturating_mul(4) {
        return;
    }
    let s = strength.clamp(0.0, 1.0);
    // 零分配快速路径：不透明壁纸直接跳过
    if !rgba[..pixel_count * 4].chunks_exact(4).any(|p| p[3] < 250) {
        return;
    }
    let src = rgba[..pixel_count * 4].to_vec();
    for y in 0..height {
        let y0 = y.saturating_sub(1);
        let y1 = (y + 1).min(height - 1);
        for x in 0..width {
            let idx = (y * width + x) * 4;
            let a = src[idx + 3];
            if a == 0 {
                rgba[idx] = 0;
                rgba[idx + 1] = 0;
                rgba[idx + 2] = 0;
                continue;
            }
            if a >= 235 {
                continue;
            }
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(width - 1);
            let min_neighbor_a = a.saturating_add(18);
            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut w_sum = 0.0_f32;
            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if nx == x && ny == y {
                        continue;
                    }
                    let nidx = (ny * width + nx) * 4;
                    let na = src[nidx + 3];
                    if na > min_neighbor_a {
                        let w = (na - a) as f32;
                        sum_r += src[nidx] as f32 * w;
                        sum_g += src[nidx + 1] as f32 * w;
                        sum_b += src[nidx + 2] as f32 * w;
                        w_sum += w;
                    }
                }
            }
            if w_sum > 0.0 {
                let blend = (s * (1.0 - a as f32 / 255.0)).min(0.85);
                let inv = 1.0 - blend;
                let nr = sum_r / w_sum;
                let ng = sum_g / w_sum;
                let nb = sum_b / w_sum;
                rgba[idx] = (src[idx] as f32 * inv + nr * blend).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] =
                    (src[idx + 1] as f32 * inv + ng * blend).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] =
                    (src[idx + 2] as f32 * inv + nb * blend).round().clamp(0.0, 255.0) as u8;
            }
            if a < 18 {
                rgba[idx + 3] = ((a as f32) * (1.0 - s * 0.35)).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Use the active renderer's advertised limit, including software / low-end
/// renderers. Do not change the original image or downsample capable hardware.
pub(crate) fn texture_limit(ctx: &Context) -> u32 {
    ctx.input(|i| i.max_texture_side.clamp(1, u32::MAX as usize) as u32)
}

pub(crate) fn fit_surface_image(img:image::DynamicImage, max_edge:u32)->image::RgbaImage {
    let side=max_edge.max(1);
    if img.width()>side || img.height()>side {
        img.resize(side,side,image::imageops::FilterType::Triangle).into_rgba8()
    }else{
        img.into_rgba8()
    }
}

fn decode_image_to_color_image(path: &Path, max_edge: u32) -> Option<ColorImage> {
    let bytes = fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let resized = if max_edge > 0 && (img.width() > max_edge || img.height() > max_edge) {
        img.resize(max_edge, max_edge, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    defringe_rgba_in_place(rgba.as_mut(), w as usize, h as usize, 0.75);
    Some(ColorImage::from_rgba_unmultiplied(
        [w as usize, h as usize],
        rgba.as_raw(),
    ))
}

fn notify_repaint(repaint_ctx: &Arc<Mutex<Option<Context>>>) {
    if let Ok(guard) = repaint_ctx.lock() {
        if let Some(ctx) = guard.as_ref() {
            crate::frame_scheduler::request_repaint_if_visible(ctx);
        }
    }
}

impl AsyncImageDecoder {
    fn spawn() -> Self {
        let (thumb_tx, thumb_rx) = mpsc::channel::<AsyncImageJob>();
        let (full_tx, full_rx) = mpsc::channel::<AsyncImageJob>();
        let (done_tx, done_rx) = mpsc::channel::<AsyncDecodeResult>();
        let repaint_ctx: Arc<Mutex<Option<Context>>> = Arc::new(Mutex::new(None));
        let latest_full_gen = Arc::new(AtomicU64::new(0));

        // 有界多线程缩略图解码池（2..=4 工作线程共享阻塞接收通道，空闲 0% 自旋，画廊多核并行解码）
        let thumb_worker_target = bounded_thumb_worker_count();
        let thumb_rx_shared = Arc::new(Mutex::new(thumb_rx));
        #[cfg(test)]
        let mut spawned_thumb_workers = 0usize;
        for worker_idx in 0..thumb_worker_target {
            let worker_rx = Arc::clone(&thumb_rx_shared);
            let thumb_done = done_tx.clone();
            let thumb_repaint = Arc::clone(&repaint_ctx);
            if thread::Builder::new()
                .name(format!("agentsoul-tex-thumb-{worker_idx}"))
                .spawn(move || loop {
                    let job = match worker_rx.lock() {
                        Ok(guard) => match guard.recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        },
                        Err(_) => break,
                    };
                    let res = match decode_image_to_color_image(&job.path, job.max_edge) {
                        Some(color_image) => AsyncDecodeResult::Ready {
                            key: job.key,
                            color_image,
                            options: job.options,
                            is_full_wallpaper: false,
                            full_gen: 0,
                            edge_bg_color: None,
                        },
                        None => AsyncDecodeResult::Failed {
                            key: job.key,
                            is_full_wallpaper: false,
                            full_gen: 0,
                        },
                    };
                    if thumb_done.send(res).is_err() {
                        break;
                    }
                    notify_repaint(&thumb_repaint);
                })
                .is_ok()
            {
                #[cfg(test)]
                {
                    spawned_thumb_workers += 1;
                }
            }
        }

        // 线程 2：全图壁纸专用后台解码（支持 latest_full_gen 秒跳过连点旧任务，防积压）
        let full_done = done_tx;
        let full_repaint = Arc::clone(&repaint_ctx);
        let full_gen_ref = Arc::clone(&latest_full_gen);
        let _ = thread::Builder::new()
            .name("agentsoul-tex-full".to_string())
            .spawn(move || {
                while let Ok(job) = full_rx.recv() {
                    if job.full_gen != full_gen_ref.load(Ordering::Acquire) {
                        let _ = full_done.send(AsyncDecodeResult::Skipped {
                            key: job.key,
                            is_full_wallpaper: true,
                            full_gen: job.full_gen,
                        });
                        continue;
                    }
                    let Ok(bytes) = fs::read(&job.path) else {
                        if full_done
                            .send(AsyncDecodeResult::Failed {
                                key: job.key,
                                is_full_wallpaper: true,
                                full_gen: job.full_gen,
                            })
                            .is_err()
                        {
                            break;
                        }
                        notify_repaint(&full_repaint);
                        continue;
                    };
                    if job.full_gen != full_gen_ref.load(Ordering::Acquire) {
                        let _ = full_done.send(AsyncDecodeResult::Skipped {
                            key: job.key,
                            is_full_wallpaper: true,
                            full_gen: job.full_gen,
                        });
                        continue;
                    }
                    let Ok(img) = image::load_from_memory(&bytes) else {
                        if full_done
                            .send(AsyncDecodeResult::Failed {
                                key: job.key,
                                is_full_wallpaper: true,
                                full_gen: job.full_gen,
                            })
                            .is_err()
                        {
                            break;
                        }
                        notify_repaint(&full_repaint);
                        continue;
                    };
                    if job.full_gen != full_gen_ref.load(Ordering::Acquire) {
                        let _ = full_done.send(AsyncDecodeResult::Skipped {
                            key: job.key,
                            is_full_wallpaper: true,
                            full_gen: job.full_gen,
                        });
                        continue;
                    }
                    let resized = if job.max_edge > 0
                        && (img.width() > job.max_edge || img.height() > job.max_edge)
                    {
                        img.resize(
                            job.max_edge,
                            job.max_edge,
                            image::imageops::FilterType::Triangle,
                        )
                    } else {
                        img
                    };
                    let mut rgba = resized.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let res = if w > 0 && h > 0 {
                        let edge_color = sample_edge_median_rgb(&rgba);
                        if job.feather_negative_space || h > w {
                            feather_portrait_edges_rgba(
                                &mut rgba,
                                P3R_NEGATIVE_SPACE_FEATHER_LR,
                                P3R_NEGATIVE_SPACE_FEATHER_TOP,
                            );
                        }
                        AsyncDecodeResult::Ready {
                            key: job.key,
                            color_image: ColorImage::from_rgba_unmultiplied(
                                [w as usize, h as usize],
                                rgba.as_raw(),
                            ),
                            options: job.options,
                            is_full_wallpaper: true,
                            full_gen: job.full_gen,
                            edge_bg_color: Some(edge_color),
                        }
                    } else {
                        AsyncDecodeResult::Failed {
                            key: job.key,
                            is_full_wallpaper: true,
                            full_gen: job.full_gen,
                        }
                    };
                    if full_done.send(res).is_err() {
                        break;
                    }
                    notify_repaint(&full_repaint);
                }
            });

        Self {
            thumb_tx,
            full_tx,
            rx: done_rx,
            repaint_ctx,
            latest_full_gen,
            #[cfg(test)]
            thumb_workers: spawned_thumb_workers,
        }
    }
}

/// 面向 `egui::TextureHandle` 的有界显存 LRU 纹理池（默认 160 MiB），内置双线程零卡顿异步解码管线。
pub struct TextureLruCache {
    inner: LruBudgetCache<TextureHandle>,
    failed_keys: HashMap<String, u64>,
    edge_colors: HashMap<String, Color32>,
    grain_loaded: bool,
    cached_atlas_meta: Option<(String, Arc<SpriteAtlasMetadata>)>,
    async_decoder: Option<AsyncImageDecoder>,
    inflight_thumbs: HashSet<String>,
    inflight_full_gen: HashMap<String, u64>,
    latest_full_request_key: Option<String>,
    last_ready_p3r_full_key: Option<String>,
    pending_ready: Vec<(String, ColorImage, TextureOptions, bool, u64, Option<Color32>)>,
}

impl Default for TextureLruCache {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl TextureLruCache {
    pub fn new() -> Self {
        Self::with_budget_bytes(DEFAULT_TEXTURE_LRU_BUDGET_BYTES)
    }

    pub fn with_budget_bytes(max_bytes: usize) -> Self {
        Self {
            inner: LruBudgetCache::with_budget_bytes(max_bytes),
            failed_keys: HashMap::new(),
            edge_colors: HashMap::new(),
            grain_loaded: false,
            cached_atlas_meta: None,
            async_decoder: None,
            inflight_thumbs: HashSet::new(),
            inflight_full_gen: HashMap::new(),
            latest_full_request_key: None,
            last_ready_p3r_full_key: None,
            pending_ready: Vec::new(),
        }
    }

    fn ensure_async_decoder(&mut self, ctx: &Context) -> &AsyncImageDecoder {
        let dec = self
            .async_decoder
            .get_or_insert_with(AsyncImageDecoder::spawn);
        if let Ok(mut guard) = dec.repaint_ctx.lock() {
            if guard.is_none() {
                *guard = Some(ctx.clone());
            }
        }
        dec
    }

    /// 每帧主循环调用一次：从后台解码通道非阻塞收取已解码图像并上传至 GPU（每帧上限 2 张防止掉帧）。
    pub fn poll_async_uploads(&mut self, ctx: &Context) -> usize {
        let Some(dec) = self.async_decoder.as_ref() else {
            return 0;
        };
        if crate::theme::is_low_power_lite_mode() {
            // 低功耗模式物理禁止异步大壁纸纹理上传，直接排空残留解码队列释放内存
            while dec.rx.try_recv().is_ok() {}
            self.inflight_thumbs.clear();
            self.inflight_full_gen.clear();
            self.pending_ready.clear();
            return 0;
        }
        if let Ok(mut guard) = dec.repaint_ctx.lock() {
            if guard.is_none() {
                *guard = Some(ctx.clone());
            }
        }

        let latest_full_gen = dec.latest_full_gen.load(Ordering::Acquire);
        let mut uploaded = 0usize;
        let mut ready_batch = std::mem::take(&mut self.pending_ready);
        let mut failed_batch: Vec<(String, bool, u64)> = Vec::new();
        let mut skipped_batch: Vec<(String, bool, u64)> = Vec::new();
        let mut hit_frame_cap = false;

        while let Ok(item) = dec.rx.try_recv() {
            match item {
                AsyncDecodeResult::Ready {
                    key,
                    color_image,
                    options,
                    is_full_wallpaper,
                    full_gen,
                    edge_bg_color,
                } => {
                    ready_batch.push((
                        key,
                        color_image,
                        options,
                        is_full_wallpaper,
                        full_gen,
                        edge_bg_color,
                    ));
                    if ready_batch.len() >= ASYNC_TEX_MAX_UPLOADS_PER_FRAME {
                        hit_frame_cap = true;
                    }
                }
                AsyncDecodeResult::Skipped {
                    key,
                    is_full_wallpaper,
                    full_gen,
                } => {
                    skipped_batch.push((key, is_full_wallpaper, full_gen));
                }
                AsyncDecodeResult::Failed {
                    key,
                    is_full_wallpaper,
                    full_gen,
                } => {
                    failed_batch.push((key, is_full_wallpaper, full_gen));
                }
            }
        }

        for (key, is_full, full_gen) in skipped_batch {
            if is_full {
                if self.inflight_full_gen.get(&key) == Some(&full_gen) {
                    self.inflight_full_gen.remove(&key);
                }
            } else {
                self.inflight_thumbs.remove(&key);
            }
        }

        for (key, is_full, full_gen) in failed_batch {
            if is_full {
                if self.inflight_full_gen.get(&key) == Some(&full_gen) {
                    self.inflight_full_gen.remove(&key);
                    self.record_failed_key(key);
                }
            } else {
                self.inflight_thumbs.remove(&key);
                self.record_failed_key(key);
            }
        }

        for (key, color_image, options, is_full, full_gen, edge_bg_color) in ready_batch {
            if uploaded >= ASYNC_TEX_MAX_UPLOADS_PER_FRAME {
                self.pending_ready.push((key, color_image, options, is_full, full_gen, edge_bg_color));
                continue;
            }
            if is_full && latest_full_gen != full_gen {
                if self.inflight_full_gen.get(&key) == Some(&full_gen) {
                    self.inflight_full_gen.remove(&key);
                }
                continue;
            }
            if is_full {
                if self.inflight_full_gen.get(&key) == Some(&full_gen) {
                    self.inflight_full_gen.remove(&key);
                }
            } else {
                self.inflight_thumbs.remove(&key);
            }
            // A monitor/renderer switch while decoding can lower the limit.
            // Drop stale pixels so the next request decodes at the new size.
            if color_image.size.into_iter().max().unwrap_or(0)>texture_limit(ctx) as usize {
                crate::frame_scheduler::request_repaint_if_visible(ctx);
                continue;
            }
            let handle = ctx.load_texture(&key, color_image, options);
            self.insert(key.clone(), handle);
            if let Some(ec) = edge_bg_color {
                self.edge_colors.insert(key.clone(), ec);
            }
            if is_full {
                self.last_ready_p3r_full_key = Some(key);
            }
            uploaded += 1;
        }

        if hit_frame_cap || uploaded > 0 {
            crate::frame_scheduler::request_repaint_if_visible(ctx);
        }
        uploaded
    }

    pub fn async_inflight_count(&self) -> usize {
        self.inflight_thumbs.len() + self.inflight_full_gen.len()
    }

    pub fn last_ready_p3r_full_key(&self) -> Option<&str> {
        self.last_ready_p3r_full_key.as_deref()
    }

    pub fn begin_frame(&mut self) {
        self.inner.begin_frame();
    }

    pub fn total_bytes(&self) -> usize {
        self.inner.total_bytes()
    }

    pub fn max_bytes(&self) -> usize {
        self.inner.max_bytes()
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    pub fn get(&mut self, key: &str) -> Option<&TextureHandle> {
        self.inner.get(key)
    }

    fn record_failed_key(&mut self, key: String) {
        let now = self.inner.current_frame();
        self.failed_keys.insert(key, now);
        self.prune_failed_keys_if_needed();
    }

    fn prune_failed_keys_if_needed(&mut self) {
        while self.failed_keys.len() > MAX_TEXTURE_FAILED_KEYS {
            let oldest_key = self
                .failed_keys
                .iter()
                .min_by_key(|(k, frame)| (**frame, k.as_str()))
                .map(|(k, _)| k.clone());
            let Some(victim) = oldest_key else {
                break;
            };
            self.failed_keys.remove(&victim);
        }
    }

    pub fn insert(&mut self, key: String, handle: TextureHandle) {
        let [w, h] = handle.size();
        let bytes = w.saturating_mul(h).saturating_mul(4);
        self.failed_keys.remove(&key);
        let evicted_keys = self.inner.insert_returning_evicted(key, handle, bytes);
        for evicted in evicted_keys {
            self.edge_colors.remove(&evicted);
        }
        self.prune_failed_keys_if_needed();
    }

    /// 从本地图片文件加载并缓存到 LRU 纹理池；文件缺失或损坏时静默回退返回 `None` 绝不 panic。
    pub fn load_or_get_file(
        &mut self,
        ctx: &Context,
        key: &str,
        path: &Path,
        options: TextureOptions,
    ) -> Option<TextureId> {
        self.load_or_get_file_with_size(ctx, key, path, options)
            .map(|(id, _)| id)
    }

    /// 从本地图片文件加载并返回 `(TextureId, [width, height])`。
    pub fn load_or_get_file_with_size(
        &mut self,
        ctx: &Context,
        key: &str,
        path: &Path,
        options: TextureOptions,
    ) -> Option<(TextureId, [usize; 2])> {
        if let Some(h) = self.inner.get(key) {
            return Some((h.id(), h.size()));
        }
        if self.failed_keys.contains_key(key) {
            return None;
        }
        let Ok(bytes) = fs::read(path) else {
            self.record_failed_key(key.to_string());
            return None;
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            self.record_failed_key(key.to_string());
            return None;
        };
        let mut rgba = fit_surface_image(img,texture_limit(ctx));
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            self.record_failed_key(key.to_string());
            return None;
        }
        defringe_rgba_in_place(rgba.as_mut(), w as usize, h as usize, 0.75);
        let dims = [w as usize, h as usize];
        let color_img = ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
        let handle = ctx.load_texture(key, color_img, options);
        let id = handle.id();
        self.insert(key.to_string(), handle);
        Some((id, dims))
    }

    /// 加载顶栏左上角真品牌图标（优先级：私享 `agentsoul-64.png` -> 内嵌全新液璃星鲸 `EMBEDDED_APP_ICON_PNG` -> 公版磁盘回退）。
    pub fn load_brand_icon_64(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
    ) -> Option<TextureId> {
        const KEY_PRIV: &str = "v23_top_brand_icon_priv_64";
        if let Some(h) = self.inner.get(KEY_PRIV) {
            return Some(h.id());
        }
        if let Some((path, is_private)) = locator.resolve_app_icon(64) {
            if is_private {
                if let Some(id) =
                    self.load_or_get_file(ctx, KEY_PRIV, &path, TextureOptions::LINEAR)
                {
                    return Some(id);
                }
            }
        }
        const KEY_EMBED: &str = "v32_top_brand_icon_prism";
        if let Some(h) = self.inner.get(KEY_EMBED) {
            return Some(h.id());
        }
        if let Some(color_img) = load_embedded_app_icon_color_image() {
            let handle = ctx.load_texture(KEY_EMBED, color_img, TextureOptions::LINEAR);
            let id = handle.id();
            self.insert(KEY_EMBED.to_string(), handle);
            return Some(id);
        }
        const KEY_DISK: &str = "v23_top_brand_icon_64";
        if let Some(h) = self.inner.get(KEY_DISK) {
            return Some(h.id());
        }
        if let Some((path, _)) = locator.resolve_app_icon(64) {
            if let Some(id) = self.load_or_get_file(ctx, KEY_DISK, &path, TextureOptions::LINEAR) {
                return Some(id);
            }
        }
        None
    }

    /// 按主题优先从私享或 `assets/v22/themes/<slug>/backdrop-2k.webp` 加载高清背景图，缺失时无缝回退。
    pub fn load_theme_backdrop(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        theme: ThemeId,
    ) -> Option<(TextureId, [usize; 2])> {
        if crate::theme::is_low_power_lite_mode() {
            return None;
        }
        let key = format!("v23_backdrop_{}", theme.as_str());
        if let Some(h) = self.inner.get(&key) {
            return Some((h.id(), h.size()));
        }
        // The first frame of a clean offline installation cannot rely on
        // a running Core, an extracted community theme or an existing user profile.
        if theme == ThemeId::IonTide {
            let source = include_bytes!("../assets/v22/themes/agentsoul-ion/backdrop-2k.webp");
            let rgba = match image::load_from_memory(source) {
                Ok(img) => fit_surface_image(img,texture_limit(ctx)),
                Err(err) => {
                    eprintln!("[ion-backdrop] embedded backdrop-2k.webp decode failed: {err}");
                    return None;
                }
            };
            let dims=[rgba.width() as usize,rgba.height() as usize];
            let color=ColorImage::from_rgba_unmultiplied(dims,rgba.as_raw());
            let handle=ctx.load_texture(&key,color,TextureOptions::LINEAR);
            let id=handle.id();
            self.insert(key,handle);
            return Some((id,dims));
        }
        let path = locator.resolve_theme_backdrop(theme)?;
        self.load_or_get_file_with_size(ctx, &key, &path, TextureOptions::LINEAR)
    }

    /// Load an imported custom local wallpaper file (PNG/JPG/WebP) with LRU caching and safety checks.
    pub fn load_custom_wallpaper_file(
        &mut self,
        ctx: &Context,
        path: &Path,
    ) -> Option<(TextureId, [usize; 2])> {
        if crate::theme::is_low_power_lite_mode() || !path.is_file() {
            return None;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            return None;
        }
        let meta = std::fs::metadata(path).ok()?;
        if meta.len() == 0 || meta.len() > 32 * 1024 * 1024 {
            return None;
        }
        let key = format!("v62_ion_custom_{}", path.to_string_lossy());
        if let Some(h) = self.inner.get(&key) {
            return Some((h.id(), h.size()));
        }
        self.load_or_get_file_with_size(ctx, &key, path, TextureOptions::LINEAR)
    }

    /// Request small previews through the dedicated decoder. The full image
    /// channel stays reserved for the visible background, including fast clicks.
    fn request_gallery_thumb(
        &mut self, ctx: &Context, key: String, source: impl FnOnce() -> Option<PathBuf>, edge: u32,
    ) -> Option<(TextureId,[usize;2])> {
        if crate::theme::is_low_power_lite_mode() {return None;}
        if let Some(h)=self.inner.get(&key){return Some((h.id(),h.size()));}
        if self.failed_keys.contains_key(&key)||self.inflight_thumbs.contains(&key)
            || self.inflight_thumbs.len()>=24 {return None;}
        let Some(path)=source() else {self.record_failed_key(key);return None;};
        let job=AsyncImageJob {key:key.clone(),path,max_edge:edge.clamp(96,1024).min(texture_limit(ctx)),
            options:TextureOptions::LINEAR,full_gen:0,feather_negative_space:false};
        if self.ensure_async_decoder(ctx).thumb_tx.send(job).is_ok(){
            self.inflight_thumbs.insert(key);
        }
        None
    }

    pub fn load_ion_thumbnail(&mut self,ctx:&Context,locator:&V22AssetLocator,index:usize)
        ->Option<(TextureId,[usize;2])>{
        let entry=crate::ion::ION_WALLPAPER_GALLERY.get(index)?;
        let key=format!("ion_preview_{}",entry.slug);
        self.request_gallery_thumb(ctx,key,||{
            let rel=format!("themes/agentsoul-ion/gallery/{}.webp",entry.slug);
            locator.resolve_v22(&rel).or_else(||locator.resolve_web(&rel))
        },384)
    }

    pub fn load_local_thumbnail(&mut self,ctx:&Context,path:&Path)->Option<(TextureId,[usize;2])>{
        let ext=path.extension().and_then(|s|s.to_str())?.to_ascii_lowercase();
        if !matches!(ext.as_str(),"jpg"|"jpeg"|"png"|"webp"){return None;}
        let key=format!("local_preview_{}",path.to_string_lossy());
        self.request_gallery_thumb(ctx,key,||{
            let meta=path.symlink_metadata().ok()?;
            if meta.is_file() && (1..=32*1024*1024).contains(&meta.len()) {Some(path.to_owned())} else {None}
        },384)
    }

    /// 按 ION 星潮连换画廊索引加载对应壁纸（索引 0 或文件缺失时优雅回退至经典原画）。
    pub fn load_ion_gallery_backdrop(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        gallery_idx: usize,
    ) -> Option<(TextureId, [usize; 2])> {
        if crate::theme::is_low_power_lite_mode() {
            return None;
        }
        let entry = crate::ion::ION_WALLPAPER_GALLERY
            .get(gallery_idx)
            .unwrap_or(&crate::ion::ION_WALLPAPER_GALLERY[0]);
        if entry.slug == "gpt4k-cozy-knit" {
            return self.load_theme_backdrop(ctx, locator, ThemeId::IonTide);
        }
        let key = format!("v23_ion_gallery_{}", entry.slug);
        if let Some(h) = self.inner.get(&key) {
            return Some((h.id(), h.size()));
        }
        let rel = format!("themes/agentsoul-ion/gallery/{}.webp", entry.slug);
        match locator.resolve_v22(&rel).or_else(|| locator.resolve_web(&rel)) {
            Some(path) => {
                if let Some(loaded) =
                    self.load_or_get_file_with_size(ctx, &key, &path, TextureOptions::LINEAR)
                {
                    return Some(loaded);
                }
                eprintln!(
                    "[ion-gallery] failed to load '{}' ({}), falling back to default backdrop",
                    entry.slug,
                    path.display()
                );
            }
            None => {
                eprintln!(
                    "[ion-gallery] asset missing for '{}' ({rel}), falling back to default backdrop",
                    entry.slug
                );
            }
        }
        self.load_theme_backdrop(ctx, locator, ThemeId::IonTide)
    }

    /// 按主题加载舞台背景；P3R 会先查找当前角色的专属底图，再回退到 Reload 通用底图。
    pub fn load_theme_backdrop_for_cast(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        theme: ThemeId,
        cast_id: Option<&str>,
    ) -> Option<(TextureId, [usize; 2])> {
        if theme != ThemeId::P3rReload {
            return self.load_theme_backdrop(ctx, locator, theme);
        }
        if crate::theme::is_low_power_lite_mode() {
            return None;
        }
        let cast = cast_id.and_then(normalize_p3r_cast_id).unwrap_or("reload");
        let key = format!("v23_backdrop_p3r_cast_{cast}");
        if let Some(handle) = self.inner.get(&key) {
            return Some((handle.id(), handle.size()));
        }
        let path = locator
            .resolve_p3r_cast_backdrop(cast_id)
            .or_else(|| locator.resolve_theme_backdrop(theme))?;
        self.load_or_get_file_with_size(ctx, &key, &path, TextureOptions::LINEAR)
    }

    /// 按主题加载新目录规范高定动态立绘主图 (`stage-mascot.png`)。
    pub fn load_theme_stage_mascot(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        theme: ThemeId,
    ) -> Option<(TextureId, [usize; 2], bool)> {
        if crate::theme::is_low_power_lite_mode() {
            return None;
        }
        let (path, is_priv) = locator.resolve_theme_stage_mascot(theme)?;
        let key = format!(
            "v23_mascot_{}_{}",
            if is_priv { "priv" } else { "pub" },
            theme.as_str()
        );
        let (id, sz) = self.load_or_get_file_with_size(ctx, &key, &path, TextureOptions::LINEAR)?;
        Some((id, sz, is_priv))
    }

    /// 按主题加载无缝微肌理（`tex-obsidian-grain.png` / `tex-xuan-paper.png` / `tex-slate-matte.png`），缺失时自动回退程序化蓝噪点。
    pub fn load_theme_micro_texture(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        theme: ThemeId,
    ) -> Option<TextureId> {
        let path = locator.resolve_micro_texture(theme)?;
        let key = format!("v23_micro_{}", theme.as_str());
        if let Some(h) = self.inner.get(&key) {
            return Some(h.id());
        }
        self.load_or_get_file(ctx, &key, &path, TextureOptions::LINEAR_REPEAT)
    }

    /// 加载极光氛围叠加纹理（`tex-astral-aurora.webp`）。
    pub fn load_aurora_overlay(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
    ) -> Option<TextureId> {
        const KEY: &str = "v22_tex_astral_aurora";
        if let Some(h) = self.inner.get(KEY) {
            return Some(h.id());
        }
        let path = locator.resolve_aurora_texture()?;
        self.load_or_get_file(ctx, KEY, &path, TextureOptions::LINEAR)
    }

    /// 加载 Welcome Hero 艺术横幅（自动优先命中私享皮肤，否则优雅加载大肥鱼昼/夜默认 Hero）。
    pub fn load_welcome_hero(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        theme: ThemeId,
    ) -> Option<(TextureId, [usize; 2], bool)> {
        let (path, is_private) = locator.resolve_welcome_hero(theme)?;
        let key = format!(
            "v23_hero_{}_{}",
            if is_private { "priv" } else { "pub" },
            theme.as_str()
        );
        let (id, sz) = self.load_or_get_file_with_size(ctx, &key, &path, TextureOptions::LINEAR)?;
        Some((id, sz, is_private))
    }

    /// 加载公私双轨 Sprite Atlas 纹理与 UV 元数据（供 Welcome Hero、工作台页头与主题标签复用）。
    pub fn load_badge_atlas(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
    ) -> Option<(TextureId, Arc<SpriteAtlasMetadata>)> {
        let (img_path, meta_path, primary_id) = locator.resolve_badge_atlas()?;
        let cache_key = format!("v23_atlas_{}", img_path.to_string_lossy());
        let tex_id = self.load_or_get_file(ctx, &cache_key, &img_path, TextureOptions::LINEAR)?;

        if let Some((ref mk, ref arc)) = self.cached_atlas_meta {
            if mk == &cache_key {
                return Some((tex_id, Arc::clone(arc)));
            }
        }
        let raw = fs::read_to_string(&meta_path).ok()?;
        let mut parsed: SpriteAtlasMetadata =
            serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
        parsed.primary_core_badge_id = primary_id;
        let arc = Arc::new(parsed);
        self.cached_atlas_meta = Some((cache_key, Arc::clone(&arc)));
        Some((tex_id, arc))
    }

    /// 确保生成并缓存一张 128×128 轻量程序化高频微噪点纹理（用于宣纸纤维 / 星穹磨砂颗粒感）。
    pub fn ensure_procedural_grain(&mut self, ctx: &Context) -> TextureId {
        const GRAIN_KEY: &str = "v22_procedural_grain_128";
        if let Some(h) = self.inner.get(GRAIN_KEY) {
            return h.id();
        }
        let size = 128usize;
        let mut rgba = Vec::with_capacity(size * size * 4);
        for y in 0..size {
            for x in 0..size {
                let h = hash_2d(x as u32, y as u32);
                let v = 127 + ((h % 3) as u8);
                rgba.push(v);
                rgba.push(v);
                rgba.push(v);
                rgba.push(255);
            }
        }
        let img = ColorImage::from_rgba_unmultiplied([size, size], &rgba);
        let handle = ctx.load_texture(GRAIN_KEY, img, TextureOptions::LINEAR_REPEAT);
        let id = handle.id();
        self.grain_loaded = true;
        self.insert(GRAIN_KEY.to_string(), handle);
        id
    }

    pub fn clear(&mut self) {
        self.inner.clear();
        self.failed_keys.clear();
        self.edge_colors.clear();
        self.grain_loaded = false;
        self.cached_atlas_meta = None;
        self.inflight_thumbs.clear();
        self.inflight_full_gen.clear();
        self.latest_full_request_key = None;
        self.last_ready_p3r_full_key = None;
        self.pending_ready.clear();
        if let Some(dec) = &self.async_decoder {
            dec.latest_full_gen.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// 仅使 P3R 全尺寸壁纸纹理、失败标记和相关异步状态失效。
    pub fn clear_p3r_wallpaper_full_cache(&mut self) {
        const PREFIX: &str = "p3r_wp_full_";
        self.inner.remove_keys_with_prefix(PREFIX);
        self.failed_keys.retain(|key, _| !key.starts_with(PREFIX));
        self.edge_colors.retain(|key, _| !key.starts_with(PREFIX));
        self.inflight_full_gen
            .retain(|key, _| !key.starts_with(PREFIX));
        self.inflight_thumbs.retain(|key| !key.starts_with(PREFIX));
        if self
            .latest_full_request_key
            .as_deref()
            .is_some_and(|key| key.starts_with(PREFIX))
        {
            self.latest_full_request_key = None;
        }
        if self
            .last_ready_p3r_full_key
            .as_deref()
            .is_some_and(|key| key.starts_with(PREFIX))
        {
            self.last_ready_p3r_full_key = None;
        }
        if let Some(dec) = &self.async_decoder {
            dec.latest_full_gen.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// 全异步后台解码加载 P3R 高清壁纸并返回完整可视化元数据（含自动采样的边缘纯色 `edge_bg_color` 与实际竖图标记）：
    /// - 命中缓存 → O(1) 立即返回；
    /// - 未命中 → 向专用全图解码线程提交（自动缩放到最长边 <= 2560px，负空间竖图同步执行 3.2%/2.0% 平滑羽化与边缘中位采样）；
    /// - 解码期间自动返回上一张已就绪壁纸及其自身对应的 `edge_bg_color / is_portrait` 无缝托底，杜绝黑闪与横竖错配！
    pub fn load_p3r_wallpaper_full_with_meta(
        &mut self,
        ctx: &Context,
        entry: &P3rWallpaperEntry,
    ) -> Option<P3rWallpaperVisual> {
        if crate::theme::is_low_power_lite_mode() {
            return None;
        }
        let key = format!("p3r_wp_full_{}", entry.slug);
        if let Some(h) = self.inner.get(&key) {
            let tex_id = h.id();
            let size = h.size();
            let edge_bg_color = self.edge_colors.get(&key).copied();
            let is_portrait = entry.style == P3rWallpaperStyle::Portrait || size[1] > size[0];
            self.last_ready_p3r_full_key = Some(key.clone());
            self.latest_full_request_key = Some(key.clone());
            return Some(P3rWallpaperVisual {
                tex_id,
                size,
                edge_bg_color,
                is_portrait,
            });
        }
        if !self.failed_keys.contains_key(&key) {
            let already_latest_inflight = self.latest_full_request_key.as_deref()
                == Some(key.as_str())
                && self.inflight_full_gen.contains_key(&key);
            if !already_latest_inflight {
                let dec = self.ensure_async_decoder(ctx);
                let gen = dec.latest_full_gen.fetch_add(1, Ordering::AcqRel) + 1;
                let job = AsyncImageJob {
                    key: key.clone(),
                    path: entry.path.clone(),
                    max_edge: P3R_FULL_WALLPAPER_MAX_EDGE_PX.min(texture_limit(ctx)),
                    options: TextureOptions::LINEAR,
                    full_gen: gen,
                    feather_negative_space: entry.style == P3rWallpaperStyle::Portrait,
                };
                if dec.full_tx.send(job).is_ok() {
                    self.inflight_full_gen.insert(key.clone(), gen);
                    self.latest_full_request_key = Some(key.clone());
                }
            }
        }
        // 无缝过渡防黑闪：返回上一张已就绪壁纸及其真实对应的尺寸/边缘色/竖图属性托底
        if self.last_ready_p3r_full_key.as_deref() != Some(key.as_str())
            && (self.failed_keys.contains_key(&key) || self.latest_full_request_key.as_deref() != Some(key.as_str())) {
            self.last_ready_p3r_full_key = None;
        }
        if let Some(prev_key) = self.last_ready_p3r_full_key.clone() {
            if let Some(h) = self.inner.get(&prev_key) {
                let size = h.size();
                return Some(P3rWallpaperVisual {
                    tex_id: h.id(),
                    size,
                    edge_bg_color: self.edge_colors.get(&prev_key).copied(),
                    is_portrait: size[1] > size[0],
                });
            }
        }
        None
    }

    /// 全异步后台解码加载 P3R 高清壁纸进 LRU 纹理缓存（向后兼容接口，委托至 `load_p3r_wallpaper_full_with_meta`）。
    pub fn load_p3r_wallpaper_full(
        &mut self,
        ctx: &Context,
        entry: &P3rWallpaperEntry,
    ) -> Option<(TextureId, [usize; 2])> {
        self.load_p3r_wallpaper_full_with_meta(ctx, entry)
            .map(|v| (v.tex_id, v.size))
    }

    /// 全异步后台解码并缩放 P3R 壁纸缩略图进 LRU 纹理缓存（0ms 阻塞 UI 主线程，打开 18 张画廊丝滑 60fps）。
    pub fn load_p3r_wallpaper_thumbnail(
        &mut self,
        ctx: &Context,
        entry: &P3rWallpaperEntry,
        max_edge_px: u32,
    ) -> Option<(TextureId, [usize; 2])> {
        if crate::theme::is_low_power_lite_mode() {
            return None;
        }
        let clamped_edge = max_edge_px.clamp(96, 1024);
        let key = format!("p3r_wp_thumb_{}_{}", entry.slug, clamped_edge);
        self.request_gallery_thumb(ctx,key,||Some(entry.path.clone()),clamped_edge)
    }
}

#[inline]
fn hash_2d(x: u32, y: u32) -> u32 {
    let mut n = x
        .wrapping_mul(374_761_393)
        .wrapping_add(y.wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^ (n >> 16)
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.3 资产目录定位器（三级回退：私享 v23 -> 私享 v22 -> 公开大肥鱼 assets/v22）
// ═════════════════════════════════════════════════════════════════════════════

/// 自动发现 `assets/v22/` 公开资产目录、`src/web` 主题/立绘目录与可选私享 `agentsoul-v23-yanqing` / `v22-yanqing` 覆盖层的定位器。
#[derive(Debug, Clone, Default)]
pub struct V22AssetLocator {
    search_dirs: Vec<PathBuf>,
    fallback_dirs: Vec<PathBuf>,
    web_roots: Vec<PathBuf>,
    wallpaper_roots: Vec<PathBuf>,
    skin_override: Option<DiscoveredSkinOverride>,
}

#[allow(dead_code)]
impl V22AssetLocator {
    /// 通用运行时自动发现入口（从环境变量、`config.json` 与仓库相对目录动态探测，源码零硬编码个人路径）。
    pub fn discover(app_root: Option<&Path>) -> Self {
        let env_skin_dir = std::env::var("AGENT_SOUL_SKIN_ASSETS_DIR")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let env_soul_root = std::env::var("AGENT_SOUL_SOUL_ROOT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        Self::discover_with_options(app_root, env_skin_dir.as_deref(), env_soul_root.as_deref())
    }

    /// 可注入目录的显式构造入口（供主程序启动与单元测试精确验证公私切换逻辑）。
    pub fn discover_with_options(
        app_root: Option<&Path>,
        explicit_skin_dir: Option<&Path>,
        explicit_soul_root: Option<&Path>,
    ) -> Self {
        let mut search_dirs = Vec::new();
        let mut fallback_dirs = Vec::new();
        let mut web_roots = Vec::new();
        let mut wallpaper_roots = Vec::new();
        let mut config_candidates = Vec::new();
        let mut push_web_root = |p: PathBuf| {
            if p.is_dir() && !web_roots.contains(&p) {
                web_roots.push(p);
            }
        };
        let mut push_wallpaper_root = |p: PathBuf| {
            if !p.as_os_str().is_empty() && !wallpaper_roots.contains(&p) {
                wallpaper_roots.push(p);
            }
        };

        if let Some(env_dir) = std::env::var_os("AGENT_SOUL_P3R_WALLPAPERS_DIR") {
            push_wallpaper_root(PathBuf::from(env_dir));
        }
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            push_wallpaper_root(
                PathBuf::from(home)
                    .join("AgentSoulData")
                    .join("wallpapers")
                    .join("p3r-4k"),
            );
        }

        if let Some(root) = app_root {
            let code_dir = resolve_code_dir(root);
            search_dirs.push(
                code_dir
                    .join("native")
                    .join("agent-soul-desktop")
                    .join("assets")
                    .join("v22"),
            );
            search_dirs.push(code_dir.join("assets").join("v22"));
            search_dirs.push(code_dir.join("src").join("web").join("assets").join("v22"));
            fallback_dirs.push(code_dir.join("src").join("web").join("assets"));
            push_web_root(code_dir.join("src").join("web"));
            push_web_root(code_dir.clone());
            push_wallpaper_root(code_dir.join("wallpapers").join("p3r-4k"));
            push_wallpaper_root(root.join("wallpapers").join("p3r-4k"));
            config_candidates.push(code_dir.join("config.json"));
            config_candidates.push(code_dir.join("data").join("config.json"));
            if code_dir != root {
                search_dirs.push(
                    root.join("native")
                        .join("agent-soul-desktop")
                        .join("assets")
                        .join("v22"),
                );
                search_dirs.push(root.join("assets").join("v22"));
                search_dirs.push(root.join("src").join("web").join("assets").join("v22"));
                fallback_dirs.push(root.join("src").join("web").join("assets"));
                push_web_root(root.join("src").join("web"));
                config_candidates.push(root.join("config.json"));
                config_candidates.push(root.join("data").join("config.json"));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                search_dirs.push(dir.join("assets").join("v22"));
                fallback_dirs.push(dir.join("assets"));
                push_wallpaper_root(dir.join("wallpapers").join("p3r-4k"));
            }
            let mut cur = exe.parent();
            for _ in 0..5 {
                if let Some(dir) = cur {
                    let code_dir = resolve_code_dir(dir);
                    push_web_root(code_dir.join("src").join("web"));
                    push_web_root(dir.join("src").join("web"));
                    cur = dir.parent();
                } else {
                    break;
                }
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            search_dirs.push(cwd.join("assets").join("v22"));
            push_wallpaper_root(cwd.join("wallpapers").join("p3r-4k"));
            search_dirs.push(
                cwd.join("native")
                    .join("agent-soul-desktop")
                    .join("assets")
                    .join("v22"),
            );
            search_dirs.push(cwd.join("src").join("web").join("assets").join("v22"));
            fallback_dirs.push(cwd.join("src").join("web").join("assets"));
            let mut cur: Option<&Path> = Some(cwd.as_path());
            for _ in 0..4 {
                if let Some(dir) = cur {
                    push_web_root(dir.join("src").join("web"));
                    cur = dir.parent();
                } else {
                    break;
                }
            }
            config_candidates.push(cwd.join("config.json"));
        }

        // 动态探测可选私享皮肤清单：1) 显式环境变量/参数 -> 2) config.json -> 3) <soulRoot>/51-形象/皮肤资产/
        let mut skin_override = explicit_skin_dir.and_then(load_skin_manifest_with_v23_upgrade);
        let mut discovered_soul_root: Option<PathBuf> = explicit_soul_root.map(Path::to_path_buf);

        if skin_override.is_none() || discovered_soul_root.is_none() {
            for cfg_path in &config_candidates {
                if !cfg_path.is_file() {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(cfg_path) else {
                    continue;
                };
                let Ok(val) =
                    serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}'))
                else {
                    continue;
                };
                if skin_override.is_none() {
                    let cfg_skin = val
                        .get("skinAssetsDir")
                        .and_then(|v| v.as_str())
                        .or_else(|| {
                            val.get("skin")
                                .and_then(|s| s.get("assetsDir"))
                                .and_then(|v| v.as_str())
                        })
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if let Some(dir_str) = cfg_skin {
                        skin_override = load_skin_manifest_with_v23_upgrade(Path::new(dir_str));
                    }
                }
                if discovered_soul_root.is_none() {
                    let cfg_soul = val
                        .get("soul")
                        .and_then(|s| s.get("root"))
                        .and_then(|v| v.as_str())
                        .or_else(|| val.get("soulRoot").and_then(|v| v.as_str()))
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if let Some(root_str) = cfg_soul {
                        discovered_soul_root = Some(PathBuf::from(root_str));
                    }
                }
            }
        }

        // 若未显式配置 soulRoot，通过 app_root 相邻同级目录结构特征探测 `<sibling>/51-形象/皮肤资产`（源码零硬编码私密路径）
        if discovered_soul_root.is_none() {
            if let Some(root) = app_root {
                if let Some(workspace_parent) = root.parent() {
                    if let Ok(entries) = fs::read_dir(workspace_parent) {
                        for ent in entries.flatten() {
                            let cand = ent.path();
                            if cand.is_dir() && cand.join("51-形象").join("皮肤资产").is_dir()
                            {
                                discovered_soul_root = Some(cand);
                                break;
                            }
                        }
                    }
                }
            }
        }

        if skin_override.is_none() {
            if let Some(ref sroot) = discovered_soul_root {
                skin_override = scan_soul_root_skin_override(sroot);
            }
        }

        Self {
            search_dirs,
            fallback_dirs,
            web_roots,
            wallpaper_roots,
            skin_override,
        }
    }

    /// 供纯单元测试构造受控目录的定位器（不扫描宿主机 cwd / config）。
    #[cfg(test)]
    pub(crate) fn from_dirs_for_test(
        public_v22_dir: PathBuf,
        explicit_skin_dir: Option<&Path>,
        explicit_soul_root: Option<&Path>,
    ) -> Self {
        Self::from_dirs_and_wallpapers_for_test(
            public_v22_dir,
            Vec::new(),
            explicit_skin_dir,
            explicit_soul_root,
        )
    }

    /// 供纯单元测试构造同时可控 `assets/v22` 与 `wallpapers/p3r-4k` 根目录的定位器。
    #[cfg(test)]
    pub(crate) fn from_dirs_and_wallpapers_for_test(
        public_v22_dir: PathBuf,
        wallpaper_roots: Vec<PathBuf>,
        explicit_skin_dir: Option<&Path>,
        explicit_soul_root: Option<&Path>,
    ) -> Self {
        let skin_override = explicit_skin_dir
            .and_then(load_skin_manifest_with_v23_upgrade)
            .or_else(|| explicit_soul_root.and_then(scan_soul_root_skin_override));
        Self {
            search_dirs: vec![public_v22_dir],
            fallback_dirs: Vec::new(),
            web_roots: Vec::new(),
            wallpaper_roots,
            skin_override,
        }
    }

    /// 返回当前是否命中了可选私享定制皮肤覆盖包。
    pub fn has_private_skin(&self) -> bool {
        self.skin_override.is_some()
    }

    /// 返回当前生效皮肤的展示名（用于欢迎页与设置面板微标）。
    pub fn active_skin_display_name(&self) -> &str {
        self.skin_override
            .as_ref()
            .map(|s| s.manifest.display_name.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Abyssal Biolume · 公开默认大肥鱼套组")
    }

    /// 定位任意 `assets/v22/<rel_path>` 文件（支持子路径如 `themes/<slug>/backdrop-2k.webp`，缺失返回 `None`）。
    pub fn resolve_v22(&self, rel_path: &str) -> Option<PathBuf> {
        for dir in &self.search_dirs {
            if let Some(p) = resolve_safe_child(dir, rel_path) {
                return Some(p);
            }
        }
        None
    }

    /// 定位 `src/web/<rel_path>` 资产（如 `themes/<slug>/backdrop.webp` 或 `avatars/<slug>/base.png`）。
    pub fn resolve_web(&self, rel_path: &str) -> Option<PathBuf> {
        for dir in &self.web_roots {
            if let Some(p) = resolve_safe_child(dir, rel_path) {
                return Some(p);
            }
        }
        None
    }

    fn resolve_in_private_override(&self, rel_path: &str) -> Option<PathBuf> {
        let ov = self.skin_override.as_ref()?;
        resolve_safe_child(&ov.base_dir, rel_path).or_else(|| {
            ov.fallback_base_dir
                .as_deref()
                .and_then(|fb| resolve_safe_child(fb, rel_path))
        })
    }

    /// 定位第 13 旗舰主题（终末纪元 · `EndfieldIndustrial`）的 P3R 风格专属壁纸：
    /// 1) 首选：`assets/v22/endfield-p3r.{jpg,webp,png}`；
    /// 2) 备选：`wallpapers/p3r-4k/style2/endfield_p3r.{jpg,webp,png}`（及 `endfield_s2.*`）；
    /// 3) 均缺失时返回 `None`，由 `resolve_theme_backdrop` 优雅回退既有默认图/程序化工业坐标网底板，零 panic。
    pub fn resolve_endfield_p3r_wallpaper(&self) -> Option<PathBuf> {
        for cand in [
            "endfield-p3r.jpg",
            "endfield-p3r.webp",
            "endfield-p3r.png",
        ] {
            if let Some(p) = self.resolve_v22(cand) {
                return Some(p);
            }
        }
        for root in &self.wallpaper_roots {
            for rel in [
                "style2/endfield_p3r.jpg",
                "style2/endfield_p3r.webp",
                "style2/endfield_p3r.png",
                "style2/endfield_s2.jpg",
                "style2/endfield_s2.webp",
                "endfield_p3r.jpg",
            ] {
                if let Some(p) = resolve_safe_child(root, rel) {
                    return Some(p);
                }
            }
        }
        None
    }

    /// 定位八曜旗舰高清舞台背景图：
    /// 优先级：0) `EndfieldIndustrial` 终末纪元 · P3R 专属壁纸优先（`assets/v22/endfield-p3r.jpg` -> `wallpapers/p3r-4k/style2/endfield_p3r.jpg`）
    /// -> 1) 私享 `themes/<slug>/backdrop-2k.webp`（04 深海鲸歌与 11 星语猫娘除外）
    /// -> 2) 公版 `assets/v22/themes/<slug>/backdrop-2k.webp`
    /// -> 3) Web 主题目录 `src/web/themes/<slug>/backdrop.webp`
    /// -> 4) 公版 `assets/v22/bg-*-v22.webp` -> 5) 旧版兜底资产。
    pub fn resolve_theme_backdrop(&self, theme: ThemeId) -> Option<PathBuf> {
        if theme == ThemeId::EndfieldIndustrial {
            if let Some(p) = self.resolve_endfield_p3r_wallpaper() {
                return Some(p);
            }
        }
        let slug = theme.as_str();
        let theme_rel = theme.backdrop_filename();

        if !matches!(
            theme,
            ThemeId::AbyssalBiolume
                | ThemeId::GeminiStarcat
                | ThemeId::P3rReload
                | ThemeId::HorizonPorcelain
                | ThemeId::HorizonVoid
                | ThemeId::EndfieldIndustrial
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        ) {
            if let Some(ov) = &self.skin_override {
                if let Some(mapped) = ov.manifest.assets.stage_backgrounds.get(slug) {
                    if let Some(p) = self.resolve_in_private_override(mapped) {
                        return Some(p);
                    }
                }
                if let Some(p) = self.resolve_in_private_override(theme_rel) {
                    return Some(p);
                }
            }
        }

        if let Some(p) = self.resolve_v22(theme_rel) {
            return Some(p);
        }

        for web_cand in [
            format!("themes/{slug}/backdrop.webp"),
            format!("themes/{slug}/backdrop-2k.webp"),
            format!("themes/{slug}/backdrop.png"),
        ] {
            if let Some(p) = self.resolve_web(&web_cand) {
                return Some(p);
            }
        }

        for cand in theme.v22_shared_backdrop_candidates() {
            if let Some(p) = self.resolve_v22(cand) {
                return Some(p);
            }
        }

        let legacy = theme.legacy_backdrop_filename();
        if !legacy.is_empty() {
            for dir in &self.fallback_dirs {
                let p = dir.join(legacy);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }

    /// P3R 本地双画风包缺失时，按角色主题底图回退，再使用 Reload 通用底图。
    pub fn resolve_p3r_cast_backdrop(&self, cast_id: Option<&str>) -> Option<PathBuf> {
        if let Some(cast) = cast_id.and_then(normalize_p3r_cast_id) {
            let cast_rel = format!("themes/p3r-{cast}/backdrop.webp");
            if let Some(path) = self.resolve_web(&cast_rel) {
                return Some(path);
            }
        }
        self.resolve_web("themes/p3r-reload/backdrop.webp")
    }

    /// 解析主题背景并支持 P3R 按当前角色优先回退。
    pub fn resolve_theme_backdrop_for_cast(
        &self,
        theme: ThemeId,
        cast_id: Option<&str>,
    ) -> Option<PathBuf> {
        if theme == ThemeId::P3rReload {
            self.resolve_p3r_cast_backdrop(cast_id)
                .or_else(|| self.resolve_theme_backdrop(theme))
        } else {
            self.resolve_theme_backdrop(theme)
        }
    }

    /// 定位新目录规范主题舞台主立绘 (`portraits/<slug>.png`、`themes/<slug>/stage-mascot.{png,webp}` 或 `src/web/avatars/<slug>/base.png`)，返回 `(路径, 是否私享)`。
    pub fn resolve_theme_stage_mascot(&self, theme: ThemeId) -> Option<(PathBuf, bool)> {
        let slug = theme.as_str();
        let avatar_id = theme.avatar_id();
        let rel_png = theme.stage_mascot_relpath();
        let rel_webp = format!("themes/{slug}/stage-mascot.webp");
        let rel_mascot_png = format!("themes/{slug}/mascot.png");
        let rel_mascot_webp = format!("themes/{slug}/mascot.webp");
        let rel_portrait_png = format!("portraits/{slug}.png");
        let rel_portrait_webp = format!("portraits/{slug}.webp");

        // 04 深海鲸歌与 11 星语猫娘始终优先展示自身专属公开立绘，不走私享皮肤覆盖
        if !matches!(
            theme,
            ThemeId::AbyssalBiolume
                | ThemeId::GeminiStarcat
                | ThemeId::P3rReload
                | ThemeId::HorizonPorcelain
                | ThemeId::HorizonVoid
                | ThemeId::EndfieldIndustrial
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        ) {
            if let Some(ov) = &self.skin_override {
                if let Some(mapped) = ov
                    .manifest
                    .assets
                    .portraits
                    .get(slug)
                    .or_else(|| ov.manifest.assets.stage_mascots.get(slug))
                {
                    if let Some(p) = self.resolve_in_private_override(mapped) {
                        return Some((p, true));
                    }
                }
                for cand in [
                    rel_portrait_png.as_str(),
                    rel_portrait_webp.as_str(),
                    rel_png,
                    rel_webp.as_str(),
                ] {
                    if let Some(p) = self.resolve_in_private_override(cand) {
                        return Some((p, true));
                    }
                }
            }
        }

        for cand in [
            rel_png,
            rel_webp.as_str(),
            rel_mascot_png.as_str(),
            rel_mascot_webp.as_str(),
            rel_portrait_png.as_str(),
            rel_portrait_webp.as_str(),
        ] {
            if let Some(p) = self.resolve_v22(cand) {
                return Some((p, false));
            }
        }

        for web_cand in [
            format!("avatars/{avatar_id}/base.png"),
            format!("avatars/{slug}/base.png"),
            format!("themes/{slug}/stage-mascot.png"),
            format!("themes/{slug}/mascot.png"),
        ] {
            if let Some(p) = self.resolve_web(&web_cand) {
                return Some((p, false));
            }
        }

        for fallback in [
            "themes/abyssal-biolume/stage-mascot.png",
            "themes/abyssal-biolume/stage-mascot.webp",
        ] {
            if let Some(p) = self.resolve_v22(fallback) {
                return Some((p, false));
            }
        }
        None
    }

    /// 收集供 `StageController::load_for_theme_slug` 按优先级探测 `.microrig` / `.avloop` / `portraits` / `stage-mascot` 的有序根目录。
    pub fn collect_stage_roots_for_theme(&self, theme: ThemeId) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        let mut push_unique = |p: PathBuf| {
            if p.is_dir() && !roots.contains(&p) {
                roots.push(p);
            }
        };
        let slug = theme.as_str();
        if !matches!(
            theme,
            ThemeId::AbyssalBiolume
                | ThemeId::GeminiStarcat
                | ThemeId::P3rReload
                | ThemeId::HorizonPorcelain
                | ThemeId::HorizonVoid
                | ThemeId::EndfieldIndustrial
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        ) {
            if let Some(ov) = &self.skin_override {
                push_unique(ov.base_dir.clone());
                push_unique(ov.base_dir.join("themes").join(slug));
                if let Some(fb) = &ov.fallback_base_dir {
                    push_unique(fb.clone());
                    push_unique(fb.join("themes").join(slug));
                }
            }
        }
        for dir in &self.search_dirs {
            push_unique(dir.join("themes").join(slug));
            push_unique(dir.clone());
            push_unique(dir.join("themes").join("abyssal-biolume"));
        }
        for web in &self.web_roots {
            push_unique(web.join("themes").join(slug));
            push_unique(web.join("avatars").join(theme.avatar_id()));
        }
        roots
    }

    /// 定位无缝微肌理文件（宣纸 / 墨曜颗粒 / 碳黑磨砂）。
    pub fn resolve_micro_texture(&self, theme: ThemeId) -> Option<PathBuf> {
        match theme {
            ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
            | ThemeId::WeaveLinenDay | ThemeId::WeaveIndigoNight => {
                ["tex-xuan-paper.png", "tex-xuan-paper.webp"].iter()
                    .find_map(|name| self.resolve_v22(name))
            }
            _ => None,
        }
    }

    /// 定位极光氛围叠加图（`tex-astral-aurora.webp`）。
    pub fn resolve_aurora_texture(&self) -> Option<PathBuf> {
        self.resolve_v22("tex-astral-aurora.webp")
    }

    /// 定位 Welcome Hero 艺术横幅：
    /// - `ThemeId::TideLetterR2` 专属 `tide-r2/tide_08_1672x941.webp` 优先且绝不被本机私享皮肤劫持；
    /// - 其余允许覆写的主题若命中私享皮肤清单则优先覆盖，否则回退公开默认「大肥鱼」昼/夜双版。
    pub fn resolve_welcome_hero(&self, theme: ThemeId) -> Option<(PathBuf, bool)> {
        if theme == ThemeId::TideLetterR2 {
            for v22_dir in &self.search_dirs {
                let Some(asset_root) = v22_dir.parent() else {
                    continue;
                };
                let tide_hero = asset_root.join("tide-r2").join("tide_08_1672x941.webp");
                if tide_hero.is_file() {
                    return Some((tide_hero, false));
                }
            }
            let public_name = if theme.is_light() {
                "hero-welcome-whale-celadon-v22.webp"
            } else {
                "hero-welcome-whale-night-v22.webp"
            };
            return self.resolve_v22(public_name).map(|p| (p, false));
        }
        let slug = theme.as_str();
        let legacy_key = match theme {
            ThemeId::AbyssalBiolume => "deep-whale",
            ThemeId::ObsidianPrism | ThemeId::P3rReload | ThemeId::EndfieldIndustrial => {
                "kinetic-monolith"
            }
            ThemeId::SpatialAstralStudy
            | ThemeId::AstrolabeLattice
            | ThemeId::GoldenDuskStudy
            | ThemeId::GeminiStarcat
            | ThemeId::IonTide
            | ThemeId::HorizonVoid
            | ThemeId::WeaveIndigoNight => "astral-study",
            ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::HorizonPorcelain
            | ThemeId::TideLetterR2
            | ThemeId::WeaveLinenDay => "celadon-editorial",
        };
        if !matches!(
            theme,
            ThemeId::AbyssalBiolume
                | ThemeId::GeminiStarcat
                | ThemeId::P3rReload
                | ThemeId::HorizonPorcelain
                | ThemeId::HorizonVoid
                | ThemeId::TideLetterR2
                | ThemeId::EndfieldIndustrial
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        ) {
            if let Some(ov) = &self.skin_override {
                let fallback_key = if theme.is_light() {
                    "celadon-editorial"
                } else {
                    "astral-study"
                };
                let rel = ov
                    .manifest
                    .assets
                    .welcome_heroes
                    .get(slug)
                    .or_else(|| ov.manifest.assets.welcome_heroes.get(legacy_key))
                    .or_else(|| ov.manifest.assets.welcome_heroes.get(fallback_key));
                if let Some(rel_name) = rel {
                    if let Some(p) = self.resolve_in_private_override(rel_name) {
                        return Some((p, true));
                    }
                }
            }
        }
        let public_name = if theme.is_light() {
            "hero-welcome-whale-celadon-v22.webp"
        } else {
            "hero-welcome-whale-night-v22.webp"
        };
        self.resolve_v22(public_name).map(|p| (p, false))
    }

    /// 定位材质徽章 Sprite Atlas：`(图片路径, JSON 元数据路径, 主核心徽章 ID)`。
    pub fn resolve_badge_atlas(&self) -> Option<(PathBuf, PathBuf, Option<String>)> {
        if let Some(ov) = &self.skin_override {
            if let Some(atlas) = &ov.manifest.assets.badge_atlas {
                if let (Some(img), Some(meta)) = (
                    self.resolve_in_private_override(&atlas.image),
                    self.resolve_in_private_override(&atlas.metadata),
                ) {
                    return Some((img, meta, atlas.primary_core_badge_id.clone()));
                }
            }
            // 兼容 v23 目录未重复放置图集、自动回退同级 v22 图集
            for (img_rel, meta_rel) in [
                ("atlas-badges-v23.png", "atlas-badges-v23.json"),
                ("atlas-badges-v22.png", "atlas-badges-v22.json"),
            ] {
                if let (Some(img), Some(meta)) = (
                    self.resolve_in_private_override(img_rel),
                    self.resolve_in_private_override(meta_rel),
                ) {
                    return Some((img, meta, Some("crystal_butterfly".to_string())));
                }
            }
        }
        let img = self.resolve_v22("atlas-badges-whale-v22.png")?;
        let meta = self.resolve_v22("atlas-badges-whale-v22.json")?;
        Some((img, meta, Some("whale_core".to_string())))
    }

    /// 定位品牌应用图标（默认 256px / 64px，优先私享皮肤 `agentsoul-{size}.png` 覆盖，否则公开大肥鱼图标）。
    pub fn resolve_app_icon(&self, size: u32) -> Option<(PathBuf, bool)> {
        let size_key = size.to_string();
        if let Some(ov) = &self.skin_override {
            if let Some(icon) = &ov.manifest.assets.app_icon {
                if let Some(rel) = icon.sizes.get(&size_key) {
                    if let Some(p) = self.resolve_in_private_override(rel) {
                        return Some((p, true));
                    }
                }
            }
            let direct_rel = format!("agentsoul-{size}.png");
            if let Some(p) = self.resolve_in_private_override(&direct_rel) {
                return Some((p, true));
            }
        }
        let pub_name = if size <= 64 {
            "agentsoul-whale-64.png"
        } else {
            "agentsoul-whale-256.png"
        };
        self.resolve_v22(pub_name).map(|p| (p, false))
    }
}

/// 防止 manifest 相对路径逃逸出资产目录，只允许安全子路径存在文件。
fn resolve_safe_child(base_dir: &Path, rel: &str) -> Option<PathBuf> {
    let clean = rel.trim();
    if clean.is_empty() || clean.contains("..") || Path::new(clean).is_absolute() {
        return None;
    }
    let full = base_dir.join(clean);
    if full.is_file() {
        Some(full)
    } else {
        None
    }
}

fn replace_v22_with_v23_segment(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let idx = lower.find("v22")?;
    let mut out = String::with_capacity(name.len());
    out.push_str(&name[..idx]);
    out.push_str("v23");
    out.push_str(&name[idx + 3..]);
    Some(out)
}

/// 当显式目录或外部 `config.json` 的 `skinAssetsDir` 仍指着旧版 `*-v22-*`（如 `agentsoul-v22-yanqing`）
/// 且同父目录下存在对应 `*-v23-*`（含 `skin-assets-manifest.json`）时，自动优先升级探测 v23 目录，
/// 并将原 v22 目录挂载为 `fallback_base_dir`，彻底杜绝旧配置回退！
fn load_skin_manifest_with_v23_upgrade(path: &Path) -> Option<DiscoveredSkinOverride> {
    let dir_path = if path.is_file() { path.parent()? } else { path };
    if let (Some(parent), Some(fname)) = (
        dir_path.parent(),
        dir_path.file_name().and_then(|s| s.to_str()),
    ) {
        if let Some(upgraded_name) = replace_v22_with_v23_segment(fname) {
            let upgraded_dir = parent.join(&upgraded_name);
            let has_manifest = upgraded_dir.join("skin-assets-manifest.json").is_file();
            let has_v23_bundle = has_manifest
                || upgraded_dir.join("microrig").is_dir()
                || upgraded_dir.join("themes").is_dir();
            if upgraded_dir.is_dir() && has_v23_bundle {
                if let Some(mut v23_ov) = load_skin_manifest_from_path(&upgraded_dir) {
                    if v23_ov.fallback_base_dir.is_none() && dir_path.is_dir() {
                        v23_ov.fallback_base_dir = Some(dir_path.to_path_buf());
                    }
                    return Some(v23_ov);
                }
            }
        }
    }
    load_skin_manifest_from_path(path)
}

fn load_skin_manifest_from_path(path: &Path) -> Option<DiscoveredSkinOverride> {
    let (manifest_file, base_dir) = if path.is_file() {
        (path.to_path_buf(), path.parent()?.to_path_buf())
    } else if path.is_dir() {
        let f = path.join("skin-assets-manifest.json");
        if f.is_file() {
            (f, path.to_path_buf())
        } else if path.join("themes").is_dir()
            || path.join("microrig").is_dir()
            || path.join("portraits").is_dir()
            || path.join("agentsoul-64.png").is_file()
        {
            // 支持纯目录约定的 v23 皮肤资产包（即使尚未生成 manifest JSON 也可直接识别）
            return Some(DiscoveredSkinOverride {
                base_dir: path.to_path_buf(),
                fallback_base_dir: None,
                manifest: SkinAssetsManifest {
                    schema: "agentsoul.skin-assets-manifest.v2.3".to_string(),
                    skin_id: path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("private-v23")
                        .to_string(),
                    display_name: "Private Custom Skin v2.3".to_string(),
                    priority: 200,
                    ..Default::default()
                },
            });
        } else {
            return None;
        }
    } else {
        return None;
    };

    let raw = fs::read_to_string(&manifest_file).ok()?;
    let manifest: SkinAssetsManifest =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    if manifest.skin_id.trim().is_empty()
        && manifest.assets.welcome_heroes.is_empty()
        && manifest.assets.stage_backgrounds.is_empty()
    {
        return None;
    }
    Some(DiscoveredSkinOverride {
        base_dir,
        fallback_base_dir: None,
        manifest,
    })
}

/// 动态扫描 `<soulRoot>/51-形象/皮肤资产/`：
/// 优先选中 `agentsoul-v23-*`（或最高 `priority` 包），并自动将次优包（如 `agentsoul-v22-*`）挂载为 `fallback_base_dir`！
fn scan_soul_root_skin_override(soul_root: &Path) -> Option<DiscoveredSkinOverride> {
    let skins_root = soul_root.join("51-形象").join("皮肤资产");
    let entries = fs::read_dir(&skins_root).ok()?;
    let mut candidates: Vec<(i32, bool, DiscoveredSkinOverride)> = Vec::new();

    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_dir() {
            continue;
        }
        let dir_name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if dir_name == "ui-concepts-10" {
            continue;
        }
        if let Some(cand) = load_skin_manifest_from_path(&p) {
            let is_v23 = dir_name.contains("v23") || cand.manifest.skin_id.contains("v23");
            let eff_prio = if is_v23 {
                cand.manifest.priority.max(200)
            } else {
                cand.manifest.priority
            };
            candidates.push((eff_prio, is_v23, cand));
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut iter = candidates.into_iter();
    let (_, _, mut primary) = iter.next()?;
    if let Some((_, _, secondary)) = iter.next() {
        primary.fallback_base_dir = Some(secondary.base_dir);
    }
    Some(primary)
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.6 P3R 九角色 18 张高清双画风壁纸智能发现器 (P3rWallpaperCatalog)
// ═════════════════════════════════════════════════════════════════════════════

/// P3R 高清壁纸双画风枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum P3rWallpaperStyle {
    /// 负空间立绘 (1600×2400，slug 后缀 `_s1`)
    Portrait,
    /// 16:9 总攻击壁纸 (3200×1800，slug 后缀 `_s2`)
    AllOut,
}

#[allow(dead_code)]
impl P3rWallpaperStyle {
    #[inline]
    pub fn slug_suffix(self) -> &'static str {
        match self {
            Self::Portrait => "s1",
            Self::AllOut => "s2",
        }
    }

    #[inline]
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Portrait => "负空间立绘",
            Self::AllOut => "16:9 总攻击 · 3200×1800",
        }
    }
}

/// 九位 AI 角色静态元数据定义。
#[derive(Debug, Clone, Copy)]
pub struct P3rCharacterSpec {
    pub order: u8,
    pub id: &'static str,
    pub display_name_zh: &'static str,
    pub short_name_zh: &'static str,
    pub accent_rgb: [u8; 3],
    pub match_keywords: &'static [&'static str],
}

pub const P3R_CHARACTER_SPECS: [P3rCharacterSpec; 9] = [
    P3rCharacterSpec {
        order: 1,
        id: "gemini",
        display_name_zh: "Gemini 哈基米",
        short_name_zh: "哈基米",
        accent_rgb: [0x49, 0xE6, 0xFF],
        match_keywords: &["gemini", "哈基米", "hajimi"],
    },
    P3rCharacterSpec {
        order: 2,
        id: "deepseek",
        display_name_zh: "DeepSeek 鲸禾",
        short_name_zh: "鲸禾",
        accent_rgb: [0x38, 0xBD, 0xF8],
        match_keywords: &["deepseek", "鲸禾", "jinghe", "whale"],
    },
    P3rCharacterSpec {
        order: 3,
        id: "chatgpt",
        display_name_zh: "ChatGPT 白龙",
        short_name_zh: "白龙",
        accent_rgb: [0x3B, 0xE8, 0xB0],
        match_keywords: &["chatgpt", "gpt", "白龙", "bailong"],
    },
    P3rCharacterSpec {
        order: 4,
        id: "claude",
        display_name_zh: "Claude 小C",
        short_name_zh: "小C",
        accent_rgb: [0xF5, 0x9E, 0x0B],
        match_keywords: &["claude", "小c", "xiaoc"],
    },
    P3rCharacterSpec {
        order: 5,
        id: "kimi",
        display_name_zh: "Kimi",
        short_name_zh: "Kimi",
        accent_rgb: [0x9A, 0x85, 0xFF],
        match_keywords: &["kimi"],
    },
    P3rCharacterSpec {
        order: 6,
        id: "qwen",
        display_name_zh: "Qwen 千问",
        short_name_zh: "千问",
        accent_rgb: [0x63, 0x66, 0xF1],
        match_keywords: &["qwen", "千问", "qianwen"],
    },
    P3rCharacterSpec {
        order: 7,
        id: "minimax",
        display_name_zh: "MiniMax 海螺娘",
        short_name_zh: "海螺娘",
        accent_rgb: [0xF4, 0x72, 0xB6],
        match_keywords: &["minimax", "海螺", "hailuo"],
    },
    P3rCharacterSpec {
        order: 8,
        id: "grok",
        display_name_zh: "Grok Ani",
        short_name_zh: "Ani",
        accent_rgb: [0xE1, 0x1D, 0x48],
        match_keywords: &["grok", "_ani", "ani_"],
    },
    P3rCharacterSpec {
        order: 9,
        id: "glm",
        display_name_zh: "GLM 青鸾",
        short_name_zh: "青鸾",
        accent_rgb: [0x2D, 0xD4, 0xBF],
        match_keywords: &["glm", "青鸾", "qingluan"],
    },
];

/// 第 13 旗舰主题 · 终末纪元 · P3R 专属壁纸识别元数据（独立于九角色 `P3R_CHARACTER_SPECS` 以保持 9 人索引兼容）。
pub const P3R_ENDFIELD_SPEC: P3rCharacterSpec = P3rCharacterSpec {
    order: 10,
    id: "endfield",
    display_name_zh: "终末纪元 · P3R",
    short_name_zh: "终末",
    accent_rgb: [0xF5, 0xD8, 0x00],
    match_keywords: &["endfield", "endfield_p3r", "endfield-p3r"],
};

/// 终末纪元 · P3R 专属壁纸规范 slug。
pub const P3R_ENDFIELD_SLUG: &str = "endfield_s2";

/// 单张已发现的 P3R 高清壁纸条目（仅保存轻量路径元数据，按需延迟加载纹理）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P3rWallpaperEntry {
    /// 规范 slug（如 `"deepseek_s2"`、`"gemini_s1"`），可直接写入 `ThemeOverrides::p3r_wallpaper_slug`。
    pub slug: String,
    pub character_order: u8,
    pub character_id: &'static str,
    pub character_name_zh: &'static str,
    pub short_name_zh: &'static str,
    pub accent_rgb: [u8; 3],
    pub style: P3rWallpaperStyle,
    pub path: PathBuf,
    pub file_size_bytes: u64,
}

/// P3R 九角色 18 张高清壁纸动态扫描目录（零启动解码、零用户名硬编码）。
#[derive(Debug, Clone, Default)]
pub struct P3rWallpaperCatalog {
    root_dir: Option<PathBuf>,
    entries: Vec<P3rWallpaperEntry>,
}

#[allow(dead_code)]
impl P3rWallpaperCatalog {
    /// 运行时自动探测候选壁纸目录：
    /// 1) `AGENT_SOUL_P3R_WALLPAPERS_DIR` 环境变量；
    /// 2) `<exe_dir>\wallpapers\p3r-4k`（便携包/同目录免配置即刻命中）；
    /// 3) `%USERPROFILE%\AgentSoulData\wallpapers\p3r-4k`（Unix 回退 `$HOME/AgentSoulData/wallpapers/p3r-4k`）；
    /// 4) `<app_root>\wallpapers\p3r-4k` 与 `<app_root>\themes\p3r-reload\wallpapers`。
    pub fn discover() -> Self {
        let mut roots = Vec::new();
        if let Some(env_dir) = std::env::var_os("AGENT_SOUL_P3R_WALLPAPERS_DIR") {
            let p = PathBuf::from(env_dir);
            if !p.as_os_str().is_empty() {
                roots.push(p);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                roots.push(exe_dir.join("wallpapers").join("p3r-4k"));
            }
        }
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            roots.push(
                PathBuf::from(home)
                    .join("AgentSoulData")
                    .join("wallpapers")
                    .join("p3r-4k"),
            );
        }
        if let Some(app_root) = discover_app_root() {
            roots.push(app_root.join("wallpapers").join("p3r-4k"));
            let code_dir = resolve_code_dir(&app_root);
            roots.push(
                code_dir
                    .join("themes")
                    .join("p3r-reload")
                    .join("wallpapers"),
            );
        }
        let mut catalog = Self::discover_in_dirs(&roots);
        if catalog.find_by_slug(P3R_ENDFIELD_SLUG).is_none() {
            let locator = V22AssetLocator::discover(None);
            if let Some(path) = locator.resolve_endfield_p3r_wallpaper() {
                if let Some(entry) = classify_p3r_wallpaper_file(&path) {
                    catalog.entries.push(entry);
                }
            }
        }
        // 若 `wallpapers/p3r-4k` 未含 `endfield_s2`，补充探测 `assets/v22/endfield-p3r.*`
        if catalog.find_by_slug(P3R_ENDFIELD_SLUG).is_none() {
            let mut v22_cands: Vec<PathBuf> = Vec::new();
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    v22_cands.push(dir.join("assets").join("v22"));
                }
            }
            if let Some(app_root) = discover_app_root() {
                let code_dir = resolve_code_dir(&app_root);
                v22_cands.push(app_root.join("assets").join("v22"));
                v22_cands.push(
                    code_dir
                        .join("native")
                        .join("agent-soul-desktop")
                        .join("assets")
                        .join("v22"),
                );
                v22_cands.push(code_dir.join("assets").join("v22"));
            }
            if let Ok(cwd) = std::env::current_dir() {
                v22_cands.push(cwd.join("assets").join("v22"));
                v22_cands.push(
                    cwd.join("native")
                        .join("agent-soul-desktop")
                        .join("assets")
                        .join("v22"),
                );
            }
            'outer: for dir in v22_cands {
                for fname in [
                    "endfield-p3r.jpg",
                    "endfield-p3r.webp",
                    "endfield-p3r.png",
                ] {
                    let cand = dir.join(fname);
                    if cand.is_file() {
                        if let Some(entry) = classify_p3r_wallpaper_file(&cand) {
                            catalog.entries.push(entry);
                            break 'outer;
                        }
                    }
                }
            }
        }
        catalog
    }

    /// 在指定目录列表中递归扫描（深度上限 3 层）并识别 P3R 9 角色 × 2 画风壁纸。
    pub fn discover_in_dirs(candidate_roots: &[PathBuf]) -> Self {
        let mut entries: Vec<P3rWallpaperEntry> = Vec::new();
        let mut seen_slugs: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut primary_root: Option<PathBuf> = None;

        for root in candidate_roots {
            if !root.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            collect_image_files_recursive(root, 3, &mut files);
            files.sort();
            let before = entries.len();
            for path in files {
                let Some(entry) = classify_p3r_wallpaper_file(&path) else {
                    continue;
                };
                if seen_slugs.insert(entry.slug.clone()) {
                    entries.push(entry);
                }
            }
            if entries.len() > before && primary_root.is_none() {
                primary_root = Some(root.clone());
            }
        }

        // 确定性排序：按 1..9 角色顺序，同角色先 16:9 总攻击 (_s2) 后负空间立绘 (_s1)
        entries.sort_by_key(|e| {
            let style_rank = match e.style {
                P3rWallpaperStyle::AllOut => 0u8,
                P3rWallpaperStyle::Portrait => 1u8,
            };
            (e.character_order, style_rank, e.slug.clone())
        });

        Self {
            root_dir: primary_root,
            entries,
        }
    }

    #[inline]
    pub fn root_dir(&self) -> Option<&Path> {
        self.root_dir.as_deref()
    }

    #[inline]
    pub fn entries(&self) -> &[P3rWallpaperEntry] {
        &self.entries
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 按规范 slug 查找壁纸（不区分大小写，支持 `"deepseek_s2"` / `"deepseek"` 简写回退）。
    pub fn find_by_slug(&self, slug: &str) -> Option<&P3rWallpaperEntry> {
        let q = slug.trim().to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .find(|e| e.slug.eq_ignore_ascii_case(&q))
            .or_else(|| {
                // 若只传入角色名（如 "deepseek"），优先命中 16:9 总攻击壁纸
                self.entries
                    .iter()
                    .find(|e| e.character_id == q && e.style == P3rWallpaperStyle::AllOut)
                    .or_else(|| self.entries.iter().find(|e| e.character_id == q))
            })
    }

    /// 过滤指定画风的全部壁纸（9 张负空间立绘或 9 张 16:9 总攻击壁纸）。
    pub fn entries_for_style(&self, style: P3rWallpaperStyle) -> Vec<&P3rWallpaperEntry> {
        self.entries.iter().filter(|e| e.style == style).collect()
    }

    /// 过滤指定角色的双画风壁纸。
    pub fn entries_for_character(&self, character_id: &str) -> Vec<&P3rWallpaperEntry> {
        let q = character_id.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|e| e.character_id == q)
            .collect()
    }

    /// 返回终末纪元 · P3R 专属壁纸（若已在本地壁纸目录或 `assets/v22/` 中就绪）。
    pub fn find_endfield_p3r(&self) -> Option<&P3rWallpaperEntry> {
        self.find_by_slug(P3R_ENDFIELD_SLUG)
            .or_else(|| self.find_by_slug("endfield"))
    }

    /// 返回默认推荐壁纸（优先 DeepSeek 鲸禾 16:9 总攻击 `"deepseek_s2"`，否则任意首张 16:9，否则首张）。
    pub fn default_allout_or_first(&self) -> Option<&P3rWallpaperEntry> {
        self.find_by_slug("deepseek_s2")
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|e| e.style == P3rWallpaperStyle::AllOut)
            })
            .or_else(|| self.entries.first())
    }
}

fn collect_image_files_recursive(dir: &Path, depth_left: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            if depth_left > 0 {
                collect_image_files_recursive(&p, depth_left - 1, out);
            }
        } else if p.is_file() {
            let is_img = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|ext| {
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "png" | "webp" | "jpg" | "jpeg"
                    )
                })
                .unwrap_or(false);
            if is_img {
                out.push(p);
            }
        }
    }
}

fn classify_p3r_wallpaper_file(path: &Path) -> Option<P3rWallpaperEntry> {
    let fname = path.file_name()?.to_str()?;
    let fname_lower = fname.to_ascii_lowercase();
    let parent_lower = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let spec = P3R_CHARACTER_SPECS
        .iter()
        .find(|spec| {
            spec.match_keywords
                .iter()
                .any(|kw| fname_lower.contains(kw))
        })
        .or_else(|| {
            P3R_ENDFIELD_SPEC
                .match_keywords
                .iter()
                .any(|kw| fname_lower.contains(kw))
                .then_some(&P3R_ENDFIELD_SPEC)
        })?;

    let is_allout = fname_lower.contains("总攻击")
        || fname_lower.contains("allout")
        || fname_lower.contains("all_out")
        || fname_lower.contains("3840x2160")
        || fname_lower.contains("_s2")
        || fname_lower.contains("-s2")
        || parent_lower.contains("总攻击")
        || parent_lower.contains("style2")
        || parent_lower.contains("3840x2160")
        || parent_lower.contains("16比9");

    let is_portrait = fname_lower.contains("初始立绘")
        || fname_lower.contains("立绘")
        || fname_lower.contains("portrait")
        || fname_lower.contains("2160x3240")
        || fname_lower.contains("_s1")
        || fname_lower.contains("-s1")
        || parent_lower.contains("立绘")
        || parent_lower.contains("style1")
        || parent_lower.contains("2160x3240");

    let style = if is_allout {
        P3rWallpaperStyle::AllOut
    } else if is_portrait {
        P3rWallpaperStyle::Portrait
    } else {
        P3rWallpaperStyle::AllOut
    };

    let slug = format!("{}_{}", spec.id, style.slug_suffix());
    let file_size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    Some(P3rWallpaperEntry {
        slug,
        character_order: spec.order,
        character_id: spec.id,
        character_name_zh: spec.display_name_zh,
        short_name_zh: spec.short_name_zh,
        accent_rgb: spec.accent_rgb,
        style,
        path: path.to_path_buf(),
        file_size_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn texture_limit_preserves_ratio_and_small_images() {
        for (w,h,edge,expected) in [(300,150,128,(128,64)),(120,240,128,(64,128)),(65,34,512,(65,34))] {
            let raw=image::DynamicImage::new_rgba8(w,h);
            let fitted=fit_surface_image(raw,edge);
            assert_eq!(fitted.dimensions(),expected);
        }
    }

    #[test]
    fn real_ion_background_can_upload_on_a_2048_renderer() {
        let _lock=crate::theme::TEST_GLOBAL_THEME_LOCK.lock().unwrap_or_else(|x|x.into_inner());
        let old=crate::theme::is_low_power_lite_mode();
        crate::theme::set_low_power_lite_mode(false);
        let ctx=Context::default();
        let mut cache=TextureLruCache::new();
        let locator=V22AssetLocator::discover_with_options(None,None,None);
        let mut output=None;
        let _=ctx.run(egui::RawInput{max_texture_side:Some(2048),..Default::default()},|ctx|{
            output=cache.load_theme_backdrop(ctx,&locator,ThemeId::IonTide);
        });
        crate::theme::set_low_power_lite_mode(old);
        let (_,dims)=output.expect("embedded wallpaper");
        assert!(dims[0]>0&&dims[1]>0&&dims[0]<=2048&&dims[1]<=2048);
        assert_eq!(cache.total_bytes(),dims[0]*dims[1]*4);
    }

    #[test]
    fn p2_01_clears_only_p3r_full_wallpaper_cache_and_failures() {
        let ctx = Context::default();
        let mut cache = TextureLruCache::new();
        for key in ["p3r_wp_full_gpt_allout", "theme_backdrop_unrelated"] {
            let handle = ctx.load_texture(
                key,
                ColorImage::new([2, 2], Color32::WHITE),
                TextureOptions::LINEAR,
            );
            cache.insert(key.to_string(), handle);
        }
        cache
            .failed_keys
            .insert("p3r_wp_full_broken".to_string(), 1);
        cache
            .failed_keys
            .insert("theme_backdrop_failed".to_string(), 1);
        cache
            .edge_colors
            .insert("p3r_wp_full_gpt_allout".to_string(), Color32::BLACK);
        cache.last_ready_p3r_full_key = Some("p3r_wp_full_gpt_allout".to_string());
        cache.latest_full_request_key = Some("p3r_wp_full_broken".to_string());

        cache.clear_p3r_wallpaper_full_cache();

        assert!(!cache.inner.contains("p3r_wp_full_gpt_allout"));
        assert!(cache.inner.contains("theme_backdrop_unrelated"));
        assert!(!cache.failed_keys.contains_key("p3r_wp_full_broken"));
        assert!(cache.failed_keys.contains_key("theme_backdrop_failed"));
        assert!(!cache.edge_colors.contains_key("p3r_wp_full_gpt_allout"));
        assert!(cache.last_ready_p3r_full_key.is_none());
        assert!(cache.latest_full_request_key.is_none());
    }

    #[test]
    fn rounded_image_mesh_vertex_count_and_uv_bounds() {
        let rect = Rect::from_min_size(pos2(20.0, 40.0), vec2(160.0, 100.0));
        let uv = Rect::from_min_max(pos2(0.1, 0.2), pos2(0.9, 0.8));
        let mesh = build_rounded_image_mesh(rect, TextureId::default(), uv, 12.0, Color32::WHITE);

        let expected_verts = 1 + 4 * (ROUNDED_IMAGE_CORNER_SEGMENTS + 1);
        assert_eq!(mesh.vertices.len(), expected_verts);
        assert_eq!(
            mesh.indices.len(),
            3 * 4 * (ROUNDED_IMAGE_CORNER_SEGMENTS + 1)
        );

        for v in &mesh.vertices {
            assert!(v.pos.x >= rect.left() - 0.01 && v.pos.x <= rect.right() + 0.01);
            assert!(v.pos.y >= rect.top() - 0.01 && v.pos.y <= rect.bottom() + 0.01);
            assert!(v.uv.x >= uv.left() - 1e-5 && v.uv.x <= uv.right() + 1e-5);
            assert!(v.uv.y >= uv.top() - 1e-5 && v.uv.y <= uv.bottom() + 1e-5);
        }
    }

    #[test]
    fn rounded_image_mesh_zero_rounding_falls_back_to_quad() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 64.0));
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let mesh = build_rounded_image_mesh(rect, TextureId::default(), uv, 0.0, Color32::WHITE);
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices.len(), 6);
    }

    #[test]
    fn lru_budget_cache_evicts_oldest_frame_entries() {
        let mut cache = LruBudgetCache::with_budget_bytes(3000);
        cache.begin_frame();
        cache.insert("tex_a".into(), 1u32, 1200);
        cache.begin_frame();
        cache.insert("tex_b".into(), 2u32, 1200);
        cache.begin_frame();
        assert_eq!(cache.get("tex_a"), Some(&1u32));

        cache.begin_frame();
        let evicted = cache.insert("tex_c".into(), 3u32, 1200);
        assert_eq!(evicted, 1);
        assert!(!cache.contains("tex_b"));
        assert!(cache.contains("tex_a"));
        assert!(cache.contains("tex_c"));
        assert!(cache.total_bytes() <= cache.max_bytes());
        assert_eq!(DEFAULT_TEXTURE_LRU_BUDGET_BYTES, 160 * 1024 * 1024);
        assert_eq!(P3R_FULL_WALLPAPER_MAX_EDGE_PX, 2560);
    }

    #[test]
    fn texture_lru_eviction_cleans_edge_colors_and_bounds_failed_keys() {
        let ctx = Context::default();
        // LruBudgetCache 最低预算夹紧 1024 bytes；单张 16x16 RGBA 占 1024 bytes，预算 2048 bytes 最多容 2 张，第 3 张必驱逐第 1 张
        let mut cache = TextureLruCache::with_budget_bytes(2048);

        cache.begin_frame();
        let h1 = ctx.load_texture(
            "tex_1",
            ColorImage::new([16, 16], Color32::RED),
            TextureOptions::LINEAR,
        );
        cache.insert("tex_1".to_string(), h1);
        cache
            .edge_colors
            .insert("tex_1".to_string(), Color32::from_rgb(10, 20, 30));

        cache.begin_frame();
        let h2 = ctx.load_texture(
            "tex_2",
            ColorImage::new([16, 16], Color32::GREEN),
            TextureOptions::LINEAR,
        );
        cache.insert("tex_2".to_string(), h2);
        cache
            .edge_colors
            .insert("tex_2".to_string(), Color32::from_rgb(40, 50, 60));

        // 注入超上限的 failed_keys，验证触发驱逐/写入时被裁剪到 <= MAX_TEXTURE_FAILED_KEYS
        for i in 0..(MAX_TEXTURE_FAILED_KEYS + 16) {
            cache.begin_frame();
            cache.record_failed_key(format!("broken_{i}"));
        }
        assert_eq!(cache.failed_keys.len(), MAX_TEXTURE_FAILED_KEYS);
        assert!(!cache.failed_keys.contains_key("broken_0"));
        assert!(cache
            .failed_keys
            .contains_key(&format!("broken_{}", MAX_TEXTURE_FAILED_KEYS + 15)));

        // 插入第 3 张触发 LRU 驱逐 tex_1，同步清理 edge_colors["tex_1"]
        cache.begin_frame();
        let h3 = ctx.load_texture(
            "tex_3",
            ColorImage::new([16, 16], Color32::BLUE),
            TextureOptions::LINEAR,
        );
        cache.insert("tex_3".to_string(), h3);

        assert!(!cache.inner.contains("tex_1"));
        assert!(
            !cache.edge_colors.contains_key("tex_1"),
            "evicted texture key must be removed from edge_colors"
        );
        assert!(cache.inner.contains("tex_2"));
        assert!(cache.edge_colors.contains_key("tex_2"));
        assert!(cache.inner.contains("tex_3"));
    }

    #[test]
    fn lru_preserves_protected_and_single_oversized_entries_while_evicting_others() {
        let mut cache = LruBudgetCache::with_budget_bytes(2048);
        cache.insert("old".into(), 1u8, 900);
        cache.begin_frame();
        cache.insert("middle".into(), 2u8, 900);
        cache.begin_frame();
        let evicted = cache.insert("protected".into(), 3u8, 900);
        assert_eq!(evicted, 1);
        assert!(!cache.contains("old"));
        assert!(cache.contains("middle"));
        assert!(cache.contains("protected"));

        let mut oversized = LruBudgetCache::with_budget_bytes(1024);
        assert_eq!(oversized.insert("single".into(), 9u8, 4096), 0);
        assert!(oversized.contains("single"));
        assert_eq!(oversized.total_bytes(), 4096);
    }

    #[test]
    fn asset_locator_missing_dir_gracefully_returns_none() {
        let loc = V22AssetLocator::discover_with_options(
            Some(Path::new("Z:/non_existent_dir_v22_test")),
            None,
            None,
        );
        assert!(loc.resolve_v22("missing_hero.webp").is_none());
    }

    #[test]
    fn p3r_backdrop_fallback_prefers_cast_then_reload() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(91);
        let root = std::env::temp_dir().join(format!("agentsoul_p3r_backdrop_test_{nonce}"));
        let web = root.join("src").join("web");
        let cast_backdrop = web.join("themes").join("p3r-gpt").join("backdrop.webp");
        let reload_backdrop = web.join("themes").join("p3r-reload").join("backdrop.webp");
        fs::create_dir_all(cast_backdrop.parent().unwrap()).unwrap();
        fs::create_dir_all(reload_backdrop.parent().unwrap()).unwrap();
        fs::write(&cast_backdrop, b"cast").unwrap();
        fs::write(&reload_backdrop, b"reload").unwrap();

        let locator = V22AssetLocator::discover_with_options(Some(&root), None, None);
        assert_eq!(
            locator.resolve_theme_backdrop_for_cast(ThemeId::P3rReload, Some("chatgpt")),
            Some(cast_backdrop.clone())
        );
        fs::remove_file(&cast_backdrop).unwrap();
        assert_eq!(
            locator.resolve_theme_backdrop_for_cast(ThemeId::P3rReload, Some("chatgpt")),
            Some(reload_backdrop)
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn skin_manifest_v23_priority_v22_fallback_and_new_themes_layout() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(42);
        let root = std::env::temp_dir().join(format!("agentsoul_v23_skin_test_{nonce}"));
        let pub_dir = root.join("public_v22");
        let skins_root = root.join("soul_root").join("51-形象").join("皮肤资产");
        let priv_v22 = skins_root.join("agentsoul-v22-yanqing");
        let priv_v23 = skins_root.join("agentsoul-v23-yanqing");
        fs::create_dir_all(pub_dir.join("themes").join("abyssal-biolume")).unwrap();
        fs::create_dir_all(&priv_v22).unwrap();
        fs::create_dir_all(priv_v23.join("themes").join("spatial-astral-study")).unwrap();

        // 1. 公开新目录规范 themes/<slug>/backdrop-2k.webp + stage-mascot.png
        fs::write(
            pub_dir
                .join("themes")
                .join("abyssal-biolume")
                .join("backdrop-2k.webp"),
            b"pub-abyssal-2k",
        )
        .unwrap();
        fs::write(
            pub_dir
                .join("themes")
                .join("abyssal-biolume")
                .join("stage-mascot.png"),
            b"pub-whale-mascot",
        )
        .unwrap();
        for fname in [
            "hero-welcome-whale-night-v22.webp",
            "hero-welcome-whale-celadon-v22.webp",
            "atlas-badges-whale-v22.png",
            "atlas-badges-whale-v22.json",
            "agentsoul-whale-64.png",
            "agentsoul-whale-256.png",
        ] {
            fs::write(pub_dir.join(fname), b"stub-public").unwrap();
        }

        let loc_pub = V22AssetLocator::from_dirs_for_test(pub_dir.clone(), None, None);
        assert!(!loc_pub.has_private_skin());
        assert!(loc_pub
            .resolve_theme_backdrop(ThemeId::AbyssalBiolume)
            .unwrap()
            .ends_with("backdrop-2k.webp"));
        let (pub_mascot, is_priv_m) = loc_pub
            .resolve_theme_stage_mascot(ThemeId::AbyssalBiolume)
            .unwrap();
        assert!(!is_priv_m);
        assert!(pub_mascot.ends_with("stage-mascot.png"));

        // 2. 私享 v22 放图集和 64px 图标，私享 v23 放新主题 backdrop 与 mascot，测试 v23 -> v22 -> pub 三级回退！
        for fname in [
            "agentsoul-64.png",
            "agentsoul-256.png",
            "atlas-badges-v22.png",
            "atlas-badges-v22.json",
            "hero-private-night.webp",
            "hero-private-day.webp",
        ] {
            fs::write(priv_v22.join(fname), b"stub-v22").unwrap();
        }
        let manifest_v22 = r#"{
            "schema": "agentsoul.skin-assets-manifest.v2.2",
            "skinId": "custom-private-v22",
            "displayName": "Private Skin v22",
            "priority": 100,
            "assets": {
                "appIcon": { "sizes": { "256": "agentsoul-256.png", "64": "agentsoul-64.png" } },
                "welcomeHeroes": {
                    "astral-study": "hero-private-night.webp",
                    "celadon-editorial": "hero-private-day.webp"
                },
                "badgeAtlas": {
                    "image": "atlas-badges-v22.png",
                    "metadata": "atlas-badges-v22.json",
                    "primaryCoreBadgeId": "crystal_butterfly"
                }
            }
        }"#;
        fs::write(priv_v22.join("skin-assets-manifest.json"), manifest_v22).unwrap();

        fs::write(
            priv_v23
                .join("themes")
                .join("spatial-astral-study")
                .join("backdrop-2k.webp"),
            b"v23-astral-bg",
        )
        .unwrap();
        fs::write(
            priv_v23
                .join("themes")
                .join("spatial-astral-study")
                .join("stage-mascot.png"),
            b"v23-astral-mascot",
        )
        .unwrap();

        let soul_root = root.join("soul_root");
        let loc_priv = V22AssetLocator::from_dirs_for_test(pub_dir, None, Some(&soul_root));
        assert!(loc_priv.has_private_skin());
        // 命中 v23 新主题 backdrop 与 mascot
        let bg_astral = loc_priv
            .resolve_theme_backdrop(ThemeId::SpatialAstralStudy)
            .unwrap();
        assert!(bg_astral
            .to_string_lossy()
            .contains("agentsoul-v23-yanqing"));
        let (m_astral, m_priv) = loc_priv
            .resolve_theme_stage_mascot(ThemeId::SpatialAstralStudy)
            .unwrap();
        assert!(m_priv);
        assert!(m_astral.to_string_lossy().contains("agentsoul-v23-yanqing"));
        // v23 缺失的 64px 图标与图集自动回退命中同级 v22 私享包！
        let (ic64, ic64_priv) = loc_priv.resolve_app_icon(64).unwrap();
        assert!(ic64_priv);
        assert!(ic64.to_string_lossy().contains("agentsoul-v22-yanqing"));
        let (atlas_p, _, _) = loc_priv.resolve_badge_atlas().unwrap();
        assert!(atlas_p.to_string_lossy().contains("agentsoul-v22-yanqing"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sprite_atlas_uv_for_strict_all_16_badges_and_bidirectional_aliases() {
        let raw = include_str!("../assets/v22/atlas-badges-whale-v22.json");
        let meta: SpriteAtlasMetadata = serde_json::from_str(raw).unwrap();
        assert_eq!(meta.sprites.len(), 16);

        // 1. 全部 16 枚标准徽章 ID 严格命中且 UV 互不相同
        let mut seen_uvs = Vec::new();
        for &badge_id in &ALL_CANONICAL_BADGE_IDS {
            let uv = meta
                .uv_for_strict(badge_id)
                .unwrap_or_else(|| panic!("canonical badge {badge_id} must resolve strictly"));
            assert!(
                !seen_uvs
                    .iter()
                    .any(|u: &Rect| (u.left() - uv.left()).abs() < 1e-4
                        && (u.top() - uv.top()).abs() < 1e-4),
                "duplicate UV cell for badge {badge_id}"
            );
            seen_uvs.push(uv);
        }

        // 2. 公私双向别名互查（crystal_butterfly <-> whale_core, cinnabar_seal_mo <-> cinnabar_seal_hun, lotus_moon <-> crescent_wave_moon）
        assert_eq!(
            meta.uv_for_strict("crystal_butterfly"),
            meta.uv_for_strict("whale_core")
        );
        assert_eq!(
            meta.uv_for_strict("cinnabar_seal_mo"),
            meta.uv_for_strict("cinnabar_seal_hun")
        );
        assert_eq!(
            meta.uv_for_strict("lotus_moon"),
            meta.uv_for_strict("crescent_wave_moon")
        );

        // 3. 未定义的错误短名（如旧 Bug 中的 "vital"/"echo"/"plan"）在 uv_for_strict 下必须返回 None！
        assert!(meta.uv_for_strict("vital").is_none());
        assert!(meta.uv_for_strict("echo").is_none());
        assert!(meta.uv_for_strict("plan").is_none());
    }

    #[test]
    fn legacy_v22_skin_dir_auto_upgrades_to_sibling_v23_and_collects_microrig_roots() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(99);
        let root = std::env::temp_dir().join(format!("agentsoul_v24_upgrade_test_{nonce}"));
        let app_root = root.join("app_root");
        let pub_v22 = app_root.join("assets").join("v22");
        let skins_parent = root.join("skins_parent");
        let legacy_v22 = skins_parent.join("agentsoul-v22-yanqing");
        let sibling_v23 = skins_parent.join("agentsoul-v23-yanqing");

        fs::create_dir_all(pub_v22.join("themes").join("abyssal-biolume")).unwrap();
        fs::create_dir_all(&legacy_v22).unwrap();
        fs::create_dir_all(sibling_v23.join("microrig")).unwrap();
        fs::create_dir_all(sibling_v23.join("themes").join("spatial-astral-study")).unwrap();

        fs::write(legacy_v22.join("agentsoul-64.png"), b"v22-icon").unwrap();
        fs::write(
            legacy_v22.join("skin-assets-manifest.json"),
            r#"{"schema":"agentsoul.skin-assets-manifest.v2.2","skinId":"priv-v22","displayName":"Legacy V22","priority":100,"assets":{"appIcon":{"sizes":{"64":"agentsoul-64.png"}}}}"#,
        )
        .unwrap();

        fs::write(
            sibling_v23.join("skin-assets-manifest.json"),
            r#"{"schema":"agentsoul.skin-assets-manifest.v2.3","skinId":"priv-v23","displayName":"Upgraded V23","priority":200,"assets":{"stageBackgrounds":{"spatial-astral-study":"themes/spatial-astral-study/backdrop-2k.webp"}}}"#,
        )
        .unwrap();
        fs::write(
            sibling_v23
                .join("themes")
                .join("spatial-astral-study")
                .join("backdrop-2k.webp"),
            b"v23-bg",
        )
        .unwrap();
        fs::write(
            sibling_v23
                .join("microrig")
                .join("spatial-astral-study.microrig"),
            b"stub-microrig",
        )
        .unwrap();

        // 模拟外部 config.json 的 skinAssetsDir 仍指着旧目录 agentsoul-v22-yanqing
        let cfg_json = serde_json::json!({
            "skinAssetsDir": legacy_v22.to_string_lossy().to_string()
        });
        fs::write(
            app_root.join("config.json"),
            serde_json::to_string_pretty(&cfg_json).unwrap(),
        )
        .unwrap();

        let loc = V22AssetLocator::discover_with_options(Some(&app_root), None, None);
        assert!(loc.has_private_skin());
        assert_eq!(loc.active_skin_display_name(), "Upgraded V23");

        // 命中升级后的 v23 背景，且旧 v22 独有图标无缝回退可用
        let bg = loc
            .resolve_theme_backdrop(ThemeId::SpatialAstralStudy)
            .expect("must resolve upgraded v23 backdrop");
        assert!(bg.to_string_lossy().contains("agentsoul-v23-yanqing"));
        let (icon64, is_priv) = loc
            .resolve_app_icon(64)
            .expect("must fallback to legacy v22 icon");
        assert!(is_priv);
        assert!(icon64.to_string_lossy().contains("agentsoul-v22-yanqing"));

        // collect_stage_roots_for_theme 首项必须是包含 microrig/ 子目录的 v23 根目录，且包含公版目录
        let roots = loc.collect_stage_roots_for_theme(ThemeId::SpatialAstralStudy);
        assert_eq!(
            roots.first().map(|p| p.as_path()),
            Some(sibling_v23.as_path())
        );
        assert!(roots.iter().any(|p| p == &pub_v22));
        assert!(roots[0]
            .join("microrig")
            .join("spatial-astral-study.microrig")
            .is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn p3r_wallpaper_catalog_discovers_all_9_characters_and_2_styles_lazily() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(77);
        let root = std::env::temp_dir().join(format!("agentsoul_p3r_wp_test_{nonce}"));
        let pack = root.join("AgentSoul-P3R-4K超清壁纸包");
        let dir_s1 = pack.join("01_初始负空间立绘_9张_2160x3240");
        let dir_s2 = pack.join("02_16比9总攻击壁纸_9张_3840x2160_4K");
        fs::create_dir_all(&dir_s1).unwrap();
        fs::create_dir_all(&dir_s2).unwrap();

        let files = [
            "01_哈基米_Gemini",
            "02_鲸禾_DeepSeek",
            "03_白龙前辈_ChatGPT",
            "04_小C_Claude",
            "05_Kimi_Kimi",
            "06_千问_Qwen",
            "07_海螺娘_MiniMax",
            "08_Ani_Grok",
            "09_青鸾_GLM",
        ];
        for stem in files {
            fs::write(
                dir_s1.join(format!("{stem}_初始立绘_2160x3240.png")),
                b"stub",
            )
            .unwrap();
            fs::write(
                dir_s2.join(format!("{stem}_总攻击4K_3840x2160.png")),
                b"stub",
            )
            .unwrap();
        }

        let catalog = P3rWallpaperCatalog::discover_in_dirs(&[root.clone()]);
        assert_eq!(
            catalog.len(),
            18,
            "must discover all 9x2 = 18 P3R wallpapers"
        );
        assert_eq!(
            catalog.entries_for_style(P3rWallpaperStyle::Portrait).len(),
            9
        );
        assert_eq!(
            catalog.entries_for_style(P3rWallpaperStyle::AllOut).len(),
            9
        );

        let ds = catalog
            .find_by_slug("deepseek_s2")
            .expect("deepseek_s2 must exist");
        assert_eq!(ds.character_name_zh, "DeepSeek 鲸禾");
        assert_eq!(ds.style, P3rWallpaperStyle::AllOut);
        assert_eq!(
            catalog.default_allout_or_first().map(|e| e.slug.as_str()),
            Some("deepseek_s2")
        );
        assert_eq!(
            catalog.find_by_slug("glm_s1").map(|e| e.character_name_zh),
            Some("GLM 青鸾")
        );
        assert_eq!(
            catalog.find_by_slug("grok_s2").map(|e| e.character_name_zh),
            Some("Grok Ani")
        );

        // 缺失目录必须安全返回空列表且不 panic
        let empty =
            P3rWallpaperCatalog::discover_in_dirs(&[PathBuf::from("Z:/missing_p3r_dir_xyz")]);
        assert!(empty.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn p3r_wallpaper_catalog_discovers_shipped_style_folders() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(93);
        let root = std::env::temp_dir().join(format!("agentsoul_p3r_styles_test_{nonce}"));
        let casts = [
            "claude", "deepseek", "gemini", "glm", "gpt", "grok", "kimi", "minimax", "qwen",
        ];
        for (style_dir, suffix) in [("style1", "s1"), ("style2", "s2")] {
            let dir = root.join(style_dir);
            fs::create_dir_all(&dir).unwrap();
            for cast in casts {
                fs::write(dir.join(format!("{cast}_{suffix}.jpg")), b"stub").unwrap();
            }
        }

        let catalog = P3rWallpaperCatalog::discover_in_dirs(&[root.clone()]);
        assert_eq!(catalog.len(), 18);
        assert_eq!(
            catalog.entries_for_style(P3rWallpaperStyle::Portrait).len(),
            9
        );
        assert_eq!(
            catalog.entries_for_style(P3rWallpaperStyle::AllOut).len(),
            9
        );
        for cast in casts {
            let spec_id = if cast == "gpt" { "chatgpt" } else { cast };
            assert!(catalog.find_by_slug(&format!("{spec_id}_s1")).is_some());
            assert!(catalog.find_by_slug(&format!("{spec_id}_s2")).is_some());
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn p3r_portrait_wallpaper_uv_is_top_anchored_and_contain_never_crops_head() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        let portrait_sz = [1600usize, 2400usize];
        let uv_portrait =
            compute_p3r_wallpaper_cover_uv(screen, portrait_sz, P3rWallpaperStyle::Portrait);
        assert!(
            uv_portrait.min.y.abs() < 1e-6,
            "负空间立绘全屏 cover 必须贴顶 uv.min.y == 0.0，实际 {}",
            uv_portrait.min.y
        );
        assert!(uv_portrait.max.y < 1.0 && uv_portrait.max.y > 0.2);

        // 即使未显式传 Portrait 标志，只要原图高 > 宽（如托底期间），compute_backdrop_cover_uv 也自动贴顶保护
        let uv_auto = compute_backdrop_cover_uv(screen, portrait_sz, false);
        assert!(uv_auto.min.y.abs() < 1e-6);

        // 16:9 总攻击横图在 16:9 屏幕下完整铺满
        let allout_sz = [3200usize, 1800usize];
        let uv_allout =
            compute_p3r_wallpaper_cover_uv(screen, allout_sz, P3rWallpaperStyle::AllOut);
        assert!((uv_allout.min.y).abs() < 1e-5 && (uv_allout.max.y - 1.0).abs() < 1e-5);

        // 画廊卡片 contain 模式：380x156 扁卡容纳 1600x2400 竖图，应完整居中零裁切
        let card = Rect::from_min_size(pos2(10.0, 20.0), vec2(380.0, 156.0));
        let fit = compute_contain_rect(card, portrait_sz);
        assert!((fit.height() - 156.0).abs() < 0.5);
        assert!((fit.width() - 104.0).abs() < 0.5);
        assert!(fit.left() >= card.left() && fit.right() <= card.right());
        assert!((fit.center().x - card.center().x).abs() < 0.5);
        assert!((fit.top() - card.top()).abs() < 0.5);
    }

    #[test]
    fn async_p3r_wallpaper_decode_dedup_and_seamless_fallback() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(123);
        let dir = std::env::temp_dir().join(format!("agentsoul_async_tex_test_{nonce}"));
        fs::create_dir_all(&dir).unwrap();

        let p_a = dir.join("01_a_初始立绘_2160x3240.png");
        let p_b = dir.join("02_b_总攻击4K_3840x2160.png");
        image::RgbaImage::from_pixel(400, 600, image::Rgba([24, 180, 255, 255]))
            .save(&p_a)
            .unwrap();
        image::RgbaImage::from_pixel(640, 360, image::Rgba([255, 64, 96, 255]))
            .save(&p_b)
            .unwrap();

        let entry_a = P3rWallpaperEntry {
            slug: "gemini_s1".into(),
            character_order: 1,
            character_id: "gemini",
            character_name_zh: "Gemini 哈基米",
            short_name_zh: "哈基米",
            accent_rgb: [56, 189, 248],
            style: P3rWallpaperStyle::Portrait,
            path: p_a,
            file_size_bytes: 1024,
        };
        let entry_b = P3rWallpaperEntry {
            slug: "deepseek_s2".into(),
            character_order: 2,
            character_id: "deepseek",
            character_name_zh: "DeepSeek 鲸禾",
            short_name_zh: "鲸禾",
            accent_rgb: [45, 212, 191],
            style: P3rWallpaperStyle::AllOut,
            path: p_b,
            file_size_bytes: 1024,
        };

        let ctx = Context::default();
        let mut cache = TextureLruCache::new();

        // 1. 缩略图异步入队 + 防重复提交
        assert!(cache
            .load_p3r_wallpaper_thumbnail(&ctx, &entry_a, 360)
            .is_none());
        assert_eq!(cache.async_inflight_count(), 1);
        assert!(cache
            .load_p3r_wallpaper_thumbnail(&ctx, &entry_a, 360)
            .is_none());
        assert_eq!(cache.async_inflight_count(), 1, "重复提交不得增加 inflight");

        let mut uploaded = 0usize;
        for _ in 0..240 {
            uploaded += cache.poll_async_uploads(&ctx);
            if uploaded > 0 {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(uploaded, 1, "缩略图必须在后台线程完成并上传");
        let (thumb_id, thumb_sz) = cache
            .load_p3r_wallpaper_thumbnail(&ctx, &entry_a, 360)
            .expect("命中缓存后应 O(1) 立即返回");
        assert!(thumb_sz[0] <= 360 && thumb_sz[1] <= 360);
        let _ = thumb_id;

        // 2. 全图异步加载 + 切换期间由上一张已就绪壁纸无缝托底防黑闪
        assert!(cache.load_p3r_wallpaper_full(&ctx, &entry_a).is_none());
        let mut got_a = false;
        for _ in 0..80 {
            if cache.poll_async_uploads(&ctx) > 0
                && cache.last_ready_p3r_full_key() == Some("p3r_wp_full_gemini_s1")
            {
                got_a = true;
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(got_a, "全图 A 必须就绪");
        let (id_a, _) = cache
            .load_p3r_wallpaper_full(&ctx, &entry_a)
            .expect("全图 A 应立即可用");

        // 切换到 B：在 B 后台解码期间应返回 A 托底，不闪黑屏
        let fallback = cache.load_p3r_wallpaper_full(&ctx, &entry_b);
        assert_eq!(
            fallback.map(|(id, _)| id),
            Some(id_a),
            "切换新全图解码期间应返回上一张已就绪壁纸托底"
        );

        let mut got_b = false;
        for _ in 0..80 {
            if cache.poll_async_uploads(&ctx) > 0
                && cache.last_ready_p3r_full_key() == Some("p3r_wp_full_deepseek_s2")
            {
                got_b = true;
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(got_b, "全图 B 必须就绪");
        let (id_b, _) = cache
            .load_p3r_wallpaper_full(&ctx, &entry_b)
            .expect("全图 B 就绪后立即返回");
        assert_ne!(id_a, id_b);

        // 3. 验证全图元数据返回精确边缘采样 RGB 与竖图标记，且切回 A 时零错配
        let vis_a = cache
            .load_p3r_wallpaper_full_with_meta(&ctx, &entry_a)
            .expect("全图 A 元数据应命中缓存");
        assert!(vis_a.is_portrait);
        assert_eq!(vis_a.edge_bg_color, Some(Color32::from_rgb(24, 180, 255)));

        let vis_b = cache
            .load_p3r_wallpaper_full_with_meta(&ctx, &entry_b)
            .expect("全图 B 元数据应命中缓存");
        assert!(!vis_b.is_portrait);
        assert_eq!(vis_b.edge_bg_color, Some(Color32::from_rgb(255, 64, 96)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn negative_space_edge_median_sampling_and_feathering() {
        // 构造 DeepSeek 钴蓝纯底 + 中间人物色块 + 极少数角落噪点，检验中位采样精准无偏移
        let mut img = image::RgbaImage::from_pixel(300, 450, image::Rgba([10, 62, 184, 255]));
        for y in 80..420 {
            for x in 60..240 {
                img.put_pixel(x, y, image::Rgba([250, 250, 255, 255]));
            }
        }
        // 在边界注入少量孤立噪点，验证中位数稳健抗干扰
        img.put_pixel(2, 50, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(297, 100, image::Rgba([0, 255, 0, 255]));

        let sampled = sample_edge_median_rgb(&img);
        assert_eq!(sampled, Color32::from_rgb(10, 62, 184));

        // 验证左右 3.2% + 顶边 2.0% 平滑羽化：最外像素完全透明、中心保持 255、底边中间保持 255
        feather_portrait_edges_rgba(
            &mut img,
            P3R_NEGATIVE_SPACE_FEATHER_LR,
            P3R_NEGATIVE_SPACE_FEATHER_TOP,
        );
        assert_eq!(img.get_pixel(0, 225)[3], 0, "左边缘首列必须完全羽化到 0");
        assert_eq!(img.get_pixel(299, 225)[3], 0, "右边缘末列必须完全羽化到 0");
        assert_eq!(img.get_pixel(150, 0)[3], 0, "顶边缘首行必须完全羽化到 0");
        assert_eq!(
            img.get_pixel(150, 225)[3],
            255,
            "画面中心必须保持 100% 不透明"
        );
        assert_eq!(
            img.get_pixel(150, 449)[3],
            255,
            "底边中间必须保持 255 贴底不裁断裙摆"
        );
        // 左右羽化梯度必须单调上升
        let a_edge = img.get_pixel(2, 225)[3];
        let a_mid = img.get_pixel(5, 225)[3];
        let a_inner = img.get_pixel(12, 225)[3];
        assert!(a_edge < a_mid && a_mid < a_inner && a_inner == 255);
    }

    #[test]
    fn negative_space_contain_rect_and_stage_actor_avoidance() {
        let portrait_sz = [2160usize, 3240usize];
        let screen_1080p = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));

        // 1. 禅意全屏：v4.6.1 智能右移让位（94% 高度，右移至 68.5%），完整 2:3 比例，避免遮挡左侧问候文字
        let zen = compute_negative_space_portrait_rect(
            screen_1080p,
            portrait_sz,
            NegativeSpaceScene::ZenWallpaper,
        );
        assert!((zen.height() - 1080.0 * 0.94).abs() < 1.0);
        assert!((zen.width() / zen.height() - (2.0 / 3.0)).abs() < 0.005);
        assert!((zen.center().x - 1920.0 * 0.685).abs() < 1.0);
        assert!((zen.bottom() - 1080.0).abs() < 0.5);
        assert!(zen.top() > 20.0, "顶部必须保留呼吸空间");

        // 2. 常规工作台/对话页：96% 高度，略偏右贴合主工作区
        let ws = compute_negative_space_portrait_rect(
            screen_1080p,
            portrait_sz,
            NegativeSpaceScene::Workspace,
        );
        assert!((ws.height() - 1080.0 * 0.96).abs() < 1.0);
        assert!(ws.center().x > 960.0 && ws.center().x < 1060.0);
        assert!((ws.bottom() - 1080.0).abs() < 0.5);

        // 3. 灵境页防撞脸避让：必须落在左侧星轨卡片(x=526)与右侧活体中心(x=1373)之间的黄金净空走廊！
        let st = compute_negative_space_portrait_rect(
            screen_1080p,
            portrait_sz,
            NegativeSpaceScene::StageWithActor,
        );
        let left_deck_right = 28.0 + 498.0;
        let right_actor_center = 1920.0 * 0.715;
        assert!((st.height() - 1080.0 * 0.91).abs() < 1.0);
        assert!(
            st.center().x > left_deck_right + 250.0,
            "灵境背景人物中心必须在左侧卡片之外"
        );
        assert!(
            right_actor_center - st.center().x > 420.0,
            "灵境背景人物中心必须与右侧前景活体拉开 >= 420px 防撞脸间距，实际 {:.1}px",
            right_actor_center - st.center().x
        );
        assert!(st.left() >= 0.0 && st.right() <= 1920.0);

        // 4. 窄屏 (< 860px) 安全居中且绝不溢出视口
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), vec2(760.0, 520.0));
        let st_narrow = compute_negative_space_portrait_rect(
            narrow,
            portrait_sz,
            NegativeSpaceScene::StageWithActor,
        );
        assert!((st_narrow.center().x - 380.0).abs() < 1.0);
        assert!(st_narrow.left() >= 0.0 && st_narrow.right() <= 760.0);
    }

    #[test]
    fn tide_letter_r2_welcome_hero_is_not_hijacked_by_skin_override() {
        let base = std::env::temp_dir().join(format!(
            "agentsoul_tide_hero_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let assets_root = base.join("assets");
        let v22_dir = assets_root.join("v22");
        let tide_dir = assets_root.join("tide-r2");
        let skin_dir = base.join("private_skin");
        fs::create_dir_all(&v22_dir).unwrap();
        fs::create_dir_all(&tide_dir).unwrap();
        fs::create_dir_all(&skin_dir).unwrap();

        let tide_hero = tide_dir.join("tide_08_1672x941.webp");
        fs::write(&tide_hero, b"fake-tide-hero").unwrap();
        let private_celadon = skin_dir.join("hero-private-celadon.webp");
        fs::write(&private_celadon, b"fake-private-celadon").unwrap();
        fs::write(
            skin_dir.join("skin-assets-manifest.json"),
            r#"{
                "schema": "agentsoul.skin-assets-manifest.v2.3",
                "skinId": "private-celadon-test",
                "displayName": "Private Celadon Skin",
                "priority": 200,
                "assets": {
                    "welcomeHeroes": {
                        "tide-letter-r2": "hero-private-celadon.webp",
                        "celadon-editorial": "hero-private-celadon.webp"
                    }
                }
            }"#,
        )
        .unwrap();

        let loc = V22AssetLocator::from_dirs_for_test(v22_dir, Some(&skin_dir), None);
        assert!(loc.has_private_skin(), "测试私享皮肤应加载成功");

        // 1. TideLetterR2 必须命中专属 tide_08_1672x941.webp 且 is_private == false，绝不被私享皮肤劫持
        let (resolved_tide, is_priv_tide) = loc
            .resolve_welcome_hero(ThemeId::TideLetterR2)
            .expect("TideLetterR2 应命中专属欢迎图");
        assert!(!is_priv_tide, "TideLetterR2 不应被私享皮肤覆盖");
        assert_eq!(resolved_tide, tide_hero);

        // 2. NeoCeladonEditorial 仍正常允许私享皮肤覆盖
        let (resolved_cel, is_priv_cel) = loc
            .resolve_welcome_hero(ThemeId::NeoCeladonEditorial)
            .expect("NeoCeladonEditorial 应命中私享欢迎图");
        assert!(is_priv_cel);
        assert_eq!(resolved_cel, private_celadon);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn v431_endfield_p3r_wallpaper_resolution_priority_and_fallback() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(431);
        let base = std::env::temp_dir().join(format!("agentsoul_endfield_wp_test_{nonce}"));
        let _ = fs::remove_dir_all(&base);
        let v22_dir = base.join("assets").join("v22");
        let wp_dir = base.join("wallpapers").join("p3r-4k");
        let style2_dir = wp_dir.join("style2");
        fs::create_dir_all(&v22_dir).unwrap();
        fs::create_dir_all(&style2_dir).unwrap();

        // 1. 文件全缺时安全返回 None，绝不 panic
        let loc_empty = V22AssetLocator::from_dirs_and_wallpapers_for_test(
            v22_dir.clone(),
            vec![wp_dir.clone()],
            None,
            None,
        );
        assert!(loc_empty.resolve_endfield_p3r_wallpaper().is_none());
        assert!(loc_empty
            .resolve_theme_backdrop(ThemeId::EndfieldIndustrial)
            .is_none());

        // 2. 仅存在通用默认底图时优雅回退既有默认图
        let default_fallback = v22_dir.join("bg-kinetic-monolith-v22.webp");
        fs::write(&default_fallback, b"stub-fallback").unwrap();
        assert_eq!(
            loc_empty.resolve_theme_backdrop(ThemeId::EndfieldIndustrial),
            Some(default_fallback.clone())
        );

        // 3. 放入备选 wallpapers/p3r-4k/style2/endfield_p3r.jpg 后优先命中备选壁纸，
        //    且 P3rWallpaperCatalog 同步发现为 endfield_s2
        let p3r_alt = style2_dir.join("endfield_p3r.jpg");
        fs::write(&p3r_alt, b"stub-endfield-p3r").unwrap();
        assert_eq!(
            loc_empty.resolve_theme_backdrop(ThemeId::EndfieldIndustrial),
            Some(p3r_alt.clone())
        );
        let catalog = P3rWallpaperCatalog::discover_in_dirs(&[wp_dir.clone()]);
        let ef = catalog
            .find_endfield_p3r()
            .expect("P3rWallpaperCatalog must discover endfield_p3r.jpg as endfield_s2");
        assert_eq!(ef.slug, P3R_ENDFIELD_SLUG);
        assert_eq!(ef.character_id, "endfield");
        assert_eq!(ef.character_name_zh, "终末纪元 · P3R");
        assert_eq!(ef.style, P3rWallpaperStyle::AllOut);
        assert_eq!(ef.path, p3r_alt);

        // 4. 放入首选 assets/v22/endfield-p3r.jpg 后严格优先于备选与回退
        let primary_v22 = v22_dir.join("endfield-p3r.jpg");
        fs::write(&primary_v22, b"stub-endfield-primary").unwrap();
        assert_eq!(
            loc_empty.resolve_theme_backdrop(ThemeId::EndfieldIndustrial),
            Some(primary_v22)
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn v450_defringe_rgba_removes_white_halo_and_skips_opaque() {
        // 5x5 合成透明立绘：中心 3x3 深靛蓝实心核，周边半透明白边光晕，四角全透明脏白 RGB
        let w = 5usize;
        let h = 5usize;
        let mut buf = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                let in_core = (1..=3).contains(&x) && (1..=3).contains(&y);
                let is_corner = (x == 0 || x == 4) && (y == 0 || y == 4);
                if in_core {
                    buf[idx..idx + 4].copy_from_slice(&[18, 32, 54, 255]);
                } else if is_corner {
                    buf[idx..idx + 4].copy_from_slice(&[255, 255, 255, 0]);
                } else {
                    buf[idx..idx + 4].copy_from_slice(&[248, 248, 248, 100]);
                }
            }
        }
        let bright_before = buf
            .chunks_exact(4)
            .filter(|p| p[3] > 0 && p[3] < 235 && p[0] > 200 && p[1] > 200 && p[2] > 200)
            .count();
        assert_eq!(bright_before, 12);

        defringe_rgba_in_place(&mut buf, w, h, 0.75);

        // 1. 全透明角像素 RGB 必须清零
        for (cx, cy) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
            let idx = (cy * w + cx) * 4;
            assert_eq!(&buf[idx..idx + 4], &[0, 0, 0, 0]);
        }
        // 2. 半透明白边亮斑像素必须显著下降至 0
        let bright_after = buf
            .chunks_exact(4)
            .filter(|p| p[3] > 0 && p[3] < 235 && p[0] > 200 && p[1] > 200 && p[2] > 200)
            .count();
        assert_eq!(bright_after, 0, "white halo fringe pixels should be defringed");
        // 3. 实心内部像素完全不受损
        let core_idx = (2 * w + 2) * 4;
        assert_eq!(&buf[core_idx..core_idx + 4], &[18, 32, 54, 255]);

        // 4. 极淡边缘 (a < 18) 轻羽化
        let mut wisp = vec![240, 240, 240, 12, 20, 40, 60, 255];
        defringe_rgba_in_place(&mut wisp, 2, 1, 0.75);
        assert!(wisp[3] < 12, "alpha < 18 should be softly feathered");

        // 5. 纯不透明壁纸零改动跳过
        let mut opaque = vec![245, 245, 245, 255, 10, 20, 30, 255, 255, 255, 255, 255, 5, 5, 5, 255];
        let orig = opaque.clone();
        defringe_rgba_in_place(&mut opaque, 2, 2, 0.75);
        assert_eq!(opaque, orig);
    }

    #[test]
    fn wallpaper_preview_deduplicates_and_keeps_full_image_slot_available() {
        let _guard=crate::theme::TEST_GLOBAL_THEME_LOCK.lock().unwrap_or_else(|e|e.into_inner());
        let lite=crate::theme::is_low_power_lite_mode();
        crate::theme::set_low_power_lite_mode(false);
        let mut pool=TextureLruCache::new();
        let ctx=egui::Context::default();
        let source=PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/v22/themes/agentsoul-ion/backdrop-2k.webp");
        assert!(source.is_file());
        for _ in 0..4{let _=pool.load_local_thumbnail(&ctx,&source);}
        assert_eq!(pool.async_inflight_count(),1);
        assert!(pool.inflight_full_gen.is_empty());
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(60);
        while pool.async_inflight_count()>0&&std::time::Instant::now()<deadline{
            let _=ctx.run(Default::default(),|ctx|{pool.poll_async_uploads(ctx);});
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (_,dims)=pool.load_local_thumbnail(&ctx,&source).expect("thumbnail upload");
        assert!(dims[0].max(dims[1])<=384);
        assert!(pool.total_bytes()<=384*384*4);
        crate::theme::set_low_power_lite_mode(lite);
    }

    #[test]
    fn v462_bounded_thumb_worker_pool_parallel_decode_and_stale_skip() {
        let count = bounded_thumb_worker_count();
        assert!((2..=4).contains(&count), "thumb pool must be bounded in 2..=4, got {count}");

        let tmp_dir = std::env::temp_dir().join(format!(
            "agentsoul_mt_thumb_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&tmp_dir).unwrap();
        let png_path = tmp_dir.join("sample.png");
        let img = image::RgbaImage::from_fn(64, 64, |x, y| {
            image::Rgba([(x * 4) as u8, (y * 4) as u8, 128, 255])
        });
        img.save(&png_path).unwrap();

        let decoder = AsyncImageDecoder::spawn();
        assert_eq!(decoder.thumb_workers, count);

        let jobs = 8usize;
        for i in 0..jobs {
            decoder
                .thumb_tx
                .send(AsyncImageJob {
                    key: format!("thumb_{i}"),
                    path: png_path.clone(),
                    max_edge: 32,
                    options: TextureOptions::LINEAR,
                    full_gen: 0,
                    feather_negative_space: false,
                })
                .unwrap();
        }
        // Submit stale full-wallpaper job (full_gen=1 when latest_full_gen=2) and verify Skipped
        decoder.latest_full_gen.store(2, Ordering::Release);
        decoder
            .full_tx
            .send(AsyncImageJob {
                key: "full_stale".to_string(),
                path: png_path.clone(),
                max_edge: 32,
                options: TextureOptions::LINEAR,
                full_gen: 1,
                feather_negative_space: false,
            })
            .unwrap();

        let mut ready = 0usize;
        let mut skipped = 0usize;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while (ready < jobs || skipped < 1) && std::time::Instant::now() < deadline {
            match decoder.rx.recv_timeout(std::time::Duration::from_millis(200)) {
                Ok(AsyncDecodeResult::Ready {
                    is_full_wallpaper: false,
                    color_image,
                    ..
                }) => {
                    assert_eq!(color_image.size, [32, 32]);
                    ready += 1;
                }
                Ok(AsyncDecodeResult::Skipped {
                    key,
                    is_full_wallpaper: true,
                    full_gen: 1,
                }) => {
                    assert_eq!(key, "full_stale");
                    skipped += 1;
                }
                Ok(_) => {}
                Err(_) => {}
            }
        }
        let _ = fs::remove_dir_all(&tmp_dir);
        assert_eq!(ready, jobs, "all thumbnail jobs should decode across bounded pool");
        assert_eq!(skipped, 1, "stale full_gen job must be skipped before decode");
    }
}
