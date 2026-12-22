//! 一个远程灵魂（§1.18）：包着 `soul_llm::acp::remote::RemoteClient`（dshgo，负责连接、握手、断线退避重连），
//! 把 agent 发来的东西归并成时间线、卡片，推给观察者；重连后自己恢复「当前会话」（接回模式 `Manual`）。
//!
//! 线程与顺序：
//! - 一个泵任务（[`pump`]）独占事件流，按到达顺序处理，再经派发线程推给观察者。切后台断开、回前台重连时换一条
//!   事件流（[`Ctl::Swap`]），泵不换，时间线也不丢。
//! - 屏障：请求返回后 `RemoteClient::mark(n)`，事件流里的 `Mark { n }` 一定排在这条连接先前收到的事件后面；泵处理到它，
//!   这个请求之前到达的更新就都推出去了（`remoteLoad`「回放全部到齐才返回」、`onTurnEnded` 排在这一轮所有更新之后都靠它）。
//!   时间线另外按「载入代号」判断回放，屏障万一超时，晚到的回放分片也不会重复（见 `timeline.rs`）。
//! - 回合收尾走控制通道（[`Ctl`]），泵**优先**处理事件，事件流空了才看控制消息。
//! - 状态（时间线、卡片、在跑的回合）放在一把锁里；泵和方法调用都只在锁里做内存操作，不等网络。
//! - 定时同步（§1.19 D，作者方针「电脑端定期统一维护，手机定时同步」，卡点 B-01）：
//!   - 什么时候补拉：当前会话空闲时每隔 [`SyncClock::every`]（默认 60 秒，FFI 20 起可改、立即生效）一次，这台手机发起的回合收尾后再一次；
//!   - 「空闲」：这台手机没有在跑的回合，且这么久里没收到过实时更新（电脑上自己在跑的回合也算在跑）；
//!   - 切后台、主动断开、正在重连时不补拉；
//!   - 怎么补拉：用 afterSeq 对账补拉（[`Timeline::begin_check`]），回放先攒着不推；对得上再把攒的推出去，
//!     对不上（id 冲突、seq 接不上）就丢掉攒的，先 onReset 再整份载入，界面不会重复；
//!   - 补拉期间界面调 `remoteLoad` 同一个会话：等补拉做完再载入，不报 REMOTE_BUSY。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use soul_llm::acp::client::{AcpEvent, ElicitationRequest, PermissionRequest};
use soul_llm::acp::content::{ContentBlock, SessionUpdate};
use soul_llm::acp::ext;
use soul_llm::acp::remote::{RemoteClient, RemoteEvent as LinkEvent, RemoteOptions};
use soul_llm::acp::transport::AcpLink;
use soul_llm::acp::types::{ElicitationMode, ElicitationScope, InitializeResponse, ListSessionsRequest, LoadSessionRequest, NewSessionRequest, PermissionOptionKind, PromptRequest, ResumeSessionRequest};
use soul_llm::acp::{AcpConnection, AcpError, ConfigKind, ConfigValue};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::map::{acp_error, check_mode_switch, config_view, error_code, request_key};
use super::observer::RemoteObserver;
use super::timeline::{Mismatch, Out, Timeline};
use super::types::*;
use crate::dispatch::Dispatcher;
use crate::error::SoulError;
use crate::types::ErrorView;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// 一张审批卡。
struct Perm {
    session_id: String,
    tool_call_id: String,
    allow: Option<String>,
    reject: Option<String>,
    req: PermissionRequest,
}

/// 一张提问卡。
struct Elic {
    session_id: Option<String>,
    elicitation_id: Option<String>,
    schema: Option<Value>,
    req: ElicitationRequest,
}

#[derive(Default)]
struct HubState {
    timelines: HashMap<String, Timeline>,
    cwd: HashMap<String, String>,
    perms: HashMap<String, Perm>,
    elics: HashMap<String, Elic>,
    /// 同一个工具调用来了新卡，旧卡的句柄先留着不答（丢了会自动按取消答），回合收尾时再放掉。
    stale: Vec<(String, PermissionRequest)>,
    /// 这台手机发起、还没收尾的回合：会话 → requestId。
    prompts: HashMap<String, String>,
    /// 这台手机发起、断线时还没收尾（结果不明）的回合所在的会话（§1.19 D）：重连恢复时不增量补拉，先 onReset 再整份载入。
    /// 电脑端实时推送和回放的 messageId 对不上（实时 `m_<sid>_t<n>_a`、回放 `m_<sid>_<seq>_a`），增量补拉会把这一轮重复一遍。
    interrupted: HashSet<String>,
    loading: HashSet<String>,
    /// 正在定时同步（对账补拉）的会话，也都在 `loading` 里。
    syncing: HashSet<String>,
    /// 对账补拉期间攒着、还没推给界面的更新：会话 → 依次的结果。
    holding: HashMap<String, Vec<Out>>,
    /// 每个会话最近一次收到实时更新（不是载入回放）的时间：定时同步据此判断电脑上是不是还在跑回合。
    last_live: HashMap<String, Instant>,
    /// 「当前会话」：重连后自动恢复的那个。
    current: Option<String>,
}

/// 定时同步的间隔（§1.19 D、FFI 20 E）：引擎上一份，连着的远程灵魂共用。改了立即生效，
/// 正在等的那一轮按新间隔重新计时（[`ticker`] 每轮重新读，改动经 `changed` 叫醒它）。
#[derive(Debug, Default)]
pub(crate) struct SyncClock {
    every_ms: AtomicU64,
    changed: Notify,
}

impl SyncClock {
    pub(crate) fn new(every_ms: u64) -> Self {
        Self { every_ms: AtomicU64::new(every_ms), changed: Notify::new() }
    }

    /// 空闲时隔多久补拉一次；零表示不定时补拉。
    pub(crate) fn every(&self) -> Duration {
        Duration::from_millis(self.every_ms.load(Ordering::SeqCst))
    }

