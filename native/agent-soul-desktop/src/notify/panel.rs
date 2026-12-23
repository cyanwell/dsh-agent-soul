//! 设置页「提示音与语音播报」子页，以及界面右下角不打扰的事件提示。
//!
//! 设置读写全部经由 [`NotifyService`] 的后台线程，界面只维护草稿：
//! 「保存设置」时只提交与内核当前值不同的字段；API 密钥只写不读，提交后立刻从界面状态清除。

use super::models::{
    json_set_path, relative_time_zh, NotifyConfig, NotifyEventRule, NotifyKernelFields, NotifyKind,
    NotifyPhrase, NotifyVoices, API_FORMAT_OPTIONS, API_PROVIDER_PRESETS,
    DEFAULT_ATTENTION_MIN_TURN_SEC, DEFAULT_DONE_INCLUDE_FEDERATION, DEFAULT_DONE_MIN_TURN_SEC,
    DEFAULT_PREVIEW_TEXT, EDGE_VOICE_PRESETS, MAX_TTS_TEXT_CHARS, PLAY_ON_OPTIONS, TTS_ENGINES,
    TTS_PITCH_MAX, TTS_PITCH_MIN, TTS_RATE_MAX, TTS_RATE_MIN,
};
use super::service::{
    NotifyCommand, NotifyService, NotifyStatusSnapshot, NotifyToast, NotifyUiEvent, StreamStatus,
    EVENT_PLAY_WINDOW_MS, TOAST_TTL,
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
    "停下待处理时，回合至少持续",
    "才提醒",
    "智能体提问总是立即提醒，不受这个时长约束",
    ATTENTION_MIN_TURN_LEGACY_NOTE,
    "联邦投递的回合完成时也提示",
    "别的智能体投进来的消息触发的回合；这类回合里智能体向你提问时照样提醒",
    FEDERATION_LEGACY_NOTE,
    API_PREVIEW_USES_SAVED_NOTE,
    "提示内容：",
    "不响",
    "只响一声",
    "读出文字",
    "默认提示音",
    "语音播报",
    "常用语音",
    "播报文字",
    "请选择一条常用语音",
    "发送测试提示",
    "语音合成引擎",
    "BreezeBlue (专属定制)",
    "Edge 神经语音",
    "本机语音合成",
    "在线 API",
    "在线 API (OpenAI 兼容)",
    "引擎：",
    "语音：",
    "系统默认语音",
    "刷新音色",
    "语速：",
    "音调：",
    "合成音量：",
    "免费免 Key",
    "专属定制声线",
    "主音色 Voice ID",
    "英文音色 ID（可选）",
    "日文音色 ID（可选）",
    "稳定性：",
    "相似度：",
    "朗读前清洗 Markdown 与网址",
    "快捷模板：",
    "音频格式：",
    "自动兼容",
    "立即试听",
    "试听文本",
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
    "设定的提示内容暂时用不了，已改用默认提示音",
    "已改用默认提示音：",
    API_URL_NOTE,
    KEY_FROM_ENV_NOTE,
];

const FLASH_SECS: f32 = 5.0;
const CONFIRM_SECS: f32 = 4.0;
/// 单击滑轨或键盘微调音量后，停手这么久再试听。
const VOLUME_PREVIEW_SETTLE_SECS: f32 = 0.35;

// 数值输入的范围，与内核 `src/notify/settings.mjs` 的校验一致
pub(crate) const COOLDOWN_SEC_RANGE: std::ops::RangeInclusive<u32> = 0..=3600;
pub(crate) const MIN_TURN_SEC_RANGE: std::ops::RangeInclusive<u32> = 0..=86_400;
pub(crate) const CACHE_MAX_ENTRIES_RANGE: std::ops::RangeInclusive<u32> = 1..=10_000;
pub(crate) const CACHE_MAX_MB_RANGE: std::ops::RangeInclusive<u32> = 1..=2048;

/// 接口地址的说明，与内核 `speechUrl()` 与多协议兼容规则一致。
pub(crate) const API_URL_NOTE: &str = "兼容 OpenAI (/v1/audio/speech)、Fish Audio、CosyVoice、GPT-SoVITS、火山豆包；自动识别 WAV 与 MP3 并转码播放，不再强制只收 WAV。";

/// 旧内核没有 `events.attention.minTurnSec`：停下待处理的提醒沿用「任务完成」的回合最短时长。
pub(crate) const ATTENTION_MIN_TURN_LEGACY_NOTE: &str = "当前内核还不支持单独设置：停下待处理的提醒沿用下面「任务完成时」的回合最短时长；智能体提问总是立即提醒。";

/// 旧内核没有 `events.done.includeFederation`：联邦投递的回合完成时照样提示。
pub(crate) const FEDERATION_LEGACY_NOTE: &str =
    "当前内核还不支持这一项：联邦投递（别的智能体投进来的消息）触发的回合，完成时照样会提示。";

/// 接口引擎的试听由内核按已保存的接口地址、模型与密钥合成（请求里只带文字、引擎和音色）。
pub(crate) const API_PREVIEW_USES_SAVED_NOTE: &str =
    "试听和新增常用语音用的是已保存的接口地址与模型；这两项改了要先点「保存设置」才会生效。";

/// 内核优先用环境变量里的密钥（`keySource = env`）。
pub(crate) const KEY_FROM_ENV_NOTE: &str = "当前使用的是环境变量 AGENT_SOUL_TTS_KEY 里的密钥，它优先于这里保存的密钥；要换密钥请改环境变量。";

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
    ClearBreezeBlueKey,
}

/// 设置子页的界面状态（草稿、列表、忙碌标记与提示）。
pub struct NotifySettingsState {
    loaded: bool,
    /// 内核当前保存的配置（最近一次读取或保存的结果）。
    pub server: Option<NotifyConfig>,
    /// 界面上正在编辑的草稿。
    pub draft: NotifyConfig,
    /// 新输入的在线 API 密钥（只写不读，提交后立即清空）。
    pub key_input: String,
    pub show_key: bool,
    /// 新输入的 BreezeBlue API 密钥（只写不读，提交后立即清空）。
    pub breezeblue_key_input: String,
    pub show_breezeblue_key: bool,
    pub confirm_clear_bb_key_until: Option<f32>,
    /// 引擎卡片里的立即试听文本。
    pub preview_text: String,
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
    /// 从哪一节点的「保存设置」，保存结果就提示在哪一节。
    save_area: FlashArea,
    /// 单击滑轨或键盘微调音量后，到这个时刻还没再动就试听一次（防连响）。
    volume_preview_due: Option<f32>,
    pub adding_phrase: bool,
    pub busy_phrase_ids: BTreeSet<String>,
    pub previewing: Option<String>,
    preview_area: FlashArea,
    pub testing: Option<NotifyKind>,
    pub flash: Option<Flash>,
    /// 设置模糊搜索跳转时的高亮锚点（`notify_master` / `notify_done` / `notify_attention`）。
    pub highlight_target: Option<String>,
}

