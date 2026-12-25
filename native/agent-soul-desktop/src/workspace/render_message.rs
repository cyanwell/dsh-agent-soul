#[allow(unused_imports)]
use super::*;
pub(super) fn paint_themed_assistant_avatar(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    cur_theme: ThemeId,
    role_col: Color32,
    streaming: bool,
    elapsed: f32,
) {
    match cur_theme {
        ThemeId::ObsidianPrism => {
            // 01 玄曜：尖顶六边形翡翠棱镜徽标（1:1 呼应 `ui_page_01`）
            let (ar, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            let mut hst = SdfSurfaceStyle::from_theme(
                tp,
                None,
                Some(palette::mix_color(tp.surface_1, role_col, 0.22, 240)),
                Some(role_col),
                None,
                streaming,
                None,
            );
            hst.shape = ClipShape::Hexagon { pointy_top: true };
            hst.border_color = role_col;
            hst.border_width = 1.2;
            hst.shadow_blur = 6.0;
            hst.shadow_color = palette::with_alpha(role_col, 72);
            hst.blur_layer = BlurSourceLayer::None;
            soul_gfx::paint_sdf_surface(ui.painter(), ar, &hst);
            paint_icon(
                ui.painter(),
                ar.center(),
                12.0,
                IconKind::BrandOrb,
                role_col,
                elapsed,
            );
        }
        ThemeId::SpatialAstralStudy => {
            // 02 星穹：发光冰蓝星环圆标（1:1 呼应 `ui_page_02`）
            let (ar, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            let c = ar.center();
            let pulse = if streaming {
                0.5 + 0.5 * (elapsed * 4.0).sin()
            } else {
                0.3
            };
            ui.painter().circle_filled(
                c,
                11.0 + pulse * 1.4,
                palette::with_alpha(tp.accent_primary, 42),
            );
            ui.painter().circle_filled(
                c,
                9.6,
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.24, 224),
            );
            ui.painter().circle_stroke(
                c,
                9.6,
                Stroke::new(1.25_f32, palette::with_alpha(tp.accent_primary, 215)),
            );
            paint_icon(
                ui.painter(),
                c,
                11.5,
                IconKind::Sparkles,
                tp.accent_highlight,
                elapsed,
            );
        }
        ThemeId::AstrolabeLattice => {
            // 09 星象：香槟金 6px 菱形标
            let (ar, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            let c = ar.center();
            let rad = 9.5_f32;
            let pts = vec![
                pos2(c.x, c.y - rad),
                pos2(c.x + rad, c.y),
                pos2(c.x, c.y + rad),
                pos2(c.x - rad, c.y),
            ];
            ui.painter().add(Shape::convex_polygon(
                pts,
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.22, 232),
                Stroke::new(1.0_f32, tp.accent_primary),
            ));
            paint_icon(
                ui.painter(),
                c,
                10.5,
                IconKind::Sparkles,
                tp.accent_primary,
                elapsed,
            );
        }
        _ => {
            let (ir, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            ui.painter()
                .circle_filled(ir.center(), 9.2, palette::with_alpha(role_col, 32));
            ui.painter().circle_stroke(
                ir.center(),
                9.2,
                Stroke::new(1.0_f32, palette::with_alpha(role_col, 145)),
            );
            paint_icon(
                ui.painter(),
                ir.center(),
                12.0,
                if streaming {
                    IconKind::BrandOrb
                } else {
                    IconKind::Sparkles
                },
                role_col,
                elapsed,
            );
        }
    }
}

/// 在消息下方渲染「记住这条」作用范围微选条及已固定芯片/取消固定/待同步重试控件。
pub(super) fn render_inline_pin_controls(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    msg_key: &str,
    excerpt_src: &str,
    health_online: bool,
    align_right: bool,
) {
    let tp = active_palette();
    let session_key = state.active_draft_key();
    let existing = state
        .project_index
        .find_pinned_note(&session_key, msg_key)
        .cloned();
    let picker_open = state.pin_picker_message_key.as_deref() == Some(msg_key);

    if !picker_open && existing.is_none() {
        return;
    }

    let layout = if align_right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };

    if let Some(note) = existing {
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let src_short = short_session_id(&note.source_session_id);
            let sync_part = if note.backend_sync_status.is_empty() {
                String::new()
            } else {
                format!(" · {}", note.backend_sync_status)
            };
            let badge_txt = format!(
                "已记住 · {} · 来源 {}{}",
                note.scope.label_zh(),
                src_short,
                sync_part
            );
            semantic_badge(ui, &tp, &badge_txt, tp.semantic_ok);
            if crate::ui_kit::micro_pill_button(ui, "取消固定", tp.text_secondary, false).clicked()
            {
                state.project_index.unpin_memory_note(&note.id);
                state.persist_project_index();
                state.pending_companion_toast = Some(("已取消固定该条记录".to_string(), true));
            }
            if note.scope == MemoryScope::GlobalLongTerm
                && note.backend_sync_status.contains("待同步")
            {
                if crate::ui_kit::micro_pill_button(ui, "重试同步", tp.accent_primary, true)
                    .clicked()
                {
                    api.append_ledger(LedgerAppendRequest {
                        r#type: "rule".to_string(),
                        text: note.excerpt.clone(),
                        r#ref: Some(format!("workspace:{}:{}", note.source_session_id, note.message_id)),
                        feel: None,
                        session_id: state.selected_session_id.clone(),
                        by_user: true,
                        allow_promise: true,
                    });
                    if let Some(target) = state
                        .project_index
                        .pinned_notes
                        .iter_mut()
                        .find(|n| n.id == note.id)
                    {
                        target.backend_sync_status = if health_online {
                            "已提交后端同步".to_string()
                        } else {
                            "本地已存 · 离线待同步".to_string()
                        };
                    }
                    state.persist_project_index();
                }
            }
        });
    }

    if picker_open {
        ui.add_space(3.0);
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, tp.accent_primary, 0.08, 232))
            .stroke(Stroke::new(
                0.9_f32,
                palette::with_alpha(tp.accent_primary, 155),
            ))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    ui.label(bold_text("记住范围:", type_scale::CAPTION, tp.text_primary));
                    for scope in MemoryScope::ALL {
                        if interactive_chip(
                            ui,
                            &tp,
                            scope.label_zh(),
                            state.pin_picker_scope == scope,
                            tp.accent_primary,
                        )
                        .clicked()
                        {
                            state.pin_picker_scope = scope;
                        }
                    }
                    if crate::ui_kit::micro_pill_button(ui, "确认记住", tp.accent_primary, true)
                        .clicked()
                    {
                        let excerpt = truncate_chars(excerpt_src.trim(), 160);
                        let scope = state.pin_picker_scope;
                        let sync_status = if scope == MemoryScope::GlobalLongTerm {
                            api.append_ledger(LedgerAppendRequest {
                                r#type: "rule".to_string(),
                                text: excerpt.clone(),
                                r#ref: Some(format!("workspace:{session_key}:{msg_key}")),
                                feel: None,
                                session_id: state.selected_session_id.clone(),
                                by_user: true,
                                allow_promise: true,
                            });
                            if health_online {
                                "已提交后端同步".to_string()
                            } else {
                                "本地已存 · 离线待同步".to_string()
                            }
                        } else {
                            String::new()
                        };
                        state.project_index.pin_memory_note(
                            msg_key.to_string(),
                            excerpt,
                            scope,
                            session_key.clone(),
                            state.active_project_id.clone(),
                            state.active_round_id.clone(),
                            sync_status.clone(),
                        );
                        state.persist_project_index();
                        state.pin_picker_message_key = None;
                        // ION 420ms 「记住这条」确认单次扫光脉冲
                        let now_t = ui.ctx().input(|i| i.time);
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                Id::new("ws_pin_confirm_sweep_v45"),
                                (msg_key.to_string(), now_t),
                            );
                        });
                        let toast_msg = if sync_status.is_empty() {
                            format!("已记住该条（范围：{}）", scope.label_zh())
                        } else {
                            format!("已记住该条（范围：{} · {}）", scope.label_zh(), sync_status)
                        };
                        state.pending_companion_toast = Some((toast_msg, true));
                    }
                    if crate::ui_kit::micro_pill_button(ui, "取消", tp.text_secondary, false)
                        .clicked()
                    {
                        state.pin_picker_message_key = None;
                    }
                });
            });
    }
}

