//! Local view helpers only. The topic map navigates; it never sends a turn,
//! changes topic weight or adds a quote.
use super::{brief, Message, Topic};
use crate::theme::{active_palette, active_ui_preset, palette};
use crate::ui_kit::scoped_bold;
use crate::ui_preset::UiPreset;
use egui::{
    vec2, Align, Align2, CornerRadius, FontId, Frame, Layout, Margin, Rect, RichText, Sense,
    Stroke, Ui,
};

pub(super) fn frame(ui: &mut Ui, rail: bool, contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    let preset = active_ui_preset();
    let style = preset.style_for(tp.id.as_str());
    let pad = style.gap.clamp(8., 14.) as i8;
    Frame::NONE
        .fill(palette::with_alpha(
            if rail { tp.surface_1 } else { tp.bg_input },
            if rail { 218 } else { 142 },
        ))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 175)))
        .corner_radius(CornerRadius::same(style.radius.clamp(2., 18.) as u8))
        .inner_margin(Margin::same(pad))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(1.));
            ui.set_min_height(ui.available_height().max(1.));
            contents(ui);
        });
}

fn position(i: usize, n: usize) -> egui::Vec2 {
    let phase = match n {
        1 => -0.5,
        2 => -0.85,
        _ => -0.80,
    };
    let t = (phase + 2. * i as f32 / n as f32) * std::f32::consts::PI;
    vec2(78. * t.cos(), 58. * t.sin())
}

pub(super) fn map(ui: &mut Ui, topics: &[Topic], current: Option<&str>) -> Option<Option<String>> {
    if topics.is_empty()
        || ui.available_height() < 465.
        || ui.available_width() < 206.
        || active_ui_preset() != UiPreset::IonStarTide
        || crate::theme::is_low_power_lite_mode()
    {
        return None;
    }
    let tp = active_palette();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 166.), Sense::hover());
    if !ui.is_rect_visible(area) {
        return None;
    }
    let painter = ui.painter().with_clip_rect(area);
    let mid = area.center();
    let max = topics.len().min(5);
    let ring = |scale: f32, alpha: u8| {
        let pts = (0..=56)
            .map(|i| {
                let a = std::f32::consts::TAU * (i as f32 / 56.);
                mid + vec2(78. * a.cos(), 58. * a.sin()) * scale
            })
            .collect::<Vec<_>>();
        painter.add(egui::Shape::line(
            pts,
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, alpha)),
        ));
    };
    ring(1., 68);
    ring(0.67, 36);
    let mut picked = None;
    let mut draw = |pos: egui::Pos2, id: Option<&str>, label: String, name: &str, active: bool| {
        let radius = if id.is_none() { 17. } else { 20. };
        let size = vec2(42., 42.);
        let hit = ui
            .interact(
                Rect::from_center_size(pos, size),
                ui.id().with(("oc-map", id)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(name);
        let focus = hit.hovered() || hit.has_focus();
        let hover = crate::ui_motion::animate_bool(
            ui.ctx(),
            hit.id.with("highlight"),
            focus,
            f32::from(active_ui_preset().style_for(tp.id.as_str()).motion_ms) / 1000.,
        );
        let ink = if active || id.is_none() {
            tp.accent_primary
        } else {
            tp.accent_secondary
        };
        if active || focus {
            painter.circle_filled(pos, radius + 4. + hover * 2., palette::with_alpha(ink, 23));
            painter.circle_stroke(
                pos,
                radius + 3. + hover,
                Stroke::new(1.0_f32, palette::with_alpha(ink, 103)),
            );
        }
        painter.circle_filled(
            pos,
            radius,
            palette::mix_color(tp.surface_1, ink, if active { 0.22 } else { 0.08 }, 252),
        );
        painter.circle_stroke(
            pos,
            radius,
            Stroke::new(
                if active || focus { 1.6_f32 } else { 0.9_f32 },
                palette::with_alpha(ink, if active || focus { 246 } else { 145 }),
            ),
        );
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.),
            if active {
                tp.accent_primary
            } else {
                tp.text_primary
            },
        );
        if hit.clicked() {
            picked = Some(id.map(str::to_owned));
        }
    };
    draw(
        mid,
        None,
        "主".into(),
        "主对话 · 自动分流",
        current.is_none(),
    );
    for (i, t) in topics.iter().take(max).enumerate() {
        let label = t
            .title
            .chars()
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        draw(
            mid + position(i, max),
            Some(&t.id),
            label,
            &t.title,
            Some(t.id.as_str()) == current,
        );
    }
    picked
}

