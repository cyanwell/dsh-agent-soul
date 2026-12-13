use crate::api::ApiHub;
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{action_pill_button, block_card, bold_text, IconKind};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use serde_json::json;
use std::collections::BTreeMap;

pub fn render(
    ui: &mut Ui,
    api: &ApiHub,
    query: &mut String,
    responses: &BTreeMap<String, serde_json::Value>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.heading(RichText::new("插件社区商店").color(tp.text_primary));
    ui.label(
        RichText::new(
            "仅展示固定来源的目录信息。安装前 Core 会复核 Manifest、能力声明、哈希和审核记录。",
        )
        .size(type_scale::CAPTION)
        .color(tp.text_secondary),
    );
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("搜索插件")
                .size(type_scale::CAPTION)
                .color(tp.text_secondary),
        );
        ui.text_edit_singleline(query);
        if action_pill_button(
            ui,
            Some(IconKind::RefreshSync),
            "搜索与刷新目录",
            tp.accent_primary,
            true,
            elapsed,
        )
        .clicked()
        {
            let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
            api.fetch_dev_ecosystem("plugin-catalog", &format!("/api/plugins/catalog?q={q}"));
        }
    });

    // 真实渲染插件商店操作回执（install / reload / uninstall），不再静默吞掉成功或失败原因
    render_plugin_action_feedback(ui, responses, &tp);

    let catalog = responses.get("plugin-catalog");
    let catalog_is_mock = catalog
        .and_then(|v| v.get("mock"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if let Some(cat_val) = catalog {
        if is_error_response(cat_val) {
            ui.add_space(6.0);
            render_status_banner(
                ui,
                &tp,
                false,
                &format!("目录加载失败：{}", format_response_error(cat_val)),
            );
        }
    }

    let plugins = catalog
        .and_then(|v| v.get("items"))
        .and_then(|v| v.as_array());
    ui.add_space(8.0);
    if let Some(plugins) = plugins {
        if plugins.is_empty() {
            block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("未找到匹配插件，可调整搜索词后重新刷新目录。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_secondary),
                );
            });
        } else {
            // 严格固定列数：不按 chunk.len() 拉伸末行，保持全网格等宽齐整
            let avail_w = ui.available_width().max(280.0);
            let cols = if avail_w >= 900.0 {
                3
            } else if avail_w >= 580.0 {
                2
            } else {
                1
            };
            let items: Vec<&serde_json::Value> = plugins.iter().take(30).collect();
            for row in items.chunks(cols) {
                ui.columns(cols, |columns| {
                    for (idx, plugin) in row.iter().enumerate() {
                        render_plugin_card(
                            &mut columns[idx],
                            api,
                            plugin,
                            catalog_is_mock,
                            &tp,
                            elapsed,
                        );
                    }
                });
                ui.add_space(8.0);
            }
        }
    } else {
        block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text("目录尚未载入", type_scale::CAPTION, tp.text_primary));
                ui.label(
                    RichText::new("请刷新商店后查看可审计插件。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            });
        });
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new(if catalog_is_mock {
            "当前展示本地离线示例目录（禁止安装示例条目，卸载/重载仍可用于本机已安装插件）。"
        } else {
            "没有通过校验的已发布清单时，Core 会显示本地离线示例，且不会执行任何外部脚本。"
        })
        .size(12.0)
        .color(tp.text_muted),
    );
}

fn render_plugin_action_feedback(
    ui: &mut Ui,
    responses: &BTreeMap<String, serde_json::Value>,
    tp: &crate::theme::ThemePalette,
) {
    let entries = [
        ("plugin-install", "安装"),
        ("plugin-reload", "热重载"),
        ("plugin-uninstall", "卸载"),
    ];
    let mut rendered_any = false;
    for (key, label) in entries {
        if let Some(val) = responses.get(key) {
            if !rendered_any {
                ui.add_space(6.0);
                rendered_any = true;
            }
            let ok = !is_error_response(val);
            let plugin_id = val
                .get("pluginId")
                .or_else(|| val.get("result").and_then(|r| r.get("pluginId")))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty());
            let target = plugin_id.map(|id| format!(" [{id}]")).unwrap_or_default();
            let text = if ok {
                let detail = val
                    .get("message")
                    .or_else(|| val.get("result").and_then(|r| r.get("message")))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("执行完成");
                format!("插件{label}{target}：{detail}")
            } else {
                format!("插件{label}{target}失败：{}", format_response_error(val))
            };
            render_status_banner(ui, tp, ok, &text);
            ui.add_space(4.0);
        }
    }
}

