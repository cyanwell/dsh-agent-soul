#[allow(unused_imports)]
use crate::*;
impl crate::AgentSoulApp {
    pub(crate) fn tick_automated_visual_verify(&mut self, ctx: &egui::Context) {
        use std::sync::OnceLock;
        static VERIFY_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
        let Some(out_dir) = VERIFY_DIR
            .get_or_init(|| {
                std::env::var("AGENT_SOUL_VERIFY_SCREENSHOTS_DIR")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .as_ref()
        else {
            return;
        };

        // Dedicated ION v6.2 One-Shot OS live OpenGL 3.3 verification path
        if std::env::var_os("AGENT_SOUL_VERIFY_ONESHOT").is_some() {
            let os_id = Id::new("auto_verify_oneshot_state");
            let (mut idx, mut wf, mut req) = ctx
                .data(|d| d.get_temp::<(usize, u32, bool)>(os_id))
                .unwrap_or((0, 0, false));
            const OS_SHOTS: &[(&str, ion::IonDepth, bool, bool, u8)] = &[
                ("ion-oneshot-L0-surface.png", ion::IonDepth::Surface, false, false, 0),
                ("ion-oneshot-L1-chat-bridge.png", ion::IonDepth::Dialogue, false, true, 0),
                ("ion-oneshot-L2-memory.png", ion::IonDepth::MemoryAbyss, false, false, 0),
                ("ion-oneshot-L2-echo-hub.png", ion::IonDepth::MemoryAbyss, false, false, 1),
                ("ion-oneshot-L3-workshop.png", ion::IonDepth::Workshop, false, false, 0),
                ("ion-oneshot-L4-core.png", ion::IonDepth::OpticsCore, false, false, 0),
                ("ion-oneshot-L4-settings.png", ion::IonDepth::OpticsCore, false, false, 1),
                ("ion-oneshot-L0-light.png", ion::IonDepth::Surface, true, false, 0),
            ];
            let shot_ev = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = shot_ev {
                if let Some((fname, _, _, _, _)) = OS_SHOTS.get(idx) {
                    let _ = std::fs::create_dir_all(out_dir);
                    let w = img.width() as u32;
                    let h = img.height() as u32;
                    let mut buf = Vec::with_capacity((w * h * 4) as usize);
                    for p in img.pixels.iter() {
                        buf.extend_from_slice(&p.to_array());
                    }
                    let _ = image::save_buffer(
                        out_dir.join(fname),
                        &buf,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    );
                }
                idx += 1;
                wf = 0;
                req = false;
                if idx >= OS_SHOTS.len() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
            if let Some((_, depth, light, dock, variant)) = OS_SHOTS.get(idx).copied() {
                if wf == 0 {
                    self.settings.wizard_open = false;
                    self.setup_wizard.open = false;
                    self.setup_wizard_auto_prompted = true;
                    if active_theme() != ThemeId::IonTide {
                        self.apply_and_persist_theme(ctx, ThemeId::IonTide);
                    }
                    self.theme_center.preview_ui_preset("ion-star-tide", DesktopShellMode::TideArc);
                    self.set_desktop_shell_mode_preview(DesktopShellMode::TideArc);
                    let mut cfg = ion::active_ion_optics_config();
                    cfg.mode = ion::IonOpticsMode::Butterfly;
                    cfg.light_mode = light;
                    cfg.slow_mo = depth == ion::IonDepth::OpticsCore && variant == 0;
                    cfg.active_pack = ion::IonWallpaperPack::Ion8;
                    cfg.wallpaper_index = 0;
                    ion::set_active_ion_optics_config(cfg);
                    self.ion_oneshot.surface_view = ion_oneshot::IonSurfaceView::PureSea;
                    self.ion_oneshot.memory_view = if depth == ion::IonDepth::MemoryAbyss && variant == 1 {
                        self.memory_view_tab = MemoryViewTab::Echo;
                        self.fetch_memory_view_subtab(MemoryViewTab::Echo);
                        ion_oneshot::IonMemoryView::EchoHub
                    } else {
                        ion_oneshot::IonMemoryView::Constellation
                    };
                    self.ion_oneshot.workshop_sec = ToolsSubSection::Automation;
                    self.ion_oneshot.core_view = if depth == ion::IonDepth::OpticsCore && variant == 1 {
                        settings_panel::select_settings_subtab(
                            &self.api,
                            &mut self.settings,
                            settings_panel::SettingsSubTab::ModelAndCore,
                        );
                        ion_oneshot::IonCoreView::Settings(settings_panel::SettingsSubTab::ModelAndCore)
                    } else {
                        ion_oneshot::IonCoreView::OpticsAndGallery
                    };
                    self.ion_oneshot.chat_expanded = false;
                    self.chat.left_rail_open = false;
                    self.chat.inspector.open = false;
                    self.ion_oneshot.echo_sat_visible = true;
                    self.ion_oneshot.echo_sat_pos = if dock {
                        Some(pos2(98.0 + 560.0 + 66.0, 420.0))
                    } else {
                        None
                    };
                    self.ion_oneshot.set_depth(depth, true);
                }
                wf += 1;
                if wf >= 8 && !req {
                    req = true;
                    ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
                }
                ctx.data_mut(|d| d.insert_temp(os_id, (idx, wf, req)));
                ctx.request_repaint();
            }
            return;
        }

        const SHOTS: &[(&str, WorkspaceTab, ThemeId, bool)] = &[
            (
                "ion-onboarding.png",
                WorkspaceTab::Chat,
                ThemeId::IonTide,
                false,
            ),
            ("ion-chat.png", WorkspaceTab::Chat, ThemeId::IonTide, false),
            (
                "ion-stage.png",
                WorkspaceTab::Stage,
                ThemeId::IonTide,
                false,
            ),
            (
                "ion-memory.png",
                WorkspaceTab::Echo,
                ThemeId::IonTide,
                false,
            ),
            (
                "ion-themes.png",
                WorkspaceTab::Settings,
                ThemeId::IonTide,
                false,
            ),
            (
                "00_chat_01_obsidian.png",
                WorkspaceTab::Chat,
                ThemeId::ObsidianPrism,
                false,
            ),
            (
                "01_chat_02_astral.png",
                WorkspaceTab::Chat,
                ThemeId::SpatialAstralStudy,
                false,
            ),
            (
                "02_chat_03_celadon.png",
                WorkspaceTab::Chat,
                ThemeId::NeoCeladonEditorial,
                false,
            ),
            (
                "03_chat_04_abyssal.png",
                WorkspaceTab::Chat,
                ThemeId::AbyssalBiolume,
                false,
            ),
            (
                "04_stage_04_abyssal.png",
                WorkspaceTab::Stage,
                ThemeId::AbyssalBiolume,
                false,
            ),
            (
                "05_stage_01_obsidian.png",
                WorkspaceTab::Stage,
                ThemeId::ObsidianPrism,
                false,
            ),
            (
                "06_stage_02_astral.png",
                WorkspaceTab::Stage,
                ThemeId::SpatialAstralStudy,
                false,
            ),
            (
                "07_stage_03_celadon.png",
                WorkspaceTab::Stage,
                ThemeId::NeoCeladonEditorial,
                false,
            ),
            (
                "08_stage_08_sunlit.png",
                WorkspaceTab::Stage,
                ThemeId::SunlitConservatory,
                false,
            ),
            (
                "09_stage_09_astrolabe.png",
                WorkspaceTab::Stage,
                ThemeId::AstrolabeLattice,
                false,
            ),
            (
                "10_stage_10_golden_dusk.png",
                WorkspaceTab::Stage,
                ThemeId::GoldenDuskStudy,
                false,
            ),
            (
                "11_modal_01_kernel_diag.png",
                WorkspaceTab::Stage,
                ThemeId::ObsidianPrism,
                true,
            ),
            (
                "12_team_01_obsidian.png",
                WorkspaceTab::Team,
                ThemeId::ObsidianPrism,
                false,
            ),
            (
                "13_cognition_02_astral.png",
                WorkspaceTab::Cognitive,
                ThemeId::SpatialAstralStudy,
                false,
            ),
            (
                "14_memory_09_astrolabe.png",
                WorkspaceTab::Echo,
                ThemeId::AstrolabeLattice,
                false,
            ),
            (
                "15_settings_01_obsidian.png",
                WorkspaceTab::Settings,
                ThemeId::ObsidianPrism,
                false,
            ),
        ];

        let shots = if std::env::var_os("AGENT_SOUL_VERIFY_ION_ONLY").is_some() {
            &SHOTS[..5]
        } else {
            SHOTS
        };
        let state_id = Id::new("as_v24_auto_visual_verify_step");
        let (mut idx, mut wait_frames, mut requested): (usize, u32, bool) =
            ctx.data(|d| d.get_temp(state_id)).unwrap_or((0, 0, false));

        // 消费上一帧 OpenGL 读回的真实硬件帧缓冲图像
        let captured_img = ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Screenshot { image, .. } = ev {
                    return Some(Arc::clone(image));
                }
            }
            None
        });

        if let Some(img) = captured_img {
            if let Some((fname, _, _, _)) = shots.get(idx) {
                let _ = std::fs::create_dir_all(out_dir);
                let w = img.width() as u32;
                let h = img.height() as u32;
                let mut raw = Vec::with_capacity((w * h * 4) as usize);
                for px in &img.pixels {
                    let [r, g, b, a] = px.to_srgba_unmultiplied();
                    raw.extend_from_slice(&[r, g, b, a]);
                }
                if let Some(rgba) = image::RgbaImage::from_raw(w, h, raw) {
                    let _ = rgba.save(out_dir.join(fname));
                }
            }
            idx += 1;
            wait_frames = 0;
            requested = false;
        }

        let Some(&(filename, target_tab, target_theme, open_kernel_modal)) = shots.get(idx) else {
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };

        if wait_frames == 0 {
            self.settings.wizard_open = false;
            self.setup_wizard_auto_prompted = true;
            self.setup_wizard.open = false;
            if filename == "ion-onboarding.png"
                && std::env::var_os("AGENT_SOUL_VERIFY_INCLUDE_ONBOARDING").is_some()
            {
                self.setup_wizard
                    .open_at(SetupWizardStep::Theme, target_theme);
                self.tide_r2.set_view(tide_r2::TideR2View::Home);
            } else {
                self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
            }
            self.palette_state.open = false;
            self.focused_dim = None;
            self.kernel_diag_open = false;
            self.live2d_layer_dock_expanded = false;
            if active_theme() != target_theme {
                self.apply_and_persist_theme(ctx, target_theme);
            }
            self.live2d_state.theme_transition = 1.0;
            self.tab = target_tab;
            self.spring_pool.snap("tab_enter_t", 1.0);
            self.hero_morph.active = false;
            self.live2d_state.hero_morph_overlay_active = false;
            if target_tab == WorkspaceTab::Settings {
                self.settings.sub_tab = if target_theme == ThemeId::IonTide {
                    SettingsSubTab::ThemeCenter
                } else {
                    SettingsSubTab::ModelAndCore
                };
            }
            if target_tab == WorkspaceTab::Echo && target_theme == ThemeId::IonTide {
                self.memory_view_tab = MemoryViewTab::Echo;
                self.tide_memory_hub_overview = false;
                let review = std::env::var_os("AGENT_SOUL_VERIFY_PULSE_REVIEW").is_some();
                self.panels.echo_sub_tab = if review { EchoSubTab::Hmm } else { EchoSubTab::Observatory };
                if !review {
                    if let Ok(query) = std::env::var("AGENT_SOUL_VERIFY_ECHO_QUERY") {
                        if !query.trim().is_empty() {
                            self.panels.echo_v3.recall_query = query.clone();
                            self.panels.echo_v3.recall_busy = true;
                            self.api
                                .run_echo_v3_recall(query, "auto".into(), "adaptive".into());
                        }
                    }
                }
            }
        }
        // 对于 L2 双光轨内核诊断弹窗抓屏：先让底图舞台稳渲 4 帧，第 5 帧再 bump L2 epoch 弹出弹窗，确保景深快照清晰真实
        if open_kernel_modal && wait_frames == 5 {
            self.open_kernel_diagnostics();
        }

        wait_frames += 1;
        let ready_frames = if target_theme == ThemeId::IonTide {
            90
        } else {
            14
        };
        let mut ready = wait_frames >= ready_frames;
        if target_tab == WorkspaceTab::Echo && self.panels.echo_v3.recall_busy && wait_frames < 600
        {
            ready = false;
        }
        if ready && !requested {
            requested = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }

        ctx.data_mut(|d| d.insert_temp(state_id, (idx, wait_frames, requested)));
        ctx.request_repaint();
    }
}
/// 按当前主题将对应的 `.microrig` / `.avloop` 或零白边高定舞台主立绘装载进 `StageController`。
/// 纯白极简低功耗模式下物理禁止加载并立即卸载当前演员释放显存。
pub(crate) fn sync_stage_controller_for_theme(
    stage_ctrl: &mut stage::StageController,
    locator: &ui_assets::V22AssetLocator,
    theme: ThemeId,
) {
    if theme::is_low_power_lite_mode() {
        stage_ctrl.clear_actor();
        return;
    }
    let slug = theme.as_str();
    let roots = locator.collect_stage_roots_for_theme(theme);
    // 1. 优先尝试主题专属 `.microrig` 分层微动、`.avloop` 透明循环视频或 `.soulrig` 多层骨骼活体
    for root in &roots {
        for cand in [
            root.join("microrig").join(format!("{slug}.microrig")),
            root.join(format!("{slug}.microrig")),
            root.join("avloop").join(format!("{slug}.avloop")),
            root.join("avloop").join(format!("{slug}.avloop.mp4")),
            root.join("soulrig").join(format!("{slug}.soulrig")),
            root.join(format!("{slug}.soulrig")),
        ] {
            if cand.exists() && stage_ctrl.load_from_path(&cand).is_ok() {
                return;
            }
        }
    }
    // 2. 装载十六旗舰专属零白边高定立绘
    if let Some((mascot_path, _)) = locator.resolve_theme_stage_mascot(theme) {
        if stage_ctrl.load_from_path(&mascot_path).is_ok() {
            return;
        }
    }
    let _ = stage_ctrl.load_for_theme_slug(slug, &roots);
}