impl Default for NotifySettingsState {
    fn default() -> Self {
        Self {
            loaded: false,
            server: None,
            draft: NotifyConfig::default(),
            key_input: String::new(),
            show_key: false,
            breezeblue_key_input: String::new(),
            show_breezeblue_key: false,
            confirm_clear_bb_key_until: None,
            preview_text: DEFAULT_PREVIEW_TEXT.to_string(),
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
            save_area: FlashArea::Save,
            volume_preview_due: None,
            adding_phrase: false,
            busy_phrase_ids: BTreeSet::new(),
            previewing: None,
            preview_area: FlashArea::Events,
            testing: None,
            flash: None,
            highlight_target: None,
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
        self.is_dirty()
            || !self.key_input.trim().is_empty()
            || !self.breezeblue_key_input.trim().is_empty()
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
                } else {
                    // 只读字段总跟内核走，免得改回原值后仍因它们不同而一直显示「有未保存的修改」
                    sync_readonly_fields(&mut self.draft, &cfg);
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
                        self.flash(self.save_area, "提示音设置已保存", true, elapsed);
                    }
                    SaveKind::ClearKey => {
                        sync_readonly_fields(&mut self.draft, &cfg);
                        let msg = if cfg.tts.api.has_key {
                            "已清除保存的密钥；当前仍有来自环境变量的密钥在用"
                        } else {
                            "已清除在线 API 密钥"
                        };
                        self.flash(FlashArea::Save, msg, true, elapsed);
                    }
                    SaveKind::ClearBreezeBlueKey => {
                        sync_readonly_fields(&mut self.draft, &cfg);
                        let msg = if cfg.tts.breezeblue.has_key {
                            "已清除保存的密钥；当前仍有来自环境变量的 BreezeBlue 密钥在用"
                        } else {
                            "已清除 BreezeBlue API 密钥"
                        };
                        self.flash(FlashArea::Save, msg, true, elapsed);
                    }
                }
                self.server = Some(cfg);
            }
            NotifyUiEvent::ConfigSaved(Err(e)) => {
                self.saving = false;
                self.flash(self.save_area, e, false, elapsed);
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
                        return Err(format!("「{}」选择了常用语音，请先选一条", kind.label_zh()));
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
        let bb_key = self.breezeblue_key_input.trim();
        if !bb_key.is_empty() {
            json_set_path(&mut patch, &["tts", "breezeblue", "key"], json!(bb_key));
        }
        if patch.as_object().map_or(true, Map::is_empty) {
            return Ok(None);
        }
        Ok(Some(patch))
    }

    /// 提交保存；`area` 是点了哪一节的「保存设置」，结果提示就显示在那一节。
    pub(crate) fn submit_save(
        &mut self,
        svc: Option<&NotifyService>,
        area: FlashArea,
        elapsed: f32,
    ) {
        self.save_area = area;
        let Some(svc) = svc else {
            self.flash(area, "提示音服务未启动，无法保存", false, elapsed);
            return;
        };
        match self.build_save_patch() {
            Err(e) => self.flash(area, e, false, elapsed),
            Ok(None) => {
                self.key_input.clear();
                self.breezeblue_key_input.clear();
                self.flash(area, "没有需要保存的修改", true, elapsed);
            }
            Ok(Some(patch)) => {
                // ★ 密钥只写不读：一经提交立即从界面状态清除，不论保存成败
                self.key_input.clear();
                self.show_key = false;
                self.breezeblue_key_input.clear();
                self.show_breezeblue_key = false;
                self.save_kind = SaveKind::Full;
                self.saving = svc.send(NotifyCommand::SaveConfig(patch));
            }
        }
    }

    fn clear_saved_key(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
        self.save_area = FlashArea::Save;
        let Some(svc) = svc else {
            self.flash(
                FlashArea::Save,
                "提示音服务未启动，无法清除密钥",
                false,
                elapsed,
            );
            return;
        };
        self.save_kind = SaveKind::ClearKey;
        self.saving = svc.send(NotifyCommand::SaveConfig(
            json!({ "tts": { "api": { "key": "" } } }),
        ));
    }

    fn clear_saved_breezeblue_key(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
        self.save_area = FlashArea::Save;
        let Some(svc) = svc else {
            self.flash(
                FlashArea::Save,
                "提示音服务未启动，无法清除密钥",
                false,
                elapsed,
            );
            return;
        };
        self.save_kind = SaveKind::ClearBreezeBlueKey;
        self.saving = svc.send(NotifyCommand::SaveConfig(
            json!({ "tts": { "breezeblue": { "key": "" } } }),
        ));
    }

    fn revert(&mut self) {
        if let Some(s) = &self.server {
            self.draft = s.clone();
        }
        self.key_input.clear();
        self.show_key = false;
        self.breezeblue_key_input.clear();
        self.show_breezeblue_key = false;
    }

    /// 引擎卡片内一键「立即试听」：按当前草稿引擎合成并真实播放出声。
    pub(crate) fn preview_engine_draft(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
        let text = self.preview_text.trim().to_string();
        if text.is_empty() {
            self.flash(FlashArea::Save, "请先输入试听文本", false, elapsed);
            return;
        }
        if text.chars().count() > MAX_TTS_TEXT_CHARS {
            self.flash(
                FlashArea::Save,
                format!("试听文本超过 {MAX_TTS_TEXT_CHARS} 字上限"),
                false,
                elapsed,
            );
            return;
        }
        let Some(svc) = svc else {
            self.flash(
                FlashArea::Save,
                "提示音服务未启动，无法试听",
                false,
                elapsed,
            );
            return;
        };
        let p = match self.draft.synth_params() {
            Ok(p) => p,
            Err(e) => {
                self.flash(FlashArea::Save, e, false, elapsed);
                return;
            }
        };
        let label = format!("{} 试听", engine_label_zh(&p.engine));
        let cmd = NotifyCommand::PreviewTtsEx {
            text,
            engine: Some(p.engine),
            voice: Some(p.voice),
            rate: p.rate,
            extra: p.extra,
            volume: self.draft.volume,
        };
        self.start_preview(svc, FlashArea::Save, label, cmd, elapsed);
    }

    pub(crate) fn preview_chime(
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
        let cmd = NotifyCommand::PreviewChime {
            kind,
            volume: self.draft.volume,
        };
        self.start_preview(svc, area, "默认提示音".to_string(), cmd, elapsed);
    }

    /// 发出试听命令；只有真的交给了后台才显示「正在准备试听」，免得服务已停止时一直挂着。
    fn start_preview(
        &mut self,
        svc: &NotifyService,
        area: FlashArea,
        label: String,
        cmd: NotifyCommand,
        elapsed: f32,
    ) {
        self.preview_area = area;
        if svc.send(cmd) {
            self.previewing = Some(label);
        } else {
            self.previewing = None;
            self.flash(area, "提示音服务已停止，无法试听", false, elapsed);
        }
    }

    /// 按草稿里该事件的提示内容试听（音量、引擎、音色都用草稿值）。
    pub(crate) fn preview_rule(
        &mut self,
        svc: Option<&NotifyService>,
        kind: NotifyKind,
        elapsed: f32,
    ) {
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
                    self.flash(
                        FlashArea::Events,
                        "提示音服务未启动，无法试听",
                        false,
                        elapsed,
                    );
                    return;
                };
                // ★ 引擎、语音、语速都按草稿：语音为空（系统默认）也明确发空串，不让内核换成已保存的
                let p = match self.draft.synth_params() {
                    Ok(p) => p,
                    Err(e) => {
                        self.flash(FlashArea::Events, e, false, elapsed);
                        return;
                    }
                };
                let cmd = NotifyCommand::PreviewTtsEx {
                    text,
                    engine: Some(p.engine),
                    voice: Some(p.voice),
                    rate: p.rate,
                    extra: p.extra,
                    volume: self.draft.volume,
                };
                self.start_preview(svc, FlashArea::Events, "语音播报".to_string(), cmd, elapsed);
            }
            "phrase" => {
                let Some(id) = rule.sound.phrase_id.clone() else {
                    self.flash(FlashArea::Events, "请先选择一条常用语音", false, elapsed);
                    return;
                };
                let Some(svc) = svc else {
                    self.flash(
                        FlashArea::Events,
                        "提示音服务未启动，无法试听",
                        false,
                        elapsed,
                    );
                    return;
                };
                let found = self.phrases.iter().find(|p| p.id == id);
                let label = found
                    .map(|p| format!("常用语音「{}」", p.display_name()))
                    .unwrap_or_else(|| "常用语音".to_string());
                let url = found.and_then(NotifyPhrase::audio_url);
                let cmd = NotifyCommand::PlayPhrase {
                    id,
                    url,
                    label: label.clone(),
                    volume: self.draft.volume,
                };
                self.start_preview(svc, FlashArea::Events, label, cmd, elapsed);
            }
            _ => self.preview_chime(svc, kind, FlashArea::Events, elapsed),
        }
    }

    fn send_test(&mut self, svc: Option<&NotifyService>, kind: NotifyKind, elapsed: f32) {
        let Some(svc) = svc else {
            self.flash(
                FlashArea::Events,
                "提示音服务未启动，无法发送测试提示",
                false,
                elapsed,
            );
            return;
        };
        self.testing = svc.send(NotifyCommand::SendTest { kind }).then_some(kind);
        if self.testing.is_none() {
            self.flash(
                FlashArea::Events,
                "提示音服务已停止，无法发送测试提示",
                false,
                elapsed,
            );
        } else if self.is_dirty() {
            self.flash(
                FlashArea::Events,
                "测试提示按内核里已保存的设置发出；当前修改还没保存",
                true,
                elapsed,
            );
        }
    }

    pub(crate) fn submit_add_phrase(&mut self, svc: Option<&NotifyService>, elapsed: f32) {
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
            self.flash(
                FlashArea::Library,
                "提示音服务未启动，无法新增",
                false,
                elapsed,
            );
            return;
        };
        let p = match self.draft.synth_params() {
            Ok(p) => p,
            Err(e) => {
                self.flash(FlashArea::Library, e, false, elapsed);
                return;
            }
        };
        let name = Some(self.new_phrase_name.trim().to_string()).filter(|s| !s.is_empty());
        self.adding_phrase = svc.send(NotifyCommand::AddPhraseEx {
            text,
            name,
            engine: Some(p.engine),
            voice: Some(p.voice),
            rate: p.rate,
            extra: p.extra,
        });
        if !self.adding_phrase {
            self.flash(
                FlashArea::Library,
                "提示音服务已停止，无法新增",
                false,
                elapsed,
            );
        }
    }

    fn apply_phrase_action(&mut self, a: PhraseAction, svc: Option<&NotifyService>, elapsed: f32) {
        match a {
            PhraseAction::Play { id, url, label } => {
                let Some(svc) = svc else {
                    self.flash(
                        FlashArea::Library,
                        "提示音服务未启动，无法播放",
                        false,
                        elapsed,
                    );
                    return;
                };
                let cmd = NotifyCommand::PlayPhrase {
                    id,
                    url,
                    label: label.clone(),
                    volume: self.draft.volume,
                };
                self.start_preview(svc, FlashArea::Library, label, cmd, elapsed);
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
                    format!(
                        "已设为「{}」的提示内容，记得点「保存设置」",
                        kind.label_zh()
                    ),
                    true,
                    elapsed,
                );
            }
        }
    }
}

/// 音量滑块本帧的交互。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct VolumeSliderInput {
    pub drag_stopped: bool,
    pub dragged: bool,
    pub changed: bool,
    pub pointer_down: bool,
}

/// 音量试听的节流：返回 `(新的待试听时刻, 这一帧是否立刻试听)`。
///
/// ★ 拖动中不试听，松手才试听一次；单击滑轨或键盘微调时，停手 [`VOLUME_PREVIEW_SETTLE_SECS`] 再试听一次，
///   按住方向键连续调也不会一声接一声地响（声音都在内存缓存里，也不会反复下载）。
pub(crate) fn volume_preview_step(
    input: VolumeSliderInput,
    due: Option<f32>,
    elapsed: f32,
) -> (Option<f32>, bool) {
    if input.drag_stopped {
        return (None, true);
    }
    if input.dragged {
        return (None, false);
    }
    if input.changed || (due.is_some() && input.pointer_down) {
        return (Some(elapsed + VOLUME_PREVIEW_SETTLE_SECS), false);
    }
    match due {
        Some(t) if elapsed >= t => (None, true),
        other => (other, false),
    }
}

