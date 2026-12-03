//! 设置页「提示音与语音播报」子页，以及界面右下角不打扰的事件提示。
//!
//! 设置读写全部经由 [`NotifyService`] 的后台线程，界面只维护草稿：
//! 「保存设置」时只提交与内核当前值不同的字段；API 密钥只写不读，提交后立刻从界面状态清除。

use super::models::{
    json_set_path, relative_time_zh, NotifyConfig, NotifyEventRule, NotifyKind, NotifyPhrase,
    NotifyVoices, DEFAULT_DONE_MIN_TURN_SEC, MAX_TTS_TEXT_CHARS, PLAY_ON_OPTIONS, SOUND_MODES,
    TTS_ENGINES, TTS_RATE_MAX, TTS_RATE_MIN,
};
use super::service::{
    NotifyCommand, NotifyService, NotifyStatusSnapshot, NotifyToast, NotifyUiEvent, StreamStatus,
    TOAST_TTL,
};
use crate::settings_panel::{glass_section_box, labeled_input_box, mini_badge, mini_chip};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, paint_icon, status_beacon, toggle_pill_switch, IconKind};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Frame, Id, Margin, Order, RichText, Sense, Stroke,
    Ui,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 供零豆腐块审计的固定中文文案。
#[allow(dead_code)]
pub(crate) const NOTIFY_UI_LABELS: &[&str] = &[
    "提示音与语音播报",
    "启用智能体提示音",
    "关闭后内核不会发出任何提示事件",
    "音量",
    "试听",
    "播放端：",
    "自动（原生端优先）",
    "仅原生桌面端",
    "仅网页端",
    "两端都播",
    "同类提示冷却",
    "什么时候提示、提示什么",
    "需要你处理时提示",
    "任务完成时提示",
    "回合至少持续",
    "才提示",
    "提示内容：",
    "默认提示音",
    "语音播报",
    "常用语音",
    "播报文字",
    "请选择一条常用语音",
    "发送测试提示",
    "语音合成引擎",
    "本机语音合成",
    "在线 API",
    "引擎：",
    "语音：",
    "系统默认语音",
    "语速：",
    "接口地址",
    "模型",
    "音色",
    "密钥（只写不读）",
    "已保存密钥",
    "尚未保存密钥",
    "清除已存密钥",
    "再点一次确认清除",
    "合成缓存上限（不含已固定的常用语音）：",
    "保存设置",
    "放弃修改",
    "有未保存的修改",
    "已与内核同步",
    "常用语音库",
    "刷新列表",
    "合成并加入",
    "播放",
    "固定",
    "取消固定",
    "已固定",
    "改名",
    "保存名称",
    "取消",
    "删除",
    "再点一次确认删除",
    "用于需要处理时",
    "用于任务完成时",
    "刷新设置",
    "立即重连",
    "事件流已连接",
    "正在连接事件流",
    "内核未提供提示音接口",
    "内核鉴权未通过，请检查令牌",
    "提示音服务未启动",
    "语音合成失败，已改用默认提示音",
];

