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
use soul_core::agent::{self, ApprovalAsk, AskReply, AskRequest, LlmUsage, Phase, ToolNote, TurnIo};
use soul_core::capability::{Level, TicketGate};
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
        })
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
        };
        *lock(&self.pending_approval) = Some(PendingApproval { req: req.clone(), tool: ask.tool.clone(), args: ask.args.clone(), level: ask.level, tx });
        self.set_state(TurnState::WaitingApproval { request_id: req.request_id.clone() });
        let body = format!("{}（{}）：{}", ask.tool, ask.level.as_str(), ask.args_preview);
        self.post("on_approval", move |o, id| o.on_approval(id, req));
        self.post_attention(AttentionKind::Approval, "有一个操作需要你批准".into(), body);
    }

    /// 换上新的 observer：先补发当前状态，再补发挂起的 ask_user / 审批（§5.2）。已经结束的回合返回 NotFound。
    pub(crate) fn attach(&self, observer: Arc<dyn TurnObserver>) -> Result<(), SoulError> {
        let mut emit = lock(&self.emit);
        if emit.finished {
            return Err(SoulError::NotFound { what: format!("回合 {} 已经结束", self.turn_id) });
        }
        self.flush_locked(&mut emit); // 攒着的推给旧的 observer
        *lock(&self.observer) = observer.clone();
        let id = self.turn_id.clone();
        let state = self.state();
        let ask = lock(&self.pending_ask).as_ref().map(|p| p.req.clone());
        let approval = lock(&self.pending_approval).as_ref().map(|p| p.req.clone());
        self.dispatcher.post(move || {
            if let Err(e) = observer.on_state(id.clone(), state) {
                log::warn!("补发 on_state 失败：{e}");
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
            // 别的结束方式（取消、失败、步数上限）也关门；万一有没被取走的插话，记一笔（它们不会进任何回合）
            let mut s = lock(&self.steers);
            s.closed = true;
            if !s.list.is_empty() {
                log::warn!("回合 {} 结束时还有 {} 条插话没被取走", self.turn_id, s.list.len());
                s.list.clear();
            }
        }
        self.finished_flag.store(true, Ordering::SeqCst);

        let summary = TurnSummary { turn_id: self.turn_id.clone(), outcome, steps, usage: lock(&self.usage).clone(), error, last_ptr: None };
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
}