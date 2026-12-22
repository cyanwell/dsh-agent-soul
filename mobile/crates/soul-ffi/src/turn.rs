//! 回合核心与回合句柄（DESIGN.md §5.2、§5.3）。
//!
//! 顺序保证：所有「检查是否已结束 + 投递回调」都在 `emit` 锁内完成，回调本身由派发线程按 FIFO 执行，
//! 所以同一回合的事件严格有序，`on_finished` 恰好一次且是最后一次，之后不会再有任何回调。
//! （投递只是往通道里放任务，不是调用回调，所以不违反「从不在持锁时调用回调」。）
//!
//! - 文本和思考增量各自按「满 64 个字或满 50 毫秒」合并；推别的事件之前先把攒着的推完，保证先后；
//! - ask_user / 审批挂起时记在核心里：`attach_observer` 换上新的 observer 后，先补发当前状态，再把挂起的弹窗原样补发；
//! - 批准审批 = 用户本人签发票据（§5.1「入口即身份」）：动作是工具名，范围是这次调用的参数，等级是这次要求的等级。

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;
use soul_core::agent::{self, ApprovalAsk, AskReply, AskRequest, LlmUsage, Phase, RecallNote, ToolNote, TurnIo};
use soul_core::capability::{Level, TicketGate};
use soul_core::permission::ActionCategory;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::callbacks::{EngineEvents, TurnObserver};
use crate::dispatch::Dispatcher;
use crate::error::SoulError;
use crate::types::*;

/// 文本合并阈值：满 64 个字或满 50 毫秒，先到者为准。
pub const FLUSH_CHARS: usize = 64;
pub const FLUSH_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Buf {
    text: String,
    chars: usize,
    since: Option<Instant>,
}

#[derive(Default)]
struct Emit {
    text: Buf,
    reasoning: Buf,
    next_text_seq: u64,
    next_reasoning_seq: u64,
    finished: bool,
}

struct PendingAsk {
    req: AskUserRequest,
    tx: oneshot::Sender<AskReply>,
}

struct PendingApproval {
    req: ApprovalRequest,
    tool: String,
    args: Value,
    level: Level,
    tx: oneshot::Sender<agent::ApprovalReply>,
}

pub(crate) struct TurnCore {
    pub(crate) turn_id: String,
    pub(crate) session_id: String,
    pub(crate) origin: TurnOrigin,
    pub(crate) started_at: String,
    state: Mutex<TurnState>,
    observer: Mutex<Arc<dyn TurnObserver>>,
    events: Arc<dyn EngineEvents>,
    dispatcher: Dispatcher,
    pub(crate) cancel: CancellationToken,
    finished_flag: AtomicBool,
    emit: Mutex<Emit>,
    pending_ask: Mutex<Option<PendingAsk>>,
    pending_approval: Mutex<Option<PendingApproval>>,
    /// 排队的插话，以及「收尾关门」标记：两样在同一把锁里，取走和关门是原子的。
    steers: Mutex<Steers>,
    usage: Mutex<UsageView>,
    tickets: Option<Arc<Mutex<TicketGate>>>,
    /// 这一轮已经推过的主动想起（至多一条）：`attach_observer` 换上新的 observer 时补发，界面切走再切回来不丢线索。
    recalls: Mutex<Vec<MemoryRecall>>,
    /// 回合结束时附进 `TurnSummary.emotion` 的情绪（FFI 21 B；用户回合才有）。
    emotion: Mutex<Option<crate::emotion_ffi::EmotionStateView>>,
}

