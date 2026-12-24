#[allow(unused_imports)]
use crate::*;
impl crate::AgentSoulApp {
    /// 压轴大招：Cinema Rack Focus 双光轨内核诊断总览弹窗（1:1 对标 `ui_page_01_obsidian_kernel_modal`）：
    /// - 全屏背景走 `soul_gfx::paint_rack_focus_backdrop`（L2 一次性景深模糊快照 + 电影暗角）；
    /// - 主窗 `600×456` 走 `soul_gfx::paint_sdf_surface_into_slot`（01 玄曜启用红↔翡翠青双光轨 45° 斜切外框！）；
    /// - 5 大内核真实子系统遥测色柱行 + `EXT-01 // MOONLIGHT GOVERNOR & CORE` + 底部主题变形操作键。
    pub(crate) fn render_kernel_diagnostics_modal(&mut self, ctx: &egui::Context) {
        let pop_t = ui_motion::animate_bool(
            ctx,
            Id::new("kernel_diag_modal_pop"),
            self.kernel_diag_open,
            if self.kernel_diag_open { 0.17 } else { 0.12 },
        );
        if !self.kernel_diag_open && pop_t <= 0.01 {
            return;
        }
        let ion_focus = ion::is_focus_solid_canvas(self.effective_ion_window_mode());
        let (modal_opacity, modal_scale, modal_dy) =
            ui_kit::modal_pop_anim_capped(pop_t, 0.0, ion_focus || !self.online);
        let tp = active_palette();
        let cur_theme = active_theme();
        let screen = ctx.screen_rect();
        let base_w = 600.0_f32.min((screen.width() - 36.0).max(340.0));
        let modal_w = (base_w * modal_scale).max(320.0);
        let fscale = theme::font_scale();

        // 实时评估 5 大内核子系统真实遥测状态
        let vital_lvl = self
            .status
            .as_ref()
            .and_then(|s| s.layers.get("vital"))
            .and_then(|l| l.level.as_deref());
        let autonomy_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if vital_lvl == Some("warn") {
            (true, "WARN", tp.semantic_warn)
        } else if vital_lvl == Some("error") {
            (false, "ERROR", tp.semantic_err)
        } else {
            (true, "ONLINE", tp.semantic_ok)
        };
        let uptime_note = self
            .status
            .as_ref()
            .and_then(|s| s.core.as_ref())
            .and_then(|c| c.uptime_sec)
            .map(format_uptime)
            .unwrap_or_else(|| "实时心跳守望".to_string());

        let llm_ok = self
            .health
            .as_ref()
            .and_then(|h| h.llm_usable.or(h.llm_ready))
            .unwrap_or(self.online);
        let router_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if llm_ok {
            (true, "ONLINE", tp.semantic_ok)
        } else {
            (false, "WARN", tp.semantic_warn)
        };
        let model_note = self
            .health
            .as_ref()
            .and_then(|h| h.model.as_deref())
            .filter(|s| !s.trim().is_empty())
            .map(|m| {
                if let Some(cache) = self.chat.sampled_cache_snapshot() {
                    let hit = cache.cache_hit_ratio.unwrap_or(cache.prefix_match_ratio) * 100.0;
                    format!("{m} · 缓存 {hit:.0}%")
                } else {
                    m.to_string()
                }
            })
            .unwrap_or_else(|| "模型路由待配置".to_string());

        let kernel_h = self.health.as_ref().and_then(|h| h.kernel.as_ref());
        let echo_ready = kernel_h.is_some_and(|k| k.ready);
        let echo_building = kernel_h.and_then(|k| k.building) == Some(true);
        let echo_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if echo_ready {
            (true, "ONLINE", tp.semantic_ok)
        } else if echo_building {
            (true, "SYNC", tp.semantic_warn)
        } else {
            (false, "WARN", tp.semantic_warn)
        };
        let ledger_cnt = self.extract_ledger_total().unwrap_or(0);
        let echo_note = match (kernel_h.and_then(|k| k.rows), ledger_cnt) {
            (Some(rows), l) if l > 0 => format!("FTS5 {rows} 行 · 《墨》{l} 条"),
            (Some(rows), _) => format!("FTS5 {rows} 行"),
            (None, l) if l > 0 => format!("《墨》{l} 条"),
            _ => "SQLite 图记忆".to_string(),
        };

        let aurabot_ok = self
            .health
            .as_ref()
            .and_then(|h| h.aurabot.as_ref())
            .and_then(|a| a.ready)
            .unwrap_or(self.online);
        let sensors_state = if !self.online {
            (false, "OFFLINE", tp.semantic_err)
        } else if aurabot_ok {
            (true, "ONLINE", tp.semantic_ok)
        } else {
            (true, "STANDBY", tp.semantic_warn)
        };
        let sensors_note = if self.soulrig.is_voice_playing() {
            "语音对口型活跃中".to_string()
        } else if let Some(ctrl) = self.health.as_ref().and_then(|h| h.control.as_ref()) {
            format!("宿主控制 {} · 声画通道就绪", ctrl.host_count)
        } else {
            "视觉听觉与语音通道".to_string()
        };

        let stage_gl_ok = soul_gfx::is_gl_available() || self.stage_ctrl.active_kind().is_some();
        let stage_state = if stage_gl_ok {
            (true, "ONLINE", tp.semantic_ok)
        } else {
            (false, "FALLBACK", tp.semantic_warn)
        };
        let stage_note = self
            .stage_ctrl
            .active_kind()
            .map(|k| format!("{} · OpenGL 3.3", k.label_zh()))
            .unwrap_or_else(|| "OpenGL 3.3 活体舞台".to_string());

        let subsystems: [(&str, Color32, &str, (bool, &str, Color32)); 5] = [
            (
                "01 // AUTONOMY",
                tp.accent_warm,
                &uptime_note,
                autonomy_state,
            ),
            (
                "02 // BRAIN ROUTER",
                tp.accent_primary,
                &model_note,
                router_state,
            ),
            (
                "03 // ECHO MEMORY",
                tp.accent_secondary,
                &echo_note,
                echo_state,
            ),
            (
                "04 // SENSORS & VOICE",
                tp.semantic_ok,
                &sensors_note,
                sensors_state,
            ),
            (
                "05 // LIVE STAGE",
                tp.semantic_info,
                &stage_note,
                stage_state,
            ),
        ];
        let ok_count = subsystems
            .iter()
            .filter(|(_, _, _, (ok, _, _))| *ok)
            .count();
        let latency_badge = match (self.online, self.last_latency_ms) {
            (true, Some(ms)) => format!("{ok_count}/5 IN-SYNC · {ms}MS"),
            (true, None) => format!("{ok_count}/5 IN-SYNC · LIVE"),
            (false, _) => format!("{ok_count}/5 OFFLINE · --MS"),
        };
        let badge_col = if !self.online {
            tp.semantic_err
        } else if ok_count == 5 {
            tp.semantic_ok
        } else {
            tp.semantic_warn
        };

        let mut close_clicked = false;
        let mut refresh_clicked = false;
        let mut open_powertools_clicked = false;
        let mut restart_core_clicked = false;

        // 1. L2 Cinema Rack Focus 渐进景深模糊暗角背景（点击外部空白即收起）
        egui::Area::new(Id::new("kernel_diag_rack_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(self.kernel_diag_open)
            .show(ctx, |ui| {
                let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
                if resp.clicked() && self.kernel_diag_open {
                    close_clicked = true;
                }
            });

        // 2. 中央双光轨内核诊断主窗（接入 ModalPop 弹簧与全主题对比度自适应）
        let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
        egui::Area::new(Id::new("kernel_diag_main_modal"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -6.0 + modal_dy))
            .interactable(self.kernel_diag_open)
            .show(ctx, |ui| {
                ui.multiply_opacity(modal_opacity);
                ui.set_width(modal_w);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(22, 18))
                    .show(ui, |ui| {
                        ui.set_width((modal_w - 44.0).max(260.0));

                        // ── 顶部标题行：双斜杠标 + SYS // KERNEL POWER DIAGNOSTICS + 右侧 × 关窗键 ──
                        ui.horizontal(|ui| {
                            let slash_col = if cur_theme == ThemeId::ObsidianPrism || tp.is_light {
                                tp.seal_red
                            } else {
                                tp.accent_primary
                            };
                            let (sl_r, _) =
                                ui.allocate_exact_size(vec2(22.0, 18.0), Sense::hover());
                            paint_dual_slash_badge(ui.painter(), sl_r, slash_col);
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("SYS // KERNEL POWER DIAGNOSTICS")
                                    .font(FontId::new(
                                        theme::scaled_px(15.5),
                                        theme::bold_family_for(ctx),
                                    ))
                                    .color(tp.text_primary)
                                    .extra_letter_spacing(0.8),
                            );

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (xr, xresp) =
                                    ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                                if xresp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                    ui.painter().rect_filled(
                                        xr,
                                        CornerRadius::same(4),
                                        palette::with_alpha(tp.semantic_err, 42),
                                    );
                                }
                                let xc = xr.center();
                                let d = 5.5_f32;
                                let xcol = if xresp.hovered() {
                                    tp.semantic_err
                                } else {
                                    tp.text_secondary
                                };
                                ui.painter().line_segment(
                                    [pos2(xc.x - d, xc.y - d), pos2(xc.x + d, xc.y + d)],
                                    Stroke::new(1.5_f32, xcol),
                                );
                                ui.painter().line_segment(
                                    [pos2(xc.x + d, xc.y - d), pos2(xc.x - d, xc.y + d)],
                                    Stroke::new(1.5_f32, xcol),
                                );
                                if xresp.on_hover_text("关闭诊断窗口 (Esc)").clicked() {
                                    close_clicked = true;
                                }
                            });
                        });

                        ui.add_space(10.0);

                        // ── 次行状态徽章：5/5 IN-SYNC · 9MS ──
                        ui.horizontal(|ui| {
                            let b_galley = ui.painter().layout_no_wrap(
                                latency_badge.clone(),
                                FontId::monospace(theme::scaled_px(12.0)),
                                badge_col,
                            );
                            let bw = (28.0 + b_galley.size().x + 16.0).ceil();
                            let bh = (b_galley.size().y + 12.0).max(28.0 * fscale).ceil();
                            let (br, _) = ui.allocate_exact_size(vec2(bw, bh), Sense::hover());
                            let b_fill = palette::mix_color(
                                tp.surface_1,
                                badge_col,
                                if tp.is_light { 0.08 } else { 0.14 },
                                if tp.is_light { 242 } else { 216 },
                            );
                            let mut bst = soul_gfx::SdfSurfaceStyle::from_theme(
                                &tp,
                                None,
                                Some(b_fill),
                                Some(badge_col),
                                None,
                                false,
                                None,
                            );
                            bst.border_color = palette::with_alpha(badge_col, 210);
                            bst.border_width = 1.1;
                            bst.shadow_blur = 0.0;
                            bst.shadow_color = Color32::TRANSPARENT;
                            bst.refraction_strength = 0.0;
                            bst.blur_layer = soul_gfx::BlurSourceLayer::None;
                            soul_gfx::paint_sdf_surface(ui.painter(), br, &bst);

                            let dc = pos2(br.left() + 14.0, br.center().y);
                            let pulse = ui_motion::motion_pulse(self.elapsed as f64, 3.0);
                            paint_radial_glow(ui.painter(), dc, 7.5 + pulse * 2.0, badge_col, 92);
                            ui.painter().circle_filled(dc, 3.8, badge_col);
                            ui.painter().galley(
                                pos2(br.left() + 25.0, br.center().y - b_galley.size().y * 0.5),
                                b_galley,
                                if tp.is_light {
                                    tp.text_primary
                                } else {
                                    badge_col
                                },
                            );

                            if cur_theme == ThemeId::ObsidianPrism {
                                ui.add_space(6.0);
                                let (deco_r, _) =
                                    ui.allocate_exact_size(vec2(34.0, 22.0), Sense::hover());
                                paint_obsidian_tactical_ticks(
                                    ui.painter(),
                                    deco_r,
                                    palette::with_alpha(badge_col, 130),
                                );
                            }
                        });

                        ui.add_space(12.0);

                        // ── 中部 5 大内核子系统真实遥测行（行高随 font_scale 自适应防 1.30x 截断） ──
                        let row_h = (36.0 * fscale).clamp(32.0, 48.0);
                        for (idx, (title, bar_col, note, (is_ok, status_txt, status_col))) in
                            subsystems.iter().enumerate()
                        {
                            let row_w = ui.available_width();
                            let (rr, _) =
                                ui.allocate_exact_size(vec2(row_w, row_h), Sense::hover());
                            let p = ui.painter();
                            let row_bg = if idx % 2 == 0 {
                                palette::with_alpha(
                                    tp.surface_1,
                                    if tp.is_light { 215 } else { 158 },
                                )
                            } else {
                                palette::with_alpha(
                                    tp.surface_2,
                                    if tp.is_light { 188 } else { 132 },
                                )
                            };
                            p.rect_filled(rr, CornerRadius::same(tp.badge_radius()), row_bg);
                            // 左侧 4px 高亮语义色柱（顶部微斜切感）
                            let bar_r = Rect::from_min_max(
                                pos2(rr.left() + 2.0, rr.top() + 4.0),
                                pos2(rr.left() + 6.0, rr.bottom() - 4.0),
                            );
                            p.rect_filled(bar_r, CornerRadius::same(1), *bar_col);
                            // 底部极细分隔线
                            p.line_segment(
                                [
                                    pos2(rr.left() + 12.0, rr.bottom() - 0.5),
                                    pos2(rr.right() - 8.0, rr.bottom() - 0.5),
                                ],
                                Stroke::new(0.7_f32, palette::with_alpha(tp.hairline, 115)),
                            );

                            p.text(
                                pos2(rr.left() + 18.0, rr.center().y),
                                Align2::LEFT_CENTER,
                                *title,
                                FontId::monospace(theme::scaled_px(12.5)),
                                tp.text_primary,
                            );

                            let note_clipped: String = note.chars().take(24).collect();
                            p.text(
                                pos2(rr.right() - 96.0, rr.center().y),
                                Align2::RIGHT_CENTER,
                                note_clipped,
                                FontId::proportional(theme::scaled_px(11.0)),
                                tp.text_muted,
                            );

                            let dot_c = pos2(rr.right() - 74.0, rr.center().y);
                            if *is_ok {
                                let ph = ui_motion::motion_pulse(
                                    self.elapsed as f64 + idx as f64 * 0.27,
                                    2.6,
                                );
                                paint_radial_glow(p, dot_c, 6.2 + ph * 1.6, *status_col, 86);
                            }
                            p.circle_filled(dot_c, 3.6, *status_col);
                            p.text(
                                pos2(rr.right() - 63.0, rr.center().y),
                                Align2::LEFT_CENTER,
                                *status_txt,
                                FontId::monospace(theme::scaled_px(11.5)),
                                *status_col,
                            );
                            ui.add_space(4.0);
                        }

                        ui.add_space(6.0);
                        // 细分隔线
                        let sep_y = ui.cursor().min.y;
                        ui.painter().line_segment(
                            [
                                pos2(ui.max_rect().left(), sep_y),
                                pos2(ui.max_rect().right(), sep_y),
                            ],
                            Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 175)),
                        );
                        ui.add_space(8.0);