const FLASH_SECS: f32 = 5.0;
const CONFIRM_SECS: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashArea {
    Overview,
    Events,
    Save,
    Library,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flash {
    pub area: FlashArea,
    pub text: String,
    pub ok: bool,
    pub until: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveKind {
    Full,
    ClearKey,
}

/// 设置子页的界面状态（草稿、列表、忙碌标记与提示）。
pub struct NotifySettingsState {
    loaded: bool,
    /// 内核当前保存的配置（最近一次读取或保存的结果）。
    pub server: Option<NotifyConfig>,
    /// 界面上正在编辑的草稿。
    pub draft: NotifyConfig,
    /// 新输入的 API 密钥（只写不读，提交后立即清空）。
    pub key_input: String,
    pub show_key: bool,
    pub voices: Option<NotifyVoices>,
    pub voices_error: Option<String>,
    pub phrases: Vec<NotifyPhrase>,
    pub phrases_loaded: bool,
    pub phrases_error: Option<String>,
    pub new_phrase_text: String,
    pub new_phrase_name: String,
    /// 正在改名的条目 `(id, 名称草稿)`。
    pub rename: Option<(String, String)>,
    /// 等待二次确认删除的条目 `(id, 截止时刻)`。
    pub confirm_delete: Option<(String, f32)>,
    pub confirm_clear_key_until: Option<f32>,
    pub config_error: Option<String>,
    pub loading_config: bool,
    pub saving: bool,
    save_kind: SaveKind,
    pub adding_phrase: bool,
    pub busy_phrase_ids: BTreeSet<String>,
    pub previewing: Option<String>,
    preview_area: FlashArea,
    pub testing: Option<NotifyKind>,
    pub flash: Option<Flash>,
}

impl Default for NotifySettingsState {
    fn default() -> Self {
        Self {
            loaded: false,
            server: None,
            draft: NotifyConfig::default(),
            key_input: String::new(),
            show_key: false,
            voices: None,
            voices_error: None,
            phrases: Vec::new(),
            phrases_loaded: false,
            phrases_error: None,
            new_phrase_text: String::new(),
            new_phrase_name: String::new(),
            rename: None,
            confirm_delete: None,
            confirm_clear_key_until: None,
            config_error: None,
            loading_config: false,
            saving: false,
            save_kind: SaveKind::Full,
            adding_phrase: false,
            busy_phrase_ids: BTreeSet::new(),
            previewing: None,
            preview_area: FlashArea::Events,
            testing: None,
            flash: None,
        }
    }
}

impl NotifySettingsState {
    /// 下一帧重新读取设置、语音列表与常用语音库（切到本子页时调用）。
    pub fn request_reload(&mut self) {
        self.loaded = false;
    }

    /// 每帧调用：取回后台结果；首次显示时发起读取。
    pub fn pump(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
        let Some(svc) = svc else {
            return;
        };
        for ev in svc.drain_ui_events() {
            self.apply(ev, elapsed);
        }
        if !self.loaded {
            self.loaded = true;
            self.loading_config = true;
            svc.send(NotifyCommand::FetchConfig);
            svc.send(NotifyCommand::FetchVoices);
            svc.send(NotifyCommand::FetchPhrases);
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.server.as_ref().is_some_and(|s| *s != self.draft)
    }

    pub fn has_pending_changes(&self) -> bool {
        self.is_dirty() || !self.key_input.trim().is_empty()
    }

    fn flash(&mut self, area: FlashArea, text: impl Into<String>, ok: bool, elapsed: f32) {
        self.flash = Some(Flash {
            area,
            text: text.into(),
            ok,
            until: elapsed + FLASH_SECS,
        });
    }

    /// 应用一条后台结果。
    pub fn apply(&mut self, ev: NotifyUiEvent, elapsed: f32) {
        match ev {
            NotifyUiEvent::Config(Ok(cfg)) => {
                self.loading_config = false;
                self.config_error = None;
                // ★ 草稿没改过才跟随内核刷新；改到一半时只更新对照基准，不吞掉用户的修改
                let pristine = self.server.as_ref().map_or(true, |s| *s == self.draft);
                if pristine {
                    self.draft = cfg.clone();
                }
                self.server = Some(cfg);
            }
            NotifyUiEvent::Config(Err(e)) => {
                self.loading_config = false;
                self.config_error = Some(e);
            }
            NotifyUiEvent::ConfigSaved(Ok(cfg)) => {
                self.saving = false;
                match self.save_kind {
                    SaveKind::Full => {
                        self.draft = cfg.clone();
                        self.flash(FlashArea::Save, "提示音设置已保存", true, elapsed);
                    }
                    SaveKind::ClearKey => {
                        self.draft.tts.api.has_key = cfg.tts.api.has_key;
                        self.flash(FlashArea::Save, "已清除在线 API 密钥", true, elapsed);
                    }
                }
                self.server = Some(cfg);
            }
            NotifyUiEvent::ConfigSaved(Err(e)) => {
                self.saving = false;
                self.flash(FlashArea::Save, e, false, elapsed);
            }
            NotifyUiEvent::Voices(Ok(v)) => {
                self.voices = Some(v);
                self.voices_error = None;
            }
            NotifyUiEvent::Voices(Err(e)) => self.voices_error = Some(e),
            NotifyUiEvent::Phrases(Ok(list)) => {
                if let Some((id, _)) = &self.rename {
                    if !list.iter().any(|p| &p.id == id) {
                        self.rename = None;
                    }
                }
                self.phrases = list;
                self.phrases_loaded = true;
                self.phrases_error = None;
            }
            NotifyUiEvent::Phrases(Err(e)) => self.phrases_error = Some(e),
            NotifyUiEvent::PhraseAdded(Ok(p)) => {
                self.adding_phrase = false;
                self.new_phrase_text.clear();
                self.new_phrase_name.clear();
                let name = p.map(|p| p.display_name()).unwrap_or_default();
                let msg = if name.is_empty() {
                    "已合成并加入常用语音库".to_string()
                } else {
                    format!("已合成并加入常用语音库：{name}")
                };
                self.flash(FlashArea::Library, msg, true, elapsed);
            }
            NotifyUiEvent::PhraseAdded(Err(e)) => {
                self.adding_phrase = false;
                self.flash(FlashArea::Library, e, false, elapsed);
            }
            NotifyUiEvent::PhraseUpdated { id, result } => {
                self.busy_phrase_ids.remove(&id);
                match result {
                    Ok(()) => self.flash(FlashArea::Library, "常用语音已更新", true, elapsed),
                    Err(e) => self.flash(FlashArea::Library, e, false, elapsed),
                }
            }
            NotifyUiEvent::PhraseDeleted { id, result } => {
                self.busy_phrase_ids.remove(&id);
                match result {
                    Ok(()) => self.flash(FlashArea::Library, "已从常用语音库删除", true, elapsed),
                    Err(e) => self.flash(FlashArea::Library, e, false, elapsed),
                }
            }
            NotifyUiEvent::Played { label, result } => {
                self.previewing = None;
                let area = self.preview_area;
                match result {
                    Ok(r) if r.muted => {
                        self.flash(area, "音量为 0，已静音（未播放）", true, elapsed)
                    }
                    Ok(r) => {
                        let mut msg = format!("正在播放：{label}");
                        if let Some(n) = r.note {
                            msg.push_str(&format!("（{n}）"));
                        }
                        self.flash(area, msg, true, elapsed);
                    }
                    Err(e) => self.flash(area, e, false, elapsed),
                }
            }
            NotifyUiEvent::TestSent { kind, result } => {
                self.testing = None;
                match result {
                    Ok(()) => self.flash(
                        FlashArea::Events,
                        format!(
                            "已请求内核发送一条「{}」测试提示，稍后会在右下角出现并播放",
                            kind.label_zh()
                        ),
                        true,
                        elapsed,
                    ),
                    Err(e) => self.flash(FlashArea::Events, e, false, elapsed),
                }
            }
        }
    }

    /// 保存前的本地校验（中文说明）。
    pub fn validate(&self) -> Result<(), String> {
        for kind in NotifyKind::ALL {
            let rule = self.draft.rule(kind);
            match rule.sound.mode.as_str() {
                "tts" => {
                    let n = rule.sound.text.trim().chars().count();
                    if n == 0 {
                        return Err(format!(
                            "「{}」选择了语音播报，请填写播报文字",
                            kind.label_zh()
                        ));
                    }
                    if n > MAX_TTS_TEXT_CHARS {
                        return Err(format!(
                            "「{}」的播报文字超过 {MAX_TTS_TEXT_CHARS} 字上限",
                            kind.label_zh()
                        ));
                    }
                }
                "phrase" => {
                    if rule.sound.phrase_id.is_none() {
                        return Err(format!(
                            "「{}」选择了常用语音，请先选一条",
                            kind.label_zh()
                        ));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// 生成保存用的部分更新；没有需要保存的内容时返回 `Ok(None)`。
    pub fn build_save_patch(&self) -> Result<Option<Value>, String> {
        self.validate()?;
        let server = self
            .server
            .as_ref()
            .ok_or_else(|| "还没有读到内核中的提示音设置，请先点「刷新设置」".to_string())?;
        let mut patch = self
            .draft
            .patch_against(server)
            .unwrap_or_else(|| Value::Object(Map::new()));
        let key = self.key_input.trim();
        if !key.is_empty() {
            json_set_path(&mut patch, &["tts", "api", "key"], json!(key));
        }
        if patch.as_object().map_or(true, Map::is_empty) {
            return Ok(None);
        }
        Ok(Some(patch))
    }

    fn submit_save(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
        let Some(svc) = svc else {
            self.flash(FlashArea::Save, "提示音服务未启动，无法保存", false, elapsed);
            return;
        };
        match self.build_save_patch() {
            Err(e) => self.flash(FlashArea::Save, e, false, elapsed),
            Ok(None) => {
                self.key_input.clear();
                self.flash(FlashArea::Save, "没有需要保存的修改", true, elapsed);
            }
            Ok(Some(patch)) => {
                // ★ 密钥只写不读：一经提交立即从界面状态清除，不论保存成败
                self.key_input.clear();
                self.show_key = false;
                self.save_kind = SaveKind::Full;
                self.saving = svc.send(NotifyCommand::SaveConfig(patch));
            }
        }
    }

    fn clear_saved_key(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
        let Some(svc) = svc else {
            self.flash(FlashArea::Save, "提示音服务未启动，无法清除密钥", false, elapsed);
            return;
        };
        self.save_kind = SaveKind::ClearKey;
        self.saving = svc.send(NotifyCommand::SaveConfig(
            json!({ "tts": { "api": { "key": "" } } }),
        ));
    }

    fn revert(&mut self) {
        if let Some(s) = &self.server {
            self.draft = s.clone();
        }
        self.key_input.clear();
        self.show_key = false;
    }

    fn preview_chime(
        &mut self,
        svc: Option<&NotifyService>,
        kind: NotifyKind,
        area: FlashArea,
        elapsed: f32,
    ) {
        let Some(svc) = svc else {
            self.flash(area, "提示音服务未启动，无法试听", false, elapsed);
            return;
        };
        self.preview_area = area;
        self.previewing = Some("默认提示音".to_string());
        svc.send(NotifyCommand::PreviewChime {
            kind,
            volume: self.draft.volume,
        });
    }

    /// 按草稿里该事件的提示内容试听（音量、引擎、音色都用草稿值）。
    fn preview_rule(&mut self, svc: Option<&NotifyService>, kind: NotifyKind, elapsed: f32) {
        let rule = self.draft.rule(kind).clone();
        match rule.sound.mode.as_str() {
            "tts" => {
                let text = rule.sound.text.trim().to_string();
                if text.is_empty() {
                    self.flash(FlashArea::Events, "请先填写播报文字", false, elapsed);
                    return;
                }
                if text.chars().count() > MAX_TTS_TEXT_CHARS {
                    self.flash(
                        FlashArea::Events,
                        format!("播报文字超过 {MAX_TTS_TEXT_CHARS} 字上限"),
                        false,
                        elapsed,
                    );
                    return;
                }
                let Some(svc) = svc else {
                    self.flash(FlashArea::Events, "提示音服务未启动，无法试听", false, elapsed);
                    return;
                };
                let (engine, voice) = self.draft.engine_and_voice();
                self.preview_area = FlashArea::Events;
                self.previewing = Some("语音播报".to_string());
                svc.send(NotifyCommand::PreviewTts {
                    text,
                    engine: Some(engine),
                    voice,
                    volume: self.draft.volume,
                });
            }
            "phrase" => {
                let Some(id) = rule.sound.phrase_id.clone() else {
                    self.flash(FlashArea::Events, "请先选择一条常用语音", false, elapsed);
                    return;
                };
                let Some(svc) = svc else {
                    self.flash(FlashArea::Events, "提示音服务未启动，无法试听", false, elapsed);
                    return;
                };
                let label = self
                    .phrases
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| format!("常用语音「{}」", p.display_name()))
                    .unwrap_or_else(|| "常用语音".to_string());
                self.preview_area = FlashArea::Events;
                self.previewing = Some(label.clone());
                svc.send(NotifyCommand::PlayPhrase {
                    id,
                    label,
                    volume: self.draft.volume,
                });
            }
            _ => self.preview_chime(svc, kind, FlashArea::Events, elapsed),
        }
    }

    fn send_test(&mut self, svc: Option<&NotifyService>, kind: NotifyKind, elapsed: f32) {
        let Some(svc) = svc else {
            self.flash(FlashArea::Events, "提示音服务未启动，无法发送测试提示", false, elapsed);
            return;
        };
        self.testing = Some(kind);
        svc.send(NotifyCommand::SendTest { kind });
        if self.is_dirty() {
            self.flash(
                FlashArea::Events,
                "测试提示按内核里已保存的设置发出；当前修改还没保存",
                true,
                elapsed,
            );
        }
    }

    fn submit_add_phrase(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
        let text = self.new_phrase_text.trim().to_string();
        if text.is_empty() {
            self.flash(FlashArea::Library, "请先输入要合成的文字", false, elapsed);
            return;
        }
        if text.chars().count() > MAX_TTS_TEXT_CHARS {
            self.flash(
                FlashArea::Library,
                format!("文字超过 {MAX_TTS_TEXT_CHARS} 字上限"),
                false,
                elapsed,
            );
            return;
        }
        let Some(svc) = svc else {
            self.flash(FlashArea::Library, "提示音服务未启动，无法新增", false, elapsed);
            return;
        };
        let (engine, voice) = self.draft.engine_and_voice();
        let name = Some(self.new_phrase_name.trim().to_string()).filter(|s| !s.is_empty());
        self.adding_phrase = svc.send(NotifyCommand::AddPhrase {
            text,
            name,
            engine: Some(engine),
            voice,
        });
    }

    fn apply_phrase_action(&mut self, a: PhraseAction, svc: Option<&NotifyService>, elapsed: f32) {
        match a {
            PhraseAction::Play { id, label } => {
                let Some(svc) = svc else {
                    self.flash(FlashArea::Library, "提示音服务未启动，无法播放", false, elapsed);
                    return;
                };
                self.preview_area = FlashArea::Library;
                self.previewing = Some(label.clone());
                svc.send(NotifyCommand::PlayPhrase {
                    id,
                    label,
                    volume: self.draft.volume,
                });
            }
            PhraseAction::TogglePin { id, pinned } => {
                if let Some(svc) = svc {
                    self.busy_phrase_ids.insert(id.clone());
                    svc.send(NotifyCommand::UpdatePhrase {
                        id,
                        name: None,
                        pinned: Some(pinned),
                    });
                }
            }
            PhraseAction::StartRename { id, name } => self.rename = Some((id, name)),
            PhraseAction::CancelRename => self.rename = None,
            PhraseAction::CommitRename => {
                let Some((id, name)) = self.rename.take() else {
                    return;
                };
                let name = name.trim().to_string();
                if name.is_empty() {
                    self.flash(FlashArea::Library, "名称不能为空", false, elapsed);
                    self.rename = Some((id, name));
                    return;
                }
                if let Some(svc) = svc {
                    self.busy_phrase_ids.insert(id.clone());
                    svc.send(NotifyCommand::UpdatePhrase {
                        id,
                        name: Some(name),
                        pinned: None,
                    });
                }
            }
            PhraseAction::AskDelete(id) => self.confirm_delete = Some((id, elapsed + CONFIRM_SECS)),
            PhraseAction::ConfirmDelete(id) => {
                self.confirm_delete = None;
                if let Some(svc) = svc {
                    self.busy_phrase_ids.insert(id.clone());
                    svc.send(NotifyCommand::DeletePhrase { id });
                }
            }
            PhraseAction::UseFor(kind, id) => {
                let rule = self.draft.rule_mut(kind);
                rule.sound.mode = "phrase".to_string();
                rule.sound.phrase_id = Some(id);
                self.flash(
                    FlashArea::Library,
                    format!("已设为「{}」的提示内容，记得点「保存设置」", kind.label_zh()),
                    true,
                    elapsed,
                );
            }
        }
    }
}

enum RuleAction {
    Preview,
    SendTest,
}

enum PhraseAction {
    Play { id: String, label: String },
    TogglePin { id: String, pinned: bool },
    StartRename { id: String, name: String },
    CommitRename,
    CancelRename,
    AskDelete(String),
    ConfirmDelete(String),
    UseFor(NotifyKind, String),
}

// ── 渲染：设置子页 ────────────────────────────────────────────────────────────

/// 设置页「提示音与语音播报」子页入口。
pub fn render_notify_settings_tab(ui: &mut Ui, state: &mut NotifySettingsState, elapsed: f32) {
    render_notify_settings_with(ui, state, super::service(), elapsed);
}

pub(crate) fn render_notify_settings_with(
    ui: &mut Ui,
    state: &mut NotifySettingsState,
    svc: Option<&NotifyService>,
    elapsed: f32,
) {
    state.pump(svc, elapsed);
    let snap = svc.map(NotifyService::status_snapshot);
    render_overview_section(ui, state, svc, snap.as_ref(), elapsed);
    ui.add_space(12.0);
    render_events_section(ui, state, svc, elapsed);
    ui.add_space(12.0);
    render_engine_section(ui, state, svc, elapsed);
    ui.add_space(12.0);
    render_library_section(ui, state, svc, elapsed);
}

fn render_overview_section(
    ui: &mut Ui,
    state: &mut NotifySettingsState,
    svc: Option<&NotifyService>,
    snap: Option<&NotifyStatusSnapshot>,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut preview_volume = false;
    let mut reload = false;
    let mut reconnect = false;
    glass_section_box(ui, palette::AMBER, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(ui, IconKind::Play, palette::AMBER, "提示音与语音播报", elapsed);
            let (label, color, pulsing) = stream_status_view(snap);
            status_beacon(ui, &label, color, pulsing, elapsed);
            if state.has_pending_changes() {
                mini_badge(ui, "有未保存的修改", palette::AMBER);
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("智能体需要你处理、或任务完成时播放提示音。声音可选默认提示音、写入文字做语音播报或使用常用语音；合成可走本机或在线 API，常用的语音存在本地重复使用。")
                .size(11.5)
                .color(tp.text_secondary),
        );
        ui.add_space(4.0);
        match snap {
            Some(s) => {
                let mut line = format!(
                    "本次运行收到 {} 条提示事件，本端处理 {} 条，播放 {} 次（缓存命中 {} 次）",
                    s.events_seen, s.events_handled, s.plays, s.cache_hits
                );
                if let (Some(t), Some(at)) = (&s.last_event_title, s.last_event_at) {
                    line.push_str(&format!("；最近一条「{}」，{}", truncate_chars(t, 24), ago_zh(at)));
                }
                ui.label(RichText::new(line).size(11.0).color(tp.text_muted));
                if !matches!(s.status, StreamStatus::Connected { .. }) {
                    if let Some(e) = &s.last_error {
                        ui.label(
                            RichText::new(truncate_chars(e, 180))
                                .size(11.0)
                                .color(palette::SOFT_RED),
                        );
                    }
                }
                if let Some(e) = &s.last_play_error {
                    ui.label(
                        RichText::new(format!("最近一次播放失败：{}", truncate_chars(e, 160)))
                            .size(11.0)
                            .color(palette::SOFT_RED),
                    );
                } else if let Some(n) = &s.last_play_note {
                    ui.label(RichText::new(n.as_str()).size(11.0).color(tp.text_muted));
                }
            }
            None => {
                ui.label(
                    RichText::new("提示音服务未启动（只在主窗口运行时订阅内核事件流）")
                        .size(11.0)
                        .color(tp.text_muted),
                );
            }
        }
        if let Some(e) = &state.config_error {
            ui.label(RichText::new(e.as_str()).size(11.5).color(palette::SOFT_RED));
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let reload_label = if state.loading_config { "读取中..." } else { "刷新设置" };
            if action_pill_button(ui, Some(IconKind::RefreshSync), reload_label, palette::ICE_BLUE, false, elapsed)
                .clicked()
            {
                reload = true;
            }
            let connected = snap.is_some_and(|s| matches!(s.status, StreamStatus::Connected { .. }));
            if svc.is_some()
                && !connected
                && action_pill_button(ui, Some(IconKind::FederationMesh), "立即重连", palette::AMBER, false, elapsed)
                    .clicked()
            {
                reconnect = true;
            }
        });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(ui, &mut state.draft.enabled, "启用智能体提示音", palette::AMBER);
            if !state.draft.enabled {
                ui.label(
                    RichText::new("关闭后内核不会发出任何提示事件")
                        .size(11.0)
                        .color(tp.text_muted),
                );
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("音量").size(12.0).color(tp.text_secondary));
            ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(140.0, 320.0);
            let resp = ui
                .add(
                    egui::Slider::new(&mut state.draft.volume, 0..=100)
                        .show_value(false)
                        .trailing_fill(true),
                )
                .on_hover_text("松开鼠标即按该音量试听默认提示音");
            ui.label(
                RichText::new(format!("{}%", state.draft.volume))
                    .size(12.0)
                    .strong()
                    .color(tp.text_primary),
            );
            // ★ 松手（含单击滑轨）时试听；键盘微调时每次变化都试听
            if resp.drag_stopped() || (resp.changed() && !resp.dragged()) {
                preview_volume = true;
            }
            if mini_chip(ui, "试听", false, palette::AMBER).clicked() {
                preview_volume = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("播放端：").size(12.0).color(tp.text_secondary));
            for (val, label) in PLAY_ON_OPTIONS {
                if mini_chip(ui, label, state.draft.play_on == val, palette::AMBER).clicked() {
                    state.draft.play_on = val.to_string();
                }
            }
        });
        ui.label(
            RichText::new(play_on_hint(&state.draft.play_on))
                .size(11.0)
                .color(tp.text_muted),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("同类提示冷却").size(12.0).color(tp.text_secondary));
            ui.add(
                egui::DragValue::new(&mut state.draft.cooldown_sec)
                    .range(0..=3600)
                    .suffix(" 秒"),
            );
            ui.label(
                RichText::new("同一类提示在冷却时间内只响一次")
                    .size(11.0)
                    .color(tp.text_muted),
            );
        });
        render_flash(ui, state, FlashArea::Overview, elapsed);
    });
    if reload {
        state.request_reload();
    }
    if reconnect {
        if let Some(svc) = svc {
            svc.send(NotifyCommand::ReconnectNow);
        }
        state.flash(FlashArea::Overview, "已请求立即重连事件流", true, elapsed);
    }
    if preview_volume {
        state.preview_chime(svc, NotifyKind::Done, FlashArea::Overview, elapsed);
    }
}

fn render_events_section(
    ui: &mut Ui,
    state: &mut NotifySettingsState,
    svc: Option<&NotifyService>,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut actions: Vec<(NotifyKind, RuleAction)> = Vec::new();
    glass_section_box(ui, palette::ICE_BLUE, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(ui, IconKind::Sparkles, palette::ICE_BLUE, "什么时候提示、提示什么", elapsed);
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("需要你处理：智能体向你提问、等待确认或授权、回合因需要人来处理而停下。任务完成：Harness 回合正常结束且用时达到下限。")
                .size(11.5)
                .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        {
            let NotifySettingsState { draft, phrases, .. } = &mut *state;
            for kind in NotifyKind::ALL {
                let rule = draft.rule_mut(kind);
                if let Some(a) = render_event_rule_card(ui, kind, rule, phrases, elapsed) {
                    actions.push((kind, a));
                }
                ui.add_space(8.0);
            }
        }
        render_flash(ui, state, FlashArea::Events, elapsed);
    });
    for (kind, a) in actions {
        match a {
            RuleAction::Preview => state.preview_rule(svc, kind, elapsed),
            RuleAction::SendTest => state.send_test(svc, kind, elapsed),
        }
    }
}

