use super::live2d_pet_section::render_live2d_pet_section;
use super::model_profiles::render_provider_model_profiles_editor;
use super::soul_mechanisms_tab::render_soul_mechanisms_tab;
use super::ui_helpers::{
    collect_model_suggestions, glass_section_box, labeled_input_box, mini_badge, mini_chip,
    render_compact_theme_summary_bar, render_key_slot_field, render_provider_id_field,
    truncate_chars,
};
use super::{provider_retry_is_ready, select_settings_subtab, SettingsPanelState, SettingsSubTab};
use crate::api::ApiHub;
use crate::models::LlmProviderInfo;
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{action_pill_button, paint_icon, status_beacon, toggle_pill_switch, IconKind};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin,
    Rect, RichText, Sense, Stroke, StrokeKind, Ui,
};
use std::time::Instant;

pub(super) fn render_settings_header(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
    show_tabs: bool,
) {
    let tp = active_palette();
    let tabs: Vec<_> = SettingsSubTab::ALL
        .into_iter()
        .filter(|_| show_tabs)
        .map(|tab| {
            let short = match tab {
                SettingsSubTab::ModelAndCore => "模型",
                SettingsSubTab::HostsAndWorkspaces => "宿主",
                SettingsSubTab::MobilePairing => "手机",
                SettingsSubTab::SoulArk => "方舟",
                SettingsSubTab::ThemeCenter => "主题",
                SettingsSubTab::Notify => "通知",
                SettingsSubTab::DeveloperEcosystem => "开发者",
            };
            (short, state.sub_tab == tab, tab.accent())
        })
        .collect();
    let chosen = crate::ui_kit::compact_toolbar_header(
        ui,
        &tp,
        IconKind::Layers,
        "系统设置",
        &tabs,
        tp.accent_secondary,
        elapsed,
        |ui| {
            if show_tabs {
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    "向导",
                    tp.semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    state.wizard_open = true;
                    state.wizard_step = 0;
                    api.fetch_setup_status();
                    api.fetch_llm_providers();
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.refresh_all(api);
                }
            }
        },
    );
    if let Some(index) = chosen {
        if let Some(tab) = SettingsSubTab::ALL.into_iter().nth(index) {
            select_settings_subtab(api, state, tab);
        }
    }
}

