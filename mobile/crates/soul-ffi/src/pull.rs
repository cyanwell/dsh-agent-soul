//! FFI 16：拉取式事件队列与内存密钥加密器（UI-CONTRACT §1.16）。
//!
//! 鸿蒙 NEXT 的 ArkTS 只有一个 JS 线程，Rust 在 tokio 线程上同步调 JS 实现的回调会直接失败。
//! 这里的三样东西都是 **Rust 实现的** trait 对象，交给引擎时不经过 JS，App 主动 `next_batch` 拉取：
//! - [`memory_key_cipher`]：内存里的数据密钥做 AES-256-GCM，代替 JS 实现的 `SecretCipher`；
//! - [`TurnEventQueue`]：`observer()` 交给回合，事件按到达顺序排队；
//! - [`EngineEventQueue`]：`events()` 交给 `SoulEngine::open`。
//!
//! 和平台无关，iOS、安卓也能用；那两端照旧用回调也可以。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use tokio::sync::Notify;
use zeroize::{Zeroize, Zeroizing};

use crate::callbacks::{EngineEvents, SecretCipher, TurnObserver};
use crate::error::{CipherError, SoulError, UiCallbackError};
use crate::types::*;

/// `next_batch` 一次最多取几条。
pub const MAX_BATCH: u32 = 256;
/// `next_batch` 最多等多久。
pub const MAX_WAIT_MS: u64 = 60_000;
/// 引擎事件队列的容量：满了丢最旧的。
pub const ENGINE_QUEUE_CAPACITY: usize = 256;
/// 数据密钥的长度（AES-256）。
pub const DATA_KEY_LEN: usize = 32;

/// 密文格式版本，和安卓 KeystoreCipher、iOS KeychainCipher 一样：`0x01 | nonce(12) | 密文 | 标签(16)`。
const FORMAT_VERSION: u8 = 0x01;
const TAG_LEN: usize = 16;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// —— 内存密钥加密器 ——

struct MemoryKeyCipher {
    key: LessSafeKey,
    rng: SystemRandom,
}

/// 用 App 给的 32 字节数据密钥做一个 `SecretCipher`（AES-256-GCM，ring）。
///
/// - `alias` 作为附加认证数据：一个别名的密文换个别名解不开。
/// - 解不开（数据密钥换过、密文被改动、格式不对）报 `CipherError::Failed`，引擎据此把 key 标成「需要重新输入」。
/// - 传进来的字节用完即清零；ring 内部的密钥调度表随对象释放。
#[uniffi::export]
pub fn memory_key_cipher(data_key: Vec<u8>) -> Result<Arc<dyn SecretCipher>, SoulError> {
    let data_key = Zeroizing::new(data_key);
    if data_key.len() != DATA_KEY_LEN {
        return Err(SoulError::Invalid {
            code: "CIPHER_KEY_LENGTH".into(),
            field: "dataKey".into(),
            detail: format!("数据密钥必须正好 {DATA_KEY_LEN} 字节，收到 {} 字节", data_key.len()),
        });
    }
    let unbound = UnboundKey::new(&AES_256_GCM, &data_key[..]).map_err(|_| SoulError::internal("AES-256-GCM 密钥初始化失败"))?;
    Ok(Arc::new(MemoryKeyCipher { key: LessSafeKey::new(unbound), rng: SystemRandom::new() }))
}

