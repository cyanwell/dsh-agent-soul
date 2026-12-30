//! 组 1 视图（`总览仪盘` + `网关与连接`）与工坊共享美学原语。
//!
//! 全量遵循 AgentSoul 8 主题设计系统：
//! - 颜色统一取自 `active_palette()` / `palette::mix_color` / `contrast_on`；
//! - 字号统一经 `scaled_px` 与 `type_scale::*`；
//! - 卡片与徽章严格响应 `tp.card_radius` / `tp.chip_radius()` / `tp.badge_radius()`。

use crate::aurabot_ui::state::{
    resolve_aurabot_channel_status, AurabotContextInfo, AurabotSection, AurabotStudioAction,
    AurabotStudioState,
};
use crate::aurabot_ui::wizard::{
    detect_gateway_wizard_state, render_qq_identity_editor, render_snowluma_action_banner,
    GatewayWizardState,
};
use crate::theme::{active_palette, contrast_on, palette, scaled_px, type_scale, ThemePalette};
use crate::ui_kit::{
    action_pill_button, bold_text, mono_meta, paint_glass_panel_into_slot, paint_icon,
    serif_heading, status_beacon, toggle_pill_switch, IconKind,
};
use egui::{vec2, Color32, CornerRadius, Frame, Margin, RichText, Shape, Stroke, Ui};

/// 8 主题统一卡片容器（接入 `paint_glass_panel_into_slot` 自动同步 SDF 几何与材质）。
pub(crate) fn studio_card(
    ui: &mut Ui,
    tp: &ThemePalette,
    accent: Option<Color32>,
    top_shimmer: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
    let rect = inner.response.rect;
    let fill = accent
        .map(|c| palette::mix_color(tp.bg_card, c, 0.05, 226))
        .unwrap_or(tp.bg_glass);
    paint_glass_panel_into_slot(
        ui.painter(),
        slot,
        rect,
        tp.card_radius,
        fill,
        accent.unwrap_or(tp.accent_primary),
        top_shimmer,
    );
}

/// 语义徽章胶囊（前景文字自动经 `contrast_on` 保障高对比度）。
pub(crate) fn semantic_chip(
    ui: &mut Ui,
    tp: &ThemePalette,
    label: &str,
    tone: Color32,
    solid: bool,
) {
    let r = CornerRadius::same(tp.chip_radius());
    let (fill, text_col, border) = if solid {
        (tone, contrast_on(tone), Stroke::NONE)
    } else {
        (
            palette::mix_color(tp.surface_2, tone, 0.16, 215),
            tone,
            Stroke::new(0.9_f32, palette::with_alpha(tone, 140)),
        )
    };
    Frame::NONE
        .fill(fill)
        .stroke(border)
        .corner_radius(r)
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.add(egui::Label::new(bold_text(label, type_scale::MICRO, text_col)).extend());
        });
}

/// 分区页头横幅（浅色走衬线展示字，深色走真 Bold 字重）。
pub(crate) fn section_banner(
    ui: &mut Ui,
    tp: &ThemePalette,
    section: AurabotSection,
    elapsed: f32,
) {
    let accent = section.group().accent(tp);
    ui.horizontal(|ui| {
        let icon_sz = scaled_px(18.0);
        let (rect, _) =
            ui.allocate_exact_size(vec2(icon_sz + 8.0, icon_sz + 8.0), egui::Sense::hover());
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(tp.badge_radius()),
            palette::mix_color(tp.surface_2, accent, 0.18, 220),
        );
        paint_icon(
            ui.painter(),
            rect.center(),
            icon_sz,
            section.icon(),
            accent,
            elapsed,
        );
        ui.add_space(6.0);
        ui.vertical(|ui| {
            if tp.is_light {
                ui.label(serif_heading(
                    section.label_zh(),
                    type_scale::TITLE,
                    tp.text_primary,
                ));
            } else {
                ui.label(bold_text(
                    section.label_zh(),
                    type_scale::TITLE,
                    tp.text_primary,
                ));
            }
            ui.label(
                RichText::new(section.subtitle_zh())
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
        });
    });
    ui.add_space(10.0);
}