/// 排队的插话。`closed` 之后再来的插话一律拒绝（回合在收尾，不会再有人取）。
#[derive(Default)]
struct Steers {
    list: Vec<String>,
    closed: bool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn level_view(l: Level) -> CapabilityLevel {
    match l {
        Level::L1 => CapabilityLevel::L1,
        Level::L2 => CapabilityLevel::L2,
        Level::L3 => CapabilityLevel::L3,
    }
}

impl TurnCore {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        turn_id: String,
        session_id: String,
        origin: TurnOrigin,
        started_at: String,
        observer: Arc<dyn TurnObserver>,
        events: Arc<dyn EngineEvents>,
        dispatcher: Dispatcher,
        tickets: Option<Arc<Mutex<TicketGate>>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            turn_id,
            session_id,
            origin,
            started_at,
            state: Mutex::new(TurnState::Queued),
            observer: Mutex::new(observer),
            events,
            dispatcher,
            cancel: CancellationToken::new(),
            finished_flag: AtomicBool::new(false),
            emit: Mutex::new(Emit::default()),
            pending_ask: Mutex::new(None),
            pending_approval: Mutex::new(None),
            steers: Mutex::new(Steers::default()),
            usage: Mutex::new(UsageView::default()),
            tickets,
            recalls: Mutex::new(Vec::new()),
            emotion: Mutex::new(None),
        })
    }

    /// 回合结束前由调度方设上，`finish` 时附进 `TurnSummary`（FFI 21 B）。
    pub(crate) fn set_emotion(&self, e: crate::emotion_ffi::EmotionStateView) {
        *lock(&self.emotion) = Some(e);
    }

    pub(crate) fn brief(&self) -> TurnBrief {
        TurnBrief { turn_id: self.turn_id.clone(), session_id: self.session_id.clone(), origin: self.origin, started_at: self.started_at.clone() }
    }

    fn observer(&self) -> Arc<dyn TurnObserver> {
        lock(&self.observer).clone()
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.finished_flag.load(Ordering::SeqCst)
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
    }

    /// 等到被取消为止（已经取消的话立即返回）。
    pub(crate) async fn cancelled(&self) {
        self.cancel.cancelled().await;
    }

    pub(crate) fn post_turn_started(&self, brief: TurnBrief) {
        let events = self.events.clone();
        self.dispatcher.post(move || {
            if let Err(e) = events.on_turn_started(brief) {
                log::warn!("on_turn_started 回调失败：{e}");
            }
        });
    }

    fn post_attention(&self, kind: AttentionKind, title: String, body: String) {
        let events = self.events.clone();
        let item = AttentionItem { kind, turn_id: Some(self.turn_id.clone()), session_id: Some(self.session_id.clone()), title, body };
        self.dispatcher.post(move || {
            if let Err(e) = events.on_attention(item) {
                log::warn!("on_attention 回调失败：{e}");
            }
        });
    }

    /// 在 emit 锁内投递一个回调：先推完攒着的文本，结束后什么都不推。
    fn post(&self, what: &'static str, f: impl FnOnce(&Arc<dyn TurnObserver>, String) -> Result<(), crate::error::UiCallbackError> + Send + 'static) {
        let mut emit = lock(&self.emit);
        if emit.finished {
            return;
        }
        self.flush_locked(&mut emit);
        let observer = self.observer();
        let id = self.turn_id.clone();
        self.dispatcher.post(move || {
            if let Err(e) = f(&observer, id) {
                log::warn!("{what} 回调失败：{e}");
            }
        });
    }

    pub(crate) fn set_state(&self, state: TurnState) {
        if self.is_finished() {
            return;
        }
        *lock(&self.state) = state.clone();
        self.post("on_state", move |o, id| o.on_state(id, state));
    }

    pub(crate) fn state(&self) -> TurnState {
        lock(&self.state).clone()
    }

    pub(crate) fn push_text(&self, text: &str) {
        self.push(text, false);
    }

    pub(crate) fn push_reasoning(&self, text: &str) {
        self.push(text, true);
    }

    fn push(&self, text: &str, reasoning: bool) {
        let mut emit = lock(&self.emit);
        if emit.finished {
            return;
        }
        let buf = if reasoning { &mut emit.reasoning } else { &mut emit.text };
        buf.text.push_str(text);
        buf.chars += text.chars().count();
        let since = *buf.since.get_or_insert_with(Instant::now);
        if buf.chars >= FLUSH_CHARS || since.elapsed() >= FLUSH_INTERVAL {
            self.flush_buf(&mut emit, reasoning);
        }
    }

    /// 定时器调用：攒了超过 50 毫秒的就推出去。
    pub(crate) fn flush_due(&self) {
        let mut emit = lock(&self.emit);
        if emit.finished {
            return;
        }
        for reasoning in [true, false] {
            let buf = if reasoning { &emit.reasoning } else { &emit.text };
            if buf.since.is_some_and(|s| s.elapsed() >= FLUSH_INTERVAL) {
                self.flush_buf(&mut emit, reasoning);
            }
        }
    }

    fn flush_locked(&self, emit: &mut Emit) {
        self.flush_buf(emit, true);
        self.flush_buf(emit, false);
    }

    fn flush_buf(&self, emit: &mut Emit, reasoning: bool) {
        let (buf, seq) = if reasoning { (&mut emit.reasoning, &mut emit.next_reasoning_seq) } else { (&mut emit.text, &mut emit.next_text_seq) };
        if buf.text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut buf.text);
        buf.chars = 0;
        buf.since = None;
        let chunk = TextChunk { seq: *seq, text };
        *seq += 1;
        let observer = self.observer();
        let id = self.turn_id.clone();
        self.dispatcher.post(move || {
            let r = if reasoning { observer.on_reasoning(id, chunk) } else { observer.on_text(id, chunk) };
            if let Err(e) = r {
                log::warn!("文本回调失败：{e}");
            }
        });
    }

    pub(crate) fn post_tool(&self, ev: ToolEvent) {
        self.post("on_tool", move |o, id| o.on_tool(id, ev));
    }

    pub(crate) fn post_usage(&self, u: UsageView) {
        *lock(&self.usage) = u.clone();
        self.post("on_usage", move |o, id| o.on_usage(id, u));
    }

    /// 主动想起（FFI 17）：经派发线程推一次。和别的回调一样在 emit 锁里投递，所以一定在 `on_finished` 之前。
    pub(crate) fn post_memory_recall(&self, r: MemoryRecall) {
        lock(&self.recalls).push(r.clone());
        self.post("on_memory_recall", move |o, id| o.on_memory_recall(id, r));
    }

    fn set_pending_ask(&self, req: AskUserRequest, tx: oneshot::Sender<AskReply>) {
        *lock(&self.pending_ask) = Some(PendingAsk { req: req.clone(), tx });
        self.set_state(TurnState::WaitingUser { ask_id: req.ask_id.clone() });
        let q = req.question.clone();
        self.post("on_ask_user", move |o, id| o.on_ask_user(id, req));
        self.post_attention(AttentionKind::AskUser, "灵魂在等你回答".into(), q);
    }

    fn set_pending_approval(&self, ask: &ApprovalAsk, tx: oneshot::Sender<agent::ApprovalReply>) {
        let req = ApprovalRequest {
            request_id: ask.request_id.clone(),
            tool: ask.tool.clone(),
            level: level_view(ask.level),
            args_preview: ask.args_preview.clone(),
            scope_hash: ask.scope_hash.clone(),
            expires_in_sec: ask.expires_in_sec,
            // 带原因的审批（可疑重复执行）要确认的是「会不会重复」，不顺手给「本会话允许同类」（内核也兜底只当允许一次）
            session_grantable: self.origin != TurnOrigin::Autonomy && ActionCategory::of(ask.level).grantable() && ask.reason_code.is_none(),
            category: Some(ActionCategory::of(ask.level).as_str().to_string()),
            reason_code: ask.reason_code.map(str::to_string),
            reason: ask.reason.clone(),
        };
        *lock(&self.pending_approval) = Some(PendingApproval { req: req.clone(), tool: ask.tool.clone(), args: ask.args.clone(), level: ask.level, tx });
        self.set_state(TurnState::WaitingApproval { request_id: req.request_id.clone() });
        let body = format!("{}（{}）：{}", ask.tool, ask.level.as_str(), ask.args_preview);
        self.post("on_approval", move |o, id| o.on_approval(id, req));
        self.post_attention(AttentionKind::Approval, "有一个操作需要你批准".into(), body);
    }

    /// 换上新的 observer：先补发当前状态，再补发这一轮推过的主动想起（FFI 17），最后补发挂起的 ask_user / 审批（§5.2）。
    /// 已经结束的回合返回 NotFound。界面按回合 id 和门牌去重，重复收到没关系。
    pub(crate) fn attach(&self, observer: Arc<dyn TurnObserver>) -> Result<(), SoulError> {
        let mut emit = lock(&self.emit);
        if emit.finished {
            return Err(SoulError::NotFound { what: format!("回合 {} 已经结束", self.turn_id) });
        }
        self.flush_locked(&mut emit); // 攒着的推给旧的 observer
        *lock(&self.observer) = observer.clone();
        let id = self.turn_id.clone();
        let state = self.state();
        let recalls = lock(&self.recalls).clone();
        let ask = lock(&self.pending_ask).as_ref().map(|p| p.req.clone());
        let approval = lock(&self.pending_approval).as_ref().map(|p| p.req.clone());
        self.dispatcher.post(move || {
            if let Err(e) = observer.on_state(id.clone(), state) {
                log::warn!("补发 on_state 失败：{e}");
            }
            for r in recalls {
                if let Err(e) = observer.on_memory_recall(id.clone(), r) {
                    log::warn!("补发 on_memory_recall 失败：{e}");
                }
            }
            if let Some(a) = ask
                && let Err(e) = observer.on_ask_user(id.clone(), a)
            {
                log::warn!("补发 on_ask_user 失败：{e}");
            }
            if let Some(a) = approval
                && let Err(e) = observer.on_approval(id, a)
            {
                log::warn!("补发 on_approval 失败：{e}");
            }
        });
        Ok(())
    }

    /// 结束回合：先把攒着的文本推完，再推 `on_finished`，最后推引擎级的 `on_turn_finished`。只生效一次。
    pub(crate) fn finish(&self, outcome: TurnOutcome, steps: u32, error: Option<ErrorView>) {
        // 挂起的弹窗作废（发送端丢掉，等待方拿到默认值）
        lock(&self.pending_ask).take();
        lock(&self.pending_approval).take();
        let mut emit = lock(&self.emit);
        if emit.finished {
            return;
        }
        self.flush_locked(&mut emit);
        emit.finished = true;
        {
            // 关门。非取消的结束路径（步数上限、熔断、失败、结果不明）在回合循环里已经用 drain_steers 把剩下的插话
            // 落成了 steer 帧（H-04），走到这里队列是空的；还剩的只会是取消的回合（照旧丢弃，同电脑端）
            // 或者回合循环没跑起来（内部错误），记一笔
            let mut s = lock(&self.steers);
            s.closed = true;
            if !s.list.is_empty() {
                log::warn!("回合 {}（{outcome:?}）结束时还有 {} 条插话没进回合，丢弃", self.turn_id, s.list.len());
                s.list.clear();
            }
        }
        self.finished_flag.store(true, Ordering::SeqCst);

        let summary = TurnSummary { turn_id: self.turn_id.clone(), outcome, steps, usage: lock(&self.usage).clone(), error, last_ptr: None, emotion: lock(&self.emotion).take() };
        let observer = self.observer();
        let id = self.turn_id.clone();
        self.dispatcher.post(move || {
            if let Err(e) = observer.on_finished(id, summary) {
                log::warn!("on_finished 回调失败：{e}");
            }
        });
        let events = self.events.clone();
        let id = self.turn_id.clone();
        self.dispatcher.post(move || {
            if let Err(e) = events.on_turn_finished(id, outcome) {
                log::warn!("on_turn_finished 回调失败：{e}");
            }
        });
        drop(emit);
    }
}