/// 只读字段（密钥是否存在、来源、内核给了哪些新增字段）不由界面编辑，总跟内核当前值一致。
fn sync_readonly_fields(draft: &mut NotifyConfig, server: &NotifyConfig) {
    draft.tts.api.has_key = server.tts.api.has_key;
    draft.tts.api.key_source = server.tts.api.key_source.clone();
    draft.tts.breezeblue.has_key = server.tts.breezeblue.has_key;
    draft.tts.breezeblue.key_source = server.tts.breezeblue.key_source.clone();
    draft.kernel_fields = server.kernel_fields;
}

enum RuleAction {
    Preview,
    SendTest,
}

enum PhraseAction {
    Play {
        id: String,
        url: Option<String>,
        label: String,
    },
    TogglePin {
        id: String,
        pinned: bool,
    },
    StartRename {
        id: String,
        name: String,
    },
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

/// 每种场景清晰三选一：不响 / 只响一声 / 读出文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScenarioSoundChoice {
    Silent,
    ChimeOnly,
    SpeakText,
}

impl ScenarioSoundChoice {
    pub(crate) const ALL: [Self; 3] = [Self::Silent, Self::ChimeOnly, Self::SpeakText];

    pub(crate) fn label_zh(self) -> &'static str {
        match self {
            Self::Silent => "不响",
            Self::ChimeOnly => "只响一声",
            Self::SpeakText => "读出文字",
        }
    }

    pub(crate) fn from_rule(rule: &NotifyEventRule) -> Self {
        if !rule.enabled {
            Self::Silent
        } else if rule.sound.mode == "chime" {
            Self::ChimeOnly
        } else {
            Self::SpeakText
        }
    }

    pub(crate) fn apply_to_rule(self, rule: &mut NotifyEventRule) {
        match self {
            Self::Silent => {
                rule.enabled = false;
            }
            Self::ChimeOnly => {
                rule.enabled = true;
                rule.sound.mode = "chime".to_string();
            }
            Self::SpeakText => {
                rule.enabled = true;
                if rule.sound.mode == "chime" || rule.sound.mode.trim().is_empty() {
                    rule.sound.mode = "tts".to_string();
                }
            }
        }
    }
}

/// 生成直白的效果说明句：把「最短时长」动态写进一句人类可读的自然说明。
pub(crate) fn format_duration_effect_sentence(
    kind: NotifyKind,
    choice: ScenarioSoundChoice,
    min_turn_sec: u32,
) -> String {
    let verb = match choice {
        ScenarioSoundChoice::Silent => "保持安静不打扰",
        ScenarioSoundChoice::ChimeOnly => "响一声",
        ScenarioSoundChoice::SpeakText => "读出文字",
    };
    match kind {
        NotifyKind::Done => {
            if choice == ScenarioSoundChoice::Silent {
                "任务完成时不响提示音，安静结束。".to_string()
            } else if min_turn_sec == 0 {
                format!("任何任务完成时都会{verb}。")
            } else {
                format!("大于或等于 {min_turn_sec} 秒的任务完成时{verb}，短任务不打扰。")
            }
        }
        NotifyKind::Attention => {
            if choice == ScenarioSoundChoice::Silent {
                "需要你处理时保持静音（仅界面提示）。".to_string()
            } else if min_turn_sec == 0 {
                format!("回合异常停下或智能体提问时立即{verb}。")
            } else {
                format!("大于或等于 {min_turn_sec} 秒的停下待处理回合会{verb}，短任务不打扰；智能体提问总是立即提醒。")
            }
        }
    }
}

