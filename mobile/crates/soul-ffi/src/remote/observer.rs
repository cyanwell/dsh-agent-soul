//! 远程灵魂的观察者（App 实现）和拉取式队列（Rust 实现，给鸿蒙用）。契约见 `UI-CONTRACT.md` §1.18 F。
//!
//! 回调一律经引擎的派发线程 `soul-ui-dispatch` 按先后执行，约定同 §1.9：不许阻塞、不许同步调引擎、出错只记日志。

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::Notify;

use super::types::*;
use crate::error::UiCallbackError;
use crate::pull::{MAX_BATCH, MAX_WAIT_MS};

/// 远程灵魂的事件流：连接状态、时间线、卡片、回合收尾。所有会话共用一个观察者。
#[uniffi::export(with_foreign)]
pub trait RemoteObserver: Send + Sync {
    fn on_connection(&self, status: RemoteStatus) -> Result<(), UiCallbackError>;
    /// 时间线的一项新增或变了：界面按 `item.key` upsert。
    fn on_item(&self, session_id: String, item: RemoteItem, inserted: bool) -> Result<(), UiCallbackError>;
    /// 清空这个会话的时间线，接下来整份重放。
    fn on_reset(&self, session_id: String) -> Result<(), UiCallbackError>;
    fn on_plan(&self, session_id: String, entries: Vec<RemotePlanEntry>) -> Result<(), UiCallbackError>;
    fn on_usage(&self, session_id: String, usage: RemoteUsage) -> Result<(), UiCallbackError>;
    fn on_config(&self, session_id: String, config: RemoteConfig) -> Result<(), UiCallbackError>;
    fn on_permission(&self, session_id: String, request: RemotePermission) -> Result<(), UiCallbackError>;
    fn on_elicitation(&self, session_id: Option<String>, request: RemoteElicitation) -> Result<(), UiCallbackError>;
    fn on_request_withdrawn(&self, session_id: Option<String>, request_key: String) -> Result<(), UiCallbackError>;
    /// 这台手机发起的回合收尾，每次 `remotePrompt` 恰好一次。
    fn on_turn_ended(&self, end: RemoteTurnEnd) -> Result<(), UiCallbackError>;
    fn on_ext(&self, method: String, params_json: String) -> Result<(), UiCallbackError>;
}

/// 拉取式队列里的一个事件：和 [`RemoteObserver`] 的 11 个方法一一对应。
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum RemoteEvent {
    Connection { status: RemoteStatus },
    Item { session_id: String, item: RemoteItem, inserted: bool },
    Reset { session_id: String },
    Plan { session_id: String, entries: Vec<RemotePlanEntry> },
    Usage { session_id: String, usage: RemoteUsage },
    Config { session_id: String, config: RemoteConfig },
    Permission { session_id: String, request: RemotePermission },
    Elicitation { session_id: Option<String>, request: RemoteElicitation },
    Withdrawn { session_id: Option<String>, request_key: String },
    TurnEnded { end: RemoteTurnEnd },
    Ext { method: String, params_json: String },
}

/// 远程事件队列的容量：满了丢最旧的。
pub const REMOTE_QUEUE_CAPACITY: usize = 4096;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

struct QState {
    /// (入队序号, 事件)。序号单调递增，队首序号 = 第一个元素的序号。
    items: VecDeque<(u64, RemoteEvent)>,
    next_id: u64,
    /// 还没取走的 `Item`：(会话, key) → 序号。同一项再来时原地替换，位置不变。
    pending_items: HashMap<(String, String), u64>,
    dropped: u64,
}

impl QState {
    fn forget(&mut self, ev: &RemoteEvent, id: u64) {
        if let RemoteEvent::Item { session_id, item, .. } = ev {
            let k = (session_id.clone(), item.key.clone());
            if self.pending_items.get(&k) == Some(&id) {
                self.pending_items.remove(&k);
            }
        }
    }
}