pub(super) fn render_model_core_tab(ui: &mut Ui, api: &ApiHub, state: &mut SettingsPanelState, elapsed: f32) {
    let tp = active_palette();

    // ── 分区切换栏：模型与核心配置 / 灵魂机制 · 换气与自治 / Live2D 与桌宠浮窗 ──
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        if action_pill_button(
            ui,
            Some(IconKind::Layers),
            "模型与核心配置",
            tp.accent_primary,
            state.model_core_section == 0,
            elapsed,
        )
        .clicked()
        {
            state.model_core_section = 0;
        }
        if action_pill_button(
            ui,
            Some(IconKind::VitalPulse),
            "灵魂机制 · 换气与自治",
            tp.semantic_ok,
            state.model_core_section == 1,
            elapsed,
        )
        .on_hover_text("调节三档肺活量水位、换气压缩、退化守门、自主思考与 ECHO/HMM/《墨》引擎")
        .clicked()
        {
            state.model_core_section = 1;
            api.fetch_config();
        }
        if action_pill_button(
            ui,
            Some(IconKind::FloatingPet),
            "Live2D 与桌宠浮窗",
            tp.accent_highlight,
            state.model_core_section == 2,
            elapsed,
        )
        .on_hover_text("配置逐像素透明穿透、防误锁强制交互、功耗档位、全屏免打扰、老板键与显存预算")
        .clicked()
        {
            state.model_core_section = 2;
        }
    });
    ui.add_space(10.0);

    if state.model_core_section == 1 {
        render_soul_mechanisms_tab(ui, api, state, elapsed);
        return;
    }
    if state.model_core_section == 2 {
        render_live2d_pet_section(ui, state, elapsed);
        return;
    }

    // ── 0. 当前外观紧凑摘要条（52px 一行，一键直达主题中心） ───────────────
    render_compact_theme_summary_bar(ui, state, elapsed);
    ui.add_space(10.0);

    // ── 1. 供应商快速选择网格 ───────────────────────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "模型供应商快速选型 (支持 13+ 主流云端与本地免 Key 模型)",
                14.0,
                tp.text_primary,
            ));
            ui.label(
                RichText::new(format!("已载入 {} 家", state.providers.len()))
                    .size(12.0)
                    .color(tp.text_muted),
            );
        });
        ui.add_space(8.0);

        if state.providers.is_empty() {
            let retry_ready = provider_retry_is_ready(state.providers_last_fetch_at, Instant::now());
            if !state.providers_loading && retry_ready {
                state.providers_loading = true;
                state.providers_last_fetch_at = Some(Instant::now());
                api.fetch_llm_providers();
            }
            ui.horizontal_wrapped(|ui| {
                if let Some(error) = state
                    .providers_error
                    .as_deref()
                    .filter(|error| !error.trim().is_empty())
                {
                    ui.label(
                        RichText::new(format!(
                            "拉取供应商清单失败：{error}（可点击右侧重试，或直接于下方手动填写 Base URL 与 Model）"
                        ))
                        .size(12.2)
                        .color(tp.semantic_warn),
                    );
                } else {
                    ui.label(
                        RichText::new(
                            "正在从 Core 拉取供应商清单，或可直接于下方手动填写 Base URL 与 Model。",
                        )
                        .size(12.5)
                        .color(tp.text_muted),
                    );
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重试拉取",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.providers_loading = true;
                    state.providers_error = None;
                    state.providers_last_fetch_at = Some(Instant::now());
                    api.fetch_config();
                    api.fetch_llm_providers();
                }
            });
        } else {
            let mut providers_snapshot = state.providers.clone();
            // 内置预设在前，自定义供应商按创建时间排在末尾（基于服务端 custom / preset 标志，不硬编码内置 ID 表）
            providers_snapshot.sort_by(|a, b| {
                let (ac, bc) = (a.is_custom_provider(), b.is_custom_provider());
                if ac != bc {
                    return ac.cmp(&bc);
                }
                if ac && bc {
                    return a.created_at.cmp(&b.created_at);
                }
                std::cmp::Ordering::Equal
            });
            // LG-004：将 72px 供应商大框墙收敛为 32px 高密度紧凑流式胶囊带 + 同高「+ 自定义」按钮
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for p in &providers_snapshot {
                    let selected = state.selected_provider == p.id;
                    let is_custom = p.is_custom_provider();
                    let (card_resp, del_clicked) = render_provider_pill(ui, p, selected, is_custom);
                    if del_clicked {
                        state.pending_remove_provider = Some(p.id.clone());
                    } else if card_resp.double_clicked() && is_custom {
                        state.editing_custom_id = Some(p.id.clone());
                        state.custom_form_id = p.id.clone();
                        state.custom_form_name = p.name.clone();
                        state.custom_form_base_url = p.base_url.clone();
                        state.custom_form_protocol = p.protocol.clone();
                        state.custom_form_api_key.clear();
                        state.custom_form_models = p.models.clone();
                        state.custom_form_model.clear();
                        state.probed_models.clear();
                        state.probe_state = 0;
                        state.probe_error = None;
                        state.custom_form_error = None;
                        state.custom_form_open = true;
                    } else if card_resp.clicked() {
                        state.select_provider(p, api);
                    }
                }

                // 紧随胶囊带末尾：同高 32px「+ 自定义」紧凑胶囊按钮
                let add_galley = ui.painter().layout_no_wrap(
                    "+ 自定义".to_string(),
                    FontId::proportional(12.5),
                    tp.text_primary,
                );
                let add_w = (add_galley.size().x + 22.0).max(86.0).ceil();
                let (add_rect, add_resp) =
                    ui.allocate_exact_size(vec2(add_w, 32.0), Sense::click());
                let ah = crate::ui_motion::animate_bool(
                    ui.ctx(),
                    add_resp.id.with("prov_add_hov"),
                    add_resp.hovered(),
                    0.14,
                );
                if ui.is_rect_visible(add_rect) {
                    let p = ui.painter();
                    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 16 });
                    p.rect_filled(
                        add_rect,
                        cr,
                        palette::mix_color(
                            tp.bg_card,
                            tp.accent_primary,
                            0.04 + 0.10 * ah,
                            if tp.is_light { 234 } else { (196.0 + 32.0 * ah) as u8 },
                        ),
                    );
                    p.rect_stroke(
                        add_rect,
                        cr,
                        Stroke::new(
                            1.0_f32,
                            palette::mix_color(
                                tp.border_glass,
                                tp.accent_primary,
                                0.30 + 0.55 * ah,
                                (145.0 + 75.0 * ah) as u8,
                            ),
                        ),
                        StrokeKind::Inside,
                    );
                    p.galley(
                        pos2(
                            add_rect.center().x - add_galley.size().x * 0.5,
                            add_rect.center().y - add_galley.size().y * 0.5,
                        ),
                        add_galley,
                        if add_resp.hovered() {
                            tp.text_primary
                        } else {
                            tp.accent_primary
                        },
                    );
                }
                if add_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if add_resp
                    .on_hover_text(
                        "新增自定义 OpenAI / Anthropic / Gemini 兼容端点（双击已有自定义胶囊可编辑）",
                    )
                    .clicked()
                {
                    state.custom_form_open = true;
                    state.custom_form_error = None;
                    state.editing_custom_id = None;
                    state.custom_form_id.clear();
                    state.custom_form_name.clear();
                    state.custom_form_base_url.clear();
                    state.custom_form_api_key.clear();
                    state.custom_form_models.clear();
                    state.custom_form_model.clear();
                    state.probed_models.clear();
                    state.probe_state = 0;
                    state.probe_error = None;
                }
            });
        }
    });

    ui.add_space(12.0);

    // ── 2. 连接参数与零明文 API Key 配置 ────────────────────────────────────
    glass_section_box(ui, crate::theme::active_palette().semantic_ok, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "模型端点与安全凭据",
                14.0,
                tp.text_primary,
            ));
            if state.keyless {
                status_beacon(
                    ui,
                    "本地免 Key 模式",
                    crate::theme::active_palette().accent_highlight,
                    false,
                    elapsed,
                );
            } else if state.has_saved_key {
                let src_lbl = if state.saved_key_source.trim().is_empty()
                    || state.saved_key_source == "none"
                {
                    "已配置"
                } else {
                    state.saved_key_source.as_str()
                };
                status_beacon(
                    ui,
                    &format!("凭据已配置 ({src_lbl})"),
                    crate::theme::active_palette().semantic_ok,
                    false,
                    elapsed,
                );
            } else {
                status_beacon(
                    ui,
                    "尚未配置 API Key",
                    crate::theme::active_palette().semantic_warn,
                    false,
                    elapsed,
                );
            }

            ui.scope(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .on_hover_text("重新拉取当前模型配置、供应商列表与模型清单")
                .clicked()
                {
                    state.llm_form_dirty = false;
                    api.fetch_config();
                    api.fetch_llm_providers();
                    api.fetch_models();
                    if !state.selected_provider.trim().is_empty() {
                        api.fetch_llm_models(Some(state.selected_provider.clone()));
                    }
                }
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "同步模型",
                    tp.accent_highlight,
                    true,
                    elapsed,
                )
                .on_hover_text("探测当前端点可用模型并管理该供应商快捷模型清单")
                .clicked()
                {
                    state.sync_modal_open = true;
                    state.sync_state = 1;
                    state.sync_error = None;
                    let cur_provider = state.selected_provider.clone();
                    if state.managed_models.is_empty() {
                        state.managed_models = state
                            .providers
                            .iter()
                            .find(|p| p.id == cur_provider)
                            .map(|p| p.models.clone())
                            .unwrap_or_default();
                    }
                    state.managed_model_input.clear();
                    api.probe_models(
                        state.base_url.trim().to_string(),
                        state.api_key_input.trim().to_string(),
                        state.protocol.clone(),
                        cur_provider,
                    );
                }
                ui.add_space(6.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    if state.draft_probe_busy {
                        "探测中..."
                    } else {
                        "探测可用模型"
                    },
                    tp.accent_primary,
                    !state.draft_probe_busy && !state.base_url.trim().is_empty(),
                    elapsed,
                )
                .on_hover_text(
                    "保存前直接用当前 Base URL 与 API Key 探测上游模型及其上下文/模态能力",
                )
                .clicked()
                    && !state.draft_probe_busy
                    && !state.base_url.trim().is_empty()
                {
                    state.draft_probe_busy = true;
                    state.draft_probe_hint = None;
                    api.probe_models(
                        state.base_url.trim().to_string(),
                        state.api_key_input.trim().to_string(),
                        state.protocol.clone(),
                        state.selected_provider.clone(),
                    );
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("接口协议:")
                    .size(12.0)
                    .color(tp.text_secondary),
            );
            for pr in ["openai", "anthropic", "gemini"] {
                if mini_chip(
                    ui,
                    pr,
                    state.protocol.eq_ignore_ascii_case(pr),
                    tp.accent_secondary,
                )
                .clicked()
                {
                    state.protocol = pr.to_string();
                    state.llm_form_dirty = true;
                }
            }
            ui.add_space(10.0);
            toggle_pill_switch(
                ui,
                &mut state.keyless,
                "本地免 Key 模型 (Ollama / LM Studio)",
                crate::theme::active_palette().accent_highlight,
            );
        });

        ui.add_space(8.0);
        if ui.available_width() >= 560.0 {
            ui.columns(2, |cols| {
                render_provider_id_field(&mut cols[0], state);
                render_key_slot_field(&mut cols[1], state);
            });
        } else {
            render_provider_id_field(ui, state);
            render_key_slot_field(ui, state);
        }
        ui.add_space(3.0);
        ui.label(
            RichText::new(
                "说明：系统默认通过本机 Windows 加密密钥库按供应商独立保管，避免多供应商切换混用；高级用户也可指定环境变量引用，免密本地模型可留空。",
            )
            .size(12.0)
            .color(tp.text_muted),
        );

        ui.add_space(8.0);
        if ui.available_width() >= 480.0 {
            ui.columns(2, |cols| {
                if labeled_input_box(
                    &mut cols[0],
                    "Base URL (接口基础地址)",
                    &mut state.base_url,
                    "例如 https://api.deepseek.com 或 http://127.0.0.1:11434/v1",
                    false,
                ) {
                    state.llm_form_dirty = true;
                }
                if labeled_input_box(
                    &mut cols[1],
                    "Model (模型标识)",
                    &mut state.model,
                    "例如 deepseek-chat / claude-sonnet-4 / qwen2.5",
                    false,
                ) {
                    state.llm_form_dirty = true;
                }
            });
        } else {
            if labeled_input_box(
                ui,
                "Base URL (接口基础地址)",
                &mut state.base_url,
                "例如 https://api.deepseek.com 或 http://127.0.0.1:11434/v1",
                false,
            ) {
                state.llm_form_dirty = true;
            }
            if labeled_input_box(
                ui,
                "Model (模型标识)",
                &mut state.model,
                "例如 deepseek-chat / claude-sonnet-4 / qwen2.5",
                false,
            ) {
                state.llm_form_dirty = true;
            }
        }

        // 从所选供应商或 /api/llm/models 提供一键点选模型芯片
        let suggested_models = collect_model_suggestions(state);
        if !suggested_models.is_empty() {
            ui.add_space(7.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("快捷模型点选:")
                        .size(12.0)
                        .color(tp.text_muted),
                );
                for m in suggested_models.iter().take(48) {
                    if mini_chip(
                        ui,
                        m,
                        state.model == *m,
                        crate::theme::active_palette().semantic_ok,
                    )
                    .on_hover_text("点击填入默认模型栏（再点右侧「设为全局默认」立即生效）")
                    .clicked()
                    {
                        state.model = m.clone();
                        state.llm_form_dirty = true;
                    }
                }
                if !state.model.trim().is_empty() {
                    if state.is_global_default_model(&state.selected_provider, &state.model) {
                        crate::ui_kit::semantic_badge(ui, &tp, "当前全局默认", tp.semantic_ok);
                    } else if mini_chip(ui, "设为全局默认", false, tp.accent_primary)
                        .on_hover_text("立即将该供应商与模型写入全局配置，对所有新会话生效")
                        .clicked()
                        && !state.saving_config
                    {
                        let target = state.model.clone();
                        state.set_global_default_model(api, &target);
                    }
                }
            });
        }

        // API Key 密码掩码输入框（严格仅提交修改，绝不显示历史明文）
        if !state.keyless {
            ui.add_space(9.0);
            ui.horizontal_wrapped(|ui| {
                let (lr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    lr.center(),
                    13.0,
                    IconKind::Lock,
                    crate::theme::active_palette().semantic_warn,
                    elapsed,
                );
                ui.label(
                    RichText::new("API Key (留空保留当前已存密钥，仅填写新密钥时才提交覆盖)")
                        .size(12.0)
                        .color(tp.text_secondary),
                );
                if mini_chip(
                    ui,
                    if state.show_api_key {
                        "隐藏明文"
                    } else {
                        "临时显隐"
                    },
                    state.show_api_key,
                    crate::theme::active_palette().semantic_warn,
                )
                .clicked()
                {
                    state.show_api_key = !state.show_api_key;
                }
            });
            ui.add_space(4.0);
            let key_te_id = ui.make_persistent_id("settings_main_api_key_input");
            let key_focused = ui.memory(|m| m.has_focus(key_te_id));
            Frame::NONE
                .fill(tp.bg_input)
                .stroke(Stroke::new(
                    if key_focused { 1.4_f32 } else { 1.0_f32 },
                    if key_focused {
                        tp.accent_primary
                    } else {
                        tp.border_glass
                    },
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.api_key_input)
                                .id(key_te_id)
                                .text_color(tp.text_primary)
                                .frame(false)
                                .password(!state.show_api_key)
                                .hint_text(if state.has_saved_key {
                                    "已安全保存 (留空不修改；输入新密钥以替换)"
                                } else {
                                    "输入新 API Key (不落日志、保存后立即清空前端缓存)"
                                })
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        state.llm_form_dirty = true;
                    }
                });
        }

        // 草稿探测反馈条
        if let Some((hint, ok)) = &state.draft_probe_hint {
            ui.add_space(6.0);
            let col = if *ok {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            ui.label(
                RichText::new(hint.as_str())
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(col),
            );
        }

        // ── 2b. 逐模型能力精细自定义（多模态视觉 / 上下文窗口 / 最大输出 / 思考强度 / 关思考兼容）──
        render_provider_model_profiles_editor(ui, api, state, elapsed);
    });

    ui.add_space(12.0);

    // ── 2c. Wave 9 输入框 Beta 能力：意图预测 + 提示词增强（全部热生效） ──
    let selectable_pairs = collect_composer_beta_model_options(state);
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(ui.painter(), ir.center(), 14.0, IconKind::Sparkles, tp.accent_primary, elapsed);
            ui.label(crate::ui_kit::bold_text(
                "输入框意图预测 (Beta)",
                14.0,
                tp.text_primary,
            ));
            mini_badge(ui, "热生效", tp.semantic_ok);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                toggle_pill_switch(
                    ui,
                    &mut state.composer_intent_predict_enabled,
                    "开启意图预测",
                    tp.accent_primary,
                );
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "默认开启。空闲且输入框为空时在行内显示续写建议，按 Tab 采纳；可在下方配置预测模型（留空跟随当前生效模型）。",
            )
            .size(12.2)
            .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        render_composer_beta_model_picker(
            ui,
            "settings_composer_intent_predict_model",
            "预测模型",
            &mut state.composer_intent_predict_provider,
            &mut state.composer_intent_predict_model,
            &selectable_pairs,
            tp.accent_primary,
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("空闲触发延迟:")
                    .size(12.0)
                    .color(tp.text_muted),
            );
            for (ms, lbl) in [(400_u64, "400ms"), (650_u64, "650ms (默认)"), (1000_u64, "1000ms")] {
                if mini_chip(
                    ui,
                    lbl,
                    state.composer_intent_predict_idle_delay_ms == ms,
                    tp.accent_primary,
                )
                .clicked()
                {
                    state.composer_intent_predict_idle_delay_ms = ms;
                }
            }
        });
    });

    ui.add_space(10.0);

    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(ui.painter(), ir.center(), 14.0, IconKind::Sparkles, tp.accent_secondary, elapsed);
            ui.label(crate::ui_kit::bold_text(
                "输入框提示词增强 (Beta)",
                14.0,
                tp.text_primary,
            ));
            mini_badge(ui, "热生效", tp.semantic_ok);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                toggle_pill_switch(
                    ui,
                    &mut state.composer_prompt_enhance_enabled,
                    "开启提示词增强",
                    tp.accent_secondary,
                );
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "默认关闭。开启后在发送按钮旁显示一键增强按钮（Alt+Shift+E），结合项目与会话上下文增强提示词；可在下方配置增强模型。",
            )
            .size(12.2)
            .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        render_composer_beta_model_picker(
            ui,
            "settings_composer_prompt_enhance_model",
            "增强模型",
            &mut state.composer_prompt_enhance_provider,
            &mut state.composer_prompt_enhance_model,
            &selectable_pairs,
            tp.accent_secondary,
        );
    });

    ui.add_space(12.0);

    // ── 3. 核心运行参数 ─────────────────────────────────────────────────────
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.label(crate::ui_kit::bold_text(
            "核心运行参数与引擎开关",
            14.0,
            tp.text_primary,
        ));
        ui.add_space(8.0);

        let hl_steps = state.settings_highlight_key.as_deref() == Some("harness_max_steps");
        let steps_frame = if hl_steps {
            Frame::NONE
                .fill(palette::mix_color(tp.surface_1, tp.accent_primary, 0.10, 224))
                .stroke(Stroke::new(1.5_f32, tp.accent_primary))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(8, 6))
        } else {
            Frame::NONE
        };
        steps_frame.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("内置 Harness 默认步数上限 (单次任务步数):")
                        .size(12.5)
                        .color(if hl_steps { tp.accent_primary } else { tp.text_secondary }),
                );
                for (val, label) in [
                    (120_u32, "120 步"),
                    (300_u32, "300 步"),
                    (0_u32, "无限续航"),
                ] {
                    let acc = if val == 0 {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.accent_secondary
                    };
                    if mini_chip(ui, label, state.harness_max_steps == val, acc).clicked() {
                        state.harness_max_steps = val;
                    }
                }
                if hl_steps {
                    mini_badge(ui, "搜索定位", tp.accent_primary);
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.echo_sync_enabled,
                "ECHO 增量同步开关",
                crate::theme::active_palette().accent_highlight,
            );
            toggle_pill_switch(
                ui,
                &mut state.mo_ledger_enabled,
                "SQLite 《墨》主动记忆开关",
                crate::theme::active_palette().semantic_ok,
            );
            toggle_pill_switch(
                ui,
                &mut state.harness_parallel_ro,
                "只读工具并发批处理",
                tp.accent_secondary,
            );
            toggle_pill_switch(
                ui,
                &mut state.harness_bridge_soul,
                "桥接全部灵魂工具",
                tp.accent_primary,
            );
        });

        ui.add_space(12.0);

        // 保存按钮栏
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.saving_config {
                    "原子写入中..."
                } else {
                    "保存并原子生效"
                },
                crate::theme::active_palette().semantic_ok,
                true,
                elapsed,
            )
            .clicked()
                && !state.saving_config
            {
                state.submit_core_config(api);
            }

            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "打开首启 3 步向导",
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.wizard_open = true;
                state.wizard_step = 0;
                api.fetch_setup_status();
            }
        });

        // 上次保存读回校验与热生效/重启回执（严格依据后端 restart_required 诚实展示）
        if let Some(save) = &state.last_config_save {
            ui.add_space(8.0);
            let rb = save
                .read_back
                .as_ref()
                .map(|r| {
                    if r.matched {
                        format!(" · 磁盘读回校验通过 ({} 项一致)", r.checked)
                    } else {
                        " · 读回校验存在差异".to_string()
                    }
                })
                .unwrap_or_default();
            if save.ok {
                if save.restart_required.is_empty() {
                    ui.label(crate::ui_kit::bold_text(
                        format!(
                            "已落盘并实时热生效（无需重启） · 变更 {} 项{rb}",
                            save.changed.len()
                        ),
                        11.0,
                        crate::theme::active_palette().semantic_ok,
                    ));
                } else {
                    let fields: Vec<String> = save
                        .restart_required
                        .iter()
                        .map(|c| {
                            if c.label.trim().is_empty() {
                                c.key.clone()
                            } else {
                                format!("{} ({})", c.label, c.key)
                            }
                        })
                        .collect();
                    let mut trigger_restart = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "已落盘（变更 {} 项{rb}），以下 {} 项仍需重启 Core 生效：{}",
                                save.changed.len(),
                                save.restart_required.len(),
                                fields.join("、")
                            ))
                            .size(12.0)
                            .color(tp.semantic_warn),
                        );
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            if state.restarting_core {
                                "重启中..."
                            } else {
                                "一键重启 Core"
                            },
                            tp.semantic_warn,
                            !state.restarting_core,
                            elapsed,
                        )
                        .clicked()
                            && !state.restarting_core
                        {
                            trigger_restart = true;
                        }
                    });
                    if trigger_restart {
                        state.restarting_core = true;
                        api.restart_core();
                    }
                    if let Some(rn) = save
                        .restart_note
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        ui.label(RichText::new(rn).size(12.0).color(tp.text_muted));
                    }
                }
            } else {
                let err_note = save
                    .errors
                    .first()
                    .map(|e| format!("校验失败 [{}]: {}", e.field, e.message))
                    .unwrap_or_else(|| "配置未写入磁盘".to_string());
                ui.label(
                    RichText::new(err_note)
                        .size(12.0)
                        .color(crate::theme::active_palette().semantic_err),
                );
            }
        }
    });
}