    pub(crate) fn every_ms(&self) -> u64 {
        self.every_ms.load(Ordering::SeqCst)
    }

    /// 改间隔：叫醒正在等的计时器，按新的重新计时。
    pub(crate) fn set(&self, every_ms: u64) {
        if self.every_ms.swap(every_ms, Ordering::SeqCst) != every_ms {
            self.changed.notify_waiters();
        }
    }
}

/// 定时同步的设置（§1.19 D）。
#[derive(Debug, Clone)]
pub(crate) struct SyncPolicy {
    pub clock: Arc<SyncClock>,
    /// 这台手机发起的回合收尾后补拉一次。
    pub after_turn: bool,
}

/// 一次载入的结果（内部）。
struct Loaded {
    result: RemoteLoadResult,
    /// 对账补拉发现的对不上。
    mismatch: Option<Mismatch>,
    /// 对账补拉期间攒着的更新。
    held: Vec<Out>,
}

enum Ctl {
    TurnEnded(RemoteTurnEnd),
    /// 换一条事件流（回前台重连以后）。
    Swap(mpsc::Receiver<LinkEvent>),
}

/// 连接状态的变化，交给 [`super::RemoteRuntime`] 更新 `remoteStatus` 并推 `onConnection`。
pub(crate) enum StatusChange {
    /// 断线以后重新连上了（第一次连上由 `remote_connect` 自己处理）。
    Reconnected(RemoteInfo),
    /// 连接断了，RemoteClient 会自动重连。
    Lost(Option<String>),
    Reconnecting { delay_ms: u64 },
    /// 这次重连失败了，还会再试。
    RetryFailed(SoulError),
    /// 不再重连（重试也没用的错误，或者次数用完）。
    GaveUp(SoulError),
    Current(String),
}

pub(crate) trait StatusSink: Send + Sync {
    fn changed(&self, hub: &Hub, change: StatusChange);
}

pub(crate) struct Hub {
    client: Mutex<Option<RemoteClient>>,
    link: Arc<dyn AcpLink>,
    opts: RemoteOptions,
    info: Mutex<RemoteInfo>,
    default_cwd: Mutex<Option<String>>,
    observer: Arc<dyn RemoteObserver>,
    dispatcher: Dispatcher,
    rt: tokio::runtime::Handle,
    st: Mutex<HubState>,
    ctl: mpsc::UnboundedSender<Ctl>,
    /// 时间线的代号：每次 reset 取一个新的。
    generation: AtomicU64,
    /// 被新的 `remoteConnect` 顶掉、或者引擎关了：之后不再回调。
    detached: AtomicBool,
    /// 我们主动断的（`remoteDisconnect`、切后台）：随后的「断开」不算意外。
    quiet: AtomicBool,
    /// 屏障：令牌 → 等它的人（[`Hub::barrier`]）。
    marks: Mutex<HashMap<u64, oneshot::Sender<()>>>,
    mark_seq: AtomicU64,
    sink: Weak<dyn StatusSink>,
    sync: SyncPolicy,
    /// 一次定时同步做完（等着载入同一个会话的界面调用据此接着做）。
    sync_done: Notify,
}

/// 起一个远程灵魂要的东西。
pub(crate) struct HubInit {
    pub client: RemoteClient,
    pub events: mpsc::Receiver<LinkEvent>,
    pub link: Arc<dyn AcpLink>,
    pub opts: RemoteOptions,
    pub info: RemoteInfo,
    pub default_cwd: Option<String>,
    pub observer: Arc<dyn RemoteObserver>,
    pub dispatcher: Dispatcher,
    pub rt: tokio::runtime::Handle,
    pub sink: Weak<dyn StatusSink>,
    pub sync: SyncPolicy,
}

/// 握手结果 → 界面要的信息、电脑端给的默认工作目录。
pub(crate) fn info_of(r: &InitializeResponse) -> (RemoteInfo, Option<String>) {
    let caps = &r.agent_capabilities;
    let agent = r.agent_info.clone().unwrap_or_default();
    let ext_cap = ext::capability(caps);
    let default_cwd = ext_cap.as_ref().and_then(|c| c.default_cwd.clone()).filter(|c| !c.trim().is_empty());
    let ext = ext_cap.map(|c| RemoteExt { version: c.version, methods: c.methods, notifications: c.notifications });
    (
        RemoteInfo {
            agent_name: if agent.name.is_empty() { "unknown".into() } else { agent.name },
            agent_title: agent.title,
            agent_version: agent.version,
            protocol_version: r.protocol_version,
            load_session: caps.load_session,
            list_sessions: caps.session_capabilities.list.is_some(),
            resume: caps.session_capabilities.resume.is_some(),
            images: caps.prompt_capabilities.image,
            ext,
        },
        default_cwd,
    )
}

impl Hub {
    /// 在连好、握过手的客户端上起泵任务。
    pub(crate) fn start(init: HubInit) -> Arc<Self> {
        let HubInit { client, events, link, opts, info, default_cwd, observer, dispatcher, rt, sink, sync } = init;
        let (ctl_tx, ctl_rx) = mpsc::unbounded_channel();
        let hub = Arc::new(Self {
            client: Mutex::new(Some(client)),
            link,
            opts,
            info: Mutex::new(info),
            default_cwd: Mutex::new(default_cwd),
            observer,
            dispatcher,
            rt: rt.clone(),
            st: Mutex::new(HubState::default()),
            ctl: ctl_tx,
            generation: AtomicU64::new(1),
            detached: AtomicBool::new(false),
            quiet: AtomicBool::new(false),
            marks: Mutex::new(HashMap::new()),
            mark_seq: AtomicU64::new(1),
            sink,
            sync,
            sync_done: Notify::new(),
        });
        rt.spawn(pump(Arc::downgrade(&hub), events, ctl_rx));
        // 间隔为零时计时器也起着：之后改成非零能马上开始（见 SyncClock）
        rt.spawn(ticker(Arc::downgrade(&hub), hub.sync.clock.clone()));
        hub
    }

