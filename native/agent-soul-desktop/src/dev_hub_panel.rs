use crate::api::ApiHub;
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{action_pill_button, block_card, bold_text, toggle_pill_switch, IconKind};
use egui::{CornerRadius, FontId, Frame, Margin, RichText, Stroke, Ui};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[allow(clippy::too_many_arguments)]
pub fn render(
    ui: &mut Ui,
    api: &ApiHub,
    email: &mut String,
    developer_mode_enabled: &mut bool,
    debug_enabled: &mut bool,
    post: &mut String,
    responses: &BTreeMap<String, Value>,
    elapsed: f32,
) {
    let tp = active_palette();
    let status = responses.get("dev-account-status");
    let authenticated = status
        .and_then(|s| s.get("authenticated"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let debug_permission = status
        .and_then(|s| s.get("debugPermission"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let role_str = status
        .and_then(|s| s.get("user"))
        .and_then(|u| u.get("role"))
        .and_then(Value::as_str)
        .unwrap_or("未登录");
    let state_str = status
        .and_then(|s| s.get("state"))
        .and_then(Value::as_str)
        .unwrap_or("未刷新");
    let secret_backend = status
        .and_then(|s| s.get("secretStoreBackend"))
        .and_then(Value::as_str)
        .unwrap_or("未知");

    ui.heading(RichText::new("开发者账户与高级调试").color(tp.text_primary));
    ui.label(
        RichText::new(
            "登录状态由 Core 管理，刷新令牌保存在系统凭据存储中。登录不会自动授予本机调试权限。",
        )
        .size(type_scale::CAPTION)
        .color(tp.text_secondary),
    );
    ui.add_space(8.0);

    // ── 1. 账户登录与凭据生命周期卡片 ────────────────────────────────────
    block_card(ui, &tp, Some(tp.accent_primary), |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "开发者账户与设备授权",
                type_scale::BODY,
                tp.text_primary,
            ));
            ui.label(
                RichText::new(format!(
                    "状态：{state_str} · 角色：{role_str} · 凭据库：{secret_backend}"
                ))
                .size(12.0)
                .color(if authenticated {
                    tp.semantic_ok
                } else {
                    tp.text_secondary
                }),
            );
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("邮箱激活链接")
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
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
                    json!({"email": email.trim()}),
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
                    json!({"client": "native"}),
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
                api.fetch_dev_ecosystem("dev-debug-status", "/api/dev/debug/status");
            }
            if action_pill_button(
                ui,
                Some(IconKind::Lock),
                "登出账户",
                tp.semantic_warn,
                false,
                elapsed,
            )
            .on_hover_text("注销当前开发者登录态并清除本机缓存凭据与调试授权")
            .clicked()
            {
                api.post_dev_ecosystem("dev-logout", "/api/dev-account/logout", json!({}));
            }
        });

        // 邮箱激活回执展示
        if let Some(act) = responses.get("dev-email-activation") {
            ui.add_space(6.0);
            if is_err_value(act) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!("邮箱激活失败：{}", extract_err_detail(act)),
                );
            } else {
                let msg = act
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("已提交官网邮箱激活请求，请前往邮箱查收链接。");
                let portal = act
                    .get("portalUrl")
                    .and_then(Value::as_str)
                    .map(|u| format!("（官网入口：{u}）"))
                    .unwrap_or_default();
                render_feedback_strip(ui, &tp, true, &format!("{msg}{portal}"));
            }
        }

        // 设备码申请回执（含成功态 + 错误态 + 检查授权 + 取消授权）
        if let Some(flow) = responses.get("dev-device-start") {
            ui.add_space(6.0);
            if is_err_value(flow) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!("申请设备码失败：{}", extract_err_detail(flow)),
                );
            } else if let Some(code) = flow.get("userCode").and_then(Value::as_str) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        format!("设备码 {code}"),
                        type_scale::CAPTION,
                        tp.accent_highlight,
                    ));
                    if let Some(flow_id) = flow.get("flowId").and_then(Value::as_str) {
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
                            api.post_dev_ecosystem(
                                "dev-device-poll",
                                "/api/dev-account/device/poll",
                                json!({"flowId": flow_id}),
                            );
                        }
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "取消授权",
                        tp.text_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        api.post_dev_ecosystem(
                            "dev-device-cancel",
                            "/api/dev-account/device/cancel",
                            json!({}),
                        );
                    }
                    if let Some(uri) = flow.get("verificationUri").and_then(Value::as_str) {
                        ui.label(
                            RichText::new(format!("请在官网授权页面输入设备码：{uri}"))
                                .size(12.0)
                                .color(tp.text_secondary),
                        );
                    }
                });
            }
        }

        // 设备码轮询回执展示
        if let Some(poll) = responses.get("dev-device-poll") {
            ui.add_space(6.0);
            if is_err_value(poll) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!("设备授权轮询失败：{}", extract_err_detail(poll)),
                );
            } else if poll.get("pending").and_then(Value::as_bool) == Some(true) {
                let rem = poll
                    .get("remainingSec")
                    .and_then(Value::as_u64)
                    .map(|s| format!("（剩余约 {s} 秒）"))
                    .unwrap_or_default();
                let msg = poll
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("等待浏览器端确认设备授权…");
                render_feedback_strip(ui, &tp, true, &format!("{msg}{rem}"));
            } else if poll.get("authenticated").and_then(Value::as_bool) == Some(true) {
                render_feedback_strip(ui, &tp, true, "设备授权已通过，开发者登录态已生效。");
            }
        }

        if let Some(cancel_res) = responses.get("dev-device-cancel") {
            ui.add_space(4.0);
            let ok = !is_err_value(cancel_res);
            let text = if ok {
                "已取消当前设备码授权流程。".to_string()
            } else {
                format!("取消设备授权失败：{}", extract_err_detail(cancel_res))
            };
            render_feedback_strip(ui, &tp, ok, &text);
        }

        if let Some(logout_res) = responses.get("dev-logout") {
            ui.add_space(4.0);
            let ok = !is_err_value(logout_res);
            let text = if ok {
                "已退出开发者账户并清理本机缓存凭据。".to_string()
            } else {
                format!("登出失败：{}", extract_err_detail(logout_res))
            };
            render_feedback_strip(ui, &tp, ok, &text);
        }
    });

    ui.add_space(8.0);

    // ── 2. 本机开发者模式 & 最高级调试模式（服务端回执驱动，绝不提前假绿）──
    block_card(ui, &tp, Some(tp.accent_primary), |ui| {
        ui.set_min_width(ui.available_width());
        let dev_mode_now = *developer_mode_enabled;
        let debug_now = *debug_enabled;

        // 2a. 本机开发者模式显式开关（最高级调试的前置条件）
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "本机开发者模式",
                type_scale::CAPTION,
                if dev_mode_now {
                    tp.semantic_ok
                } else {
                    tp.text_primary
                },
            ));
            // 使用临时副本捕获点击意图，绝不提前改写本地状态；等服务端真实回执再同步
            let mut desired_dev = dev_mode_now;
            if toggle_pill_switch(
                ui,
                &mut desired_dev,
                "启用本机开发者模式",
                tp.accent_primary,
            )
            .changed()
            {
                api.post_dev_ecosystem(
                    "dev-developer-mode",
                    "/api/dev-account/developer-mode",
                    json!({"enabled": desired_dev}),
                );
            }
            if !authenticated {
                ui.label(
                    RichText::new("需先登录已认证的开发者账户")
                        .size(12.0)
                        .color(tp.text_muted),
                );
            }
        });
        if let Some(res) = responses.get("dev-developer-mode") {
            ui.add_space(4.0);
            if is_err_value(res) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!(
                        "本机开发者模式切换失败（已保持原状态）：{}",
                        extract_err_detail(res)
                    ),
                );
            } else {
                let on = res
                    .get("developerModeEnabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(dev_mode_now);
                render_feedback_strip(
                    ui,
                    &tp,
                    true,
                    if on {
                        "服务端已确认：本机开发者模式已开启。"
                    } else {
                        "服务端已确认：本机开发者模式已关闭（最高级调试同步关闭）。"
                    },
                );
            }
        }

        ui.add_space(6.0);

        // 2b. 最高级调试模式开关（要求已登录 + 已开启本机开发者模式）
        let can_enable_debug = authenticated && debug_permission && dev_mode_now;
        let debug_toggle_enabled = debug_now || can_enable_debug;
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "最高级调试模式",
                type_scale::CAPTION,
                if debug_now {
                    tp.semantic_ok
                } else {
                    tp.text_primary
                },
            ));
            let mut desired_debug = debug_now;
            let resp = ui
                .add_enabled_ui(debug_toggle_enabled, |ui| {
                    toggle_pill_switch(
                        ui,
                        &mut desired_debug,
                        "启用本机只读探针授权",
                        tp.accent_primary,
                    )
                })
                .inner;
            if debug_toggle_enabled && resp.changed() {
                api.post_dev_ecosystem(
                    "dev-highest-debug",
                    "/api/dev-account/highest-debug-mode",
                    json!({"enabled": desired_debug}),
                );
            }
            if !debug_toggle_enabled {
                let reason = if !authenticated {
                    "需先完成开发者账户登录"
                } else if !debug_permission {
                    "当前账号角色无调试权限（需 developer / maintainer / admin）"
                } else {
                    "请先开启上方「本机开发者模式」"
                };
                ui.label(RichText::new(reason).size(12.0).color(tp.semantic_warn));
            }
        });
        if let Some(res) = responses.get("dev-highest-debug") {
            ui.add_space(4.0);
            if is_err_value(res) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!(
                        "最高级调试模式切换失败（已回滚）：{}",
                        extract_err_detail(res)
                    ),
                );
            } else {
                let on = res
                    .get("highestDebugEnabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(debug_now);
                render_feedback_strip(
                    ui,
                    &tp,
                    true,
                    if on {
                        "服务端已确认：最高级调试模式已开启，可采集只读探针与脱敏诊断包。"
                    } else {
                        "服务端已确认：最高级调试模式已关闭。"
                    },
                );
            }
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "仅开发者账户、本机开发者模式与最高级调试授权同时有效时开放只读探针；所有受控动作遵循 Core write-manifest 与只读门控。",
            )
            .size(12.0)
            .color(tp.text_muted),
        );
    });

    ui.add_space(8.0);

    // ── 3. 只读探针与脱敏诊断包区块 ────────────────────────────────────────
    block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
        ui.set_min_width(ui.available_width());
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
                tp.accent_primary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.post_dev_ecosystem(
                    "dev-diagnostics-export",
                    "/api/dev/debug/export",
                    json!({"preview": true}),
                );
            }
        });

        if let Some(probe) = responses.get("dev-probe") {
            ui.add_space(8.0);
            if is_err_value(probe) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!("探针采集失败：{}", extract_err_detail(probe)),
                );
            } else {
                let probe_name = probe
                    .get("probe")
                    .and_then(Value::as_str)
                    .unwrap_or("status");
                let updated = probe.get("updatedAt").and_then(Value::as_str).unwrap_or("");
                let payload = probe
                    .get("selected")
                    .or_else(|| probe.get("snapshot"))
                    .unwrap_or(probe);
                let pretty =
                    serde_json::to_string_pretty(payload).unwrap_or_else(|_| payload.to_string());
                let preview: String = pretty.chars().take(900).collect();
                render_code_preview_box(
                    ui,
                    &tp,
                    &format!("探针回执 ({probe_name}) {updated}"),
                    &preview,
                );
            }
        }

        if let Some(export_res) = responses.get("dev-diagnostics-export") {
            ui.add_space(8.0);
            if is_err_value(export_res) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!("诊断包预览失败：{}", extract_err_detail(export_res)),
                );
            } else {
                let report = export_res.get("report").unwrap_or(export_res);
                let pretty =
                    serde_json::to_string_pretty(report).unwrap_or_else(|_| report.to_string());
                let preview: String = pretty.chars().take(900).collect();
                render_code_preview_box(
                    ui,
                    &tp,
                    "脱敏诊断包预览（本地生成，未上传云端）",
                    &preview,
                );
            }
        }
    });

    ui.add_space(8.0);

    // ── 4. gh CLI 一键向导与即时刷新 (?fresh=1) ───────────────────────────
    block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "gh CLI 一键向导",
                type_scale::BODY,
                tp.text_primary,
            ));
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
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "强制刷新 gh 状态",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .on_hover_text("跳过 60 秒缓存重新探测本机 gh CLI 与 git remote 状态 (?fresh=1)")
            .clicked()
            {
                api.fetch_dev_ecosystem("dev-gh-guide", "/api/dev/gh/guide?fresh=1");
            }
            ui.label(
                RichText::new("仅探测与生成建议命令，不代替用户执行 shell。")
                    .size(12.0)
                    .color(tp.text_muted),
            );
        });

        if let Some(guide) = responses.get("dev-gh-guide") {
            ui.add_space(8.0);
            if is_err_value(guide) {
                render_feedback_strip(
                    ui,
                    &tp,
                    false,
                    &format!("gh CLI 探测失败：{}", extract_err_detail(guide)),
                );
            } else {
                let st = guide.get("status").unwrap_or(guide);
                let installed = st
                    .get("installed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let gh_auth = st
                    .get("authenticated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let version = st
                    .get("version")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("未检测到");
                let account = st
                    .get("account")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("未登录");
                let protocol = st
                    .get("protocol")
                    .and_then(Value::as_str)
                    .unwrap_or("https");
                let dev_remote = st
                    .get("devRemote")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                render_feedback_strip(
                    ui,
                    &tp,
                    installed,
                    &format!(
                        "gh CLI：{} · 版本：{version} · 登录：{}{} · 协议：{protocol} · dev 远端：{dev_remote}",
                        if installed { "已安装" } else { "未安装" },
                        if gh_auth { "已认证 " } else { "未认证 " },
                        account
                    ),
                );
                if let Some(cmds) = guide.get("commands").and_then(Value::as_array) {
                    let cmd_lines: Vec<&str> = cmds.iter().filter_map(Value::as_str).collect();
                    if !cmd_lines.is_empty() {
                        ui.add_space(6.0);
                        render_code_preview_box(
                            ui,
                            &tp,
                            "建议执行命令（复制后自行在终端运行）",
                            &cmd_lines.join("\n"),
                        );
                    }
                }
            }
        }
    });

    ui.add_space(10.0);

    // ── 5. 固定双列卡片矩阵：dev 动态 & 共创者实时交流室 ──────────────────
    let avail_w = ui.available_width().max(300.0);
    let cols = if avail_w >= 680.0 { 2 } else { 1 };
    if cols == 2 {
        ui.columns(2, |columns| {
            render_dev_feed_column(&mut columns[0], api, responses, &tp, elapsed);
            render_dev_messages_column(&mut columns[1], api, post, responses, &tp, elapsed);
        });
    } else {
        render_dev_feed_column(ui, api, responses, &tp, elapsed);
        ui.add_space(8.0);
        render_dev_messages_column(ui, api, post, responses, &tp, elapsed);
    }
}

