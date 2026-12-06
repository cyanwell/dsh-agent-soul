//! AgentSoulNative v2.2 图形资产引擎：真圆角图片 UV Mesh + 有界 LRU 显存纹理池 + 公私双轨资产装配 + Sprite Atlas UV 切片。
//!
//! 职责：
//! - `build_rounded_image_mesh` / `paint_rounded_image`：使用纯 CPU ~32 顶点凸扇形 UV `epaint::Mesh`
//!   绘制抗锯齿真圆角图片，100% 解决 egui 默认 `painter.image()` 直角刺穿圆角边框的问题；
//! - `TextureLruCache`：默认 128 MB 显存预算，按帧号淘汰最久未使用的 GPU 纹理句柄，防止长会话内存/显存无限上涨；
//! - `V22AssetLocator`：自动装配 `assets/v22/` 四界高清背景、无缝微肌理与公开通用「大肥鱼」套组，
//!   同时支持通过环境变量 `AGENT_SOUL_SKIN_ASSETS_DIR` / `config.json` / `<soulRoot>/51-形象/皮肤资产/*/skin-assets-manifest.json`
//!   动态发现可选私享定制皮肤（源码零硬编码任何个人路径或私密标识），缺失时无缝回退大肥鱼通用资产，绝不 panic。

use crate::config::resolve_code_dir;
use crate::theme::ThemeId;
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, Color32, ColorImage, Context, Painter, Pos2, Rect, Shape, TextureHandle, TextureId,
    TextureOptions,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// 默认显存预算上限：128 MiB
pub const DEFAULT_TEXTURE_LRU_BUDGET_BYTES: usize = 128 * 1024 * 1024;
/// 每个圆角的扇形分段数（4 角 × (7 + 1) = 32 圆周顶点 + 1 中心点 = 33 顶点）
pub const ROUNDED_IMAGE_CORNER_SEGMENTS: usize = 7;

/// 构建严格圆角裁剪的纹理 `epaint::Mesh`（纯 CPU ~32 圆周顶点凸三角扇 + 精确 UV 线性映射）。
///
/// - 当 `rounding <= 0.5` 时退化为标准 4 顶点矩形 Mesh；
/// - 当 `rounding > 0.5` 时每个圆角生成 `ROUNDED_IMAGE_CORNER_SEGMENTS + 1` 个顶点，
///   所有顶点的 UV 均严格落在 `[uv.min, uv.max]` 内，绝不越界采样或出现四角穿帮。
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
        (pos2(rect.right() - r, rect.bottom() - r), 0.0_f32, FRAC_PI_2),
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
    /// 查找指定 ID 或回退别名的 UV 矩形（若均未命中则返回核心徽章或第 0 格 UV）。
    pub fn uv_for(&self, id: &str) -> Option<Rect> {
        let find_exact = |target: &str| -> Option<&SpriteEntryMeta> {
            self.sprites.iter().find(|s| s.id.eq_ignore_ascii_case(target))
        };
        let entry = find_exact(id)
            .or_else(|| {
                // 公私双轨主核/朱砂印别名互转，确保 UI 业务代码与皮肤解耦
                match id {
                    "brand_core" | "whale_core" | "crystal_butterfly" => self
                        .primary_core_badge_id
                        .as_deref()
                        .and_then(find_exact)
                        .or_else(|| find_exact("crystal_butterfly"))
                        .or_else(|| find_exact("whale_core")),
                    "cinnabar_seal" | "cinnabar_seal_hun" | "cinnabar_seal_mo" => {
                        find_exact("cinnabar_seal_mo").or_else(|| find_exact("cinnabar_seal_hun"))
                    }
                    _ => None,
                }
            })
            .or_else(|| {
                self.primary_core_badge_id
                    .as_deref()
                    .and_then(find_exact)
            })
            .or_else(|| self.sprites.first())?;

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
                pos2((entry.x + entry.w) as f32 / wf, (entry.y + entry.h) as f32 / hf),
            ))
        } else {
            None
        }
    }
}

/// 从 Sprite Atlas 精准切片绘制单枚高定材质徽章（支持圆角裁剪，缺失时安全 no-op）。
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

