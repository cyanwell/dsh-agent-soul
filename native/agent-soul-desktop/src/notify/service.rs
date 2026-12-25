//! 提示音后台服务：独立线程 + 单线程 tokio 运行时，界面线程只发命令、收结果，从不阻塞。
//!
//! - 事件流：`GET /api/notify/stream?client=native`（SSE）。断线按指数退避重连；
//!   退避等待期间轮询 `/api/notify/recent?after=<seq>` 兜底；每次连上后补一次轮询，补齐断线期间漏掉的事件。
//!   轮询一律带 `client=native`：内核据此把只轮询、没连上事件流的原生端也算作在线（`playOn=auto` 时才会路由给本端）。
//! - 只处理 `sink` 为 `native` 或 `all` 的事件：推一条界面角落提示，并把 `audio.url` 交给播放队列。
//! - 播放队列串行执行：取音频（内存缓存）→ 规整 WAV、按事件音量缩放 → 系统播放。
//!   事件提示音依次放、不互相掐断（见 [`PlayQueue`]）；设置页试听立即打断当前声音。
//! - 设置页的读写、试听、常用语音库操作也在这里异步执行，结果经通道回到界面线程。

use super::models::{
    audio_path_for_id, parse_phrase_list, parse_recent, resolve_audio_path, valid_audio_id,
    IonAudioCue, IonAudioGate, IonAudioSkipReason, IonUiAudioConfig, NotifyConfig, NotifyEvent,
    NotifyKind, NotifyPhrase, NotifyTtsResult, NotifyVoices, DEFAULT_VOLUME,
};
use super::player::{AudioCache, PlaybackBackend};
use super::sse::{is_notify_event_type, SseItem, SseParser};
use super::wav::{parse_wav, prepare_wav_for_playback, volume_to_gain, MAX_WAV_BYTES};
use crate::api::{http_request, ApiClientConfig};
use crate::config::validate_target_url;
use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Notify};
use url::Url;

pub const STREAM_PATH: &str = "/api/notify/stream?client=native";

/// 轮询兜底的地址。
///
/// ★ 必须带 `client=native`：内核只把「连着事件流」或「20 秒内带 client=native 轮询过」的原生端算作在线，
///   不带的话事件流断开期间 `playOn=auto` 的事件会路由给网页端（`sink=web`），本端轮询到了也不该响。
/// ★ 事件流本身不带 `after=`：每次连上后都会补一次轮询（覆盖面比内核的 60 秒补发窗口更大），两条来源按 `(seq, ts)` 去重。
pub(crate) fn recent_poll_path(after: Option<u64>) -> String {
    format!(
        "/api/notify/recent?client=native&after={}",
        after.unwrap_or(0)
    )
}

/// 事件的播放窗口：事件发出（`ts`）超过 30 秒还没放出来就不再放、不再弹提示（与网页端播放器一致）。
pub const EVENT_PLAY_WINDOW_MS: i64 = 30_000;

/// 退出时最多等后台线程这么久，免得一条卡住的请求拖住窗口关闭。
const SHUTDOWN_JOIN_MAX: Duration = Duration::from_millis(1500);
/// 角落提示显示时长。
pub const TOAST_TTL: Duration = Duration::from_secs(6);
/// 同时显示的提示条数上限。
pub const TOAST_MAX_VISIBLE: usize = 3;
/// 窗口最小化等原因一直没能显示的提示，超过这个时间就不再补显示。
const TOAST_MAX_PENDING: Duration = Duration::from_secs(90);
const T_API: Duration = Duration::from_secs(8);
/// 合成类请求（TTS、新增常用语音）可能要现场合成，给足时间。
const T_SYNTH: Duration = Duration::from_secs(60);
const MAX_ERROR_BODY: usize = 64 * 1024;

/// 可调参数（单元测试用更短的间隔）。
#[derive(Debug, Clone)]
pub struct NotifyOptions {
    pub backoff_base: Duration,
    pub backoff_max: Duration,
    /// 内核不支持事件流（404）或拒绝令牌（401 / 403）时的重试间隔。
    pub unsupported_retry: Duration,
    pub poll_interval: Duration,
    pub connect_timeout: Duration,
    pub idle_timeout: Duration,
    /// 连接保持超过这个时长再断开，退避从头算起。
    pub healthy_after: Duration,
    pub audio_timeout: Duration,
    /// 事件的播放窗口（毫秒，从事件的 `ts` 算起）：轮询补到的事件超过这个时长就只记数，不播放也不弹提示；
    /// 排队等着放的事件提示音过了这个时刻也不再补放。与网页端播放器一致（30 秒）。
    pub stale_after_ms: i64,
    pub cache_max_entries: usize,
    pub cache_max_bytes: usize,
    /// 两条事件提示音之间留的空隙。
    pub play_gap: Duration,
    /// 当前声音最多「护住」这么久：更长的语音播报放到这里后，下一条事件提示音可以打断它。
    pub play_hold_max: Duration,
    /// 事件提示音排队超过这个时长就不再补放（提示条照常显示）。
    pub event_play_max_wait: Duration,
    /// 事件提示音最多积压的条数，多出来的丢掉最旧的。
    pub event_backlog_max: usize,
}

impl Default for NotifyOptions {
    fn default() -> Self {
        Self {
            backoff_base: Duration::from_secs(1),
            backoff_max: Duration::from_secs(15),
            unsupported_retry: Duration::from_secs(60),
            poll_interval: Duration::from_secs(3),
            connect_timeout: Duration::from_secs(8),
            // ★ 内核每 15 秒发一次 `: ping`，连续 45 秒什么都收不到就当连接已死，主动重连
            idle_timeout: Duration::from_secs(45),
            healthy_after: Duration::from_secs(20),
            audio_timeout: Duration::from_secs(20),
            stale_after_ms: EVENT_PLAY_WINDOW_MS,
            cache_max_entries: 64,
            cache_max_bytes: 24 * 1024 * 1024,
            play_gap: Duration::from_millis(250),
            play_hold_max: Duration::from_secs(12),
            event_play_max_wait: Duration::from_secs(30),
            event_backlog_max: 3,
        }
    }
}

/// 界面线程发给后台服务的请求。
///
/// ★ 不派生 Debug：`SaveConfig` 可能带着刚输入的 API 密钥，避免被意外打印。
#[allow(dead_code)]
#[derive(Clone)]
pub enum NotifyCommand {
    FetchConfig,
    /// 部分更新（只含改动字段，可带 `tts.api.key` 或 `tts.breezeblue.key`）。
    SaveConfig(Value),
    FetchVoices,
    RefreshVoices,
    FetchPhrases,
    /// `engine` / `voice` / `rate` 为 `None` 时不发、由内核用已保存的配置；
    /// `voice` 为 `Some("")` 时照发空串（本机引擎的「系统默认语音」）。
    AddPhrase {
        text: String,
        name: Option<String>,
        engine: Option<String>,
        voice: Option<String>,
        rate: Option<i32>,
    },
    /// 携带多引擎草稿扩展参数的新增常用语音。
    AddPhraseEx {
        text: String,
        name: Option<String>,
        engine: Option<String>,
        voice: Option<String>,
        rate: Option<i32>,
        extra: Map<String, Value>,
    },
    UpdatePhrase {
        id: String,
        name: Option<String>,
        pinned: Option<bool>,
    },
    DeletePhrase {
        id: String,
    },
    PreviewChime {
        kind: NotifyKind,
        volume: u32,
    },
    /// 参数含义同 [`NotifyCommand::AddPhrase`]。
    PreviewTts {
        text: String,
        engine: Option<String>,
        voice: Option<String>,
        rate: Option<i32>,
        volume: u32,
    },
    /// 携带多引擎草稿扩展参数的即时试听（BreezeBlue / Edge / Local / 在线 API）。
    PreviewTtsEx {
        text: String,
        engine: Option<String>,
        voice: Option<String>,
        rate: Option<i32>,
        extra: Map<String, Value>,
        volume: u32,
    },
    PlayPhrase {
        id: String,
        /// 条目里内核给的 `url`（没有时按 id 拼）。
        url: Option<String>,
        label: String,
        volume: u32,
    },
    SendTest {
        kind: NotifyKind,
    },
    /// 播放内嵌 ION v2.0 界面轻音（经单通道冷却 + TTS `play_hold` 避让守卫）。
    PlayIonCue {
        cue: IonAudioCue,
        focus_mode: bool,
    },
    /// 设置页主动试听内嵌 ION 轻音（仅在无 TTS 播报占用时试听，或允许显式音量）。
    PreviewIonCue {
        cue: IonAudioCue,
        volume: u32,
    },
    ReconnectNow,
}

enum Cmd {
    User(NotifyCommand),
    Shutdown,
}

/// 一次播放的结果说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayReport {
    pub bytes: usize,
    pub from_cache: bool,
    pub scaled: bool,
    pub muted: bool,
    pub note: Option<String>,
    /// 估算的播放时长（毫秒）。
    pub duration_ms: u64,
}

/// 后台服务回给设置页的结果。
#[derive(Debug, Clone)]
pub enum NotifyUiEvent {
    Config(Result<NotifyConfig, String>),
    ConfigSaved(Result<NotifyConfig, String>),
    Voices(Result<NotifyVoices, String>),
    Phrases(Result<Vec<NotifyPhrase>, String>),
    PhraseAdded(Result<Option<NotifyPhrase>, String>),
    PhraseUpdated {
        id: String,
        result: Result<(), String>,
    },
    PhraseDeleted {
        id: String,
        result: Result<(), String>,
    },
    Played {
        label: String,
        result: Result<PlayReport, String>,
    },
    TestSent {
        kind: NotifyKind,
        result: Result<(), String>,
    },
}