fn render_event_rule_card(
    ui: &mut Ui,
    kind: NotifyKind,
    rule: &mut NotifyEventRule,
    phrases: &[NotifyPhrase],
    elapsed: f32,
) -> Option<RuleAction> {
    let tp = active_palette();
    let accent = kind_accent(kind);
    let mut action = None;
    Frame::NONE
        .fill(palette::mix_color(tp.bg_input, accent, 0.06, 228))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 110)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), ir.center(), 15.0, kind_icon(kind), accent, elapsed);
                let toggle_label = match kind {
                    NotifyKind::Attention => "需要你处理时提示",
                    NotifyKind::Done => "任务完成时提示",
                };
                toggle_pill_switch(ui, &mut rule.enabled, toggle_label, accent);
                if kind == NotifyKind::Done {
                    ui.label(RichText::new("回合至少持续").size(11.5).color(tp.text_secondary));
                    let mut secs = rule.min_turn_sec.unwrap_or(DEFAULT_DONE_MIN_TURN_SEC);
                    if ui
                        .add(egui::DragValue::new(&mut secs).range(0..=3600).suffix(" 秒"))
                        .changed()
                    {
                        rule.min_turn_sec = Some(secs);
                    }
                    ui.label(RichText::new("才提示").size(11.5).color(tp.text_secondary));
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("提示内容：").size(11.5).color(tp.text_secondary));
                for (mode, label) in SOUND_MODES {
                    if mini_chip(ui, label, rule.sound.mode == mode, accent).clicked() {
                        rule.sound.mode = mode.to_string();
                    }
                }
            });
            ui.add_space(6.0);
            let mode = rule.sound.mode.clone();
            match mode.as_str() {
                "tts" => {
                    ui.label(RichText::new("播报文字").size(11.0).color(tp.text_secondary));
                    ui.add_space(3.0);
                    input_frame(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut rule.sound.text)
                                .frame(false)
                                .desired_rows(2)
                                .char_limit(MAX_TTS_TEXT_CHARS)
                                .hint_text(kind.default_text())
                                .desired_width(f32::INFINITY),
                        );
                    });
                    let n = rule.sound.text.trim().chars().count();
                    let col = if n == 0 || n > MAX_TTS_TEXT_CHARS {
                        palette::SOFT_RED
                    } else {
                        tp.text_muted
                    };
                    ui.label(
                        RichText::new(format!("{n} / {MAX_TTS_TEXT_CHARS} 字"))
                            .size(10.5)
                            .color(col),
                    );
                }
                "phrase" => {
                    if phrases.is_empty() {
                        ui.label(
                            RichText::new("常用语音库还是空的，请先在下方「常用语音库」里新增")
                                .size(11.0)
                                .color(palette::AMBER),
                        );
                    } else {
                        let selected_text = match &rule.sound.phrase_id {
                            Some(id) => phrases
                                .iter()
                                .find(|p| &p.id == id)
                                .map(|p| p.display_name())
                                .unwrap_or_else(|| "所选语音已不在库中".to_string()),
                            None => "请选择一条常用语音".to_string(),
                        };
                        egui::ComboBox::from_id_salt(("notify_phrase_pick", kind.as_str()))
                            .selected_text(selected_text)
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                for p in phrases {
                                    let label = if p.pinned {
                                        format!("{}（已固定）", p.display_name())
                                    } else {
                                        p.display_name()
                                    };
                                    ui.selectable_value(
                                        &mut rule.sound.phrase_id,
                                        Some(p.id.clone()),
                                        label,
                                    );
                                }
                            });
                    }
                    if let Some(id) = &rule.sound.phrase_id {
                        if !phrases.is_empty() && !phrases.iter().any(|p| &p.id == id) {
                            ui.label(
                                RichText::new("所选常用语音已不在库中，请重新选择")
                                    .size(11.0)
                                    .color(palette::SOFT_RED),
                            );
                        }
                    }
                }
                "chime" => {
                    ui.label(
                        RichText::new("使用内核合成的默认提示音，不需要联网")
                            .size(11.0)
                            .color(tp.text_muted),
                    );
                }
                other => {
                    ui.label(
                        RichText::new(format!(
                            "内核返回了未知的提示内容类型「{other}」，选择上面任一项即可改正"
                        ))
                        .size(11.0)
                        .color(palette::AMBER),
                    );
                }
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if action_pill_button(ui, Some(IconKind::Play), "试听", accent, true, elapsed).clicked() {
                    action = Some(RuleAction::Preview);
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    "发送测试提示",
                    palette::ICE_BLUE,
                    false,
                    elapsed,
                )
                .on_hover_text("让内核按已保存的设置发一条「测试提示音」事件，走完整的事件流与播放链路")
                .clicked()
                {
                    action = Some(RuleAction::SendTest);
                }
            });
        });
    action
}

