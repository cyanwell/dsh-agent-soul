#[allow(unused_imports)]
use crate::*;
impl crate::AgentSoulApp {
    /// 渲染激进方案 B 极简 3 域无框光刃灵动岛顶栏：
    /// - 最左侧：角色圆角微头像与名称（点击弹出角色快调轻弹层，直达换角色/称呼/回应偏好/桌宠/全屏灵境舞台与系统体征）；
    /// - 正中央：44px HORIZON 无框光刃灵动岛，收敛为 3 大直觉主域（`工作台 / 记忆 / 工具`）+ Core 状态呼吸点与 G-059 版本角标；
    /// - 最右侧：精简 4 锚（`ION 三态胶囊` / `主题胶囊` / `设置入口` / `··· 更多菜单`）；
    /// - 全程响应 ION 04 三态（Home 100% / Together 72% / Focus 纯色 0ms）。
    pub(crate) fn render_top_chrome(&mut self, ctx: &egui::Context, _dt: f32) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let effective_ion_mode = self.effective_ion_window_mode();
        let ion_focus_solid = ion::is_focus_solid_canvas(effective_ion_mode);
        let ion_backdrop_scale = self.current_ion_backdrop_scale(effective_ion_mode);
        let ion_surface_alpha = ion::panel_surface_alpha_for_mode(effective_ion_mode, !tp.is_light);
        let active_domain = self.active_primary_domain();
        let active_accent = active_domain
            .map(PrimaryNavDomain::accent)
            .unwrap_or_else(|| self.tab.accent());

        let mut switch_theme_to: Option<ThemeId> = None;
        let mut open_theme_center = false;
        let mut open_settings = false;
        let mut toggle_floating = false;
        let mut toggle_lite_mode: Option<bool> = None;
        let mut toggle_theater_centered = false;
        let mut unlock_passthrough = false;
        let mut open_kernel_diag = false;
        let mut toggle_role_popover = false;
        let mut set_ion_mode: Option<ion::IonWindowMode> = None;
        let mut pick_domain: Option<PrimaryNavDomain> = None;
        let mut toggle_core_mismatch = false;

        let lite_mode_on = self.low_power_lite_mode;
        let theater_centered_on = self.theater_centered;
        let floating_open = self.floating_companion_open;
        let floating_passthrough = self.is_floating_passthrough();
        let role_name = self.current_role_display_name();
        let mismatch_rel = if self.core_mismatch_dismissed {
            None
        } else {
            self.core_version_relation()
        };
        let has_core_mismatch = mismatch_rel.is_some();

        let is_horizon = matches!(cur_theme, ThemeId::HorizonVoid | ThemeId::HorizonPorcelain);
        let is_p3r = cur_theme == ThemeId::P3rReload;
        let is_astral_island = !lite_mode_on
            && (cur_theme == ThemeId::SpatialAstralStudy
                || tp.floating_island_chrome
                || is_p3r
                || is_horizon);
        let is_obsidian = cur_theme == ThemeId::ObsidianPrism;
        let is_paper_editorial = matches!(
            cur_theme,
            ThemeId::NeoCeladonEditorial
                | ThemeId::SunlitConservatory
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        );
        let is_astrolabe = cur_theme == ThemeId::AstrolabeLattice;

        let fscale = theme::font_scale();
        let base_top_h = if is_astral_island { 44.0 } else { 40.0 };
        let top_h = if fscale > 1.15 {
            (base_top_h + (fscale - 1.0) * 14.0).ceil()
        } else {
            base_top_h
        };
        let top_fill = if ion_focus_solid {
            ion::focus_solid_canvas_color(!tp.is_light)
        } else if is_astral_island {
            Color32::TRANSPARENT
        } else if is_obsidian || is_paper_editorial {
            tp.surface_0
        } else {
            tp.bg_chrome
        };

        let core_link_state = self.recovery.link_state();
        let core_badge_full = match core_link_state {
            CoreLinkState::Online => match self.last_latency_ms {
                Some(ms) => format!("在线 · {ms}ms"),
                None => "Core 在线".to_string(),
            },
            CoreLinkState::BusyHighLatency => "Core 繁忙 · 高延迟".to_string(),
            CoreLinkState::Offline => "Core 离线".to_string(),
        };
        let core_dot_col = match core_link_state {
            CoreLinkState::Online => tp.semantic_ok,
            CoreLinkState::BusyHighLatency => tp.semantic_warn,
            CoreLinkState::Offline => tp.semantic_err,
        };

        let (top_backdrop_opacity_raw, top_backdrop_mode) =
            theme::with_active_theme_overrides(|ov| {
                (ov.effective_backdrop_opacity(false), ov.backdrop_mode)
            });
        let top_bg_opacity = (top_backdrop_opacity_raw * ion_backdrop_scale).clamp(0.0, 1.0);
        let is_ion = crate::ion::is_ion_preset_active();
        let (astral_bg_src, top_p3r_visual) = if is_astral_island
            && !ion_focus_solid
            && !is_horizon
            && !is_ion
            && top_backdrop_mode == BackdropMode::Image
            && top_bg_opacity > 0.01
        {
            if is_p3r {
                let (slug_opt, cast_opt) = theme::with_active_theme_overrides(|ov| {
                    (ov.p3r_wallpaper_slug.clone(), ov.p3r_cast_id.clone())
                });
                let p3r_entry = slug_opt
                    .as_deref()
                    .and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                    .or_else(|| {
                        cast_opt
                            .as_deref()
                            .and_then(|cid| self.find_p3r_wallpaper_for_cast(cid))
                    })
                    .or_else(|| self.p3r_wallpapers.default_allout_or_first())
                    .cloned();
                let vis = p3r_entry
                    .as_ref()
                    .and_then(|e| self.v22_tex_cache.load_p3r_wallpaper_full_with_meta(ctx, e));
                let src = vis
                    .map(|v| (v.tex_id, v.size))
                    .or_else(|| {
                        self.v22_tex_cache.load_theme_backdrop_for_cast(
                            ctx,
                            &self.v22_assets,
                            cur_theme,
                            cast_opt.as_deref(),
                        )
                    })
                    .or_else(|| {
                        self.live2d_bank
                            .backdrop_for_theme(cur_theme)
                            .map(|h| (h.id(), h.size()))
                    });
                (src, vis)
            } else {
                let src = self
                    .live2d_bank
                    .backdrop_for_theme(cur_theme)
                    .map(|h| (h.id(), h.size()))
                    .or_else(|| {
                        self.v22_tex_cache
                            .load_theme_backdrop(ctx, &self.v22_assets, cur_theme)
                    });
                (src, None)
            }
        } else {
            (None, None)
        };

