//! 组 5 视图（`模块中心`、`离线模拟器`、`本地槽位`）
//! 与组 6 视图（`实时日志与流水`、`安全与备份`）。

use crate::aurabot_ui::overview::{card_heading, section_banner, semantic_chip, studio_card};
use crate::aurabot_ui::state::{
    AurabotContextInfo, AurabotSection, AurabotSimulateRequest, AurabotStudioAction,
    AurabotStudioState, LogLevelFilter, ModuleToggleView,
};
use crate::theme::{active_palette, palette, scaled_px, type_scale};
use crate::theme_center::themed_range_slider;
use crate::ui_kit::{action_pill_button, bold_text, mono_meta, toggle_pill_switch, IconKind};
use egui::{vec2, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui};

/// 组 5-1：模块中心。
pub fn render_modules_center(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::ModulesCenter, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.semantic_info), false, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "筛选模块",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.module_query)
                    .desired_width(220.0)
                    .hint_text("按名称或能力搜索"),
            );
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.safe_mode,
                "安全模式 (仅加载内置模块)",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "重载全部模块",
                tp.semantic_info,
                true,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::ReloadModules);
            }
        });
    });

    ui.add_space(12.0);

    let q = state.module_query.trim().to_ascii_lowercase();
    let mut toggled_mod: Option<(String, bool)> = None;
    for m in &mut state.modules {
        if !q.is_empty()
            && !m.name.to_ascii_lowercase().contains(&q)
            && !m.description.to_ascii_lowercase().contains(&q)
            && !m.id.to_ascii_lowercase().contains(&q)
        {
            continue;
        }
        studio_card(ui, &tp, None, false, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text(&m.name, type_scale::BODY, tp.text_primary));
                semantic_chip(
                    ui,
                    &tp,
                    if m.builtin { "内置" } else { "扩展" },
                    if m.builtin {
                        tp.accent_primary
                    } else {
                        tp.accent_secondary
                    },
                    false,
                );
                let lbl = if m.enabled { "已启用" } else { "已停用" };
                if toggle_pill_switch(ui, &mut m.enabled, lbl, tp.semantic_ok).changed() {
                    toggled_mod = Some((m.id.clone(), m.enabled));
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(&m.description)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
        });
        ui.add_space(8.0);
    }
    if let Some((mid, on)) = toggled_mod {
        state
            .draft_config
            .modules
            .entry(mid)
            .or_insert_with(ModuleToggleView::default)
            .enabled = on;
        state.mark_dirty();
    }

    action
}