pub(crate) fn open_local_url_in_browser(raw_url: &str) -> Result<(), String> {
    let safe_url = validate_target_url(raw_url)?;
    launch_browser_url(&safe_url)
}

/// 打开外部发布页链接（仅允许合法 `https://` 或 `http://` URL，禁止控制字符与命令注入）。
pub(crate) fn open_external_url_in_browser(raw_url: &str) -> Result<(), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("无效的外部链接".into());
    }
    let parsed = url::Url::parse(trimmed).map_err(|e| format!("URL 解析失败: {e}"))?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(format!(
            "仅允许 http/https 链接（拒绝 {}）",
            parsed.scheme()
        ));
    }
    launch_browser_url(parsed.as_str())
}

pub(crate) fn launch_browser_url(safe_url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", safe_url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(safe_url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub(crate) fn render_toast_pill(ui: &mut Ui, icon: IconKind, text: &str, color: Color32, elapsed: f32) {
    let tp = active_palette();
    let max_pill_w = 240.0_f32;
    let max_text_w = (max_pill_w - 35.0).max(80.0);
    let mut display_text = text.to_string();
    let mut truncated = false;
    let mut galley = ui.painter().layout_no_wrap(
        display_text.clone(),
        FontId::proportional(11.0),
        tp.text_primary,
    );
    if galley.size().x > max_text_w {
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let cand: String = chars[..mid].iter().collect::<String>() + "…";
            let g = ui
                .painter()
                .layout_no_wrap(cand, FontId::proportional(11.0), tp.text_primary);
            if g.size().x <= max_text_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        display_text = chars[..lo].iter().collect::<String>() + "…";
        truncated = true;
        galley =
            ui.painter()
                .layout_no_wrap(display_text, FontId::proportional(11.0), tp.text_primary);
    }
    let w = (8.0 + 12.0 + 5.0 + galley.size().x + 10.0)
        .ceil()
        .min(max_pill_w);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(
            rect,
            CornerRadius::same(10),
            palette::mix_color(tp.bg_card, color, 0.16, 228),
        );
        p.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, palette::with_alpha(color, 130)),
            StrokeKind::Inside,
        );
        paint_icon(
            &p,
            pos2(rect.left() + 13.0, rect.center().y),
            11.5,
            icon,
            color,
            elapsed,
        );
        p.galley(
            pos2(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
            galley,
            tp.text_primary,
        );
    }
    if truncated {
        resp.on_hover_text(text);
    }
}