/// 事件流连接状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamStatus {
    Starting,
    Connecting,
    Connected {
        since: Instant,
    },
    /// 等待重连；`polling` 表示这段时间轮询兜底可用。
    Waiting {
        retry_at: Instant,
        polling: bool,
    },
    /// 内核没有提供 `/api/notify/*`。
    Unsupported,
    /// 内核拒绝了令牌（401 / 403）；快速重试无济于事，按慢速间隔重试。
    AuthFailed,
    Stopped,
}

impl Default for StreamStatus {
    fn default() -> Self {
        Self::Starting
    }
}

/// 供设置页展示的运行状态。
#[derive(Debug, Clone, Default)]
pub struct NotifyStatusSnapshot {
    pub status: StreamStatus,
    pub last_error: Option<String>,
    pub connects: u64,
    pub events_seen: u64,
    pub events_handled: u64,
    /// 轮询补回时已超出播放窗口、只记数没有播放也没弹提示的本端事件。
    pub events_stale: u64,
    pub last_event_title: Option<String>,
    pub last_event_at: Option<Instant>,
    pub plays: u64,
    /// 排队时被合并、挤掉或过期而没有放的提示音 / 试听次数。
    pub plays_skipped: u64,
    pub last_play_error: Option<String>,
    pub last_play_note: Option<String>,
    pub cache_entries: usize,
    pub cache_bytes: usize,
    pub cache_hits: u64,
    pub downloads: u64,
}

/// 界面角落的一条提示。
#[derive(Debug, Clone, PartialEq)]
pub struct NotifyToast {
    pub id: u64,
    pub kind: Option<NotifyKind>,
    pub title: String,
    pub text: String,
    /// 语音播报失败或常用语音找不到，已回退到默认提示音。
    pub fallback: bool,
    /// 回退原因（内核给的中文说明，可能为空）。
    pub fallback_reason: Option<String>,
    pub created: Instant,
    /// 第一次真正画到屏幕上的时刻（从这时开始计显示时长）。
    pub shown_at: Option<Instant>,
}

#[derive(Default)]
struct Shared {
    snap: NotifyStatusSnapshot,
    toasts: VecDeque<NotifyToast>,
    next_toast_id: u64,
    ion_audio_cfg: IonUiAudioConfig,
    ion_audio_gate: IonAudioGate,
}

struct Inner {
    api: ApiClientConfig,
    opts: NotifyOptions,
    backend: PlaybackBackend,
    prefs_dir: Option<PathBuf>,
    shared: Mutex<Shared>,
    ui_tx: std_mpsc::Sender<NotifyUiEvent>,
    repaint: Option<egui::Context>,
    shutdown: AtomicBool,
    wake: Notify,
}

impl Inner {
    fn update<R>(&self, f: impl FnOnce(&mut Shared) -> R) -> R {
        let mut guard = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut guard)
    }

    fn set_tts_hold_until(&self, until: Option<Instant>) {
        self.update(|s| s.ion_audio_gate.set_tts_hold_until(until));
    }

    fn try_play_ion_cue_at(
        &self,
        cue: IonAudioCue,
        count: usize,
        focus_mode: bool,
        now: Instant,
    ) -> Result<(), IonAudioSkipReason> {
        let volume = self.update(|s| {
            let cfg = s.ion_audio_cfg;
            s.ion_audio_gate
                .try_acquire_batch(cue, count, now, cfg, focus_mode)
                .map(|()| cfg.volume)
        })?;
        let gain = volume_to_gain(volume);
        if gain <= 0.0 {
            return Err(IonAudioSkipReason::Disabled);
        }
        let prepared = match prepare_wav_for_playback(cue.embedded_wav_bytes(), gain) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[notify] ION cue {:?} prepare failed: {}", cue, e.message_zh());
                return Err(IonAudioSkipReason::Disabled);
            }
        };
        if let Err(e) = self.backend.play(prepared.bytes) {
            eprintln!("[notify] ION cue {:?} playback failed: {e}", cue);
        }
        Ok(())
    }

    fn preview_ion_cue_now(&self, cue: IonAudioCue, volume: u32) -> Result<PlayReport, String> {
        let now = Instant::now();
        let tts_busy = self.update(|s| s.ion_audio_gate.is_tts_holding(now));
        if tts_busy {
            return Ok(PlayReport {
                bytes: 0,
                from_cache: true,
                scaled: false,
                muted: true,
                note: Some("当前正在语音播报，已避让轻音试听".to_string()),
                duration_ms: 0,
            });
        }
        let gain = volume_to_gain(volume);
        if gain <= 0.0 {
            return Ok(PlayReport {
                bytes: 0,
                from_cache: true,
                scaled: false,
                muted: true,
                note: Some("音量为 0，已静音".to_string()),
                duration_ms: 0,
            });
        }
        let prepared = prepare_wav_for_playback(cue.embedded_wav_bytes(), gain)
            .map_err(|e| format!("内嵌轻音无法播放：{}", e.message_zh()))?;
        let bytes = prepared.bytes.len();
        let duration_ms = prepared.duration.as_millis().min(u64::MAX as u128) as u64;
        self.backend.play(prepared.bytes)?;
        Ok(PlayReport {
            bytes,
            from_cache: true,
            scaled: prepared.scaled,
            muted: false,
            note: None,
            duration_ms,
        })
    }

    fn repaint(&self) {
        if let Some(ctx) = &self.repaint {
            crate::frame_scheduler::request_repaint_if_visible(ctx);
        }
    }

    fn emit_ui(&self, ev: NotifyUiEvent) {
        let _ = self.ui_tx.send(ev);
        self.repaint();
    }

    fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    /// 等待指定时长；被「立即重连」或关闭唤醒时返回 `true`。
    async fn wait_wake(&self, dur: Duration) -> bool {
        tokio::time::timeout(dur, self.wake.notified())
            .await
            .is_ok()
    }
}

/// 提示音后台服务句柄。
pub struct NotifyService {
    inner: Arc<Inner>,
    cmd_tx: Option<mpsc::UnboundedSender<Cmd>>,
    ui_rx: Option<Mutex<std_mpsc::Receiver<NotifyUiEvent>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    owns_lifecycle: bool,
}

impl NotifyService {
    /// 启动后台线程并立即开始订阅事件流。`base_url` 只允许本机回环地址。
    pub fn start(
        base_url: &str,
        token: Option<String>,
        repaint: Option<egui::Context>,
        backend: PlaybackBackend,
        opts: NotifyOptions,
    ) -> Result<Self, String> {
        let app_root = crate::config::discover_app_root();
        #[cfg(not(test))]
        let prefs_dir = Some(crate::lifecycle::resolve_desktop_prefs_dir(app_root.as_deref()));
        #[cfg(test)]
        let prefs_dir: Option<PathBuf> = None;
        Self::start_with_prefs_dir_and_root(base_url, token, repaint, backend, opts, app_root, prefs_dir)
    }

    /// 指定偏好目录启动后台服务（用于测试隔离 `desktop-prefs.json` 持久化）。
    #[cfg(test)]
    pub(crate) fn start_with_prefs_dir(
        base_url: &str,
        token: Option<String>,
        repaint: Option<egui::Context>,
        backend: PlaybackBackend,
        opts: NotifyOptions,
        prefs_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        Self::start_with_prefs_dir_and_root(
            base_url,
            token,
            repaint,
            backend,
            opts,
            crate::config::discover_app_root(),
            prefs_dir,
        )
    }

    fn start_with_prefs_dir_and_root(
        base_url: &str,
        token: Option<String>,
        repaint: Option<egui::Context>,
        backend: PlaybackBackend,
        opts: NotifyOptions,
        app_root: Option<PathBuf>,
        prefs_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        let safe_base = validate_target_url(base_url)?;
        let (ui_tx, ui_rx) = std_mpsc::channel();
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let initial_ion_cfg = prefs_dir
            .as_deref()
            .map(crate::config::load_ion_ui_audio_config)
            .unwrap_or_default()
            .normalized();
        let shared = Shared {
            ion_audio_cfg: initial_ion_cfg,
            ..Shared::default()
        };
        let inner = Arc::new(Inner {
            api: ApiClientConfig::new(safe_base, token, app_root),
            opts,
            backend,
            prefs_dir,
            shared: Mutex::new(shared),
            ui_tx,
            repaint,
            shutdown: AtomicBool::new(false),
            wake: Notify::new(),
        });
        let thread_inner = Arc::clone(&inner);
        let handle = std::thread::Builder::new()
            .name("as-notify".to_string())
            .spawn(move || run_service_thread(thread_inner, cmd_rx))
            .map_err(|e| format!("启动提示音后台线程失败: {e}"))?;
        Ok(Self {
            inner,
            cmd_tx: Some(cmd_tx),
            ui_rx: Some(Mutex::new(ui_rx)),
            thread: Mutex::new(Some(handle)),
            owns_lifecycle: true,
        })
    }

    /// 从既有 `Arc<Inner>` 构造轻量非托管句柄（仅用于后台事件流安全调用 `trigger_ion_cue` / `trigger_ion_cue_batch`，
    /// 析构时绝不停止后台线程或播放器）。
    fn handle_for_cue(inner: &Arc<Inner>) -> Self {
        Self {
            inner: Arc::clone(inner),
            cmd_tx: None,
            ui_rx: None,
            thread: Mutex::new(None),
            owns_lifecycle: false,
        }
    }

    /// 发送请求；服务已停止时返回 `false`。
    pub fn send(&self, cmd: NotifyCommand) -> bool {
        !self.inner.is_shutdown()
            && self
                .cmd_tx
                .as_ref()
                .is_some_and(|tx| tx.send(Cmd::User(cmd)).is_ok())
    }

