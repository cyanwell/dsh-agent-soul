//! AuraBot 原版对齐 · 4 步极速新手引导向导与快捷 QQ 身份/SnowLuma 排障原语。
//!
//! 设计原则：
//! - 严格遵循零 Unicode Emoji、零 < 11.0px 蚂蚁字、零明文密钥回显；
//! - 所有本地打开操作严格限定为本机回环 `http://127.0.0.1:{port}`，杜绝外部未校验跳转；
//! - 复用 `AurabotStudioAction` 既有动作协议，100% 向后兼容 `events_panel.rs`。

use crate::aurabot_ui::overview::{card_heading, semantic_chip, studio_card};
use crate::aurabot_ui::state::{
    resolve_aurabot_channel_status, AurabotContextInfo, AurabotPublicConfigView,
    AurabotStudioAction, AurabotStudioState,
};
use crate::theme::{active_palette, contrast_on, palette, scaled_px, type_scale, ThemePalette};
use crate::ui_kit::{
    action_pill_button, bold_text, mono_meta, serif_heading, status_beacon, toggle_pill_switch,
    IconKind,
};
use egui::{vec2, CornerRadius, Frame, Margin, RichText, Stroke, Ui};

/// 4 步新手引导标题清单。
pub const WIZARD_STEP_TITLES: [&str; 4] = [
    "1. 网关与 QQ 就绪",
    "2. 填写身份与 QQ 号",
    "3. 模型与人格选择",
    "4. 群聊策略与启航",
];

/// 向导视角下的网关连接子状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayWizardState {
    Connected,
    SnowLumaHookPending,
    NotLoggedIn,
    AuthFailed,
    InstalledNotRunning,
    OfflineOrUnknown,
}

/// 综合通道摘要、探诊提示与 SnowLuma 运行标志判定当前新手排障阶段。
pub fn detect_gateway_wizard_state(
    state: &AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> GatewayWizardState {
    let summary =
        resolve_aurabot_channel_status(&state.status, ctx_info, state.draft_config.rust_direct_ws);
    if summary.qq_channel_connected {
        return GatewayWizardState::Connected;
    }

    let hint_lower = ctx_info.qq_gateway_hint.to_ascii_lowercase();
    let status_lower = ctx_info.qq_gateway_status.to_ascii_lowercase();

    if status_lower == "auth_failed" {
        return GatewayWizardState::AuthFailed;
    }
    if status_lower == "not_logged_in" {
        return GatewayWizardState::NotLoggedIn;
    }

    let hook_pending_by_hint = hint_lower.contains("snowluma_hook_pending")
        || hint_lower.contains("5099")
        || hint_lower.contains("webui")
        || hint_lower.contains("hook")
        || ctx_info.qq_gateway_hint.contains("注入")
        || ctx_info.qq_gateway_hint.contains("挂载");
    if (state.status.snowluma_running && !state.status.snowluma_attached) || hook_pending_by_hint {
        return GatewayWizardState::SnowLumaHookPending;
    }

    let installed_not_running = !state.status.snowluma_running
        && (!state.draft_config.snowluma.dir.trim().is_empty()
            || hint_lower.contains("installed_not_running")
            || ctx_info.qq_gateway_hint.contains("未运行")
            || ctx_info.qq_gateway_hint.contains("已安装"));
    if installed_not_running {
        return GatewayWizardState::InstalledNotRunning;
    }

    GatewayWizardState::OfflineOrUnknown
}

/// 构造受控的本机回环 SnowLuma WebUI 地址（仅允许 `127.0.0.1` + 合法非零端口）。
pub fn snowluma_webui_url(port: u16) -> String {
    let safe_port = if port == 0 { 5099 } else { port };
    format!("http://127.0.0.1:{safe_port}")
}

/// 在本机默认浏览器中打开受控回环 SnowLuma WebUI (`http://127.0.0.1:{port}`)。
///
/// 仅允许 `http://127.0.0.1:{port}`，Windows 下直调 `ShellExecuteW` 绕开 `cmd.exe`。
pub fn open_local_snowluma_webui(ui: &Ui, port: u16) -> Result<String, String> {
    let url = snowluma_webui_url(port);
    #[cfg(test)]
    {
        let _ = ui;
        return Ok(url);
    }

    #[cfg(all(not(test), target_os = "windows"))]
    {
        let _ = ui;
        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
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
            Ok(url)
        } else {
            Err(format!(
                "调用系统浏览器打开 {url} 失败 (ShellExecuteW={ret})"
            ))
        }
    }

    #[cfg(all(not(test), not(target_os = "windows")))]
    {
        ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
        Ok(url)
    }
}

