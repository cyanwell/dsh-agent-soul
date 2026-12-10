//! AgentSoul v2.5 Wave 5 —— AuraBot 原生工坊（Soul 化 6 组 16 视图）。
//!
//! 将原外跳浏览器的 27 页 React 控制台收敛为 AgentSoul 原生 8 主题一镜到底桌面工坊：
//! - 顶部紧凑状态英雄条（引擎徽章、总开关、试运行开关、OneBot 在线灯、Outbox 深度与刷新按钮，零外部浏览器跳转）；
//! - 响应式双层分组导航（宽屏左侧 6 组 16 视图导航栏 + 右侧内容画布；窄屏自动折叠为顶部双层胶囊轨，
//!   由 `SpringPool` 与 `ui_motion::animate_bool` 驱动指示光条与平滑滑轨）；
//! - 底部弹簧悬浮「有未保存更改 · 放弃 / 保存生效」操作条（收敛后 0% CPU 休眠）。

pub mod model_media;
pub mod overview;
pub mod persona_group;
pub mod sim_ops;
pub mod state;

pub use state::{
    resolve_aurabot_channel_status, AurabotContextInfo, AurabotGroup, AurabotLogEntry,
    AurabotPersonaView, AurabotPublicConfigView, AurabotRustStatus, AurabotSection,
    AurabotSimulateResult, AurabotStudioAction, AurabotStudioState, AurabotUsageSummaryView,
};

use crate::aurabot_ui::overview::{semantic_chip, studio_card};
use crate::theme::{active_palette, contrast_on, palette, scaled_px, type_scale, ThemePalette};
use crate::ui_kit::{
    action_pill_button, bold_text, nav_pill_button, paint_glass_panel_into_slot,
    paint_icon, paint_pill_tray_into_slot, status_beacon, toggle_pill_switch, IconKind,
};
use crate::ui_motion::{self, MotionChannel, SpringConfig};
use egui::{
    pos2, vec2, Align, CornerRadius, CursorIcon, Frame, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Shape, Stroke, Ui,
};

/// 供零豆腐块自检审计的 AuraBot 原生工坊固定文案清单（零 Emoji / 零生僻符号）。
#[allow(dead_code)]
pub const AURABOT_STUDIO_UI_LABELS: &[&str] = &[
    "AuraBot 原生工坊",
    "Rust 原生引擎",
    "Node 兼容引擎",
    "总开关",
    "试运行",
    "运行与连接",
    "人格与群防",
    "模型与表达",
    "社交与生活",
    "扩展与模拟",
    "观测与安全",
    "总览仪盘",
    "网关与连接",
    "人格工坊",
    "群聊与头衔防护",
    "权限与命令",
    "对话与识图模型",
    "语音与 ASR",
    "表情包与生图画廊",
    "空间与互动",
    "主动搭话与心情",
    "B站与翻唱",
    "模块中心",
    "离线模拟器",
    "本地槽位",
    "实时日志与流水",
    "安全与备份",
    "有未保存更改",
    "放弃更改",
    "保存生效",
    "权威配置",
    "写盘状态",
];