/// LG-004：32px 高密度紧凑供应商胶囊（替代旧 72px 大框墙，无二次折射，内置自定义删除热区与完整悬停提示）。
fn render_provider_pill(
    ui: &mut Ui,
    p: &LlmProviderInfo,
    selected: bool,
    is_custom: bool,
) -> (egui::Response, bool) {
    let tp = active_palette();
    let h = 32.0_f32;
    let name = if p.name.is_empty() {
        p.id.as_str()
    } else {
        p.name.as_str()
    };
    let display_name = truncate_chars(name, 16);
    let badge_opt: Option<(&str, Color32)> = if p.active {
        Some(("使用中", tp.semantic_ok))
    } else if p.keyless {
        Some(("免Key", tp.accent_highlight))
    } else if p.configured {
        Some(("已配", tp.accent_secondary))
    } else {
        None
    };

    let name_font = if selected {
        FontId::new(12.5, crate::theme::font_family_bold())
    } else {
        FontId::proportional(12.5)
    };
    let name_galley = ui
        .painter()
        .layout_no_wrap(display_name, name_font, tp.text_primary);
    let badge_galley = badge_opt.map(|(txt, col)| {
        (
            ui.painter()
                .layout_no_wrap(txt.to_string(), FontId::proportional(12.0), col),
            col,
        )
    });
    let dot_w = 14.0_f32;
    let badge_w = badge_galley
        .as_ref()
        .map(|(g, _)| g.size().x + 14.0)
        .unwrap_or(0.0);
    let del_w = if is_custom { 22.0 } else { 0.0 };
    let total_w = (10.0 + dot_w + name_galley.size().x + badge_w + del_w + 10.0)
        .max(88.0)
        .ceil();

    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("prov_hov"), resp.hovered(), 0.14);
    let sel = crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("prov_sel"), selected, 0.18);

    let accent = if selected {
        tp.accent_primary
    } else if p.active {
        tp.semantic_ok
    } else if p.keyless {
        tp.accent_highlight
    } else {
        tp.accent_secondary
    };

    let mut del_clicked = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 16 });
        let fill = if sel > 0.04 {
            palette::mix_color(
                tp.bg_elevated,
                accent,
                if tp.is_light {
                    0.12
                } else {
                    0.20 * sel + 0.04 * hov
                },
                if tp.is_light { 244 } else { 226 },
            )
        } else {
            palette::mix_color(
                tp.bg_card,
                tp.bg_elevated,
                hov,
                if tp.is_light {
                    236
                } else {
                    (198.0 + 28.0 * hov) as u8
                },
            )
        };
        let border = if sel > 0.04 {
            palette::with_alpha(accent, (160.0 + 70.0 * sel) as u8)
        } else {
            palette::mix_color(
                tp.border_glass,
                accent,
                0.35 * hov,
                if tp.is_light { 140 } else { 128 },
            )
        };
        painter.rect_filled(rect, cr, fill);
        painter.rect_stroke(
            rect,
            cr,
            Stroke::new(if sel > 0.04 { 1.25_f32 } else { 0.9_f32 }, border),
            StrokeKind::Inside,
        );
        if sel > 0.04 {
            let blade_w = (rect.width() * 0.56).clamp(18.0, rect.width() - 20.0);
            painter.rect_filled(
                Rect::from_min_size(
                    pos2(rect.center().x - blade_w * 0.5, rect.bottom() - 2.0),
                    vec2(blade_w, 2.0),
                ),
                CornerRadius::same(1),
                accent,
            );
        }

        let dot_col = if p.active {
            tp.semantic_ok
        } else if p.keyless {
            tp.accent_highlight
        } else if p.configured {
            tp.accent_secondary
        } else {
            tp.text_muted
        };
        let mut cursor_x = rect.left() + 10.0;
        painter.circle_filled(pos2(cursor_x + 3.5, rect.center().y), 3.3, dot_col);
        cursor_x += dot_w;

        let text_col = if selected || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        };
        painter.galley(
            pos2(cursor_x, rect.center().y - name_galley.size().y * 0.5),
            name_galley.clone(),
            text_col,
        );
        cursor_x += name_galley.size().x + 6.0;

        if let Some((bg, col)) = badge_galley {
            let bw = bg.size().x + 8.0;
            let bh = 16.0_f32;
            let brect =
                Rect::from_min_size(pos2(cursor_x, rect.center().y - bh * 0.5), vec2(bw, bh));
            painter.rect_filled(
                brect,
                CornerRadius::same(8),
                palette::mix_color(tp.bg_input, col, 0.16, 212),
            );
            painter.galley(
                pos2(
                    brect.center().x - bg.size().x * 0.5,
                    brect.center().y - bg.size().y * 0.5,
                ),
                bg,
                col,
            );
        }

        if is_custom {
            let del_rect = Rect::from_center_size(
                pos2(rect.right() - 12.0, rect.center().y),
                vec2(16.0, 16.0),
            );
            let del = ui.interact(del_rect, resp.id.with("prov_del"), Sense::click());
            let dc = del_rect.center();
            painter.circle_filled(
                dc,
                6.5,
                if del.hovered() {
                    tp.semantic_warn
                } else {
                    palette::with_alpha(tp.bg_input, 200)
                },
            );
            painter.text(
                dc,
                Align2::CENTER_CENTER,
                "×",
                FontId::proportional(12.0),
                if del.hovered() {
                    tp.bg_void
                } else {
                    tp.text_secondary
                },
            );
            if del.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if del.on_hover_text("删除该自定义供应商").clicked() {
                del_clicked = true;
            }
        }
    }

    let model_hint = if p.default_model.is_empty() {
        p.protocol.as_str()
    } else {
        p.default_model.as_str()
    };
    let hover_tip = if is_custom {
        format!(
            "{} · {} · 默认模型：{}（单击选用 / 双击编辑）",
            name, p.protocol, model_hint
        )
    } else {
        format!("{} · {} · 默认模型：{}", name, p.protocol, model_hint)
    };
    let resp = resp.on_hover_text(hover_tip);
    (resp, del_clicked)
}