/// 卡片内小节标题。
pub(crate) fn card_heading(ui: &mut Ui, tp: &ThemePalette, title: &str, subtitle: &str) {
    ui.label(bold_text(title, type_scale::SUBTITLE, tp.text_primary));
    if !subtitle.is_empty() {
        ui.label(
            RichText::new(subtitle)
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
        );
    }
    ui.add_space(8.0);
}

/// KPI 指标瓦片。
pub(crate) fn kpi_tile(
    ui: &mut Ui,
    tp: &ThemePalette,
    title: &str,
    value: &str,
    footnote: &str,
    accent: Color32,
) {
    studio_card(ui, tp, Some(accent), false, |ui| {
        ui.label(
            RichText::new(title)
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        ui.add_space(4.0);
        ui.label(mono_meta(value, type_scale::TITLE, accent));
        ui.add_space(2.0);
        ui.label(
            RichText::new(footnote)
                .size(scaled_px(type_scale::MICRO))
                .color(tp.text_muted),
        );
    });
}

/// 组 1-1：总览仪盘。
pub fn render_overview(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::Overview, ctx_info.elapsed);

    // 新手欢迎引导卡片（当 botQQ 或 ownerQQ 为空且网关未连通时自动浮现，可一键进向导也可收起）
    if state.needs_onboarding(ctx_info) && !state.welcome_banner_dismissed {
        studio_card(ui, &tp, Some(tp.accent_primary), true, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text(
                    "欢迎使用 AuraBot · 4 步接通 QQ",
                    type_scale::SUBTITLE,
                    tp.text_primary,
                ));
                semantic_chip(ui, &tp, "首次使用推荐", tp.accent_primary, true);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "收起引导卡",
                        tp.text_muted,
                        false,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        state.welcome_banner_dismissed = true;
                    }
                });
            });
            ui.add_space(6.0);

            let mut missing: Vec<&str> = Vec::new();
            if state.draft_config.bot_qq.trim().is_empty() {
                missing.push("机器人 QQ 号尚未填写");
            }
            if state.draft_config.owner_qq.trim().is_empty() {
                missing.push("主人 QQ 号尚未填写");
            }
            let gw_st = detect_gateway_wizard_state(state, ctx_info);
            if gw_st == GatewayWizardState::SnowLumaHookPending {
                missing.push("SnowLuma WebUI 已在线但 QQ 尚未挂载注入");
            } else if gw_st == GatewayWizardState::InstalledNotRunning {
                missing.push("SnowLuma 网关尚未启动");
            }
            let summary_txt = if missing.is_empty() {
                "跟随 4 步引导完成网关检测、QQ 身份填写、人格挑选与群防刷屏设置，几分钟即可接通 QQ。".to_string()
            } else {
                format!(
                    "当前待完成：{}。点击下方按钮顺着 4 步向导一次配好：",
                    missing.join(" / ")
                )
            };
            ui.label(
                RichText::new(summary_txt)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    "开始 4 步新手引导",
                    tp.accent_primary,
                    true,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    let start_step = if gw_st == GatewayWizardState::Connected {
                        1
                    } else {
                        0
                    };
                    state.open_wizard(start_step);
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::FederationMesh),
                    "直接去填 QQ 身份",
                    tp.semantic_ok,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    state.open_wizard(1);
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::SearchEcho),
                    if ctx_info.qq_probe_busy {
                        "探诊中..."
                    } else {
                        "探诊网关状态"
                    },
                    tp.semantic_info,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    action = Some(AurabotStudioAction::ProbeGateway);
                }
            });

            if matches!(
                gw_st,
                GatewayWizardState::SnowLumaHookPending
                    | GatewayWizardState::InstalledNotRunning
                    | GatewayWizardState::NotLoggedIn
            ) {
                ui.add_space(8.0);
                if let Some(a) = render_snowluma_action_banner(ui, &tp, state, ctx_info) {
                    action = Some(a);
                }
            }
        });
        ui.add_space(12.0);
    } else if detect_gateway_wizard_state(state, ctx_info)
        == GatewayWizardState::SnowLumaHookPending
    {
        if let Some(a) = render_snowluma_action_banner(ui, &tp, state, ctx_info) {
            action = Some(a);
        }
        ui.add_space(12.0);
    }

    // KPI 四联卡片（响应式列数：宽屏 4 列，窄屏 2 列）
    let avail = ui.available_width();
    let cols = if avail >= 760.0 { 4 } else { 2 };
    let today = state.usage.effective_today();
    let u7 = state.usage.effective_7d();
    let u30 = state.usage.effective_30d();

    let today_tokens = format_tokens(today.total_tokens);
    let today_cost = format!(
        "今日约 ${:.4} / {} 次调用",
        today.total_cost_usd, today.total_calls
    );
    let week_tokens = format_tokens(u7.total_tokens);
    let month_note = format!(
        "7日 {} 次 · 30日 {} · ${:.3}",
        u7.total_calls,
        format_tokens(u30.total_tokens),
        u30.total_cost_usd
    );
    let sess_val = format!("{}", state.status.active_sessions);
    let sess_note = format!(
        "白名单群 {} · 拦截头衔 {}",
        state.draft_config.allow.groups.len(),
        state.status.title_filter_stats.blocked
    );
    let outbox_val = format!("{}", state.status.outbox_depth);
    let outbox_note = format!(
        "模式 {} · 网关 {}",
        if state.status.mode.is_empty() {
            "standby"
        } else {
            &state.status.mode
        },
        state.draft_config.gateway
    );

    egui::Grid::new("ab_overview_kpi_grid")
        .num_columns(cols)
        .spacing(vec2(10.0, 10.0))
        .show(ui, |ui| {
            let cell_w = ((avail - (cols as f32 - 1.0) * 10.0) / cols as f32).max(160.0);
            let cell_layout = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(vec2(cell_w, 0.0), cell_layout, |ui| {
                kpi_tile(
                    ui,
                    &tp,
                    "今日 Token 用量",
                    &today_tokens,
                    &today_cost,
                    tp.accent_primary,
                );
            });
            ui.allocate_ui_with_layout(vec2(cell_w, 0.0), cell_layout, |ui| {
                kpi_tile(
                    ui,
                    &tp,
                    "近 7 日用量",
                    &week_tokens,
                    &month_note,
                    tp.accent_secondary,
                );
            });
            if cols == 2 {
                ui.end_row();
            }
            ui.allocate_ui_with_layout(vec2(cell_w, 0.0), cell_layout, |ui| {
                kpi_tile(
                    ui,
                    &tp,
                    "活跃社交会话",
                    &sess_val,
                    &sess_note,
                    tp.accent_highlight,
                );
            });
            ui.allocate_ui_with_layout(vec2(cell_w, 0.0), cell_layout, |ui| {
                kpi_tile(
                    ui,
                    &tp,
                    "断线补发队列",
                    &outbox_val,
                    &outbox_note,
                    tp.semantic_info,
                );
            });
            ui.end_row();
        });

    ui.add_space(12.0);

    // 核心态势与快捷控制卡片
    studio_card(ui, &tp, Some(tp.accent_primary), true, |ui| {
        card_heading(
            ui,
            &tp,
            "运行引擎与安全闸门状态",
            "全部能力原生内嵌于 AgentSoul 桌面端，无需跳出浏览器，且所有 API 返回均经过编译期脱敏",
        );

        let ch_summary = resolve_aurabot_channel_status(
            &state.status,
            ctx_info,
            state.draft_config.rust_direct_ws,
        );
        let qq_tone = match ch_summary.qq_channel_tone {
            "ok" => tp.semantic_ok,
            "err" => tp.semantic_err,
            "warn" => tp.semantic_warn,
            _ => tp.semantic_info,
        };

        ui.horizontal_wrapped(|ui| {
            semantic_chip(
                ui,
                &tp,
                &ch_summary.control_plane_label,
                if ch_summary.control_plane_ok {
                    tp.accent_primary
                } else {
                    tp.semantic_warn
                },
                true,
            );

            semantic_chip(ui, &tp, &ch_summary.qq_channel_label, qq_tone, false);

            semantic_chip(
                ui,
                &tp,
                ch_summary.direct_ws_label,
                if ch_summary.direct_ws_active {
                    tp.semantic_warn
                } else {
                    tp.semantic_info
                },
                false,
            );

            let sl_lbl = if state.status.snowluma_running {
                if state.status.snowluma_attached {
                    "SnowLuma 已注入"
                } else {
                    "SnowLuma 运行中"
                }
            } else {
                "SnowLuma 未运行"
            };
            semantic_chip(
                ui,
                &tp,
                sl_lbl,
                if state.status.snowluma_running {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
                false,
            );

            semantic_chip(ui, &tp, "零明文密钥回显", tp.semantic_ok, false);
        });

        ui.add_space(8.0);
        let truth_cfg = state
            .config_path
            .as_deref()
            .or(state.status.config_path.as_deref())
            .unwrap_or("尚未获取到配置文件路径");
        let truth_dir = state
            .data_dir
            .as_deref()
            .or(state.status.data_dir.as_deref())
            .unwrap_or("尚未获取到数据目录");
        let save_status = state.last_saved_label();
        let save_tone = if state.last_save_error.is_some() {
            tp.semantic_err
        } else if state.last_save_succeeded_at.is_some() {
            tp.semantic_ok
        } else {
            tp.text_secondary
        };
        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                tp.accent_primary,
                0.06,
                210,
            ))
            .stroke(Stroke::new(
                0.8_f32,
                palette::with_alpha(tp.accent_primary, 95),
            ))
            .corner_radius(CornerRadius::same(tp.chip_radius()))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        "单一真相配置路径:",
                        type_scale::MICRO,
                        tp.text_secondary,
                    ));
                    ui.label(mono_meta(truth_cfg, type_scale::MICRO, tp.text_primary));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text("数据目录:", type_scale::MICRO, tp.text_muted));
                    ui.label(mono_meta(truth_dir, type_scale::MICRO, tp.text_secondary));
                    ui.separator();
                    ui.label(bold_text(&save_status, type_scale::MICRO, save_tone));
                });
            });

        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::SearchEcho),
                "进入离线模拟器",
                tp.accent_highlight,
                true,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.active_section = AurabotSection::OfflineSimulator;
            }
            if action_pill_button(
                ui,
                Some(IconKind::ArkShield),
                "调整头衔双冷却",
                tp.accent_secondary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.active_section = AurabotSection::GroupTitleFilter;
            }
            if action_pill_button(
                ui,
                Some(IconKind::FederationMesh),
                "配置网关与打通",
                tp.semantic_info,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.active_section = AurabotSection::Gateway;
            }
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.busy {
                    "刷新中..."
                } else {
                    "同步全部遥测"
                },
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::RefreshAll);
            }
        });
    });

    ui.add_space(12.0);

    // 核心能力速览（点击芯片直达对应分区）
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "核心能力开关速览",
            "点击任意能力胶囊即可直达对应配置分区",
        );
        let caps = [
            (
                "语音与 ASR",
                state.draft_config.voice.enabled,
                AurabotSection::VoiceAsr,
            ),
            (
                "表情包",
                state.draft_config.stickers.enabled,
                AurabotSection::StickersImageGen,
            ),
            (
                "AI 生图",
                state.draft_config.image_gen.enabled,
                AurabotSection::StickersImageGen,
            ),
            (
                "空间日记",
                state.draft_config.diary.enabled,
                AurabotSection::QzoneDiary,
            ),
            (
                "空间互动",
                state.draft_config.qzone_social.enabled,
                AurabotSection::QzoneDiary,
            ),
            (
                "主动搭话",
                state.draft_config.speak_up.enabled,
                AurabotSection::ProactiveMood,
            ),
            (
                "心情系统",
                state.draft_config.mood.enabled,
                AurabotSection::ProactiveMood,
            ),
            (
                "B站值守",
                state.draft_config.bili.enabled,
                AurabotSection::BiliSong,
            ),
            (
                "抖音值守",
                state.draft_config.douyin.enabled,
                AurabotSection::BiliSong,
            ),
            (
                "AI 翻唱",
                state.draft_config.song.enabled,
                AurabotSection::BiliSong,
            ),
        ];
        ui.horizontal_wrapped(|ui| {
            for (name, on, target) in caps {
                let lbl = format!("{name} · {}", if on { "开" } else { "关" });
                let col = if on { tp.semantic_ok } else { tp.text_muted };
                if action_pill_button(ui, None, &lbl, col, on, ctx_info.elapsed).clicked() {
                    state.active_section = target;
                }
            }
        });
    });

    ui.add_space(12.0);

    // 身份快捷编辑与通道快照（不再只读死锁，可直接填写并保存 QQ 号）
    studio_card(ui, &tp, Some(tp.semantic_ok), false, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "当前身份与 QQ 快捷设置",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));
            let missing_qq = state.draft_config.bot_qq.trim().is_empty()
                || state.draft_config.owner_qq.trim().is_empty();
            if missing_qq {
                semantic_chip(ui, &tp, "待填写 QQ 账号", tp.semantic_warn, true);
            } else {
                semantic_chip(ui, &tp, "身份已配置", tp.semantic_ok, false);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let toggle_lbl = if state.overview_identity_edit_open {
                    "收起快捷编辑"
                } else {
                    "快捷编辑 QQ 身份"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    toggle_lbl,
                    tp.accent_primary,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    state.overview_identity_edit_open = !state.overview_identity_edit_open;
                }
            });
        });
        ui.label(
            RichText::new("可直接在此填写或修改机器人 QQ 号、主人 QQ 号与称呼，点击「保存 QQ 身份」立即落盘生效")
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
        );
        ui.add_space(8.0);

        if state.overview_identity_edit_open
            || state.draft_config.bot_qq.trim().is_empty()
            || state.draft_config.owner_qq.trim().is_empty()
        {
            if let Some(a) = render_qq_identity_editor(
                ui,
                &tp,
                state,
                ctx_info,
                "ab_overview_quick_identity_grid",
                false,
            ) {
                action = Some(a);
            }
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
        }

        egui::Grid::new("ab_overview_meta_grid")
            .num_columns(2)
            .spacing(vec2(18.0, 6.0))
            .show(ui, |ui| {
                kv_row(
                    ui,
                    &tp,
                    "机器人 QQ",
                    non_empty(&state.draft_config.bot_qq, "未填写"),
                );
                kv_row(
                    ui,
                    &tp,
                    "主人 QQ / 称呼",
                    &format!(
                        "{} ({})",
                        non_empty(&state.draft_config.owner_qq, "未填写"),
                        state.draft_config.owner_name
                    ),
                );
                kv_row(ui, &tp, "主人权限等级", &state.draft_config.owner_level);
                kv_row(ui, &tp, "当前人格卡", &state.draft_config.persona.current);
                kv_row(
                    ui,
                    &tp,
                    "QQ 工作区目录",
                    non_empty(&state.draft_config.workspace_dir, "默认数据目录"),
                );
                kv_row(
                    ui,
                    &tp,
                    "受控头衔防护",
                    &format!(
                        "{} · 头衔「{}」 · 单人 {}s / 整群 {}s",
                        if state.draft_config.title_filter.enabled {
                            "开启"
                        } else {
                            "关闭"
                        },
                        state.draft_config.title_filter.title,
                        state.draft_config.title_filter.at_cooldown_sec,
                        state.draft_config.title_filter.group_at_cooldown_sec
                    ),
                );
                kv_row(
                    ui,
                    &tp,
                    "群聊追聊窗口",
                    if state.draft_config.group.engage_sec == 0 {
                        "0 秒（已关闭免冷却追聊）"
                    } else {
                        "开启追聊窗口"
                    },
                );
                kv_row(
                    ui,
                    &tp,
                    "QQ 网关探诊",
                    if ctx_info.qq_gateway_hint.is_empty() {
                        ctx_info.qq_gateway_status
                    } else {
                        ctx_info.qq_gateway_hint
                    },
                );
            });
    });

    action
}