    /// 取出所有待处理的结果（设置页每帧调用）。
    pub fn drain_ui_events(&self) -> Vec<NotifyUiEvent> {
        let Some(rx) = self.ui_rx.as_ref() else {
            return Vec::new();
        };
        match rx.lock() {
            Ok(rx) => rx.try_iter().collect(),
            Err(p) => p.into_inner().try_iter().collect(),
        }
    }

    pub fn status_snapshot(&self) -> NotifyStatusSnapshot {
        self.inner.update(|s| s.snap.clone())
    }

    /// 读取当前 ION 界面轻音反馈配置（默认关闭）。
    pub fn ion_ui_audio_config(&self) -> IonUiAudioConfig {
        self.inner.update(|s| s.ion_audio_cfg)
    }

    /// 更新 ION 界面轻音反馈配置（开关 / 音量 / 免打扰），并原子持久化至 `desktop-prefs.json`。
    pub fn set_ion_ui_audio_config(&self, cfg: IonUiAudioConfig) {
        let cfg = cfg.normalized();
        self.inner.update(|s| s.ion_audio_cfg = cfg);
        if let Some(dir) = self.inner.prefs_dir.as_deref() {
            if let Err(e) = crate::config::save_ion_ui_audio_config(dir, cfg) {
                eprintln!("[notify] 保存 ION 轻音配置失败: {e}");
            }
        }
    }

    /// 触发一枚编译期内嵌 ION 事件音（经默认静音 / Focus / 免打扰 / TTS `play_hold` 避让 / 非重叠 / 独立冷却守卫）。
    pub fn trigger_ion_cue(
        &self,
        cue: IonAudioCue,
        focus_mode: bool,
    ) -> Result<(), IonAudioSkipReason> {
        self.inner
            .try_play_ion_cue_at(cue, 1, focus_mode, Instant::now())
    }

    /// 批量触发 ION 事件音（如批量写入多条记忆时整批仅响一次）。
    pub fn trigger_ion_cue_batch(
        &self,
        cue: IonAudioCue,
        count: usize,
        focus_mode: bool,
    ) -> Result<(), IonAudioSkipReason> {
        self.inner
            .try_play_ion_cue_at(cue, count, focus_mode, Instant::now())
    }

    /// 设置页试听内嵌 ION 轻音（若正在 TTS 播报则自动避让不掐断人声）。
    pub fn preview_ion_cue(&self, cue: IonAudioCue, volume: u32) -> Result<PlayReport, String> {
        self.inner.preview_ion_cue_now(cue, volume)
    }

    /// 返回当前应显示的提示，并清理已过期的；首次返回的提示从此刻开始计时。
    pub fn take_visible_toasts(&self, now: Instant) -> Vec<NotifyToast> {
        self.inner.update(|s| {
            s.toasts.retain(|t| match t.shown_at {
                Some(at) => now.saturating_duration_since(at) < TOAST_TTL,
                None => now.saturating_duration_since(t.created) < TOAST_MAX_PENDING,
            });
            for t in s.toasts.iter_mut() {
                if t.shown_at.is_none() {
                    t.shown_at = Some(now);
                }
            }
            s.toasts.iter().cloned().collect()
        })
    }

    #[cfg(test)]
    pub(crate) fn push_toast_for_test(&self, kind: Option<NotifyKind>, title: &str, text: &str) {
        self.inner.update(|s| {
            s.next_toast_id += 1;
            let id = s.next_toast_id;
            s.toasts.push_back(NotifyToast {
                id,
                kind,
                title: title.to_string(),
                text: text.to_string(),
                fallback: false,
                fallback_reason: None,
                created: Instant::now(),
                shown_at: None,
            });
        });
    }

    /// 停止后台线程并停掉正在放的声音（幂等）。
    ///
    /// ★ 最多等 [`SHUTDOWN_JOIN_MAX`]：后台的请求都是异步的，收到关闭命令后几毫秒内就会退出；
    ///   万一卡住也不拖住窗口关闭，线程随进程结束。
    pub fn shutdown(&self) {
        self.shutdown_within(SHUTDOWN_JOIN_MAX);
    }

    /// 同 [`Self::shutdown`]，可指定最长等待；返回后台线程是否已经结束。
    pub fn shutdown_within(&self, max_wait: Duration) -> bool {
        if !self.owns_lifecycle {
            return true;
        }
        if self.inner.shutdown.swap(true, Ordering::SeqCst) {
            return self
                .thread
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_none();
        }
        if let Some(tx) = self.cmd_tx.as_ref() {
            let _ = tx.send(Cmd::Shutdown);
        }
        self.inner.wake.notify_one();
        let mut slot = self.thread.lock().unwrap_or_else(|p| p.into_inner());
        let finished = match slot.take() {
            Some(h) => {
                let deadline = Instant::now() + max_wait;
                while !h.is_finished() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if h.is_finished() {
                    let _ = h.join();
                    true
                } else {
                    // 放回去：句柄被丢弃只是分离线程，不会阻塞
                    *slot = Some(h);
                    false
                }
            }
            None => true,
        };
        drop(slot);
        self.inner.backend.stop();
        finished
    }
}

impl Drop for NotifyService {
    fn drop(&mut self) {
        if self.owns_lifecycle {
            self.shutdown();
        }
    }
}

fn run_service_thread(inner: Arc<Inner>, cmd_rx: mpsc::UnboundedReceiver<Cmd>) {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            inner.update(|s| {
                s.snap.status = StreamStatus::Stopped;
                s.snap.last_error = Some(format!("初始化提示音运行时失败: {e}"));
            });
            return;
        }
    };
    let inner2 = Arc::clone(&inner);
    rt.block_on(async move {
        let (play_tx, play_rx) = mpsc::unbounded_channel::<PlayJob>();
        let player = tokio::spawn(player_loop(Arc::clone(&inner2), play_rx));
        let stream = tokio::spawn(stream_loop(Arc::clone(&inner2), play_tx.clone()));
        command_loop(Arc::clone(&inner2), cmd_rx, play_tx).await;
        stream.abort();
        player.abort();
    });
    // ★ 设置页发起、还在途中的请求（合成最长 60 秒）随运行时一起取消；不无限等阻塞任务
    rt.shutdown_timeout(Duration::from_millis(300));
    inner.update(|s| s.snap.status = StreamStatus::Stopped);
}

async fn command_loop(
    inner: Arc<Inner>,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    play_tx: mpsc::UnboundedSender<PlayJob>,
) {
    while let Some(cmd) = rx.recv().await {
        let cmd = match cmd {
            Cmd::Shutdown => break,
            Cmd::User(c) => c,
        };
        if inner.is_shutdown() {
            break;
        }
        match cmd {
            NotifyCommand::ReconnectNow => inner.wake.notify_one(),
            NotifyCommand::PlayIonCue { cue, focus_mode } => {
                let _ = NotifyService::handle_for_cue(&inner).trigger_ion_cue(cue, focus_mode);
            }
            NotifyCommand::PreviewIonCue { cue, volume } => {
                let res = inner.preview_ion_cue_now(cue, volume);
                inner.emit_ui(NotifyUiEvent::Played {
                    label: format!("ION 轻音 · {}", cue.label_zh()),
                    result: res,
                });
            }
            NotifyCommand::PreviewChime { kind, volume } => {
                let _ = play_tx.send(PlayJob::preview(
                    kind.chime_path().to_string(),
                    volume,
                    format!("{}的默认提示音", kind.label_zh()),
                ));
            }
            NotifyCommand::PlayPhrase {
                id,
                url,
                label,
                volume,
            } => {
                // ★ 优先用条目里内核给的地址；它和事件里的地址一样，播放前还要过本机 /api/notify/ 白名单
                let url = url
                    .map(|u| u.trim().to_string())
                    .filter(|u| !u.is_empty())
                    .or_else(|| audio_path_for_id(&id));
                match url {
                    Some(url) => {
                        let _ = play_tx.send(PlayJob::preview(url, volume, label));
                    }
                    None => inner.emit_ui(NotifyUiEvent::Played {
                        label,
                        result: Err("常用语音的 id 不合法，无法播放".to_string()),
                    }),
                }
            }
            other => {
                let inner2 = Arc::clone(&inner);
                let play_tx2 = play_tx.clone();
                tokio::spawn(async move {
                    run_api_command(&inner2, other, &play_tx2).await;
                });
            }
        }
    }
}

// ── 设置页接口 ────────────────────────────────────────────────────────────────