/// 汇总已配置/免 Key 供应商下可选的 `(provider_id, provider_name, model_id)` 列表供输入框 Beta 模型选择器使用。
fn collect_composer_beta_model_options(
    state: &SettingsPanelState,
) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut push_unique = |pid: &str, pname: &str, mid: &str| {
        let p = pid.trim();
        let m = mid.trim();
        if p.is_empty() || m.is_empty() {
            return;
        }
        if !out
            .iter()
            .any(|(ep, _, em)| ep.eq_ignore_ascii_case(p) && em == m)
        {
            let lbl = if pname.trim().is_empty() { p } else { pname.trim() };
            out.push((p.to_string(), lbl.to_string(), m.to_string()));
        }
    };
    for p in &state.providers {
        if !(p.configured || p.keyless || p.active) {
            continue;
        }
        if !p.default_model.trim().is_empty() {
            push_unique(&p.id, &p.name, &p.default_model);
        }
        for m in &p.models {
            push_unique(&p.id, &p.name, m);
        }
    }
    for m in &state.models {
        if !m.provider.trim().is_empty() && !m.id.trim().is_empty() {
            push_unique(&m.provider, &m.provider, &m.id);
        }
    }
    if !state.selected_provider.trim().is_empty() && !state.model.trim().is_empty() {
        push_unique(
            &state.selected_provider,
            &state.selected_provider,
            &state.model,
        );
    }
    out
}

