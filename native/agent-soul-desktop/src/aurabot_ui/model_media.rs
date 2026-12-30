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
            "主对话模型与多模态识图（QQ 图片与表情包直接传给当前对话模型）",
            "留空将跟随 AgentSoul 主运行时默认模型；收到的 QQ 图片与表情包将按下方视觉模式直接传给当前对话模型",
        );

        let input_w = ui.available_width().clamp(160.0, 280.0);
        egui::Grid::new("ab_model_vision_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "主模型 Provider",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.model.provider)
                            .desired_width(input_w)
                            .hint_text("留空跟随宿主默认"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "主模型 ID",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.model.model)
                            .desired_width(input_w)
                            .hint_text("如 deepseek-chat / gemini-2.5-pro"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "主模型 Base URL",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.model.base_url)
                            .desired_width(input_w)
                            .hint_text("可选：自定义 OpenAI 兼容网关地址"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "思考强度",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (v, lbl) in [
                        ("off", "关闭"),
                        ("low", "低"),
                        ("medium", "中"),
                        ("high", "高"),
                        ("max", "最高"),
                    ] {
                        let sel = state.draft_config.model.reasoning_effort == v;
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
                            state.draft_config.model.reasoning_effort = v.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "视觉能力声明",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (v, lbl) in [
                        ("auto", "自动检测"),
                        ("on", "强制开启看图"),
                        ("off", "纯文本"),
                    ] {
                        let sel = state.draft_config.model.vision == v;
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
                            state.draft_config.model.vision = v.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "会话压缩水位线",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut pct = (state.draft_config.compaction_threshold * 100.0).round() as f32;
                    let readout = format!("{pct:.0}%");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut pct,
                        30.0,
                        98.0,
                        1.0,
                        &readout,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.compaction_threshold = (pct as f64) / 100.0;
                        state.mark_dirty();
                    }
                    semantic_chip(
                        ui,
                        &tp,
                        &format!(
                            "阈值 {:.0}%",
                            state.draft_config.compaction_threshold * 100.0
                        ),
                        tp.semantic_info,
                        false,
                    );
                });
                ui.end_row();

                ui.label(bold_text(
                    "压缩保留上下文占比",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut ret =
                    (state.draft_config.model.compaction_retain_ratio * 100.0).round() as f32;
                let ret_txt = format!("{ret:.0}%");
                if themed_range_slider(
                    ui,
                    &tp,
                    &mut ret,
                    1.0,
                    40.0,
                    1.0,
                    &ret_txt,
                    tp.accent_primary,
                ) {
                    state.draft_config.model.compaction_retain_ratio = (ret as f64) / 100.0;
                    state.mark_dirty();
                }
                ui.end_row();
            });

        ui.add_space(8.0);
        if toggle_pill_switch(
            ui,
            &mut state.draft_config.cost.off_peak,
            "DeepSeek 峰谷省钱模式（夜间优惠时段优先处理整理/摘要任务）",
            tp.semantic_ok,
        )
        .changed()
        {
            state.draft_config.deepseek_offpeak_saver = state.draft_config.cost.off_peak;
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
                ui.label(bold_text(
                    "私聊停顿 / 最长等待",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut w = state.draft_config.merge.wait_sec as f32;
                    let w_txt = format!("停顿 {w:.1}s");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut w,
                        0.0,
                        30.0,
                        0.5,
                        &w_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.merge.wait_sec = w as f64;
                        state.draft_config.merge.max_sec =
                            state.draft_config.merge.max_sec.max(w as f64);
                        state.mark_dirty();
                    }
                    let mut m = state.draft_config.merge.max_sec as f32;
                    let m_txt = format!("最长 {m:.1}s");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut m,
                        0.0,
                        60.0,
                        0.5,
                        &m_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.merge.max_sec =
                            (m as f64).max(state.draft_config.merge.wait_sec);
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "群聊停顿 / 最长等待",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut gw = state.draft_config.merge.group_wait_sec as f32;
                    let gw_txt = format!("停顿 {gw:.1}s");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut gw,
                        0.0,
                        60.0,
                        0.5,
                        &gw_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.merge.group_wait_sec = gw as f64;
                        state.draft_config.merge.group_max_sec =
                            state.draft_config.merge.group_max_sec.max(gw as f64);
                        state.mark_dirty();
                    }
                    let mut gm = state.draft_config.merge.group_max_sec as f32;
                    let gm_txt = format!("最长 {gm:.1}s");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut gm,
                        0.0,
                        120.0,
                        1.0,
                        &gm_txt,
                        tp.accent_secondary,
                    ) {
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
    let mut action = None;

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
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.voice.emoji_separate,
                "语音中的表情分离为文字发送",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(10.0);
        ui.label(bold_text(
            "合成引擎",
            type_scale::CAPTION,
            tp.text_secondary,
        ));
        ui.add_space(4.0);
        let engines = [
            ("auto", "自动回退"),
            ("edge", "Edge TTS"),
            ("windows", "Windows 语音"),
            ("cosyvoice", "CosyVoice"),
            ("gptsovits", "GPT-SoVITS"),
            ("volcano", "火山豆包"),
            ("breeze", "Breeze"),
            ("minimax", "MiniMax"),
            ("fish", "Fish Audio"),
            ("http", "通用 HTTP"),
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
        let v_w = ui.available_width().clamp(160.0, 280.0);
        egui::Grid::new("ab_voice_params_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "默认音色名称",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.voice.voice)
                            .desired_width(v_w),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "语速 / 音调 (带符号)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.voice.rate)
                                .desired_width(80.0),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.voice.pitch)
                                .desired_width(80.0),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "短回复自动语音概率",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut ac = state.draft_config.voice.auto_chance as f32;
                let ac_txt = format!("{ac:.2}");
                if themed_range_slider(
                    ui,
                    &tp,
                    &mut ac,
                    0.0,
                    1.0,
                    0.05,
                    &ac_txt,
                    tp.accent_secondary,
                ) {
                    state.draft_config.voice.auto_chance = ac as f64;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "自动语音字数上限",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut mc = state.draft_config.voice.auto_max_chars as f32;
                let mc_txt = format!("{:.0} 字", mc);
                if themed_range_slider(
                    ui,
                    &tp,
                    &mut mc,
                    10.0,
                    300.0,
                    5.0,
                    &mc_txt,
                    tp.accent_secondary,
                ) {
                    state.draft_config.voice.auto_max_chars = mc.round() as usize;
                    state.mark_dirty();
                }
                ui.end_row();

                // 按所选引擎展示专属参数
                match state.draft_config.voice.engine.as_str() {
                    "cosyvoice" => {
                        ui.label(bold_text(
                            "CosyVoice 地址",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.cosyvoice_url,
                                )
                                .desired_width(v_w),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();

                        ui.label(bold_text(
                            "说话人 ID / 模式",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(
                                        &mut state.draft_config.voice.cosyvoice_spk_id,
                                    )
                                    .desired_width(120.0),
                                )
                                .changed()
                            {
                                state.mark_dirty();
                            }
                            for (m, l) in [("sft", "SFT 预设"), ("instruct", "Instruct 语气")] {
                                let sel = state.draft_config.voice.cosyvoice_mode == m;
                                if action_pill_button(
                                    ui,
                                    None,
                                    l,
                                    tp.accent_secondary,
                                    sel,
                                    ctx_info.elapsed,
                                )
                                .clicked()
                                    && !sel
                                {
                                    state.draft_config.voice.cosyvoice_mode = m.to_string();
                                    state.mark_dirty();
                                }
                            }
                        });
                        ui.end_row();
                    }
                    "gptsovits" => {
                        ui.label(bold_text(
                            "GPT-SoVITS 地址",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.gptsovits_url,
                                )
                                .desired_width(v_w),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();
                    }
                    "volcano" => {
                        ui.label(bold_text(
                            "火山豆包音色 ID",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.volcano_voice_type,
                                )
                                .desired_width(v_w),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();
                    }
                    "breeze" => {
                        ui.label(bold_text(
                            "BreezeBlue 模式 / 地址",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        ui.horizontal_wrapped(|ui| {
                            for (m, l) in [("cloud", "云端"), ("local", "本地推理")] {
                                let sel = state.draft_config.voice.breeze_mode == m;
                                if action_pill_button(
                                    ui,
                                    None,
                                    l,
                                    tp.accent_secondary,
                                    sel,
                                    ctx_info.elapsed,
                                )
                                .clicked()
                                    && !sel
                                {
                                    state.draft_config.voice.breeze_mode = m.to_string();
                                    state.mark_dirty();
                                }
                            }
                            if ui
                                .add(
                                    egui::TextEdit::singleline(
                                        &mut state.draft_config.voice.breeze_url,
                                    )
                                    .desired_width(180.0),
                                )
                                .changed()
                            {
                                state.mark_dirty();
                            }
                        });
                        ui.end_row();

                        ui.label(bold_text(
                            "Breeze 中文音色 ID",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.breeze_voice_id,
                                )
                                .desired_width(v_w)
                                .hint_text("默认中文 BreezeBlue Voice ID"),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();

                        ui.label(bold_text(
                            "Breeze 英文音色 ID",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.breeze_voice_id_en,
                                )
                                .desired_width(v_w)
                                .hint_text("可选：英文段落专属 Voice ID (breezeVoiceIdEn)"),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();

                        ui.label(bold_text(
                            "Breeze 日文音色 ID",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.breeze_voice_id_ja,
                                )
                                .desired_width(v_w)
                                .hint_text("可选：日文段落专属 Voice ID (breezeVoiceIdJa)"),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();

                        ui.label(bold_text(
                            "Breeze 密钥文件路径",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.breeze_key_file,
                                )
                                .desired_width(v_w)
                                .hint_text(
                                    "可选：本地 Key 文件路径 (breezeKeyFile，界面绝不回显密钥内容)",
                                ),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();
                    }
                    "minimax" => {
                        ui.label(bold_text(
                            "MiniMax 音色 / 模型",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(
                                        &mut state.draft_config.voice.minimax_voice_id,
                                    )
                                    .desired_width(180.0),
                                )
                                .changed()
                            {
                                state.mark_dirty();
                            }
                            if ui
                                .add(
                                    egui::TextEdit::singleline(
                                        &mut state.draft_config.voice.minimax_model,
                                    )
                                    .desired_width(140.0),
                                )
                                .changed()
                            {
                                state.mark_dirty();
                            }
                        });
                        ui.end_row();
                    }
                    "fish" => {
                        ui.label(bold_text(
                            "Fish Reference ID",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.fish_reference_id,
                                )
                                .desired_width(v_w),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();
                    }
                    "http" => {
                        ui.label(bold_text(
                            "HTTP URL 模板",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.voice.http_url_template,
                                )
                                .desired_width(v_w)
                                .hint_text("支持 {text} 占位符"),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                        ui.end_row();
                    }
                    _ => {}
                }

                ui.label(bold_text(
                    "云端 ASR Provider",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(
                            &mut state.draft_config.voice.cloud_asr_provider,
                        )
                        .desired_width(v_w)
                        .hint_text("留空仅使用本地 / QQ 自带转文字"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "云端 ASR Base URL",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(
                            &mut state.draft_config.voice.cloud_asr_base_url,
                        )
                        .desired_width(v_w)
                        .hint_text("OpenAI 兼容 /audio/transcriptions 地址"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "ASR 识别优先级",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (p, l) in [("qq", "QQ 自带优先"), ("cloud", "云端 ASR 优先")] {
                        let sel = state.draft_config.voice.cloud_asr_prefer == p;
                        if action_pill_button(ui, None, l, tp.semantic_info, sel, ctx_info.elapsed)
                            .clicked()
                            && !sel
                        {
                            state.draft_config.voice.cloud_asr_prefer = p.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();
            });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "TTS 试听文案",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.tts_test_text)
                    .desired_width(ui.available_width().clamp(160.0, 280.0))
                    .hint_text("输入试听测试句子..."),
            );
            if action_pill_button(
                ui,
                Some(IconKind::VoiceWave),
                if state.tts_test_busy {
                    "语音合成测试中..."
                } else {
                    "试听测试 (BreezeBlue / HTTP)"
                },
                tp.accent_secondary,
                true,
                ctx_info.elapsed,
            )
            .clicked()
                && !state.tts_test_busy
            {
                let text = if state.tts_test_text.trim().is_empty() {
                    "你好呀，这是 AuraBot 语音试听测试。".to_string()
                } else {
                    state.tts_test_text.trim().to_string()
                };
                action = Some(AurabotStudioAction::TestTts(text));
            }
        });
        if let Some(ref res_txt) = state.tts_test_result {
            ui.add_space(6.0);
            ui.label(
                RichText::new(res_txt)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
        }
    });

    action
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
                &mut state.draft_config.image_gen.img2img,
                "允许参考图改画 (img2img)",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.image_gen.allow_gif,
                "允许动图输出 (allowGif)",
                tp.semantic_info,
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
        let ig_w = ui.available_width().clamp(160.0, 280.0);
        egui::Grid::new("ab_imagegen_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "生图 Provider",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("openai", "OpenAI 兼容"),
                        ("custom", "自定义接口"),
                        ("codex", "Codex 订阅"),
                    ] {
                        let sel = state.draft_config.image_gen.provider == id;
                        if action_pill_button(
                            ui,
                            None,
                            lbl,
                            tp.accent_highlight,
                            sel,
                            ctx_info.elapsed,
                        )
                        .clicked()
                            && !sel
                        {
                            state.draft_config.image_gen.provider = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "服务地址 (baseUrl)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.image_gen.base_url)
                            .desired_width(ig_w)
                            .hint_text("如 https://api.openai.com/v1"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "生图模型 ID",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.image_gen.model)
                            .desired_width(ig_w)
                            .hint_text("如 gpt-image-1 / flux-pro"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();

                if state.draft_config.image_gen.provider == "custom" {
                    ui.label(bold_text(
                        "自定义接口 URL",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    ui.horizontal_wrapped(|ui| {
                        for m in ["GET", "POST"] {
                            let sel = state
                                .draft_config
                                .image_gen
                                .custom_method
                                .eq_ignore_ascii_case(m);
                            if action_pill_button(
                                ui,
                                None,
                                m,
                                tp.accent_highlight,
                                sel,
                                ctx_info.elapsed,
                            )
                            .clicked()
                                && !sel
                            {
                                state.draft_config.image_gen.custom_method = m.to_string();
                                state.mark_dirty();
                            }
                        }
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut state.draft_config.image_gen.custom_url,
                                )
                                .desired_width(ig_w)
                                .hint_text("支持 {prompt} {size} 占位符"),
                            )
                            .changed()
                        {
                            state.mark_dirty();
                        }
                    });
                    ui.end_row();
                }

                ui.label(bold_text(
                    "群聊非主人冷却",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut cd = state.draft_config.image_gen.group_cooldown_sec as f32;
                    let cd_txt = format!("{:.0} 秒", cd);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut cd,
                        0.0,
                        3600.0,
                        10.0,
                        &cd_txt,
                        tp.accent_highlight,
                    ) {
                        state.draft_config.image_gen.group_cooldown_sec = cd.round() as u64;
                        state.mark_dirty();
                    }
                    semantic_chip(ui, &tp, "主人永免冷却", tp.semantic_ok, false);
                });
                ui.end_row();

                ui.label(bold_text(
                    "默认尺寸 / 画廊条数",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.image_gen.size)
                                .desired_width(110.0),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    let mut gs = state.draft_config.image_gen.gallery_shown as f32;
                    let gs_txt = format!("画廊 {:.0} 张", gs);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut gs,
                        1.0,
                        50.0,
                        1.0,
                        &gs_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.image_gen.gallery_shown = gs.round() as usize;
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

                ui.label(bold_text(
                    "默认构图比例",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("her", "自由构图"),
                        ("square", "方形"),
                        ("portrait", "竖图"),
                        ("landscape", "横图"),
                        ("wide", "宽屏"),
                    ] {
                        let sel = state.draft_config.image_gen.shape == id;
                        if action_pill_button(
                            ui,
                            None,
                            lbl,
                            tp.accent_highlight,
                            sel,
                            ctx_info.elapsed,
                        )
                        .clicked()
                            && !sel
                        {
                            state.draft_config.image_gen.shape = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "全局画风前缀",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.draft_config.image_gen.style_prompt)
                            .desired_width(ig_w)
                            .hint_text("每次生图自动拼接的画风描述"),
                    )
                    .changed()
                {
                    state.mark_dirty();
                }
                ui.end_row();
            });
    });

    ui.add_space(12.0);

    // 卡片 B：表情包策略与网格检索
    studio_card(ui, &tp, None, false, |ui| {
        card_heading(
            ui,
            &tp,
            "表情包库与小黄脸配置",
            "支持按名称或情绪标签即时筛选，并细粒度控制配图概率、偷表情权限与主动贴表情",
        );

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
                &mut state.draft_config.stickers.auto_append,
                "纯文字按概率自动补图",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.stickers.limit_tagged,
                "按概率限制带标签表情",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.stickers.random_fallback,
                "未命中随机兜底",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.stickers.react,
                "主动给原消息贴表情",
                tp.accent_highlight,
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
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.stickers.caption,
                "视觉模型自动起备注",
                tp.semantic_ok,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        egui::Grid::new("ab_stickers_policy_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "配图概率 / 贴表情概率",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut ac = state.draft_config.stickers.auto_chance as f32;
                    let ac_txt = format!("配图 {ac:.2}");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut ac,
                        0.0,
                        1.0,
                        0.05,
                        &ac_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.stickers.auto_chance = ac as f64;
                        state.mark_dirty();
                    }
                    let mut rc = state.draft_config.stickers.react_chance as f32;
                    let rc_txt = format!("贴表情 {rc:.2}");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut rc,
                        0.0,
                        1.0,
                        0.05,
                        &rc_txt,
                        tp.accent_highlight,
                    ) {
                        state.draft_config.stickers.react_chance = rc as f64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "偷表情来源权限",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("owner", "仅收主人"),
                        ("whitelist", "白名单成员"),
                        ("all", "白名单会话全部"),
                    ] {
                        let sel = state.draft_config.stickers.collect_from == id;
                        if action_pill_button(
                            ui,
                            None,
                            lbl,
                            tp.semantic_info,
                            sel,
                            ctx_info.elapsed,
                        )
                        .clicked()
                            && !sel
                        {
                            state.draft_config.stickers.collect_from = id.to_string();
                            state.mark_dirty();
                        }
                    }
                    if toggle_pill_switch(
                        ui,
                        &mut state.draft_config.stickers.from_groups,
                        "收群聊",
                        tp.accent_primary,
                    )
                    .changed()
                    {
                        state.mark_dirty();
                    }
                    if toggle_pill_switch(
                        ui,
                        &mut state.draft_config.stickers.from_private,
                        "收私聊",
                        tp.accent_secondary,
                    )
                    .changed()
                    {
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "每小时收录 / 库存上限",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut mph = state.draft_config.stickers.max_per_hour as f32;
                    let mph_txt = format!("{:.0} 张/时", mph);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mph,
                        0.0,
                        100.0,
                        1.0,
                        &mph_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.stickers.max_per_hour = mph.round() as u32;
                        state.mark_dirty();
                    }
                    let mut ml = state.draft_config.stickers.max_library as f32;
                    let ml_txt = format!("库存 {:.0} 张", ml);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut ml,
                        20.0,
                        1500.0,
                        20.0,
                        &ml_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.stickers.max_library = ml.round() as usize;
                        state.mark_dirty();
                    }
                });
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "检索表情包",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.sticker_query)
                    .desired_width(200.0)
                    .hint_text("输入标签：开心 / 委屈 / 无语"),
            );
            ui.label(mono_meta(
                format!(
                    "库存 {} / 上限 {}",
                    state.stickers.len(),
                    state.draft_config.stickers.max_library
                ),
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
                        .fill(palette::mix_color(
                            tp.surface_2,
                            tp.accent_secondary,
                            0.08,
                            220,
                        ))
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
        });

        ui.add_space(10.0);
        egui::Grid::new("ab_diary_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "每日发布次数",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut tpd = state.draft_config.diary.times_per_day as f32;
                let tpd_txt = format!("{:.0} 篇/天", tpd);
                if themed_range_slider(ui, &tp, &mut tpd, 0.0, 6.0, 1.0, &tpd_txt, tp.accent_warm) {
                    state.draft_config.diary.times_per_day = tpd.round() as u32;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "活跃时间窗口",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.diary.window_start)
                                .desired_width(72.0),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    ui.label(RichText::new("至").color(tp.text_muted));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.diary.window_end)
                                .desired_width(72.0),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "两篇最小间隔",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut gap = state.draft_config.diary.min_gap_minutes as f32;
                let gap_txt = format!("{:.0} 分钟", gap);
                if themed_range_slider(
                    ui,
                    &tp,
                    &mut gap,
                    30.0,
                    720.0,
                    15.0,
                    &gap_txt,
                    tp.accent_warm,
                ) {
                    state.draft_config.diary.min_gap_minutes = gap.round() as u32;
                    state.mark_dirty();
                }
                ui.end_row();

                ui.label(bold_text(
                    "字数范围 (起 / 止)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut minc = state.draft_config.diary.min_chars as f32;
                    let minc_txt = format!("至少 {:.0} 字", minc);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut minc,
                        10.0,
                        300.0,
                        10.0,
                        &minc_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.diary.min_chars = minc.round() as usize;
                        state.draft_config.diary.max_chars = state
                            .draft_config
                            .diary
                            .max_chars
                            .max(state.draft_config.diary.min_chars + 10);
                        state.mark_dirty();
                    }
                    let mut maxc = state.draft_config.diary.max_chars as f32;
                    let maxc_txt = format!("最多 {:.0} 字", maxc);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut maxc,
                        20.0,
                        600.0,
                        10.0,
                        &maxc_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.diary.max_chars =
                            (maxc.round() as usize).max(state.draft_config.diary.min_chars);
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "可见范围",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("all", "所有人"),
                        ("friends", "仅好友"),
                        ("selected", "指定好友"),
                        ("excluded", "排除好友"),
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

                if matches!(
                    state.draft_config.diary.visibility.as_str(),
                    "selected" | "excluded"
                ) {
                    ui.label(bold_text(
                        "指定/排除好友 QQ",
                        type_scale::CAPTION,
                        tp.text_secondary,
                    ));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.draft_config.diary.audience_qqs)
                                .desired_width(ui.available_width().clamp(160.0, 280.0))
                                .hint_text("多个 QQ 用逗号分隔"),
                        )
                        .changed()
                    {
                        state.mark_dirty();
                    }
                    ui.end_row();
                }
            });
    });

    ui.add_space(12.0);

    // QQ 空间好友动态互动独立卡片
    studio_card(ui, &tp, Some(tp.semantic_info), false, |ui| {
        card_heading(
            ui,
            &tp,
            "QQ 空间好友动态自动互动 (qzoneSocial)",
            "定时巡航好友动态并按概率点赞、评论或回复自己说说下的新评论",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.qzone_social.enabled,
                "启用空间自动互动",
                tp.semantic_info,
            )
            .changed()
            {
                state.draft_config.diary.qzone_social_enabled =
                    state.draft_config.qzone_social.enabled;
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.qzone_social.reply_own,
                "回复自己说说评论",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.qzone_social.comment_friends,
                "逛好友说说并评论",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.qzone_social.like,
                "互动时顺手点赞",
                tp.accent_warm,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        egui::Grid::new("ab_qzone_social_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "好友 / 主人互动概率",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut fc = state.draft_config.qzone_social.friend_chance as f32;
                    let fc_txt = format!("好友 {fc:.2}");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut fc,
                        0.0,
                        1.0,
                        0.05,
                        &fc_txt,
                        tp.semantic_info,
                    ) {
                        state.draft_config.qzone_social.friend_chance = fc as f64;
                        state.mark_dirty();
                    }
                    let mut oc = state.draft_config.qzone_social.owner_chance as f32;
                    let oc_txt = format!("主人 {oc:.2}");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut oc,
                        0.0,
                        1.0,
                        0.05,
                        &oc_txt,
                        tp.accent_warm,
                    ) {
                        state.draft_config.qzone_social.owner_chance = oc as f64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "每日评论上限 / 巡航间隔",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut mpd = state.draft_config.qzone_social.max_per_day as f32;
                    let mpd_txt = format!("{:.0} 条/天", mpd);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mpd,
                        0.0,
                        30.0,
                        1.0,
                        &mpd_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.qzone_social.max_per_day = mpd.round() as u32;
                        state.mark_dirty();
                    }
                    let mut iv = state.draft_config.qzone_social.interval_min as f32;
                    let iv_txt = format!("每 {:.0} 分", iv);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut iv,
                        10.0,
                        360.0,
                        5.0,
                        &iv_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.qzone_social.interval_min = iv.round() as u32;
                        state.mark_dirty();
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
                &mut state.draft_config.speak_up.enabled,
                "仅私聊主人主动搭话",
                tp.accent_warm,
            )
            .changed()
            {
                state.draft_config.outbound_policy.speak_up_enabled =
                    state.draft_config.speak_up.enabled;
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.speak_up.nudge,
                "未回复时轻声追问一句 (nudge)",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.mood.enabled,
                "启用心情半衰期系统",
                tp.accent_secondary,
            )
            .changed()
            {
                state.draft_config.outbound_policy.mood_enabled = state.draft_config.mood.enabled;
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.mood.judge,
                "每轮用模型精判心情",
                tp.semantic_info,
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
                ui.label(bold_text(
                    "出站治理档位",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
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

                ui.label(bold_text(
                    "主动发言策略模式",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [("auto", "自动选择"), ("purpose", "目的引擎驱动")] {
                        let sel = state.draft_config.outbound_policy.active_policy == id;
                        if action_pill_button(
                            ui,
                            None,
                            lbl,
                            tp.semantic_info,
                            sel,
                            ctx_info.elapsed,
                        )
                        .clicked()
                            && !sel
                        {
                            state.draft_config.outbound_policy.active_policy = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "每日上限 / 空闲门槛",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut mpd = state.draft_config.speak_up.max_per_day as f32;
                    let mpd_txt = format!("{:.0} 次/天", mpd);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mpd,
                        0.0,
                        20.0,
                        1.0,
                        &mpd_txt,
                        tp.accent_warm,
                    ) {
                        state.draft_config.speak_up.max_per_day = mpd.round() as u32;
                        state.draft_config.outbound_policy.speak_up_max_per_day =
                            state.draft_config.speak_up.max_per_day;
                        state.mark_dirty();
                    }
                    let mut idle = state.draft_config.speak_up.idle_minutes as f32;
                    let idle_txt = format!("空闲 {:.0} 分", idle);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut idle,
                        10.0,
                        360.0,
                        5.0,
                        &idle_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.speak_up.idle_minutes = idle.round() as u32;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "间隔窗口 (最短 / 最长)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut min_i = state.draft_config.speak_up.min_interval_minutes as f32;
                    let min_txt = format!("最短 {:.0} 分", min_i);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut min_i,
                        15.0,
                        480.0,
                        15.0,
                        &min_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.speak_up.min_interval_minutes = min_i.round() as u32;
                        state.draft_config.speak_up.max_interval_minutes = state
                            .draft_config
                            .speak_up
                            .max_interval_minutes
                            .max(state.draft_config.speak_up.min_interval_minutes);
                        state.mark_dirty();
                    }
                    let mut max_i = state.draft_config.speak_up.max_interval_minutes as f32;
                    let max_txt = format!("最长 {:.0} 分", max_i);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut max_i,
                        30.0,
                        720.0,
                        15.0,
                        &max_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.speak_up.max_interval_minutes = (max_i.round() as u32)
                            .max(state.draft_config.speak_up.min_interval_minutes);
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "清醒时段 (起 / 止)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut af = state.draft_config.speak_up.awake_from as f32;
                    let af_txt = format!("{:.0} 点起", af);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut af,
                        0.0,
                        23.0,
                        1.0,
                        &af_txt,
                        tp.semantic_info,
                    ) {
                        state.draft_config.speak_up.awake_from = af.round().clamp(0.0, 23.0) as u8;
                        state.mark_dirty();
                    }
                    let mut at = state.draft_config.speak_up.awake_to as f32;
                    let at_txt = format!("{:.0} 点止", at);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut at,
                        0.0,
                        23.0,
                        1.0,
                        &at_txt,
                        tp.semantic_info,
                    ) {
                        state.draft_config.speak_up.awake_to = at.round().clamp(0.0, 23.0) as u8;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "心情半衰期",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                let mut hl = state.draft_config.mood.half_life_hours as f32;
                let hl_txt = format!("{hl:.1} 小时");
                if themed_range_slider(ui, &tp, &mut hl, 0.5, 24.0, 0.5, &hl_txt, tp.accent_warm) {
                    state.draft_config.mood.half_life_hours = hl as f64;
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

/// 组 4-3：B站值守、抖音巡航与 AI 翻唱。
pub fn render_bili_song(
    ui: &mut Ui,
    state: &mut AurabotStudioState,
    ctx_info: &AurabotContextInfo<'_>,
) -> Option<AurabotStudioAction> {
    let tp = active_palette();

    section_banner(ui, &tp, AurabotSection::BiliSong, ctx_info.elapsed);

    // 卡片 A：B 站值守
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
                "启用 B 站值守",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.auto_browse,
                "定时自动巡航",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.offpeak,
                "仅谷时省钱刷",
                tp.semantic_ok,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.comment,
                "自动评论",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.reply,
                "回复他人评论",
                tp.accent_secondary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.danmaku_enabled,
                "允许发弹幕",
                tp.semantic_warn,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.share_to_owner,
                "好视频私聊分享主人",
                tp.accent_warm,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.like,
                "顺手点赞",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.bili.vision,
                "抽帧交给视觉模型",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        egui::Grid::new("ab_bili_params_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "巡航间隔 / 每日轮数",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut iv = state.draft_config.bili.interval_hours as f32;
                    let iv_txt = format!("每 {:.0} 小时", iv);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut iv,
                        1.0,
                        24.0,
                        1.0,
                        &iv_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.bili.interval_hours = iv.round() as u32;
                        state.mark_dirty();
                    }
                    let mut mr = state.draft_config.bili.max_runs_per_day as f32;
                    let mr_txt = format!("{:.0} 轮/天", mr);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mr,
                        0.0,
                        12.0,
                        1.0,
                        &mr_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.bili.max_runs_per_day = mr.round() as u32;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "每轮视频 / 截图分享率",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut pr = state.draft_config.bili.per_run as f32;
                    let pr_txt = format!("{:.0} 个/轮", pr);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut pr,
                        1.0,
                        8.0,
                        1.0,
                        &pr_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.bili.per_run = pr.round() as u32;
                        state.mark_dirty();
                    }
                    let mut sc = state.draft_config.bili.shot_chance as f32;
                    let sc_txt = format!("截图率 {sc:.2}");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut sc,
                        0.0,
                        1.0,
                        0.05,
                        &sc_txt,
                        tp.semantic_info,
                    ) {
                        state.draft_config.bili.shot_chance = sc as f64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "分享群 / @主人",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut groups_txt = state.draft_config.bili.share_groups.join(", ");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut groups_txt)
                                .desired_width(220.0)
                                .hint_text("分享目标群号，逗号分隔"),
                        )
                        .changed()
                    {
                        state.draft_config.bili.share_groups = groups_txt
                            .split(|c: char| c == ',' || c == '，' || c.is_whitespace())
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        state.mark_dirty();
                    }
                    if toggle_pill_switch(
                        ui,
                        &mut state.draft_config.bili.share_at_owner,
                        "群分享时 @主人",
                        tp.accent_warm,
                    )
                    .changed()
                    {
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "每日分享 / 去重天数",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut mspd = state.draft_config.bili.max_shares_per_day as f32;
                    let mspd_txt = format!("{:.0} 条/天", mspd);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mspd,
                        0.0,
                        30.0,
                        1.0,
                        &mspd_txt,
                        tp.accent_warm,
                    ) {
                        state.draft_config.bili.max_shares_per_day = mspd.round() as u32;
                        state.mark_dirty();
                    }
                    let mut avoid = state.draft_config.bili.share_avoid_days as f32;
                    let avoid_txt = format!("{:.0} 天去重", avoid);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut avoid,
                        0.0,
                        30.0,
                        1.0,
                        &avoid_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.bili.share_avoid_days = avoid.round() as u32;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "分享间隔 (最短 / 最长)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut smin = state.draft_config.bili.share_interval_min_minutes as f32;
                    let smin_txt = format!("最短 {:.0} 分", smin);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut smin,
                        15.0,
                        480.0,
                        15.0,
                        &smin_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.bili.share_interval_min_minutes = smin.round() as u32;
                        state.draft_config.bili.share_interval_max_minutes = state
                            .draft_config
                            .bili
                            .share_interval_max_minutes
                            .max(state.draft_config.bili.share_interval_min_minutes);
                        state.mark_dirty();
                    }
                    let mut smax = state.draft_config.bili.share_interval_max_minutes as f32;
                    let smax_txt = format!("最长 {:.0} 分", smax);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut smax,
                        30.0,
                        720.0,
                        15.0,
                        &smax_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.bili.share_interval_max_minutes = (smax.round() as u32)
                            .max(state.draft_config.bili.share_interval_min_minutes);
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "分享权重 (群 / 私聊)",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut wg = state.draft_config.bili.share_weight_group as f32;
                    let wg_txt = format!("群权重 {:.0}", wg);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut wg,
                        0.0,
                        10.0,
                        1.0,
                        &wg_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.bili.share_weight_group = wg.round() as u32;
                        state.mark_dirty();
                    }
                    let mut wp = state.draft_config.bili.share_weight_private as f32;
                    let wp_txt = format!("私聊权重 {:.0}", wp);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut wp,
                        0.0,
                        10.0,
                        1.0,
                        &wp_txt,
                        tp.accent_warm,
                    ) {
                        state.draft_config.bili.share_weight_private = wp.round() as u32;
                        state.mark_dirty();
                    }
                });
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let sess_lbl = if state.draft_config.bili.sessdata_set {
                format!(
                    "SESSDATA 已保存 ({})",
                    state.draft_config.bili.sessdata_hint
                )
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
                format!(
                    "bili_jct 已保存 ({})",
                    state.draft_config.bili.bili_jct_hint
                )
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

    // 卡片 B：抖音值守模块
    studio_card(ui, &tp, Some(tp.accent_warm), false, |ui| {
        card_heading(
            ui,
            &tp,
            "抖音值守巡航与分享策略 (douyin)",
            "独立浏览器配置文件隔离，按日上限与新号降频保护，支持私信回复与分享给主人",
        );

        ui.horizontal_wrapped(|ui| {
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.douyin.enabled,
                "启用抖音值守",
                tp.accent_warm,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.douyin.auto_browse,
                "定时自动刷推荐",
                tp.accent_primary,
            )
            .changed()
            {
                state.mark_dirty();
            }
            if toggle_pill_switch(
                ui,
                &mut state.draft_config.douyin.owner_dm,
                "回复主人抖音私信",
                tp.semantic_info,
            )
            .changed()
            {
                state.mark_dirty();
            }
        });

        ui.add_space(8.0);
        egui::Grid::new("ab_douyin_params_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "每日观看上限 / 每轮个数",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut mw = state.draft_config.douyin.max_watch_per_day as f32;
                    let mw_txt = format!("{:.0} 个/天", mw);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mw,
                        0.0,
                        120.0,
                        5.0,
                        &mw_txt,
                        tp.accent_warm,
                    ) {
                        state.draft_config.douyin.max_watch_per_day = mw.round() as u32;
                        state.mark_dirty();
                    }
                    let mut pr = state.draft_config.douyin.per_run as f32;
                    let pr_txt = format!("{:.0} 个/轮", pr);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut pr,
                        1.0,
                        10.0,
                        1.0,
                        &pr_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.douyin.per_run = pr.round() as u32;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "分享积极度",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("stingy", "克制"),
                        ("normal", "适中"),
                        ("proactive", "积极分享"),
                    ] {
                        let sel = state.draft_config.douyin.share_bias == id;
                        if action_pill_button(ui, None, lbl, tp.accent_warm, sel, ctx_info.elapsed)
                            .clicked()
                            && !sel
                        {
                            state.draft_config.douyin.share_bias = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "分享投递渠道",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [
                        ("douyin", "抖音私信"),
                        ("qq", "QQ 私聊"),
                        ("both", "两边都发"),
                    ] {
                        let sel = state.draft_config.douyin.share_to == id;
                        if action_pill_button(
                            ui,
                            None,
                            lbl,
                            tp.semantic_info,
                            sel,
                            ctx_info.elapsed,
                        )
                        .clicked()
                            && !sel
                        {
                            state.draft_config.douyin.share_to = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();
            });
    });

    ui.add_space(12.0);

    // 卡片 C：AI 翻唱
    studio_card(ui, &tp, Some(tp.accent_secondary), false, |ui| {
        card_heading(
            ui,
            &tp,
            "AI 翻唱模块 (RVC)",
            "支持按原唱音域自动变调、截副歌与调节人声/伴奏混音比例",
        );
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

        ui.add_space(8.0);
        egui::Grid::new("ab_song_params_grid")
            .num_columns(2)
            .spacing(vec2(14.0, 8.0))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "默认变调 / 最长语音",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut p = state.draft_config.song.pitch as f32;
                    let p_txt = format!("{:+.0} 半音", p);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut p,
                        -12.0,
                        12.0,
                        1.0,
                        &p_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.song.pitch = p.round() as i32;
                        state.mark_dirty();
                    }
                    let mut mv = state.draft_config.song.max_voice_sec as f32;
                    let mv_txt = format!("{:.0} 秒", mv);
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut mv,
                        15.0,
                        300.0,
                        15.0,
                        &mv_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.song.max_voice_sec = mv.round() as u32;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "人声 / 伴奏音量",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    let mut vv = state.draft_config.song.vocal_volume as f32;
                    let vv_txt = format!("人声 {vv:.1}");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut vv,
                        0.2,
                        2.0,
                        0.1,
                        &vv_txt,
                        tp.accent_secondary,
                    ) {
                        state.draft_config.song.vocal_volume = vv as f64;
                        state.mark_dirty();
                    }
                    let mut iv = state.draft_config.song.inst_volume as f32;
                    let iv_txt = format!("伴奏 {iv:.1}");
                    if themed_range_slider(
                        ui,
                        &tp,
                        &mut iv,
                        0.1,
                        2.0,
                        0.1,
                        &iv_txt,
                        tp.accent_primary,
                    ) {
                        state.draft_config.song.inst_volume = iv as f64;
                        state.mark_dirty();
                    }
                });
                ui.end_row();

                ui.label(bold_text(
                    "截取位置 / 下载源",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                ui.horizontal_wrapped(|ui| {
                    for (id, lbl) in [("auto", "自动副歌"), ("head", "从头截取")] {
                        let sel = state.draft_config.song.clip_start == id;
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
                            state.draft_config.song.clip_start = id.to_string();
                            state.mark_dirty();
                        }
                    }
                    for (id, lbl) in [
                        ("auto", "源:自动"),
                        ("cn", "源:国内镜像"),
                        ("off", "源:官方"),
                    ] {
                        let sel = state.draft_config.song.pypi_mirror == id;
                        if action_pill_button(
                            ui,
                            None,
                            lbl,
                            tp.semantic_info,
                            sel,
                            ctx_info.elapsed,
                        )
                        .clicked()
                            && !sel
                        {
                            state.draft_config.song.pypi_mirror = id.to_string();
                            state.mark_dirty();
                        }
                    }
                });
                ui.end_row();
            });
    });

    None
}
