//! 远程灵魂（ACP，FFI 18）：App 作为 ACP 客户端，经 WebSocket 连到电脑上的 soul，手机只当界面。契约见 `UI-CONTRACT.md` §1.18。
//!
//! - 协议层在 `soul_llm::acp`（dshgo）：JSON-RPC、v1 类型、时间线归并 `fold`、WebSocket 传输 `WsLink`、
//!   断线退避重连 `RemoteClient`（接回模式用 `Manual`，重连后由这里恢复当前会话）。
//! - 这里只做 FFI：方法、观察者和拉取队列、时间线的 key、审批和表单规则、错误映射、连接状态、前后台。
//! - 远程模式不写手机的账本和会话，也不把远程内容落盘；只写 `config/link.json` 里的地址（不含凭证），以及 `remoteSetToken` 存进密钥柜的凭证。
//!
//! 审批规则（解析 §6）：手机只发「允许一次 / 拒绝一次」，「总是允许 / 总是拒绝」从不发送也不代选；对方没给「拒绝一次」时，
//! 拒绝走取消这一轮的路子（规范只在客户端取消回合时用 `cancelled`）。
//!
//! 前后台（K1）：切到后台超过 30 秒就断开（`Paused`），回前台自动重连并恢复当前会话。
//!
//! 定时同步（§1.19 D，见 `hub.rs` 模块注释）：间隔取 `config/link.json` 顶层的 `remoteSyncIntervalSecs`（兼容旧的 `remote.syncIntervalSecs`；
//! 默认 60 秒；0 表示不定时补拉，回合收尾后的那次照做；手改文件写的 1–9 按 10 秒算，最长 3600 秒）。
//! 引擎第一次用到时读一次、每次 `remoteConnect` 再读；FFI 20 起 `setRemoteSyncInterval` 可改，连着时立即生效。

mod hub;
pub(crate) mod map;
pub mod observer;
pub(crate) mod timeline;
pub mod types;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use soul_llm::acp::remote::{Backoff, Reattach, RemoteClient, RemoteOptions};
use soul_llm::acp::transport::AcpLink;
use soul_llm::acp::types::{EmptyCapability, InitializeRequest};
use soul_llm::acp::ws::{TokenHeader, WsAuth, WsLink, WsPolicy, WsTarget};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use self::hub::{Hub, HubInit, StatusChange, StatusSink, info_of};
use self::map::{acp_error, check_auth, check_request_id, error_code};
pub use self::observer::{RemoteEvent, RemoteEventQueue, RemoteObserver};
use self::hub::{SyncClock, SyncPolicy};
pub use self::types::*;
use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::link::{LinkKind, LinkTarget};
use crate::types::UserInput;

/// ACP 专用凭证在密钥柜里的槽位（`remoteSetToken`）。
pub(crate) const ACP_SLOT: &str = "link:acp";
/// 切到后台多久以后断开。
pub const PAUSE_AFTER_MS: u64 = 30_000;
/// 定时同步的默认间隔（秒）。
pub const SYNC_INTERVAL_SECS: u32 = 60;