/// 回合循环看到的界面：把事件转成 `TurnObserver` 回调。
pub(crate) struct FfiIo {
    pub(crate) core: Arc<TurnCore>,
}

fn state_of(p: Phase) -> TurnState {
    match p {
        Phase::Requesting { step } => TurnState::Requesting { step },
        Phase::Streaming { step } => TurnState::Streaming { step },
        Phase::RunningTool { step, tool } => TurnState::RunningTool { step, tool },
        Phase::WaitingUser { ask_id } => TurnState::WaitingUser { ask_id },
        Phase::WaitingApproval { request_id } => TurnState::WaitingApproval { request_id },
        Phase::Finishing => TurnState::Finishing,
    }
}

impl TurnIo for FfiIo {
    fn phase(&self, p: Phase) {
        // 等待态由挂起弹窗时设置（同时补发用），这里不重复推
        if matches!(p, Phase::WaitingApproval { .. } | Phase::WaitingUser { .. }) {
            return;
        }
        self.core.set_state(state_of(p));
    }

    fn text(&self, t: &str) {
        self.core.push_text(t);
    }

    fn reasoning(&self, t: &str) {
        self.core.push_reasoning(t);
    }

    fn tool(&self, n: ToolNote) {
        self.core.post_tool(ToolEvent {
            call_id: n.call_id,
            name: n.name,
            level: level_view(n.level),
            phase: match n.phase {
                agent::ToolPhase::Started => ToolPhase::Started,
                agent::ToolPhase::Succeeded => ToolPhase::Succeeded,
                agent::ToolPhase::Failed => ToolPhase::Failed,
                agent::ToolPhase::Denied => ToolPhase::Denied,
            },
            args_preview: n.args_preview,
            result_preview: n.result_preview,
            duration_ms: n.duration_ms,
            batch: n.batch,
        });
    }

