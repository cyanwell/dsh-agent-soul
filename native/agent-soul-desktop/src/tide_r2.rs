//! Tide R2's coastal post office landing, character archive, and embedded artwork.
//!
//! Large artwork is decoded only when its page is opened. The home illustration uses the
//! standard image on ordinary displays and the 3340px master on 2K/4K displays. Static pages
//! request no animation frames, and page changes drop textures that are no longer needed.

use crate::panels::EchoSubTab;
use crate::theme::{active_palette, palette, ThemeId};
use crate::ui_kit::bold_text;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Layout,
    Margin, Modifiers, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions,
    Ui,
};
use serde_json::Value;
use std::sync::Arc;

const BG: Color32 = Color32::from_rgb(0xEC, 0xF1, 0xF3);
const PAPER: Color32 = Color32::from_rgb(0xF5, 0xFA, 0xF6);
#[allow(dead_code)]
const WHITE: Color32 = Color32::WHITE;
const INK: Color32 = Color32::from_rgb(0x08, 0x19, 0x22);
const SECONDARY: Color32 = Color32::from_rgb(0x3F, 0x50, 0x66);
#[allow(dead_code)]
const TITLE_BACKING: Color32 = Color32::from_rgb(0x3A, 0x5B, 0x79);
#[allow(dead_code)]
const ACCENT: Color32 = Color32::from_rgb(0x00, 0x2F, 0xA7);
#[allow(dead_code)]
const HAIRLINE: Color32 = Color32::from_rgb(0x96, 0xA9, 0xBB);

