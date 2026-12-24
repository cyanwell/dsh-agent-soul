use super::ui_helpers::glass_section_box;
use super::{PetDesktopSettingsAction, SettingsPanelState};
use crate::theme::active_palette;
use crate::ui_kit::{action_pill_button, status_beacon, toggle_pill_switch, IconKind};
use egui::{vec2, RichText, Ui};

/// Wave 2 · Track 4：AgentSoul 独有灵魂机制设置窗（4 块高定卡片 + 热生效/需重启徽章 + 高级微调折叠）。
/// 渲染 Wave 10-B「Live2D 与桌宠浮窗」完整设置区块（零硬编码 RGB、零豆腐块）。
pub(super) fn render_live2d_pet_section(ui: &mut Ui, state: &mut SettingsPanelState, elapsed: f32) {
    use crate::pet_hit_mask::{FullscreenPolicy, PowerTier, TextureQuality};
    let tp = active_palette();
    let snap = state.pet_snapshot.clone();

    // 1. 悬浮桌宠总控 + 像素穿透 + 防误锁安全开关
    glass_section_box(ui, tp.accent_highlight, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "Live2D 与桌宠浮窗控制",
                14.5,
                tp.text_primary,
            ));
            status_beacon(
                ui,
                if snap.boss_key_hidden {
                    "老板键已隐藏"
                } else if snap.floating_open {
                    "桌宠浮窗运行中"
                } else {
                    "桌宠浮窗未开启"
                },
                if snap.boss_key_hidden {
                    tp.semantic_warn
                } else if snap.floating_open {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
                snap.floating_open && !snap.boss_key_hidden,
                elapsed,
            );
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "透明区点击自动穿透至下层应用，角色本体区响应摸头与拖拽；防误锁强制交互开关保证永不锁死。",
            )
            .size(12.0)
            .color(tp.text_secondary),
        );
        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if action_pill_button(
                ui,
                Some(IconKind::FloatingPet),
                if snap.floating_open {
                    "收起悬浮桌宠"
                } else {
                    "唤出悬浮桌宠"
                },
                tp.accent_highlight,
                snap.floating_open,
                elapsed,
            )
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::ToggleFloating);
            }

            let mut pixel_pass = snap.pixel_passthrough_enabled;
            if toggle_pill_switch(ui, &mut pixel_pass, "像素级透明穿透", tp.accent_primary)
                .changed()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::SetPixelPassthrough(pixel_pass));
            }

            let mut override_on = snap.interactive_override;
            if toggle_pill_switch(
                ui,
                &mut override_on,
                "防误锁强制交互 (interactive_override)",
                tp.semantic_warn,
            )
            .changed()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::SetInteractiveOverride(
                        override_on,
                    ));
            }

            if action_pill_button(
                ui,
                Some(IconKind::Lock),
                "立即恢复交互",
                tp.semantic_ok,
                snap.interactive_override,
                elapsed,
            )
            .on_hover_text("一键解除透明穿透并启用防误锁恢复交互")
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::RestoreInteractiveNow);
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "CPU 降采样掩码重建次数: {} (仅纹理/尺寸/DPI 变更时重建，零逐帧 GPU 读回)",
                snap.hit_mask_rebuild_count
            ))
            .size(12.0)
            .color(tp.text_muted),
        );
    });
    ui.add_space(10.0);

    // 2. 功耗档位 + 静止休眠 + 全屏免打扰 + 老板键
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.label(crate::ui_kit::bold_text(
            "功耗档位、全屏免打扰与老板键",
            14.0,
            tp.text_primary,
        ));
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("功耗档位:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for (tier, lbl, hint) in [
                (
                    PowerTier::Flagship60,
                    "旗舰 60",
                    "活跃 60fps / 静止降频 15fps / 长时间无交互 0fps 休眠",
                ),
                (
                    PowerTier::Balanced30,
                    "均衡 30",
                    "活跃 30fps / 静止降频 15fps / 长时间无交互 0fps 休眠 (推荐)",
                ),
                (
                    PowerTier::Eco15,
                    "省电 15",
                    "活跃 15fps / 静止降频 10fps / 核显与笔记本超长续航",
                ),
            ] {
                if action_pill_button(
                    ui,
                    None,
                    lbl,
                    tp.accent_primary,
                    snap.power_tier == tier,
                    elapsed,
                )
                .on_hover_text(hint)
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetPowerTier(tier));
                }
            }
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("全屏免打扰:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for (pol, lbl) in [
                (FullscreenPolicy::AutoHide, "全屏自动隐藏"),
                (FullscreenPolicy::DndBubbleOnly, "全屏仅静默气泡"),
                (FullscreenPolicy::KeepVisible, "全屏保持可见"),
            ] {
                if action_pill_button(
                    ui,
                    None,
                    lbl,
                    tp.accent_secondary,
                    snap.fullscreen_policy == pol,
                    elapsed,
                )
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetFullscreenPolicy(pol));
                }
            }
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("静止 0fps 休眠:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for sec in [30_u64, 45, 90] {
                if action_pill_button(
                    ui,
                    None,
                    &format!("{sec} 秒"),
                    tp.semantic_info,
                    snap.idle_sleep_sec == sec,
                    elapsed,
                )
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetIdleSleepSec(sec));
                }
            }

            if action_pill_button(
                ui,
                Some(IconKind::Lock),
                if snap.boss_key_hidden {
                    "老板键: 已隐藏 (点击恢复)"
                } else {
                    "老板键: 一键隐藏桌宠"
                },
                tp.semantic_warn,
                snap.boss_key_hidden,
                elapsed,
            )
            .on_hover_text("老板键最高优先级隐藏桌宠并静默全部通知气泡")
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::ToggleBossKey);
            }
        });
        if let Some(ref reason) = snap.last_wake_reason {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("最近唤醒原因: {reason}"))
                    .size(12.0)
                    .color(tp.text_muted),
            );
        }
    });
    ui.add_space(10.0);

    // 3. 显存预算状态 + 有界气泡队列 + Web 高级 Live2D 面板入口
    glass_section_box(ui, tp.accent_secondary, |ui| {
        let used_mb = snap.vram_used_kb as f64 / 1024.0;
        let budget_mb = (snap.vram_budget_kb.max(1024)) as f64 / 1024.0;
        let quality_zh = match snap.vram_quality {
            TextureQuality::High => "高画质 (100%)",
            TextureQuality::Medium => "中画质 (60%)",
            TextureQuality::Low => "省显存 (35%)",
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "显存预算状态与高级 Live2D 入口",
                14.0,
                tp.text_primary,
            ));
            status_beacon(
                ui,
                if snap.vram_within_budget {
                    "显存预算健康"
                } else {
                    "超出显存预算"
                },
                if snap.vram_within_budget {
                    tp.semantic_ok
                } else {
                    tp.semantic_err
                },
                false,
                elapsed,
            );
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "估算显存: {:.1} MB / {:.0} MB  |  纹理档位: {}  |  次要特效: {}  |  气泡队列: {}/{} (已淘汰 {})",
                used_mb,
                budget_mb,
                quality_zh,
                if snap.secondary_fx_enabled { "开启" } else { "已降级关闭" },
                snap.bubble_queue_len,
                snap.bubble_queue_cap,
                snap.bubble_dropped_count
            ))
            .size(12.0)
            .color(tp.text_secondary),
        );
        if let Some(ref note) = snap.vram_degradation_note {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("降级记录: {note}"))
                    .size(12.0)
                    .color(tp.semantic_warn),
            );
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.label(
                RichText::new("显存上限:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            let cur_budget_mb = (snap.vram_budget_kb / 1024) as u32;
            for mb in [96_u32, 128, 256, 512] {
                if action_pill_button(
                    ui,
                    None,
                    &format!("{mb} MB"),
                    tp.accent_secondary,
                    cur_budget_mb == mb,
                    elapsed,
                )
                .clicked()
                {
                    state
                        .pending_pet_actions
                        .push(PetDesktopSettingsAction::SetVramBudgetMb(mb));
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "执行显存核算",
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::EnforceVramBudgetNow);
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "发送测试气泡",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::PushTestBubble);
            }
            if action_pill_button(
                ui,
                Some(IconKind::Galaxy),
                "打开 Web 高级 Live2D 面板",
                tp.accent_highlight,
                true,
                elapsed,
            )
            .on_hover_text("在默认浏览器打开本机同源 AgentSoul Web 高级 Live2D 控制台")
            .clicked()
            {
                state
                    .pending_pet_actions
                    .push(PetDesktopSettingsAction::OpenWebLive2dPanel);
            }
        });
    });
}