async fn run_api_command(
    inner: &Inner,
    cmd: NotifyCommand,
    play_tx: &mpsc::UnboundedSender<PlayJob>,
) {
    match cmd {
        NotifyCommand::FetchConfig => {
            let res = fetch_config(inner).await;
            inner.emit_ui(NotifyUiEvent::Config(res));
        }
        NotifyCommand::SaveConfig(patch) => {
            let res = match api_json(
                inner,
                Method::POST,
                "/api/notify/config",
                Some(patch),
                T_API,
                "保存提示音设置",
            )
            .await
            {
                Ok(v) if NotifyConfig::looks_like_config(&v) => Ok(NotifyConfig::from_value(&v)),
                // ★ 约定是返回完整配置；只回了 `{ ok: true }` 时再读一次，避免用默认值覆盖界面
                Ok(_) => fetch_config(inner).await,
                Err(e) => Err(e),
            };
            inner.emit_ui(NotifyUiEvent::ConfigSaved(res));
        }
        NotifyCommand::FetchVoices | NotifyCommand::RefreshVoices => {
            let path = if matches!(cmd, NotifyCommand::RefreshVoices) {
                "/api/notify/voices?refresh=1"
            } else {
                "/api/notify/voices"
            };
            let res = api_json(inner, Method::GET, path, None, T_API, "读取语音列表")
                .await
                .map(|v| NotifyVoices::from_value(&v));
            inner.emit_ui(NotifyUiEvent::Voices(res));
        }
        NotifyCommand::FetchPhrases => fetch_phrases(inner).await,
        NotifyCommand::AddPhrase {
            text,
            name,
            engine,
            voice,
            rate,
        } => {
            run_add_phrase(inner, text, name, engine, voice, rate, Map::new()).await;
        }
        NotifyCommand::AddPhraseEx {
            text,
            name,
            engine,
            voice,
            rate,
            extra,
        } => {
            run_add_phrase(inner, text, name, engine, voice, rate, extra).await;
        }
        NotifyCommand::UpdatePhrase { id, name, pinned } => {
            if !valid_audio_id(&id) {
                inner.emit_ui(NotifyUiEvent::PhraseUpdated {
                    id,
                    result: Err("常用语音的 id 不合法".to_string()),
                });
                return;
            }
            let what = match (&name, pinned) {
                (None, Some(true)) => "固定常用语音",
                (None, Some(false)) => "取消固定常用语音",
                _ => "修改常用语音",
            };
            let mut body = Map::new();
            if let Some(n) = name {
                body.insert("name".into(), json!(n.trim()));
            }
            if let Some(p) = pinned {
                body.insert("pinned".into(), json!(p));
            }
            let res = api_json(
                inner,
                Method::POST,
                &format!("/api/notify/phrases/{id}"),
                Some(Value::Object(body)),
                T_API,
                what,
            )
            .await
            .map(|_| ());
            let ok = res.is_ok();
            inner.emit_ui(NotifyUiEvent::PhraseUpdated { id, result: res });
            if ok {
                fetch_phrases(inner).await;
            }
        }
        NotifyCommand::DeletePhrase { id } => {
            if !valid_audio_id(&id) {
                inner.emit_ui(NotifyUiEvent::PhraseDeleted {
                    id,
                    result: Err("常用语音的 id 不合法".to_string()),
                });
                return;
            }
            let res = api_json(
                inner,
                Method::DELETE,
                &format!("/api/notify/phrases/{id}"),
                None,
                T_API,
                "删除常用语音",
            )
            .await
            .map(|_| ());
            let ok = res.is_ok();
            inner.emit_ui(NotifyUiEvent::PhraseDeleted { id, result: res });
            if ok {
                fetch_phrases(inner).await;
            }
        }
        NotifyCommand::PreviewTts {
            text,
            engine,
            voice,
            rate,
            volume,
        } => {
            run_preview_tts(
                inner,
                play_tx,
                text,
                engine,
                voice,
                rate,
                Map::new(),
                volume,
            )
            .await;
        }
        NotifyCommand::PreviewTtsEx {
            text,
            engine,
            voice,
            rate,
            extra,
            volume,
        } => {
            run_preview_tts(inner, play_tx, text, engine, voice, rate, extra, volume).await;
        }
        NotifyCommand::SendTest { kind } => {
            let res = api_json(
                inner,
                Method::POST,
                "/api/notify/test",
                Some(json!({ "kind": kind.as_str() })),
                T_API,
                "发送测试提示",
            )
            .await
            .map(|_| ());
            inner.emit_ui(NotifyUiEvent::TestSent { kind, result: res });
        }
        NotifyCommand::PreviewChime { .. }
        | NotifyCommand::PlayPhrase { .. }
        | NotifyCommand::PlayIonCue { .. }
        | NotifyCommand::PreviewIonCue { .. }
        | NotifyCommand::ReconnectNow => {}
    }
}

async fn run_add_phrase(
    inner: &Inner,
    text: String,
    name: Option<String>,
    engine: Option<String>,
    voice: Option<String>,
    rate: Option<i32>,
    extra: Map<String, Value>,
) {
    let mut body = extra;
    body.insert("text".into(), json!(text.trim()));
    insert_non_empty(&mut body, "name", name);
    insert_synth_params(&mut body, engine, voice, rate);
    let res = api_json(
        inner,
        Method::POST,
        "/api/notify/phrases",
        Some(Value::Object(body)),
        T_SYNTH,
        "合成并加入常用语音",
    )
    .await
    .map(|v| NotifyPhrase::from_response(&v));
    let ok = res.is_ok();
    inner.emit_ui(NotifyUiEvent::PhraseAdded(res));
    if ok {
        fetch_phrases(inner).await;
    }
}

async fn run_preview_tts(
    inner: &Inner,
    play_tx: &mpsc::UnboundedSender<PlayJob>,
    text: String,
    engine: Option<String>,
    voice: Option<String>,
    rate: Option<i32>,
    extra: Map<String, Value>,
    volume: u32,
) {
    let label = "语音播报试听".to_string();
    let mut body = extra;
    body.insert("text".into(), json!(text.trim()));
    insert_synth_params(&mut body, engine, voice, rate);
    match api_json(
        inner,
        Method::POST,
        "/api/notify/tts",
        Some(Value::Object(body)),
        T_SYNTH,
        "合成试听语音",
    )
    .await
    {
        Ok(v) => match NotifyTtsResult::from_value(&v) {
            Some(r) => {
                let _ = play_tx.send(PlayJob::preview(r.url, volume, label));
            }
            None => inner.emit_ui(NotifyUiEvent::Played {
                label,
                result: Err("合成试听语音失败：内核没有返回音频地址".to_string()),
            }),
        },
        Err(e) => inner.emit_ui(NotifyUiEvent::Played {
            label,
            result: Err(e),
        }),
    }
}

fn insert_non_empty(body: &mut Map<String, Value>, key: &str, v: Option<String>) {
    if let Some(s) = v {
        let s = s.trim();
        if !s.is_empty() {
            body.insert(key.to_string(), json!(s));
        }
    }
}

/// 合成参数（`POST /api/notify/tts`、`POST /api/notify/phrases`）。
///
/// ★ `voice` 只要给了就照发，空串也发：内核把 `""` 当「系统默认语音」，而省略时会改用已保存的语音，
///   设置页草稿里选了「系统默认」却试听到已保存的语音就不对了。`rate` 同理，给了就发。
fn insert_synth_params(
    body: &mut Map<String, Value>,
    engine: Option<String>,
    voice: Option<String>,
    rate: Option<i32>,
) {
    insert_non_empty(body, "engine", engine);
    if let Some(v) = voice {
        body.insert("voice".into(), json!(v.trim()));
    }
    if let Some(r) = rate {
        body.insert("rate".into(), json!(r));
    }
}

async fn fetch_config(inner: &Inner) -> Result<NotifyConfig, String> {
    api_json(
        inner,
        Method::GET,
        "/api/notify/config",
        None,
        T_API,
        "读取提示音设置",
    )
    .await
    .map(|v| NotifyConfig::from_value(&v))
}

async fn fetch_phrases(inner: &Inner) {
    let res = api_json(
        inner,
        Method::GET,
        "/api/notify/phrases",
        None,
        T_API,
        "读取常用语音库",
    )
    .await
    .map(|v| parse_phrase_list(&v));
    inner.emit_ui(NotifyUiEvent::Phrases(res));
}

/// JSON 接口调用：非 2xx 或 `ok:false` 都转成中文错误说明。
async fn api_json(
    inner: &Inner,
    method: Method,
    path: &str,
    body: Option<Value>,
    timeout: Duration,
    what: &str,
) -> Result<Value, String> {
    let payload = match body {
        Some(v) => {
            Some(serde_json::to_vec(&v).map_err(|e| format!("{what}失败：请求序列化出错 {e}"))?)
        }
        None => None,
    };
    let (status, bytes) = http_request(&inner.api, method, path, payload, timeout)
        .await
        .map_err(|e| format!("{what}失败：{}", humanize_transport_error(&e)))?;
    if !status.is_success() {
        return Err(describe_http_failure(status, &bytes, what));
    }
    if bytes.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(Value::Null);
    }
    let v: Value = serde_json::from_slice(&bytes)
        .map_err(|_| format!("{what}失败：内核返回的不是有效的 JSON"))?;
    if v.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err(format!(
            "{what}失败：{}",
            error_detail(&v).unwrap_or_else(|| "内核拒绝了该请求".to_string())
        ));
    }
    Ok(v)
}

fn humanize_transport_error(e: &str) -> String {
    if e.starts_with("连接 ") {
        format!("无法连接内核，请确认内核已经启动（{e}）")
    } else if e.starts_with("请求超时") {
        format!("内核响应超时（{e}）")
    } else {
        e.to_string()
    }
}

/// HTTP 失败的中文说明（优先使用内核返回的 `error` / `message`）。
pub(crate) fn describe_http_failure(status: StatusCode, body: &[u8], what: &str) -> String {
    let detail = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| error_detail(&v));
    let code = status.as_u16();
    let suffix = detail
        .as_deref()
        .map(|d| format!("：{d}"))
        .unwrap_or_default();
    match code {
        401 | 403 => format!("{what}失败：鉴权未通过（HTTP {code}），请确认内核令牌有效"),
        404 => format!("{what}失败：内核没有提供该接口（HTTP 404），可能还不是支持提示音的版本"),
        400 | 409 | 413 | 422 => format!(
            "{what}失败：{}",
            detail.unwrap_or_else(|| format!("请求未通过内核校验（HTTP {code}）"))
        ),
        // ★ 503 不是内核出错：事件流连接数满了、本机语音合成不可用（非 Windows）都回 503
        503 => format!("{what}失败：内核暂时无法提供（HTTP 503）{suffix}"),
        c if c >= 500 => format!("{what}失败：内核内部错误（HTTP {code}）{suffix}"),
        _ => format!("{what}失败：HTTP {code}{suffix}"),
    }
}