/// 组 5-2：原生离线模拟聊天台（零真实 QQ 外发，实测头衔过滤、群聊策略与 `leak-guard` 出站清洗）。
pub fn render_offline_simulator(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::OfflineSimulator, ctx_info.elapsed);

    // 输入面板
    studio_card(ui, &tp, Some(tp.semantic_info), true, |ui| {
        card_heading(
            ui,
            &tp,
            "本地沙盒推演控制台",
            "调用 /api/aurabot/rust/api/simulate 实时验证鱼头衔拦截、群聊回复决策与出站防泄露清洗，绝不发真 QQ",
        );

        ui.horizontal_wrapped(|ui| {
            for (is_grp, lbl) in [(true, "模拟群聊消息"), (false, "模拟私聊消息")] {
                let sel = state.sim_is_group == is_grp;
                if action_pill_button(ui, None, lbl, tp.semantic_info, sel, ctx_info.elapsed)
                    .clicked()
                {
                    state.sim_is_group = is_grp;
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::ArkShield),
                "一键填充「鱼头衔」脏包场景",
                tp.accent_highlight,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.sim_is_group = true;
                state.sim_sender_name = "摸鱼机器人".to_string();
                state.sim_sender_title = state.draft_config.title_filter.title.clone();
                state.sim_mentioned = true;
                state.sim_replied = false;
                state.sim_from_owner = false;
                state.sim_text = "小鲸你觉得今天白米饭好吃吗".to_string();
                state.sim_sample_reply = "</p>\n<acp tokens=\"86\" type=\"text\">m00123</acp>\n今天米饭挺香的呀<system-reminder>内部提示不可外泄</system-reminder>\n<｜DSML｜invoke name=\"noop\"></｜DSML｜invoke>\n内部备忘\n【目的】简短接话不追问".to_string();
            }
        });

        ui.add_space(10.0);
        egui::Grid::new("ab_sim_form_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                if state.sim_is_group {
                    ui.label(bold_text(
                        "目标群号",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sim_group_id).desired_width(180.0),
                    );
                    ui.end_row();
                }

                ui.label(bold_text(
                    "模拟发送者 QQ / 昵称 / 头衔",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sim_user_id)
                            .desired_width(120.0)
                            .hint_text("userId 如 200000001"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sim_sender_name)
                            .desired_width(130.0)
                            .hint_text("昵称"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.sim_sender_title)
                            .desired_width(110.0)
                            .hint_text("头衔如：鱼 / 摸鱼"),
                    );
                });
                ui.end_row();

                ui.label(bold_text(
                    "模拟时刻 (0..23 点)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut h = state.sim_hour as f32;
                let h_txt = format!("{:.0} 点", h);
                if themed_range_slider(ui, &tp, &mut h, 0.0, 23.0, 1.0, &h_txt, tp.semantic_info) {
                    state.sim_hour = h.round().clamp(0.0, 23.0) as u8;
                }
                ui.end_row();
            });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.sim_mentioned,
                "显式 @ 本人",
                tp.accent_primary,
            );
            toggle_pill_switch(
                ui,
                &mut state.sim_replied,
                "引用了机器人",
                tp.accent_secondary,
            );
            toggle_pill_switch(
                ui,
                &mut state.sim_from_owner,
                "发送者为主人",
                tp.semantic_ok,
            );
        });

        ui.add_space(8.0);
        ui.label(bold_text(
            "模拟入站消息正文",
            type_scale::CAPTION,
            tp.text_secondary,
        ));
        ui.add(
            egui::TextEdit::singleline(&mut state.sim_text)
                .desired_width(f32::INFINITY)
                .hint_text("输入测试消息..."),
        );

        ui.add_space(8.0);
        ui.label(bold_text(
            "模拟模型原始出站文本（用于实测 leak-guard 清洗效果）",
            type_scale::CAPTION,
            tp.text_secondary,
        ));
        ui.add(
            egui::TextEdit::multiline(&mut state.sim_sample_reply)
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        );

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Play),
                if state.sim_busy {
                    "推演中..."
                } else {
                    "运行离线推演 (/simulate)"
                },
                tp.semantic_info,
                true,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::RunSimulate(AurabotSimulateRequest {
                    scene: if state.sim_is_group {
                        "group".to_string()
                    } else {
                        "private".to_string()
                    },
                    group_id: state.sim_group_id.trim().to_string(),
                    user_id: state.sim_user_id.trim().to_string(),
                    text: state.sim_text.clone(),
                    mentioned: state.sim_mentioned,
                    replied_to_bot: state.sim_replied,
                    from_owner: state.sim_from_owner,
                    hour: state.sim_hour,
                    sample_reply: if state.sim_sample_reply.trim().is_empty() {
                        None
                    } else {
                        Some(state.sim_sample_reply.clone())
                    },
                    sender_name: state.sim_sender_name.clone(),
                    sender_title: state.sim_sender_title.clone(),
                    is_group: state.sim_is_group,
                }));
            }
            if action_pill_button(
                ui,
                Some(IconKind::FederationMesh),
                if state.test_send_busy {
                    "发送测试消息中..."
                } else {
                    "发送测试消息给主人"
                },
                tp.semantic_ok,
                false,
                ctx_info.elapsed,
            )
            .clicked()
                && !state.test_send_busy
            {
                action = Some(AurabotStudioAction::TestSendOwner);
            }
        });
        if let Some(ref send_res) = state.test_send_result {
            ui.add_space(6.0);
            ui.label(
                RichText::new(send_res)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
        }
    });

    ui.add_space(12.0);

    // 推演结果与气泡预览卡
    studio_card(ui, &tp, Some(tp.accent_primary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "推演判定与 QQ 气泡预览",
            "实时呈现头衔过滤结果、策略模式与清洗后最终出站正文",
        );

        if let Some(ref res) = state.sim_result {
            ui.horizontal_wrapped(|ui| {
                semantic_chip(
                    ui,
                    &tp,
                    if res.reply {
                        "判定：允许回复"
                    } else {
                        "判定：保持沉默"
                    },
                    if res.reply {
                        tp.semantic_ok
                    } else {
                        tp.semantic_warn
                    },
                    true,
                );
                semantic_chip(
                    ui,
                    &tp,
                    &format!("模式: {}", res.mode),
                    tp.accent_primary,
                    false,
                );
                semantic_chip(
                    ui,
                    &tp,
                    &format!("话题相关度: {:.2}", res.relevance),
                    tp.accent_secondary,
                    false,
                );
                if !res.title_filter_verdict.is_empty() {
                    let verdict_text = res.title_filter_verdict.summary_text();
                    semantic_chip(
                        ui,
                        &tp,
                        &verdict_text,
                        tp.accent_highlight,
                        false,
                    );
                }
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("决策依据：{}", res.reason))
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            ui.add_space(10.0);

            if let Some(ref cleaned) = res.cleaned_reply_preview {
                ui.label(bold_text(
                    "出站清洗后 QQ 气泡预览",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.add_space(4.0);
                Frame::NONE
                    .fill(palette::mix_color(
                        tp.surface_3,
                        tp.accent_primary,
                        0.14,
                        235,
                    ))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(tp.accent_primary, 130),
                    ))
                    .corner_radius(CornerRadius::same(tp.chip_radius().max(6)))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        let display = if cleaned.trim().is_empty() {
                            "[已全部拦截并静默]"
                        } else {
                            cleaned.as_str()
                        };
                        ui.label(
                            RichText::new(display)
                                .size(scaled_px(type_scale::BODY))
                                .color(tp.text_primary),
                        );
                    });
            }
        } else {
            ui.label(
                RichText::new("点击上方「运行离线推演」即可在此查看策略决策与清洗前后气泡预览。")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_muted),
            );
        }
    });

    action
}