/// AuraBot 原生工坊主入口视图。
pub fn render_aurabot_studio(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    crate::theme::ensure_custom_font_families(ui.ctx());
    let tp = active_palette();
    let mut action: Option<AurabotStudioAction> = None;

    // 推进工坊内部弹簧池（导航光条与底部未保存操作条），收敛后 0% CPU 休眠
    state.springs.set_target_channel(
        "dirty_bar",
        if state.dirty { 1.0 } else { 0.0 },
        0.0,
        SpringConfig::MODAL_POP,
        MotionChannel::OpacityOrColor,
    );
    state.springs.set_target_channel(
        "nav_active_idx",
        state.active_section.index() as f32,
        state.active_section.index() as f32,
        SpringConfig::SNAPPY_TAB,
        MotionChannel::SpatialGeometry,
    );
    state.springs.tick_and_request_repaint(ui.ctx(), ctx_info.dt);

    // 1. 顶部紧凑状态英雄条
    if let Some(a) = render_hero_bar(ui, &tp, state, ctx_info) {
        action = Some(a);
    }

    // 轻提示横幅（保存成功 / 报错反馈）
    if let Some(ref msg) = state.notice_text.clone() {
        ui.add_space(6.0);
        let tone = if state.notice_is_err {
            tp.semantic_err
        } else {
            tp.semantic_ok
        };
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, tone, 0.14, 225))
            .stroke(Stroke::new(0.9_f32, palette::with_alpha(tone, 145)))
            .corner_radius(CornerRadius::same(tp.chip_radius()))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(msg, type_scale::CAPTION, tone));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            "关闭",
                            tp.text_muted,
                            false,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            state.notice_text = None;
                        }
                    });
                });
            });
    }

    ui.add_space(10.0);

    // 2. 响应式主体：宽屏左导航 + 右画布；窄屏顶部双层胶囊 + 下方画布
    let avail_w = ui.available_width();
    let dirty_t = state.springs.get_or("dirty_bar", 0.0).clamp(0.0, 1.0);
    let dirty_reserve = if dirty_t > 0.02 { 58.0 * dirty_t } else { 0.0 };
    let screen_ideal_h = (ui.ctx().screen_rect().height() - 320.0).clamp(440.0, 760.0);
    let body_h = (ui.available_height() - dirty_reserve - 6.0)
        .max(screen_ideal_h)
        .max(320.0);

    if avail_w >= 860.0 {
        let nav_w = 216.0_f32;
        let content_w = (avail_w - nav_w - 12.0).max(400.0);
        ui.horizontal_top(|ui| {
            // 左侧 6 组 16 视图分组导航栏（必须显式 Layout::top_down，防止继承外层 horizontal_top 导致文字重叠）
            ui.allocate_ui_with_layout(
                vec2(nav_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(nav_w);
                    ui.set_max_width(nav_w);
                    render_sidebar_nav(ui, &tp, state, ctx_info.elapsed, body_h);
                },
            );
            ui.add_space(12.0);
            // 右侧滚动内容画布（同样显式 Layout::top_down）
            ui.allocate_ui_with_layout(
                vec2(content_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(content_w);
                    ScrollArea::vertical()
                        .id_salt("ab_studio_content_wide")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            if let Some(a) = render_active_section(ui, state, ctx_info) {
                                action = Some(a);
                            }
                            ui.add_space(16.0);
                        });
                },
            );
        });
    } else {
        // 窄屏：顶部双层分组胶囊导航
        render_compact_top_nav(ui, &tp, state, ctx_info.elapsed);
        ui.add_space(8.0);
        let narrow_h = (ui.available_height() - dirty_reserve - 6.0)
            .max(screen_ideal_h)
            .max(260.0);
        ui.allocate_ui_with_layout(
            vec2(avail_w, narrow_h),
            Layout::top_down(Align::Min),
            |ui| {
                ScrollArea::vertical()
                    .id_salt("ab_studio_content_narrow")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if let Some(a) = render_active_section(ui, state, ctx_info) {
                            action = Some(a);
                        }
                        ui.add_space(16.0);
                    });
            },
        );
    }

    // 3. 底部弹簧悬浮「有未保存更改 · 放弃 / 保存生效」操作条
    if dirty_t > 0.02 {
        ui.add_space(6.0);
        if let Some(a) = render_dirty_action_bar(ui, &tp, state, dirty_t, ctx_info.elapsed) {
            action = Some(a);
        }
    }

    action
}