/// 组 1-2：网关与连接（SnowLuma 启停附着 + OneBot 端点 + 4 步打通联动）。
pub fn render_gateway(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::Gateway, ctx_info.elapsed);

    // 4 步 QQ / OneBot 一键打通联动卡
    studio_card(ui, &tp, Some(tp.semantic_ok), true, |ui| {
        card_heading(
            ui,
            &tp,
            "QQ / OneBot 四步一键打通",
            "1 端口探测 -> 2 鉴权核验 -> 3 脱敏配置落盘 -> 4 通道重连（绝不落盘明文 Token）",
        );

        let gw_summary = resolve_aurabot_channel_status(
            &state.status,
            ctx_info,
            state.draft_config.rust_direct_ws,
        );
        ui.horizontal_wrapped(|ui| {
            let (lbl, col, is_ready) = if gw_summary.qq_channel_connected {
                (gw_summary.qq_channel_label.as_str(), tp.semantic_ok, true)
            } else {
                match ctx_info.qq_gateway_status {
                    "ready" => ("已打通在线", tp.semantic_ok, true),
                    "auth_failed" => ("Token 认证失败", tp.semantic_err, false),
                    "not_logged_in" => ("待扫码登录", tp.semantic_warn, false),
                    _ => ("网关待探测（消息面由 Core 托管）", tp.semantic_info, false),
                }
            };
            status_beacon(ui, lbl, col, is_ready, ctx_info.elapsed);
            ui.add_space(6.0);
            semantic_chip(ui, &tp, gw_summary.direct_ws_label, tp.semantic_info, false);
            if !ctx_info.qq_gateway_hint.is_empty() {
                ui.label(
                    RichText::new(ctx_info.qq_gateway_hint)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            }
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::SearchEcho),
                if ctx_info.qq_probe_busy {
                    "探测中..."
                } else {
                    "一键探测 QQ 网关"
                },
                tp.semantic_info,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::ProbeGateway);
            }
            if action_pill_button(
                ui,
                Some(IconKind::FederationMesh),
                if ctx_info.qq_connect_busy {
                    "打通中..."
                } else {
                    "一键打通 QQ / OneBot"
                },
                tp.semantic_ok,
                true,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::ConnectGateway);
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "重新走一遍新手引导",
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.open_wizard(0);
            }
        });

        // 当处于 snowluma_hook_pending / installed_not_running / not_logged_in 时直接显示一步到位操作引导
        if matches!(
            detect_gateway_wizard_state(state, ctx_info),
            GatewayWizardState::SnowLumaHookPending
                | GatewayWizardState::InstalledNotRunning
                | GatewayWizardState::NotLoggedIn
        ) {
            ui.add_space(10.0);
            if let Some(a) = render_snowluma_action_banner(ui, &tp, state, ctx_info) {
                action = Some(a);
            }
        }
    });

    ui.add_space(12.0);

    // QQ 身份绑定卡片（支持在网关页直接编辑并保存 botQQ / ownerQQ / ownerName）
    studio_card(ui, &tp, Some(tp.accent_primary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "QQ 身份绑定（机器人 QQ 与主人 QQ）",
            "填好机器人小号与主人大号并点击「保存 QQ 身份」即可落盘，无需翻找其他页面",
        );
        if let Some(a) =
            render_qq_identity_editor(ui, &tp, state, ctx_info, "ab_gateway_identity_grid", false)
        {
            action = Some(a);
        }
    });

    ui.add_space(12.0);

    // SnowLuma 托管与启停
    studio_card(ui, &tp, Some(tp.accent_primary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "接入方式与 SnowLuma 进程管理",
            "选择由插件管理本机 SnowLuma，或对接外部 NapCat / LLOneBot / Lagrange OneBot v11 服务",
        );

        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "网关类型",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            for (val, title) in [("snowluma", "SnowLuma 托管"), ("onebot", "标准 OneBot v11")] {
                let selected = state.draft_config.gateway == val;
                if action_pill_button(
                    ui,
                    None,
                    title,
                    tp.accent_primary,
                    selected,
                    ctx_info.elapsed,
                )
                .clicked()
                    && !selected
                {
                    state.draft_config.gateway = val.to_string();
                    state.mark_dirty();
                }
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.snowluma.auto_start,
                "随宿主自动启动 SnowLuma",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.snowluma.auto_attach,
                "自动注入机器人 QQ 进程",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Play),
                "启动 SnowLuma",
                tp.semantic_ok,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::StartSnowLuma);
            }
            if action_pill_button(
                ui,
                Some(IconKind::Close),
                "停止 SnowLuma",
                tp.semantic_err,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::StopSnowLuma);
            }
            if action_pill_button(
                ui,
                Some(IconKind::FederationMesh),
                "附着注入 QQ",
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::AttachSnowLuma);
            }
        });
    });

    ui.add_space(12.0);

    // OneBot 端点编辑（凭据仅显示已设置状态，严禁展示明文）
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "OneBot v11 HTTP / 正向 WebSocket 端点",
            "访问令牌由环境变量或密钥槽托管，界面仅显示是否已配置，绝不回显明文",
        );

        let input_w = ui.available_width().clamp(160.0, 320.0);
        egui::Grid::new("ab_gateway_endpoints_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "HTTP API 地址",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.onebot.http_url)
                            .desired_width(input_w)
                            .hint_text("http://127.0.0.1:3002"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "正向 WS 地址",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.onebot.ws_url)
                            .desired_width(input_w)
                            .hint_text("ws://127.0.0.1:3003/"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "OneBot 超时 (ms)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut tms = state.draft_config.onebot.timeout_ms as f32;
                let tms_txt = format!("{:.0} ms", tms);
                if crate::theme_center::themed_range_slider(
                    ui,
                    &tp,
                    &mut tms,
                    3000.0,
                    120000.0,
                    1000.0,
                    &tms_txt,
                    tp.accent_primary,
                ) {
                    state.draft_config.onebot.timeout_ms = tms.round() as u64;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "SnowLuma 目录",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.snowluma.dir)
                            .desired_width(input_w)
                            .hint_text("留空使用默认安装位置"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "SnowLuma HTTP 覆盖",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.snowluma.http_url)
                            .desired_width(input_w)
                            .hint_text("留空自动从 SnowLuma 配置读取"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "SnowLuma WS 覆盖",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.snowluma.ws_url)
                            .desired_width(input_w)
                            .hint_text("留空自动从 SnowLuma 配置读取"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "WebUI 端口",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut port_str = state.draft_config.snowluma.webui_port.to_string();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut port_str)
                            .desired_width(110.0)
                            .hint_text("5099"),
                    )
                    .changed()
                {
                    if let Ok(p) = port_str.trim().parse::<u16>() {
                        if p > 0 {
                            state.draft_config.snowluma.webui_port = p;
                            state.mark_dirty();
                        }
                    }
                }
                ui.end_row();

                ui.label(bold_text(
                    "Token 脱敏状态",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    semantic_chip(
                        ui,
                        &tp,
                        if state.draft_config.onebot.access_token_set
                            || state.draft_config.snowluma.http_token_set
                        {
                            "HTTP Token 已配置"
                        } else {
                            "HTTP Token 未设置"
                        },
                        if state.draft_config.onebot.access_token_set
                            || state.draft_config.snowluma.http_token_set
                        {
                            tp.semantic_ok
                        } else {
                            tp.semantic_warn
                        },
                        false,
                    );
                    semantic_chip(
                        ui,
                        &tp,
                        if state.draft_config.onebot.access_token_set
                            || state.draft_config.snowluma.ws_token_set
                        {
                            "WS Token 已配置"
                        } else {
                            "WS Token 未设置"
                        },
                        if state.draft_config.onebot.access_token_set
                            || state.draft_config.snowluma.ws_token_set
                        {
                            tp.semantic_ok
                        } else {
                            tp.semantic_warn
                        },
                        false,
                    );
                });
                ui.end_row();
            });
    });

    ui.add_space(12.0);

    // 工作区目录与发文件通道策略
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "QQ 工作区与发文件限制",
            "发文件功能仅在主人授权语境生效，支持本地图片按路径直发避开大体积 base64",
        );
        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.files.enabled,
                "允许通过 QQ 发送本地文件",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.files.image_by_path,
                "本地图片优先路径直发 (imageByPath)",
                tp.semantic_ok,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });
        ui.add_space(8.0);
        let ws_w = ui.available_width().clamp(160.0, 320.0);
        egui::Grid::new("ab_gateway_files_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "单文件大小上限",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut mb = state.draft_config.files.max_mb as f32;
                let mb_txt = format!("{:.0} MB", mb);
                if crate::theme_center::themed_range_slider(
                    ui,
                    &tp,
                    &mut mb,
                    1.0,
                    500.0,
                    5.0,
                    &mb_txt,
                    tp.accent_primary,
                ) {
                    state.draft_config.files.max_mb = mb.round() as u32;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "QQ 会话工作区目录",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.workspace_dir)
                            .desired_width(ws_w)
                            .hint_text("留空使用默认工作区路径"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();
            });
    });

    action
}

pub(crate) fn kv_row(ui: &mut Ui, tp: &ThemePalette, key: &str, val: &str) {
    ui.label(
        RichText::new(key)
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_muted),
    );
    ui.label(mono_meta(val, type_scale::CAPTION, tp.text_primary));
    ui.end_row();
}

pub(crate) fn non_empty<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.trim().is_empty() {
        fallback
    } else {
        s.trim()
    }
}

pub(crate) fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
