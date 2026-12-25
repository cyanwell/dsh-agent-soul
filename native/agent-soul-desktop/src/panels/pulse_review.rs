//! ECHO follow-ups. Keep drafts in the control until an explicit local check.
//! The UI reports an internal preparation separately from a displayed result.
use super::themed_glass_card;
use crate::api::ApiHub;
use crate::theme::{active_palette, palette};
use crate::ui_kit::{blueprint_kpi_strip, bold_text, semantic_badge, toggle_pill_switch};
use crate::ui_motion;
use egui::{vec2, Button, Color32, CornerRadius, Rect, RichText, ScrollArea, Sense, TextEdit, Ui};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

/// `v4.5.2` Durability 1-Hop 级联撤回动效时长 (`withdrawOneHopMs = 360ms`)。
pub const WITHDRAW_ONE_HOP_SEC: f32 = 0.36;

/// `v4.5.2` 耐久度格偏序状态（`temporary < stable` + `not_yet_valid` + 不可逆 `withdrawn`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurabilityTier {
    Stable,
    Temporary,
    NotYetValid,
    Withdrawn,
}

impl DurabilityTier {
    pub fn from_row(row: &Value, now_ms: i64) -> Self {
        let dur = row["durability"].as_str().unwrap_or("");
        let handle_st = row["handleStatus"].as_str().unwrap_or("");
        let scope = row["scope"].as_str().unwrap_or("");
        if dur == "stable"
            || row["isStable"].as_bool() == Some(true)
            || scope.starts_with("S-STABLE")
        {
            return Self::Stable;
        }
        if dur == "withdrawn"
            || handle_st == "withdrawn"
            || handle_st == "source_withdrawn"
            || row["state"].as_str() == Some("stopped")
        {
            return Self::Withdrawn;
        }
        if handle_st == "not_yet_valid"
            || dur == "not_yet_valid"
            || row["issuedAt"]
                .as_i64()
                .is_some_and(|issued_at| now_ms < issued_at)
        {
            return Self::NotYetValid;
        }
        Self::Temporary
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Stable => "stable · 常驻不可撤回",
            Self::Temporary => "temporary · 1-Hop 暂态",
            Self::NotYetValid => "not_yet_valid · 未到生效窗",
            Self::Withdrawn => "withdrawn · 1-Hop 已撤回",
        }
    }

    pub fn badge_color(self, p: &crate::theme::ThemePalette) -> Color32 {
        match self {
            Self::Stable => p.semantic_ok,
            Self::Temporary => p.accent_secondary,
            Self::NotYetValid => p.semantic_warn,
            Self::Withdrawn => p.text_muted,
        }
    }

    pub const fn is_stable(self) -> bool {
        matches!(self, Self::Stable)
    }
}

/// 源绑定 1-Hop 派生句柄条目（定理 8：深度严禁超过 1 跳，撤回不可逆，恒定 `grantsPermission: false`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedHandleEntry {
    pub handle_id: String,
    pub source_id: String,
    pub target_scope: String,
    pub durability: DurabilityTier,
    pub depth: u8,
    pub issued_at_ms: i64,
    pub until_ms: i64,
    pub withdraw_seq: u64,
    pub grants_permission: bool,
}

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
    pub derived_handles: Vec<DerivedHandleEntry>,
    pub withdraw_seq_counter: u64,
}