/// 顶部紧凑状态英雄条（彻底消灭外跳外部浏览器的按钮）。
fn render_hero_bar(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let mut action = None;

    studio_card(ui, tp, Some(tp.accent_primary), true, |ui| {
        ui.horizontal_wrapped(|ui| {
            // 品牌标题 + 引擎徽章
            ui.label(bold_text(
                "AuraBot 原生工坊",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));

            let ch_summary = resolve_aurabot_channel_status(
                &state.status,
                ctx_info,
                state.draft_config.rust_direct_ws,
            );
            let engine_col = if state.status.is_rust_engine() {
                tp.accent_primary
            } else {
                tp.accent_secondary
            };
            semantic_chip(ui, tp, &ch_summary.control_plane_label, engine_col, true);

            // QQ 消息面真实连通状态灯（standby 下绝不被 Rust ws_online=false 覆盖）
            let online_col = match ch_summary.qq_channel_tone {
                "ok" => tp.semantic_ok,
                "err" => tp.semantic_err,
                "warn" => tp.semantic_warn,
                _ => tp.semantic_info,
            };
            status_beacon(
                ui,
                &ch_summary.qq_channel_label,
                online_col,
                ch_summary.qq_channel_connected,
                ctx_info.elapsed,
            );

            // Outbox 深度徽章
            semantic_chip(
                ui,
                tp,
                &format!("Outbox {}", state.status.outbox_depth),
                if state.status.outbox_depth > 0 {
                    tp.semantic_warn
                } else {
                    tp.semantic_info
                },
                false,
            );

            // 若存在近期错误日志，展示直跳报错溯源日志页的柔和红/琥珀角标
            let err_cnt = state.error_log_count();
            if err_cnt > 0 {
                if action_pill_button(
                    ui,
                    Some(IconKind::Warn),
                    &format!("报错 {err_cnt} 条 · 查看日志"),
                    tp.semantic_err,
                    true,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    state.active_section = AurabotSection::LogsTranscript;
                    state.log_level = state::LogLevelFilter::Error;
                    action = Some(AurabotStudioAction::RefreshAll);
                }
            }

            ui.separator();

            // 总开关、试运行与调试模式开关（走乐观写锁 + 双引擎热落盘，杜绝旧轮询弹回）
            let mut enabled = state.draft_config.enabled;
            if toggle_pill_switch(ui, &mut enabled, "总开关", tp.semantic_ok).changed() {
                state.draft_config.enabled = enabled;
                state.status.enabled = enabled;
                action = Some(AurabotStudioAction::ToggleEnabled(enabled));
            }

            let mut dry_run = state.draft_config.dry_run;
            if toggle_pill_switch(ui, &mut dry_run, "试运行", tp.semantic_warn).changed() {
                state.draft_config.dry_run = dry_run;
                state.status.dry_run = dry_run;
                if dry_run {
                    state.draft_config.debug = false;
                }
                action = Some(AurabotStudioAction::ToggleDryRun(dry_run));
            }

            let mut debug_mode = state.draft_config.debug;
            if toggle_pill_switch(ui, &mut debug_mode, "调试模式", tp.accent_secondary).changed() {
                state.draft_config.debug = debug_mode;
                if debug_mode {
                    state.draft_config.dry_run = false;
                    state.status.dry_run = false;
                }
                action = Some(AurabotStudioAction::ToggleDebug(debug_mode));
            }

            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.busy { "同步中..." } else { "刷新" },
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::RefreshAll);
            }
        });

        // 权威配置文件路径与最近真实落盘状态条（零黑盒，字号严格 >= 11.0px）
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let path_display = state
                .config_path
                .as_deref()
                .or(state.status.config_path.as_deref())
                .unwrap_or("等待微内核回报配置路径...");
            ui.label(
                RichText::new("权威配置:")
                    .size(scaled_px(type_scale::MICRO))
                    .color(tp.text_muted),
            );
            ui.label(
                RichText::new(path_display)
                    .monospace()
                    .size(scaled_px(type_scale::MICRO))
                    .color(tp.text_secondary),
            );
            ui.separator();
            let save_lbl = state.last_saved_label();
            let save_col = if state.last_save_error.is_some() {
                tp.semantic_err
            } else if state.last_save_succeeded_at.is_some() {
                tp.semantic_ok
            } else {
                tp.text_muted
            };
            ui.label(
                RichText::new(format!("写盘状态: {save_lbl}"))
                    .size(scaled_px(type_scale::MICRO))
                    .color(save_col),
            );
        });
    });

    action
}