struct RemoteQueueInner {
    state: Mutex<QState>,
    notify: Notify,
    capacity: usize,
}

impl RemoteQueueInner {
    fn new(capacity: usize) -> Self {
        Self { state: Mutex::new(QState { items: VecDeque::new(), next_id: 0, pending_items: HashMap::new(), dropped: 0 }), notify: Notify::new(), capacity: capacity.max(1) }
    }

    fn push(&self, ev: RemoteEvent) {
        {
            let mut st = lock(&self.state);
            // 同一会话、同一 key 的 Item 还没取走：原地换成最新一份（`inserted` 取两次里任意一次为真）
            if let RemoteEvent::Item { session_id, item, inserted } = &ev {
                let k = (session_id.clone(), item.key.clone());
                if let Some(&id) = st.pending_items.get(&k)
                    && let Some(front) = st.items.front().map(|(i, _)| *i)
                    && let Some(slot) = st.items.get_mut((id - front) as usize)
                {
                    let was_inserted = matches!(&slot.1, RemoteEvent::Item { inserted: true, .. });
                    slot.1 = RemoteEvent::Item { session_id: session_id.clone(), item: item.clone(), inserted: *inserted || was_inserted };
                    drop(st);
                    self.notify.notify_waiters();
                    return;
                }
            }
            if st.items.len() >= self.capacity
                && let Some((id, old)) = st.items.pop_front()
            {
                st.forget(&old, id);
                st.dropped += 1;
            }
            let id = st.next_id;
            st.next_id += 1;
            if let RemoteEvent::Item { session_id, item, .. } = &ev {
                st.pending_items.insert((session_id.clone(), item.key.clone()), id);
            }
            st.items.push_back((id, ev));
        }
        self.notify.notify_waiters();
    }

    async fn next_batch(&self, max_items: u32, wait_ms: u64) -> Vec<RemoteEvent> {
        let max = max_items.clamp(1, MAX_BATCH) as usize;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms.min(MAX_WAIT_MS));
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut st = lock(&self.state);
                if !st.items.is_empty() {
                    let n = max.min(st.items.len());
                    let taken: Vec<(u64, RemoteEvent)> = st.items.drain(..n).collect();
                    for (id, ev) in &taken {
                        st.forget(ev, *id);
                    }
                    return taken.into_iter().map(|(_, e)| e).collect();
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return Vec::new();
            }
        }
    }
}

/// 远程事件队列：`observer()` 交给 `remoteConnect`，App 循环 `next_batch` 拉取。
#[derive(uniffi::Object)]
pub struct RemoteEventQueue {
    queue: Arc<RemoteQueueInner>,
}

#[uniffi::export(async_runtime = "tokio")]
impl RemoteEventQueue {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { queue: Arc::new(RemoteQueueInner::new(REMOTE_QUEUE_CAPACITY)) })
    }

    /// 交给 `remote_connect` 的观察者；多次调用返回的都写进同一个队列。
    pub fn observer(self: Arc<Self>) -> Arc<dyn RemoteObserver> {
        Arc::new(RemoteSink(self.queue.clone()))
    }

    /// 取一批事件，规则同 §1.16：有就立即取走最多 `max_items` 条（1..=256），没有就等到有或 `wait_ms`（上限 60000）到了。
    pub async fn next_batch(&self, max_items: u32, wait_ms: u64) -> Vec<RemoteEvent> {
        self.queue.next_batch(max_items, wait_ms).await
    }

    /// 因为队列满而丢掉的事件数。变大以后，界面对当前会话 `remoteLoad` 一次重新对齐。
    pub fn dropped(&self) -> u64 {
        lock(&self.queue.state).dropped
    }
}

struct RemoteSink(Arc<RemoteQueueInner>);