                        // ── 扩展在轨行：EXT-01 // MOONLIGHT GOVERNOR & CORE（全主题语义色柱） ──
                        let ext_w = ui.available_width();
                        let ext_h = (40.0 * fscale).clamp(38.0, 54.0);
                        let (ext_r, ext_resp) =
                            ui.allocate_exact_size(vec2(ext_w, ext_h), Sense::click());
                        if ext_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        {
                            let p = ui.painter();
                            let ext_bg = if ext_resp.hovered() {
                                palette::mix_color(
                                    tp.surface_2,
                                    tp.accent_secondary,
                                    0.12,
                                    if tp.is_light { 235 } else { 192 },
                                )
                            } else {
                                palette::with_alpha(
                                    tp.surface_1,
                                    if tp.is_light { 218 } else { 165 },
                                )
                            };
                            p.rect_filled(ext_r, CornerRadius::same(tp.badge_radius()), ext_bg);
                            let bar_top = Rect::from_min_max(
                                pos2(ext_r.left() + 2.0, ext_r.top() + 5.0),
                                pos2(ext_r.left() + 6.0, ext_r.center().y),
                            );
                            let bar_bot = Rect::from_min_max(
                                pos2(ext_r.left() + 2.0, ext_r.center().y),
                                pos2(ext_r.left() + 6.0, ext_r.bottom() - 5.0),
                            );
                            p.rect_filled(bar_top, CornerRadius::ZERO, tp.accent_secondary);
                            p.rect_filled(bar_bot, CornerRadius::ZERO, tp.semantic_info);

                            p.text(
                                pos2(ext_r.left() + 18.0, ext_r.top() + ext_h * 0.30),
                                Align2::LEFT_CENTER,
                                "EXT-01 // MOONLIGHT GOVERNOR & CORE",
                                FontId::monospace(theme::scaled_px(12.0)),
                                tp.text_primary,
                            );
                            let gov_sub = format!(
                                "{} · 会话 {} · 点击开启 Powertools 仪表盘",
                                self.lifecycle.status_label(),
                                self.chat.sessions.len()
                            );
                            p.text(
                                pos2(ext_r.left() + 18.0, ext_r.bottom() - ext_h * 0.27),
                                Align2::LEFT_CENTER,
                                gov_sub,
                                FontId::proportional(theme::scaled_px(11.0)),
                                tp.text_muted,
                            );

                            let ext_dot_col = if self.online {
                                tp.accent_secondary
                            } else {
                                tp.semantic_warn
                            };
                            let edc = pos2(ext_r.right() - 74.0, ext_r.center().y);
                            paint_radial_glow(p, edc, 7.0, ext_dot_col, 88);
                            p.circle_filled(edc, 3.8, ext_dot_col);
                            p.text(
                                pos2(ext_r.right() - 63.0, ext_r.center().y),
                                Align2::LEFT_CENTER,
                                if self.online { "ONLINE" } else { "STANDBY" },
                                FontId::monospace(theme::scaled_px(11.5)),
                                ext_dot_col,
                            );
                        }
                        if ext_resp.clicked() {
                            open_powertools_clicked = true;
                        }

