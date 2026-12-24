use super::ui_helpers::{glass_section_box, labeled_input_box, mini_badge, mini_chip};
use super::{SettingsPanelState, WorkspaceFormDraft};
use crate::api::ApiHub;
use crate::models::{HarnessHostItem, HarnessesResponse, HostLinkState};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, paint_glass_panel, paint_glass_panel_into_slot, paint_icon,
    paint_radial_glow, status_beacon, toggle_pill_switch, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, FontId, Frame, Id, Layout, Margin, Rect, RichText,
    Sense, Shape, Stroke, Ui,
};
use serde_json::{json, Map, Value};

const FIVE_HOSTS_SPEC: [(&str, &str, &str); 5] = [
    ("dsh", "DSH Desktop", "原生控制通道 + MCP + Turbo 加速"),
    (
        "antigravity",
        "Antigravity",
        "IDE Agent 原生 MCP + 专属工作区直投",
    ),
    (
        "claude-code",
        "Claude Code",
        "CLI MCP 记忆接入与联邦信箱协作",
    ),
    ("codex", "OpenAI Codex CLI", "CLI MCP 工具桥接与图记忆检索"),
    ("zcode", "ZCode", "多平台 MCP 协议与跨会话联邦协作"),
];

pub(super) fn render_hosts_workspaces_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    // ── 1. 五大平台宿主高定三态卡片网格 ─────────────────────────────────────
    glass_section_box(ui, crate::theme::active_palette().semantic_ok, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "5 大平台宿主接入矩阵 (严格三态分离)",
                14.0,
                tp.text_primary,
            ));
            if let Some(hr) = harnesses {
                mini_badge(
                    ui,
                    &format!(
                        "已接入 {} / 已安装 {}",
                        hr.connected_count, hr.installed_count
                    ),
                    crate::theme::active_palette().semantic_ok,
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重新探测宿主",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_harnesses();
                }
            });
        });

        ui.add_space(10.0);

        let cards = resolve_five_hosts(harnesses);
        let avail_w = ui.available_width().max(320.0);
        let cols = if avail_w >= 860.0 {
            3
        } else if avail_w >= 540.0 {
            2
        } else {
            1
        };
        let gap = 9.0_f32;
        let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(200.0);

        for chunk in cards.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (id, display_name, desc, link_state) in chunk {
                    let (state_col, state_txt) = match link_state {
                        HostLinkState::Connected => {
                            (crate::theme::active_palette().semantic_ok, "已接入控制通道")
                        }
                        HostLinkState::InstalledOnly => (
                            crate::theme::active_palette().semantic_warn,
                            "本机已安装·待接入",
                        ),
                        HostLinkState::NotInstalled => (tp.text_muted, "未检测到安装"),
                    };
                    let (rect, _) = ui.allocate_exact_size(vec2(card_w, 140.0), Sense::hover());
                    paint_glass_panel(
                        ui.painter(),
                        rect,
                        13.0,
                        palette::mix_color(tp.bg_card, state_col, 0.06, 232),
                        state_col,
                        *link_state != HostLinkState::NotInstalled,
                    );
                    // 左侧 3px 宿主三态发光指示条
                    let bar = Rect::from_min_size(
                        pos2(rect.left() + 3.0, rect.top() + 14.0),
                        vec2(3.0, (rect.height() - 28.0).max(16.0)),
                    );
                    ui.painter().rect_filled(
                        bar.expand2(vec2(1.5, 1.5)),
                        CornerRadius::same(3),
                        palette::with_alpha(
                            state_col,
                            if *link_state == HostLinkState::NotInstalled {
                                22
                            } else {
                                52
                            },
                        ),
                    );
                    ui.painter().rect_filled(
                        bar,
                        CornerRadius::same(2),
                        palette::with_alpha(
                            state_col,
                            if *link_state == HostLinkState::NotInstalled {
                                96
                            } else {
                                225
                            },
                        ),
                    );

                    let mut c_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(16.0, 14.0)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    c_ui.horizontal(|ui| {
                        ui.label(crate::ui_kit::bold_text(
                            *display_name,
                            14.0,
                            tp.text_primary,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            mini_badge(ui, state_txt, state_col);
                        });
                    });
                    c_ui.add_space(6.0);
                    c_ui.label(RichText::new(*desc).size(12.0).color(tp.text_secondary));
                    c_ui.add_space(12.0);
                    let copy_key = Id::new(("host_mcp_copied", *id));
                    let copied_until: f32 = c_ui
                        .ctx()
                        .data(|d| d.get_temp::<f32>(copy_key).unwrap_or(-1.0));
                    let just_copied = elapsed < copied_until;
                    if action_pill_button(
                        &mut c_ui,
                        Some(if just_copied {
                            IconKind::Check
                        } else {
                            IconKind::PluginCube
                        }),
                        if just_copied {
                            "已复制到剪贴板"
                        } else {
                            "一键复制 MCP 接入配置"
                        },
                        if just_copied || *link_state == HostLinkState::Connected {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            crate::theme::active_palette().semantic_info
                        },
                        just_copied || *link_state != HostLinkState::NotInstalled,
                        elapsed,
                    )
                    .clicked()
                    {
                        let snippet = build_host_mcp_snippet(id);
                        ui.ctx().copy_text(snippet);
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(copy_key, elapsed + 2.2));
                        state.copied_hint = Some((
                            format!("已复制 {display_name} 的零隐私 MCP 接入配置到剪贴板"),
                            elapsed + 3.0,
                        ));
                    }
                }
            });
            ui.add_space(10.0);
        }
    });

    ui.add_space(12.0);

    // ── 2. 宿主专属通信工作区配置卡 (GET/POST /api/federation/workspaces) ──
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "宿主专属通信工作区配置",
                14.0,
                tp.text_primary,
            ));
            for h in ["antigravity", "dsh", "native"] {
                let online = state
                    .fed_workspaces
                    .as_ref()
                    .and_then(|fw| fw.host_workspaces.get(h))
                    .map(|c| c.online)
                    .unwrap_or(false);
                let lbl = if online {
                    format!("{h} (在线)")
                } else {
                    h.to_string()
                };
                if mini_chip(
                    ui,
                    &lbl,
                    state.active_ws_host == h,
                    if online {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.accent_secondary
                    },
                )
                .clicked()
                {
                    state.active_ws_host = h.to_string();
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新路由映射",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_federation_workspaces();
                }
            });
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "为每个宿主绑定专属通信工作区、项目 ID 与默认承接会话；当目标会话失效时可按工作区自动自愈拉起新会话承接跨平台任务。",
            )
            .size(12.0)
            .color(tp.text_secondary),
        );

        // 当前宿主在线与活跃会话提示
        if let Some(hw) = state
            .fed_workspaces
            .as_ref()
            .and_then(|fw| fw.host_workspaces.get(&state.active_ws_host))
        {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                status_beacon(
                    ui,
                    if hw.online {
                        "宿主在线"
                    } else {
                        "宿主离线 (支持信箱兜底)"
                    },
                    if hw.online {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.text_muted
                    },
                    hw.online,
                    elapsed,
                );
                if let Some(live_sid) = hw.live_session_id.as_deref().filter(|s| !s.is_empty()) {
                    mini_badge(
                        ui,
                        &format!("当前活跃会话: {live_sid}"),
                        tp.accent_secondary,
                    );
                }
            });
        }

        ui.add_space(9.0);
        let host_key = state.active_ws_host.clone();
        let draft = state
            .ws_drafts
            .entry(host_key.clone())
            .or_insert_with(|| WorkspaceFormDraft {
                auto_heal: true,
                ..Default::default()
            });

        ui.columns(2, |cols| {
            labeled_input_box(
                &mut cols[0],
                "专属通信工作区目录 (workspace)",
                &mut draft.workspace,
                "填入该宿主专属协作工作区路径 (留空使用默认)",
                false,
            );
            labeled_input_box(
                &mut cols[1],
                "默认承接会话 ID (defaultSessionId)",
                &mut draft.default_session_id,
                "可选固定会话 ID；失效时由 autoHeal 自动拉起新会话",
                false,
            );
        });
        ui.add_space(7.0);
        ui.columns(2, |cols| {
            labeled_input_box(
                &mut cols[0],
                "项目 ID (projectId，Antigravity 可选)",
                &mut draft.project_id,
                "可选项目标识",
                false,
            );
            labeled_input_box(
                &mut cols[1],
                "工作区 ID (workspaceId，DSH 可选)",
                &mut draft.workspace_id,
                "可选 DSH workspaceId",
                false,
            );
        });
        ui.add_space(8.0);
        toggle_pill_switch(
            ui,
            &mut draft.auto_heal,
            "目标会话不存在或归档时自动自愈拉起新会话 (autoHeal)",
            crate::theme::active_palette().semantic_ok,
        );

        let save_payload = json!({
            "host": host_key,
            "workspace": draft.workspace.trim(),
            "projectId": draft.project_id.trim(),
            "workspaceId": draft.workspace_id.trim(),
            "defaultSessionId": draft.default_session_id.trim(),
            "autoHeal": draft.auto_heal,
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if state.saving_workspace {
                    "保存中..."
                } else {
                    "保存工作区配置"
                },
                crate::theme::active_palette().semantic_ok,
                true,
                elapsed,
            )
            .clicked()
                && !state.saving_workspace
            {
                state.saving_workspace = true;
                api.save_federation_workspace(save_payload);
            }

            if action_pill_button(
                ui,
                Some(IconKind::Play),
                if state.show_deliver_test {
                    "收起定向投递测试"
                } else {
                    "测试跨宿主定向投递"
                },
                crate::theme::active_palette().accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.show_deliver_test = !state.show_deliver_test;
            }
        });

        // 可选折叠：跨宿主定向投递测试（对接 POST /api/federation/deliver）
        if state.show_deliver_test {
            ui.add_space(9.0);
            Frame::NONE
                .fill(tp.bg_input)
                .stroke(Stroke::new(1.0_f32, tp.border_glass))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "向宿主 {} 发送定向协作消息 (触发真实路由与自愈拉起验证)",
                            state.active_ws_host
                        ))
                        .size(12.0)
                        .color(tp.text_secondary),
                    );
                    ui.add_space(5.0);
                    Frame::NONE
                        .fill(tp.bg_card)
                        .stroke(Stroke::new(1.0_f32, tp.border_glass))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(9, 6))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.deliver_test_message)
                                    .frame(false)
                                    .hint_text("输入定向投递正文...")
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    ui.add_space(6.0);
                    let can_send =
                        !state.deliver_busy && !state.deliver_test_message.trim().is_empty();
                    if action_pill_button(
                        ui,
                        Some(IconKind::Play),
                        if state.deliver_busy {
                            "投递中..."
                        } else {
                            "执行真实定向投递"
                        },
                        crate::theme::active_palette().accent_secondary,
                        can_send,
                        elapsed,
                    )
                    .clicked()
                        && can_send
                    {
                        state.deliver_busy = true;
                        let ws_d = state
                            .ws_drafts
                            .get(&state.active_ws_host)
                            .cloned()
                            .unwrap_or_default();
                        let mut obj = Map::new();
                        obj.insert("host".into(), json!(state.active_ws_host));
                        obj.insert("from".into(), json!("native-desktop"));
                        obj.insert("message".into(), json!(state.deliver_test_message.trim()));
                        obj.insert("autoHeal".into(), json!(ws_d.auto_heal));
                        if !ws_d.workspace.trim().is_empty() {
                            obj.insert("workspace".into(), json!(ws_d.workspace.trim()));
                        }
                        if !ws_d.default_session_id.trim().is_empty() {
                            obj.insert("sessionId".into(), json!(ws_d.default_session_id.trim()));
                        }
                        api.deliver_federation_session(Value::Object(obj));
                    }

                    if let Some(dr) = &state.last_deliver_res {
                        ui.add_space(6.0);
                        let col = if dr.ok && dr.delivered {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            crate::theme::active_palette().semantic_warn
                        };
                        let txt = if dr.ok && dr.delivered {
                            format!(
                                "投递成功: host={} · 通道={} · 会话={} · 自愈={}",
                                dr.host.as_deref().unwrap_or("--"),
                                dr.channel.as_deref().unwrap_or("--"),
                                dr.resolved_session_id.as_deref().unwrap_or("--"),
                                if dr.healed { "是" } else { "否" }
                            )
                        } else {
                            format!(
                                "未直投: {}",
                                dr.error.as_deref().unwrap_or("宿主离线或已入队信箱")
                            )
                        };
                        ui.label(RichText::new(txt).size(12.0).color(col));
                    }
                });
        }

        // 活跃路由映射摘要
        if let Some(fw) = &state.fed_workspaces {
            if let Some(st) = &fw.stats {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "路由投递统计: 总计 {} · 成功 {} · 自愈 {} · 离线入队 {} · 失败 {}",
                        st.total_deliveries, st.succeeded, st.healed, st.queued_offline, st.failed
                    ))
                    .size(12.0)
                    .color(tp.text_muted),
                );
            }
            if !fw.routes.is_empty() {
                ui.add_space(6.0);
                for r in fw.routes.iter().take(6) {
                    ui.label(
                        RichText::new(format!(
                            "[{}] {}  |  承接会话: {}  |  自愈次数: {}",
                            r.host,
                            if r.workspace.is_empty() {
                                "(默认工作区)"
                            } else {
                                r.workspace.as_str()
                            },
                            r.last_resolved_session_id,
                            r.healed_count
                        ))
                        .size(12.0)
                        .monospace()
                        .color(tp.text_secondary),
                    );
                }
            }
        }
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// 子页 3：手机配对与远程通道
// ═════════════════════════════════════════════════════════════════════════════