/// 当前是否至少有一个场景启用了「读出文字」（用于决定是否展开音色/语音合成引擎卡片）。
pub(crate) fn any_scenario_speaks_text(cfg: &NotifyConfig) -> bool {
    cfg.enabled
        && NotifyKind::ALL
            .iter()
            .any(|k| ScenarioSoundChoice::from_rule(cfg.rule(*k)) == ScenarioSoundChoice::SpeakText)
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
    if !state.draft.enabled {
        // 总开关关闭时收起细项，但完整保留原场景与音色选择
        ui.add_space(10.0);
        let tp = active_palette();
        let cap_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
        Frame::NONE
            .fill(palette::with_alpha(tp.surface_1, 215))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 155)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 4.0).max(200.0));
                ui.label(
                    RichText::new("总开关已关闭：细项已自动收起，你原有的各场景声音与音色选择已完整保留；重新打开「启用智能体提示音」即可恢复。")
                        .size(cap_px)
                        .color(tp.text_secondary),
                );
            });
        return;
    }

    ui.add_space(12.0);
    render_events_section(ui, state, svc, elapsed);

    // 仅当至少一个场景选中「读出文字」时才展开音色选择与常用语音库
    if any_scenario_speaks_text(&state.draft) {
        ui.add_space(12.0);
        render_engine_section(ui, state, svc, elapsed);
        ui.add_space(12.0);
        render_library_section(ui, state, svc, elapsed);
    } else {
        ui.add_space(10.0);
        let tp = active_palette();
        let cap_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
        Frame::NONE
            .fill(palette::with_alpha(tp.surface_1, 200))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 140)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 4.0).max(200.0));
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("当前所有场景均为「不响」或「只响一声」，已自动折叠音色与语音合成引擎；在上方任一场景选择「读出文字」即可展开音色设置。")
                            .size(cap_px)
                            .color(tp.text_muted),
                    );
                });
            });
    }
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
    let mut save = false;
    glass_section_box(ui, crate::theme::active_palette().semantic_warn, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(
                ui,
                IconKind::Play,
                crate::theme::active_palette().semantic_warn,
                "提示音与语音播报",
                elapsed,
            );
            let (label, color, pulsing) = stream_status_view(snap);
            status_beacon(ui, &label, color, pulsing, elapsed);
            if state.has_pending_changes() {
                mini_badge(
                    ui,
                    "有未保存的修改",
                    crate::theme::active_palette().semantic_warn,
                );
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("智能体需要你处理、或任务完成时播放提示音。声音可选默认提示音、写入文字做语音播报或使用常用语音；合成可走本机或在线 API，常用的语音存在本地重复使用。")
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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
                    line.push_str(&format!(
                        "；最近一条「{}」，{}",
                        truncate_chars(t, 24),
                        ago_zh(at)
                    ));
                }
                if s.events_stale > 0 {
                    line.push_str(&format!(
                        "；断线期间补回的 {} 条已超过 {} 秒，没有播放",
                        s.events_stale,
                        EVENT_PLAY_WINDOW_MS / 1000
                    ));
                }
                ui.label(RichText::new(line).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                if !matches!(s.status, StreamStatus::Connected { .. }) {
                    if let Some(e) = &s.last_error {
                        ui.label(
                            RichText::new(truncate_chars(e, 180))
                                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                                .color(crate::theme::active_palette().semantic_err),
                        );
                    }
                }
                if let Some(e) = &s.last_play_error {
                    ui.label(
                        RichText::new(format!("最近一次播放失败：{}", truncate_chars(e, 160)))
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(crate::theme::active_palette().semantic_err),
                    );
                } else if let Some(n) = &s.last_play_note {
                    ui.label(RichText::new(n.as_str()).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                }
            }
            None => {
                ui.label(
                    RichText::new("提示音服务未启动（只在主窗口运行时订阅内核事件流）")
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_muted),
                );
            }
        }
        if let Some(e) = &state.config_error {
            ui.label(
                RichText::new(e.as_str())
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(crate::theme::active_palette().semantic_err),
            );
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let reload_label = if state.loading_config {
                "读取中..."
            } else {
                "刷新设置"
            };
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                reload_label,
                crate::theme::active_palette().semantic_info,
                false,
                elapsed,
            )
            .clicked()
            {
                reload = true;
            }
            let connected =
                snap.is_some_and(|s| matches!(s.status, StreamStatus::Connected { .. }));
            if svc.is_some()
                && !connected
                && action_pill_button(
                    ui,
                    Some(IconKind::FederationMesh),
                    "立即重连",
                    crate::theme::active_palette().semantic_warn,
                    false,
                    elapsed,
                )
                .clicked()
            {
                reconnect = true;
            }
            // ★ 开关、音量、播放端都在这一节，「保存设置」却在第三节底部：有改动时这里也给一个，免得改完忘了存
            if state.has_pending_changes() && state.server.is_some() {
                let label = if state.saving {
                    "保存中..."
                } else {
                    "保存设置"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    label,
                    crate::theme::active_palette().semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.saving
                {
                    save = true;
                }
            }
        });

        ui.add_space(10.0);
        let hl_master = state.highlight_target.as_deref() == Some("notify_master");
        let master_frame = if hl_master {
            Frame::NONE
                .fill(palette::mix_color(tp.surface_1, tp.semantic_warn, 0.12, 224))
                .stroke(Stroke::new(1.5_f32, tp.semantic_warn))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(8, 5))
        } else {
            Frame::NONE
        };
        master_frame.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                toggle_pill_switch(
                    ui,
                    &mut state.draft.enabled,
                    "启用智能体提示音",
                    crate::theme::active_palette().semantic_warn,
                );
                if hl_master {
                    mini_badge(ui, "搜索定位", tp.semantic_warn);
                }
                if !state.draft.enabled {
                    ui.label(
                        RichText::new("关闭后内核不会发出任何提示事件")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                    );
                }
            });
        });
        if !state.draft.enabled {
            render_flash(ui, state, FlashArea::Overview, elapsed);
            return;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("音量").size(12.5).color(tp.text_secondary));
            let slider_w = (ui.available_width() - 150.0).clamp(140.0, 320.0);
            let resp = crate::ui_kit::styled_slider(
                ui,
                &mut state.draft.volume,
                0..=100,
                slider_w,
                tp.semantic_warn,
            )
            .on_hover_text("松开鼠标即按该音量试听默认提示音");
            ui.label(crate::ui_kit::bold_text(
                format!("{}%", state.draft.volume),
                12.5,
                tp.text_primary,
            ));
            let (due, now) = volume_preview_step(
                VolumeSliderInput {
                    drag_stopped: resp.drag_stopped(),
                    dragged: resp.dragged(),
                    changed: resp.changed(),
                    pointer_down: resp.is_pointer_button_down_on(),
                },
                state.volume_preview_due,
                elapsed,
            );
            state.volume_preview_due = due;
            preview_volume |= now;
            if mini_chip(
                ui,
                "试听",
                false,
                crate::theme::active_palette().semantic_warn,
            )
            .clicked()
            {
                state.volume_preview_due = None;
                preview_volume = true;
            }
        });
        if let Some(due) = state.volume_preview_due {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f32((due - elapsed).max(0.01)));
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("播放端：")
                    .size(12.5)
                    .color(tp.text_secondary),
            );
            for (val, label) in PLAY_ON_OPTIONS {
                if mini_chip(
                    ui,
                    label,
                    state.draft.play_on == val,
                    crate::theme::active_palette().semantic_warn,
                )
                .clicked()
                {
                    state.draft.play_on = val.to_string();
                }
            }
        });
        ui.label(
            RichText::new(play_on_hint(&state.draft.play_on))
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_muted),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("同类提示冷却")
                    .size(12.5)
                    .color(tp.text_secondary),
            );
            crate::ui_kit::styled_stepper(
                ui,
                &mut state.draft.cooldown_sec,
                COOLDOWN_SEC_RANGE,
                1.0,
                " 秒",
                tp.semantic_warn,
            );
            ui.label(
                RichText::new("同一类提示在冷却时间内只响一次")
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_muted),
            );
        });
        render_flash(ui, state, FlashArea::Overview, elapsed);
    });
    if reload {
        state.request_reload();
    }
    if save {
        state.submit_save(svc, FlashArea::Overview, elapsed);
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
    glass_section_box(ui, crate::theme::active_palette().semantic_info, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(
                ui,
                IconKind::Sparkles,
                crate::theme::active_palette().semantic_info,
                "什么时候提示、提示什么",
                elapsed,
            );
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("需要你处理：智能体向你提问（立即提醒），或回合因到了步数上限、熔断、出错、超时而停下。任务完成：Harness 回合正常结束且用时达到下限。")
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        {
            let NotifySettingsState {
                draft,
                phrases,
                highlight_target,
                ..
            } = &mut *state;
            let fields = draft.kernel_fields;
            for kind in NotifyKind::ALL {
                let is_hl = match (kind, highlight_target.as_deref()) {
                    (NotifyKind::Done, Some("notify_done")) => true,
                    (NotifyKind::Attention, Some("notify_attention")) => true,
                    _ => false,
                };
                let rule = draft.rule_mut(kind);
                if let Some(a) =
                    render_event_rule_card(ui, kind, rule, fields, phrases, is_hl, elapsed)
                {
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
    fields: NotifyKernelFields,
    phrases: &[NotifyPhrase],
    highlighted: bool,
    elapsed: f32,
) -> Option<RuleAction> {
    let tp = active_palette();
    let accent = kind_accent(kind);
    let cap_px = crate::theme::scaled_px(crate::theme::type_scale::CAPTION);
    let mut action = None;
    let choice = ScenarioSoundChoice::from_rule(rule);
    let border_w = if highlighted { 1.6_f32 } else { 1.0_f32 };
    let border_col = if highlighted {
        accent
    } else {
        palette::with_alpha(accent, 110)
    };
    Frame::NONE
        .fill(palette::mix_color(
            tp.bg_input,
            accent,
            if highlighted { 0.11 } else { 0.06 },
            228,
        ))
        .stroke(Stroke::new(border_w, border_col))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // 1. 场景标题 + 清晰三选一（不响 / 只响一声 / 读出文字）
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    15.0,
                    kind_icon(kind),
                    accent,
                    elapsed,
                );
                let title = match kind {
                    NotifyKind::Attention => "需要你处理时",
                    NotifyKind::Done => "任务完成时",
                };
                ui.label(crate::ui_kit::bold_text(title, 14.0, tp.text_primary));
                for opt in ScenarioSoundChoice::ALL {
                    let active = choice == opt;
                    let opt_col = match opt {
                        ScenarioSoundChoice::Silent => tp.text_secondary,
                        ScenarioSoundChoice::ChimeOnly => accent,
                        ScenarioSoundChoice::SpeakText => tp.accent_primary,
                    };
                    if mini_chip(ui, opt.label_zh(), active, opt_col).clicked() {
                        opt.apply_to_rule(rule);
                    }
                }
                if highlighted {
                    mini_badge(ui, "搜索定位", accent);
                }
            });

            // 2. 动态效果说明句（把最短时长写进直白自然句中）
            let cur_choice = ScenarioSoundChoice::from_rule(rule);
            let default_sec = match kind {
                NotifyKind::Done => DEFAULT_DONE_MIN_TURN_SEC,
                NotifyKind::Attention => DEFAULT_ATTENTION_MIN_TURN_SEC,
            };
            let current_sec = rule.min_turn_sec.unwrap_or(default_sec);
            ui.add_space(5.0);
            ui.label(
                RichText::new(format_duration_effect_sentence(
                    kind,
                    cur_choice,
                    current_sec,
                ))
                .size(cap_px)
                .color(if cur_choice == ScenarioSoundChoice::Silent {
                    tp.text_muted
                } else {
                    tp.text_primary
                }),
            );

            if cur_choice != ScenarioSoundChoice::Silent {
                if kind == NotifyKind::Done {
                    ui.add_space(5.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("最短时长：回合至少持续")
                                .size(cap_px)
                                .color(tp.text_secondary),
                        );
                        let mut secs = rule.min_turn_sec.unwrap_or(DEFAULT_DONE_MIN_TURN_SEC);
                        if crate::ui_kit::styled_stepper(
                            ui,
                            &mut secs,
                            MIN_TURN_SEC_RANGE,
                            5.0,
                            " 秒",
                            accent,
                        )
                        .changed()
                        {
                            rule.min_turn_sec = Some(secs);
                        }
                        ui.label(RichText::new("才提示").size(cap_px).color(tp.text_secondary));
                    });
                }
                render_rule_extra_fields(ui, kind, rule, fields);
            }

            // 3. 仅当选中「读出文字」时，展开播报来源（语音播报文字 / 常用语音库）
            if cur_choice == ScenarioSoundChoice::SpeakText {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("朗读方式：")
                            .size(cap_px)
                            .color(tp.text_secondary),
                    );
                    for (mode, label) in [("tts", "语音播报"), ("phrase", "常用语音")] {
                        if mini_chip(ui, label, rule.sound.mode == mode, tp.accent_primary)
                            .clicked()
                        {
                            rule.sound.mode = mode.to_string();
                        }
                    }
                });
                ui.add_space(6.0);
                let mode = rule.sound.mode.clone();
                match mode.as_str() {
                    "tts" => {
                        ui.label(
                            RichText::new("播报文字")
                                .size(cap_px)
                                .color(tp.text_secondary),
                        );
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
                            crate::theme::active_palette().semantic_err
                        } else {
                            tp.text_muted
                        };
                        ui.label(
                            RichText::new(format!("{n} / {MAX_TTS_TEXT_CHARS} 字"))
                                .size(cap_px)
                                .color(col),
                        );
                    }
                    "phrase" => {
                        if phrases.is_empty() {
                            ui.label(
                                RichText::new("常用语音库还是空的，请先在下方「常用语音库」里新增")
                                    .size(cap_px)
                                    .color(crate::theme::active_palette().semantic_warn),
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
                            crate::ui_kit::styled_dropdown(
                                ui,
                                ("notify_phrase_pick", kind.as_str()),
                                &selected_text,
                                300.0,
                                accent,
                                |ui, close| {
                                    for p in phrases {
                                        let label = if p.pinned {
                                            format!("{}（已固定）", p.display_name())
                                        } else {
                                            p.display_name()
                                        };
                                        let is_sel =
                                            rule.sound.phrase_id.as_deref() == Some(p.id.as_str());
                                        if crate::ui_kit::styled_dropdown_option(
                                            ui, &label, is_sel, accent,
                                        )
                                        .clicked()
                                        {
                                            rule.sound.phrase_id = Some(p.id.clone());
                                            *close = true;
                                        }
                                    }
                                },
                            );
                        }
                        if let Some(id) = &rule.sound.phrase_id {
                            if !phrases.is_empty() && !phrases.iter().any(|p| &p.id == id) {
                                ui.label(
                                    RichText::new("所选常用语音已不在库中，请重新选择")
                                        .size(cap_px)
                                        .color(crate::theme::active_palette().semantic_err),
                                );
                            }
                        }
                    }
                    other => {
                        ui.label(
                            RichText::new(format!(
                                "内核返回了未知的提示内容类型「{other}」，选择上面任一项即可改正"
                            ))
                            .size(cap_px)
                            .color(crate::theme::active_palette().semantic_warn),
                        );
                    }
                }
            }

            if cur_choice != ScenarioSoundChoice::Silent {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if action_pill_button(ui, Some(IconKind::Play), "试听", accent, true, elapsed)
                        .clicked()
                    {
                        action = Some(RuleAction::Preview);
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        "发送测试提示",
                        crate::theme::active_palette().semantic_info,
                        false,
                        elapsed,
                    )
                    .on_hover_text(
                        "让内核按已保存的设置发一条「测试提示音」事件，走完整的事件流与播放链路",
                    )
                    .clicked()
                    {
                        action = Some(RuleAction::SendTest);
                    }
                });
            }
        });
    action
}