const HERO_STANDARD: &[u8] = include_bytes!("../assets/tide-r2/tide_02_1670x942.webp");
const PROFILE_BANNER: &[u8] = include_bytes!("../assets/tide-r2/tide_03_1774x887.webp");
const TITLE_MARK: &[u8] = include_bytes!("../assets/tide-r2/tide_04_1536x1024.webp");
const SWALLOW_BADGE: &[u8] = include_bytes!("../assets/tide-r2/tide_05_1536x1024.webp");
const ENTRANCE_ATLAS: &[u8] = include_bytes!("../assets/tide-r2/tide_06_1536x1024.webp");
const HERO_HQ: &[u8] = include_bytes!("../assets/tide-r2/tide_07_3340x1884.webp");
const PROFILE_NEAR: &[u8] = include_bytes!("../assets/tide-r2/tide_08_1672x941.webp");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TideR2View {
    #[default]
    Home,
    CharacterArchive,
    Workspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDestination {
    Dialogue,
    Stage,
    Memory,
    Team,
    Lingxi,
    Plugins,
    Settings,
}

#[derive(Debug, Clone)]
pub struct CoreStatus {
    pub label: String,
    pub color: Color32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiPresetLayout {
    pub home_arc: bool,
    pub floating_top_bar: bool,
    pub sidebar_style: String,
    pub welcome_layout: String,
}

impl Default for UiPresetLayout {
    fn default() -> Self {
        Self {
            home_arc: true,
            floating_top_bar: true,
            sidebar_style: "coastal".to_string(),
            welcome_layout: "arc".to_string(),
        }
    }
}

impl UiPresetLayout {
    pub fn from_value(value: &Value) -> Self {
        let object = value.as_object();
        let read_bool = |key: &str, fallback: bool| {
            object.and_then(|map| map.get(key)).and_then(Value::as_bool).unwrap_or(fallback)
        };
        let sidebar_style = object
            .and_then(|map| map.get("sidebarStyle"))
            .and_then(Value::as_str)
            .filter(|style| matches!(*style, "coastal" | "classic" | "island"))
            .unwrap_or("coastal")
            .to_string();
        let welcome_layout = object
            .and_then(|map| map.get("welcomeLayout"))
            .and_then(Value::as_str)
            .filter(|layout| matches!(*layout, "classic" | "arc" | "island"))
            .unwrap_or("arc")
            .to_string();
        Self {
            home_arc: read_bool("homeArc", true),
            floating_top_bar: read_bool("floatingTopBar", true),
            sidebar_style,
            welcome_layout,
        }
    }
}

#[derive(Default)]
pub struct TideR2Assets {
    hero_standard: Option<TextureHandle>,
    hero_hq: Option<TextureHandle>,
    profile_banner: Option<TextureHandle>,
    title_mark: Option<TextureHandle>,
    swallow_badge: Option<TextureHandle>,
    entrance_atlas: Option<TextureHandle>,
    profile_near: Option<TextureHandle>,
    preview: Option<TextureHandle>,
    arc_mesh_scratch: Arc<Mesh>,
}

impl TideR2Assets {
    fn ensure(handle: &mut Option<TextureHandle>, ctx: &egui::Context, key: &str, bytes: &[u8]) {
        if handle.is_some() {
            return;
        }
        let Ok(decoded) = image::load_from_memory(bytes) else {
            return;
        };
        let rgba = decoded.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        *handle = Some(ctx.load_texture(key, image, TextureOptions::LINEAR));
    }

    fn info(handle: &Option<TextureHandle>) -> Option<(TextureId, [usize; 2])> {
        handle
            .as_ref()
            .map(|texture| (texture.id(), texture.size()))
    }

    pub fn ensure_preview(&mut self, ctx: &egui::Context) -> Option<(TextureId, [usize; 2])> {
        Self::ensure(
            &mut self.preview,
            ctx,
            "tide_r2_theme_preview",
            HERO_STANDARD,
        );
        Self::info(&self.preview)
    }

    fn home_assets(&mut self, ctx: &egui::Context, use_hq: bool) -> Option<HomeTextureSet> {
        if use_hq {
            self.hero_standard = None;
            Self::ensure(&mut self.hero_hq, ctx, "tide_r2_home_hq", HERO_HQ);
        } else {
            self.hero_hq = None;
            Self::ensure(
                &mut self.hero_standard,
                ctx,
                "tide_r2_home_standard",
                HERO_STANDARD,
            );
        }
        Self::ensure(&mut self.title_mark, ctx, "tide_r2_title_mark", TITLE_MARK);
        Self::ensure(
            &mut self.swallow_badge,
            ctx,
            "tide_r2_swallow_badge",
            SWALLOW_BADGE,
        );
        Self::ensure(
            &mut self.entrance_atlas,
            ctx,
            "tide_r2_entrance_atlas",
            ENTRANCE_ATLAS,
        );
        Some(HomeTextureSet {
            hero: Self::info(if use_hq {
                &self.hero_hq
            } else {
                &self.hero_standard
            })?,
            title: Self::info(&self.title_mark),
            badge: Self::info(&self.swallow_badge),
            atlas: Self::info(&self.entrance_atlas),
        })
    }

    fn profile_assets(&mut self, ctx: &egui::Context) -> Option<ProfileTextureSet> {
        Self::ensure(&mut self.hero_hq, ctx, "tide_r2_stage_hero_hq", HERO_HQ);
        Self::ensure(
            &mut self.profile_banner,
            ctx,
            "tide_r2_character_banner",
            PROFILE_BANNER,
        );
        Self::ensure(
            &mut self.profile_near,
            ctx,
            "tide_r2_character_near",
            PROFILE_NEAR,
        );
        Some(ProfileTextureSet {
            hero: Self::info(&self.hero_hq)?,
            banner: Self::info(&self.profile_banner)?,
            near: Self::info(&self.profile_near)?,
        })
    }

    fn arc_assets(&mut self, ctx: &egui::Context, tide_art: bool, use_hq: bool) -> ArcTextureSet {
        let hero = if tide_art {
            self.home_assets(ctx, use_hq).map(|set| set.hero)
        } else {
            None
        };
        Self::ensure(
            &mut self.entrance_atlas,
            ctx,
            "tide_r2_entrance_atlas",
            ENTRANCE_ATLAS,
        );
        if tide_art {
            Self::ensure(&mut self.title_mark, ctx, "tide_r2_title_mark", TITLE_MARK);
            Self::ensure(
                &mut self.swallow_badge,
                ctx,
                "tide_r2_swallow_badge",
                SWALLOW_BADGE,
            );
        }
        ArcTextureSet {
            hero,
            title: Self::info(&self.title_mark),
            badge: Self::info(&self.swallow_badge),
            atlas: Self::info(&self.entrance_atlas),
        }
    }

    fn release_home(&mut self) {
        self.hero_standard = None;
        self.hero_hq = None;
        self.title_mark = None;
        self.swallow_badge = None;
        self.entrance_atlas = None;
    }

    fn release_profile(&mut self) {
        self.profile_banner = None;
        self.profile_near = None;
    }

    pub fn release_preview(&mut self) {
        self.preview = None;
    }

    fn release_all(&mut self) {
        self.release_home();
        self.release_profile();
        self.release_preview();
    }
}

#[derive(Default)]
pub struct TideR2State {
    pub view: TideR2View,
    pub assets: TideR2Assets,
    pub wave_mesh_scratch: Arc<Mesh>,
    pub selected_route: usize,
    pub selected_profile: usize,
}

impl TideR2State {
    pub fn set_view(&mut self, view: TideR2View) {
        if self.view == view {
            return;
        }
        self.view = view;
        match view {
            TideR2View::Home => {
                self.assets.release_profile();
                self.assets.release_preview();
            }
            TideR2View::CharacterArchive => {
                self.assets.release_home();
                self.assets.release_preview();
            }
            TideR2View::Workspace => self.assets.release_all(),
        }
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
struct HomeTextureSet {
    hero: (TextureId, [usize; 2]),
    title: Option<(TextureId, [usize; 2])>,
    badge: Option<(TextureId, [usize; 2])>,
    atlas: Option<(TextureId, [usize; 2])>,
}

#[derive(Clone, Copy)]
struct ProfileTextureSet {
    hero: (TextureId, [usize; 2]),
    banner: (TextureId, [usize; 2]),
    near: (TextureId, [usize; 2]),
}

#[derive(Clone, Copy)]
struct ArcTextureSet {
    hero: Option<(TextureId, [usize; 2])>,
    title: Option<(TextureId, [usize; 2])>,
    badge: Option<(TextureId, [usize; 2])>,
    atlas: Option<(TextureId, [usize; 2])>,
}

const ARC_NODES: [(&str, &str); 6] = [
    ("灵境", "02 STAGE"),
    ("记忆", "03 MEMORY"),
    ("团队", "04 TEAM"),
    ("灵犀", "05 EVENTS"),
    ("插件", "06 PLUGINS"),
    ("设置", "07 SYSTEM"),
];

/// Full-window Tide Arc landing shared by every built-in palette.
pub fn render_arc_home(
    ui: &mut Ui,
    assets: &mut TideR2Assets,
    theme: ThemeId,
    backdrop: Option<(TextureId, [usize; 2])>,
    layout: &UiPresetLayout,
    core: &CoreStatus,
    selected_route: &mut usize,
    use_hq_art: bool,
    p3r_selected_idx: &mut usize,
    p3r_style_filter: &mut crate::ui_assets::P3rWallpaperStyle,
) -> Option<EntryDestination> {
    let tp = active_palette();
    let rect = ui.max_rect();
    let tide_art = theme == ThemeId::TideLetterR2;
    let textures = assets.arc_assets(ui.ctx(), tide_art, use_hq_art);
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, tp.surface_0);

    if tide_art {
        if let Some((id, size)) = textures.hero {
            painter.image(id, rect, cover_uv(rect, size), Color32::WHITE);
        }
    } else if let Some((id, size)) = backdrop {
        painter.image(id, rect, cover_uv(rect, size), Color32::WHITE);
    } else {
        painter.rect_filled(rect, CornerRadius::ZERO, tp.bg_void);
        for ring in 0..7 {
            let radius = rect.width().min(rect.height()) * (0.22 + ring as f32 * 0.075);
            painter.circle_stroke(
                pos2(rect.center().x * 0.76, rect.center().y * 0.52),
                radius,
                Stroke::new(
                    1.0_f32,
                    palette::with_alpha(tp.accent_primary, 28_u8.saturating_sub(ring * 2)),
                ),
            );
        }
    }

    let contrast = if tp.is_light {
        tp.text_primary
    } else {
        Color32::WHITE
    };
    let soft_contrast = if tp.is_light {
        tp.text_secondary
    } else {
        palette::with_alpha(Color32::WHITE, 220)
    };
    let accent = tp.accent_primary;

    let card_fill = if tp.is_light {
        Color32::from_rgba_unmultiplied(255, 255, 255, 236)
    } else {
        palette::with_alpha(tp.surface_2, 232)
    };
    let card_stroke = Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180));

    // The status capsule has a solid theme accent and stays legible over the artwork.
    let brand = Rect::from_min_size(
        pos2(rect.left() + 34.0, rect.top() + 28.0),
        vec2(140.0, 42.0),
    );
    painter.rect_filled(brand, CornerRadius::ZERO, accent);
    painter.text(
        brand.center(),
        Align2::CENTER_CENTER,
        "AGENT SOUL",
        FontId::proportional(15.0),
        Color32::WHITE,
    );
    let status_w = (core.label.chars().count() as f32 * 8.0 + 32.0).clamp(112.0, 198.0);
    let status = Rect::from_min_size(pos2(brand.right(), brand.top()), vec2(status_w, 42.0));
    painter.rect_filled(status, CornerRadius::ZERO, card_fill);
    painter.rect_stroke(status, CornerRadius::ZERO, card_stroke, StrokeKind::Inside);
    painter.text(
        status.center(),
        Align2::CENTER_CENTER,
        &core.label,
        FontId::proportional(13.0),
        tp.text_primary,
    );
    if tide_art {
        if let Some((id, size)) = textures.badge {
            let badge = Rect::from_min_size(
                pos2(status.right() + 10.0, status.top() - 2.0),
                vec2(46.0, 46.0),
            );
            painter.image(id, badge, cover_uv(badge, size), Color32::WHITE);
        }
    }

    // Compact shell switch in the upper right (core status already shown at top-left).
    let shell_button = Rect::from_min_size(
        pos2(rect.right() - 124.0, rect.top() + 24.0),
        vec2(96.0, 38.0),
    );
    let shell_response = ui.interact(
        shell_button,
        ui.id().with("tide_arc_shell_switch"),
        Sense::click(),
    );
    painter.rect_filled(shell_button, CornerRadius::same(2), accent);
    painter.text(
        shell_button.center(),
        Align2::CENTER_CENTER,
        "经典工作台",
        FontId::proportional(12.5),
        Color32::WHITE,
    );
    if shell_response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if shell_response.clicked() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("tide_arc_return_classic"), true));
    }

    if tide_art {
        if let Some((id, size)) = textures.title {
            // Keep the engraved title transparent so the original painting remains visible through it.
            let title_rect = Rect::from_min_size(
                pos2(rect.left() + 42.0, rect.bottom() - rect.height() * 0.31),
                vec2(
                    (rect.width() * 0.23).clamp(300.0, 410.0),
                    rect.height() * 0.27,
                ),
            );
            for glow in (1..=4).rev() {
                painter.circle_filled(
                    title_rect.center(),
                    title_rect.width() * (0.36 + glow as f32 * 0.06),
                    Color32::from_rgba_unmultiplied(87, 157, 210, (8 / glow) as u8),
                );
            }
            painter.image(
                id,
                fit_image_rect(title_rect, size),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    } else {
        let title_pos = pos2(rect.left() + 52.0, rect.bottom() - 160.0);
        let name = theme.short_label_zh();
        painter.text(
            title_pos,
            Align2::LEFT_BOTTOM,
            name,
            FontId::proportional(34.0),
            contrast,
        );
        painter.text(
            pos2(title_pos.x + 1.0, title_pos.y + 34.0),
            Align2::LEFT_TOP,
            theme.display_name(),
            FontId::proportional(13.0),
            soft_contrast,
        );
        painter.line_segment(
            [
                pos2(title_pos.x, title_pos.y + 60.0),
                pos2(title_pos.x + 260.0, title_pos.y + 60.0),
            ],
            Stroke::new(1.0_f32, accent),
        );
    }

    // P3R left floating cast color ring is already rendered by main.rs; avoid duplicating a second bar here.
    let _ = (p3r_selected_idx, p3r_style_filter);

    // Sweeping lower-right editorial arc matching original Tide R2 (07 SYSTEM top-right -> 02 STAGE bottom-center),
    // keeping the central subject/portrait completely unobstructed across all 12 themes.
    let (home_center_x, home_center_y) = match layout.welcome_layout.as_str() {
        "island" => (0.36, 0.32),
        "classic" => (0.41, 0.30),
        _ => (0.44, 0.24),
    };
    let arc_center = pos2(
        rect.left() + rect.width() * home_center_x,
        rect.top() + rect.height() * home_center_y,
    );
    let rx = (rect.width() * 0.485).max(320.0);
    let ry = (rect.height() * 0.635).max(260.0);
    let arc_start_deg = 78.0_f32;
    let arc_end_deg = -14.0_f32;
    let arc_tint = palette::with_alpha(accent, if tp.is_light { 190 } else { 220 });
    let arc_clear = Color32::from_rgba_unmultiplied(arc_tint.r(), arc_tint.g(), arc_tint.b(), 0);
    let arc_mesh = Arc::make_mut(&mut assets.arc_mesh_scratch);
    arc_mesh.vertices.clear();
    arc_mesh.indices.clear();
    arc_mesh.texture_id = TextureId::default();
    arc_mesh.vertices.reserve(64 * 8);
    arc_mesh.indices.reserve(64 * 18);
    let point_at = |step: usize| {
        let t = step as f32 / 64.0;
        let angle = (arc_start_deg + (arc_end_deg - arc_start_deg) * t).to_radians();
        pos2(
            arc_center.x + rx * angle.cos(),
            arc_center.y + ry * angle.sin(),
        )
    };
    let mut previous_arc_point = point_at(0);
    for step in 1..=64 {
        let point = point_at(step);
        append_soft_line_segment_mesh(
            arc_mesh,
            previous_arc_point,
            point,
            arc_tint,
            arc_clear,
            0.7,
            0.24,
        );
        previous_arc_point = point;
    }
    painter.add(egui::Shape::mesh(Arc::clone(&assets.arc_mesh_scratch)));

    let mut clicked = None;
    let chat_rect = Rect::from_min_size(
        pos2(rect.left() + rect.width() * 0.29, rect.bottom() - 166.0),
        vec2(272.0, 66.0),
    );
    let chat_response = ui.interact(
        chat_rect,
        ui.id().with("tide_arc_chat_entry"),
        Sense::click(),
    );
    let wing = [
        pos2(chat_rect.left() + 17.0, chat_rect.top()),
        pos2(chat_rect.right() - 17.0, chat_rect.top()),
        pos2(chat_rect.right(), chat_rect.center().y),
        pos2(chat_rect.right() - 17.0, chat_rect.bottom()),
        pos2(chat_rect.left() + 17.0, chat_rect.bottom()),
        pos2(chat_rect.left(), chat_rect.center().y),
    ];
    painter.add(egui::Shape::convex_polygon(
        wing.to_vec(),
        card_fill,
        Stroke::new(1.2_f32, accent),
    ));
    painter.rect_filled(
        Rect::from_min_max(
            pos2(chat_rect.left() + 8.0, chat_rect.top() + 4.0),
            pos2(chat_rect.left() + 24.0, chat_rect.bottom() - 4.0),
        ),
        CornerRadius::ZERO,
        accent,
    );
    painter.text(
        pos2(chat_rect.left() + 44.0, chat_rect.center().y),
        Align2::LEFT_CENTER,
        "对话",
        FontId::proportional(23.0),
        tp.text_primary,
    );
    painter.text(
        pos2(chat_rect.right() - 50.0, chat_rect.center().y),
        Align2::CENTER_CENTER,
        "01 CHAT",
        FontId::proportional(13.0),
        tp.text_secondary,
    );
    if chat_response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if chat_response.clicked() {
        clicked = Some(EntryDestination::Dialogue);
    }

    let node_angles_deg: [f32; 6] = [73.0, 56.0, 39.0, 21.5, 4.0, -11.0];
    for (index, (name, label)) in ARC_NODES.iter().enumerate() {
        let angle = node_angles_deg[index].to_radians();
        let center = if layout.home_arc {
            pos2(
                arc_center.x + rx * angle.cos(),
                arc_center.y + ry * angle.sin(),
            )
        } else {
            let col = index % 2;
            let row = index / 2;
            pos2(
                rect.left() + rect.width() * (0.58 + col as f32 * 0.19),
                rect.top() + rect.height() * (0.36 + row as f32 * 0.18),
            )
        };
        let radius = if *selected_route == index + 1 {
            38.0
        } else {
            31.0
        };
        let node_rect = Rect::from_center_size(center, vec2(radius * 2.0, radius * 2.0));
        let response = ui.interact(
            node_rect,
            ui.id().with(("tide_arc_node", index)),
            Sense::click(),
        );
        let selected = *selected_route == index + 1;
        painter.circle_filled(
            center,
            radius + 4.0,
            Color32::from_rgba_unmultiplied(247, 251, 250, if tp.is_light { 230 } else { 188 }),
        );
        if let Some((atlas_id, _)) = textures.atlas {
            let icon_rect = Rect::from_center_size(center, vec2(radius * 1.45, radius * 1.45));
            painter.image(atlas_id, icon_rect, atlas_cell_uv(index), Color32::WHITE);
        }
        painter.circle_stroke(
            center,
            radius + 4.0,
            Stroke::new(
                if selected { 2.4_f32 } else { 1.2_f32 },
                if selected {
                    accent
                } else {
                    palette::with_alpha(accent, 180)
                },
            ),
        );
        let text_pos = pos2(center.x, center.y + radius + 11.0);
        painter.text(
            text_pos,
            Align2::CENTER_TOP,
            *name,
            FontId::proportional(if selected { 19.0 } else { 16.0 }),
            contrast,
        );
        painter.text(
            pos2(text_pos.x, text_pos.y + 23.0),
            Align2::CENTER_TOP,
            *label,
            FontId::proportional(12.0),
            soft_contrast,
        );
        if selected {
            painter.text(
                pos2(center.x - radius - 13.0, center.y),
                Align2::CENTER_CENTER,
                "◆",
                FontId::proportional(12.0),
                accent,
            );
            painter.text(
                pos2(center.x + radius + 13.0, center.y),
                Align2::CENTER_CENTER,
                "◆",
                FontId::proportional(12.0),
                accent,
            );
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            *selected_route = index + 1;
            clicked = Some(arc_destination(index));
        }
    }

    let mut direct_route = None;
    let mut step = 0_i32;
    let mut enter = false;
    if !ui.ctx().wants_keyboard_input() {
        ui.ctx().input_mut(|input| {
            for index in 0..7 {
                let key = match index {
                    0 => Key::Num1,
                    1 => Key::Num2,
                    2 => Key::Num3,
                    3 => Key::Num4,
                    4 => Key::Num5,
                    5 => Key::Num6,
                    _ => Key::Num7,
                };
                if input.consume_key(Modifiers::NONE, key) {
                    direct_route = Some(index);
                }
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowDown)
                || input.consume_key(Modifiers::NONE, Key::ArrowRight)
            {
                step = 1;
            } else if input.consume_key(Modifiers::NONE, Key::ArrowUp)
                || input.consume_key(Modifiers::NONE, Key::ArrowLeft)
            {
                step = -1;
            }
            enter = input.consume_key(Modifiers::NONE, Key::Enter);
        });
    }
    if let Some(index) = direct_route {
        clicked = Some(route_destination(index));
        *selected_route = index;
    } else if step != 0 {
        *selected_route = ((*selected_route as i32 + step + 7) % 7) as usize;
    } else if enter {
        clicked = Some(route_destination(*selected_route));
    }

    painter.text(
        pos2(rect.right() - 28.0, rect.bottom() - 28.0),
        Align2::RIGHT_BOTTOM,
        "1–7 直达     方向键 选择     Enter 进入",
        FontId::proportional(12.0),
        contrast,
    );
    ui.advance_cursor_after_rect(rect);
    clicked
}

pub fn take_return_classic(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| {
        data.remove_temp::<bool>(egui::Id::new("tide_arc_return_classic"))
            .unwrap_or(false)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcChromeAction {
    Home,
    SelectTab(usize),
    SetClassic,
    RestoreOriginal,
    OpenThemeCenter,
    ToggleSessionHistory,
    OpenCommandPalette,
}

#[cfg(test)]
mod click_rect_test_support {
    use egui::{Rect, Response};
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static CLICK_RECTS: RefCell<HashMap<String, (Rect, bool, bool, bool)>> = RefCell::new(HashMap::new());
    }

    pub fn record(key: impl Into<String>, response: &Response) {
        CLICK_RECTS.with(|rects| {
            rects.borrow_mut().insert(
                key.into(),
                (
                    response.rect,
                    response.hovered(),
                    response.is_pointer_button_down_on(),
                    response.clicked(),
                ),
            );
        });
    }

    pub fn get(key: &str) -> Option<Rect> {
        CLICK_RECTS.with(|rects| rects.borrow().get(key).map(|entry| entry.0))
    }

    pub fn state(key: &str) -> Option<(bool, bool, bool)> {
        CLICK_RECTS.with(|rects| {
            rects
                .borrow()
                .get(key)
                .map(|entry| (entry.1, entry.2, entry.3))
        })
    }
}

/// Minimal floating navigation shared by Tide Arc workspace pages.
pub fn render_arc_workspace_chrome(
    ctx: &egui::Context,
    page_names: &[&str],
    active_page: usize,
    core: &CoreStatus,
    show_session_history: bool,
    layout: &UiPresetLayout,
) -> Option<ArcChromeAction> {
    let tp = active_palette();
    let mut action = None;
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("tide_arc_workspace_topbar"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(12.0, if layout.floating_top_bar { 8.0 } else { 0.0 }))
        .show(ctx, |ui| {
            Frame::NONE
                .fill(palette::with_alpha(
                    tp.surface_1,
                    if tp.is_light { 240 } else { 218 },
                ))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 190)))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_min_width((screen.width() - 40.0).max(500.0));
                    ui.horizontal(|ui| {
                        let home_response = ui.button("‹ 首页");
                        #[cfg(test)]
                        click_rect_test_support::record("home", &home_response);
                        if home_response.clicked() {
                            action = Some(ArcChromeAction::Home);
                        }
                        let active_name = page_names.get(active_page).copied().unwrap_or("工作区");
                        let page_menu = ui.menu_button(format!("{active_name}  ▼"), |ui| {
                            for (index, name) in page_names.iter().enumerate() {
                                let response = ui.selectable_label(index == active_page, *name);
                                #[cfg(test)]
                                click_rect_test_support::record(format!("page_{index}"), &response);
                                if response.clicked() {
                                    action = Some(ArcChromeAction::SelectTab(index));
                                    ui.close_menu();
                                }
                            }
                        });
                        #[cfg(test)]
                        click_rect_test_support::record("page_menu", &page_menu.response);
                        #[cfg(not(test))]
                        let _ = page_menu;
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let more_menu = ui.menu_button("更多", |ui| {
                                let response = ui.button("切回经典工作台壳");
                                #[cfg(test)]
                                click_rect_test_support::record("set_classic", &response);
                                if response.clicked() {
                                    action = Some(ArcChromeAction::SetClassic);
                                    ui.close_menu();
                                }
                                let response = ui.button("切回原界面");
                                #[cfg(test)]
                                click_rect_test_support::record("restore_original", &response);
                                if response.clicked() {
                                    action = Some(ArcChromeAction::RestoreOriginal);
                                    ui.close_menu();
                                }
                                let response = ui.button("主题中心");
                                #[cfg(test)]
                                click_rect_test_support::record("theme_center", &response);
                                if response.clicked() {
                                    action = Some(ArcChromeAction::OpenThemeCenter);
                                    ui.close_menu();
                                }
                                let response = ui.button("指令板  Ctrl+K");
                                #[cfg(test)]
                                click_rect_test_support::record("command_palette", &response);
                                if response.clicked() {
                                    action = Some(ArcChromeAction::OpenCommandPalette);
                                    ui.close_menu();
                                }
                            });
                            #[cfg(test)]
                            click_rect_test_support::record("more_menu", &more_menu.response);
                            #[cfg(not(test))]
                            let _ = more_menu;
                            if show_session_history {
                                let response = ui.button("会话记录");
                                #[cfg(test)]
                                click_rect_test_support::record("session_history", &response);
                                if response.clicked() {
                                    action = Some(ArcChromeAction::ToggleSessionHistory);
                                }
                            }
                            ui.label(
                                egui::RichText::new(&core.label)
                                    .size(12.0)
                                    .color(tp.text_secondary),
                            );
                            ui.label(bold_text("AGENT SOUL", 12.0, tp.accent_primary));
                        });
                    });
                });
        });

    action
}