/// 组 5-3：本地自托管槽位。
pub fn render_local_slots(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();

    section_banner(ui, &tp, AurabotSection::LocalSlots, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.semantic_info), true, |ui| {
        card_heading(
            ui,
            &tp,
            "本机自托管能力脚本槽位 (local/)",
            "开启对应槽位后，由数据目录 local/ 下的自定义本机脚本接管推理（如 ComfyUI / 本地 TTS / 本地 Whisper）",
        );

        ui.vertical(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.local.image,
                "本地生图槽位 (local/image.mjs · 如 ComfyUI / SD WebUI)",
                tp.accent_highlight,
            )
            .changed()
            {
                state.mark_dirty();
            }
            ui.add_space(6.0);
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.local.tts,
                "本地语音合成槽位 (local/tts.mjs)",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            ui.add_space(6.0);
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.local.asr,
                "本地语音识别槽位 (local/asr.mjs)",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
            ui.add_space(6.0);
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.local.song,
                "本地翻唱转换槽位 (local/song-convert.mjs)",
                tp.accent_warm,
            )
            .changed()
            {
                state.mark_dirty();
            }
            ui.add_space(6.0);
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.local.video,
                "本地生视频脚本槽位 (local/video.mjs)",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });
    });

    None
}

/// 组 6-1：实时日志与流水（结构化可溯源运行日志 + 级别/模块/关键词筛选 + 落盘路径 + 一键复制诊断报告 + 清空）。
pub fn render_logs_transcript(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::LogsTranscript, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.semantic_ok), false, |ui| {
        // 顶部统计与落盘溯源路径
        let total_cnt = if !state.runtime_log_entries.is_empty() {
            state.runtime_log_entries.len()
        } else {
            state.runtime_logs.len()
        };
        let err_cnt = state.error_log_count();
        let warn_cnt = state.runtime_log_counts.warn;
        let info_cnt = state.runtime_log_counts.info;

        ui.horizontal_wrapped(|ui| {
            semantic_chip(
                ui,
                &tp,
                &format!("全部 {total_cnt}"),
                tp.accent_primary,
                false,
            );
            semantic_chip(
                ui,
                &tp,
                &format!("报错 {err_cnt}"),
                tp.semantic_err,
                err_cnt > 0,
            );
            semantic_chip(
                ui,
                &tp,
                &format!("警告 {warn_cnt}"),
                tp.semantic_warn,
                warn_cnt > 0,
            );
            semantic_chip(
                ui,
                &tp,
                &format!("信息 {info_cnt}"),
                tp.semantic_info,
                false,
            );

            if action_pill_button(
                ui,
                Some(IconKind::InkLedger),
                "复制报错诊断摘要",
                tp.accent_highlight,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let mut report =
                    String::from("=== AuraBot Runtime Diagnostic Report (Redacted) ===\n");
                if let Some(ref lf) = state
                    .runtime_log_file
                    .as_ref()
                    .or(state.status.log_file.as_ref())
                {
                    report.push_str(&format!("LogFile: {lf}\n"));
                }
                report.push_str(&format!(
                    "Engine: {} | Gateway: {} | Online: {} | Errors: {} | Warns: {}\n\n",
                    state.status.engine,
                    state.status.gateway,
                    state.status.online,
                    err_cnt,
                    warn_cnt
                ));
                let mut written = 0usize;
                for item in &state.runtime_log_entries {
                    if item.level == "error" || item.level == "warn" || written < 12 {
                        report.push_str(&format!(
                            "[{}] [{}] [{}:{}] {}\n",
                            item.ts,
                            item.level.to_ascii_uppercase(),
                            item.module,
                            item.code,
                            item.message
                        ));
                        if let Some(ref d) = item.detail {
                            report.push_str(&format!("  detail: {d}\n"));
                        }
                        written += 1;
                        if written >= 30 {
                            break;
                        }
                    }
                }
                if written == 0 {
                    for line in state.runtime_logs.iter().rev().take(25) {
                        report.push_str(line);
                        report.push('\n');
                    }
                }
                ui.ctx().copy_text(report);
                state.set_notice("已复制脱敏后的 AuraBot 运行报错诊断摘要到剪贴板", false);
            }

            if action_pill_button(
                ui,
                Some(IconKind::Close),
                "清空日志",
                tp.semantic_warn,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::ClearRuntimeLogs);
            }
        });

        if let Some(log_path) = state
            .runtime_log_file
            .clone()
            .or_else(|| state.status.log_file.clone())
        {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text(
                    "持久化日志文件:",
                    type_scale::MICRO,
                    tp.text_muted,
                ));
                ui.label(mono_meta(&log_path, type_scale::MICRO, tp.text_secondary));
                if action_pill_button(
                    ui,
                    None,
                    "复制路径",
                    tp.accent_secondary,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    ui.ctx().copy_text(log_path);
                    state.set_notice("已复制 AuraBot 运行日志路径", false);
                }
            });
        }

        ui.add_space(8.0);
        // 级别筛选 + 搜索 + 刷新
        ui.horizontal_wrapped(|ui| {
            for lvl in LogLevelFilter::ALL {
                let sel = state.log_level == lvl;
                let col = match lvl {
                    LogLevelFilter::All => tp.accent_primary,
                    LogLevelFilter::Info => tp.semantic_info,
                    LogLevelFilter::Warn => tp.semantic_warn,
                    LogLevelFilter::Error => tp.semantic_err,
                };
                if action_pill_button(ui, None, lvl.label_zh(), col, sel, ctx_info.elapsed)
                    .clicked()
                {
                    state.log_level = lvl;
                }
            }
            ui.add(
                egui::TextEdit::singleline(&mut state.log_query)
                    .desired_width(210.0)
                    .hint_text("搜索错误码 / 模块 / 关键词..."),
            );
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新日志",
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                action = Some(AurabotStudioAction::RefreshAll);
            }
        });

        // 模块筛选行
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text("模块:", type_scale::MICRO, tp.text_muted));
            for (mid, mlbl) in [
                ("all", "全部模块"),
                ("boot", "启动"),
                ("gateway", "网关"),
                ("ws", "WS连接"),
                ("config", "配置"),
                ("chat", "对话"),
                ("onebot", "OneBot"),
            ] {
                let sel = state.log_module_filter == mid;
                if action_pill_button(ui, None, mlbl, tp.accent_secondary, sel, ctx_info.elapsed)
                    .clicked()
                {
                    state.log_module_filter = mid.to_string();
                }
            }
        });

        ui.add_space(10.0);
        let q = state.log_query.trim().to_ascii_lowercase();

        Frame::NONE
            .fill(tp.code_bg)
            .stroke(Stroke::new(0.8_f32, tp.hairline))
            .corner_radius(CornerRadius::same(tp.chip_radius()))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("ab_runtime_logs_scroll")
                    .max_height(310.0)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if !state.runtime_log_entries.is_empty() {
                            let mut shown = 0usize;
                            let mut toggle_expand: Option<u64> = None;
                            for entry in &state.runtime_log_entries {
                                let lvl_ok = match state.log_level {
                                    LogLevelFilter::All => true,
                                    LogLevelFilter::Error => entry.level == "error",
                                    LogLevelFilter::Warn => entry.level == "warn",
                                    LogLevelFilter::Info => {
                                        entry.level == "info" || entry.level == "debug"
                                    }
                                };
                                if !lvl_ok {
                                    continue;
                                }
                                if state.log_module_filter != "all"
                                    && entry.module != state.log_module_filter
                                {
                                    continue;
                                }
                                if !q.is_empty() {
                                    let hit = entry.message.to_ascii_lowercase().contains(&q)
                                        || entry.code.to_ascii_lowercase().contains(&q)
                                        || entry.module.to_ascii_lowercase().contains(&q)
                                        || entry
                                            .detail
                                            .as_deref()
                                            .map(|d| d.to_ascii_lowercase().contains(&q))
                                            .unwrap_or(false);
                                    if !hit {
                                        continue;
                                    }
                                }
                                shown += 1;
                                let lvl_col = match entry.level.as_str() {
                                    "error" => tp.semantic_err,
                                    "warn" => tp.semantic_warn,
                                    _ => tp.semantic_info,
                                };
                                let expanded = state.expanded_log_id == Some(entry.id);
                                Frame::NONE
                                    .fill(palette::mix_color(
                                        tp.surface_2,
                                        lvl_col,
                                        if entry.level == "error" { 0.11 } else { 0.04 },
                                        200,
                                    ))
                                    .stroke(Stroke::new(0.7_f32, palette::with_alpha(lvl_col, 95)))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(mono_meta(
                                                &entry.ts,
                                                type_scale::MICRO,
                                                tp.text_muted,
                                            ));
                                            semantic_chip(
                                                ui,
                                                &tp,
                                                &entry.level.to_ascii_uppercase(),
                                                lvl_col,
                                                entry.level == "error",
                                            );
                                            semantic_chip(
                                                ui,
                                                &tp,
                                                &entry.module,
                                                tp.accent_secondary,
                                                false,
                                            );
                                            if !entry.code.is_empty() {
                                                semantic_chip(
                                                    ui,
                                                    &tp,
                                                    &entry.code,
                                                    tp.accent_primary,
                                                    false,
                                                );
                                            }
                                            if entry.detail.is_some()
                                                && action_pill_button(
                                                    ui,
                                                    None,
                                                    if expanded {
                                                        "收起详情"
                                                    } else {
                                                        "溯源详情"
                                                    },
                                                    lvl_col,
                                                    expanded,
                                                    ctx_info.elapsed,
                                                )
                                                .clicked()
                                            {
                                                toggle_expand = Some(entry.id);
                                            }
                                        });
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(&entry.message)
                                                .size(scaled_px(type_scale::CAPTION))
                                                .color(tp.text_primary),
                                        );
                                        if expanded {
                                            if let Some(ref detail) = entry.detail {
                                                ui.add_space(4.0);
                                                ui.label(mono_meta(
                                                    detail,
                                                    type_scale::MICRO,
                                                    tp.code_text,
                                                ));
                                            }
                                        }
                                    });
                                ui.add_space(5.0);
                            }
                            if let Some(tid) = toggle_expand {
                                state.expanded_log_id = if state.expanded_log_id == Some(tid) {
                                    None
                                } else {
                                    Some(tid)
                                };
                            }
                            if shown == 0 {
                                ui.label(mono_meta(
                                    "暂无符合当前级别/模块/关键词条件的运行日志",
                                    type_scale::CAPTION,
                                    tp.text_muted,
                                ));
                            }
                        } else {
                            let filtered: Vec<&String> = state
                                .runtime_logs
                                .iter()
                                .filter(|line| {
                                    state.log_level.matches(line)
                                        && (q.is_empty() || line.to_ascii_lowercase().contains(&q))
                                })
                                .collect();
                            if filtered.is_empty() {
                                ui.label(mono_meta(
                                    "暂无符合筛选条件的脱敏运行日志",
                                    type_scale::CAPTION,
                                    tp.text_muted,
                                ));
                            } else {
                                for line in filtered {
                                    let col = if LogLevelFilter::Error.matches(line) {
                                        tp.semantic_err
                                    } else if LogLevelFilter::Warn.matches(line) {
                                        tp.semantic_warn
                                    } else {
                                        tp.code_text
                                    };
                                    ui.label(mono_meta(line, type_scale::MICRO, col));
                                }
                            }
                        }
                    });
            });
    });

    ui.add_space(12.0);

    // 近期 SQLite 聊天流水
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "近期 QQ 聊天流水 (SQLite 账本)",
            "仅展示最近记录，凭据已脱敏",
        );
        if state.chat_logs.is_empty() {
            ui.label(
                RichText::new("暂无聊天流水记录")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_muted),
            );
        } else {
            for row in state.chat_logs.iter().take(20) {
                ui.horizontal_wrapped(|ui| {
                    semantic_chip(ui, &tp, &row.chat_id, tp.accent_primary, false);
                    ui.label(bold_text(
                        &row.sender_name,
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.label(
                        RichText::new(&row.content)
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.text_secondary),
                    );
                });
                ui.add_space(3.0);
            }
        }
    });

    action
}