    pub(crate) fn info(&self) -> RemoteInfo {
        lock(&self.info).clone()
    }

    pub(crate) fn current(&self) -> Option<String> {
        lock(&self.st).current.clone()
    }

    /// 被新连接顶掉、或者引擎关了：之后不再回调，连接关掉、不再重连。
    pub(crate) fn detach(&self) {
        self.detached.store(true, Ordering::SeqCst);
        self.quiet.store(true, Ordering::SeqCst);
        if let Some(c) = lock(&self.client).take() {
            c.shutdown();
        }
    }

    /// 测试用：关掉当前这一代连接（像网络断了一样），RemoteClient 随后自动重连。
    pub(crate) fn drop_connection(&self) {
        if let Ok(c) = self.conn() {
            c.close();
        }
    }

    pub(crate) fn is_detached(&self) -> bool {
        self.detached.load(Ordering::SeqCst)
    }

    /// 主动断开（`remoteDisconnect`、切后台）：不再重连；时间线留着，回前台 [`Self::reopen`] 后接着用。
    pub(crate) fn close_quietly(&self) {
        self.quiet.store(true, Ordering::SeqCst);
        if let Some(c) = lock(&self.client).take() {
            c.shutdown();
        }
    }

    /// 回前台：重新连上（新的 RemoteClient），换上新的事件流，再恢复当前会话。
    pub(crate) async fn reopen(self: &Arc<Self>) -> Result<RemoteInfo, SoulError> {
        let (client, events, resp) = RemoteClient::connect(self.link.clone(), self.opts.clone(), &CancellationToken::new()).await.map_err(|e| acp_error(e, false))?;
        if self.is_detached() {
            client.shutdown();
            return Err(SoulError::Cancelled);
        }
        let (info, cwd) = info_of(&resp);
        *lock(&self.info) = info.clone();
        *lock(&self.default_cwd) = cwd;
        self.quiet.store(false, Ordering::SeqCst);
        *lock(&self.client) = Some(client);
        let _ = self.ctl.send(Ctl::Swap(events));
        let hub = self.clone();
        self.rt.spawn(async move { hub.restore().await });
        Ok(info)
    }

    /// 投递一个回调（被顶掉以后不再投）。
    pub(crate) fn post(&self, f: impl FnOnce(&dyn RemoteObserver) -> Result<(), crate::error::UiCallbackError> + Send + 'static) {
        if self.is_detached() {
            return;
        }
        let obs = self.observer.clone();
        self.dispatcher.post(move || {
            if let Err(e) = f(&*obs) {
                log::warn!("远程灵魂回调失败：{e}");
            }
        });
    }

    fn notify(&self, change: StatusChange) {
        if let Some(s) = self.sink.upgrade() {
            s.changed(self, change);
        }
    }

    /// 屏障：等泵把「此刻连接已经收到的事件」都处理完（`RemoteClient::mark`，dshgo）。
    /// 没有连接、已经关了时直接返回；最多等 3 秒，免得连接正好断掉时卡住。
    async fn barrier(&self) {
        let Some(client) = lock(&self.client).clone() else { return };
        if client.is_shut_down() {
            return;
        }
        let token = self.mark_seq.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        lock(&self.marks).insert(token, tx);
        client.mark(token);
        let _ = tokio::time::timeout(Duration::from_secs(3), rx).await;
        lock(&self.marks).remove(&token);
    }

    fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst)
    }

    fn set_current(&self, session_id: &str) {
        lock(&self.st).current = Some(session_id.to_string());
        self.notify(StatusChange::Current(session_id.to_string()));
    }

    fn client(&self) -> Result<RemoteClient, SoulError> {
        lock(&self.client).clone().ok_or_else(|| SoulError::Gate { code: "ACP_CLOSED".into(), detail: "和电脑上的灵魂断开了".into() })
    }

    /// 当前连接；正在重连、已经断开都是「请求没发出去」。
    fn conn(&self) -> Result<AcpConnection, SoulError> {
        self.client()?.connection().map_err(|e| acp_error(e, false))
    }

    // —— 会话 ——

    pub(crate) async fn sessions(&self, cursor: Option<String>) -> Result<RemoteSessionPage, SoulError> {
        let conn = self.conn()?;
        let r = conn.list_sessions(&ListSessionsRequest { cwd: None, cursor, meta: None }, &CancellationToken::new()).await.map_err(|e| acp_error(e, true))?;
        let mut st = lock(&self.st);
        let items = r
            .sessions
            .into_iter()
            .map(|s| {
                st.cwd.insert(s.session_id.clone(), s.cwd.clone());
                RemoteSessionInfo { session_id: s.session_id, cwd: s.cwd, title: s.title, updated_at: s.updated_at }
            })
            .collect();
        Ok(RemoteSessionPage { items, next_cursor: r.next_cursor })
    }

    pub(crate) async fn new_session(&self, cwd: Option<String>) -> Result<RemoteSessionInfo, SoulError> {
        let client = self.client()?;
        let cwd = cwd.filter(|c| !c.trim().is_empty()).or_else(|| lock(&self.default_cwd).clone()).ok_or_else(|| {
            SoulError::invalid("REMOTE_CWD_REQUIRED", "cwd", "电脑端没给默认工作目录：从会话列表里挑一个会话的 cwd 传进来")
        })?;
        let r = client.new_session(&NewSessionRequest { cwd: cwd.clone(), mcp_servers: vec![], meta: None }, &CancellationToken::new()).await.map_err(|e| acp_error(e, true))?;
        let sid = r.session_id;
        {
            let mut st = lock(&self.st);
            st.cwd.insert(sid.clone(), cwd.clone());
            let g = self.next_generation();
            st.timelines.entry(sid.clone()).or_insert_with(|| Timeline::new(g));
        }
        self.set_current(&sid);
        self.push_config(&sid);
        Ok(RemoteSessionInfo { session_id: sid, cwd, title: None, updated_at: None })
    }

    /// 界面调的载入（`remoteLoad`）。定时同步正在补拉这个会话时，等它做完再载入，不报 REMOTE_BUSY。
    pub(crate) async fn load(&self, session_id: String, after_seq: Option<u64>) -> Result<RemoteLoadResult, SoulError> {
        loop {
            let done = self.sync_done.notified();
            tokio::pin!(done);
            done.as_mut().enable();
            {
                let mut st = lock(&self.st);
                if !st.syncing.contains(&session_id) {
                    if !st.loading.insert(session_id.clone()) {
                        return Err(SoulError::busy("REMOTE_BUSY", "这个会话正在载入"));
                    }
                    break;
                }
            }
            done.await;
        }
        self.load_claimed(session_id, after_seq, false, true).await.map(|l| l.result)
    }

    /// 载入，调用方已经把会话记进了 `loading`（这里负责去掉）。`check`：按 afterSeq 对账补拉，回放先攒着（见模块注释）。
    async fn load_claimed(&self, session_id: String, after_seq: Option<u64>, check: bool, announce: bool) -> Result<Loaded, SoulError> {
        let r = self.load_inner(&session_id, after_seq, check, announce).await;
        if r.is_err() {
            let held = {
                let mut st = lock(&self.st);
                st.loading.remove(&session_id);
                st.timelines.get_mut(&session_id).map(|t| t.end_check());
                st.holding.remove(&session_id).unwrap_or_default()
            };
            // 时间线已经改了：攒着的照样推出去，和界面保持一致
            self.flush(&session_id, held);
        }
        r
    }

    /// `announce`：载完把它设成当前会话、推一次配置项（定时同步不推，免得空补拉也打扰界面）。
    async fn load_inner(&self, session_id: &str, after_seq: Option<u64>, check: bool, announce: bool) -> Result<Loaded, SoulError> {
        let session_id = session_id.to_string();
        let client = self.client()?;
        let info = self.info();
        if !info.load_session && !info.resume {
            return Err(SoulError::Gate { code: "ACP_UNSUPPORTED".into(), detail: "电脑端没声明支持载入会话".into() });
        }
        let cwd = {
            let st = lock(&self.st);
            st.cwd.get(&session_id).cloned()
        }
        .or_else(|| lock(&self.default_cwd).clone())
        .ok_or_else(|| SoulError::invalid("REMOTE_CWD_REQUIRED", "sessionId", "不知道这个会话的工作目录：先调一次 remoteSessions"))?;

        // 增量：对方声明了扩展、给了 afterSeq。否则先清空，整份重放（只能 resume 的不回放，也就不清空）
        let incremental = info.load_session && info.ext.is_some() && after_seq.is_some();
        let reset = info.load_session && !incremental;
        let check = check && incremental;
        {
            let mut st = lock(&self.st);
            let g = self.next_generation();
            if reset {
                st.timelines.insert(session_id.clone(), Timeline::new(g));
            }
            let tl = st.timelines.entry(session_id.clone()).or_insert_with(|| Timeline::new(g));
            if check {
                tl.begin_check(after_seq.unwrap_or(0));
                st.holding.insert(session_id.clone(), Vec::new());
            } else {
                tl.begin_replay();
            }
        }
        if reset {
            let sid = session_id.clone();
            self.post(move |o| o.on_reset(sid));
        }

        let r = if info.load_session {
            let meta = incremental.then(|| {
                let mut m = Map::new();
                m.insert(ext::meta::AFTER_SEQ.into(), json!(after_seq));
                m
            });
            let req = LoadSessionRequest { session_id: session_id.clone(), cwd, mcp_servers: vec![], meta };
            client.load_session(&req, &CancellationToken::new()).await.map(|_| ())
        } else {
            let req = ResumeSessionRequest { session_id: session_id.clone(), cwd, mcp_servers: vec![], meta: None };
            client.resume_session(&req, &CancellationToken::new()).await.map(|_| ())
        };
        // 回放的通知在响应之前到达：等泵处理完再结束计数
        self.barrier().await;
        let (items, mismatch, held) = {
            let mut st = lock(&self.st);
            st.loading.remove(&session_id);
            let (items, mismatch) = match st.timelines.get_mut(&session_id) {
                Some(t) if check => t.end_check(),
                Some(t) => (t.end_replay(), None),
                None => (0, None),
            };
            (items, mismatch, st.holding.remove(&session_id).unwrap_or_default())
        };
        if let Err(e) = r {
            self.flush(&session_id, held);
            return Err(acp_error(e, true));
        }
        if announce {
            self.set_current(&session_id);
            self.push_config(&session_id);
        }
        Ok(Loaded { result: RemoteLoadResult { reset, items }, mismatch, held })
    }

    /// 某个会话见过的最大帧号（断线补拉用）。
    pub(crate) fn max_seq(&self, session_id: &str) -> Option<u64> {
        lock(&self.st).timelines.get(session_id).and_then(Timeline::max_seq)
    }

    /// 把攒着的更新推给界面：同一个 key 只推最后一次（位置按第一次出现，`inserted` 取任一次）。
    fn flush(&self, session_id: &str, held: Vec<Out>) {
        let mut order: Vec<String> = Vec::new();
        let mut items: HashMap<String, (RemoteItem, bool)> = HashMap::new();
        let mut rest = Vec::new();
        for out in held {
            match out {
                Out::Item { item, inserted } => match items.get_mut(&item.key) {
                    Some(slot) => *slot = (item, slot.1 || inserted),
                    None => {
                        order.push(item.key.clone());
                        items.insert(item.key.clone(), (item, inserted));
                    }
                },
                other => rest.push(other),
            }
        }
        for key in order {
            if let Some((item, inserted)) = items.remove(&key) {
                let sid = session_id.to_string();
                self.post(move |o| o.on_item(sid, item, inserted));
            }
        }
        for out in rest {
            let sid = session_id.to_string();
            match out {
                Out::Plan(entries) => self.post(move |o| o.on_plan(sid, entries)),
                Out::Usage(usage) => self.post(move |o| o.on_usage(sid, usage)),
                _ => {}
            }
        }
    }

    /// 对账补拉（调用方已经把会话记进了 `loading`）：对得上就把攒的推出去；对不上先 onReset 再整份载入。
    async fn reconcile(&self, session_id: &str, after: u64, announce: bool) -> Result<(), SoulError> {
        let loaded = self.load_claimed(session_id.to_string(), Some(after), true, announce).await?;
        match loaded.mismatch {
            None => {
                self.flush(session_id, loaded.held);
                Ok(())
            }
            Some(why) => {
                log::info!("远程灵魂：会话 {session_id} 补拉的内容和本地对不上（{why:?}），整份重载");
                lock(&self.st).loading.insert(session_id.to_string());
                self.load_claimed(session_id.to_string(), None, false, announce).await.map(|_| ())
            }
        }
    }

    /// 定时同步一次（§1.19 D）：对方声明了扩展、连着、这个会话没在载入、这台手机在它里面没有在跑的回合才做。返回做没做。
    pub(crate) async fn sync(&self, session_id: &str) -> bool {
        let info = self.info();
        if self.is_detached() || self.quiet.load(Ordering::SeqCst) || !info.load_session || info.ext.is_none() || self.conn().is_err() {
            return false;
        }
        {
            let mut st = lock(&self.st);
            if st.loading.contains(session_id) || st.prompts.contains_key(session_id) {
                return false;
            }
            st.loading.insert(session_id.to_string());
            st.syncing.insert(session_id.to_string());
        }
        let after = self.max_seq(session_id).unwrap_or(0);
        if let Err(e) = self.reconcile(session_id, after, false).await {
            log::warn!("远程灵魂：定时同步会话 {session_id} 失败：{e}");
        }
        lock(&self.st).syncing.remove(session_id);
        self.sync_done.notify_waiters();
        true
    }

    /// 到点了该补拉哪个会话：当前会话，没切后台、没主动断开，这么久里没收到它的实时更新。
    fn due(&self) -> Option<String> {
        if self.quiet.load(Ordering::SeqCst) {
            return None;
        }
        let st = lock(&self.st);
        let sid = st.current.clone()?;
        if st.last_live.get(&sid).is_some_and(|t| t.elapsed() < self.sync.clock.every()) {
            return None;
        }
        Some(sid)
    }

    /// 重连后恢复当前会话（§1.18 F、§1.19 D）：有扩展且见过 seq 就对账补拉（对不上再整份载入）；否则能 load 就先清空再整份载入；只能 resume 就只接回。
    /// 这台手机在这个会话里有断线时没收尾的回合：不增量，先 onReset 再整份载入（见 [`HubState::interrupted`]）。
    async fn restore(self: Arc<Self>) {
        let Some(sid) = self.current() else { return };
        let interrupted = lock(&self.st).interrupted.remove(&sid);
        let after = if self.info().ext.is_some() && !interrupted { self.max_seq(&sid) } else { None };
        let r = match after {
            Some(a) => {
                if !lock(&self.st).loading.insert(sid.clone()) {
                    log::warn!("远程灵魂：重连后恢复会话 {sid} 时它正在载入，跳过");
                    return;
                }
                self.reconcile(&sid, a, true).await
            }
            None => self.load(sid.clone(), None).await.map(|_| ()),
        };
        if let Err(e) = r {
            log::warn!("远程灵魂：重连后恢复会话 {sid} 失败：{e}");
        }
    }

    // —— 回合 ——

    /// 发一轮：先插用户消息，再在后台发 `session/prompt`，结果经 `onTurnEnded` 推出去。
    pub(crate) fn prompt(self: &Arc<Self>, session_id: String, text: String, request_id: String) -> Result<(), SoulError> {
        let conn = self.conn()?;
        let out = {
            let mut st = lock(&self.st);
            if st.prompts.contains_key(&session_id) {
                return Err(SoulError::busy("TURN_ACTIVE", "这个会话里，这台手机发出的上一轮还没收尾"));
            }
            st.prompts.insert(session_id.clone(), request_id.clone());
            let g = self.next_generation();
            st.timelines.entry(session_id.clone()).or_insert_with(|| Timeline::new(g)).insert_local_user(&request_id, &text)
        };
        if let Out::Item { item, inserted } = out {
            let sid = session_id.clone();
            self.post(move |o| o.on_item(sid, item, inserted));
        }
        self.set_current(&session_id);

        let mut meta = Map::new();
        meta.insert(ext::meta::REQUEST_ID.into(), json!(request_id));
        let req = PromptRequest { session_id: session_id.clone(), prompt: vec![ContentBlock::text(text)], meta: Some(meta) };
        let hub = self.clone();
        self.rt.spawn(async move {
            // 硬取消令牌永不触发：断开连接时不发 $/cancel_request，电脑上的回合照常跑完
            let r = conn.prompt(&req, &CancellationToken::new()).await;
            let end = match r {
                Ok(resp) => RemoteTurnEnd { session_id, request_id, stop_reason: Some(resp.stop().as_str().to_string()), error: None, unconfirmed: false },
                Err(e) => {
                    let unconfirmed = matches!(e, AcpError::Closed { .. } | AcpError::Timeout { .. } | AcpError::Cancelled { .. });
                    let mapped = acp_error(e, true);
                    RemoteTurnEnd { session_id, request_id, stop_reason: None, error: Some(ErrorView { code: error_code(&mapped), detail: mapped.to_string() }), unconfirmed }
                }
            };
            // 这一轮的更新都在响应之前到达：等泵处理完，onTurnEnded 才排在它们后面
            hub.barrier().await;
            let _ = hub.ctl.send(Ctl::TurnEnded(end));
        });
        Ok(())
    }

    /// 停下一个会话的回合：发 `session/cancel`，挂着的审批、提问都按取消答掉，界面收起卡片。
    pub(crate) async fn cancel(&self, session_id: &str) -> Result<(), SoulError> {
        let conn = self.conn()?;
        conn.cancel_turn(session_id).await.map_err(|e| acp_error(e, false))?;
        self.withdraw_session(session_id);
        Ok(())
    }

    /// 收起一个会话的全部卡片（句柄已经被 `cancel_turn` 答掉了，丢掉不会再发东西）。
    fn withdraw_session(&self, session_id: &str) {
        let keys: Vec<(Option<String>, String)> = {
            let mut st = lock(&self.st);
            let mut out = Vec::new();
            st.perms.retain(|k, p| {
                let keep = p.session_id != session_id;
                if !keep {
                    out.push((Some(p.session_id.clone()), k.clone()));
                }
                keep
            });
            st.elics.retain(|k, e| {
                let keep = e.session_id.as_deref() != Some(session_id);
                if !keep {
                    out.push((e.session_id.clone(), k.clone()));
                }
                keep
            });
            out
        };
        for (sid, key) in keys {
            self.post(move |o| o.on_request_withdrawn(sid, key));
        }
    }

    /// 答审批（§1.18 E）：只发「允许一次 / 拒绝一次」；对方没给「拒绝一次」时走取消这一轮的路子。
    pub(crate) fn answer_permission(self: &Arc<Self>, request_key: &str, allow: bool) -> bool {
        let mut st = lock(&self.st);
        let Some(p) = st.perms.remove(request_key) else { return false };
        match (allow, &p.allow, &p.reject) {
            (true, Some(opt), _) => {
                let opt = opt.clone();
                drop(st);
                p.req.select(&opt)
            }
            (true, None, _) => {
                st.perms.insert(request_key.to_string(), p);
                false
            }
            (false, _, Some(opt)) => {
                let opt = opt.clone();
                drop(st);
                p.req.select(&opt)
            }
            (false, _, None) => {
                // 规范只在客户端取消回合时才用 cancelled：先 session/cancel，再按取消答掉这个会话挂着的全部
                let sid = p.session_id.clone();
                st.perms.insert(request_key.to_string(), p);
                drop(st);
                let hub = self.clone();
                self.rt.spawn(async move {
                    if let Err(e) = hub.cancel(&sid).await {
                        log::warn!("拒绝审批时停下这一轮失败：{e}");
                    }
                });
                true
            }
        }
    }

    /// 答提问（§1.18 E）。表单不合规报 `Invalid`，什么都不发。
    pub(crate) fn answer_elicitation(&self, request_key: &str, action: ElicitationAction, content_json: Option<String>) -> Result<bool, SoulError> {
        let mut st = lock(&self.st);
        let Some(e) = st.elics.get(request_key) else { return Ok(false) };
        let content = match (action, &e.schema) {
            (ElicitationAction::Accept, Some(schema)) => Some(super::map::check_form(schema, content_json.as_deref())?),
            (ElicitationAction::Accept, None) => Some(Map::new()),
            _ => None,
        };
        let Some(e) = st.elics.remove(request_key) else { return Ok(false) };
        drop(st);
        Ok(match action {
            ElicitationAction::Accept => e.req.accept(content.unwrap_or_default()),
            ElicitationAction::Decline => e.req.decline(),
            ElicitationAction::Cancel => e.req.cancel(),
        })
    }

    // —— 配置项 ——

    pub(crate) fn config(&self, session_id: &str) -> Option<RemoteConfig> {
        self.conn().ok()?.session_config(session_id).map(|s| config_view(&s))
    }

    fn push_config(&self, session_id: &str) {
        if let Some(c) = self.config(session_id) {
            let sid = session_id.to_string();
            self.post(move |o| o.on_config(sid, c));
        }
    }

    pub(crate) async fn set_config(&self, session_id: &str, config_id: &str, value: String) -> Result<RemoteConfig, SoulError> {
        let conn = self.conn()?;
        let kind = conn.session_config(session_id).and_then(|s| s.option(config_id).map(|o| o.kind.clone()));
        let v = match kind {
            Some(ConfigKind::Boolean { .. }) => match value.as_str() {
                "true" => ConfigValue::Bool(true),
                "false" => ConfigValue::Bool(false),
                _ => return Err(SoulError::invalid("ACP_INVALID", "value", "开关只能设成 true 或 false")),
            },
            _ => ConfigValue::Choice(value),
        };
        conn.set_config_option(session_id, config_id, v, &CancellationToken::new()).await.map_err(|e| match e {
            AcpError::Invalid(d) => SoulError::invalid("ACP_INVALID", "configId", d),
            e => acp_error(e, true),
        })?;
        conn.session_config(session_id).map(|s| config_view(&s)).ok_or_else(|| SoulError::internal("设完以后读不到配置"))
    }

    /// 切电脑端会话的权限模式（§1.19 D）：只发列表里的值；`auto` 只能在电脑上切；往宽了切要 `confirm_widen`。
    pub(crate) async fn set_mode(&self, session_id: &str, mode_id: &str, confirm_widen: bool) -> Result<RemoteConfig, SoulError> {
        let conn = self.conn()?;
        let modes = conn.session_config(session_id).and_then(|s| s.modes).ok_or_else(|| SoulError::invalid("ACP_INVALID", "modeId", "电脑端没给这个会话的模式列表"))?;
        let available: Vec<String> = modes.available_modes.iter().map(|m| m.id.clone()).collect();
        check_mode_switch(&available, Some(modes.current_mode_id.as_str()), mode_id, confirm_widen)?;
        if modes.current_mode_id != mode_id {
            conn.set_mode(session_id, mode_id, &CancellationToken::new()).await.map_err(|e| match e {
                AcpError::Invalid(d) => SoulError::invalid("ACP_INVALID", "modeId", d),
                e => acp_error(e, true),
            })?;
        }
        conn.session_config(session_id).map(|s| config_view(&s)).ok_or_else(|| SoulError::internal("切完以后读不到配置"))
    }

    // —— 泵 ——

    fn on_link_event(self: &Arc<Self>, ev: LinkEvent) {
        match ev {
            LinkEvent::Acp { event, .. } => self.on_event(event),
            // 第一次连上由 remote_connect 处理
            LinkEvent::Connected { generation, info } if generation > 1 => {
                let (i, cwd) = info_of(&info);
                *lock(&self.info) = i.clone();
                *lock(&self.default_cwd) = cwd;
                self.notify(StatusChange::Reconnected(i));
                let hub = self.clone();
                self.rt.spawn(async move { hub.restore().await });
            }
            LinkEvent::Connected { .. } => {}
            LinkEvent::Disconnected { reason, .. } => self.on_disconnected(reason),
            LinkEvent::Reconnecting { delay, .. } => {
                if !self.quiet.load(Ordering::SeqCst) {
                    self.notify(StatusChange::Reconnecting { delay_ms: delay.as_millis().min(u64::MAX as u128) as u64 });
                }
            }
            LinkEvent::ReconnectFailed { error, .. } => self.notify(StatusChange::RetryFailed(acp_error(error, false))),
            LinkEvent::GaveUp { error } => {
                lock(&self.client).take();
                self.notify(StatusChange::GaveUp(acp_error(error, false)));
            }
            LinkEvent::Mark { token } => {
                if let Some(tx) = lock(&self.marks).remove(&token) {
                    let _ = tx.send(());
                }
            }
            // 接回模式是 Manual，不会有这两种
            LinkEvent::Resumed { .. } | LinkEvent::ResumeFailed { .. } => {}
        }
    }

    fn on_event(&self, ev: AcpEvent) {
        match ev {
            AcpEvent::Update(n) => {
                let sid = n.session_id;
                let out = {
                    let mut st = lock(&self.st);
                    if !st.loading.contains(&sid) {
                        st.last_live.insert(sid.clone(), Instant::now());
                    }
                    let g = self.generation.load(Ordering::SeqCst);
                    let tl = st.timelines.entry(sid.clone()).or_insert_with(|| Timeline::new(g));
                    let out = tl.apply(&n.update);
                    // 对账补拉期间：先攒着，对得上再推（配置项变化不攒）
                    match st.holding.get_mut(&sid) {
                        Some(buf) if matches!(out, Out::Item { .. } | Out::Plan(_) | Out::Usage(_)) => {
                            buf.push(out);
                            return;
                        }
                        _ => out,
                    }
                };
                match out {
                    Out::Item { item, inserted } => self.post(move |o| o.on_item(sid, item, inserted)),
                    Out::Plan(entries) => self.post(move |o| o.on_plan(sid, entries)),
                    Out::Usage(usage) => self.post(move |o| o.on_usage(sid, usage)),
                    Out::Config => self.push_config(&sid),
                    Out::None => {
                        if let SessionUpdate::Other { kind, .. } = &n.update {
                            log::debug!("远程灵魂：忽略 {kind}");
                        }
                    }
                }
            }
            AcpEvent::Permission(p) => self.on_permission(p),
            AcpEvent::Elicitation(e) => self.on_elicitation(e),
            AcpEvent::ElicitationComplete(n) => {
                let hit = {
                    let mut st = lock(&self.st);
                    let key = st.elics.iter().find(|(_, e)| e.elicitation_id.as_deref() == Some(n.elicitation_id.as_str())).map(|(k, _)| k.clone());
                    key.and_then(|k| st.elics.remove(&k).map(|e| (e.session_id.clone(), k)))
                };
                if let Some((sid, key)) = hit {
                    self.post(move |o| o.on_request_withdrawn(sid, key));
                }
            }
            AcpEvent::ExtNotification { method, params } => {
                if ext::is_agentsoul_method(&method) {
                    let p = params.to_string();
                    self.post(move |o| o.on_ext(method, p));
                }
            }
            // 我们不处理扩展请求：句柄丢掉，按 -32601 答
            AcpEvent::ExtRequest(_) => {}
            AcpEvent::RequestWithdrawn { id } => {
                let key = request_key(&id);
                let sid = {
                    let mut st = lock(&self.st);
                    match st.perms.remove(&key) {
                        Some(p) => Some(Some(p.session_id)),
                        None => st.elics.remove(&key).map(|e| e.session_id),
                    }
                };
                if let Some(sid) = sid {
                    self.post(move |o| o.on_request_withdrawn(sid, key));
                }
            }
            AcpEvent::Malformed { method, detail } => log::warn!("远程灵魂：收到看不懂的消息（{method}）：{detail}"),
            // RemoteClient 把它转成了 Disconnected
            AcpEvent::Closed { .. } => {}
        }
    }

    fn on_permission(&self, p: PermissionRequest) {
        let key = request_key(p.id());
        let r = &p.request;
        let sid = r.session_id.clone();
        let tool_call_id = r.tool_call.tool_call_id.clone();
        let pick = |k: PermissionOptionKind| r.options.iter().find(|o| o.kind == k).map(|o| o.option_id.clone());
        let (allow, reject) = (pick(PermissionOptionKind::AllowOnce), pick(PermissionOptionKind::RejectOnce));
        let card = RemotePermission {
            request_key: key.clone(),
            title: r.tool_call.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| "工具调用".into()),
            tool_kind: r.tool_call.kind.as_ref().map(|k| k.as_str().to_string()),
            tool_key: Some(Timeline::tool_key(&tool_call_id)),
            level: p.level().map(str::to_string),
            can_allow: allow.is_some(),
            can_reject: reject.is_some(),
        };
        let old = {
            let mut st = lock(&self.st);
            // 同一个工具调用只留最新一张卡（电脑端重连后重发审批时 id 会变）
            let dup = st.perms.iter().find(|(_, x)| x.session_id == sid && x.tool_call_id == tool_call_id).map(|(k, _)| k.clone());
            let old = dup.and_then(|k| st.perms.remove(&k).map(|x| (k, x)));
            let old_key = old.map(|(k, x)| {
                st.stale.push((x.session_id, x.req));
                k
            });
            st.perms.insert(key, Perm { session_id: sid.clone(), tool_call_id, allow, reject, req: p });
            old_key
        };
        if let Some(k) = old {
            let s = sid.clone();
            self.post(move |o| o.on_request_withdrawn(Some(s), k));
        }
        self.post(move |o| o.on_permission(sid, card));
    }

    fn on_elicitation(&self, e: ElicitationRequest) {
        let key = request_key(e.id());
        let r = &e.request;
        let sid = r.session_id().map(str::to_string);
        let tool_key = match &r.scope {
            Some(ElicitationScope::Session { tool_call_id: Some(t), .. }) => Some(Timeline::tool_key(t)),
            _ => None,
        };
        let (mode, schema, url, eid) = match &r.mode {
            ElicitationMode::Form { requested_schema } => ("form", Some(requested_schema.clone()), None, None),
            ElicitationMode::Url { elicitation_id, url } => ("url", None, Some(url.clone()), Some(elicitation_id.clone())),
            // 规范以后新增的形式：界面画不了，句柄丢掉按取消答
            ElicitationMode::Other { mode } => {
                log::warn!("远程灵魂：不认识的提问形式 {mode}，按取消答");
                return;
            }
        };
        let card = RemoteElicitation { request_key: key.clone(), message: r.message.clone(), mode: mode.into(), schema_json: schema.as_ref().map(Value::to_string), url, tool_key };
        lock(&self.st).elics.insert(key, Elic { session_id: sid.clone(), elicitation_id: eid, schema, req: e });
        self.post(move |o| o.on_elicitation(sid, card));
    }

    /// 一代连接断了：卡片只在本地收起（旧连接已经没了，发不出答复）；在跑的回合由各自的任务报「结果不明」。
    fn on_disconnected(&self, reason: Option<String>) {
        let cards: Vec<(Option<String>, String)> = {
            let mut st = lock(&self.st);
            let mut out: Vec<_> = st.perms.drain().map(|(k, p)| (Some(p.session_id), k)).collect();
            out.extend(st.elics.drain().map(|(k, e)| (e.session_id, k)));
            st.stale.clear();
            out
        };
        for (sid, key) in cards {
            self.post(move |o| o.on_request_withdrawn(sid, key));
        }
        if !self.quiet.load(Ordering::SeqCst) {
            self.notify(StatusChange::Lost(reason));
        }
    }

    fn on_turn_ended(self: &Arc<Self>, end: RemoteTurnEnd) {
        // 回合收尾后补拉一次（§1.19 D）：只补当前会话；结果不明的交给重连恢复
        let resync = self.sync.after_turn && !end.unconfirmed && self.current().as_deref() == Some(end.session_id.as_str());
        let resync_sid = end.session_id.clone();
        {
            let mut st = lock(&self.st);
            if st.prompts.get(&end.session_id) == Some(&end.request_id) {
                st.prompts.remove(&end.session_id);
            }
            if end.unconfirmed {
                st.interrupted.insert(end.session_id.clone());
            }
            let sid = end.session_id.clone();
            st.stale.retain(|(s, _)| s != &sid);
        }
        self.post(move |o| o.on_turn_ended(end));
        if resync {
            let hub = self.clone();
            self.rt.spawn(async move {
                hub.sync(&resync_sid).await;
            });
        }
    }
}

