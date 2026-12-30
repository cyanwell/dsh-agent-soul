#[allow(unused_imports)]
use super::*;

#[inline]
pub(super) fn welcome_status_subtitle(health: Option<&HealthResponse>) -> String {
    match health {
        Some(h) if h.ok => format!(
            "Core 在线 · {} 活跃会话 · Ctrl+K 唤起指令板",
            h.sessions.unwrap_or(0)
        ),
        _ => "正在确认连接 · Ctrl+K 唤起指令板".to_string(),
    }
}

/// 通透大排印空会话欢迎区（去除旧矩形 Hero 贴图，让右侧 30% 落地立绘与通透底图成为视觉绝对主角）+ 3 张 `soul_gfx` SDF 快捷启程卡。
pub(super) fn render_welcome_hero(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    max_w: f32,
    max_h: f32,
    elapsed: f32,
    has_wallpaper: bool,
) {
    let in_ion_oneshot = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new("ion_oneshot_shell_active")))
        .unwrap_or(false);
    if !in_ion_oneshot && active_desktop_shell_mode() == DesktopShellMode::TideArc {
        render_tide_arc_welcome_hero(ui, api, state, health, max_w);
        return;
    }
    let tp = active_palette();
    let cur_theme = active_theme();
    if cur_theme == ThemeId::TideLetterR2 {
        let letter_prompts = [
            crate::tide_r2::WelcomePromptItem {
                code: "01",
                title: "体征与记忆巡检",
                hint: "联合体检宿主、换气水位与四域存储健康",
                icon_kind: crate::tide_r2::ArcDomainIcon::Lingxi,
            },
            crate::tide_r2::WelcomePromptItem {
                code: "02",
                title: "ECHO 脉络深挖",
                hint: "穿透 FTS5 真索引、图记忆桥边与《墨》账本",
                icon_kind: crate::tide_r2::ArcDomainIcon::Memory,
            },
            crate::tide_r2::WelcomePromptItem {
                code: "03",
                title: "今日节奏梳理",
                hint: "汇总未完成承诺、待拍板事项与推进优先级",
                icon_kind: crate::tide_r2::ArcDomainIcon::Dialogue,
            },
        ];
        let prompt_bodies = [
            "帮我排查当前体征与记忆状态",
            "检索 ECHO 里的关键脉络",
            "梳理今天的工作待办",
        ];
        let hero_backdrop = state
            .asset_cache
            .load_welcome_hero(ui.ctx(), &state.asset_locator, cur_theme)
            .map(|(tex_id, sz, _)| (tex_id, sz));
        if let Some(picked) = crate::tide_r2::render_chat_welcome_letter_deck(
            ui,
            &mut state.tide_r2_assets,
            cur_theme,
            hero_backdrop,
            &letter_prompts,
        ) {
            if let Some(body) = prompt_bodies.get(picked) {
                state.welcome_prompt(api, (*body).to_string());
            }
        }
        return;
    }
    if crate::ion::active(&tp) {
        let sessions = health
            .filter(|h| h.ok)
            .map(|h| h.sessions.unwrap_or(0) as u64);
        if let Some(request) = crate::ion::welcome(ui, max_w, max_h, sessions) {
            state.ion_start(request);
        }
        render_welcome_resume_pill(ui, api, state, elapsed);
        return;
    }
    let is_editorial = tp.archetype().is_editorial_paper();
    let hero_w = if has_wallpaper {
        (max_w * 0.42).clamp(340.0, 440.0).min(max_w.max(1.0))
    } else {
        max_w.min(640.0)
    };
    let top_gap = if has_wallpaper { (max_h * 0.16).clamp(36.0, 96.0) } else { (max_h * 0.12).clamp(24.0, 84.0) };
    ui.add_space(top_gap);

    // 1. 4.5.1 轻盈诗意问候区（有壁纸时铺局部柔化羽化软底，无硬框、不遮脸、不糊全屏）
    let hero_soft_slot = ui.painter().add(egui::Shape::Noop);
    let hero_resp = Frame::NONE
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_max_width(hero_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if is_editorial {
                    paint_celadon_diamond_mark(ui, 12.0, tp.accent_primary);
                }
                ui.label(
                    RichText::new(format!("AGENTSOUL  /  {}", cur_theme.display_name()))
                        .size(crate::theme::scaled_px(type_scale::EYEBROW_MONO))
                        .color(tp.accent_primary),
                );
            });

            ui.add_space(10.0);
            if tp.archetype().prefers_serif_headings() || is_editorial {
                ui.label(serif_heading(
                    "想从哪里接着聊？",
                    type_scale::HERO_GREETING,
                    tp.text_primary,
                ));
            } else {
                ui.label(bold_text(
                    "想从哪里接着聊？",
                    type_scale::HERO_GREETING - 2.0,
                    tp.text_primary,
                ));
            }
            ui.add_space(6.0);
            let sub = welcome_status_subtitle(health);
            ui.label(
                RichText::new(sub)
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
        });
    if has_wallpaper {
        let r = hero_resp.response.rect.expand2(vec2(24.0, 14.0));
        let center = r.center();
        let rx = (r.width() * 0.5).max(1.0);
        let ry = (r.height() * 0.5).max(1.0);
        let peak_a = if tp.is_light { 138 } else { 148 };
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(center, palette::with_alpha(tp.surface_0, peak_a));
        let segs = 24usize;
        for i in 0..=segs {
            let ang = (i as f32 / segs as f32) * std::f32::consts::TAU;
            mesh.colored_vertex(
                pos2(center.x + ang.cos() * rx, center.y + ang.sin() * ry),
                palette::with_alpha(tp.surface_0, 0),
            );
        }
        for i in 1..=segs as u32 {
            mesh.add_triangle(0, i, i + 1);
        }
        ui.painter().set(hero_soft_slot, egui::Shape::mesh(mesh));
    }

    ui.add_space(14.0);

    // 2. 3 枚轻盈 36px 圆角建议胶囊（r=20，无重阴影、无内模糊，彻底告别 118px 重卡片）
    let prompts: &[(IconKind, &str, &str, &str, Color32)] = &[
        (
            IconKind::VitalPulse,
            "体征与记忆巡检",
            "帮我排查当前体征与记忆状态",
            "联合体检 5 大宿主、换气水位与四域存储健康",
            tp.semantic_ok,
        ),
        (
            IconKind::SearchEcho,
            "ECHO 脉络深挖",
            "检索 ECHO 里的关键脉络",
            "穿透 FTS5 真索引、图记忆桥边与《墨》账本",
            tp.accent_secondary,
        ),
        (
            IconKind::InkLedger,
            "今日节奏梳理",
            "梳理今天的工作待办",
            "汇总未完成承诺、待拍板事项与推进优先级",
            tp.accent_highlight,
        ),
    ];

    let mut quick_prompt: Option<String> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
        for &(icon_kind, title, prompt, desc, accent) in prompts {
            let font = FontId::proportional(crate::theme::scaled_px(13.0));
            let galley = ui
                .painter()
                .layout_no_wrap(title.to_string(), font, tp.text_primary);
            let pill_w = (galley.size().x + 42.0).clamp(118.0, 240.0).ceil();
            let (rect, resp) = ui.allocate_exact_size(vec2(pill_w, 36.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(rect) {
                let fill = if tp.is_light {
                    palette::mix_color(
                        tp.surface_1,
                        accent,
                        if resp.hovered() { 0.11 } else { 0.04 },
                        234,
                    )
                } else {
                    palette::mix_color(
                        tp.surface_1,
                        accent,
                        if resp.hovered() { 0.16 } else { 0.05 },
                        if resp.hovered() { 218 } else { 178 },
                    )
                };
                let stroke_col = palette::mix_color(
                    tp.hairline,
                    accent,
                    if resp.hovered() { 0.72 } else { 0.30 },
                    if resp.hovered() { 188 } else { 96 },
                );
                let cr = CornerRadius::same(20);
                ui.painter().rect_filled(rect, cr, fill);
                ui.painter()
                    .rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);
                paint_icon(
                    ui.painter(),
                    pos2(rect.left() + 18.0, rect.center().y),
                    14.0,
                    icon_kind,
                    accent,
                    0.0,
                );
                ui.painter().galley(
                    pos2(
                        rect.left() + 31.0,
                        rect.center().y - galley.size().y * 0.5 - 0.5,
                    ),
                    galley,
                    tp.text_primary,
                );
            }
            if resp.on_hover_text(desc).clicked() {
                quick_prompt = Some(prompt.to_string());
            }
        }
    });

    if let Some(p) = quick_prompt {
        state.welcome_prompt(api, p);
    }
    render_welcome_resume_pill(ui, api, state, elapsed);
}