fn error_detail(v: &Value) -> Option<String> {
    for key in ["error", "message", "hint", "reason"] {
        if let Some(s) = v.get(key).and_then(Value::as_str) {
            let s = s.trim();
            if !s.is_empty() {
                return Some(s.chars().take(200).collect());
            }
        }
    }
    None
}

// ── 事件流 ────────────────────────────────────────────────────────────────────

enum OpenError {
    /// TCP 连不上（内核没起来）。
    Connect(String),
    Other(String),
}

impl OpenError {
    fn message(&self) -> &str {
        match self {
            Self::Connect(m) | Self::Other(m) => m,
        }
    }

    fn is_connect(&self) -> bool {
        matches!(self, Self::Connect(_))
    }
}

/// 发起一个只取响应头的 GET，响应体由调用方流式读取（事件流、音频下载共用）。
async fn open_request(
    cfg: &ApiClientConfig,
    path: &str,
    accept: &str,
    timeout: Duration,
) -> Result<http::Response<Incoming>, OpenError> {
    let safe_base = validate_target_url(&cfg.base_url).map_err(OpenError::Other)?;
    let parsed =
        Url::parse(&safe_base).map_err(|e| OpenError::Other(format!("基础地址非法: {e}")))?;
    let host = parsed.host_str().unwrap_or("127.0.0.1").to_string();
    let port = parsed.port_or_known_default().unwrap_or(7310);
    let connect_addr = format!("{host}:{port}");
    let host_header = connect_addr.clone();

    let fut = async {
        let stream = TcpStream::connect(&connect_addr)
            .await
            .map_err(|e| OpenError::Connect(format!("连接 {connect_addr} 失败: {e}")))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| OpenError::Other(format!("HTTP 握手失败: {e}")))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let mut builder = Request::builder()
            .method(Method::GET)
            .uri(path)
            .header("Host", host_header.as_str())
            .header("Accept", accept)
            .header("Cache-Control", "no-cache")
            .header("Connection", "close");
        // 只读 GET 通知流/音频请求遵循显式配置的令牌：未配置令牌时不自动附带宿主机磁盘令牌头
        if let Some(tok) = cfg.current_token() {
            if !tok.is_empty() {
                builder = builder.header("X-Soul-Token", tok.as_str());
            }
        }
        let req = builder
            .body(Full::new(Bytes::new()))
            .map_err(|e| OpenError::Other(format!("构造请求失败: {e}")))?;
        sender
            .send_request(req)
            .await
            .map_err(|e| OpenError::Other(format!("请求发送失败: {e}")))
    };
    match tokio::time::timeout(timeout, fut).await {
        Ok(r) => r,
        Err(_) => Err(OpenError::Other(format!(
            "等待响应超时（{} 秒）",
            timeout.as_secs().max(1)
        ))),
    }
}

async fn read_body_limited(mut body: Incoming, limit: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| format!("读取响应体失败: {e}"))?;
        if let Some(chunk) = frame.data_ref() {
            if out.len() + chunk.len() > limit {
                return Err(format!("响应体超过 {limit} 字节上限"));
            }
            out.extend_from_slice(chunk);
        }
    }
    Ok(out)
}

fn header_str(resp: &http::Response<Incoming>, name: http::header::HeaderName) -> String {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string()
}

/// 指数退避：base, 2×base, 4×base … 封顶 max；连接健康一段时间后复位。
#[derive(Debug, Clone)]
pub(crate) struct Backoff {
    base: Duration,
    max: Duration,
    next: Duration,
}

impl Backoff {
    pub(crate) fn new(base: Duration, max: Duration) -> Self {
        let base = base.max(Duration::from_millis(1));
        Self {
            base,
            max: max.max(base),
            next: base,
        }
    }

    pub(crate) fn next_delay(&mut self) -> Duration {
        let d = self.next;
        self.next = self.next.checked_mul(2).unwrap_or(self.max).min(self.max);
        d
    }

    pub(crate) fn reset(&mut self) {
        self.next = self.base;
    }
}

/// 事件序号跟踪：给轮询提供 `after`，并对「事件流 + 轮询」两条来源去重。
#[derive(Debug, Default)]
pub(crate) struct SeqTracker {
    last_seq: Option<u64>,
    recent: VecDeque<(u64, i64)>,
    /// 轮询补回时已超出播放窗口而跳过的本端事件数（只记数）。
    stale_skipped: u64,
}

impl SeqTracker {
    const RECENT_CAP: usize = 128;

    pub(crate) fn last_seq(&self) -> Option<u64> {
        self.last_seq
    }

    pub(crate) fn stale_skipped(&self) -> u64 {
        self.stale_skipped
    }

    fn remember(&mut self, key: (u64, i64)) {
        if self.recent.contains(&key) {
            return;
        }
        self.recent.push_back(key);
        while self.recent.len() > Self::RECENT_CAP {
            self.recent.pop_front();
        }
    }

    /// 事件流实时到达的事件：去重后返回是否需要处理。
    ///
    /// ★ 去重键用 `(seq, ts)` 而不只是 `seq`：内核重启后序号会从头再来，单看 `seq` 会误杀新事件。
    pub(crate) fn accept_live(&mut self, ev: &NotifyEvent) -> bool {
        let key = (ev.seq, ev.ts);
        if self.recent.contains(&key) {
            return false;
        }
        self.remember(key);
        if ev.seq > 0 {
            self.last_seq = Some(ev.seq);
        }
        true
    }

    /// 轮询结果：第一次只建立基线（不重放历史）；序号回退视为内核重启；其余返回需要补处理的新事件。
    pub(crate) fn accept_poll(
        &mut self,
        mut items: Vec<NotifyEvent>,
        latest: Option<u64>,
        now_ms: i64,
        stale_after_ms: i64,
    ) -> Vec<NotifyEvent> {
        items.sort_by_key(|e| e.seq);
        let latest = latest.or_else(|| items.iter().map(|e| e.seq).max());
        let Some(prev) = self.last_seq else {
            for it in &items {
                self.remember((it.seq, it.ts));
            }
            self.last_seq = Some(latest.unwrap_or(0));
            return Vec::new();
        };
        let restarted = matches!(latest, Some(l) if l < prev);
        let mut out = Vec::new();
        for it in items {
            if !restarted && it.seq <= prev {
                continue;
            }
            let key = (it.seq, it.ts);
            if self.recent.contains(&key) {
                continue;
            }
            self.remember(key);
            // ★ 超出播放窗口的旧事件只记数：不播放、不弹提示（记进去重表，下次也不会再捡起来）
            if it.ts > 0 && now_ms - it.ts > stale_after_ms {
                if it.is_for_native() {
                    self.stale_skipped += 1;
                }
                continue;
            }
            out.push(it);
        }
        self.last_seq = Some(match (restarted, latest) {
            (true, Some(l)) => l,
            (_, Some(l)) => l.max(prev),
            (_, None) => prev,
        });
        out
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

enum PollOutcome {
    Ok,
    /// 404 / 401 / 403：这段等待期内不再轮询。
    Unavailable,
    Failed,
}

async fn stream_loop(inner: Arc<Inner>, play_tx: mpsc::UnboundedSender<PlayJob>) {
    let mut backoff = Backoff::new(inner.opts.backoff_base, inner.opts.backoff_max);
    let mut tracker = SeqTracker::default();
    loop {
        if inner.is_shutdown() {
            return;
        }
        inner.update(|s| s.snap.status = StreamStatus::Connecting);
        inner.repaint();

        let mut kernel_down = false;
        // ★ 404（内核不支持）与 401 / 403（令牌不对）快速重试都无济于事：改用慢速间隔，等待期显示对应状态
        let mut slow_status: Option<StreamStatus> = None;
        match open_request(
            &inner.api,
            STREAM_PATH,
            "text/event-stream",
            inner.opts.connect_timeout,
        )
        .await
        {
            Ok(resp) => {
                let status = resp.status();
                let ctype = header_str(&resp, http::header::CONTENT_TYPE).to_ascii_lowercase();
                if status.is_success() && (ctype.is_empty() || ctype.contains("event-stream")) {
                    let since = Instant::now();
                    inner.update(|s| {
                        s.snap.status = StreamStatus::Connected { since };
                        s.snap.last_error = None;
                        s.snap.connects += 1;
                    });
                    inner.repaint();
                    // ★ 连上后补一次轮询：第一次只建立序号基线（不重放历史），断线重连则补齐断线期间漏掉的事件
                    let _ = poll_recent_once(&inner, &mut tracker, &play_tx).await;
                    let reason =
                        read_event_stream(&inner, resp.into_body(), &mut tracker, &play_tx).await;
                    if inner.is_shutdown() {
                        return;
                    }
                    if since.elapsed() >= inner.opts.healthy_after {
                        backoff.reset();
                    }
                    inner.update(|s| s.snap.last_error = Some(reason));
                } else {
                    let body = tokio::time::timeout(
                        Duration::from_secs(3),
                        read_body_limited(resp.into_body(), MAX_ERROR_BODY),
                    )
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                    slow_status = match status {
                        StatusCode::NOT_FOUND => Some(StreamStatus::Unsupported),
                        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                            Some(StreamStatus::AuthFailed)
                        }
                        _ => None,
                    };
                    let msg = if status.is_success() {
                        "订阅提示音事件流失败：内核返回的不是事件流（text/event-stream）"
                            .to_string()
                    } else {
                        describe_http_failure(status, &body, "订阅提示音事件流")
                    };
                    inner.update(|s| s.snap.last_error = Some(msg));
                }
            }
            Err(e) => {
                kernel_down = e.is_connect();
                let msg = format!("订阅提示音事件流失败：{}", e.message());
                inner.update(|s| s.snap.last_error = Some(msg));
            }
        }

        // ── 退避等待，期间轮询兜底 ──
        let delay = if slow_status.is_some() {
            inner.opts.unsupported_retry
        } else {
            backoff.next_delay()
        };
        let deadline = Instant::now() + delay;
        let mut poll_enabled = true;
        let mut round = 0u32;
        loop {
            if inner.is_shutdown() {
                return;
            }
            let mut polled = false;
            if poll_enabled {
                match poll_recent_once(&inner, &mut tracker, &play_tx).await {
                    PollOutcome::Ok => polled = true,
                    PollOutcome::Unavailable => poll_enabled = false,
                    PollOutcome::Failed => {}
                }
            }
            // ★ 之前是连不上内核、现在轮询通了：内核刚恢复，不必等满退避，立刻重试事件流
            if polled && kernel_down && round > 0 {
                break;
            }
            let status = match (&slow_status, polled) {
                (Some(st), false) => st.clone(),
                _ => StreamStatus::Waiting {
                    retry_at: deadline,
                    polling: polled,
                },
            };
            inner.update(|s| s.snap.status = status);
            inner.repaint();
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let step = (deadline - now).min(inner.opts.poll_interval);
            if inner.wait_wake(step).await {
                break;
            }
            round += 1;
        }
    }
}

/// 读事件流直到断开；返回断开原因。
async fn read_event_stream(
    inner: &Arc<Inner>,
    mut body: Incoming,
    tracker: &mut SeqTracker,
    play_tx: &mpsc::UnboundedSender<PlayJob>,
) -> String {
    let mut parser = SseParser::new();
    let tick = Duration::from_secs(1).min(inner.opts.idle_timeout);
    let mut idle = Duration::ZERO;
    loop {
        if inner.is_shutdown() {
            return "提示音服务已停止".to_string();
        }
        // ★ 按 1 秒切片等待，既能及时响应关闭，又能累计空闲时长判断「连接假死」
        match tokio::time::timeout(tick, body.frame()).await {
            Err(_) => {
                idle += tick;
                if idle >= inner.opts.idle_timeout {
                    return format!(
                        "事件流超过 {} 秒没有任何数据（含心跳），已主动重连",
                        inner.opts.idle_timeout.as_secs()
                    );
                }
            }
            Ok(None) => return "内核关闭了事件流".to_string(),
            Ok(Some(Err(e))) => return format!("事件流读取中断：{e}"),
            Ok(Some(Ok(frame))) => {
                idle = Duration::ZERO;
                let Some(chunk) = frame.data_ref() else {
                    continue;
                };
                for item in parser.push(chunk) {
                    if let SseItem::Event { event, data, .. } = item {
                        if !is_notify_event_type(&event) {
                            continue;
                        }
                        if let Some(ev) = NotifyEvent::from_json_str(&data) {
                            if tracker.accept_live(&ev) {
                                handle_event(inner, ev, play_tx);
                            }
                        }
                    }
                }
            }
        }
    }
}

async fn poll_recent_once(
    inner: &Arc<Inner>,
    tracker: &mut SeqTracker,
    play_tx: &mpsc::UnboundedSender<PlayJob>,
) -> PollOutcome {
    let path = recent_poll_path(tracker.last_seq());
    match http_request(
        &inner.api,
        Method::GET,
        &path,
        None,
        inner.opts.connect_timeout,
    )
    .await
    {
        Ok((status, body)) if status.is_success() => {
            let Ok(v) = serde_json::from_slice::<Value>(&body) else {
                return PollOutcome::Failed;
            };
            let (items, latest) = parse_recent(&v);
            let fresh = tracker.accept_poll(items, latest, now_ms(), inner.opts.stale_after_ms);
            let stale = tracker.stale_skipped();
            inner.update(|s| s.snap.events_stale = stale);
            if !fresh.is_empty() {
                handle_events_batch(inner, fresh, play_tx, current_focus_mode(), None);
            }
            PollOutcome::Ok
        }
        Ok((status, _))
            if matches!(
                status,
                StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
            ) =>
        {
            PollOutcome::Unavailable
        }
        _ => PollOutcome::Failed,
    }
}

#[inline]
fn current_focus_mode() -> bool {
    crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode())
}