/// 对指标值做 UTF-8 安全截断，用于长值展示与悬停全文提示（绝不在多字节中文处 panic）。
pub(crate) fn summarize_metric_value_for_row(value: &str, max_chars: usize) -> (String, bool) {
    let total = value.chars().count();
    if total <= max_chars {
        (value.to_string(), false)
    } else {
        let head: String = value.chars().take(max_chars).collect();
        (format!("{head}… (共 {total} 字，悬停查看完整内容)"), true)
    }
}

pub(crate) fn render_drawer_metric_row(
    ui: &mut Ui,
    row_idx: usize,
    label: &str,
    value: &str,
    sub: Option<&str>,
    value_color: Color32,
    accent: Color32,
) {
    let tp = active_palette();
    let is_alt = row_idx % 2 == 1;
    let fill = if is_alt {
        palette::mix_color(tp.bg_card, accent, 0.055, 206)
    } else {
        palette::with_alpha(tp.bg_input, 188)
    };
    let border = if is_alt {
        palette::mix_color(tp.border_glass, accent, 0.20, 108)
    } else {
        palette::with_alpha(tp.border_glass, 96)
    };
    let outer_w = ui.available_width().max(180.0);
    let inner_w = (outer_w - 22.0).max(160.0);
    let val_chars = value.chars().count();
    let is_long_value = val_chars > 26 || value.contains('\n');
    let (display_val, truncated) = summarize_metric_value_for_row(value, 240);

    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.horizontal(|ui| {
                ui.set_max_width(inner_w);
                // 左侧极细发光极光短柱
                let (bar_r, _) = ui.allocate_exact_size(vec2(3.0, 14.0), Sense::hover());
                ui.painter().rect_filled(
                    bar_r.expand2(vec2(1.2, 1.0)),
                    CornerRadius::same(3),
                    palette::with_alpha(accent, 42),
                );
                ui.painter().rect_filled(
                    bar_r,
                    CornerRadius::same(2),
                    palette::with_alpha(accent, if is_alt { 215 } else { 155 }),
                );
                ui.add(
                    egui::Label::new(RichText::new(label).size(11.0).color(tp.text_secondary))
                        .truncate(),
                );
                if !is_long_value {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let resp = ui.add(
                            egui::Label::new(crate::ui_kit::bold_text(value, 12.5, value_color))
                                .truncate(),
                        );
                        if val_chars > 14 {
                            resp.on_hover_text(value);
                        }
                    });
                }
            });
            if is_long_value {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.set_max_width(inner_w);
                    ui.add_space(9.0);
                    let wrap_w = (inner_w - 12.0).max(120.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(wrap_w);
                        let resp = ui.add(
                            egui::Label::new(crate::ui_kit::bold_text(
                                &display_val,
                                12.0,
                                value_color,
                            ))
                            .wrap(),
                        );
                        if truncated || val_chars > 40 {
                            let tooltip: String = value.chars().take(1600).collect();
                            resp.on_hover_text(tooltip);
                        }
                    });
                });
            }
            if let Some(note) = sub.filter(|s| !s.trim().is_empty()) {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.set_max_width(inner_w);
                    ui.add_space(9.0);
                    ui.vertical(|ui| {
                        ui.set_max_width((inner_w - 12.0).max(120.0));
                        ui.add(
                            egui::Label::new(RichText::new(note).size(11.0).color(tp.text_muted))
                                .wrap(),
                        );
                    });
                });
            }
        });
}