/// 渲染单条非工具消息（用户、助手、HMM 图脉冲、系统提示），返回 `(点击图片, 引用文本, 朗读文本)`。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_single_message(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    idx: usize,
    text_col_w: f32,
    content_col_w: f32,
    health_online: bool,
    elapsed: f32,
) -> (Option<(u64, [usize; 2])>, Option<String>, Option<String>) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let mut clicked_img = None;
    let mut quote_req = None;
    let mut speak_req = None;

    let mut reasoning_open_update = None;
    let mut post_pin_render: Option<(String, String, bool)> = None;

    let Some(current_entry) = state.messages.get(idx) else {
        return (None, None, None);
    };

    // 1. 最新一条非流式消息 160ms 平滑淡入 + 8px 上浮入场（Full 物理 / Reduced 90ms 纯淡入 / Focus 0ms，落稳即 0Hz）
    let is_latest_msg = idx + 1 == state.messages.len();
    let is_streaming_entry = matches!(current_entry, ChatEntry::Assistant { streaming: true, .. });
    let motion_mode = crate::theme::active_motion_mode();
    let mut latest_entry_t = 1.0_f32;
    if is_latest_msg && !is_streaming_entry && motion_mode != crate::theme::MotionMode::Off {
        let now_t = ui.ctx().input(|i| i.time);
        let msg_sig = (state.selected_session_id.clone(), idx, state.messages.len());
        let entry_id = Id::new("ws_latest_msg_entry_v45");
        let start_t = ui.ctx().data_mut(|d| {
            let prev = d.get_temp::<((Option<String>, usize, usize), f64)>(entry_id);
            match prev {
                Some((sig, t0)) if sig == msg_sig => t0,
                _ => {
                    d.insert_temp(entry_id, (msg_sig, now_t));
                    now_t
                }
            }
        });
        let dur = if motion_mode == crate::theme::MotionMode::Full {
            0.16_f32
        } else {
            crate::ui_motion::REDUCED_FADE_SEC
        };
        let dt_e = (now_t - start_t) as f32;
        if dt_e >= 0.0 && dt_e < dur {
            let u = (dt_e / dur).clamp(0.0, 1.0);
            latest_entry_t = 1.0 - (1.0 - u) * (1.0 - u) * (1.0 - u);
            ui.ctx()
                .request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
        }
    }
    let entry_dy = if motion_mode == crate::theme::MotionMode::Full && latest_entry_t < 0.995 {
        (1.0 - latest_entry_t) * 8.0
    } else {
        0.0
    };
    if entry_dy > 0.05 {
        ui.add_space(entry_dy);
    }

    // 2. 「记住这条」确认 420ms 单次扫光查询（匹配当前消息即点亮收束，结束后自动 0Hz）
    let pin_ctx = ui.ctx().clone();
    let pin_sweep_for = |target_key: &str| -> f32 {
        if motion_mode != crate::theme::MotionMode::Full {
            return -1.0;
        }
        let Some((key, t0)) = pin_ctx
            .data(|d| d.get_temp::<(String, f64)>(Id::new("ws_pin_confirm_sweep_v45")))
        else {
            return -1.0;
        };
        if key != target_key {
            return -1.0;
        }
        let dt_p = (pin_ctx.input(|i| i.time) - t0) as f32;
        if dt_p >= 0.0 && dt_p < 0.42 {
            pin_ctx
                .request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
            (dt_p / 0.42).clamp(0.01, 0.99)
        } else {
            -1.0
        }
    };

    match &state.messages[idx] {
        ChatEntry::User {
            text,
            time,
            is_steer,
            images,
        } => {
            let accent = if *is_steer {
                tp.semantic_warn
            } else {
                tp.accent_primary
            };
            let bg = if is_editorial {
                palette::mix_color(tp.surface_2, tp.accent_warm, 0.14, 240)
            } else {
                palette::mix_color(tp.surface_2, accent, 0.12, 212)
            };
            let user_row_bar_rect_key = Id::new("u_hov_bar_rect").with(idx);
            let prev_bar_rect = ui.ctx().data(|d| d.get_temp::<Rect>(user_row_bar_rect_key));
            let pointer_pos = ui.ctx().input(|i| i.pointer.hover_pos());
            let mut bubble_rect = Rect::NOTHING;
            let mut bubble_hovered = false;

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let bubble_max = (text_col_w * 0.84).max(220.0);
                    let u_slot = ui.painter().add(Shape::Noop);
                    let resp = Frame::NONE
                        .inner_margin(Margin::symmetric(13, 9))
                        .show(ui, |ui| {
                            ui.set_max_width(bubble_max);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                if *is_steer || time.is_some() {
                                    ui.horizontal(|ui| {
                                        if *is_steer {
                                            semantic_badge(ui, &tp, "实时插话", tp.semantic_warn);
                                        }
                                        if let Some(t) = time.as_deref() {
                                            ui.label(mono_meta(
                                                t,
                                                type_scale::CAPTION,
                                                tp.text_muted,
                                            ));
                                        }
                                    });
                                    ui.add_space(3.0);
                                }
                                if !text.is_empty() {
                                    ui.label(
                                        RichText::new(text)
                                            .size(type_scale::BODY)
                                            .color(tp.text_primary),
                                    );
                                }
                                if !images.is_empty() {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                                        for im in images {
                                            let hash = image_content_hash(&im.data);
                                            let cached_texture = state
                                                .image_texture_cache
                                                .iter()
                                                .find(|(cached_hash, _)| *cached_hash == hash)
                                                .map(|(_, texture)| texture.clone());
                                            if let Some(tex) = cached_texture
                                            {
                                                let sz = tex.size_vec2();
                                                let scale = (220.0 / sz.x.max(1.0))
                                                    .min(180.0 / sz.y.max(1.0))
                                                    .min(1.0);
                                                let disp = vec2(
                                                    (sz.x * scale).max(52.0),
                                                    (sz.y * scale).max(52.0),
                                                );
                                                let (r, rresp) =
                                                    ui.allocate_exact_size(disp, Sense::click());
                                                if rresp.hovered() {
                                                    ui.ctx()
                                                        .set_cursor_icon(CursorIcon::PointingHand);
                                                }
                                                if ui.is_rect_visible(r) {
                                                    if let Some(pos) = state
                                                        .image_texture_cache
                                                        .iter()
                                                        .position(|(cached_hash, _)| *cached_hash == hash)
                                                    {
                                                        if pos + 1 < state.image_texture_cache.len() {
                                                            let entry = state.image_texture_cache.remove(pos);
                                                            state.image_texture_cache.push(entry);
                                                        }
                                                    }
                                                    paint_rounded_image(
                                                        ui.painter(),
                                                        r,
                                                        tex.id(),
                                                        Rect::from_min_max(
                                                            pos2(0.0, 0.0),
                                                            pos2(1.0, 1.0),
                                                        ),
                                                        8.0,
                                                        Color32::WHITE,
                                                    );
                                                    ui.painter().rect_stroke(
                                                        r,
                                                        CornerRadius::same(8),
                                                        Stroke::new(1.0_f32, tp.border_glass),
                                                        StrokeKind::Inside,
                                                    );
                                                }
                                                // 关键改进：单击即开画廊 / 灯箱预览！
                                                if rresp
                                                    .on_hover_text("单击在画廊放大预览")
                                                    .clicked()
                                                {
                                                    clicked_img = Some((
                                                        hash,
                                                        [
                                                            sz.x.round() as usize,
                                                            sz.y.round() as usize,
                                                        ],
                                                    ));
                                                }
                                            } else if state.failed_image_hashes.contains(&hash) {
                                                ui.label(mono_meta(
                                                    "(图片解码失败)",
                                                    type_scale::CAPTION,
                                                    tp.semantic_warn,
                                                ));
                                            } else {
                                                let (r, _) = ui.allocate_exact_size(
                                                    vec2(88.0, 62.0),
                                                    Sense::hover(),
                                                );
                                                if ui.is_rect_visible(r) {
                                                    request_chat_image_decode_if_room_fields(
                                                        ui.ctx(),
                                                        hash,
                                                        &im.data,
                                                        &state.failed_image_hashes,
                                                        &mut state.decoding_image_hashes,
                                                        &state.inflight_decode_threads,
                                                        &state.img_decode_tx,
                                                        state.image_cache_generation,
                                                        &state.image_cache_generation_atomic,
                                                    );
                                                    ui.painter().rect_filled(
                                                        r,
                                                        CornerRadius::same(8),
                                                        tp.bg_input,
                                                    );
                                                    ui.painter().text(
                                                        r.center(),
                                                        Align2::CENTER_CENTER,
                                                        "解码中...",
                                                        FontId::proportional(type_scale::CAPTION),
                                                        tp.text_muted,
                                                    );
                                                }
                                            }
                                        }
                                    });
                                }
                            });
                        })
                        .response;

                    // 4.5.1 克制右对齐用户气泡：CornerRadius {17, 17, 3, 17} + 2px 右侧薰衣草棱线 + 零投影零二次模糊
                    let _ = (bg, accent);
                    let u_fill_base = if cur_theme == ThemeId::IonTide && !tp.is_light {
                        Color32::from_rgb(0x14, 0x23, 0x46)
                    } else if is_editorial {
                        palette::mix_color(tp.surface_2, tp.accent_warm, 0.12, 242)
                    } else if tp.is_light {
                        palette::mix_color(tp.surface_2, tp.accent_secondary, 0.09, 240)
                    } else {
                        palette::mix_color(tp.surface_1, tp.accent_secondary, 0.12, 236)
                    };
                    let u_fill = palette::with_alpha(
                        u_fill_base,
                        (u_fill_base.a() as f32 * latest_entry_t).round() as u8,
                    );
                    let u_sweep = pin_sweep_for(&format!("u_msg_{idx}"));
                    let u_cr = if tp.use_chamfer {
                        CornerRadius::same(tp.chip_radius())
                    } else {
                        CornerRadius {
                            nw: 17,
                            ne: 17,
                            se: 3,
                            sw: 17,
                        }
                    };
                    let u_border = if u_sweep > 0.0 {
                        tp.semantic_ok
                    } else if cur_theme == ThemeId::IonTide && !tp.is_light {
                        Color32::from_rgba_unmultiplied(120, 155, 239, 36)
                    } else {
                        palette::with_alpha(tp.hairline, 125)
                    };
                    let right_edge_col = if *is_steer {
                        tp.semantic_warn
                    } else if cur_theme == ThemeId::IonTide && !tp.is_light {
                        Color32::from_rgba_unmultiplied(167, 154, 255, 140)
                    } else {
                        palette::with_alpha(tp.accent_secondary, 155)
                    };
                    let ur = resp.rect;
                    let right_bar = Rect::from_min_max(
                        pos2(ur.right() - 2.0, ur.top() + 8.0),
                        pos2(ur.right(), (ur.bottom() - 4.0).max(ur.top() + 10.0)),
                    );
                    ui.painter().set(
                        u_slot,
                        Shape::Vec(vec![
                            Shape::rect_filled(ur, u_cr, u_fill),
                            Shape::rect_stroke(ur, u_cr, Stroke::new(1.0_f32, u_border), StrokeKind::Inside),
                            Shape::rect_filled(right_bar, CornerRadius::same(1), right_edge_col),
                        ]),
                    );
                    bubble_rect = resp.rect;
                    bubble_hovered = resp.hovered();
                });

                // 紧贴用户气泡正下方右对齐渲染 [复制] [引用] 操作条，包裹统一连续热区，杜绝隔空与捉迷藏消失
                if !text.is_empty() {
                    let row_hovered = bubble_hovered
                        || is_message_hover_zone_hit(bubble_rect, prev_bar_rect, pointer_pos);
                    let (act_opt, bar_rect) = render_message_hover_actions_aligned(
                        ui,
                        &format!("u_hov_{idx}"),
                        row_hovered,
                        false,
                        true,
                        elapsed,
                    );
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(user_row_bar_rect_key, bar_rect));
                    let msg_key = format!("u_msg_{idx}");
                    if let Some(act) = act_opt {
                        match act {
                            MessageHoverAction::Copy => {
                                ui.ctx().copy_text(text.clone());
                                state.pending_companion_toast =
                                    Some(("已复制用户消息".to_string(), true));
                            }
                            MessageHoverAction::Quote => {
                                quote_req = Some(text.clone());
                            }
                            MessageHoverAction::Speak => {}
                            MessageHoverAction::Remember => {
                                if state.pin_picker_message_key.as_deref() == Some(msg_key.as_str())
                                {
                                    state.pin_picker_message_key = None;
                                } else {
                                    state.pin_picker_message_key = Some(msg_key.clone());
                                }
                            }
                        }
                    }
                    post_pin_render = Some((msg_key, text.clone(), true));
                }
            });
        }

        ChatEntry::Assistant {
            text,
            reasoning,
            reasoning_open,
            streaming,
            time,
        } => {
            let mut reasoning_open = *reasoning_open;
            // 若消息包含表格或代码块，自动放宽至 content_col_w (860px)，普通纯文本严守 760px 杂志列宽
            let has_wide_block = text.contains("```") || text.contains("\n|");
            let max_w = if has_wide_block {
                content_col_w
            } else {
                text_col_w
            };
            let role_col = if *streaming {
                tp.semantic_ok
            } else if cur_theme == ThemeId::ObsidianPrism {
                tp.accent_primary
            } else {
                tp.accent_secondary
            };

            // 4.5.1 全 16 主题助手正文彻底去气泡化（严守 LG-002：零边框、零 SdfSurfaceStyle 贴卡、零 L1StageBackdrop 模糊）
            let a_sweep = pin_sweep_for(&format!("a_msg_{idx}"));
            let card_resp = {
                let inner_r = Frame::NONE
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_max_width(max_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            if is_editorial {
                                paint_celadon_diamond_mark(ui, 13.0, tp.accent_primary);
                                ui.label(serif_heading(
                                    "AgentSoul",
                                    type_scale::CAPTION + 1.0,
                                    tp.accent_primary,
                                ));
                            } else {
                                paint_themed_assistant_avatar(
                                    ui, &tp, cur_theme, role_col, *streaming, elapsed,
                                );
                                ui.label(bold_text(
                                    "AgentSoul",
                                    type_scale::CAPTION,
                                    tp.accent_highlight,
                                ));
                            }
                            if *streaming {
                                semantic_badge(ui, &tp, "流式生成中", tp.semantic_ok);
                            }
                            if let Some(t) = time.as_deref() {
                                ui.label(mono_meta(t, type_scale::CAPTION, tp.text_muted));
                            }
                        });

                        if !reasoning.is_empty() {
                            ui.add_space(6.0);
                            render_reasoning_collapsible(
                                ui,
                                &format!("reason_{idx}"),
                                &reasoning,
                                &mut reasoning_open,
                                *streaming,
                                elapsed,
                            );
                        }

                        ui.add_space(7.0);
                        if text.is_empty() && *streaming {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("正在组织回复")
                                        .size(type_scale::READING_BODY)
                                        .color(tp.text_muted),
                                );
                                let pulse = 0.28 + 0.72 * (elapsed * 4.6).sin().abs();
                                let (cr, _) =
                                    ui.allocate_exact_size(vec2(3.0, 15.0), Sense::hover());
                                ui.painter().rect_filled(
                                    cr,
                                    CornerRadius::same(1),
                                    palette::with_alpha(tp.accent_primary, (255.0 * pulse) as u8),
                                );
                            });
                        } else if !text.is_empty() {
                            render_markdown_body(ui, &format!("md_{idx}"), &text, elapsed);
                            if *streaming {
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    let pulse = 0.22 + 0.78 * (elapsed * 5.0).sin().abs();
                                    let (cr, _) =
                                        ui.allocate_exact_size(vec2(3.0, 15.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        cr,
                                        CornerRadius::same(1),
                                        palette::with_alpha(
                                            tp.accent_primary,
                                            (255.0 * pulse) as u8,
                                        ),
                                    );
                                    ui.label(mono_meta(
                                        "生成中...",
                                        type_scale::CAPTION,
                                        palette::with_alpha(tp.text_muted, (210.0 * pulse) as u8),
                                    ));
                                });
                            }
                        }
                    })
                    .response;
                if a_sweep > 0.0 && a_sweep < 1.0 {
                    let env = (a_sweep * std::f32::consts::PI).sin();
                    ui.painter().line_segment(
                        [
                            pos2(inner_r.rect.left() + 2.0, inner_r.rect.top() + 4.0),
                            pos2(inner_r.rect.left() + 2.0, inner_r.rect.bottom() - 4.0),
                        ],
                        Stroke::new(2.0_f32, palette::with_alpha(tp.semantic_ok, (220.0 * env) as u8)),
                    );
                }
                // 极淡底部分隔发丝线（轻呼吸留白，无框无糊）
                ui.painter().line_segment(
                    [
                        pos2(inner_r.rect.left() + 8.0, inner_r.rect.bottom() + 4.0),
                        pos2(inner_r.rect.right() - 8.0, inner_r.rect.bottom() + 4.0),
                    ],
                    Stroke::new(
                        0.65_f32,
                        palette::with_alpha(tp.hairline, if is_editorial { 145 } else { 58 }),
                    ),
                );
                inner_r
            };

            reasoning_open_update = Some(reasoning_open);

            // 悬停操作栏（复制 / 引用 / 朗读），统一连续热区 + 柔和常驻微显
            if !*streaming && !text.is_empty() {
                let ai_bar_rect_key = Id::new("a_hov_bar_rect").with(idx);
                let prev_ai_bar_rect = ui.ctx().data(|d| d.get_temp::<Rect>(ai_bar_rect_key));
                let pointer_pos = ui.ctx().input(|i| i.pointer.hover_pos());
                let ai_hovered = card_resp.hovered()
                    || is_message_hover_zone_hit(card_resp.rect, prev_ai_bar_rect, pointer_pos);
                let (act_opt, ai_bar_rect) = render_message_hover_actions_aligned(
                    ui,
                    &format!("a_hov_{idx}"),
                    ai_hovered,
                    true,
                    false,
                    elapsed,
                );
                ui.ctx()
                    .data_mut(|d| d.insert_temp(ai_bar_rect_key, ai_bar_rect));
                let msg_key = format!("a_msg_{idx}");
                if let Some(act) = act_opt {
                    match act {
                        MessageHoverAction::Copy => {
                            ui.ctx().copy_text(text.clone());
                            state.pending_companion_toast =
                                Some(("已复制助手回复全文".to_string(), true));
                        }
                        MessageHoverAction::Quote => {
                            quote_req = Some(text.clone());
                        }
                        MessageHoverAction::Speak => {
                            speak_req = Some(clean_reply_for_speech_or_whisper(&text, 240));
                        }
                        MessageHoverAction::Remember => {
                            if state.pin_picker_message_key.as_deref() == Some(msg_key.as_str()) {
                                state.pin_picker_message_key = None;
                            } else {
                                state.pin_picker_message_key = Some(msg_key.clone());
                            }
                        }
                    }
                }
                post_pin_render = Some((msg_key, text.clone(), false));
            }
        }

        ChatEntry::HmmPush {
            ptr,
            snippet,
            weight,
            topic_shifted,
        } => {
            let h_slot = ui.painter().add(Shape::Noop);
            let h_inner = Frame::NONE
                .inner_margin(Margin {
                    left: 14,
                    right: 11,
                    top: 7,
                    bottom: 7,
                })
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        semantic_badge(ui, &tp, "HMM 图脉冲线索", tp.accent_primary);
                        ui.label(mono_meta(
                            format!("{ptr} · w={weight:.2}"),
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if *topic_shifted {
                            semantic_badge(ui, &tp, "话题跃迁", tp.semantic_warn);
                        }
                    });
                    if !snippet.trim().is_empty() {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(truncate_chars(&snippet, 160))
                                .size(type_scale::CAPTION)
                                .color(tp.text_primary),
                        );
                    }
                });
            let hst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(palette::mix_color(
                    tp.surface_2,
                    tp.accent_primary,
                    0.08,
                    218,
                )),
                Some(tp.accent_primary),
                Some(tp.accent_primary),
                false,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                h_slot,
                h_inner.response.rect,
                &hst,
            );
        }

        ChatEntry::SystemNotice {
            kind,
            title,
            detail,
        } => {
            let col = match kind {
                NoticeKind::Success => tp.semantic_ok,
                NoticeKind::Warn => tp.semantic_warn,
                NoticeKind::Error => tp.semantic_err,
                NoticeKind::Info => tp.accent_secondary,
            };
            let n_slot = ui.painter().add(Shape::Noop);
            let n_inner = Frame::NONE
                .inner_margin(Margin {
                    left: 14,
                    right: 11,
                    top: 7,
                    bottom: 7,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        semantic_badge(ui, &tp, &title, col);
                        ui.add(
                            egui::Label::new(
                                RichText::new(detail)
                                    .size(type_scale::CAPTION)
                                    .color(tp.text_secondary),
                            )
                            .wrap(),
                        );
                    });
                });
            let nst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(palette::mix_color(tp.surface_1, col, 0.07, 222)),
                Some(col),
                Some(col),
                false,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                n_slot,
                n_inner.response.rect,
                &nst,
            );
        }

        ChatEntry::ToolCall { .. } => {}
    }

    if let Some((msg_key, excerpt_src, align_right)) = post_pin_render {
        render_inline_pin_controls(
            ui,
            api,
            state,
            &msg_key,
            &excerpt_src,
            health_online,
            align_right,
        );
    }

    if let Some(reasoning_open) = reasoning_open_update {
        if let Some(ChatEntry::Assistant {
            reasoning_open: current,
            ..
        }) = state.messages.get_mut(idx)
        {
            *current = reasoning_open;
        }
    }

    (clicked_img, quote_req, speak_req)
}

