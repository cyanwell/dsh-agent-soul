//! 组 3 视图（`对话与识图模型`、`语音与 ASR`、`表情包与生图画廊`）
//! 与组 4 视图（`空间与互动`、`主动搭话与心情`、`B站与翻唱`）。

use crate::aurabot_ui::overview::{card_heading, section_banner, semantic_chip, studio_card};
use crate::aurabot_ui::state::{
    AurabotContextInfo, AurabotSection, AurabotStudioAction, AurabotStudioState,
};
use crate::theme::{active_palette, palette, scaled_px, type_scale};
use crate::theme_center::themed_range_slider;
use crate::ui_kit::{action_pill_button, bold_text, mono_meta, toggle_pill_switch, IconKind};
use egui::{vec2, RichText, Ui};

/// 组 3-1：对话与识图模型、会话压缩线、DeepSeek 峰谷省钱与连发合并。
pub fn render_models_vision(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();

    section_banner(ui, &tp, AurabotSection::ModelsVision, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.accent_secondary), true, |ui| {
        card_heading(
            ui,
            &tp,
            "主对话模型与独立识图槽位",
            "留空将跟随 AgentSoul 主运行时默认模型；支持单独指定低成本多模态视觉模型用于看图与表情起名",
        );

        egui::Grid::new("ab_model_vision_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text("主模型 Provider", type_scale::CAPTION, tp.text_secondary));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.model.provider)
                            .desired_width(240.0)
                            .hint_text("留空跟随宿主默认"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("主模型 ID", type_scale::CAPTION, tp.text_secondary));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.model.model)
                            .desired_width(240.0)
                            .hint_text("如 deepseek-chat / gemini-2.5-pro"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("视觉能力声明", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    for (v, lbl) in [("auto", "自动检测"), ("on", "强制开启看图"), ("off", "纯文本")] {
                        let sel = state.draft_config.model.vision == v;
                        if action_pill_button(ui, None, lbl, tp.accent_secondary, sel, ctx_info.elapsed)
                            .clicked()
                            && !sel
                        {
                            state.draft_config.model.vision = v.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text("独立识图模型", type_scale::CAPTION, tp.text_secondary));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.vision_model.model)
                            .desired_width(240.0)
                            .hint_text("可选：独立低价视觉模型 ID"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("会话压缩水位线", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    let mut pct = (state.draft_config.compaction_threshold * 100.0).round() as f32;
                    let readout = format!("{pct:.0}%");
                    if themed_range_slider(ui, &tp, &mut pct, 30.0, 98.0, 1.0, &readout, tp.accent_secondary) {
                        state.draft_config.compaction_threshold = (pct as f64) / 100.0;
                        state.mark_dirty();
                    }
                    semantic_chip(
                        ui,
                        &tp,
                        &format!("阈值 {:.0}%", state.draft_config.compaction_threshold * 100.0),
                        tp.semantic_info,
                        false,
                    );
                });
                ui.end_row();
            });

        ui.add_space(8.0);
        if toggle_pill_switch(
            ui,
            &mut state.draft_config.deepseek_offpeak_saver,
            "DeepSeek 峰谷省钱模式（夜间优惠时段优先处理整理/摘要任务）",
            tp.semantic_ok,
        )
        .changed()
        {
            state.mark_dirty();
        }
    });

    ui.add_space(12.0);

    // 连发防抖合并配置
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "连发防抖消息合并窗口",
            "对方一口气连发多条时等待停顿再合并为一回合处理，防止刷屏打断",
        );

        if toggle_pill_switch(
            ui,
            &mut state.draft_config.merge.enabled,
            "启用连发防抖合并",
            tp.accent_primary,
        )
        .changed()
        {
            state.mark_dirty();
        }

        ui.add_space(8.0);
        egui::Grid::new("ab_merge_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text("私聊停顿 / 最长等待", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal_wrapped(|ui| {
                    let mut w = state.draft_config.merge.wait_sec as f32;
                    let w_txt = format!("停顿 {w:.1}s");
                    if themed_range_slider(ui, &tp, &mut w, 0.0, 30.0, 0.5, &w_txt, tp.accent_primary) {
                        state.draft_config.merge.wait_sec = w as f64;
                        state.draft_config.merge.max_sec =
                            state.draft_config.merge.max_sec.max(w as f64);
                        state.mark_dirty();
                    }
                    let mut m = state.draft_config.merge.max_sec as f32;
                    let m_txt = format!("最长 {m:.1}s");
                    if themed_range_slider(ui, &tp, &mut m, 0.0, 60.0, 0.5, &m_txt, tp.accent_secondary) {
                        state.draft_config.merge.max_sec =
                            (m as f64).max(state.draft_config.merge.wait_sec);
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text("群聊停顿 / 最长等待", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal_wrapped(|ui| {
                    let mut gw = state.draft_config.merge.group_wait_sec as f32;
                    let gw_txt = format!("停顿 {gw:.1}s");
                    if themed_range_slider(ui, &tp, &mut gw, 0.0, 60.0, 0.5, &gw_txt, tp.accent_primary) {
                        state.draft_config.merge.group_wait_sec = gw as f64;
                        state.draft_config.merge.group_max_sec =
                            state.draft_config.merge.group_max_sec.max(gw as f64);
                        state.mark_dirty();
                    }
                    let mut gm = state.draft_config.merge.group_max_sec as f32;
                    let gm_txt = format!("最长 {gm:.1}s");
                    if themed_range_slider(ui, &tp, &mut gm, 0.0, 120.0, 1.0, &gm_txt, tp.accent_secondary) {
                        state.draft_config.merge.group_max_sec =
                            (gm as f64).max(state.draft_config.merge.group_wait_sec);
                        state.mark_dirty();
                    }
                });
                ui.end_row();
            });
    });

    None
}