fn render_engine_section(
    ui: &mut Ui,
    state: &mut NotifySettingsState,
    svc: Option<&NotifyService>,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut save_clicked = false;
    let mut revert_clicked = false;
    let mut clear_key_clicked = false;
    glass_section_box(ui, palette::VIOLET, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(ui, IconKind::Layers, palette::VIOLET, "语音合成引擎", elapsed);
            mini_badge(ui, engine_label_zh(&state.draft.tts.engine), palette::VIOLET);
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("语音播报和常用语音都由内核合成：本机合成不联网；在线 API 兼容 OpenAI 的 /v1/audio/speech 接口。")
                .size(11.5)
                .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("引擎：").size(12.0).color(tp.text_secondary));
            for (val, label) in TTS_ENGINES {
                if mini_chip(ui, label, state.draft.tts.engine == val, palette::VIOLET).clicked() {
                    state.draft.tts.engine = val.to_string();
                }
            }
        });
        ui.add_space(8.0);

        if state.draft.tts.engine == "api" {
            ui.columns(2, |cols| {
                labeled_input_box(
                    &mut cols[0],
                    "接口地址",
                    &mut state.draft.tts.api.base_url,
                    "OpenAI 兼容服务的基础地址，例如 https://api.openai.com/v1",
                    false,
                );
                labeled_input_box(
                    &mut cols[1],
                    "模型",
                    &mut state.draft.tts.api.model,
                    "例如 tts-1",
                    false,
                );
            });
            ui.add_space(6.0);
            ui.columns(2, |cols| {
                labeled_input_box(
                    &mut cols[0],
                    "音色",
                    &mut state.draft.tts.api.voice,
                    "例如 alloy",
                    false,
                );
                render_key_input(
                    &mut cols[1],
                    &mut state.key_input,
                    &mut state.show_key,
                    state.draft.tts.api.has_key,
                );
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if state.draft.tts.api.has_key {
                    mini_badge(ui, "已保存密钥", palette::NEON_CYAN);
                    let confirming = state.confirm_clear_key_until.is_some_and(|t| elapsed < t);
                    let label = if confirming { "再点一次确认清除" } else { "清除已存密钥" };
                    if mini_chip(ui, label, confirming, palette::SOFT_RED).clicked() {
                        if confirming {
                            state.confirm_clear_key_until = None;
                            clear_key_clicked = true;
                        } else {
                            state.confirm_clear_key_until = Some(elapsed + CONFIRM_SECS);
                        }
                    }
                } else {
                    mini_badge(ui, "尚未保存密钥", palette::AMBER);
                }
                ui.label(
                    RichText::new("密钥只写不读：保存后由内核加密存放，界面和接口都不会回显明文。")
                        .size(11.0)
                        .color(tp.text_muted),
                );
            });
            let uses_tts = NotifyKind::ALL
                .iter()
                .any(|k| state.draft.rule(*k).sound.mode == "tts");
            if uses_tts && state.draft.tts.api.base_url.trim().is_empty() {
                ui.label(
                    RichText::new("使用在线 API 播报时请填写接口地址")
                        .size(11.0)
                        .color(palette::AMBER),
                );
            }
        } else {
            let available = state.voices.as_ref().is_some_and(|v| v.available);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("语音：").size(12.0).color(tp.text_secondary));
                let current = state.draft.tts.local.voice.clone();
                let selected_text = if current.trim().is_empty() {
                    "系统默认语音".to_string()
                } else {
                    state
                        .voices
                        .as_ref()
                        .and_then(|v| v.local.iter().find(|x| x.name == current))
                        .map(|x| x.label_zh())
                        .unwrap_or(current)
                };
                ui.add_enabled_ui(available, |ui| {
                    egui::ComboBox::from_id_salt("notify_local_voice")
                        .selected_text(selected_text)
                        .width(320.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.draft.tts.local.voice,
                                String::new(),
                                "系统默认语音",
                            );
                            if let Some(v) = &state.voices {
                                for voice in &v.local {
                                    ui.selectable_value(
                                        &mut state.draft.tts.local.voice,
                                        voice.name.clone(),
                                        voice.label_zh(),
                                    );
                                }
                            }
                        });
                });
            });
            if let Some(e) = &state.voices_error {
                ui.label(RichText::new(e.as_str()).size(11.0).color(palette::SOFT_RED));
            } else if state.voices.is_some() && !available {
                ui.label(
                    RichText::new("本机语音合成不可用（只在 Windows 上提供），可以改用在线 API。")
                        .size(11.0)
                        .color(palette::AMBER),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("语速：").size(12.0).color(tp.text_secondary));
                ui.spacing_mut().slider_width = 220.0;
                ui.add(
                    egui::Slider::new(&mut state.draft.tts.local.rate, TTS_RATE_MIN..=TTS_RATE_MAX)
                        .show_value(false),
                );
                ui.label(
                    RichText::new(rate_label_zh(state.draft.tts.local.rate))
                        .size(12.0)
                        .strong()
                        .color(tp.text_primary),
                );
            });
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("合成缓存上限（不含已固定的常用语音）：")
                    .size(11.5)
                    .color(tp.text_secondary),
            );
            ui.add(
                egui::DragValue::new(&mut state.draft.cache.max_entries)
                    .range(0..=100_000)
                    .suffix(" 条"),
            );
            ui.add(
                egui::DragValue::new(&mut state.draft.cache.max_mb)
                    .range(0..=100_000)
                    .suffix(" MB"),
            );
        });

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let pending = state.has_pending_changes();
            let save_label = if state.saving { "保存中..." } else { "保存设置" };
            if action_pill_button(ui, Some(IconKind::Check), save_label, palette::NEON_CYAN, pending, elapsed)
                .clicked()
                && !state.saving
            {
                save_clicked = true;
            }
            if action_pill_button(ui, Some(IconKind::Close), "放弃修改", palette::ROSE_GOLD, false, elapsed)
                .clicked()
            {
                revert_clicked = true;
            }
            let (txt, col) = if state.server.is_none() {
                ("还没有读到内核中的设置", tp.text_muted)
            } else if pending {
                ("有未保存的修改", palette::AMBER)
            } else {
                ("已与内核同步", palette::NEON_CYAN)
            };
            ui.label(RichText::new(txt).size(11.5).color(col));
        });
        render_flash(ui, state, FlashArea::Save, elapsed);
    });
    if save_clicked {
        state.submit_save(svc, elapsed);
    }
    if revert_clicked {
        state.revert();
    }
    if clear_key_clicked {
        state.clear_saved_key(svc, elapsed);
    }
}

