//! Powertools 后台取数：独立的单线程 Tokio 运行时 + 通道，界面线程只投递请求、每帧非阻塞收结果。
//!
//! ★ 复用 `api::http_request`（本机 HTTP/1.1、自动带 `X-Soul-Token`），但不往 `ApiHub` 里加事件枚举，
//!   新功能整体落在独立模块里，与并行分支对 `api.rs` 的改动互不干扰。
//! ★ 旧版内核没有 `/api/powertools/*`：404/405/501、或返回 HTML 兜底页时统一归为 `Unsupported`，
//!   上层据此显示体面的提示并大幅退避，不会刷屏重试。

use super::models::{EventsResponse, LiveResponse, OverviewResponse, PricingTable};
use crate::api::{http_request, ApiClientConfig};
use http::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Runtime;

/// 一次取数失败的原因（不含请求体或令牌）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// 内核没有这个接口（旧版本）
    Unsupported,
    /// 本端没有可用的后台运行时（初始化失败或测试用离线客户端）
    Offline,
    /// 连接失败、超时
    Network(String),
    /// 非 2xx，或业务回执 `ok:false`
    Http { status: u16, message: String },
    /// 响应不是约定的 JSON
    Decode(String),
}

impl FetchError {
    pub fn is_unsupported(&self) -> bool {
        matches!(self, FetchError::Unsupported)
    }

    /// 面向用户的一行说明。
    pub fn summary(&self) -> String {
        match self {
            FetchError::Unsupported => "当前内核没有提供 Powertools 接口".to_string(),
            FetchError::Offline => "后台取数通道不可用".to_string(),
            FetchError::Network(m) => format!("无法连接内核：{}", clip(m, 120)),
            FetchError::Http { status, message } => {
                if message.is_empty() {
                    format!("内核返回 HTTP {status}")
                } else {
                    format!("内核返回 HTTP {status}：{}", clip(message, 120))
                }
            }
            FetchError::Decode(m) => format!("响应格式不符：{}", clip(m, 120)),
        }
    }
}

fn clip(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

/// 按 UTF-16 码元截断（与内核 `v.length` 同口径），不切开代理对。
pub fn clip_utf16(s: &str, max_units: usize) -> String {
    let mut used = 0;
    s.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= max_units
        })
        .collect()
}

/// 请求事件页的查询参数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventsQuery {
    pub q: String,
    pub model: String,
    pub status: String,
    pub source: String,
    /// 附加参数：只看某个会话（精确匹配）
    pub session_id: String,
    /// 附加参数：只看缓存骤降（下发 `cacheDrop=1`）
    pub cache_drop: bool,
    pub limit: u32,
    pub before: Option<String>,
}

impl EventsQuery {
    /// 内核 `limit` 只收 1–200，超出直接 400（docs 3 节）。
    pub const MAX_LIMIT: u32 = 200;

    /// `q` 的上限（内核按 JS 字符串长度即 UTF-16 码元计，超出或含控制字符直接 400）。
    pub const MAX_Q_UTF16: usize = 200;

    /// 生成 `?q=..&model=..`：空值与 `all` 不下发，`limit` 夹在 1–200。
    pub fn to_query_string(&self) -> String {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        let q = clip_utf16(&self.q.replace(char::is_control, " "), Self::MAX_Q_UTF16);
        let q = q.trim();
        if !q.is_empty() {
            ser.append_pair("q", q);
        }
        for (k, v) in [
            ("model", self.model.trim()),
            ("status", self.status.trim()),
            ("source", self.source.trim()),
        ] {
            if !v.is_empty() && !v.eq_ignore_ascii_case("all") {
                ser.append_pair(k, v);
            }
        }
        let sid = self.session_id.trim();
        if !sid.is_empty() {
            ser.append_pair("sessionId", sid);
        }
        if self.cache_drop {
            ser.append_pair("cacheDrop", "1");
        }
        ser.append_pair("limit", &self.limit.clamp(1, Self::MAX_LIMIT).to_string());
        if let Some(b) = self.before.as_deref().filter(|b| !b.trim().is_empty()) {
            ser.append_pair("before", b.trim());
        }
        ser.finish()
    }
}

/// 投递给后台的请求。
#[derive(Debug, Clone)]
pub enum PtRequest {
    Live {
        session_id: Option<String>,
    },
    Overview {
        range: String,
    },
    Events(EventsQuery),
    PricingGet,
    /// 整表或部分更新（例如 `{"mode":"discount"}`）
    PricingPost {
        body: Value,
    },
}

