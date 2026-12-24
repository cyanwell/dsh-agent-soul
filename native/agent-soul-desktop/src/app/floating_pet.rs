#[allow(unused_imports)]
use crate::*;
impl crate::AgentSoulApp {
    pub(crate) fn toggle_floating_companion(&mut self, ctx: &egui::Context) {
        self.floating_companion_open = !self.floating_companion_open;
        if self.floating_companion_open {
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                sync_stage_controller_for_theme(&mut fsc, &self.v22_assets, active_theme());
            }
            if let Ok(mut st) = self.floating_bridge.lock() {
                st.passthrough = false;
                st.pending_passthrough_sync = true;
                st.show_all_motions = false;
                st.hud_alpha = 0.85;
            }
            if self.soulrig.is_render_active() {
                let _ = self.soulrig.play_motion("wave_hello");
            }
            self.live2d_state
                .speak("透明悬浮桌宠已就位，拖我就能移动位置哦！", 4.0);
            self.show_toast("已唤出透明置顶悬浮桌宠 (Ctrl+Shift+C)", true);
        } else {
            self.floating_gl.schedule_release();
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                fsc.clear_actor();
            }
            if let Ok(mut st) = self.floating_bridge.lock() {
                st.passthrough = false;
                st.pending_passthrough_sync = false;
                st.cmds.clear();
            }
            self.show_toast("已收起透明悬浮桌宠", true);
        }
        ctx.request_repaint();
    }

    pub(crate) fn is_floating_passthrough(&self) -> bool {
        self.floating_companion_open
            && self
                .floating_bridge
                .lock()
                .ok()
                .is_some_and(|st| st.passthrough)
    }

    /// Wave 10 P1 #17：单一原子桌宠恢复命令（解除穿透 + `interactive_override = true` + 解除老板键 +
    /// `Visible(true)` + `MousePassthrough(false)` + 召回至主监视器工作区安全可见范围），彻底杜绝离屏死锁！
    pub(crate) fn recover_floating_pet_window(&mut self, ctx: &egui::Context) {
        let now_ms = self.pet_now_ms();
        if self.pet_power.is_boss_key_hidden() {
            let _ = self.pet_power.toggle_boss_key(now_ms);
        }
        self.pet_hit_mask.restore_interactive();
        self.pet_power
            .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
        if !self.floating_companion_open {
            self.floating_companion_open = true;
            if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                sync_stage_controller_for_theme(&mut fsc, &self.v22_assets, active_theme());
            }
        }
        if let Ok(mut st) = self.floating_bridge.lock() {
            st.passthrough = false;
            st.interactive_override = true;
            st.boss_key_hidden = false;
            st.pending_passthrough_sync = true;
            st.pending_recover_position = true;
            st.hud_alpha = 1.0;
        }
        let vp_id = ViewportId::from_hash_of("agentsoul_floating_companion");
        let work_area = query_primary_work_area_logical(ctx.pixels_per_point());
        let safe_pos = compute_safe_pet_recovery_pos(work_area, vec2(320.0, 440.0), 28.0);
        ctx.send_viewport_cmd_to(vp_id, ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(vp_id, ViewportCommand::MousePassthrough(false));
        ctx.send_viewport_cmd_to(vp_id, ViewportCommand::OuterPosition(safe_pos));
        ctx.request_repaint_of(vp_id);
        self.show_toast("已恢复悬浮桌宠交互并召回至主屏幕安全工作区", true);
        ctx.request_repaint();
    }

    pub(crate) fn unlock_floating_passthrough(&mut self, ctx: &egui::Context) {
        self.recover_floating_pet_window(ctx);
    }

    pub(crate) fn pet_now_ms(&self) -> u64 {
        self.pet_started_at.elapsed().as_millis() as u64
    }

    /// Wave 10 P1 #16 & P2 #7：先查 `matches_fingerprint(...)` 零临时分配；
    /// 仅在主题/模型/DPI 变更时重建掩码，并优先采样当前真实角色帧或立绘纹理的 Alpha 通道。
    pub(crate) fn rebuild_pet_hit_mask_if_needed(&mut self, dpi_scale: f32) {
        let rev = (active_theme().slot_index() as u64)
            .wrapping_add(1)
            .wrapping_mul(100)
            .wrapping_add(if self.soulrig.is_render_active() {
                1
            } else {
                0
            });
        let w = 160_u32;
        let h = 220_u32;
        let ds = 2_u32;
        let safe_dpi = if dpi_scale.is_finite() && dpi_scale > 0.1 {
            dpi_scale
        } else {
            1.0
        };
        if self
            .pet_hit_mask
            .matches_fingerprint(rev, w, h, safe_dpi, ds)
        {
            return;
        }

        // 优先级 1：从活跃 SoulRig 角色真实帧采样 RGBA（零 GPU 读回）
        let real_rgba = self
            .soulrig
            .sample_active_alpha_rgba(w, h)
            // 优先级 2：从当前主题立绘本地图片解码真实 Alpha 通道
            .or_else(|| {
                let path = self.live2d_bank.manifest.open.as_ref()?;
                let img = image::open(path).ok()?;
                let resized = img
                    .resize_exact(w, h, image::imageops::FilterType::Triangle)
                    .to_rgba8();
                Some((resized.into_raw(), w, h))
            });

        let (rgba, src_w, src_h) = real_rgba.unwrap_or_else(|| {
            // 优先级 3：无任何立绘文件时的轻量人物轮廓兜底
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let cx = w as f32 * 0.5;
            let head_cy = h as f32 * 0.25;
            let head_rx = w as f32 * 0.24;
            let head_ry = h as f32 * 0.16;
            let body_cy = h as f32 * 0.62;
            let body_rx = w as f32 * 0.31;
            let body_ry = h as f32 * 0.30;
            for y in 0..h {
                let fy = y as f32;
                for x in 0..w {
                    let fx = x as f32;
                    let dh = ((fx - cx) / head_rx).powi(2) + ((fy - head_cy) / head_ry).powi(2);
                    let db = ((fx - cx) / body_rx).powi(2) + ((fy - body_cy) / body_ry).powi(2);
                    if dh <= 1.0 || db <= 1.0 {
                        let idx = ((y * w + x) * 4 + 3) as usize;
                        buf[idx] = 255;
                    }
                }
            }
            (buf, w, h)
        });

        if self
            .pet_hit_mask
            .try_rebuild_if_needed(rev, &rgba, src_w, src_h, safe_dpi, ds)
            .unwrap_or(false)
        {
            let mask_kb = ((self.pet_hit_mask.memory_bytes() as u64) + 1023) / 1024;
            let tex_kb = if self.low_power_lite_mode { 0 } else { 42_000 };
            let fbo_kb = if self.low_power_lite_mode { 0 } else { 18_000 };
            let dual_kb = if self.floating_companion_open {
                24_000
            } else {
                0
            };
            self.pet_vram
                .update_allocations(tex_kb, fbo_kb, mask_kb, dual_kb);
            let report = self.pet_vram.enforce_budget();
            self.pet_vram_last_note = report.degradation_reasons.last().cloned();
        }
    }

    /// Wave 10 P1 #18：将 Native 桌宠设置同步写入 Core `PUT /api/live2d/config`（带 `expectedRevision`）。
    pub(crate) fn push_live2d_config_to_core(&self) {
        let acc = self.pet_vram.accounting();
        let budget_mb = ((acc.budget_kb / 1024) as u32).clamp(64, 1024);
        let patch = build_live2d_config_patch(
            self.pet_pixel_passthrough_enabled,
            self.pet_fullscreen_policy,
            self.pet_power.tier(),
            self.pet_idle_sleep_sec,
            budget_mb,
            self.settings.pet_snapshot.vram_quality,
            self.pet_power.is_boss_key_hidden(),
            (self.pet_config_revision > 0).then_some(self.pet_config_revision),
        );
        self.api.save_live2d_config(patch);
    }

    /// Wave 10 P1 #18：消费来自 Core `/api/live2d/config` 的统一配置并同步到本地运行时。
    pub(crate) fn apply_remote_live2d_config(&mut self, cfg: &models::Live2dPetConfigDto) {
        let applied = apply_remote_live2d_config_to_engines(
            cfg,
            &mut self.pet_config_revision,
            &mut self.pet_pixel_passthrough_enabled,
            &mut self.pet_fullscreen_policy,
            &mut self.pet_idle_sleep_sec,
            &mut self.pet_power,
            &mut self.pet_vram,
            &mut self.pet_vram_last_note,
        );
        if applied {
            if let Ok(mut st) = self.floating_bridge.lock() {
                st.pixel_passthrough_enabled = self.pet_pixel_passthrough_enabled;
            }
        }
    }

    pub(crate) fn sync_pet_settings_snapshot(&mut self) {
        let now_ms = self.pet_now_ms();
        self.pet_bubbles.prune_expired(now_ms);
        // P1-2 零每帧堆分配：仅在设置页可见或悬浮桌宠开启时刷新快照，其他页面跳过堆分配
        if self.tab != WorkspaceTab::Settings && !self.floating_companion_open {
            return;
        }
        let mask_kb = ((self.pet_hit_mask.memory_bytes() as u64) + 1023) / 1024;
        let tex_kb = if self.low_power_lite_mode { 0 } else { 42_000 };
        let fbo_kb = if self.low_power_lite_mode { 0 } else { 18_000 };
        let dual_kb = if self.floating_companion_open {
            24_000
        } else {
            0
        };
        self.pet_vram
            .update_allocations(tex_kb, fbo_kb, mask_kb, dual_kb);
        let acc = self.pet_vram.accounting();
        let report = self.pet_vram.enforce_budget();
        let wake_zh = self.pet_power.last_wake_reason().map(|r| match r {
            pet_hit_mask::WakeReason::UserInput => "用户鼠标/点击交互".to_string(),
            pet_hit_mask::WakeReason::PresenceEvent => "灵犀外联事件到达".to_string(),
            pet_hit_mask::WakeReason::TtsAudioEnvelope => "TTS 语音播报包络".to_string(),
            pet_hit_mask::WakeReason::WakerAlert => "Waker 唤醒审批".to_string(),
            pet_hit_mask::WakeReason::TaskRunComplete => "任务运行完成通知".to_string(),
            pet_hit_mask::WakeReason::BossKeyRestore => "老板键恢复显示".to_string(),
        });
        self.settings.pet_snapshot = settings_panel::PetDesktopSettingsSnapshot {
            floating_open: self.floating_companion_open,
            pixel_passthrough_enabled: self.pet_pixel_passthrough_enabled,
            interactive_override: self.pet_hit_mask.is_interactive_override(),
            power_tier: self.pet_power.tier(),
            fullscreen_policy: self.pet_fullscreen_policy,
            idle_sleep_sec: self.pet_idle_sleep_sec,
            boss_key_hidden: self.pet_power.is_boss_key_hidden(),
            vram_used_kb: acc.total_kb,
            vram_budget_kb: acc.budget_kb,
            vram_quality: report.quality,
            secondary_fx_enabled: report.secondary_fx_enabled,
            vram_within_budget: report.within_budget,
            vram_degradation_note: self.pet_vram_last_note.clone(),
            bubble_queue_len: self.pet_bubbles.len(),
            bubble_queue_cap: self.pet_bubbles.capacity(),
            bubble_dropped_count: self.pet_bubbles.dropped_count(),
            hit_mask_rebuild_count: self.pet_hit_mask.rebuild_count(),
            last_wake_reason: wake_zh,
        };
    }

    pub(crate) fn handle_pet_settings_actions(&mut self, ctx: &egui::Context) {
        let actions = self.settings.drain_pet_actions();
        if actions.is_empty() {
            return;
        }
        let now_ms = self.pet_now_ms();
        for act in actions {
            match act {
                settings_panel::PetDesktopSettingsAction::ToggleFloating => {
                    self.toggle_floating_companion(ctx);
                }
                settings_panel::PetDesktopSettingsAction::SetPixelPassthrough(enabled) => {
                    self.pet_pixel_passthrough_enabled = enabled;
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.pixel_passthrough_enabled = enabled;
                        if !enabled {
                            st.passthrough = false;
                            st.pending_passthrough_sync = true;
                        }
                    }
                    self.push_live2d_config_to_core();
                    self.show_toast(
                        if enabled {
                            "已启用桌宠逐像素透明穿透（透明区穿透，角色本体保持交互）"
                        } else {
                            "已关闭桌宠逐像素透明穿透"
                        },
                        true,
                    );
                }
                settings_panel::PetDesktopSettingsAction::SetInteractiveOverride(enabled) => {
                    self.pet_hit_mask.set_interactive_override(enabled);
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.interactive_override = enabled;
                        if enabled {
                            st.passthrough = false;
                            st.pending_passthrough_sync = true;
                        }
                    }
                    if enabled {
                        ctx.send_viewport_cmd_to(
                            ViewportId::from_hash_of("agentsoul_floating_companion"),
                            ViewportCommand::MousePassthrough(false),
                        );
                    }
                    self.show_toast(
                        if enabled {
                            "已开启防误锁强制交互 (interactive_override)"
                        } else {
                            "已关闭防误锁强制交互，恢复按像素透明判定"
                        },
                        true,
                    );
                }
                settings_panel::PetDesktopSettingsAction::RestoreInteractiveNow => {
                    self.unlock_floating_passthrough(ctx);
                }
                settings_panel::PetDesktopSettingsAction::SetPowerTier(tier) => {
                    self.pet_power.set_tier(tier);
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
                    self.push_live2d_config_to_core();
                    ctx.request_repaint_of(ViewportId::from_hash_of(
                        "agentsoul_floating_companion",
                    ));
                    self.show_toast(
                        format!("桌宠功耗档位已切至 {} fps", tier.active_fps()),
                        true,
                    );
                }
                settings_panel::PetDesktopSettingsAction::SetFullscreenPolicy(pol) => {
                    self.pet_fullscreen_policy = pol;
                    self.pet_power.set_fullscreen_policy(pol);
                    self.push_live2d_config_to_core();
                    self.show_toast("已更新全屏免打扰策略", true);
                }
                settings_panel::PetDesktopSettingsAction::SetIdleSleepSec(sec) => {
                    self.pet_idle_sleep_sec = sec;
                    self.pet_power.set_idle_sleep_ms(sec.saturating_mul(1000));
                    self.push_live2d_config_to_core();
                    self.show_toast(format!("已设置静止 {} 秒后进入 0fps 休眠", sec), true);
                }
                settings_panel::PetDesktopSettingsAction::ToggleBossKey => {
                    let hidden = self.pet_power.toggle_boss_key(now_ms);
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.boss_key_hidden = hidden;
                    }
                    self.push_live2d_config_to_core();
                    ctx.request_repaint_of(ViewportId::from_hash_of(
                        "agentsoul_floating_companion",
                    ));
                    if hidden {
                        self.show_toast("老板键已激活：桌宠与气泡已静默隐藏", true);
                    } else {
                        self.show_toast("老板键已解除：桌宠已瞬间唤醒恢复", true);
                    }
                }
                settings_panel::PetDesktopSettingsAction::SetVramBudgetMb(mb) => {
                    self.pet_vram.set_budget_mb(mb);
                    let rep = self.pet_vram.enforce_budget();
                    self.pet_vram_last_note = rep.degradation_reasons.last().cloned();
                    self.push_live2d_config_to_core();
                    self.show_toast(
                        format!(
                            "显存预算上限已设为 {} MB (当前估算 {:.1} MB)",
                            mb,
                            rep.accounting.total_kb as f64 / 1024.0
                        ),
                        rep.within_budget,
                    );
                }
                settings_panel::PetDesktopSettingsAction::EnforceVramBudgetNow => {
                    let rep = self.pet_vram.enforce_budget();
                    self.pet_vram_last_note = rep.degradation_reasons.last().cloned();
                    self.show_toast(
                        format!(
                            "显存核算完成: {:.1} / {:.0} MB",
                            rep.accounting.total_kb as f64 / 1024.0,
                            rep.accounting.budget_kb as f64 / 1024.0
                        ),
                        rep.within_budget,
                    );
                }
                settings_panel::PetDesktopSettingsAction::PushTestBubble => {
                    self.pet_bubbles.push(
                        format!("test-{}", now_ms),
                        pet_hit_mask::BubbleSource::Presence,
                        "灵犀桌宠气泡通道就绪，随时接收唤醒与任务完成提醒。",
                        Some("pet_self_test".to_string()),
                        now_ms,
                        6_000,
                    );
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::PresenceEvent);
                    ctx.request_repaint_of(ViewportId::from_hash_of(
                        "agentsoul_floating_companion",
                    ));
                    self.show_toast("已向有界气泡队列推送一条自测提醒", true);
                }
                settings_panel::PetDesktopSettingsAction::OpenWebLive2dPanel => {
                    let url = format!(
                        "{}/settings#sec-live2d-pet",
                        self.cfg.base_url.trim_end_matches('/')
                    );
                    match open_local_url_in_browser(&url) {
                        Ok(()) => {
                            self.show_toast(format!("已打开 Web 高级 Live2D 面板: {url}"), true)
                        }
                        Err(e) => {
                            self.show_toast(format!("打开 Web 高级 Live2D 面板失败: {e}"), false)
                        }
                    }
                }
            }
        }
        ctx.request_repaint();
    }
    /// 消费来自透明悬浮桌宠独立视口的交互命令队列（全部在主线程安全执行）。
    pub(crate) fn drain_floating_companion_cmds(&mut self, ctx: &egui::Context) {
        let cmds: Vec<FloatingCmd> = self
            .floating_bridge
            .lock()
            .ok()
            .map(|mut st| std::mem::take(&mut st.cmds))
            .unwrap_or_default();

        let now_ms = self.pet_now_ms();
        for cmd in cmds {
            match cmd {
                FloatingCmd::SetLook(nx, ny) => {
                    self.live2d_state.target_look_x = nx.clamp(-1.0, 1.0);
                    self.live2d_state.target_look_y = ny.clamp(-1.0, 1.0);
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
                }
                FloatingCmd::InteractNormalized(nx, ny) => {
                    self.pet_power
                        .wake(now_ms, pet_hit_mask::WakeReason::UserInput);
                    if self.soulrig.is_render_active() {
                        if let Some(outcome) = self.soulrig.interact_manifest_at(nx, ny) {
                            self.live2d_state.speak(outcome.whisper, 3.8);
                        } else {
                            let _ = self.soulrig.play_motion("wave_hello");
                            self.live2d_state.speak("在呢，随时听候差遣。", 3.2);
                        }
                    } else {
                        let hit_opt = self
                            .floating_stage_ctrl
                            .lock()
                            .ok()
                            .and_then(|mut fsc| fsc.hit_test_and_interact(nx, ny));
                        if let Some(hit) = hit_opt {
                            if matches!(hit.region_id.as_str(), "head_pat" | "cheek_poke") {
                                self.live2d_state.blush_alpha = 1.0;
                            }
                            self.live2d_state.bounce_vel += 0.72;
                            self.live2d_state.speak(
                                hit.whisper
                                    .unwrap_or_else(|| "收到轻触互动，随时听候差遣。".to_string()),
                                3.6,
                            );
                        } else {
                            self.live2d_state.blush_alpha = 0.85;
                            self.live2d_state.speak("在呢，随时听候差遣。", 3.2);
                        }
                    }
                }
                FloatingCmd::PlayMotion(mid) => {
                    if self.soulrig.is_render_active() {
                        if self.soulrig.play_motion(mid) {
                            let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                            self.live2d_state.speak(format!("演示「{lbl}」中！"), 3.0);
                        }
                    } else if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                        if fsc.trigger_motion(mid) {
                            let lbl = find_motion_spec(mid).map(|s| s.full_zh).unwrap_or(mid);
                            self.live2d_state.speak(format!("演示「{lbl}」中！"), 3.0);
                        }
                    }
                }
                FloatingCmd::StopMotion => {
                    self.soulrig.stop_gesture_motion();
                }
                FloatingCmd::SendQuickChat(msg) => {
                    let clean = msg.trim().to_string();
                    if !clean.is_empty() {
                        self.chat.quick_send_companion(&self.api, clean);
                        self.live2d_state
                            .show_bubble_silent("收到，正在为你处理…", 3.2);
                        ctx.request_repaint();
                    }
                }
                FloatingCmd::FocusMain => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                FloatingCmd::TogglePassthrough => {
                    let now_pass = if let Ok(mut st) = self.floating_bridge.lock() {
                        st.passthrough = !st.passthrough;
                        st.pixel_passthrough_enabled = st.passthrough;
                        if st.passthrough {
                            st.interactive_override = false;
                            self.pet_hit_mask.set_interactive_override(false);
                        }
                        st.pending_passthrough_sync = true;
                        st.passthrough
                    } else {
                        false
                    };
                    self.pet_pixel_passthrough_enabled = now_pass;
                    self.push_live2d_config_to_core();
                    if now_pass {
                        self.show_toast(
                            "悬浮桌宠已开启点击穿透，可点主窗「解穿透」或按 Ctrl+Shift+C 恢复",
                            true,
                        );
                    } else {
                        self.show_toast("悬浮桌宠已恢复触控与拖拽交互", true);
                    }
                }
                FloatingCmd::RestoreInteractive => {
                    self.unlock_floating_passthrough(ctx);
                }
                FloatingCmd::ToggleBossKey => {
                    let hidden = self.pet_power.toggle_boss_key(now_ms);
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.boss_key_hidden = hidden;
                    }
                    self.push_live2d_config_to_core();
                    self.show_toast(
                        if hidden {
                            "老板键已隐藏悬浮桌宠"
                        } else {
                            "老板键已恢复悬浮桌宠"
                        },
                        true,
                    );
                }
                FloatingCmd::CycleCorner => {
                    if let Ok(mut st) = self.floating_bridge.lock() {
                        st.corner_idx = (st.corner_idx + 1) % 4;
                        st.pending_corner_snap = true;
                    }
                }
                FloatingCmd::CloseFloating => {
                    self.floating_companion_open = false;
                    self.floating_gl.schedule_release();
                    if let Ok(mut fsc) = self.floating_stage_ctrl.lock() {
                        fsc.clear_actor();
                    }
                }
            }
        }
    }

    /// 渲染独立无边框透明置顶悬浮桌宠视口（默认接入 `StageController` 2026-12-03 正版 `.microrig` 活体，
    /// 彻底告别旧版 80 层 A-Pose 占位模型；透明底零黑框 + 鼠标实时追视 + 点击摸头脸红微笑与蝶翼微颤！）
    pub(crate) fn render_floating_companion_viewport(
        &mut self,
        ctx: &egui::Context,
        dt: f32,
        stage_evaluated_this_frame: bool,
    ) {
        if !self.floating_companion_open {
            return;
        }

        let now_ms = self.pet_now_ms();
        self.rebuild_pet_hit_mask_if_needed(ctx.pixels_per_point());

        let use_soulrig = self.soulrig.is_render_active();
        let voice_energy_pre = self
            .chat
            .streaming_speech_energy()
            .max(self.soulrig.lip_level())
            .clamp(0.0, 1.0);
        if voice_energy_pre > 0.05 || self.soulrig.is_voice_playing() {
            self.pet_power
                .wake(now_ms, pet_hit_mask::WakeReason::TtsAudioEnvelope);
        }

        let has_active_anim_pre = (use_soulrig && self.soulrig.needs_floating_60fps())
            || (!use_soulrig && self.stage_ctrl.needs_continuous_60fps())
            || self.chat.streaming
            || self.soulrig.is_voice_playing()
            || self.live2d_state.blush_alpha > 0.05;
        let power_decision = self.pet_power.evaluate(now_ms, has_active_anim_pre);
        if matches!(
            power_decision,
            pet_hit_mask::FrameDecision::HiddenByBossKey
                | pet_hit_mask::FrameDecision::HiddenByFullscreen
        ) {
            ctx.send_viewport_cmd_to(
                ViewportId::from_hash_of("agentsoul_floating_companion"),
                ViewportCommand::Visible(false),
            );
            return;
        } else {
            ctx.send_viewport_cmd_to(
                ViewportId::from_hash_of("agentsoul_floating_companion"),
                ViewportCommand::Visible(true),
            );
        }

        // Wave 10 P2 #9：通过 `pop_next_active` 依次消费有界队列气泡，防止队首卡死直到过期
        let active_bubble_text = if self.pet_power.should_suppress_bubbles() {
            None
        } else {
            let keep_existing = self
                .pet_active_bubble
                .as_ref()
                .is_some_and(|(_, exp)| *exp > now_ms);
            if !keep_existing {
                self.pet_active_bubble = self
                    .pet_bubbles
                    .pop_next_active(now_ms)
                    .map(|b| (b.text, b.expires_at_ms));
            }
            self.pet_active_bubble.as_ref().map(|(t, _)| t.clone())
        };
        let (power_interval_ms, power_sleep_zero_fps) = match power_decision {
            pet_hit_mask::FrameDecision::Render { interval_ms, .. } => (Some(interval_ms), false),
            pet_hit_mask::FrameDecision::SleepZeroFps => (None, true),
            pet_hit_mask::FrameDecision::HiddenByBossKey
            | pet_hit_mask::FrameDecision::HiddenByFullscreen => (None, true),
        };
        let vram_report = self.pet_vram.enforce_budget();
        let vram_secondary_fx_enabled = vram_report.secondary_fx_enabled;
        let vram_quality_pct = vram_report.quality.scale_factor_pct();
        let frame_pair = if use_soulrig {
            if stage_evaluated_this_frame {
                self.soulrig.latest_evaluated_frame().or_else(|| {
                    self.soulrig.evaluate_frame_shared(
                        ctx.cumulative_pass_nr(),
                        &self.live2d_state,
                        dt,
                    )
                })
            } else {
                self.soulrig
                    .evaluate_frame_shared(ctx.cumulative_pass_nr(), &self.live2d_state, dt)
            }
        } else {
            None
        };

        let tp_now = active_palette();
        let mut aff_mod = self.chat.affective.current_modulation();
        aff_mod.blush_boost = aff_mod
            .blush_boost
            .max(self.live2d_state.blush_alpha.clamp(0.0, 1.0));
        if matches!(
            self.live2d_state.action,
            Live2DAction::Happy | Live2DAction::Butterfly
        ) {
            aff_mod.smile_boost = aff_mod.smile_boost.max(0.85);
        }
        let stage_input_now = stage::StageAffectiveInput::from_live2d(
            ctx.cumulative_pass_nr().max(1),
            dt,
            &self.live2d_state,
            self.chat.affective.current_state(),
            aff_mod,
            self.chat.zen_mode,
            &tp_now,
            stage::BottomFeather::NONE,
        );

        let voice_energy = self
            .chat
            .streaming_speech_energy()
            .max(self.soulrig.lip_level())
            .clamp(0.0, 1.0);
        let active_whisper = self
            .live2d_state
            .speech
            .as_ref()
            .filter(|(txt, exp)| self.live2d_state.elapsed < *exp && !txt.trim().is_empty())
            .map(|(txt, _)| txt.trim().to_string());
        let active_motion_id = self.soulrig.active_motion_id().map(str::to_string);
        let rig_needs_60fps = (use_soulrig && self.soulrig.needs_floating_60fps())
            || (!use_soulrig && self.stage_ctrl.needs_continuous_60fps())
            || self.chat.streaming
            || self.soulrig.is_voice_playing()
            || self.live2d_state.blush_alpha > 0.05;

        if let Ok(mut st) = self.floating_bridge.lock() {
            st.use_soulrig = use_soulrig;
            st.stage_input = stage_input_now;
            match frame_pair {
                Some((doc, eval)) => {
                    st.doc = Some(doc);
                    st.eval = Some(eval);
                }
                None => {
                    st.doc = None;
                    st.eval = None;
                }
            }
            st.theme = active_theme();
            st.voice_energy = voice_energy;
            st.bounce = self.live2d_state.bounce;
            st.whisper = active_whisper.or(active_bubble_text);
            st.active_motion_id = active_motion_id;
            st.rig_needs_60fps = rig_needs_60fps;
            st.pixel_passthrough_enabled = self.pet_pixel_passthrough_enabled;
            st.interactive_override = self.pet_hit_mask.is_interactive_override();
            st.boss_key_hidden = self.pet_power.is_boss_key_hidden();
            st.power_interval_ms = power_interval_ms;
            st.power_sleep_zero_fps = power_sleep_zero_fps;
            st.vram_secondary_fx_enabled = vram_secondary_fx_enabled;
            st.vram_quality_pct = vram_quality_pct;
            let cur_mask_rev = self.pet_hit_mask.rebuild_count();
            if st.hit_mask_sync_rev != cur_mask_rev {
                st.hit_mask_snapshot = self.pet_hit_mask.clone();
                st.hit_mask_sync_rev = cur_mask_rev;
            }
            st.elapsed = self.elapsed;
        }

        let bridge = Arc::clone(&self.floating_bridge);
        let gl_slot = self.floating_gl.clone();
        let floating_stage = Arc::clone(&self.floating_stage_ctrl);
        let frame_scheduler = Arc::clone(&self.frame_scheduler);
        let vp_id = ViewportId::from_hash_of("agentsoul_floating_companion");
        let builder = ViewportBuilder::default()
            .with_title("AgentSoul 悬浮桌宠")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_inner_size(vec2(320.0, 440.0))
            .with_min_inner_size(vec2(240.0, 320.0))
            .with_resizable(true)
            .with_taskbar(false);

        ctx.show_viewport_deferred(vp_id, builder, move |vp_ctx, _class| {
            let vp_dt = vp_ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
            if vp_ctx.input(|i| i.viewport().close_requested()) {
                if let Ok(mut st) = bridge.lock() {
                    st.cmds.push(FloatingCmd::CloseFloating);
                }
                return;
            }

            let (
                use_sr,
                mut stage_input,
                doc_opt,
                eval_opt,
                theme,
                v_energy,
                bounce,
                whisper,
                active_mid,
                passthrough,
                show_all,
                quick_chat_open,
                rig_needs_60,
                hovered,
                elapsed,
                hud_alpha,
                hud_animating,
            ) = {
                let Ok(mut st) = bridge.lock() else {
                    return;
                };
                if st.pending_recover_position {
                    st.pending_recover_position = false;
                    let dpi = vp_ctx.pixels_per_point();
                    let win_sz = vp_ctx.screen_rect().size();
                    let work_area = query_primary_work_area_logical(dpi);
                    let safe_pos = compute_safe_pet_recovery_pos(work_area, win_sz, 28.0);
                    vp_ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    vp_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(false));
                    vp_ctx.send_viewport_cmd(ViewportCommand::OuterPosition(safe_pos));
                }
                if st.pending_passthrough_sync {
                    st.pending_passthrough_sync = false;
                    vp_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(
                        st.passthrough && !st.interactive_override,
                    ));
                } else if st.pixel_passthrough_enabled && !st.interactive_override {
                    // Wave 10 P1 #16：基于真实绘制矩形 `hit_test_in_rect` + 系统光标坐标（穿透后仍能感知鼠标回落不透明区自动恢复交互）
                    let dpi = vp_ctx.pixels_per_point().max(0.1);
                    let screen = vp_ctx.screen_rect();
                    let draw_rect = [
                        screen.left() + 6.0,
                        screen.top() + 34.0,
                        (screen.width() - 12.0).max(1.0),
                        (screen.height() - 76.0).max(1.0),
                    ];
                    let local_cursor = vp_ctx.input(|i| i.pointer.hover_pos()).or_else(|| {
                        let (phys_x, phys_y) = query_os_cursor_screen_pos()?;
                        let outer = vp_ctx.input(|i| i.viewport().outer_rect)?;
                        Some(pos2(
                            phys_x / dpi - outer.left(),
                            phys_y / dpi - outer.top(),
                        ))
                    });
                    if let Some(pos) = local_cursor {
                        let hit = st.hit_mask_snapshot.hit_test_in_rect(
                            pet_hit_mask::ScreenPoint::new(pos.x, pos.y),
                            draw_rect,
                            dpi,
                            16,
                        );
                        let want_pass = !hit;
                        if want_pass != st.passthrough {
                            st.passthrough = want_pass;
                            vp_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(want_pass));
                        }
                    }
                }
                if st.pending_corner_snap {
                    st.pending_corner_snap = false;
                    let win_sz = vp_ctx.screen_rect().size();
                    let mon_sz = vp_ctx
                        .input(|i| i.viewport().monitor_size)
                        .unwrap_or(vec2(1920.0, 1080.0));
                    let pad = 28.0_f32;
                    let target_pos = match st.corner_idx % 4 {
                        0 => pos2(
                            (mon_sz.x - win_sz.x - pad).max(pad),
                            (mon_sz.y - win_sz.y - pad - 44.0).max(pad),
                        ),
                        1 => pos2(pad, (mon_sz.y - win_sz.y - pad - 44.0).max(pad)),
                        2 => pos2((mon_sz.x - win_sz.x - pad).max(pad), pad + 18.0),
                        _ => pos2(pad, pad + 18.0),
                    };
                    vp_ctx.send_viewport_cmd(ViewportCommand::OuterPosition(target_pos));
                }

                let hovered = vp_ctx.input(|i| i.pointer.has_pointer()) && !st.passthrough;
                let target_alpha = if hovered || st.show_all_motions || st.quick_chat_open {
                    1.0
                } else {
                    0.0
                };
                let prev_alpha = st.hud_alpha;
                st.hud_alpha += (target_alpha - st.hud_alpha) * (vp_dt * 8.5).min(1.0);
                if st.hud_alpha < 0.01 && target_alpha == 0.0 {
                    st.hud_alpha = 0.0;
                }
                let hud_animating = (st.hud_alpha - prev_alpha).abs() > 0.002
                    || (st.hud_alpha - target_alpha).abs() > 0.015;

                (
                    st.use_soulrig,
                    st.stage_input.clone(),
                    st.doc.clone(),
                    st.eval.clone(),
                    st.theme,
                    st.voice_energy,
                    st.bounce,
                    st.whisper.clone(),
                    st.active_motion_id.clone(),
                    st.passthrough,
                    st.show_all_motions,
                    st.quick_chat_open,
                    st.rig_needs_60fps,
                    hovered,
                    st.elapsed,
                    st.hud_alpha,
                    hud_animating,
                )
            };

            let tp = theme.palette();
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(Color32::TRANSPARENT))
                .show(vp_ctx, |ui| {
                    let full = ui.max_rect();

                    // 1. 透明画布角色交互区（拖拽移动窗口 / 双击唤主窗 / 悬停眼珠追视 / 单击摸头脸红闭眼微笑）
                    let char_rect = Rect::from_min_max(
                        pos2(full.left() + 6.0, full.top() + 34.0),
                        pos2(full.right() - 6.0, full.bottom() - 42.0),
                    );
                    let char_resp = ui.allocate_rect(char_rect, Sense::click_and_drag());
                    if let Some(pos) = char_resp.hover_pos() {
                        let nx = ((pos.x - char_rect.center().x) / (char_rect.width() * 0.5))
                            .clamp(-1.0, 1.0);
                        let ny = ((pos.y - char_rect.center().y) / (char_rect.height() * 0.5))
                            .clamp(-1.0, 1.0);
                        stage_input.gaze_xy = [nx, (-ny).clamp(-1.0, 1.0)];
                        if let Ok(mut st) = bridge.lock() {
                            st.cmds.push(FloatingCmd::SetLook(nx, ny));
                        }
                    }
                    if char_resp.drag_started() {
                        vp_ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    } else if char_resp.double_clicked() {
                        if let Ok(mut st) = bridge.lock() {
                            st.cmds.push(FloatingCmd::FocusMain);
                        }
                    } else if char_resp.clicked() {
                        if let Some(pos) = char_resp.interact_pointer_pos() {
                            let nx = ((pos.x - char_rect.left()) / char_rect.width().max(1.0))
                                .clamp(0.0, 1.0);
                            let ny = ((pos.y - char_rect.top()) / char_rect.height().max(1.0))
                                .clamp(0.0, 1.0);
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::InteractNormalized(nx, ny));
                            }
                        }
                    }

                    char_resp.context_menu(|ui| {
                        if ui.button("恢复交互 (解除穿透)").clicked() {
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::RestoreInteractive);
                            }
                            ui.close_menu();
                        }
                        if ui.button("切换老板键隐藏").clicked() {
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::ToggleBossKey);
                            }
                            ui.close_menu();
                        }
                        if ui.button("显示主工作台窗口").clicked() {
                            if let Ok(mut st) = bridge.lock() {
                                st.cmds.push(FloatingCmd::FocusMain);
                            }
                            ui.close_menu();
                        }
                    });
                    let p = ui.painter();

                    // 2. 极轻柔透明月晕光环（受 PetVramBudgeter secondary_fx_enabled 与纹理质量档位真实控制）
                    let (vram_fx_on, vram_q_scale) = bridge
                        .lock()
                        .ok()
                        .map(|st| {
                            (
                                st.vram_secondary_fx_enabled,
                                (st.vram_quality_pct as f32 / 100.0).clamp(0.35, 1.0),
                            )
                        })
                        .unwrap_or((true, 1.0));
                    if vram_fx_on {
                        let aura_center =
                            pos2(full.center().x, full.center().y + full.height() * 0.14);
                        let breath = 0.5 + 0.5 * (elapsed * 1.8).sin();
                        let aura_r = (full.width().min(full.height()) * 0.36)
                            * (1.0 + 0.10 * v_energy)
                            * (0.75 + 0.25 * vram_q_scale);
                        paint_radial_glow(
                            p,
                            aura_center,
                            aura_r * 1.18,
                            tp.accent_primary,
                            ((18.0 + 30.0 * v_energy + 8.0 * breath) * vram_q_scale) as u8,
                        );
                        if v_energy > 0.05 {
                            p.circle_stroke(
                                aura_center,
                                aura_r * (0.78 + 0.14 * v_energy),
                                Stroke::new(
                                    1.5_f32 + 1.0_f32 * v_energy,
                                    palette::with_alpha(
                                        tp.accent_highlight,
                                        ((55.0 + 135.0 * v_energy) * vram_q_scale).min(215.0) as u8,
                                    ),
                                ),
                            );
                        }
                    }

                    // 3. 优先渲染 StageController 正版 `.microrig` 活体（仅显式开启 SoulRig 骨骼态时才走 gl_slot）
                    let mut painted_gl = false;
                    if !use_sr {
                        stage_input.frame_id = vp_ctx.cumulative_pass_nr().max(1);
                        stage_input.dt = vp_dt;
                        stage_input.ambient = stage::StageAmbientTint::from_palette(&tp);
                        stage_input.bottom_feather = stage::BottomFeather::NONE;
                        if let Ok(mut fsc) = floating_stage.lock() {
                            painted_gl = fsc.paint_floating_transparent(p, char_rect, &stage_input);
                        }
                    } else if let (Some(doc), Some(eval)) = (doc_opt, eval_opt) {
                        let float_ambient = ambient_light_for_palette(&tp, false);
                        painted_gl = gl_slot.paint_transparent(
                            p,
                            full,
                            char_rect,
                            doc,
                            eval,
                            bounce,
                            float_ambient,
                        );
                    }
                    if !painted_gl {
                        let orb_c = char_rect.center();
                        paint_radial_glow(p, orb_c, 62.0, tp.accent_highlight, 56);
                        paint_icon(
                            p,
                            orb_c,
                            52.0,
                            theme_icon_for(theme),
                            tp.accent_highlight,
                            elapsed,
                        );
                    }

                    // 4. 头顶半透明琉璃轻语气泡（支持柔和多行折行，告别 28 字单行硬截断！）
                    if let Some(ref line) = whisper {
                        let max_chars = 120usize;
                        let clipped: String = line.chars().take(max_chars).collect();
                        let display = if line.chars().count() > max_chars {
                            format!("{clipped}…")
                        } else {
                            clipped
                        };
                        let max_text_w = (full.width() - 44.0).clamp(150.0, 268.0);
                        let galley = p.layout(
                            display,
                            FontId::proportional(11.5),
                            tp.text_primary,
                            max_text_w,
                        );
                        let bw = (galley.size().x + 24.0).clamp(64.0, full.width() - 20.0);
                        let bh = (galley.size().y + 14.0).clamp(28.0, 96.0);
                        let bubble_y = if hud_alpha > 0.25 {
                            full.top() + 38.0
                        } else {
                            full.top() + 10.0
                        };
                        let bubble_rect = Rect::from_center_size(
                            pos2(full.center().x, bubble_y + bh * 0.5),
                            vec2(bw, bh),
                        );
                        p.rect_filled(
                            bubble_rect,
                            CornerRadius::same(12),
                            palette::with_alpha(tp.bg_glass_strong, 222),
                        );
                        p.rect_stroke(
                            bubble_rect,
                            CornerRadius::same(12),
                            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_highlight, 155)),
                            StrokeKind::Inside,
                        );
                        let text_clip = bubble_rect.shrink2(vec2(10.0, 6.0));
                        let clipped_p = p.with_clip_rect(text_clip);
                        let text_x = bubble_rect.center().x - galley.size().x * 0.5;
                        let text_y =
                            (bubble_rect.center().y - galley.size().y * 0.5).max(text_clip.top());
                        clipped_p.galley(pos2(text_x, text_y), galley, tp.text_primary);
                    }

                    // 5. 自动淡隐极简琉璃 HUD（移出窗口后平滑淡至 0.0，桌面仅留灵动活体！）
                    if hud_alpha > 0.02 {
                        let a_bg = (196.0 * hud_alpha) as u8;
                        let a_bd = (145.0 * hud_alpha) as u8;
                        let a_txt = (255.0 * hud_alpha) as u8;

                        // 顶部微控制条：拖拽 / 穿透 / 贴角 / 主窗 / 关闭
                        egui::Area::new(Id::new("floating_companion_top_hud"))
                            .order(Order::Foreground)
                            .anchor(Align2::CENTER_TOP, vec2(0.0, 6.0))
                            .interactable(hud_alpha > 0.2)
                            .show(vp_ctx, |ui| {
                                Frame::NONE
                                    .fill(palette::with_alpha(tp.bg_chrome, a_bg))
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        palette::with_alpha(tp.border_glass, a_bd),
                                    ))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            let drag_resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new("拖动").size(11.0).color(
                                                            palette::with_alpha(
                                                                tp.accent_secondary,
                                                                a_txt,
                                                            ),
                                                        ),
                                                    )
                                                    .sense(Sense::drag()),
                                                )
                                                .on_hover_text("按住此处或人物身体即可自由拖动");
                                            if drag_resp.drag_started() {
                                                vp_ctx
                                                    .send_viewport_cmd(ViewportCommand::StartDrag);
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "穿透",
                                                passthrough,
                                                crate::theme::active_palette().semantic_warn,
                                                hud_alpha,
                                            )
                                            .on_hover_text(
                                                "开启鼠标点击穿透（主窗或 Ctrl+Shift+C 恢复）",
                                            )
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::TogglePassthrough);
                                                }
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "贴角",
                                                false,
                                                tp.accent_secondary,
                                                hud_alpha,
                                            )
                                            .on_hover_text("在屏幕四角之间快速停靠吸附")
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::CycleCorner);
                                                }
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "主窗",
                                                false,
                                                tp.accent_highlight,
                                                hud_alpha,
                                            )
                                            .on_hover_text("显示并聚焦主工作台窗口")
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::FocusMain);
                                                }
                                            }
                                            if floating_hud_chip(
                                                ui,
                                                "关闭",
                                                false,
                                                crate::theme::active_palette().semantic_err,
                                                hud_alpha,
                                            )
                                            .on_hover_text("收起透明悬浮桌宠")
                                            .clicked()
                                            {
                                                if let Ok(mut st) = bridge.lock() {
                                                    st.cmds.push(FloatingCmd::CloseFloating);
                                                }
                                            }
                                        });
                                    });
                            });

                        // 底部微控制条：一键速聊输入条 + 5 快捷 3D 动作 + 可展开全部 13 动作抽屉
                        egui::Area::new(Id::new("floating_companion_bottom_hud"))
                            .order(Order::Foreground)
                            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -6.0))
                            .interactable(hud_alpha > 0.2)
                            .show(vp_ctx, |ui| {
                                Frame::NONE
                                    .fill(palette::with_alpha(tp.bg_chrome, a_bg))
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        palette::with_alpha(tp.border_glass, a_bd),
                                    ))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.vertical_centered(|ui| {
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            if quick_chat_open {
                                                let mut draft = String::new();
                                                let mut need_focus = false;
                                                if let Ok(mut st) = bridge.lock() {
                                                    draft = st.quick_chat_input.clone();
                                                    need_focus = st.quick_chat_focus_req;
                                                    st.quick_chat_focus_req = false;
                                                }
                                                let mut send_now = false;
                                                let mut close_now = false;
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    let input_w =
                                                        (full.width() - 92.0).clamp(138.0, 230.0);
                                                    let resp = ui.add_sized(
                                                        vec2(input_w, 24.0),
                                                        egui::TextEdit::singleline(&mut draft)
                                                            .hint_text(
                                                                "说一句话直达对话 (Enter)...",
                                                            )
                                                            .font(FontId::proportional(11.5))
                                                            .margin(Margin::symmetric(8, 4)),
                                                    );
                                                    if need_focus {
                                                        resp.request_focus();
                                                    }
                                                    if resp.lost_focus()
                                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                                    {
                                                        send_now = true;
                                                    }
                                                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                                                        close_now = true;
                                                    }
                                                    if floating_hud_chip(
                                                        ui,
                                                        "发",
                                                        true,
                                                        tp.accent_primary,
                                                        hud_alpha,
                                                    )
                                                    .on_hover_text("立即发送至主对话会话")
                                                    .clicked()
                                                    {
                                                        send_now = true;
                                                    }
                                                    if floating_hud_chip(
                                                        ui,
                                                        "收",
                                                        false,
                                                        tp.text_muted,
                                                        hud_alpha,
                                                    )
                                                    .on_hover_text("收起速聊输入条")
                                                    .clicked()
                                                    {
                                                        close_now = true;
                                                    }
                                                });
                                                if let Ok(mut st) = bridge.lock() {
                                                    if send_now {
                                                        let clean = draft.trim().to_string();
                                                        if !clean.is_empty() {
                                                            st.cmds.push(
                                                                FloatingCmd::SendQuickChat(clean),
                                                            );
                                                            st.quick_chat_input.clear();
                                                            st.quick_chat_open = false;
                                                        } else {
                                                            st.quick_chat_input = draft;
                                                        }
                                                    } else if close_now {
                                                        st.quick_chat_input = draft;
                                                        st.quick_chat_open = false;
                                                    } else {
                                                        st.quick_chat_input = draft;
                                                    }
                                                }
                                            }
                                            if show_all {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.set_max_width(288.0);
                                                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                                                    for spec in BUILTIN_MOTION_SPECS {
                                                        let active =
                                                            active_mid.as_deref() == Some(spec.id);
                                                        if floating_hud_chip(
                                                            ui,
                                                            spec.short_zh,
                                                            active,
                                                            tp.accent_primary,
                                                            hud_alpha,
                                                        )
                                                        .on_hover_text(spec.full_zh)
                                                        .clicked()
                                                        {
                                                            if let Ok(mut st) = bridge.lock() {
                                                                if active && spec.id != "free_idle"
                                                                {
                                                                    st.cmds.push(
                                                                        FloatingCmd::StopMotion,
                                                                    );
                                                                } else {
                                                                    st.cmds.push(
                                                                        FloatingCmd::PlayMotion(
                                                                            spec.id,
                                                                        ),
                                                                    );
                                                                }
                                                            }
                                                        }
                                                    }
                                                });
                                            }
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                if floating_hud_chip(
                                                    ui,
                                                    "速聊",
                                                    quick_chat_open,
                                                    tp.accent_highlight,
                                                    hud_alpha,
                                                )
                                                .on_hover_text(
                                                    "一键呼出透明速聊输入条，直达主对话会话",
                                                )
                                                .clicked()
                                                {
                                                    if let Ok(mut st) = bridge.lock() {
                                                        st.quick_chat_open = !st.quick_chat_open;
                                                        if st.quick_chat_open {
                                                            st.quick_chat_focus_req = true;
                                                        }
                                                    }
                                                }
                                                for mid in QUICK_COMPANION_MOTION_IDS {
                                                    let spec = find_motion_spec(mid);
                                                    let lbl =
                                                        spec.map(|s| s.short_zh).unwrap_or(mid);
                                                    let active = active_mid.as_deref() == Some(mid);
                                                    if floating_hud_chip(
                                                        ui,
                                                        lbl,
                                                        active,
                                                        tp.accent_primary,
                                                        hud_alpha,
                                                    )
                                                    .on_hover_text(
                                                        spec.map(|s| s.full_zh).unwrap_or(mid),
                                                    )
                                                    .clicked()
                                                    {
                                                        if let Ok(mut st) = bridge.lock() {
                                                            if active {
                                                                st.cmds
                                                                    .push(FloatingCmd::StopMotion);
                                                            } else {
                                                                st.cmds.push(
                                                                    FloatingCmd::PlayMotion(mid),
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                                if floating_hud_chip(
                                                    ui,
                                                    if show_all { "收起" } else { "全13" },
                                                    show_all,
                                                    tp.accent_secondary,
                                                    hud_alpha,
                                                )
                                                .on_hover_text("展开或收起全部 13 项 3D 动作编舞")
                                                .clicked()
                                                {
                                                    if let Ok(mut st) = bridge.lock() {
                                                        st.show_all_motions = !st.show_all_motions;
                                                    }
                                                }
                                            });
                                        });
                                    });
                            });
                    }
                });

            // Wave 10 P2 #8：SleepZeroFps 真正零自唤醒休眠（不发 500ms 定时自唤醒；仅穿透轮询或活跃渲染才调度下次重绘）
            let mut scheduler = frame_scheduler.lock().unwrap_or_else(|error| {
                eprintln!("桌宠帧调度器锁已损坏，继续使用内部状态: {error}");
                error.into_inner()
            });
            let next_repaint_opt = if let Ok(mut st) = bridge.lock() {
                let sleeping_idle = st.power_sleep_zero_fps
                    && !hovered
                    && !hud_animating
                    && !quick_chat_open
                    && !show_all
                    && !rig_needs_60
                    && v_energy <= 0.02
                    && whisper.is_none();
                if sleeping_idle && !st.passthrough {
                    st.last_active_60fps = false;
                    scheduler.set_active(
                        frame_scheduler::FLOATING_VIEWPORT_KEY,
                        frame_scheduler::ActivityReason::Live2d,
                        false,
                    );
                    scheduler.set_deadline(frame_scheduler::FLOATING_VIEWPORT_KEY, None);
                    scheduler
                        .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                } else if sleeping_idle
                    && st.passthrough
                    && st.pixel_passthrough_enabled
                    && !st.interactive_override
                {
                    // 穿透态下保持低频 120ms 系统光标检测，确保鼠标回到角色不透明区可瞬间恢复交互
                    st.last_active_60fps = false;
                    scheduler.set_active(
                        frame_scheduler::FLOATING_VIEWPORT_KEY,
                        frame_scheduler::ActivityReason::Live2d,
                        false,
                    );
                    scheduler.set_deadline(
                        frame_scheduler::FLOATING_VIEWPORT_KEY,
                        Some(Instant::now() + Duration::from_millis(120)),
                    );
                    scheduler
                        .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                } else {
                    let animated = hovered
                        || hud_animating
                        || quick_chat_open
                        || show_all
                        || rig_needs_60
                        || v_energy > 0.02
                        || whisper.is_some()
                        || !st.power_sleep_zero_fps;
                    st.last_active_60fps = animated;
                    if animated {
                        let power_delay = st
                            .power_interval_ms
                            .map(Duration::from_millis)
                            .filter(|delay| *delay > frame_scheduler::TARGET_FRAME_PERIOD);
                        scheduler.set_active(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            frame_scheduler::ActivityReason::Live2d,
                            power_delay.is_none(),
                        );
                        scheduler.set_deadline(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            power_delay.map(|delay| Instant::now() + delay),
                        );
                        scheduler
                            .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                    } else {
                        scheduler.set_active(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            frame_scheduler::ActivityReason::Live2d,
                            false,
                        );
                        scheduler.set_deadline(
                            frame_scheduler::FLOATING_VIEWPORT_KEY,
                            sleeping_idle.then(|| Instant::now() + Duration::from_millis(120)),
                        );
                        scheduler
                            .on_frame(frame_scheduler::FLOATING_VIEWPORT_KEY, Instant::now())
                    }
                }
            } else {
                Some(frame_scheduler::TARGET_FRAME_PERIOD)
            };
            drop(scheduler);
            if let Some(delay) = next_repaint_opt {
                vp_ctx.request_repaint_after(delay);
            }
        });
    }

    /// 渲染灵境左上角悬浮控制条：「六层星轨」展开胶囊（支持 `1..6 / 0 / Esc`）+ 迁入的「同步遥测」一键刷新按钮。
    /// 彻底撤出右侧 55% 角色落地裙摆区，绝不遮挡人物！
    pub(crate) fn render_floating_layer_dock(&mut self, ctx: &egui::Context, stage_rect: Rect) -> f32 {
        let tp = active_palette();
        let cur_theme = active_theme();
        let dock_accent = self
            .focused_dim
            .map(|d| d.themed_color(cur_theme))
            .unwrap_or(tp.accent_highlight);

        let mut expanded = self.live2d_layer_dock_expanded;
        let mut sync_clicked = false;
        egui::Area::new(Id::new("soul_six_layer_live2d_trigger"))
            .order(Order::Foreground)
            .fixed_pos(pos2(stage_rect.left() + 28.0, stage_rect.top() + 14.0))
            .interactable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let lbl = if expanded {
                        "收起星轨"
                    } else {
                        "六层星轨"
                    };
                    if action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        lbl,
                        dock_accent,
                        expanded || self.focused_dim.is_some(),
                        self.elapsed,
                    )
                    .on_hover_text("展开/收起 Soul 六层快速观测条（也支持键盘 1-6 / Esc 直达）")
                    .clicked()
                    {
                        expanded = !expanded;
                    }

                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "同步遥测",
                        tp.accent_secondary,
                        false,
                        self.elapsed,
                    )
                    .on_hover_text(
                        "立即向 Core 同步最新六层遥测、宿主、联邦与 Kernel 索引状态 (F5 / Ctrl+R)",
                    )
                    .clicked()
                    {
                        sync_clicked = true;
                    }

                    if expanded {
                        let bg_slot = ui.painter().add(Shape::Noop);
                        let inner =
                            Frame::NONE
                                .inner_margin(Margin::symmetric(6, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        for (idx, dim) in
                                            GalaxyDimension::ALL.into_iter().enumerate()
                                        {
                                            let status_col = self.dimension_status_color(dim);
                                            let active = self.focused_dim == Some(dim);
                                            let tip =
                                                format!("{} (快捷键 {})", dim.label(), idx + 1);
                                            if layer_dock_pill(
                                                ui,
                                                dim.short_zh(),
                                                status_col,
                                                active,
                                                dim.themed_color(cur_theme),
                                                self.elapsed,
                                            )
                                            .on_hover_text(tip)
                                            .clicked()
                                            {
                                                if active {
                                                    self.set_focused_dim(None);
                                                } else {
                                                    self.set_focused_dim(Some(dim));
                                                }
                                            }
                                        }
                                    });
                                });
                        let st = soul_gfx::SdfSurfaceStyle::from_theme(
                            &tp,
                            None,
                            Some(tp.bg_glass_strong),
                            Some(dock_accent),
                            None,
                            !tp.is_light,
                            None,
                        );
                        soul_gfx::paint_sdf_surface_into_slot(
                            ui.painter(),
                            bg_slot,
                            inner.response.rect,
                            &st,
                        );
                    }
                });
            });
        self.live2d_layer_dock_expanded = expanded;
        if sync_clicked {
            self.refresh_active_page(true);
            self.show_toast("已同步灵境与 Core 实时遥测", true);
        }
        14.0
    }
}