impl SecretCipher for MemoryKeyCipher {
    fn encrypt(&self, alias: String, plaintext: Vec<u8>) -> Result<Vec<u8>, CipherError> {
        let plaintext = Zeroizing::new(plaintext);
        let mut nonce = [0u8; NONCE_LEN];
        self.rng.fill(&mut nonce).map_err(|_| CipherError::Failed { detail: "系统随机数不可用".into() })?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + plaintext.len() + TAG_LEN);
        out.push(FORMAT_VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&plaintext);
        let sealed = self.key.seal_in_place_separate_tag(Nonce::assume_unique_for_key(nonce), Aad::from(alias.as_bytes()), &mut out[1 + NONCE_LEN..]);
        match sealed {
            Ok(tag) => {
                out.extend_from_slice(tag.as_ref());
                Ok(out)
            }
            Err(_) => {
                // 失败时 out 里可能还是明文：清零再报错
                out.zeroize();
                Err(CipherError::Failed { detail: "加密失败".into() })
            }
        }
    }

    fn decrypt(&self, alias: String, ciphertext: Vec<u8>) -> Result<Vec<u8>, CipherError> {
        if ciphertext.len() < 1 + NONCE_LEN + TAG_LEN || ciphertext[0] != FORMAT_VERSION {
            return Err(CipherError::Failed { detail: format!("密文格式不对（长度 {}）", ciphertext.len()) });
        }
        let nonce = Nonce::try_assume_unique_for_key(&ciphertext[1..1 + NONCE_LEN]).map_err(|_| CipherError::Failed { detail: "nonce 长度不对".into() })?;
        let mut body = Zeroizing::new(ciphertext[1 + NONCE_LEN..].to_vec());
        let plain = self
            .key
            .open_in_place(nonce, Aad::from(alias.as_bytes()), body.as_mut_slice())
            .map_err(|_| CipherError::Failed { detail: "认证失败：数据密钥对不上、别名不对，或者密文被改动".into() })?;
        Ok(plain.to_vec())
    }
}

// —— 通用队列 ——

struct QueueState<T> {
    items: VecDeque<T>,
    /// 收到了最后一条（回合的 Finished）：之后来的一律丢掉。
    finished: bool,
    /// 丢掉的条数：回合队列是 Finished 之后来的，引擎队列是满了挤掉的最旧的。
    dropped: u64,
}

/// 多生产者、可多消费者的事件队列。生产者是引擎的派发线程（只做加锁入队和唤醒，不阻塞），
/// 消费者是 App 的 `next_batch`。
struct Queue<T> {
    state: Mutex<QueueState<T>>,
    notify: Notify,
    /// `None` 表示不限容量。
    capacity: Option<usize>,
}

impl<T> Queue<T> {
    fn new(capacity: Option<usize>) -> Self {
        Self { state: Mutex::new(QueueState { items: VecDeque::new(), finished: false, dropped: 0 }), notify: Notify::new(), capacity }
    }

    /// 入队；`last` 为 true 表示这是最后一条，之后关门。
    fn push(&self, item: T, last: bool) {
        {
            let mut st = lock(&self.state);
            if st.finished {
                st.dropped += 1;
                return;
            }
            if let Some(cap) = self.capacity
                && st.items.len() >= cap
            {
                st.items.pop_front();
                st.dropped += 1;
            }
            st.items.push_back(item);
            st.finished = last;
        }
        self.notify.notify_waiters();
    }

    /// 有就立即取走最多 `max_items` 条；没有就等到有，或者 `wait_ms` 到了返回空。已经关门而且取完了，立即返回空。
    async fn next_batch(&self, max_items: u32, wait_ms: u64) -> Vec<T> {
        let max = max_items.clamp(1, MAX_BATCH) as usize;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(wait_ms.min(MAX_WAIT_MS));
        loop {
            // 先登记等待，再看队列：两步之间入队的事件也能把我们叫醒，不会漏
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut st = lock(&self.state);
                if !st.items.is_empty() {
                    let n = max.min(st.items.len());
                    return st.items.drain(..n).collect();
                }
                if st.finished {
                    return Vec::new();
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return Vec::new();
            }
        }
    }

    fn finished(&self) -> bool {
        lock(&self.state).finished
    }

    fn dropped(&self) -> u64 {
        lock(&self.state).dropped
    }
}

// —— 回合事件 ——

/// 回合里的一个事件：`TurnObserver` 的 9 个方法各对应一个变体，字段就是方法参数。
#[derive(Debug, Clone, uniffi::Enum)]
pub enum TurnEvent {
    State { turn_id: String, state: TurnState },
    Text { turn_id: String, chunk: TextChunk },
    Reasoning { turn_id: String, chunk: TextChunk },
    Tool { turn_id: String, event: ToolEvent },
    AskUser { turn_id: String, request: AskUserRequest },
    Approval { turn_id: String, request: ApprovalRequest },
    Usage { turn_id: String, usage: UsageView },
    /// 主动想起把一条旧记忆放进了包尾（FFI 17）。
    MemoryRecall { turn_id: String, recall: MemoryRecall },
    /// 恰好一次，而且是最后一条。
    Finished { turn_id: String, summary: TurnSummary },
}