// ═════════════════════════════════════════════════════════════════════════════
// 有界显存 LRU 追踪器与纹理池（默认 128 MiB 预算，按帧号淘汰）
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
}

#[allow(dead_code)]
impl<V> LruBudgetCache<V> {
    pub fn with_budget_bytes(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1024),
            total_bytes: 0,
            frame: 0,
            entries: HashMap::new(),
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
        let entry = self.entries.get_mut(key)?;
        entry.last_used_frame = now;
        Some(&entry.value)
    }

    pub fn insert(&mut self, key: String, value: V, bytes: usize) -> usize {
        let now = self.frame;
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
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
        self.evict_over_budget(&key)
    }

    fn evict_over_budget(&mut self, protected_key: &str) -> usize {
        let mut evicted = 0usize;
        while self.total_bytes > self.max_bytes && self.entries.len() > 1 {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| k.as_str() != protected_key)
                .min_by_key(|(_, e)| e.last_used_frame)
                .map(|(k, _)| k.clone());
            let Some(vk) = victim else {
                break;
            };
            if let Some(removed) = self.entries.remove(&vk) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
                evicted += 1;
            }
        }
        evicted
    }

    pub fn remove(&mut self, key: &str) -> Option<V> {
        let removed = self.entries.remove(key)?;
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        Some(removed.value)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

/// 面向 `egui::TextureHandle` 的有界显存 LRU 纹理池（默认 128 MB）。
pub struct TextureLruCache {
    inner: LruBudgetCache<TextureHandle>,
    failed_keys: HashMap<String, u64>,
    grain_loaded: bool,
    cached_atlas_meta: Option<(String, Arc<SpriteAtlasMetadata>)>,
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
            grain_loaded: false,
            cached_atlas_meta: None,
        }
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

    pub fn insert(&mut self, key: String, handle: TextureHandle) {
        let [w, h] = handle.size();
        let bytes = w.saturating_mul(h).saturating_mul(4);
        self.failed_keys.remove(&key);
        self.inner.insert(key, handle, bytes);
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
            self.failed_keys
                .insert(key.to_string(), self.inner.current_frame());
            return None;
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            self.failed_keys
                .insert(key.to_string(), self.inner.current_frame());
            return None;
        };
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            self.failed_keys
                .insert(key.to_string(), self.inner.current_frame());
            return None;
        }
        let dims = [w as usize, h as usize];
        let color_img = ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw());
        let handle = ctx.load_texture(key, color_img, options);
        let id = handle.id();
        self.insert(key.to_string(), handle);
        Some((id, dims))
    }

    /// 按主题优先从 `assets/v22/` 加载高清背景图，缺失时无缝回退至旧版资产路径。
    pub fn load_theme_backdrop(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        theme: ThemeId,
    ) -> Option<(TextureId, [usize; 2])> {
        let key = format!("v22_backdrop_{}", theme.as_str());
        if let Some(h) = self.inner.get(&key) {
            return Some((h.id(), h.size()));
        }
        let path = locator.resolve_theme_backdrop(theme)?;
        self.load_or_get_file_with_size(ctx, &key, &path, TextureOptions::LINEAR)
    }

    /// 按主题加载无缝微肌理（`tex-obsidian-grain.png` / `tex-xuan-paper.png` / `tex-slate-matte.png`），缺失时自动回退程序化蓝噪点。
    pub fn load_theme_micro_texture(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
        theme: ThemeId,
    ) -> TextureId {
        let key = format!("v22_micro_{}", theme.as_str());
        if let Some(h) = self.inner.get(&key) {
            return h.id();
        }
        if let Some(path) = locator.resolve_micro_texture(theme) {
            if let Some(id) =
                self.load_or_get_file(ctx, &key, &path, TextureOptions::LINEAR_REPEAT)
            {
                return id;
            }
        }
        self.ensure_procedural_grain(ctx)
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
            "v22_hero_{}_{}",
            if is_private { "priv" } else { "pub" },
            theme.as_str()
        );
        let (id, sz) = self.load_or_get_file_with_size(ctx, &key, &path, TextureOptions::LINEAR)?;
        Some((id, sz, is_private))
    }

    /// 加载公私双轨 Sprite Atlas 纹理与 UV 元数据（供 Welcome Hero 材质徽章与主题标签复用）。
    pub fn load_badge_atlas(
        &mut self,
        ctx: &Context,
        locator: &V22AssetLocator,
    ) -> Option<(TextureId, Arc<SpriteAtlasMetadata>)> {
        let (img_path, meta_path, primary_id) = locator.resolve_badge_atlas()?;
        let cache_key = format!("v22_atlas_{}", img_path.to_string_lossy());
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
                let v = (h & 0xFF) as u8;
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
        self.grain_loaded = false;
        self.cached_atlas_meta = None;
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
// v2.2 资产目录定位器（公私双轨：动态皮肤清单优先 + 公开大肥鱼默认资产优雅回退）
// ═════════════════════════════════════════════════════════════════════════════

/// 自动发现 `assets/v22/` 公开资产目录与可选私享 `skin-assets-manifest.json` 覆盖层的定位器。
#[derive(Debug, Clone, Default)]
pub struct V22AssetLocator {
    search_dirs: Vec<PathBuf>,
    fallback_dirs: Vec<PathBuf>,
    skin_override: Option<DiscoveredSkinOverride>,
}

#[allow(dead_code)]
impl V22AssetLocator {
    /// 通用运行时自动发现入口（从环境变量、`config.json` 与仓库目录动态探测，源码零硬编码私密路径）。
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

    /// 可注入目录的显式构造入口（供主程序启动与单元测试精确验证公私双轨切换逻辑）。
    pub fn discover_with_options(
        app_root: Option<&Path>,
        explicit_skin_dir: Option<&Path>,
        explicit_soul_root: Option<&Path>,
    ) -> Self {
        let mut search_dirs = Vec::new();
        let mut fallback_dirs = Vec::new();
        let mut config_candidates = Vec::new();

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
                config_candidates.push(root.join("config.json"));
                config_candidates.push(root.join("data").join("config.json"));
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                search_dirs.push(dir.join("assets").join("v22"));
                fallback_dirs.push(dir.join("assets"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            search_dirs.push(cwd.join("assets").join("v22"));
            search_dirs.push(
                cwd.join("native")
                    .join("agent-soul-desktop")
                    .join("assets")
                    .join("v22"),
            );
            search_dirs.push(cwd.join("src").join("web").join("assets").join("v22"));
            fallback_dirs.push(cwd.join("src").join("web").join("assets"));
            config_candidates.push(cwd.join("config.json"));
        }

        // 动态探测可选私享皮肤清单：1) 显式环境变量/参数 -> 2) config.json 可选 skinAssetsDir -> 3) <soulRoot>/51-形象/皮肤资产/*/skin-assets-manifest.json
        let mut skin_override = explicit_skin_dir.and_then(load_skin_manifest_from_path);
        let mut discovered_soul_root: Option<PathBuf> = explicit_soul_root.map(Path::to_path_buf);

        if skin_override.is_none() || discovered_soul_root.is_none() {
            for cfg_path in &config_candidates {
                if !cfg_path.is_file() {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(cfg_path) else {
                    continue;
                };
                let Ok(val) = serde_json::from_str::<serde_json::Value>(
                    raw.trim_start_matches('\u{feff}'),
                ) else {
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
                        skin_override = load_skin_manifest_from_path(Path::new(dir_str));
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

        if skin_override.is_none() {
            if let Some(ref sroot) = discovered_soul_root {
                skin_override = scan_soul_root_skin_override(sroot);
            }
        }

        Self {
            search_dirs,
            fallback_dirs,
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
        let skin_override = explicit_skin_dir
            .and_then(load_skin_manifest_from_path)
            .or_else(|| explicit_soul_root.and_then(scan_soul_root_skin_override));
        Self {
            search_dirs: vec![public_v22_dir],
            fallback_dirs: Vec::new(),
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
            .unwrap_or("DeepSeek Whale · 公开默认套组")
    }

    /// 定位任意 `assets/v22/<name>` 文件（缺失时返回 `None`，绝不 panic）。
    pub fn resolve_v22(&self, filename: &str) -> Option<PathBuf> {
        for dir in &self.search_dirs {
            let p = dir.join(filename);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    /// 定位四界主题高清舞台背景图（优先 `assets/v22/` 实盘产物，缺失时优雅回退旧版资产）。
    pub fn resolve_theme_backdrop(&self, theme: ThemeId) -> Option<PathBuf> {
        let v22_candidates: &[&str] = match theme {
            ThemeId::AstralLiquidGlass => &[
                "bg-astral-study-v22.webp",
                "bg-astral-liquid-glass.webp",
                "bg-astral-study-v22.png",
            ],
            ThemeId::NeoCeladonEditorial => &[
                "bg-celadon-editorial-v22.webp",
                "bg-neo-celadon-editorial.webp",
                "bg-celadon-editorial-v22.png",
            ],
            ThemeId::KineticMonolith => &[
                "bg-kinetic-monolith-v22.webp",
                "bg-kinetic-monolith.webp",
                "bg-kinetic-monolith-v22.png",
            ],
            ThemeId::DeepSeekWhale => &[
                "bg-deep-whale-v22.webp",
                "bg-deepseek-whale-v2.webp",
                "bg-deep-whale-v22.png",
            ],
        };
        for name in v22_candidates {
            if let Some(p) = self.resolve_v22(name) {
                return Some(p);
            }
        }
        let legacy = theme.legacy_backdrop_filename();
        for dir in &self.fallback_dirs {
            let p = dir.join(legacy);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    /// 定位无缝微肌理文件（宣纸 / 墨曜颗粒 / 碳黑磨砂）。
    pub fn resolve_micro_texture(&self, theme: ThemeId) -> Option<PathBuf> {
        let candidates: &[&str] = match theme {
            ThemeId::NeoCeladonEditorial => &["tex-xuan-paper.png", "tex-xuan-paper.webp"],
            ThemeId::KineticMonolith => &["tex-slate-matte.png", "tex-obsidian-grain.png"],
            ThemeId::AstralLiquidGlass => &["tex-obsidian-grain.png", "tex-slate-matte.png"],
            ThemeId::DeepSeekWhale => &["tex-obsidian-grain.png", "tex-slate-matte.png"],
        };
        for name in candidates {
            if let Some(p) = self.resolve_v22(name) {
                return Some(p);
            }
        }
        None
    }

    /// 定位极光氛围叠加图（`tex-astral-aurora.webp`）。
    pub fn resolve_aurora_texture(&self) -> Option<PathBuf> {
        self.resolve_v22("tex-astral-aurora.webp")
    }

    /// 定位 Welcome Hero 艺术横幅：命中私享皮肤清单则优先覆盖，否则回退公开默认「大肥鱼」昼/夜双版。
    pub fn resolve_welcome_hero(&self, theme: ThemeId) -> Option<(PathBuf, bool)> {
        let theme_key = match theme {
            ThemeId::AstralLiquidGlass => "astral-study",
            ThemeId::NeoCeladonEditorial => "celadon-editorial",
            ThemeId::KineticMonolith => "kinetic-monolith",
            ThemeId::DeepSeekWhale => "deep-whale",
        };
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
                .get(theme_key)
                .or_else(|| ov.manifest.assets.welcome_heroes.get(fallback_key));
            if let Some(rel_name) = rel {
                if let Some(p) = resolve_safe_child(&ov.base_dir, rel_name) {
                    return Some((p, true));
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
                    resolve_safe_child(&ov.base_dir, &atlas.image),
                    resolve_safe_child(&ov.base_dir, &atlas.metadata),
                ) {
                    return Some((img, meta, atlas.primary_core_badge_id.clone()));
                }
            }
        }
        let img = self.resolve_v22("atlas-badges-whale-v22.png")?;
        let meta = self.resolve_v22("atlas-badges-whale-v22.json")?;
        Some((img, meta, Some("whale_core".to_string())))
    }

    /// 定位品牌应用图标（默认 256px / 64px，优先私享皮肤清单覆盖，否则公开大肥鱼图标）。
    pub fn resolve_app_icon(&self, size: u32) -> Option<(PathBuf, bool)> {
        let size_key = size.to_string();
        if let Some(ov) = &self.skin_override {
            if let Some(icon) = &ov.manifest.assets.app_icon {
                if let Some(rel) = icon.sizes.get(&size_key) {
                    if let Some(p) = resolve_safe_child(&ov.base_dir, rel) {
                        return Some((p, true));
                    }
                }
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

/// 防止 manifest 相对路径逃逸出皮肤目录，只允许安全子路径存在文件。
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

fn load_skin_manifest_from_path(path: &Path) -> Option<DiscoveredSkinOverride> {
    let (manifest_file, base_dir) = if path.is_file() {
        (path.to_path_buf(), path.parent()?.to_path_buf())
    } else if path.is_dir() {
        let f = path.join("skin-assets-manifest.json");
        if !f.is_file() {
            return None;
        }
        (f, path.to_path_buf())
    } else {
        return None;
    };
    let raw = fs::read_to_string(&manifest_file).ok()?;
    let manifest: SkinAssetsManifest =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    if manifest.skin_id.trim().is_empty() && manifest.assets.welcome_heroes.is_empty() {
        return None;
    }
    Some(DiscoveredSkinOverride { base_dir, manifest })
}

/// 动态扫描 `<soulRoot>/51-形象/皮肤资产/*/skin-assets-manifest.json`（按 `priority` 降序选最高优先级合法皮肤包）。
fn scan_soul_root_skin_override(soul_root: &Path) -> Option<DiscoveredSkinOverride> {
    let skins_root = soul_root.join("51-形象").join("皮肤资产");
    let entries = fs::read_dir(&skins_root).ok()?;
    let mut best: Option<DiscoveredSkinOverride> = None;
    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_dir() {
            continue;
        }
        if let Some(cand) = load_skin_manifest_from_path(&p) {
            let take = match &best {
                None => true,
                Some(cur) => cand.manifest.priority > cur.manifest.priority,
            };
            if take {
                best = Some(cand);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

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
            assert!(
                v.pos.x >= rect.left() - 0.01 && v.pos.x <= rect.right() + 0.01,
                "vertex x out of rect: {}",
                v.pos.x
            );
            assert!(
                v.pos.y >= rect.top() - 0.01 && v.pos.y <= rect.bottom() + 0.01,
                "vertex y out of rect: {}",
                v.pos.y
            );
            assert!(
                v.uv.x >= uv.left() - 1e-5 && v.uv.x <= uv.right() + 1e-5,
                "uv.x out of bounds: {}",
                v.uv.x
            );
            assert!(
                v.uv.y >= uv.top() - 1e-5 && v.uv.y <= uv.bottom() + 1e-5,
                "uv.y out of bounds: {}",
                v.uv.y
            );
        }

        let top_left_corner = rect.left_top();
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.pos.distance(top_left_corner) > 2.5),
            "rounded mesh must clip sharp outer corner"
        );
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
        assert!(
            !cache.contains("tex_b"),
            "oldest untouched tex_b must be evicted"
        );
        assert!(cache.contains("tex_a"));
        assert!(cache.contains("tex_c"));
        assert!(cache.total_bytes() <= cache.max_bytes());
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
    fn skin_manifest_private_override_and_public_whale_fallback() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(42);
        let root = std::env::temp_dir().join(format!("agentsoul_v22_skin_test_{nonce}"));
        let pub_dir = root.join("public_v22");
        let priv_dir = root.join("soul_root").join("51-形象").join("皮肤资产").join("custom-skin");
        fs::create_dir_all(&pub_dir).unwrap();
        fs::create_dir_all(&priv_dir).unwrap();

        // 写入公开大肥鱼默认资产占位文件
        for fname in [
            "hero-welcome-whale-night-v22.webp",
            "hero-welcome-whale-celadon-v22.webp",
            "atlas-badges-whale-v22.png",
            "atlas-badges-whale-v22.json",
            "agentsoul-whale-256.png",
            "bg-astral-study-v22.webp",
            "tex-xuan-paper.png",
        ] {
            fs::write(pub_dir.join(fname), b"stub-public").unwrap();
        }

        // 1. 缺失私享皮肤时，必须优雅回退公开大肥鱼资产
        let loc_pub = V22AssetLocator::from_dirs_for_test(pub_dir.clone(), None, None);
        assert!(!loc_pub.has_private_skin());
        let (hero_night, is_priv_n) = loc_pub
            .resolve_welcome_hero(ThemeId::AstralLiquidGlass)
            .expect("public night hero must resolve");
        assert!(!is_priv_n);
        assert!(hero_night.ends_with("hero-welcome-whale-night-v22.webp"));
        let (hero_day, is_priv_d) = loc_pub
            .resolve_welcome_hero(ThemeId::NeoCeladonEditorial)
            .expect("public day hero must resolve");
        assert!(!is_priv_d);
        assert!(hero_day.ends_with("hero-welcome-whale-celadon-v22.webp"));
        let (atlas_img, _, primary_id) = loc_pub
            .resolve_badge_atlas()
            .expect("public whale atlas must resolve");
        assert!(atlas_img.ends_with("atlas-badges-whale-v22.png"));
        assert_eq!(primary_id.as_deref(), Some("whale_core"));

        // 2. 存在合法 skin-assets-manifest.json 时，优先加载私享皮肤覆盖
        for fname in [
            "hero-private-night.webp",
            "hero-private-day.webp",
            "atlas-private.png",
            "atlas-private.json",
            "icon-256.png",
        ] {
            fs::write(priv_dir.join(fname), b"stub-private").unwrap();
        }
        let manifest_json = r#"{
            "schema": "agentsoul.skin-assets-manifest.v2.2",
            "skinId": "custom-private-v22",
            "displayName": "Custom Private Skin",
            "priority": 100,
            "assets": {
                "appIcon": { "sizes": { "256": "icon-256.png" } },
                "welcomeHeroes": {
                    "astral-study": "hero-private-night.webp",
                    "celadon-editorial": "hero-private-day.webp"
                },
                "badgeAtlas": {
                    "image": "atlas-private.png",
                    "metadata": "atlas-private.json",
                    "primaryCoreBadgeId": "crystal_butterfly"
                }
            }
        }"#;
        fs::write(priv_dir.join("skin-assets-manifest.json"), manifest_json).unwrap();

        let soul_root = root.join("soul_root");
        let loc_priv =
            V22AssetLocator::from_dirs_for_test(pub_dir.clone(), None, Some(&soul_root));
        assert!(loc_priv.has_private_skin());
        assert_eq!(loc_priv.active_skin_display_name(), "Custom Private Skin");
        let (p_hero_n, is_priv) = loc_priv
            .resolve_welcome_hero(ThemeId::AstralLiquidGlass)
            .unwrap();
        assert!(is_priv);
        assert!(p_hero_n.ends_with("hero-private-night.webp"));
        let (p_hero_d, is_priv_day) = loc_priv
            .resolve_welcome_hero(ThemeId::NeoCeladonEditorial)
            .unwrap();
        assert!(is_priv_day);
        assert!(p_hero_d.ends_with("hero-private-day.webp"));
        let (p_atlas, _, p_core) = loc_priv.resolve_badge_atlas().unwrap();
        assert!(p_atlas.ends_with("atlas-private.png"));
        assert_eq!(p_core.as_deref(), Some("crystal_butterfly"));
        let (p_icon, p_icon_priv) = loc_priv.resolve_app_icon(256).unwrap();
        assert!(p_icon_priv);
        assert!(p_icon.ends_with("icon-256.png"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sprite_atlas_uv_slice_lookup_and_alias_fallback() {
        let meta: SpriteAtlasMetadata = serde_json::from_str(
            r#"{
                "schema": "agentsoul.sprite-atlas.v2.2",
                "width": 1024,
                "height": 1024,
                "sprites": [
                    {"id": "whale_core", "u0": 0.0, "v0": 0.0, "u1": 0.25, "v1": 0.25},
                    {"id": "cinnabar_seal_hun", "u0": 0.25, "v0": 0.25, "u1": 0.5, "v1": 0.5}
                ]
            }"#,
        )
        .unwrap();
        let uv_core = meta.uv_for("brand_core").expect("brand_core alias must resolve");
        assert!((uv_core.left() - 0.0).abs() < 1e-5 && (uv_core.right() - 0.25).abs() < 1e-5);
        let uv_seal = meta.uv_for("cinnabar_seal").expect("cinnabar_seal alias must resolve");
        assert!((uv_seal.left() - 0.25).abs() < 1e-5 && (uv_seal.top() - 0.25).abs() < 1e-5);
    }
}
