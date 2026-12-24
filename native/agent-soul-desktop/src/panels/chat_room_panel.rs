//! AgentSoul 群聊室（QQ 群风格多智能体顺序协作界面）
//!
//! 左侧：群聊列表 + 一键新建群聊（预填 4 人成员，点一下直接建群）
//! 中间：顶部控场栏（暂停/继续/+4回合/请下一位发言/刷新）+ 气泡消息流 + 底部发言框
//! 右侧：群成员列表（自动/手动标记、当前发言高亮）+ 快速拉人进群

use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Vec2};
use serde_json::{json, Value};

use crate::api::ApiHub;
use crate::theme::{active_palette, type_scale};

#[derive(Debug, Clone)]
pub struct ChatRoomPanelState {
    pub loaded: bool,
    pub rooms: Vec<Value>,
    pub selected_room_id: Option<String>,
    pub detail: Option<Value>,
    pub status_msg: Option<(String, bool)>,

    // 新建群聊表单
    pub show_create_form: bool,
    pub create_title: String,
    pub create_limit: String,
    pub create_burst_limit: String,
    pub create_policy: String,
    pub discovered_agents: Vec<Value>,
    pub selected_agent_ids: Vec<String>,

    // 编辑群聊表单
    pub editing_room_id: Option<String>,
    pub edit_title: String,
    pub edit_turn_limit: String,
    pub edit_burst_limit: String,

    // 聊天输入
    pub input_text: String,
    pub reply_as_active_turn: bool,

    // 拉人进群 / 成员改名（预留手动拉人表单状态）
    #[allow(dead_code)]
    pub add_member_name: String,
    #[allow(dead_code)]
    pub add_member_manual: bool,
    pub renaming_member_id: Option<String>,
    pub rename_member_input: String,
}

impl Default for ChatRoomPanelState {
    fn default() -> Self {
        Self {
            loaded: false,
            rooms: Vec::new(),
            selected_room_id: None,
            detail: None,
            status_msg: None,
            show_create_form: false,
            create_title: "方案评审群".to_string(),
            create_limit: "30".to_string(),
            create_burst_limit: "4".to_string(),
            create_policy: "directed_qa".to_string(),
            discovered_agents: Vec::new(),
            selected_agent_ids: Vec::new(),
            editing_room_id: None,
            edit_title: String::new(),
            edit_turn_limit: "30".to_string(),
            edit_burst_limit: "4".to_string(),
            input_text: String::new(),
            reply_as_active_turn: false,
            add_member_name: String::new(),
            add_member_manual: false,
            renaming_member_id: None,
            rename_member_input: String::new(),
        }
    }
}

impl ChatRoomPanelState {
    pub fn on_discovered_agents(&mut self, res: Result<Value, String>) {
        if let Ok(v) = res {
            let list = v
                .get("agents")
                .and_then(|a| a.as_array())
                .cloned()
                .unwrap_or_default();
            if self.selected_agent_ids.is_empty() {
                for a in &list {
                    let st = a.get("status").and_then(|s| s.as_str()).unwrap_or("");
                    if st == "online" || st == "connected" {
                        if let Some(id) = a.get("id").and_then(|s| s.as_str()) {
                            self.selected_agent_ids.push(id.to_string());
                        }
                    }
                }
            }
            self.discovered_agents = list;
        }
    }

    pub fn on_rooms_list(&mut self, res: Result<Value, String>, api: &ApiHub) {
        self.loaded = true;
        match res {
            Ok(v) => {
                self.rooms = v
                    .get("rooms")
                    .and_then(|r| r.as_array())
                    .cloned()
                    .unwrap_or_default();
                if self.selected_room_id.is_none() {
                    if let Some(first_id) = self
                        .rooms
                        .first()
                        .and_then(|r| r.get("roomId"))
                        .and_then(|s| s.as_str())
                    {
                        self.selected_room_id = Some(first_id.to_string());
                        api.fetch_chat_room_detail(first_id.to_string());
                    }
                }
            }
            Err(e) => {
                self.status_msg = Some((format!("加载群聊列表失败：{e}"), false));
            }
        }
    }