pub(super) fn message(ui: &mut Ui, row: &Message, topics: &[Topic]) {
    let mine = row.role == "user";
    let tp = active_palette();
    let preset = active_ui_preset();
    let style = preset.style_for(tp.id.as_str());
    let name = if mine { "你" } else { "AgentSoul" };
    let tag = row
        .topic
        .as_ref()
        .and_then(|key| topics.iter().find(|t| &t.id == key))
        .map(|t| format!("{}  /  {name}", brief(&t.title, 18)))
        .unwrap_or_else(|| name.to_owned());
    let tag = if row.retired {
        format!("{tag}  ·  已失效")
    } else {
        tag
    };
    let compact = preset == UiPreset::Classic;
    let accent = if mine {
        tp.accent_primary
    } else {
        tp.accent_secondary
    };
    let card = if mine {
        palette::mix_color(
            tp.surface_1,
            tp.accent_primary,
            if tp.is_light { 0.10 } else { 0.15 },
            235,
        )
    } else {
        palette::with_alpha(tp.surface_1, if compact { 110 } else { 205 })
    };
    let limit = (ui.available_width() * (if compact { 0.96 } else { 0.85 }) - 28.0)
        .max(92.0)
        .min(style.reading_width);
    let radius = style.radius.clamp(3., 18.) as u8;
    let mut corners = CornerRadius::same(radius);
    if mine {
        corners.ne = 2;
    } else {
        corners.nw = 2;
    }
    // Start both layout passes on the left so an RTL frame cannot stretch
    // from a short user line all the way to its parent's left edge.
    let horizontal_pad = if compact { 8 } else { 13 };
    let leading = if mine {
        let measure = |s: &str, px: f32| {
            ui.painter()
                .layout(
                    s.to_owned(),
                    FontId::proportional(px),
                    tp.text_primary,
                    limit,
                )
                .size()
                .x
        };
        let desired = measure(&row.text, 15.)
            .max(measure(&tag, 12.) + 6.)
            .ceil()
            .min(limit);
        (ui.available_width() - desired - 2. * f32::from(horizontal_pad) - 3.).max(0.)
    } else {
        0.
    };
    ui.horizontal_top(|ui| {
        if leading > 0.0 {
            ui.add_space(leading);
        }
        Frame::NONE
            .fill(card)
            .corner_radius(corners)
            .inner_margin(Margin::symmetric(
                horizontal_pad,
                if compact { 5 } else { 8 },
            ))
            .stroke(Stroke::new(
                0.9_f32,
                palette::with_alpha(accent, if mine { 85 } else { 36 }),
            ))
            .show(ui, |ui| {
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(limit);
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.label(scoped_bold(
                        ui,
                        tag,
                        12.,
                        if row.retired {
                            tp.semantic_warn
                        } else {
                            accent
                        },
                    ));
                    let text = RichText::new(&row.text).size(15.).color(if row.retired {
                        tp.text_secondary
                    } else {
                        tp.text_primary
                    });
                    ui.add(
                        egui::Label::new(if row.retired {
                            text.strikethrough()
                        } else {
                            text
                        })
                        .wrap()
                        .selectable(true),
                    );
                });
            });
    });
    ui.add_space((style.gap * 0.54).clamp(4., 9.));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topic_positions_keep_independent_hit_targets() {
        for n in 1..=5 {
            for i in 0..n {
                let p = position(i, n);
                assert!(p.x.abs() + 21. <= 103. && p.y.abs() + 21. <= 83.);
                assert!(p.x.abs() >= 42. || p.y.abs() >= 42.);
                for k in 0..i {
                    let delta = p - position(k, n);
                    assert!(delta.x.abs() >= 42. || delta.y.abs() >= 42.);
                }
            }
        }
    }
}