impl RemoteObserver for RemoteSink {
    fn on_connection(&self, status: RemoteStatus) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Connection { status });
        Ok(())
    }
    fn on_item(&self, session_id: String, item: RemoteItem, inserted: bool) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Item { session_id, item, inserted });
        Ok(())
    }
    fn on_reset(&self, session_id: String) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Reset { session_id });
        Ok(())
    }
    fn on_plan(&self, session_id: String, entries: Vec<RemotePlanEntry>) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Plan { session_id, entries });
        Ok(())
    }
    fn on_usage(&self, session_id: String, usage: RemoteUsage) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Usage { session_id, usage });
        Ok(())
    }
    fn on_config(&self, session_id: String, config: RemoteConfig) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Config { session_id, config });
        Ok(())
    }
    fn on_permission(&self, session_id: String, request: RemotePermission) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Permission { session_id, request });
        Ok(())
    }
    fn on_elicitation(&self, session_id: Option<String>, request: RemoteElicitation) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Elicitation { session_id, request });
        Ok(())
    }
    fn on_request_withdrawn(&self, session_id: Option<String>, request_key: String) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Withdrawn { session_id, request_key });
        Ok(())
    }
    fn on_turn_ended(&self, end: RemoteTurnEnd) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::TurnEnded { end });
        Ok(())
    }
    fn on_ext(&self, method: String, params_json: String) -> Result<(), UiCallbackError> {
        self.0.push(RemoteEvent::Ext { method, params_json });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    fn item(sid: &str, key: &str, text: &str, inserted: bool) -> RemoteEvent {
        RemoteEvent::Item {
            session_id: sid.into(),
            item: RemoteItem {
                key: key.into(),
                kind: RemoteItemKind::Agent,
                text: text.into(),
                seq: None,
                attachments: 0,
                pointers: vec![],
                tool_title: None,
                tool_kind: None,
                tool_status: None,
            },
            inserted,
        }
    }

    fn text_of(e: &RemoteEvent) -> (&str, &str, bool) {
        match e {
            RemoteEvent::Item { item, inserted, .. } => (item.key.as_str(), item.text.as_str(), *inserted),
            _ => ("", "", false),
        }
    }

    /// 同一会话同一 key 的 Item 在队列里原地合并；取走以后再来的另起一条；别的会话、别的事件不受影响。
    #[test]
    fn items_coalesce_in_place() {
        let rt = rt();
        let q = RemoteQueueInner::new(16);
        q.push(item("s1", "a", "你", true));
        q.push(RemoteEvent::Reset { session_id: "s2".into() });
        q.push(item("s1", "a", "你好", false));
        q.push(item("s2", "a", "别的会话", true));
        q.push(item("s1", "a", "你好呀", false));
        let got = rt.block_on(q.next_batch(10, 0));
        assert_eq!(got.len(), 3);
        assert_eq!(text_of(&got[0]), ("a", "你好呀", true), "位置取第一次进队的，内容取最新，inserted 保留");
        assert!(matches!(got[1], RemoteEvent::Reset { .. }));
        assert_eq!(text_of(&got[2]), ("a", "别的会话", true));
        q.push(item("s1", "a", "再来", false));
        assert_eq!(text_of(&rt.block_on(q.next_batch(10, 0))[0]), ("a", "再来", false), "取走以后另起一条");
    }

    /// 满了丢最旧的，丢掉的 Item 不再被合并命中。
    #[test]
    fn bounded_drops_oldest() {
        let rt = rt();
        let q = RemoteQueueInner::new(2);
        q.push(item("s", "a", "1", true));
        q.push(item("s", "b", "2", true));
        q.push(item("s", "c", "3", true));
        assert_eq!(lock(&q.state).dropped, 1);
        q.push(item("s", "a", "4", false));
        let got: Vec<_> = rt.block_on(q.next_batch(10, 0)).iter().map(|e| text_of(e).1.to_string()).collect();
        assert_eq!(got, ["3", "4"], "b 被挤掉；a 已丢，重新进队");
        assert_eq!(lock(&q.state).dropped, 2);
    }
}