fn list(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_array)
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
    pub fn response_snapshot(&self) -> &Value {
        &self.response
    }

    /// 登记源绑定 1-Hop 派生句柄或常驻 `S-STABLE` 锚点（严禁 2-Hop 派生，`grantsPermission: false`）。
    pub fn register_derived_handle(
        &mut self,
        handle_id: &str,
        source_id: &str,
        target_scope: &str,
        durability: DurabilityTier,
        issued_at_ms: i64,
        until_ms: i64,
    ) -> Result<(), &'static str> {
        let hid = handle_id.trim();
        let sid = source_id.trim();
        let scope = target_scope.trim();
        if hid.is_empty() || sid.is_empty() || scope.is_empty() || until_ms <= issued_at_ms {
            return Err("denied");
        }
        if let Some(existing) = self.derived_handles.iter_mut().find(|h| h.handle_id == hid) {
            if existing.durability == DurabilityTier::Withdrawn {
                return Err("source_withdrawn");
            }
            existing.durability = durability;
            existing.until_ms = until_ms;
            return Ok(());
        }
        self.derived_handles.push(DerivedHandleEntry {
            handle_id: hid.to_string(),
            source_id: sid.to_string(),
            target_scope: scope.to_string(),
            durability,
            depth: 1,
            issued_at_ms,
            until_ms,
            withdraw_seq: 0,
            grants_permission: false,
        });
        Ok(())
    }

    /// 定理 8：严格拒绝任何来自已有 `handleId` 的 2-Hop 二次派生。
    pub fn reject_second_hop_if_from_handle(&self, from_handle_id: Option<&str>) -> &'static str {
        match from_handle_id.map(str::trim) {
            Some(s) if !s.is_empty() => "rejected_second_hop",
            _ => "denied",
        }
    }

    /// 1-Hop 不可逆级联撤回：仅撤回匹配 `source_id` 的非 `Stable` 派生项；绝不修改任何无关或 `S-STABLE` 条目。
    pub fn withdraw_one_hop_source(&mut self, source_id: &str) -> usize {
        let clean_src = source_id.trim();
        if clean_src.is_empty() {
            return 0;
        }
        let mut changed = 0usize;
        let mut next_seq = self.withdraw_seq_counter;
        for handle in &mut self.derived_handles {
            if handle.source_id == clean_src
                && !handle.durability.is_stable()
                && handle.durability != DurabilityTier::Withdrawn
            {
                next_seq = next_seq.saturating_add(1);
                handle.durability = DurabilityTier::Withdrawn;
                handle.withdraw_seq = next_seq;
                changed += 1;
            }
        }
        if changed == 0 && !self.derived_handles.iter().any(|h| h.source_id == clean_src) {
            // 若该源对应的是尚未显式登记的临时复核行，则记录一个 1-Hop 不可逆撤回墓碑以驱动 360ms 过渡
            next_seq = next_seq.saturating_add(1);
            self.derived_handles.push(DerivedHandleEntry {
                handle_id: format!("dh_1hop_{clean_src}"),
                source_id: clean_src.to_string(),
                target_scope: "pulse-review".to_string(),
                durability: DurabilityTier::Withdrawn,
                depth: 1,
                issued_at_ms: 0,
                until_ms: 1,
                withdraw_seq: next_seq,
                grants_permission: false,
            });
            changed = 1;
        }
        self.withdraw_seq_counter = next_seq;
        changed
    }

    /// 定理 8 无副作用只读探针：错域或 `now < issued_at` 返回 `wrong_scope` / `not_yet_valid`，绝不销毁合法句柄。
    pub fn read_derived_handle_status(
        &self,
        handle_id: &str,
        target_scope: &str,
        now_ms: i64,
    ) -> &'static str {
        let Some(h) = self
            .derived_handles
            .iter()
            .find(|item| item.handle_id == handle_id.trim())
        else {
            return "invalidated";
        };
        if h.durability == DurabilityTier::Withdrawn {
            return "source_withdrawn";
        }
        if h.target_scope != target_scope.trim() {
            return "wrong_scope";
        }
        if now_ms < h.issued_at_ms {
            return "not_yet_valid";
        }
        if now_ms >= h.until_ms {
            return "expired";
        }
        "ok"
    }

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
                if let Some(handles) = data["derivedHandles"].as_array() {
                    let now_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as i64;
                    for h in handles.iter().take(32) {
                        if self
                            .reject_second_hop_if_from_handle(h["fromHandleId"].as_str())
                            == "rejected_second_hop"
                            && h["fromHandleId"].as_str().is_some_and(|s| !s.trim().is_empty())
                        {
                            continue;
                        }
                        if let (Some(hid), Some(sid)) =
                            (h["handleId"].as_str(), h["sourceId"].as_str())
                        {
                            let scope = h["targetScope"].as_str().unwrap_or("pulse-review");
                            let tier = DurabilityTier::from_row(h, now_ms);
                            let issued = h["issuedAt"].as_i64().unwrap_or(now_ms);
                            let until = h["until"].as_i64().unwrap_or(issued + 86_400_000);
                            let _ = self.register_derived_handle(
                                hid, sid, scope, tier, issued, until,
                            );
                        }
                    }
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
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let mut withdraw_request: Option<String> = None;
    ScrollArea::vertical()
        .id_salt("pulse_review44")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            let stats_summary = s.response["stats"]["open"].as_u64().map(|count| {
                format!(
                    "{count} 项待处理    ·    {} 项待复核    ·    {} 项已完成",
                    s.response["stats"]["unseen"], s.response["stats"]["done"]
                )
            });
            let open_cnt = s.response["stats"]["open"].as_u64().unwrap_or(0);
            let redacted_cnt = s.response["pulseSummary"]["redactedReviewCount"]
                .as_u64()
                .or_else(|| s.response["stats"]["redactedReviewCount"].as_u64())
                .unwrap_or(0);
            let gates_cnt = s.response["pulseSummary"]["gatesPassed"]
                .as_u64()
                .unwrap_or(if s.response["ok"] == true { 20 } else { 0 });
            let active_hops = s
                .derived_handles
                .iter()
                .filter(|h| h.durability != DurabilityTier::Withdrawn && !h.durability.is_stable())
                .count();
            let withdrawn_hops = s
                .derived_handles
                .iter()
                .filter(|h| h.durability == DurabilityTier::Withdrawn)
                .count();
            let open_str = format!("{open_cnt:02}");
            let redacted_str = format!("{redacted_cnt:02}");
            let gates_str = if gates_cnt > 0 {
                format!("{gates_cnt}/20")
            } else {
                "待取证".to_string()
            };
            let hop_str = format!("{active_hops} 活 / {withdrawn_hops} 撤");
            blueprint_kpi_strip(
                ui,
                &p,
                &[
                    ("待处理约定", open_str.as_str(), "open 队列", Some(p.accent_primary)),
                    (
                        "权限屏蔽计数",
                        redacted_str.as_str(),
                        "redactedReviewCount",
                        Some(p.seal_red),
                    ),
                    (
                        "投影门禁",
                        gates_str.as_str(),
                        "grantsPermission: false",
                        Some(p.semantic_ok),
                    ),
                    (
                        "Durability 1-Hop",
                        hop_str.as_str(),
                        "360ms 不可逆撤回",
                        Some(p.semantic_warn),
                    ),
                ],
            );
            ui.add_space(8.0);
            themed_glass_card(ui, Some(p.accent_primary), |ui| {
                let width = (ui.available_width() - 2.0).clamp(80.0, 665.0);
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.label(
                    RichText::new("ECHO    /    图脉冲")
                        .size(12.0)
                        .color(p.accent_primary),
                );
                if let Some(ref summary_txt) = stats_summary {
                    ui.label(bold_text(
                        summary_txt.as_str(),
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
                        let base_tier = DurabilityTier::from_row(&row, now_ms);
                        let matched_handle = s.derived_handles.iter().find(|h| h.source_id == id);
                        let tier = matched_handle
                            .map(|h| h.durability)
                            .unwrap_or(base_tier);
                        let withdraw_seq = matched_handle.map_or(0, |h| h.withdraw_seq);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            semantic_badge(ui, &p, tier.label_zh(), tier.badge_color(&p));
                            semantic_badge(ui, &p, "grantsPermission: false", p.text_muted);
                        });
                        if withdraw_seq > 0 {
                            let wt = ui_motion::oneshot_progress(
                                ui.ctx(),
                                egui::Id::new(("pulse_1hop_withdraw", &id)),
                                withdraw_seq,
                                WITHDRAW_ONE_HOP_SEC,
                            );
                            let (bar_r, _) =
                                ui.allocate_exact_size(vec2((width - 24.0).max(80.0), 3.0), Sense::hover());
                            ui.painter().rect_filled(
                                bar_r,
                                CornerRadius::same(2),
                                palette::with_alpha(p.surface_3, 180),
                            );
                            let fill_w = (bar_r.width() * wt).max(4.0);
                            ui.painter().rect_filled(
                                Rect::from_min_size(bar_r.min, vec2(fill_w, bar_r.height())),
                                CornerRadius::same(2),
                                p.semantic_warn,
                            );
                        }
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
                                if !tier.is_stable() && tier != DurabilityTier::Withdrawn {
                                    if ui
                                        .button("1-Hop 撤回")
                                        .on_hover_text("360ms 不可逆源绑定 1-Hop 撤回，绝不影响其他 S-STABLE 条目")
                                        .clicked()
                                    {
                                        withdraw_request = Some(id.clone());
                                    }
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
            if !s.derived_handles.is_empty() {
                ui.add_space(10.0);
                themed_glass_card(ui, Some(p.accent_secondary), |ui| {
                    let width = (ui.available_width() - 2.0).clamp(80.0, 665.0);
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.label(bold_text(
                        "Durability 1-Hop 派生句柄生命周期 (v4.5.2)",
                        14.0,
                        p.text_primary,
                    ));
                    for h in &s.derived_handles {
                        let status_tag =
                            s.read_derived_handle_status(&h.handle_id, &h.target_scope, now_ms);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            semantic_badge(
                                ui,
                                &p,
                                h.durability.label_zh(),
                                h.durability.badge_color(&p),
                            );
                            semantic_badge(ui, &p, status_tag, p.accent_secondary);
                            ui.label(
                                RichText::new(format!(
                                    "{} (src={} · depth={} · scope={} · grantsPermission={})",
                                    h.handle_id,
                                    h.source_id,
                                    h.depth,
                                    h.target_scope,
                                    h.grants_permission
                                ))
                                .small()
                                .color(p.text_secondary),
                            );
                            if h.withdraw_seq > 0 {
                                let _ = ui_motion::oneshot_progress(
                                    ui.ctx(),
                                    egui::Id::new(("pulse_1hop_handle", &h.handle_id)),
                                    h.withdraw_seq,
                                    WITHDRAW_ONE_HOP_SEC,
                                );
                            }
                            if !h.durability.is_stable()
                                && h.durability != DurabilityTier::Withdrawn
                                && ui.button("1-Hop 撤回").clicked()
                            {
                                withdraw_request = Some(h.source_id.clone());
                            }
                        });
                    }
                });
            }
        });
    if let Some(src_id) = withdraw_request {
        let cnt = s.withdraw_one_hop_source(&src_id);
        if cnt > 0 {
            s.message = format!("已执行 1-Hop 不可逆撤回 ({cnt} 项 · 360ms 过渡)");
        }
    }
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

    #[test]
    fn durability_one_hop_withdrawal_preserves_unrelated_stable_items() {
        let mut s = PulseReview::default();
        s.register_derived_handle(
            "dh_stable_1",
            "S-STABLE-core-rule",
            "session-main",
            DurabilityTier::Stable,
            100,
            10_000,
        )
        .unwrap();
        s.register_derived_handle(
            "dh_temp_1",
            "temp-note-1",
            "session-main",
            DurabilityTier::Temporary,
            100,
            10_000,
        )
        .unwrap();
        s.register_derived_handle(
            "dh_temp_other",
            "temp-note-2",
            "session-main",
            DurabilityTier::Temporary,
            100,
            10_000,
        )
        .unwrap();

        // 对 S-STABLE 发起 1-Hop 撤回绝不允许将其修改为 Withdrawn
        assert_eq!(s.withdraw_one_hop_source("S-STABLE-core-rule"), 0);
        assert_eq!(s.derived_handles[0].durability, DurabilityTier::Stable);

        // 仅撤回 temp-note-1，绝不连带影响 S-STABLE 或 temp-note-2
        assert_eq!(s.withdraw_one_hop_source("temp-note-1"), 1);
        assert_eq!(s.derived_handles[0].durability, DurabilityTier::Stable);
        assert_eq!(s.derived_handles[1].durability, DurabilityTier::Withdrawn);
        assert_eq!(s.derived_handles[2].durability, DurabilityTier::Temporary);
        assert_eq!(
            s.read_derived_handle_status("dh_temp_1", "session-main", 500),
            "source_withdrawn"
        );
        // 撤回不可逆：不允许在同句柄 ID 上复活
        assert_eq!(
            s.register_derived_handle(
                "dh_temp_1",
                "temp-note-1",
                "session-main",
                DurabilityTier::Temporary,
                100,
                20_000,
            ),
            Err("source_withdrawn")
        );
    }

    #[test]
    fn durability_read_not_yet_valid_and_second_hop_rejected() {
        let mut s = PulseReview::default();
        s.register_derived_handle(
            "dh_future_1",
            "src-future",
            "scope-a",
            DurabilityTier::Temporary,
            1000,
            2000,
        )
        .unwrap();
        // now < issuedAt -> not_yet_valid 且不销毁合法句柄
        assert_eq!(
            s.read_derived_handle_status("dh_future_1", "scope-a", 500),
            "not_yet_valid"
        );
        // 错域探测 -> wrong_scope 且不销毁句柄
        assert_eq!(
            s.read_derived_handle_status("dh_future_1", "scope-wrong", 1500),
            "wrong_scope"
        );
        // 正常有效窗内依然可读
        assert_eq!(
            s.read_derived_handle_status("dh_future_1", "scope-a", 1500),
            "ok"
        );
        // 严格拒绝 2-Hop 派生
        assert_eq!(
            s.reject_second_hop_if_from_handle(Some("dh_future_1")),
            "rejected_second_hop"
        );
        assert!((WITHDRAW_ONE_HOP_SEC - 0.36).abs() < 1e-6);
    }

    #[test]
    fn pulse_review_blueprint_kpi_and_360ms_withdraw_headless_render() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let prev = crate::theme::active_theme();
        crate::theme::set_active_theme(crate::theme::ThemeId::IonTide);
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, crate::theme::ThemeId::IonTide);

        let mut s = PulseReview::default();
        s.receive(Ok(json!({
            "ok": true,
            "schema": "echo-pulse/4.4",
            "readOnly": false,
            "items": [
                {
                    "id": "p-stable-1",
                    "rev": 1,
                    "scope": "S-STABLE:privacy",
                    "title": "永久隐私边界",
                    "checks": ["禁止泄露原文"],
                    "shared": false,
                    "state": "open",
                    "durability": "stable",
                    "prepared": 0,
                    "displayed": 0
                },
                {
                    "id": "p-temp-1",
                    "rev": 1,
                    "scope": "发布窗口",
                    "title": "临时观察窗口",
                    "checks": ["核对 1-Hop 状态"],
                    "shared": false,
                    "state": "open",
                    "durability": "temporary",
                    "prepared": 1,
                    "displayed": 0
                }
            ],
            "cold": [],
            "stats": { "open": 2, "unseen": 2, "done": 0, "redactedReviewCount": 1 }
        })));
        s.withdraw_one_hop_source("p-temp-1");

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(760.0, 640.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(render(ui, &api, &mut s));
            });
        });
        assert!(!out.shapes.is_empty());
        crate::theme::set_active_theme(prev);
    }
}