/// 回合事件队列：一个回合一个。不限容量（一个回合是有限的），不丢；`Finished` 之后来的丢掉并计数。
#[derive(uniffi::Object)]
pub struct TurnEventQueue {
    queue: Arc<Queue<TurnEvent>>,
}

#[uniffi::export(async_runtime = "tokio")]
impl TurnEventQueue {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { queue: Arc::new(Queue::new(None)) })
    }

    /// 交给 `start_turn` / `attach_observer` / `resolve_interrupted` / `debug_demo_turn` 的观察者。
    /// 多次调用返回的观察者都写进同一个队列。
    pub fn observer(self: Arc<Self>) -> Arc<dyn TurnObserver> {
        Arc::new(TurnSink(self.queue.clone()))
    }

    /// 取一批事件：有就立即取走最多 `max_items` 条（1..=256）；没有就等到有，或者 `wait_ms`（上限 60000）到了返回空。
    /// 回合已经结束而且全部取完时，立即返回空。
    pub async fn next_batch(&self, max_items: u32, wait_ms: u64) -> Vec<TurnEvent> {
        self.queue.next_batch(max_items, wait_ms).await
    }

    /// 已经收到 `Finished`（不管取没取走）。
    pub fn is_finished(&self) -> bool {
        self.queue.finished()
    }

    /// `Finished` 之后又来、被丢掉的事件数。合同要求恒为 0。
    pub fn dropped_after_finish(&self) -> u64 {
        self.queue.dropped()
    }
}

struct TurnSink(Arc<Queue<TurnEvent>>);

impl TurnObserver for TurnSink {
    fn on_state(&self, turn_id: String, state: TurnState) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::State { turn_id, state }, false);
        Ok(())
    }

    fn on_text(&self, turn_id: String, chunk: TextChunk) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::Text { turn_id, chunk }, false);
        Ok(())
    }

    fn on_reasoning(&self, turn_id: String, chunk: TextChunk) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::Reasoning { turn_id, chunk }, false);
        Ok(())
    }

    fn on_tool(&self, turn_id: String, event: ToolEvent) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::Tool { turn_id, event }, false);
        Ok(())
    }

    fn on_ask_user(&self, turn_id: String, request: AskUserRequest) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::AskUser { turn_id, request }, false);
        Ok(())
    }

    fn on_approval(&self, turn_id: String, request: ApprovalRequest) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::Approval { turn_id, request }, false);
        Ok(())
    }

    fn on_usage(&self, turn_id: String, usage: UsageView) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::Usage { turn_id, usage }, false);
        Ok(())
    }

    fn on_memory_recall(&self, turn_id: String, recall: MemoryRecall) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::MemoryRecall { turn_id, recall }, false);
        Ok(())
    }

    fn on_finished(&self, turn_id: String, summary: TurnSummary) -> Result<(), UiCallbackError> {
        self.0.push(TurnEvent::Finished { turn_id, summary }, true);
        Ok(())
    }
}

// —— 引擎事件 ——

/// 引擎级事件：`EngineEvents` 的 7 个方法各对应一个变体。
/// 变体名用 `Doctor` 而不是 `DoctorReport`：Kotlin 的 sealed class 里，同名嵌套类会遮住同名的记录类型。
#[derive(Debug, Clone, uniffi::Enum)]
pub enum EngineEvent {
    TurnStarted { brief: TurnBrief },
    TurnFinished { turn_id: String, outcome: TurnOutcome },
    Doctor { report: DoctorReport },
    Heartbeat { outcome: HeartbeatOutcome },
    InboxChanged { unread: u32 },
    ReadOnly { state: Option<ReadOnlyState> },
    Attention { item: AttentionItem },
}

/// 引擎事件队列：一个引擎一个。容量 256，满了丢最旧的（和安卓的 `DROP_OLDEST` 同一个思路）。
#[derive(uniffi::Object)]
pub struct EngineEventQueue {
    queue: Arc<Queue<EngineEvent>>,
}