fn render_key_input(ui: &mut Ui, key_input: &mut String, show_key: &mut bool, has_key: bool) {
    let tp = active_palette();
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("密钥（只写不读）").size(11.0).color(tp.text_secondary));
            let label = if *show_key { "隐藏" } else { "显示" };
            if mini_chip(ui, label, *show_key, palette::AMBER).clicked() {
                *show_key = !*show_key;
            }
        });
        ui.add_space(3.0);
        input_frame(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(key_input)
                    .frame(false)
                    .password(!*show_key)
                    .hint_text(if has_key {
                        "已保存（留空不修改，输入新密钥即替换）"
                    } else {
                        "输入 API 密钥，保存后立即从界面清除"
                    })
                    .desired_width(f32::INFINITY),
            );
        });
    });
}

fn render_library_section(
    ui: &mut Ui,
    state: &mut NotifySettingsState,
    svc: Option<&NotifyService>,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut actions: Vec<PhraseAction> = Vec::new();
    let mut add_clicked = false;
    let mut refresh_clicked = false;
    let now = now_ms();
    glass_section_box(ui, palette::AURORA_TEAL, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(ui, IconKind::InkLedger, palette::AURORA_TEAL, "常用语音库", elapsed);
            mini_badge(ui, &format!("{} 条", state.phrases.len()), palette::AURORA_TEAL);
            let pinned = state.phrases.iter().filter(|p| p.pinned).count();
            if pinned > 0 {
                mini_badge(ui, &format!("已固定 {pinned} 条"), palette::NEON_CYAN);
            }
            if mini_chip(ui, "刷新列表", false, palette::AURORA_TEAL).clicked() {
                refresh_clicked = true;
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("合成过的语音存在本机，重复使用时不再合成；固定的条目永不被缓存淘汰。新增时使用上方当前选择的引擎与音色。")
                .size(11.5)
                .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        ui.label(RichText::new("新增常用语音").size(11.0).color(tp.text_secondary));
        ui.add_space(3.0);
        input_frame(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut state.new_phrase_text)
                    .frame(false)
                    .desired_rows(2)
                    .char_limit(MAX_TTS_TEXT_CHARS)
                    .hint_text("要合成的文字，例如：主人，这一步需要你确认一下")
                    .desired_width(f32::INFINITY),
            );
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui(vec2((ui.available_width() - 160.0).clamp(160.0, 360.0), 46.0), |ui| {
                labeled_input_box(
                    ui,
                    "名称（可选）",
                    &mut state.new_phrase_name,
                    "例如：确认提醒",
                    false,
                );
            });
            ui.vertical(|ui| {
                ui.add_space(17.0);
                let label = if state.adding_phrase { "合成中..." } else { "合成并加入" };
                if action_pill_button(ui, Some(IconKind::Sparkles), label, palette::AURORA_TEAL, true, elapsed)
                    .clicked()
                    && !state.adding_phrase
                {
                    add_clicked = true;
                }
            });
        });
        ui.add_space(10.0);
        if let Some(e) = &state.phrases_error {
            ui.label(RichText::new(e.as_str()).size(11.5).color(palette::SOFT_RED));
        }
        if state.phrases.is_empty() {
            let hint = if state.phrases_loaded {
                "还没有常用语音。输入文字后点「合成并加入」。"
            } else {
                "正在读取常用语音库..."
            };
            ui.label(RichText::new(hint).size(11.5).color(tp.text_muted));
        } else {
            let NotifySettingsState {
                phrases,
                rename,
                confirm_delete,
                busy_phrase_ids,
                ..
            } = &mut *state;
            for p in phrases.iter() {
                render_phrase_row(
                    ui,
                    p,
                    rename,
                    confirm_delete.as_ref(),
                    busy_phrase_ids.contains(&p.id),
                    now,
                    elapsed,
                    &mut actions,
                );
                ui.add_space(6.0);
            }
        }
        render_flash(ui, state, FlashArea::Library, elapsed);
    });
    if refresh_clicked {
        if let Some(svc) = svc {
            svc.send(NotifyCommand::FetchPhrases);
        }
    }
    if add_clicked {
        state.submit_add_phrase(svc, elapsed);
    }
    for a in actions {
        state.apply_phrase_action(a, svc, elapsed);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_phrase_row(
    ui: &mut Ui,
    p: &NotifyPhrase,
    rename: &mut Option<(String, String)>,
    confirm_delete: Option<&(String, f32)>,
    busy: bool,
    now_ms: i64,
    elapsed: f32,
    actions: &mut Vec<PhraseAction>,
) {
    let tp = active_palette();
    let accent = if p.pinned {
        palette::NEON_CYAN
    } else {
        palette::AURORA_TEAL
    };
    Frame::NONE
        .fill(palette::mix_color(tp.bg_input, accent, 0.05, 222))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 96)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let renaming = matches!(rename, Some((id, _)) if *id == p.id);
            ui.horizontal_wrapped(|ui| {
                if renaming {
                    if let Some((_, buf)) = rename.as_mut() {
                        input_frame(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(buf)
                                    .frame(false)
                                    .hint_text("新名称")
                                    .desired_width(220.0),
                            );
                        });
                    }
                    if mini_chip(ui, "保存名称", true, accent).clicked() {
                        actions.push(PhraseAction::CommitRename);
                    }
                    if mini_chip(ui, "取消", false, accent).clicked() {
                        actions.push(PhraseAction::CancelRename);
                    }
                } else {
                    ui.label(
                        RichText::new(p.display_name())
                            .size(12.5)
                            .strong()
                            .color(tp.text_primary),
                    );
                    if p.pinned {
                        mini_badge(ui, "已固定", palette::NEON_CYAN);
                    }
                    let mut meta = engine_label_zh(&p.engine).to_string();
                    if !p.voice.trim().is_empty() {
                        meta.push_str(&format!(" · {}", p.voice.trim()));
                    }
                    if !meta.is_empty() {
                        mini_badge(ui, &meta, palette::VIOLET);
                    }
                    if p.duration_ms > 0 {
                        mini_badge(ui, &format!("{:.1} 秒", p.duration_ms as f64 / 1000.0), palette::ICE_BLUE);
                    }
                    let mut usage = format!("使用 {} 次", p.uses);
                    if let Some(t) = p.last_used_at_ms {
                        usage.push_str(&format!(" · 最近 {}", relative_time_zh(t, now_ms)));
                    }
                    ui.label(RichText::new(usage).size(10.8).color(tp.text_muted));
                }
            });
            if !p.text.trim().is_empty() {
                ui.label(
                    RichText::new(truncate_chars(p.text.trim(), 80))
                        .size(11.3)
                        .color(tp.text_secondary),
                );
            }
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                if mini_chip(ui, "播放", false, accent).clicked() {
                    actions.push(PhraseAction::Play {
                        id: p.id.clone(),
                        label: format!("常用语音「{}」", p.display_name()),
                    });
                }
                let pin_label = if p.pinned { "取消固定" } else { "固定" };
                if mini_chip(ui, pin_label, p.pinned, palette::NEON_CYAN).clicked() && !busy {
                    actions.push(PhraseAction::TogglePin {
                        id: p.id.clone(),
                        pinned: !p.pinned,
                    });
                }
                if !renaming && mini_chip(ui, "改名", false, palette::ICE_BLUE).clicked() && !busy {
                    actions.push(PhraseAction::StartRename {
                        id: p.id.clone(),
                        name: p.name.clone(),
                    });
                }
                if mini_chip(ui, "用于需要处理时", false, palette::AMBER).clicked() {
                    actions.push(PhraseAction::UseFor(NotifyKind::Attention, p.id.clone()));
                }
                if mini_chip(ui, "用于任务完成时", false, palette::NEON_CYAN).clicked() {
                    actions.push(PhraseAction::UseFor(NotifyKind::Done, p.id.clone()));
                }
                let confirming =
                    confirm_delete.is_some_and(|(id, until)| *id == p.id && elapsed < *until);
                let del_label = if confirming { "再点一次确认删除" } else { "删除" };
                if mini_chip(ui, del_label, confirming, palette::SOFT_RED).clicked() && !busy {
                    actions.push(if confirming {
                        PhraseAction::ConfirmDelete(p.id.clone())
                    } else {
                        PhraseAction::AskDelete(p.id.clone())
                    });
                }
                if busy {
                    ui.label(RichText::new("处理中...").size(10.8).color(tp.text_muted));
                }
            });
        });
}