/// 渲染输入框 Beta 功能的模型胶囊选择器（遵循设计系统规范，禁用原生 ComboBox；首项「跟随当前生效模型」+ 已配置可选模型列表）。
fn render_composer_beta_model_picker(
    ui: &mut Ui,
    id_salt: &str,
    label: &str,
    provider: &mut String,
    model: &mut String,
    options: &[(String, String, String)],
    accent: Color32,
) {
    let tp = active_palette();
    let is_follow = provider.trim().is_empty() && model.trim().is_empty();
    let selected_text = if is_follow {
        "跟随当前生效模型".to_string()
    } else if provider.trim().is_empty() {
        model.trim().to_string()
    } else if model.trim().is_empty() {
        format!("{} (默认模型)", provider.trim())
    } else {
        format!("{} / {}", provider.trim(), model.trim())
    };
    let open_id = ui.make_persistent_id(id_salt).with("picker_open");
    let mut is_open = ui.ctx().data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        ui.label(RichText::new(format!("{label}:")).size(12.2).color(tp.text_secondary));
        if mini_chip(ui, "跟随当前生效模型", is_follow, accent).clicked() {
            provider.clear();
            model.clear();
            is_open = false;
        }
        let toggle_lbl = format!(
            "{}  {}",
            truncate_chars(&selected_text, 30),
            if is_open { "收起" } else { "选择模型" }
        );
        if mini_chip(ui, &toggle_lbl, !is_follow || is_open, accent).clicked() {
            is_open = !is_open;
        }
    });

    if is_open {
        ui.add_space(6.0);
        Frame::NONE
            .fill(palette::mix_color(tp.bg_input, tp.surface_2, 0.35, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 120)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                if options.is_empty() {
                    ui.label(
                        RichText::new("暂未检测到已配置的模型，将自动跟随当前生效模型。")
                            .size(12.0)
                            .color(tp.text_muted),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for (pid, pname, mid) in options {
                            let chosen = provider.trim().eq_ignore_ascii_case(pid)
                                && model.trim() == mid.as_str();
                            let chip_lbl = truncate_chars(&format!("{pname} / {mid}"), 34);
                            if mini_chip(ui, &chip_lbl, chosen, accent).clicked() {
                                *provider = pid.clone();
                                *model = mid.clone();
                                is_open = false;
                            }
                        }
                    });
                }
            });
    }

    ui.ctx().data_mut(|d| d.insert_temp(open_id, is_open));
}
