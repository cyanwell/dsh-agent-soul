use super::{
    ellipse_pts, filter_chip, paint_arc_line, paint_bezier_comet, paint_canvas_pill,
    paint_canvas_tech_grid, paint_dashed_line, paint_glow_core_orb, paint_starfield_dots,
    quad_bezier_points, render_chip_badge, render_inline_icon, render_panel_header,
    render_section_title, themed_glass_card, PanelsState,
};
use crate::api::{ApiHub, FederationExtraEvent};
use crate::models::{FederationPeer, FederationSendRequest};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, bold_text, micro_pill_button, paint_glass_panel, paint_icon,
    status_beacon, toggle_pill_switch, IconKind,
};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    RichText, ScrollArea, Sense, Shape, Stroke, Ui,
};
use serde_json::Value;
use std::f32::consts::{FRAC_PI_2, TAU};

// ════════════════════════════════════════════════════════════════════════════
// ⑤ 跨平台联邦星图 (`Federation`)
// ════════════════════════════════════════════════════════════════════════════

pub fn render_federation_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();
    let online_peers = state
        .fed_peers
        .iter()
        .filter(|p| p.status == "online")
        .count();

    render_panel_header(
        ui,
        IconKind::FederationMesh,
        "跨平台联邦星图",
        "多平台联邦星际节点连线画布、实时状态矩阵与跨端协作消息派发",
        crate::theme::active_palette().seal_red,
        elapsed,
        |ui| {
            status_beacon(
                ui,
                &format!("{} 在线 / {} 节点", online_peers, state.fed_peers.len()),
                if online_peers > 0 {
                    crate::theme::active_palette().semantic_ok
                } else {
                    tp.accent_primary
                },
                online_peers > 0,
                elapsed,
            );
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新星图",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                api.fetch_federation_peers();
                api.fetch_federation_messages();
                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
            }
        },
    );
    ui.add_space(10.0);

    if let Some(err) = state.fed_error.as_deref() {
        themed_glass_card(
            ui,
            Some(crate::theme::active_palette().semantic_err),
            |ui| {
                ui.horizontal(|ui| {
                    render_inline_icon(
                        ui,
                        IconKind::Error,
                        14.0,
                        crate::theme::active_palette().semantic_err,
                        elapsed,
                    );
                    ui.label(
                        RichText::new(format!("联邦接口异常: {err}"))
                            .size(12.5)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                });
            },
        );
        ui.add_space(8.0);
    }

    ScrollArea::vertical()
        .id_salt("federation_panel_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // ── 顶部全宽原生 GPU 矢量「多平台联邦星际节点连线画布」 ────────
            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                ui.horizontal(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Galaxy,
                        "多平台联邦星际节点拓扑（点击任意节点切换目标与信箱）",
                        tp.accent_primary,
                        elapsed,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        render_chip_badge(
                            ui,
                            &format!("当前目标: {}", state.fed_target),
                            crate::theme::active_palette().semantic_ok,
                        );
                    });
                });
                ui.add_space(8.0);
                if crate::theme::is_tide_arc_shell() {
                    let codes = ["01", "02", "03", "04", "05", "06"];
                    let default_peers = [
                        ("native", "AgentSoul 原生", "在线"),
                        ("dsh", "DSH 工作台", "待命"),
                        ("antigravity", "Antigravity", "在线"),
                        ("codex", "Codex CLI", "待命"),
                        ("claude", "Claude Code", "待命"),
                        ("mobile", "移动端伴侣", "离线"),
                    ];
                    let peer_rows: Vec<(String, String, String, bool)> = if state.fed_peers.is_empty() {
                        default_peers
                            .iter()
                            .map(|(id, name, st)| (id.to_string(), name.to_string(), st.to_string(), *st == "在线"))
                            .collect()
                    } else {
                        state
                            .fed_peers
                            .iter()
                            .take(6)
                            .map(|p| {
                                let online = p.status == "online";
                                let status = if online { "ONLINE" } else { "STANDBY" }.to_string();
                                let display = if p.label.trim().is_empty() {
                                    p.id.clone()
                                } else {
                                    p.label.clone()
                                };
                                (p.id.clone(), display, status, online)
                            })
                            .collect()
                    };
                    let selected_idx = peer_rows
                        .iter()
                        .position(|(id, _, _, _)| id == &state.fed_target)
                        .unwrap_or(0);
                    let star_nodes: Vec<crate::tide_r2::FederationStarNode<'_>> = peer_rows
                        .iter()
                        .enumerate()
                        .map(|(idx, (_, name, status, online))| crate::tide_r2::FederationStarNode {
                            code: codes.get(idx).copied().unwrap_or("00"),
                            name: name.as_str(),
                            status: status.as_str(),
                            online: *online,
                        })
                        .collect();
                    if let Some(clicked_idx) =
                        crate::tide_r2::render_federation_hub_starmap(ui, &star_nodes, selected_idx)
                    {
                        if let Some((peer_id, _, _, _)) = peer_rows.get(clicked_idx) {
                            state.fed_target = peer_id.clone();
                            state.fed_inbox_peer = peer_id.clone();
                            api.fetch_federation_inbox(peer_id.clone());
                        }
                    }
                } else if let Some(peer_id) =
                    draw_federation_star_map(ui, &state.fed_peers, &state.fed_target, elapsed)
                {
                    state.fed_target = peer_id.clone();
                    state.fed_inbox_peer = peer_id.clone();
                    api.fetch_federation_inbox(peer_id);
                }
            });

            ui.add_space(12.0);

            // ── 下方响应式布局：>= 760px 左右双栏，< 760px 单列垂直堆叠；消除写死 520px 溢出 ──
            let total_w = ui.available_width();
            if total_w >= 760.0 {
                let gap = 14.0_f32;
                let left_w = ((total_w - gap) * 0.42).clamp(280.0, (total_w - gap - 320.0).max(280.0));
                let right_w = (total_w - left_w - gap).max(320.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(left_w, 0.0),
                        Layout::top_down(Align::LEFT),
                        |ui| render_federation_nodes_column(ui, api, state, elapsed),
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        vec2(right_w, 0.0),
                        Layout::top_down(Align::LEFT),
                        |ui| render_federation_dispatch_and_inbox(ui, api, state, elapsed),
                    );
                });
            } else {
                render_federation_nodes_column(ui, api, state, elapsed);
                ui.add_space(12.0);
                render_federation_dispatch_and_inbox(ui, api, state, elapsed);
            }
        });
}