/// 后台回送的结果，`seq` 用于丢弃过期响应。
#[derive(Debug, Clone)]
pub enum PtEvent {
    Live {
        seq: u64,
        result: Result<LiveResponse, FetchError>,
    },
    Overview {
        seq: u64,
        result: Result<OverviewResponse, FetchError>,
    },
    Events {
        seq: u64,
        result: Result<EventsResponse, FetchError>,
    },
    Pricing {
        seq: u64,
        saved: bool,
        result: Result<PricingTable, FetchError>,
    },
}

pub struct PtClient {
    rt: Option<Runtime>,
    cfg: Arc<ApiClientConfig>,
    tx: Sender<PtEvent>,
    rx: Receiver<PtEvent>,
    repaint: Arc<Mutex<Option<egui::Context>>>,
}

impl PtClient {
    pub fn new(base_url: &str, token: Option<String>) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("as-powertools-net")
            .build()
            .ok();
        Self::with_runtime(rt, base_url, token)
    }

    /// 不建运行时的离线客户端：所有请求立刻以 `Offline` 回送（单元测试与无头渲染用，绝不发网络请求）。
    pub fn offline() -> Self {
        Self::with_runtime(None, "http://127.0.0.1:7310", None)
    }

    fn with_runtime(rt: Option<Runtime>, base_url: &str, token: Option<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            rt,
            cfg: Arc::new(ApiClientConfig::new(
                base_url.to_string(),
                token,
                crate::config::discover_app_root(),
            )),
            tx,
            rx,
            repaint: Arc::new(Mutex::new(None)),
        }
    }

    pub fn attach_ctx(&self, ctx: &egui::Context) {
        if let Ok(mut g) = self.repaint.lock() {
            if g.is_none() {
                *g = Some(ctx.clone());
            }
        }
    }

    /// 内核地址（启动时已由 `config::validate_target_url` 校验为本机回环）。
    pub fn base_url(&self) -> &str {
        &self.cfg.base_url
    }

    pub fn try_recv(&self) -> Option<PtEvent> {
        self.rx.try_recv().ok()
    }

    pub fn request(&self, seq: u64, req: PtRequest) {
        let Some(rt) = self.rt.as_ref() else {
            let _ = self.tx.send(offline_event(seq, &req));
            return;
        };
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint);
        rt.spawn(async move {
            let ev = execute(&cfg, seq, req).await;
            let _ = tx.send(ev);
            if let Ok(g) = repaint.lock() {
                if let Some(ctx) = g.as_ref() {
                    crate::frame_scheduler::request_repaint_if_visible(ctx);
                }
            }
        });
    }
}

fn offline_event(seq: u64, req: &PtRequest) -> PtEvent {
    let err = FetchError::Offline;
    match req {
        PtRequest::Live { .. } => PtEvent::Live {
            seq,
            result: Err(err),
        },
        PtRequest::Overview { .. } => PtEvent::Overview {
            seq,
            result: Err(err),
        },
        PtRequest::Events(_) => PtEvent::Events {
            seq,
            result: Err(err),
        },
        PtRequest::PricingGet => PtEvent::Pricing {
            seq,
            saved: false,
            result: Err(err),
        },
        PtRequest::PricingPost { .. } => PtEvent::Pricing {
            seq,
            saved: true,
            result: Err(err),
        },
    }
}

fn encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

async fn execute(cfg: &ApiClientConfig, seq: u64, req: PtRequest) -> PtEvent {
    const GET_TIMEOUT: Duration = Duration::from_secs(8);
    match req {
        PtRequest::Live { session_id } => {
            let path = match session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(sid) => format!("/api/powertools/live?sessionId={}", encode(sid)),
                None => "/api/powertools/live".to_string(),
            };
            let result = fetch_json(cfg, Method::GET, &path, None, Duration::from_secs(4)).await;
            PtEvent::Live { seq, result }
        }
        PtRequest::Overview { range } => {
            let path = format!("/api/powertools/overview?range={}", encode(&range));
            let result = fetch_json(cfg, Method::GET, &path, None, GET_TIMEOUT).await;
            PtEvent::Overview { seq, result }
        }
        PtRequest::Events(q) => {
            let path = format!("/api/powertools/events?{}", q.to_query_string());
            let result = fetch_json(cfg, Method::GET, &path, None, GET_TIMEOUT).await;
            PtEvent::Events { seq, result }
        }
        PtRequest::PricingGet => {
            let result = fetch_json(
                cfg,
                Method::GET,
                "/api/powertools/pricing",
                None,
                GET_TIMEOUT,
            )
            .await;
            PtEvent::Pricing {
                seq,
                saved: false,
                result,
            }
        }
        PtRequest::PricingPost { body } => {
            let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
            let result = fetch_json(
                cfg,
                Method::POST,
                "/api/powertools/pricing",
                Some(bytes),
                GET_TIMEOUT,
            )
            .await;
            PtEvent::Pricing {
                seq,
                saved: true,
                result,
            }
        }
    }
}