/// 处理一条事件：只认发给本端或两端的；推角落提示，并把音频交给播放队列或派发 ION 轻音。
fn handle_event(inner: &Arc<Inner>, ev: NotifyEvent, play_tx: &mpsc::UnboundedSender<PlayJob>) {
    handle_event_with_focus(inner, ev, play_tx, current_focus_mode(), None);
}

fn handle_event_with_focus(
    inner: &Arc<Inner>,
    ev: NotifyEvent,
    play_tx: &mpsc::UnboundedSender<PlayJob>,
    focus_mode: bool,
    now_override: Option<Instant>,
) {
    handle_event_core(inner, ev, play_tx, focus_mode, true, now_override);
    inner.repaint();
}

/// 批量处理轮询补回的多条事件：普通音频逐条入队；无内核音频的同类型 ION 轻音按批次合并至多响一次。
fn handle_events_batch(
    inner: &Arc<Inner>,
    events: Vec<NotifyEvent>,
    play_tx: &mpsc::UnboundedSender<PlayJob>,
    focus_mode: bool,
    now_override: Option<Instant>,
) {
    let mut cue_counts = [0usize; IonAudioCue::COUNT];
    for ev in events {
        if let Some(cue) = handle_event_core(inner, ev, play_tx, focus_mode, false, now_override) {
            cue_counts[cue.index()] += 1;
        }
    }
    let svc = NotifyService::handle_for_cue(inner);
    for cue in IonAudioCue::ALL {
        let count = cue_counts[cue.index()];
        if count > 0 {
            match now_override {
                Some(now) => {
                    let _ = inner.try_play_ion_cue_at(cue, count, focus_mode, now);
                }
                None => {
                    let _ = svc.trigger_ion_cue_batch(cue, count, focus_mode);
                }
            }
        }
    }
    inner.repaint();
}

fn handle_event_core(
    inner: &Arc<Inner>,
    ev: NotifyEvent,
    play_tx: &mpsc::UnboundedSender<PlayJob>,
    focus_mode: bool,
    dispatch_cue: bool,
    now_override: Option<Instant>,
) -> Option<IonAudioCue> {
    let now = now_override.unwrap_or_else(Instant::now);
    inner.update(|s| s.snap.events_seen += 1);
    if !ev.is_for_native() {
        return None;
    }
    let kind = ev.kind_enum();
    let mapped_cue = ev.ion_audio_cue();
    let title = {
        let t = ev.title.trim();
        if t.is_empty() {
            kind.map(NotifyKind::default_title_zh)
                .or_else(|| mapped_cue.map(IonAudioCue::label_zh))
                .unwrap_or("智能体提示")
                .to_string()
        } else {
            t.to_string()
        }
    };
    let show_toast =
        kind.is_some() || !ev.title.trim().is_empty() || !ev.text.trim().is_empty();
    inner.update(|s| {
        s.snap.events_handled += 1;
        s.snap.last_event_title = Some(title.clone());
        s.snap.last_event_at = Some(now);
        if show_toast {
            s.next_toast_id += 1;
            let id = s.next_toast_id;
            s.toasts.push_back(NotifyToast {
                id,
                kind,
                title,
                text: ev.text.trim().to_string(),
                fallback: ev.fallback.is_some(),
                fallback_reason: ev.fallback_reason.clone(),
                created: now,
                shown_at: None,
            });
            while s.toasts.len() > TOAST_MAX_VISIBLE {
                s.toasts.pop_front();
            }
        }
    });
    if let Some(audio) = &ev.audio {
        let vol = audio.volume.unwrap_or(DEFAULT_VOLUME);
        if vol > 0 {
            // 在音频入队瞬间即举起 TTS / 提示音护盾，防止同批次 ION 轻音抢播掐断人声
            inner.set_tts_hold_until(Some(now + Duration::from_secs(2)));
        }
        let expires_at = event_play_deadline(
            now,
            ev.ts,
            now_ms(),
            inner.opts.stale_after_ms,
            inner.opts.event_play_max_wait,
        );
        let _ = play_tx.send(PlayJob::event_until(
            audio.url.clone(),
            vol,
            expires_at,
        ));
        return None;
    }
    if dispatch_cue {
        if let Some(cue) = mapped_cue {
            let svc = NotifyService::handle_for_cue(inner);
            let dispatch = |target: IonAudioCue| match now_override {
                Some(ts) => {
                    let _ = inner.try_play_ion_cue_at(target, 1, focus_mode, ts);
                }
                None => {
                    let _ = svc.trigger_ion_cue(target, focus_mode);
                }
            };
            match cue {
                IonAudioCue::EchoHit => dispatch(IonAudioCue::EchoHit),
                IonAudioCue::MemoryWrite => dispatch(IonAudioCue::MemoryWrite),
                IonAudioCue::StageComplete | IonAudioCue::TaskDelivered => dispatch(cue),
                IonAudioCue::SoftReminder => dispatch(IonAudioCue::SoftReminder),
            }
        }
    }
    mapped_cue
}

/// 事件提示音最晚什么时候还能放：排队最多等 `max_wait`，而且不超出事件的播放窗口（`ts + window_ms`）。
///
/// ★ 轮询补回的事件可能已经过去二十多秒，再在队里等一段长语音就超出 30 秒了；按事件的 `ts` 封顶，
///   和「超过 30 秒的旧事件不播放」是同一个口径。`ts` 缺失（0）或比本机时钟还新时只按排队时长算。
pub(crate) fn event_play_deadline(
    now: Instant,
    ts_ms: i64,
    now_ms: i64,
    window_ms: i64,
    max_wait: Duration,
) -> Instant {
    let by_queue = now + max_wait;
    if ts_ms <= 0 {
        return by_queue;
    }
    let left_ms = window_ms.saturating_sub(now_ms.saturating_sub(ts_ms).max(0));
    let by_window = now + Duration::from_millis(left_ms.max(0) as u64);
    by_queue.min(by_window)
}