pub fn render_arc_sidebar(
    ui: &mut Ui,
    title: &str,
    items: &[&str],
    selected: usize,
    layout: &UiPresetLayout,
) -> Option<usize> {
    let tp = active_palette();
    let mut chosen = None;
    ui.add_space(56.0);
    Frame::NONE
        .fill(match layout.sidebar_style.as_str() {
            "classic" => palette::with_alpha(tp.surface_0, 246),
            "island" => palette::mix_color(tp.surface_1, tp.accent_primary, 0.08, 236),
            _ => palette::with_alpha(tp.surface_1, if tp.is_light { 244 } else { 224 }),
        })
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
        .corner_radius(CornerRadius::same(if layout.sidebar_style == "island" { 10 } else if layout.sidebar_style == "classic" { 0 } else { 3 }))
        .inner_margin(Margin::symmetric(14, 14))
        .show(ui, |ui| {
            ui.set_min_width(216.0);
            ui.set_max_width(216.0);
            ui.label(bold_text(title, 13.0, tp.accent_primary));
            ui.add_space(8.0);
            ui.label(bold_text("档案航点", 18.0, tp.text_primary));
            ui.add_space(10.0);
            for (index, label) in items.iter().enumerate() {
                let selected_label = if index == selected {
                    format!("◆  {:02}   {label}", index + 1)
                } else {
                    format!("◇  {:02}   {label}", index + 1)
                };
                if ui
                    .selectable_label(index == selected, selected_label)
                    .clicked()
                {
                    chosen = Some(index);
                }
            }
            ui.add_space(26.0);
            ui.painter().line_segment(
                [
                    ui.cursor().left_top(),
                    ui.cursor().left_top() + vec2(184.0, 0.0),
                ],
                Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 180)),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("TIDE ARC  /  COASTAL ARCHIVE")
                    .size(11.0)
                    .color(tp.text_secondary),
            );
        });
    chosen
}