    pub fn on_room_detail(&mut self, res: Result<Value, String>) {
        match res {
            Ok(v) => {
                if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
                    self.detail = Some(v);
                } else if let Some(err) = v.get("error").and_then(|s| s.as_str()) {
                    self.status_msg = Some((err.to_string(), false));
                }
            }
            Err(e) => {
                self.status_msg = Some((format!("拉取群聊详情失败：{e}"), false));
            }
        }
    }

    pub fn on_room_action(&mut self, action_label: String, res: Result<Value, String>, api: &ApiHub) {
        match res {
            Ok(v) => {
                let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
                if ok {
                    if action_label == "create" {
                        if let Some(new_id) = v.get("roomId").and_then(|s| s.as_str()) {
                            self.selected_room_id = Some(new_id.to_string());
                            self.show_create_form = false;
                            api.fetch_chat_room_detail(new_id.to_string());
                        }
                        self.status_msg = Some(("群聊室创建成功！".to_string(), true));
                    } else if action_label == "send" {
                        self.input_text.clear();
                        if let Some(sched) = v.get("scheduled") {
                            if sched.get("ok").and_then(|b| b.as_bool()) == Some(false) {
                                let code = sched.get("code").and_then(|s| s.as_str()).unwrap_or("未调度");
                                self.status_msg = Some((format!("已发送（下一位未自动启动：{code}）"), false));
                            } else {
                                self.status_msg = Some(("已发送，AI 正在思考回复…".to_string(), true));
                            }
                        } else {
                            self.status_msg = Some(("已发送".to_string(), true));
                        }
                    } else if action_label == "add_member" {
                        self.add_member_name.clear();
                        self.status_msg = Some(("已拉入新成员".to_string(), true));
                    } else if action_label == "delete" {
                        let deleted_id = v.get("deletedRoomId").and_then(|s| s.as_str()).map(str::to_string);
                        if deleted_id.is_some() && self.selected_room_id == deleted_id {
                            self.selected_room_id = None;
                            self.detail = None;
                        }
                        self.status_msg = Some(("已删除群聊室".to_string(), true));
                    } else if action_label == "pin" {
                        let pinned = v.get("pinned").and_then(|b| b.as_bool()).unwrap_or(false);
                        self.status_msg = Some((if pinned { "已置顶群聊室" } else { "已取消置顶" }.to_string(), true));
                    } else if action_label == "install_hook" {
                        let m = v
                            .get("message")
                            .and_then(|s| s.as_str())
                            .unwrap_or("已安装反重力自动唤醒钩子");
                        self.status_msg = Some((m.to_string(), true));
                        api.fetch_chat_room_discovered_agents();
                    } else if action_label == "update_settings" {
                        self.editing_room_id = None;
                        self.status_msg = Some(("群聊设置已保存！".to_string(), true));
                    } else if action_label == "send_file" {
                        self.input_text.clear();
                        self.status_msg = Some(("文件已发送到群聊室！".to_string(), true));
                    } else if action_label == "rename_member" {
                        self.renaming_member_id = None;
                        self.rename_member_input.clear();
                        self.status_msg = Some(("成员昵称已更新！".to_string(), true));
                    } else {
                        self.status_msg = Some((format!("操作成功：{action_label}"), true));
                    }
                    api.fetch_chat_rooms();
                    if let Some(id) = self.selected_room_id.clone() {
                        api.fetch_chat_room_detail(id);
                    }
                } else {
                    let err = v
                        .get("error")
                        .or_else(|| v.get("message"))
                        .or_else(|| v.get("code"))
                        .and_then(|s| s.as_str())
                        .unwrap_or("操作未完成");
                    self.status_msg = Some((format!("{action_label} 提示：{err}"), false));
                    if let Some(id) = self.selected_room_id.clone() {
                        api.fetch_chat_room_detail(id);
                    }
                }
            }
            Err(e) => {
                self.status_msg = Some((format!("{action_label} 失败：{e}"), false));
            }
        }
    }
}

fn state_badge_zh(state: &str) -> (&'static str, Color32) {
    match state {
        "active" => ("进行中", Color32::from_rgb(34, 197, 94)),
        "paused" => ("已暂停", Color32::from_rgb(245, 158, 11)),
        "closed" => ("已关闭", Color32::from_rgb(148, 163, 184)),
        _ => ("未知", Color32::GRAY),
    }
}