/// 宽屏左侧 6 组 16 视图精致分组导航栏（含 `SpringPool` 活跃滑轨光条）。
fn render_sidebar_nav(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    elapsed: f32,
    height: f32,
) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(8, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height((height - 20.0).max(120.0));
            ScrollArea::vertical()
                .id_salt("ab_studio_sidebar_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut active_item_rect: Option<Rect> = None;

                    for (g_idx, grp) in AurabotGroup::ALL.iter().enumerate() {
                        if g_idx > 0 {
                            ui.add_space(8.0);
                        }
                        let g_accent = grp.accent(tp);
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            let icon_sz = scaled_px(12.0);
                            let (ir, _) = ui.allocate_exact_size(
                                vec2(icon_sz + 2.0, icon_sz + 2.0),
                                Sense::hover(),
                            );
                            paint_icon(ui.painter(), ir.center(), icon_sz, grp.icon(), g_accent, elapsed);
                            ui.label(bold_text(grp.label_zh(), type_scale::MICRO, tp.text_muted));
                        });
                        ui.add_space(3.0);

                        for &sec in grp.sections() {
                            let active = state.active_section == sec;
                            let row_h = scaled_px(30.0);
                            let (rect, resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), row_h),
                                Sense::click(),
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                state.active_section = sec;
                            }
                            if active {
                                active_item_rect = Some(rect);
                            }

                            let hov_t = ui_motion::animate_bool(
                                ui.ctx(),
                                resp.id.with("ab_nav_hov"),
                                resp.hovered(),
                                0.14,
                            );
                            let act_t = ui_motion::animate_bool(
                                ui.ctx(),
                                resp.id.with("ab_nav_act"),
                                active,
                                0.18,
                            );

                            if ui.is_rect_visible(rect) {
                                let p = ui.painter();
                                let blend = act_t.max(hov_t * 0.45);
                                if blend > 0.01 {
                                    let fill = palette::mix_color(
                                        tp.surface_1,
                                        g_accent,
                                        0.10 + 0.12 * act_t,
                                        (blend * 215.0).round() as u8,
                                    );
                                    p.rect_filled(rect, CornerRadius::same(tp.chip_radius()), fill);
                                }
                                let ic_pos = pos2(rect.left() + 16.0, rect.center().y);
                                let ic_col = if active { g_accent } else { tp.text_muted };
                                paint_icon(
                                    p,
                                    ic_pos,
                                    scaled_px(13.0),
                                    sec.icon(),
                                    ic_col,
                                    elapsed,
                                );

                                let text_col = if active {
                                    tp.text_primary
                                } else {
                                    tp.text_secondary
                                };
                                let font = if active {
                                    egui::FontId::new(
                                        scaled_px(type_scale::CAPTION),
                                        crate::theme::font_family_bold(),
                                    )
                                } else {
                                    egui::FontId::proportional(scaled_px(type_scale::CAPTION))
                                };
                                p.text(
                                    pos2(rect.left() + 30.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    sec.label_zh(),
                                    font,
                                    text_col,
                                );
                            }
                        }
                    }

                    // 弹簧驱动的左侧活跃胶囊指示滑轨
                    if let Some(target_rect) = active_item_rect {
                        let rail_y = state.springs.get_or("nav_rail_y", target_rect.center().y);
                        state.springs.set_target_channel(
                            "nav_rail_y",
                            target_rect.center().y,
                            target_rect.center().y,
                            SpringConfig::SNAPPY_TAB,
                            MotionChannel::SpatialGeometry,
                        );
                        let accent = state.active_section.group().accent(tp);
                        let rail = Rect::from_center_size(
                            pos2(target_rect.left() + 3.0, rail_y),
                            vec2(3.0, target_rect.height() * 0.62),
                        );
                        ui.painter()
                            .rect_filled(rail, CornerRadius::same(2), accent);
                    }
                });
        });
    paint_glass_panel_into_slot(
        ui.painter(),
        slot,
        inner.response.rect,
        tp.card_radius,
        tp.bg_glass,
        state.active_section.group().accent(tp),
        false,
    );
}

/// 窄屏顶部双层胶囊导航（上层 6 组 + 下层当前组子视图）。
fn render_compact_top_nav(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    elapsed: f32,
) {
    let cur_group = state.active_section.group();

    // 上层：6 大分组托盘
    let tray_slot = ui.painter().add(Shape::Noop);
    let tray_inner = Frame::NONE
        .inner_margin(Margin::symmetric(6, 5))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for &grp in &AurabotGroup::ALL {
                    let active = grp == cur_group;
                    if nav_pill_button(
                        ui,
                        grp.icon(),
                        grp.label_zh(),
                        active,
                        grp.accent(tp),
                        elapsed,
                    )
                    .clicked()
                        && !active
                    {
                        if let Some(&first) = grp.sections().first() {
                            state.active_section = first;
                        }
                    }
                }
            });
        });
    paint_pill_tray_into_slot(
        ui.painter(),
        tray_slot,
        tray_inner.response.rect,
        tp.chip_radius() as f32 + 4.0,
        cur_group.accent(tp),
    );

    ui.add_space(6.0);

    // 下层：当前分组下的子视图胶囊
    ui.horizontal_wrapped(|ui| {
        let accent = cur_group.accent(tp);
        for &sec in cur_group.sections() {
            let active = state.active_section == sec;
            if action_pill_button(ui, Some(sec.icon()), sec.label_zh(), accent, active, elapsed)
                .clicked()
            {
                state.active_section = sec;
            }
        }
    });
}