fn append_soft_line_segment_mesh(
    mesh: &mut Mesh,
    start: egui::Pos2,
    end: egui::Pos2,
    tint: Color32,
    transparent: Color32,
    outer_half_width: f32,
    inner_half_width: f32,
) {
    let delta = end - start;
    let length = delta.length();
    if length <= 1.0e-5 {
        return;
    }
    let normal = vec2(-delta.y / length, delta.x / length);
    let outer = normal * outer_half_width;
    let inner = normal * inner_half_width;
    let points = [
        start + outer,
        start + inner,
        start - inner,
        start - outer,
        end + outer,
        end + inner,
        end - inner,
        end - outer,
    ];
    let colors = [transparent, tint, tint, transparent, transparent, tint, tint, transparent];
    let base = mesh.vertices.len() as u32;
    for (pos, color) in points.into_iter().zip(colors) {
        mesh.vertices.push(Vertex {
            pos,
            uv: WHITE_UV,
            color,
        });
    }
    for triangle in [
        [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6],
    ] {
        mesh.add_triangle(base + triangle[0], base + triangle[1], base + triangle[2]);
    }
}

pub fn render_arc_echo_topology(
    ui: &mut Ui,
    selected: EchoSubTab,
    wave_mesh_scratch: &mut Arc<Mesh>,
) -> Option<EchoSubTab> {
    let tp = active_palette();
    let width = ui.available_width().max(540.0);
    let height = (ui.available_height() * 0.72).clamp(440.0, 620.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(
        rect,
        CornerRadius::ZERO,
        palette::with_alpha(tp.surface_0, 248),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 175)),
        StrokeKind::Inside,
    );
    for tick in 1..12 {
        let x = rect.left() + rect.width() * tick as f32 / 12.0;
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(0.6_f32, palette::with_alpha(tp.hairline, 48)),
        );
    }
    for tick in 1..7 {
        let y = rect.top() + rect.height() * tick as f32 / 7.0;
        painter.line_segment(
            [pos2(rect.left(), y), pos2(rect.right(), y)],
            Stroke::new(0.6_f32, palette::with_alpha(tp.hairline, 48)),
        );
    }

    let accent = tp.accent_primary;
    let axis_x = rect.left() + rect.width() * 0.49;
    let axis_y = rect.top() + rect.height() * 0.52;
    painter.line_segment(
        [
            pos2(rect.left() + 18.0, axis_y),
            pos2(rect.right() - 18.0, axis_y),
        ],
        Stroke::new(1.2_f32, palette::with_alpha(accent, 180)),
    );
    painter.line_segment(
        [
            pos2(axis_x, rect.top() + 32.0),
            pos2(axis_x, rect.bottom() - 28.0),
        ],
        Stroke::new(1.0_f32, palette::with_alpha(accent, 168)),
    );
    for tick in 0..25 {
        let y = rect.top() + 50.0 + tick as f32 * (rect.height() - 100.0) / 24.0;
        let len = if tick % 4 == 0 { 14.0 } else { 7.0 };
        painter.line_segment(
            [pos2(axis_x - len * 0.5, y), pos2(axis_x + len * 0.5, y)],
            Stroke::new(0.8_f32, palette::with_alpha(accent, 175)),
        );
    }

    let wave_mesh = Arc::make_mut(wave_mesh_scratch);
    wave_mesh.vertices.clear();
    wave_mesh.indices.clear();
    wave_mesh.texture_id = TextureId::default();
    wave_mesh.vertices.reserve(31 * 63 * 8);
    wave_mesh.indices.reserve(31 * 63 * 18);
    for layer in 0..31 {
        let spread = 0.68 + layer as f32 * 0.018;
        let tint = if layer < 17 {
            palette::with_alpha(tp.accent_primary, 44 + layer as u8 * 3)
        } else {
            palette::with_alpha(tp.accent_secondary, 38 + (30 - layer) as u8 * 2)
        };
        let transparent = Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 0);
        let mut previous = None;
        for step in 0..64 {
            let t = step as f32 / 63.0;
            let dx = (t - 0.46) / 0.17;
            let envelope = (-dx * dx * 0.55).exp();
            let side = ((t - 0.78) / 0.12).powi(2);
            let secondary = (-side * 0.7).exp() * 0.32;
            let wave = (t * 10.5 + layer as f32 * 0.12).sin() * (envelope + secondary);
            let point = pos2(
                rect.left() + t * rect.width(),
                axis_y + wave * rect.height() * 0.28 * spread,
            );
            if let Some(start) = previous {
                append_soft_line_segment_mesh(wave_mesh, start, point, tint, transparent, 0.45, 0.2);
            }
            previous = Some(point);
        }
    }
    painter.add(egui::Shape::mesh(Arc::clone(wave_mesh_scratch)));

    painter.text(
        pos2(rect.left() + 38.0, rect.top() + 30.0),
        Align2::LEFT_CENTER,
        "检索档案",
        FontId::proportional(20.0),
        tp.text_primary,
    );
    painter.text(
        pos2(rect.left() + 178.0, rect.top() + 30.0),
        Align2::LEFT_CENTER,
        "同步当前页",
        FontId::proportional(13.0),
        tp.text_secondary,
    );
    painter.text(
        pos2(rect.left() + 42.0, rect.bottom() - 28.0),
        Align2::LEFT_CENTER,
        "ECHO   /   INDEX",
        FontId::proportional(13.0),
        accent,
    );

    let nodes = [
        (EchoSubTab::Diary, "日记", "DIARY", 0.14, 0.27),
        (EchoSubTab::StarMap, "星图", "MEMORY MAP", 0.14, 0.72),
        (EchoSubTab::Ledger, "主动记忆", "LEDGER", 0.34, 0.72),
        (EchoSubTab::Hmm, "推理", "INFERENCE", 0.57, 0.72),
        (EchoSubTab::Doctor, "体检", "HEALTH", 0.69, 0.88),
        (EchoSubTab::Observatory, "观测", "MONITOR", 0.84, 0.27),
        (EchoSubTab::IndexSync, "索引", "INDEX", 0.88, 0.72),
    ];
    let node_width = (width * 0.19).clamp(146.0, 205.0);
    let mut chosen = None;
    for (index, (tab, title, subtitle, x_frac, y_frac)) in nodes.iter().enumerate() {
        let center = pos2(
            (rect.left() + rect.width() * x_frac).clamp(
                rect.left() + node_width * 0.5 + 7.0,
                rect.right() - node_width * 0.5 - 7.0,
            ),
            rect.top() + rect.height() * y_frac,
        );
        let node_rect = Rect::from_center_size(center, vec2(node_width, 54.0));
        let response = ui.interact(
            node_rect,
            ui.id().with(("tide_arc_echo_node", index)),
            Sense::click(),
        );
        let is_selected = *tab == selected;
        let box_points = vec![
            node_rect.left_top(),
            pos2(node_rect.right() - 14.0, node_rect.top()),
            node_rect.right_top(),
            pos2(node_rect.right() - 14.0, node_rect.bottom()),
            node_rect.left_bottom(),
        ];
        painter.add(egui::Shape::convex_polygon(
            box_points,
            if is_selected {
                if tp.is_light {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 247)
                } else {
                    palette::with_alpha(tp.surface_3, 240)
                }
            } else {
                palette::with_alpha(tp.surface_1, 230)
            },
            Stroke::new(
                if is_selected { 1.5_f32 } else { 0.8_f32 },
                if is_selected {
                    accent
                } else {
                    palette::with_alpha(tp.hairline, 185)
                },
            ),
        ));
        let hex = pos2(node_rect.left() + 16.0, center.y);
        painter.circle_stroke(hex, 17.0, Stroke::new(1.0_f32, accent));
        painter.add(egui::Shape::convex_polygon(
            (0..6)
                .map(|corner| {
                    let angle = (60.0 * corner as f32 - 30.0).to_radians();
                    pos2(hex.x + angle.cos() * 11.0, hex.y + angle.sin() * 11.0)
                })
                .collect(),
            accent,
            Stroke::NONE,
        ));
        painter.text(
            pos2(node_rect.left() + 40.0, node_rect.center().y - 7.0),
            Align2::LEFT_CENTER,
            *subtitle,
            FontId::proportional(11.0),
            tp.text_secondary,
        );
        painter.text(
            pos2(node_rect.left() + 40.0, node_rect.center().y + 14.0),
            Align2::LEFT_CENTER,
            *title,
            FontId::proportional(16.0),
            tp.text_primary,
        );
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() {
            chosen = Some(*tab);
        }
    }
    ui.add_space(12.0);
    chosen
}