/// 复用组件：当处于 `snowluma_hook_pending` / `installed_not_running` 时的直观一步到位排障引导卡。
pub fn render_snowluma_action_banner(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let gw_state = detect_gateway_wizard_state(state, ctx_info);
    let port = if state.draft_config.snowluma.webui_port == 0 {
        5099
    } else {
        state.draft_config.snowluma.webui_port
    };
    let webui_url = snowluma_webui_url(port);
    let mut action = None;

    match gw_state {
        GatewayWizardState::SnowLumaHookPending => {
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, tp.semantic_warn, 0.14, 232))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.semantic_warn, 165)))
                .corner_radius(CornerRadius::same(tp.chip_radius().max(8)))
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        semantic_chip(
                            ui,
                            tp,
                            "SnowLuma WebUI 在线 · 等待 QQ 注入",
                            tp.semantic_warn,
                            true,
                        );
                        ui.label(mono_meta(&webui_url, type_scale::CAPTION, tp.text_primary));
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "SnowLuma 控制台已经在线，但 OneBot HTTP/WS 端口还没起来，通常只需要下面 3 步：",
                        )
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_primary),
                    );
                    ui.add_space(4.0);
                    for line in [
                        "1) 在电脑上打开桌面版 QQ，用机器人小号完成扫码登录（你的常用大号可照常开着，互不干扰）。",
                        "2) 点击下方「打开 SnowLuma WebUI」，在页面里确认该机器人 QQ 账号已挂载并开启 OneBot HTTP/WS 服务。",
                        "3) 挂载完成后回到这里点击「一键重新探诊」；若持续等待注入，可先停止再启动 SnowLuma 重试。",
                    ] {
                        ui.label(
                            RichText::new(line)
                                .size(scaled_px(type_scale::CAPTION))
                                .color(tp.text_secondary),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let open_lbl = format!("打开 SnowLuma WebUI (127.0.0.1:{port})");
                        if action_pill_button(
                            ui,
                            Some(IconKind::FederationMesh),
                            &open_lbl,
                            tp.semantic_warn,
                            true,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            match open_local_snowluma_webui(ui, port) {
                                Ok(u) => state.set_notice(
                                    format!("已在系统浏览器打开 SnowLuma 控制台: {u}"),
                                    false,
                                ),
                                Err(err) => state.set_notice(err, true),
                            }
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::SearchEcho),
                            if ctx_info.qq_probe_busy {
                                "探诊中..."
                            } else {
                                "一键重新探诊"
                            },
                            tp.accent_primary,
                            false,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            action = Some(AurabotStudioAction::ProbeGateway);
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "重启/拉起 SnowLuma",
                            tp.semantic_info,
                            false,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            action = Some(AurabotStudioAction::StartSnowLuma);
                        }
                    });
                });
        }
        GatewayWizardState::InstalledNotRunning => {
            Frame::NONE
                .fill(palette::mix_color(
                    tp.surface_2,
                    tp.semantic_info,
                    0.12,
                    225,
                ))
                .stroke(Stroke::new(
                    0.9_f32,
                    palette::with_alpha(tp.semantic_info, 150),
                ))
                .corner_radius(CornerRadius::same(tp.chip_radius().max(8)))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        semantic_chip(ui, tp, "SnowLuma 已安装但未运行", tp.semantic_info, true);
                        ui.label(
                            RichText::new("点击「启动 SnowLuma」即可在后台拉起 QQ 网关。")
                                .size(scaled_px(type_scale::CAPTION))
                                .color(tp.text_primary),
                        );
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Play),
                            "启动 SnowLuma",
                            tp.semantic_ok,
                            true,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            action = Some(AurabotStudioAction::StartSnowLuma);
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::SearchEcho),
                            if ctx_info.qq_probe_busy {
                                "探诊中..."
                            } else {
                                "一键重新探诊"
                            },
                            tp.accent_primary,
                            false,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            action = Some(AurabotStudioAction::ProbeGateway);
                        }
                    });
                });
        }
        GatewayWizardState::NotLoggedIn => {
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, tp.semantic_warn, 0.12, 225))
                .stroke(Stroke::new(0.9_f32, palette::with_alpha(tp.semantic_warn, 150)))
                .corner_radius(CornerRadius::same(tp.chip_radius().max(8)))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        semantic_chip(ui, tp, "网关在线 · 请登录机器人 QQ", tp.semantic_warn, true);
                        ui.label(
                            RichText::new("请打开桌面 QQ 登录机器人小号，或打开 SnowLuma WebUI 完成扫码登录。")
                                .size(scaled_px(type_scale::CAPTION))
                                .color(tp.text_primary),
                        );
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        let open_lbl = format!("打开 SnowLuma WebUI (127.0.0.1:{port})");
                        if action_pill_button(
                            ui,
                            Some(IconKind::FederationMesh),
                            &open_lbl,
                            tp.semantic_warn,
                            true,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            match open_local_snowluma_webui(ui, port) {
                                Ok(u) => state.set_notice(format!("已打开 SnowLuma 控制台: {u}"), false),
                                Err(err) => state.set_notice(err, true),
                            }
                        }
                        if action_pill_button(
                            ui,
                            Some(IconKind::SearchEcho),
                            "一键重新探诊",
                            tp.accent_primary,
                            false,
                            ctx_info.elapsed,
                        )
                        .clicked()
                        {
                            action = Some(AurabotStudioAction::ProbeGateway);
                        }
                    });
                });
        }
        _ => {}
    }

    action
}