/// 路由到当前选中的 16 视图之一。
fn render_active_section(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    match state.active_section {
        AurabotSection::Overview => overview::render_overview(ui, state, ctx_info),
        AurabotSection::Gateway => overview::render_gateway(ui, state, ctx_info),
        AurabotSection::Personas => persona_group::render_personas(ui, state, ctx_info),
        AurabotSection::GroupTitleFilter => {
            persona_group::render_group_title_filter(ui, state, ctx_info)
        }
        AurabotSection::AccessCommands => {
            persona_group::render_access_commands(ui, state, ctx_info)
        }
        AurabotSection::ModelsVision => model_media::render_models_vision(ui, state, ctx_info),
        AurabotSection::VoiceAsr => model_media::render_voice_asr(ui, state, ctx_info),
        AurabotSection::StickersImageGen => {
            model_media::render_stickers_imagegen(ui, state, ctx_info)
        }
        AurabotSection::QzoneDiary => model_media::render_qzone_diary(ui, state, ctx_info),
        AurabotSection::ProactiveMood => model_media::render_proactive_mood(ui, state, ctx_info),
        AurabotSection::BiliSong => model_media::render_bili_song(ui, state, ctx_info),
        AurabotSection::ModulesCenter => sim_ops::render_modules_center(ui, state, ctx_info),
        AurabotSection::OfflineSimulator => sim_ops::render_offline_simulator(ui, state, ctx_info),
        AurabotSection::LocalSlots => sim_ops::render_local_slots(ui, state, ctx_info),
        AurabotSection::LogsTranscript => sim_ops::render_logs_transcript(ui, state, ctx_info),
        AurabotSection::SecurityBackup => sim_ops::render_security_backup(ui, state, ctx_info),
    }
}

