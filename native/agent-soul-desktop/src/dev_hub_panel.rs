use crate::api::ApiHub;
use crate::theme::{active_palette, type_scale};
use crate::ui_kit::{action_pill_button, bold_text, toggle_pill_switch, IconKind};
use egui::{RichText, Ui};
use serde_json::json;
use std::collections::BTreeMap;

pub fn render(
    ui: &mut Ui,
    api: &ApiHub,
    email: &mut String,
    debug_enabled: &mut bool,
    post: &mut String,
    responses: &BTreeMap<String, serde_json::Value>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.heading(RichText::new("开发者账户与高级调试").color(tp.text_primary));
    ui.label(
        RichText::new(
            "登录状态由 Core 管理，刷新令牌保存在系统凭据存储中。登录不会自动授予本机调试权限。",
        )
        .size(type_scale::CAPTION)
        .color(tp.text_secondary),
    );
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("邮箱激活链接");
        ui.text_edit_singleline(email);
        if action_pill_button(
            ui,
            Some(IconKind::Lock),
            "请求官网激活链接",
            tp.accent_primary,
            true,
            elapsed,
        )
        .clicked()
        {
            api.post_dev_ecosystem(
                "dev-email-activation",
                "/api/dev-account/email/activate",
                json!({"email": email}),
            );
        }
        if action_pill_button(
            ui,
            Some(IconKind::RefreshSync),
            "开始设备码登录",
            tp.accent_secondary,
            false,
            elapsed,
        )
        .clicked()
        {
            api.post_dev_ecosystem(
                "dev-device-start",
                "/api/dev-account/device/start",
                json!({"client":"native"}),
            );
        }
        if action_pill_button(
            ui,
            Some(IconKind::RefreshSync),
            "刷新账户状态",
            tp.text_secondary,
            false,
            elapsed,
        )
        .clicked()
        {
            api.fetch_dev_ecosystem("dev-account-status", "/api/dev-account/status");
        }
    });
    if let Some(flow) = responses.get("dev-device-start") {
        if let Some(code) = flow.get("userCode").and_then(|value| value.as_str()) {
            ui.horizontal(|ui| {
                ui.label(format!("设备码 {}", code));
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "检查设备授权",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    if let Some(flow_id) = flow.get("flowId").and_then(|value| value.as_str()) {
                        api.post_dev_ecosystem(
                            "dev-device-poll",
                            "/api/dev-account/device/poll",
                            json!({"flowId":flow_id}),
                        );
                    }
                }
                if let Some(uri) = flow.get("verificationUri").and_then(|value| value.as_str()) {
                    ui.label(format!("请在官网授权页面输入设备码。{}", uri));
                }
            });
        }
    }
    ui.add_space(8.0);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(bold_text("最高级调试模式", type_scale::CAPTION, if *debug_enabled { tp.semantic_ok } else { tp.text_primary }));
            if toggle_pill_switch(ui, debug_enabled, "启用本机授权", tp.accent_primary).changed() {
                api.post_dev_ecosystem("dev-highest-debug", "/api/dev-account/highest-debug-mode", json!({"enabled": *debug_enabled}));
            }
        });
        ui.label(RichText::new("仅开发者账户和本机授权同时有效时开放只读探针。受控动作遵循 Core write-manifest 与只读门控。")
            .size(type_scale::MICRO).color(tp.text_muted));
    });
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        for (label, path) in [
            (
                "实时租约与事件流",
                "/api/dev/debug/probe?probe=leases-events",
            ),
            (
                "换气 Prefix Cache 命中率",
                "/api/dev/debug/probe?probe=prefix-cache",
            ),
            ("ECHO 检索诊断", "/api/dev/debug/probe?probe=echo"),
        ] {
            if action_pill_button(
                ui,
                Some(IconKind::Layers),
                label,
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_dev_ecosystem("dev-probe", path);
            }
        }
        if action_pill_button(
            ui,
            Some(IconKind::ArkShield),
            "预览脱敏诊断包",
            tp.semantic_info,
            false,
            elapsed,
        )
        .clicked()
        {
            api.post_dev_ecosystem(
                "dev-diagnostics-export",
                "/api/dev/debug/export",
                json!({"preview":true}),
            );
        }
    });
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            bold_text("gh CLI 一键向导", type_scale::CAPTION, tp.text_primary),
        );
        if action_pill_button(
            ui,
            Some(IconKind::Layers),
            "探测版本、账号与 dev 远端",
            tp.accent_primary,
            false,
            elapsed,
        )
        .clicked()
        {
            api.fetch_dev_ecosystem("dev-gh-guide", "/api/dev/gh/guide");
        }
        ui.label(
            RichText::new("仅探测与生成建议命令，不代替用户执行 shell。")
                .size(type_scale::MICRO)
                .color(tp.text_muted),
        );
    });
    ui.add_space(10.0);
    ui.columns(2, |columns| {
        columns[0].heading("dev 分支提交与 PR");
        if action_pill_button(
            &mut columns[0],
            Some(IconKind::RefreshSync),
            "刷新 dev 动态",
            tp.accent_primary,
            false,
            elapsed,
        )
        .clicked()
        {
            api.fetch_dev_ecosystem("dev-feed", "/api/dev/feed");
        }
        render_items(&mut columns[0], responses.get("dev-feed"));
        columns[1].heading("共创者实时交流室");
        if action_pill_button(
            &mut columns[1],
            Some(IconKind::RefreshSync),
            "刷新交流内容",
            tp.accent_secondary,
            false,
            elapsed,
        )
        .clicked()
        {
            api.fetch_dev_ecosystem("dev-messages", "/api/dev/messages");
        }
        render_items(&mut columns[1], responses.get("dev-messages"));
        columns[1].text_edit_multiline(post);
        if action_pill_button(
            &mut columns[1],
            Some(IconKind::Layers),
            "隐私扫描后发帖",
            tp.accent_primary,
            true,
            elapsed,
        )
        .clicked()
        {
            api.post_dev_ecosystem(
                "dev-message-post",
                "/api/dev/messages",
                json!({"body":post}),
            );
        }
        columns[1].label(
            RichText::new("发帖前 Core 会拦截密钥、私钥、令牌与本机绝对路径。")
                .size(type_scale::MICRO)
                .color(tp.text_muted),
        );
    });
    if let Some(status) = responses.get("dev-account-status") {
        ui.label(
            RichText::new(format!(
                "账户状态：{}，权限：{}",
                status
                    .get("state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("未知"),
                status
                    .get("user")
                    .and_then(|v| v.get("role"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("未登录")
            ))
            .color(tp.text_secondary),
        );
    }
}

fn render_items(ui: &mut Ui, response: Option<&serde_json::Value>) {
    let rows = response
        .and_then(|v| v.get("items"))
        .and_then(|v| v.as_array());
    if let Some(rows) = rows {
        for row in rows.iter().take(8) {
            let title = row
                .get("title")
                .or_else(|| row.get("body"))
                .or_else(|| row.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("社区内容");
            ui.label(title.chars().take(240).collect::<String>());
        }
        if response
            .and_then(|v| v.get("mock"))
            .and_then(|v| v.as_bool())
            == Some(true)
        {
            ui.label("当前展示本地离线示例");
        }
    } else {
        ui.label("尚无动态数据，请刷新");
    }
}