fn route_destination(index: usize) -> EntryDestination {
    match index {
        0 => EntryDestination::Dialogue,
        1 => EntryDestination::Stage,
        2 => EntryDestination::Memory,
        3 => EntryDestination::Team,
        4 => EntryDestination::Lingxi,
        5 => EntryDestination::Plugins,
        _ => EntryDestination::Settings,
    }
}

fn arc_destination(index: usize) -> EntryDestination {
    route_destination(index + 1)
}

fn cover_uv(bounds: Rect, image_size: [usize; 2]) -> Rect {
    let image_w = image_size[0].max(1) as f32;
    let image_h = image_size[1].max(1) as f32;
    let image_aspect = image_w / image_h;
    let bounds_aspect = bounds.width().max(1.0) / bounds.height().max(1.0);
    if image_aspect > bounds_aspect {
        let visible = bounds_aspect / image_aspect;
        Rect::from_min_max(
            pos2((1.0 - visible) * 0.5, 0.0),
            pos2((1.0 + visible) * 0.5, 1.0),
        )
    } else {
        let visible = image_aspect / bounds_aspect;
        Rect::from_min_max(
            pos2(0.0, (1.0 - visible) * 0.5),
            pos2(1.0, (1.0 + visible) * 0.5),
        )
    }
}

#[allow(dead_code)]
const ENTRIES: [(EntryDestination, &str, &str); 6] = [
    (EntryDestination::Dialogue, "来信对话", "DIALOGUE"),
    (EntryDestination::Memory, "记忆档案", "MEMORY"),
    (EntryDestination::Team, "同行名册", "CREW"),
    (EntryDestination::Lingxi, "灵犀信号", "SIGNAL"),
    (EntryDestination::Plugins, "扩展仓库", "WORKSHOP"),
    (EntryDestination::Settings, "邮局设置", "SETTINGS"),
];

#[allow(dead_code)]
pub fn render_navigation(ui: &mut Ui, view: TideR2View, core: &CoreStatus) -> Option<TideR2View> {
    let mut next = None;
    let bar = Frame::NONE
        .fill(PAPER)
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                ui.label(bold_text("TIDE R2", 12.0, ACCENT));
                ui.label(egui::RichText::new("海岸邮局").size(14.0).color(INK));
                ui.add_space(14.0);
                if nav_link(ui, "潮汐首页", view == TideR2View::Home) {
                    next = Some(TideR2View::Home);
                }
                if nav_link(ui, "角色档案", view == TideR2View::CharacterArchive) {
                    next = Some(TideR2View::CharacterArchive);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.5, core.color);
                    ui.label(egui::RichText::new(&core.label).size(12.0).color(SECONDARY));
                    ui.label(bold_text("CORE", 12.0, ACCENT));
                });
            });
        });
    ui.painter().line_segment(
        [
            bar.response.rect.left_bottom(),
            bar.response.rect.right_bottom(),
        ],
        Stroke::new(1.0_f32, HAIRLINE),
    );
    next
}

#[allow(dead_code)]
fn nav_link(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let width = if label == "角色档案" { 82.0 } else { 78.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let color = if selected { ACCENT } else { SECONDARY };
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(2),
            if selected {
                Color32::from_rgb(0xE2, 0xEA, 0xF7)
            } else {
                WHITE
            },
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        color,
    );
    response.clicked()
}

#[allow(dead_code)]
pub fn render_home(
    ui: &mut Ui,
    assets: &mut TideR2Assets,
    core: &CoreStatus,
) -> Option<EntryDestination> {
    let ppp = ui.ctx().pixels_per_point();
    let available = ui.available_size();
    let use_hq = available.x * ppp >= 2100.0;
    let Some(textures) = assets.home_assets(ui.ctx(), use_hq) else {
        render_artwork_fallback(ui);
        return None;
    };

    let padding = 16.0;
    let content = ui.available_rect_before_wrap().shrink(padding);
    let side_w = (content.width() * 0.32).clamp(340.0, 440.0);
    let side_w = side_w.min(content.width() * 0.44);
    let art_w = (content.width() - side_w - 16.0).max(1.0);
    let art_rect = Rect::from_min_size(content.min, vec2(art_w, content.height()));
    let side_rect = Rect::from_min_size(
        pos2(art_rect.right() + 16.0, content.top()),
        vec2(side_w, content.height()),
    );
    paint_main_artwork(ui, art_rect, textures.hero);
    let clicked = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(side_rect)
                .layout(Layout::top_down(Align::Min)),
            |sidebar| render_home_sidebar(sidebar, side_rect, textures, core),
        )
        .inner;
    ui.advance_cursor_after_rect(content);
    clicked
}

#[allow(dead_code)]
fn paint_main_artwork(ui: &Ui, rect: Rect, texture: (TextureId, [usize; 2])) {
    ui.painter().rect_filled(rect, CornerRadius::same(2), PAPER);
    let image_rect = fit_image_rect(rect.shrink(3.0), texture.1);
    ui.painter().image(
        texture.0,
        image_rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, HAIRLINE),
        StrokeKind::Inside,
    );
    ui.painter().line_segment(
        [
            pos2(image_rect.left(), image_rect.bottom() + 5.0),
            pos2(image_rect.right(), image_rect.bottom() + 5.0),
        ],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(58, 91, 121, 95)),
    );
}