pub(crate) fn dimension_icon(dim: GalaxyDimension) -> IconKind {
    match dim {
        GalaxyDimension::Echo => IconKind::SearchEcho,
        GalaxyDimension::Vital => IconKind::VitalPulse,
        GalaxyDimension::Capability => IconKind::PluginCube,
        GalaxyDimension::Archive => IconKind::InkLedger,
        GalaxyDimension::Ops => IconKind::DualCoreShield,
        GalaxyDimension::Events => IconKind::FederationMesh,
    }
}

pub(crate) fn dimension_summary_hint(dim: GalaxyDimension) -> &'static str {
    match dim {
        GalaxyDimension::Echo => "ECHO 图记忆与 Rust 会话检索层",
        GalaxyDimension::Vital => "体征水位与多宿主控制通道监测",
        GalaxyDimension::Capability => "微内核热插拔能力与工具总线",
        GalaxyDimension::Archive => "手账归档、记忆镜像与灵境状态",
        GalaxyDimension::Ops => "Core 运行时运维、双核看护与加速",
        GalaxyDimension::Events => "跨平台联邦星图与实时事件流",
    }
}

pub(crate) fn compute_layer_health(
    online: bool,
    layer: Option<&StatusLayer>,
) -> (f32, String, &'static str, Color32) {
    if !online {
        return (
            0.0,
            "离线".to_string(),
            "Core 未连接",
            crate::theme::active_palette().semantic_err,
        );
    }
    let Some(l) = layer else {
        return (
            0.0,
            "待同步".to_string(),
            "等待 /api/status",
            active_palette().text_muted,
        );
    };

    let lvl = l.level.as_deref().unwrap_or("ok");
    let non_na_ratio = if l.items.is_empty() {
        1.0_f32
    } else {
        let valid = l.items.iter().filter(|it| !it.na).count();
        valid as f32 / l.items.len() as f32
    };

    match lvl {
        "error" => (
            (0.28 * non_na_ratio).max(0.18),
            "异常".to_string(),
            "存在异常告警",
            crate::theme::active_palette().semantic_err,
        ),
        "warn" => (
            (0.68 * (0.5 + 0.5 * non_na_ratio)).clamp(0.45, 0.78),
            format!("{}%", (68.0 * (0.5 + 0.5 * non_na_ratio)).round() as u32),
            "轻度告警",
            crate::theme::active_palette().semantic_warn,
        ),
        _ => {
            let score = (0.70 + 0.30 * non_na_ratio).clamp(0.70, 1.0);
            (
                score,
                format!("{}%", (score * 100.0).round() as u32),
                "运行健康",
                crate::theme::active_palette().semantic_ok,
            )
        }
    }
}