/// 组 3-2：语音与 ASR（7 大 TTS 引擎 + 云端 ASR + TTS 前剥离裸 `@` 保留邮箱说明）。
pub fn render_voice_asr(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();

    section_banner(ui, &tp, AurabotSection::VoiceAsr, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.accent_secondary), true, |ui| {
        card_heading(
            ui,
            &tp,
            "TTS 语音合成引擎与朗读策略",
            "发语音前由出站清洗器自动剥离裸 @ 提及符号，同时完整保留邮箱地址中的 @",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.voice.enabled,
                "启用语音回复",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.voice.asr,
                "启用语音转文字 (ASR)",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);
        ui.label(bold_text("合成引擎", type_scale::CAPTION, tp.text_secondary));
        ui.add_space(4.0);
        let engines = [
            ("edge", "Edge TTS"),
            ("windows", "Windows 语音"),
            ("cosyvoice", "CosyVoice"),
            ("gptsovits", "GPT-SoVITS"),
            ("volcano", "火山豆包"),
            ("breeze", "Breeze"),
            ("fish", "Fish Audio"),
        ];
        ui.horizontal_wrapped(|ui| {
            for (id, name) in engines {
                let sel = state.draft_config.voice.engine == id;
                if action_pill_button(ui, None, name, tp.accent_secondary, sel, ctx_info.elapsed)
                    .clicked()
                    && !sel
                {
                    state.draft_config.voice.engine = id.to_string();
                    state.mark_dirty();
                }
            }
        });

        ui.add_space(10.0);
        egui::Grid::new("ab_voice_params_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text("音色名称", type_scale::CAPTION, tp.text_secondary));
                if ui
                    .add(egui::TextEdit::singleline(&mut state.draft_config.voice.voice).desired_width(240.0))
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("语速 / 音调 (带符号)", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::TextEdit::singleline(&mut state.draft_config.voice.rate).desired_width(80.0))
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    if ui
                        .add(egui::TextEdit::singleline(&mut state.draft_config.voice.pitch).desired_width(80.0))
                        .changed()
                    {
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text("短回复自动语音概率", type_scale::CAPTION, tp.text_secondary));
                let mut ac = state.draft_config.voice.auto_chance as f32;
                let ac_txt = format!("{ac:.2}");
                if themed_range_slider(ui, &tp, &mut ac, 0.0, 1.0, 0.05, &ac_txt, tp.accent_secondary) {
                    state.draft_config.voice.auto_chance = ac as f64;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("自动语音字数上限", type_scale::CAPTION, tp.text_secondary));
                let mut mc = state.draft_config.voice.auto_max_chars as f32;
                let mc_txt = format!("{:.0} 字", mc);
                if themed_range_slider(ui, &tp, &mut mc, 10.0, 300.0, 5.0, &mc_txt, tp.accent_secondary) {
                    state.draft_config.voice.auto_max_chars = mc.round() as usize;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("云端 ASR 通道", type_scale::CAPTION, tp.text_secondary));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.voice.cloud_asr_provider)
                            .desired_width(240.0),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();
            });
    });

    None
}

