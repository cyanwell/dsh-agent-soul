//! ECHO follow-ups. Keep drafts in the control until an explicit local check.
//! The UI reports an internal preparation separately from a displayed result.
use super::themed_glass_card;
use crate::api::ApiHub;
use crate::theme::active_palette;
use crate::ui_kit::{bold_text, toggle_pill_switch};
use egui::{Button, RichText, ScrollArea, TextEdit, Ui};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct PulseReview {
    diagnostics: bool,
    loaded: bool,
    busy: bool,
    adding: bool,
    response: Value,
    operation: Option<Value>,
    retry: Option<Value>,
    message: String,
    scope: String,
    title: String,
    checks: String,
    session: String,
    shared: bool,
    editing: Option<(String, i64)>,
    target: String,
    draft: String,
    complete: bool,
    result: String,
    delete_pending: String,
}

fn list(row: &Value, key: &str) -> String {
    row[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("、")
}

fn check_label(result: &Value) -> String {
    match result["state"].as_str().unwrap_or("") {
        "covered" => format!(
            "核对项均有字面线索 · 最短组合 {} 字符。实际完成情况请再核实。",
            result["proof"]["cost"]
        ),
        "gap" => format!("完整草稿中未出现  {}", list(result, "missing")),
        "unknown" => format!("资料不完整或含否定，待核实  {}", list(result, "unverified")),
        _ => "当前预算内证据不足，请查看原稿。".into(),
    }
}

impl PulseReview {
    fn start(&mut self, api: &ApiHub, mut op: Option<Value>) {
        if self.busy {
            return;
        }
        if let Some(request) = op.as_mut() {
            if request["op"].is_null() {
                let n = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                request["op"] = json!(format!("rust-{}-{n}", std::process::id()));
            }
        }
        self.busy = true;
        self.message.clear();
        self.operation = op.clone();
        api.pulse_review(op);
    }

    pub fn receive(&mut self, result: Result<Value, String>) {
        let command = self.operation.take();
        self.busy = false;
        self.loaded = true;
        match result {
            Ok(data)
                if data["ok"] == true
                    && data["schema"] == "echo-pulse/4.4"
                    && data["items"].is_array() =>
            {
                self.retry = None;
                let action = command
                    .as_ref()
                    .and_then(|c| c["action"].as_str())
                    .unwrap_or("");
                if matches!(action, "create" | "edit") {
                    self.adding = false;
                    self.editing = None;
                    self.title.clear();
                    self.scope.clear();
                    self.checks.clear();
                    self.session.clear();
                    self.shared = false;
                }
                if action == "inspect" {
                    self.result = check_label(&data["review"]);
                }
                if !self.target.is_empty()
                    && !data["items"].as_array().is_some_and(|items| {
                        items
                            .iter()
                            .any(|r| r["id"] == self.target && r["state"] == "open")
                    })
                {
                    self.target.clear();
                    self.draft.clear();
                    self.complete = false;
                    self.result.clear();
                }
                if action == "rotate" {
                    self.message = format!(
                        "已内部复核 {} 项，没有发送通知。",
                        data["cold"].as_array().map_or(0, Vec::len)
                    );
                }
                if !matches!(action, "inspect" | "shown") {
                    self.result.clear();
                }
                self.response = data;
            }
            other => {
                self.retry = command;
                self.message = match other {
                    Err(e) => format!("复核服务未同步，请检查电脑核心或刷新。{e}"),
                    Ok(v) => v["error"]
                        .as_str()
                        .unwrap_or("需要 4.4 复核接口，请先更新核心。")
                        .to_string(),
                };
                self.response = Value::Null;
            }
        }
    }

    fn form(&mut self, ui: &mut Ui, api: &ApiHub) {
        let p = active_palette();
        themed_glass_card(ui, Some(p.accent_secondary), |ui| {
            let width = (ui.available_width() - 2.0).clamp(80.0, 665.0);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 7.0;
            ui.label(bold_text(
                if self.editing.is_some() {
                    "修订约定"
                } else {
                    "登记一项约定"
                },
                15.0,
                p.text_primary,
            ));
            for (value, hint, cap) in [
                (&mut self.scope, "主题，例如 发布校对", 64),
                (&mut self.title, "原有约定，例如 核对发布资料", 160),
                (&mut self.checks, "核对项，用逗号隔开，最多 8 项", 380),
                (
                    &mut self.session,
                    "可选 · 只在指定会话预备线索，填写会话 ID",
                    128,
                ),
            ] {
                ui.add(
                    TextEdit::singleline(value)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint)
                        .char_limit(cap),
                );
            }
            toggle_pill_switch(
                ui,
                &mut self.shared,
                "共享给配对设备，允许更新状态",
                p.accent_primary,
            );
            ui.label(
                RichText::new("只记录明确登记的事项。预备线索不会自动安排通知。")
                    .small()
                    .color(p.text_muted),
            );
            ui.horizontal_wrapped(|ui| {
                let ready=!self.busy&&[&self.scope,&self.title,&self.checks].iter().all(|s|!s.trim().is_empty());
                if ui.add_enabled(ready,Button::new("保存约定")).clicked(){
                    let mut payload=json!({"action":"create","scope":self.scope,"title":self.title,"checks":self.checks,
                        "sessionId":self.session,"shared":self.shared});
                    if let Some((id,rev))=&self.editing {
                        payload["action"]=json!("edit");
                        payload["id"]=json!(id);
                        payload["rev"]=json!(rev);
                    }
                    self.start(api,Some(payload));
                }
                if ui.button("取消").clicked(){
                    self.adding=false;
                    self.editing=None;
                }
            });
        });
    }
}