// ── 渲染：右下角提示 ──────────────────────────────────────────────────────────

/// 每帧调用：在界面右下角显示提示事件（不拦截点击，鼠标移上去会淡出，几秒后自动消失）。
pub fn render_notify_toasts(ctx: &egui::Context) {
    render_toasts_with(ctx, super::service());
}

pub(crate) fn render_toasts_with(ctx: &egui::Context, svc: Option<&NotifyService>) {
    let Some(svc) = svc else {
        return;
    };
    let now = Instant::now();
    let toasts = svc.take_visible_toasts(now);
    if toasts.is_empty() {
        return;
    }
    let area_id = Id::new("agentsoul_notify_toasts");
    let screen = ctx.screen_rect();
    let width = (screen.width() - 32.0).clamp(200.0, 320.0);
    // ★ 提示不拦截点击；鼠标移到上面时淡到很低的不透明度，不挡住下面的内容
    let hovered = ctx
        .pointer_hover_pos()
        .zip(ctx.memory(|m| m.area_rect(area_id)))
        .is_some_and(|(p, r)| r.contains(p));
    let hover_factor = if hovered { 0.2 } else { 1.0 };
    let anim_time = ctx.input(|i| i.time) as f32;
    let ttl = TOAST_TTL.as_secs_f32();
    egui::Area::new(area_id)
        .order(Order::Tooltip)
        .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            for t in &toasts {
                let age = t
                    .shown_at
                    .map(|s| now.saturating_duration_since(s).as_secs_f32())
                    .unwrap_or(0.0);
                let fade_in = (age / 0.18).clamp(0.0, 1.0);
                let fade_out = ((ttl - age) / 0.45).clamp(0.0, 1.0);
                let alpha = (fade_in.min(fade_out) * hover_factor).clamp(0.0, 1.0);
                ui.scope(|ui| {
                    ui.set_opacity(alpha);
                    paint_toast_card(ui, t, width, (age / ttl).clamp(0.0, 1.0), anim_time);
                });
                ui.add_space(8.0);
            }
        });
    ctx.request_repaint_after(Duration::from_millis(40));
}