/// `remote.syncIntervalSecs` → 毫秒：None 用默认，0 关掉，其余夹到 10..=3600 秒。
fn sync_interval_ms(secs: Option<u32>) -> u64 {
    match secs.unwrap_or(SYNC_INTERVAL_SECS) {
        0 => 0,
        s => u64::from(s.clamp(10, 3600)) * 1000,
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn now_iso() -> String {
    soul_core::clock::now_local_iso()
}

#[derive(Debug, Clone)]
struct RtState {
    state: RemoteState,
    url: Option<String>,
    protection: Option<RemoteProtection>,
    agent_name: Option<String>,
    agent_version: Option<String>,
    last_ok_at: Option<String>,
    error_code: Option<String>,
    error_detail: Option<String>,
    retry_in_ms: Option<u64>,
    current_session: Option<String>,
    /// 第几次 `remoteConnect`：慢的旧连接回来时据此作废。
    attempt: u64,
}

impl Default for RtState {
    fn default() -> Self {
        Self {
            state: RemoteState::Disconnected,
            url: None,
            protection: None,
            agent_name: None,
            agent_version: None,
            last_ok_at: None,
            error_code: None,
            error_detail: None,
            retry_in_ms: None,
            current_session: None,
            attempt: 0,
        }
    }
}

/// 引擎上的远程灵魂运行态（只在内存里）。
pub(crate) struct RemoteRuntime {
    st: Mutex<RtState>,
    hub: Mutex<Option<Arc<Hub>>>,
    /// 切后台后等着断开的计时器。
    pause_timer: Mutex<Option<CancellationToken>>,
    /// 切后台多久以后断开（测试可以调短）。
    pause_after_ms: AtomicU64,
    /// 重连退避的起点（测试可以调短）。
    backoff_ms: AtomicU64,
    /// 定时同步的间隔（0 = 不定时补拉），连着的远程灵魂共用：改了立即生效。
    sync_clock: Arc<SyncClock>,
    /// `sync_clock` 已经从 link.json 读过。
    sync_loaded: AtomicBool,
    /// 回合收尾后补拉一次（只有测试会关掉）。
    sync_after_turn: AtomicBool,
}

impl Default for RemoteRuntime {
    fn default() -> Self {
        Self {
            st: Mutex::new(RtState::default()),
            hub: Mutex::new(None),
            pause_timer: Mutex::new(None),
            pause_after_ms: AtomicU64::new(PAUSE_AFTER_MS),
            backoff_ms: AtomicU64::new(1_000),
            sync_clock: Arc::new(SyncClock::new(sync_interval_ms(None))),
            sync_loaded: AtomicBool::new(false),
            sync_after_turn: AtomicBool::new(true),
        }
    }
}

impl RemoteRuntime {
    /// 定时同步的间隔；第一次用到时从 link.json 读（宽松夹值）。
    fn sync_clock(&self, inner: &Inner) -> &Arc<SyncClock> {
        if !self.sync_loaded.load(Ordering::SeqCst) {
            self.load_sync_interval(inner);
        }
        &self.sync_clock
    }

    /// 从 link.json 读间隔（宽松夹值）。
    fn load_sync_interval(&self, inner: &Inner) {
        self.sync_clock.set(sync_interval_ms(crate::link::sync_interval_secs(inner)));
        self.sync_loaded.store(true, Ordering::SeqCst);
    }

    fn hub(&self) -> Option<Arc<Hub>> {
        lock(&self.hub).clone()
    }

    /// 当前连接；没连上报 `Gate(ACP_CLOSED)`。
    fn live(&self) -> Result<Arc<Hub>, SoulError> {
        self.hub().ok_or_else(|| SoulError::Gate { code: "ACP_CLOSED".into(), detail: "还没连上电脑上的灵魂".into() })
    }

    fn status(&self, saved_url: Option<String>) -> RemoteStatus {
        let s = lock(&self.st).clone();
        let url = s.url.or(saved_url);
        let protection = s.protection.or_else(|| url.as_deref().map(|u| protection_of(u, None)));
        RemoteStatus {
            state: s.state,
            plaintext: matches!(protection, Some(RemoteProtection::Plaintext)),
            protection,
            url,
            agent_name: s.agent_name,
            agent_version: s.agent_version,
            last_ok_at: s.last_ok_at,
            error_code: s.error_code,
            error_detail: s.error_detail,
            retry_in_ms: s.retry_in_ms,
            current_session_id: s.current_session,
        }
    }

    fn is_current(&self, hub: &Hub) -> bool {
        lock(&self.hub).as_ref().is_some_and(|h| std::ptr::eq(Arc::as_ptr(h), hub))
    }

    fn options(&self) -> RemoteOptions {
        let mut o = RemoteOptions::new(initialize_request());
        o.reattach = Reattach::Manual;
        let ms = self.backoff_ms.load(Ordering::SeqCst).max(1);
        o.backoff = Backoff { initial: Duration::from_millis(ms), max: Duration::from_millis(ms.saturating_mul(30).max(ms)) };
        o
    }

    fn cancel_pause_timer(&self) {
        if let Some(t) = lock(&self.pause_timer).take() {
            t.cancel();
        }
    }

    /// 主动断开（`remoteDisconnect`、取消配对）：不再重连。
    pub(crate) fn disconnect(&self) {
        self.cancel_pause_timer();
        let hub = lock(&self.hub).take();
        {
            let mut s = lock(&self.st);
            s.attempt += 1; // 正在连的作废
            s.state = RemoteState::Disconnected;
            s.error_code = None;
            s.error_detail = None;
            s.retry_in_ms = None;
        }
        if let Some(h) = hub {
            let status = self.status(None);
            h.post(move |o| o.on_connection(status));
            h.close_quietly();
        }
    }

    /// 忘掉内存里记的地址（`remoteDisconnect(forget = true)`）。
    fn forget(&self) {
        let mut s = lock(&self.st);
        s.url = None;
        s.protection = None;
        s.current_session = None;
    }

    /// 引擎关闭：断开，之后不再回调。
    pub(crate) fn shutdown(&self) {
        self.cancel_pause_timer();
        if let Some(h) = lock(&self.hub).take() {
            h.detach();
        }
        let mut s = lock(&self.st);
        s.attempt += 1;
        s.state = RemoteState::Disconnected;
    }

    fn post_status(&self, hub: &Hub) {
        let status = self.status(None);
        hub.post(move |o| o.on_connection(status));
    }

    /// 前后台切换（`setAppVisible`）：切后台超过一阵子就断开（`Paused`），回前台重连并恢复当前会话。
    pub(crate) fn set_visible(self: &Arc<Self>, visible: bool, rt: &tokio::runtime::Handle) {
        if !visible {
            let Some(hub) = self.hub() else { return };
            if !matches!(lock(&self.st).state, RemoteState::Connected | RemoteState::Reconnecting) {
                return;
            }
            let token = CancellationToken::new();
            if let Some(old) = lock(&self.pause_timer).replace(token.clone()) {
                old.cancel();
            }
            let me = self.clone();
            let wait = Duration::from_millis(self.pause_after_ms.load(Ordering::SeqCst));
            rt.spawn(async move {
                tokio::select! {
                    _ = token.cancelled() => {}
                    _ = tokio::time::sleep(wait) => {
                        if !me.is_current(&hub) {
                            return;
                        }
                        hub.close_quietly();
                        {
                            let mut s = lock(&me.st);
                            s.state = RemoteState::Paused;
                            s.retry_in_ms = None;
                        }
                        me.post_status(&hub);
                    }
                }
            });
            return;
        }
        self.cancel_pause_timer();
        let Some(hub) = self.hub() else { return };
        if lock(&self.st).state != RemoteState::Paused {
            return;
        }
        lock(&self.st).state = RemoteState::Reconnecting;
        self.post_status(&hub);
        let me = self.clone();
        rt.spawn(async move {
            match hub.reopen().await {
                Ok(info) => me.changed(&hub, StatusChange::Reconnected(info)),
                Err(e) => me.changed(&hub, StatusChange::GaveUp(e)),
            }
        });
    }
}

impl StatusSink for RemoteRuntime {
    fn changed(&self, hub: &Hub, change: StatusChange) {
        if !self.is_current(hub) {
            return;
        }
        {
            let mut s = lock(&self.st);
            match change {
                StatusChange::Current(sid) => {
                    s.current_session = Some(sid);
                    return;
                }
                StatusChange::Reconnected(info) => {
                    s.state = RemoteState::Connected;
                    s.agent_name = Some(info.agent_name);
                    s.agent_version = Some(info.agent_version);
                    s.last_ok_at = Some(now_iso());
                    s.error_code = None;
                    s.error_detail = None;
                    s.retry_in_ms = None;
                }
                StatusChange::Lost(reason) => {
                    s.state = RemoteState::Reconnecting;
                    s.error_code = Some("ACP_CLOSED".into());
                    s.error_detail = Some(reason.unwrap_or_else(|| "电脑端关闭了连接".into()));
                }
                StatusChange::Reconnecting { delay_ms } => {
                    s.state = RemoteState::Reconnecting;
                    s.retry_in_ms = Some(delay_ms);
                }
                StatusChange::RetryFailed(e) => {
                    s.error_code = Some(error_code(&e));
                    s.error_detail = Some(e.to_string());
                }
                StatusChange::GaveUp(e) => {
                    s.state = RemoteState::Disconnected;
                    s.retry_in_ms = None;
                    s.error_code = Some(error_code(&e));
                    s.error_detail = Some(e.to_string());
                }
            }
        }
        self.post_status(hub);
    }
}

/// 地址的保护等级。
fn protection_of(url: &str, pin: Option<&str>) -> RemoteProtection {
    if url.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("ws://")) {
        RemoteProtection::Plaintext
    } else if pin.is_some_and(|p| !p.trim().is_empty()) {
        RemoteProtection::Pinned
    } else {
        RemoteProtection::PublicCa
    }
}

/// 按 `auth.source` 取凭证（§1.18 A）。
fn resolve_token(inner: &Inner, auth: &RemoteAuth) -> Result<Option<Zeroizing<String>>, SoulError> {
    match auth.source.as_str() {
        SOURCE_NONE => Ok(None),
        SOURCE_ACP => match inner.llm.vault.reveal_slot(ACP_SLOT) {
            Ok(Some(t)) if !t.is_empty() => Ok(Some(t)),
            Ok(_) => Err(SoulError::NotConfigured { code: "REMOTE_TOKEN_MISSING".into(), detail: "还没存 ACP 专用凭证：先调 remoteSetToken".into() }),
            Err(e) => Err(e.into()),
        },
        _ => {
            if !crate::link::is_paired(inner) {
                return Err(SoulError::NotConfigured { code: "LINK_NOT_PAIRED".into(), detail: "还没有连接电脑：先在「连接电脑」里配对".into() });
            }
            crate::link::token(inner).map(Some)
        }
    }
}

/// 建 WebSocket 传输（`soul_llm::acp::ws::WsLink`）：地址、钉子在这里校验；凭证放进 `auth` 指定的头。
fn make_link(inner: &Inner, url: &str, pin: Option<&str>, auth: &RemoteAuth, token: Option<Zeroizing<String>>) -> Result<Arc<dyn AcpLink>, SoulError> {
    let policy = WsPolicy { allow_loopback: inner.config.debug_tools, require_pin: false };
    let target = WsTarget::parse(url, pin, policy).map_err(crate::link::map_err)?;
    let header: Option<Arc<dyn WsAuth>> = match token {
        Some(t) => Some(Arc::new(TokenHeader::new(&auth.header, &auth.prefix, t).map_err(|d| SoulError::invalid("REMOTE_AUTH_INVALID", "header", d))?)),
        None => None,
    };
    Ok(Arc::new(WsLink::new(target, header).map_err(crate::link::map_err)?))
}

/// 握手请求：v1，不开 fs / terminal，`form`、`url` 两种提问都声明。
fn initialize_request() -> InitializeRequest {
    let mut req = InitializeRequest::agentsoul(soul_core::VERSION);
    if let Some(e) = req.client_capabilities.elicitation.as_mut() {
        e.form = Some(EmptyCapability::default());
        e.url = Some(EmptyCapability::default());
    }
    req
}

/// 连上并握手，成功后换上新的远程灵魂。`remote_connect` 和测试入口共用。
async fn connect_link(inner: Arc<Inner>, link: Arc<dyn AcpLink>, url: String, protection: RemoteProtection, observer: Arc<dyn RemoteObserver>) -> Result<RemoteInfo, SoulError> {
    let rt = inner.remote.clone();
    rt.cancel_pause_timer();
    // 先作废旧连接：旧观察者之后不再收到回调
    if let Some(old) = lock(&rt.hub).take() {
        old.detach();
    }
    let attempt = {
        let mut s = lock(&rt.st);
        s.attempt += 1;
        *s = RtState { state: RemoteState::Connecting, url: Some(url.clone()), protection: Some(protection), last_ok_at: s.last_ok_at.clone(), attempt: s.attempt, ..RtState::default() };
        s.attempt
    };
    let post_status = |status: RemoteStatus| {
        let o = observer.clone();
        inner.dispatcher.post(move || {
            if let Err(e) = o.on_connection(status) {
                log::warn!("远程灵魂回调失败：{e}");
            }
        });
    };
    post_status(rt.status(None));

    let opts = rt.options();
    let r = RemoteClient::connect(link.clone(), opts.clone(), &CancellationToken::new()).await;
    let (client, events, resp) = match r {
        Ok(x) => x,
        Err(e) => {
            let e = acp_error(e, false);
            let mut s = lock(&rt.st);
            if s.attempt == attempt {
                s.state = RemoteState::Disconnected;
                s.error_code = Some(error_code(&e));
                s.error_detail = Some(e.to_string());
                drop(s);
                post_status(rt.status(None));
            }
            if matches!(&e, SoulError::Gate { code, .. } if code == "LINK_UNPAIRED") {
                crate::link::note::<()>(&inner, &Err(SoulError::Gate { code: "LINK_UNPAIRED".into(), detail: e.to_string() }));
            }
            return Err(e);
        }
    };
    if lock(&rt.st).attempt != attempt {
        // 等握手的时候又来了一次 remoteConnect / remoteDisconnect：这条作废
        client.shutdown();
        return Err(SoulError::Cancelled);
    }
    let (info, default_cwd) = info_of(&resp);
    let sink: Weak<dyn StatusSink> = {
        let w: Weak<RemoteRuntime> = Arc::downgrade(&rt);
        w
    };
    let hub = Hub::start(HubInit {
        client,
        events,
        link,
        opts,
        info: info.clone(),
        default_cwd,
        observer,
        dispatcher: inner.dispatcher.clone(),
        rt: inner.rt().clone(),
        sink,
        sync: SyncPolicy { clock: rt.sync_clock.clone(), after_turn: rt.sync_after_turn.load(Ordering::SeqCst) },
    });
    {
        let mut s = lock(&rt.st);
        s.state = RemoteState::Connected;
        s.agent_name = Some(info.agent_name.clone());
        s.agent_version = Some(info.agent_version.clone());
        s.last_ok_at = Some(now_iso());
        s.error_code = None;
        s.error_detail = None;
    }
    *lock(&rt.hub) = Some(hub.clone());
    rt.post_status(&hub);
    // 只在「切到后台」那一刻起计时：有的端不报前台，不能拿默认的「不在前台」当成后台
    Ok(info)
}

#[uniffi::export]
impl SoulEngine {
    /// 远程灵魂的连接状态（不联网）。
    pub fn remote_status(&self) -> RemoteStatus {
        let saved = crate::link::remote_saved(&self.inner).map(|r| r.url);
        self.inner.remote.status(saved)
    }

    /// 断开远程灵魂，并停掉自动重连。幂等。电脑上在跑的回合照常跑完。
    pub fn remote_disconnect(&self) {
        self.inner.remote.disconnect();
    }

    /// 忘掉记下的远程地址：`config/link.json` 里的地址、pin、auth 三项。连着的先断开。幂等，不抛错。
    /// 不动配对、设备凭证，也不动 `remoteSetToken` 存的凭证。整体只读时只清内存里的，什么都不写。
    pub fn remote_forget(&self) {
        self.inner.remote.disconnect();
        self.inner.remote.forget();
        if self.inner.writable().is_ok()
            && let Err(e) = crate::link::forget_remote(&self.inner)
        {
            log::warn!("忘掉远程地址失败：{e}");
        }
    }

    /// 存 ACP 专用凭证（给 `auth.source = "acp-token"` 用）；传 None 清掉。明文只经过这一次调用。
    pub fn remote_set_token(&self, token: Option<String>) -> Result<(), SoulError> {
        self.inner.alive()?;
        let token = token.map(Zeroizing::new);
        self.inner.writable()?;
        match token {
            Some(t) if !t.trim().is_empty() => self.inner.llm.vault.store(ACP_SLOT, &Zeroizing::new(t.trim().to_string())),
            Some(_) => Err(SoulError::invalid("INVALID_INPUT", "token", "凭证不能为空；要清掉请传 null")),
            None => self.inner.llm.vault.remove(ACP_SLOT),
        }
    }

    /// 定时同步的间隔（秒，FFI 20 E）：当前生效的值，0 表示关掉定时补拉；没设过是 60。
    pub fn remote_sync_interval(&self) -> u32 {
        let clock = self.inner.remote.sync_clock(&self.inner);
        u32::try_from(clock.every_ms() / 1000).unwrap_or(u32::MAX)
    }

    /// 设定时同步的间隔（秒，FFI 20 E）：0 关掉定时补拉（回合收尾后那次照做），或 10..=3600。
    /// 越界报 `Invalid(field = secs)`，不悄悄夹值；整体只读报 `ReadOnly`。
    /// 写进 `config/link.json` 顶层的 `remoteSyncIntervalSecs`，别的键不动；连着时立即生效，正在等的那一轮按新间隔重新计时。
    pub fn set_remote_sync_interval(&self, secs: u32) -> Result<(), SoulError> {
        self.inner.alive()?;
        if secs != 0 && !(10..=3600).contains(&secs) {
            return Err(SoulError::invalid("INVALID_INPUT", "secs", "同步间隔要么是 0（关掉），要么在 10 到 3600 秒之间"));
        }
        self.inner.writable()?;
        crate::link::save_sync_interval(&self.inner, secs)?;
        let clock = self.inner.remote.sync_clock(&self.inner);
        clock.set(u64::from(secs) * 1000);
        Ok(())
    }

    /// 这个会话最新的配置项；还不知道时为 None。
    pub fn remote_config(&self, session_id: String) -> Option<RemoteConfig> {
        self.inner.remote.hub()?.config(&session_id)
    }

    /// 答审批：`allow = true` 选「允许一次」，`false` 选「拒绝一次」（对方没给时停下这一轮）。返回 false 表示没送出去。
    pub fn remote_answer_permission(&self, request_key: String, allow: bool) -> bool {
        match self.inner.remote.hub() {
            Some(h) if !self.inner.is_closed() => h.answer_permission(&request_key, allow),
            _ => false,
        }
    }

    /// 答提问。表单不合规报 `Invalid(REMOTE_FORM_INVALID)`，什么都不发；返回 false 表示没送出去。
    #[uniffi::method(default(content_json = None))]
    pub fn remote_answer_elicitation(&self, request_key: String, action: ElicitationAction, content_json: Option<String>) -> Result<bool, SoulError> {
        self.inner.alive()?;
        match self.inner.remote.hub() {
            Some(h) => h.answer_elicitation(&request_key, action, content_json),
            None => Ok(false),
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 连上电脑上的灵魂并握手（§1.18 A）。已连着或正在连的先断开，旧观察者不再收到回调。
    #[uniffi::method(default(auth = None))]
    pub async fn remote_connect(&self, target: LinkTarget, observer: Arc<dyn RemoteObserver>, auth: Option<RemoteAuth>) -> Result<RemoteInfo, SoulError> {
        self.inner.alive()?;
        if target.kind != LinkKind::Remote {
            return Err(SoulError::invalid("LINK_KIND_MISMATCH", "kind", "远程灵魂要用 LinkKind.Remote"));
        }
        let url = target.url.clone().map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).ok_or_else(|| SoulError::invalid("LINK_URL_INVALID", "url", "远程灵魂要填 url"))?;
        let auth = auth.unwrap_or_default();
        check_auth(&auth, self.inner.config.debug_tools)?;
        let token = resolve_token(&self.inner, &auth)?;
        let pin = target.pin.clone().filter(|p| !p.trim().is_empty());
        let link = make_link(&self.inner, &url, pin.as_deref(), &auth, token)?;
        let protection = protection_of(&url, pin.as_deref());
        let inner = self.inner.clone();
        // 连之前再读一次 link.json（手改过文件也照新的来）
        self.inner.remote.load_sync_interval(&self.inner);
        // 间隔不写在 remote 块里（顶层 remoteSyncIntervalSecs，save_remote 负责把旧位置的值挪过去）
        let saved = crate::link::RemoteFile { url: url.clone(), pin: pin.clone(), header: auth.header.clone(), prefix: auth.prefix.clone(), source: auth.source.clone(), sync_interval_secs: None };
        let info = self.inner.run_cancellable(move |_cancel| connect_link(inner, link, url, protection, observer)).await?;
        if self.inner.writable().is_ok()
            && let Err(e) = crate::link::save_remote(&self.inner, saved)
        {
            log::warn!("记远程地址失败：{e}");
        }
        Ok(info)
    }

    /// 电脑上的会话（`session/list`）。
    #[uniffi::method(default(cursor = None))]
    pub async fn remote_sessions(&self, cursor: Option<String>) -> Result<RemoteSessionPage, SoulError> {
        self.inner.alive()?;
        let hub = self.inner.remote.live()?;
        if !hub.info().list_sessions {
            return Err(SoulError::Gate { code: "ACP_UNSUPPORTED".into(), detail: "电脑端没声明支持列会话".into() });
        }
        self.inner.run_cancellable(move |_| async move { hub.sessions(cursor).await }).await
    }

    /// 开新会话（`session/new`），它成了「当前会话」。
    #[uniffi::method(default(cwd = None))]
    pub async fn remote_new_session(&self, cwd: Option<String>) -> Result<RemoteSessionInfo, SoulError> {
        self.inner.alive()?;
        let hub = self.inner.remote.live()?;
        self.inner.run_cancellable(move |_| async move { hub.new_session(cwd).await }).await
    }

    /// 载入历史（`session/load`），回放先经 `onItem` 到达，全部到齐后才返回；它成了「当前会话」。
    #[uniffi::method(default(after_seq = None))]
    pub async fn remote_load(&self, session_id: String, after_seq: Option<u64>) -> Result<RemoteLoadResult, SoulError> {
        self.inner.alive()?;
        let hub = self.inner.remote.live()?;
        self.inner.run_cancellable(move |_| async move { hub.load(session_id, after_seq).await }).await
    }

    /// 发一轮（`session/prompt`），发出即返回；过程和结果走观察者，以 `onTurnEnded` 收尾。结果不明时绝不自动重发。
    pub async fn remote_prompt(&self, session_id: String, input: UserInput, request_id: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        check_request_id(&request_id)?;
        let text = input.text.trim().to_string();
        if text.is_empty() {
            return Err(SoulError::invalid("INVALID_INPUT", "text", "消息不能为空"));
        }
        if !input.images.is_empty() {
            return Err(SoulError::invalid("REMOTE_NO_IMAGES", "images", "远程灵魂这一期只发文字"));
        }
        let hub = self.inner.remote.live()?;
        hub.prompt(session_id, input.text, request_id)
    }

    /// 停下这个会话的回合（`session/cancel`），挂着的审批、提问一并按取消答掉。
    pub async fn remote_cancel(&self, session_id: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        let hub = self.inner.remote.live()?;
        self.inner.run_cancellable(move |_| async move { hub.cancel(&session_id).await }).await
    }

    /// 设一个配置项，返回设完以后的整份配置。绝不发列表外的值。
    pub async fn remote_set_config(&self, session_id: String, config_id: String, value: String) -> Result<RemoteConfig, SoulError> {
        self.inner.alive()?;
        let hub = self.inner.remote.live()?;
        self.inner.run_cancellable(move |_| async move { hub.set_config(&session_id, &config_id, value).await }).await
    }

    /// 切电脑端会话的权限模式（§1.19 D），返回切完以后的整份配置。
    /// 不在 `RemoteConfig.modes` 里报 Invalid(ACP_INVALID)；`auto` 报 Gate(REMOTE_MODE_DESKTOP_ONLY)；
    /// 往宽了切（plan < default < accept-edits，认不出的一律当往宽了切）没带 `confirmWiden` 报 Gate(REMOTE_MODE_CONFIRM_REQUIRED)。
    #[uniffi::method(default(confirm_widen = false))]
    pub async fn remote_set_mode(&self, session_id: String, mode_id: String, confirm_widen: bool) -> Result<RemoteConfig, SoulError> {
        self.inner.alive()?;
        let hub = self.inner.remote.live()?;
        self.inner.run_cancellable(move |_| async move { hub.set_mode(&session_id, &mode_id, confirm_widen).await }).await
    }
}

/// 测试入口（不导出给 App）：用给定的传输连接，跳过地址、鉴权和凭证；调短切后台的等待和重连退避。
#[doc(hidden)]
pub mod testing {
    use super::*;

    pub async fn connect_with_link(engine: &SoulEngine, link: Arc<dyn AcpLink>, url: &str, observer: Arc<dyn RemoteObserver>) -> Result<RemoteInfo, SoulError> {
        engine.inner.alive()?;
        let inner = engine.inner.clone();
        let url = url.to_string();
        let protection = protection_of(&url, None);
        engine.inner.run_cancellable(move |_| connect_link(inner, link, url, protection, observer)).await
    }

    /// 某个会话见过的最大帧号。
    pub fn max_seq(engine: &SoulEngine, session_id: &str) -> Option<u64> {
        engine.inner.remote.hub()?.max_seq(session_id)
    }

    /// 模拟连接意外断开（关掉当前这一代连接，RemoteClient 随后自动重连）。
    pub fn drop_connection(engine: &SoulEngine) {
        if let Some(h) = engine.inner.remote.hub() {
            h.drop_connection();
        }
    }

    /// 切后台多久以后断开、重连退避的起点（毫秒）。
    pub fn set_timing(engine: &SoulEngine, pause_after_ms: u64, backoff_ms: u64) {
        engine.inner.remote.pause_after_ms.store(pause_after_ms, Ordering::SeqCst);
        engine.inner.remote.backoff_ms.store(backoff_ms, Ordering::SeqCst);
    }

    /// 定时同步（§1.19 D）：间隔（毫秒，0 = 不定时补拉；连着时立即生效）、回合收尾后补不补拉（下一次连接起生效）。
    /// 绕开 `setRemoteSyncInterval` 的 10..=3600 秒限制，测试用短间隔；不写文件。
    pub fn set_sync(engine: &SoulEngine, every_ms: u64, after_turn: bool) {
        engine.inner.remote.sync_loaded.store(true, Ordering::SeqCst);
        engine.inner.remote.sync_clock.set(every_ms);
        engine.inner.remote.sync_after_turn.store(after_turn, Ordering::SeqCst);
    }

    /// `config/link.json` 的 `remote.syncIntervalSecs` 换算成的间隔（毫秒）。
    pub fn sync_interval_ms_of(secs: Option<u32>) -> u64 {
        super::sync_interval_ms(secs)
    }
}