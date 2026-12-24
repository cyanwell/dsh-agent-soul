use super::ui_helpers::{glass_section_box, labeled_input_box, mini_badge, mini_chip};
use super::SettingsPanelState;
use crate::api::ApiHub;
use crate::models::SoulArkResponse;
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, paint_icon, IconKind};
use egui::{vec2, Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};
use serde_json::Value;

// ═════════════════════════════════════════════════════════════════════════════
// 子页 4：Soul Ark 灵魂方舟迁徙中心（一键脱敏导出 + SHA-256 校验 + 安全恢复/预演）
// ═════════════════════════════════════════════════════════════════════════════

pub(super) fn render_soul_ark_tab(ui: &mut Ui, api: &ApiHub, state: &mut SettingsPanelState, elapsed: f32) {
    let tp = active_palette();

    // ── 1. 一键脱敏导出区 ───────────────────────────────────────────────────
    glass_section_box(ui, crate::theme::active_palette().accent_highlight, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                18.5,
                IconKind::ArkShield,
                crate::theme::active_palette().accent_highlight,
                elapsed,
            );
            ui.label(crate::ui_kit::bold_text(
                "Soul Ark 灵魂方舟迁徙中心",
                16.0,
                tp.text_primary,
            ));
            mini_badge(
                ui,
                "零凭据泄露认证",
                crate::theme::active_palette().semantic_ok,
            );
        });
        ui.add_space(5.0);
        ui.label(
            RichText::new("一键打包导出《墨》账本、会话归档、图谱元数据与主题偏好，全程剥离 API Key / Token 等敏感凭据并签发 SHA-256 完整性清单。")
                .size(12.0)
                .color(tp.text_secondary),
        );
        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() - 180.0).clamp(200.0, 420.0), 46.0),
                Layout::top_down(Align::Min),
                |ui| {
                    labeled_input_box(
                        ui,
                        "可选方舟标签 (label)",
                        &mut state.ark_export_label,
                        "例如 release-v2-backup 或 workstation-migrate",
                        false,
                    );
                },
            );
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(17.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::ArkShield),
                    if state.ark_export_busy {
                        "正在脱敏导出..."
                    } else {
                        "导出灵魂方舟"
                    },
                    crate::theme::active_palette().semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.ark_export_busy
                {
                    state.ark_export_busy = true;
                    let label = {
                        let s = state.ark_export_label.trim();
                        if s.is_empty() {
                            None
                        } else {
                            Some(s.to_string())
                        }
                    };
                    api.export_soul_ark(label);
                }
            });
        });

        if let Some(exp) = state.ark_last_export.clone() {
            ui.add_space(10.0);
            render_ark_result_card(ui, state, "最新导出回执", &exp, elapsed);
        }
    });

    ui.add_space(12.0);

    // ── 2. SHA-256 完整性校验 & 安全恢复/预演区 ──────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                16.0,
                IconKind::DualCoreShield,
                tp.accent_secondary,
                elapsed,
            );
            ui.label(crate::ui_kit::bold_text(
                "完整性 SHA-256 校验与安全恢复",
                14.0,
                tp.text_primary,
            ));
        });
        ui.add_space(5.0);
        ui.label(
            RichText::new("建议先执行「SHA-256 校验」与「演练预检 (Dry Run)」，确认零篡改与零凭据泄露后再执行正式恢复。")
                .size(12.0)
                .color(tp.text_secondary),
        );
        ui.add_space(9.0);

        ui.columns(2, |cols| {
            labeled_input_box(
                &mut cols[0],
                "灵魂方舟路径 (arkPath)",
                &mut state.ark_path_input,
                "输入方舟目录或压缩包路径（导出后将自动填入）",
                false,
            );
            labeled_input_box(
                &mut cols[1],
                "恢复目标目录 (可选 targetDir，留空为默认数据域)",
                &mut state.ark_target_dir_input,
                "留空则恢复至当前 AgentSoul 数据目录",
                false,
            );
        });

        ui.add_space(10.0);
        let has_path = !state.ark_path_input.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.ark_verify_busy {
                    "校验中..."
                } else {
                    "SHA-256 校验"
                },
                tp.accent_primary,
                has_path && !state.ark_verify_busy,
                elapsed,
            )
            .clicked()
                && has_path
                && !state.ark_verify_busy
            {
                state.ark_verify_busy = true;
                api.verify_soul_ark(state.ark_path_input.trim().to_string());
            }

            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.ark_import_busy {
                    "演练中..."
                } else {
                    "演练预检 (Dry Run)"
                },
                crate::theme::active_palette().semantic_warn,
                has_path && !state.ark_import_busy,
                elapsed,
            )
            .clicked()
                && has_path
                && !state.ark_import_busy
            {
                state.ark_import_busy = true;
                let target = {
                    let s = state.ark_target_dir_input.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(s.to_string())
                    }
                };
                api.import_soul_ark(state.ark_path_input.trim().to_string(), target, true);
            }

            if action_pill_button(
                ui,
                Some(IconKind::ArkShield),
                if state.ark_import_busy {
                    "恢复中..."
                } else {
                    "执行恢复"
                },
                crate::theme::active_palette().semantic_ok,
                has_path && !state.ark_import_busy,
                elapsed,
            )
            .clicked()
                && has_path
                && !state.ark_import_busy
            {
                state.ark_import_busy = true;
                let target = {
                    let s = state.ark_target_dir_input.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(s.to_string())
                    }
                };
                api.import_soul_ark(state.ark_path_input.trim().to_string(), target, false);
            }
        });

        if let Some(ver) = state.ark_last_verify.clone() {
            ui.add_space(10.0);
            render_ark_result_card(ui, state, "SHA-256 完整性校验报告", &ver, elapsed);
        }
        if let Some(imp) = state.ark_last_import.clone() {
            ui.add_space(10.0);
            let title = if imp.dry_run {
                "演练预检报告 (Dry Run · 0 写入)"
            } else {
                "正式恢复导入回执"
            };
            render_ark_result_card(ui, state, title, &imp, elapsed);
        }
    });
}

