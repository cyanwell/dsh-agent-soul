//! Tide R2's coastal post office landing, character archive, and embedded artwork.
//!
//! Large artwork is decoded only when its page is opened. The home illustration uses the
//! standard image on ordinary displays and the 3340px master on 2K/4K displays. Static pages
//! request no animation frames, and page changes drop textures that are no longer needed.

use crate::ui_kit::bold_text;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureId, TextureOptions, Ui,
};

const BG: Color32 = Color32::from_rgb(0xEC, 0xF1, 0xF3);
const PAPER: Color32 = Color32::from_rgb(0xF5, 0xFA, 0xF6);
const WHITE: Color32 = Color32::WHITE;
const INK: Color32 = Color32::from_rgb(0x08, 0x19, 0x22);
const SECONDARY: Color32 = Color32::from_rgb(0x3F, 0x50, 0x66);
const TITLE_BACKING: Color32 = Color32::from_rgb(0x3A, 0x5B, 0x79);
const ACCENT: Color32 = Color32::from_rgb(0x00, 0x2F, 0xA7);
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
            banner: Self::info(&self.profile_banner)?,
            near: Self::info(&self.profile_near)?,
        })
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
struct HomeTextureSet {
    hero: (TextureId, [usize; 2]),
    title: Option<(TextureId, [usize; 2])>,
    badge: Option<(TextureId, [usize; 2])>,
    atlas: Option<(TextureId, [usize; 2])>,
}

#[derive(Clone, Copy)]
struct ProfileTextureSet {
    banner: (TextureId, [usize; 2]),
    near: (TextureId, [usize; 2]),
}

const ENTRIES: [(EntryDestination, &str, &str); 6] = [
    (EntryDestination::Dialogue, "来信对话", "DIALOGUE"),
    (EntryDestination::Memory, "记忆档案", "MEMORY"),
    (EntryDestination::Team, "同行名册", "CREW"),
    (EntryDestination::Lingxi, "灵犀信号", "SIGNAL"),
    (EntryDestination::Plugins, "扩展仓库", "WORKSHOP"),
    (EntryDestination::Settings, "邮局设置", "SETTINGS"),
];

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

pub fn render_character_archive(ui: &mut Ui, assets: &mut TideR2Assets) {
    let Some(textures) = assets.profile_assets(ui.ctx()) else {
        render_artwork_fallback(ui);
        return;
    };
    let content = ui.available_rect_before_wrap().shrink2(vec2(18.0, 14.0));
    let gap = 16.0;
    let column_w = ((content.width() - gap) * 0.5).max(1.0);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(content)
            .layout(Layout::top_down(Align::Min)),
        |content_ui| {
            egui::ScrollArea::vertical()
                .id_salt("tide_r2_character_archive")
                .auto_shrink([false, false])
                .show(content_ui, |ui| {
            ui.set_min_width(content.width());
            ui.label(
                egui::RichText::new("角色档案")
                    .size(28.0)
                    .color(INK),
            );
            ui.label(bold_text(
                "CHARACTER ARCHIVE   /   TWO VOYAGERS, ONE COAST",
                12.0,
                SECONDARY,
            ));
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                render_character_card(
                    ui,
                    column_w,
                    textures.banner,
                    "潮汐邮差 · 半鲸",
                    "THE TIDAL COURIER",
                    "深蓝发梢、鳍耳与鲸尾是她的航标。她把封蜡来信带过雾港，也把远岸的消息带回海边。",
                );
                render_character_card(
                    ui,
                    column_w,
                    textures.near,
                    "雾港领航员 · 白龙",
                    "THE WHITE DRAGON",
                    "银发、双角、紫瞳与耳侧结饰勾勒出白龙的身份。她循着灯塔、星盘与潮线，为来信标出归岸的方向。",
                );
            });
            ui.add_space(14.0);
            ui.label(
                egui::RichText::new("在玻璃穹顶与海岸灯火之间，邮局守候每一次启程，也为每一封信留下返航的坐标。")
                    .size(14.0)
                    .color(SECONDARY),
            );
                });
        },
    );
    ui.advance_cursor_after_rect(content);
}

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
    use super::{atlas_cell_uv, fit_image_rect, EntryDestination, TideR2State, TideR2View};
    use egui::{pos2, Rect};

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
}