// ── 播放队列 ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub(crate) struct PlayJob {
    pub(crate) url: String,
    pub(crate) volume: u32,
    /// 设置页发起的试听带标签，结果回报给界面；事件触发的播放为 `None`。
    pub(crate) label: Option<String>,
    /// 事件提示音过了这个时刻还没轮到就不再补放（试听不过期）。
    pub(crate) expires_at: Option<Instant>,
}

impl PlayJob {
    #[cfg(test)]
    pub(crate) fn event(url: String, volume: u32) -> Self {
        Self::event_until(
            url,
            volume,
            Instant::now() + NotifyOptions::default().event_play_max_wait,
        )
    }

    pub(crate) fn event_until(url: String, volume: u32, expires_at: Instant) -> Self {
        Self {
            url,
            volume,
            label: None,
            expires_at: Some(expires_at),
        }
    }

    pub(crate) fn preview(url: String, volume: u32, label: String) -> Self {
        Self {
            url,
            volume,
            label: Some(label),
            expires_at: None,
        }
    }

    fn expired(&self, now: Instant) -> bool {
        self.expires_at.is_some_and(|t| now > t)
    }
}

/// 播放队列里待放的声音。
///
/// ★ `PlaySoundW` 一个进程同一时刻只能放一个声音，新调用会立刻掐断旧的。所以不能来一条放一条：
///   - 事件提示音依次放：等上一条放完再放下一条；排队时同一段声音（地址与音量都相同）合并成一次，
///     最多积压 `backlog_max` 条（再多就丢最旧的），免得断线重连补回一串事件时连响一长串；
///   - 设置页的试听是用户刚点的，优先放、立即打断当前声音；连续点多次（例如用键盘微调音量）只放最后一次。
#[derive(Debug, Default)]
pub(crate) struct PlayQueue {
    pub(crate) preview: Option<PlayJob>,
    pub(crate) events: VecDeque<PlayJob>,
    /// 被合并、挤掉而没有放的条数。
    pub(crate) skipped: u64,
}

impl PlayQueue {
    pub(crate) fn push(&mut self, job: PlayJob, backlog_max: usize) {
        if job.label.is_some() {
            if self.preview.replace(job).is_some() {
                self.skipped += 1;
            }
            return;
        }
        if let Some(same) = self
            .events
            .iter_mut()
            .find(|j| j.url == job.url && j.volume == job.volume)
        {
            // ★ 合并时取较晚的过期时刻：补回的旧事件排在队里、又来了一条同样的新事件，
            //   不能因为旧那条先过期，把新事件的声音也一起丢掉
            same.expires_at = match (same.expires_at, job.expires_at) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
            self.skipped += 1;
            return;
        }
        self.events.push_back(job);
        while self.events.len() > backlog_max.max(1) {
            self.events.pop_front();
            self.skipped += 1;
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.preview.is_none() && self.events.is_empty()
    }
}

async fn player_loop(inner: Arc<Inner>, mut rx: mpsc::UnboundedReceiver<PlayJob>) {
    let mut cache = AudioCache::new(inner.opts.cache_max_entries, inner.opts.cache_max_bytes);
    let mut queue = PlayQueue::default();
    let backlog = inner.opts.event_backlog_max;
    // 当前声音预计放完（再加一点空隙）的时刻：下一条事件提示音等到这之后再放
    let mut busy_until: Option<Instant> = None;
    loop {
        if queue.is_empty() {
            match rx.recv().await {
                Some(job) => queue.push(job, backlog),
                None => break,
            }
        }
        while let Ok(job) = rx.try_recv() {
            queue.push(job, backlog);
        }
        if inner.is_shutdown() {
            break;
        }
        let job = match queue.preview.take() {
            Some(job) => job,
            None => {
                if let Some(wait) =
                    busy_until.and_then(|t| t.checked_duration_since(Instant::now()))
                {
                    // ★ 等的同时继续收新任务：期间来了试听就先放试听，来了事件就进队合并
                    match tokio::time::timeout(wait, rx.recv()).await {
                        Ok(Some(job)) => {
                            queue.push(job, backlog);
                            continue;
                        }
                        Ok(None) => break,
                        Err(_) => {}
                    }
                }
                busy_until = None;
                inner.set_tts_hold_until(None);
                match queue.events.pop_front() {
                    Some(job) => job,
                    None => continue,
                }
            }
        };
        if job.expired(Instant::now()) {
            // 排队太久、或已超出事件播放窗口的提示音不再补放（角落提示已经显示过）
            queue.skipped += 1;
            inner.update(|s| s.snap.plays_skipped = queue.skipped);
            continue;
        }
        // 在实际拉取并送入 PlaySoundW 之前先举起短窗口 TTS 护盾，避免并发 UI 轻音插队
        inner.set_tts_hold_until(Some(Instant::now() + Duration::from_secs(2)));
        let result = play_job(&inner, &mut cache, &job).await;
        if let Ok(r) = &result {
            if !r.muted {
                let hold = Duration::from_millis(r.duration_ms).min(inner.opts.play_hold_max);
                busy_until = Some(Instant::now() + hold + inner.opts.play_gap);
                inner.set_tts_hold_until(busy_until);
            } else {
                inner.set_tts_hold_until(busy_until);
            }
        } else {
            inner.set_tts_hold_until(busy_until);
        }
        let (entries, bytes, skipped) = (cache.len(), cache.total_bytes(), queue.skipped);
        inner.update(|s| {
            s.snap.cache_entries = entries;
            s.snap.cache_bytes = bytes;
            s.snap.plays_skipped = skipped;
            match &result {
                Ok(r) => {
                    if !r.muted {
                        s.snap.plays += 1;
                        if r.from_cache {
                            s.snap.cache_hits += 1;
                        } else {
                            s.snap.downloads += 1;
                        }
                    }
                    s.snap.last_play_error = None;
                    s.snap.last_play_note = r.note.clone();
                }
                Err(e) => s.snap.last_play_error = Some(e.clone()),
            }
        });
        match job.label {
            Some(label) => inner.emit_ui(NotifyUiEvent::Played { label, result }),
            None => {
                if let Err(e) = &result {
                    eprintln!("[notify] {e}");
                }
                inner.repaint();
            }
        }
    }
}

async fn play_job(
    inner: &Inner,
    cache: &mut AudioCache,
    job: &PlayJob,
) -> Result<PlayReport, String> {
    let path = resolve_audio_path(&job.url, &inner.api.base_url)?;
    let gain = volume_to_gain(job.volume);
    if gain <= 0.0 {
        return Ok(PlayReport {
            bytes: 0,
            from_cache: false,
            scaled: false,
            muted: true,
            note: Some("音量为 0，已静音".to_string()),
            duration_ms: 0,
        });
    }
    let (raw, from_cache) = match cache.get(&path) {
        Some(b) => (b, true),
        None => {
            let fetched = fetch_audio(inner, &path).await?;
            // ★ 先确认是可播放的 WAV 再进缓存，避免把错误页缓存下来反复失败
            parse_wav(&fetched).map_err(|e| format!("音频无法播放：{}", e.message_zh()))?;
            let arc = Arc::new(fetched);
            cache.insert(path.clone(), Arc::clone(&arc));
            (arc, false)
        }
    };
    let prepared = prepare_wav_for_playback(&raw, gain)
        .map_err(|e| format!("音频无法播放：{}", e.message_zh()))?;
    let note = if !prepared.format.supports_gain() && (gain - 1.0).abs() > 1e-6 {
        let n = format!(
            "该音频为 {}，不支持按音量缩放，已按原音量播放",
            prepared.format.describe_zh()
        );
        eprintln!("[notify] {n}");
        Some(n)
    } else {
        None
    };
    let bytes = prepared.bytes.len();
    let duration_ms = prepared.duration.as_millis().min(u64::MAX as u128) as u64;
    inner.backend.play(prepared.bytes)?;
    Ok(PlayReport {
        bytes,
        from_cache,
        scaled: prepared.scaled,
        muted: false,
        note,
        duration_ms,
    })
}

async fn fetch_audio(inner: &Inner, path: &str) -> Result<Vec<u8>, String> {
    let fut = async {
        // ★ 响应头也按音频超时等：万一内核在首次取音频时才现场合成，不至于被连接超时误杀
        let resp = open_request(
            &inner.api,
            path,
            "audio/wav, audio/*;q=0.9, */*;q=0.5",
            inner.opts.audio_timeout,
        )
        .await
        .map_err(|e| format!("下载提示音失败：{}", e.message()))?;
        let status = resp.status();
        let declared = header_str(&resp, http::header::CONTENT_LENGTH)
            .trim()
            .parse::<u64>()
            .ok();
        if declared.is_some_and(|n| n > MAX_WAV_BYTES as u64) {
            return Err(format!(
                "下载提示音失败：音频超过 {} MB 上限",
                MAX_WAV_BYTES / 1024 / 1024
            ));
        }
        let body = read_body_limited(resp.into_body(), MAX_WAV_BYTES)
            .await
            .map_err(|e| format!("下载提示音失败：{e}"))?;
        if !status.is_success() {
            return Err(describe_http_failure(status, &body, "下载提示音"));
        }
        Ok(body)
    };
    tokio::time::timeout(inner.opts.audio_timeout, fut)
        .await
        .map_err(|_| {
            format!(
                "下载提示音超时（{} 秒）",
                inner.opts.audio_timeout.as_secs().max(1)
            )
        })?
}

#[cfg(test)]
mod ion_cue_service_tests {
    use super::*;