fn render_ark_result_card(
    ui: &mut Ui,
    state: &mut SettingsPanelState,
    heading: &str,
    ark: &SoulArkResponse,
    elapsed: f32,
) {
    let tp = active_palette();
    let leaks = ark.credential_leak_count.unwrap_or(0);
    let valid_flag = ark.valid.unwrap_or(ark.ok && ark.errors.is_empty());
    let healthy = ark.ok && valid_flag && !ark.blocked && leaks == 0 && ark.errors.is_empty();
    let accent = if healthy {
        crate::theme::active_palette().semantic_ok
    } else {
        crate::theme::active_palette().semantic_err
    };

    Frame::NONE
        .fill(palette::mix_color(tp.bg_input, accent, 0.08, 232))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 145)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    13.5,
                    if healthy {
                        IconKind::Check
                    } else {
                        IconKind::Error
                    },
                    accent,
                    elapsed,
                );
                ui.label(crate::ui_kit::bold_text(heading, 12.5, accent));
                if leaks == 0 {
                    mini_badge(
                        ui,
                        "零凭据泄露认证 (0 项)",
                        crate::theme::active_palette().semantic_ok,
                    );
                } else {
                    mini_badge(
                        ui,
                        &format!("检出凭据风险 {leaks} 项"),
                        crate::theme::active_palette().semantic_err,
                    );
                }
                if let Some(fc) = ark.files_checked {
                    mini_badge(
                        ui,
                        &format!("核验 {fc} 文件"),
                        crate::theme::active_palette().semantic_info,
                    );
                }
                if ark.dry_run {
                    mini_badge(ui, "Dry Run", crate::theme::active_palette().semantic_warn);
                }
                if ark.blocked {
                    mini_badge(
                        ui,
                        "已安全拦截",
                        crate::theme::active_palette().semantic_err,
                    );
                }
            });

            if let Some(path) = ark.ark_path.as_deref() {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("方舟路径:").size(12.0).color(tp.text_muted));
                    ui.label(
                        RichText::new(path)
                            .size(12.0)
                            .monospace()
                            .color(tp.text_primary),
                    );
                    if mini_chip(ui, "复制路径", false, tp.accent_secondary).clicked() {
                        ui.ctx().copy_text(path.to_string());
                        state.copied_hint =
                            Some(("已复制 Soul Ark 方舟路径".to_string(), elapsed + 2.2));
                    }
                });
            }

            if let Some(sha) = ark.manifest_sha256.as_deref() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Manifest SHA-256:")
                            .size(12.0)
                            .color(tp.text_muted),
                    );
                    ui.label(
                        RichText::new(sha)
                            .size(12.0)
                            .monospace()
                            .color(crate::theme::active_palette().accent_highlight),
                    );
                    if mini_chip(
                        ui,
                        "复制摘要",
                        false,
                        crate::theme::active_palette().accent_highlight,
                    )
                    .clicked()
                    {
                        ui.ctx().copy_text(sha.to_string());
                        state.copied_hint =
                            Some(("已复制 SHA-256 校验摘要".to_string(), elapsed + 2.2));
                    }
                });
            }

            if let Some(receipt) = ark.receipt_path.as_deref() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("恢复回执:").size(12.0).color(tp.text_muted));
                    ui.label(
                        RichText::new(receipt)
                            .size(12.0)
                            .monospace()
                            .color(tp.text_secondary),
                    );
                });
            }

            // 展开各类条数统计 counts
            if let Some(counts_obj) = ark.counts.as_ref().and_then(|v| v.as_object()) {
                if !counts_obj.is_empty() {
                    ui.add_space(7.0);
                    ui.horizontal_wrapped(|ui| {
                        for (k, v) in counts_obj {
                            let val_txt = match v {
                                Value::Number(n) => n.to_string(),
                                Value::String(s) => s.clone(),
                                Value::Bool(b) => if *b { "是" } else { "否" }.to_string(),
                                other => other.to_string(),
                            };
                            mini_badge(
                                ui,
                                &format!("{k}: {val_txt}"),
                                crate::theme::active_palette().semantic_info,
                            );
                        }
                    });
                }
            }

            // 任何篡改或异常项明确标红展示
            if !ark.errors.is_empty() {
                ui.add_space(7.0);
                for err in &ark.errors {
                    ui.label(
                        RichText::new(format!("异常项: {err}"))
                            .size(12.0)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                }
            } else if let Some(err) = ark.error.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("错误详情: {err}"))
                        .size(12.0)
                        .color(crate::theme::active_palette().semantic_err),
                );
            }
        });
}