/// 复用组件：QQ 身份快捷编辑表单（支持总览页、网关页与新手引导步骤 2 共用）。
pub fn render_qq_identity_editor(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
    grid_id: &str,
    show_owner_level: bool,
) -> Option<AurabotStudioAction> {
    let mut action = None;
    let input_w = ui.available_width().clamp(180.0, 280.0);

    egui::Grid::new(grid_id)
        .num_columns(2)
        .spacing(vec2(14.0, 8.0))
        .show(ui, |ui| {
            ui.label(bold_text("机器人 QQ 号 (botQQ)", type_scale::CAPTION, tp.text_secondary));
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.bot_qq)
                            .desired_width(input_w)
                            .hint_text("填写机器人小号 QQ，例如 123456789"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                let detected = AurabotPublicConfigView::clean_qq_digits(&state.status.bot_qq);
                let ch = resolve_aurabot_channel_status(
                    &state.status,
                    ctx_info,
                    state.draft_config.rust_direct_ws,
                );
                if !detected.is_empty() || ch.qq_channel_connected {
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "从已连接 QQ 自动读取",
                        tp.semantic_info,
                        false,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        if let Some(uin) = state.try_autofill_bot_qq() {
                            state.set_notice(
                                format!("已自动回填当前连接机器人 QQ: {uin}，请点击「保存 QQ 身份」落盘"),
                                false,
                            );
                        } else {
                            state.set_notice(
                                "正在刷新已连接网关状态以读取机器人 QQ 号...",
                                false,
                            );
                            action = Some(AurabotStudioAction::RefreshAll);
                        }
                    }
                }
            });
            ui.end_row();

            ui.label(bold_text("主人 QQ 号 (ownerQQ)", type_scale::CAPTION, tp.text_secondary));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut state.draft_config.owner_qq)
                        .desired_width(input_w)
                        .hint_text("填写你的常用大号 QQ（群管与本机工具仅认主人）"),
                )
                .changed()
            {
                state.mark_dirty();
            }
            ui.end_row();

            ui.label(bold_text("对主人的称呼 (ownerName)", type_scale::CAPTION, tp.text_secondary));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut state.draft_config.owner_name)
                        .desired_width(input_w)
                        .hint_text("默认：主人"),
                )
                .changed()
            {
                state.mark_dirty();
            }
            ui.end_row();

            if show_owner_level {
                ui.label(bold_text("主人权限档位", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("full", "完整权限 (full)"),
                        ("social", "社交权限 (social)"),
                        ("chat", "纯聊天 (chat)"),
                    ] {
                        let sel = state.draft_config.owner_level == id;
                        if action_pill_button(ui, None, lbl, tp.accent_primary, sel, ctx_info.elapsed)
                            .clicked()
                            && !sel
                        {
                            state.draft_config.owner_level = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();
            }
        });

    let clean_bot = AurabotPublicConfigView::clean_qq_digits(&state.draft_config.bot_qq);
    let clean_owner = AurabotPublicConfigView::clean_qq_digits(&state.draft_config.owner_qq);
    if !clean_bot.is_empty() && !clean_owner.is_empty() && clean_bot == clean_owner {
        ui.add_space(6.0);
        ui.label(bold_text(
            "提示：机器人 QQ 号和主人 QQ 号不能是同一个账号，建议机器人使用独立小号。",
            type_scale::CAPTION,
            tp.semantic_err,
        ));
    }

    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if action_pill_button(
            ui,
            Some(IconKind::Check),
            if state.saving {
                "保存中..."
            } else {
                "保存 QQ 身份"
            },
            tp.semantic_ok,
            true,
            ctx_info.elapsed,
        )
        .clicked()
        {
            if !state.config_hydrated {
                state.set_notice("配置尚未完成首次加载，请点击「刷新」后再保存 QQ 身份", true);
                action = Some(AurabotStudioAction::RefreshAll);
            } else {
                match AurabotPublicConfigView::validate_qq_identity(
                    &state.draft_config.bot_qq,
                    &state.draft_config.owner_qq,
                ) {
                    Ok((bot, owner)) => {
                        state.draft_config.bot_qq = bot;
                        state.draft_config.owner_qq = owner;
                        if state.draft_config.owner_name.trim().is_empty() {
                            state.draft_config.owner_name = "主人".to_string();
                        }
                        state.draft_config.setup_done = true;
                        let patch = state.draft_config.to_identity_patch_json();
                        action = Some(AurabotStudioAction::SaveConfig(patch));
                    }
                    Err(msg) => {
                        state.set_notice(msg, true);
                    }
                }
            }
        }
        ui.label(
            RichText::new("仅保留数字并原子写盘至权威 config.json，保存后立即生效。")
                .size(scaled_px(type_scale::MICRO))
                .color(tp.text_muted),
        );
    });

    action
}