fn render_dev_feed_column(
    ui: &mut Ui,
    api: &ApiHub,
    responses: &BTreeMap<String, Value>,
    tp: &crate::theme::ThemePalette,
    elapsed: f32,
) {
    block_card(ui, tp, Some(tp.accent_primary), |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "dev 分支提交与 PR",
                type_scale::BODY,
                tp.text_primary,
            ));
            if action_pill_button(
                ui,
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
        });
        ui.add_space(6.0);
        render_items(ui, responses.get("dev-feed"), tp);
    });
}

fn render_dev_messages_column(
    ui: &mut Ui,
    api: &ApiHub,
    post: &mut String,
    responses: &BTreeMap<String, Value>,
    tp: &crate::theme::ThemePalette,
    elapsed: f32,
) {
    block_card(ui, tp, Some(tp.accent_secondary), |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "共创者实时交流室",
                type_scale::BODY,
                tp.text_primary,
            ));
            if action_pill_button(
                ui,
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
        });
        ui.add_space(6.0);
        render_items(ui, responses.get("dev-messages"), tp);
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::multiline(post)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("输入交流内容（发帖前将自动进行密钥与本机路径隐私扫描）"),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let can_post = !post.trim().is_empty();
            if ui
                .add_enabled_ui(can_post, |ui| {
                    action_pill_button(
                        ui,
                        Some(IconKind::Layers),
                        "隐私扫描后发帖",
                        tp.accent_primary,
                        can_post,
                        elapsed,
                    )
                })
                .inner
                .clicked()
                && can_post
            {
                api.post_dev_ecosystem(
                    "dev-message-post",
                    "/api/dev/messages",
                    json!({"body": post.trim()}),
                );
            }
            ui.label(
                RichText::new("发帖前 Core 会拦截密钥、私钥、令牌与本机绝对路径。")
                    .size(12.0)
                    .color(tp.text_muted),
            );
        });
        if let Some(post_res) = responses.get("dev-message-post") {
            ui.add_space(6.0);
            if is_err_value(post_res) {
                render_feedback_strip(
                    ui,
                    tp,
                    false,
                    &format!("发帖未通过：{}", extract_err_detail(post_res)),
                );
            } else {
                render_feedback_strip(ui, tp, true, "隐私扫描通过，消息已发布到共创者交流室。");
            }
        }
    });
}