#[uniffi::export(async_runtime = "tokio")]
impl EngineEventQueue {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self { queue: Arc::new(Queue::new(Some(ENGINE_QUEUE_CAPACITY))) })
    }

    /// 传给 `SoulEngine::open` 的事件接收端。
    pub fn events(self: Arc<Self>) -> Arc<dyn EngineEvents> {
        Arc::new(EngineSink(self.queue.clone()))
    }

    /// 取一批事件，规则同 `TurnEventQueue::next_batch`。引擎事件没有结束，空列表只表示这段时间里没有事件。
    pub async fn next_batch(&self, max_items: u32, wait_ms: u64) -> Vec<EngineEvent> {
        self.queue.next_batch(max_items, wait_ms).await
    }

    /// 因为队列满而丢掉的事件数。
    pub fn dropped(&self) -> u64 {
        self.queue.dropped()
    }
}

struct EngineSink(Arc<Queue<EngineEvent>>);

impl EngineEvents for EngineSink {
    fn on_turn_started(&self, brief: TurnBrief) -> Result<(), UiCallbackError> {
        self.0.push(EngineEvent::TurnStarted { brief }, false);
        Ok(())
    }

    fn on_turn_finished(&self, turn_id: String, outcome: TurnOutcome) -> Result<(), UiCallbackError> {
        self.0.push(EngineEvent::TurnFinished { turn_id, outcome }, false);
        Ok(())
    }

    fn on_doctor_report(&self, report: DoctorReport) -> Result<(), UiCallbackError> {
        self.0.push(EngineEvent::Doctor { report }, false);
        Ok(())
    }

    fn on_heartbeat(&self, outcome: HeartbeatOutcome) -> Result<(), UiCallbackError> {
        self.0.push(EngineEvent::Heartbeat { outcome }, false);
        Ok(())
    }

    fn on_inbox_changed(&self, unread: u32) -> Result<(), UiCallbackError> {
        self.0.push(EngineEvent::InboxChanged { unread }, false);
        Ok(())
    }

    fn on_read_only(&self, state: Option<ReadOnlyState>) -> Result<(), UiCallbackError> {
        self.0.push(EngineEvent::ReadOnly { state }, false);
        Ok(())
    }

