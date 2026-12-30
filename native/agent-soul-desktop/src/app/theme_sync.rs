#[allow(unused_imports)]
use crate::*;
impl crate::AgentSoulApp {
    pub(crate) fn open_theme_center(&mut self) {
        self.settings.open_theme_center();
        self.switch_to_tab(WorkspaceTab::Settings);
    }

    pub(crate) fn set_desktop_shell_mode(&mut self, mode: DesktopShellMode) {
        if mode == DesktopShellMode::TideArc && self.shell_mode != DesktopShellMode::TideArc {
            self.chat.left_rail_open = false;
            self.chat.inspector.open = false;
        }
        self.shell_mode = mode;
        set_active_desktop_shell_mode(mode);
        self.theme_center.commit_shell_mode(mode);
        let _ = save_desktop_shell_mode_pref(&self.prefs_dir, mode);
        let _ = save_desktop_ui_preset_pref(&self.prefs_dir, &self.theme_center.persisted_ui_preset);
        let _ = save_desktop_ui_preset_layout_pref(&self.prefs_dir, &self.theme_center.persisted_ui_preset_layout);
    }

    pub(crate) fn set_desktop_ui_preset(&mut self, preset: &str) {
        let normalized = preset.trim().to_ascii_lowercase();
        let mode = ui_preset_shell_mode(&normalized);
        self.set_desktop_shell_mode(mode);
        self.theme_center.commit_ui_preset(&normalized);
        let _ = save_desktop_ui_preset_pref(&self.prefs_dir, &normalized);
        let _ = save_desktop_ui_preset_layout_pref(
            &self.prefs_dir,
            &self.theme_center.persisted_ui_preset_layout,
        );
    }