/// 两类事件各自的新增规则（R2 约定）：「需要你处理」的停下待处理最短时长、「任务完成」是否包括联邦投递。
///
/// ★ 内核读配置时没给这一项（旧内核）：不给控件，只写明旧内核实际怎么做；保存时也不会发这一项。
fn render_rule_extra_fields(
    ui: &mut Ui,
    kind: NotifyKind,
    rule: &mut NotifyEventRule,
    fields: NotifyKernelFields,
) {
    let tp = active_palette();
    match kind {
        NotifyKind::Attention => {
            ui.add_space(4.0);
            if !fields.attention_min_turn {
                ui.label(
                    RichText::new(ATTENTION_MIN_TURN_LEGACY_NOTE)
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_muted),
                );
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("停下待处理时，回合至少持续")
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                let mut secs = rule.min_turn_sec.unwrap_or(DEFAULT_ATTENTION_MIN_TURN_SEC);
                if crate::ui_kit::styled_stepper(
                    ui,
                    &mut secs,
                    MIN_TURN_SEC_RANGE,
                    5.0,
                    " 秒",
                    tp.semantic_warn,
                )
                .on_hover_text("到了步数上限、熔断、出错、超时而停下的回合，用时不到这么久不提醒（人多半还盯着屏幕）")
                .changed()
                {
                    rule.min_turn_sec = Some(secs);
                }
                ui.label(RichText::new("才提醒").size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_secondary));
            });
            ui.label(
                RichText::new("智能体提问总是立即提醒，不受这个时长约束")
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_muted),
            );
        }
        NotifyKind::Done => {
            ui.add_space(4.0);
            if !fields.done_include_federation {
                ui.label(
                    RichText::new(FEDERATION_LEGACY_NOTE)
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_muted),
                );
                return;
            }
            let before = rule
                .include_federation
                .unwrap_or(DEFAULT_DONE_INCLUDE_FEDERATION);
            let mut on = before;
            ui.horizontal_wrapped(|ui| {
                toggle_pill_switch(ui, &mut on, "联邦投递的回合完成时也提示", kind_accent(kind));
            });
            if on != before {
                rule.include_federation = Some(on);
            }
            ui.label(
                RichText::new(
                    "别的智能体投进来的消息触发的回合；这类回合里智能体向你提问时照样提醒",
                )
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_muted),
            );
        }
    }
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
    let mut clear_bb_key_clicked = false;
    let mut refresh_voices_clicked = false;
    let mut preview_now_clicked = false;
    glass_section_box(ui, tp.accent_secondary, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(
                ui,
                IconKind::Layers,
                tp.accent_secondary,
                "语音合成引擎",
                elapsed,
            );
            mini_badge(
                ui,
                engine_label_zh(&state.draft.tts.engine),
                tp.accent_secondary,
            );
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("语音播报和常用语音统一由内核合成并转码播放：支持 BreezeBlue 专属定制声线、免费免 Key 的 Edge 神经语音、本机 SAPI 与 OpenAI/Fish/CosyVoice/GPT-SoVITS/豆包 在线接口（WAV/MP3 全兼容）。")
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("引擎：").size(12.5).color(tp.text_secondary));
            for (val, label) in TTS_ENGINES {
                if mini_chip(
                    ui,
                    label,
                    state.draft.tts.engine == val,
                    tp.accent_secondary,
                )
                .clicked()
                {
                    state.draft.tts.engine = val.to_string();
                }
            }
        });
        ui.add_space(8.0);

        match state.draft.tts.engine.as_str() {
            "breezeblue" => {
                ui.horizontal_wrapped(|ui| {
                    mini_badge(ui, "专属定制声线", tp.accent_primary);
                    ui.label(
                        RichText::new("ElevenLabs 兼容协议 · 返回高保真 MP3 并自动转码播放 · 支持中/英/日多语音色自动分流")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                    );
                });
                ui.add_space(6.0);
                ui.columns(2, |cols| {
                    labeled_input_box(
                        &mut cols[0],
                        "接口地址",
                        &mut state.draft.tts.breezeblue.base_url,
                        "https://api.breeze.blue/v1",
                        false,
                    );
                    labeled_input_box(
                        &mut cols[1],
                        "主音色 Voice ID",
                        &mut state.draft.tts.breezeblue.voice_id,
                        "填写主音色 Voice ID（必填）",
                        false,
                    );
                });
                ui.add_space(6.0);
                ui.columns(2, |cols| {
                    labeled_input_box(
                        &mut cols[0],
                        "英文音色 ID（可选）",
                        &mut state.draft.tts.breezeblue.voice_id_en,
                        "留空则统一使用主音色",
                        false,
                    );
                    labeled_input_box(
                        &mut cols[1],
                        "日文音色 ID（可选）",
                        &mut state.draft.tts.breezeblue.voice_id_ja,
                        "留空则统一使用主音色",
                        false,
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("稳定性：")
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                    let mut stab_pct = (state.draft.tts.breezeblue.stability.clamp(0.0, 1.0)
                        * 100.0)
                        .round() as u32;
                    if crate::ui_kit::styled_slider(
                        ui,
                        &mut stab_pct,
                        0..=100,
                        130.0,
                        tp.accent_primary,
                    )
                    .changed()
                    {
                        state.draft.tts.breezeblue.stability = stab_pct as f32 / 100.0;
                    }
                    ui.label(crate::ui_kit::bold_text(
                        format!("{:.2}", state.draft.tts.breezeblue.stability),
                        12.0,
                        tp.text_primary,
                    ));
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("相似度：")
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                    let mut sim_pct = (state.draft.tts.breezeblue.similarity_boost.clamp(0.0, 1.0)
                        * 100.0)
                        .round() as u32;
                    if crate::ui_kit::styled_slider(
                        ui,
                        &mut sim_pct,
                        0..=100,
                        130.0,
                        tp.accent_secondary,
                    )
                    .changed()
                    {
                        state.draft.tts.breezeblue.similarity_boost = sim_pct as f32 / 100.0;
                    }
                    ui.label(crate::ui_kit::bold_text(
                        format!("{:.2}", state.draft.tts.breezeblue.similarity_boost),
                        12.0,
                        tp.text_primary,
                    ));
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    toggle_pill_switch(
                        ui,
                        &mut state.draft.tts.breezeblue.clean_markdown,
                        "朗读前清洗 Markdown 与网址",
                        tp.accent_primary,
                    );
                });
                ui.add_space(6.0);
                render_key_input(
                    ui,
                    &mut state.breezeblue_key_input,
                    &mut state.show_breezeblue_key,
                    state.draft.tts.breezeblue.has_key,
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if state.draft.tts.breezeblue.has_key {
                        mini_badge(ui, "已保存密钥", tp.semantic_ok);
                        let confirming = state
                            .confirm_clear_bb_key_until
                            .is_some_and(|t| elapsed < t);
                        let label = if confirming {
                            "再点一次确认清除"
                        } else {
                            "清除已存密钥"
                        };
                        if mini_chip(ui, label, confirming, tp.semantic_err).clicked() {
                            if confirming {
                                state.confirm_clear_bb_key_until = None;
                                clear_bb_key_clicked = true;
                            } else {
                                state.confirm_clear_bb_key_until = Some(elapsed + CONFIRM_SECS);
                            }
                        }
                    } else {
                        mini_badge(ui, "尚未保存密钥", tp.semantic_warn);
                    }
                    ui.label(
                        RichText::new("密钥经 DPAPI 加密独立保存，只写不读，永不回显明文。")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_muted),
                    );
                });
                if state.draft.tts.breezeblue.voice_id.trim().is_empty() {
                    ui.label(
                        RichText::new("请先填写主音色 Voice ID 并保存 API 密钥后再试听。")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.semantic_warn),
                    );
                }
            }
            "edge" => {
                ui.horizontal_wrapped(|ui| {
                    mini_badge(ui, "免费免 Key", tp.semantic_ok);
                    ui.label(
                        RichText::new(
                            "零 Python 依赖直连微软 Edge 神经语音，自动解码为高质量 WAV 播放。",
                        )
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_muted),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("语音：").size(12.5).color(tp.text_secondary));
                    let current = state.draft.tts.edge.voice.clone();
                    let selected_text = EDGE_VOICE_PRESETS
                        .iter()
                        .find(|(id, _)| *id == current.as_str())
                        .map(|(_, label)| (*label).to_string())
                        .or_else(|| {
                            state
                                .voices
                                .as_ref()
                                .and_then(|v| v.edge.iter().find(|x| x.name == current))
                                .map(|x| x.label_zh())
                        })
                        .unwrap_or_else(|| current.clone());
                    crate::ui_kit::styled_dropdown(
                        ui,
                        "notify_edge_voice",
                        &selected_text,
                        320.0,
                        tp.accent_secondary,
                        |ui, close| {
                            for (id, label) in EDGE_VOICE_PRESETS {
                                let is_sel = state.draft.tts.edge.voice == id;
                                if crate::ui_kit::styled_dropdown_option(
                                    ui,
                                    label,
                                    is_sel,
                                    tp.accent_secondary,
                                )
                                .clicked()
                                {
                                    state.draft.tts.edge.voice = id.to_string();
                                    *close = true;
                                }
                            }
                            if let Some(v) = &state.voices {
                                for voice in &v.edge {
                                    if EDGE_VOICE_PRESETS
                                        .iter()
                                        .any(|(id, _)| *id == voice.name.as_str())
                                    {
                                        continue;
                                    }
                                    let is_sel = state.draft.tts.edge.voice == voice.name;
                                    if crate::ui_kit::styled_dropdown_option(
                                        ui,
                                        &voice.label_zh(),
                                        is_sel,
                                        tp.accent_secondary,
                                    )
                                    .clicked()
                                    {
                                        state.draft.tts.edge.voice = voice.name.clone();
                                        *close = true;
                                    }
                                }
                            }
                        },
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("语速：").size(12.5).color(tp.text_secondary));
                    crate::ui_kit::styled_slider(
                        ui,
                        &mut state.draft.tts.edge.rate,
                        TTS_RATE_MIN..=TTS_RATE_MAX,
                        180.0,
                        tp.accent_secondary,
                    );
                    ui.label(crate::ui_kit::bold_text(
                        rate_label_zh(state.draft.tts.edge.rate),
                        12.0,
                        tp.text_primary,
                    ));
                    ui.add_space(10.0);
                    ui.label(RichText::new("音调：").size(12.5).color(tp.text_secondary));
                    crate::ui_kit::styled_slider(
                        ui,
                        &mut state.draft.tts.edge.pitch,
                        TTS_PITCH_MIN..=TTS_PITCH_MAX,
                        160.0,
                        tp.accent_primary,
                    );
                    ui.label(crate::ui_kit::bold_text(
                        pitch_label_zh(state.draft.tts.edge.pitch),
                        12.0,
                        tp.text_primary,
                    ));
                });
            }
            "api" => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("快捷模板：")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.text_secondary),
                    );
                    for preset in API_PROVIDER_PRESETS {
                        let active = state.draft.tts.api.provider == preset.id;
                        if mini_chip(ui, preset.label, active, tp.accent_primary).clicked() {
                            state.draft.tts.api.provider = preset.id.to_string();
                            state.draft.tts.api.base_url = preset.base_url.to_string();
                            state.draft.tts.api.model = preset.model.to_string();
                            state.draft.tts.api.voice = preset.voice.to_string();
                            state.draft.tts.api.format = preset.format.to_string();
                        }
                    }
                });
                ui.add_space(6.0);
                ui.columns(2, |cols| {
                    labeled_input_box(
                        &mut cols[0],
                        "接口地址",
                        &mut state.draft.tts.api.base_url,
                        "https://api.openai.com/v1（填到 /v1 或完整端点均可）",
                        false,
                    );
                    labeled_input_box(
                        &mut cols[1],
                        "模型",
                        &mut state.draft.tts.api.model,
                        "例如 tts-1 / s1 / cosyvoice-sft",
                        false,
                    );
                });
                ui.label(RichText::new(API_URL_NOTE).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                if api_endpoint_unsaved(state) {
                    ui.label(
                        RichText::new(API_PREVIEW_USES_SAVED_NOTE)
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.semantic_warn),
                    );
                }
                ui.add_space(6.0);
                ui.columns(2, |cols| {
                    labeled_input_box(
                        &mut cols[0],
                        "音色",
                        &mut state.draft.tts.api.voice,
                        "例如 alloy / 中文女 / reference_id",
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
                    ui.label(
                        RichText::new("音频格式：")
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                    for (val, label) in API_FORMAT_OPTIONS {
                        if mini_chip(
                            ui,
                            label,
                            state.draft.tts.api.format == val,
                            tp.accent_secondary,
                        )
                        .clicked()
                        {
                            state.draft.tts.api.format = val.to_string();
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if state.draft.tts.api.has_key {
                        mini_badge(ui, "已保存密钥", tp.semantic_ok);
                        let confirming = state.confirm_clear_key_until.is_some_and(|t| elapsed < t);
                        let label = if confirming {
                            "再点一次确认清除"
                        } else {
                            "清除已存密钥"
                        };
                        if mini_chip(ui, label, confirming, tp.semantic_err).clicked() {
                            if confirming {
                                state.confirm_clear_key_until = None;
                                clear_key_clicked = true;
                            } else {
                                state.confirm_clear_key_until = Some(elapsed + CONFIRM_SECS);
                            }
                        }
                    } else {
                        mini_badge(ui, "尚未保存密钥", tp.semantic_warn);
                    }
                    ui.label(
                        RichText::new(
                            "密钥只写不读：保存后由内核加密存放，界面和接口都不会回显明文。",
                        )
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_muted),
                    );
                });
                if state.draft.tts.api.key_source == "env" {
                    ui.label(
                        RichText::new(KEY_FROM_ENV_NOTE)
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.semantic_warn),
                    );
                }
                let uses_tts = NotifyKind::ALL
                    .iter()
                    .any(|k| state.draft.rule(*k).sound.mode == "tts");
                if uses_tts && state.draft.tts.api.base_url.trim().is_empty() {
                    ui.label(
                        RichText::new("使用在线 API 播报时请填写接口地址")
                            .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                            .color(tp.semantic_warn),
                    );
                }
            }
            _ => {
                let available = state.voices.as_ref().is_some_and(|v| v.available);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("语音：").size(12.5).color(tp.text_secondary));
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
                        crate::ui_kit::styled_dropdown(
                            ui,
                            "notify_local_voice",
                            &selected_text,
                            300.0,
                            tp.accent_primary,
                            |ui, close| {
                                let is_def = state.draft.tts.local.voice.is_empty();
                                if crate::ui_kit::styled_dropdown_option(
                                    ui,
                                    "系统默认语音",
                                    is_def,
                                    tp.accent_primary,
                                )
                                .clicked()
                                {
                                    state.draft.tts.local.voice.clear();
                                    *close = true;
                                }
                                if let Some(v) = &state.voices {
                                    for voice in &v.local {
                                        let is_sel = state.draft.tts.local.voice == voice.name;
                                        if crate::ui_kit::styled_dropdown_option(
                                            ui,
                                            &voice.label_zh(),
                                            is_sel,
                                            tp.accent_primary,
                                        )
                                        .clicked()
                                        {
                                            state.draft.tts.local.voice = voice.name.clone();
                                            *close = true;
                                        }
                                    }
                                }
                            },
                        );
                    });
                    if mini_chip(ui, "刷新音色", false, tp.semantic_info).clicked() {
                        refresh_voices_clicked = true;
                    }
                });
                if let Some(e) = &state.voices_error {
                    ui.label(RichText::new(e.as_str()).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.semantic_err));
                } else if state.voices.is_some() && !available {
                    let mut msg =
                        "本机语音合成不可用（只在 Windows 上提供），可以改用 Edge 神经语音、BreezeBlue 或在线 API。".to_string();
                    if let Some(why) = state.voices.as_ref().and_then(|v| v.error.as_deref()) {
                        msg.push_str(&format!("原因：{}", truncate_chars(why, 120)));
                    }
                    ui.label(RichText::new(msg).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.semantic_warn));
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("语速：").size(12.5).color(tp.text_secondary));
                    crate::ui_kit::styled_slider(
                        ui,
                        &mut state.draft.tts.local.rate,
                        TTS_RATE_MIN..=TTS_RATE_MAX,
                        180.0,
                        tp.accent_primary,
                    );
                    ui.label(crate::ui_kit::bold_text(
                        rate_label_zh(state.draft.tts.local.rate),
                        12.0,
                        tp.text_primary,
                    ));
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("合成音量：")
                            .size(12.5)
                            .color(tp.text_secondary),
                    );
                    crate::ui_kit::styled_slider(
                        ui,
                        &mut state.draft.tts.local.volume,
                        0..=100,
                        140.0,
                        tp.semantic_warn,
                    );
                    ui.label(crate::ui_kit::bold_text(
                        format!("{}%", state.draft.tts.local.volume),
                        12.0,
                        tp.text_primary,
                    ));
                });
            }
        }

        // ── 一键立即试听区（直接试听当前所选引擎与草稿参数） ──
        ui.add_space(10.0);
        Frame::NONE
            .fill(palette::mix_color(
                tp.bg_input,
                tp.accent_primary,
                0.06,
                226,
            ))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.accent_primary, 100),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("试听文本")
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 122.0).max(160.0);
                    ui.allocate_ui(vec2(input_w, 30.0), |ui| {
                        input_frame(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.preview_text)
                                    .frame(false)
                                    .char_limit(MAX_TTS_TEXT_CHARS)
                                    .hint_text(DEFAULT_PREVIEW_TEXT)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    });
                    let busy = state.previewing.is_some() && state.preview_area == FlashArea::Save;
                    let btn_label = if busy { "合成中..." } else { "立即试听" };
                    if action_pill_button(
                        ui,
                        Some(IconKind::Play),
                        btn_label,
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .clicked()
                        && !busy
                    {
                        preview_now_clicked = true;
                    }
                });
            });

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("合成缓存上限（不含已固定的常用语音）：")
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            // ★ 范围与内核校验一致（条数 1–10000、大小 1–2048 MB），超出的值保存时会被 400 拒绝
            crate::ui_kit::styled_stepper(
                ui,
                &mut state.draft.cache.max_entries,
                CACHE_MAX_ENTRIES_RANGE,
                50.0,
                " 条",
                tp.accent_secondary,
            );
            crate::ui_kit::styled_stepper(
                ui,
                &mut state.draft.cache.max_mb,
                CACHE_MAX_MB_RANGE,
                16.0,
                " MB",
                tp.accent_secondary,
            );
        });

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let pending = state.has_pending_changes();
            let save_label = if state.saving {
                "保存中..."
            } else {
                "保存设置"
            };
            if action_pill_button(
                ui,
                Some(IconKind::Check),
                save_label,
                tp.semantic_ok,
                pending,
                elapsed,
            )
            .clicked()
                && !state.saving
            {
                save_clicked = true;
            }
            if action_pill_button(
                ui,
                Some(IconKind::Close),
                "放弃修改",
                tp.seal_red,
                false,
                elapsed,
            )
            .clicked()
            {
                revert_clicked = true;
            }
            let (txt, col) = if state.server.is_none() {
                ("还没有读到内核中的设置", tp.text_muted)
            } else if pending {
                ("有未保存的修改", tp.semantic_warn)
            } else {
                ("已与内核同步", tp.semantic_ok)
            };
            ui.label(RichText::new(txt).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(col));
        });
        render_flash(ui, state, FlashArea::Save, elapsed);
    });
    if refresh_voices_clicked {
        if let Some(svc) = svc {
            svc.send(NotifyCommand::RefreshVoices);
        }
    }
    if preview_now_clicked {
        state.preview_engine_draft(svc, elapsed);
    }
    if save_clicked {
        state.submit_save(svc, FlashArea::Save, elapsed);
    }
    if revert_clicked {
        state.revert();
    }
    if clear_key_clicked {
        state.clear_saved_key(svc, elapsed);
    }
    if clear_bb_key_clicked {
        state.clear_saved_breezeblue_key(svc, elapsed);
    }
}