fn render_status_banner(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    ok: bool,
    message: &str,
) {
    let accent = if ok { tp.semantic_ok } else { tp.semantic_err };
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        accent,
        if tp.is_light { 0.08 } else { 0.14 },
        if tp.is_light { 236 } else { 216 },
    );
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 148)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(
                egui::Label::new(RichText::new(message).size(12.0).color(accent)).wrap(),
            );
        });
}

fn is_error_response(val: &serde_json::Value) -> bool {
    val.get("ok").and_then(|v| v.as_bool()) == Some(false)
        || val
            .get("error")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty())
}

fn format_response_error(val: &serde_json::Value) -> String {
    let code = val
        .get("code")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let err = val
        .get("error")
        .or_else(|| val.get("message"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("操作被拒绝或服务不可用");
    match code {
        Some(c) if !err.contains(c) => format!("[{c}] {err}"),
        _ => err.to_string(),
    }
}

fn render_plugin_card(
    ui: &mut Ui,
    api: &ApiHub,
    plugin: &serde_json::Value,
    catalog_is_mock: bool,
    tp: &crate::theme::ThemePalette,
    elapsed: f32,
) {
    let id = plugin.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let revoked = plugin
        .get("revoked")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let installable = plugin
        .get("installable")
        .and_then(|v| v.as_bool())
        .unwrap_or(!catalog_is_mock);
    let can_install = !catalog_is_mock && installable && !revoked && !id.is_empty();
    let disable_reason = if revoked {
        Some("已吊销，禁止安装（建议立即卸载）")
    } else if catalog_is_mock {
        Some("离线示例条目，暂不可安装")
    } else if !installable {
        Some("缺少已审核发行清单，暂不可安装")
    } else {
        None
    };

    let card_accent = if revoked {
        tp.semantic_err
    } else {
        tp.accent_secondary
    };
    block_card(ui, tp, Some(card_accent), |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(bold_text(
            plugin.get("name").and_then(|v| v.as_str()).unwrap_or(id),
            14.0,
            tp.text_primary,
        ));
        ui.label(
            RichText::new(format!(
                "版本 {} · {}",
                plugin
                    .get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or("未知"),
                if id.is_empty() { "未命名" } else { id }
            ))
            .size(12.0)
            .color(tp.text_muted),
        );
        ui.add(
            egui::Label::new(
                RichText::new(
                    plugin
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("暂无说明"),
                )
                .size(12.5)
                .color(tp.text_secondary),
            )
            .wrap(),
        );
        if let Some(badges) = plugin.get("badges").and_then(|v| v.as_array()) {
            ui.horizontal_wrapped(|ui| {
                for badge in badges.iter().take(6) {
                    let label = badge
                        .get("label")
                        .and_then(|v| v.as_str())
                        .unwrap_or("审核记录");
                    ui.label(
                        RichText::new(format!("• {label}"))
                            .size(12.0)
                            .color(tp.accent_highlight),
                    );
                }
            });
        }
        if let Some(reason) = disable_reason {
            ui.label(
                RichText::new(reason)
                    .size(12.0)
                    .color(if revoked {
                        tp.semantic_err
                    } else {
                        tp.semantic_warn
                    }),
            );
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let install_resp = ui
                .add_enabled_ui(can_install, |ui| {
                    action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        "安装",
                        tp.accent_primary,
                        can_install,
                        elapsed,
                    )
                })
                .inner;
            let install_resp = if let Some(reason) = disable_reason {
                install_resp.on_disabled_hover_text(reason)
            } else {
                install_resp
            };
            if can_install && install_resp.clicked() {
                api.post_dev_ecosystem(
                    "plugin-install",
                    "/api/plugins/install",
                    json!({"pluginId": id, "confirmation": true}),
                );
            }
            if ui
                .add_enabled_ui(!id.is_empty(), |ui| {
                    action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "热重载",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                })
                .inner
                .clicked()
                && !id.is_empty()
            {
                api.post_dev_ecosystem(
                    "plugin-reload",
                    "/api/plugins/reload",
                    json!({"pluginId": id, "confirmation": true}),
                );
            }
            if ui
                .add_enabled_ui(!id.is_empty(), |ui| {
                    action_pill_button(
                        ui,
                        Some(IconKind::Lock),
                        "卸载",
                        if revoked {
                            tp.semantic_err
                        } else {
                            tp.semantic_warn
                        },
                        revoked,
                        elapsed,
                    )
                })
                .inner
                .clicked()
                && !id.is_empty()
            {
                api.post_dev_ecosystem(
                    "plugin-uninstall",
                    "/api/plugins/uninstall",
                    json!({"pluginId": id, "confirmation": true}),
                );
            }
        });
    });
}