    pub(crate) fn restore_low_power_shell_preset(&mut self, mode: DesktopShellMode) {
        self.set_desktop_shell_mode(mode);
        if let Some(preset) = self.low_power_prefs.restore_ui_preset.clone() {
            let layout = self
                .low_power_prefs
                .restore_ui_preset_layout
                .clone()
                .unwrap_or_else(|| {
                    theme_runtime_v11::normalize_ui_preset(
                        &serde_json::Value::String(preset.clone()),
                        Some(match mode {
                            DesktopShellMode::Classic => "classic",
                            DesktopShellMode::TideArc => "tide-arc",
                        }),
                    )
                    .map(|normalized| normalized.layout)
                    .unwrap_or(serde_json::Value::Null)
                });
            self.theme_center
                .commit_ui_preset_with_layout(&preset, mode, layout);
            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, &preset);
            let _ = save_desktop_ui_preset_layout_pref(
                &self.prefs_dir,
                &self.theme_center.persisted_ui_preset_layout,
            );
        }
    }

    pub(crate) fn set_desktop_shell_mode_preview(&mut self, mode: DesktopShellMode) {
        if mode == DesktopShellMode::TideArc && self.shell_mode != DesktopShellMode::TideArc {
            self.chat.left_rail_open = false;
            self.chat.inspector.open = false;
        }
        self.shell_mode = mode;
        set_active_desktop_shell_mode(mode);
    }

    pub(crate) fn font_defs_for_theme(&self, target: ThemeId) -> &egui::FontDefinitions {
        if target == ThemeId::TideLetterR2 {
            &self.tide_r2_font_defs
        } else {
            &self.base_font_defs
        }
    }

    pub(crate) fn prepare_shell_for_theme_preview(&mut self, target: ThemeId) {
        if target == ThemeId::TideLetterR2 {
            self.theme_center
                .preview_shell_mode(DesktopShellMode::TideArc);
            self.set_desktop_shell_mode_preview(DesktopShellMode::TideArc);
            self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
        }
    }

    pub(crate) fn prepare_shell_for_theme(&mut self, target: ThemeId) {
        if target != ThemeId::TideLetterR2 {
            return;
        }
        if active_theme() != ThemeId::TideLetterR2 && self.pre_tide_restore.is_none() {
            self.pre_tide_restore = Some((active_theme(), self.shell_mode));
            let _ = save_tide_arc_restore_pref(&self.prefs_dir, self.pre_tide_restore);
        }
        self.set_desktop_shell_mode(DesktopShellMode::TideArc);
        self.tide_r2.set_view(
            if self.tab == WorkspaceTab::Settings
                && self.settings.sub_tab == SettingsSubTab::ThemeCenter
            {
                tide_r2::TideR2View::Workspace
            } else {
                tide_r2::TideR2View::Home
            },
        );
    }

    pub(crate) fn restore_original_interface(&mut self, ctx: &egui::Context) {
        let (theme, shell_mode) = self
            .pre_tide_restore
            .take()
            .unwrap_or((active_theme(), DesktopShellMode::Classic));
        let _ = save_tide_arc_restore_pref(&self.prefs_dir, None);
        if theme != active_theme() {
            self.apply_and_persist_theme(ctx, theme);
        }
        self.set_desktop_shell_mode(shell_mode);
        self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
        self.show_toast("已恢复进入 Tide Arc 前的界面", true);
    }

    pub(crate) fn begin_theme_crossfade(
        &mut self,
        ctx: &egui::Context,
        target: ThemeId,
        overrides: &ThemeOverrides,
    ) {
        let clean = overrides.clone().sanitized();
        let prev_theme = active_theme();
        let from_pal = active_palette();
        let to_pal = theme::effective_palette_for(target, &clean);
        let mode = clean.motion_mode;

        ctx.set_fonts(self.font_defs_for_theme(target).clone());

        if mode == theme::MotionMode::Off {
            self.theme_xfade.active = false;
            theme::set_render_palette_override(None);
            apply_theme_with_overrides(ctx, target, &clean);
        } else {
            // 先更新底层主题/字号/动效覆写，再由 240ms 弹簧驱动色彩平滑插值
            apply_theme_with_overrides(ctx, target, &clean);
            self.theme_xfade = ThemeCrossfadeState {
                active: true,
                from_theme: prev_theme,
                from_palette: from_pal,
                to_palette: to_pal,
                last_visuals_t: 0.0,
            };
            theme::set_render_palette_override(Some(from_pal));
            ctx.set_visuals(theme::build_visuals_for_palette(from_pal));
            self.spring_pool.restart_channel(
                "theme_xfade",
                0.0,
                1.0,
                ui_motion::SpringConfig::THEME_CROSSFADE,
                ui_motion::MotionChannel::OpacityOrColor,
            );
        }
    }

    pub(crate) fn apply_theme_live(
        &mut self,
        ctx: &egui::Context,
        target: ThemeId,
        overrides: &ThemeOverrides,
    ) {
        if target == ThemeId::TideLetterR2
            && !(self.tab == WorkspaceTab::Settings
                && self.settings.sub_tab == SettingsSubTab::ThemeCenter)
        {
            self.tide_r2.set_view(tide_r2::TideR2View::Home);
        } else {
            self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
        }
        let prev_theme = active_theme();
        let clean = overrides.clone().sanitized();
        let was_custom = theme::active_custom_theme_id().is_some()
            || self.theme_runtime_v11.active().key.is_custom()
            || self.theme_center.active_theme_key().is_custom();
        self.theme_runtime_v11 = theme_runtime_v11::DynamicThemeRuntime::new(target);
        if was_custom {
            // Wave 9 P1-19 / P1-21 + P2-3：切回内置主题时按目标主题还原字体（含 Tide R2 专属衬线/Display 字体）、SVG 覆盖缓存与自定义场景纹理
            ctx.set_fonts(self.font_defs_for_theme(target).clone());
            theme::set_active_theme_icon_svgs(std::collections::HashMap::new());
            self.custom_scene_home_tex = None;
        } else if (prev_theme == ThemeId::TideLetterR2) != (target == ThemeId::TideLetterR2) {
            ctx.set_fonts(self.font_defs_for_theme(target).clone());
        }
        self.begin_theme_crossfade(ctx, target, &clean);
        if target != ThemeId::EndfieldIndustrial {
            self.spring_pool.snap("endfield_grid_wipe", 1.0);
            self.endfield_transition.reset();
        }
        if clean.sync_avatar_on_theme_change {
            self.live2d_state.sync_theme(target);
            self.live2d_bank.sync_theme(ctx, target);
            self.sync_stage_actor(target);
        }
        if clean.motion_mode != theme::MotionMode::Off {
            ctx.request_repaint();
        }
    }

    /// Wave 9 P1-17 / P1-21：解析当前主题受控本地目录并热加载目录内 `embeddedFonts`、相对路径 SVG 图标与 `sceneSlots.home.asset` 插画。
    /// 场景纹理缓存 key 绑定 `assetDigest`（缺失时使用文件 `mtime + len` 指纹），确保同 ID 同路径替换图片立即刷新纹理。
    pub(crate) fn refresh_theme_runtime_dir_assets(
        &mut self,
        ctx: &egui::Context,
        theme_id: &str,
        asset_digest: Option<&str>,
    ) {
        let theme_dir =
            resolve_controlled_theme_dir(&self.prefs_dir, self.cfg.app_root.as_deref(), theme_id);
        let base_fonts = self
            .font_defs_for_theme(self.theme_runtime_v11.active().base_theme)
            .clone();
        let _ = self
            .theme_runtime_v11
            .resolve_and_install_active_fonts_with_dir(
                ctx,
                &base_fonts,
                theme_dir.as_deref(),
            );
        let svg_map =
            collect_theme_icon_svgs_from_dir(&mut self.theme_runtime_v11, theme_dir.as_deref());
        theme::set_active_theme_icon_svgs(svg_map);

        if let Some(scene_path) = self
            .theme_runtime_v11
            .resolve_scene_asset_path(theme_runtime_v11::SceneSlotKind::Home, theme_dir.as_deref())
        {
            let cache_key = compute_scene_texture_cache_key(theme_id, asset_digest, &scene_path);
            let same_cached = self
                .custom_scene_home_tex
                .as_ref()
                .is_some_and(|(k, _, _)| k == &cache_key);
            if !same_cached {
                self.custom_scene_home_tex =
                    load_theme_scene_texture(ctx, theme_id, &scene_path, cache_key);
            }
        } else {
            self.custom_scene_home_tex = None;
        }
    }

    pub(crate) fn queue_core_theme_sync(
        &mut self,
        active_theme_id: String,
        mut overrides: models::ThemeOverridesRemoteDto,
    ) {
        sanitize_overrides_for_core_sync(&mut overrides);
        if is_desktop_only_theme_id(&active_theme_id) {
            // 桌面端独占主题仅保存在本地 desktop-prefs.json，不向 Core 发 POST /api/themes/active
            self.pending_core_theme_intent = None;
            self.core_theme_sync_retry_count = 0;
            self.core_theme_sync_next_retry_at = None;
            let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
            self.theme_center.remote_sync_status =
                Some(("桌面独占主题仅保存在本地配置".to_string(), true));
            return;
        }
        let request_id = self.next_core_theme_request_id;
        self.next_core_theme_request_id = request_id.saturating_add(1);
        let intent = PendingCoreThemeIntent {
            request_id,
            active_theme_id,
            overrides,
        };
        self.pending_core_theme_intent = Some(intent.clone());
        self.core_theme_sync_retry_count = 0;
        self.core_theme_sync_next_retry_at = None;
        let _ = save_pending_core_theme_intent(&self.prefs_dir, Some(&intent));
        self.send_pending_core_theme_sync();
    }

    pub(crate) fn send_pending_core_theme_sync(&mut self) {
        if self.core_theme_sync_in_flight.is_some() {
            return;
        }
        if self
            .core_theme_sync_next_retry_at
            .is_some_and(|next_at| Instant::now() < next_at)
        {
            return;
        }
        let Some(mut intent) = self.pending_core_theme_intent.clone() else {
            return;
        };
        if is_desktop_only_theme_id(&intent.active_theme_id) {
            self.pending_core_theme_intent = None;
            self.core_theme_sync_retry_count = 0;
            self.core_theme_sync_next_retry_at = None;
            let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
            return;
        }
        if sanitize_overrides_for_core_sync(&mut intent.overrides) {
            self.pending_core_theme_intent = Some(intent.clone());
            let _ = save_pending_core_theme_intent(&self.prefs_dir, Some(&intent));
        }
        let expected_revision = self
            .remote_theme_known_revision
            .or(self.confirmed_core_theme_revision);
        self.core_theme_sync_in_flight = Some(intent.request_id);
        self.core_theme_inflight_expected_revision = expected_revision;
        self.api.set_active_theme_remote_with_request_id(
            intent.active_theme_id,
            intent.overrides,
            expected_revision,
            Some(intent.request_id),
        );
    }

    pub(crate) fn confirm_core_theme_revision(&mut self, revision: u64) {
        if revision == 0 {
            return;
        }
        self.confirmed_core_theme_revision = Some(
            self.confirmed_core_theme_revision
                .map_or(revision, |prev| prev.max(revision)),
        );
        self.remote_theme_known_revision = Some(revision);
        let _ = save_core_theme_revision(
            &self.prefs_dir,
            self.confirmed_core_theme_revision,
        );
    }

    pub(crate) fn confirm_pending_core_theme_intent(&mut self, request_id: u64, revision: u64) {
        if self
            .pending_core_theme_intent
            .as_ref()
            .is_some_and(|intent| intent.request_id == request_id)
        {
            self.pending_core_theme_intent = None;
            self.core_theme_sync_retry_count = 0;
            self.core_theme_sync_next_retry_at = None;
            let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
        }
        self.confirm_core_theme_revision(revision);
    }

    pub(crate) fn clear_pending_core_theme_intent_with_invalid_palette(&mut self, purge_palette_override: bool) {
        self.pending_core_theme_intent = None;
        self.core_theme_sync_retry_count = 0;
        self.core_theme_sync_next_retry_at = None;
        let _ = save_pending_core_theme_intent(&self.prefs_dir, None);
        if purge_palette_override && self.explicit_theme_overrides.palette_theme_id.is_some() {
            self.explicit_theme_overrides.palette_theme_id = None;
            let _ = save_desktop_explicit_theme_overrides_in_dir(
                &self.prefs_dir,
                &self.explicit_theme_overrides,
            );
        }
    }

    pub(crate) fn handle_core_theme_sync_result(
        &mut self,
        ctx: &egui::Context,
        request_id: Option<u64>,
        result: Result<models::ThemeActiveSyncResponse, String>,
    ) {
        let matching_ticket = request_id
            .filter(|id| self.core_theme_sync_in_flight == Some(*id));
        let expected_revision = matching_ticket
            .and_then(|_| self.core_theme_inflight_expected_revision.take());
        if matching_ticket.is_some() {
            self.core_theme_sync_in_flight = None;
        }

        match result {
            Ok(response) if response.ok && !response.conflict => {
                self.core_theme_sync_retry_count = 0;
                self.core_theme_sync_next_retry_at = None;
                let mut dto = response.snapshot.as_ref().and_then(|value| {
                    (!catalog_entry_audit_rejected(value))
                        .then(|| {
                            serde_json::from_value::<
                                theme_runtime_v11::ThemeSnapshotRemoteDto,
                            >(value.clone())
                            .ok()
                        })
                        .flatten()
                });
                let mut revision = response
                    .state
                    .as_ref()
                    .map_or(0, |state| state.revision);
                if let Some(snapshot) = dto.as_ref() {
                    revision = revision.max(snapshot.revision);
                }
                if revision == 0 {
                    revision = expected_revision.map_or(0, |expected| expected.saturating_add(1));
                }
                let confirmed_ticket = matching_ticket.filter(|ticket| {
                    self.pending_core_theme_intent
                        .as_ref()
                        .is_some_and(|intent| intent.request_id == *ticket)
                });
                if let Some(ticket) = confirmed_ticket {
                    self.confirm_pending_core_theme_intent(ticket, revision);
                } else {
                    self.confirm_core_theme_revision(revision);
                }

                if let Some(snapshot) = dto.as_mut() {
                    if snapshot.revision == 0 {
                        snapshot.revision = revision;
                    }
                    if snapshot.revision > 0 {
                        self.remote_theme_known_revision = Some(snapshot.revision);
                    }
                    self.remote_theme_snapshots
                        .insert(snapshot.active_theme_id.clone(), snapshot.clone());
                }
                if let Some(ts) = response
                    .state
                    .as_ref()
                    .and_then(|state| state.updated_at.as_deref())
                    .map(str::trim)
                    .filter(|ts| !ts.is_empty())
                {
                    self.last_remote_theme_updated_at = Some(ts.to_string());
                }
                if let Some(snapshot) = dto.as_ref() {
                    self.last_remote_theme_rev_digest =
                        Some((snapshot.revision, snapshot.effective_digest()));
                    if self.pending_core_theme_intent.is_none()
                        && !self.theme_center.is_previewing()
                    {
                        let _ = self.apply_remote_theme_snapshot_dto(ctx, snapshot, None, true);
                    }
                }
                if !response.themes.is_empty() {
                    let active_id = response
                        .state
                        .as_ref()
                        .map(|state| state.active_theme_id.as_str());
                    for raw_entry in &response.themes {
                        if let Some(theme_id) = raw_entry
                            .get("id")
                            .and_then(|value| value.as_str())
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                        {
                            if let Some(entry_dto) =
                                extract_snapshot_dto_from_catalog_entry(theme_id, raw_entry)
                            {
                                self.remote_theme_snapshots
                                    .insert(theme_id.to_string(), entry_dto);
                            } else if catalog_entry_audit_rejected(raw_entry) {
                                self.remote_theme_snapshots.remove(theme_id);
                            }
                        }
                    }
                    self.theme_center
                        .update_remote_themes_from_values(&response.themes, active_id);
                }
                if self.pending_core_theme_intent.is_some() {
                    self.theme_center.remote_sync_status = Some((
                        "较新的本地主题选择仍在等待 Core 确认".to_string(),
                        false,
                    ));
                    self.send_pending_core_theme_sync();
                } else {
                    self.theme_center.remote_sync_status =
                        Some(("已同步 Core".to_string(), true));
                }
            }
            Ok(response) => {
                if let Some(state) = response.state.as_ref() {
                    self.remote_theme_known_revision = Some(state.revision);
                }
                let status_code = if response.conflict && response.status_code == 0 {
                    409
                } else {
                    response.status_code
                };
                let err_msg = response.error.as_deref();
                let now = Instant::now();
                match decide_core_theme_sync_failure(
                    status_code,
                    response.conflict,
                    err_msg,
                    self.core_theme_sync_retry_count,
                ) {
                    CoreThemeSyncFailureDecision::DropPermanent { purge_palette } => {
                        let msg = response.error.unwrap_or_else(|| {
                            format!("Core 拒绝该主题配置 (HTTP {status_code})，已停止同步重试")
                        });
                        eprintln!(
                            "[theme-sync] 永久客户端错误 (HTTP {status_code})，已清除 pendingCoreThemeIntent 且不再重试: {msg}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(purge_palette);
                        self.theme_center.remote_sync_status = Some((msg.clone(), false));
                        self.show_toast(msg, false);
                    }
                    CoreThemeSyncFailureDecision::RetryAfter {
                        next_retry_count,
                        delay,
                    } => {
                        self.core_theme_sync_retry_count = next_retry_count;
                        self.core_theme_sync_next_retry_at = Some(now + delay);
                        let msg = response.error.unwrap_or_else(|| {
                            format!(
                                "Core 主题同步冲突/暂不可用，将于 {}s 后重试（第 {next_retry_count}/3 次）",
                                delay.as_secs()
                            )
                        });
                        eprintln!(
                            "[theme-sync] 临时错误 (HTTP {status_code})，退避 {}s 后进行第 {next_retry_count}/3 次重试: {msg}",
                            delay.as_secs()
                        );
                        self.theme_center.remote_sync_status = Some((msg.clone(), false));
                        self.show_toast(msg, false);
                    }
                    CoreThemeSyncFailureDecision::GiveUpExhausted => {
                        let msg = response.error.unwrap_or_else(|| {
                            "Core 主题同步连续重试 3 次仍未成功，已放弃并保留本地偏好".to_string()
                        });
                        eprintln!(
                            "[theme-sync] 达到最大重试上限 (3 次，HTTP {status_code})，已放弃并清除 pendingCoreThemeIntent: {msg}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(false);
                        self.theme_center.remote_sync_status = Some((msg.clone(), false));
                        self.show_toast(msg, false);
                    }
                }
            }
            Err(error) => {
                let now = Instant::now();
                match decide_core_theme_sync_failure(
                    0,
                    false,
                    Some(error.as_str()),
                    self.core_theme_sync_retry_count,
                ) {
                    CoreThemeSyncFailureDecision::DropPermanent { purge_palette } => {
                        eprintln!(
                            "[theme-sync] 不可恢复错误，已清除 pendingCoreThemeIntent: {error}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(purge_palette);
                        self.theme_center.remote_sync_status =
                            Some((format!("主题同步已停止：{error}"), false));
                    }
                    CoreThemeSyncFailureDecision::RetryAfter {
                        next_retry_count,
                        delay,
                    } => {
                        self.core_theme_sync_retry_count = next_retry_count;
                        self.core_theme_sync_next_retry_at = Some(now + delay);
                        eprintln!(
                            "[theme-sync] 网络/临时错误，退避 {}s 后第 {next_retry_count}/3 次重试: {error}",
                            delay.as_secs()
                        );
                        self.theme_center.remote_sync_status = Some((
                            format!(
                                "离线 · {}s 后重试同步（{next_retry_count}/3）",
                                delay.as_secs()
                            ),
                            false,
                        ));
                        self.show_toast(format!("Core 主题同步暂不可用：{error}"), false);
                    }
                    CoreThemeSyncFailureDecision::GiveUpExhausted => {
                        eprintln!(
                            "[theme-sync] 网络同步连续失败 3 次，已放弃并清除 pendingCoreThemeIntent: {error}"
                        );
                        self.clear_pending_core_theme_intent_with_invalid_palette(false);
                        self.theme_center.remote_sync_status = Some((
                            "Core 主题同步已达重试上限，已保留本地配置".to_string(),
                            false,
                        ));
                        self.show_toast(
                            "Core 主题同步连续失败 3 次，已保留本地配置".to_string(),
                            false,
                        );
                    }
                }
            }
        }
    }

    /// Wave 9 P1-18：在不破坏已提交自定义快照的前提下，对自定义 `ThemeKey::Custom` 执行实时预览。
    pub(crate) fn apply_custom_theme_preview_dto(
        &mut self,
        ctx: &egui::Context,
        dto: &theme_runtime_v11::ThemeSnapshotRemoteDto,
        preview_overrides: &ThemeOverrides,
    ) -> bool {
        let snap = theme_runtime_v11::ThemeSnapshot {
            revision: dto.revision,
            digest: dto.effective_digest(),
            active_theme_id: dto.active_theme_id.clone(),
            manifest: dto.manifest.clone(),
            overrides: None,
        };
        let Ok(resolved) = self.theme_runtime_v11.begin_preview(&snap) else {
            return false;
        };
        self.theme_center.draft_theme = resolved.base_theme;
        if resolved.base_theme == ThemeId::TideLetterR2
            && resolved.shell_profile.as_deref() != Some("classic")
        {
            self.prepare_shell_for_theme_preview(ThemeId::TideLetterR2);
        } else if let Some(profile) = resolved.shell_profile.as_deref() {
            let mode = match profile {
                "tide-arc" => Some(DesktopShellMode::TideArc),
                "astral-island" => Some(DesktopShellMode::TideArc),
                "classic" => Some(DesktopShellMode::Classic),
                _ => None,
            };
            if let Some(mode) = mode {
                let preset_id = resolved
                    .ui_preset
                    .as_ref()
                    .map(|preset| preset.id.as_str())
                    .unwrap_or(profile);
                let layout = resolved
                    .ui_preset
                    .as_ref()
                    .map(|preset| preset.layout.clone())
                    .unwrap_or(serde_json::Value::Null);
                self.theme_center.preview_ui_preset_with_layout(
                    preset_id,
                    mode,
                    layout,
                );
                self.set_desktop_shell_mode_preview(mode);
            }
        }
        ctx.set_fonts(self.font_defs_for_theme(resolved.base_theme).clone());
        let clean = preview_overrides.clone().sanitized();
        self.theme_xfade.active = false;
        theme::set_render_palette_override(None);
        theme::apply_resolved_runtime_theme(ctx, &resolved, &clean);
        self.refresh_theme_runtime_dir_assets(
            ctx,
            resolved.key.as_str(),
            dto.asset_digest
                .as_deref()
                .or(Some(resolved.digest.as_str())),
        );
        ctx.request_repaint();
        true
    }

    /// 经由 Wave 9-B `theme_runtime_v11::DynamicThemeRuntime::apply_remote_snapshot` 解析并热应用
    /// Core `ThemeSnapshotRemoteDto`（完整消费 `revision` / `manifestDigest` / `assetDigest` / `digest` / 可空 `overrides`，
    /// 绝不读取上一主题 `active_theme_overrides()` 跨主题污染新主题 manifest 的 `fontScale`/`motion`，
    /// 并加载 `<dataDir>/themes/<id>` 字体/SVG/场景资产 + 持久化 `ThemeKey` 快照与稀疏 `explicitThemeOverrides`）。
    pub(crate) fn apply_remote_theme_snapshot_dto(
        &mut self,
        ctx: &egui::Context,
        dto: &theme_runtime_v11::ThemeSnapshotRemoteDto,
        explicit_override_for_call: Option<&models::ExplicitUserThemeOverrides>,
        persist_local: bool,
    ) -> bool {
        let previous_key = self.theme_runtime_v11.active().key.clone();
        let previous_shell_profile = self.theme_runtime_v11.active().shell_profile.clone();
        let previous_ui_preset = self.theme_runtime_v11.active().ui_preset.clone();
        match self.theme_runtime_v11.apply_remote_snapshot(dto) {
            Ok(resolved) => {
                let runtime_profile_changed = previous_key != resolved.key
                    || previous_shell_profile != resolved.shell_profile
                    || previous_ui_preset != resolved.ui_preset;
                if runtime_profile_changed {
                    let declared_profile = resolved.shell_profile.as_deref();
                    let mode = match declared_profile {
                        Some("classic") => Some(DesktopShellMode::Classic),
                        Some("tide-arc" | "astral-island") => Some(DesktopShellMode::TideArc),
                        Some(_) => None,
                        None if theme_runtime_v11::theme_has_refactored_ui(
                            resolved.key.as_str(),
                            resolved.ui_preset.as_ref().map(|preset| preset.shell_profile.as_str()),
                        ) => Some(DesktopShellMode::TideArc),
                        None => None,
                    };
                    if let Some(mode) = mode {
                        let preset_id = resolved.ui_preset.as_ref().map(|preset| preset.id.as_str())
                            .or(declared_profile)
                            .unwrap_or("tide-arc");
                        if persist_local {
                            self.set_desktop_shell_mode(mode);
                            if let Some(preset) = resolved.ui_preset.as_ref() {
                                self.theme_center.commit_ui_preset_with_layout(
                                    preset_id,
                                    mode,
                                    preset.layout.clone(),
                                );
                            } else {
                                self.theme_center.commit_ui_preset(preset_id);
                            }
                            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, preset_id);
                            let _ = save_desktop_ui_preset_layout_pref(
                                &self.prefs_dir,
                                &self.theme_center.persisted_ui_preset_layout,
                            );
                        } else {
                            if let Some(preset) = resolved.ui_preset.as_ref() {
                                self.theme_center.preview_ui_preset_with_layout(
                                    preset_id,
                                    mode,
                                    preset.layout.clone(),
                                );
                            } else {
                                self.theme_center.preview_ui_preset(preset_id, mode);
                            }
                            self.set_desktop_shell_mode_preview(mode);
                        }
                        self.tide_r2.set_view(if self.tab == WorkspaceTab::Settings
                            && self.settings.sub_tab == SettingsSubTab::ThemeCenter
                        {
                            tide_r2::TideR2View::Workspace
                        } else {
                            tide_r2::TideR2View::Home
                        });
                    }
                }
                let explicit = explicit_override_for_call
                    .cloned()
                    .unwrap_or_else(|| self.explicit_theme_overrides.clone());
                let effective_ov = resolve_theme_switch_overrides(
                    &explicit,
                    dto.overrides.as_ref(),
                    resolved.typography.scale,
                    resolved.motion,
                );
                self.theme_xfade.active = false;
                theme::set_render_palette_override(None);
                ctx.set_fonts(self.font_defs_for_theme(resolved.base_theme).clone());
                if resolved.key.is_custom() {
                    theme::apply_resolved_runtime_theme(ctx, &resolved, &effective_ov);
                    self.refresh_theme_runtime_dir_assets(
                        ctx,
                        resolved.key.as_str(),
                        dto.asset_digest
                            .as_deref()
                            .or(Some(resolved.digest.as_str())),
                    );
                    self.committed_custom_snapshot = Some(dto.clone());
                    self.remote_theme_snapshots
                        .insert(resolved.key.as_str().to_string(), dto.clone());
                } else {
                    theme::set_active_theme_icon_svgs(std::collections::HashMap::new());
                    self.custom_scene_home_tex = None;
                    self.committed_custom_snapshot = None;
                    apply_theme_with_overrides(ctx, resolved.base_theme, &effective_ov);
                }
                if dto.revision > 0 {
                    self.remote_theme_known_revision = Some(
                        self.remote_theme_known_revision
                            .map_or(dto.revision, |prev| prev.max(dto.revision)),
                    );
                }
                if effective_ov.sync_avatar_on_theme_change {
                    self.live2d_state.sync_theme(resolved.base_theme);
                    self.live2d_bank.sync_theme(ctx, resolved.base_theme);
                    self.sync_stage_actor(resolved.base_theme);
                }
                self.theme_center.sync_external_committed_key(
                    resolved.key.clone(),
                    resolved.base_theme,
                    effective_ov.clone(),
                );
                self.last_remote_theme_rev_digest = Some((dto.revision, dto.effective_digest()));
                if persist_local {
                    let snap_val = serde_json::to_value(dto).ok();
                    let _ = save_desktop_theme_key_pref(
                        &self.prefs_dir,
                        &resolved.key,
                        resolved.base_theme,
                        snap_val.as_ref(),
                    );
                    let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &effective_ov);
                    let _ =
                        save_desktop_explicit_theme_overrides_in_dir(&self.prefs_dir, &explicit);
                    if dto.revision > 0 {
                        self.confirmed_core_theme_revision = Some(
                            self.confirmed_core_theme_revision
                                .map_or(dto.revision, |prev| prev.max(dto.revision)),
                        );
                        let _ = save_core_theme_revision(
                            &self.prefs_dir,
                            self.confirmed_core_theme_revision,
                        );
                    }
                }
                ctx.request_repaint();
                true
            }
            Err(_) => false,
        }
    }

    /// 触发 320ms 棱镜虹光斜扫换魂转场（在 `MotionMode::Off` 或极简低功耗模式自动静音跳过）。
    pub(crate) fn trigger_p3r_prism_wipe(
        &mut self,
        from_accent: Color32,
        to_accent: Color32,
        motion: theme::MotionMode,
    ) {
        if self.low_power_lite_mode || motion == theme::MotionMode::Off {
            self.p3r_wipe_progress = 1.0;
            return;
        }
        self.p3r_wipe_from_color = from_accent;
        self.p3r_wipe_to_color = to_accent;
        self.p3r_wipe_progress = 0.0;
    }

    /// 推断当前 P3R 激活角色 ID（如 `"gemini"` / `"deepseek"` / `"gpt"` ... `"glm"`）与当前画风（攻/立）。
    pub(crate) fn current_p3r_cast_and_style(&self) -> (String, ui_assets::P3rWallpaperStyle) {
        let ov = active_theme_overrides();
        resolve_p3r_cast_and_style(
            ov.p3r_cast_id.as_deref(),
            ov.p3r_wallpaper_slug.as_deref(),
            self.theme_center.p3r_style_filter,
        )
    }

    /// 左侧 01-09 换魂色环或「攻/立」速切一键换魂：
    /// 同步切换 P3R 角色色板 + 对应画风高清壁纸 + 320ms 棱镜虹光斜扫 + 原子落盘！
    pub(crate) fn switch_p3r_soul_cast(
        &mut self,
        ctx: &egui::Context,
        raw_cast_id: &str,
        style_override: Option<ui_assets::P3rWallpaperStyle>,
    ) {
        let prev_accent = active_palette().accent_primary;
        let (_, cur_style) = self.current_p3r_cast_and_style();
        let target_style = style_override.unwrap_or(cur_style);
        self.theme_center.p3r_style_filter = target_style;

        let norm_cast = theme::normalize_p3r_cast_id(raw_cast_id)
            .unwrap_or("deepseek")
            .to_string();
        if let Some(index) = theme::P3R_CAST_THEMES
            .iter()
            .position(|cast| cast.id == norm_cast)
        {
            self.theme_center.p3r_selected_idx = index;
        }
        let target_slug = self
            .find_p3r_wallpaper_for_cast(&norm_cast)
            .map(|wp| wp.slug.clone());
        let clean = p3r_cast_overrides(
            &active_theme_overrides(),
            &norm_cast,
            target_slug.as_deref(),
        );
        let next_accent = theme::effective_palette_for(ThemeId::P3rReload, &clean).accent_primary;
        self.trigger_p3r_prism_wipe(prev_accent, next_accent, clean.motion_mode);
        self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
        self.last_p3r_cast = clean.p3r_cast_id.clone();
        self.theme_center
            .sync_external_committed(ThemeId::P3rReload, clean.clone());
        self.committed_custom_snapshot = None;
        self.apply_theme_live(ctx, ThemeId::P3rReload, &clean);
        self.explicit_theme_overrides.p3r_cast_id = clean.p3r_cast_id.clone();
        self.explicit_theme_overrides.p3r_wallpaper_slug = clean.p3r_wallpaper_slug.clone();
        let _ = save_desktop_theme_pref(&self.prefs_dir, ThemeId::P3rReload);
        let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
        let _ = save_desktop_explicit_theme_overrides_in_dir(
            &self.prefs_dir,
            &self.explicit_theme_overrides,
        );
        let remote_ov = self
            .explicit_theme_overrides
            .to_remote_dto(clean.sync_avatar_on_theme_change);
        self.queue_core_theme_sync(
            ThemeId::P3rReload.as_str().to_string(),
            remote_ov,
        );

        let style_zh = match target_style {
            ui_assets::P3rWallpaperStyle::AllOut => "总攻击",
            ui_assets::P3rWallpaperStyle::Portrait => "负空间立绘",
        };
        let char_label = theme::p3r_cast_spec(&norm_cast)
            .map(|s| format!("{} {}", s.num, s.name_zh))
            .unwrap_or_else(|| norm_cast.clone());
        self.show_toast(format!("已换魂「{char_label} · {style_zh}」"), true);
        ctx.request_repaint();
    }

    /// 切换「攻（16:9 总攻击）⇄ 立（负空间立绘）」双画风并触发棱镜虹光斜扫。
    pub(crate) fn toggle_p3r_wallpaper_style(&mut self, ctx: &egui::Context) {
        let (cast_id, cur_style) = self.current_p3r_cast_and_style();
        let next_style = match cur_style {
            ui_assets::P3rWallpaperStyle::AllOut => ui_assets::P3rWallpaperStyle::Portrait,
            ui_assets::P3rWallpaperStyle::Portrait => ui_assets::P3rWallpaperStyle::AllOut,
        };
        self.switch_p3r_soul_cast(ctx, &cast_id, Some(next_style));
    }

    /// 根据 P3R 角色 ID 自动在本地壁纸目录中匹配对应壁纸条目（兼容 `"gpt"` <-> `"chatgpt"`，优先当前画风）。
    pub(crate) fn find_p3r_wallpaper_for_cast(&self, cast_id: &str) -> Option<&ui_assets::P3rWallpaperEntry> {
        let matches_char = |e: &ui_assets::P3rWallpaperEntry| -> bool {
            e.character_id.eq_ignore_ascii_case(cast_id)
                || (cast_id == "gpt" && e.character_id.eq_ignore_ascii_case("chatgpt"))
                || theme::normalize_p3r_cast_id(e.character_id) == Some(cast_id)
        };
        let preferred = self.theme_center.p3r_style_filter;
        self.p3r_wallpapers
            .entries()
            .iter()
            .find(|e| matches_char(e) && e.style == preferred)
            .or_else(|| {
                self.p3r_wallpapers
                    .entries()
                    .iter()
                    .find(|e| matches_char(e))
            })
    }

    /// 识别形如 `"p3r-<char>"`（例如 `"p3r-claude"`、`"p3r-gpt"`）的远端/社区主题 ID，
    /// 直接切换原生桌面端至 `ThemeId::P3rReload` + 对应角色完整色板 + 匹配高清壁纸 + 对角线斜切转场。
    pub(crate) fn try_apply_p3r_cast_theme_by_id(&mut self, ctx: &egui::Context, theme_id: &str) -> bool {
        let trimmed = theme_id.trim().to_ascii_lowercase();
        let has_p3r_prefix = trimmed.starts_with("p3r-") || trimmed.starts_with("p3r_");
        if !has_p3r_prefix {
            return false;
        }
        let Some(cast_id) = theme::normalize_p3r_cast_id(&trimmed) else {
            return false;
        };
        let target_slug = self
            .find_p3r_wallpaper_for_cast(cast_id)
            .map(|wp| wp.slug.clone());
        let clean = p3r_cast_overrides(
            &self.theme_center.draft_overrides,
            cast_id,
            target_slug.as_deref(),
        );
        let prev_accent = active_palette().accent_primary;
        let next_accent = theme::effective_palette_for(ThemeId::P3rReload, &clean).accent_primary;
        self.trigger_p3r_prism_wipe(prev_accent, next_accent, clean.motion_mode);
        self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
        self.last_p3r_cast = clean.p3r_cast_id.clone();
        self.theme_center
            .sync_external_committed(ThemeId::P3rReload, clean.clone());
        self.theme_center.active_remote_theme_id = Some(theme_id.to_string());
        self.committed_custom_snapshot = None;
        self.apply_theme_live(ctx, ThemeId::P3rReload, &clean);
        self.explicit_theme_overrides.p3r_cast_id = clean.p3r_cast_id.clone();
        self.explicit_theme_overrides.p3r_wallpaper_slug = clean.p3r_wallpaper_slug.clone();
        let _ = save_desktop_theme_pref(&self.prefs_dir, ThemeId::P3rReload);
        let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
        let _ = save_desktop_explicit_theme_overrides_in_dir(
            &self.prefs_dir,
            &self.explicit_theme_overrides,
        );
        let remote_ov = self
            .explicit_theme_overrides
            .to_remote_dto(clean.sync_avatar_on_theme_change);
        self.queue_core_theme_sync(
            theme_id.to_string(),
            remote_ov,
        );
        let label = theme::p3r_cast_spec(cast_id)
            .map(|s| format!("{} {} · {}", s.num, s.name_zh, s.title_zh))
            .unwrap_or_else(|| theme_id.to_string());
        self.show_toast(format!("已原生变身 P3R 主题「{label}」"), true);
        true
    }

    pub(crate) fn handle_theme_center_action(&mut self, ctx: &egui::Context, action: ThemeCenterAction) {
        match action {
            ThemeCenterAction::SetUiPreset(preset) => {
                let was_classic = self.shell_mode == DesktopShellMode::Classic;
                self.set_desktop_ui_preset(&preset);
                self.tide_r2.set_view(if self.shell_mode == DesktopShellMode::Classic
                    || (self.tab == WorkspaceTab::Settings
                        && self.settings.sub_tab == SettingsSubTab::ThemeCenter)
                {
                    tide_r2::TideR2View::Workspace
                } else if was_classic {
                    tide_r2::TideR2View::Home
                } else {
                    self.tide_r2.view
                });
                ctx.request_repaint();
            }
            ThemeCenterAction::ExportUiPreset(manifest) => {
                let json = serde_json::to_string_pretty(&serde_json::json!({
                    "schema": "agentsoul.ui-preset/v1.2",
                    "manifest": manifest,
                }))
                .unwrap_or_else(|_| "{}".to_string());
                ctx.copy_text(json);
                self.theme_center.package_busy = true;
                self.api.package_theme(serde_json::json!({ "manifest": manifest }));
                self.theme_center.set_feedback(
                    "已复制 UI 预设 JSON，并开始生成 .soultheme 包",
                    true,
                    self.elapsed,
                );
            }
            ThemeCenterAction::EnableTideLetter => {
                self.apply_and_persist_theme(ctx, ThemeId::TideLetterR2);
            }
            ThemeCenterAction::RestoreOriginalInterface => {
                self.restore_original_interface(ctx);
            }
            ThemeCenterAction::Preview {
                theme,
                mut overrides,
            } => {
                if self.low_power_lite_mode {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.show_toast("请先退出纯白极简模式再试穿", false);
                    return;
                }
                let preview_shell = if theme == ThemeId::TideLetterR2 {
                    DesktopShellMode::TideArc
                } else {
                    self.theme_center.draft_shell_mode
                };
                let preset_id = if theme == ThemeId::TideLetterR2 {
                    "tide-arc".to_string()
                } else {
                    self.theme_center.draft_ui_preset.clone()
                };
                let preset_layout = if theme == ThemeId::TideLetterR2 {
                    theme_runtime_v11::normalize_ui_preset(
                        &serde_json::Value::String("tide-arc".to_string()),
                        None,
                    )
                    .map(|preset| preset.layout)
                    .unwrap_or(serde_json::Value::Null)
                } else {
                    self.theme_center.draft_ui_preset_layout.clone()
                };
                self.theme_center.preview_ui_preset_with_layout(
                    &preset_id,
                    preview_shell,
                    preset_layout,
                );
                self.set_desktop_shell_mode_preview(preview_shell);
                if theme == ThemeId::TideLetterR2 {
                    self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
                }
                // Wave 9 P1-19：首次进入预览时保存显式覆盖快照，撤销时完整还原，杜绝未保存编辑污染下次切换
                if self.preview_explicit_overrides_snapshot.is_none() {
                    self.preview_explicit_overrides_snapshot =
                        Some(self.explicit_theme_overrides.clone());
                }
                if theme == ThemeId::P3rReload {
                    if let Some(cast_id) = overrides.p3r_cast_id.as_deref() {
                        let cast_changed = self
                            .last_p3r_cast
                            .as_deref()
                            .map_or(true, |last| !last.eq_ignore_ascii_case(cast_id));
                        if cast_changed {
                            if overrides.p3r_wallpaper_slug.as_deref().is_none_or(|slug| slug.is_empty()) {
                                overrides.p3r_wallpaper_slug = self.find_p3r_wallpaper_for_cast(cast_id)
                                    .map(|wallpaper| wallpaper.slug.clone());
                            }
                            self.theme_center.draft_overrides = overrides.clone();
                        }
                    }
                }
                self.last_p3r_cast = overrides.p3r_cast_id.clone();
                self.last_p3r_slug = overrides.p3r_wallpaper_slug.clone();
                let prev_eff = active_theme_overrides();
                self.explicit_theme_overrides
                    .record_diff_from(&prev_eff, &overrides);
                let target_key = self.theme_center.active_theme_key().clone();
                if let theme_runtime_v11::ThemeKey::Custom(ref custom_id) = target_key {
                    let dto_opt = self
                        .committed_custom_snapshot
                        .as_ref()
                        .filter(|d| d.active_theme_id == *custom_id)
                        .cloned()
                        .or_else(|| self.remote_theme_snapshots.get(custom_id).cloned())
                        .or_else(|| {
                            custom_id
                                .eq_ignore_ascii_case("tide-r2")
                                .then(tide_r2_local_snapshot)
                        });
                    let Some(dto) = dto_opt else {
                        self.preview_explicit_overrides_snapshot = None;
                        self.theme_center.revert_preview_key();
                        self.theme_runtime_v11.cancel_preview();
                        self.set_desktop_shell_mode_preview(
                            self.theme_center.draft_shell_mode,
                        );
                        self.show_toast(
                            format!("自定义主题「{custom_id}」缺少可验证快照，已取消试穿"),
                            false,
                        );
                        return;
                    };
                    if !self.apply_custom_theme_preview_dto(ctx, &dto, &overrides) {
                        self.preview_explicit_overrides_snapshot = None;
                        self.theme_center.revert_preview_key();
                        self.theme_runtime_v11.cancel_preview();
                        self.set_desktop_shell_mode_preview(
                            self.theme_center.draft_shell_mode,
                        );
                        self.show_toast(
                            format!("自定义主题「{custom_id}」校验失败，已取消试穿"),
                            false,
                        );
                    }
                    return;
                }
                let was_endfield = active_theme() == ThemeId::EndfieldIndustrial;
                if theme == ThemeId::P3rReload
                    && (active_theme() != ThemeId::P3rReload
                        || overrides.p3r_wallpaper_slug != self.last_p3r_slug
                        || overrides.p3r_cast_id != self.last_p3r_cast)
                {
                    let prev_accent = active_palette().accent_primary;
                    let next_accent =
                        theme::effective_palette_for(ThemeId::P3rReload, &overrides).accent_primary;
                    self.trigger_p3r_prism_wipe(prev_accent, next_accent, overrides.motion_mode);
                    self.last_p3r_slug = overrides.p3r_wallpaper_slug.clone();
                    self.last_p3r_cast = overrides.p3r_cast_id.clone();
                }
                self.apply_theme_live(ctx, theme, &overrides);
                if !was_endfield && theme == ThemeId::EndfieldIndustrial {
                    self.endfield_transition.trigger(
                        "SEC-13 // ENDFIELD",
                        1.0,
                        overrides.motion_mode,
                        self.low_power_lite_mode,
                    );
                }
            }
            ThemeCenterAction::PreviewStore {
                theme,
                key,
                overrides,
                manifest,
            } => {
                if self.low_power_lite_mode {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.show_toast("请先退出纯白极简模式再试穿", false);
                    return;
                }
                let baseline_shell = if theme == ThemeId::TideLetterR2 {
                    DesktopShellMode::TideArc
                } else {
                    self.theme_center.draft_shell_mode
                };
                let baseline_preset = self.theme_center.draft_ui_preset.clone();
                let baseline_layout = self.theme_center.draft_ui_preset_layout.clone();
                self.theme_center.preview_ui_preset_with_layout(
                    &baseline_preset,
                    baseline_shell,
                    baseline_layout,
                );
                self.set_desktop_shell_mode_preview(baseline_shell);
                let Some(manifest) = manifest else {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.set_desktop_shell_mode_preview(
                        self.theme_center.draft_shell_mode,
                    );
                    self.show_toast("商店主题缺少 manifest，已取消试穿", false);
                    return;
                };
                let snap = theme_runtime_v11::ThemeSnapshot {
                    revision: 0,
                    digest: format!("store-preview:{}", key.as_str()),
                    active_theme_id: key.as_str().to_string(),
                    manifest,
                    overrides: None,
                };
                if theme_runtime_v11::resolve_theme_snapshot(&snap).is_err() {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.set_desktop_shell_mode_preview(
                        self.theme_center.draft_shell_mode,
                    );
                    self.show_toast("商店主题 manifest 校验失败，已取消试穿", false);
                    return;
                }
                let dto = theme_runtime_v11::ThemeSnapshotRemoteDto {
                    schema: Some("agentsoul.theme-snapshot/v1".to_string()),
                    revision: 0,
                    digest: Some(snap.digest),
                    manifest_digest: None,
                    asset_digest: None,
                    active_theme_id: snap.active_theme_id,
                    manifest: snap.manifest,
                    overrides: None,
                    updated_at: None,
                };
                if !self.apply_custom_theme_preview_dto(ctx, &dto, &overrides) {
                    self.preview_explicit_overrides_snapshot = None;
                    self.theme_center.revert_preview_key();
                    self.theme_runtime_v11.cancel_preview();
                    self.set_desktop_shell_mode_preview(
                        self.theme_center.draft_shell_mode,
                    );
                    self.show_toast("商店主题无法应用，已取消试穿", false);
                }
            }
            ThemeCenterAction::ApplyAndSave { theme, overrides } => {
                let target_key = self.theme_center.active_theme_key().clone();
                let custom_dto = if let theme_runtime_v11::ThemeKey::Custom(custom_id) = &target_key {
                    let dto = self
                        .committed_custom_snapshot
                        .as_ref()
                        .filter(|d| d.active_theme_id == *custom_id)
                        .cloned()
                        .or_else(|| self.remote_theme_snapshots.get(custom_id).cloned())
                        .or_else(|| {
                            custom_id
                                .eq_ignore_ascii_case("tide-r2")
                                .then(tide_r2_local_snapshot)
                        });
                    let Some(dto) = dto else {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」缺少可验证快照，未应用或保存"),
                            false,
                        );
                        return;
                    };
                    if theme_runtime_v11::resolve_remote_theme_snapshot(&dto).is_err() {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」快照校验失败，未应用或保存"),
                            false,
                        );
                        return;
                    }
                    Some(dto)
                } else {
                    None
                };
                self.exit_lite_mode_for_explicit_theme();
                self.preview_explicit_overrides_snapshot = None;
                if theme != ThemeId::TideLetterR2 && active_theme() == ThemeId::TideLetterR2 {
                    self.pre_tide_restore = None;
                    let _ = save_tide_arc_restore_pref(&self.prefs_dir, None);
                }
                self.prepare_shell_for_theme(theme);
                let prev_eff = active_theme_overrides();
                let clean = overrides.sanitized();
                self.explicit_theme_overrides
                    .record_diff_from(&prev_eff, &clean);
                if clean.palette_theme_id.is_none() {
                    self.explicit_theme_overrides.palette_theme_id = None;
                }
                if clean.sync_avatar_on_theme_change {
                    self.avatar_custom_active = false;
                }
                let remote_ov = self
                    .explicit_theme_overrides
                    .to_remote_dto(clean.sync_avatar_on_theme_change);

                if let theme_runtime_v11::ThemeKey::Custom(custom_id) = &target_key {
                    let Some(dto) = custom_dto else {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」快照缺失，未覆盖本地主题"),
                            false,
                        );
                        return;
                    };
                    if !self.apply_remote_theme_snapshot_dto(ctx, &dto, None, true) {
                        self.show_toast(
                            format!("自定义主题「{custom_id}」无法解析，未覆盖本地主题"),
                            false,
                        );
                        return;
                    }
                    if custom_id.eq_ignore_ascii_case("tide-r2") {
                        self.tide_r2.set_view(tide_r2::TideR2View::Home);
                        self.show_toast("已应用并保存本地 Tide R2 主题".to_string(), true);
                        return;
                    }
                    self.queue_core_theme_sync(custom_id.clone(), remote_ov);
                    self.show_toast(format!("已应用并保存社区主题「{custom_id}」"), true);
                    return;
                }

                let was_endfield = active_theme() == ThemeId::EndfieldIndustrial;
                if theme == ThemeId::P3rReload
                    && (active_theme() != ThemeId::P3rReload
                        || clean.p3r_wallpaper_slug != self.last_p3r_slug
                        || clean.p3r_cast_id != self.last_p3r_cast)
                {
                    let prev_accent = active_palette().accent_primary;
                    let next_accent =
                        theme::effective_palette_for(ThemeId::P3rReload, &clean).accent_primary;
                    self.trigger_p3r_prism_wipe(prev_accent, next_accent, clean.motion_mode);
                    self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
                    self.last_p3r_cast = clean.p3r_cast_id.clone();
                }
                self.committed_custom_snapshot = None;
                self.apply_theme_live(ctx, theme, &clean);
                if !was_endfield && theme == ThemeId::EndfieldIndustrial {
                    self.endfield_transition.trigger(
                        "SEC-13 // ENDFIELD",
                        1.0,
                        clean.motion_mode,
                        self.low_power_lite_mode,
                    );
                }
                if theme == ThemeId::TideLetterR2 {
                    self.tide_r2.set_view(tide_r2::TideR2View::Home);
                }
                let _ = save_desktop_theme_key_pref(
                    &self.prefs_dir,
                    &theme_runtime_v11::ThemeKey::Builtin(theme),
                    theme,
                    None,
                );
                let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &clean);
                let _ = save_desktop_explicit_theme_overrides_in_dir(
                    &self.prefs_dir,
                    &self.explicit_theme_overrides,
                );
                self.queue_core_theme_sync(
                    theme.as_str().to_string(),
                    remote_ov,
                );
                let toast_name = if theme == ThemeId::P3rReload {
                    clean
                        .p3r_cast_id
                        .as_deref()
                        .and_then(theme::p3r_cast_spec)
                        .map(|s| format!("{} {} · {}", s.num, s.name_zh, s.title_zh))
                        .unwrap_or_else(|| theme.display_name().to_string())
                } else {
                    theme.display_name().to_string()
                };
                self.show_toast(format!("已应用并保存 {toast_name}"), true);
            }
            ThemeCenterAction::RevertPreview { theme, overrides } => {
                if theme == ThemeId::TideLetterR2 {
                    self.tide_r2.set_view(tide_r2::TideR2View::Workspace);
                }
                // Wave 9 P1-19：撤销预览时无条件还原进入预览前的显式覆盖快照，防止已撤销编辑污染下次主题切换
                if let Some(prev_explicit) = self.preview_explicit_overrides_snapshot.take() {
                    self.explicit_theme_overrides = prev_explicit;
                }
                let clean = overrides.sanitized();
                self.last_p3r_slug = clean.p3r_wallpaper_slug.clone();
                self.last_p3r_cast = clean.p3r_cast_id.clone();
                let persisted_key = self.theme_center.persisted_theme_key.clone();
                if let theme_runtime_v11::ThemeKey::Custom(ref custom_id) = persisted_key {
                    self.theme_runtime_v11.cancel_preview();
                    let dto_opt = self
                        .committed_custom_snapshot
                        .as_ref()
                        .filter(|d| d.active_theme_id == *custom_id)
                        .cloned()
                        .or_else(|| self.remote_theme_snapshots.get(custom_id).cloned());
                    if let Some(dto) = dto_opt {
                        if !self.apply_remote_theme_snapshot_dto(ctx, &dto, None, false) {
                            self.show_toast(
                                format!("社区主题「{custom_id}」无法还原，已保留当前状态"),
                                false,
                            );
                            return;
                        }
                        self.set_desktop_shell_mode_preview(
                            self.theme_center.draft_shell_mode,
                        );
                        self.show_toast(
                            format!("已取消试穿并还原至社区主题「{custom_id}」"),
                            true,
                        );
                        return;
                    }
                    self.show_toast(
                        format!("社区主题「{custom_id}」快照缺失，无法安全还原"),
                        false,
                    );
                    return;
                }
                self.apply_theme_live(ctx, theme, &clean);
                self.set_desktop_shell_mode_preview(self.theme_center.draft_shell_mode);
                self.live2d_state.sync_theme(theme);
                self.live2d_bank.sync_theme(ctx, theme);
                self.sync_stage_actor(theme);
                self.show_toast(format!("已取消试穿并还原至 {}", theme.display_name()), true);
            }
            ThemeCenterAction::OpenStage => {
                self.switch_to_tab(WorkspaceTab::Stage);
            }
            ThemeCenterAction::RefreshRemoteThemes => {
                self.api.fetch_themes();
            }
            ThemeCenterAction::ActivateRemoteTheme(theme_id) => {
                if theme_id.eq_ignore_ascii_case("tide-r2") {
                    self.exit_lite_mode_for_explicit_theme();
                    let dto = tide_r2_local_snapshot();
                    if self.apply_remote_theme_snapshot_dto(ctx, &dto, None, true) {
                        self.tide_r2.set_view(tide_r2::TideR2View::Home);
                        self.show_toast("已应用本地 Tide R2 · 潮汐来信主题".to_string(), true);
                    } else {
                        self.show_toast("Tide R2 主题初始化失败，已保留原主题".to_string(), false);
                    }
                    return;
                }
                if !self.try_apply_p3r_cast_theme_by_id(ctx, &theme_id) {
                    let remote_entry = self
                        .theme_center
                        .remote_themes
                        .iter()
                        .find(|t| t.id == theme_id)
                        .cloned();
                    // Wave 9 P1-16 & P1-19：若目录条目明确标注未通过安全审核（auditOk == false），
                    // 直接拒绝激活并告警，且完整保留 preview_explicit_overrides_snapshot 供后续 RevertPreview 恢复
                    if remote_entry
                        .as_ref()
                        .is_some_and(|e| catalog_entry_audit_rejected(&e.raw_manifest))
                    {
                        self.show_toast(
                            format!("社区主题「{theme_id}」未通过安全审核，已阻止激活"),
                            false,
                        );
                        return;
                    }

                    // 仅接受来自 Core 经审核的权威 snapshot DTO；绝不在缺少 snapshot 时自拼假 DTO 并本地落盘！
                    let authoritative_dto = self
                        .remote_theme_snapshots
                        .get(&theme_id)
                        .cloned()
                        .or_else(|| {
                            remote_entry.as_ref().and_then(|entry| {
                                extract_snapshot_dto_from_catalog_entry(
                                    &theme_id,
                                    &entry.raw_manifest,
                                )
                            })
                        });

                    let remote_ov = self
                        .explicit_theme_overrides
                        .to_remote_dto(active_theme_overrides().sync_avatar_on_theme_change);

                    if let Some(dto) = authoritative_dto {
                        let committed = self.apply_remote_theme_snapshot_dto(ctx, &dto, None, true);
                        finalize_preview_snapshot_after_remote_activate(
                            &mut self.preview_explicit_overrides_snapshot,
                            committed,
                        );
                        if committed {
                            self.queue_core_theme_sync(
                                theme_id.clone(),
                                remote_ov,
                            );
                            self.show_toast(format!("已应用社区主题「{theme_id}」"), true);
                        } else {
                            self.show_toast(
                                format!("社区主题「{theme_id}」快照校验失败，未应用"),
                                false,
                            );
                        }
                    } else {
                        // 目录条目暂未携带权威 snapshot：向 Core 请求激活并同步拉取权威 snapshot，
                        // 尚未本地提交前保留 preview_explicit_overrides_snapshot，绝不自拼假快照落盘
                        self.queue_core_theme_sync(
                            theme_id.clone(),
                            remote_ov,
                        );
                        self.api.fetch_themes();
                        self.show_toast(
                            format!("正在向 Core 校验并拉取主题「{theme_id}」权威快照"),
                            true,
                        );
                    }
                }
            }
            ThemeCenterAction::DeleteRemoteTheme(theme_id) => {
                self.api.delete_theme(theme_id);
            }
            ThemeCenterAction::PackageTheme(payload) => {
                self.api.package_theme(payload);
            }
            ThemeCenterAction::ImportThemePayload(payload) => {
                let manifest = payload
                    .get("manifest")
                    .cloned()
                    .unwrap_or_else(|| payload.clone());
                let has_ui_profile = manifest.get("uiPreset").is_some()
                    || manifest.get("ui_preset").is_some()
                    || manifest.get("shellProfile").is_some()
                    || manifest.get("shell_profile").is_some();
                if has_ui_profile {
                    let theme_id = manifest
                        .get("id")
                        .or_else(|| manifest.get("activeThemeId"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_else(|| self.theme_center.draft_theme_key.as_str());
                    let snapshot = theme_runtime_v11::ThemeSnapshot {
                        revision: 0,
                        digest: "ui-preset-import-validation".to_string(),
                        active_theme_id: theme_id.to_string(),
                        manifest: manifest.clone(),
                        overrides: None,
                    };
                    let resolved = match theme_runtime_v11::resolve_theme_snapshot(&snapshot) {
                        Ok(resolved) => resolved,
                        Err(error) => {
                            self.show_toast(format!("UI 预设校验失败，未导入：{error:?}"), false);
                            return;
                        }
                    };
                    let profile = resolved.shell_profile.as_deref();
                    let preset_id = resolved.ui_preset.as_ref().map(|preset| preset.id.as_str())
                        .or(profile);
                    if let Some(profile) = profile {
                        let mode = match profile {
                            "classic" => DesktopShellMode::Classic,
                            "tide-arc" | "astral-island" => DesktopShellMode::TideArc,
                            _ => {
                                self.show_toast("UI 预设 shellProfile 不受支持，未导入", false);
                                return;
                            }
                        };
                        self.set_desktop_shell_mode(mode);
                        if let (Some(preset), Some(ui_preset)) = (preset_id, resolved.ui_preset.as_ref()) {
                            self.theme_center.commit_ui_preset_with_layout(
                                preset,
                                mode,
                                ui_preset.layout.clone(),
                            );
                            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, preset);
                            let _ = save_desktop_ui_preset_layout_pref(
                                &self.prefs_dir,
                                &self.theme_center.persisted_ui_preset_layout,
                            );
                        } else if let Some(preset) = preset_id {
                            self.theme_center.commit_ui_preset(preset);
                            let _ = save_desktop_ui_preset_pref(&self.prefs_dir, preset);
                            let _ = save_desktop_ui_preset_layout_pref(
                                &self.prefs_dir,
                                &self.theme_center.persisted_ui_preset_layout,
                            );
                        }
                        self.tide_r2.set_view(if self.tab == WorkspaceTab::Settings
                            && self.settings.sub_tab == SettingsSubTab::ThemeCenter
                        {
                            tide_r2::TideR2View::Workspace
                        } else if mode == DesktopShellMode::TideArc {
                            tide_r2::TideR2View::Home
                        } else {
                            tide_r2::TideR2View::Workspace
                        });
                        ctx.request_repaint();
                    }
                }
                self.api.import_theme(payload);
            }
            ThemeCenterAction::PrepareThemePr(payload) => {
                self.api.prepare_theme_pr(payload);
            }
            ThemeCenterAction::ValidateMicroRig(file_path) => {
                self.api.validate_microrig(file_path);
            }
            ThemeCenterAction::OpenExternalUrl(url) => {
                self.open_trusted_external_url(&url);
            }
            ThemeCenterAction::FetchThemeStore { force_refresh } => {
                self.theme_center.store_busy = true;
                self.theme_center.store_error = None;
                self.api.fetch_theme_store(force_refresh);
            }
            ThemeCenterAction::InstallStoreTheme { id, raw_manifest } => {
                self.theme_center.store_installing_id = Some(id.clone());
                self.api.install_store_theme(id, raw_manifest);
            }
            ThemeCenterAction::UninstallStoreTheme(id) => {
                self.theme_center.store_installing_id = Some(id.clone());
                self.api.uninstall_store_theme(id);
            }
            ThemeCenterAction::DownloadExternalAsset { theme_id, url } => {
                self.theme_center.external_asset_busy_id = Some(theme_id.clone());
                self.api.download_theme_external_asset(theme_id, url);
                self.show_toast(
                    "正在按需下载外置 4K 扩展资源包（已启用白名单与 SHA-256 校验）…",
                    true,
                );
            }
            ThemeCenterAction::SubmitThemePrViaGh {
                manifest,
                title,
                notes,
            } => {
                let theme_id = manifest
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                self.theme_center.gh_pr_busy = true;
                self.theme_center.last_gh_pr_msg =
                    Some("正在校验并调用 GitHub CLI 提交主题 PR…".to_string());
                self.api.submit_github_theme_pr(serde_json::json!({
                    "themeId": theme_id,
                    "manifest": manifest,
                    "title": title,
                    "description": notes,
                }));
            }
            ThemeCenterAction::ToggleWallpaperMount(enable) => {
                self.toggle_wallpaper_mount(enable);
            }
            ThemeCenterAction::ToggleLowPowerLiteMode(enable) => {
                self.set_low_power_lite_mode(ctx, enable, true);
            }
        }
    }

    pub(crate) fn open_trusted_external_url(&mut self, url: &str) {
        let clean = url.trim();
        if clean.is_empty() || clean.contains(['\r', '\n', '\0']) {
            self.show_toast("已拦截不安全的链接", false);
            return;
        }
        let is_local_http = clean.starts_with("http://") && validate_target_url(clean).is_ok();
        let safe_url_owned = if is_local_http {
            match validate_target_url(clean) {
                Ok(origin) => {
                    if let Ok(parsed) = url::Url::parse(clean) {
                        let mut full = origin;
                        let p = parsed.path();
                        if !p.is_empty() && p != "/" {
                            full.push_str(p);
                        }
                        if let Some(q) = parsed.query() {
                            full.push('?');
                            full.push_str(q);
                        }
                        if let Some(f) = parsed.fragment() {
                            full.push('#');
                            full.push_str(f);
                        }
                        full
                    } else {
                        origin
                    }
                }
                Err(e) => {
                    self.show_toast(format!("已拦截非法本机链接: {e}"), false);
                    return;
                }
            }
        } else {
            if !clean.starts_with("https://") {
                self.show_toast(
                    "已拦截不安全的链接（仅允许合法 https:// 或本机回环 http://）",
                    false,
                );
                return;
            }
            let Ok(parsed) = url::Url::parse(clean) else {
                self.show_toast("外部链接格式无效", false);
                return;
            };
            if parsed.scheme() != "https" {
                self.show_toast("已拦截非 HTTPS 外部链接", false);
                return;
            }
            parsed.into()
        };
        let safe_url = safe_url_owned.as_str();
        let ok_msg = if is_local_http {
            "已在浏览器打开插件面板"
        } else {
            "已在浏览器打开外部页面"
        };
        #[cfg(target_os = "windows")]
        {
            // 直调 Win32 ShellExecuteW，彻底绕开 cmd.exe，杜绝命令注入与 `&` 参数截断
            let verb: Vec<u16> = "open\0".encode_utf16().collect();
            let target: Vec<u16> = safe_url.encode_utf16().chain(std::iter::once(0)).collect();
            let ret = unsafe {
                windows_sys::Win32::UI::Shell::ShellExecuteW(
                    std::ptr::null_mut(),
                    verb.as_ptr(),
                    target.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                )
            } as isize;
            if ret > 32 {
                self.show_toast(ok_msg.to_string(), true);
            } else {
                self.show_toast(format!("调用系统浏览器失败 (ShellExecuteW={ret})"), false);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            match launch_browser_url(safe_url) {
                Ok(()) => self.show_toast(ok_msg.to_string(), true),
                Err(e) => self.show_toast(format!("打开页面失败: {e}"), false),
            }
        }
    }

    pub(crate) fn toggle_wallpaper_mount(&mut self, enable: bool) {
        if enable {
            if self.wallpaper_mount.is_some() {
                self.theme_center.wallpaper_mounted = true;
                return;
            }
            let hwnd = find_own_main_hwnd();
            match wallpaper::mount_hwnd_as_wallpaper(hwnd) {
                Ok(st) => {
                    let msg = format!(
                        "已挂载至桌面动态壁纸层 ({}x{}, {})",
                        st.mounted_size.0,
                        st.mounted_size.1,
                        if st.is_raised_desktop {
                            "Win11 24H2 RaisedDesktop"
                        } else {
                            "Win10/11 WorkerW"
                        }
                    );
                    self.wallpaper_mount = Some(st);
                    self.theme_center.wallpaper_mounted = true;
                    self.theme_center.wallpaper_status_msg = Some(msg.clone());
                    self.show_toast(msg, true);
                }
                Err(e) => {
                    self.theme_center.wallpaper_mounted = false;
                    self.theme_center.wallpaper_status_msg = Some(format!("挂载失败: {e}"));
                    self.show_toast(format!("动态壁纸挂载失败: {e}"), false);
                }
            }
        } else if let Some(mut st) = self.wallpaper_mount.take() {
            let res = wallpaper::unmount_hwnd_from_wallpaper(st.hwnd, &st);
            st.mark_cleaned_up();
            match res {
                Ok(()) => {
                    self.theme_center.wallpaper_mounted = false;
                    self.theme_center.wallpaper_status_msg =
                        Some("已无损恢复为普通桌面窗口".to_string());
                    self.show_toast("已从桌面壁纸层无损恢复为普通窗口", true);
                }
                Err(e) => {
                    self.theme_center.wallpaper_mounted = false;
                    self.theme_center.wallpaper_status_msg = Some(format!("恢复异常: {e}"));
                    self.show_toast(format!("恢复普通窗口异常: {e}"), false);
                }
            }
        } else {
            self.theme_center.wallpaper_mounted = false;
        }
    }

    pub(crate) fn handle_github_feedback_action(&mut self, action: GithubFeedbackAction) {
        match action {
            GithubFeedbackAction::RefreshStatus => {
                self.github_feedback.busy = true;
                // 用户主动刷新：绕过服务端 60 秒缓存（例如刚在浏览器里完成 gh 登录）
                self.api.fetch_github_status(true);
            }
            GithubFeedbackAction::LaunchAuthLogin => {
                self.github_feedback.busy = true;
                self.api.trigger_github_auth_login();
                self.show_toast("正在唤起 GitHub 浏览器 OAuth 登录…", true);
            }
            GithubFeedbackAction::CollectDiagnostics => {
                self.github_feedback.busy = true;
                self.api.collect_github_diagnostics();
            }
            GithubFeedbackAction::PreviewIssue {
                title,
                body,
                category,
                include_diagnostics,
            } => {
                self.github_feedback.previewing = true;
                self.api.create_github_issue(serde_json::json!({
                    "title": title,
                    "body": body,
                    "category": category.api_key(),
                    "includeDiagnostics": include_diagnostics,
                    "dryRun": true,
                }));
            }
            GithubFeedbackAction::SubmitIssue {
                title,
                body,
                category,
                include_diagnostics,
                content_hash,
            } => {
                self.github_feedback.submitting = true;
                let mut payload = serde_json::json!({
                    "title": title,
                    "body": body,
                    "category": category.api_key(),
                    "includeDiagnostics": include_diagnostics,
                });
                if let Some(hash) = content_hash {
                    payload["contentHash"] = serde_json::Value::String(hash);
                }
                self.api.create_github_issue(payload);
            }
            GithubFeedbackAction::CopyDiagnostics => {
                self.show_toast("已复制脱敏后的系统诊断快照到剪贴板", true);
            }
            GithubFeedbackAction::OpenUrl(url) => {
                self.open_trusted_external_url(&url);
            }
        }
    }

    pub(crate) fn handle_always_on_intent_action(&mut self, action: AlwaysOnIntentAction) {
        match action {
            AlwaysOnIntentAction::Refresh => {
                self.panels.always_on_intent.busy = true;
                self.api.fetch_always_on_status();
                self.api.fetch_always_on_emotion();
            }
            AlwaysOnIntentAction::InitProfile { preset } => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "init",
                    "init_profile".to_string(),
                    serde_json::json!({
                        "preset": preset,
                        "dndCategories": ["game"],
                        "enableSensor": true
                    }),
                );
            }
            AlwaysOnIntentAction::ToggleSensor(enabled) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "sensor",
                    "toggle_sensor".to_string(),
                    serde_json::json!({ "enabled": enabled }),
                );
            }
            AlwaysOnIntentAction::ToggleEmotion(enabled) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/toggle",
                    "toggle_emotion".to_string(),
                    serde_json::json!({ "enabled": enabled }),
                );
            }
            AlwaysOnIntentAction::SetEmotionPreset(preset) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/profile",
                    "set_emotion_preset".to_string(),
                    serde_json::json!({ "applyPreset": preset }),
                );
            }
            AlwaysOnIntentAction::RunCalibrate => {
                self.panels.always_on_intent.busy = true;
                self.panels.always_on_intent.calibration_busy = true;
                self.api.post_always_on_action(
                    "emotion/calibrate",
                    "calibrate".to_string(),
                    serde_json::json!({}),
                );
            }
            AlwaysOnIntentAction::TriggerDesktopSample | AlwaysOnIntentAction::ProbeDesktopNow => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "desktop-sample",
                    "desktop_sample".to_string(),
                    serde_json::json!({ "probeNow": true }),
                );
            }
            AlwaysOnIntentAction::ToggleRule { id, enabled } => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "rule/toggle",
                    "toggle_rule".to_string(),
                    serde_json::json!({ "id": id, "enabled": enabled }),
                );
            }
            AlwaysOnIntentAction::DeleteRule(id) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "rule/delete",
                    "delete_rule".to_string(),
                    serde_json::json!({ "id": id }),
                );
            }
            AlwaysOnIntentAction::ToggleRuleLock { rule_id, locked } => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/rule-pool/toggle-lock",
                    "toggle_rule_lock".to_string(),
                    serde_json::json!({ "ruleId": rule_id, "locked": locked }),
                );
            }
            AlwaysOnIntentAction::ResetRulePool(rule_id) => {
                self.panels.always_on_intent.busy = true;
                self.api.post_always_on_action(
                    "emotion/rule-pool/reset",
                    "reset_rule_pool".to_string(),
                    serde_json::json!({ "ruleId": rule_id }),
                );
            }
        }
    }

    pub(crate) fn apply_and_persist_theme(&mut self, ctx: &egui::Context, target: ThemeId) {
        self.exit_lite_mode_for_explicit_theme();
        if target != ThemeId::TideLetterR2 && active_theme() == ThemeId::TideLetterR2 {
            self.pre_tide_restore = None;
            let _ = save_tide_arc_restore_pref(&self.prefs_dir, None);
        }
        self.prepare_shell_for_theme(target);
        let overrides = active_theme_overrides();
        let sync_avatar = overrides.sync_avatar_on_theme_change;
        if sync_avatar {
            self.avatar_custom_active = false;
        }
        self.begin_theme_crossfade(ctx, target, &overrides);
        self.tide_r2.set_view(if target == ThemeId::TideLetterR2 {
            tide_r2::TideR2View::Home
        } else {
            tide_r2::TideR2View::Workspace
        });
        if sync_avatar {
            self.live2d_state.sync_theme(target);
            self.live2d_bank.sync_theme(ctx, target);
            self.sync_stage_actor(target);
        }
        self.theme_center
            .sync_external_committed(target, overrides.clone());
        let _ = save_desktop_theme_key_pref(
            &self.prefs_dir,
            &theme_runtime_v11::ThemeKey::Builtin(target),
            target,
            None,
        );
        let _ = save_desktop_theme_overrides_in_dir(&self.prefs_dir, &overrides);
        let _ = save_desktop_explicit_theme_overrides_in_dir(
            &self.prefs_dir,
            &self.explicit_theme_overrides,
        );
        let _ = save_desktop_shell_mode_pref(&self.prefs_dir, self.shell_mode);
        let remote_ov = self
            .explicit_theme_overrides
            .to_remote_dto(sync_avatar);
        self.queue_core_theme_sync(target.as_str().to_string(), remote_ov);
        self.show_toast(format!("已切换至 {}", target.display_name()), true);
        if overrides.motion_mode != theme::MotionMode::Off {
            ctx.request_repaint();
        }
    }
}