    fn memory_recall(&self, r: RecallNote) {
        // 内核这边用 `recall::surface_name` 的小写名；认不出的按书房算（同 echoSearch 的兜底）
        let surface = match r.surface.as_str() {
            "sessions" => crate::echo_ffi::EchoSurface::Sessions,
            "ledger" => crate::echo_ffi::EchoSurface::Ledger,
            _ => crate::echo_ffi::EchoSurface::Docs,
        };
        self.core.post_memory_recall(MemoryRecall {
            ptr: r.ptr,
            snippet: r.snippet,
            score: r.score,
            surface,
            origin: r.origin,
            session_id: r.session_id,
            session_title: r.session_title,
            t: r.t,
        });
    }

    fn usage(&self, total: LlmUsage, calls: u32) {
        self.core.post_usage(UsageView {
            prompt_tokens: total.prompt_tokens,
            completion_tokens: total.completion_tokens,
            cached_tokens: total.cached_tokens,
            reasoning_tokens: total.reasoning_tokens,
            calls,
            cache_write_tokens: total.cache_write_tokens,
            cache_miss_tokens: total.cache_miss_tokens,
        });
    }

    fn ask_user<'a>(&'a self, req: AskRequest) -> Pin<Box<dyn Future<Output = AskReply> + Send + 'a>> {
        let (tx, rx) = oneshot::channel();
        self.core.set_pending_ask(
            AskUserRequest { ask_id: req.ask_id, question: req.question, options: req.options, allow_free_text: req.allow_free_text, ptr: None },
            tx,
        );
        Box::pin(async move { rx.await.unwrap_or(AskReply::Dismissed) })
    }

    fn request_approval<'a>(&'a self, req: ApprovalAsk) -> Pin<Box<dyn Future<Output = agent::ApprovalReply> + Send + 'a>> {
        let (tx, rx) = oneshot::channel();
        self.core.set_pending_approval(&req, tx);
        Box::pin(async move { rx.await.unwrap_or(agent::ApprovalReply::Denied) })
    }

    fn take_steers(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.core.steers).list)
    }

    fn close_steers(&self) -> Vec<String> {
        let mut s = lock(&self.core.steers);
        if s.list.is_empty() {
            s.closed = true;
        }
        std::mem::take(&mut s.list)
    }

    /// H-04：回合以非取消的方式结束。取走全部、同时关门（同一把锁里），之后的 `steer` 报 `TURN_FINISHING`，
    /// 已经 Ok 的一条都不会丢——回合循环把取到的落成 steer 帧。
    fn drain_steers(&self) -> Vec<String> {
        let mut s = lock(&self.core.steers);
        s.closed = true;
        std::mem::take(&mut s.list)
    }
}