fn render_federation_nodes_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    render_section_title(
        ui,
        IconKind::FederationMesh,
        "联邦节点矩阵",
        crate::theme::active_palette().seal_red,
        elapsed,
    );
    ui.add_space(8.0);

    let defaults = [
        ("dsh", "DSH", "ws-push"),
        ("antigravity", "Antigravity", "mcp-inbox"),
        ("claude-code", "Claude Code", "mcp-inbox"),
        ("codex", "Codex", "mcp-inbox"),
        ("zcode", "ZCode", "mcp-inbox"),
        ("aurabot", "Aurabot", "builtin"),
    ];
    let mut clicked_peer: Option<String> = None;

    for (id, fallback_label, fallback_tr) in defaults {
        let peer = state
            .fed_peers
            .iter()
            .find(|x| x.id == id || x.platform == id);
        let status = peer.map(|x| x.status.as_str()).unwrap_or("offline");
        let label = peer
            .map(|x| x.label.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_label);
        let transport = peer
            .map(|x| x.transport.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_tr);
        let unread = peer.map(|x| x.unread_count).unwrap_or(0);
        let is_sel = state.fed_target == id;
        let col = match status {
            "online" => crate::theme::active_palette().semantic_ok,
            "standby" => tp.accent_secondary,
            _ => tp.text_muted,
        };

        themed_glass_card(
            ui,
            Some(if is_sel {
                crate::theme::active_palette().seal_red
            } else {
                col
            }),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(crate::ui_kit::bold_text(label, 12.5, tp.text_primary));
                            render_chip_badge(ui, transport, tp.accent_primary);
                            if unread > 0 {
                                render_chip_badge(
                                    ui,
                                    &format!("未读 {unread}"),
                                    crate::theme::active_palette().semantic_warn,
                                );
                            }
                        });
                        ui.label(
                            RichText::new(format!(
                                "ID: {id} · 最近活跃 {}",
                                peer.and_then(|x| x.last_seen_at.as_deref()).unwrap_or("—")
                            ))
                            .size(12.0)
                            .color(tp.text_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::ChevronRight),
                            if is_sel { "已选中" } else { "选定" },
                            col,
                            is_sel,
                            elapsed,
                        )
                        .clicked()
                        {
                            clicked_peer = Some(id.to_string());
                        }
                        status_beacon(
                            ui,
                            match status {
                                "online" => "在线",
                                "standby" => "待命",
                                _ => "离线",
                            },
                            col,
                            status == "online",
                            elapsed,
                        );
                    });
                });
            },
        );
        ui.add_space(6.0);
    }

    if let Some(pid) = clicked_peer {
        state.fed_target = pid.clone();
        state.fed_inbox_peer = pid.clone();
        api.fetch_federation_inbox(pid);
    }
}