fn paint_toast_card(ui: &mut Ui, t: &NotifyToast, width: f32, progress: f32, anim_time: f32) {
    let tp = active_palette();
    let (accent, icon) = match t.kind {
        Some(NotifyKind::Attention) => (palette::AMBER, IconKind::Warn),
        Some(NotifyKind::Done) => (palette::NEON_CYAN, IconKind::Check),
        None => (palette::ICE_BLUE, IconKind::Sparkles),
    };
    let resp = Frame::NONE
        .fill(palette::mix_color(tp.bg_card, accent, 0.10, 242))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 150)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width((width - 24.0).max(120.0));
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), ir.center(), 15.0, icon, accent, anim_time);
                ui.label(
                    RichText::new(truncate_chars(&t.title, 40))
                        .size(12.8)
                        .strong()
                        .color(tp.text_primary),
                );
            });
            if !t.text.is_empty() {
                ui.label(
                    RichText::new(truncate_chars(&t.text, 90))
                        .size(11.5)
                        .color(tp.text_secondary),
                );
            }
            if t.fallback {
                ui.label(
                    RichText::new("语音合成失败，已改用默认提示音")
                        .size(10.5)
                        .color(tp.text_muted),
                );
            }
        })
        .response;
    // 底部一条细线表示剩余显示时间
    let r = resp.rect;
    let remain = 1.0 - progress;
    if remain > 0.0 && r.width() > 30.0 {
        let y = r.bottom() - 2.5;
        let x0 = r.left() + 12.0;
        ui.painter().line_segment(
            [pos2(x0, y), pos2(x0 + (r.width() - 24.0) * remain, y)],
            Stroke::new(1.5_f32, palette::with_alpha(accent, 170)),
        );
    }
}

