//! Separate OneChat workspace. SessionStore and the local Harness own all
//! transcript, routing, scope and task state. No streaming callbacks or model
//! settings from regular chat are reused as OneChat state.
#[path = "onechat_surface.rs"]
mod surface;
use crate::api::ApiHub;
use crate::theme::active_palette;
use crate::ui_kit::{
    interactive_chip, micro_pill_button, scoped_bold, styled_slider, toggle_pill_switch,
};
use egui::{vec2, Align, Layout, RichText, ScrollArea, TextEdit, Ui};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Default, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Run {
    topic: String,
    request_id: String,
    revision: u64,
    reason: String,
    status: String,
    persistent: bool,
    round: u32,
    max_rounds: u32,
    step: String,
    linked: u32,
    context_tokens: u32,
}
impl Run {
    fn pending(&self) -> bool {
        self.status == "running"
            || self.persistent && !matches!(self.status.as_str(), "complete" | "stopped")
    }
    fn label(&self) -> &'static str {
        match self.status.as_str() {
            "running" => "运行中",
            "waiting" => "等待确认",
            "paused" => "已暂停",
            "review" => "待验收",
            "complete" => "已完成",
            "stopped" => "已停止",
            _ => "待核对",
        }
    }
    fn needs_reply(&self) -> bool {
        self.persistent && self.status == "waiting" && self.reason == "user-input"
    }
    fn control(&self, cmd: &str, reply: &str) -> Value {
        json!({"action":"control","topic":self.topic,"requestId":self.request_id,
             "revision":self.revision,"command":cmd,"text":reply})
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Topic {
    id: String,
    session_id: String,
    title: String,
    run: Option<Run>,
}
#[derive(Deserialize)]
struct Message {
    role: String,
    text: String,
    topic: Option<String>,
    #[serde(default)]
    retired: bool,
}
#[derive(Deserialize, Clone)]
struct Anchor {
    topic: String,
    seq: u64,
    stamp: String,
    preview: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default, rename = "tooLong")]
    too_long: bool,
    #[serde(default)]
    parents: Vec<u64>,
    #[serde(default)]
    issue: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Snapshot {
    topics: Vec<Topic>,
    messages: Vec<Message>,
    active: u32,
    max_parallel: u32,
    readonly: bool,
    model_ready: bool,
    selected: Option<String>,
    revision: u64,
}
#[derive(Clone)]
struct Draft {
    text: String,
    continuing: bool,
    rounds: u32,
    minutes: u32,
    refs: Vec<Anchor>,
    restore: Option<(String, String)>,
    retry: Option<(Value, String)>,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            text: String::new(),
            continuing: false,
            rounds: 8,
            minutes: 30,
            refs: vec![],
            restore: None,
            retry: None,
        }
    }
}
impl Draft {
    fn send(&mut self, target: Option<&str>, force_new: bool) -> Value {
        let refs = self
            .refs
            .iter()
            .map(|a| json!({"topic":a.topic,"seq":a.seq,"stamp":a.stamp}))
            .collect::<Vec<_>>();
        let mut cmd = json!({"action":"send","topic":target,"newTopic":force_new,
          "text":self.text.trim(),"persistent":self.continuing,"refs":refs,
          "maxRounds":self.rounds,"maxMinutes":self.minutes});
        if !self.retry.as_ref().is_some_and(|(v, _)| v == &cmd) {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            self.retry = Some((
                cmd.clone(),
                format!("native-{}-{}", std::process::id(), stamp),
            ));
        }
        if let Some((_, id)) = &self.retry {
            cmd["requestId"] = json!(id);
        }
        cmd
    }
    fn accept_advice(&mut self, original: &str, out: &str) -> bool {
        if original != self.text || out == original || out.trim().is_empty() {
            return false;
        }
        self.restore = Some((self.text.clone(), out.to_string()));
        self.text = out.to_owned();
        true
    }
    fn restore(&mut self) {
        if let Some((initial, revised)) = self.restore.take() {
            if self.text == revised {
                self.text = initial;
            }
        }
    }
}
enum Op {
    View,
    Quotes,
    Enrol,
    Send,
    Modify(bool),
    Advice(String),
    Recommend(Option<String>, String),
    Forget,
}
struct Pending {
    op: Op,
    rx: Receiver<Result<Value, String>>,
}