/// 组 6-2：安全红线状态与脱敏配置一键备份。
pub fn render_security_backup(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::SecurityBackup, ctx_info.elapsed);

    // 安全红线核验卡
    studio_card(ui, &tp, Some(tp.semantic_ok), true, |ui| {
        card_heading(
            ui,
            &tp,
            "安全红线与零密钥泄露防线",
            "全部控制面与日志输出在编译期与运行时双层脱敏，任何凭据永不回显前端",
        );

        let checks = [
            (
                "PublicAurabotConfig 编译期脱敏",
                "所有 Token / ApiKey / Cookie 字段已从对外结构体物理移除",
            ),
            (
                "Core Outbox 闸门防旁路",
                "EgressMode::Off 时严禁任何直连发送，仅允许白名单 3 发送 + 19 act",
            ),
            (
                "社交零本机执行隔离",
                "群聊与非主人私聊强制走社交只读隔离通道，ECHO 召回强制 track=false 且返回脱敏",
            ),
            (
                "受控头衔乒乓链斩断",
                "单人 + 整群双冷却锁，出站剥除 <at:QQ> / At / Reply 段并清追聊窗口",
            ),
            (
                "默认安全待命启动",
                "微内核默认 standby 不抢占 Core WS，严格尊重 AURABOT_NO_CONNECT=1",
            ),
        ];

        for (title, desc) in checks {
            ui.horizontal_wrapped(|ui| {
                semantic_chip(ui, &tp, "已生效", tp.semantic_ok, true);
                ui.label(bold_text(title, type_scale::CAPTION, tp.text_primary));
                ui.label(
                    RichText::new(desc)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            });
            ui.add_space(5.0);
        }
    });

    ui.add_space(12.0);

    // 可配置安全护栏卡片
    studio_card(ui, &tp, Some(tp.semantic_warn), false, |ui| {
        card_heading(
            ui,
            &tp,
            "运行时安全策略与危险操作门禁",
            "控制高危终端命令二次确认、SSRF 防护级别与管理接口访问边界",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.security.danger_confirm,
                "高危终端命令执行前私聊二次确认",
                tp.semantic_ok,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.security.panel_remote_access,
                "允许非本机回环访问管理接口（慎开）",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "SSRF 外网请求校验模式",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            for (id, lbl) in [
                ("strict", "严格模式 (阻止内网地址)"),
                ("balanced", "平衡模式"),
            ] {
                let sel = state.draft_config.security.ssrf_mode == id;
                if action_pill_button(ui, None, lbl, tp.semantic_ok, sel, ctx_info.elapsed)
                    .clicked()
                    && !sel
                {
                    state.draft_config.security.ssrf_mode = id.to_string();
                    state.mark_dirty();
                }
            }
        });
    });

    ui.add_space(12.0);

    // 一键备份导出卡
    studio_card(ui, &tp, Some(tp.accent_primary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "配置、人格与用量账本一键脱敏备份",
            "导出 JSON 快照包含脱敏配置、人格列表、联系档案与用量汇总，可直接安全分享或归档",
        );

        if action_pill_button(
            ui,
            Some(IconKind::InkLedger),
            if state.backup_busy {
                "正在导出快照..."
            } else {
                "导出脱敏配置备份"
            },
            tp.accent_primary,
            true,
            ctx_info.elapsed,
        )
        .clicked()
        {
            action = Some(AurabotStudioAction::ExportBackup);
        }

        if let Some(ref preview) = state.last_backup_preview {
            ui.add_space(10.0);
            Frame::NONE
                .fill(tp.code_bg)
                .stroke(Stroke::new(0.8_f32, tp.hairline))
                .corner_radius(CornerRadius::same(tp.chip_radius()))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("ab_backup_preview_scroll")
                        .max_height(200.0)
                        .show(ui, |ui| {
                            ui.label(mono_meta(preview, type_scale::MICRO, tp.code_text));
                        });
                });
        }
    });

    action
}