// ── 小工具 ────────────────────────────────────────────────────────────────────

fn section_title(ui: &mut Ui, icon: IconKind, color: Color32, title: &str, elapsed: f32) {
    let tp = active_palette();
    let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    paint_icon(ui.painter(), ir.center(), 16.5, icon, color, elapsed);
    ui.label(RichText::new(title).size(14.5).strong().color(tp.text_primary));
}

fn input_frame(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let tp = active_palette();
    Frame::NONE
        .fill(tp.bg_input)
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, add_contents);
}

fn render_flash(ui: &mut Ui, state: &NotifySettingsState, area: FlashArea, elapsed: f32) {
    let Some(f) = &state.flash else {
        return;
    };
    if f.area != area || elapsed > f.until {
        return;
    }
    let col = if f.ok {
        palette::NEON_CYAN
    } else {
        palette::SOFT_RED
    };
    ui.add_space(8.0);
    Frame::NONE
        .fill(palette::mix_color(palette::BG_ELEVATED, col, 0.12, 228))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 150)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                let icon = if f.ok { IconKind::Check } else { IconKind::Error };
                paint_icon(ui.painter(), ir.center(), 12.5, icon, col, elapsed);
                ui.label(
                    RichText::new(f.text.as_str())
                        .size(11.5)
                        .color(palette::STARLIGHT),
                );
            });
        });
}

fn stream_status_view(snap: Option<&NotifyStatusSnapshot>) -> (String, Color32, bool) {
    match snap.map(|s| &s.status) {
        None => ("提示音服务未启动".to_string(), palette::TEXT_MUTED, false),
        Some(StreamStatus::Starting) | Some(StreamStatus::Connecting) => {
            ("正在连接事件流".to_string(), palette::ICE_BLUE, true)
        }
        Some(StreamStatus::Connected { .. }) => {
            ("事件流已连接".to_string(), palette::NEON_CYAN, true)
        }
        Some(StreamStatus::Waiting { retry_at, polling }) => {
            let secs = retry_at.saturating_duration_since(Instant::now()).as_secs();
            if *polling {
                (format!("轮询兜底中，{secs} 秒后重连事件流"), palette::AMBER, false)
            } else {
                (format!("事件流已断开，{secs} 秒后重连"), palette::AMBER, false)
            }
        }
        Some(StreamStatus::Unsupported) => {
            ("内核未提供提示音接口".to_string(), palette::SOFT_RED, false)
        }
        Some(StreamStatus::AuthFailed) => {
            ("内核鉴权未通过，请检查令牌".to_string(), palette::SOFT_RED, false)
        }
        Some(StreamStatus::Stopped) => ("提示音服务已停止".to_string(), palette::TEXT_MUTED, false),
    }
}

fn play_on_hint(play_on: &str) -> String {
    match play_on {
        "auto" => "自动：原生桌面端连着事件流时只由原生端播放，否则由网页端播放".to_string(),
        "native" => "只在原生桌面端播放".to_string(),
        "web" => "只在网页端播放，原生桌面端不提示".to_string(),
        "both" => "原生桌面端和网页端都播放".to_string(),
        other => format!("内核返回了未知的播放端「{other}」，选择上面任一项即可改正"),
    }
}

fn engine_label_zh(engine: &str) -> &str {
    match engine.trim() {
        "local" => "本机语音合成",
        "api" => "在线 API",
        other => other,
    }
}

fn rate_label_zh(rate: i32) -> String {
    match rate {
        0 => "正常".to_string(),
        r if r < 0 => format!("慢 {} 档", -r),
        r => format!("快 {r} 档"),
    }
}

fn kind_accent(kind: NotifyKind) -> Color32 {
    match kind {
        NotifyKind::Attention => palette::AMBER,
        NotifyKind::Done => palette::NEON_CYAN,
    }
}

fn kind_icon(kind: NotifyKind) -> IconKind {
    match kind {
        NotifyKind::Attention => IconKind::Warn,
        NotifyKind::Done => IconKind::Check,
    }
}

fn ago_zh(at: Instant) -> String {
    let secs = Instant::now().saturating_duration_since(at).as_secs();
    if secs < 5 {
        "刚刚".to_string()
    } else if secs < 60 {
        format!("{secs} 秒前")
    } else if secs < 3600 {
        format!("{} 分钟前", secs / 60)
    } else {
        format!("{} 小时前", secs / 3600)
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    if clean.chars().count() <= max_chars {
        return clean;
    }
    let mut out: String = clean.chars().take(max_chars).collect();
    out.push_str("...");
    out
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