fn render_items(ui: &mut Ui, response: Option<&Value>, tp: &crate::theme::ThemePalette) {
    if let Some(resp) = response {
        if is_err_value(resp) {
            render_feedback_strip(
                ui,
                tp,
                false,
                &format!("加载失败：{}", extract_err_detail(resp)),
            );
            return;
        }
    }
    let rows = response
        .and_then(|v| v.get("items"))
        .and_then(Value::as_array);
    if let Some(rows) = rows {
        if rows.is_empty() {
            ui.label(RichText::new("暂无内容").size(12.0).color(tp.text_muted));
        } else {
            for row in rows.iter().take(8) {
                let title = row
                    .get("title")
                    .or_else(|| row.get("body"))
                    .or_else(|| row.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("社区内容");
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("• {}", title.chars().take(240).collect::<String>()))
                            .size(12.5)
                            .color(tp.text_primary),
                    )
                    .wrap(),
                );
            }
        }
        if response
            .and_then(|v| v.get("mock"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            ui.label(
                RichText::new("当前展示本地离线示例")
                    .size(12.0)
                    .color(tp.text_muted),
            );
        }
    } else {
        ui.label(
            RichText::new("尚无动态数据，请刷新")
                .size(12.0)
                .color(tp.text_muted),
        );
    }
}