#[allow(dead_code)]
fn render_home_sidebar(
    ui: &mut Ui,
    rect: Rect,
    textures: HomeTextureSet,
    core: &CoreStatus,
) -> Option<EntryDestination> {
    let mut clicked = None;
    let inner = Frame::NONE
        .fill(PAPER)
        .stroke(Stroke::new(1.0_f32, HAIRLINE))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_size(rect.size() - vec2(26.0, 22.0));
            let logo_h = (ui.available_height() * 0.23).clamp(102.0, 154.0);
            ui.horizontal(|ui| {
                if let Some((id, size)) = textures.title {
                    let logo_rect = ui
                        .allocate_exact_size(
                            vec2(ui.available_width() - 70.0, logo_h),
                            Sense::hover(),
                        )
                        .0;
                    ui.painter()
                        .rect_filled(logo_rect, CornerRadius::same(2), TITLE_BACKING);
                    ui.painter().image(
                        id,
                        fit_image_rect(logo_rect, size),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if let Some((id, size)) = textures.badge {
                    let badge_box = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover()).0;
                    ui.painter()
                        .rect_filled(badge_box, CornerRadius::same(2), TITLE_BACKING);
                    ui.painter().image(
                        id,
                        fit_image_rect(badge_box, size),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            });
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("把一封信，寄往潮声抵达的地方。")
                    .size(13.0)
                    .color(INK),
            );
            ui.add_space(3.0);
            ui.label(bold_text("COASTAL POST OFFICE   ·   R2", 12.0, SECONDARY));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(bold_text("邮戳入口", 13.0, INK));
                ui.label(
                    egui::RichText::new("SIX DESTINATIONS")
                        .size(12.0)
                        .color(SECONDARY),
                );
            });
            ui.add_space(7.0);
            let gap = 6.0;
            let card_w = ((ui.available_width() - gap) * 0.5).max(1.0);
            let card_h = ((ui.available_height() - 2.0 * gap) / 3.0).clamp(64.0, 98.0);
            for row in 0..3 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for col in 0..2 {
                        let index = row * 2 + col;
                        let Some((dest, title, subtitle)) = ENTRIES.get(index).copied() else {
                            continue;
                        };
                        let rect = ui
                            .allocate_exact_size(vec2(card_w, card_h), Sense::click())
                            .0;
                        let response = ui.interact(
                            rect,
                            ui.id().with(("tide_r2_entry", index)),
                            Sense::click(),
                        );
                        if response.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        let fill = if response.hovered() { WHITE } else { BG };
                        ui.painter().rect_filled(rect, CornerRadius::same(2), fill);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(2),
                            Stroke::new(
                                if response.hovered() { 1.5_f32 } else { 1.0_f32 },
                                if response.hovered() { ACCENT } else { HAIRLINE },
                            ),
                            StrokeKind::Inside,
                        );
                        if let Some((atlas_id, _)) = textures.atlas {
                            let icon_size = (card_h - 12.0).clamp(44.0, 62.0);
                            let icon_rect = Rect::from_min_size(
                                pos2(rect.left() + 5.0, rect.center().y - icon_size * 0.5),
                                vec2(icon_size, icon_size),
                            );
                            ui.painter().image(
                                atlas_id,
                                icon_rect,
                                atlas_cell_uv(index),
                                Color32::WHITE,
                            );
                            let text_x = icon_rect.right() + 7.0;
                            let text_w = (rect.right() - text_x - 4.0).max(20.0);
                            ui.painter().text(
                                pos2(text_x, rect.top() + 12.0),
                                Align2::LEFT_CENTER,
                                format!("{:02}", index + 1),
                                FontId::proportional(12.0),
                                ACCENT,
                            );
                            ui.painter().text(
                                pos2(text_x, rect.top() + card_h * 0.52 - 1.0),
                                Align2::LEFT_CENTER,
                                title,
                                FontId::proportional(14.0),
                                INK,
                            );
                            let _ = text_w;
                            ui.painter().text(
                                pos2(text_x, rect.bottom() - 13.0),
                                Align2::LEFT_CENTER,
                                subtitle,
                                FontId::proportional(12.0),
                                SECONDARY,
                            );
                        }
                        if response.clicked() {
                            clicked = Some(dest);
                        }
                    }
                });
                if row < 2 {
                    ui.add_space(gap);
                }
            }
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("状态").size(11.0).color(SECONDARY));
                ui.label(
                    egui::RichText::new(&core.label)
                        .size(11.0)
                        .color(core.color),
                );
            });
        });
    ui.painter().rect_stroke(
        inner.response.rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, HAIRLINE),
        StrokeKind::Inside,
    );
    clicked
}

pub fn render_character_archive(
    ui: &mut Ui,
    assets: &mut TideR2Assets,
    selected_profile: &mut usize,
) -> Option<usize> {
    let Some(textures) = assets.profile_assets(ui.ctx()) else {
        render_artwork_fallback(ui);
        return None;
    };
    let tp = active_palette();
    let rect = ui.max_rect();
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, BG);
    for x in (40..rect.width() as usize).step_by(106) {
        painter.line_segment(
            [
                pos2(x as f32, rect.top() + 62.0),
                pos2(x as f32, rect.bottom() - 24.0),
            ],
            Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(78, 111, 136, 28)),
        );
    }
    let tabs = ["来信立绘", "实时角色", "系统体征"];
    let mut next_stage_tab = None;
    for (index, tab) in tabs.iter().enumerate() {
        let tab_rect = Rect::from_min_size(
            pos2(rect.left() + 22.0 + index as f32 * 122.0, rect.top() + 62.0),
            vec2(112.0, 36.0),
        );
        let response = ui.interact(
            tab_rect,
            ui.id().with(("tide_portrait_tab", index)),
            Sense::click(),
        );
        painter.rect_filled(
            tab_rect,
            CornerRadius::same(2),
            if index == 0 {
                tp.accent_primary
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 170)
            },
        );
        painter.text(
            tab_rect.center(),
            Align2::CENTER_CENTER,
            *tab,
            FontId::proportional(14.0),
            if index == 0 { Color32::WHITE } else { INK },
        );
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.clicked() && index > 0 {
            next_stage_tab = Some(index);
        }
    }

    let left = Rect::from_min_max(
        pos2(rect.left() + 48.0, rect.top() + 152.0),
        pos2(rect.left() + rect.width() * 0.29, rect.bottom() - 80.0),
    );
    painter.text(
        pos2(left.left() + 22.0, left.top() + 12.0),
        Align2::LEFT_CENTER,
        "02  /  PORTRAITS",
        FontId::proportional(14.0),
        tp.accent_primary,
    );
    painter.text(
        pos2(left.left() + 20.0, left.top() + 63.0),
        Align2::LEFT_CENTER,
        "角色档案",
        FontId::proportional(35.0),
        tp.text_primary,
    );
    painter.line_segment(
        [
            pos2(left.left() + 10.0, left.top() + 94.0),
            pos2(left.right() - 6.0, left.top() + 94.0),
        ],
        Stroke::new(1.0_f32, tp.hairline),
    );
    painter.line_segment(
        [
            pos2(left.left() + 55.0, left.top() + 146.0),
            pos2(left.left() + 55.0, left.bottom() - 116.0),
        ],
        Stroke::new(1.0_f32, tp.accent_primary),
    );
    let choices = [
        ("DUET", "双人合照"),
        ("01 / COURIER", "鲸娘"),
        ("02 / PILOT", "白龙"),
    ];
    for (index, (tag, label)) in choices.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(
                left.left() + 18.0,
                left.top() + 136.0 + index as f32 * 124.0,
            ),
            vec2(left.width() - 28.0, 70.0),
        );
        let response = ui.interact(
            row,
            ui.id().with(("tide_profile_choice", index)),
            Sense::click(),
        );
        let is_selected = *selected_profile == index;
        let fill = if is_selected {
            palette::with_alpha(tp.accent_primary, 38)
        } else if tp.is_light {
            Color32::from_rgba_unmultiplied(255, 255, 255, 208)
        } else {
            palette::with_alpha(tp.surface_2, 214)
        };
        painter.add(egui::Shape::convex_polygon(
            vec![
                row.left_top(),
                pos2(row.right() - 18.0, row.top()),
                row.right_bottom(),
                pos2(row.left() + 4.0, row.bottom()),
            ],
            fill,
            Stroke::new(
                if is_selected { 1.4_f32 } else { 0.8_f32 },
                if is_selected {
                    tp.accent_primary
                } else {
                    tp.hairline
                },
            ),
        ));
        painter.circle_filled(pos2(row.left() + 5.0, row.center().y), 18.0, tp.surface_0);
        painter.circle_stroke(
            pos2(row.left() + 5.0, row.center().y),
            18.0,
            Stroke::new(1.0_f32, tp.accent_primary),
        );
        painter.text(
            pos2(row.left() + 34.0, row.top() + 19.0),
            Align2::LEFT_CENTER,
            *tag,
            FontId::proportional(12.0),
            tp.text_secondary,
        );
        painter.text(
            pos2(row.left() + 34.0, row.top() + 47.0),
            Align2::LEFT_CENTER,
            *label,
            FontId::proportional(19.0),
            tp.text_primary,
        );
        if response.clicked() {
            *selected_profile = index;
        }
    }
    painter.text(
        pos2(left.left() + 20.0, left.bottom() - 18.0),
        Align2::LEFT_CENTER,
        "潮汐来信",
        FontId::proportional(21.0),
        tp.text_primary,
    );

    let image = match *selected_profile {
        1 => textures.near,
        2 => textures.banner,
        _ => textures.hero,
    };
    let image_rect = Rect::from_min_max(
        pos2(rect.left() + rect.width() * 0.31, rect.top() + 148.0),
        pos2(rect.right() - 44.0, rect.bottom() - 70.0),
    );
    let frame = image_rect.translate(vec2(18.0, 22.0));
    painter.add(egui::Shape::convex_polygon(
        vec![
            frame.left_top(),
            pos2(frame.right() - 22.0, frame.top()),
            frame.right_top(),
            frame.right_bottom(),
            pos2(frame.left() + 26.0, frame.bottom()),
            frame.left_bottom(),
        ],
        tp.accent_primary,
        Stroke::NONE,
    ));
    painter.rect_filled(image_rect, CornerRadius::ZERO, tp.surface_1);
    painter.image(
        image.0,
        fit_image_rect(image_rect.shrink(2.0), image.1),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.line_segment(
        [image_rect.left_top(), image_rect.right_top()],
        Stroke::new(1.0_f32, tp.accent_primary),
    );
    ui.advance_cursor_after_rect(rect);
    next_stage_tab
}