/// 接口地址或模型改了还没保存：内核合成时只认已保存的这两项（试听请求里带不上）。
pub(crate) fn api_endpoint_unsaved(state: &NotifySettingsState) -> bool {
    state.server.as_ref().is_some_and(|s| {
        s.tts.api.base_url.trim() != state.draft.tts.api.base_url.trim()
            || s.tts.api.model.trim() != state.draft.tts.api.model.trim()
    })
}

fn render_key_input(ui: &mut Ui, key_input: &mut String, show_key: &mut bool, has_key: bool) {
    let tp = active_palette();
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("密钥（只写不读）")
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            let label = if *show_key { "隐藏" } else { "显示" };
            if mini_chip(
                ui,
                label,
                *show_key,
                crate::theme::active_palette().semantic_warn,
            )
            .clicked()
            {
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
    glass_section_box(ui, crate::theme::active_palette().accent_highlight, |ui| {
        ui.horizontal_wrapped(|ui| {
            section_title(
                ui,
                IconKind::InkLedger,
                crate::theme::active_palette().accent_highlight,
                "常用语音库",
                elapsed,
            );
            mini_badge(
                ui,
                &format!("{} 条", state.phrases.len()),
                crate::theme::active_palette().accent_highlight,
            );
            let pinned = state.phrases.iter().filter(|p| p.pinned).count();
            if pinned > 0 {
                mini_badge(
                    ui,
                    &format!("已固定 {pinned} 条"),
                    crate::theme::active_palette().semantic_ok,
                );
            }
            if mini_chip(
                ui,
                "刷新列表",
                false,
                crate::theme::active_palette().accent_highlight,
            )
            .clicked()
            {
                refresh_clicked = true;
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("合成过的语音存在本机，重复使用时不再合成；固定的条目永不被缓存淘汰。新增时使用上方当前选择的引擎、音色与语速。")
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("新增常用语音")
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(tp.text_secondary),
        );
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
            ui.allocate_ui(
                vec2((ui.available_width() - 160.0).clamp(160.0, 360.0), 46.0),
                |ui| {
                    labeled_input_box(
                        ui,
                        "名称（可选）",
                        &mut state.new_phrase_name,
                        "例如：确认提醒",
                        false,
                    );
                },
            );
            ui.vertical(|ui| {
                ui.add_space(17.0);
                let label = if state.adding_phrase {
                    "合成中..."
                } else {
                    "合成并加入"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    label,
                    crate::theme::active_palette().accent_highlight,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.adding_phrase
                {
                    add_clicked = true;
                }
            });
        });
        ui.add_space(10.0);
        if let Some(e) = &state.phrases_error {
            ui.label(
                RichText::new(e.as_str())
                    .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                    .color(crate::theme::active_palette().semantic_err),
            );
        }
        if state.phrases.is_empty() {
            let hint = if state.phrases_loaded {
                "还没有常用语音。输入文字后点「合成并加入」。"
            } else {
                "正在读取常用语音库..."
            };
            ui.label(RichText::new(hint).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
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
        crate::theme::active_palette().semantic_ok
    } else {
        crate::theme::active_palette().accent_highlight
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
                    ui.label(crate::ui_kit::bold_text(
                        p.display_name(),
                        12.5,
                        tp.text_primary,
                    ));
                    if p.pinned {
                        mini_badge(ui, "已固定", crate::theme::active_palette().semantic_ok);
                    }
                    let mut meta = engine_label_zh(&p.engine).to_string();
                    if !p.voice.trim().is_empty() {
                        meta.push_str(&format!(" · {}", p.voice.trim()));
                    }
                    if !meta.is_empty() {
                        mini_badge(ui, &meta, crate::theme::active_palette().accent_secondary);
                    }
                    if p.duration_ms > 0 {
                        mini_badge(
                            ui,
                            &format!("{:.1} 秒", p.duration_ms as f64 / 1000.0),
                            crate::theme::active_palette().semantic_info,
                        );
                    }
                    let mut usage = format!("使用 {} 次", p.uses);
                    if let Some(t) = p.last_used_at_ms {
                        usage.push_str(&format!(" · 最近 {}", relative_time_zh(t, now_ms)));
                    }
                    ui.label(RichText::new(usage).size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                }
            });
            if !p.text.trim().is_empty() {
                ui.label(
                    RichText::new(truncate_chars(p.text.trim(), 80))
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            }
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                if mini_chip(ui, "播放", false, accent).clicked() {
                    actions.push(PhraseAction::Play {
                        id: p.id.clone(),
                        url: p.audio_url(),
                        label: format!("常用语音「{}」", p.display_name()),
                    });
                }
                let pin_label = if p.pinned { "取消固定" } else { "固定" };
                if mini_chip(
                    ui,
                    pin_label,
                    p.pinned,
                    crate::theme::active_palette().semantic_ok,
                )
                .clicked()
                    && !busy
                {
                    actions.push(PhraseAction::TogglePin {
                        id: p.id.clone(),
                        pinned: !p.pinned,
                    });
                }
                if !renaming
                    && mini_chip(
                        ui,
                        "改名",
                        false,
                        crate::theme::active_palette().semantic_info,
                    )
                    .clicked()
                    && !busy
                {
                    actions.push(PhraseAction::StartRename {
                        id: p.id.clone(),
                        name: p.name.clone(),
                    });
                }
                if mini_chip(
                    ui,
                    "用于需要处理时",
                    false,
                    crate::theme::active_palette().semantic_warn,
                )
                .clicked()
                {
                    actions.push(PhraseAction::UseFor(NotifyKind::Attention, p.id.clone()));
                }
                if mini_chip(
                    ui,
                    "用于任务完成时",
                    false,
                    crate::theme::active_palette().semantic_ok,
                )
                .clicked()
                {
                    actions.push(PhraseAction::UseFor(NotifyKind::Done, p.id.clone()));
                }
                let confirming =
                    confirm_delete.is_some_and(|(id, until)| *id == p.id && elapsed < *until);
                let del_label = if confirming {
                    "再点一次确认删除"
                } else {
                    "删除"
                };
                if mini_chip(
                    ui,
                    del_label,
                    confirming,
                    crate::theme::active_palette().semantic_err,
                )
                .clicked()
                    && !busy
                {
                    actions.push(if confirming {
                        PhraseAction::ConfirmDelete(p.id.clone())
                    } else {
                        PhraseAction::AskDelete(p.id.clone())
                    });
                }
                if busy {
                    ui.label(RichText::new("处理中...").size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION)).color(tp.text_muted));
                }
            });
        });
}