pub(super) fn render_mobile_pairing_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut SettingsPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let ps = state.pairing_status.as_ref();
    let remote = ps.and_then(|s| s.remote_acp.as_ref());
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "移动端远程灵魂 · ACP v1 与记忆同步",
                14.0,
                tp.text_primary,
            ));
            let mut active = remote.is_some_and(|r| r.enabled);
            if toggle_pill_switch(ui, &mut active, "ACP 远程通道", tp.accent_secondary).clicked()
            {
                api.toggle_remote_acp(active);
            }
        });
        let counts = remote.cloned().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                ("在线连接", counts.active_connections),
                ("活跃远程会话", counts.active_sessions),
                ("待批手机审批", counts.pending_approvals),
            ] {
                crate::ui_kit::semantic_badge(
                    ui,
                    &tp,
                    &format!("{label} {value}"),
                    tp.accent_secondary,
                );
            }
            crate::ui_kit::semantic_badge(
                ui,
                &tp,
                if counts.memsync_enabled {
                    "MEMSYNC 同步"
                } else {
                    "MEMSYNC 关闭"
                },
                if counts.memsync_enabled {
                    tp.semantic_ok
                } else {
                    tp.text_muted
                },
            );
        });
        if let Some((base, ws_path)) = counts.lan_urls.iter().find_map(|u| {
            let parsed = url::Url::parse(u).ok()?;
            let host = parsed.host_str()?;
            let port = parsed.port_or_known_default()?;
            Some((
                format!(
                    "{}://{}:{}",
                    if parsed.scheme() == "https" {
                        "wss"
                    } else {
                        "ws"
                    },
                    if host.contains(':') && !host.starts_with('[') {
                        format!("[{host}]")
                    } else {
                        host.to_string()
                    },
                    port
                ),
                counts.ws_path.as_str(),
            ))
        }) {
            let ws = format!("{base}{ws_path}");
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&ws)
                        .monospace()
                        .size(12.0)
                        .color(tp.accent_secondary),
                );
                if mini_chip(ui, "复制 WS 地址", false, tp.accent_secondary).clicked() {
                    ui.ctx().copy_text(ws.clone());
                    state.copied_hint = Some((format!("已复制 ACP 地址 {ws}"), elapsed + 2.5));
                }
            });
        } else {
            ui.label(
                RichText::new("暂无局域网地址，连接局域网后会显示 ACP 地址")
                    .size(12.0)
                    .color(tp.text_muted),
            );
        }
    });
    ui.add_space(10.0);
    let is_running = ps.map(|s| s.enabled && s.started).unwrap_or(false);
    let reason = ps.and_then(|s| s.reason.as_deref()).unwrap_or("");
    let accent = if is_running {
        crate::theme::active_palette().semantic_ok
    } else {
        crate::theme::active_palette().semantic_warn
    };

    // ── 1. 远程通道运行态横幅 ──────────────────────────────────────────────
    glass_section_box(ui, accent, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::ui_kit::bold_text(
                "手机远程配对通道运行态",
                14.0,
                tp.text_primary,
            ));
            status_beacon(
                ui,
                if is_running {
                    "远程通道在线"
                } else if reason == "OFF_BY_CONFIG" {
                    "按配置关闭 (OFF_BY_CONFIG)"
                } else {
                    "未启动"
                },
                accent,
                is_running,
                elapsed,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "刷新通道状态",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    api.fetch_pairing_status();
                }
            });
        });

        ui.add_space(7.0);
        if !is_running {
            let guide = ps
                .and_then(|s| s.hint.as_deref())
                .filter(|s| !s.is_empty())
                .unwrap_or(
                    "手机远程配对通道当前未启用 (例如 OFF_BY_CONFIG)。如需用手机局域网安全连接，请在 config.json 中启用远程聊天通道 (chat.enabled = true) 并重启 Core。",
                );
            ui.label(
                RichText::new(guide)
                    .size(12.5)
                    .color(crate::theme::active_palette().semantic_warn),
            );
        } else if let Some(s) = ps {
            let port_str = s
                .port
                .map(|p| p.to_string())
                .unwrap_or_else(|| "--".to_string());
            ui.label(
                RichText::new(format!(
                    "监听端口: {port_str}  |  鉴权模式: {}  |  已配对设备: {} 台",
                    s.auth.as_deref().unwrap_or("pair"),
                    s.devices.len()
                ))
                .size(12.5)
                .color(tp.text_primary),
            );
            if !s.urls.is_empty() {
                ui.add_space(6.0);
                for url in &s.urls {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(url.as_str())
                                .size(12.5)
                                .monospace()
                                .color(tp.accent_secondary),
                        );
                        if mini_chip(ui, "复制地址", false, tp.accent_secondary).clicked() {
                            ui.ctx().copy_text(url.clone());
                            state.copied_hint =
                                Some((format!("已复制访问地址 {url}"), elapsed + 2.5));
                        }
                    });
                }
            }
        }
    });

    ui.add_space(12.0);

    // ── 2. 6 枚独立发光暗玻璃数字瓦片配对码卡片 ─────────────────────────────
    glass_section_box(ui, tp.accent_primary, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.5,
                IconKind::Lock,
                tp.accent_primary,
                elapsed,
            );
            ui.label(crate::ui_kit::bold_text(
                "一次性 6 位手机配对码",
                16.0,
                tp.text_primary,
            ));
        });
        ui.add_space(12.0);

        let code_raw = state
            .pairing_code
            .as_ref()
            .and_then(|c| c.code.as_deref())
            .unwrap_or("");
        let has_code = !code_raw.is_empty();
        let chars: Vec<char> = code_raw.chars().collect();
        let tile_accent = if has_code {
            crate::theme::active_palette().semantic_ok
        } else {
            tp.accent_primary
        };

        let chamber_slot = ui.painter().add(Shape::Noop);
        let chamber_inner = Frame::NONE
            .inner_margin(Margin::symmetric(20, 22))
            .show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 4.0).max(220.0));
                ui.vertical_centered(|ui| {
                    // 6 枚独立发光暗玻璃数字瓦片（3 + 星辉分隔双点 + 3，响应式自适应宽度）
                    let avail_w = ui.available_width().max(240.0);
                    let tile_w = ((avail_w - 86.0) / 6.0).clamp(36.0, 62.0);
                    let tile_h = (tile_w * 1.28).clamp(52.0, 78.0);
                    let gap = 9.0_f32;
                    let mid_gap = 22.0_f32;
                    let total_row_w = tile_w * 6.0 + gap * 4.0 + mid_gap;
                    let (row_rect, _) =
                        ui.allocate_exact_size(vec2(total_row_w, tile_h + 6.0), Sense::hover());

                    if ui.is_rect_visible(row_rect) {
                        let p = ui.painter();
                        let breath = 0.5 + 0.5 * (elapsed * 2.2).sin();

                        // 有配对码时在瓦片组后铺一层极淡中央极光氛围光晕
                        if has_code {
                            paint_radial_glow(
                                p,
                                row_rect.center(),
                                (total_row_w * 0.42).max(90.0),
                                crate::theme::active_palette().semantic_ok,
                                (22.0 + 14.0 * breath) as u8,
                            );
                        }

                        let mut x = row_rect.left();
                        let y = row_rect.top() + 3.0;
                        for idx in 0..6 {
                            if idx == 3 {
                                // 3-3 中央垂直星辉双点分隔
                                let sep_x = x + mid_gap * 0.5;
                                let sep_col = if has_code {
                                    palette::with_alpha(
                                        crate::theme::active_palette().semantic_ok,
                                        185,
                                    )
                                } else {
                                    palette::with_alpha(tp.text_muted, 110)
                                };
                                p.circle_filled(pos2(sep_x, y + tile_h * 0.36), 2.4, sep_col);
                                p.circle_filled(pos2(sep_x, y + tile_h * 0.64), 2.4, sep_col);
                                x += mid_gap;
                            }

                            let trect = Rect::from_min_size(pos2(x, y), vec2(tile_w, tile_h));
                            if has_code {
                                p.rect_filled(
                                    trect.expand(2.2),
                                    CornerRadius::same(15),
                                    palette::with_alpha(tile_accent, (16.0 + 12.0 * breath) as u8),
                                );
                            }
                            let tile_fill = if has_code {
                                palette::mix_color(tp.bg_elevated, tile_accent, 0.11, 240)
                            } else {
                                palette::with_alpha(tp.bg_card, 215)
                            };
                            paint_glass_panel(p, trect, 13.0, tile_fill, tile_accent, has_code);

                            let ch_str = chars
                                .get(idx)
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "-".to_string());
                            let font_sz = (tile_w * 0.56).clamp(22.0, 34.0);
                            p.text(
                                trect.center() + vec2(0.0, 1.0),
                                Align2::CENTER_CENTER,
                                ch_str,
                                FontId::monospace(font_sz),
                                if has_code {
                                    tp.text_primary
                                } else {
                                    tp.text_muted
                                },
                            );

                            x += tile_w;
                            if idx != 2 && idx != 5 {
                                x += gap;
                            }
                        }
                    }

                    ui.add_space(12.0);
                    let sub = if let Some(c) = &state.pairing_code {
                        let ttl = c
                            .ttl_sec
                            .map(|t| format!("有效时长 {t} 秒"))
                            .unwrap_or_default();
                        let exp = c
                            .expires_at
                            .as_deref()
                            .map(|e| format!(" · 过期时间 {e}"))
                            .unwrap_or_default();
                        format!("单次有效，使用后自动焚毁 · {ttl}{exp}")
                    } else if let Some(pend) = ps.and_then(|s| s.pending_code.as_ref()) {
                        format!(
                            "当前存在待使用配对码 (剩余尝试 {} 次)",
                            pend.attempts_left.unwrap_or(0)
                        )
                    } else {
                        "点击下方「生成 6 位配对码」，在手机浏览器输入完成安全绑定".to_string()
                    };
                    ui.label(RichText::new(sub).size(12.0).color(tp.text_secondary));
                });
            });
        paint_glass_panel_into_slot(
            ui.painter(),
            chamber_slot,
            chamber_inner.response.rect,
            15.0,
            palette::mix_color(tp.bg_input, tile_accent, 0.045, 232),
            tile_accent,
            has_code,
        );

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.pairing_code_busy {
                    "生成中..."
                } else {
                    "生成 6 位配对码"
                },
                crate::theme::active_palette().semantic_ok,
                true,
                elapsed,
            )
            .clicked()
                && !state.pairing_code_busy
            {
                state.pairing_code_busy = true;
                api.create_pairing_code();
            }

            let copy_code_key = Id::new("pairing_code_just_copied");
            let code_copied_until: f32 = ui
                .ctx()
                .data(|d| d.get_temp::<f32>(copy_code_key).unwrap_or(-1.0));
            let code_just_copied = elapsed < code_copied_until;
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                if code_just_copied {
                    "已复制配对码"
                } else {
                    "复制配对码"
                },
                if code_just_copied {
                    crate::theme::active_palette().semantic_ok
                } else {
                    crate::theme::active_palette().semantic_info
                },
                code_just_copied || has_code,
                elapsed,
            )
            .clicked()
                && has_code
            {
                ui.ctx().copy_text(code_raw.to_string());
                ui.ctx()
                    .data_mut(|d| d.insert_temp(copy_code_key, elapsed + 2.2));
                state.copied_hint = Some(("已复制 6 位配对码到剪贴板".to_string(), elapsed + 2.5));
            }
        });
    });

    ui.add_space(12.0);

    // ── 3. 已配对设备清单与一键吊销 ─────────────────────────────────────────
    glass_section_box(ui, tp.accent_secondary, |ui| {
        let devices = ps.map(|s| s.devices.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(crate::ui_kit::bold_text(
                format!("已配对手机设备 ({})", devices.len()),
                14.0,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !devices.is_empty()
                    && action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        if state.pairing_revoke_busy {
                            "吊销中..."
                        } else {
                            "全部吊销"
                        },
                        crate::theme::active_palette().semantic_err,
                        false,
                        elapsed,
                    )
                    .clicked()
                    && !state.pairing_revoke_busy
                {
                    state.pairing_revoke_busy = true;
                    api.revoke_pairing_device(None);
                }
            });
        });

        ui.add_space(8.0);
        if devices.is_empty() {
            ui.label(
                RichText::new("当前没有已配对的手机设备。")
                    .size(12.5)
                    .color(tp.text_muted),
            );
        } else {
            let mut revoke_id: Option<String> = None;
            for dev in &devices {
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_card, 210))
                    .stroke(Stroke::new(1.0_f32, tp.border_glass))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(crate::ui_kit::bold_text(
                                    if dev.label.is_empty() {
                                        dev.id.as_str()
                                    } else {
                                        dev.label.as_str()
                                    },
                                    12.5,
                                    tp.text_primary,
                                ));
                                ui.label(
                                    RichText::new(format!(
                                        "ID: {}  |  配对: {}  |  最后活跃: {}",
                                        dev.id,
                                        dev.created_at.as_deref().unwrap_or("--"),
                                        dev.last_seen_at.as_deref().unwrap_or("--")
                                    ))
                                    .size(12.0)
                                    .monospace()
                                    .color(tp.text_muted),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Close),
                                    "吊销",
                                    crate::theme::active_palette().semantic_err,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                    && !state.pairing_revoke_busy
                                {
                                    revoke_id = Some(dev.id.clone());
                                }
                            });
                        });
                    });
                ui.add_space(6.0);
            }
            if let Some(id) = revoke_id {
                state.pairing_revoke_busy = true;
                api.revoke_pairing_device(Some(id));
            }
        }
    });
}