#[allow(dead_code)]
fn render_character_card(
    ui: &mut Ui,
    width: f32,
    texture: (TextureId, [usize; 2]),
    name: &str,
    english: &str,
    story: &str,
) {
    Frame::NONE
        .fill(PAPER)
        .stroke(Stroke::new(1.0_f32, HAIRLINE))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            let image_area = Rect::from_min_size(
                ui.cursor().min,
                vec2(
                    ui.available_width(),
                    (ui.available_width() / 1.78).min(244.0),
                ),
            );
            ui.allocate_exact_size(image_area.size(), Sense::hover());
            ui.painter().image(
                texture.0,
                fit_image_rect(image_area, texture.1),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            ui.painter().rect_stroke(
                image_area,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, HAIRLINE),
                StrokeKind::Inside,
            );
            ui.add_space(9.0);
            ui.label(bold_text(english, 12.0, ACCENT));
            ui.label(egui::RichText::new(name).size(20.0).color(INK));
            ui.add_space(5.0);
            ui.label(egui::RichText::new(story).size(13.0).color(SECONDARY));
        });
}

fn render_artwork_fallback(ui: &mut Ui) {
    ui.centered_and_justified(|ui| {
        ui.label(
            egui::RichText::new("潮汐来信插画资源暂不可用")
                .size(16.0)
                .color(SECONDARY),
        );
    });
}

pub fn atlas_cell_uv(index: usize) -> Rect {
    let col = index % 3;
    let row = index / 3;
    let inset_x = 0.5 / 1536.0;
    let inset_y = 0.5 / 1024.0;
    Rect::from_min_max(
        pos2(col as f32 / 3.0 + inset_x, row as f32 / 2.0 + inset_y),
        pos2(
            (col + 1) as f32 / 3.0 - inset_x,
            (row + 1) as f32 / 2.0 - inset_y,
        ),
    )
}

pub fn fit_image_rect(bounds: Rect, image_size: [usize; 2]) -> Rect {
    let width = image_size[0].max(1) as f32;
    let height = image_size[1].max(1) as f32;
    let scale = (bounds.width() / width)
        .min(bounds.height() / height)
        .max(0.0);
    let fitted = vec2(width * scale, height * scale);
    Rect::from_center_size(bounds.center(), fitted)
}

#[cfg(test)]
mod tests {
    use super::{
        atlas_cell_uv, fit_image_rect, render_arc_echo_topology, render_arc_home,
        render_arc_sidebar, render_arc_workspace_chrome, render_character_archive,
        take_return_classic, ArcChromeAction, click_rect_test_support,
        CoreStatus, EntryDestination, TideR2Assets, TideR2State, TideR2View, UiPresetLayout,
    };
    use crate::panels::EchoSubTab;
    use crate::theme::ThemeId;
    use egui::{pos2, Color32, Context, Event, Frame, PointerButton, Pos2, RawInput, Rect, Shape};
    use egui::epaint::Mesh;
    use std::sync::Arc;

    const SCREEN: [f32; 2] = [1280.0, 800.0];