pub fn render_chat_room_panel(
    ui: &mut egui::Ui,
    api: &ApiHub,
    state: &mut ChatRoomPanelState,
    _elapsed: f32,
) {
    let tp = active_palette();
    if !state.loaded {
        state.loaded = true;
        api.fetch_chat_rooms();
        api.fetch_chat_room_discovered_agents();
    }

    if let Some((msg, ok)) = state.status_msg.clone() {
        let color = if ok {
            Color32::from_rgb(34, 197, 94)
        } else {
            Color32::from_rgb(245, 158, 11)
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(msg).color(color).size(12.5));
            if ui.button("×").clicked() {
                state.status_msg = None;
            }
        });
        ui.add_space(4.0);
    }

    let avail = ui.available_size();
    let left_w = 240.0_f32.min((avail.x * 0.24).max(190.0));
    let right_w = 220.0_f32.min((avail.x * 0.22).max(180.0));
    let center_w = (avail.x - left_w - right_w - 24.0).max(320.0);

    ui.horizontal_top(|ui| {
        // ── 左栏：群聊列表 + 一键建群 ──────────────────────────────
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, avail.y - 8.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                Frame::new()
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(1.0_f32, tp.hairline))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("我的群聊室").size(14.0).color(tp.text_primary));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("刷新").clicked() {
                                    api.fetch_chat_rooms();
                                }
                            });
                        });
                        ui.add_space(6.0);

                        let btn_text = if state.show_create_form { "收起建群表单" } else { "+ 新建群聊" };
                        if ui
                            .add_sized(
                                Vec2::new(ui.available_width(), 30.0),
                                egui::Button::new(RichText::new(btn_text)),
                            )
                            .clicked()
                        {
                            state.show_create_form = !state.show_create_form;
                        }

                        if state.show_create_form {
                            ui.add_space(8.0);
                            ui.label(RichText::new("群名称").size(11.5).color(tp.text_muted));
                            ui.text_edit_singleline(&mut state.create_title);
                            ui.add_space(4.0);
                            ui.label(RichText::new("总回合上限 (最低 2)").size(11.5).color(tp.text_muted));
                            ui.text_edit_singleline(&mut state.create_limit);
                            ui.add_space(4.0);
                            ui.label(RichText::new("单次回合上限 (用户发言后AI连聊几轮)").size(11.5).color(tp.text_muted));
                            ui.text_edit_singleline(&mut state.create_burst_limit);
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("选择智能体 (默认全局人设)").size(11.5).color(tp.text_muted));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("检测").clicked() {
                                        api.fetch_chat_room_discovered_agents();
                                    }
                                });
                            });
                            if state.discovered_agents.is_empty() {
                                ui.label(RichText::new("正在检测已连接的 MCP 智能体…").size(type_scale::MICRO).color(tp.text_muted));
                            } else {
                                for ag in state.discovered_agents.clone() {
                                    let aid = ag.get("id").and_then(|s| s.as_str()).unwrap_or("");
                                    let label = ag.get("label").and_then(|s| s.as_str()).unwrap_or(aid);
                                    let st = ag.get("status").and_then(|s| s.as_str()).unwrap_or("available");
                                    let mut checked = state.selected_agent_ids.iter().any(|x| x == aid);
                                    let status = if st == "online" || st == "connected" { "Online " } else { "Offline " };
                                    if ui.selectable_label(checked, format!("{status}{label}")).clicked() {
                                        checked = !checked;
                                        if checked {
                                            if !state.selected_agent_ids.iter().any(|x| x == aid) {
                                                state.selected_agent_ids.push(aid.to_string());
                                            }
                                        } else {
                                            state.selected_agent_ids.retain(|x| x != aid);
                                        }
                                    }
                                }
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut state.create_policy, "directed_qa".to_string(), "点名插队");
                                ui.selectable_value(&mut state.create_policy, "round_robin".to_string(), "轮流");
                            });
                            ui.add_space(6.0);
                            if ui
                                .add_sized(
                                    Vec2::new(ui.available_width(), 28.0),
                                    egui::Button::new(RichText::new("立即建群")),
                                )
                                .clicked()
                            {
                                let limit: i64 = state.create_limit.trim().parse().unwrap_or(30).max(2);
                                let burst_limit: i64 = state.create_burst_limit.trim().parse().unwrap_or(4).max(1);
                                let members: Vec<Value> = state
                                    .discovered_agents
                                    .iter()
                                    .filter(|a| {
                                        let id = a.get("id").and_then(|s| s.as_str()).unwrap_or("");
                                        state.selected_agent_ids.iter().any(|x| x == id)
                                    })
                                    .map(|a| {
                                        json!({
                                            "name": a.get("id").and_then(|s| s.as_str()).unwrap_or("agent"),
                                            "displayName": a.get("displayName").and_then(|s| s.as_str()).unwrap_or(""),
                                            "host": a.get("host").and_then(|s| s.as_str()).unwrap_or("external"),
                                            "executionMode": a.get("executionMode").and_then(|s| s.as_str()).unwrap_or("manual"),
                                            "role": "member"
                                        })
                                    })
                                    .collect();
                                api.create_chat_room(json!({
                                    "title": state.create_title.trim(),
                                    "sharedTurnLimit": limit,
                                    "burstLimit": burst_limit,
                                    "schedulePolicy": state.create_policy,
                                    "members": members,
                                }));
                            }
                        }

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);

                        egui::ScrollArea::vertical()
                            .id_salt("chat_room_list_scroll")
                            .show(ui, |ui| {
                                if state.rooms.is_empty() {
                                    ui.label(
                                        RichText::new("还没有群聊室\n点上方「+ 新建群聊」体验 QQ 群式多 AI 协作~")
                                            .size(12.0)
                                            .color(tp.text_muted),
                                    );
                                }
                                for r in state.rooms.clone() {
                                    let rid = r.get("roomId").and_then(|s| s.as_str()).unwrap_or("");
                                    let title = r.get("title").and_then(|s| s.as_str()).unwrap_or(rid);
                                    let rstate = r.get("roomState").and_then(|s| s.as_str()).unwrap_or("active");
                                    let consumed = r.get("turnsConsumed").and_then(|n| n.as_i64()).unwrap_or(0);
                                    let limit = r.get("turnLimit").and_then(|n| n.as_i64());
                                    let burst_limit = r.get("burstLimit").and_then(|n| n.as_i64()).unwrap_or(4);
                                    let mcount = r.get("memberCount").and_then(|n| n.as_i64()).unwrap_or(0);
                                    let pinned = r.get("pinned").and_then(|b| b.as_bool()).unwrap_or(false);
                                    let selected = state.selected_room_id.as_deref() == Some(rid);
                                    let (badge, bcol) = state_badge_zh(rstate);

                                    let card_fill = if selected { tp.semantic_accent_soft } else { tp.bg_card };
                                    Frame::new()
                                        .fill(card_fill)
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if selected { tp.accent_primary } else { tp.hairline },
                                        ))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::same(8))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let title_disp = if pinned {
                                                    format!("置顶 · {title}")
                                                } else {
                                                    title.to_string()
                                                };
                                                let title_short = super::truncate_chars(&title_disp, 11);
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        RichText::new(title_short).size(13.0).color(tp.text_primary),
                                                    )
                                                    .on_hover_text(&title_disp)
                                                    .clicked()
                                                {
                                                    state.selected_room_id = Some(rid.to_string());
                                                    api.fetch_chat_room_detail(rid.to_string());
                                                }
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    ui.label(RichText::new(badge).size(type_scale::MICRO).color(bcol));
                                                });
                                            });
                                            let budget_txt = match limit {
                                                Some(l) => format!("{mcount} 人 · 总 {consumed}/{l} · 单次 {burst_limit}"),
                                                None => format!("{mcount} 人 · 总 {consumed}/∞ · 单次 {burst_limit}"),
                                            };
                                            ui.label(RichText::new(budget_txt).size(type_scale::MICRO).color(tp.text_muted));
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                let pin_lbl = if pinned { "取消置顶" } else { "置顶" };
                                                if ui.button(pin_lbl).clicked() {
                                                    api.pin_chat_room(rid.to_string());
                                                }
                                                if ui.button("编辑").clicked() {
                                                    if state.editing_room_id.as_deref() == Some(rid) {
                                                        state.editing_room_id = None;
                                                    } else {
                                                        state.editing_room_id = Some(rid.to_string());
                                                        state.edit_title = title.to_string();
                                                        state.edit_turn_limit = limit.unwrap_or(30).to_string();
                                                        state.edit_burst_limit = burst_limit.to_string();
                                                    }
                                                }
                                                if ui.button("删").on_hover_text("删除群聊").clicked() {
                                                    api.delete_chat_room(rid.to_string());
                                                }
                                            });
                                            if state.editing_room_id.as_deref() == Some(rid) {
                                                ui.add_space(6.0);
                                                ui.separator();
                                                ui.add_space(4.0);
                                                ui.label(RichText::new("群名").size(type_scale::MICRO).color(tp.text_muted));
                                                ui.text_edit_singleline(&mut state.edit_title);
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new("总回合").size(type_scale::MICRO).color(tp.text_muted));
                                                    ui.add(egui::TextEdit::singleline(&mut state.edit_turn_limit).desired_width(48.0));
                                                    ui.label(RichText::new("单次").size(type_scale::MICRO).color(tp.text_muted));
                                                    ui.add(egui::TextEdit::singleline(&mut state.edit_burst_limit).desired_width(40.0));
                                                });
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    if ui.button("保存修改").clicked() {
                                                        let tl: i64 = state.edit_turn_limit.trim().parse().unwrap_or(30).max(2);
                                                        let bl: i64 = state.edit_burst_limit.trim().parse().unwrap_or(4).max(1);
                                                        api.update_chat_room_settings(
                                                            rid.to_string(),
                                                            json!({
                                                                "title": state.edit_title.trim(),
                                                                "turnLimit": tl,
                                                                "burstLimit": bl
                                                            }),
                                                        );
                                                    }
                                                    if ui.button("取消").clicked() {
                                                        state.editing_room_id = None;
                                                    }
                                                });
                                            }
                                        });
                                    ui.add_space(6.0);
                                }
                            });
                    });
            },
        );

        ui.add_space(8.0);

        // ── 中栏：QQ 群聊天主窗 ────────────────────────────────────
        ui.allocate_ui_with_layout(
            Vec2::new(center_w, avail.y - 8.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                Frame::new()
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(1.0_f32, tp.hairline))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        let Some(detail) = state.detail.clone() else {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    RichText::new("请在左侧选择一个群聊室，或点击「+ 新建群聊」开始对话")
                                        .size(14.0)
                                        .color(tp.text_muted),
                                );
                            });
                            return;
                        };

                        let room = detail.get("room").cloned().unwrap_or(Value::Null);
                        let rid = room.get("roomId").and_then(|s| s.as_str()).unwrap_or("").to_string();
                        let title = room.get("title").and_then(|s| s.as_str()).unwrap_or(&rid);
                        let rstate = room.get("roomState").and_then(|s| s.as_str()).unwrap_or("active");
                        let consumed = room.get("turnsConsumed").and_then(|n| n.as_i64()).unwrap_or(0);
                        let reserved = room.get("turnsReserved").and_then(|n| n.as_i64()).unwrap_or(0);
                        let limit = room.get("turnLimit").and_then(|n| n.as_i64());
                        let burst_used = room.get("burstUsed").and_then(|n| n.as_i64()).unwrap_or(0);
                        let burst_limit = room.get("burstLimit").and_then(|n| n.as_i64()).unwrap_or(0);
                        let model_tier = room.get("modelTier").and_then(|s| s.as_str()).unwrap_or("cheap");
                        let (badge, bcol) = state_badge_zh(rstate);

                        // 支持直接把文件拖进群聊窗口发送！
                        let dropped_paths: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
                            i.raw
                                .dropped_files
                                .iter()
                                .filter_map(|f| f.path.clone())
                                .collect()
                        });
                        for dp in dropped_paths {
                            if let Some(ps) = dp.to_str() {
                                api.send_chat_room_file(
                                    rid.clone(),
                                    json!({
                                        "sourcePath": ps,
                                        "text": state.input_text.trim(),
                                        "autoWake": true
                                    }),
                                );
                            }
                        }

                        // 建立 memberId -> displayName (人设卡身份名) 映射
                        let members_arr = detail
                            .get("members")
                            .and_then(|m| m.as_array())
                            .cloned()
                            .unwrap_or_default();
                        let display_name_of = |id: &str| -> String {
                            if id == "owner" {
                                return "主人".to_string();
                            }
                            for m in &members_arr {
                                if m.get("memberId").and_then(|s| s.as_str()) == Some(id) {
                                    if let Some(dn) = m.get("displayName").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty()) {
                                        return dn.to_string();
                                    }
                                }
                            }
                            id.to_string()
                        };

                        // 顶部群标题 + 双回合进度 + 快捷控场按钮
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(title).size(15.5).color(tp.text_primary));
                            ui.label(RichText::new(format!("[{badge}]")).size(12.0).color(bcol));
                            let btxt = match (limit, burst_limit > 0) {
                                (Some(l), true) => format!("总回合 {consumed}+{reserved}/{l} · 单次 {burst_used}/{burst_limit}"),
                                (Some(l), false) => format!("总回合 {consumed}+{reserved}/{l}"),
                                (None, true) => format!("总回合 {consumed}+{reserved}/∞ · 单次 {burst_used}/{burst_limit}"),
                                (None, false) => format!("总回合 {consumed}+{reserved}/∞"),
                            };
                            ui.label(RichText::new(btxt).size(12.0).color(tp.text_muted));

                            ui.scope(|ui| {
                                if ui.button("刷新").clicked() {
                                    api.fetch_chat_room_detail(rid.clone());
                                }
                                let tier_lbl = if model_tier == "work" { "主力模型" } else { "轻量闲聊" };
                                if ui
                                    .button(tier_lbl)
                                    .on_hover_text("点击切换：轻量闲聊 / 主力模型")
                                    .clicked()
                                {
                                    let next_tier = if model_tier == "work" { "cheap" } else { "work" };
                                    api.update_chat_room_settings(rid.clone(), json!({ "modelTier": next_tier }));
                                }
                                if ui.button("+4 回合").clicked() {
                                    api.control_chat_room(rid.clone(), json!({ "action": "add_turns", "params": { "delta": 4 } }));
                                }
                                if rstate == "active" {
                                    if ui.button("暂停").clicked() {
                                        api.control_chat_room(rid.clone(), json!({ "action": "pause" }));
                                    }
                                    if ui.button("请下一位发言").clicked() {
                                        api.control_chat_room(rid.clone(), json!({ "action": "schedule_next" }));
                                    }
                                } else if rstate == "paused" {
                                    if ui.button("继续").clicked() {
                                        api.control_chat_room(rid.clone(), json!({ "action": "resume" }));
                                    }
                                }
                            });
                        });

                        // 当前轮到谁的提示条
                        let active_turn = detail.get("activeTurn").filter(|v| !v.is_null()).cloned();
                        if let Some(at) = &active_turn {
                            let speaker = at.get("memberId").and_then(|s| s.as_str()).unwrap_or("?");
                            let mode = at.get("dispatchMode").and_then(|s| s.as_str()).unwrap_or("auto");
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(tp.semantic_accent_soft)
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("当前轮到 {} 发言 ({mode})", display_name_of(speaker)))
                                                .size(12.0)
                                                .color(tp.accent_primary),
                                        );
                                        if ui.selectable_label(state.reply_as_active_turn, "代当前轮次成员发言").clicked() {
                                            state.reply_as_active_turn = !state.reply_as_active_turn;
                                        }
                                    });
                                });
                        } else {
                            state.reply_as_active_turn = false;
                        }

                        ui.add_space(6.0);
                        ui.separator();

                        // 聊天消息气泡流
                        let msg_area_h = (ui.available_height() - 110.0).max(160.0);
                        egui::ScrollArea::vertical()
                            .id_salt("chat_room_messages_scroll")
                            .max_height(msg_area_h)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let msgs = detail
                                    .get("messages")
                                    .and_then(|m| m.as_array())
                                    .cloned()
                                    .unwrap_or_default();
                                if msgs.is_empty() {
                                    ui.add_space(20.0);
                                    ui.label(
                                        RichText::new("群里还没有消息，在下方发一句开场白吧~")
                                            .size(13.0)
                                            .color(tp.text_muted),
                                    );
                                }
                                for m in msgs {
                                    let agent = m.get("agent").and_then(|s| s.as_str()).unwrap_or("?");
                                    let text = m.get("text").and_then(|s| s.as_str()).unwrap_or("");
                                    let thinking = m.get("thinking").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty());
                                    let seq = m.get("seq").and_then(|n| n.as_i64()).unwrap_or(0);
                                    let is_owner = agent == "owner";

                                    ui.add_space(6.0);
                                    ui.with_layout(
                                        Layout::top_down(if is_owner { Align::RIGHT } else { Align::LEFT }),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}  #{}",
                                                    display_name_of(agent),
                                                    seq
                                                ))
                                                .size(type_scale::MICRO)
                                                .color(tp.text_muted),
                                            );
                                            Frame::new()
                                                .fill(if is_owner { tp.semantic_accent_soft } else { tp.bg_card })
                                                .stroke(Stroke::new(1.0_f32, if is_owner { tp.accent_primary } else { tp.hairline }))
                                                .corner_radius(CornerRadius::same(10))
                                                .inner_margin(Margin::symmetric(10, 7))
                                                .show(ui, |ui| {
                                                    ui.set_max_width(center_w * 0.78);
                                                    if let Some(th) = thinking {
                                                        egui::CollapsingHeader::new(
                                                            RichText::new(" 思考过程 (点击展开/收起)")
                                                                .size(11.5)
                                                                .color(tp.text_muted),
                                                        )
                                                        .id_salt(format!("cr_think_{rid}_{seq}"))
                                                        .default_open(false)
                                                        .show(ui, |ui| {
                                                            ui.label(RichText::new(th).size(11.5).color(tp.text_muted));
                                                        });
                                                        ui.add_space(4.0);
                                                    }
                                                    ui.label(RichText::new(text).size(13.0).color(tp.text_primary));
                                                    if let Some(atts) = m.get("attachments").and_then(|a| a.as_array()) {
                                                        for att in atts {
                                                            let fname = att.get("name").and_then(|s| s.as_str()).unwrap_or("文件");
                                                            let fpath = att.get("path").and_then(|s| s.as_str()).unwrap_or("");
                                                            let ver = att.get("version").and_then(|n| n.as_i64()).unwrap_or(1);
                                                            let fsize = att.get("size").and_then(|n| n.as_i64()).unwrap_or(0);
                                                            let size_str = if fsize >= 1024 * 1024 {
                                                                format!("{:.1} MB", fsize as f64 / 1048576.0)
                                                            } else if fsize >= 1024 {
                                                                format!("{:.1} KB", fsize as f64 / 1024.0)
                                                            } else {
                                                                format!("{fsize} B")
                                                            };
                                                            ui.add_space(4.0);
                                                            Frame::new()
                                                                .fill(tp.surface_1)
                                                                .stroke(Stroke::new(1.0_f32, tp.hairline))
                                                                .corner_radius(CornerRadius::same(6))
                                                                .inner_margin(Margin::symmetric(8, 5))
                                                                .show(ui, |ui| {
                                                                    ui.horizontal(|ui| {
                                                                        ui.label(
                                                                            RichText::new(format!("文件 · {fname}  (v{ver} · {size_str})"))
                                                                                .size(12.0)
                                                                                .color(tp.text_primary),
                                                                        );
                                                                        if !fpath.is_empty() && ui.button("打开").clicked() {
                                                                            #[cfg(target_os = "windows")]
                                                                            {
                                                                                let _ = std::process::Command::new("cmd")
                                                                                    .args(["/C", "start", "", fpath])
                                                                                    .spawn();
                                                                            }
                                                                            #[cfg(target_os = "macos")]
                                                                            {
                                                                                let _ = std::process::Command::new("open")
                                                                                    .arg(fpath)
                                                                                    .spawn();
                                                                            }
                                                                            #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
                                                                            {
                                                                                let _ = std::process::Command::new("xdg-open")
                                                                                    .arg(fpath)
                                                                                    .spawn();
                                                                            }
                                                                        }
                                                                    });
                                                                });
                                                        }
                                                    }
                                                });
                                        },
                                    );
                                }
                            });

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // 快捷 @成员 胶囊
                        let members = detail
                            .get("members")
                            .and_then(|m| m.as_array())
                            .cloned()
                            .unwrap_or_default();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("快捷点名:").size(11.5).color(tp.text_muted));
                            for m in &members {
                                if let Some(mid) = m.get("memberId").and_then(|s| s.as_str()) {
                                    let dname = m.get("displayName").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or(mid);
                                    if ui.button(format!("@{dname}")).clicked() {
                                        if !state.input_text.is_empty() && !state.input_text.ends_with(' ') {
                                            state.input_text.push(' ');
                                        }
                                        state.input_text.push_str(&format!("@{dname} "));
                                    }
                                }
                            }
                        });

                        ui.add_space(4.0);
                        // 底部输入框 + 发文件 + 发送按钮
                        ui.horizontal(|ui| {
                            if ui
                                .add_sized(Vec2::new(72.0, 46.0), egui::Button::new("发文件"))
                                .on_hover_text("选择本地 .docx/.txt/.md/.pdf 等文件发进群（也支持直接拖文件进窗口）")
                                .clicked()
                            {
                                #[cfg(target_os = "windows")]
                                {
                                    api.pick_and_send_chat_room_file(
                                        rid.clone(),
                                        state.input_text.trim().to_string(),
                                    );
                                }
                                #[cfg(not(target_os = "windows"))]
                                {
                                    state.status_msg = Some((
                                        "当前平台请直接将文件拖入聊天室窗口发送。".to_string(),
                                        true,
                                    ));
                                }
                            }
                            let te = ui.add_sized(
                                Vec2::new((ui.available_width() - 78.0).max(120.0), 46.0),
                                egui::TextEdit::multiline(&mut state.input_text)
                                    .hint_text("输入消息发送给群里，或点左侧「发文件」/ 直接拖文件进窗口…"),
                            );
                            let enter_send = te.has_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                            let btn_send = ui
                                .add_sized(Vec2::new(68.0, 46.0), egui::Button::new(RichText::new("发送")))
                                .clicked();
                            if (enter_send || btn_send) && !state.input_text.trim().is_empty() {
                                let txt = state.input_text.trim().to_string();
                                let payload = if state.reply_as_active_turn {
                                    if let Some(at) = &active_turn {
                                        json!({
                                            "agent": at.get("memberId").and_then(|s| s.as_str()).unwrap_or("owner"),
                                            "turnId": at.get("turnId").and_then(|s| s.as_str()),
                                            "generation": at.get("generation").and_then(|n| n.as_i64()).unwrap_or(1),
                                            "text": txt,
                                            "autoWake": true
                                        })
                                    } else {
                                        json!({ "text": txt, "autoWake": true })
                                    }
                                } else {
                                    json!({ "text": txt, "autoWake": true })
                                };
                                api.post_chat_room_message(rid.clone(), payload);
                            }
                        });
                    });
            },
        );

        ui.add_space(8.0);

        // ── 右栏：群成员列表 + 快速拉人 ────────────────────────────
        ui.allocate_ui_with_layout(
            Vec2::new(right_w, avail.y - 8.0),
            Layout::top_down(Align::LEFT),
            |ui| {
                Frame::new()
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(1.0_f32, tp.hairline))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(RichText::new("群成员").size(14.0).color(tp.text_primary));
                        ui.add_space(6.0);

                        let Some(detail) = state.detail.clone() else {
                            ui.label(RichText::new("暂无成员").size(12.0).color(tp.text_muted));
                            return;
                        };
                        let rid = detail
                            .get("room")
                            .and_then(|r| r.get("roomId"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string();
                        let active_speaker = detail
                            .get("activeTurn")
                            .and_then(|t| t.get("memberId"))
                            .and_then(|s| s.as_str());
                        let members = detail
                            .get("members")
                            .and_then(|m| m.as_array())
                            .cloned()
                            .unwrap_or_default();

                        egui::ScrollArea::vertical()
                            .id_salt("chat_room_members_scroll")
                            .max_height((avail.y - 160.0).max(120.0))
                            .show(ui, |ui| {
                                for m in members {
                                    let mid = m.get("memberId").and_then(|s| s.as_str()).unwrap_or("?");
                                    let dname = m.get("displayName").and_then(|s| s.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or(mid);
                                    let host = m.get("host").and_then(|s| s.as_str()).unwrap_or("soul");
                                    let mode = m.get("executionMode").and_then(|s| s.as_str()).unwrap_or("auto");
                                    let speaking = active_speaker == Some(mid);
                                    Frame::new()
                                        .fill(if speaking { tp.semantic_accent_soft } else { tp.bg_card })
                                        .stroke(Stroke::new(1.0_f32, if speaking { tp.accent_primary } else { tp.hairline }))
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(dname).size(12.5).color(tp.text_primary));
                                                if speaking {
                                                    ui.label(RichText::new("发言中").size(type_scale::MICRO).color(tp.accent_primary));
                                                }
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if ui.button("改名").clicked() {
                                                        if state.renaming_member_id.as_deref() == Some(mid) {
                                                            state.renaming_member_id = None;
                                                        } else {
                                                            state.renaming_member_id = Some(mid.to_string());
                                                            state.rename_member_input = dname.to_string();
                                                        }
                                                    }
                                                });
                                            });
                                            if state.renaming_member_id.as_deref() == Some(mid) {
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut state.rename_member_input)
                                                            .desired_width(95.0),
                                                    );
                                                    if ui.button("存").clicked()
                                                        && !state.rename_member_input.trim().is_empty()
                                                    {
                                                        api.rename_chat_room_member(
                                                            rid.clone(),
                                                            mid.to_string(),
                                                            state.rename_member_input.trim().to_string(),
                                                        );
                                                    }
                                                });
                                            }
                                            ui.label(
                                                RichText::new(format!(
                                                    "{host} · {}",
                                                    if mode == "manual" { "手动接力" } else { "自动" }
                                                ))
                                                .size(type_scale::MICRO)
                                                .color(tp.text_muted),
                                            );
                                        });
                                    ui.add_space(4.0);
                                }
                            });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(RichText::new("拉已检测智能体进群").size(12.0).color(tp.text_muted));
                        let existing_ids: Vec<String> = detail
                            .get("members")
                            .and_then(|m| m.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.get("memberId").and_then(|s| s.as_str()).map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default();
                        for ag in state.discovered_agents.clone() {
                            let aid = ag.get("id").and_then(|s| s.as_str()).unwrap_or("");
                            if aid.is_empty() || existing_ids.iter().any(|x| x == aid) {
                                continue;
                            }
                            let host = ag.get("host").and_then(|s| s.as_str()).unwrap_or("external");
                            let mode = ag.get("executionMode").and_then(|s| s.as_str()).unwrap_or("manual");
                            if ui
                                .add_sized(
                                    Vec2::new(ui.available_width(), 24.0),
                                    egui::Button::new(format!("+ 拉入 {aid}")),
                                )
                                .clicked()
                            {
                                api.add_chat_room_member(
                                    rid.clone(),
                                    json!({
                                        "name": aid,
                                        "host": host,
                                        "executionMode": mode
                                    }),
                                );
                            }
                            ui.add_space(2.0);
                        }
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        if ui
                            .add_sized(
                                Vec2::new(ui.available_width(), 26.0),
                                egui::Button::new("一键启用 Antigravity 自动唤醒"),
                            )
                            .on_hover_text("自动写入 ~/.gemini/antigravity/hooks.json，重启反重力开新对话自动同步令牌")
                            .clicked()
                        {
                            api.install_antigravity_hook();
                        }
                    });
            },
        );
    });
}