/// 定时同步的计时器（§1.19 D）：每轮重新读间隔，到点就补拉当前会话；间隔改了马上按新的重新计时。
/// 间隔为零时只等改动（每分钟醒一次，看远程灵魂还在不在）。远程灵魂没了、被顶掉就停。
async fn ticker(hub: Weak<Hub>, clock: Arc<SyncClock>) {
    const IDLE_CHECK: Duration = Duration::from_secs(60);
    loop {
        let changed = clock.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        let every = clock.every();
        let due = if every.is_zero() {
            tokio::select! {
                _ = &mut changed => {}
                _ = tokio::time::sleep(IDLE_CHECK) => {}
            }
            false
        } else {
            tokio::select! {
                _ = &mut changed => false,
                _ = tokio::time::sleep(every) => true,
            }
        };
        let Some(h) = hub.upgrade() else { return };
        if !due {
            if h.is_detached() {
                return;
            }
            continue;
        }
        if h.is_detached() {
            return;
        }
        if let Some(sid) = h.due() {
            h.sync(&sid).await;
        }
    }
}

/// 泵：优先处理事件流，事件流空了才看控制消息。事件流结束（断开、放弃重连）以后继续处理控制消息，
/// 直到所有发送端（Hub 和在跑的回合任务）都没了。
async fn pump(hub: Weak<Hub>, events: mpsc::Receiver<LinkEvent>, mut ctl: mpsc::UnboundedReceiver<Ctl>) {
    let mut events = Some(events);
    loop {
        tokio::select! {
            biased;
            ev = async { events.as_mut().unwrap().recv().await }, if events.is_some() => match ev {
                Some(ev) => match hub.upgrade() {
                    Some(h) => h.on_link_event(ev),
                    None => return,
                },
                None => events = None,
            },
            c = ctl.recv() => match c {
                Some(Ctl::TurnEnded(end)) => {
                    if let Some(h) = hub.upgrade() {
                        h.on_turn_ended(end);
                    }
                }
                Some(Ctl::Swap(rx)) => events = Some(rx),
                None => return,
            },
        }
    }
}