pub(super) struct OneChatState {
    open: bool,
    fresh: bool,
    refresh: Option<Instant>,
    snapshot: Snapshot,
    topic: Option<String>,
    draft: Draft,
    drafts: HashMap<Option<String>, Draft>,
    waiting: Option<Pending>,
    title: String,
    message: String,
    quotes: Vec<Anchor>,
    quote_source: Option<String>,
    proposed_for: Option<String>,
    quote_filter: String,
    choice: Vec<String>,
    choose: bool,
    force_new: bool,
    show_topics: bool,
    confirm: Option<(String, u64, String)>,
}
impl Default for OneChatState {
    fn default() -> Self {
        Self {
            open: false,
            fresh: false,
            refresh: None,
            snapshot: Snapshot::default(),
            topic: None,
            draft: Draft::default(),
            drafts: HashMap::new(),
            waiting: None,
            title: String::new(),
            message: String::new(),
            quotes: vec![],
            quote_source: None,
            proposed_for: None,
            quote_filter: String::new(),
            choice: vec![],
            choose: false,
            force_new: false,
            show_topics: false,
            confirm: None,
        }
    }
}
fn brief(s: &str, n: usize) -> String {
    let mut v = s.chars().take(n).collect::<String>();
    if v.len() < s.len() {
        v.push_str("...");
    }
    v
}
fn error_for(code: &str) -> &'static str {
    match code {
        "STALE_RUN" | "HISTORY_CHANGED" => "会话已变化，请刷新核对。",
        "TOPIC_BUSY" | "CAPACITY" => "任务仍在执行，等它结束后再试。",
        "MODEL_NOT_READY" => "当前模型未就绪，请检查设置。",
        "UNSUPPORTED_CONTEXT_BACKEND" => {
            "当前执行器不支持逐步复核，请改用内置模型接口，或取消引文和持续模式。"
        }
        "TASK_NEEDS_DECISION" => "请先验收或停止旧任务。",
        "ANSWER_REQUIRED" => "请在输入框中补充答复。",
        "LIMIT_REACHED" => "预算已用完，请停止后另开任务。",
        "SOURCE_UNAVAILABLE" | "INELIGIBLE_SESSION" => "只能接入本工作区可读的原生会话。",
        "REQUEST_RETIRED" => "请求已处理并移出近期记录，请核对原会话。",
        "PARENT_REQUIRED" => "请把这条原话所需的上游依据也加入本轮。",
        "REFERENCE_CHANGED" => "原话发生变化或超出预算，请重新选择。",
        "REVIEW_REQUIRED" => "请先检查任务产物和回执。",
        "SOUL_READONLY" => "当前为只读状态。",
        _ => "没有收到成功回执，请刷新后核对原会话。",
    }
}
impl OneChatState {
    pub(super) fn open(&mut self) {
        self.open = true;
        self.refresh = None;
        self.fresh = false;
    }
    pub(super) fn visible(&self) -> bool {
        self.open
    }
    fn select(&mut self, next: Option<String>) {
        if self.waiting.is_some() {
            return;
        }
        self.drafts
            .insert(self.topic.take(), std::mem::take(&mut self.draft));
        self.draft = self.drafts.remove(&next).unwrap_or_default();
        self.topic = next;
        self.snapshot.messages.clear();
        self.quotes.clear();
        self.quote_source = None;
        self.proposed_for = None;
        self.quote_filter.clear();
        self.message.clear();
        self.fresh = false;
        self.refresh = None;
        self.choose = false;
        self.force_new = false;
        self.choice.clear();
        self.show_topics = false;
        self.confirm = None;
    }
    fn active(&self) -> Option<&Topic> {
        self.snapshot
            .topics
            .iter()
            .find(|t| Some(&t.id) == self.topic.as_ref())
    }
    fn send_request(&mut self, api: &ApiHub, op: Op, id: Option<&str>, body: Option<Value>) {
        if self.waiting.is_some() {
            return;
        }
        let rx = api.onechat_request(id, body, matches!(&op, Op::Advice(_)));
        self.waiting = Some(Pending { op, rx });
    }
    fn receive(&mut self, op: Op, response: Result<Value, String>) {
        let Ok(reply) = response else {
            self.message = "未收到回执，原稿已保留。请刷新确认，避免重复操作。".to_owned();
            self.refresh = Some(Instant::now() + Duration::from_secs(8));
            self.fresh = false;
            return;
        };
        if reply["ok"].as_bool() != Some(true) {
            let code = reply["code"].as_str().unwrap_or_default();
            if matches!(op, Op::View) {
                if code == "SOURCE_UNAVAILABLE" {
                    self.select(None);
                }
                self.snapshot = Snapshot::default();
                self.fresh = false;
            }
            self.message = error_for(code).to_owned();
            self.refresh = Some(Instant::now() + Duration::from_secs(4));
            return;
        }
        match op {
            Op::View => {
                if let Ok(view) = serde_json::from_value::<Snapshot>(reply) {
                    if view.selected != self.topic {
                        self.fresh = false;
                        self.refresh = None;
                        return;
                    }
                    let delay = if view.active > 0 { 1400 } else { 18000 };
                    self.snapshot = view;
                    self.fresh = true;
                    self.refresh = Some(Instant::now() + Duration::from_millis(delay));
                } else {
                    self.message = "响应格式不匹配，请核对内核版本。".to_owned();
                    self.fresh = false;
                    self.refresh = Some(Instant::now() + Duration::from_secs(18));
                }
            }
            Op::Recommend(target, draft) => {
                if target != self.topic || draft != self.draft.text || !self.fresh {
                    self.message = "草稿或话题已变化，请重新找依据。".into();
                    return;
                }
                self.quotes.clear();
                self.quote_source = None;
                self.proposed_for = None;
                if reply["requiresSelection"] != true || reply["grantsPermission"] != false {
                    self.message = "未获得可核对的候选原话。".into();
                    return;
                }
                self.quotes = serde_json::from_value::<Vec<Anchor>>(reply["items"].clone())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|row| {
                        self.topic.as_ref() != Some(&row.topic)
                            && self.snapshot.topics.iter().any(|t| t.id == row.topic)
                            && !row.too_long
                            && row.text.as_ref().is_some_and(|s| !s.trim().is_empty())
                            && !row.stamp.is_empty()
                    })
                    .take(8)
                    .collect();
                self.quotes.reverse();
                if self.quotes.is_empty() {
                    self.message = "没有找到可用的原话，可以在来源话题里按关键词核查。".into();
                } else {
                    self.show_topics = false;
                    self.proposed_for = Some(draft);
                    self.message = if reply["partial"] == true {
                        "仅检查了部分历史。请核对来源，再选择本轮引文。"
                    } else {
                        "候选原话只在本机显示。点「加入」才会引用，发送前重新核验。"
                    }
                    .into();
                }
            }
            Op::Quotes => {
                self.quotes = serde_json::from_value::<Vec<Anchor>>(reply["anchors"].clone())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|row| {
                        Some(&row.topic) == self.quote_source.as_ref()
                            && self.topic.as_ref() != Some(&row.topic)
                    })
                    .collect();
                self.show_topics = false;
                let note = if self.quotes.is_empty() {
                    "没有可引用的原话，可换关键词或原话编号再查。"
                } else {
                    "请核对全文再选择。提交时重新验证来源。"
                };
                self.message = if reply["truncated"].as_bool() == Some(true) {
                    format!("仅检查了最近一段历史。{note}")
                } else {
                    note.to_owned()
                };
            }
            Op::Enrol => {
                if let Some(id) = reply.pointer("/topic/id").and_then(Value::as_str) {
                    self.title.clear();
                    self.select(Some(id.to_owned()));
                }
            }
            Op::Send => {
                if reply["needsChoice"] == true {
                    self.choice = reply
                        .pointer("/route/options")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|r| r["id"].as_str().map(str::to_owned))
                        .collect();
                    self.choose = true;
                    self.message = "去向不明确，请选一个话题再发送。".to_owned();
                } else if let Some(id) = reply.pointer("/run/topic").and_then(Value::as_str) {
                    self.draft = Draft::default();
                    self.select(Some(id.to_owned()));
                    self.message = "已接入独立话题。点主对话可自动分流下一条。".to_owned();
                }
            }
            Op::Modify(clear) => {
                if clear {
                    self.draft = Draft::default();
                }
                self.refresh = None;
                self.fresh = false;
                self.message = "已收到任务状态回执。".to_owned();
            }
            Op::Advice(original) => {
                let predicting = original.trim().is_empty();
                let next = if predicting {
                    reply["suggestion"].as_str()
                } else if reply["original"].as_str() == Some(original.as_str()) {
                    reply["enhanced"].as_str()
                } else {
                    None
                };
                let changed = next.is_some_and(|s| {
                    s.chars().count() <= 24000 && self.draft.accept_advice(&original, s)
                });
                self.message = match (changed, predicting) {
                    (true, true) => "已填入本地建议，等待你确认发送。",
                    (true, false) => "万我智库已补充草稿，尚未发送。",
                    _ => "未找到可用的补充，或输入已变化。已保留原稿。",
                }
                .to_owned();
            }
            Op::Forget => {
                let old = self.topic.clone();
                self.select(None);
                self.drafts.remove(&old);
                self.message = "已移除话题索引，原会话仍保留。".to_owned();
            }
        }
    }
    fn poll(&mut self, ui: &Ui, api: &ApiHub) {
        if let Some(task) = self.waiting.take() {
            match task.rx.try_recv() {
                Ok(r) => self.receive(task.op, r),
                Err(TryRecvError::Empty) => self.waiting = Some(task),
                Err(TryRecvError::Disconnected) => self.receive(task.op, Err("offline".into())),
            }
        }
        if self.waiting.is_none() {
            if let Some(at) = self.refresh.filter(|t| *t > Instant::now()) {
                ui.ctx()
                    .request_repaint_after(at.saturating_duration_since(Instant::now()));
            } else {
                let topic = self.topic.clone();
                self.send_request(api, Op::View, topic.as_deref(), None);
            }
        }
        if self.waiting.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(450));
        }
    }
    fn rail(&mut self, ui: &mut Ui, api: &ApiHub, session: Option<&str>, title: Option<&str>) {
        let tp = active_palette();
        let mut pick = None;
        let mut quote = None;
        ui.add_enabled_ui(self.waiting.is_none(), |ui| {
            if interactive_chip(
                ui,
                &tp,
                "主对话 · 自动分流",
                self.topic.is_none(),
                tp.accent_primary,
            )
            .clicked()
            {
                pick = Some(None);
            }
            if let Some(destination) =
                surface::map(ui, &self.snapshot.topics, self.topic.as_deref())
            {
                pick = Some(destination);
            }
            ui.add_space(7.0);
            ui.label(scoped_bold(ui, "最近话题", 14.0, tp.text_primary));
            let max = ui.available_height() - 155.0;
            ScrollArea::vertical()
                .id_salt("oc_thread_list")
                .max_height(max.max(74.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for t in &self.snapshot.topics {
                        let selected = Some(t.id.as_str()) == self.topic.as_deref();
                        ui.push_id(&t.id, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let title = brief(&t.title, 9);
                                if interactive_chip(ui, &tp, &title, selected, tp.accent_primary)
                                    .on_hover_text(&t.title)
                                    .clicked()
                                {
                                    pick = Some(Some(t.id.clone()));
                                }
                                if !selected
                                    && !self.snapshot.readonly
                                    && self.waiting.is_none()
                                    && micro_pill_button(ui, "引文", tp.accent_secondary, false)
                                        .on_hover_text("只查看这条会话中可加入本轮的原话")
                                        .clicked()
                                {
                                    quote = Some(t.id.clone());
                                }
                            });
                            if let Some(r) = &t.run {
                                let label =
                                    format!("{} · {} / {} 轮", r.label(), r.round, r.max_rounds);
                                ui.label(
                                    RichText::new(label)
                                        .color(if r.pending() {
                                            tp.accent_primary
                                        } else {
                                            tp.text_secondary
                                        })
                                        .size(12.0),
                                );
                            }
                            ui.add_space(6.0);
                        });
                    }
                });
            ui.add_enabled_ui(self.fresh && !self.snapshot.readonly, |ui| {
                ui.add(
                    TextEdit::singleline(&mut self.title)
                        .hint_text("给新话题取名")
                        .char_limit(60)
                        .desired_width(ui.available_width()),
                );
                if micro_pill_button(ui, "新建话题", tp.accent_primary, false).clicked() {
                    if self.title.trim().is_empty() {
                        self.message = "请填写话题名。".to_owned();
                    } else {
                        let cmd = json!({"action":"topic","title":self.title.trim()});
                        self.send_request(api, Op::Enrol, None, Some(cmd));
                    }
                }
                if let Some(sid) = session {
                    if !self.snapshot.topics.iter().any(|t| t.session_id == sid)
                        && micro_pill_button(ui, "接入当前常规会话", tp.accent_secondary, false)
                            .on_hover_text(title.unwrap_or("只接入本工作区的原生对话"))
                            .clicked()
                    {
                        let name = title.filter(|t| !t.trim().is_empty()).unwrap_or("原生会话");
                        self.send_request(
                            api,
                            Op::Enrol,
                            None,
                            Some(json!({"action":"topic","sessionId":sid,"title":name})),
                        );
                    }
                }
            });
        });
        if let Some(next) = pick {
            self.select(next);
        }
        if let Some(id) = quote {
            self.quote_filter.clear();
            self.proposed_for = None;
            self.quote_source = Some(id);
            self.search_quotes(api);
        }
    }
    fn search_quotes(&mut self, api: &ApiHub) {
        if self.waiting.is_some() || self.quote_source.is_none() {
            return;
        }
        self.quotes.clear();
        let payload =
            json!({"action":"quotes","topic":self.quote_source,"text":self.quote_filter.trim()});
        self.send_request(api, Op::Quotes, None, Some(payload));
    }

    fn controls(&mut self, ui: &mut Ui, api: &ApiHub, run: &Run) {
        let tp = active_palette();
        ui.horizontal_wrapped(|ui| {
            ui.label(scoped_bold(
                ui,
                format!("{} · {}/{} 轮", run.label(), run.round, run.max_rounds),
                13.0,
                tp.text_primary,
            ));
            if !run.step.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{} · {} 条引文 · 约 {} tokens",
                        run.step, run.linked, run.context_tokens
                    ))
                    .color(tp.text_secondary)
                    .size(12.0),
                );
            }
            if !run.pending() {
                return;
            }
            let mut cmd = None;
            if run.persistent
                && run.status == "running"
                && micro_pill_button(ui, "暂停", tp.accent_secondary, false).clicked()
            {
                cmd = Some("pause");
            }
            if run.persistent
                && !run.needs_reply()
                && run.status != "running"
                && run.round < run.max_rounds
                && micro_pill_button(ui, "继续", tp.accent_primary, false).clicked()
            {
                cmd = Some("resume");
            }
            for (key, text) in [("accept", "验收"), ("stop", "停止")] {
                if key == "accept" && run.status != "review" {
                    continue;
                }
                let action = (run.request_id.clone(), run.revision, key.to_string());
                let again = self.confirm.as_ref() == Some(&action);
                let title = if again {
                    format!("确认{text}")
                } else {
                    text.to_owned()
                };
                if micro_pill_button(
                    ui,
                    &title,
                    if key == "stop" {
                        tp.semantic_warn
                    } else {
                        tp.accent_primary
                    },
                    false,
                )
                .clicked()
                {
                    if again {
                        cmd = Some(key);
                    } else {
                        self.confirm = Some(action);
                        self.message = if key == "stop" {
                            "再次点击停止。已产生的效果仍保留。"
                        } else {
                            "核对实际产物后，再次点击记录验收。"
                        }
                        .to_owned();
                    }
                }
            }
            if let Some(command) = cmd {
                self.confirm = None;
                self.send_request(api, Op::Modify(false), None, Some(run.control(command, "")));
            }
        });
        if run.pending() {
            let why = match run.reason.as_str() {
                "time-limit" | "round-limit" | "repeat-limit" => {
                    "已达任务上限，请确认后结束这次任务。"
                }
                "reference-changed" | "history-changed" | "goal-changed" => {
                    "原始证据或会话有变化，先核对再行动。"
                }
                "user-input" => "请在输入框中回复原问题。",
                "backend-unsupported" => "当前执行器无法逐步复核，请改用内置模型接口。",
                "operator-intervened" => "原会话已有新消息，请先核对。",
                "tool-unverified" | "runtime-guard" => "本轮需要额外确认，请先检查工具回执。",
                "review-returned" => "已完成自查，等待你核对。",
                "restart-review" | "core-closed" => "服务曾关闭，请核对上次产物。",
                "turn-error" => "本轮遇到错误。没有自动重试。",
                _ => "",
            };
            if !why.is_empty() {
                ui.label(RichText::new(why).size(12.0).color(tp.text_secondary));
            }
        }
    }
    fn editor(&mut self, ui: &mut Ui, api: &ApiHub) {
        let tp = active_palette();
        let run = self.active().and_then(|t| t.run.clone());
        if let Some(r) = &run {
            self.controls(ui, api, r);
        }
        let answering = run.as_ref().is_some_and(Run::needs_reply);
        if self
            .proposed_for
            .as_ref()
            .is_some_and(|d| d != &self.draft.text)
            || !self.fresh
        {
            self.proposed_for = None;
            if self.quote_source.is_none() {
                self.quotes.clear();
            }
        }
        let proposing = self.proposed_for.is_some();
        if let Some(source) = self
            .quote_source
            .clone()
            .or_else(|| proposing.then(String::new))
        {
            let name = self
                .snapshot
                .topics
                .iter()
                .find(|t| t.id == source)
                .map(|t| brief(&t.title, 12))
                .unwrap_or_else(|| "来源已变化".to_owned());
            let mut done = false;
            let mut search = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(scoped_bold(
                    ui,
                    if proposing {
                        "ECHO · 跨话题依据".to_owned()
                    } else {
                        format!("原话 · {name}")
                    },
                    13.0,
                    tp.text_secondary,
                ));
                if !proposing {
                    let field = ui.add(
                        TextEdit::singleline(&mut self.quote_filter)
                            .hint_text("关键词或 #序号")
                            .char_limit(360)
                            .desired_width(152.0),
                    );
                    if field.changed() {
                        self.quotes.clear();
                    }
                    search = micro_pill_button(ui, "查找", tp.accent_primary, false).clicked()
                        || (field.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                }
                done = micro_pill_button(ui, "收起", tp.accent_secondary, false).clicked();
            });
            if search {
                self.search_quotes(api);
            }
            ScrollArea::vertical()
                .id_salt(("oc_sources", &source))
                .max_height(114.0)
                .show(ui, |ui| {
                    for item in self.quotes.iter().rev() {
                        ui.push_id((&item.topic, item.seq), |ui| {
                            if proposing {
                                let Some(topic) =
                                    self.snapshot.topics.iter().find(|t| t.id == item.topic)
                                else {
                                    return;
                                };
                                let note = match item.issue.as_deref() {
                                    Some("conflict") => " · 存在冲突",
                                    Some("needs-source") => " · 需要补证",
                                    _ => "",
                                };
                                ui.label(
                                    RichText::new(format!("{}{}", brief(&topic.title, 16), note))
                                        .size(12.0)
                                        .color(tp.text_secondary),
                                );
                            }
                            let existing = self.draft.refs.iter().any(|r| r.stamp == item.stamp);
                            let allowed = !item.too_long && !existing && self.draft.refs.len() < 6;
                            ui.horizontal_wrapped(|ui| {
                                if allowed
                                    && micro_pill_button(
                                        ui,
                                        &format!("加入 #{}", item.seq),
                                        tp.accent_primary,
                                        false,
                                    )
                                    .clicked()
                                {
                                    let mut saved = item.clone();
                                    saved.text = None;
                                    self.draft.refs.push(saved);
                                    done = true;
                                } else if !allowed {
                                    ui.label(if existing {
                                        "已选"
                                    } else if item.too_long {
                                        "原话过长"
                                    } else {
                                        "已选满六条"
                                    });
                                }
                                if !item.parents.is_empty() {
                                    let ids = item
                                        .parents
                                        .iter()
                                        .map(|n| format!("#{n}"))
                                        .collect::<Vec<_>>()
                                        .join("、");
                                    ui.label(format!("同时需要 {ids}"));
                                }
                            });
                            ui.add(
                                egui::Label::new(item.text.as_deref().unwrap_or(&item.preview))
                                    .wrap()
                                    .selectable(true),
                            );
                            ui.add_space(6.0);
                        });
                    }
                });
            if done {
                self.quotes.clear();
                self.quote_source = None;
                self.proposed_for = None;
                self.quote_filter.clear();
            }
        }
        if !self.draft.refs.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let mut remove = None;
                for (n, r) in self.draft.refs.iter().enumerate() {
                    let title = self
                        .snapshot
                        .topics
                        .iter()
                        .find(|t| t.id == r.topic)
                        .map(|t| brief(&t.title, 6))
                        .unwrap_or_else(|| "失效".into());
                    if micro_pill_button(
                        ui,
                        &format!("移除 {title} #{}", r.seq),
                        tp.accent_secondary,
                        false,
                    )
                    .on_hover_text(&r.preview)
                    .clicked()
                    {
                        remove = Some(n);
                    }
                }
                if let Some(n) = remove {
                    self.draft.refs.remove(n);
                }
            });
        }
        if self.choose {
            let mut pick = None;
            ui.horizontal_wrapped(|ui| {
                for topic in self
                    .snapshot
                    .topics
                    .iter()
                    .filter(|t| self.choice.is_empty() || self.choice.contains(&t.id))
                    .take(5)
                {
                    if micro_pill_button(ui, &brief(&topic.title, 10), tp.accent_secondary, false)
                        .clicked()
                    {
                        pick = Some(topic.id.clone());
                    }
                }
                if micro_pill_button(ui, "另开话题", tp.accent_primary, false).clicked() {
                    self.force_new = true;
                    self.choose = false;
                    self.message = "下次发送会建立一个新话题。".into();
                }
            });
            if let Some(id) = pick {
                let carried = std::mem::take(&mut self.draft);
                if self
                    .drafts
                    .get(&Some(id.clone()))
                    .is_some_and(|d| !d.text.is_empty() || !d.refs.is_empty())
                {
                    self.draft = carried;
                    self.message = "该话题有另一份草稿，请先处理后再分流。".into();
                } else {
                    self.select(Some(id));
                    self.draft = carried;
                }
            }
        }
        let hint = if answering {
            "补充回复，继续原任务"
        } else if self.topic.is_some() {
            "接着聊，Ctrl+Enter 发送"
        } else {
            "输入消息，自动匹配话题。拿不准时会请你选择。"
        };
        let edit = ui.add(
            TextEdit::multiline(&mut self.draft.text)
                .desired_width(ui.available_width())
                .desired_rows(2)
                .char_limit(24000)
                .hint_text(hint),
        );
        if edit.changed() {
            self.draft.restore = None;
            self.choose = false;
            self.force_new = false;
        }
        let mut send = edit.has_focus()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
        let ready = !self.draft.text.trim().is_empty()
            && self.snapshot.model_ready
            && self.fresh
            && self.waiting.is_none()
            && (!run.as_ref().is_some_and(Run::pending) || answering && self.draft.refs.is_empty());
        ui.horizontal_wrapped(|ui| {
            if !answering {
                toggle_pill_switch(ui, &mut self.draft.continuing, "持续", tp.accent_primary);
            }
            let empty = self.draft.text.trim().is_empty();
            let source = self.active().map(|topic| topic.session_id.clone());
            if !answering
                && !empty
                && self.fresh
                && self.waiting.is_none()
                && self.draft.refs.len() < 6
                && self
                    .snapshot
                    .topics
                    .iter()
                    .any(|t| Some(&t.id) != self.topic.as_ref())
                && micro_pill_button(ui, "找依据", tp.accent_secondary, false)
                    .on_hover_text("按草稿在已接入的话题里查原话。仅本机检索，默认不选中。")
                    .clicked()
            {
                let original = self.draft.text.clone();
                let payload =
                    json!({"action":"recommend","text":original.trim(),"topic":self.topic});
                self.quotes.clear();
                self.quote_source = None;
                self.proposed_for = None;
                self.send_request(
                    api,
                    Op::Recommend(self.topic.clone(), original),
                    None,
                    Some(payload),
                );
            }
            let can_advise = !empty || source.is_some();
            let advice = ui
                .add_enabled_ui(can_advise, |ui| {
                    micro_pill_button(ui, "万我智库", tp.accent_secondary, false)
                        .on_hover_text(if empty {
                            "建议当前话题的下一句，不调用外部模型"
                        } else {
                            "在本机整理草稿，不发送"
                        })
                        .on_disabled_hover_text("输入草稿，或先选择一个话题")
                })
                .inner;
            if advice.clicked() && can_advise {
                let original = self.draft.text.clone();
                let payload = json!({"text":original,"sessionId":source,"localOnly":true});
                self.send_request(api, Op::Advice(original), None, Some(payload));
            }
            if self.draft.restore.is_some()
                && micro_pill_button(ui, "撤回原稿", tp.accent_secondary, false).clicked()
            {
                self.draft.restore();
            }
            ui.add_enabled_ui(ready, |ui| {
                if micro_pill_button(
                    ui,
                    if answering {
                        "回复并继续"
                    } else {
                        "发送"
                    },
                    tp.accent_primary,
                    true,
                )
                .clicked()
                {
                    send = true;
                }
            });
            if !self.snapshot.model_ready {
                ui.label(
                    RichText::new("模型未就绪")
                        .color(tp.text_secondary)
                        .size(12.0),
                );
            }
        });
        if self.draft.continuing && !answering {
            ui.horizontal_wrapped(|ui| {
                styled_slider(ui, &mut self.draft.rounds, 1..=30, 110.0, tp.accent_primary);
                ui.label(format!("{} 轮", self.draft.rounds));
                styled_slider(
                    ui,
                    &mut self.draft.minutes,
                    1..=240,
                    110.0,
                    tp.accent_primary,
                );
                ui.label(format!("{} 分钟", self.draft.minutes));
            });
            ui.label(
                RichText::new("会在后台继续调用当前模型，可能计费。重启后需手动恢复。")
                    .color(tp.semantic_warn)
                    .size(12.0),
            );
        }
        if send && ready && self.waiting.is_none() {
            self.confirm = None;
            if let Some(r) = run.filter(Run::needs_reply) {
                self.send_request(
                    api,
                    Op::Modify(true),
                    None,
                    Some(r.control("resume", &self.draft.text)),
                );
            } else {
                let payload = self.draft.send(self.topic.as_deref(), self.force_new);
                self.send_request(api, Op::Send, None, Some(payload));
            }
        }
    }
    fn room(&mut self, ui: &mut Ui, api: &ApiHub) {
        let tp = active_palette();
        ui.horizontal_wrapped(|ui| {
            let title = self
                .active()
                .map(|t| brief(&t.title, 21))
                .unwrap_or_else(|| "主对话".into());
            ui.label(scoped_bold(ui, title, 18.0, tp.text_primary));
            if self.topic.is_some() {
                crate::ui_kit::semantic_badge(ui, &tp, "独立话题", tp.accent_primary);
            }
            if let Some(id) = self.topic.clone() {
                if self.waiting.is_none()
                    && self.fresh
                    && !self.snapshot.readonly
                    && !self
                        .active()
                        .and_then(|t| t.run.as_ref())
                        .is_some_and(Run::pending)
                {
                    let check = (id.clone(), self.snapshot.revision, "forget".to_owned());
                    let again = self.confirm.as_ref() == Some(&check);
                    if micro_pill_button(
                        ui,
                        if again {
                            "确认移除"
                        } else {
                            "移除话题"
                        },
                        tp.text_secondary,
                        false,
                    )
                    .on_hover_text("移除本地分流索引和当前草稿，原会话仍保留")
                    .clicked()
                    {
                        if again {
                            self.confirm = None;
                            self.send_request(
                                api,
                                Op::Forget,
                                None,
                                Some(json!({"action":"archive","topic":id})),
                            );
                        } else {
                            self.confirm = Some(check);
                            self.message = "再次点击移除索引和未发草稿，原会话保留。".into();
                        }
                    }
                }
            } else {
                ui.label(
                    RichText::new("合并查看，分话题作答")
                        .size(12.0)
                        .color(tp.text_secondary),
                );
            }
        });
        let extra = if self.draft.continuing { 68.0 } else { 0.0 }
            + if self.quote_source.is_none() && self.proposed_for.is_none() {
                0.0
            } else {
                158.0
            }
            + if self.choose || !self.draft.refs.is_empty() {
                51.0
            } else {
                0.0
            };
        let height = (ui.available_height() - 201.0 - extra).max(85.0);
        ScrollArea::vertical()
            .id_salt(("onechat_log", &self.topic))
            .max_height(height)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                if self.snapshot.messages.is_empty() {
                    ui.add_space(18.0);
                    ui.label(scoped_bold(ui, "从这里接着聊。", 22.0, tp.text_primary));
                    ui.label(
                        RichText::new("每个话题有独立历史。需要其他会话的内容时，在话题旁点引文。")
                            .color(tp.text_secondary),
                    );
                }
                for row in &self.snapshot.messages {
                    surface::message(ui, row, &self.snapshot.topics);
                }
            });
        if !self.message.is_empty() {
            ui.label(
                RichText::new(&self.message)
                    .size(12.0)
                    .color(tp.text_secondary),
            );
        }
        if self.snapshot.readonly {
            ui.label("只读模式");
        } else {
            let allow = self.fresh
                && self
                    .waiting
                    .as_ref()
                    .is_none_or(|req| matches!(req.op, Op::View));
            ScrollArea::vertical()
                .id_salt("oc_edit_scroll")
                .max_height(ui.available_height().max(64.0))
                .show(ui, |ui| {
                    ui.add_enabled_ui(allow, |ui| self.editor(ui, api));
                });
        }
    }
    pub(super) fn render(
        &mut self,
        ui: &mut Ui,
        api: &ApiHub,
        session: Option<&str>,
        title: Option<&str>,
    ) {
        self.poll(ui, api);
        let tp = active_palette();
        let narrow = ui.available_width() < 782.0;
        ui.horizontal_wrapped(|ui| {
            ui.label(scoped_bold(ui, "OneChat", 20.0, tp.accent_primary));
            if micro_pill_button(ui, "常规对话", tp.accent_secondary, false).clicked() {
                self.open = false;
            }
            if narrow
                && interactive_chip(ui, &tp, "话题", self.show_topics, tp.accent_secondary)
                    .clicked()
            {
                self.show_topics = !self.show_topics;
            }
            if micro_pill_button(ui, "刷新", tp.text_secondary, false).clicked() {
                self.refresh = None;
                ui.ctx().request_repaint();
            }
            ui.label(
                RichText::new(if self.waiting.is_some() {
                    "同步中".to_owned()
                } else {
                    format!(
                        "{} 个话题 · {} / {} 运行中",
                        self.snapshot.topics.len(),
                        self.snapshot.active,
                        self.snapshot.max_parallel
                    )
                })
                .size(12.0)
                .color(tp.text_secondary),
            );
        });
        ui.add_space(9.0);
        if narrow {
            if self.show_topics {
                surface::frame(ui, true, |ui| self.rail(ui, api, session, title));
            } else {
                surface::frame(ui, false, |ui| self.room(ui, api));
            }
        } else {
            let h = ui.available_height().max(100.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(248.0, h), Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(248.0);
                    surface::frame(ui, true, |ui| self.rail(ui, api, session, title));
                });
                ui.add_space(4.0);
                let width = ui.available_width();
                ui.allocate_ui_with_layout(vec2(width, h), Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(width);
                    surface::frame(ui, false, |ui| self.room(ui, api));
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn onechat_renders_without_network_for_narrow_and_wide_preset_profiles() {
        let _guard = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let old = crate::theme::active_ui_preset();
        let api = ApiHub::new("http://127.0.0.1:1".to_owned(), None).unwrap();
        let ctx = egui::Context::default();
        let mut p = OneChatState::default();
        p.open();
        p.receive(
            Op::View,
            Ok(json!({
                "ok":true,"active":0,"maxParallel":3,"modelReady":true,"messages":[
                {"role":"user","text":"云南旅行","topic":"s1"},
                {"role":"assistant","text":"第三天在大理。","topic":"s1"}],
                "topics":[{"title":"云南旅行","id":"s1","sessionId":"s_a"}]
            })),
        );
        p.draft.text = "仅本机测试".to_owned();
        p.refresh = Some(Instant::now() + Duration::from_secs(600));
        for preset in crate::ui_preset::UiPreset::ALL {
            crate::theme::set_active_ui_preset(preset);
            for width in [520.0, 1024.0, 1440.0] {
                let frame = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(width, 740.0),
                    )),
                    ..Default::default()
                };
                let out = ctx.run(frame, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        p.render(ui, &api, None, None);
                    });
                });
                assert!(!out.shapes.is_empty());
                assert!(p.waiting.is_none());
                assert_eq!(p.draft.text, "仅本机测试");
            }
        }
        crate::theme::set_active_ui_preset(old);
    }

    #[test]
    fn handoff_quotes_are_opt_in_bound_to_current_draft_and_visible_sources() {
        let mut p = OneChatState::default();
        p.receive(
            Op::View,
            Ok(json!({"ok":true,"topics":[
           {"id":"a","sessionId":"s_a","title":"设备维护"},
           {"id":"b","sessionId":"s_b","title":"预约交接"}]})),
        );
        let draft = "接着办设备维护的交接".to_owned();
        p.draft.text = draft.clone();
        let candidate =
            |s: &str| json!({"topic":s,"seq":9,"text":"原件","preview":"摘要","stamp":"abc"});
        let response = json!({"ok":true,"requiresSelection":true,"grantsPermission":false,
            "items":[candidate("a"),candidate("offscope")]});
        p.receive(Op::Recommend(None, draft.clone()), Ok(response.clone()));
        assert_eq!(p.quotes.len(), 1);
        assert!(p.draft.refs.is_empty());
        assert_eq!(p.proposed_for.as_ref(), Some(&draft));
        p.select(Some("b".to_owned()));
        assert!(p.proposed_for.is_none() && p.quotes.is_empty());
        p.fresh = true;
        p.draft.text = "新的草稿".into();
        p.receive(
            Op::Recommend(Some("b".into()), draft.clone()),
            Ok(response.clone()),
        );
        assert!(p.quotes.is_empty());
        p.draft.text = draft.clone();
        p.receive(Op::Recommend(None, draft.clone()), Ok(response.clone()));
        assert!(p.quotes.is_empty());
        let mut unsafe_response = response;
        unsafe_response["grantsPermission"] = json!(true);
        p.receive(Op::Recommend(Some("b".into()), draft), Ok(unsafe_response));
        assert!(p.quotes.is_empty() && p.draft.refs.is_empty());
    }
    #[test]
    fn local_predictions_are_draft_only_reversible_and_discarded_when_late() {
        let mut state = OneChatState::default();
        state.draft.text = "  ".to_owned();
        let response = json!({"ok":true,"source":"wanwo-local","suggestion":"核对时间和版本。"});
        state.receive(Op::Advice("  ".to_owned()), Ok(response.clone()));
        assert_eq!(state.draft.text, "核对时间和版本。");
        state.draft.restore();
        assert_eq!(state.draft.text, "  ");
        state.draft.text = "新草稿".into();
        state.receive(Op::Advice("  ".into()), Ok(response));
        assert_eq!(state.draft.text, "新草稿");
        assert!(state.waiting.is_none() && state.draft.retry.is_none());
    }
    #[test]
    fn normal_and_persistent_drafts_stay_separate_and_network_retry_is_idempotent() {
        let mut panel = OneChatState::default();
        panel.draft.text = "会议".into();
        panel.draft.rounds = 3;
        panel.draft.minutes = 9;
        let first = panel.draft.send(None, false);
        assert_eq!(first["maxRounds"], 3);
        assert_eq!(first["maxMinutes"], 9);
        panel.select(Some("t2".into()));
        assert!(panel.draft.text.is_empty());
        assert_eq!((panel.draft.rounds, panel.draft.minutes), (8, 30));
        panel.draft.text = "旅行".into();
        panel.select(None);
        assert_eq!(first, panel.draft.send(None, false));
        panel.draft.continuing = true;
        assert_ne!(
            first["requestId"],
            panel.draft.send(None, false)["requestId"]
        );
        panel.select(Some("t2".into()));
        assert_eq!(panel.draft.text, "旅行");
        assert!(!panel.draft.accept_advice("准备", "回包"));
        assert!(panel.draft.accept_advice("旅行", "出发"));
        panel.draft.text = "改行程".into();
        panel.draft.restore();
        assert_eq!(panel.draft.text, "改行程");
    }
    #[test]
    fn quote_results_never_switch_source_or_become_context_without_a_selection() {
        let mut panel = OneChatState::default();
        panel.topic = Some("active".into());
        panel.quote_source = Some("picked".into());
        panel.receive(Op::Quotes, Ok(json!({"ok":true, "truncated":true,"anchors":[
            {"topic":"active","seq":1,"preview":"current","stamp":"a"},
            {"topic":"different","seq":2,"preview":"other","stamp":"b"},
            {"topic":"picked","seq":3,"preview":"ok","stamp":"c","text":"quoted text","parents":[1]}
        ]})));
        assert_eq!(panel.quotes.len(), 1);
        assert_eq!(panel.quotes[0].seq, 3);
        assert_eq!(panel.quotes[0].parents, vec![1]);
        assert!(panel.message.contains("仅检查"));
        assert!(panel.draft.refs.is_empty());
        panel.select(None);
        assert!(panel.quotes.is_empty() && panel.quote_source.is_none());
    }
    #[test]
    fn task_commands_are_scoped_by_epoch_receipt_and_topic() {
        let mut panel = OneChatState::default();
        panel.topic = Some("a".into());
        panel.receive(Op::View,Ok(json!({"ok":true,"selected":"a","modelReady":true,"topics":[{
            "id":"a","title":"原话","sessionId":"s_a","run":{"requestId":"q","revision":9,
            "topic":"a","persistent":true,"status":"waiting","reason":"user-input","maxRounds":8}}]})));
        let r = panel.active().unwrap().run.as_ref().unwrap();
        assert!(r.needs_reply() && r.pending());
        assert_eq!(r.max_rounds, 8);
        assert_eq!(
            r.control("resume", "答复"),
            json!({"action":"control","topic":"a","requestId":"q","revision":9,"command":"resume","text":"答复"})
        );
        panel.receive(Op::View, Ok(json!({"ok":true,"selected":"b"})));
        assert!(!panel.fresh);
    }
}