fn render_feedback_strip(ui: &mut Ui, tp: &crate::theme::ThemePalette, ok: bool, message: &str) {
    let accent = if ok { tp.semantic_ok } else { tp.semantic_err };
    let fill = palette::mix_color(
        tp.bg_glass_strong,
        accent,
        if tp.is_light { 0.08 } else { 0.14 },
        if tp.is_light { 236 } else { 214 },
    );
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 148)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 9 }))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(message).size(12.0).color(accent)).wrap());
        });
}

fn render_code_preview_box(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    title: &str,
    content: &str,
) {
    let fill = palette::with_alpha(tp.bg_input, if tp.is_light { 232 } else { 206 });
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.border_glass, 140),
        ))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(bold_text(title, 12.0, tp.text_primary));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(content)
                        .font(FontId::monospace(12.0))
                        .color(tp.text_secondary),
                )
                .wrap(),
            );
        });
}

fn is_err_value(val: &Value) -> bool {
    val.get("ok").and_then(Value::as_bool) == Some(false)
        || val
            .get("error")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
}

fn extract_err_detail(val: &Value) -> String {
    let code = val
        .get("code")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    let err = val
        .get("error")
        .or_else(|| val.get("message"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("请求失败或权限不足");
    match code {
        Some(c) if !err.contains(c) => format!("[{c}] {err}"),
        _ => err.to_string(),
    }
}