pub(crate) fn format_uptime(sec: u64) -> String {
    if sec < 60 {
        format!("{sec} 秒")
    } else if sec < 3600 {
        format!("{} 分 {} 秒", sec / 60, sec % 60)
    } else {
        format!("{} 小时 {} 分", sec / 3600, (sec % 3600) / 60)
    }
}
/// Wave 9 P1-21：解析受控的社区主题本地目录（`<dataDir>/themes/<themeId>` 或 `<appRoot>/themes/<themeId>`），
/// 严格要求 `theme_id` 通过安全 slug 校验，绝不接受路径穿越。
pub(crate) fn resolve_controlled_theme_dir(
    prefs_dir: &std::path::Path,
    app_root: Option<&std::path::Path>,
    theme_id: &str,
) -> Option<PathBuf> {
    if !theme_runtime_v11::is_valid_theme_id(theme_id) {
        return None;
    }
    let primary = prefs_dir.join("themes").join(theme_id);
    if primary.is_dir() {
        return Some(primary);
    }
    if let Some(root) = app_root {
        let secondary = root.join("themes").join(theme_id);
        if secondary.is_dir() {
            return Some(secondary);
        }
    }
    None
}

/// Wave 9 P1-21：从当前主题受控目录解析并收集全部已声明的合法 SVG 图标覆盖。
pub(crate) fn collect_theme_icon_svgs_from_dir(
    runtime: &mut theme_runtime_v11::DynamicThemeRuntime,
    theme_dir: Option<&std::path::Path>,
) -> std::collections::HashMap<ui_kit::IconKind, String> {
    let mut out = std::collections::HashMap::new();
    for kind in ui_kit::IconKind::ALL {
        if let Some(svg) = runtime.resolve_icon_svg_from_dir(kind, theme_dir) {
            out.insert(kind, svg);
        }
    }
    out
}