pub(super) fn render(ui: &mut Ui, api: &ApiHub, s: &mut PulseReview) -> bool {
    let p = active_palette();
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut s.diagnostics, false, "约定复核");
        ui.selectable_value(&mut s.diagnostics, true, "会话激活与推理链");
        if s.busy {
            ui.spinner();
        }
    });
    ui.add_space(8.0);
    if s.diagnostics {
        return false;
    }
    if !s.loaded && !s.busy {
        s.start(api, None);
    }
    let mutable = s.response["readOnly"] == false && !s.busy;
    ScrollArea::vertical()
        .id_salt("pulse_review44")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            themed_glass_card(ui, Some(p.accent_primary), |ui| {
                let width = (ui.available_width() - 2.0).clamp(80.0, 665.0);
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 7.0;
                let stats = &s.response["stats"];
                ui.label(
                    RichText::new("ECHO    /    图脉冲")
                        .size(12.0)
                        .color(p.accent_primary),
                );
                if let Some(count) = stats["open"].as_u64() {
                    ui.label(bold_text(
                        format!(
                            "{count} 项待处理    ·    {} 项待复核    ·    {} 项已完成",
                            stats["unseen"], stats["done"]
                        ),
                        17.0,
                        p.text_primary,
                    ));
                    ui.label(
                        RichText::new("核对旧约定与当前草稿。内部预备和实际进展分开记录。")
                            .color(p.text_secondary),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!s.busy, Button::new("刷新")).clicked() {
                        s.start(api, None);
                    }
                    if ui
                        .add_enabled(mutable, Button::new("＋ 登记约定"))
                        .clicked()
                    {
                        s.adding = true;
                        s.editing = None;
                        s.title.clear();
                        s.scope.clear();
                        s.session.clear();
                        s.checks.clear();
                        s.shared = false;
                    }
                    if ui.add_enabled(mutable, Button::new("复核低热项")).clicked() {
                        s.start(api, Some(json!({"action":"rotate"})));
                    }
                    if s.retry.is_some()
                        && ui.add_enabled(!s.busy, Button::new("重试原操作")).clicked()
                    {
                        s.start(api, s.retry.clone());
                    }
                });
                if !s.message.is_empty() {
                    ui.colored_label(p.text_secondary, &s.message);
                }
                if s.response["readOnly"] == true {
                    ui.label("只读模式");
                }
            });
            if s.adding && s.response["readOnly"] == false {
                s.form(ui, api);
            }
            let mut rows = s.response["items"].as_array().cloned().unwrap_or_default();
            let cold = s.response["cold"].as_array().cloned().unwrap_or_default();
            rows.sort_by_key(|row| (!cold.contains(&row["id"]), row["state"] != "open"));
            if rows.is_empty() && mutable && !s.adding {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("还没有约定。登记主题和核对项后，可以按原要求检查草稿。")
                        .color(p.text_muted),
                );
            }
            for row in rows {
                let id = row["id"].as_str().unwrap_or("").to_string();
                let state = row["state"].as_str().unwrap_or("");
                let command = |action: &str| json!({"id":id,"rev":row["rev"],"action":action});
                ui.add_space(9.0);
                ui.push_id(&id, |ui| {
                    themed_glass_card(ui, Some(p.accent_secondary), |ui| {
                        let width = (ui.available_width() - 2.0).clamp(80.0, 665.0);
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 7.0;
                        let status = match state {
                            "open" => "待处理",
                            "done" => "已完成",
                            "later" => "已延后",
                            "stopped" => "已停止",
                            _ => "待核实",
                        };
                        if cold.contains(&row["id"]) {
                            ui.colored_label(p.accent_secondary, "本轮复核");
                        }
                        let mode = if row["shared"] == true {
                            "共享"
                        } else {
                            "仅电脑"
                        };
                        ui.label(
                            RichText::new(format!(
                                "{}  /  {status}  ·  {mode}  ·  r{}",
                                row["scope"].as_str().unwrap_or(""),
                                row["rev"]
                            ))
                            .color(p.accent_primary),
                        );
                        ui.label(bold_text(
                            row["title"].as_str().unwrap_or(""),
                            15.0,
                            p.text_primary,
                        ));
                        ui.label(RichText::new(list(&row, "checks")).color(p.text_secondary));
                        if state == "done" {
                            ui.colored_label(
                                p.text_muted,
                                match row["actor"].as_str() {
                                    Some("user") => "用户确认完成",
                                    Some("assistant") => "助手代办",
                                    _ => "其他来源",
                                },
                            );
                        } else if state == "later" {
                            if let Some(until) = row["until"].as_u64() {
                                let now = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_millis() as u64;
                                let minutes = until.saturating_sub(now).div_ceil(60000);
                                ui.colored_label(
                                    p.text_muted,
                                    format!("约 {minutes} 分钟后可再核对"),
                                );
                            }
                        }
                        ui.label(
                            RichText::new(format!(
                                "内部预备 {} 次    ·    已提示缺项 {} 版{}",
                                row["prepared"],
                                row["displayed"],
                                match row["feedback"].as_str() {
                                    Some("helpful") => "    ·    已反馈有帮助",
                                    Some("irrelevant") => "    ·    不适用",
                                    _ => "",
                                }
                            ))
                            .small()
                            .color(p.text_muted),
                        );
                        ui.add_enabled_ui(mutable, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if state == "open" {
                                    if ui.button("核对草稿").clicked() {
                                        if s.target != id {
                                            s.draft.clear();
                                            s.complete = false;
                                            s.result.clear();
                                        }
                                        s.target = id.clone();
                                    }
                                    for (label, action) in [
                                        ("已完成", "done"),
                                        ("延后一天", "later"),
                                        ("有帮助", "helpful"),
                                        ("不适用", "irrelevant"),
                                        ("停止提醒", "stop"),
                                    ] {
                                        if ui.button(label).clicked() {
                                            s.start(api, Some(command(action)));
                                        }
                                    }
                                } else if ui.button("恢复待处理").clicked() {
                                    s.start(api, Some(command("reopen")));
                                }
                                if state == "open" && ui.button("助手已代办").clicked() {
                                    let mut done = command("done");
                                    done["actor"] = json!("assistant");
                                    s.start(api, Some(done));
                                }
                                if ui.button("修订").clicked() {
                                    s.editing =
                                        Some((id.clone(), row["rev"].as_i64().unwrap_or(0)));
                                    s.scope = row["scope"].as_str().unwrap_or("").into();
                                    s.title = row["title"].as_str().unwrap_or("").into();
                                    s.session = row["sessionId"].as_str().unwrap_or("").into();
                                    s.checks = list(&row, "checks");
                                    s.shared = row["shared"] == true;
                                    s.adding = true;
                                }
                                if s.delete_pending == id {
                                    if ui.button("确认删除约定").clicked() {
                                        s.delete_pending.clear();
                                        s.start(api, Some(command("delete")));
                                    }
                                    if ui.button("保留").clicked() {
                                        s.delete_pending.clear();
                                    }
                                } else if ui.button("删除").clicked() {
                                    s.delete_pending = id.clone();
                                }
                            });
                            if s.target == id && state == "open" {
                                if ui
                                    .add(
                                        TextEdit::multiline(&mut s.draft)
                                            .desired_rows(3)
                                            .char_limit(16384)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("在本机核心比对草稿，不保存正文"),
                                    )
                                    .changed()
                                {
                                    s.result.clear();
                                }
                                let was_complete = s.complete;
                                toggle_pill_switch(
                                    ui,
                                    &mut s.complete,
                                    "这是完整草稿",
                                    p.accent_primary,
                                );
                                if was_complete != s.complete {
                                    s.result.clear();
                                }
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add_enabled(
                                            !s.draft.trim().is_empty(),
                                            Button::new("按原约定检查"),
                                        )
                                        .clicked()
                                    {
                                        let mut call = command("inspect");
                                        call["text"] = json!(s.draft);
                                        call["complete"] = json!(s.complete);
                                        s.start(api, Some(call));
                                    }
                                    if ui.button("收起并清空").clicked() {
                                        s.target.clear();
                                        s.draft.clear();
                                        s.result.clear();
                                    }
                                });
                                if !s.result.is_empty() {
                                    let label = ui.colored_label(p.accent_primary, &s.result);
                                    if s.response["review"]["state"] == "gap"
                                        && ui.is_rect_visible(label.rect)
                                        && !s.busy
                                    {
                                        s.start(api, Some(command("shown")));
                                    }
                                }
                            }
                        });
                    })
                });
            }
        });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_rejects_legacy_and_keeps_draft_on_failure() {
        let mut s = PulseReview {
            draft: "local text".into(),
            ..Default::default()
        };
        s.receive(Ok(json!({"ok":true,"items":[]})));
        assert!(!s.message.is_empty());
        s.receive(Err("offline".into()));
        assert_eq!(s.draft, "local text");
        assert!(!s.busy);
        assert!(
            check_label(&json!({"state":"gap","missing":["入口","版本"]})).contains("入口、版本")
        );
    }
}