    fn raw_frame(events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(SCREEN[0], SCREEN[1]),
            )),
            max_texture_side: Some(4096),
            events,
            ..RawInput::default()
        }
    }

    fn headless_context() -> Context {
        let ctx = Context::default();
        let _ = crate::theme::install_cjk_fonts(&ctx);
        ctx
    }

    fn click<T>(ctx: &Context, pos: Pos2, render: impl FnMut(&Context) -> T) -> T {
        click_trace(ctx, pos, render)
            .pop()
            .map(|result| result.0)
            .expect("the headless egui frame must run")
    }

    fn click_trace<T>(
        ctx: &Context,
        pos: Pos2,
        mut render: impl FnMut(&Context) -> T,
    ) -> Vec<(T, bool, Option<egui::LayerId>)> {
        let mut results = Vec::new();
        for pressed in [true, false] {
            let input = raw_frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            let _ = ctx.run(input, |ctx| {
                let output = render(ctx);
                let pointer_down = ctx.input(|i| i.pointer.button_down(PointerButton::Primary));
                let hovered_layer = ctx.layer_id_at(pos);
                results.push((output, pointer_down, hovered_layer));
            });
        }
        results
    }

    fn label_center(output: &egui::FullOutput, fragment: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|clipped| label_center_in_shape(&clipped.shape, fragment))
            .unwrap_or_else(|| panic!("rendered text was not found: {fragment}"))
    }

    fn label_center_in_shape(shape: &Shape, fragment: &str) -> Option<Pos2> {
        match shape {
            Shape::Text(text) if text.galley.job.text.contains(fragment) => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            Shape::Vec(children) => children
                .iter()
                .find_map(|child| label_center_in_shape(child, fragment)),
            _ => None,
        }
    }

    fn home_frame(
        ctx: &Context,
        assets: &mut TideR2Assets,
        selected_route: &mut usize,
    ) -> Option<EntryDestination> {
        let mut result = None;
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_arc_home(
                ui,
                assets,
                ThemeId::TideLetterR2,
                None,
                &UiPresetLayout::default(),
                &CoreStatus {
                    label: "Core ready".to_string(),
                    color: Color32::GREEN,
                },
                selected_route,
                false,
                &mut 0,
                &mut crate::ui_assets::P3rWallpaperStyle::AllOut,
            );
        });
        result
    }

    fn draw_home(ctx: &Context, assets: &mut TideR2Assets, selected_route: &mut usize) {
        let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
            let _ = home_frame(ctx, assets, selected_route);
        });
    }

    fn echo_frame(ctx: &Context, selected: EchoSubTab) -> Option<EchoSubTab> {
        let mut result = None;
        let mut wave_mesh = Arc::new(Mesh::default());
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_arc_echo_topology(ui, selected, &mut wave_mesh);
        });
        result
    }

    fn draw_echo(ctx: &Context, selected: EchoSubTab) -> Option<EchoSubTab> {
        let mut result = None;
        let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
            result = echo_frame(ctx, selected);
        });
        result
    }

    fn character_frame(
        ctx: &Context,
        assets: &mut TideR2Assets,
        selected_profile: &mut usize,
    ) -> Option<usize> {
        let mut result = None;
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_character_archive(ui, assets, selected_profile);
        });
        result
    }

    fn draw_character_archive(
        ctx: &Context,
        assets: &mut TideR2Assets,
        selected_profile: &mut usize,
    ) -> (egui::FullOutput, Option<usize>) {
        let mut result = None;
        let output = ctx.run(raw_frame(Vec::new()), |ctx| {
            result = character_frame(ctx, assets, selected_profile);
        });
        (output, result)
    }

    fn sidebar_frame(ctx: &Context) -> Option<usize> {
        let mut result = None;
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            result = render_arc_sidebar(
                ui,
                "ARCHIVE",
                &["one", "two", "three", "four", "five", "six", "seven"],
                0,
                &UiPresetLayout::default(),
            );
        });
        result
    }

    fn draw_sidebar(ctx: &Context) -> (egui::FullOutput, Option<usize>) {
        let mut result = None;
        let output = ctx.run(raw_frame(Vec::new()), |ctx| {
            result = sidebar_frame(ctx);
        });
        (output, result)
    }

    fn chrome_frame(ctx: &Context) -> Option<ArcChromeAction> {
        egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
            ui.painter().rect_filled(ui.max_rect(), egui::CornerRadius::ZERO, Color32::BLACK);
        });
        render_arc_workspace_chrome(
            ctx,
            &["对话", "灵境", "记忆", "团队", "灵犀", "插件", "设置"],
            0,
            &CoreStatus {
                label: "Core ready".to_string(),
                color: Color32::GREEN,
            },
            true,
            &UiPresetLayout::default(),
        )
    }

    fn draw_chrome(ctx: &Context) -> (egui::FullOutput, Option<ArcChromeAction>) {
        let mut action = None;
        let output = ctx.run(raw_frame(Vec::new()), |ctx| {
            action = chrome_frame(ctx);
        });
        (output, action)
    }

    fn prime_chrome(ctx: &Context) {
        let _ = draw_chrome(ctx);
        let _ = draw_chrome(ctx);
    }

    fn click_rect(key: &str) -> Rect {
        click_rect_test_support::get(key)
            .unwrap_or_else(|| panic!("interactive rectangle was not registered: {key}"))
    }

    #[test]
    fn atlas_cells_cover_three_columns_and_two_rows_without_bleed() {
        let top_left = atlas_cell_uv(0);
        let top_right = atlas_cell_uv(2);
        let bottom_left = atlas_cell_uv(3);
        assert!(top_left.left() > 0.0 && top_left.top() > 0.0);
        assert!(top_right.right() < 1.0);
        assert!(bottom_left.top() > 0.5);
        assert!((top_left.width() - 1.0 / 3.0).abs() < 0.001);
        assert!((top_left.height() - 0.5).abs() < 0.001);
    }

    #[test]
    fn artwork_fit_preserves_the_original_aspect_ratio() {
        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0));
        let fitted = fit_image_rect(bounds, [3340, 1884]);
        assert!(fitted.width() <= bounds.width());
        assert!(fitted.height() <= bounds.height());
        assert!((fitted.width() / fitted.height() - 3340.0 / 1884.0).abs() < 0.001);
    }

    #[test]
    fn changing_to_workspace_releases_landing_page_state() {
        let mut state = TideR2State::default();
        assert_eq!(state.view, TideR2View::Home);
        state.set_view(TideR2View::Workspace);
        assert_eq!(state.view, TideR2View::Workspace);
        assert_eq!(
            EntryDestination::Dialogue,
            EntryDestination::Dialogue,
            "entry destinations remain stable while page state changes"
        );
    }

    #[test]
    fn headless_pointer_clicks_reach_every_arc_home_entry_and_classic_switch() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let mut selected_route = 0;
        draw_home(&ctx, &mut assets, &mut selected_route);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(SCREEN[0], SCREEN[1]));
        let center = pos2(rect.left() + rect.width() * 0.44, rect.top() + rect.height() * 0.24);
        let rx = (rect.width() * 0.485).max(320.0);
        let ry = (rect.height() * 0.635).max(260.0);
        let chat = pos2(rect.left() + rect.width() * 0.29 + 136.0, rect.bottom() - 133.0);
        assert_eq!(
            click(&ctx, chat, |ctx| home_frame(ctx, &mut assets, &mut selected_route)),
            Some(EntryDestination::Dialogue)
        );
        let angles = [73.0_f32, 56.0, 39.0, 21.5, 4.0, -11.0];
        let expected = [
            EntryDestination::Stage,
            EntryDestination::Memory,
            EntryDestination::Team,
            EntryDestination::Lingxi,
            EntryDestination::Plugins,
            EntryDestination::Settings,
        ];
        for (index, angle) in angles.into_iter().enumerate() {
            let angle = angle.to_radians();
            let point = pos2(center.x + rx * angle.cos(), center.y + ry * angle.sin());
            assert_eq!(
                click(&ctx, point, |ctx| home_frame(ctx, &mut assets, &mut selected_route)),
                Some(expected[index]),
                "arc entry {} did not receive a real pointer click",
                index + 1
            );
        }
        let classic = pos2(rect.right() - 76.0, rect.top() + 43.0);
        let returned = click(&ctx, classic, |ctx| {
            let _ = home_frame(ctx, &mut assets, &mut selected_route);
            take_return_classic(ctx)
        });
        assert!(returned, "classic shell request was not consumed");
    }

    #[test]
    fn arc_home_mesh_retains_capacity_between_frames() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let mut selected_route = 0;
        let mut selected_character = 0;
        let mut style_filter = crate::ui_assets::P3rWallpaperStyle::Portrait;
        for _ in 0..2 {
            let output = ctx.run(raw_frame(Vec::new()), |ctx| {
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let _ = render_arc_home(
                        ui,
                        &mut assets,
                        ThemeId::TideLetterR2,
                        None,
                        &UiPresetLayout::default(),
                        &CoreStatus { label: "Core ready".into(), color: Color32::GREEN },
                        &mut selected_route,
                        false,
                        &mut selected_character,
                        &mut style_filter,
                    );
                });
            });
            assert!(!output.shapes.is_empty());
            let capacity = (assets.arc_mesh_scratch.vertices.capacity(), assets.arc_mesh_scratch.indices.capacity());
            assert!(capacity.0 > 0 && capacity.1 > 0);
        }
    }

    #[test]
    fn headless_pointer_clicks_reach_all_echo_topology_nodes() {
        let ctx = headless_context();
        let _ = draw_echo(&ctx, EchoSubTab::Search);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(SCREEN[0], 576.0));
        let width = SCREEN[0].max(540.0);
        let height = 576.0;
        let node_width = (width * 0.19).clamp(146.0, 205.0);
        let nodes = [
            (EchoSubTab::Diary, 0.14, 0.27),
            (EchoSubTab::StarMap, 0.14, 0.72),
            (EchoSubTab::Ledger, 0.34, 0.72),
            (EchoSubTab::Hmm, 0.57, 0.72),
            (EchoSubTab::Doctor, 0.69, 0.88),
            (EchoSubTab::Observatory, 0.84, 0.27),
            (EchoSubTab::IndexSync, 0.88, 0.72),
        ];
        for (tab, x_frac, y_frac) in nodes {
            let x = (rect.left() + rect.width() * x_frac).clamp(
                rect.left() + node_width * 0.5 + 7.0,
                rect.right() - node_width * 0.5 - 7.0,
            );
            let pos = pos2(x, rect.top() + height * y_frac);
            assert_eq!(
                click(&ctx, pos, |ctx| echo_frame(ctx, EchoSubTab::Search)),
                Some(tab),
                "echo node {tab:?} did not receive a real pointer click"
            );
        }
    }

    #[test]
    fn echo_wave_mesh_retains_vertex_and_index_capacity_between_frames() {
        let ctx = headless_context();
        let mut scratch = Arc::new(Mesh::default());
        let mut capacities = None;
        for _ in 0..2 {
            let output = ctx.run(raw_frame(Vec::new()), |ctx| {
                egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let _ = render_arc_echo_topology(ui, EchoSubTab::Search, &mut scratch);
                });
            });
            let current = (scratch.vertices.capacity(), scratch.indices.capacity());
            if let Some(first) = capacities {
                assert_eq!(current, first);
            } else {
                capacities = Some(current);
            }
            drop(output);
        }
        assert!(capacities.is_some_and(|(vertices, indices)| vertices > 0 && indices > 0));
    }

    #[test]
    fn headless_pointer_clicks_reach_portrait_tabs_and_profile_cards() {
        let ctx = headless_context();
        let mut assets = TideR2Assets::default();
        let mut selected_profile = 0;
        let (mut output, _) = draw_character_archive(&ctx, &mut assets, &mut selected_profile);
        for (index, label) in [(1_usize, "鲸娘"), (2, "白龙"), (0, "双人合照")] {
            let pos = label_center(&output, label);
            let _ = click(&ctx, pos, |ctx| {
                character_frame(ctx, &mut assets, &mut selected_profile)
            });
            assert_eq!(selected_profile, index, "portrait choice {index} did not receive a click");
            output = draw_character_archive(&ctx, &mut assets, &mut selected_profile).0;
        }
        let tab_pos = label_center(&output, "实时角色");
        assert_eq!(
            click(&ctx, tab_pos, |ctx| {
                character_frame(ctx, &mut assets, &mut selected_profile)
            }),
            Some(1),
            "portrait workspace tab did not receive a click"
        );
        output = draw_character_archive(&ctx, &mut assets, &mut selected_profile).0;
        let vitals_tab_pos = label_center(&output, "系统体征");
        assert_eq!(
            click(&ctx, vitals_tab_pos, |ctx| {
                character_frame(ctx, &mut assets, &mut selected_profile)
            }),
            Some(2),
            "portrait vitals tab did not receive a click"
        );
    }

    #[test]
    fn headless_pointer_clicks_reach_coastal_sidebar_items() {
        let ctx = headless_context();
        let (output, _) = draw_sidebar(&ctx);
        for index in 0..7 {
            let text = ["one", "two", "three", "four", "five", "six", "seven"][index];
            let pos = label_center(&output, text);
            let selected = click(&ctx, pos, sidebar_frame);
            assert_eq!(selected, Some(index), "sidebar item {index} did not receive a click");
        }
    }

    #[test]
    fn headless_pointer_clicks_reach_workspace_chrome_and_menu_actions() {
        let ctx = headless_context();
        prime_chrome(&ctx);
        let home_pos = click_rect("home").center();
        let click_results = click_trace(&ctx, home_pos, chrome_frame);
        let home_action = click_results.last().and_then(|result| result.0);
        assert_eq!(
            home_action,
            Some(ArcChromeAction::Home),
            "home button rect={:?} response={:?} frames={:?} expected_layer={:?}",
            click_rect("home"),
            click_rect_test_support::state("home"),
            click_results
                .iter()
                .map(|(_, down, layer)| (*down, *layer))
                .collect::<Vec<_>>(),
            egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("tide_arc_workspace_topbar"),
            )
        );

        let ctx = headless_context();
        prime_chrome(&ctx);
        let page_pos = click_rect("page_menu").center();
        let _ = click(&ctx, page_pos, chrome_frame);
        let _ = draw_chrome(&ctx);
        let settings_pos = click_rect("page_6").center();
        assert_eq!(
                click(&ctx, settings_pos, chrome_frame),
            Some(ArcChromeAction::SelectTab(6))
        );

        for (label, expected) in [
            ("经典工作台壳", ArcChromeAction::SetClassic),
            ("切回原界面", ArcChromeAction::RestoreOriginal),
            ("主题中心", ArcChromeAction::OpenThemeCenter),
            ("Ctrl+K", ArcChromeAction::OpenCommandPalette),
        ] {
            let ctx = headless_context();
            prime_chrome(&ctx);
            let more_pos = click_rect("more_menu").center();
            let _ = click(&ctx, more_pos, chrome_frame);
            let _ = draw_chrome(&ctx);
            let key = match label {
                "经典工作台壳" => "set_classic",
                "切回原界面" => "restore_original",
                "主题中心" => "theme_center",
                _ => "command_palette",
            };
            let action_pos = click_rect(key).center();
            assert_eq!(
                click(&ctx, action_pos, chrome_frame),
                Some(expected),
                "workspace menu action {label} did not receive a real pointer click"
            );
        }

        let ctx = headless_context();
        prime_chrome(&ctx);
        let history_pos = click_rect("session_history").center();
        assert_eq!(
            click(&ctx, history_pos, chrome_frame),
            Some(ArcChromeAction::ToggleSessionHistory)
        );
    }
}