// ── 渲染：右下角提示 ──────────────────────────────────────────────────────────

/// 每帧调用：在界面右下角显示提示事件（不拦截点击，鼠标移上去会淡出，几秒后自动消失）。
///
/// ★ 要在本帧所有面板（顶栏、底栏、右侧 Powertools 概览侧栏等）都布局完之后调用：
///   提示只摆在面板之外剩下的区域（`ctx.available_rect()`）的右下角，不压在侧栏、状态栏上。
pub fn render_notify_toasts(ctx: &egui::Context) {
    render_toasts_with(ctx, super::service());
}

/// 提示条可以摆放的区域：面板之外剩下的区域；太窄（例如窗口被拖得很小）时退回整个窗口。
pub(crate) fn toast_bounds(screen: egui::Rect, available: egui::Rect) -> egui::Rect {
    let usable = available.is_finite()
        && available.is_positive()
        && screen.contains_rect(available.shrink(0.5))
        && available.width() >= TOAST_MIN_WIDTH + 2.0 * TOAST_MARGIN
        && available.height() >= 80.0;
    if usable {
        available
    } else {
        screen
    }
}

/// 角落提示所在的区域 id。
pub(crate) fn toast_area_id() -> Id {
    Id::new("agentsoul_notify_toasts")
}

/// 这一帧角落提示要不要淡出让路。
///
/// ★ 提示不拦截点击；鼠标移到上面时淡到很低的不透明度，不挡住下面的内容。
///   鼠标停在别的浮层上（例如细栏悬停浮出的概览卡片、仪表盘浮窗），而那个浮层和提示叠在一起时也一样淡出：
///   提示画在最上层，不让开的话会盖住人正在看的那张卡片的下半截。
pub(crate) fn toasts_yield_now(ctx: &egui::Context) -> bool {
    let area_id = toast_area_id();
    let pointer = ctx.pointer_hover_pos();
    let hovered_overlay = pointer
        .and_then(|p| ctx.layer_id_at(p))
        .filter(|l| l.order != Order::Background && l.id != area_id)
        .and_then(|l| ctx.memory(|m| m.area_rect(l.id)));
    toasts_should_yield(
        pointer,
        ctx.memory(|m| m.area_rect(area_id)),
        hovered_overlay,
    )
}

/// 提示该不该淡出让路：鼠标在提示上，或鼠标所在的别的浮层与提示有重叠。
pub(crate) fn toasts_should_yield(
    pointer: Option<egui::Pos2>,
    toasts: Option<egui::Rect>,
    hovered_overlay: Option<egui::Rect>,
) -> bool {
    let (Some(p), Some(t)) = (pointer, toasts) else {
        return false;
    };
    t.contains(p) || hovered_overlay.is_some_and(|o| o.intersects(t))
}

const TOAST_MARGIN: f32 = 14.0;
const TOAST_MIN_WIDTH: f32 = 200.0;
const TOAST_MAX_WIDTH: f32 = 320.0;