        egui::TopBottomPanel::top("top_nav")
            .exact_height(top_h)
            .frame(
                Frame::NONE
                    .fill(top_fill)
                    .inner_margin(Margin::symmetric(12, if is_astral_island { 6 } else { 4 })),
            )
            .show(ctx, |ui| {
                let bar_rect = ui
                    .max_rect()
                    .expand2(vec2(12.0, if is_astral_island { 6.0 } else { 4.0 }));
                let screen_rect = ctx.screen_rect();

                // 背景铺底：ION Focus 100% 纯色实底；非 Focus 遵循主题与 ION 背景通透度
                if ion_focus_solid {
                    let p = ui.painter().with_clip_rect(bar_rect);
                    p.rect_filled(
                        bar_rect,
                        CornerRadius::ZERO,
                        ion::focus_solid_canvas_color(!tp.is_light),
                    );
                    let y_bot = bar_rect.bottom() - 0.5;
                    p.line_segment(
                        [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                        Stroke::new(0.75_f32, palette::with_alpha(tp.hairline, 110)),
                    );
                } else if is_astral_island {
                    let p = ui.painter().with_clip_rect(bar_rect);
                    if is_horizon {
                        soul_gfx::aesthetics::paint_horizon_radial_backdrop_gradient(
                            &p,
                            screen_rect,
                            tp.is_light,
                        );
                    } else if is_ion {
                        p.rect_filled(
                            bar_rect,
                            CornerRadius::ZERO,
                            palette::with_alpha(tp.bg_void, 206),
                        );
                        // 连续星潮冰青↔星蓝柔和分界光丝 + 左右极细 10px 工业黄光学对准刻度（严守 60/30/10）
                        let y_bot = bar_rect.bottom() - 0.5;
                        let mid_x = bar_rect.left() + bar_rect.width() * 0.52;
                        let end_x = bar_rect.right();
                        let tick_col = palette::with_alpha(Color32::from_rgb(0xFF, 0xE1, 0x00), 140);
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(mid_x, y_bot)],
                            Stroke::new(0.85_f32, palette::with_alpha(tp.accent_primary, 96)),
                        );
                        p.line_segment(
                            [pos2(mid_x, y_bot), pos2(end_x, y_bot)],
                            Stroke::new(0.85_f32, palette::with_alpha(tp.accent_secondary, 72)),
                        );
                        p.line_segment(
                            [pos2(bar_rect.left() + 10.0, y_bot), pos2(bar_rect.left() + 20.0, y_bot)],
                            Stroke::new(1.1_f32, tick_col),
                        );
                        p.line_segment(
                            [pos2(end_x - 20.0, y_bot), pos2(end_x - 10.0, y_bot)],
                            Stroke::new(1.1_f32, tick_col),
                        );
                    } else {
                        p.rect_filled(bar_rect, CornerRadius::ZERO, tp.bg_void);
                        if let Some((bg_id, bg_sz)) = astral_bg_src {
                            let is_portrait =
                                top_p3r_visual.is_some_and(|v| v.is_portrait) || bg_sz[1] > bg_sz[0];
                            if is_p3r && is_portrait {
                                let edge_col = top_p3r_visual
                                    .and_then(|v| v.edge_bg_color)
                                    .unwrap_or(tp.bg_void);
                                ui_assets::paint_negative_space_wallpaper(
                                    &p,
                                    screen_rect,
                                    bg_id,
                                    bg_sz,
                                    edge_col,
                                    ui_assets::NegativeSpaceScene::Workspace,
                                    top_bg_opacity,
                                );
                            } else {
                                let uv = if is_p3r {
                                    ui_assets::compute_cover_uv(screen_rect, bg_sz, 0.74, 0.14)
                                } else {
                                    ui_assets::compute_backdrop_cover_uv(screen_rect, bg_sz, false)
                                };
                                let img_a =
                                    (255.0 * top_bg_opacity).round().clamp(0.0, 255.0) as u8;
                                p.image(
                                    bg_id,
                                    screen_rect,
                                    uv,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, img_a),
                                );
                            }
                            let veil_a = if self.tab == WorkspaceTab::Stage {
                                20
                            } else if is_p3r {
                                if tp.is_light {
                                    if effective_ion_mode == ion::IonWindowMode::Together { 12 } else { 8 }
                                } else if is_portrait {
                                    58
                                } else if effective_ion_mode == ion::IonWindowMode::Together {
                                    78
                                } else {
                                    64
                                }
                            } else {
                                128
                            };
                            p.rect_filled(
                                bar_rect,
                                CornerRadius::ZERO,
                                palette::with_alpha(tp.bg_void, veil_a),
                            );
                        }
                    }
                } else {
                    let p = ui.painter();
                    let y_bot = bar_rect.bottom() - 0.5;
                    if is_paper_editorial {
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                            Stroke::new(0.65_f32, tp.hairline),
                        );
                    } else if is_astrolabe {
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                            Stroke::new(0.75_f32, palette::with_alpha(tp.accent_primary, 138)),
                        );
                    } else {
                        p.line_segment(
                            [pos2(bar_rect.left(), y_bot), pos2(bar_rect.right(), y_bot)],
                            Stroke::new(
                                tp.border_width.max(0.5),
                                palette::with_alpha(tp.border_glass, 135),
                            ),
                        );
                    }
                }

                let full_content_rect = ui.max_rect();
                let dashboard_open = self.powertools.dashboard_open();

                // 无框窗口顶部空白区拖拽与双击最大化/还原
                let bar_drag_resp = ui.interact(
                    bar_rect,
                    ui.id().with("classic_top_nav_window_drag"),
                    Sense::click_and_drag(),
                );
                if bar_drag_resp.double_clicked_by(egui::PointerButton::Primary) {
                    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                } else if bar_drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }

                // 右侧预留独立无框窗口控制槽（- □ ×，遵循 G-056 零键盘焦点）
                const WIN_CTRL_W: f32 = 90.0;
                const WIN_CTRL_GAP: f32 = 6.0;
                let content_rect = Rect::from_min_max(
                    full_content_rect.min,
                    pos2(
                        (full_content_rect.max.x - WIN_CTRL_W - WIN_CTRL_GAP)
                            .max(full_content_rect.min.x + 120.0),
                        full_content_rect.max.y,
                    ),
                );
                let win_ctrl_rect = Rect::from_min_max(
                    pos2(
                        (full_content_rect.max.x - WIN_CTRL_W).max(content_rect.max.x),
                        full_content_rect.min.y,
                    ),
                    full_content_rect.max,
                );

                // 统一按方案 B 测量左（头像角色）/ 中（3 域灵动岛 + Core）/ 右（4 锚）几何槽位
                let choice = select_topbar_density(content_rect, TOPBAR_MIN_GAP, |density| {
                    measure_astral_topbar_zones(
                        ui,
                        density,
                        cur_theme,
                        &role_name,
                        active_domain,
                        self.online,
                        self.cfg.port,
                        self.last_latency_ms,
                        has_core_mismatch,
                        effective_ion_mode,
                        self.tab == WorkspaceTab::Settings,
                    )
                });
                let density = choice.density;
                let slots = choice.slots;
                let nav_compact = density.nav_compact();
                let ultra_compact = density.is_ultra_compact();
                let astral_labels = build_astral_topbar_labels(
                    density,
                    self.online,
                    self.cfg.port,
                    self.last_latency_ms,
                    effective_ion_mode,
                );

                // ── 1. 左侧槽位：角色头像快调入口（直达角色快调轻弹层 / 全屏灵境舞台 / 系统体征） ──
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(slots.left)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let left_clip = Rect::from_min_max(
                            pos2(slots.left.left(), bar_rect.top()),
                            pos2(slots.left.right(), bar_rect.bottom()),
                        )
                        .intersect(bar_rect);
                        ui.set_clip_rect(left_clip);
                        let avatar_active =
                            self.role_quick_popover_open || self.tab == WorkspaceTab::Stage;
                        let show_name = !ultra_compact;
                        let name_galley = if show_name {
                            Some(ui.painter().layout_no_wrap(
                                role_name.clone(),
                                FontId::new(
                                    theme::scaled_px(12.5),
                                    if avatar_active {
                                        theme::bold_family_for(ctx)
                                    } else {
                                        egui::FontFamily::Proportional
                                    },
                                ),
                                if avatar_active {
                                    tp.text_primary
                                } else {
                                    tp.text_secondary
                                },
                            ))
                        } else {
                            None
                        };
                        let btn_w = measure_role_avatar_entry_width(ui, &role_name, ultra_compact);
                        let (av_btn_r, av_resp) =
                            ui.allocate_exact_size(vec2(btn_w, 30.0), Sense::click());
                        if av_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ui.is_rect_visible(av_btn_r) {
                            let bg_a = if avatar_active {
                                if tp.is_light { 34 } else { 44 }
                            } else if av_resp.hovered() {
                                if tp.is_light { 22 } else { 28 }
                            } else {
                                0
                            };
                            if bg_a > 0 {
                                ui.painter().rect_filled(
                                    av_btn_r,
                                    CornerRadius::same(15),
                                    palette::with_alpha(tp.accent_primary, bg_a),
                                );
                            }
                            if avatar_active || av_resp.hovered() {
                                ui.painter().rect_stroke(
                                    av_btn_r,
                                    CornerRadius::same(15),
                                    Stroke::new(
                                        0.85_f32,
                                        palette::with_alpha(
                                            tp.accent_primary,
                                            if avatar_active { 145 } else { 78 },
                                        ),
                                    ),
                                    StrokeKind::Inside,
                                );
                            }
                            let icon_r = Rect::from_min_size(
                                pos2(av_btn_r.left() + 3.0, av_btn_r.center().y - 12.0),
                                vec2(24.0, 24.0),
                            );
                            if let Some(tex) = self
                                .live2d_bank
                                .texture_for_action(Live2DAction::Idle)
                                .map(|h| h.id())
                                .or_else(|| self.v22_tex_cache.load_brand_icon_64(ctx, &self.v22_assets))
                            {
                                ui_assets::paint_rounded_image(
                                    ui.painter(),
                                    icon_r,
                                    tex,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    8.0,
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter().circle_filled(
                                    icon_r.center(),
                                    11.0,
                                    palette::with_alpha(tp.accent_primary, 48),
                                );
                                paint_icon(
                                    ui.painter(),
                                    icon_r.center(),
                                    13.0,
                                    IconKind::Galaxy,
                                    tp.accent_primary,
                                    self.elapsed,
                                );
                            }
                            let avatar_motion = theme::active_motion_mode();
                            let avatar_breathing = !ion_focus_solid
                                && !self.low_power_lite_mode
                                && avatar_motion != theme::MotionMode::Off
                                && (av_resp.hovered() || self.chat.streaming);
                            if avatar_breathing {
                                let breath = if avatar_motion == theme::MotionMode::Full {
                                    ctx.request_repaint();
                                    0.5 + 0.5 * (self.elapsed * 3.6).sin()
                                } else {
                                    0.65
                                };
                                let halo_a = ((28.0 + 38.0 * breath) as u8).clamp(20, 74);
                                ui.painter().rect_stroke(
                                    icon_r.expand(2.2),
                                    CornerRadius::same(10),
                                    Stroke::new(1.5_f32, palette::with_alpha(tp.accent_primary, halo_a)),
                                    StrokeKind::Outside,
                                );
                            }
                            ui.painter().rect_stroke(
                                icon_r,
                                CornerRadius::same(8),
                                Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(
                                        tp.accent_primary,
                                        if avatar_active || avatar_breathing { 220 } else { 115 },
                                    ),
                                ),
                                StrokeKind::Inside,
                            );
                            if let Some(g) = name_galley {
                                let text_x = icon_r.right() + 6.0;
                                ui.painter().galley(
                                    pos2(text_x, av_btn_r.center().y - g.size().y * 0.5),
                                    g,
                                    if avatar_active || av_resp.hovered() {
                                        tp.text_primary
                                    } else {
                                        tp.text_secondary
                                    },
                                );
                            }
                        }
                        self.last_avatar_anchor_rect = Some(av_btn_r);
                        self.spotlight_tour.anchors.avatar_btn = Some(av_btn_r);
                        self.spotlight_tour.anchors.tab_stage = Some(av_btn_r);
                        if av_resp
                            .on_hover_text("角色快调：换人设、称呼、回应偏好、桌宠与全屏灵境舞台")
                            .clicked()
                        {
                            toggle_role_popover = true;
                        }
                    },
                );

                // ── 2. 中央槽位：方案 B 极简 3 域无框光刃灵动岛（工作台 / 记忆 / 工具 + Core 状态点与版本微角标） ──
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(slots.center)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let island_bg_clip = Rect::from_min_max(
                            pos2(
                                (slots.left.right() + 2.0).min(slots.center.left()),
                                bar_rect.top(),
                            ),
                            pos2(
                                (slots.right.left() - 2.0).max(slots.center.right()),
                                bar_rect.bottom(),
                            ),
                        )
                        .intersect(bar_rect);
                        let bg_painter = ui.painter().with_clip_rect(island_bg_clip);
                        let island_slot = bg_painter.add(Shape::Noop);
                        ui.set_clip_rect(slots.center);
                        let capsule_slot = ui.painter().add(Shape::Noop);
                        let mut active_tab_rect: Option<Rect> = None;

                        let island_inner = Frame::NONE
                            .inner_margin(Margin::symmetric(if nav_compact { 8 } else { 12 }, 2))
                            .show(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    ui.spacing_mut().item_spacing.x =
                                        if nav_compact { 4.0 } else { 6.0 };

                                    // 3 大直觉主域：工作台 / 记忆 / 工具
                                    for domain in PrimaryNavDomain::ALL {
                                        let active = active_domain == Some(domain);
                                        let shortcut_hint = match domain {
                                            PrimaryNavDomain::Workspace => "工作台 (Ctrl+1)",
                                            PrimaryNavDomain::Memory => "记忆中枢 (Ctrl+3)",
                                            PrimaryNavDomain::Tools => {
                                                "工具聚合：自动化 / 协作 / 扩展 / 治理"
                                            }
                                        };
                                        let resp = nav_pill_button_in_tray(
                                            ui,
                                            domain.icon(),
                                            domain.label_zh(),
                                            active,
                                            domain.accent(),
                                            nav_compact,
                                            self.elapsed,
                                        )
                                        .on_hover_text(shortcut_hint);
                                        if active {
                                            active_tab_rect = Some(resp.rect);
                                        }
                                        spotlight_tour::TourAnchors::merge_rect(
                                            &mut self.spotlight_tour.anchors.top_nav,
                                            resp.rect,
                                        );
                                        match domain {
                                            PrimaryNavDomain::Workspace => {
                                                self.spotlight_tour.anchors.tab_chat =
                                                    Some(resp.rect);
                                            }
                                            PrimaryNavDomain::Memory => {
                                                self.spotlight_tour.anchors.tab_echo =
                                                    Some(resp.rect);
                                            }
                                            PrimaryNavDomain::Tools => {
                                                self.spotlight_tour.anchors.tab_tools =
                                                    Some(resp.rect);
                                            }
                                        }
                                        if resp.clicked() {
                                            pick_domain = Some(domain);
                                        }
                                    }

                                    paint_thin_vertical_sep(
                                        ui,
                                        16.0,
                                        palette::with_alpha(tp.border_glass, 115),
                                    );

                                    // Core 延迟呼吸点（点击开启 L2 双光轨内核诊断窗）
                                    let c_galley = ui.painter().layout_no_wrap(
                                        astral_labels.core_text.clone(),
                                        FontId::new(
                                            crate::theme::scaled_px(11.5),
                                            crate::theme::bold_family_for(ctx),
                                        ),
                                        tp.text_primary,
                                    );
                                    let cw = island_core_width(
                                        ui,
                                        cur_theme,
                                        nav_compact,
                                        c_galley.size().x,
                                    );
                                    let (cr, cresp) =
                                        ui.allocate_exact_size(vec2(cw, 24.0), Sense::click());
                                    if cresp.hovered() {
                                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                                        ui.painter().rect_filled(
                                            cr,
                                            CornerRadius::same(12),
                                            palette::with_alpha(core_dot_col, 32),
                                        );
                                    }
                                    let dc = pos2(cr.left() + 8.0, cr.center().y);
                                    let pulse = if is_ion || ion_focus_solid {
                                        0.32
                                    } else {
                                        0.5 + 0.5 * (self.elapsed * 2.8).sin()
                                    };
                                    if !ion_focus_solid {
                                        paint_radial_glow(
                                            ui.painter(),
                                            dc,
                                            6.5 + pulse * 2.0,
                                            core_dot_col,
                                            84,
                                        );
                                    }
                                    ui.painter().circle_filled(dc, 3.0, core_dot_col);
                                    ui.painter().galley(
                                        pos2(
                                            cr.left() + 16.0,
                                            cr.center().y - c_galley.size().y * 0.5,
                                        ),
                                        c_galley,
                                        if cresp.hovered() {
                                            tp.text_primary
                                        } else {
                                            tp.text_secondary
                                        },
                                    );
                                    if cresp
                                        .on_hover_text(format!(
                                            "{core_badge_full}\n点击开启 L2 内核诊断总览"
                                        ))
                                        .clicked()
                                    {
                                        open_kernel_diag = true;
                                    }

                                    // G-059：Core 版本不一致微角标（收敛在 Core 点旁，点击展开浮层，绝不压下整屏）
                                    if let Some(ref rel) = mismatch_rel {
                                        let (badge_txt, badge_col) = match rel {
                                            CoreVersionRelation::CoreOlder(_) => {
                                                ("v升级", tp.semantic_warn)
                                            }
                                            CoreVersionRelation::CoreNewer(_) => {
                                                ("新版本", tp.semantic_info)
                                            }
                                        };
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            badge_txt,
                                            self.core_mismatch_open,
                                            badge_col,
                                        )
                                        .on_hover_text("后台 Core 与桌面端版本不一致，点击查看详情")
                                        .clicked()
                                        {
                                            toggle_core_mismatch = true;
                                        }
                                    }
                                });
                            });

                        let island_rect = island_inner.response.rect;
                        if is_astral_island || ion_focus_solid {
                            let island_hover = if ion_focus_solid {
                                None
                            } else {
                                ctx.input(|i| i.pointer.hover_pos())
                                    .filter(|&m| island_rect.expand(44.0).contains(m))
                            };
                            let fill_alpha = if ion_focus_solid {
                                255
                            } else if is_p3r {
                                ion_surface_alpha.saturating_sub(54).max(142)
                            } else {
                                ion_surface_alpha.saturating_sub(48).max(148)
                            };
                            let fill_base = if ion_focus_solid {
                                tp.surface_1
                            } else {
                                tp.bg_glass_strong
                            };
                            let radius = (island_rect.height() * 0.5).clamp(14.0, 18.0);
                            let island_accent = Some(if is_p3r {
                                tp.accent_primary
                            } else {
                                active_accent
                            });
                            let island_style = if ion_focus_solid {
                                let mut st = soul_gfx::SdfSurfaceStyle::for_surface(
                                    &tp,
                                    soul_gfx::SurfaceRole::Solid,
                                    Some(radius),
                                    Some(palette::with_alpha(fill_base, fill_alpha)),
                                    island_accent,
                                    None,
                                );
                                st.shape = soul_gfx::ClipShape::RoundedRect { radius };
                                st.blur_layer = soul_gfx::BlurSourceLayer::None;
                                st.blur_mix = 0.0;
                                st.refraction_strength = 0.0;
                                st.glass_gloss = 0.0;
                                st.top_border_boost = 0.0;
                                st.shadow_blur = 0.0;
                                st.border_width = 0.85;
                                st.border_color = palette::with_alpha(tp.hairline, 110);
                                st
                            } else {
                                let mut st = soul_gfx::SdfSurfaceStyle::for_surface(
                                    &tp,
                                    soul_gfx::SurfaceRole::FloatingChrome,
                                    Some(radius),
                                    Some(palette::with_alpha(fill_base, fill_alpha)),
                                    island_accent,
                                    island_hover,
                                );
                                st.shape = soul_gfx::ClipShape::RoundedRect { radius };
                                st.blur_layer = soul_gfx::BlurSourceLayer::L1StageBackdrop;
                                st.blur_mix = if is_ion { 0.44 } else { 0.42 };
                                // ST-LG-1：折射严格限制在边缘透镜 <= 0.06，避免文字区水波畸变
                                st.refraction_strength = tp.glass_refraction.clamp(0.0, 0.06);
                                st.glass_gloss = 0.88;
                                st.top_border_boost = 1.0;
                                st.shimmer_strength = st.shimmer_strength.max(0.38);
                                // 柔和贴顶悬空影：在 6px 顶栏垂直留白内自然归零，杜绝矩形黑框裁剪
                                st.shadow_blur = 3.2;
                                st.shadow_offset = vec2(0.0, 1.0);
                                st.shadow_color = palette::with_alpha(
                                    tp.bg_deep,
                                    if tp.is_light { 22 } else { 40 },
                                );
                                st.border_width = 0.85;
                                st.border_color = palette::with_alpha(
                                    tp.specular_rim,
                                    if tp.is_light { 76 } else { 52 },
                                );
                                st
                            };
                            soul_gfx::paint_sdf_surface_into_slot(
                                &bg_painter,
                                island_slot,
                                island_rect,
                                &island_style,
                            );
                        } else if !is_obsidian && !is_paper_editorial && !is_astrolabe {
                            paint_pill_tray_into_slot(
                                &bg_painter,
                                island_slot,
                                island_rect,
                                (island_rect.height() * 0.5).clamp(12.0, 16.0),
                                active_accent,
                            );
                        }

                        if let Some(target) = active_tab_rect {
                            let (nav_x, nav_w) = if ion_focus_solid {
                                (target.left(), target.width().max(28.0))
                            } else {
                                (
                                    self.spring_pool.animate(
                                        "top_nav_island_capsule_x",
                                        target.left(),
                                        target.left(),
                                        ui_motion::SpringConfig::SNAPPY,
                                    ),
                                    self.spring_pool
                                        .animate(
                                            "top_nav_island_capsule_w",
                                            target.width(),
                                            target.width(),
                                            ui_motion::SpringConfig::SNAPPY,
                                        )
                                        .max(28.0),
                                )
                            };
                            let cap_rect = Rect::from_min_size(
                                pos2(nav_x, target.top()),
                                vec2(nav_w, target.height()),
                            );
                            paint_spring_nav_capsule_into_slot(
                                ui.painter(),
                                capsule_slot,
                                cap_rect,
                                active_accent,
                            );
                        }
                    },
                );

                // ── 3. 右侧槽位：精简 4 锚（ION 三态胶囊 / 主题胶囊 / 设置入口 / ··· 更多菜单） ──
                self.spotlight_tour.anchors.top_right_tools = Some(slots.right);
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(slots.right)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        let right_clip = Rect::from_min_max(
                            pos2(slots.right.left(), bar_rect.top()),
                            pos2(slots.right.right(), bar_rect.bottom()),
                        )
                        .intersect(bar_rect);
                        ui.set_clip_rect(right_clip);
                        ui.spacing_mut().item_spacing.x = density.astral_right_spacing();

                        // 锚 4：「···」更多菜单（居中↔全宽 1180px、悬浮桌宠、纯白极简低功耗、Powertools、F5 刷新、关窗偏好）
                        {
                            let cur_b = self.close_behavior;
                            let mut new_b: Option<CloseWindowBehavior> = None;
                            let mut refresh_clicked = false;
                            let mut toggle_dashboard_clicked = false;
                            let mut more_wizard_clicked = false;
                            let mut more_tour_clicked = false;
                            let mut more_feedback_clicked = false;

                            let more_btn = action_pill_button(
                                ui,
                                None,
                                "···",
                                if floating_passthrough || lite_mode_on {
                                    tp.semantic_warn
                                } else {
                                    tp.accent_secondary
                                },
                                floating_passthrough || dashboard_open,
                                self.elapsed,
                            )
                            .on_hover_text(
                                "更多菜单：居中/全宽 (1180px) · 悬浮桌宠 · 纯白极简低功耗 · Powertools · F5 刷新",
                            );

                            let popup_id = ui.make_persistent_id("top_more_menu_popup");
                            if more_btn.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(popup_id));
                                ctx.request_repaint();
                            }

                            egui::popup::popup_below_widget(
                                ui,
                                popup_id,
                                &more_btn,
                                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(232.0);
                                    ui.spacing_mut().item_spacing.y = 6.0;

                                    if !lite_mode_on {
                                        let theater_txt = if theater_centered_on {
                                            "居中平衡 (1180px) -> 切全宽"
                                        } else {
                                            "铺满全宽 -> 切居中平衡 (1180px)"
                                        };
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            theater_txt,
                                            tp.accent_primary,
                                            theater_centered_on,
                                            self.elapsed,
                                        )
                                        .clicked()
                                        {
                                            toggle_theater_centered = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::FloatingPet),
                                        if floating_open {
                                            "收起悬浮桌宠 (Ctrl+Shift+C)"
                                        } else {
                                            "唤出悬浮桌宠 (Ctrl+Shift+C)"
                                        },
                                        tp.accent_highlight,
                                        floating_open,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_floating = true;
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    if floating_passthrough {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Lock),
                                            "解除悬浮桌宠点击穿透",
                                            tp.semantic_warn,
                                            true,
                                            self.elapsed,
                                        )
                                        .clicked()
                                        {
                                            unlock_passthrough = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::CeladonLeaf),
                                        if lite_mode_on {
                                            "退出纯白极简低功耗模式"
                                        } else {
                                            "开启纯白极简低功耗模式"
                                        },
                                        if lite_mode_on {
                                            tp.semantic_ok
                                        } else {
                                            tp.accent_secondary
                                        },
                                        lite_mode_on,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_lite_mode = Some(!lite_mode_on);
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::VitalPulse),
                                        if dashboard_open {
                                            "关闭 Powertools 仪表盘"
                                        } else {
                                            "打开 Powertools 仪表盘"
                                        },
                                        tp.accent_secondary,
                                        dashboard_open,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        toggle_dashboard_clicked = true;
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::RefreshSync),
                                        "刷新当前页面 (F5)",
                                        tp.accent_secondary,
                                        false,
                                        self.elapsed,
                                    )
                                    .clicked()
                                    {
                                        refresh_clicked = true;
                                        ui.memory_mut(|m| m.close_popup());
                                    }

                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            "新手向导",
                                            false,
                                            tp.accent_highlight,
                                        )
                                        .clicked()
                                        {
                                            more_wizard_clicked = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            "界面指引",
                                            false,
                                            tp.accent_primary,
                                        )
                                        .clicked()
                                        {
                                            more_tour_clicked = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            "反馈 / 提 Issue",
                                            false,
                                            tp.accent_secondary,
                                        )
                                        .clicked()
                                        {
                                            more_feedback_clicked = true;
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    });

                                    ui.add_space(4.0);
                                    ui.separator();
                                    ui.label(
                                        RichText::new("点关闭按钮（X）时")
                                            .size(11.5)
                                            .color(tp.text_muted),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                        for (beh, lbl) in [
                                            (CloseWindowBehavior::HideToTray, "隐藏托盘"),
                                            (CloseWindowBehavior::Exit, "直接退出"),
                                            (CloseWindowBehavior::Ask, "每次询问"),
                                        ] {
                                            if ui_kit::interactive_chip(
                                                ui,
                                                &tp,
                                                lbl,
                                                cur_b == beh,
                                                tp.accent_primary,
                                            )
                                            .clicked()
                                            {
                                                new_b = Some(beh);
                                                ui.memory_mut(|m| m.close_popup());
                                            }
                                        }
                                    });
                                },
                            );

                            if toggle_dashboard_clicked {
                                self.powertools.toggle_dashboard();
                            }
                            if refresh_clicked {
                                self.refresh_active_page(true);
                                self.show_toast("已刷新当前页面", true);
                            }
                            if more_wizard_clicked {
                                self.open_setup_wizard();
                            }
                            if more_tour_clicked {
                                self.switch_to_tab(WorkspaceTab::Chat);
                                self.chat.left_rail_open = true;
                                self.chat.show_archived = false;
                                self.spotlight_tour.start_now();
                            }
                            if more_feedback_clicked {
                                if !self.github_feedback.open {
                                    soul_gfx::bump_modal_rack_focus_epoch();
                                }
                                self.github_feedback.open_modal();
                                self.github_feedback.busy = true;
                                self.api.fetch_github_status(false);
                            }
                            if let Some(b) = new_b {
                                self.close_behavior = b;
                                let _ = save_close_window_behavior(&self.prefs_dir, b);
                                let label = match b {
                                    CloseWindowBehavior::HideToTray => "已记住：隐藏到托盘",
                                    CloseWindowBehavior::Exit => "已记住：直接关闭",
                                    CloseWindowBehavior::Ask => "已改为：每次都询问",
                                };
                                self.show_toast(label, true);
                            }
                        }

                        // 锚 3：设置入口（直达 WorkspaceTab::Settings）
                        let settings_active =
                            self.tab == WorkspaceTab::Settings && !self.tools_governance_active;
                        let settings_resp = render_astral_micro_icon_btn(
                            ui,
                            IconKind::ArkShield,
                            astral_labels.settings_label,
                            if settings_active {
                                tp.accent_primary
                            } else {
                                tp.accent_secondary
                            },
                            settings_active,
                            self.elapsed,
                        )
                        .on_hover_text("系统设置（模型与核心 / 主题中心 / 灵魂方舟 · Ctrl+7）");
                        self.spotlight_tour.anchors.tab_settings = Some(settings_resp.rect);
                        if settings_resp.clicked() {
                            open_settings = true;
                        }

                        // 锚 2：主题胶囊（左键开设置→主题中心 / 右键快切肤）
                        let theme_center_active = self.tab == WorkspaceTab::Settings
                            && self.settings.sub_tab == SettingsSubTab::ThemeCenter;
                        let theme_resp = render_theme_capsule_btn(
                            ui,
                            cur_theme,
                            theme_center_active,
                            ultra_compact,
                            is_astral_island,
                        )
                        .on_hover_text(format!(
                            "当前主题：{}\n左键打开主题中心 · 右键快切主题 (Ctrl+Shift+T)",
                            cur_theme.display_name(),
                        ));
                        if theme_resp.secondary_clicked() {
                            switch_theme_to = Some(cur_theme.next());
                        } else if theme_resp.clicked() {
                            open_theme_center = true;
                        }

                        // ION v3.0 顶栏实时「ION 光学」控制台开关（Classic 与 TideArc 双壳同步）
                        if crate::ion::active(&tp) {
                            let opt_id = egui::Id::new("ion_v3_classic_optics_open");
                            let mut opt_open = ctx.data(|d| d.get_temp::<bool>(opt_id).unwrap_or(false));
                            let (opt_r, opt_resp) =
                                ui.allocate_exact_size(vec2(76.0, 26.0), Sense::click());
                            if opt_resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let opt_fg = crate::ui_kit::paint_ion_liquid_pill(
                                ui.painter(),
                                opt_r,
                                &tp,
                                tp.accent_primary,
                                opt_open,
                                opt_resp.hovered(),
                                opt_resp.is_pointer_button_down_on(),
                                None,
                            );
                            ui.painter().text(
                                opt_r.center(),
                                Align2::CENTER_CENTER,
                                "ION 光学",
                                FontId::new(11.6, crate::theme::font_family_bold()),
                                opt_fg,
                            );
                            if opt_resp.clicked() {
                                opt_open = !opt_open;
                                ctx.data_mut(|d| d.insert_temp(opt_id, opt_open));
                                let screen = ctx.screen_rect();
                                crate::ion::emit_ion_ui_fission_burst([
                                    ((opt_r.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                                    ((opt_r.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
                                ], 1.05);
                            }
                            if opt_open && ion::is_focus_solid_canvas(effective_ion_mode) {
                                opt_open = false;
                                ctx.data_mut(|d| d.insert_temp(opt_id, false));
                            }
                            if opt_open {
                                let pop_pos = pos2((opt_r.right() - 316.0).max(12.0), opt_r.bottom() + 8.0);
                                let area_resp = egui::Area::new(egui::Id::new("ion_v3_classic_optics_area"))
                                    .order(egui::Order::Foreground)
                                    .fixed_pos(pop_pos)
                                    .show(ctx, |pui| {
                                        pui.set_width(316.0);
                                        let _ = crate::ion::render_ion_optics_control_panel(pui, &tp, true);
                                    });
                                let pop_rect = area_resp.response.rect;
                                let (esc_pressed, click_pos) = ctx.input(|i| {
                                    let click = if i.pointer.primary_clicked() {
                                        i.pointer.interact_pos().or_else(|| i.pointer.hover_pos())
                                    } else {
                                        None
                                    };
                                    (i.key_pressed(egui::Key::Escape), click)
                                });
                                if esc_pressed
                                    || click_pos.is_some_and(|p| !pop_rect.contains(p) && !opt_r.contains(p))
                                {
                                    ctx.data_mut(|d| d.insert_temp(opt_id, false));
                                }
                            }
                        }

                        // 锚 1：ION 三态一键胶囊（回家 / 陪伴 / 专注，单击循环 / 右键直选 / Alt+F 秒切专注）
                        {
                            let ion_accent = match effective_ion_mode {
                                ion::IonWindowMode::Home => tp.accent_highlight,
                                ion::IonWindowMode::Together => tp.accent_primary,
                                ion::IonWindowMode::Focus => tp.accent_secondary,
                            };
                            let ion_icon = match effective_ion_mode {
                                ion::IonWindowMode::Home => IconKind::Galaxy,
                                ion::IonWindowMode::Together => IconKind::Sparkles,
                                ion::IonWindowMode::Focus => IconKind::EyeDejaVu,
                            };
                            let ion_resp = render_astral_micro_icon_btn(
                                ui,
                                ion_icon,
                                astral_labels.ion_label,
                                ion_accent,
                                effective_ion_mode == ion::IonWindowMode::Focus,
                                self.elapsed,
                            )
                            .on_hover_text(format!(
                                "ION 04 三态工作窗：当前「{}」\n左键循环切换（回家 / 陪伴 / 专注）· 右键直选 · 全局 Alt+F 秒切专注",
                                effective_ion_mode.label()
                            ));
                            self.spotlight_tour.anchors.ion_mode_btn = Some(ion_resp.rect);
                            let ion_popup_id = ui.make_persistent_id("top_ion_mode_popup");
                            if ion_resp.secondary_clicked() {
                                ui.memory_mut(|m| m.toggle_popup(ion_popup_id));
                                ctx.request_repaint();
                            } else if ion_resp.clicked() {
                                set_ion_mode = Some(effective_ion_mode.cycle_next());
                            }
                            egui::popup::popup_below_widget(
                                ui,
                                ion_popup_id,
                                &ion_resp,
                                egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                                |ui| {
                                    ui.set_min_width(176.0);
                                    ui.spacing_mut().item_spacing.y = 5.0;
                                    ui.label(
                                        RichText::new("ION 04 三态工作窗 (Alt+F)")
                                            .size(11.5)
                                            .color(tp.text_muted),
                                    );
                                    for mode in ion::IonWindowMode::ALL {
                                        let desc = match mode {
                                            ion::IonWindowMode::Home => "回家 · 完整壁纸与高通透",
                                            ion::IonWindowMode::Together => "陪伴 · 72% 柔化背景",
                                            ion::IonWindowMode::Focus => "专注 · 纯色实底 0ms",
                                        };
                                        if ui_kit::interactive_chip(
                                            ui,
                                            &tp,
                                            desc,
                                            effective_ion_mode == mode,
                                            tp.accent_primary,
                                        )
                                        .clicked()
                                        {
                                            set_ion_mode = Some(mode);
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }
                                },
                            );
                        }
                    },
                );

                // 无框窗口右上角 `- □ ×` 控制按钮（G-056：绝不获取键盘焦点，仅主鼠标点击触发）
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(win_ctrl_rect)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.set_clip_rect(win_ctrl_rect);
                        render_classic_window_controls(ui, ctx, &tp);
                    },
                );

                ui.advance_cursor_after_rect(full_content_rect);
            });

        if toggle_role_popover {
            self.role_quick_popover_open = !self.role_quick_popover_open;
            if self.role_quick_popover_open && self.live2d_state.available_avatars.is_empty() {
                self.api.fetch_avatars();
            }
            ctx.request_repaint();
        }
        if let Some(domain) = pick_domain {
            self.select_primary_domain(domain);
        }
        if toggle_core_mismatch {
            self.core_mismatch_open = !self.core_mismatch_open;
            ctx.request_repaint();
        }
        if let Some(mode) = set_ion_mode {
            self.set_ion_window_mode_and_persist(ctx, mode);
            let msg = match mode {
                ion::IonWindowMode::Home => "ION 工作窗：已切至「回家」（完整壁纸与高通透）",
                ion::IonWindowMode::Together => "ION 工作窗：已切至「陪伴」（72% 柔化背景）",
                ion::IonWindowMode::Focus => "ION 工作窗：已切至「专注」（纯色实底 · 0ms 零动画）",
            };
            self.show_toast(msg, true);
        }
        if open_kernel_diag {
            self.open_kernel_diagnostics();
        }
        if open_settings {
            self.switch_to_tab(WorkspaceTab::Settings);
        }
        if open_theme_center {
            self.open_theme_center();
        }
        if let Some(target) = switch_theme_to {
            self.apply_and_persist_theme(ctx, target);
        }
        if unlock_passthrough {
            self.unlock_floating_passthrough(ctx);
        }
        if toggle_floating {
            self.toggle_floating_companion(ctx);
        }
        if let Some(enable_lite) = toggle_lite_mode {
            self.set_low_power_lite_mode(ctx, enable_lite, true);
        }
        if toggle_theater_centered {
            self.theater_centered = !self.theater_centered;
            let _ = save_theater_centered_pref(&self.prefs_dir, self.theater_centered);
            let msg = if self.theater_centered {
                "已切换为「居中平衡」对称悬空液璃剧场 (1180px)"
            } else {
                "已切换为「铺满全宽」工作区"
            };
            self.show_toast(msg, true);
            ctx.request_repaint();
        }
    }

    /// 渲染方案 B 顶栏左侧「角色快调轻弹层」：
    /// 换角色/人设、调整称呼、回应方式偏好、声音/桌宠开关（仅作用于当前角色不改项目与权限），
    /// 并附醒目「进入全屏灵境舞台」与「系统体征」直达入口。
    pub(crate) fn render_role_quick_popover(&mut self, ctx: &egui::Context) {
        let ion_mode = self.effective_ion_window_mode();
        let ion_focus = ion::is_focus_solid_canvas(ion_mode);
        let pop_t = if ion_focus || self.low_power_lite_mode {
            if self.role_quick_popover_open { 1.0 } else { 0.0 }
        } else {
            ui_motion::animate_bool(
                ctx,
                Id::new("plan_b_role_quick_pop"),
                self.role_quick_popover_open,
                if self.role_quick_popover_open { 0.17 } else { 0.11 },
            )
        };
        if !self.role_quick_popover_open && pop_t <= 0.01 {
            return;
        }
        if self.role_quick_popover_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.role_quick_popover_open = false;
            return;
        }
        let (pop_opacity, pop_scale, pop_dy) =
            ui_kit::modal_pop_anim_capped(pop_t, 0.0, ion_focus || self.low_power_lite_mode);
        let tp = active_palette();
        let screen = ctx.screen_rect();
        let anchor_rect = self
            .last_avatar_anchor_rect
            .unwrap_or_else(|| Rect::from_min_size(pos2(12.0, 4.0), vec2(96.0, 34.0)));
        let base_pop_w = 324.0_f32.min((screen.width() - 24.0).max(260.0));
        let pop_w = (base_pop_w * pop_scale).max(250.0);
        let pop_x = anchor_rect
            .left()
            .clamp(screen.left() + 10.0, (screen.right() - pop_w - 10.0).max(screen.left() + 10.0));
        let pop_y = (anchor_rect.bottom() + 6.0 + pop_dy)
            .clamp(44.0, (screen.bottom() - 260.0).max(44.0));

        let mut close_popover = false;
        let mut pick_avatar: Option<String> = None;
        let mut enter_stage = false;
        let mut enter_vital = false;
        let mut toggle_floating = false;
        let mut trigger_voice_test = false;
        let mut prefs_dirty = false;

        let card_alpha = if ion_focus || self.low_power_lite_mode {
            255
        } else if tp.is_light {
            218
        } else {
            194
        };
        let card_bg = palette::with_alpha(tp.surface_1, card_alpha);

        let area_resp = egui::Area::new(Id::new("plan_b_role_quick_popover"))
            .order(Order::Tooltip)
            .fixed_pos(pos2(pop_x, pop_y))
            .interactable(self.role_quick_popover_open)
            .show(ctx, |ui| {
                ui.multiply_opacity(pop_opacity);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(pop_w - 28.0);

                        // 头部：当前角色头像 + 名称 + 作用范围声明 + 关闭按钮
                        ui.horizontal(|ui| {
                            let (av_r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                            if let Some(tex) = self
                                .live2d_bank
                                .texture_for_action(Live2DAction::Idle)
                                .map(|h| h.id())
                                .or_else(|| self.v22_tex_cache.load_brand_icon_64(ctx, &self.v22_assets))
                            {
                                ui_assets::paint_rounded_image(
                                    ui.painter(),
                                    av_r,
                                    tex,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    10.0,
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter().circle_filled(
                                    av_r.center(),
                                    14.0,
                                    palette::with_alpha(tp.accent_primary, 48),
                                );
                                paint_icon(
                                    ui.painter(),
                                    av_r.center(),
                                    15.0,
                                    IconKind::Galaxy,
                                    tp.accent_primary,
                                    self.elapsed,
                                );
                            }
                            ui.painter().rect_stroke(
                                av_r,
                                CornerRadius::same(10),
                                Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 155)),
                                StrokeKind::Inside,
                            );
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(ui_kit::bold_text(
                                    self.current_role_display_name(),
                                    14.0,
                                    tp.text_primary,
                                ));
                                ui.label(
                                    RichText::new("仅作用于当前角色 · 不改项目与权限")
                                        .size(theme::scaled_px(11.5))
                                        .color(tp.text_muted),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui_kit::interactive_chip(ui, &tp, "收起", false, tp.text_secondary)
                                    .clicked()
                                {
                                    close_popover = true;
                                }
                            });
                        });

                        ui.add_space(10.0);
                        paint_fading_hairline(
                            ui.painter(),
                            ui.max_rect().left(),
                            ui.max_rect().right(),
                            ui.cursor().top(),
                            0.8,
                            palette::with_alpha(tp.hairline, 140),
                        );
                        ui.add_space(8.0);

                        // 1. 换角色 / 人设
                        ui.label(ui_kit::bold_text("角色与人设", 12.5, tp.text_primary));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                            if self.live2d_state.available_avatars.is_empty() {
                                ui.label(
                                    RichText::new("当前使用默认守护形象（可进灵境舞台管理全部形象）")
                                        .size(theme::scaled_px(12.0))
                                        .color(tp.text_secondary),
                                );
                            } else {
                                let active_id = self.live2d_state.active_avatar_id.clone();
                                for av in self.live2d_state.available_avatars.iter().take(6) {
                                    let is_cur = av.id == active_id;
                                    let lbl = if av.name.trim().is_empty() {
                                        av.id.as_str()
                                    } else {
                                        av.name.as_str()
                                    };
                                    if ui_kit::interactive_chip(
                                        ui,
                                        &tp,
                                        lbl,
                                        is_cur,
                                        tp.accent_primary,
                                    )
                                    .clicked()
                                    {
                                        pick_avatar = Some(av.id.clone());
                                    }
                                }
                            }
                        });

                        ui.add_space(10.0);

                        // 2. 调整称呼
                        ui.label(ui_kit::bold_text("怎么称呼你", 12.5, tp.text_primary));
                        ui.add_space(4.0);
                        let call_resp = ui.add(
                            egui::TextEdit::singleline(&mut self.role_quick_prefs.call_me)
                                .hint_text("例如：叫我船长 / 老师 / 老板")
                                .desired_width(ui.available_width()),
                        );
                        if call_resp.changed() {
                            prefs_dirty = true;
                        }

                        ui.add_space(10.0);

                        // 3. 回应方式偏好
                        ui.label(ui_kit::bold_text("回应方式偏好", 12.5, tp.text_primary));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            for (key, label) in [
                                ("concise", "简洁直接"),
                                ("warm", "温暖陪伴"),
                                ("thorough", "细致严谨"),
                            ] {
                                let selected = self.role_quick_prefs.response_style == key;
                                if ui_kit::interactive_chip(
                                    ui,
                                    &tp,
                                    label,
                                    selected,
                                    tp.accent_secondary,
                                )
                                .clicked()
                                {
                                    self.role_quick_prefs.response_style = key.to_string();
                                    prefs_dirty = true;
                                }
                            }
                        });

                        ui.add_space(10.0);

                        // 4. 声音 / 桌宠开关
                        ui.horizontal(|ui| {
                            let mut sound_on = self.role_quick_prefs.sound_enabled;
                            if ui_kit::toggle_pill_switch(
                                ui,
                                &mut sound_on,
                                "声音与播报",
                                tp.accent_primary,
                            )
                            .changed()
                            {
                                self.role_quick_prefs.sound_enabled = sound_on;
                                prefs_dirty = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui_kit::interactive_chip(
                                    ui,
                                    &tp,
                                    "试声",
                                    false,
                                    tp.accent_secondary,
                                )
                                .on_hover_text("试听当前角色语音播报")
                                .clicked()
                                {
                                    trigger_voice_test = true;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let mut pet_on = self.floating_companion_open;
                            if ui_kit::toggle_pill_switch(
                                ui,
                                &mut pet_on,
                                "桌面悬浮桌宠",
                                tp.accent_highlight,
                            )
                            .changed()
                            {
                                toggle_floating = true;
                            }
                        });

                        ui.add_space(12.0);
                        paint_fading_hairline(
                            ui.painter(),
                            ui.max_rect().left(),
                            ui.max_rect().right(),
                            ui.cursor().top(),
                            0.8,
                            palette::with_alpha(tp.hairline, 140),
                        );
                        ui.add_space(10.0);

                        // 5. 醒目直达入口：进入全屏灵境舞台 & 系统体征
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                            if action_pill_button(
                                ui,
                                Some(IconKind::Galaxy),
                                "进入全屏灵境舞台",
                                tp.accent_primary,
                                true,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                enter_stage = true;
                                close_popover = true;
                            }
                            if action_pill_button(
                                ui,
                                Some(IconKind::VitalPulse),
                                "系统体征",
                                tp.accent_secondary,
                                false,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                enter_vital = true;
                                close_popover = true;
                            }
                        });
                    });
                let pop_rect = inner.response.rect;
                let hover_pos = ctx
                    .input(|i| i.pointer.hover_pos())
                    .filter(|&m| pop_rect.expand(36.0).contains(m));
                let mut pop_st = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    Some(if tp.use_chamfer { 4.0 } else { 14.0 }),
                    Some(card_bg),
                    Some(tp.accent_primary),
                    None,
                    !ion_focus && !self.low_power_lite_mode,
                    hover_pos,
                );
                enforce_sdf_archetype_optical_budget(
                    &mut pop_st,
                    &tp,
                    soul_gfx::BlurSourceLayer::L1StageBackdrop,
                    ion_focus || self.low_power_lite_mode,
                );
                if pop_st.blur_layer == soul_gfx::BlurSourceLayer::None {
                    pop_st.shadow_blur = 0.0;
                } else {
                    pop_st.shimmer_strength = pop_st.shimmer_strength.max(0.46);
                    pop_st.shadow_blur = 18.0;
                }
                pop_st.border_width = 0.9;
                pop_st.border_color =
                    palette::with_alpha(tp.border_glass, if tp.is_light { 156 } else { 112 });
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, pop_rect, &pop_st);
            });

        // 点击弹层与头像触发区之外自动收起
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !area_resp.response.rect.expand(2.0).contains(p)
                        && !anchor_rect.expand(4.0).contains(p)
                })
        });
        if clicked_outside || close_popover {
            self.role_quick_popover_open = false;
        }
        if let Some(av_id) = pick_avatar {
            self.live2d_state.active_avatar_id = av_id.clone();
            self.api.select_avatar(av_id, None);
            self.show_toast("已切换当前角色形象", true);
        }
        if prefs_dirty {
            let _ = save_desktop_role_quick_prefs(&self.prefs_dir, &self.role_quick_prefs);
        }
        if trigger_voice_test {
            if let Err(err) = self.soulrig.start_voice_test(None) {
                self.show_toast(format!("试声暂不可用：{err}"), false);
            }
        }
        if toggle_floating {
            self.toggle_floating_companion(ctx);
        }
        if enter_stage {
            self.stage_sub_tab = StageSubTab::Live2D;
            self.switch_to_tab(WorkspaceTab::Stage);
        } else if enter_vital {
            self.stage_sub_tab = StageSubTab::Vital;
            self.switch_to_tab(WorkspaceTab::Stage);
        }
    }

    /// 方案 B「工具」统一聚合容器：
    /// 宽屏左侧 `180px` 紧凑导航轨（窄屏自动降级顶部单行光刃条）承载 4 大直觉子区：
    /// `自动化`（原 Events/AuraBot/QQ）、`协作`（原 Team/Swarm v2/委员会/聊天室）、
    /// `扩展`（原 PluginsHub/插件工坊/MCP/联邦）、`治理`（JOUSKA 四大运维台账）。
    pub(crate) fn render_tools_workspace(&mut self, ctx: &egui::Context, ui: &mut Ui) {
        let tp = active_palette();
        let active_sec = if self.tools_governance_active {
            ToolsSubSection::Governance
        } else {
            match self.tab {
                WorkspaceTab::Events => ToolsSubSection::Automation,
                WorkspaceTab::Team | WorkspaceTab::Committee => ToolsSubSection::Collaboration,
                WorkspaceTab::PluginsHub => ToolsSubSection::Extensions,
                _ => self.tools_sub_section,
            }
        };
        let avail = ui.available_rect_before_wrap();
        let mut pick_sec: Option<ToolsSubSection> = None;

        if avail.width() >= 780.0 {
            // 协作区自带左栏群聊列或视口偏窄（< 1280pt）时，工具左轨自动收为 64px 紧凑图标轨，立省 116px 横向呼吸空间
            let compact_tools_rail =
                active_sec == ToolsSubSection::Collaboration || avail.width() < 1280.0;
            let rail_w: f32 = if compact_tools_rail { 64.0 } else { 180.0 };
            let gap: f32 = if compact_tools_rail { 8.0 } else { 12.0 };
            let rail_rect =
                Rect::from_min_size(avail.min, vec2(rail_w, avail.height().max(120.0)));
            let body_rect = Rect::from_min_max(
                pos2(rail_rect.right() + gap, avail.top()),
                avail.max,
            );
            spotlight_tour::record_module_subtab_rect(ctx, rail_rect);

            let ion_mode = self.effective_ion_window_mode();
            let ion_focus = ion::is_focus_solid_canvas(ion_mode);
            let rail_alpha = if ion_focus || self.low_power_lite_mode {
                255
            } else if tp.is_light {
                214
            } else {
                182
            };
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(rail_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let rail_bg_slot = ui.painter().add(Shape::Noop);
                    let rail_ind_slot = ui.painter().add(Shape::Noop);
                    let mut active_row_rect: Option<(Rect, Color32)> = None;
                    let rail_inner = Frame::NONE
                        .inner_margin(if compact_tools_rail {
                            Margin::symmetric(5, 10)
                        } else {
                            Margin::symmetric(10, 12)
                        })
                        .show(ui, |ui| {
                            ui.set_min_height((rail_rect.height() - 24.0).max(80.0));
                            if compact_tools_rail {
                                ui.vertical_centered(|ui| {
                                    ui.label(ui_kit::bold_text("工具", 12.5, tp.text_primary));
                                });
                                ui.add_space(8.0);
                            } else {
                                ui.label(ui_kit::bold_text("工具", 15.0, tp.text_primary));
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("自动化 · 协作 · 扩展 · 治理")
                                        .size(theme::scaled_px(12.0))
                                        .color(tp.text_muted),
                                );
                                ui.add_space(10.0);
                            }
                            for sec in ToolsSubSection::ALL {
                                let is_cur = active_sec == sec;
                                let accent = sec.accent();
                                let row_w = ui.available_width();
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(row_w, 48.0), Sense::click());
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if is_cur {
                                    active_row_rect = Some((r, accent));
                                }
                                if ui.is_rect_visible(r) {
                                    if !is_cur && resp.hovered() {
                                        let hover_a = if tp.is_light { 14 } else { 22 };
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(if tp.use_chamfer { 3 } else { 9 }),
                                            palette::with_alpha(accent, hover_a),
                                        );
                                    }
                                    if compact_tools_rail {
                                        paint_icon(
                                            ui.painter(),
                                            pos2(r.center().x, r.top() + 17.0),
                                            15.5,
                                            sec.icon(),
                                            if is_cur { accent } else { tp.text_secondary },
                                            self.elapsed,
                                        );
                                        ui.painter().text(
                                            pos2(r.center().x, r.top() + 36.0),
                                            Align2::CENTER_CENTER,
                                            sec.label_zh(),
                                            FontId::new(
                                                theme::scaled_px(12.0),
                                                if is_cur {
                                                    theme::bold_family_for(ctx)
                                                } else {
                                                    egui::FontFamily::Proportional
                                                },
                                            ),
                                            if is_cur { tp.text_primary } else { tp.text_secondary },
                                        );
                                    } else {
                                        let icon_c = pos2(r.left() + 20.0, r.center().y);
                                        paint_icon(
                                            ui.painter(),
                                            icon_c,
                                            15.5,
                                            sec.icon(),
                                            if is_cur { accent } else { tp.text_secondary },
                                            self.elapsed,
                                        );
                                        let tx = r.left() + 34.0;
                                        ui.painter().text(
                                            pos2(tx, r.top() + 16.0),
                                            Align2::LEFT_CENTER,
                                            sec.label_zh(),
                                            FontId::new(
                                                theme::scaled_px(13.5),
                                                if is_cur {
                                                    theme::bold_family_for(ctx)
                                                } else {
                                                    egui::FontFamily::Proportional
                                                },
                                            ),
                                            if is_cur { tp.text_primary } else { tp.text_secondary },
                                        );
                                        ui.painter().text(
                                            pos2(tx, r.top() + 33.5),
                                            Align2::LEFT_CENTER,
                                            sec.subtitle_zh(),
                                            FontId::proportional(theme::scaled_px(12.0)),
                                            tp.text_muted,
                                        );
                                    }
                                }
                                let resp = if compact_tools_rail {
                                    resp.on_hover_text(format!(
                                        "{} — {}",
                                        sec.label_zh(),
                                        sec.subtitle_zh()
                                    ))
                                } else {
                                    resp
                                };
                                match sec {
                                    ToolsSubSection::Automation => {
                                        self.spotlight_tour.anchors.tab_events = Some(r);
                                    }
                                    ToolsSubSection::Collaboration => {
                                        self.spotlight_tour.anchors.tab_team = Some(r);
                                    }
                                    ToolsSubSection::Extensions => {
                                        self.spotlight_tour.anchors.tab_plugins = Some(r);
                                    }
                                    ToolsSubSection::Governance => {}
                                }
                                if resp.clicked() && !is_cur {
                                    pick_sec = Some(sec);
                                }
                                ui.add_space(4.0);
                            }
                        });
                    // 145ms SpringPool(SNAPPY_TAB) 滑动光刃与轻底雾指示器（Focus/Off 0ms 瞬切）
                    if let Some((target_r, accent)) = active_row_rect {
                        let motion = theme::active_motion_mode();
                        let (ind_y, ind_h) = if ion_focus
                            || self.low_power_lite_mode
                            || motion != theme::MotionMode::Full
                        {
                            self.spring_pool.snap("tools_rail_ind_y", target_r.top());
                            self.spring_pool.snap("tools_rail_ind_h", target_r.height());
                            (target_r.top(), target_r.height())
                        } else {
                            (
                                self.spring_pool.animate_channel(
                                    "tools_rail_ind_y",
                                    target_r.top(),
                                    target_r.top(),
                                    ui_motion::SpringConfig::SNAPPY_TAB,
                                    ui_motion::MotionChannel::SpatialGeometry,
                                ),
                                self.spring_pool.animate_channel(
                                    "tools_rail_ind_h",
                                    target_r.height(),
                                    target_r.height(),
                                    ui_motion::SpringConfig::SNAPPY_TAB,
                                    ui_motion::MotionChannel::SpatialGeometry,
                                ),
                            )
                        };
                        let ind_rect = Rect::from_min_size(
                            pos2(target_r.left(), ind_y),
                            vec2(target_r.width(), ind_h.max(24.0)),
                        );
                        let bg_a = if tp.is_light { 26 } else { 36 };
                        let blade = Rect::from_min_max(
                            pos2(ind_rect.left() + 2.0, ind_rect.top() + 9.0),
                            pos2(ind_rect.left() + 5.0, ind_rect.bottom() - 9.0),
                        );
                        ui.painter().set(
                            rail_ind_slot,
                            Shape::Vec(vec![
                                Shape::rect_filled(
                                    ind_rect,
                                    CornerRadius::same(if tp.use_chamfer { 3 } else { 9 }),
                                    palette::with_alpha(accent, bg_a),
                                ),
                                Shape::rect_filled(blade, CornerRadius::same(2), accent),
                            ]),
                        );
                    }
                    let mut rail_st = soul_gfx::SdfSurfaceStyle::from_theme(
                        &tp,
                        Some(if tp.use_chamfer { 4.0 } else { 12.0 }),
                        Some(palette::with_alpha(tp.surface_0, rail_alpha)),
                        Some(tp.accent_primary),
                        None,
                        !ion_focus && !self.low_power_lite_mode,
                        None,
                    );
                    enforce_sdf_archetype_optical_budget(
                        &mut rail_st,
                        &tp,
                        soul_gfx::BlurSourceLayer::L1StageBackdrop,
                        ion_focus || self.low_power_lite_mode,
                    );
                    if rail_st.blur_layer != soul_gfx::BlurSourceLayer::None {
                        rail_st.shimmer_strength = rail_st.shimmer_strength.max(0.36);
                    }
                    rail_st.border_width = 0.85;
                    rail_st.border_color =
                        palette::with_alpha(tp.hairline, if tp.is_light { 112 } else { 72 });
                    soul_gfx::paint_sdf_surface_into_slot(
                        ui.painter(),
                        rail_bg_slot,
                        rail_inner.response.rect,
                        &rail_st,
                    );
                },
            );

            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(body_rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    self.render_tools_sub_section_body(ctx, ui, active_sec);
                },
            );
            ui.advance_cursor_after_rect(avail);
        } else {
            // 窄窗自适应：顶部单行无框光刃 4 子区切换条
            if let Some(sub) = render_frameless_subtab_bar(
                ui,
                &ToolsSubSection::ALL,
                active_sec,
                ToolsSubSection::icon,
                ToolsSubSection::label_zh,
                ToolsSubSection::accent,
                self.elapsed,
            ) {
                pick_sec = Some(sub);
            }
            ui.add_space(8.0);
            self.render_tools_sub_section_body(ctx, ui, active_sec);
        }

        if let Some(next_sec) = pick_sec {
            self.select_tools_sub_section(next_sec);
        }
    }

    pub(crate) fn render_tools_sub_section_body(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        active_sec: ToolsSubSection,
    ) {
        let tp = active_palette();
        match active_sec {
            ToolsSubSection::Automation => {
                render_events_panel(ui, &self.api, &mut self.events, self.elapsed);
            }
            ToolsSubSection::Collaboration => match self.team_view_tab {
                TeamViewTab::Unified => {
                    render_team_panel(ui, &self.api, &mut self.panels, self.elapsed)
                }
                TeamViewTab::ChatRoom => panels::render_chat_room_panel(
                    ui,
                    &self.api,
                    &mut self.panels.chat_room,
                    self.elapsed,
                ),
                TeamViewTab::Committee => {
                    ui.horizontal(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::FederationMesh),
                            "<- 返回团队群聊",
                            tp.accent_primary,
                            true,
                            self.elapsed,
                        )
                        .clicked()
                        {
                            self.team_view_tab = TeamViewTab::Unified;
                            self.fetch_team_view_subtab(TeamViewTab::Unified);
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("委员会 14 态矢量状态机与任务 DAG 详图")
                                .size(theme::scaled_px(theme::type_scale::CAPTION))
                                .color(tp.text_secondary),
                        );
                    });
                    ui.add_space(8.0);
                    render_committee_panel(ui, &self.api, &mut self.panels, self.elapsed);
                }
            },
            ToolsSubSection::Extensions => self.render_plugins_hub_workspace(ctx, ui),
            ToolsSubSection::Governance => {
                sync_v452_cross_module_links(
                    &mut self.panels,
                    &mut self.chat.inspector,
                    &mut self.governance_panel,
                    &mut self.last_synced_ledger_view,
                );
                render_governance_panel(
                    ui,
                    &mut self.governance_panel,
                    self.health.as_ref(),
                    self.elapsed,
                );
                sync_v452_cross_module_links(
                    &mut self.panels,
                    &mut self.chat.inspector,
                    &mut self.governance_panel,
                    &mut self.last_synced_ledger_view,
                );
            }
        }
    }

    /// 渲染 JOUSKA v3.2 左侧 01–09 旗舰大模型换魂色环 + 攻/立双画风速切 + `✦` 一键纯赏壁纸悬浮液璃竖岛。
    /// 仅在 P3R Reload 主题且非低功耗/非纯赏/非 Zen/非 ION Focus 模式下显现，零 GPU 浪费。
    pub(crate) fn render_p3r_soul_dock(&mut self, ctx: &egui::Context) {
        if self.low_power_lite_mode
            || self.pure_wallpaper_mode
            || self.role_quick_popover_open
            || self.wallpaper_mount.is_some()
            || ion::is_focus_solid_canvas(self.effective_ion_window_mode())
            || active_theme() != ThemeId::P3rReload
        {
            return;
        }
        let tp = active_palette();
        let (active_cast, active_style) = self.current_p3r_cast_and_style();
        let screen = ctx.screen_rect();
        let dock_h = 420.0_f32;
        let dock_y = ((screen.height() - dock_h) * 0.52)
            .clamp(62.0, (screen.height() - dock_h - 36.0).max(62.0));
        // TideArc 存在 248px 左侧蓝图侧边栏（记忆档案 / 系统校准手册）时，将 P3R 换魂色环自动停靠至右侧边缘，
        // 避免遮挡侧边栏序号与导航文字（遵守 JOUSKA LG-003 零遮挡红线）。
        let has_left_arc_sidebar = self.shell_mode == DesktopShellMode::TideArc
            && self.tide_r2.view == tide_r2::TideR2View::Workspace
            && matches!(self.tab, WorkspaceTab::Echo | WorkspaceTab::Settings);
        let dock_x = p3r_soul_dock_pos_x(screen, has_left_arc_sidebar);

        let mut pick_cast: Option<&'static str> = None;
        let mut toggle_style = false;
        let mut enter_pure = false;

        egui::Area::new(Id::new("jouska_p3r_soul_dock"))
            .order(Order::Foreground)
            .fixed_pos(pos2(dock_x, dock_y))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(5, 8))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;

                            // 01–09 旗舰大模型紧凑垂直色环
                            for spec in &ui_assets::P3R_CHARACTER_SPECS {
                                let norm_spec =
                                    theme::normalize_p3r_cast_id(spec.id).unwrap_or(spec.id);
                                let is_active = norm_spec.eq_ignore_ascii_case(&active_cast);
                                let col = Color32::from_rgb(
                                    spec.accent_rgb[0],
                                    spec.accent_rgb[1],
                                    spec.accent_rgb[2],
                                );
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                let c = r.center();
                                if is_active {
                                    let pulse = 0.5 + 0.5 * (self.elapsed * 2.8).sin();
                                    paint_radial_glow(ui.painter(), c, 11.0 + pulse * 2.0, col, 96);
                                    ui.painter()
                                        .circle_stroke(c, 8.4, Stroke::new(1.7_f32, col));
                                    ui.painter().circle_filled(c, 5.2, col);
                                    ui.painter().circle_filled(
                                        c,
                                        2.0,
                                        Color32::from_rgba_unmultiplied(248, 253, 255, 225),
                                    );
                                } else {
                                    let rad = if resp.hovered() { 6.2 } else { 4.8 };
                                    if resp.hovered() {
                                        ui.painter().circle_stroke(
                                            c,
                                            8.0,
                                            Stroke::new(1.2_f32, palette::with_alpha(col, 210)),
                                        );
                                    }
                                    ui.painter().circle_filled(
                                        c,
                                        rad,
                                        palette::with_alpha(
                                            col,
                                            if resp.hovered() { 245 } else { 190 },
                                        ),
                                    );
                                }
                                let tip = format!(
                                    "{:02} {} · {}",
                                    spec.order,
                                    spec.display_name_zh,
                                    if is_active {
                                        "当前激活角色"
                                    } else {
                                        "点击一键换魂"
                                    }
                                );
                                if resp.on_hover_text(tip).clicked() {
                                    pick_cast = Some(spec.id);
                                }
                            }

                            // 细分隔线
                            let (sep_r, _) =
                                ui.allocate_exact_size(vec2(18.0, 4.0), Sense::hover());
                            ui.painter().line_segment(
                                [
                                    pos2(sep_r.left(), sep_r.center().y),
                                    pos2(sep_r.right(), sep_r.center().y),
                                ],
                                Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 145)),
                            );

                            // 「攻 / 立」双画风一键速切按钮
                            let is_allout = active_style == ui_assets::P3rWallpaperStyle::AllOut;
                            let style_char = if is_allout { "攻" } else { "立" };
                            let style_col = if is_allout {
                                tp.accent_primary
                            } else {
                                tp.accent_highlight
                            };
                            let (sr, sresp) =
                                ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                            if sresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            ui.painter().rect_filled(
                                sr,
                                CornerRadius::same(8),
                                palette::with_alpha(
                                    style_col,
                                    if sresp.hovered() { 44 } else { 18 },
                                ),
                            );
                            ui.painter().rect_stroke(
                                sr,
                                CornerRadius::same(8),
                                Stroke::new(
                                    0.85_f32,
                                    palette::with_alpha(
                                        style_col,
                                        if sresp.hovered() { 132 } else { 52 },
                                    ),
                                ),
                                StrokeKind::Inside,
                            );
                            ui.painter().text(
                                sr.center(),
                                Align2::CENTER_CENTER,
                                style_char,
                                FontId::proportional(13.0),
                                tp.text_primary,
                            );
                            let style_tip = if is_allout {
                                "当前画风：16:9 总攻击 (攻)
点击速切至「负空间立绘 (立)」"
                            } else {
                                "当前画风：负空间立绘 (立)
点击速切至「16:9 总攻击 (攻)」"
                            };
                            if sresp.on_hover_text(style_tip).clicked() {
                                toggle_style = true;
                            }

                            // ✦ 一键纯赏壁纸按钮
                            let (pr, presp) =
                                ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                            if presp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let star_col = tp.accent_highlight;
                            if presp.hovered() {
                                ui.painter().rect_filled(
                                    pr,
                                    CornerRadius::same(7),
                                    palette::with_alpha(star_col, 48),
                                );
                            }
                            if presp.hovered() {
                                ui.painter().rect_stroke(
                                    pr,
                                    CornerRadius::same(9),
                                    Stroke::new(1.0_f32, palette::with_alpha(star_col, 145)),
                                    StrokeKind::Inside,
                                );
                            }
                            paint_four_star_vec(
                                ui.painter(),
                                pr.center(),
                                5.8,
                                if presp.hovered() {
                                    tp.text_primary
                                } else {
                                    star_col
                                },
                            );
                            if presp
                                .on_hover_text(
                                    "一键纯赏高清壁纸（隐藏前景面板，按 Esc 或点击右下角恢复）",
                                )
                                .clicked()
                            {
                                enter_pure = true;
                            }
                        });
                    });

                let dock_rect = inner.response.rect;
                let mut dst = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    Some(16.0),
                    Some(palette::with_alpha(tp.bg_glass_strong, 156)),
                    Some(tp.accent_primary),
                    None,
                    true,
                    ctx.input(|i| i.pointer.hover_pos())
                        .filter(|&m| dock_rect.expand(24.0).contains(m)),
                );
                dst.shape = soul_gfx::ClipShape::RoundedRect { radius: 16.0 };
                enforce_sdf_archetype_optical_budget(
                    &mut dst,
                    &tp,
                    soul_gfx::BlurSourceLayer::L1StageBackdrop,
                    false,
                );
                dst.shimmer_strength = dst.shimmer_strength.max(0.40);
                dst.border_width = 0.75;
                dst.border_color = palette::with_alpha(tp.surface_layer_stroke(1), 118);
                dst.shadow_blur = 12.0;
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, dock_rect, &dst);
            });

        if let Some(cid) = pick_cast {
            self.switch_p3r_soul_cast(ctx, cid, None);
        } else if toggle_style {
            self.toggle_p3r_wallpaper_style(ctx);
        } else if enter_pure {
            self.pure_wallpaper_mode = true;
            ctx.request_repaint();
        }
    }

    /// 渲染 ION v3.0 仿 P3R 星潮连换画廊悬浮竖岛（`01..08` 光学色点 + `↻` 轮换 + `✦` 纯赏壁纸）。
    /// 仅在 ION 主题激活且非低功耗/非纯赏/非 Focus 态显示，并遵守 LG-003 避开 TideArc 左侧栏。
    pub(crate) fn render_ion_gallery_dock(&mut self, ctx: &egui::Context) {
        if self.low_power_lite_mode
            || self.pure_wallpaper_mode
            || self.role_quick_popover_open
            || self.wallpaper_mount.is_some()
            || self.settings.wizard_open
            || ion::is_focus_solid_canvas(self.effective_ion_window_mode())
            || !crate::ion::is_ion_preset_active()
        {
            return;
        }
        // LG-003 zero-overlap: show floating gallery dock only on open showcase surfaces,
        // anchored along the unobstructed right edge (Settings/Memory/Inspector already have room or inline gallery).
        let on_showcase = (self.shell_mode == DesktopShellMode::TideArc
            && self.tide_r2.view == tide_r2::TideR2View::Home)
            || self.tab == WorkspaceTab::Stage
            || (self.tab == WorkspaceTab::Chat && !self.chat.inspector_is_visible());
        if !on_showcase {
            return;
        }
        let tp = active_palette();
        let active_idx = ion::active_ion_optics_config()
            .wallpaper_index
            .min(ion::ION_WALLPAPER_GALLERY.len().saturating_sub(1));
        let screen = ctx.screen_rect();
        let dock_h = 376.0_f32;
        let dock_y = ((screen.height() - dock_h) * 0.52)
            .clamp(62.0, (screen.height() - dock_h - 36.0).max(62.0));
        let dock_x = (screen.right() - 48.0).max(screen.left() + 8.0);

        let mut pick_idx: Option<(usize, [f32; 2])> = None;
        let mut step_next_uv: Option<[f32; 2]> = None;
        let mut enter_pure = false;

        let uv_of = |r: Rect| {
            [
                ((r.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                ((r.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
            ]
        };

        egui::Area::new(Id::new("ion_v3_gallery_dock"))
            .order(Order::Foreground)
            .fixed_pos(pos2(dock_x, dock_y))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(5, 9))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;

                            // 顶部 #FFE100 精密标尺微条
                            let (bar_r, _) = ui.allocate_exact_size(vec2(18.0, 3.0), Sense::hover());
                            ui.painter().rect_filled(
                                bar_r,
                                CornerRadius::same(1),
                                ion::ION_TACTICAL_YELLOW,
                            );

                            for (idx, entry) in ion::ION_WALLPAPER_GALLERY.iter().enumerate() {
                                let is_active = idx == active_idx;
                                let col = Color32::from_rgb(
                                    entry.accent_rgb[0],
                                    entry.accent_rgb[1],
                                    entry.accent_rgb[2],
                                );
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(32.0, 30.0), Sense::click());
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                let c = r.center();
                                if is_active {
                                    let pulse = if theme::active_motion_mode() == theme::MotionMode::Off {
                                        0.0
                                    } else {
                                        0.5 + 0.5 * (self.elapsed * 2.8).sin()
                                    };
                                    paint_radial_glow(ui.painter(), c, 10.5 + pulse * 2.0, col, 96);
                                    ui.painter().circle_stroke(
                                        c,
                                        8.6,
                                        Stroke::new(1.5_f32, ion::ION_TACTICAL_YELLOW),
                                    );
                                    ui.painter().circle_filled(c, 4.9, col);
                                    ui.painter().circle_filled(
                                        c,
                                        2.0,
                                        Color32::from_rgba_unmultiplied(248, 253, 255, 232),
                                    );
                                } else {
                                    let rad = if resp.hovered() { 6.0 } else { 4.6 };
                                    if resp.hovered() {
                                        ui.painter().circle_stroke(
                                            c,
                                            7.8,
                                            Stroke::new(1.2_f32, palette::with_alpha(col, 215)),
                                        );
                                    }
                                    ui.painter().circle_filled(
                                        c,
                                        rad,
                                        palette::with_alpha(
                                            col,
                                            if resp.hovered() { 248 } else { 188 },
                                        ),
                                    );
                                }
                                let tip = format!(
                                    "{} {} · {}",
                                    entry.code, entry.title_zh, entry.mood_zh
                                );
                                if resp.on_hover_text(tip).clicked() {
                                    pick_idx = Some((idx, uv_of(r)));
                                }
                            }

                            // 细分隔线
                            let (sep_r, _) =
                                ui.allocate_exact_size(vec2(18.0, 4.0), Sense::hover());
                            ui.painter().line_segment(
                                [
                                    pos2(sep_r.left(), sep_r.center().y),
                                    pos2(sep_r.right(), sep_r.center().y),
                                ],
                                Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 130)),
                            );

                            // ↻ 下一张壁纸（水珠融裂转场）
                            let (nr, nresp) =
                                ui.allocate_exact_size(vec2(32.0, 30.0), Sense::click());
                            if nresp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if nresp.hovered() {
                                ui.painter().rect_filled(
                                    nr,
                                    CornerRadius::same(6),
                                    palette::with_alpha(ion::ION_TACTICAL_YELLOW, 38),
                                );
                            }
                            crate::ui_kit::paint_icon(
                                ui.painter(), nr.center(), 16.0, crate::ui_kit::IconKind::RefreshSync,
                                if nresp.hovered() { ion::ION_TACTICAL_YELLOW } else { tp.text_primary },
                                0.0,
                            );
                            if nresp
                                .on_hover_text("切换下一张星潮壁纸（水珠融裂转场）")
                                .clicked()
                            {
                                step_next_uv = Some(uv_of(nr));
                            }

                            // ✦ 一键纯赏壁纸
                            let (pr, presp) =
                                ui.allocate_exact_size(vec2(32.0, 30.0), Sense::click());
                            if presp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let star_col = tp.accent_highlight;
                            if presp.hovered() {
                                ui.painter().rect_filled(
                                    pr,
                                    CornerRadius::same(6),
                                    palette::with_alpha(star_col, 48),
                                );
                            }
                            paint_four_star_vec(
                                ui.painter(),
                                pr.center(),
                                5.6,
                                if presp.hovered() {
                                    tp.text_primary
                                } else {
                                    star_col
                                },
                            );
                            if presp
                                .on_hover_text(
                                    "一键纯赏高清壁纸（隐藏前景面板，按 Esc 或点击右下角恢复）",
                                )
                                .clicked()
                            {
                                enter_pure = true;
                            }
                        });
                    });

                let dock_rect = inner.response.rect;
                let mut dst = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(Color32::from_rgba_unmultiplied(0x07, 0x14, 0x29, 208)),
                    Some(tp.accent_primary),
                    None,
                    true,
                    ctx.input(|i| i.pointer.hover_pos())
                        .filter(|&m| dock_rect.expand(24.0).contains(m)),
                );
                dst.shape = soul_gfx::ClipShape::Chamfer45 {
                    corners: [10.0, 2.0, 10.0, 2.0],
                };
                enforce_sdf_archetype_optical_budget(
                    &mut dst,
                    &tp,
                    soul_gfx::BlurSourceLayer::L1StageBackdrop,
                    false,
                );
                dst.shimmer_strength = dst.shimmer_strength.max(0.45);
                dst.border_width = 0.9;
                dst.border_color = palette::with_alpha(tp.accent_primary, 150);
                dst.border_color_alt = palette::with_alpha(tp.accent_secondary, 130);
                dst.shadow_blur = 14.0;
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, dock_rect, &dst);
            });

        if let Some((idx, uv)) = pick_idx {
            ion::select_ion_gallery(idx, uv);
            if let Err(err) = lifecycle::save_desktop_ion_optics_in_dir(
                &self.prefs_dir,
                &ion::active_ion_optics_config(),
            ) {
                eprintln!("[ion-optics] save failed: {err}");
            }
            ctx.request_repaint();
        } else if let Some(uv) = step_next_uv {
            ion::step_ion_gallery(1, uv);
            if let Err(err) = lifecycle::save_desktop_ion_optics_in_dir(
                &self.prefs_dir,
                &ion::active_ion_optics_config(),
            ) {
                eprintln!("[ion-optics] save failed: {err}");
            }
            ctx.request_repaint();
        } else if enter_pure {
            self.pure_wallpaper_mode = true;
            ctx.request_repaint();
        }
    }

    /// ✦ 纯赏壁纸模式右下角极简半透明恢复胶囊（按 Esc 或点击立即恢复原画面）。
    pub(crate) fn render_pure_wallpaper_exit_pill(&mut self, ctx: &egui::Context) {
        if !self.pure_wallpaper_mode {
            return;
        }
        let tp = active_palette();
        let mut exit_clicked = false;

        egui::Area::new(Id::new("pure_wallpaper_exit_capsule"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -18.0))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(14, 7))
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (star_r, _) =
                                ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            paint_four_star_vec(
                                ui.painter(),
                                star_r.center(),
                                5.2,
                                tp.accent_primary,
                            );
                            ui.label(
                                RichText::new("纯赏壁纸 · 按 Esc 或点击恢复")
                                    .font(FontId::proportional(11.5))
                                    .color(tp.text_primary),
                            );
                        });
                    });
                let pill_rect = inner.response.rect;
                let resp = ui.interact(
                    pill_rect,
                    Id::new("pure_wallpaper_exit_capsule_click"),
                    Sense::click(),
                );
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    exit_clicked = true;
                }
                let hovered = resp.hovered();
                let mut st = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    Some((pill_rect.height() * 0.5).clamp(12.0, 18.0)),
                    Some(palette::with_alpha(
                        tp.bg_glass_strong,
                        if hovered { 212 } else { 154 },
                    )),
                    Some(tp.accent_primary),
                    None,
                    hovered,
                    None,
                );
                st.shape = soul_gfx::ClipShape::RoundedRect {
                    radius: (pill_rect.height() * 0.5).clamp(12.0, 18.0),
                };
                enforce_sdf_archetype_optical_budget(
                    &mut st,
                    &tp,
                    soul_gfx::BlurSourceLayer::L1StageBackdrop,
                    false,
                );
                st.shimmer_strength = st.shimmer_strength.max(0.38);
                if st.blur_layer != soul_gfx::BlurSourceLayer::None {
                    st.shadow_blur = 12.0;
                }
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, pill_rect, &st);
            });

        if exit_clicked {
            self.pure_wallpaper_mode = false;
            ctx.request_repaint();
        }
    }

    /// 渲染底部十六旗舰变形状态栏：
    /// - `01 ObsidianPrism`：碳黑战术底栏 + 翡翠棱镜微标 + 等宽 `SYSTEM ONLINE` / `CORE UPTIME` + 右下 16 段斜线 `LOAD` 指示条（末段信号橙）；
    /// - `03 NeoCeladonEditorial` & `08 SunlitConservatory`：纯净宣纸/奶油纸底 + `0.65px` 乌丝栏细线 + 清爽无框文字轻触热区；
    /// - `09 AstrolabeLattice`：香槟金 0.75px 顶线 + 矢量菱形刻度；
    /// - 全主题均保留 Web 面板与 `Ctrl+K` 指令板直达入口与实时 Toast。
    pub(crate) fn render_bottom_chrome(&mut self, ctx: &egui::Context) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let is_obsidian = cur_theme == ThemeId::ObsidianPrism;
        let is_paper = matches!(
            cur_theme,
            ThemeId::NeoCeladonEditorial
                | ThemeId::SunlitConservatory
                | ThemeId::WeaveLinenDay
                | ThemeId::WeaveIndigoNight
        );
        let is_astrolabe = cur_theme == ThemeId::AstrolabeLattice;

        let mut open_web_clicked = false;
        let mut open_lingxi_clicked = false;
        let mut open_setup_wizard_clicked = false;
        let mut open_spotlight_tour_clicked = false;
        let mut open_feedback_clicked = false;
        let mut toggle_lite_mode_clicked: Option<bool> = None;
        let mut update_pill_clicked: Option<UpdatePillClick> = None;
        let lite_mode_on = self.low_power_lite_mode;
        let global_hk = self.hotkey_service.is_registered();

        let bottom_fill = if is_obsidian || is_paper {
            tp.surface_0
        } else {
            tp.bg_chrome
        };

        egui::TopBottomPanel::bottom("bottom_status")
            .exact_height(if crate::ion::active(&tp) { 31.0 } else { 26.0 })
            .frame(
                Frame::NONE
                    .fill(bottom_fill)
                    .inner_margin(Margin::symmetric(12, 2)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(12.0, 2.0));
                self.spotlight_tour.anchors.bottom_status = Some(bar_rect);
                let top_line_col = if is_paper {
                    tp.hairline
                } else if is_astrolabe {
                    palette::with_alpha(tp.accent_primary, 132)
                } else {
                    palette::with_alpha(tp.hairline, 155)
                };
                let top_line_w = if is_paper {
                    0.65_f32
                } else if is_astrolabe {
                    0.75_f32
                } else {
                    tp.border_width.max(0.5)
                };
                ui.painter().line_segment(
                    [
                        pos2(bar_rect.left(), bar_rect.top() + 0.5),
                        pos2(bar_rect.right(), bar_rect.top() + 0.5),
                    ],
                    Stroke::new(top_line_w, top_line_col),
                );

                let narrow_bar = bar_rect.width() < 1160.0;
                let compact_bar = bar_rect.width() < 920.0;
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact_bar {
                        5.0
                    } else if narrow_bar {
                        6.0
                    } else {
                        8.0
                    };

                    if is_obsidian {
                        // 01 玄曜终末战术左下状态列
                        let (pr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_emerald_prism_logo(ui.painter(), pr.center(), 6.0, tp.accent_primary);
                        let sys_txt = if compact_bar {
                            if self.online {
                                "ONLINE".to_string()
                            } else {
                                "STANDBY".to_string()
                            }
                        } else if self.online {
                            format!("SYSTEM ONLINE · STABLE v{APP_VERSION}")
                        } else {
                            format!("SYSTEM STANDBY · v{APP_VERSION}")
                        };
                        ui.label(
                            RichText::new(sys_txt)
                                .font(FontId::proportional(crate::theme::scaled_px(11.5)))
                                .color(tp.text_secondary),
                        );
                        if !narrow_bar {
                            paint_thin_vertical_sep(ui, 12.0, palette::with_alpha(tp.hairline, 125));
                            let uptime_txt = self
                                .status
                                .as_ref()
                                .and_then(|s| s.core.as_ref())
                                .and_then(|c| c.uptime_sec)
                                .map(|sec| {
                                    let h = sec / 3600;
                                    let m = (sec % 3600) / 60;
                                    let s = sec % 60;
                                    format!("CORE UPTIME: {h:02}:{m:02}:{s:02}")
                                })
                                .unwrap_or_else(|| self.lifecycle.status_label());
                            ui.label(
                                RichText::new(uptime_txt)
                                    .font(FontId::proportional(crate::theme::scaled_px(11.5)))
                                    .color(tp.text_muted),
                            );
                        }
                    } else {
                        if is_astrolabe {
                            let (dr, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                            paint_diamond_outline_vec(
                                ui.painter(),
                                dr.center(),
                                3.6,
                                tp.accent_primary,
                                0.9,
                            );
                        }
                        render_micro_badge(
                            ui,
                            Some(theme_icon_for(cur_theme)),
                            cur_theme.short_label_zh(),
                            tp.accent_primary,
                            self.elapsed,
                        );
                        if !narrow_bar {
                            render_micro_dot(ui);
                            render_micro_badge(
                                ui,
                                Some(IconKind::Layers),
                                &self.lifecycle.status_label(),
                                tp.text_secondary,
                                self.elapsed,
                            );
                            if self.lifecycle.is_spawned_by_self() {
                                render_micro_dot(ui);
                                let stop_resp = toggle_pill_switch(
                                    ui,
                                    &mut self.lifecycle.stop_on_exit,
                                    "关窗停 Core",
                                    tp.semantic_ok,
                                )
                                .on_hover_text("关闭窗口时自动停止本客户端托管启动的 Core 进程");
                                if stop_resp.changed() {
                                    let prefs_dir = lifecycle::resolve_desktop_prefs_dir(
                                        self.cfg.app_root.as_deref(),
                                    );
                                    let _ = lifecycle::save_stop_core_on_exit_pref(
                                        &prefs_dir,
                                        self.lifecycle.stop_on_exit,
                                    );
                                }
                            }
                            render_micro_dot(ui);
                            let token_ok = self.cfg.token.is_some();
                            render_micro_badge(
                                ui,
                                Some(IconKind::Lock),
                                if token_ok { "鉴权就绪" } else { "访客只读" },
                                if token_ok {
                                    tp.semantic_ok
                                } else {
                                    tp.semantic_warn
                                },
                                self.elapsed,
                            );
                        }
                    }

                    render_micro_dot(ui);
                    if render_bottom_link_pill(
                        ui,
                        IconKind::FederationMesh,
                        "Web 面板",
                        tp.accent_secondary,
                        self.elapsed,
                    )
                    .on_hover_text(format!("在系统默认浏览器中打开 {}", self.cfg.base_url))
                    .clicked()
                    {
                        open_web_clicked = true;
                    }
                    render_micro_dot(ui);
                    let hk_tip = if global_hk {
                        "全局热键 Alt+Space 已就绪：任何窗口按 Alt+Space 即可唤起灵犀命令浮层"
                    } else {
                        "应用内按 Alt+Space 或点击此处唤起灵犀极速命令浮层"
                    };
                    if render_bottom_link_pill(
                        ui,
                        IconKind::SearchEcho,
                        if compact_bar { "指令板" } else { "指令板 Ctrl+K" },
                        tp.accent_primary,
                        self.elapsed,
                    )
                    .on_hover_text(hk_tip)
                    .clicked()
                    {
                        open_lingxi_clicked = true;
                    }
                    if !compact_bar {
                        render_micro_dot(ui);
                        if render_bottom_link_pill(
                            ui,
                            IconKind::Sparkles,
                            "新手向导",
                            tp.accent_highlight,
                            self.elapsed,
                        )
                        .on_hover_text("随时打开 AgentSoul 5 步新手向导（换肤、配大模型、建记忆索引与 QQ 联动）")
                        .clicked()
                        {
                            open_setup_wizard_clicked = true;
                        }
                        render_micro_dot(ui);
                        let tour_pill_resp = render_bottom_link_pill(
                            ui,
                            IconKind::Sparkles,
                            "界面指引",
                            tp.accent_primary,
                            self.elapsed,
                        )
                        .on_hover_text("启动聚光灯交互式界面指引，快速认识各核心功能区");
                        self.spotlight_tour.anchors.bottom_tour_btn = Some(tour_pill_resp.rect);
                        if tour_pill_resp.clicked() {
                            open_spotlight_tour_clicked = true;
                        }
                        render_micro_dot(ui);
                        if render_bottom_link_pill(
                            ui,
                            IconKind::CeladonLeaf,
                            if lite_mode_on { "极简省电: 开" } else { "极简低功耗" },
                            if lite_mode_on {
                                tp.semantic_ok
                            } else if self.hardware_rec.recommend_lite_mode {
                                tp.semantic_warn
                            } else {
                                tp.accent_secondary
                            },
                            self.elapsed,
                        )
                        .on_hover_text(if lite_mode_on {
                            "纯白极简低功耗模式已开启（零活体/零壁纸/零模糊，已释放显存）\n点击一键切回华丽活体主题"
                        } else {
                            "一键开启纯白极简低功耗模式：释放 .microrig 与 2K/4K 壁纸显存、关闭粒子与模糊着色器（预计节省 > 800 MB 显存）"
                        })
                        .clicked()
                        {
                            toggle_lite_mode_clicked = Some(!lite_mode_on);
                        }
                    }

                    let parallel_tools = self
                        .chat
                        .tool_trace
                        .iter()
                        .filter(|t| t.parallel)
                        .count();
                    if parallel_tools > 0 {
                        render_micro_dot(ui);
                        render_micro_badge(
                            ui,
                            Some(IconKind::Sparkles),
                            &format!("并行工具 {parallel_tools}"),
                            tp.accent_highlight,
                            self.elapsed,
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        // 01 玄曜棱镜右下原图同款：斜线分段式负载指示条（LOAD + 16 段 45° 微斜杠，末段点亮信号橙！）
                        if is_obsidian {
                            let wm_pct = self
                                .status
                                .as_ref()
                                .and_then(|s| s.watermarks.as_ref())
                                .and_then(|w| w.lead.as_ref())
                                .and_then(|l| l.pct)
                                .map(|p| (p as f32 / 100.0).clamp(0.0, 1.0));
                            let load_ratio = wm_pct.unwrap_or_else(|| {
                                if self.online {
                                    let lat_k = self
                                        .last_latency_ms
                                        .map(|m| (m as f32 / 80.0).clamp(0.18, 0.72))
                                        .unwrap_or(0.35);
                                    (0.35 + lat_k * 0.45 + if self.chat.streaming { 0.18 } else { 0.0 })
                                        .clamp(0.25, 0.88)
                                } else {
                                    0.12
                                }
                            });
                            render_obsidian_slanted_load_meter(ui, load_ratio, &tp);
                        }

                        // v2.5 底栏常驻版本与无痛更新胶囊（v2.4.3 · 检查更新 / v2.4.3 → v2.5.0 / 更新中 42%）
                        if let Some(click) =
                            render_update_status_pill(ui, &self.update_ui, self.elapsed)
                        {
                            update_pill_clicked = Some(click);
                        }

                        // v2.6.0 底栏常驻「反馈 / 提 Issue」社区协作胶囊（窄屏 < 920pt 收进顶栏「···」避免挤裁 v4.5.0）
                        if !compact_bar {
                            let fb_col = tp.accent_secondary;
                            let fb_resp = ui.add(
                                egui::Button::new(
                                    RichText::new("反馈 / 提 Issue")
                                        .font(FontId::proportional(11.0))
                                        .color(tp.text_primary),
                                )
                                .fill(palette::mix_color(tp.surface_2, fb_col, 0.14, 215))
                                .stroke(Stroke::new(0.85_f32, palette::with_alpha(fb_col, 130)))
                                .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 8 }))
                                .min_size(vec2(96.0, 20.0)),
                            );
                            if fb_resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if fb_resp
                                .on_hover_text("一键脱敏收集诊断并提交 GitHub Issue（支持 gh CLI 与浏览器降级）")
                                .clicked()
                            {
                                open_feedback_clicked = true;
                            }
                        }


                        if let Some(toast) = &self.toast {
                            let col = if toast.ok {
                                tp.semantic_ok
                            } else {
                                tp.semantic_err
                            };
                            let kind = if toast.ok {
                                IconKind::Check
                            } else {
                                IconKind::Error
                            };
                            render_toast_pill(ui, kind, &toast.text, col, self.elapsed);
                        }
                    });
                });
            });

        if open_web_clicked {
            match open_local_url_in_browser(&self.cfg.base_url) {
                Ok(()) => {
                    self.show_toast(format!("已在默认浏览器打开 {}", self.cfg.base_url), true)
                }
                Err(e) => self.show_toast(format!("打开 Web 面板失败: {e}"), false),
            }
        }
        if open_lingxi_clicked {
            self.open_lingxi_launcher();
        }
        if open_setup_wizard_clicked {
            self.open_setup_wizard();
        }
        if open_spotlight_tour_clicked {
            self.switch_to_tab(WorkspaceTab::Chat);
            self.chat.left_rail_open = true;
            self.chat.show_archived = false;
            self.spotlight_tour.start_now();
        }
        if let Some(enable_lite) = toggle_lite_mode_clicked {
            self.set_low_power_lite_mode(ctx, enable_lite, true);
        }
        if open_feedback_clicked {
            if !self.github_feedback.open {
                soul_gfx::bump_modal_rack_focus_epoch();
            }
            self.github_feedback.open_modal();
            self.github_feedback.busy = true;
            self.api.fetch_github_status(false);
        }
        if let Some(click) = update_pill_clicked {
            match click {
                UpdatePillClick::OpenModal => {
                    self.update_ui.open_modal();
                }
                UpdatePillClick::TriggerForceCheck => {
                    let act = self.update_ui.request_force_check();
                    self.apply_update_ui_actions(ctx, vec![act]);
                    self.show_toast("正在检查最新版本…", true);
                }
            }
        }
    }

    /// 渲染迷你桌面伴随态（380×540 AlwaysOnTop）：精简顶栏 + 全尺寸 Live2D 舞台 + 一行速聊直连 Harness
    pub(crate) fn render_companion_mode_ui(&mut self, ctx: &egui::Context, dt: f32) {
        let tp = active_palette();
        let cur_theme = active_theme();
        let mut exit_companion = false;
        let mut switch_theme_to: Option<ThemeId> = None;
        let mut unlock_passthrough = false;
        let mut jump_to_chat = false;
        let mut send_msg: Option<String> = None;
        let floating_passthrough = self.is_floating_passthrough();

        // 1. 顶部精简伴随控制条
        egui::TopBottomPanel::top("companion_top_bar")
            .exact_height(40.0)
            .frame(
                Frame::NONE
                    .fill(tp.bg_chrome)
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(10.0, 6.0));
                ui.painter().line_segment(
                    [
                        pos2(bar_rect.left(), bar_rect.bottom() - 0.5),
                        pos2(bar_rect.right(), bar_rect.bottom() - 0.5),
                    ],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 145)),
                );
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (dot_r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    let status_col = if self.online {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        crate::theme::active_palette().semantic_err
                    };
                    ui.painter().circle_filled(dot_r.center(), 4.2, status_col);
                    ui.label(crate::ui_kit::bold_text(
                        cur_theme.display_name(),
                        12.5,
                        tp.text_primary,
                    ));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "展开主窗",
                            tp.accent_highlight,
                            true,
                            self.elapsed,
                        )
                        .on_hover_text("退出伴随态并恢复完整主工作台窗口")
                        .clicked()
                        {
                            exit_companion = true;
                        }
                        let t_icon = theme_icon_for(cur_theme);
                        let t_col = tp.accent_highlight;
                        if action_pill_button(ui, Some(t_icon), "", t_col, false, self.elapsed)
                            .on_hover_text(format!(
                                "一键切换至 {}",
                                cur_theme.next().display_name()
                            ))
                            .clicked()
                        {
                            switch_theme_to = Some(cur_theme.next());
                        }
                        if floating_passthrough {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Lock),
                                "解穿透",
                                crate::theme::active_palette().semantic_warn,
                                true,
                                self.elapsed,
                            )
                            .on_hover_text("解除悬浮桌宠鼠标点击穿透")
                            .clicked()
                            {
                                unlock_passthrough = true;
                            }
                        }
                    });
                });
            });

        // 2. 底部一行速聊暗玻璃条
        let latest_reply: Option<(String, bool)> =
            self.chat
                .messages
                .iter()
                .rev()
                .find_map(|entry| match entry {
                    ChatEntry::Assistant {
                        text, streaming, ..
                    } if !text.trim().is_empty() || *streaming => {
                        let clean = text.replace('\n', " ");
                        let clipped: String = clean.chars().take(46).collect();
                        let label = if clean.chars().count() > 46 {
                            format!("{clipped}...")
                        } else if clipped.trim().is_empty() {
                            "正在思考并流式回复中...".to_string()
                        } else {
                            clipped
                        };
                        Some((label, *streaming))
                    }
                    _ => None,
                });

        egui::TopBottomPanel::bottom("companion_quick_chat")
            .exact_height(92.0)
            .frame(
                Frame::NONE
                    .fill(tp.bg_chrome)
                    .inner_margin(Margin::symmetric(10, 8)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(vec2(10.0, 8.0));
                ui.painter().line_segment(
                    [
                        pos2(bar_rect.left(), bar_rect.top() + 0.5),
                        pos2(bar_rect.right(), bar_rect.top() + 0.5),
                    ],
                    Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 145)),
                );

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;

                    // 最新回复摘要（点击展开主窗对话台）
                    let (summary_text, is_stream) = latest_reply.unwrap_or_else(|| {
                        ("随时说一句话，直接对话 Harness 引擎".to_string(), false)
                    });
                    let summary_col = if is_stream {
                        tp.accent_highlight
                    } else {
                        tp.text_secondary
                    };
                    let sum_resp = ui
                        .add(
                            egui::Label::new(
                                RichText::new(summary_text).size(11.0).color(summary_col),
                            )
                            .truncate()
                            .sense(Sense::click()),
                        )
                        .on_hover_text("点击展开完整主窗并进入对话工作台");
                    if sum_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if sum_resp.clicked() {
                        jump_to_chat = true;
                    }

                    // 速聊输入框 + 发送按钮
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let input_w = (ui.available_width() - 68.0).max(120.0);
                        let resp = ui.add_sized(
                            vec2(input_w, 30.0),
                            egui::TextEdit::singleline(&mut self.companion_input)
                                .hint_text("输入速聊消息 (Enter 发送)...")
                                .margin(Margin::symmetric(10, 6)),
                        );
                        let enter_hit =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let send_clicked = action_pill_button(
                            ui,
                            Some(IconKind::Sparkles),
                            "发送",
                            tp.accent_primary,
                            true,
                            self.elapsed,
                        )
                        .clicked();

                        if enter_hit || send_clicked {
                            let clean = self.companion_input.trim().to_string();
                            if !clean.is_empty() {
                                send_msg = Some(clean);
                                self.companion_input.clear();
                            }
                        }
                    });
                });
            });

        // 3. 中央 Live2D 全舞台（带 SoulRig 60fps 骨骼活体 / 双世界立绘、流式口型与主动记忆轻语气泡）
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(tp.bg_void).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                self.floating_gl
                    .paint_drain_pending_destroy(ui.painter(), ui.max_rect());
                self.live2d_bank.ensure_loaded(ctx);
                let comp_frame_id = (ctx.cumulative_pass_nr()).max(1);
                if let Some(act) = render_live2d_stage_full(
                    ui,
                    &mut self.live2d_state,
                    &mut self.live2d_bank,
                    self.elapsed,
                    dt,
                    None,
                    Some(&mut self.soulrig),
                    Some(&mut self.stage_ctrl),
                    comp_frame_id,
                    self.online,
                    self.last_latency_ms,
                    self.chat.sessions.len(),
                ) {
                    if self.live2d_state.action != act {
                        self.live2d_state.set_action(act);
                    }
                }
            });

        if let Some(target) = switch_theme_to {
            self.apply_and_persist_theme(ctx, target);
        }
        if unlock_passthrough {
            self.unlock_floating_passthrough(ctx);
        }
        if let Some(msg) = send_msg {
            self.chat.quick_send_companion(&self.api, msg);
            self.live2d_state.set_action(Live2DAction::Think);
        }
        if jump_to_chat {
            self.toggle_companion_mode(ctx);
            self.switch_to_tab(WorkspaceTab::Chat);
        } else if exit_companion {
            self.toggle_companion_mode(ctx);
        }
    }

    /// 提案 A：灵境 ↔ 对话右翼 Live2D 共享坐标镜头推移置顶渲染层（`Order::Middle, interactable(false)`）。
    /// 复用同一套活体状态（`SoulRig` > `StageController` > `Live2DTextureBank`），0 帧黑屏、0 帧重影。
    pub(crate) fn render_hero_stage_morph_overlay(&mut self, ctx: &egui::Context, dt: f32, frame_id: u64) {
        let mode = theme::active_motion_mode();
        let alpha = self.hero_morph.overlay_alpha(mode);
        if alpha <= 0.01 {
            return;
        }
        let clip_rect = self.last_panel_rect;
        let cur_rect = self.hero_morph.rect_spring.current_rect();
        if !clip_rect.is_finite()
            || !cur_rect.is_finite()
            || cur_rect.width() < 24.0
            || cur_rect.height() < 24.0
        {
            return;
        }
        let tp = active_palette();
        self.live2d_bank.ensure_loaded(ctx);

        egui::Area::new(Id::new("hero_stage_morph_overlay"))
            .order(Order::Middle)
            .fixed_pos(clip_rect.min)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_min_size(clip_rect.size());
                ui.multiply_opacity(alpha);
                let painter = ui.painter().with_clip_rect(clip_rect);

                // 优先级 1：SoulRig 3D 骨骼活体
                let mut painted = false;
                if self.soulrig.is_render_active() {
                    painted = self.soulrig.paint_gl_pip(
                        &painter,
                        frame_id,
                        clip_rect,
                        cur_rect,
                        &self.live2d_state,
                        dt,
                    );
                }

                // 优先级 2：StageController (.microrig / .avloop / SinglePortraitMicro)
                if !painted {
                    let mut aff_input = stage::StageAffectiveInput::from_live2d(
                        frame_id.max(1),
                        dt,
                        &self.live2d_state,
                        self.chat.affective.current_state(),
                        self.chat.affective.current_modulation(),
                        self.chat.zen_mode,
                        &tp,
                        stage::BottomFeather::NONE,
                    );
                    aff_input.ambient.opacity = alpha;
                    let sway_x = self.live2d_state.body_sway.pos * 3.5;
                    let draw_rect = self.stage_ctrl.compute_grounded_draw_rect(cur_rect, sway_x);
                    let vp = stage::StageRenderViewport {
                        clip_rect,
                        draw_rect,
                        is_pip: false,
                    };
                    painted = self.stage_ctrl.paint_stage(&painter, vp, &aff_input);
                }

                // 优先级 3：Live2D 纹理贴底回退
                if !painted {
                    if let Some(tex) = self
                        .live2d_bank
                        .texture_for_action(self.live2d_state.action)
                    {
                        let sz = tex.size();
                        let contain = stage::compute_grounded_contain_rect(
                            cur_rect,
                            sz[0].max(1) as u32,
                            sz[1].max(1) as u32,
                            0.0,
                            0.0,
                        );
                        painter.image(
                            tex.id(),
                            contain,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::from_rgba_unmultiplied(
                                255,
                                255,
                                255,
                                (255.0 * alpha).round() as u8,
                            ),
                        );
                    }
                }
            });
    }

    /// 渲染全局 / 应用内 `Ctrl+K` / `Alt+Space` Command Palette（融合升级灵犀极速唤起）：
    /// - 居中 `620px` Liquid Glass 液态玻璃浮窗 + Raycast `kbd_chip` 键帽
    /// - 全键盘 `Up/Down/Enter/Tab/Esc` 模糊检索（会话 / Slash 命令 / 十六旗舰主题 / 工作台 / ECHO / 3D 动作）
    /// - 十六旗舰主题实时无闪预览，`Esc` 或点击外部无痕还原原主题
    pub(crate) fn render_lingxi_launcher_overlay(&mut self, ctx: &egui::Context) {
        let echo_hits = self
            .panels
            .echo_search_result
            .as_ref()
            .map(|r| r.results.as_slice())
            .unwrap_or(&[]);

        let pal_ctx = command_palette::PaletteContext {
            sessions: &self.chat.sessions,
            active_session_id: self.chat.selected_session_id.as_deref(),
            echo_hits,
            floating_open: self.floating_companion_open,
            companion_mode: self.companion_mode,
            inspector_open: self.chat.inspector.open,
            zen_mode: self.chat.zen_mode,
            elapsed: self.elapsed,
        };

        let out = command_palette::render_command_palette(ctx, &mut self.palette_state, &pal_ctx);

        // 四界旗舰主题无闪实时预览 / Esc 回退还原
        if let Some(preview_theme) = out.preview_theme_changed {
            apply_theme_for(ctx, preview_theme);
            self.live2d_state.sync_theme(preview_theme);
            self.live2d_bank.sync_theme(ctx, preview_theme);
            self.sync_stage_actor(preview_theme);
            ctx.request_repaint();
        }

        if let Some(cmd) = out.executed {
            match cmd {
                command_palette::PaletteCommand::SelectSession(sid) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.select_session(&self.api, sid);
                }
                command_palette::PaletteCommand::RunSlash(slash) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.execute_slash_command(&self.api, &slash);
                }
                command_palette::PaletteCommand::CommitTheme(target) => {
                    self.apply_and_persist_theme(ctx, target);
                }
                command_palette::PaletteCommand::JumpTab(tab) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(tab);
                }
                command_palette::PaletteCommand::SearchEcho(q) => {
                    self.panels.search_busy = true;
                    self.panels.search_error = None;
                    self.api.search_echo_fts(q, EchoSurface::Both, 8);
                    // 保持指令板开启，等待 ECHO 命中实时回填供方向键直达
                    self.palette_state.open = true;
                }
                command_palette::PaletteCommand::OpenEchoPtr(ptr) => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.open_echo_ptr_and_switch(ptr);
                }
                command_palette::PaletteCommand::ToggleInspector => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.inspector.toggle();
                }
                command_palette::PaletteCommand::ToggleZenMode => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.zen_mode = !self.chat.zen_mode;
                    self.chat.affective.set_zen_mode(self.chat.zen_mode);
                    if self.chat.zen_mode {
                        self.chat.left_rail_open = false;
                        self.chat.inspector.open = false;
                        self.show_toast("已进入 Zen 静谧阅读模式（Ctrl+K 可随时退出）", true);
                    } else {
                        self.chat.left_rail_open = true;
                        self.show_toast("已退出 Zen 静谧模式", true);
                    }
                }
                command_palette::PaletteCommand::ToggleFloatingCompanion => {
                    self.toggle_floating_companion(ctx);
                }
                command_palette::PaletteCommand::ToggleMiniCompanion => {
                    self.toggle_companion_mode(ctx);
                }
                command_palette::PaletteCommand::NewChat => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.switch_to_tab(WorkspaceTab::Chat);
                    self.chat.trigger_new_session(&self.api);
                }
                command_palette::PaletteCommand::OpenThemeCenter => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.open_theme_center();
                }
                command_palette::PaletteCommand::OpenSoulArk => {
                    if self.companion_mode {
                        self.toggle_companion_mode(ctx);
                    }
                    self.settings.sub_tab = SettingsSubTab::SoulArk;
                    self.switch_to_tab(WorkspaceTab::Settings);
                }
                command_palette::PaletteCommand::SyncTelemetry => {
                    self.refresh_active_page(true);
                    self.show_toast("已通过灵犀指令板刷新当前页面", true);
                }
                command_palette::PaletteCommand::CheckUpdate => {
                    let act = self.update_ui.request_force_check();
                    self.apply_update_ui_actions(ctx, vec![act]);
                    self.show_toast("正在检查最新版本…", true);
                }
                command_palette::PaletteCommand::RestartApp => {
                    self.request_app_restart(ctx);
                }
                command_palette::PaletteCommand::PlayMotion(mid) => {
                    if self.soulrig.play_motion(mid) {
                        let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                        self.live2d_state.speak(format!("为你演示「{lbl}」！"), 3.0);
                        self.show_toast(format!("已触发 3D 动作：{lbl}"), true);
                    }
                }
            }
        }
    }
}