/// Wave 9 P1-17：计算主题 Home 场景纹理缓存 key。
/// 优先使用 `asset_digest`，缺失时退回文件 `len + mtime_ns` 指纹，确保同 ID 同路径替换插画必然失效重解码。
pub(crate) fn compute_scene_texture_cache_key(
    theme_id: &str,
    asset_digest: Option<&str>,
    scene_path: &std::path::Path,
) -> String {
    let clean_digest = asset_digest.map(str::trim).filter(|s| !s.is_empty());
    let fs_fp = std::fs::metadata(scene_path)
        .map(|m| {
            let mtime_ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("fs:{}:{}", m.len(), mtime_ns)
        })
        .unwrap_or_else(|_| "fs:0:0".to_string());
    match clean_digest {
        Some(dig) => format!("{}::{}::{}::{}", theme_id, dig, fs_fp, scene_path.display()),
        None => format!("{}::{}::{}", theme_id, fs_fp, scene_path.display()),
    }
}

/// Wave 9 P1-21：安全加载受控主题目录内的 `sceneSlots.home.asset` 图像纹理（上限 24 MiB）。
pub(crate) fn load_theme_scene_texture(
    ctx: &egui::Context,
    theme_id: &str,
    scene_path: &std::path::Path,
    cache_key: String,
) -> Option<(String, egui::TextureHandle, [usize; 2])> {
    const MAX_SCENE_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
    let meta = std::fs::metadata(scene_path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SCENE_IMAGE_BYTES {
        return None;
    }
    let decoded = image::open(scene_path).ok()?;
    if decoded.width() == 0 || decoded.height() == 0 || decoded.width() > 8192 || decoded.height() > 8192 {
        return None;
    }
    let img = crate::ui_assets::fit_surface_image(decoded, crate::ui_assets::texture_limit(ctx));
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let handle = ctx.load_texture(
        format!("theme_scene_home_{theme_id}_{}", cache_key.len()),
        color_img,
        egui::TextureOptions::LINEAR,
    );
    Some((cache_key, handle, size))
}

/// Wave 9 P1-16：判定目录条目或快照是否显式标记未通过安全审核（`auditOk == false`）。
pub(crate) fn catalog_entry_audit_rejected(raw_entry: &serde_json::Value) -> bool {
    raw_entry.get("auditOk") == Some(&serde_json::Value::Bool(false))
        || raw_entry.pointer("/audit/ok") == Some(&serde_json::Value::Bool(false))
        || raw_entry.pointer("/snapshot/auditOk") == Some(&serde_json::Value::Bool(false))
        || raw_entry.pointer("/snapshot/audit/ok") == Some(&serde_json::Value::Bool(false))
}

/// Wave 9 P1-19：仅当远程主题真正提交应用成功时才清空预览撤销快照；
/// 审核被拒或应用失败时完整保留快照，确保后续 `RevertPreview` 仍可无损还原进入预览前的显式覆盖。
pub(crate) fn finalize_preview_snapshot_after_remote_activate(
    preview_snapshot: &mut Option<models::ExplicitUserThemeOverrides>,
    committed: bool,
) {
    if committed {
        *preview_snapshot = None;
    }
}

/// Wave 9 P1-16 & P2-12：严格仅从 `/api/themes` 目录条目的真实嵌套 `entry.snapshot` 提取经审核 `ThemeSnapshotRemoteDto`。
/// 强制校验三者 ID 完全一致：`theme_id == dto.active_theme_id == dto.manifest["id"]`，
/// 且条目未标记 `auditOk == false`、具备有效 `manifest` 对象与非空摘要；任一不满足直接返回 `None`！
pub(crate) fn extract_snapshot_dto_from_catalog_entry(
    theme_id: &str,
    raw_entry: &serde_json::Value,
) -> Option<theme_runtime_v11::ThemeSnapshotRemoteDto> {
    let expected_id = theme_id.trim();
    if expected_id.is_empty() || catalog_entry_audit_rejected(raw_entry) {
        return None;
    }
    let snap_val = raw_entry.get("snapshot").filter(|v| v.is_object())?;
    let dto = serde_json::from_value::<theme_runtime_v11::ThemeSnapshotRemoteDto>(snap_val.clone())
        .ok()?;
    if !dto.manifest.is_object() {
        return None;
    }
    // P2-12：严格核验 snapshot.activeThemeId 与 snapshot.manifest.id 均与目录条目 theme_id 完全一致，绝不静默补写
    if dto.active_theme_id.trim() != expected_id {
        return None;
    }
    let manifest_id = dto
        .manifest
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if manifest_id != expected_id {
        return None;
    }
    let has_digest = dto.digest.as_deref().is_some_and(|s| !s.trim().is_empty())
        || dto
            .manifest_digest
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
    if !has_digest {
        return None;
    }
    Some(dto)
}

/// Source controlled Tide R2 runtime snapshot. Its only font hint is the local user-owned
/// `AGENT_SOUL_DISPLAY_FONT` path. No font bytes or third-party artwork ship with the app.
pub(crate) fn tide_r2_local_snapshot() -> theme_runtime_v11::ThemeSnapshotRemoteDto {
    theme_runtime_v11::ThemeSnapshotRemoteDto {
        schema: Some("agentsoul.theme-snapshot/v1".to_string()),
        // Local builtin snapshots do not participate in the Core remote revision counter.
        revision: 0,
        digest: Some("builtin:tide-r2-v1".to_string()),
        manifest_digest: None,
        asset_digest: None,
        active_theme_id: "tide-r2".to_string(),
        manifest: serde_json::json!({
            "id": "tide-r2",
            "schema": "agentsoul.theme/v1.1",
            "name": "潮汐来信 · Tide R2",
            "colorScheme": "light",
            "tokens": {
                "surface": { "canvas": "#F3F7FD", "card": "#FBFDFF", "input": "#EAF0FA" },
                "text": { "primary": "#0B1E46", "secondary": "#234170", "muted": "#3D5B88" },
                "accent": { "primary": "#14566C", "secondary": "#2E5F83" }
            },
            "surface": {
                "style": "liquid-glass",
                "radiusPx": 16.0,
                "glassBlurPx": 12.0,
                "borderWidthPx": 1.0,
                "doubleRimInsetPx": 1.25,
                "noiseAmount": 0.008,
                "floatingIsland": true
            },
            "typography": {
                "scale": 1.0,
                "localFontHints": [{
                    "role": "display",
                    "envVar": "AGENT_SOUL_DISPLAY_FONT",
                    "fallbackStack": ["system-ui", "sans-serif"],
                    "licenseNotice": "用户自行提供的本地展示字体，不随应用分发。",
                    "commercialAllowed": false
                }]
            },
            "motion": { "defaultMode": "full", "reducedMotionMode": "reduced" }
        }),
        overrides: None,
        updated_at: None,
    }
}

/// Wave 9 P1-19：根据「显式用户覆盖」+「远端可空 overrides」+「目标主题 manifest 默认值」合成最终渲染覆写。
/// 彻底不读取上一主题的 `active_theme_overrides()`，确保未指定字段严格按目标主题 manifest 生效，绝不跨主题污染。
pub(crate) fn resolve_theme_switch_overrides(
    explicit: &models::ExplicitUserThemeOverrides,
    remote_ov: Option<&theme_runtime_v11::ThemeOverridesRemoteDto>,
    manifest_font_scale: f32,
    manifest_motion: theme::MotionMode,
) -> ThemeOverrides {
    let base = explicit.resolve_for_manifest(manifest_font_scale, manifest_motion);
    if let Some(rov) = remote_ov {
        rov.into_local_overrides(&base)
    } else {
        base
    }
}

/// Wave 10 P1 #18：构造发往 Core `PUT /api/live2d/config` 的标准 patch（含 `expectedRevision` 与交互/功耗全字段）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_live2d_config_patch(
    pixel_click_through: bool,
    fullscreen_policy: pet_hit_mask::FullscreenPolicy,
    power_tier: pet_hit_mask::PowerTier,
    idle_sleep_sec: u64,
    vram_budget_mb: u32,
    texture_quality: pet_hit_mask::TextureQuality,
    boss_key_hidden: bool,
    expected_revision: Option<u64>,
) -> serde_json::Value {
    let tier_str = match power_tier {
        pet_hit_mask::PowerTier::Flagship60 => "flagship_60",
        pet_hit_mask::PowerTier::Balanced30 => "balanced_30",
        pet_hit_mask::PowerTier::Eco15 => "eco_15",
    };
    let policy_str = match fullscreen_policy {
        pet_hit_mask::FullscreenPolicy::AutoHide => "auto_hide",
        pet_hit_mask::FullscreenPolicy::DndBubbleOnly => "dnd_bubble_only",
        pet_hit_mask::FullscreenPolicy::KeepVisible => "keep_visible",
    };
    let quality_str = match texture_quality {
        pet_hit_mask::TextureQuality::High => "high",
        pet_hit_mask::TextureQuality::Medium => "medium",
        pet_hit_mask::TextureQuality::Low => "low",
    };
    let mut obj = serde_json::Map::new();
    if let Some(rev) = expected_revision.filter(|&r| r > 0) {
        obj.insert("expectedRevision".to_string(), serde_json::json!(rev));
    }
    obj.insert(
        "interaction".to_string(),
        serde_json::json!({
            "pixelClickThrough": pixel_click_through,
            "fullscreenAutoHide": fullscreen_policy == pet_hit_mask::FullscreenPolicy::AutoHide,
            "fullscreenPolicy": policy_str,
            "bossKeyEnabled": !boss_key_hidden,
        }),
    );
    obj.insert(
        "power".to_string(),
        serde_json::json!({
            "tier": tier_str,
            "idleSleepSec": idle_sleep_sec.clamp(5, 600),
            "vramBudgetMb": vram_budget_mb.clamp(64, 1024),
            "textureQuality": quality_str,
        }),
    );
    serde_json::Value::Object(obj)
}