fn render_federation_dispatch_and_inbox(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    // 派发台
    themed_glass_card(ui, Some(crate::theme::active_palette().semantic_ok), |ui| {
        render_section_title(
            ui,
            IconKind::Butterfly,
            "跨平台消息派发台 (POST /api/federation/send)",
            crate::theme::active_palette().semantic_ok,
            elapsed,
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("目标:").size(12.0).color(tp.text_muted));
            for t in [
                "dsh",
                "antigravity",
                "claude-code",
                "codex",
                "zcode",
                "broadcast",
            ] {
                let act = state.fed_target == t;
                if filter_chip(
                    ui,
                    t,
                    None,
                    act,
                    crate::theme::active_palette().semantic_ok,
                    elapsed,
                )
                .clicked()
                {
                    state.fed_target = t.to_string();
                }
            }
        });
        ui.add_space(5.0);

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("类型:").size(12.0).color(tp.text_muted));
            for k in ["message", "task", "handoff", "event"] {
                let act = state.fed_kind == k;
                if filter_chip(ui, k, None, act, tp.accent_secondary, elapsed).clicked() {
                    state.fed_kind = k.to_string();
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("优先级:").size(12.0).color(tp.text_muted));
            for pr in ["normal", "high", "urgent"] {
                let act = state.fed_priority == pr;
                let c = match pr {
                    "urgent" => crate::theme::active_palette().semantic_err,
                    "high" => crate::theme::active_palette().semantic_warn,
                    _ => tp.accent_primary,
                };
                if filter_chip(ui, pr, None, act, c, elapsed).clicked() {
                    state.fed_priority = pr.to_string();
                }
            }
        });

        ui.add_space(8.0);
        // 目标工作区 (workspace) 与目标会话 ID (sessionId) 自愈投递配置
        if ui.available_width() >= 480.0 {
            ui.columns(2, |cols| {
                cols[0].add(
                    egui::TextEdit::singleline(&mut state.fed_workspace)
                        .hint_text("目标工作区 workspace（可选，留空由对端自动匹配）")
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 6)),
                );
                cols[1].add(
                    egui::TextEdit::singleline(&mut state.fed_session_id)
                        .hint_text("目标会话 ID sessionId（留空或失效自动自愈拉起）")
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 6)),
                );
            });
        } else {
            ui.add(
                egui::TextEdit::singleline(&mut state.fed_workspace)
                    .hint_text("目标工作区 workspace（可选，留空由对端自动匹配）")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 6)),
            );
            ui.add_space(5.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.fed_session_id)
                    .hint_text("目标会话 ID sessionId（留空或失效自动自愈拉起）")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(10, 6)),
            );
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.fed_auto_spawn_session,
                "找不到 ID 自动拉起新会话",
                crate::theme::active_palette().semantic_ok,
            );
            render_chip_badge(
                ui,
                if state.fed_auto_spawn_session {
                    "自愈模式: 失效自动新建会话"
                } else {
                    "严格模式: 仅投递既有会话"
                },
                if state.fed_auto_spawn_session {
                    crate::theme::active_palette().semantic_ok
                } else {
                    crate::theme::active_palette().semantic_warn
                },
            );
        });

        ui.add_space(7.0);
        ui.add(
            egui::TextEdit::singleline(&mut state.fed_title)
                .hint_text("消息标题 (title)…")
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 7)),
        );
        ui.add_space(5.0);
        ui.add(
            egui::TextEdit::multiline(&mut state.fed_body)
                .hint_text("消息正文 (body)，支持任务派发、交接或协作通知（自动通过宪章脱敏闸）…")
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8)),
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            let can_send = !state.fed_sending
                && (!state.fed_title.trim().is_empty() || !state.fed_body.trim().is_empty());
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.fed_sending {
                    "自愈投递中…"
                } else {
                    "自愈直投会话"
                },
                crate::theme::active_palette().semantic_ok,
                can_send,
                elapsed,
            )
            .clicked()
                && can_send
            {
                state.fed_sending = true;
                let mut obj = serde_json::Map::new();
                obj.insert("host".into(), serde_json::json!(state.fed_target));
                obj.insert("toPeer".into(), serde_json::json!(state.fed_target));
                obj.insert("kind".into(), serde_json::json!(state.fed_kind));
                obj.insert("priority".into(), serde_json::json!(state.fed_priority));
                obj.insert(
                    "autoHeal".into(),
                    serde_json::json!(state.fed_auto_spawn_session),
                );
                obj.insert(
                    "autoSpawnSession".into(),
                    serde_json::json!(state.fed_auto_spawn_session),
                );
                if !state.fed_workspace.trim().is_empty() {
                    obj.insert(
                        "workspace".into(),
                        serde_json::json!(state.fed_workspace.trim()),
                    );
                }
                if !state.fed_session_id.trim().is_empty() {
                    obj.insert(
                        "sessionId".into(),
                        serde_json::json!(state.fed_session_id.trim()),
                    );
                }
                if !state.fed_title.trim().is_empty() {
                    obj.insert("title".into(), serde_json::json!(state.fed_title.trim()));
                }
                let text_body = if !state.fed_body.trim().is_empty() {
                    state.fed_body.trim()
                } else {
                    state.fed_title.trim()
                };
                obj.insert("text".into(), serde_json::json!(text_body));
                obj.insert("body".into(), serde_json::json!(text_body));
                api.deliver_federation_session(Value::Object(obj));
            }
            if action_pill_button(
                ui,
                Some(IconKind::Butterfly),
                if state.fed_sending {
                    "投递中…"
                } else {
                    "发送跨平台消息"
                },
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && can_send
            {
                state.fed_sending = true;
                let mut body_out = state.fed_body.trim().to_string();
                let mut meta_parts: Vec<String> = Vec::new();
                if !state.fed_workspace.trim().is_empty() {
                    meta_parts.push(format!("workspace={}", state.fed_workspace.trim()));
                }
                if !state.fed_session_id.trim().is_empty() {
                    meta_parts.push(format!("sessionId={}", state.fed_session_id.trim()));
                }
                if !meta_parts.is_empty() {
                    meta_parts.push(format!("autoSpawn={}", state.fed_auto_spawn_session));
                    let prefix = format!("[deliver: {}]", meta_parts.join(" ; "));
                    if body_out.is_empty() {
                        body_out = prefix;
                    } else {
                        body_out = format!("{prefix}\n{body_out}");
                    }
                }
                api.send_federation_message(FederationSendRequest {
                    from_peer: "agent-soul".to_string(),
                    to_peer: state.fed_target.clone(),
                    kind: state.fed_kind.clone(),
                    priority: state.fed_priority.clone(),
                    title: state.fed_title.trim().to_string(),
                    body: body_out,
                });
            }
        });

        if let Some(deliv) = &state.fed_last_deliver {
            ui.add_space(7.0);
            let col = if deliv.ok && deliv.delivered {
                crate::theme::active_palette().semantic_ok
            } else if deliv.queued_to_inbox {
                tp.accent_secondary
            } else {
                crate::theme::active_palette().semantic_warn
            };
            Frame::NONE
                .fill(palette::mix_color(tp.bg_input, col, 0.10, 220))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 140)))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(
                            ui,
                            if deliv.healed {
                                "自愈拉起新会话"
                            } else if deliv.delivered {
                                "直投送达"
                            } else if deliv.queued_to_inbox {
                                "离线入信箱"
                            } else {
                                "投递回执"
                            },
                            col,
                        );
                        if let Some(sid) = deliv.resolved_session_id.as_deref() {
                            render_chip_badge(ui, &format!("承接会话 {sid}"), tp.text_primary);
                        }
                        if let Some(ch) = deliv.channel.as_deref() {
                            render_chip_badge(ui, ch, tp.accent_primary);
                        }
                        if let Some(reason) = deliv.heal_reason.as_deref() {
                            ui.label(RichText::new(reason).size(12.0).color(tp.text_secondary));
                        }
                    });
                });
        }
    });

    ui.add_space(10.0);

    // 实时收件箱与消息流
    themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                "实时收件箱与联邦消息流",
                tp.accent_secondary,
                elapsed,
            );
            ui.add_space(8.0);
            if filter_chip(
                ui,
                "全网消息",
                Some(state.fed_messages.len() as u64),
                !state.fed_show_inbox_only,
                tp.accent_secondary,
                elapsed,
            )
            .clicked()
            {
                state.fed_show_inbox_only = false;
                api.fetch_federation_messages();
            }
            if filter_chip(
                ui,
                &format!("{} 节点信箱", state.fed_inbox_peer),
                Some(state.fed_inbox.len() as u64),
                state.fed_show_inbox_only,
                tp.accent_primary,
                elapsed,
            )
            .clicked()
            {
                state.fed_show_inbox_only = true;
                api.fetch_federation_inbox(state.fed_inbox_peer.clone());
            }
        });
        ui.add_space(8.0);

        let mut fed_extra = ui.ctx().data_mut(|d| {
            d.get_temp::<FederationExtraStore>(egui::Id::new("c1_federation_extra_store"))
                .unwrap_or_default()
        });
        if !fed_extra.loaded_once {
            fed_extra.loaded_once = true;
            fed_extra.jobs_loading = true;
            api.fetch_federation_jobs();
        }
        fed_extra.drain(api, state);

        if let Some((ok, msg)) = fed_extra.notice.clone() {
            ui.label(
                RichText::new(msg)
                    .size(12.0)
                    .color(if ok {
                        crate::theme::active_palette().semantic_ok
                    } else {
                        tp.semantic_warn
                    }),
            );
            ui.add_space(4.0);
        }

        let list = if state.fed_show_inbox_only {
            state.fed_inbox.clone()
        } else {
            state.fed_messages.clone()
        };
        let active_peer = state.fed_inbox_peer.clone();

        ScrollArea::vertical()
            .id_salt("fed_inbox_stream_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .max_height(260.0)
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if list.is_empty() {
                    ui.label(
                        RichText::new("当前视图暂无跨平台消息，可在上方直接派发测试。")
                            .size(12.0)
                            .color(tp.text_muted),
                    );
                } else {
                    for m in list.iter().rev() {
                        let st_col = if m.status.contains("ws") || m.status == "acked" {
                            crate::theme::active_palette().semantic_ok
                        } else {
                            tp.accent_secondary
                        };
                        let is_acked = m.status.eq_ignore_ascii_case("acked");
                        let replying_this =
                            fed_extra.reply_target_id.as_deref() == Some(m.id.as_str());
                        Frame::NONE
                            .fill(palette::with_alpha(tp.bg_input, 195))
                            .stroke(Stroke::new(
                                1.0_f32,
                                palette::with_alpha(tp.border_glass, 120),
                            ))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    render_chip_badge(ui, &m.from_peer, tp.accent_primary);
                                    render_inline_icon(
                                        ui,
                                        IconKind::ChevronRight,
                                        11.0,
                                        tp.text_muted,
                                        elapsed,
                                    );
                                    render_chip_badge(
                                        ui,
                                        &m.to_peer,
                                        crate::theme::active_palette().semantic_ok,
                                    );
                                    render_chip_badge(ui, &m.kind, tp.accent_secondary);
                                    render_chip_badge(ui, &m.status, st_col);
                                    ui.label(
                                        RichText::new(&m.created_at)
                                            .size(12.0)
                                            .color(tp.text_muted),
                                    );
                                    if !m.id.is_empty() {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if micro_pill_button(
                                                    ui,
                                                    if replying_this { "收起回复" } else { "快捷回复" },
                                                    tp.accent_secondary,
                                                    replying_this,
                                                )
                                                .clicked()
                                                {
                                                    if replying_this {
                                                        fed_extra.reply_target_id = None;
                                                    } else {
                                                        fed_extra.reply_target_id =
                                                            Some(m.id.clone());
                                                        fed_extra.reply_draft.clear();
                                                    }
                                                }
                                                if !is_acked
                                                    && micro_pill_button(
                                                        ui,
                                                        "已读签收",
                                                        crate::theme::active_palette().semantic_ok,
                                                        false,
                                                    )
                                                    .clicked()
                                                {
                                                    let peer_for_ack = if m.to_peer.is_empty()
                                                        || m.to_peer == "all"
                                                    {
                                                        active_peer.clone()
                                                    } else {
                                                        m.to_peer.clone()
                                                    };
                                                    api.ack_federation_message(
                                                        peer_for_ack,
                                                        m.id.clone(),
                                                    );
                                                }
                                            },
                                        );
                                    }
                                });
                                if !m.title.is_empty() {
                                    ui.add_space(3.0);
                                    ui.label(bold_text(&m.title, 12.5, tp.text_primary));
                                }
                                if !m.body.is_empty() {
                                    ui.label(
                                        RichText::new(&m.body)
                                            .size(12.0)
                                            .color(tp.text_secondary),
                                    );
                                }
                                if replying_this {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        let in_w = (ui.available_width() - 84.0).max(140.0);
                                        ui.add_sized(
                                            vec2(in_w, 26.0),
                                            egui::TextEdit::singleline(&mut fed_extra.reply_draft)
                                                .hint_text("输入回传源平台的快捷回复..."),
                                        );
                                        if micro_pill_button(
                                            ui,
                                            "发送回复",
                                            tp.accent_primary,
                                            true,
                                        )
                                        .clicked()
                                            && !fed_extra.reply_draft.trim().is_empty()
                                        {
                                            let from_peer = if m.to_peer.is_empty()
                                                || m.to_peer == "all"
                                            {
                                                active_peer.clone()
                                            } else {
                                                m.to_peer.clone()
                                            };
                                            api.reply_federation_message(
                                                m.id.clone(),
                                                from_peer,
                                                fed_extra.reply_draft.trim().to_string(),
                                            );
                                            fed_extra.reply_draft.clear();
                                            fed_extra.reply_target_id = None;
                                        }
                                    });
                                }
                            });
                        ui.add_space(5.0);
                    }
                }
            });

        // 底部折叠：跨宿主联邦协调作业列表 + 紧急暂停开关
        ui.add_space(10.0);
        egui::CollapsingHeader::new(bold_text(
            format!(
                "跨宿主协调作业 ({}) · {}",
                fed_extra.jobs.len(),
                if fed_extra.coordination_paused {
                    "已紧急暂停"
                } else {
                    "正常运行"
                }
            ),
            12.5,
            tp.text_primary,
        ))
        .id_salt("c1_federation_jobs_collapse")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if micro_pill_button(
                    ui,
                    if fed_extra.jobs_loading {
                        "同步中..."
                    } else {
                        "刷新作业"
                    },
                    tp.accent_secondary,
                    false,
                )
                .clicked()
                    && !fed_extra.jobs_loading
                {
                    fed_extra.jobs_loading = true;
                    api.fetch_federation_jobs();
                }
                let next_pause = !fed_extra.coordination_paused;
                if micro_pill_button(
                    ui,
                    if next_pause {
                        "暂停跨宿主协调"
                    } else {
                        "恢复跨宿主协调"
                    },
                    if next_pause {
                        tp.semantic_warn
                    } else {
                        crate::theme::active_palette().semantic_ok
                    },
                    true,
                )
                .clicked()
                {
                    api.pause_federation_coordination(next_pause, None);
                }
            });
            ui.add_space(6.0);
            if fed_extra.jobs.is_empty() {
                ui.label(
                    RichText::new("当前暂无跨宿主协调作业记录。")
                        .size(12.0)
                        .color(tp.text_muted),
                );
            } else {
                for job in fed_extra.jobs.iter().take(8) {
                    let jid = job
                        .get("jobId")
                        .or_else(|| job.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("job");
                    let jst = job
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let jtitle = job
                        .get("title")
                        .or_else(|| job.get("goal"))
                        .and_then(Value::as_str)
                        .unwrap_or(jid);
                    Frame::NONE
                        .fill(palette::with_alpha(tp.bg_input, 175))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 110)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bold_text(jtitle, 12.0, tp.text_primary));
                                render_chip_badge(ui, jst, tp.accent_secondary);
                                ui.label(
                                    RichText::new(jid)
                                        .monospace()
                                        .size(11.5)
                                        .color(tp.text_muted),
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        });

        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new("c1_federation_extra_store"), fed_extra);
        });
    });
}