/// 底部弹簧悬浮「有未保存更改 · 放弃 / 保存生效」操作条。
fn render_dirty_action_bar(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    dirty_t: f32,
    elapsed: f32,
) -> Option<AurabotStudioAction> {
    let mut action = None;
    let alpha = (dirty_t * 240.0).round().clamp(0.0, 240.0) as u8;
    let fill = palette::mix_color(tp.bg_elevated, tp.semantic_warn, 0.12, alpha);
    let stroke = Stroke::new(1.1_f32, palette::with_alpha(tp.semantic_warn, alpha));

    Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(tp.chip_radius().max(8)))
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let badge_col = tp.semantic_warn;
                Frame::NONE
                    .fill(badge_col)
                    .corner_radius(CornerRadius::same(tp.badge_radius()))
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(bold_text(
                            "有未保存更改",
                            type_scale::MICRO,
                            contrast_on(badge_col),
                        ));
                    });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("配置修改暂存于本地草稿，保存后通过脱敏通道热更新生效")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                ui.add_space(8.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "放弃更改",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.discard_draft();
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if state.saving { "保存中..." } else { "保存生效" },
                    tp.semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    let patch = state.draft_config.to_panel_patch_json();
                    action = Some(AurabotStudioAction::SaveConfig(patch));
                }
            });
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{active_theme, set_active_theme, ThemeId};

    #[test]
    fn test_aurabot_studio_all_16_sections_across_8_themes_headless() {
        let prev_theme = active_theme();
        let all_themes = [
            ThemeId::AbyssalBiolume,
            ThemeId::ObsidianPrism,
            ThemeId::SpatialAstralStudy,
            ThemeId::NeoCeladonEditorial,
            ThemeId::SunlitConservatory,
            ThemeId::AstrolabeLattice,
            ThemeId::GoldenDuskStudy,
            ThemeId::GeminiStarcat,
        ];

        assert_eq!(AurabotGroup::ALL.len(), 6);
        assert_eq!(AurabotSection::ALL.len(), 16);

        let ctx = egui::Context::default();
        let mut state = AurabotStudioState::default();
        state.dirty = true;
        state.sim_result = Some(AurabotSimulateResult {
            ok: true,
            group_id: "100000001".into(),
            relevance: 0.85,
            reply: true,
            mode: "must".into(),
            reason: "被 @".into(),
            cleaned_reply_preview: Some("今天米饭挺香的呀".into()),
            title_filter_verdict: "命中受控头衔「鱼」：显式 @ 按双冷却放行 1 次".into(),
        });

        let info = AurabotContextInfo {
            elapsed: 1.25,
            dt: 0.016,
            qq_gateway_status: "ready",
            qq_gateway_hint: "QQ 网关已就绪",
            qq_probe_busy: false,
            qq_connect_busy: false,
            core_qq_connected: true,
            core_aurabot_state: "ready",
        };

        // 8 主题 × 16 视图（宽屏 + 窄屏）无 panic 全量渲染校验
        crate::theme::ensure_custom_font_families(&ctx);
        for theme in all_themes {
            crate::theme::apply_theme_for(&ctx, theme);
            set_active_theme(theme);
            for (idx, &sec) in AurabotSection::ALL.iter().enumerate() {
                state.active_section = sec;
                let width = if idx % 2 == 0 { 1120.0 } else { 720.0 };
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(width, 760.0),
                    )),
                    ..Default::default()
                };
                let full_out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_aurabot_studio(ui, &mut state, &info);
                    });
                });
                assert!(
                    !full_out.shapes.is_empty(),
                    "theme={theme:?} section={sec:?} produced empty paint shapes"
                );
            }
        }

        set_active_theme(prev_theme);
    }

    #[test]
    fn test_aurabot_optimistic_toggle_lock_prevents_stale_poll_bounce() {
        let mut st = AurabotStudioState::default();
        assert!(!st.draft_config.enabled);

        // 用户点击总开关 -> 单一写盘权威（ops = 1）加乐观锁
        st.begin_optimistic_save(Some(true), None, None, 1);
        assert!(st.draft_config.enabled);
        assert!(st.status.enabled);
        assert!(st.is_save_locked());

        // 模拟一条在途旧轮询包（enabled=false）晚到：绝不能把总开关弹回 false
        let mut stale_cfg = AurabotPublicConfigView::default();
        stale_cfg.enabled = false;
        st.apply_remote_config(stale_cfg.clone());
        assert!(
            st.draft_config.enabled,
            "stale poll must NOT bounce enabled toggle back to false during save lock"
        );

        let mut stale_status = AurabotRustStatus::default();
        stale_status.enabled = false;
        st.apply_remote_status(stale_status);
        assert!(
            st.status.enabled,
            "stale status must NOT bounce status.enabled back to false during save lock"
        );

        // 单一权威引擎确认落盘成功：提交基线并记录落盘时间
        let mut saved_cfg = AurabotPublicConfigView::default();
        saved_cfg.enabled = true;
        st.commit_saved_config(Some(saved_cfg));
        assert!(st.draft_config.enabled);
        assert!(st.saved_config.enabled);
        assert!(!st.dirty);
        assert!(st.last_save_succeeded_at.is_some());

        // 后置 1.8s 保护窗内再来一条旧轮询包：依然不被冲回
        st.apply_remote_config(stale_cfg);
        assert!(st.draft_config.enabled);

        // 再次发起保存但唯一通道写盘失败：绝不静默吞错，必须显性报错且保留 dirty=true
        st.begin_optimistic_save(Some(false), None, None, 1);
        let is_fatal = st.finish_failed_save();
        assert!(is_fatal, "single-writer failure must surface loudly and never be swallowed");
        assert!(st.dirty, "failed save must keep dirty=true so user knows changes are unsaved");
        assert!(!st.saving);
        assert!(!st.is_save_locked());

        // 验证权威路径记录与展示
        st.update_truth_paths(
            Some("/tmp/aurabot/config.json".to_string()),
            Some("/tmp/aurabot".to_string()),
        );
        assert_eq!(st.config_path.as_deref(), Some("/tmp/aurabot/config.json"));
        assert_eq!(st.data_dir.as_deref(), Some("/tmp/aurabot"));
    }

    #[test]
    fn test_aurabot_standby_does_not_mark_connected_qq_offline() {
        let mut status = AurabotRustStatus::default();
        status.ok = true;
        status.engine = "rust-v2.5".to_string();
        status.mode = "standby".to_string();
        status.online = false;
        status.ws_worker_active = false;

        let ctx_connected = AurabotContextInfo {
            qq_gateway_status: "ready",
            core_qq_connected: true,
            core_aurabot_state: "ready",
            ..AurabotContextInfo::default()
        };

        let s = resolve_aurabot_channel_status(&status, &ctx_connected, false);
        assert!(s.control_plane_label.contains("Rust 原生控制面就绪"));
        assert!(s.control_plane_label.contains("Core 托管 QQ 入站"));
        assert!(s.qq_channel_connected);
        assert_eq!(s.qq_channel_tone, "ok");
        assert!(s.qq_channel_label.contains("已连通"));
        assert!(!s.qq_channel_label.contains("离线"));
        assert_eq!(
            s.direct_ws_label,
            "rustDirectWs: 实验（默认关闭，消息面由 Core 托管）"
        );
    }
}
