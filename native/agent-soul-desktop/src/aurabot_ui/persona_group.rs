//! 组 2 视图：`人格工坊`、`群聊与头衔防护`、`权限与命令`。

use crate::aurabot_ui::overview::{card_heading, section_banner, semantic_chip, studio_card};
use crate::aurabot_ui::state::{
    AurabotContextInfo, AurabotSection, AurabotStudioAction, AurabotStudioState,
};
use crate::aurabot_ui::wizard::render_qq_identity_editor;
use crate::theme::{active_palette, palette, scaled_px, type_scale, ThemePalette};
use crate::theme_center::themed_range_slider;
use crate::ui_kit::{action_pill_button, bold_text, mono_meta, toggle_pill_switch, IconKind};
use egui::{vec2, RichText, Ui};
use serde_json::json;

/// 「人格与群聊」组内轻量快捷切换条（方便从左侧「快速上手 -> 人格与群聊」一键直达 3 个关联子页）。
fn render_persona_group_subnav(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut AurabotStudioState,
    elapsed: f32,
) {
    ui.horizontal_wrapped(|ui| {
        for (sec, lbl) in [
            (AurabotSection::Personas, "人格工坊"),
            (AurabotSection::GroupTitleFilter, "群聊与头衔防护"),
            (AurabotSection::AccessCommands, "权限与 QQ 白名单"),
        ] {
            let active = state.active_section == sec;
            if action_pill_button(
                ui,
                Some(sec.icon()),
                lbl,
                tp.accent_highlight,
                active,
                elapsed,
            )
            .clicked()
            {
                state.active_section = sec;
            }
        }
    });
    ui.add_space(8.0);
}