#[derive(Clone, Default)]
struct FederationExtraStore {
    loaded_once: bool,
    jobs_loading: bool,
    coordination_paused: bool,
    jobs: Vec<Value>,
    reply_target_id: Option<String>,
    reply_draft: String,
    notice: Option<(bool, String)>,
}

impl FederationExtraStore {
    fn drain(&mut self, api: &ApiHub, state: &PanelsState) {
        for ev in api.drain_federation_extra_events() {
            match ev {
                FederationExtraEvent::Acked { message_id, result } => match result {
                    Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                        self.notice = Some((true, format!("已签收消息 {message_id}")));
                        api.fetch_federation_peers();
                        api.fetch_federation_messages();
                        api.fetch_federation_inbox(state.fed_inbox_peer.clone());
                    }
                    Ok(v) => {
                        let err = v
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("签收失败");
                        self.notice = Some((false, format!("签收 {message_id} 失败: {err}")));
                    }
                    Err(e) => {
                        self.notice = Some((false, format!("签收 {message_id} 异常: {e}")));
                    }
                },
                FederationExtraEvent::Replied { message_id, result } => match result {
                    Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                        self.notice = Some((true, format!("已回传回复给 {message_id} 源平台")));
                        api.fetch_federation_messages();
                        api.fetch_federation_inbox(state.fed_inbox_peer.clone());
                    }
                    Ok(v) => {
                        let err = v
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("回复失败");
                        self.notice = Some((false, format!("快捷回复失败: {err}")));
                    }
                    Err(e) => {
                        self.notice = Some((false, format!("快捷回复异常: {e}")));
                    }
                },
                FederationExtraEvent::Jobs(res) => {
                    self.jobs_loading = false;
                    if let Ok(v) = res {
                        if v.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                            self.jobs = v
                                .get("jobs")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            if let Some(p) = v
                                .get("paused")
                                .or_else(|| v.pointer("/coordination/paused"))
                                .and_then(Value::as_bool)
                            {
                                self.coordination_paused = p;
                            }
                        }
                    }
                }
                FederationExtraEvent::PauseToggled { paused, result } => match result {
                    Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                        self.coordination_paused = paused;
                        self.notice = Some((
                            true,
                            if paused {
                                "已暂停跨宿主联邦协调".to_string()
                            } else {
                                "已恢复跨宿主联邦协调".to_string()
                            },
                        ));
                        api.fetch_federation_jobs();
                    }
                    Ok(v) => {
                        let err = v
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("切换协调状态失败");
                        self.notice = Some((false, err.to_string()));
                    }
                    Err(e) => {
                        self.notice = Some((false, format!("切换协调状态异常: {e}")));
                    }
                },
            }
        }
    }
}