/// 渲染「原版对齐 · 4 步极速新手引导」完整向导视图。
pub fn render_setup_wizard(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action: Option<AurabotStudioAction> = None;

    // 若上一步「完成引导并连通 QQ」已成功落盘，自动切入 QQ 一键打通
    if state.wizard_finish_pending_connect && !state.saving {
        state.wizard_finish_pending_connect = false;
        if state.last_save_error.is_none() {
            state.wizard_open = false;
            state.set_notice(
                "新手引导配置已落盘，正在进入 QQ / OneBot 通道连通流程",
                false,
            );
            return Some(AurabotStudioAction::ConnectGateway);
        }
    }

    // 向导标题头
    studio_card(ui, &tp, Some(tp.accent_primary), true, |ui| {
        ui.horizontal_wrapped(|ui| {
            if tp.is_light {
                ui.label(serif_heading(
                    "AuraBot 4 步极速新手引导",
                    type_scale::TITLE,
                    tp.text_primary,
                ));
            } else {
                ui.label(bold_text(
                    "AuraBot 4 步极速新手引导",
                    type_scale::TITLE,
                    tp.text_primary,
                ));
            }
            semantic_chip(
                ui,
                &tp,
                &format!("第 {} / 4 步", state.wizard_step + 1),
                tp.accent_primary,
                true,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    "返回总览仪盘",
                    tp.text_secondary,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    state.wizard_open = false;
                }
            });
        });

        ui.add_space(4.0);
        ui.label(
            RichText::new("顺着下面 4 个简单步骤，几分钟即可把 QQ 机器人身份、网关、人格和防刷屏策略全部接通。")
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );

        ui.add_space(10.0);

        // 4 步清晰步骤指示条
        ui.horizontal_wrapped(|ui| {
            for (idx, title) in WIZARD_STEP_TITLES.iter().enumerate() {
                let is_cur = state.wizard_step == idx;
                let is_done = idx < state.wizard_step;
                let tone = if is_cur {
                    tp.accent_primary
                } else if is_done {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                };
                if action_pill_button(
                    ui,
                    if is_done { Some(IconKind::Check) } else { None },
                    title,
                    tone,
                    is_cur,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    state.wizard_step = idx;
                }
            }
        });
    });

    ui.add_space(12.0);

    // 各步骤主体内容
    match state.wizard_step {
        0 => {
            if let Some(a) = render_step_1_gateway(ui, &tp, state, ctx_info) {
                action = Some(a);
            }
        }
        1 => {
            if let Some(a) = render_step_2_identity(ui, &tp, state, ctx_info) {
                action = Some(a);
            }
        }
        2 => {
            if let Some(a) = render_step_3_model_persona(ui, &tp, state, ctx_info) {
                action = Some(a);
            }
        }
        _ => {
            if let Some(a) = render_step_4_group_launch(ui, &tp, state, ctx_info) {
                action = Some(a);
            }
        }
    }

    ui.add_space(12.0);

    // 底部步骤导航栏（上一步 / 下一步 / 完成启航）
    studio_card(ui, &tp, None, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            if state.wizard_step > 0
                && action_pill_button(
                    ui,
                    None,
                    "上一步",
                    tp.text_secondary,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
            {
                state.wizard_step = state.wizard_step.saturating_sub(1);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.wizard_step < 3 {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Check),
                        "保存并进入下一步",
                        tp.accent_primary,
                        true,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        if state.wizard_step == 1 {
                            if !state.config_hydrated {
                                state.set_notice("配置尚未完成首次加载，请等待刷新后再保存", true);
                                action = Some(AurabotStudioAction::RefreshAll);
                            } else {
                                match AurabotPublicConfigView::validate_qq_identity(
                                    &state.draft_config.bot_qq,
                                    &state.draft_config.owner_qq,
                                ) {
                                    Ok((bot, owner)) => {
                                        state.draft_config.bot_qq = bot;
                                        state.draft_config.owner_qq = owner;
                                        if state.draft_config.owner_name.trim().is_empty() {
                                            state.draft_config.owner_name = "主人".to_string();
                                        }
                                        state.wizard_step += 1;
                                        let patch = state.draft_config.to_identity_patch_json();
                                        action = Some(AurabotStudioAction::SaveConfig(patch));
                                    }
                                    Err(msg) => {
                                        state.set_notice(msg, true);
                                    }
                                }
                            }
                        } else {
                            state.wizard_step += 1;
                            if state.dirty {
                                match state.build_guarded_save_patch() {
                                    Ok(patch)
                                        if !patch
                                            .as_object()
                                            .map(|m| m.is_empty())
                                            .unwrap_or(true) =>
                                    {
                                        action = Some(AurabotStudioAction::SaveConfig(patch));
                                    }
                                    Ok(_) => {}
                                    Err(msg) => {
                                        state.set_notice(msg, true);
                                        action = Some(AurabotStudioAction::RefreshAll);
                                    }
                                }
                            }
                        }
                    }
                    if action_pill_button(
                        ui,
                        None,
                        "仅切到下一步",
                        tp.text_muted,
                        false,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        state.wizard_step += 1;
                    }
                } else {
                    if action_pill_button(
                        ui,
                        Some(IconKind::FederationMesh),
                        if state.saving {
                            "保存并连通中..."
                        } else {
                            "完成引导并连通 QQ"
                        },
                        tp.semantic_ok,
                        true,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        if !state.config_hydrated {
                            state.set_notice("配置尚未完成首次加载，请先刷新后再完成引导", true);
                            action = Some(AurabotStudioAction::RefreshAll);
                        } else {
                            match AurabotPublicConfigView::validate_qq_identity(
                                &state.draft_config.bot_qq,
                                &state.draft_config.owner_qq,
                            ) {
                                Ok((bot, owner)) => {
                                    state.draft_config.bot_qq = bot;
                                    state.draft_config.owner_qq = owner;
                                    if state.draft_config.owner_name.trim().is_empty() {
                                        state.draft_config.owner_name = "主人".to_string();
                                    }
                                    state.draft_config.enabled = true;
                                    state.draft_config.setup_done = true;
                                    state.wizard_finish_pending_connect = true;
                                    match state.build_guarded_save_patch() {
                                        Ok(patch) => {
                                            action = Some(AurabotStudioAction::SaveConfig(patch));
                                        }
                                        Err(msg) => {
                                            state.wizard_finish_pending_connect = false;
                                            state.set_notice(msg, true);
                                        }
                                    }
                                }
                                Err(msg) => {
                                    state.wizard_step = 1;
                                    state.set_notice(format!("请先补全 QQ 身份：{msg}"), true);
                                }
                            }
                        }
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Check),
                        "仅保存配置并进入总览",
                        tp.accent_primary,
                        false,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        state.draft_config.setup_done = true;
                        match state.build_guarded_save_patch() {
                            Ok(patch) => {
                                state.wizard_open = false;
                                if !patch.as_object().map(|m| m.is_empty()).unwrap_or(true) {
                                    action = Some(AurabotStudioAction::SaveConfig(patch));
                                }
                            }
                            Err(msg) => {
                                state.set_notice(msg, true);
                                action = Some(AurabotStudioAction::RefreshAll);
                            }
                        }
                    }
                }
            });
        });
    });

    action
}