    fn on_attention(&self, item: AttentionItem) -> Result<(), UiCallbackError> {
        self.0.push(EngineEvent::Attention { item }, false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
    }

    #[test]
    fn batches_keep_order_and_respect_max() {
        let rt = rt();
        let q = Queue::<u32>::new(None);
        for i in 0..10 {
            q.push(i, false);
        }
        assert_eq!(rt.block_on(q.next_batch(4, 0)), [0, 1, 2, 3]);
        assert_eq!(rt.block_on(q.next_batch(0, 0)), [4], "0 按 1 算");
        assert_eq!(rt.block_on(q.next_batch(1000, 0)), [5, 6, 7, 8, 9], "上限 256，剩几条拿几条");
        assert!(rt.block_on(q.next_batch(10, 0)).is_empty());
    }

    #[test]
    fn waits_until_timeout_or_item() {
        let rt = rt();
        let q = Arc::new(Queue::<u32>::new(None));
        let t = std::time::Instant::now();
        assert!(rt.block_on(q.next_batch(8, 120)).is_empty());
        assert!(t.elapsed() >= Duration::from_millis(110), "空队列要等满 wait_ms：{:?}", t.elapsed());

        // 等待中途来了事件：立即醒来，不等满
        let producer = q.clone();
        let t = std::time::Instant::now();
        let got = rt.block_on(async move {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(40)).await;
                producer.push(7, false);
            });
            q.next_batch(8, 5_000).await
        });
        assert_eq!(got, [7]);
        assert!(t.elapsed() < Duration::from_millis(2_000), "来了事件就该醒：{:?}", t.elapsed());
    }

    #[test]
    fn finished_is_last_and_later_items_are_dropped() {
        let rt = rt();
        let q = Queue::<&str>::new(None);
        q.push("a", false);
        q.push("fin", true);
        q.push("late", false);
        q.push("later", true);
        assert!(q.finished());
        assert_eq!(q.dropped(), 2);
        assert_eq!(rt.block_on(q.next_batch(10, 0)), ["a", "fin"]);
        // 已经关门而且取完：不等 wait_ms，立即返回空
        let t = std::time::Instant::now();
        assert!(rt.block_on(q.next_batch(10, 5_000)).is_empty());
        assert!(t.elapsed() < Duration::from_millis(1_000));
    }

    #[test]
    fn bounded_queue_drops_oldest() {
        let rt = rt();
        let q = Queue::<u32>::new(Some(3));
        for i in 0..5 {
            q.push(i, false);
        }
        assert_eq!(q.dropped(), 2);
        assert_eq!(rt.block_on(q.next_batch(10, 0)), [2, 3, 4]);
    }

    #[test]
    fn concurrent_consumers_never_duplicate() {
        let rt = rt();
        let q = Arc::new(Queue::<u32>::new(None));
        let total = 2_000u32;
        let got = rt.block_on(async {
            let consumers: Vec<_> = (0..4)
                .map(|_| {
                    let q = q.clone();
                    tokio::spawn(async move {
                        let mut mine = Vec::new();
                        loop {
                            // 取空以后再等 500ms 没有新的，就算生产者结束了
                            let b = q.next_batch(7, 500).await;
                            if b.is_empty() {
                                break;
                            }
                            mine.extend(b);
                        }
                        mine
                    })
                })
                .collect();
            let producer = q.clone();
            std::thread::spawn(move || {
                for i in 0..total {
                    producer.push(i, false);
                }
            })
            .join()
            .unwrap();
            let mut all = Vec::new();
            for c in consumers {
                all.extend(c.await.unwrap());
            }
            all
        });
        let mut sorted = got.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!((got.len(), sorted.len()), (total as usize, total as usize), "不丢、不重复");
    }

    #[test]
    fn memory_key_cipher_round_trip_and_failures() {
        assert!(matches!(
            memory_key_cipher(vec![7; 31]),
            Err(SoulError::Invalid { code, field, .. }) if code == "CIPHER_KEY_LENGTH" && field == "dataKey"
        ));
        assert!(matches!(memory_key_cipher(vec![]), Err(SoulError::Invalid { .. })));
        let c = memory_key_cipher(vec![7; 32]).unwrap();
        let plain = b"fake-EXAMPLE-provider-key-0001".to_vec();
        let sealed = c.encrypt("agentsoul.secret.v1".into(), plain.clone()).unwrap();
        assert_eq!(sealed[0], FORMAT_VERSION);
        assert_eq!(sealed.len(), 1 + NONCE_LEN + plain.len() + TAG_LEN);
        assert!(!sealed.windows(plain.len()).any(|w| w == plain.as_slice()), "密文里没有明文");
        assert_eq!(c.decrypt("agentsoul.secret.v1".into(), sealed.clone()).unwrap(), plain);
        assert_ne!(c.encrypt("agentsoul.secret.v1".into(), plain.clone()).unwrap(), sealed, "随机 nonce");
        assert!(c.decrypt("a".into(), c.encrypt("a".into(), vec![]).unwrap()).unwrap().is_empty(), "空明文也能往返");

        let failed = |r: Result<Vec<u8>, CipherError>| matches!(r, Err(CipherError::Failed { .. }));
        // 换别名、改一个字节、换数据密钥、格式不对：都解不开
        assert!(failed(c.decrypt("another".into(), sealed.clone())));
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 0xFF;
        assert!(failed(c.decrypt("agentsoul.secret.v1".into(), tampered)));
        let other = memory_key_cipher(vec![8; 32]).unwrap();
        assert!(failed(other.decrypt("agentsoul.secret.v1".into(), sealed.clone())));
        let mut wrong_version = sealed.clone();
        wrong_version[0] = 0x02;
        assert!(failed(c.decrypt("agentsoul.secret.v1".into(), wrong_version)));
        assert!(failed(c.decrypt("agentsoul.secret.v1".into(), sealed[..20].to_vec())));
    }
}