/// 仅当 `project_index.resume` 存在真实上次选稿记录时，在首屏建议丸下方渲染极轻单行「继续上次」胶囊。
pub(super) fn render_welcome_resume_pill(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    if state.selected_session_id.is_some() || !state.messages.is_empty() {
        return;
    }
    let Some(info) = state.project_index.resume_card_info() else {
        return;
    };
    let tp = active_palette();
    ui.add_space(10.0);
    Frame::NONE
        .fill(palette::mix_color(tp.surface_1, tp.accent_primary, 0.06, 196))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.accent_primary, 110),
        ))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.label(bold_text("继续上次", type_scale::CAPTION, tp.accent_primary));
                ui.label(
                    RichText::new(format!(
                        "{} / {} / {}稿 v{}",
                        info.project_name, info.round_title, info.group_label, info.version
                    ))
                    .size(type_scale::CAPTION)
                    .color(tp.text_primary),
                );
                if action_pill_button(
                    ui,
                    Some(IconKind::Play),
                    &format!("继续改{}", info.group_label),
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    state.resume_from_last_selection(api);
                }
            });
        });
}

#[inline]
pub(crate) fn should_show_scroll_to_bottom_pill(
    has_messages: bool,
    user_scrolled_up: bool,
    max_scroll_y: f32,
) -> bool {
    has_messages && user_scrolled_up && max_scroll_y > 24.0
}