/// 步骤 1：网关与 QQ 客户端就绪。
fn render_step_1_gateway(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let mut action = None;

    studio_card(ui, tp, Some(tp.accent_primary), false, |ui| {
        card_heading(
            ui,
            tp,
            "步骤 1 · 选择 QQ 网关并确认客户端就绪",
            "推荐默认使用本机 SnowLuma 一体化网关；如果你已自建 NapCat / LLOneBot / Lagrange，可切到外部 OneBot v11",
        );

        ui.horizontal_wrapped(|ui| {
            for (val, title, desc) in [
                (
                    "snowluma",
                    "SnowLuma 一体化（推荐）",
                    "由插件协助启动并自动附着本机 QQ 进程",
                ),
                (
                    "onebot",
                    "外部 OneBot v11",
                    "对接你已运行的 NapCat / LLOneBot / Lagrange",
                ),
            ] {
                let selected = state.draft_config.gateway == val;
                if action_pill_button(
                    ui,
                    if selected {
                        Some(IconKind::Check)
                    } else {
                        None
                    },
                    title,
                    tp.accent_primary,
                    selected,
                    ctx_info.elapsed,
                )
                .on_hover_text(desc)
                .clicked()
                    && !selected
                {
                    state.draft_config.gateway = val.to_string();
                    state.mark_dirty();
                }
            }
        });

        ui.add_space(10.0);

        let ch_summary = resolve_aurabot_channel_status(
            &state.status,
            ctx_info,
            state.draft_config.rust_direct_ws,
        );
        let tone = match ch_summary.qq_channel_tone {
            "ok" => tp.semantic_ok,
            "err" => tp.semantic_err,
            "warn" => tp.semantic_warn,
            _ => tp.semantic_info,
        };
        ui.horizontal_wrapped(|ui| {
            status_beacon(
                ui,
                &ch_summary.qq_channel_label,
                tone,
                ch_summary.qq_channel_connected,
                ctx_info.elapsed,
            );
            if !ctx_info.qq_gateway_hint.is_empty() {
                ui.label(
                    RichText::new(ctx_info.qq_gateway_hint)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            }
        });

        ui.add_space(10.0);

        // 根据网关类型展示对应路径/地址配置
        let input_w = ui.available_width().clamp(200.0, 340.0);
        if state.draft_config.gateway == "onebot" {
            egui::Grid::new("ab_wiz_onebot_grid")
                .num_columns(2)
                .spacing(vec2(14.0, 8.0))
                .show(ui, |ui| {
                    ui.label(bold_text(
                        "OneBot HTTP 地址",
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
                        "OneBot 正向 WS 地址",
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
                });
        } else {
            egui::Grid::new("ab_wiz_snowluma_grid")
                .num_columns(2)
                .spacing(vec2(14.0, 8.0))
                .show(ui, |ui| {
                    ui.label(bold_text(
                        "SnowLuma 安装目录",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.snowluma.dir)
                                .desired_width(input_w)
                                .hint_text(
                                    "推荐纯英文目录，如 C:\\Aurabot\\snowluma（留空自动探测）",
                                ),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    ui.end_row();

                    ui.label(bold_text(
                        "WebUI 控制台端口",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    let mut p_str = state.draft_config.snowluma.webui_port.to_string();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut p_str)
                                .desired_width(110.0)
                                .hint_text("5099"),
                        )
                        .changed()
                    {
                        if let Ok(p) = p_str.trim().parse::<u16>() {
                            if p > 0 {
                                state.draft_config.snowluma.webui_port = p;
                                state.mark_dirty();
                            }
                        }
                    }
                    ui.end_row();
                });

            ui.add_space(10.0);
            if let Some(a) = render_snowluma_action_banner(ui, tp, state, ctx_info) {
                action = Some(a);
            }
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            let port = if state.draft_config.snowluma.webui_port == 0 {
                5099
            } else {
                state.draft_config.snowluma.webui_port
            };
            if state.draft_config.gateway != "onebot" {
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
                    Some(IconKind::FederationMesh),
                    &format!("打开 SnowLuma WebUI (127.0.0.1:{port})"),
                    tp.semantic_warn,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    match open_local_snowluma_webui(ui, port) {
                        Ok(u) => state.set_notice(format!("已打开 SnowLuma 控制台: {u}"), false),
                        Err(err) => state.set_notice(err, true),
                    }
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::SearchEcho),
                if ctx_info.qq_probe_busy {
                    "探诊中..."
                } else {
                    "一键重新探诊"
                },
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::ProbeGateway);
            }
        });
    });

    action
}

/// 步骤 2：填写身份与 QQ 号。
fn render_step_2_identity(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let mut action = None;

    studio_card(ui, tp, Some(tp.semantic_ok), false, |ui| {
        card_heading(
            ui,
            tp,
            "步骤 2 · 填写机器人与主人 QQ 身份",
            "强烈建议为机器人准备独立 QQ 小号；你的常用大号填在「主人 QQ 号」，群管与本机工具仅认主人",
        );

        if let Some(a) =
            render_qq_identity_editor(ui, tp, state, ctx_info, "ab_wiz_identity_grid", false)
        {
            action = Some(a);
        }
    });

    action
}

/// 步骤 3：模型与人格选择。
fn render_step_3_model_persona(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let mut action = None;

    // 模型选择卡
    studio_card(ui, tp, Some(tp.accent_secondary), false, |ui| {
        card_heading(
            ui,
            tp,
            "步骤 3A · 对话模型选择",
            "默认直接复用 AgentSoul 核心已配置的主模型，无需重复填写 API Key",
        );

        ui.horizontal_wrapped(|ui| {
            let reuse_sel = !state.wizard_model_custom;
            if action_pill_button(
                ui,
                if reuse_sel {
                    Some(IconKind::Check)
                } else {
                    None
                },
                "复用 AgentSoul 主模型（推荐）",
                tp.semantic_ok,
                reuse_sel,
                ctx_info.elapsed,
            )
            .clicked()
                && !reuse_sel
            {
                state.wizard_model_custom = false;
                state.draft_config.model.provider.clear();
                state.draft_config.model.model.clear();
                state.draft_config.model.base_url.clear();
                state.mark_dirty();
            }

            let custom_sel = state.wizard_model_custom;
            if action_pill_button(
                ui,
                if custom_sel {
                    Some(IconKind::Check)
                } else {
                    None
                },
                "自定义独立对话模型",
                tp.accent_secondary,
                custom_sel,
                ctx_info.elapsed,
            )
            .clicked()
                && !custom_sel
            {
                state.wizard_model_custom = true;
            }
        });

        if state.wizard_model_custom {
            ui.add_space(10.0);
            let input_w = ui.available_width().clamp(200.0, 320.0);
            egui::Grid::new("ab_wiz_model_grid")
                .num_columns(2)
                .spacing(vec2(14.0, 8.0))
                .show(ui, |ui| {
                    ui.label(bold_text(
                        "模型供应商",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.model.provider)
                                .desired_width(input_w)
                                .hint_text("如 openai / deepseek / anthropic"),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    ui.end_row();

                    ui.label(bold_text(
                        "模型名称",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.model.model)
                                .desired_width(input_w)
                                .hint_text("如 deepseek-chat / gpt-4o"),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    ui.end_row();

                    ui.label(bold_text(
                        "API Base URL（可选）",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.model.base_url)
                                .desired_width(input_w)
                                .hint_text("留空使用默认接口地址"),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    ui.end_row();
                });
        }
    });

    ui.add_space(10.0);

    // 人格选择卡
    studio_card(ui, tp, Some(tp.accent_highlight), false, |ui| {
        card_heading(
            ui,
            tp,
            "步骤 3B · 挑选当前生效人格卡",
            "点击任意人格卡即可选中；后续可在「人格与群聊」里细修正文",
        );

        let personas: Vec<(String, String, Vec<String>, String)> = state
            .personas
            .iter()
            .map(|p| (p.id.clone(), p.name.clone(), p.tags.clone(), p.body.clone()))
            .collect();

        ui.horizontal_wrapped(|ui| {
            for (id, name, tags, _) in &personas {
                let active = state.draft_config.persona.current == *id;
                let tag_str = if tags.is_empty() {
                    id.clone()
                } else {
                    tags.join(" / ")
                };
                let lbl = format!("{name} ({tag_str})");
                if action_pill_button(
                    ui,
                    Some(IconKind::Butterfly),
                    &lbl,
                    if active {
                        tp.semantic_ok
                    } else {
                        tp.accent_highlight
                    },
                    active,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    state.draft_config.persona.current = id.clone();
                    state.select_persona(id);
                    state.mark_dirty();
                }
            }
        });

        if let Some((_, name, _, body)) = personas
            .iter()
            .find(|(id, _, _, _)| *id == state.draft_config.persona.current)
        {
            ui.add_space(8.0);
            let preview: String = body.chars().take(120).collect();
            let preview_txt = if body.chars().count() > 120 {
                format!("{preview}...")
            } else {
                preview
            };
            Frame::NONE
                .fill(palette::mix_color(
                    tp.surface_2,
                    tp.accent_highlight,
                    0.08,
                    215,
                ))
                .corner_radius(CornerRadius::same(tp.chip_radius()))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(bold_text(
                        &format!("当前已选人格：{name}"),
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.label(
                        RichText::new(preview_txt)
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.text_secondary),
                    );
                });
        }

        if action_pill_button(
            ui,
            Some(IconKind::Check),
            "立即保存模型与人格选择",
            tp.accent_highlight,
            false,
            ctx_info.elapsed,
        )
        .clicked()
        {
            let patch = state.draft_config.to_panel_patch_json();
            action = Some(AurabotStudioAction::SaveConfig(patch));
        }
    });

    action
}

/// 步骤 4：群聊策略与完成启航。
fn render_step_4_group_launch(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let mut action = None;

    studio_card(ui, tp, Some(tp.semantic_ok), false, |ui| {
        card_heading(
            ui,
            tp,
            "步骤 4 · 群聊响应策略与上线启航",
            "新接通 QQ 群时强烈建议先选「仅 @ 提及回复」防止群内刷屏，跑稳后再调高主动插话概率",
        );

        ui.horizontal_wrapped(|ui| {
            for (preset, title, hint) in [
                (
                    0u8,
                    "仅 @ 提及回复（防刷屏推荐）",
                    "插话概率 0%，只响应 @ 机器人或回复消息",
                ),
                (
                    1u8,
                    "适度参与讨论",
                    "插话概率 15%，90 秒冷却，每小时最多 6 次",
                ),
                (2u8, "积极互动", "插话概率 35%，开启 45 秒追聊窗口"),
            ] {
                let selected = state.wizard_group_preset == preset;
                if action_pill_button(
                    ui,
                    if selected {
                        Some(IconKind::Check)
                    } else {
                        None
                    },
                    title,
                    if preset == 0 {
                        tp.semantic_ok
                    } else {
                        tp.accent_primary
                    },
                    selected,
                    ctx_info.elapsed,
                )
                .on_hover_text(hint)
                .clicked()
                {
                    state.apply_wizard_group_preset(preset);
                }
            }
        });

        ui.add_space(10.0);

        // 可选快速加一个白名单测试群
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "测试群白名单（可选）",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.wizard_test_group)
                    .desired_width(180.0)
                    .hint_text("输入测试 QQ 群号"),
            );
            if action_pill_button(
                ui,
                None,
                "加入白名单",
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let gid = AurabotPublicConfigView::clean_qq_digits(&state.wizard_test_group);
                if !gid.is_empty() && !state.draft_config.allow.groups.contains(&gid) {
                    state.draft_config.allow.groups.push(gid);
                    state.wizard_test_group.clear();
                    state.mark_dirty();
                }
            }
        });

        if !state.draft_config.allow.groups.is_empty() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("已允许的群：")
                        .size(scaled_px(type_scale::MICRO))
                        .color(tp.text_muted),
                );
                for gid in &state.draft_config.allow.groups {
                    semantic_chip(ui, tp, gid, tp.accent_primary, false);
                }
            });
        }

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);

        // 上线开关与试运行选择（呼应原版 AuraBot 向导第 4 步）
        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.enabled,
                "开启 AuraBot 总开关",
                tp.semantic_ok,
            )
            .changed()
            {
                state.mark_dirty();
            }

            let is_dry = state.draft_config.dry_run;
            if action_pill_button(
                ui,
                if is_dry { Some(IconKind::Check) } else { None },
                "先试运行（只记日志不发消息）",
                tp.semantic_warn,
                is_dry,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.draft_config.dry_run = true;
                state.draft_config.debug = false;
                state.mark_dirty();
            }
            if action_pill_button(
                ui,
                if !is_dry { Some(IconKind::Check) } else { None },
                "直接正式上线（真实回复 QQ）",
                tp.semantic_ok,
                !is_dry,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.draft_config.dry_run = false;
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);

        // 启航前核对摘要
        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                tp.accent_primary,
                0.08,
                218,
            ))
            .corner_radius(CornerRadius::same(tp.chip_radius()))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let bot_disp = if state.draft_config.bot_qq.trim().is_empty() {
                    "未填写（请回到步骤 2 补充）"
                } else {
                    state.draft_config.bot_qq.trim()
                };
                let owner_disp = if state.draft_config.owner_qq.trim().is_empty() {
                    "未填写（请回到步骤 2 补充）"
                } else {
                    state.draft_config.owner_qq.trim()
                };
                let mode_disp = if state.draft_config.dry_run {
                    "试运行模式（安全观察）"
                } else {
                    "正式上线模式"
                };
                let summary_line = format!(
                    "核对清单：网关 {} | 机器人 QQ {} | 主人 QQ {} ({}) | 人格 {} | {}",
                    state.draft_config.gateway,
                    bot_disp,
                    owner_disp,
                    state.draft_config.owner_name,
                    state.draft_config.persona.current,
                    mode_disp
                );
                ui.label(
                    RichText::new(summary_line)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_primary),
                );
            });

        // 额外提供即时一键探测入口，方便确认网关在线
        ui.add_space(8.0);
        if action_pill_button(
            ui,
            Some(IconKind::SearchEcho),
            if ctx_info.qq_probe_busy {
                "探测中..."
            } else {
                "启航前复测一次 QQ 网关"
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

    // 防止 contrast_on 未使用警告（语义徽章里虽已有，但在本模块保留使用保证零 warning）
    let _ = contrast_on(tp.accent_primary);

    action
}