/// 组 3-3：表情包网格检索 + 群生图分权冷却 + 高清大图 `>1MB file:///` 发图管线。
pub fn render_stickers_imagegen(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();

    section_banner(ui, &tp, AurabotSection::StickersImageGen, ctx_info.elapsed);

    // 卡片 A：群生图分权冷却 & 大图防 ECONNRESET 发图管线
    studio_card(ui, &tp, Some(tp.accent_highlight), true, |ui| {
        card_heading(
            ui,
            &tp,
            "AI 生图、群分权冷却与高清大图发图管线",
            "群友请求受 groupCooldownSec 冷却约束，主人（turnHasOwner）无论私聊或群聊永免冷却；>1MB 大图优先走 file:/// 避免触发 SnowLuma 2MB 上限 ECONNRESET",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.image_gen.enabled,
                "启用生图工具 (qq_draw_image)",
                tp.accent_highlight,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.image_gen.owner_only,
                "仅主人可画图",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.image_gen.see_own,
                "画完自己看一眼 (seeOwn)",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.image_gen.file_first_over_1mb,
                ">1MB 优先 file:/// 发图",
                tp.semantic_ok,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);
        egui::Grid::new("ab_imagegen_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text("生图 Provider", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    for (id, lbl) in [("openai", "OpenAI 兼容"), ("custom", "自定义接口"), ("codex", "Codex 订阅")] {
                        let sel = state.draft_config.image_gen.provider == id;
                        if action_pill_button(ui, None, lbl, tp.accent_highlight, sel, ctx_info.elapsed)
                            .clicked()
                            && !sel
                        {
                            state.draft_config.image_gen.provider = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text("群聊非主人冷却", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    let mut cd = state.draft_config.image_gen.group_cooldown_sec as f32;
                    let cd_txt = format!("{:.0} 秒", cd);
                    if themed_range_slider(ui, &tp, &mut cd, 0.0, 3600.0, 10.0, &cd_txt, tp.accent_highlight) {
                        state.draft_config.image_gen.group_cooldown_sec = cd.round() as u64;
                        state.mark_dirty();
                    }
                    semantic_chip(ui, &tp, "主人永免冷却", tp.semantic_ok, false);
                });
                ui.end_row();

                ui.label(bold_text("默认尺寸 / 构图", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::TextEdit::singleline(&mut state.draft_config.image_gen.size).desired_width(110.0))
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    if ui
                        .add(egui::TextEdit::singleline(&mut state.draft_config.image_gen.shape).desired_width(90.0))
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    semantic_chip(
                        ui,
                        &tp,
                        if state.draft_config.image_gen.api_key_set {
                            "API Key 已保存"
                        } else {
                            "API Key 未配置"
                        },
                        if state.draft_config.image_gen.api_key_set {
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

    // 卡片 B：表情包策略与网格检索
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(ui, &tp, "表情包库与小黄脸配置", "支持按名称或情绪标签即时筛选本机收录的表情包");

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.stickers.enabled,
                "启用表情包",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.stickers.faces,
                "允许 QQ 小黄脸 (<face:名字>)",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.stickers.collect,
                "自动偷表情",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(bold_text("检索表情包", type_scale::CAPTION, tp.text_secondary));
            ui.add(
                egui::TextEdit::singleline(&mut state.sticker_query)
                    .desired_width(220.0)
                    .hint_text("输入标签：开心 / 委屈 / 无语"),
            );
            ui.label(mono_meta(
                format!("库存 {} / 上限 {}", state.stickers.len(), state.draft_config.stickers.max_library),
                type_scale::MICRO,
                tp.text_muted,
            ));
        });

        ui.add_space(8.0);
        let q = state.sticker_query.trim().to_ascii_lowercase();
        let matched: Vec<_> = state
            .stickers
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.name.to_ascii_lowercase().contains(&q)
                    || s.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q))
            })
            .take(12)
            .collect();

        if matched.is_empty() {
            ui.label(
                RichText::new("暂无匹配表情包条目（连接后端并同步表情库后将在此按网格展示）")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_muted),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                for st in matched {
                    egui::Frame::NONE
                        .fill(palette::mix_color(tp.surface_2, tp.accent_secondary, 0.08, 220))
                        .corner_radius(egui::CornerRadius::same(tp.chip_radius()))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.label(bold_text(&st.name, type_scale::CAPTION, tp.text_primary));
                                ui.label(mono_meta(
                                    format!("{} · 用过 {} 次", st.tags.join("/"), st.use_count),
                                    type_scale::MICRO,
                                    tp.text_muted,
                                ));
                            });
                        });
                }
            });
        }
    });

    None
}