pub(crate) fn render_toasts_with(ctx: &egui::Context, svc: Option<&NotifyService>) {
    let Some(svc) = svc else {
        return;
    };
    let now = Instant::now();
    let toasts = svc.take_visible_toasts(now);
    if toasts.is_empty() {
        return;
    }
    let area_id = toast_area_id();
    let bounds = toast_bounds(ctx.screen_rect(), ctx.available_rect());
    let width = (bounds.width() - 2.0 * TOAST_MARGIN).clamp(TOAST_MIN_WIDTH, TOAST_MAX_WIDTH);
    let hover_factor = if toasts_yield_now(ctx) { 0.2 } else { 1.0 };
    let anim_time = ctx.input(|i| i.time) as f32;
    let ttl = TOAST_TTL.as_secs_f32();
    egui::Area::new(area_id)
        .order(Order::Tooltip)
        .constrain_to(bounds)
        .anchor(Align2::RIGHT_BOTTOM, vec2(-TOAST_MARGIN, -TOAST_MARGIN))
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
    let toast_repaint_ms = if crate::theme::is_low_power_lite_mode()
        || crate::theme::active_motion_mode() == crate::theme::MotionMode::Off
    {
        250
    } else {
        40
    };
    ctx.request_repaint_after(Duration::from_millis(toast_repaint_ms));
}

fn paint_toast_card(ui: &mut Ui, t: &NotifyToast, width: f32, progress: f32, anim_time: f32) {
    let tp = active_palette();
    let (accent, icon) = match t.kind {
        Some(NotifyKind::Attention) => {
            (crate::theme::active_palette().semantic_warn, IconKind::Warn)
        }
        Some(NotifyKind::Done) => (crate::theme::active_palette().semantic_ok, IconKind::Check),
        None => (
            crate::theme::active_palette().semantic_info,
            IconKind::Sparkles,
        ),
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
                ui.label(crate::ui_kit::bold_text(
                    truncate_chars(&t.title, 40),
                    12.5,
                    tp.text_primary,
                ));
            });
            if !t.text.is_empty() {
                ui.label(
                    RichText::new(truncate_chars(&t.text, 90))
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            }
            if t.fallback {
                ui.label(
                    RichText::new(fallback_note(t.fallback_reason.as_deref()))
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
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

/// 回退提示：内核给了原因就带上（例如常用语音被删、合成超时），没给时用通用说法。
///
/// ★ 回退不一定是「语音合成失败」：选的常用语音被删了也会回退，所以不能写死成合成失败。
pub(crate) fn fallback_note(reason: Option<&str>) -> String {
    match reason.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => format!("已改用默认提示音：{}", truncate_chars(r, 60)),
        None => "设定的提示内容暂时用不了，已改用默认提示音".to_string(),
    }
}

// ── 小工具 ────────────────────────────────────────────────────────────────────

fn section_title(ui: &mut Ui, icon: IconKind, color: Color32, title: &str, elapsed: f32) {
    let tp = active_palette();
    let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    paint_icon(ui.painter(), ir.center(), 16.5, icon, color, elapsed);
    ui.label(crate::ui_kit::bold_text(title, 14.0, tp.text_primary));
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

/// 这一节有没有在等后台结果（试听要现场合成时可能要几秒）；返回要显示的说明。
pub(crate) fn busy_note(state: &NotifySettingsState, area: FlashArea) -> Option<String> {
    if let Some(label) = state
        .previewing
        .as_deref()
        .filter(|_| state.preview_area == area)
    {
        return Some(format!("正在准备试听：{}...", truncate_chars(label, 40)));
    }
    if area == FlashArea::Events {
        if let Some(kind) = state.testing {
            return Some(format!(
                "正在请求内核发送「{}」测试提示...",
                kind.label_zh()
            ));
        }
    }
    None
}

fn render_flash(ui: &mut Ui, state: &NotifySettingsState, area: FlashArea, elapsed: f32) {
    if let Some(note) = busy_note(state, area) {
        ui.add_space(6.0);
        ui.label(
            RichText::new(note)
                .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                .color(active_palette().text_muted),
        );
    }
    let Some(f) = &state.flash else {
        return;
    };
    if f.area != area || elapsed > f.until {
        return;
    }
    let tp = active_palette();
    let col = if f.ok {
        tp.semantic_ok
    } else {
        tp.semantic_err
    };
    ui.add_space(8.0);
    Frame::NONE
        .fill(palette::mix_color(tp.surface_2, col, 0.12, 228))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 150)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                let icon = if f.ok {
                    IconKind::Check
                } else {
                    IconKind::Error
                };
                paint_icon(ui.painter(), ir.center(), 12.5, icon, col, elapsed);
                ui.label(
                    RichText::new(f.text.as_str())
                        .size(crate::theme::scaled_px(crate::theme::type_scale::CAPTION))
                        .color(tp.text_primary),
                );
            });
        });
}

fn stream_status_view(snap: Option<&NotifyStatusSnapshot>) -> (String, Color32, bool) {
    let tp = active_palette();
    match snap.map(|s| &s.status) {
        None => ("提示音服务未启动".to_string(), tp.text_muted, false),
        Some(StreamStatus::Starting) | Some(StreamStatus::Connecting) => {
            ("正在连接事件流".to_string(), tp.semantic_info, true)
        }
        Some(StreamStatus::Connected { .. }) => ("事件流已连接".to_string(), tp.semantic_ok, true),
        Some(StreamStatus::Waiting { retry_at, polling }) => {
            let secs = retry_at.saturating_duration_since(Instant::now()).as_secs();
            if *polling {
                (
                    format!("轮询兜底中，{secs} 秒后重连事件流"),
                    tp.semantic_warn,
                    false,
                )
            } else {
                (
                    format!("事件流已断开，{secs} 秒后重连"),
                    tp.semantic_warn,
                    false,
                )
            }
        }
        Some(StreamStatus::Unsupported) => {
            ("内核未提供提示音接口".to_string(), tp.semantic_err, false)
        }
        Some(StreamStatus::AuthFailed) => (
            "内核鉴权未通过，请检查令牌".to_string(),
            tp.semantic_err,
            false,
        ),
        Some(StreamStatus::Stopped) => ("提示音服务已停止".to_string(), tp.text_muted, false),
    }
}

fn play_on_hint(play_on: &str) -> String {
    match play_on {
        "auto" => {
            "自动：原生桌面端在线（连着事件流，或正在轮询兜底）时只由原生端播放，否则由网页端播放"
                .to_string()
        }
        "native" => "只在原生桌面端播放".to_string(),
        "web" => "只在网页端播放，原生桌面端不提示".to_string(),
        "both" => "原生桌面端和网页端都播放".to_string(),
        other => format!("内核返回了未知的播放端「{other}」，选择上面任一项即可改正"),
    }
}

fn engine_label_zh(engine: &str) -> &str {
    match engine.trim() {
        "breezeblue" => "BreezeBlue",
        "edge" => "Edge 神经语音",
        "local" => "本机语音合成",
        "api" => "在线 API",
        other => other,
    }
}

fn pitch_label_zh(pitch: i32) -> String {
    match pitch {
        0 => "0 Hz".to_string(),
        p if p > 0 => format!("+{p} Hz"),
        p => format!("{p} Hz"),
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
        NotifyKind::Attention => crate::theme::active_palette().semantic_warn,
        NotifyKind::Done => crate::theme::active_palette().semantic_ok,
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

#[cfg(test)]
mod v45_notify_ux_tests {
    use super::*;

    #[test]
    fn scenario_three_way_choice_and_engine_disclosure_work() {
        let mut cfg = NotifyConfig::default();
        // 默认是 chime，未开启「读出文字」时不展开音色/合成引擎
        cfg.enabled = true;
        ScenarioSoundChoice::ChimeOnly.apply_to_rule(cfg.rule_mut(NotifyKind::Done));
        ScenarioSoundChoice::ChimeOnly.apply_to_rule(cfg.rule_mut(NotifyKind::Attention));
        assert!(!any_scenario_speaks_text(&cfg));

        // 任一场景切为「读出文字」后立即展开音色设置
        ScenarioSoundChoice::SpeakText.apply_to_rule(cfg.rule_mut(NotifyKind::Done));
        assert_eq!(
            ScenarioSoundChoice::from_rule(cfg.rule(NotifyKind::Done)),
            ScenarioSoundChoice::SpeakText
        );
        assert!(any_scenario_speaks_text(&cfg));

        // 切回「不响」保留 sound.mode 仅关闭 enabled
        ScenarioSoundChoice::Silent.apply_to_rule(cfg.rule_mut(NotifyKind::Done));
        assert!(!cfg.rule(NotifyKind::Done).enabled);
        assert_eq!(cfg.rule(NotifyKind::Done).sound.mode, "tts");
        assert!(!any_scenario_speaks_text(&cfg));

        // 关闭总开关收起细项但保留原选择
        ScenarioSoundChoice::SpeakText.apply_to_rule(cfg.rule_mut(NotifyKind::Done));
        cfg.enabled = false;
        assert!(!any_scenario_speaks_text(&cfg));
        assert!(cfg.rule(NotifyKind::Done).enabled);
        assert_eq!(cfg.rule(NotifyKind::Done).sound.mode, "tts");
    }

    #[test]
    fn duration_effect_sentence_updates_dynamically() {
        let s30 = format_duration_effect_sentence(
            NotifyKind::Done,
            ScenarioSoundChoice::ChimeOnly,
            30,
        );
        assert_eq!(s30, "大于或等于 30 秒的任务完成时响一声，短任务不打扰。");

        let s_tts = format_duration_effect_sentence(
            NotifyKind::Done,
            ScenarioSoundChoice::SpeakText,
            15,
        );
        assert_eq!(s_tts, "大于或等于 15 秒的任务完成时读出文字，短任务不打扰。");
    }
}