    fn test_inner() -> (Arc<Inner>, std_mpsc::Receiver<Vec<u8>>) {
        let (play_tx, play_rx) = std_mpsc::channel();
        let (ui_tx, _ui_rx) = std_mpsc::channel();
        let inner = Arc::new(Inner {
            api: ApiClientConfig::new("http://127.0.0.1:7310".to_string(), None, None),
            opts: NotifyOptions::default(),
            backend: PlaybackBackend::Capture(play_tx),
            prefs_dir: None,
            shared: Mutex::new(Shared::default()),
            ui_tx,
            repaint: None,
            shutdown: AtomicBool::new(false),
            wake: Notify::new(),
        });
        (inner, play_rx)
    }

    #[test]
    fn ion_cue_service_respects_default_mute_tts_hold_and_embedded_playback() {
        let (inner, play_rx) = test_inner();
        let t0 = Instant::now();

        // 默认静音：不调用后端播放
        assert_eq!(
            inner.try_play_ion_cue_at(IonAudioCue::EchoHit, 1, false, t0),
            Err(IonAudioSkipReason::Disabled)
        );
        assert!(play_rx.try_recv().is_err());

        // 开启轻音反馈，但 TTS 正在 play_hold 期间：严禁掐断人声
        inner.update(|s| {
            s.ion_audio_cfg = IonUiAudioConfig {
                enabled: true,
                volume: 70,
                do_not_disturb: false,
            };
        });
        inner.set_tts_hold_until(Some(t0 + Duration::from_secs(6)));
        assert_eq!(
            inner.try_play_ion_cue_at(
                IonAudioCue::EchoHit,
                1,
                false,
                t0 + Duration::from_secs(1)
            ),
            Err(IonAudioSkipReason::TtsSpeaking)
        );
        assert!(play_rx.try_recv().is_err());

        // TTS 结束后正常播放编译期内嵌 WAV
        inner.set_tts_hold_until(None);
        assert_eq!(
            inner.try_play_ion_cue_at(
                IonAudioCue::TaskDelivered,
                1,
                false,
                t0 + Duration::from_secs(7)
            ),
            Ok(())
        );
        let captured = play_rx
            .try_recv()
            .expect("enabled ION cue must emit prepared WAV bytes");
        assert!(parse_wav(&captured).is_ok());
    }

    #[test]
    fn notify_service_persists_ion_ui_audio_config_across_restart() {
        let dir = std::env::temp_dir().join(format!("as-notify-persist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("desktop-prefs.json"), r#"{"theme":"agentsoul-ion"}"#).unwrap();

        let (tx1, _rx1) = std_mpsc::channel();
        let svc1 = NotifyService::start_with_prefs_dir(
            "http://127.0.0.1:7310",
            None,
            None,
            PlaybackBackend::Capture(tx1),
            NotifyOptions::default(),
            Some(dir.clone()),
        )
        .unwrap();
        // 初次启动默认静音
        assert!(!svc1.ion_ui_audio_config().enabled);
        // 触发调用在默认静音下保持静默
        assert_eq!(
            svc1.trigger_ion_cue(IonAudioCue::EchoHit, false),
            Err(IonAudioSkipReason::Disabled)
        );
        assert_eq!(
            svc1.trigger_ion_cue_batch(IonAudioCue::MemoryWrite, 0, false),
            Err(IonAudioSkipReason::EmptyBatch)
        );

        let updated = IonUiAudioConfig {
            enabled: true,
            volume: 60,
            do_not_disturb: false,
        };
        svc1.set_ion_ui_audio_config(updated);
        assert_eq!(svc1.ion_ui_audio_config(), updated);
        svc1.shutdown();

        // 重启后从 desktop-prefs.json 恢复开关与音量
        let (tx2, _rx2) = std_mpsc::channel();
        let svc2 = NotifyService::start_with_prefs_dir(
            "http://127.0.0.1:7310",
            None,
            None,
            PlaybackBackend::Capture(tx2),
            NotifyOptions::default(),
            Some(dir.clone()),
        )
        .unwrap();
        assert_eq!(svc2.ion_ui_audio_config(), updated);
        svc2.shutdown();

        let raw = std::fs::read_to_string(dir.join("desktop-prefs.json")).unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(val.get("theme").and_then(|v| v.as_str()), Some("agentsoul-ion"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_event_paths_dispatch_four_ion_cues_respecting_gate() {
        let (inner, play_rx) = test_inner();
        let (job_tx, mut job_rx) = mpsc::unbounded_channel();
        let t0 = Instant::now();

        let make_ev = |seq: u64, kind: &str| {
            NotifyEvent::from_json_str(&format!(
                r#"{{"type":"notify","seq":{seq},"kind":"{kind}","sink":"native","ts":1733240000000}}"#
            ))
            .unwrap()
        };

        // 1. 默认静音：4 类真实事件经过 handle_event_with_focus 均不出声
        for (i, kind) in ["echo_hit", "memory_write", "stage_complete", "soft_reminder"]
            .iter()
            .enumerate()
        {
            handle_event_with_focus(
                &inner,
                make_ev(i as u64 + 1, kind),
                &job_tx,
                false,
                Some(t0),
            );
        }
        assert!(play_rx.try_recv().is_err(), "muted by default must emit 0 WAVs");

        // 开启开关
        inner.update(|s| {
            s.ion_audio_cfg = IonUiAudioConfig {
                enabled: true,
                volume: 70,
                do_not_disturb: false,
            };
        });

        // 2. Focus 模式静音：所有事件静默丢弃
        handle_event_with_focus(&inner, make_ev(10, "echo_hit"), &job_tx, true, Some(t0));
        assert!(play_rx.try_recv().is_err(), "focus mode must mute ION cues");

        // 3. 免打扰静音
        inner.update(|s| s.ion_audio_cfg.do_not_disturb = true);
        handle_event_with_focus(&inner, make_ev(11, "memory_write"), &job_tx, false, Some(t0));
        assert!(play_rx.try_recv().is_err(), "DND must mute ION cues");
        inner.update(|s| s.ion_audio_cfg.do_not_disturb = false);

        // 4. 正常逐条触发 4 类真实生产事件路径（跨开单通道占用 + 各自冷却窗口）
        let events = [
            (0u64, "echo_hit"),
            (2, "memory_write"),
            (5, "stage_complete"),
            (10, "soft_reminder"),
        ];
        for (idx, (sec_off, kind)) in events.iter().enumerate() {
            handle_event_with_focus(
                &inner,
                make_ev(20 + idx as u64, kind),
                &job_tx,
                false,
                Some(t0 + Duration::from_secs(*sec_off)),
            );
            let wav = play_rx
                .try_recv()
                .unwrap_or_else(|_| panic!("event path {kind} should emit ION WAV"));
            assert!(parse_wav(&wav).is_ok());
        }

        // 5. 同冷却期内再次触发 EchoHit（3s 冷却）被门控拦截
        handle_event_with_focus(
            &inner,
            make_ev(30, "echo_hit"),
            &job_tx,
            false,
            Some(t0 + Duration::from_secs(1)),
        );
        assert!(play_rx.try_recv().is_err(), "EchoHit cooldown must suppress replay");

        // 6. 批处理路径：多条 memory_write 在同一批次中至多响一次；若批次内含 TTS/内核音频则避让
        let t_batch = t0 + Duration::from_secs(50);
        handle_events_batch(
            &inner,
            vec![
                make_ev(40, "memory_write"),
                make_ev(41, "memory_write"),
                make_ev(42, "memory_write"),
            ],
            &job_tx,
            false,
            Some(t_batch),
        );
        assert!(play_rx.try_recv().is_ok(), "batch should emit once");
        assert!(play_rx.try_recv().is_err(), "batch must not emit multiple WAVs");

        // 批次含内核 TTS 音频：主动举起 play_hold，同批或紧邻 ION 轻音必须避让
        let t_tts = t0 + Duration::from_secs(100);
        let tts_ev = NotifyEvent::from_json_str(
            r#"{"type":"notify","seq":50,"kind":"done","sink":"native","audio":{"url":"/api/notify/audio/tts1","volume":70,"mode":"tts"}}"#,
        )
        .unwrap();
        handle_events_batch(
            &inner,
            vec![tts_ev, make_ev(51, "task_delivered")],
            &job_tx,
            false,
            Some(t_tts),
        );
        assert!(job_rx.try_recv().is_ok(), "kernel audio job should still be queued");
        assert!(
            play_rx.try_recv().is_err(),
            "ION cue must duck when kernel TTS/audio job is active in batch"
        );

        // 7. 生产实时路径（now_override = None）经由轻量句柄直接路由到 trigger_ion_cue / trigger_ion_cue_batch，
        //    且轻量句柄析构绝不会触发 shutdown
        let (live_inner, live_play_rx) = test_inner();
        let (live_job_tx, _live_job_rx) = mpsc::unbounded_channel();
        live_inner.update(|s| {
            s.ion_audio_cfg = IonUiAudioConfig {
                enabled: true,
                volume: 70,
                do_not_disturb: false,
            };
        });
        handle_event_with_focus(&live_inner, make_ev(60, "task_delivered"), &live_job_tx, false, None);
        assert!(
            !live_inner.is_shutdown(),
            "cue handle drop must never shut down service"
        );
        let live_wav = live_play_rx
            .try_recv()
            .expect("live handle_event path must emit TaskDelivered WAV");
        assert!(parse_wav(&live_wav).is_ok());

        handle_events_batch(
            &live_inner,
            vec![make_ev(61, "soft_reminder"), make_ev(62, "soft_reminder")],
            &live_job_tx,
            false,
            None,
        );
        assert!(
            !live_inner.is_shutdown(),
            "batch cue handle drop must never shut down service"
        );
        assert!(
            live_play_rx.try_recv().is_err(),
            "channel busy from TaskDelivered (1560ms) must block overlapping SoftReminder"
        );
    }
}