/// 组 2-1：人格工坊（多节人设编辑器 + 草稿保护 + ECHO 记忆规则提示）。
pub fn render_personas(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::Personas, ctx_info.elapsed);
    render_persona_group_subnav(ui, &tp, state, ctx_info.elapsed);

    // ECHO 记忆与画图规则自动注入说明
    studio_card(ui, &tp, Some(tp.accent_highlight), false, |ui| {
        ui.horizontal_wrapped(|ui| {
            semantic_chip(ui, &tp, "ECHO 只读召回已联动", tp.semantic_ok, false);
            semantic_chip(
                ui,
                &tp,
                "禁止 Markdown 规则自动注入",
                tp.accent_primary,
                false,
            );
            semantic_chip(ui, &tp, "自画前先查外貌档案", tp.accent_secondary, false);
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "运行时会自动在人设正文后追加 QQ 输出规范、群生图冷却提示以及只读 ECHO 记忆指引（soul_echo_graph / soul_echo_search / soul_echo_open），无需手写到人格卡里。",
            )
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
        );
    });

    ui.add_space(12.0);

    // 人设切换条
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "人格卡列表",
            "点击切换编辑，绿色胶囊为当前线上激活人格",
        );
        let current_id = state.draft_config.persona.current.clone();
        let ids: Vec<(String, String, usize)> = state
            .personas
            .iter()
            .map(|p| (p.id.clone(), p.name.clone(), p.chars))
            .collect();

        let mut name_counts = std::collections::HashMap::<String, usize>::new();
        for (_, name, _) in &ids {
            *name_counts.entry(name.clone()).or_insert(0) += 1;
        }

        ui.horizontal_wrapped(|ui| {
            for (id, name, chars) in ids {
                let selected = state.selected_persona_id == id;
                let dup_name = name_counts.get(&name).copied().unwrap_or(0) > 1;
                let display_name = if dup_name {
                    format!("{name} [{id}]")
                } else {
                    name
                };
                let active_lbl = if id == current_id {
                    format!("{display_name} · 激活 ({chars}字)")
                } else {
                    format!("{display_name} ({chars}字)")
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Butterfly),
                    &active_lbl,
                    if id == current_id {
                        tp.semantic_ok
                    } else {
                        tp.accent_highlight
                    },
                    selected,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    state.select_persona(&id);
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "新建空白人格",
                tp.accent_secondary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                state.selected_persona_id.clear();
                state.persona_draft_id = "custom_persona".to_string();
                state.persona_draft_name = "新角色".to_string();
                state.persona_draft_tags = "自定义".to_string();
                state.persona_draft_body.clear();
                state.persona_dirty = true;
            }
        });
    });

    ui.add_space(12.0);

    // 多节人设编辑器
    studio_card(ui, &tp, Some(tp.accent_primary), true, |ui| {
        ui.horizontal(|ui| {
            ui.label(bold_text(
                "人格卡正文编辑器",
                type_scale::SUBTITLE,
                tp.text_primary,
            ));
            if state.persona_dirty {
                ui.add_space(8.0);
                semantic_chip(ui, &tp, "草稿未保存", tp.semantic_warn, false);
            }
        });
        ui.add_space(8.0);

        egui::Grid::new("ab_persona_meta_grid")
            .num_columns(2)
            .spacing(vec2(12.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text("人格 ID", type_scale::CAPTION, tp.text_secondary));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.persona_draft_id)
                            .desired_width(220.0)
                            .hint_text("仅英文字母/数字/-/_"),
                    )
                    .changed()
                {
                    state.persona_dirty = true;
                }
                ui.end_row();

                ui.label(bold_text(
                    "展示名称",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.persona_draft_name)
                            .desired_width(220.0),
                    )
                    .changed()
                {
                    state.persona_dirty = true;
                }
                ui.end_row();

                ui.label(bold_text(
                    "标签 (逗号分隔)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.persona_draft_tags)
                            .desired_width(320.0),
                    )
                    .changed()
                {
                    state.persona_dirty = true;
                }
                ui.end_row();
            });

        ui.add_space(8.0);
        if ui
            .add(
                egui::TextEdit::multiline(&mut state.persona_draft_body)
                    .desired_rows(10)
                    .desired_width(f32::INFINITY)
                    .hint_text("写下角色性格、说话习惯与边界..."),
            )
            .changed()
        {
            state.persona_dirty = true;
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            let char_count = state.persona_draft_body.chars().count();
            ui.label(mono_meta(
                format!("字符数: {char_count}"),
                type_scale::CAPTION,
                tp.text_muted,
            ));
            ui.add_space(12.0);
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                "保存人格卡",
                tp.accent_primary,
                true,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let tags: Vec<String> = state
                    .persona_draft_tags
                    .split(|c| c == ',' || c == '，')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                action = Some(AurabotStudioAction::SavePersona {
                    id: state.persona_draft_id.trim().to_string(),
                    name: state.persona_draft_name.trim().to_string(),
                    tags,
                    body: state.persona_draft_body.clone(),
                    activate: false,
                });
                state.persona_dirty = false;
            }
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "保存并设为当前激活人格",
                tp.semantic_ok,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let tags: Vec<String> = state
                    .persona_draft_tags
                    .split(|c| c == ',' || c == '，')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                state.draft_config.persona.current = state.persona_draft_id.trim().to_string();
                action = Some(AurabotStudioAction::SavePersona {
                    id: state.persona_draft_id.trim().to_string(),
                    name: state.persona_draft_name.trim().to_string(),
                    tags,
                    body: state.persona_draft_body.clone(),
                    activate: true,
                });
                state.persona_dirty = false;
            }
        });
    });

    ui.add_space(12.0);

    // 记忆召回与每日定时整理
    studio_card(ui, &tp, Some(tp.semantic_info), false, |ui| {
        card_heading(
            ui,
            &tp,
            "长期记忆召回与每日定时整理",
            "控制每轮聊天自动检索的长期记忆条数，以及每日定时将聊天流水整理入库",
        );
        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.memory.enabled,
                "启用长期记忆系统",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.memory.daily_consolidate,
                "每日定时自动整理记忆",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });
        ui.add_space(8.0);
        egui::Grid::new("ab_persona_memory_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "单轮召回条数",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut rc = state.draft_config.memory.recall_count as f32;
                let rc_txt = format!("{:.0} 条", rc);
                if themed_range_slider(ui, &tp, &mut rc, 0.0, 20.0, 1.0, &rc_txt, tp.semantic_info)
                {
                    state.draft_config.memory.recall_count = rc.round() as u32;
                    state.mark_dirty();
                }
                ui.end_row();
            });
    });

    action
}

