#[allow(unused_imports)]
use super::*;
/// 4.5.1 顶栏去冗余判定：普通单聊返回 false（0px 彻底收起），仅多组项目轮次/三稿评选/归档只读浮现 30px 无盒细带。
#[inline]
pub(super) fn should_show_context_header(state: &ChatPanelState) -> bool {
    state.active_round_id.is_some()
        || state.review_mode_active
        || state.viewing_archived_session.is_some()
}

/// 4.5.1 中栏顶角 30x30px 极轻幽灵图标钮（单聊 0px 顶栏态下的左栏展开与右翼开关入口，零额外垂直占高）。
pub(super) fn paint_center_corner_toggles(
    ui: &mut Ui,
    state: &mut ChatPanelState,
    center_bounds: Rect,
) {
    if state.narrow_band_active || center_bounds.width() < 260.0 {
        return;
    }
    let tp = active_palette();
    let hov_bg = if tp.is_light {
        palette::with_alpha(tp.text_primary, 18)
    } else {
        Color32::from_rgba_unmultiplied(119, 177, 245, 28)
    };

    // 1) 左上角：当左栏折叠（或专注态收起）时浮现 30x30 幽灵「展开会话栏」图标
    let left_collapsed = state.zen_mode
        || !state.left_rail_open
        || (state.compact_layout && state.compact_inspector);
    if left_collapsed {
        let l_rect = Rect::from_min_size(center_bounds.left_top() + vec2(4.0, 6.0), vec2(30.0, 30.0));
        let l_resp = ui.interact(l_rect, Id::new("ws_corner_expand_left"), Sense::click());
        if l_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(l_rect) {
            if l_resp.hovered() {
                ui.painter()
                    .rect_filled(l_rect, CornerRadius::same(8), hov_bg);
            }
            let ic = if l_resp.hovered() {
                tp.text_primary
            } else {
                tp.text_muted
            };
            let c = l_rect.center();
            ui.painter().line_segment(
                [pos2(c.x - 5.5, c.y - 5.5), pos2(c.x - 5.5, c.y + 5.5)],
                Stroke::new(1.3_f32, ic),
            );
            ui.painter().add(Shape::line(
                vec![
                    pos2(c.x + 1.5, c.y - 4.0),
                    pos2(c.x + 5.5, c.y),
                    pos2(c.x + 1.5, c.y + 4.0),
                ],
                Stroke::new(1.35_f32, ic),
            ));
            ui.painter().line_segment(
                [pos2(c.x - 2.0, c.y), pos2(c.x + 5.0, c.y)],
                Stroke::new(1.3_f32, ic),
            );
        }
        if l_resp.on_hover_text("展开左侧会话栏").clicked() {
            if state.zen_mode {
                state.set_ion_window_mode(IonWindowMode::Together);
            } else {
                state.toggle_left_rail();
            }
        }
    }

    // 2) 右上角：30x30 幽灵「右翼面板」开关图标（多稿就绪或展开时点亮微点）
    let r_rect = Rect::from_min_size(
        pos2(center_bounds.right() - 34.0, center_bounds.top() + 6.0),
        vec2(30.0, 30.0),
    );
    let r_resp = ui.interact(r_rect, Id::new("ws_corner_toggle_right"), Sense::click());
    if r_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let insp_open = state.inspector_is_visible();
    let has_ready_drafts = state.active_round_ready_count() >= 2;
    if ui.is_rect_visible(r_rect) {
        if r_resp.hovered() || insp_open {
            ui.painter()
                .rect_filled(r_rect, CornerRadius::same(8), hov_bg);
        }
        let ic = if insp_open {
            tp.accent_primary
        } else if r_resp.hovered() {
            tp.text_primary
        } else {
            tp.text_muted
        };
        let c = r_rect.center();
        let frame_r = Rect::from_center_size(c, vec2(14.0, 12.0));
        ui.painter().rect_stroke(
            frame_r,
            CornerRadius::same(2),
            Stroke::new(1.25_f32, ic),
            StrokeKind::Inside,
        );
        ui.painter().line_segment(
            [
                pos2(frame_r.right() - 4.5, frame_r.top() + 1.0),
                pos2(frame_r.right() - 4.5, frame_r.bottom() - 1.0),
            ],
            Stroke::new(1.2_f32, ic),
        );
        if has_ready_drafts && !insp_open {
            ui.painter().circle_filled(
                pos2(r_rect.right() - 6.0, r_rect.top() + 6.0),
                2.6,
                tp.accent_primary,
            );
        }
    }
    if r_resp
        .on_hover_text(if insp_open {
            "收起右翼检查器 (Ctrl+\\)"
        } else {
            "展开右翼检查器 / 三稿评选 (Ctrl+\\)"
        })
        .clicked()
    {
        state.toggle_inspector();
    }
}