                        ui.add_space(16.0);

                        // ── 底部主题变形操作按钮行：关闭 / 刷新遥测 / 完整仪表盘 / 高亮警示 重启 Core ──
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let avail = ui.available_width();
                            let w_close = 84.0_f32;
                            let w_refresh = 104.0_f32;
                            let w_dash = 114.0_f32;
                            let w_restart =
                                (avail - w_close - w_refresh - w_dash - 30.0).max(126.0);
                            let h_btn = 34.0_f32;

                            if render_kernel_modal_action_btn(
                                ui,
                                "关闭",
                                None,
                                vec2(w_close, h_btn),
                                ControlRole::Standard,
                                tp.text_secondary,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                close_clicked = true;
                            }

                            if render_kernel_modal_action_btn(
                                ui,
                                "刷新遥测",
                                Some(IconKind::RefreshSync),
                                vec2(w_refresh, h_btn),
                                ControlRole::Standard,
                                tp.accent_secondary,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                refresh_clicked = true;
                            }

                            if render_kernel_modal_action_btn(
                                ui,
                                "完整仪表盘",
                                Some(IconKind::VitalPulse),
                                vec2(w_dash, h_btn),
                                ControlRole::PrimaryCta,
                                tp.accent_primary,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                open_powertools_clicked = true;
                            }