/// 什么都不做的 observer（续跑的回合先用它，界面随后 `attach_observer`）。
pub(crate) struct NoopObserver;

impl TurnObserver for NoopObserver {
    fn on_state(&self, _: String, _: TurnState) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_text(&self, _: String, _: TextChunk) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_reasoning(&self, _: String, _: TextChunk) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_tool(&self, _: String, _: ToolEvent) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_ask_user(&self, _: String, _: AskUserRequest) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_approval(&self, _: String, _: ApprovalRequest) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_usage(&self, _: String, _: UsageView) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_memory_recall(&self, _: String, _: MemoryRecall) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
    fn on_finished(&self, _: String, _: TurnSummary) -> Result<(), crate::error::UiCallbackError> {
        Ok(())
    }
}

/// 回合句柄。Kotlin 在回合结束后 `close()`，回合中途不关闭（§5.6）。
#[derive(uniffi::Object)]
pub struct TurnHandle {
    core: Arc<TurnCore>,
}

impl TurnHandle {
    pub(crate) fn new(core: Arc<TurnCore>) -> Arc<Self> {
        Arc::new(Self { core })
    }
}

#[uniffi::export]
impl TurnHandle {
    pub fn turn_id(&self) -> String {
        self.core.turn_id.clone()
    }

    pub fn session_id(&self) -> String {
        self.core.session_id.clone()
    }

    pub fn state(&self) -> TurnState {
        self.core.state()
    }

    pub fn is_finished(&self) -> bool {
        self.core.is_finished()
    }

    /// 取消回合。幂等：调几次都一样。用户主动取消算「放弃」，不会再弹「续跑 / 放弃」。
    pub fn cancel(&self) {
        self.core.cancel();
    }