/// 组 2-2：群聊与鱼头衔双冷却防护面板。
pub fn render_group_title_filter(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::GroupTitleFilter, ctx_info.elapsed);
    render_persona_group_subnav(ui, &tp, state, ctx_info.elapsed);

    // 卡片 A：鱼头衔双冷却锁（防多 AI 车轮战互刷 + 乒乓链斩断）
    studio_card(ui, &tp, Some(tp.accent_highlight), true, |ui| {
        card_heading(
            ui,
            &tp,
            "受控头衔防护（鱼头衔双冷却锁 & 乒乓链斩断）",
            "命中指定专属头衔的成员日常说话、引用、@全体与戳一戳一律无视；明确 @ 本人时受单人+整群双冷却锁控制，出站自动剥除反 @ 与引用",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.title_filter.enabled,
                "启用头衔过滤",
                tp.accent_highlight,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.title_filter.all_allowed_groups,
                "自动覆盖全部白名单群 (allAllowedGroups)",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.title_filter.allow_at,
                "允许显式 @ 本人带冷却放行 (allowAt)",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);
        egui::Grid::new("ab_title_filter_grid")
            .num_columns(2)
            .spacing(vec2(16.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "受控头衔词",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.title_filter.title)
                            .desired_width(180.0)
                            .hint_text("例如：鱼 / 大肥鱼"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "单人冷却 (atCooldownSec)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal(|ui| {
                    let mut v = state.draft_config.title_filter.at_cooldown_sec as f32;
                    let txt = format!("{:.0} 秒", v);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut v,
                        10.0,
                        3600.0,
                        10.0,
                        &txt,
                        tp.accent_highlight,
                    ) {
                        state.draft_config.title_filter.at_cooldown_sec = v.round() as u64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "整群冷却 (groupAtCooldownSec)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal(|ui| {
                    let mut v = state.draft_config.title_filter.group_at_cooldown_sec as f32;
                    let txt = format!("{:.0} 秒", v);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut v,
                        10.0,
                        3600.0,
                        10.0,
                        &txt,
                        tp.accent_highlight,
                    ) {
                        state.draft_config.title_filter.group_at_cooldown_sec = v.round() as u64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "生效监控统计",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    semantic_chip(
                        ui,
                        &tp,
                        &format!("累计拦截 {}", state.status.title_filter_stats.blocked),
                        tp.semantic_warn,
                        false,
                    );
                    semantic_chip(
                        ui,
                        &tp,
                        &format!("@ 放行 {}", state.status.title_filter_stats.allowed_at),
                        tp.semantic_ok,
                        false,
                    );
                    semantic_chip(
                        ui,
                        &tp,
                        &format!(
                            "缓存命中池 {}",
                            state.status.title_filter_stats.cached_entries
                        ),
                        tp.semantic_info,
                        false,
                    );
                });
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "附加指定生效群",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.new_title_group)
                    .desired_width(150.0)
                    .hint_text("输入群号"),
            );
            if action_pill_button(
                ui,
                None,
                "添加群",
                tp.accent_highlight,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let gid: String = state
                    .new_title_group
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                if !gid.is_empty() && !state.draft_config.title_filter.groups.contains(&gid) {
                    state.draft_config.title_filter.groups.push(gid);
                    state.new_title_group.clear();
                    state.mark_dirty();
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                "立即单独应用头衔规则",
                tp.accent_highlight,
                true,
                ctx_info.elapsed,
            )
            .clicked()
            {
                if let Ok(val) = serde_json::to_value(&state.draft_config.title_filter) {
                    action = Some(AurabotStudioAction::SaveTitleFilter(val));
                }
            }
        });

        if !state.draft_config.title_filter.groups.is_empty() {
            ui.add_space(6.0);
            let mut remove_idx = None;
            ui.horizontal_wrapped(|ui| {
                for (i, g) in state.draft_config.title_filter.groups.iter().enumerate() {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        g,
                        tp.text_secondary,
                        false,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        remove_idx = Some(i);
                    }
                }
            });
            if let Some(i) = remove_idx {
                if i < state.draft_config.title_filter.groups.len() {
                    state.draft_config.title_filter.groups.remove(i);
                    state.mark_dirty();
                }
            }
        }
    });

    ui.add_space(12.0);

    // 卡片 B：群聊防刷屏、跨天静默窗口与 engageSec
    studio_card(ui, &tp, Some(tp.accent_primary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "群聊节奏、静默时段与追聊开关",
            "engageSec 设为 0 时彻底关闭免冷却连续追聊，只保留被 @ / 引用必回与高相关度低频插话",
        );

        egui::Grid::new("ab_group_policy_grid")
            .num_columns(2)
            .spacing(vec2(16.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "追聊保持 (engageSec)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal(|ui| {
                    let mut v = state.draft_config.group.engage_sec as f32;
                    let txt = format!("{:.0} 秒", v);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut v,
                        0.0,
                        600.0,
                        10.0,
                        &txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.group.engage_sec = v.round() as u64;
                        state.mark_dirty();
                    }
                    if state.draft_config.group.engage_sec == 0 {
                        semantic_chip(ui, &tp, "已关闭免冷却追聊", tp.semantic_ok, false);
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "基础插话概率",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut ch = state.draft_config.group.interject_chance as f32;
                let ch_txt = format!("{ch:.2}");
                if themed_range_slider(ui, &tp, &mut ch, 0.0, 1.0, 0.02, &ch_txt, tp.accent_primary)
                {
                    state.draft_config.group.interject_chance = ch as f64;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "最低话题相关度",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut rel = state.draft_config.group.min_relevance as f32;
                let rel_txt = format!("{rel:.2}");
                if themed_range_slider(
                    ui,
                    &tp,
                    &mut rel,
                    0.0,
                    1.0,
                    0.02,
                    &rel_txt,
                    tp.accent_primary,
                ) {
                    state.draft_config.group.min_relevance = rel as f64;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "插话冷却 / 小时上限",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut cd = state.draft_config.group.cooldown_sec as f32;
                    let cd_txt = format!("{:.0} 秒", cd);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut cd,
                        0.0,
                        3600.0,
                        10.0,
                        &cd_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.group.cooldown_sec = cd.round() as u64;
                        state.mark_dirty();
                    }
                    let mut mph = state.draft_config.group.max_per_hour as f32;
                    let mph_txt = format!("{:.0} 次/时", mph);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mph,
                        0.0,
                        60.0,
                        1.0,
                        &mph_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.group.max_per_hour = mph.round() as u32;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "静默时段 [起, 止) 小时",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut h0 = state.draft_config.group.quiet_hours[0] as f32;
                    let h0_txt = format!("起 {:.0}点", h0);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut h0,
                        0.0,
                        23.0,
                        1.0,
                        &h0_txt,
                        tp.semantic_info,
                    ) {
                        state.draft_config.group.quiet_hours[0] = h0.round().clamp(0.0, 23.0) as u8;
                        state.mark_dirty();
                    }
                    let mut h1 = state.draft_config.group.quiet_hours[1] as f32;
                    let h1_txt = format!("止 {:.0}点", h1);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut h1,
                        0.0,
                        23.0,
                        1.0,
                        &h1_txt,
                        tp.semantic_info,
                    ) {
                        state.draft_config.group.quiet_hours[1] = h1.round().clamp(0.0, 23.0) as u8;
                        state.mark_dirty();
                    }
                    if state.draft_config.group.quiet_hours[0]
                        > state.draft_config.group.quiet_hours[1]
                    {
                        semantic_chip(ui, &tp, "跨天静默窗口", tp.semantic_info, false);
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "防刷屏刹车 (次 / 窗口)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut bmax = state.draft_config.group.burst_max as f32;
                    let bmax_txt = format!("{:.0} 次", bmax);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut bmax,
                        1.0,
                        50.0,
                        1.0,
                        &bmax_txt,
                        tp.semantic_warn,
                    ) {
                        state.draft_config.group.burst_max = bmax.round() as usize;
                        state.mark_dirty();
                    }
                    let mut bwin = state.draft_config.group.burst_window_sec as f32;
                    let bwin_txt = format!("{:.0} 秒", bwin);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut bwin,
                        10.0,
                        600.0,
                        10.0,
                        &bwin_txt,
                        tp.semantic_warn,
                    ) {
                        state.draft_config.group.burst_window_sec = bwin.round() as u64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "活跃判定 (条数 / 窗口)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut mrm = state.draft_config.group.min_recent_messages as f32;
                    let mrm_txt = format!("至少 {:.0} 条", mrm);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mrm,
                        0.0,
                        30.0,
                        1.0,
                        &mrm_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.group.min_recent_messages = mrm.round() as usize;
                        state.mark_dirty();
                    }
                    let mut awin = state.draft_config.group.active_window_sec as f32;
                    let awin_txt = format!("{:.0} 秒内", awin);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut awin,
                        30.0,
                        1800.0,
                        30.0,
                        &awin_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.group.active_window_sec = awin.round() as u64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();
            });

        ui.add_space(10.0);
        // 唤醒词管理
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "群聊唤醒词",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.new_wake_word)
                    .desired_width(140.0)
                    .hint_text("添加唤醒词"),
            );
            if action_pill_button(ui, None, "添加", tp.accent_primary, false, ctx_info.elapsed)
                .clicked()
            {
                let w = state.new_wake_word.trim().to_string();
                if !w.is_empty() && !state.draft_config.group.wake_words.contains(&w) {
                    state.draft_config.group.wake_words.push(w);
                    state.new_wake_word.clear();
                    state.mark_dirty();
                }
            }
        });
        let mut rm_wake = None;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (i, w) in state.draft_config.group.wake_words.iter().enumerate() {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    w,
                    tp.accent_primary,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    rm_wake = Some(i);
                }
            }
        });
        if let Some(i) = rm_wake {
            if i < state.draft_config.group.wake_words.len() {
                state.draft_config.group.wake_words.remove(i);
                state.mark_dirty();
            }
        }

        ui.add_space(8.0);
        // 兴趣话题词管理
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "兴趣话题词",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.new_interest_word)
                    .desired_width(140.0)
                    .hint_text("添加兴趣词"),
            );
            if action_pill_button(
                ui,
                None,
                "添加",
                tp.accent_secondary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let w = state.new_interest_word.trim().to_string();
                if !w.is_empty() && !state.draft_config.group.interests.contains(&w) {
                    state.draft_config.group.interests.push(w);
                    state.new_interest_word.clear();
                    state.mark_dirty();
                }
            }
        });
        let mut rm_interest = None;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (i, w) in state.draft_config.group.interests.iter().enumerate() {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    w,
                    tp.accent_secondary,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    rm_interest = Some(i);
                }
            }
        });
        if let Some(i) = rm_interest {
            if i < state.draft_config.group.interests.len() {
                state.draft_config.group.interests.remove(i);
                state.mark_dirty();
            }
        }

        ui.add_space(10.0);
        if action_pill_button(
            ui,
            Some(IconKind::Check),
            "立即单独应用群聊策略",
            tp.accent_primary,
            false,
            ctx_info.elapsed,
        )
        .clicked()
        {
            if let Ok(pol) = serde_json::to_value(&state.draft_config.group) {
                action = Some(AurabotStudioAction::SaveGroupPolicy(
                    json!({ "policy": pol }),
                ));
            }
        }
    });

    ui.add_space(10.0);
    studio_card(ui, &tp, Some(tp.accent_warm), false, |ui| {
        card_heading(
            ui,
            &tp,
            "唤醒策略（@ / 回复 / 唤醒词 / 戳一戳）",
            "分别控制各类唤醒方式的开关、成功唤醒后的冷却时间（秒）以及唤醒触发概率",
        );

        let render_wake_row = |ui: &mut Ui,
                                   label: &str,
                                   rule: &mut crate::aurabot_ui::state::WakeTriggerRuleView,
                                   accent: egui::Color32,
                                   dirty: &mut bool| {
            ui.horizontal_wrapped(|ui| {
                if toggle_pill_switch(ui, &mut rule.enabled, label, accent).changed() {
                    *dirty = true;
                }
                ui.add_enabled_ui(rule.enabled, |ui| {
                    let mut cd = rule.cooldown_sec as f32;
                    let cd_txt = if rule.cooldown_sec == 0 {
                        "无冷却".to_string()
                    } else {
                        format!("冷却 {:.0} 秒", cd)
                    };
                    if themed_range_slider(ui, &tp, &mut cd, 0.0, 600.0, 5.0, &cd_txt, tp.accent_primary) {
                        rule.cooldown_sec = cd.round() as u64;
                        *dirty = true;
                    }
                    let mut pct = (rule.chance.clamp(0.0, 1.0) * 100.0) as f32;
                    let pct_txt = format!("概率 {:.0}%", pct);
                    if themed_range_slider(ui, &tp, &mut pct, 0.0, 100.0, 5.0, &pct_txt, tp.accent_warm) {
                        rule.chance = ((pct / 100.0).clamp(0.0, 1.0) as f64 * 100.0).round() / 100.0;
                        *dirty = true;
                    }
                });
            });
            ui.add_space(4.0);
        };

        let mut wake_dirty = false;
        render_wake_row(
            ui,
            "群聊 @ 唤醒",
            &mut state.draft_config.wake_triggers.at,
            tp.accent_primary,
            &mut wake_dirty,
        );
        render_wake_row(
            ui,
            "回复消息唤醒",
            &mut state.draft_config.wake_triggers.reply,
            tp.accent_secondary,
            &mut wake_dirty,
        );
        render_wake_row(
            ui,
            "唤醒词触发",
            &mut state.draft_config.wake_triggers.wake_word,
            tp.semantic_info,
            &mut wake_dirty,
        );
        render_wake_row(
            ui,
            "戳一戳唤醒",
            &mut state.draft_config.wake_triggers.poke,
            tp.accent_warm,
            &mut wake_dirty,
        );
        if wake_dirty {
            state.mark_dirty();
        }
    });

    action
}