                            if render_kernel_modal_action_btn(
                                ui,
                                "重启 Core",
                                Some(IconKind::RefreshSync),
                                vec2(w_restart, h_btn),
                                ControlRole::DangerCta,
                                tp.seal_red,
                                self.elapsed,
                            )
                            .clicked()
                            {
                                restart_core_clicked = true;
                            }
                        });
                    });

                let modal_rect = inner.response.rect;
                let hover_pos = mouse_pos.filter(|&m| modal_rect.expand(56.0).contains(m));
                let modal_fill = if ion_focus || self.low_power_lite_mode {
                    tp.bg_glass_strong
                } else {
                    palette::with_alpha(tp.bg_glass_strong, if tp.is_light { 228 } else { 206 })
                };
                let mut modal_style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(modal_fill),
                    Some(tp.accent_primary),
                    None,
                    !ion_focus && !self.low_power_lite_mode,
                    hover_pos,
                );
                enforce_sdf_archetype_optical_budget(
                    &mut modal_style,
                    &tp,
                    soul_gfx::BlurSourceLayer::L2ModalRackFocus,
                    ion_focus || self.low_power_lite_mode,
                );
                if modal_style.blur_layer != soul_gfx::BlurSourceLayer::None {
                    modal_style.shimmer_strength = modal_style.shimmer_strength.max(0.42);
                }
                modal_style.border_width = if cur_theme == ThemeId::ObsidianPrism && !tp.is_light {
                    1.65
                } else {
                    tp.border_width.max(1.0)
                };

                // 按十六旗舰主题与当前色板极性配置双光轨（形状语法唯一来源：仅当 tp.use_chamfer 为真时切角，严禁按 ThemeId 硬编码）
                if !tp.is_light {
                    if tp.use_chamfer {
                        modal_style.shape = soul_gfx::ClipShape::Chamfer45 {
                            corners: if cur_theme == ThemeId::ObsidianPrism {
                                [14.0, 14.0, 14.0, 14.0]
                            } else {
                                [0.0, 14.0, 0.0, 14.0]
                            },
                        };
                    }
                    match cur_theme {
                        ThemeId::ObsidianPrism => {
                            modal_style.border_color = tp.accent_primary;
                            modal_style = modal_style.with_dual_rail(tp.seal_red, 0.85);
                        }
                        ThemeId::SpatialAstralStudy | ThemeId::IonTide => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.42);
                        }
                        ThemeId::AbyssalBiolume => {
                            modal_style = modal_style.with_dual_rail(tp.accent_warm, 0.42);
                        }
                        ThemeId::AstrolabeLattice => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.38);
                        }
                        ThemeId::GoldenDuskStudy => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.40);
                        }
                        ThemeId::GeminiStarcat => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.52);
                        }
                        ThemeId::P3rReload => {
                            modal_style.border_color = tp.surface_layer_stroke(2);
                            modal_style = modal_style.with_dual_rail(tp.seal_red, 0.72);
                        }
                        ThemeId::HorizonVoid => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.48);
                        }
                        ThemeId::EndfieldIndustrial => {
                            modal_style.border_color = tp.border_glass;
                            modal_style.border_width = 1.15;
                            modal_style.blur_layer = soul_gfx::BlurSourceLayer::None;
                        }
                        ThemeId::WeaveIndigoNight => {
                            modal_style = modal_style.with_dual_rail(tp.accent_secondary, 0.36);
                        }
                        ThemeId::NeoCeladonEditorial
                        | ThemeId::SunlitConservatory
                        | ThemeId::HorizonPorcelain
                        | ThemeId::TideLetterR2
                        | ThemeId::WeaveLinenDay => {}
                    }
                }

                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    bg_slot,
                    modal_rect,
                    &modal_style,
                );
            });

        if close_clicked {
            self.kernel_diag_open = false;
        }
        if refresh_clicked {
            self.sync_realtime_now();
            self.show_toast("已刷新 5 大内核子系统实时遥测", true);
        }
        if open_powertools_clicked {
            self.kernel_diag_open = false;
            if !self.powertools.dashboard_open() {
                self.powertools.toggle_dashboard();
            }
        }
        if restart_core_clicked {
            self.restart_or_probe_core();
        }
    }

    /// 渲染居中 Cinema Rack Focus 六层详情模态窗（彻底取代旧右侧空黑框抽屉，高度紧凑自适应）
    pub(crate) fn render_focused_layer_modal(&mut self, ctx: &egui::Context, stage_rect: Rect) {
        let pop_t = self.spring_pool.get_or("focused_layer_pop", 0.0);
        if pop_t <= 0.015 && self.focused_dim.is_none() {
            return;
        }
        let Some(dim) = self.focused_dim.or(self.last_drawer_dim) else {
            return;
        };
        let (modal_opacity, modal_scale, modal_dy) = ui_kit::modal_pop_anim_values(pop_t);

        let tp = active_palette();
        let screen = ctx.screen_rect();
        let base_w = (screen.width() * 0.72)
            .clamp(480.0, 740.0)
            .min((screen.width() - 32.0).max(320.0));
        let modal_w = (base_w * modal_scale).max(300.0);
        let content_w = (modal_w - 32.0).max(240.0);
        let max_scroll_h = (stage_rect.height() * 0.42).clamp(150.0, 320.0);

        let accent = dim.themed_color(active_theme());
        let layer_opt: Option<StatusLayer> = self
            .status
            .as_ref()
            .and_then(|s| s.layers.get(dim.key()))
            .cloned();
        let (health_ratio, health_val_txt, level_label, level_col) =
            compute_layer_health(self.online, layer_opt.as_ref());

        let mut close_clicked = false;
        let mut enter_clicked = false;

        // 1. L2 Cinema Rack Focus 渐进景深暗角背景（点击外部空白即收起返回总览）
        egui::Area::new(Id::new("soul_layer_modal_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(self.focused_dim.is_some())
            .show(ctx, |ui| {
                let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
                if resp.clicked() && self.focused_dim.is_some() {
                    close_clicked = true;
                }
            });

        // 2. 居中紧凑高定 SDF 详情卡片（接入 ModalPop 弹簧入场/退场）
        let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
        egui::Area::new(Id::new("soul_layer_detail_modal"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -14.0 + modal_dy))
            .constrain_to(screen)
            .interactable(self.focused_dim.is_some())
            .show(ctx, |ui| {
                ui.multiply_opacity(modal_opacity);
                ui.set_min_width(modal_w);
                ui.set_max_width(modal_w);
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE.inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.set_min_width(content_w);
                    ui.set_max_width(content_w);

                    // 顶部标题行 + 高清徽章 + 关闭按钮
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                        ui.painter().circle_filled(
                            ic_r.center(),
                            13.5,
                            palette::with_alpha(accent, 34),
                        );
                        ui.painter().circle_stroke(
                            ic_r.center(),
                            13.5,
                            Stroke::new(1.0_f32, palette::with_alpha(accent, 130)),
                        );
                        let dim_icon = dimension_icon(dim);
                        let drew_badge = dim_icon.canonical_badge_id().is_some_and(|bid| {
                            ui_assets::paint_context_atlas_badge(
                                ui.ctx(),
                                ui.painter(),
                                ic_r.shrink(3.5),
                                bid,
                                4.0,
                                Color32::WHITE,
                            )
                        });
                        if !drew_badge {
                            paint_icon(
                                ui.painter(),
                                ic_r.center(),
                                14.5,
                                dim_icon,
                                accent,
                                self.elapsed,
                            );
                        }

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(crate::ui_kit::bold_text(
                                dim.short_zh(),
                                15.0,
                                tp.text_primary,
                            ));
                            ui.label(RichText::new(dim.label()).size(11.0).color(tp.text_muted));
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "",
                                tp.text_secondary,
                                false,
                                self.elapsed,
                            )
                            .on_hover_text("收起详情回到总览 (Esc)")
                            .clicked()
                            {
                                close_clicked = true;
                            }
                            render_kbd_chip(ui, "Esc");
                        });
                    });

                    ui.add_space(10.0);

                    // 健康度环形仪表 + 状态摘要卡片
                    let summary_slot = ui.painter().add(Shape::Noop);
                    let summary_resp = Frame::NONE.inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (ring_r, _) =
                                ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                            paint_metric_ring(
                                ui.painter(),
                                ring_r.center(),
                                30.0,
                                health_ratio,
                                level_col,
                                5.0,
                                "健康度",
                                &health_val_txt,
                            );
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                status_beacon(
                                    ui,
                                    level_label,
                                    level_col,
                                    self.online
                                        && level_col == crate::theme::active_palette().semantic_ok,
                                    self.elapsed,
                                );
                                let ms_text = layer_opt
                                    .as_ref()
                                    .and_then(|l| l.ms)
                                    .or(self.last_latency_ms)
                                    .map(|m| format!("采样耗时: {m} ms"))
                                    .unwrap_or_else(|| "采样耗时: 等待遥测".to_string());
                                ui.label(
                                    RichText::new(ms_text).size(11.0).color(tp.text_secondary),
                                );
                                let note = layer_opt
                                    .as_ref()
                                    .and_then(|l| l.note.as_deref().or(l.title.as_deref()))
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(dimension_summary_hint(dim));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(note).size(11.0).color(tp.text_muted),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                    });
                    paint_glass_panel_into_slot(
                        ui.painter(),
                        summary_slot,
                        summary_resp.response.rect,
                        12.0,
                        palette::mix_color(tp.bg_card, accent, 0.06, 214),
                        accent,
                        false,
                    );

                    // 真实延迟微折线图
                    if self.latency_history.len() >= 2 {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Core 往返延迟曲线")
                                    .size(11.0)
                                    .color(tp.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(ms) = self.last_latency_ms {
                                    ui.label(crate::ui_kit::bold_text(
                                        format!("{ms} ms"),
                                        11.0,
                                        accent,
                                    ));
                                }
                            });
                        });
                        let (sp_rect, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                        paint_sparkline(ui.painter(), sp_rect, &self.latency_history, accent);
                    }

                    ui.add_space(10.0);

                    // 真实层指标明细（强制 max_width 护栏，杜绝超长文本撑爆居中弹窗导致黑屏）
                    ScrollArea::vertical()
                        .id_salt(("modal_layer_metrics", dim.key()))
                        .max_width(content_w)
                        .max_height(max_scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(content_w);
                            ui.spacing_mut().item_spacing.y = 6.0;
                            let mut row_idx = 0usize;
                            if let Some(layer) = &layer_opt {
                                for item in &layer.items {
                                    render_drawer_metric_row(
                                        ui,
                                        row_idx,
                                        &item.label,
                                        &item.display_value(),
                                        item.sub.as_deref().or(item.why.as_deref()),
                                        if item.na {
                                            crate::theme::active_palette().semantic_warn
                                        } else {
                                            tp.text_primary
                                        },
                                        accent,
                                    );
                                    row_idx += 1;
                                }
                            }

                            let extra_rows = self.build_dimension_extra_rows(dim);
                            for (k, v, sub) in extra_rows {
                                render_drawer_metric_row(
                                    ui,
                                    row_idx,
                                    &k,
                                    &v,
                                    sub.as_deref(),
                                    accent,
                                    accent,
                                );
                                row_idx += 1;
                            }

                            if row_idx == 0 && !self.online {
                                ui.label(
                                    RichText::new("Core 当前离线，等待连接后自动同步真实指标。")
                                        .size(11.0)
                                        .color(tp.text_muted),
                                );
                            }
                        });

                    ui.add_space(8.0);
                    let sep_y = ui.cursor().min.y;
                    paint_fading_hairline(
                        ui.painter(),
                        ui.max_rect().left() + 4.0,
                        ui.max_rect().right() - 4.0,
                        sep_y,
                        1.0,
                        palette::mix_color(tp.border_glass, accent, 0.35, 118),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            "进入工作台",
                            accent,
                            true,
                            self.elapsed,
                        )
                        .clicked()
                        {
                            enter_clicked = true;
                        }
                        if action_pill_button(
                            ui,
                            None,
                            "返回灵境",
                            tp.text_secondary,
                            false,
                            self.elapsed,
                        )
                        .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });

                let modal_rect = inner.response.rect;
                let hover_pos = mouse_pos.filter(|&m| modal_rect.expand(56.0).contains(m));
                let mut modal_style = soul_gfx::SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    None,
                    Some(accent),
                    Some(accent),
                    true,
                    hover_pos,
                );
                modal_style.refraction_strength = 0.0;
                modal_style.blur_layer = soul_gfx::BlurSourceLayer::None;
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    bg_slot,
                    modal_rect,
                    &modal_style,
                );
            });

        if close_clicked {
            self.set_focused_dim(None);
        }
        if enter_clicked {
            self.enter_dimension_workspace(dim);
        }
    }

    pub(crate) fn build_dimension_extra_rows(
        &self,
        dim: GalaxyDimension,
    ) -> Vec<(String, String, Option<String>)> {
        let mut rows = Vec::new();
        let h = self.health.as_ref();
        match dim {
            GalaxyDimension::Echo => {
                if let Some(k) = h.and_then(|x| x.kernel.as_ref()) {
                    let err_opt = k
                        .last_error
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let state_str = if k.building == Some(true) {
                        "构建索引中…".to_string()
                    } else if k.built == Some(false) {
                        "未完成建库".to_string()
                    } else if k.ready {
                        if err_opt.is_some() {
                            "就绪 (有异常)".to_string()
                        } else {
                            "就绪".to_string()
                        }
                    } else if err_opt.is_some() {
                        "异常未就绪".to_string()
                    } else {
                        "未就绪".to_string()
                    };
                    let detail = match (k.rows, err_opt) {
                        (Some(r), Some(err)) => {
                            let brief: String = err.chars().take(24).collect();
                            let suffix = if err.chars().count() > 24 { "..." } else { "" };
                            Some(format!("索引 {r} 行 · {brief}{suffix}"))
                        }
                        (Some(r), None) => Some(format!("索引 {r} 行")),
                        (None, Some(err)) => {
                            let brief: String = err.chars().take(28).collect();
                            let suffix = if err.chars().count() > 28 { "..." } else { "" };
                            Some(format!("{brief}{suffix}"))
                        }
                        (None, None) => None,
                    };
                    rows.push(("Rust Native Kernel".to_string(), state_str, detail));
                }
                if let Some(sess) = h.and_then(|x| x.sessions) {
                    rows.push(("活跃会话容器".to_string(), format!("{sess} 个"), None));
                }
            }
            GalaxyDimension::Vital => {
                if let Some(hr) = &self.harnesses {
                    rows.push((
                        "多宿主控制通道".to_string(),
                        format!("{} 已接入", hr.connected_count),
                        Some(format!("本地已安装 {}/{}", hr.installed_count, hr.total)),
                    ));
                }
                if let Some(lead) = self
                    .status
                    .as_ref()
                    .and_then(|s| s.watermarks.as_ref())
                    .and_then(|w| w.lead.as_ref())
                {
                    let val = lead
                        .pct
                        .map(|p| format!("{p:.1}%"))
                        .unwrap_or_else(|| "无读数".to_string());
                    rows.push(("Lead 上下文水位".to_string(), val, lead.source.clone()));
                }
            }
            GalaxyDimension::Capability => {
                if let Some(pv) = &self.panels.plugins {
                    rows.push((
                        "热插拔微内核插件".to_string(),
                        format!("{} / {} 活跃", pv.active, pv.total),
                        Some(format!(
                            "动态工具 {} · 路由 {}",
                            pv.dynamic_tools, pv.dynamic_routes
                        )),
                    ));
                }
                if let Some(model) = h.and_then(|x| x.model.as_deref()).filter(|s| !s.is_empty()) {
                    rows.push((
                        "LLM 模型".to_string(),
                        model.to_string(),
                        h.and_then(|x| x.protocol.clone()),
                    ));
                }
            }
            GalaxyDimension::Archive => {
                if let Some(tail) = h.and_then(|x| x.data_dir_tail.as_deref()) {
                    rows.push(("数据归档锚点".to_string(), tail.to_string(), None));
                }
                if let Some(top) = self.extract_hmm_top_title() {
                    rows.push(("当前活跃线索".to_string(), top.to_string(), None));
                }
                rows.push((
                    "灵境立绘纹理槽".to_string(),
                    format!("{} 态已装载", self.live2d_bank.loaded_count()),
                    None,
                ));
            }
            GalaxyDimension::Ops => {
                if let Some(core) = self.status.as_ref().and_then(|s| s.core.as_ref()) {
                    if let Some(rss) = core.rss_mb {
                        rows.push((
                            "Core 进程内存".to_string(),
                            format!("{rss:.1} MB"),
                            core.pid.map(|p| format!("PID {p}")),
                        ));
                    }
                    if let Some(up) = core.uptime_sec {
                        rows.push(("持续运行时长".to_string(), format_uptime(up), None));
                    }
                }
                if let Some(turbo) = h.and_then(|x| x.dsh_turbo.as_ref()) {
                    rows.push((
                        "DSH Turbo 内核".to_string(),
                        if turbo.kernel_ready {
                            "已就绪".to_string()
                        } else {
                            "待启动".to_string()
                        },
                        None,
                    ));
                }
            }
            GalaxyDimension::Events => {
                if let Some(fed) = h.and_then(|x| x.federation.as_ref()) {
                    rows.push((
                        "跨平台联邦星网".to_string(),
                        format!("{} 在线 / {} 节点", fed.online, fed.peers),
                        None,
                    ));
                }
                rows.push((
                    "最近联邦消息".to_string(),
                    format!("{} 条", self.panels.fed_messages.len()),
                    None,
                ));
            }
        }
        rows
    }
    /// 渲染「插件·双核」三态暗玻璃分段器 + 对应工作台
    pub(crate) fn render_plugins_hub_workspace(&mut self, _ctx: &egui::Context, ui: &mut Ui) {
        if matches!(
            self.plugins_hub_tab,
            PluginsHubSubTab::Plugins | PluginsHubSubTab::DualCore
        ) {
            // 绝不在打开插件页时于 UI 线程同步加载 Live2D 纹理（防止 150MB 内存飙升与 2s 掉帧）
            let is_light = active_palette().is_light;
            let bg_opt = if is_light {
                self.live2d_bank.backdrop_for_theme(active_theme())
            } else {
                self.live2d_bank.workshop_bg.as_ref()
            };
            if let Some(bg) = bg_opt {
                let rect = ui.max_rect();
                ui.painter().image(
                    bg.id(),
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::from_rgba_unmultiplied(255, 255, 255, if is_light { 34 } else { 58 }),
                );
            }
        }

        // LG-002：无框轻底雾 + 底部 2px 细光刃子页签条（彻底拆除“外轨套描边胶囊”框中框）
        if let Some(sub) = render_frameless_subtab_bar(
            ui,
            &PluginsHubSubTab::ALL,
            self.plugins_hub_tab,
            PluginsHubSubTab::icon,
            PluginsHubSubTab::label_zh,
            PluginsHubSubTab::accent,
            self.elapsed,
        ) {
            self.plugins_hub_tab = sub;
            self.fetch_plugins_hub_subtab(sub);
        }

        ui.add_space(10.0);

        match self.plugins_hub_tab {
            PluginsHubSubTab::Plugins => {
                render_plugins_panel(ui, &self.api, &mut self.panels, self.elapsed);
            }
            PluginsHubSubTab::DualCore => {
                render_dualcore_panel(ui, &self.api, &mut self.panels, self.elapsed);
            }
            PluginsHubSubTab::Federation => {
                render_federation_panel(ui, &self.api, &mut self.panels, self.elapsed);
            }
            PluginsHubSubTab::SoulVm => {
                self.vm_panel.render_embedded(ui, &self.api, self.elapsed);
            }
        }
    }

    /// Wave C1: 仅当 4 项扩展高频偏好发生变化时原子落盘 `desktop-prefs.json`（确定性回归模式下零写盘）。
    pub(crate) fn sync_desktop_ui_prefs_if_changed(&mut self) {
        if std::env::var("AGENT_SOUL_NO_SINGLE_INSTANCE")
            .ok()
            .as_deref()
            == Some("1")
        {
            return;
        }
        let echo_key = match self.panels.search_mode {
            api::SearchMode::EchoFts => "hybrid",
            api::SearchMode::EchoGraph => "graph",
            api::SearchMode::SessionFrames => "frames",
            api::SearchMode::RustKernel => "rust",
        };
        let team_key = match self.team_view_tab {
            TeamViewTab::Unified => "swarm",
            TeamViewTab::ChatRoom => "chat_room",
            TeamViewTab::Committee => "committee",
        };
        let current = config::DesktopUiPrefs {
            ion_window_mode: self.chat.active_ion_mode(),
            right_inspector_open: self.chat.inspector.open,
            left_rail_collapsed: !self.chat.left_rail_open,
            echo_search_mode: echo_key.to_string(),
            team_default_view: team_key.to_string(),
        };
        if current != self.saved_ui_prefs {
            if config::save_desktop_ui_prefs(&self.prefs_dir, &current).is_ok() {
                self.saved_ui_prefs = current;
            }
        }
    }
}