    /// 插话纠偏：下一步开头落成一条 user 帧（`steer: true`），提示进下一次请求的包尾。
    pub fn steer(&self, text: String) -> Result<(), SoulError> {
        let t = text.trim();
        if t.is_empty() {
            return Err(SoulError::invalid("EMPTY", "text", "插话不能为空"));
        }
        if self.core.is_finished() || self.core.cancel.is_cancelled() {
            return Err(SoulError::NotFound { what: format!("回合 {} 已经结束", self.core.turn_id) });
        }
        let mut s = lock(&self.core.steers);
        // 回合已经在收尾（最后一次取插话时一条都没有，已经关门）：明确拒绝，界面把原文还回输入框或开新回合
        if s.closed {
            return Err(SoulError::busy("TURN_FINISHING", "这一轮正在收尾，插话没有进去；等它结束后再发一条新消息"));
        }
        s.list.push(t.to_string());
        Ok(())
    }

    /// 回答 ask_user。
    pub fn answer(&self, ask_id: String, answer: AskAnswer) -> Result<(), SoulError> {
        let mut slot = lock(&self.core.pending_ask);
        match slot.as_ref() {
            Some(p) if p.req.ask_id == ask_id => {}
            _ => return Err(SoulError::NotFound { what: format!("ask_id={ask_id}") }),
        }
        let p = slot.take().expect("刚检查过");
        drop(slot);
        let reply = match answer {
            AskAnswer::Choice { index } => AskReply::Choice(index),
            AskAnswer::Text { text } => AskReply::Text(text),
            AskAnswer::Dismissed => AskReply::Dismissed,
        };
        let _ = p.tx.send(reply);
        Ok(())
    }

    /// 签发或拒绝审批票据。批准 = 用户本人在界面上签票（动作 = 工具名，范围 = 这次的参数，等级 = 这次要求的等级）。
    pub fn approve(&self, request_id: String, decision: ApprovalDecision) -> Result<(), SoulError> {
        let mut slot = lock(&self.core.pending_approval);
        match slot.as_ref() {
            Some(p) if p.req.request_id == request_id => {}
            _ => return Err(SoulError::NotFound { what: format!("request_id={request_id}") }),
        }
        let p = slot.take().expect("刚检查过");
        drop(slot);
        let reply = match decision {
            ApprovalDecision::Deny => agent::ApprovalReply::Denied,
            ApprovalDecision::Approve => {
                let Some(tickets) = &self.core.tickets else {
                    let _ = p.tx.send(agent::ApprovalReply::Denied);
                    return Err(SoulError::internal("这个回合没有票据闸门"));
                };
                let t = lock(tickets).issue(&p.tool, &p.args, p.level, None, soul_core::session::frame::now_ms());
                agent::ApprovalReply::Approved { ticket_id: t.id }
            }
        };
        let _ = p.tx.send(reply);
        Ok(())
    }