pub(super) fn header_ghost_link(ui: &mut Ui, label: &str, color: Color32, bold: bool) -> egui::Response {
    let font = if bold {
        FontId::new(
            crate::theme::scaled_px(type_scale::CAPTION),
            crate::theme::font_family_bold(),
        )
    } else {
        FontId::proportional(crate::theme::scaled_px(type_scale::CAPTION))
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, color);
    let w = (galley.size().x + 12.0).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), palette::with_alpha(color, 26));
        }
        ui.painter().galley(
            pos2(rect.left() + 6.0, rect.center().y - galley.size().y * 0.5 - 0.5),
            galley,
            color,
        );
    }
    resp
}

/// 4.5.1 按需 30px 无盒上下文细带（普通单聊彻底收起为 0px；仅多组项目/三稿评选/归档态呈现，零胶囊套娃）。
pub(super) fn render_chat_workspace_header(
    ui: &mut Ui,
    _api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    if !should_show_context_header(state) {
        state.last_chat_header_rect = None;
        return;
    }

    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );

    let hdr_inner = Frame::NONE
        .inner_margin(Margin {
            left: 10,
            right: 40,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.set_min_height(24.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // 双标 1：正在看（无盒纯字，点击定位三稿评选）
                let viewing_lbl = format!("正在看：{}", state.viewing_draft_label());
                if header_ghost_link(ui, &viewing_lbl, tp.accent_secondary, false)
                    .on_hover_text("当前正在查看的稿件版本，点击打开三稿评选")
                    .clicked()
                {
                    state.inspector.open_draft_review(
                        state.active_project_id.clone(),
                        state.active_round_id.clone(),
                        state.viewing_group_id.clone(),
                        state.viewing_version,
                    );
                    state.enter_focus_for_review();
                    state.narrow_page = NarrowWorkspacePage::Artifacts;
                }

                ui.label(
                    RichText::new("·")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );

                // 双标 2：发往（主色纯字，点击切换目标组，绝不发错组）
                let target_lbl = format!("发往：{}", state.sending_target_label());
                if header_ghost_link(ui, &target_lbl, tp.accent_primary, true)
                    .on_hover_text("当前消息与补充要求将发往该目标组，点击切换甲/乙/丙")
                    .clicked()
                {
                    state.cycle_target_group();
                }

                if state.streaming {
                    let st_lbl = if state.active_unlimited {
                        format!("· 第 {} 步", state.current_step)
                    } else if state.current_step > 0 {
                        format!("· 第 {}/{} 步", state.current_step, state.active_max_steps)
                    } else {
                        "· 生成中".to_string()
                    };
                    ui.label(
                        RichText::new(&st_lbl)
                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                            .color(tp.semantic_ok),
                    );
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let ready_cnt = state.active_round_ready_count();
                    if state.review_mode_active {
                        if header_ghost_link(ui, "退出评选", tp.text_secondary, false).clicked() {
                            state.exit_review_focus();
                            state.inspector.open = false;
                        }
                    } else if ready_cnt >= 2 {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Layers),
                            "看三稿",
                            tp.accent_primary,
                            true,
                            elapsed,
                        )
                        .on_hover_text("展开三稿等权并排初筛与固定基准对照")
                        .clicked()
                        {
                            state.inspector.open_draft_review(
                                state.active_project_id.clone(),
                                state.active_round_id.clone(),
                                state.viewing_group_id.clone(),
                                state.viewing_version,
                            );
                            state.enter_focus_for_review();
                            state.narrow_page = NarrowWorkspacePage::Artifacts;
                        }
                    }
                });
            });
        });

    let hrect = hdr_inner.response.rect;
    state.last_chat_header_rect = Some(hrect);
    ui.painter().line_segment(
        [
            pos2(hrect.left() + 6.0, hrect.bottom()),
            pos2(hrect.right() - 6.0, hrect.bottom()),
        ],
        Stroke::new(
            if is_editorial { 0.65_f32 } else { 1.0_f32 },
            palette::with_alpha(tp.hairline, if is_editorial { 175 } else { 95 }),
        ),
    );
    ui.add_space(3.0);
}