fn draw_federation_star_map(
    ui: &mut Ui,
    peers: &[FederationPeer],
    selected_target: &str,
    elapsed: f32,
) -> Option<String> {
    let tp = active_palette();
    let desired = vec2(ui.available_width().max(260.0), 258.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let p = ui.painter_at(rect);

    paint_glass_panel(&p, rect, 14.0, tp.bg_deep, tp.accent_primary, true);
    paint_canvas_tech_grid(&p, rect, tp.accent_primary, 34.0);
    paint_starfield_dots(&p, rect, 44, elapsed);

    let center = rect.center();
    let rx = (rect.width() * 0.365).clamp(124.0, 358.0);
    let ry = (rect.height() * 0.365).clamp(74.0, 96.0);

    // 1. 3 圈极淡星际雷达同心环 + 极淡十字经纬细线 + 慢旋柔光雷达扫描扇叶
    let radar_rings: [(f32, Color32, u8, f32); 3] = [
        (0.38, crate::theme::active_palette().semantic_ok, 36, 0.85),
        (0.69, tp.accent_secondary, 34, 0.90),
        (1.00, tp.accent_primary, 52, 1.05),
    ];
    for (scale, col, alpha, width) in radar_rings {
        let pts = ellipse_pts(center, rx * scale, ry * scale, 0.0, 64);
        p.add(Shape::closed_line(
            pts,
            Stroke::new(width, palette::with_alpha(col, alpha)),
        ));
    }
    p.line_segment(
        [
            pos2(center.x - rx * 1.06, center.y),
            pos2(center.x + rx * 1.06, center.y),
        ],
        Stroke::new(0.7_f32, palette::with_alpha(tp.accent_secondary, 20)),
    );
    p.line_segment(
        [
            pos2(center.x, center.y - ry * 1.08),
            pos2(center.x, center.y + ry * 1.08),
        ],
        Stroke::new(0.7_f32, palette::with_alpha(tp.accent_secondary, 20)),
    );
    for i in 0..24 {
        let th = (i as f32 / 24.0) * TAU + elapsed * 0.04;
        let len = if i % 6 == 0 { 0.055 } else { 0.025 };
        let p0 = pos2(
            center.x + th.cos() * rx * (1.0 - len),
            center.y + th.sin() * ry * (1.0 - len),
        );
        let p1 = pos2(
            center.x + th.cos() * rx * (1.0 + len),
            center.y + th.sin() * ry * (1.0 + len),
        );
        p.line_segment(
            [p0, p1],
            Stroke::new(
                0.8_f32,
                palette::with_alpha(tp.accent_primary, if i % 6 == 0 { 52 } else { 26 }),
            ),
        );
    }
    {
        let sweep_head = elapsed * 0.42;
        let sweep_span = 0.72_f32;
        let segs = 14usize;
        let mut sweep = Mesh::default();
        sweep.vertices.push(Vertex {
            pos: center,
            uv: WHITE_UV,
            color: palette::with_alpha(crate::theme::active_palette().semantic_ok, 20),
        });
        for s in 0..=segs {
            let f = s as f32 / segs as f32;
            let th = sweep_head - sweep_span * (1.0 - f);
            let edge_a = (f.powf(1.8) * 18.0) as u8;
            sweep.vertices.push(Vertex {
                pos: pos2(center.x + th.cos() * rx, center.y + th.sin() * ry),
                uv: WHITE_UV,
                color: palette::with_alpha(tp.accent_secondary, edge_a),
            });
            if s > 0 {
                sweep.add_triangle(0, s as u32, (s + 1) as u32);
            }
        }
        p.add(Shape::mesh(sweep));
        let head_p = pos2(
            center.x + sweep_head.cos() * rx,
            center.y + sweep_head.sin() * ry,
        );
        p.line_segment(
            [center, head_p],
            Stroke::new(
                1.0_f32,
                palette::with_alpha(crate::theme::active_palette().semantic_ok, 48),
            ),
        );
    }

    let defaults = [
        ("dsh", "DSH"),
        ("antigravity", "Antigravity"),
        ("claude-code", "Claude Code"),
        ("codex", "Codex"),
        ("zcode", "ZCode"),
        ("aurabot", "Aurabot"),
    ];

    let mut clicked = None;
    let mut any_node_hovered = false;
    let ptr_pos = ui.ctx().pointer_latest_pos();

    for (idx, (id, fallback_label)) in defaults.iter().enumerate() {
        let angle = -FRAC_PI_2 + (idx as f32 / defaults.len() as f32) * TAU;
        let node_p = pos2(center.x + angle.cos() * rx, center.y + angle.sin() * ry);
        let peer_info = peers.iter().find(|x| x.id == *id || x.platform == *id);
        let status = peer_info.map(|x| x.status.as_str()).unwrap_or("offline");
        let unread = peer_info.map(|x| x.unread_count).unwrap_or(0);
        let label = peer_info
            .map(|x| x.label.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(*fallback_label);

        let col = match status {
            "online" => crate::theme::active_palette().semantic_ok,
            "standby" => tp.accent_secondary,
            _ => tp.text_muted,
        };
        let is_sel = selected_target == *id;
        let is_hovered = ptr_pos
            .map(|pos| pos.distance(node_p) <= 26.0)
            .unwrap_or(false);
        if is_hovered {
            any_node_hovered = true;
        }

        let delta = node_p - center;
        let perp = vec2(-delta.y, delta.x);
        let perp_n = if perp.length() > 1.0 {
            perp / perp.length()
        } else {
            vec2(0.0, 1.0)
        };
        let curve_sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
        let ctrl = center.lerp(node_p, 0.5) + perp_n * (14.0 * curve_sign);

        if status == "online" || status == "standby" || is_sel {
            let bridge_pts = quad_bezier_points(center, ctrl, node_p, 24);
            let line_a = if status == "online" || is_sel {
                172
            } else {
                96
            };
            p.add(Shape::line(
                bridge_pts.clone(),
                Stroke::new(4.8_f32, palette::with_alpha(col, 24)),
            ));
            p.add(Shape::line(
                bridge_pts,
                Stroke::new(
                    if is_sel || is_hovered {
                        2.0_f32
                    } else {
                        1.35_f32
                    },
                    palette::with_alpha(col, line_a),
                ),
            ));
            let bead_count = if status == "online" { 2 } else { 1 };
            for b in 0..bead_count {
                let flow = (elapsed * 0.48 + idx as f32 * 0.17 + b as f32 * 0.5).fract();
                paint_bezier_comet(&p, center, ctrl, node_p, flow, 6, col, 2.5);
            }
        } else {
            paint_dashed_line(
                &p,
                center,
                node_p,
                5.0,
                5.0,
                Stroke::new(1.0_f32, palette::with_alpha(tp.text_muted, 76)),
            );
        }

        let r = if is_sel {
            15.5
        } else if is_hovered {
            14.0
        } else {
            12.2
        };
        if status == "online" || is_sel {
            for k in 0..2 {
                let wave = (elapsed * 0.52 + idx as f32 * 0.19 + k as f32 * 0.5).fract();
                let wr = r * (1.05 + wave * 1.65);
                let wa = ((1.0 - wave).powf(2.0) * if is_sel { 130.0 } else { 95.0 }) as u8;
                if wa > 2 {
                    p.circle_stroke(
                        node_p,
                        wr,
                        Stroke::new(1.25_f32, palette::with_alpha(col, wa)),
                    );
                }
            }
            let pulse = 0.5 + 0.5 * (elapsed * 2.8 + idx as f32).sin();
            p.circle_filled(
                node_p,
                r * (1.72 + pulse * 0.24),
                palette::with_alpha(col, if is_sel { 52 } else { 30 }),
            );
        } else if is_hovered {
            p.circle_filled(node_p, r * 1.55, palette::with_alpha(col, 34));
        }

        p.circle_filled(node_p, r, tp.bg_card);
        p.circle_filled(
            node_p,
            r * 0.85,
            palette::mix_color(tp.bg_card, col, 0.22, 232),
        );
        p.circle_stroke(
            node_p,
            r,
            Stroke::new(if is_sel { 2.2_f32 } else { 1.4_f32 }, col),
        );
        p.circle_filled(node_p, 4.4, col);
        p.circle_filled(
            node_p + vec2(-1.2, -1.2),
            1.6,
            crate::theme::active_palette().specular_rim,
        );

        if unread > 0 {
            let badge_c = node_p + vec2(r * 0.92, -r * 0.92);
            p.circle_filled(
                badge_c,
                9.6,
                palette::with_alpha(crate::theme::active_palette().semantic_warn, 52),
            );
            p.circle_filled(badge_c, 7.8, crate::theme::active_palette().semantic_warn);
            p.text(
                badge_c,
                Align2::CENTER_CENTER,
                format!("{unread}"),
                FontId::proportional(12.0),
                tp.bg_void,
            );
        }

        p.text(
            node_p + vec2(0.0, r + 8.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(12.0),
            if is_sel || status == "online" || is_hovered {
                tp.text_primary
            } else {
                tp.text_secondary
            },
        );

        if resp.clicked() && is_hovered {
            clicked = Some((*id).to_string());
        }
    }

    if any_node_hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    // 3. 中心 AgentSoul Hub 体积多环辉光 + 双层反向慢旋星盘环
    let hub_r = 27.0_f32;
    let hub_breathe = 1.0 + 0.05 * (elapsed * 2.1).sin();
    for i in (0..12).rev() {
        let t = i as f32 / 11.0;
        let gr = hub_r * (0.65 + t * 2.25) * hub_breathe;
        let col = if t < 0.45 {
            palette::mix_color(
                crate::theme::active_palette().semantic_ok,
                tp.accent_primary,
                t / 0.45,
                255,
            )
        } else {
            palette::mix_color(
                tp.accent_primary,
                tp.accent_secondary,
                (t - 0.45) / 0.55,
                255,
            )
        };
        let a = ((1.0 - t).powf(2.3) * 28.0).clamp(1.0, 30.0) as u8;
        p.circle_filled(center, gr, palette::with_alpha(col, a));
    }
    let rot_a = elapsed * 0.32;
    let rot_b = -elapsed * 0.24;
    for s in 0..6 {
        let a0 = rot_a + s as f32 * (TAU / 6.0);
        paint_arc_line(
            &p,
            center,
            hub_r * 1.48,
            a0,
            a0 + 0.52,
            8,
            Stroke::new(
                1.1_f32,
                palette::with_alpha(crate::theme::active_palette().semantic_ok, 118),
            ),
        );
    }
    for s in 0..8 {
        let a0 = rot_b + s as f32 * (TAU / 8.0);
        paint_arc_line(
            &p,
            center,
            hub_r * 1.24,
            a0,
            a0 + 0.36,
            6,
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 132)),
        );
    }
    paint_glow_core_orb(&p, center, hub_r, tp.accent_primary, elapsed, 0.6);
    paint_icon(
        &p,
        center,
        19.0,
        IconKind::BrandOrb,
        if tp.is_light {
            tp.text_primary
        } else {
            tp.specular_rim
        },
        elapsed,
    );
    paint_canvas_pill(
        &p,
        center + vec2(0.0, 44.0),
        "AgentSoul Hub",
        tp.accent_primary,
    );

    let focused = ui.ctx().input(|i| i.focused);
    let delay = if !focused {
        std::time::Duration::from_millis(500)
    } else {
        std::time::Duration::from_millis(33)
    };
    ui.ctx().request_repaint_after(delay);
    clicked
}