    /// 「本会话允许同类」（FFI 19 E）：这次照常签票据，之后这个会话同类动作不再问。
    /// 只给 L2：L3 是要每次人签的动作（账本闸门 `PROMISE_HUMAN_REQUIRED`），报 `Invalid(APPROVAL_NOT_GRANTABLE)`，审批留着不动。
    pub fn approve_for_session(&self, request_id: String) -> Result<(), SoulError> {
        let mut slot = lock(&self.core.pending_approval);
        let level = match slot.as_ref() {
            Some(p) if p.req.request_id == request_id => p.level,
            _ => return Err(SoulError::NotFound { what: format!("request_id={request_id}") }),
        };
        if !slot.as_ref().is_some_and(|p| p.req.session_grantable) {
            let what = ActionCategory::of(level).label();
            return Err(SoulError::invalid("APPROVAL_NOT_GRANTABLE", "request_id", format!("{what}要每次确认，不能本会话一直允许")));
        }
        let p = slot.take().expect("刚检查过");
        drop(slot);
        let Some(tickets) = &self.core.tickets else {
            let _ = p.tx.send(agent::ApprovalReply::Denied);
            return Err(SoulError::internal("这个回合没有票据闸门"));
        };
        let t = lock(tickets).issue(&p.tool, &p.args, p.level, None, soul_core::session::frame::now_ms());
        let _ = p.tx.send(agent::ApprovalReply::ApprovedForSession { ticket_id: t.id });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent::TurnIo;

    struct NoEvents;
    impl EngineEvents for NoEvents {
        fn on_turn_started(&self, _: TurnBrief) -> Result<(), crate::error::UiCallbackError> {
            Ok(())
        }
        fn on_turn_finished(&self, _: String, _: TurnOutcome) -> Result<(), crate::error::UiCallbackError> {
            Ok(())
        }
        fn on_doctor_report(&self, _: DoctorReport) -> Result<(), crate::error::UiCallbackError> {
            Ok(())
        }
        fn on_heartbeat(&self, _: HeartbeatOutcome) -> Result<(), crate::error::UiCallbackError> {
            Ok(())
        }
        fn on_inbox_changed(&self, _: u32) -> Result<(), crate::error::UiCallbackError> {
            Ok(())
        }
        fn on_read_only(&self, _: Option<ReadOnlyState>) -> Result<(), crate::error::UiCallbackError> {
            Ok(())
        }
        fn on_attention(&self, _: AttentionItem) -> Result<(), crate::error::UiCallbackError> {
            Ok(())
        }
    }

    /// 收尾窗口里的插话：要么被最后一次「取走或关门」吸收（回合再走一步），要么明确报 TURN_FINISHING——绝不 Ok 了又丢掉。
    #[test]
    fn steer_in_finishing_window_is_absorbed_or_rejected() {
        let core = TurnCore::new(
            "t_test".into(),
            "s_test".into(),
            TurnOrigin::User,
            "2026-12-09T00:00:00+08:00".into(),
            Arc::new(NoopObserver),
            Arc::new(NoEvents),
            crate::dispatch::Dispatcher::start().unwrap(),
            None,
        );
        let h = TurnHandle::new(core.clone());
        let io = FfiIo { core: core.clone() };
        // 收尾前到的插话：被吸收（回合据此再走一步），门不关
        h.steer("先看这个".into()).unwrap();
        assert_eq!(io.close_steers(), ["先看这个"]);
        h.steer("还有一句".into()).unwrap();
        assert_eq!(io.close_steers(), ["还有一句"]);
        // 一条都没有：关门；之后的插话明确报错
        assert!(io.close_steers().is_empty());
        match h.steer("晚了一步".into()) {
            Err(SoulError::Busy { code, .. }) => assert_eq!(code, "TURN_FINISHING"),
            other => panic!("应当明确拒绝：{other:?}"),
        }
        assert!(io.take_steers().is_empty(), "被拒的插话没有偷偷进队列");
        // 结束后：照旧报回合已结束
        core.finish(TurnOutcome::Completed, 1, None);
        assert!(matches!(h.steer("结束了".into()), Err(SoulError::NotFound { .. })));
    }

    fn core_with(observer: Arc<dyn TurnObserver>) -> Arc<TurnCore> {
        TurnCore::new(
            "t_test".into(),
            "s_test".into(),
            TurnOrigin::User,
            "2026-12-09T00:00:00+08:00".into(),
            observer,
            Arc::new(NoEvents),
            crate::dispatch::Dispatcher::start().unwrap(),
            None,
        )
    }

    /// H-04：非取消的结束路径用 drain_steers 一次取走全部并关门（同一把锁）；之后的插话明确报 TURN_FINISHING，
    /// 已经 Ok 的一条都不会落在队列里被 finish 丢掉。
    #[test]
    fn drain_takes_all_and_closes_the_door() {
        let core = core_with(Arc::new(NoopObserver));
        let h = TurnHandle::new(core.clone());
        let io = FfiIo { core: core.clone() };
        h.steer("先看这个".into()).unwrap();
        h.steer("  还有一句  ".into()).unwrap();
        assert_eq!(io.drain_steers(), ["先看这个", "还有一句"]);
        match h.steer("晚了一步".into()) {
            Err(SoulError::Busy { code, .. }) => assert_eq!(code, "TURN_FINISHING"),
            other => panic!("应当明确拒绝：{other:?}"),
        }
        assert!(io.drain_steers().is_empty() && io.take_steers().is_empty());
        core.finish(TurnOutcome::StepLimit, 1, None);
        assert!(lock(&core.steers).list.is_empty());
    }

    /// 主动想起：经派发线程推给观察者，在 on_finished 之前；工具事件带上批次号。
    #[test]
    fn memory_recall_and_tool_batch_reach_observer_before_finished() {
        struct Rec(Mutex<Vec<String>>);
        impl TurnObserver for Rec {
            fn on_state(&self, _: String, _: TurnState) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_text(&self, _: String, _: TextChunk) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_reasoning(&self, _: String, _: TextChunk) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_tool(&self, _: String, e: ToolEvent) -> Result<(), crate::error::UiCallbackError> {
                lock(&self.0).push(format!("tool:{}:{}", e.call_id, e.batch));
                Ok(())
            }
            fn on_ask_user(&self, _: String, _: AskUserRequest) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_approval(&self, _: String, _: ApprovalRequest) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_usage(&self, _: String, _: UsageView) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_memory_recall(&self, id: String, r: MemoryRecall) -> Result<(), crate::error::UiCallbackError> {
                lock(&self.0).push(format!("recall:{id}:{}:{:?}:{}:{}", r.ptr, r.surface, r.origin.unwrap_or_default(), r.t.unwrap_or_default()));
                Ok(())
            }
            fn on_finished(&self, _: String, _: TurnSummary) -> Result<(), crate::error::UiCallbackError> {
                lock(&self.0).push("finished".into());
                Ok(())
            }
        }
        let rec = Arc::new(Rec(Mutex::new(Vec::new())));
        let core = core_with(rec.clone());
        let io = FfiIo { core: core.clone() };
        io.tool(ToolNote {
            call_id: "c1".into(),
            name: "read_file".into(),
            level: Level::L1,
            phase: agent::ToolPhase::Started,
            args_preview: "{}".into(),
            result_preview: None,
            duration_ms: None,
            batch: 2,
        });
        let note = |ptr: &str| RecallNote {
            ptr: ptr.into(),
            snippet: "片段".into(),
            score: 0.8,
            surface: "ledger".into(),
            origin: Some("来自 书房电脑".into()),
            session_id: None,
            session_title: None,
            t: Some("2026-12-01T09:30:00+08:00".into()),
        };
        io.memory_recall(note("墨:7"));
        core.finish(TurnOutcome::Completed, 1, None);
        io.memory_recall(note("墨:8"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !lock(&rec.0).iter().any(|e| e == "finished") {
            assert!(Instant::now() < deadline, "5 秒内没收到 on_finished");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(*lock(&rec.0), ["tool:c1:2", "recall:t_test:墨:7:Ledger:来自 书房电脑:2026-12-01T09:30:00+08:00", "finished"], "结束之后的不再推");
    }

    /// 界面切走再切回来（attach_observer）：新的观察者先收到当前状态，再收到这一轮推过的主动想起，线索不丢。
    #[test]
    fn attach_replays_memory_recall_after_state() {
        struct Rec(Mutex<Vec<String>>);
        impl TurnObserver for Rec {
            fn on_state(&self, _: String, _: TurnState) -> Result<(), crate::error::UiCallbackError> {
                lock(&self.0).push("state".into());
                Ok(())
            }
            fn on_text(&self, _: String, _: TextChunk) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_reasoning(&self, _: String, _: TextChunk) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_tool(&self, _: String, _: ToolEvent) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_ask_user(&self, _: String, _: AskUserRequest) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_approval(&self, _: String, _: ApprovalRequest) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_usage(&self, _: String, _: UsageView) -> Result<(), crate::error::UiCallbackError> {
                Ok(())
            }
            fn on_memory_recall(&self, id: String, r: MemoryRecall) -> Result<(), crate::error::UiCallbackError> {
                lock(&self.0).push(format!("recall:{id}:{}", r.ptr));
                Ok(())
            }
            fn on_finished(&self, _: String, _: TurnSummary) -> Result<(), crate::error::UiCallbackError> {
                lock(&self.0).push("finished".into());
                Ok(())
            }
        }
        let core = core_with(Arc::new(NoopObserver));
        let io = FfiIo { core: core.clone() };
        io.memory_recall(RecallNote {
            ptr: "墨:3".into(),
            snippet: "片段".into(),
            score: 0.7,
            surface: "ledger".into(),
            origin: None,
            session_id: None,
            session_title: None,
            t: None,
        });
        let rec = Arc::new(Rec(Mutex::new(Vec::new())));
        core.attach(rec.clone()).unwrap();
        core.finish(TurnOutcome::Completed, 1, None);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !lock(&rec.0).iter().any(|e| e == "finished") {
            assert!(Instant::now() < deadline, "5 秒内没收到 on_finished");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*lock(&rec.0), ["state", "recall:t_test:墨:3", "finished"]);
        // 结束之后不能再接回
        assert!(matches!(core.attach(rec.clone()), Err(SoulError::NotFound { .. })));
    }
}