#[inline]
pub(crate) fn compute_welcome_hero_target_height(avail_h: f32) -> f32 {
    if avail_h.is_finite() && avail_h > 80.0 {
        avail_h.clamp(340.0, 560.0)
    } else {
        480.0
    }
}

pub(super) fn compute_tide_split_prompt_rects(copy_rect: Rect, cards_top: f32) -> [Rect; 3] {
    let bottom_pad = 8.0_f32;
    let avail_h = (copy_rect.bottom() - cards_top - bottom_pad).max(148.0);
    let gap = (avail_h * 0.055).clamp(8.0, 12.0);
    let card_h = ((avail_h - gap * 2.0) / 3.0).clamp(44.0, 82.0);
    [0, 1, 2].map(|i| {
        Rect::from_min_size(
            pos2(copy_rect.left(), cards_top + i as f32 * (card_h + gap)),
            vec2(copy_rect.width(), card_h),
        )
    })
}

pub(super) fn compute_widescreen_prompt_rects(bounds: Rect, cards_top: f32) -> [Rect; 3] {
    let col_gap = 12.0_f32;
    let card_w = ((bounds.width() - col_gap * 2.0) / 3.0).max(140.0);
    let card_h = (bounds.bottom() - cards_top - 4.0).clamp(80.0, 144.0);
    [0, 1, 2].map(|i| {
        Rect::from_min_size(
            pos2(bounds.left() + i as f32 * (card_w + col_gap), cards_top),
            vec2(card_w, card_h),
        )
    })
}

