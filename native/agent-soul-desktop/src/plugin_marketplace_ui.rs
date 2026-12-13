use crate::api::ApiHub;
use crate::theme::active_palette;
use crate::ui_kit::{action_pill_button, bold_text, IconKind};
use egui::{RichText, Ui};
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
        .color(tp.text_secondary),
    );
    ui.horizontal(|ui| {
        ui.label("搜索插件");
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
    let plugins = responses
        .get("plugin-catalog")
        .and_then(|v| v.get("items"))
        .and_then(|v| v.as_array());
    if let Some(plugins) = plugins {
        for plugin in plugins.iter().take(30) {
            let id = plugin.get("id").and_then(|v| v.as_str()).unwrap_or("");
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        bold_text(
                            plugin.get("name").and_then(|v| v.as_str()).unwrap_or(id),
                            14.0,
                            tp.text_primary,
                        ),
                    );
                    ui.label(
                        plugin
                            .get("version")
                            .and_then(|v| v.as_str())
                            .unwrap_or("版本未知"),
                    );
                });
                ui.label(
                    plugin
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("暂无说明"),
                );
                let badges = plugin.get("badges").and_then(|v| v.as_array());
                if let Some(badges) = badges {
                    ui.horizontal_wrapped(|ui| {
                        for badge in badges.iter().take(6) {
                            let label = badge
                                .get("label")
                                .and_then(|v| v.as_str())
                                .unwrap_or("审核记录");
                            ui.label(RichText::new(label).color(tp.semantic_ok));
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        "安装",
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.post_dev_ecosystem(
                            "plugin-install",
                            "/api/plugins/install",
                            json!({"pluginId":id,"confirmation":true}),
                        );
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "热重载",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.post_dev_ecosystem(
                            "plugin-reload",
                            "/api/plugins/reload",
                            json!({"pluginId":id,"confirmation":true}),
                        );
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Lock),
                        "卸载",
                        tp.semantic_warn,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.post_dev_ecosystem(
                            "plugin-uninstall",
                            "/api/plugins/uninstall",
                            json!({"pluginId":id,"confirmation":true}),
                        );
                    }
                });
            });
        }
    } else {
        ui.label("目录尚未载入，请刷新商店。");
    }
    ui.label(
        RichText::new(
            "没有通过校验的已发布清单时，Core 会显示本地离线示例，且不会执行任何外部脚本。",
        )
        .color(tp.text_muted),
    );
}