/// 发请求并按约定解析；错误分类见 [`classify_response`]。
async fn fetch_json<T: DeserializeOwned>(
    cfg: &ApiClientConfig,
    method: Method,
    path: &str,
    body: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<T, FetchError> {
    match http_request(cfg, method, path, body, timeout).await {
        Err(e) => Err(FetchError::Network(e)),
        Ok((status, bytes)) => classify_response::<T>(status, &bytes),
    }
}

/// 把 HTTP 状态与响应体归类成数据或 [`FetchError`]（纯函数，便于单测）。
pub fn classify_response<T: DeserializeOwned>(
    status: StatusCode,
    body: &[u8],
) -> Result<T, FetchError> {
    let code = status.as_u16();
    if matches!(code, 404 | 405 | 501) {
        return Err(FetchError::Unsupported);
    }
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim_start();
    // 旧版内核可能把未知路径兜底成网页
    if trimmed.starts_with('<') {
        return Err(FetchError::Unsupported);
    }
    let parsed: Result<Value, _> = serde_json::from_slice(body);
    if !status.is_success() {
        let message = parsed
            .as_ref()
            .ok()
            .and_then(|v| {
                v.get("error")
                    .or_else(|| v.get("message"))
                    .and_then(|x| x.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_default();
        return Err(FetchError::Http {
            status: code,
            message,
        });
    }
    let value = parsed.map_err(|e| FetchError::Decode(e.to_string()))?;
    if value.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let message = value
            .get("error")
            .or_else(|| value.get("message"))
            .and_then(|x| x.as_str())
            .unwrap_or("ok:false")
            .to_string();
        return Err(FetchError::Http {
            status: code,
            message,
        });
    }
    if !value.is_object() {
        return Err(FetchError::Decode("顶层不是 JSON 对象".to_string()));
    }
    serde_json::from_value::<T>(value).map_err(|e| FetchError::Decode(e.to_string()))
}

// ═════════════════════════════════════════════════════════════════════════════
// 轮询调度与退避
// ═════════════════════════════════════════════════════════════════════════════

/// `/api/powertools/live` 的轮询调度：回合进行中 1 秒、空闲 5 秒；失败指数退避；接口不存在时 2 分钟才复查一次。
/// 时间统一用 egui 的 `input.time`（秒），便于测试。
#[derive(Debug, Clone, PartialEq)]
pub struct PollScheduler {
    pub next_at: f64,
    pub in_flight: bool,
    pub sent_at: f64,
    pub failures: u32,
    pub unsupported: bool,
}

impl Default for PollScheduler {
    fn default() -> Self {
        Self {
            next_at: 0.0,
            in_flight: false,
            sent_at: 0.0,
            failures: 0,
            unsupported: false,
        }
    }
}

impl PollScheduler {
    pub const FAST_SECS: f64 = 1.0;
    pub const IDLE_SECS: f64 = 5.0;
    pub const MAX_BACKOFF_SECS: f64 = 60.0;
    pub const UNSUPPORTED_RETRY_SECS: f64 = 120.0;
    /// 在途请求超过这么久仍没回音就视为丢失（底层已有 4 秒超时，这里只是兜底）。
    pub const IN_FLIGHT_GUARD_SECS: f64 = 15.0;

    /// 第 `n` 次连续失败后的等待：5、10、20、40、60、60……秒。
    pub fn backoff_secs(failures: u32) -> f64 {
        let n = failures.max(1).min(16) as i32;
        (Self::IDLE_SECS * 2f64.powi(n - 1)).min(Self::MAX_BACKOFF_SECS)
    }

    pub fn due(&mut self, now: f64) -> bool {
        if self.in_flight && now - self.sent_at > Self::IN_FLIGHT_GUARD_SECS {
            self.in_flight = false;
        }
        !self.in_flight && now >= self.next_at
    }

    pub fn mark_sent(&mut self, now: f64) {
        self.in_flight = true;
        self.sent_at = now;
    }

    /// 成功后按给定间隔（秒）排下一次：间隔来自 [`LiveResponse::poll_interval_secs`]
    /// （内核 `polling` 优先，缺省回合中 [`Self::FAST_SECS`]、空闲 [`Self::IDLE_SECS`]），这里再夹一次 0.5–60 秒。
    ///
    /// [`LiveResponse::poll_interval_secs`]: super::models::LiveResponse::poll_interval_secs
    pub fn on_success_after(&mut self, now: f64, interval_secs: f64) {
        self.in_flight = false;
        self.failures = 0;
        self.unsupported = false;
        let interval = if interval_secs.is_finite() {
            interval_secs.clamp(0.5, 60.0)
        } else {
            Self::IDLE_SECS
        };
        self.next_at = now + interval;
    }

    pub fn on_failure(&mut self, now: f64, err: &FetchError) {
        self.in_flight = false;
        if err.is_unsupported() {
            self.unsupported = true;
            self.failures = 0;
            self.next_at = now + Self::UNSUPPORTED_RETRY_SECS;
        } else {
            self.failures = self.failures.saturating_add(1);
            self.next_at = now + Self::backoff_secs(self.failures);
        }
    }

    /// 会话切换、回合开始/结束等事件：没有在途请求且没有处于退避期时立即取一次。
    pub fn poke(&mut self, now: f64) {
        if !self.in_flight && self.failures == 0 && !self.unsupported {
            self.next_at = self.next_at.min(now);
        }
    }

    /// 距离下次到期还有多久（用于 `request_repaint_after`）。
    pub fn wait_secs(&self, now: f64) -> Option<f64> {
        if self.in_flight {
            None
        } else {
            Some((self.next_at - now).max(0.0))
        }
    }
}

/// 一份按需拉取的数据及其加载状态。`seq` 只接收最新一次请求的回包，旧回包直接丢弃。
#[derive(Debug, Clone)]
pub struct Fetchable<T> {
    pub data: Option<T>,
    pub loading: bool,
    pub error: Option<FetchError>,
    pub seq: u64,
    pub fetched_at: Option<f64>,
    /// 连续失败次数与下次允许自动重试的时间（手动刷新不受限制）
    pub failures: u32,
    pub retry_at: f64,
}

impl<T> Default for Fetchable<T> {
    fn default() -> Self {
        Self {
            data: None,
            loading: false,
            error: None,
            seq: 0,
            fetched_at: None,
            failures: 0,
            retry_at: 0.0,
        }
    }
}

impl<T> Fetchable<T> {
    /// 自动重试的退避：10、20、40、80、120、120……秒。
    pub const RETRY_BASE_SECS: f64 = 10.0;
    pub const RETRY_MAX_SECS: f64 = 120.0;

    pub fn begin(&mut self, seq: u64) {
        self.seq = seq;
        self.loading = true;
    }

    /// 接收回包；不是最新请求的回包返回 `false` 并忽略。
    pub fn accept(&mut self, seq: u64, result: Result<T, FetchError>, now: f64) -> bool {
        if seq != self.seq {
            return false;
        }
        self.loading = false;
        match result {
            Ok(d) => {
                self.data = Some(d);
                self.error = None;
                self.fetched_at = Some(now);
                self.failures = 0;
                self.retry_at = 0.0;
            }
            Err(e) => {
                self.failures = self.failures.saturating_add(1);
                let n = self.failures.min(16) as i32;
                self.retry_at =
                    now + (Self::RETRY_BASE_SECS * 2f64.powi(n - 1)).min(Self::RETRY_MAX_SECS);
                self.error = Some(e);
            }
        }
        true
    }

    pub fn unsupported(&self) -> bool {
        self.error
            .as_ref()
            .map(|e| e.is_unsupported())
            .unwrap_or(false)
    }

    /// 从未成功拉取，或距上次成功超过 `max_age` 秒。
    pub fn is_stale(&self, now: f64, max_age: f64) -> bool {
        match self.fetched_at {
            None => true,
            Some(at) => now - at > max_age,
        }
    }

    /// 是否该自动拉取：未在加载；接口存在；失败后已过退避期；数据缺失或过期。
    pub fn wants_auto_fetch(&self, now: f64, max_age: f64) -> bool {
        if self.loading || self.unsupported() {
            return false;
        }
        if self.error.is_some() && now < self.retry_at {
            return false;
        }
        self.data.is_none() || self.error.is_some() || self.is_stale(now, max_age)
    }
}