pub(super) fn resolve_five_hosts(
    harnesses: Option<&HarnessesResponse>,
) -> Vec<(&'static str, &'static str, &'static str, HostLinkState)> {
    FIVE_HOSTS_SPEC
        .iter()
        .map(|&(id, name, desc)| {
            let matched: Option<&HarnessHostItem> = harnesses.and_then(|hr| {
                hr.harnesses.iter().find(|item| {
                    item.id.eq_ignore_ascii_case(id) || item.name.to_ascii_lowercase().contains(id)
                })
            });
            let st = matched
                .map(|m| m.link_state())
                .unwrap_or(HostLinkState::NotInstalled);
            (id, name, desc, st)
        })
        .collect()
}

/// 生成零隐私、标准通用的 MCP 接入配置 JSON 片段（仅含本机回环端点与占位符，绝不含任何真实路径或密钥）。
pub(super) fn build_host_mcp_snippet(host_id: &str) -> String {
    match host_id {
        "codex" => format!(concat!(
            "# AgentSoul v4 MCP 接入配置 (Codex CLI)\n",
            "[mcp_servers.agent-soul]\n",
            "url = \"http://127.0.0.1:7310/mcp\"\n",
            "http_headers = {{ \"X-Soul-Token\" = \"<YOUR_SOUL_TOKEN>\" }}\n"
        )),
        _ => serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "agent-soul": {
                    "type": "streamable-http",
                    "url": "http://127.0.0.1:7310/mcp",
                    "headers": {
                        "X-Soul-Token": "<YOUR_SOUL_TOKEN>"
                    },
                    "note": format!("AgentSoul v4 MCP for {host_id}")
                }
            }
        }))
        .unwrap_or_default(),
    }
}