/// 组 2-3：权限与命令（白名单群、主人 QQ 与双通道安全隔离标识）。
pub fn render_access_commands(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::AccessCommands, ctx_info.elapsed);
    render_persona_group_subnav(ui, &tp, state, ctx_info.elapsed);

    // 纵深安全隔离矩阵卡
    studio_card(ui, &tp, Some(tp.semantic_ok), true, |ui| {
        card_heading(
            ui,
            &tp,
            "身份权限分层与零本机执行隔离",
            "核心安全硬锁：按通道严格划分工具集，陌生人与群聊会话在工具层即物理阻断本机执行能力",
        );

        let cols = if ui.available_width() >= 680.0 { 2 } else { 1 };
        let cell_w = if cols == 2 {
            (ui.available_width() - 12.0) * 0.5
        } else {
            ui.available_width()
        };

        egui::Grid::new("ab_isolation_matrix")
            .num_columns(cols)
            .spacing(vec2(12.0, 10.0))
            .show(ui, |ui| {
                let cell_layout = egui::Layout::top_down(egui::Align::Min);
                ui.allocate_ui_with_layout(vec2(cell_w, 0.0), cell_layout, |ui| {
                    egui::Frame::NONE
                        .fill(palette::mix_color(tp.surface_2, tp.accent_primary, 0.10, 220))
                        .corner_radius(egui::CornerRadius::same(tp.chip_radius()))
                        .inner_margin(egui::Margin::same(12))
                        .show(ui, |ui| {
                            semantic_chip(ui, &tp, "主人私聊全权通道", tp.accent_primary, true);
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("仅认主人 QQ 私聊；允许调用本机工具、文件与全套 ECHO 记忆，生图与群管永免冷却。")
                                    .size(scaled_px(type_scale::CAPTION))
                                    .color(tp.text_primary),
                            );
                        });
                });
                if cols == 1 {
                    ui.end_row();
                }
                ui.allocate_ui_with_layout(vec2(cell_w, 0.0), cell_layout, |ui| {
                    egui::Frame::NONE
                        .fill(palette::mix_color(tp.surface_2, tp.semantic_ok, 0.10, 220))
                        .corner_radius(egui::CornerRadius::same(tp.chip_radius()))
                        .inner_margin(egui::Margin::same(12))
                        .show(ui, |ui| {
                            semantic_chip(ui, &tp, "社交零本机执行隔离通道", tp.semantic_ok, true);
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("所有群聊与非主人私聊强制走此档位：严禁 run_shell / 文件读写 / 账本写入，仅开放只读 ECHO 召回（强制 track=false 且返回脱敏）。")
                                    .size(scaled_px(type_scale::CAPTION))
                                    .color(tp.text_primary),
                            );
                        });
                });
                ui.end_row();
            });
    });

    ui.add_space(12.0);

    // 主人 QQ 与白名单群管理
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "主人账号与白名单会话",
            "主人永远可私聊；群聊仅对白名单内群号生效",
        );

        if let Some(a) =
            render_qq_identity_editor(ui, &tp, state, ctx_info, "ab_access_owner_grid", true)
        {
            action = Some(a);
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "白名单群号",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.new_allowed_group)
                    .desired_width(160.0)
                    .hint_text("输入群号"),
            );
            if action_pill_button(
                ui,
                None,
                "加入群白名单",
                tp.accent_primary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let gid: String = state
                    .new_allowed_group
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                if !gid.is_empty() && !state.draft_config.allow.groups.contains(&gid) {
                    state.draft_config.allow.groups.push(gid);
                    state.new_allowed_group.clear();
                    state.mark_dirty();
                }
            }
        });

        let mut rm_group = None;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if state.draft_config.allow.groups.is_empty() {
                ui.label(
                    RichText::new("当前群白名单为空")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
            } else {
                for (i, gid) in state.draft_config.allow.groups.iter().enumerate() {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        gid,
                        tp.accent_primary,
                        false,
                        ctx_info.elapsed,
                    )
                    .clicked()
                    {
                        rm_group = Some(i);
                    }
                }
            }
        });
        if let Some(i) = rm_group {
            if i < state.draft_config.allow.groups.len() {
                state.draft_config.allow.groups.remove(i);
                state.mark_dirty();
            }
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "白名单私聊",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.new_allowed_private)
                    .desired_width(160.0)
                    .hint_text("输入好友 QQ"),
            );
            if action_pill_button(
                ui,
                None,
                "加入私聊白名单",
                tp.accent_secondary,
                false,
                ctx_info.elapsed,
            )
            .clicked()
            {
                let uid: String = state
                    .new_allowed_private
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                if !uid.is_empty() && !state.draft_config.allow.private.contains(&uid) {
                    state.draft_config.allow.private.push(uid);
                    state.new_allowed_private.clear();
                    state.mark_dirty();
                }
            }
        });

        let mut rm_priv = None;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (i, uid) in state.draft_config.allow.private.iter().enumerate() {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    uid,
                    tp.accent_secondary,
                    false,
                    ctx_info.elapsed,
                )
                .clicked()
                {
                    rm_priv = Some(i);
                }
            }
        });
        if let Some(i) = rm_priv {
            if i < state.draft_config.allow.private.len() {
                state.draft_config.allow.private.remove(i);
                state.mark_dirty();
            }
        }
    });

    ui.add_space(12.0);

    // 授权审批、长任务、转发与外部桥接联动
    studio_card(ui, &tp, Some(tp.accent_secondary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "授权审批、长任务与外部联动桥接",
            "控制主人私聊审批通知、合并转发展开以及跨会话工具/HTTP 外部联动开关",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.long_tasks,
                "长任务模式 (挂载定时/作业工具)",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.approval_notify,
                "工具授权推送到主人私聊",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.approval_via_qq,
                "允许在 QQ 回复「确认」批准",
                tp.semantic_ok,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.subagent_background,
                "允许后台定时任务派子智能体",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.forward.expand_early,
                "合并转发入站即展开",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.forward.expand_history,
                "合并转发进上下文前补展开",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bridge.dsh_tools,
                "开放跨会话工具联动 (bridge.dshTools)",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bridge.http,
                "开放外部 HTTP 桥接接口",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        egui::Grid::new("ab_access_bridge_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "审批等待超时",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut at = state.draft_config.approval_timeout_sec as f32;
                let at_txt = format!("{:.0} 秒", at);
                if themed_range_slider(
                    ui,
                    &tp,
                    &mut at,
                    30.0,
                    1800.0,
                    30.0,
                    &at_txt,
                    tp.semantic_info,
                ) {
                    state.draft_config.approval_timeout_sec = at.round() as u64;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "外部桥接发送范围",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [("whitelist", "白名单人和群"), ("owner", "仅限主人")]
                    {
                        let sel = state.draft_config.bridge.allow_targets == id;
                        if action_pill_button(
                            ui,
                            None,
                            lbl,
                            tp.accent_secondary,
                            sel,
                            ctx_info.elapsed,
                        )
                        .clicked()
                            && !sel
                        {
                            state.draft_config.bridge.allow_targets = id.to_string();
                            state.mark_dirty();
                        }
                    }
                    semantic_chip(
                        ui,
                        &tp,
                        if state.draft_config.bridge.token_set {
                            "桥接 Token 已生成"
                        } else {
                            "桥接 Token 未生成"
                        },
                        if state.draft_config.bridge.token_set {
                            tp.semantic_ok
                        } else {
                            tp.text_muted
                        },
                        false,
                    );
                });
                ui.end_row();
            });
    });

    ui.add_space(12.0);

    // 改资料与跨平台操作细粒度权限矩阵
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "改资料与跨平台操作权限矩阵",
            "点击胶囊在「仅主人 (owner)」「关闭 (off)」「所有人 (all)」之间循环切换",
        );
        let perm_items = [
            ("qqNickname", "改 QQ 昵称"),
            ("qqSignature", "改 QQ 签名"),
            ("qqAvatar", "换 QQ 头像"),
            ("qqFriendRequest", "处理好友申请"),
            ("whitelist", "改白名单"),
            ("biliSign", "改 B 站签名"),
            ("biliComment", "B 站发评论"),
            ("douyinBrowse", "刷抖音"),
            ("douyinLike", "抖音点赞"),
            ("douyinComment", "抖音评论"),
        ];
        ui.horizontal_wrapped(|ui| {
            for (key, label) in perm_items {
                let cur = state
                    .draft_config
                    .profile_perms
                    .get(key)
                    .map(|s| s.as_str())
                    .unwrap_or("owner");
                let (zh, col) = match cur {
                    "all" => ("所有人", tp.semantic_warn),
                    "off" => ("关闭", tp.text_muted),
                    _ => ("仅主人", tp.semantic_ok),
                };
                let btn_txt = format!("{label}: {zh}");
                if action_pill_button(ui, None, &btn_txt, col, cur != "off", ctx_info.elapsed)
                    .clicked()
                {
                    let next = match cur {
                        "owner" => "off",
                        "off" => "all",
                        _ => "owner",
                    };
                    state
                        .draft_config
                        .profile_perms
                        .insert(key.to_string(), next.to_string());
                    state.mark_dirty();
                }
            }
        });
    });

    action
}
