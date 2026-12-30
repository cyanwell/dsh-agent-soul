//! Layout, component styling and imagery are independent editing scopes.
use super::*;
use crate::app_background::Wallpaper;
use crate::ion::ION_WALLPAPER_GALLERY;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppearanceLayer {
    Preset,
    #[default]
    Theme,
    Wallpaper,
}

pub(super) fn navigation(ui: &mut Ui, state: &mut ThemeCenterState) {
    let tp = active_palette();
    ui.horizontal_wrapped(|ui| {
        for (key, title) in [
            (AppearanceLayer::Preset, "01  界面预设"),
            (AppearanceLayer::Theme, "02  主题"),
            (AppearanceLayer::Wallpaper, "03  壁纸"),
        ] {
            let chosen = key == state.appearance_layer;
            if interactive_chip(ui, &tp, title, chosen, tp.accent_primary).clicked() {
                state.appearance_layer = key;
            }
        }
        let caption = match state.appearance_layer {
            AppearanceLayer::Preset => "导航、整体布局与动效框架",
            AppearanceLayer::Theme => "组件配色、材质、动效与局部排版",
            AppearanceLayer::Wallpaper => "只改本预设的背景图",
        };
        ui.label(RichText::new(caption).color(tp.text_secondary).size(12.0));
    });
    ui.add_space(8.0);
}

pub(super) fn gallery(
    ui: &mut Ui,
    state: &ThemeCenterState,
    assets: &mut Option<ThemeCenterAssets<'_>>,
) -> Option<ThemeCenterAction> {
    let tp = active_palette();
    let preset = crate::theme::active_ui_preset();
    let selected = Wallpaper::current(&state.wallpapers, preset)
        .cloned()
        .unwrap_or_default();
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(crate::ui_kit::scoped_bold(ui, preset.profile().name, 15.0, tp.text_primary));
        for (option, name) in [
            (Wallpaper::Follow, "随主题恢复"),
            (Wallpaper::Plain, "不显示图片"),
        ] {
            if interactive_chip(ui, &tp, name, selected == option, tp.accent_primary).clicked() {
                picked = Some(option);
            }
        }
    });
    if state.low_power_lite_mode || state.is_previewing() {
        ui.label("请先退出低功耗或主题试穿，再选择背景。");
        return None;
    }
    ui.label(
        RichText::new("单击只换背景，保留主题和预设。显示互动人物时使用专用场景。")
            .color(tp.text_secondary)
            .size(12.0),
    );
    let available = ui.available_width().max(148.0);
    let gap = 8.0;
    let cols = (((available + gap) / 192.0).floor() as usize).clamp(1, 6);
    let w = ((available - (cols - 1) as f32 * gap) / cols as f32).floor();
    let h = w * 0.5625;
    let p3r = assets
        .as_ref()
        .and_then(|a| a.p3r_catalog)
        .map(|c| c.entries())
        .unwrap_or(&[]);
    let total = ION_WALLPAPER_GALLERY.len() + p3r.len();
    for i in (0..total).step_by(cols) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for j in i..(i + cols).min(total) {
                let (r, resp) = ui.allocate_exact_size(vec2(w, h + 30.0), Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let ctx = ui.ctx();
                let (choice, label, tex) = if let Some(e) = ION_WALLPAPER_GALLERY.get(j) {
                    let thumb = assets
                        .as_mut()
                        .and_then(|a| a.tex_cache.load_ion_thumbnail(ctx, a.v22_assets, j));
                    (
                        Wallpaper::Ion(e.slug.to_owned()),
                        e.title_zh.to_string(),
                        thumb,
                    )
                } else {
                    let e = &p3r[j - ION_WALLPAPER_GALLERY.len()];
                    let thumb = assets
                        .as_mut()
                        .and_then(|a| a.tex_cache.load_p3r_wallpaper_thumbnail(ctx, e, 384));
                    let style = if e.style == P3rWallpaperStyle::Portrait {
                        "竖图"
                    } else {
                        "横图"
                    };
                    (
                        Wallpaper::P3r(e.slug.clone()),
                        format!("{} · {}", e.character_name_zh, style),
                        thumb,
                    )
                };
                let on = choice == selected;
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(6), tp.surface_2);
                let photo = Rect::from_min_size(r.min, vec2(w, h));
                if let Some((id, [iw, ih])) = tex {
                    let scale = (w / (iw.max(1) as f32)).min(h / (ih.max(1) as f32));
                    let target = Rect::from_center_size(
                        photo.center(),
                        vec2(iw as f32 * scale, ih as f32 * scale),
                    );
                    p.image(
                        id,
                        target,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    p.text(
                        photo.center(),
                        egui::Align2::CENTER_CENTER,
                        "暂无预览",
                        FontId::proportional(13.0),
                        tp.text_secondary,
                    );
                }
                let fg = if on || resp.hovered() {
                    tp.accent_primary
                } else {
                    tp.text_primary
                };
                p.with_clip_rect(r.intersect(ui.clip_rect())).text(
                    pos2(r.left() + 8.0, r.bottom() - 15.0),
                    egui::Align2::LEFT_CENTER,
                    &label,
                    FontId::proportional(12.0),
                    fg,
                );
                p.rect_stroke(
                    r,
                    CornerRadius::same(6),
                    Stroke::new(
                        if on { 2.0_f32 } else { 1.0_f32 },
                        if on || resp.hovered() {
                            fg
                        } else {
                            tp.hairline
                        },
                    ),
                    StrokeKind::Inside,
                );
                if resp.on_hover_text(label).clicked() && tex.is_some() {
                    picked = Some(choice);
                }
            }
        });
    }
    picked.map(ThemeCenterAction::SetBackground)
}