pub(super) fn render_tide_arc_welcome_hero(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    max_w: f32,
) {
    let tp = active_palette();
    let theme = active_theme();
    let eff_surface = crate::theme::active_effective_surface_style(&tp);
    let elapsed = ui.ctx().input(|i| i.time as f32);
    let avail = ui.available_rect_before_wrap();
    let target_w = max_w.min(avail.width()).max(560.0);
    let target_h = compute_welcome_hero_target_height(avail.height());
    let (bounds, _) = ui.allocate_exact_size(vec2(target_w, target_h), Sense::hover());
    let painter = ui.painter().with_clip_rect(bounds);

    let subtitle = match health {
        Some(status) if status.ok => {
            format!("CORE ONLINE  ·  {} 活跃会话", status.sessions.unwrap_or(0))
        }
        _ => "等待 Core 连接".to_string(),
    };
    let quick_prompts = [
        (
            "01",
            "检查当前状态",
            "梳理当下进展与优先事项",
            "检查当前状态，并梳理需要优先关注的事项",
        ),
        (
            "02",
            "检索记忆脉络",
            "召回关联记忆与关键线索",
            "检索与当前问题相关的关键记忆",
        ),
        (
            "03",
            "整理今日待办",
            "拆解行动项并排好优先级",
            "整理今天的工作待办并给出优先级建议",
        ),
    ];

    let mut send_prompt: Option<&str> = None;

    if theme == ThemeId::TideLetterR2 {
        // ── 布局 A：潮汐来信专属经典左右分栏（左 54% 护脸插画 + 48px 柔和渐变斜切带，右 46% 写一封信 + 3 张斜切启程卡）──
        painter.rect_filled(bounds, CornerRadius::ZERO, tp.surface_0);
        let hero_w = bounds.width() * 0.54;
        let hero_rect = Rect::from_min_size(bounds.min, vec2(hero_w, bounds.height()));
        let copy_rect = Rect::from_min_max(
            pos2(hero_rect.right() + 18.0, bounds.top()),
            pos2(bounds.right() - 4.0, bounds.bottom()),
        );

        if let Some((texture, size, _)) =
            state
                .asset_cache
                .load_welcome_hero(ui.ctx(), &state.asset_locator, theme)
        {
            painter.image(
                texture,
                hero_rect,
                compute_cover_uv(hero_rect, size, 0.50, 0.36),
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(hero_rect, CornerRadius::ZERO, tp.surface_1);
        }

        // 48px 精致柔和半透明渐变斜切过渡带（彻底消除旧版 126px 实心大斜切块挡脸 bug）
        let seam_w = 48.0_f32;
        let slant_dx = 22.0_f32;
        let bands = 4usize;
        let band_alphas = [48u8, 108u8, 178u8, 236u8];
        for i in 0..bands {
            let t0 = i as f32 / bands as f32;
            let t1 = (i + 1) as f32 / bands as f32;
            let x_top0 = hero_rect.right() - seam_w + seam_w * t0 + slant_dx * 0.5;
            let x_top1 = hero_rect.right() - seam_w + seam_w * t1 + slant_dx * 0.5;
            let x_bot0 = hero_rect.right() - seam_w + seam_w * t0 - slant_dx * 0.5;
            let x_bot1 = hero_rect.right() - seam_w + seam_w * t1 - slant_dx * 0.5;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(x_top0, hero_rect.top()),
                    pos2(x_top1, hero_rect.top()),
                    pos2(x_bot1, hero_rect.bottom()),
                    pos2(x_bot0, hero_rect.bottom()),
                ],
                palette::with_alpha(tp.surface_0, band_alphas[i]),
                Stroke::NONE,
            ));
        }
        // 紧贴右侧羽化边缘的 1px 主题斜切细线
        painter.line_segment(
            [
                pos2(hero_rect.right() + slant_dx * 0.5, hero_rect.top()),
                pos2(hero_rect.right() - slant_dx * 0.5, hero_rect.bottom()),
            ],
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 165)),
        );
        painter.line_segment(
            [hero_rect.left_bottom(), hero_rect.right_bottom()],
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 185)),
        );
        for index in 0..5 {
            let x = hero_rect.left() + 64.0 + index as f32 * 22.0;
            painter.line_segment(
                [
                    pos2(x, hero_rect.bottom() - 34.0),
                    pos2(x + 28.0, hero_rect.bottom() - 34.0),
                ],
                Stroke::new(0.7_f32, palette::with_alpha(tp.accent_primary, 115)),
            );
        }

        let compact = bounds.height() < 430.0;
        let top_pad = (bounds.height() * 0.06).clamp(14.0, 34.0);
        let eyebrow_y = copy_rect.top() + top_pad + 8.0;
        let heading_sz = if compact { 32.0 } else { 40.0 };
        let heading_y = eyebrow_y + if compact { 34.0 } else { 46.0 };
        let subtitle_y = heading_y + if compact { 26.0 } else { 34.0 };
        let cards_top = subtitle_y + if compact { 18.0 } else { 26.0 };

        painter.text(
            pos2(copy_rect.left(), eyebrow_y),
            Align2::LEFT_CENTER,
            "AGENT SOUL   /   OUTGOING",
            FontId::proportional(12.5),
            tp.accent_primary,
        );
        painter.text(
            pos2(copy_rect.left(), heading_y),
            Align2::LEFT_CENTER,
            "写一封信",
            FontId::proportional(heading_sz),
            tp.text_primary,
        );
        painter.text(
            pos2(copy_rect.left() + 2.0, subtitle_y),
            Align2::LEFT_CENTER,
            &subtitle,
            FontId::proportional(12.0),
            tp.text_secondary,
        );

        let card_rects = compute_tide_split_prompt_rects(copy_rect, cards_top);
        for (index, ((number, label, desc, prompt), row)) in
            quick_prompts.iter().zip(card_rects.iter()).enumerate()
        {
            let response = ui.interact(
                *row,
                ui.id().with(("tide_arc_chat_prompt", index)),
                Sense::click(),
            );
            let cut = (row.height() * 0.24).clamp(10.0, 18.0);
            let chamfer = vec![
                row.left_top(),
                pos2(row.right() - cut, row.top()),
                row.right_top(),
                pos2(row.right() - cut, row.bottom()),
                row.left_bottom(),
            ];
            painter.add(egui::Shape::convex_polygon(
                chamfer,
                if response.hovered() {
                    palette::with_alpha(tp.surface_1, 248)
                } else {
                    palette::with_alpha(tp.surface_1, 226)
                },
                Stroke::new(
                    if response.hovered() { 1.25_f32 } else { 1.0_f32 },
                    if response.hovered() {
                        palette::with_alpha(tp.accent_primary, 210)
                    } else {
                        palette::with_alpha(tp.hairline, 190)
                    },
                ),
            ));
            painter.line_segment(
                [
                    pos2(row.left() + 44.0, row.top()),
                    pos2(row.left() + 90.0, row.top()),
                ],
                Stroke::new(2.0_f32, tp.accent_primary),
            );
            let circle_r = (row.height() * 0.21).clamp(11.0, 15.0);
            painter.circle_stroke(
                pos2(row.left() + 24.0, row.center().y),
                circle_r,
                Stroke::new(1.3_f32, tp.accent_primary),
            );
            painter.text(
                pos2(row.left() + 24.0, row.center().y),
                Align2::CENTER_CENTER,
                *number,
                FontId::proportional(11.0),
                tp.accent_primary,
            );
            let title_dy = if row.height() < 56.0 { -7.0 } else { -9.0 };
            let sub_dy = if row.height() < 56.0 { 10.0 } else { 14.0 };
            painter.text(
                pos2(row.left() + 50.0, row.center().y + title_dy),
                Align2::LEFT_CENTER,
                *label,
                FontId::proportional(if row.height() < 56.0 { 15.0 } else { 17.0 }),
                tp.text_primary,
            );
            painter.text(
                pos2(row.left() + 50.0, row.center().y + sub_dy),
                Align2::LEFT_CENTER,
                *desc,
                FontId::proportional(11.5),
                tp.text_secondary,
            );
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() {
                send_prompt = Some(*prompt);
            }
        }
    } else {
        // ── 布局 B：其余 15 套主题（上 16:9 电影宽屏剧照画框不裁脸 + 中标题行 + 下横向 3 列快捷启程卡）──
        let banner_h = (bounds.height() * 0.46).clamp(150.0, 258.0);
        let gap_mid = (bounds.height() * 0.032).clamp(10.0, 16.0);
        let header_h = (bounds.height() * 0.115).clamp(38.0, 48.0);
        let gap_cards = (bounds.height() * 0.025).clamp(8.0, 12.0);

        let banner_rect = Rect::from_min_size(
            pos2(bounds.left() + 1.0, bounds.top() + 1.0),
            vec2((bounds.width() - 2.0).max(200.0), banner_h),
        );
        let banner_style = SdfSurfaceStyle::from_theme(
            &tp,
            None,
            Some(tp.surface_1),
            Some(tp.accent_primary),
            None,
            true,
            None,
        );
        soul_gfx::paint_sdf_surface(&painter, banner_rect, &banner_style);

        let banner_radius = match banner_style.shape {
            ClipShape::RoundedRect { radius } => radius,
            ClipShape::Chamfer45 { .. } | ClipShape::Hexagon { .. } => 0.0,
        };
        if let Some((texture, size, _)) =
            state
                .asset_cache
                .load_welcome_hero(ui.ctx(), &state.asset_locator, theme)
        {
            let uv = compute_cover_uv(banner_rect, size, 0.50, 0.34);
            paint_rounded_image(
                &painter,
                banner_rect,
                texture,
                uv,
                banner_radius,
                Color32::WHITE,
            );
        }

        // 若当前表面材质为 45° 战术斜切，对宽屏剧照四角叠加与外框精准吻合的 45° 斜角遮罩
        if let ClipShape::Chamfer45 { corners } = banner_style.shape {
            let max_c = (banner_rect.width() * 0.45).min(banner_rect.height() * 0.45);
            let [tl, tr, br, bl] = corners.map(|c| c.clamp(0.0, max_c));
            let mask_col = tp.surface_0;
            if tl > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.left_top(),
                        pos2(banner_rect.left() + tl, banner_rect.top()),
                        pos2(banner_rect.left(), banner_rect.top() + tl),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            if tr > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.right_top(),
                        pos2(banner_rect.right(), banner_rect.top() + tr),
                        pos2(banner_rect.right() - tr, banner_rect.top()),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            if br > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.right_bottom(),
                        pos2(banner_rect.right() - br, banner_rect.bottom()),
                        pos2(banner_rect.right(), banner_rect.bottom() - br),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            if bl > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.left_bottom(),
                        pos2(banner_rect.left(), banner_rect.bottom() - bl),
                        pos2(banner_rect.left() + bl, banner_rect.bottom()),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            let outline = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                banner_rect,
                banner_style.shape,
            );
            painter.add(Shape::closed_line(
                outline,
                Stroke::new(banner_style.border_width, banner_style.border_color),
            ));
        } else {
            let cr = CornerRadius::same(banner_radius.round().clamp(0.0, 24.0) as u8);
            painter.rect_stroke(
                banner_rect,
                cr,
                Stroke::new(banner_style.border_width, banner_style.border_color),
                StrokeKind::Inside,
            );
        }

        // 宽屏剧照底缘 34px 柔和渐变薄纱（仅衬托底部状态徽标，绝不遮挡人物面部）
        let scrim_h = 34.0_f32;
        let scrim_steps = 4usize;
        for step in 0..scrim_steps {
            let t0 = step as f32 / scrim_steps as f32;
            let t1 = (step + 1) as f32 / scrim_steps as f32;
            let y0 = banner_rect.bottom() - scrim_h + scrim_h * t0;
            let y1 = banner_rect.bottom() - scrim_h + scrim_h * t1;
            let a = (18.0 + t1 * t1 * if tp.is_light { 118.0 } else { 150.0 }) as u8;
            painter.rect_filled(
                Rect::from_min_max(pos2(banner_rect.left(), y0), pos2(banner_rect.right(), y1)),
                CornerRadius::ZERO,
                palette::with_alpha(tp.surface_0, a),
            );
        }
        painter.text(
            pos2(banner_rect.left() + 14.0, banner_rect.bottom() - 14.0),
            Align2::LEFT_CENTER,
            format!("{}  ·  {}", theme.code_num(), theme.display_name()),
            FontId::proportional(crate::theme::scaled_px(11.5)),
            tp.text_primary,
        );
        soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
            &painter,
            banner_rect,
            &tp,
            eff_surface,
            elapsed,
        );

        if theme == ThemeId::IonTide && banner_rect.width() > 390.0 {
            let rail = Rect::from_min_size(
                pos2(banner_rect.right() - 160., banner_rect.bottom() - 40.),
                vec2(144., 32.),
            );
            crate::ui_kit::paint_ion_signature(ui, rail, "ion_wide_welcome");
        }

        // 中间标题行：左侧「开始一段对话」，右侧眉标与 Core 状态
        let header_top = banner_rect.bottom() + gap_mid;
        let header_mid_y = header_top + header_h * 0.5;
        let heading_sz = if bounds.height() < 420.0 { 24.0 } else { 28.0 };
        let heading_fam = if tp.is_light {
            crate::theme::serif_family_for(ui.ctx())
        } else {
            crate::theme::bold_family_for(ui.ctx())
        };
        painter.text(
            pos2(bounds.left() + 4.0, header_mid_y),
            Align2::LEFT_CENTER,
            if theme == ThemeId::IonTide {
                "想从哪里接着聊？"
            } else {
                "开始一段对话"
            },
            FontId::new(heading_sz, heading_fam),
            tp.text_primary,
        );
        painter.text(
            pos2(bounds.right() - 4.0, header_mid_y - 8.0),
            Align2::RIGHT_CENTER,
            if theme == ThemeId::IonTide {
                "ION   /   AGENTSOUL"
            } else {
                "AGENT SOUL   /   OUTGOING"
            },
            FontId::proportional(crate::theme::scaled_px(11.5)),
            tp.accent_primary,
        );
        painter.text(
            pos2(bounds.right() - 4.0, header_mid_y + 9.0),
            Align2::RIGHT_CENTER,
            &subtitle,
            FontId::proportional(11.5),
            tp.text_secondary,
        );

        // 下方横向 3 列快捷启程卡（完整响应当前表面材质工艺）
        let cards_top = header_top + header_h + gap_cards;
        let card_rects = compute_widescreen_prompt_rects(bounds, cards_top);
        let hover_ptr = ui.ctx().input(|i| i.pointer.hover_pos());
        for (index, ((number, label, desc, prompt), card_r)) in
            quick_prompts.iter().zip(card_rects.iter()).enumerate()
        {
            let response = ui.interact(
                *card_r,
                ui.id().with(("tide_arc_chat_prompt", index)),
                Sense::click(),
            );
            let card_hover = hover_ptr.filter(|&m| card_r.expand(32.0).contains(m));
            let base_fill = if response.hovered() {
                palette::mix_color(
                    tp.bg_glass_strong,
                    tp.accent_primary,
                    if tp.is_light { 0.08 } else { 0.14 },
                    tp.bg_glass_strong.a(),
                )
            } else {
                tp.bg_glass_strong
            };
            let mut card_st = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(base_fill),
                Some(tp.accent_primary),
                None,
                response.hovered(),
                card_hover,
            );
            if response.hovered() {
                card_st.border_color = palette::with_alpha(tp.accent_primary, 224);
                card_st.border_width = card_st.border_width.max(1.3);
            }
            soul_gfx::paint_sdf_surface(&painter, *card_r, &card_st);
            soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
                &painter,
                *card_r,
                &tp,
                eff_surface,
                elapsed,
            );

            let pad_x = 14.0_f32;
            let badge_c = pos2(card_r.left() + pad_x + 12.0, card_r.top() + 22.0);
            painter.circle_stroke(
                badge_c,
                11.5,
                Stroke::new(1.25_f32, tp.accent_primary),
            );
            painter.text(
                badge_c,
                Align2::CENTER_CENTER,
                *number,
                FontId::new(crate::theme::scaled_px(11.5), crate::theme::bold_family_for(ui.ctx())),
                tp.accent_primary,
            );
            painter.text(
                pos2(card_r.left() + pad_x + 32.0, card_r.top() + 22.0),
                Align2::LEFT_CENTER,
                "快捷启程",
                FontId::proportional(11.0),
                tp.text_muted,
            );
            painter.text(
                pos2(card_r.left() + pad_x, card_r.center().y + 3.0),
                Align2::LEFT_CENTER,
                *label,
                FontId::new(15.5, crate::theme::bold_family_for(ui.ctx())),
                tp.text_primary,
            );
            painter.text(
                pos2(card_r.left() + pad_x, card_r.bottom() - 17.0),
                Align2::LEFT_CENTER,
                *desc,
                FontId::proportional(11.5),
                tp.text_secondary,
            );

            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() {
                send_prompt = Some(*prompt);
            }
        }
    }

    if let Some(prompt) = send_prompt {
        state.welcome_prompt(api, prompt.to_string());
    }
}

pub(super) fn paint_celadon_diamond_mark(ui: &mut Ui, size: f32, color: Color32) {
    let (dr, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let c = dr.center();
    let r_out = size * 0.44;
    let r_in = size * 0.16;
    let pts = [
        pos2(c.x, c.y - r_out),
        pos2(c.x + r_in, c.y - r_in),
        pos2(c.x + r_out, c.y),
        pos2(c.x + r_in, c.y + r_in),
        pos2(c.x, c.y + r_out),
        pos2(c.x - r_in, c.y + r_in),
        pos2(c.x - r_out, c.y),
        pos2(c.x - r_in, c.y - r_in),
    ];
    ui.painter().add(Shape::convex_polygon(
        vec![pts[0], pts[1], pts[4], pts[7]],
        color,
        Stroke::NONE,
    ));
    ui.painter().add(Shape::convex_polygon(
        vec![pts[2], pts[3], pts[6], pts[5]],
        color,
        Stroke::NONE,
    ));
}