/// 组 4-1：空间与互动（QQ 空间定时日记 + 自动配图 + 可见范围）。
pub fn render_qzone_diary(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();

    section_banner(ui, &tp, AurabotSection::QzoneDiary, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.accent_warm), true, |ui| {
        card_heading(
            ui,
            &tp,
            "QQ 空间定时日记与好友动态互动",
            "在指定时间窗内自动整理当日经历发说说；出站清洗器会自动拦截误漏的【写空间日记】提示词头",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.diary.enabled,
                "启用自动空间日记",
                tp.accent_warm,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.diary.attach_image,
                "日记自动配图",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.diary.qzone_social_enabled,
                "好友动态互动 (点赞/评论)",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);
        egui::Grid::new("ab_diary_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text("每日发布次数", type_scale::CAPTION, tp.text_secondary));
                let mut tpd = state.draft_config.diary.times_per_day as f32;
                let tpd_txt = format!("{:.0} 篇/天", tpd);
                if themed_range_slider(ui, &tp, &mut tpd, 0.0, 6.0, 1.0, &tpd_txt, tp.accent_warm) {
                    state.draft_config.diary.times_per_day = tpd.round() as u32;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("活跃时间窗口", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::TextEdit::singleline(&mut state.draft_config.diary.window_start).desired_width(72.0))
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    ui.label(RichText::new("至").color(tp.text_muted));
                    if ui
                        .add(egui::TextEdit::singleline(&mut state.draft_config.diary.window_end).desired_width(72.0))
                        .changed()
                    {
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text("可见范围", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("all", "所有人"),
                        ("friends", "仅好友"),
                        ("selected", "指定好友"),
                        ("self", "仅自己"),
                    ] {
                        let sel = state.draft_config.diary.visibility == id;
                        if action_pill_button(ui, None, lbl, tp.accent_warm, sel, ctx_info.elapsed)
                            .clicked()
                            && !sel
                        {
                            state.draft_config.diary.visibility = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();
            });
    });

    None
}

/// 组 4-2：主动搭话、心情仪表与 Waker 联动。
pub fn render_proactive_mood(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();
    let mut action = None;

    section_banner(ui, &tp, AurabotSection::ProactiveMood, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.accent_warm), true, |ui| {
        card_heading(
            ui,
            &tp,
            "主动发言出站治理与心情系统",
            "按 Pass / Gate / Broker 三档统一治理主动私聊额度，并与 AgentSoul Waker 唤醒台账联动",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.outbound_policy.speak_up_enabled,
                "仅私聊主人主动搭话",
                tp.accent_warm,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.outbound_policy.mood_enabled,
                "启用心情半衰期系统",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);
        egui::Grid::new("ab_proactive_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text("出站治理档位", type_scale::CAPTION, tp.text_secondary));
                ui.horizontal(|ui| {
                    for (id, lbl) in [
                        ("pass", "Pass (兼容直发)"),
                        ("gate", "Gate (额度闸门)"),
                        ("broker", "Broker (托管排程)"),
                    ] {
                        let sel = state.draft_config.outbound_policy.tier == id;
                        if action_pill_button(ui, None, lbl, tp.accent_warm, sel, ctx_info.elapsed)
                            .clicked()
                            && !sel
                        {
                            state.draft_config.outbound_policy.tier = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text("每日主动上限", type_scale::CAPTION, tp.text_secondary));
                let mut mpd = state.draft_config.outbound_policy.speak_up_max_per_day as f32;
                let mpd_txt = format!("{:.0} 次/天", mpd);
                if themed_range_slider(ui, &tp, &mut mpd, 0.0, 20.0, 1.0, &mpd_txt, tp.accent_warm) {
                    state.draft_config.outbound_policy.speak_up_max_per_day = mpd.round() as u32;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text("心情半衰期", type_scale::CAPTION, tp.text_secondary));
                let mut hl = state.draft_config.outbound_policy.mood_half_life_hours as f32;
                let hl_txt = format!("{hl:.1} 小时");
                if themed_range_slider(ui, &tp, &mut hl, 0.5, 24.0, 0.5, &hl_txt, tp.accent_warm) {
                    state.draft_config.outbound_policy.mood_half_life_hours = hl as f64;
                    state.mark_dirty();
                }
                ui.end_row();
            });

        ui.add_space(10.0);
        if action_pill_button(
            ui,
            Some(IconKind::VitalPulse),
            "跳转 Waker 唤醒台账查看拍板记录",
            tp.semantic_info,
            false,
            ctx_info.elapsed,
        )
        .clicked()
        {
            action = Some(AurabotStudioAction::JumpToWaker);
        }
    });

    action
}

/// 组 4-3：B站值守与 AI 翻唱。
pub fn render_bili_song(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();

    section_banner(ui, &tp, AurabotSection::BiliSong, ctx_info.elapsed);

    studio_card(ui, &tp, Some(tp.accent_primary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "B 站值守浏览与脱敏凭据状态",
            "SESSDATA 与 bili_jct 仅展示是否已保存及末 4 位指纹提示，界面不回显完整 Cookie",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.enabled,
                "启用 B 站值守模块",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.auto_browse,
                "定时自动巡航推荐流",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let sess_lbl = if state.draft_config.bili.sessdata_set {
                format!("SESSDATA 已保存 ({})", state.draft_config.bili.sessdata_hint)
            } else {
                "SESSDATA 未配置".to_string()
            };
            semantic_chip(
                ui,
                &tp,
                &sess_lbl,
                if state.draft_config.bili.sessdata_set {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
                false,
            );
            let jct_lbl = if state.draft_config.bili.bili_jct_set {
                format!("bili_jct 已保存 ({})", state.draft_config.bili.bili_jct_hint)
            } else {
                "bili_jct 未配置".to_string()
            };
            semantic_chip(
                ui,
                &tp,
                &jct_lbl,
                if state.draft_config.bili.bili_jct_set {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
                false,
            );
        });
    });

    ui.add_space(12.0);

    studio_card(ui, &tp, Some(tp.accent_secondary), false, |ui| {
        card_heading(ui, &tp, "AI 翻唱模块 (RVC)", "支持按原唱音域自动变调并发送语音条");
        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.song.enabled,
                "启用 AI 翻唱点歌",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.song.owner_only,
                "仅主人可点歌",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
            semantic_chip(
                ui,
                &tp,
                if state.draft_config.song.netease_cookie_set {
                    "网易云 Cookie 已保存"
                } else {
                    "网易云 Cookie 未配置"
                },
                if state.draft_config.song.netease_cookie_set {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
                false,
            );
        });
    });

    None
}