/// Wave 10 P1 #18：将 Core `GET/PUT /api/live2d/config` 返回的 DTO 同步写入本地桌宠调度与显存预算引擎。
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_remote_live2d_config_to_engines(
    cfg: &models::Live2dPetConfigDto,
    pet_config_revision: &mut u64,
    pet_pixel_passthrough_enabled: &mut bool,
    pet_fullscreen_policy: &mut pet_hit_mask::FullscreenPolicy,
    pet_idle_sleep_sec: &mut u64,
    pet_power: &mut pet_hit_mask::PetPowerScheduler,
    pet_vram: &mut pet_hit_mask::PetVramBudgeter,
    pet_vram_last_note: &mut Option<String>,
) -> bool {
    if cfg.revision > 0 && cfg.revision < *pet_config_revision {
        return false;
    }
    if cfg.revision > 0 {
        *pet_config_revision = cfg.revision;
    }
    if let Some(pct) = cfg.interaction.pixel_click_through {
        *pet_pixel_passthrough_enabled = pct;
    }
    if let Some(ref pol) = cfg.interaction.fullscreen_policy {
        let parsed = match pol.trim() {
            "dnd_bubble_only" => pet_hit_mask::FullscreenPolicy::DndBubbleOnly,
            "keep_visible" => pet_hit_mask::FullscreenPolicy::KeepVisible,
            _ => pet_hit_mask::FullscreenPolicy::AutoHide,
        };
        *pet_fullscreen_policy = parsed;
        pet_power.set_fullscreen_policy(parsed);
    } else if let Some(auto_hide) = cfg.interaction.fullscreen_auto_hide {
        let parsed = if auto_hide {
            pet_hit_mask::FullscreenPolicy::AutoHide
        } else {
            pet_hit_mask::FullscreenPolicy::KeepVisible
        };
        *pet_fullscreen_policy = parsed;
        pet_power.set_fullscreen_policy(parsed);
    }
    if let Some(ref tier) = cfg.power.tier {
        let parsed = match tier.trim() {
            "flagship_60" => pet_hit_mask::PowerTier::Flagship60,
            "eco_15" => pet_hit_mask::PowerTier::Eco15,
            _ => pet_hit_mask::PowerTier::Balanced30,
        };
        pet_power.set_tier(parsed);
    }
    if let Some(sec) = cfg.power.idle_sleep_sec {
        let clamped = sec.clamp(5, 600);
        *pet_idle_sleep_sec = clamped;
        pet_power.set_idle_sleep_ms(clamped.saturating_mul(1000));
    }
    if let Some(ref q) = cfg.power.texture_quality {
        let parsed = match q.trim().to_ascii_lowercase().as_str() {
            "medium" | "half" => pet_hit_mask::TextureQuality::Medium,
            "low" | "quarter" => pet_hit_mask::TextureQuality::Low,
            _ => pet_hit_mask::TextureQuality::High,
        };
        pet_vram.set_quality(parsed);
    }
    if let Some(mb) = cfg.power.vram_budget_mb {
        pet_vram.set_budget_mb(mb);
        let rep = pet_vram.enforce_budget();
        *pet_vram_last_note = rep.degradation_reasons.last().cloned();
    }
    true
}
