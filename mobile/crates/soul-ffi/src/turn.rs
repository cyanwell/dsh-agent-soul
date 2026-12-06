//! 回合核心与回合句柄（DESIGN.md §5.2、§5.3）。
//!
//! 顺序保证：所有「检查是否已结束 + 投递回调」都在 `emit` 锁内完成，回调本身由派发线程按 FIFO 执行，
//! 所以同一回合的事件严格有序，`on_finished` 恰好一次且是最后一次，之后不会再有任何回调。
//! （投递只是往通道里放任务，不是调用回调，所以不违反「从不在持锁时调用回调」。）

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use crate::callbacks::{EngineEvents, TurnObserver};
use crate::dispatch::Dispatcher;
use crate::error::SoulError;
use crate::types::*;

/// 文本合并阈值：满 64 个字或满 50 毫秒，先到者为准。
pub const FLUSH_CHARS: usize = 64;
pub const FLUSH_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Emit {
    buf: String,
    chars: usize,
    since: Option<Instant>,
    next_seq: u64,
    finished: bool,
}

pub(crate) struct TurnCore {
    turn_id: String,
    session_id: String,
    state: Mutex<TurnState>,
    observer: Mutex<Arc<dyn TurnObserver>>,
    events: Arc<dyn EngineEvents>,
    dispatcher: Dispatcher,
    cancel_tx: watch::Sender<bool>,
    finished_flag: AtomicBool,
    emit: Mutex<Emit>,
}

impl TurnCore {
    pub(crate) fn new(
        turn_id: String,
        session_id: String,
        observer: Arc<dyn TurnObserver>,
        events: Arc<dyn EngineEvents>,
        dispatcher: Dispatcher,
    ) -> Arc<Self> {
        let (cancel_tx, _rx) = watch::channel(false);
        Arc::new(Self {
            turn_id,
            session_id,
            state: Mutex::new(TurnState::Queued),
            observer: Mutex::new(observer),
            events,
            dispatcher,
            cancel_tx,
            finished_flag: AtomicBool::new(false),
            emit: Mutex::new(Emit::default()),
        })
    }

    fn observer(&self) -> Arc<dyn TurnObserver> {
        self.observer.lock().expect("observer 锁中毒").clone()
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.finished_flag.load(Ordering::SeqCst)
    }

    pub(crate) fn cancel(&self) {
        self.cancel_tx.send_replace(true);
    }

    /// 等到被取消为止（已经取消的话立即返回）。
    pub(crate) async fn cancelled(&self) {
        let mut rx = self.cancel_tx.subscribe();
        let _ = rx.wait_for(|c| *c).await;
    }

    pub(crate) fn post_turn_started(&self, brief: TurnBrief) {
        let events = self.events.clone();
        self.dispatcher.post(move || {
            if let Err(e) = events.on_turn_started(brief) {
                log::warn!("on_turn_started 回调失败：{e}");
            }
        });
    }

    pub(crate) fn set_state(&self, state: TurnState) {
        let emit = self.emit.lock().expect("emit 锁中毒");
        if emit.finished {
            return;
        }
        *self.state.lock().expect("state 锁中毒") = state.clone();
        let observer = self.observer();
        let id = self.turn_id.clone();
        self.dispatcher.post(move || {
            if let Err(e) = observer.on_state(id, state) {
                log::warn!("on_state 回调失败：{e}");
            }
        });
        drop(emit);
    }

    pub(crate) fn push_text(&self, text: &str) {
        let mut emit = self.emit.lock().expect("emit 锁中毒");
        if emit.finished {
            return;
        }
        emit.buf.push_str(text);
        emit.chars += text.chars().count();
        let since = *emit.since.get_or_insert_with(Instant::now);
        if emit.chars >= FLUSH_CHARS || since.elapsed() >= FLUSH_INTERVAL {
            self.flush_locked(&mut emit);
        }
    }

    fn flush_locked(&self, emit: &mut Emit) {
        if emit.buf.is_empty() {
            return;
        }
        let text = std::mem::take(&mut emit.buf);
        emit.chars = 0;
        emit.since = None;
        let seq = emit.next_seq;
        emit.next_seq += 1;
        let observer = self.observer();
        let id = self.turn_id.clone();
        self.dispatcher.post(move || {
            if let Err(e) = observer.on_text(id, TextChunk { seq, text }) {
                log::warn!("on_text 回调失败：{e}");
            }
        });
    }

    /// 结束回合：先把攒着的文本推完，再推 `on_finished`，最后推引擎级的 `on_turn_finished`。只生效一次。
    pub(crate) fn finish(&self, outcome: TurnOutcome, steps: u32, error: Option<ErrorView>) {
        let mut emit = self.emit.lock().expect("emit 锁中毒");
        if emit.finished {
            return;
        }
        self.flush_locked(&mut emit);
        emit.finished = true;
        self.finished_flag.store(true, Ordering::SeqCst);

        let summary = TurnSummary {
            turn_id: self.turn_id.clone(),
            outcome,
            steps,
            usage: UsageView::default(),
            error,
            last_ptr: None,
        };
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
        self.core.state.lock().expect("state 锁中毒").clone()
    }

    pub fn is_finished(&self) -> bool {
        self.core.is_finished()
    }

    /// 取消回合。幂等：调几次都一样。
    pub fn cancel(&self) {
        self.core.cancel();
    }

    /// 插话纠偏。P3 落地。
    pub fn steer(&self, text: String) -> Result<(), SoulError> {
        let _ = text;
        Err(SoulError::invalid("NOT_IMPLEMENTED", "steer", "插话纠偏在 P3 落地"))
    }

    /// 回答 ask_user。P3 落地；P0 没有挂起的问题。
    pub fn answer(&self, ask_id: String, answer: AskAnswer) -> Result<(), SoulError> {
        let _ = answer;
        Err(SoulError::NotFound { what: format!("ask_id={ask_id}") })
    }

    /// 签发或拒绝审批票据。P3 落地；P0 没有挂起的审批。
    pub fn approve(&self, request_id: String, decision: ApprovalDecision) -> Result<(), SoulError> {
        let _ = decision;
        Err(SoulError::NotFound { what: format!("request_id={request_id}") })
    }
}
