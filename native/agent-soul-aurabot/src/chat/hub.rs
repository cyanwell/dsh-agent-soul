//! 对话中枢（Chat Hub）与 Core Outbox 闸门接口。
//!
//! 职责：
//! - **Core Outbox 闸门 trait (`OutboxGateway`)**：当 `EgressMode::Off` 时严格拒绝任何出站写操作，绝不回落直连网关；
//! - **连发防抖消息合并缓冲 (`DebounceBuffer`)**：按私聊/群聊 `waitSec` / `maxSec` 攒齐一段话；
//! - **回合开始 `chatId` 快照防串群 (#159)**：`TurnSnapshot` 不可变锁定本回合的目标聊天与权限上下文；
//! - **本号自发消息入上下文不自触发 (#607)**：`record_self_message` 仅写入历史并记录 `sent_ids`，不触发回复管线；
//! - **群上下文拼装**：为受控头衔成员标注 `[头衔:...]` 并注入「简短接话、不要追问」提示，且受控头衔消息自动清除群追聊窗口。

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::chat::group_policy::policy_for;
use crate::chat::inbound::InboundMediaSegment;
use crate::chat::outbound_guard::{
    clean_outbound_text, sanitize_outbound_segments_for_filtered_title,
};
use crate::chat::title_filter::TitleFilter;
use crate::config::AurabotConfig;
use crate::media::MAX_TURN_IMAGES;
use crate::onebot::{now_millis, OneBotSegment};

/// 改道走 `outbox.send` / `outbox.poke` 的 3 个发送动作。
pub const MIGRATED_SEND_ACTIONS: &[&str] = &["send_group_msg", "send_private_msg", "send_poke"];

/// 改道走 `outbox.act` 的 19 个白名单写动作（与 `src/aurabot/adapter/outbox-gateway.mjs` 逐字对齐）。
pub const MIGRATED_ACT_ACTIONS: &[&str] = &[
    "set_input_status",
    "modify_custom_face",
    "delete_custom_face",
    "set_self_longnick",
    "set_qq_profile",
    "set_qq_avatar",
    "add_custom_face",
    "set_friend_add_request",
    "set_doubt_friends_add_request",
    "delete_qzone_msg",
    "upload_group_file",
    "upload_private_file",
    "set_group_special_title",
    "_send_group_notice",
    "send_qzone_msg",
    "comment_qzone",
    "set_group_ban",
    "set_group_kick",
    "like_qzone",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EgressMode {
    Off,
    OnebotHttp,
}

#[derive(Debug, Error)]
pub enum OutboxGatewayError {
    #[error("出站已关闭（egress_mode == Off），严禁直连发送: {0}")]
    EgressDisabled(String),
    #[error("出站口不可用: {0}")]
    Unavailable(String),
    #[error("非法目标 chatId: {0}")]
    BadTarget(String),
    #[error("出站动作被拒绝 ({action}): {reason}")]
    Rejected { action: String, reason: String },
}

/// Core Outbox 统一出站闸门 trait。
pub trait OutboxGateway: Send + Sync {
    fn egress_mode(&self) -> EgressMode;

    fn send_segments<'a>(
        &'a self,
        chat_id: &'a str,
        segments: &'a [OneBotSegment],
        note: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<i64>, OutboxGatewayError>> + Send + 'a>>;

    fn send_poke<'a>(
        &'a self,
        chat_id: &'a str,
        user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), OutboxGatewayError>> + Send + 'a>>;

    fn act<'a>(
        &'a self,
        action: &'a str,
        params: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, OutboxGatewayError>> + Send + 'a>>;
}

/// 带 `EgressMode` 强约束的闸门包装器：当 `egress_mode == Off` 时绝对拒绝，不调用任何底层发送器。
pub struct GatedOutboxGateway<T: OutboxGateway> {
    mode: EgressMode,
    inner: T,
}

impl<T: OutboxGateway> GatedOutboxGateway<T> {
    pub fn new(mode: EgressMode, inner: T) -> Self {
        Self { mode, inner }
    }

    pub fn mode(&self) -> EgressMode {
        self.mode
    }
}

impl<T: OutboxGateway> OutboxGateway for GatedOutboxGateway<T> {
    fn egress_mode(&self) -> EgressMode {
        self.mode
    }

    fn send_segments<'a>(
        &'a self,
        chat_id: &'a str,
        segments: &'a [OneBotSegment],
        note: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<i64>, OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async move {
            if self.mode == EgressMode::Off {
                return Err(OutboxGatewayError::EgressDisabled(chat_id.to_string()));
            }
            if chat_id.trim().is_empty() || chat_id.chars().any(char::is_whitespace) {
                return Err(OutboxGatewayError::BadTarget(chat_id.to_string()));
            }
            self.inner.send_segments(chat_id, segments, note).await
        })
    }

    fn send_poke<'a>(
        &'a self,
        chat_id: &'a str,
        user_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async move {
            if self.mode == EgressMode::Off {
                return Err(OutboxGatewayError::EgressDisabled(chat_id.to_string()));
            }
            self.inner.send_poke(chat_id, user_id).await
        })
    }

    fn act<'a>(
        &'a self,
        action: &'a str,
        params: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, OutboxGatewayError>> + Send + 'a>> {
        Box::pin(async move {
            if self.mode == EgressMode::Off {
                return Err(OutboxGatewayError::EgressDisabled(action.to_string()));
            }
            if !MIGRATED_ACT_ACTIONS.contains(&action) {
                return Err(OutboxGatewayError::Rejected {
                    action: action.to_string(),
                    reason: "动作不在出站白名单中".to_string(),
                });
            }
            self.inner.act(action, params).await
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatKind {
    Private,
    Group,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatTarget {
    pub kind: ChatKind,
    pub chat_id: String,
    pub group_id: Option<String>,
    pub user_id: Option<String>,
    pub title: String,
}

impl ChatTarget {
    pub fn group(group_id: impl Into<String>, title: impl Into<String>) -> Self {
        let gid = group_id.into();
        Self {
            kind: ChatKind::Group,
            chat_id: format!("group:{gid}"),
            group_id: Some(gid),
            user_id: None,
            title: title.into(),
        }
    }

    pub fn private(user_id: impl Into<String>, title: impl Into<String>) -> Self {
        let uid = user_id.into();
        Self {
            kind: ChatKind::Private,
            chat_id: format!("private:{uid}"),
            group_id: None,
            user_id: Some(uid),
            title: title.into(),
        }
    }
}

/// 一条记录在聊天缓冲/历史里的消息。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BufferedMessage {
    pub message_id: Option<i64>,
    pub sender_id: String,
    pub sender_name: String,
    pub text: String,
    pub timestamp_ms: u64,
    pub is_self: bool,
    pub from_owner: bool,
    pub filtered_title: Option<String>,
    #[serde(default)]
    pub images: Vec<InboundMediaSegment>,
    #[serde(default)]
    pub stickers: Vec<InboundMediaSegment>,
}

/// 连发防抖合并桶（每个 `chat_id` 一份）。
#[derive(Debug, Clone)]
pub struct DebounceBucket {
    pub chat: ChatTarget,
    pub first_at_ms: u64,
    pub last_at_ms: u64,
    pub messages: Vec<BufferedMessage>,
    pub senders: HashSet<String>,
    pub has_owner: bool,
    pub from_filtered_title: Option<String>,
}

impl DebounceBucket {
    /// 判断该桶在 `now_ms` 时刻是否已满足防抖静默窗口或最大等待窗口，可以冲刷启动回合。
    pub fn is_ready(&self, cfg: &AurabotConfig, now_ms: u64) -> bool {
        if !cfg.merge.enabled {
            return true;
        }
        let (wait_ms, max_ms) = if self.chat.kind == ChatKind::Group {
            (
                (cfg.merge.group_wait_sec * 1000.0) as u64,
                (cfg.merge.group_max_sec * 1000.0) as u64,
            )
        } else {
            (
                (cfg.merge.wait_sec * 1000.0) as u64,
                (cfg.merge.max_sec * 1000.0) as u64,
            )
        };
        now_ms.saturating_sub(self.last_at_ms) >= wait_ms
            || now_ms.saturating_sub(self.first_at_ms) >= max_ms
    }
}

/// 回合启动时的不可变快照（#159 防止并发消息导致串群回复）。
#[derive(Debug, Clone)]
pub struct TurnSnapshot {
    pub session_id: String,
    pub chat: ChatTarget,
    pub senders: HashSet<String>,
    pub turn_has_owner: bool,
    /// 仅当本回合内全部直接触发消息均来自受控头衔成员时才为 `Some(title)`；
    /// 混合回合（受控成员 + 普通成员同窗）为 `None`，以免压制对普通成员的引用回复。
    pub from_filtered_title: Option<String>,
    /// 本回合内带受控头衔的发送者 UID 集合（混合回合里仍用于精准剥离指向他们的 `@`）。
    pub filtered_senders: HashSet<String>,
    /// 本回合内带受控头衔的消息 ID 集合（混合回合里用于精准剥离指向受控消息的 `Reply`）。
    pub filtered_message_ids: HashSet<String>,
    pub started_at_ms: u64,
    pub prompt_text: String,
    /// Single unfiltered human utterance. Offset counts UTF-16 code units
    /// for the JS bridge, never UTF-8 bytes or Unicode scalar values.
    pub authored_start_utf16: Option<usize>,
    pub media_segments: Vec<InboundMediaSegment>,
}

#[derive(Default)]
struct HubInner {
    pending: HashMap<String, DebounceBucket>,
    history: HashMap<String, VecDeque<BufferedMessage>>,
    sent_message_ids: HashSet<i64>,
    engaged_until: HashMap<String, u64>,
    active_turns: HashMap<String, TurnSnapshot>,
}

/// 对话中枢：管理防抖合并、回合快照防串群、自发消息防自触发、群上下文拼装与受控头衔抑制。
pub struct ChatHub {
    inner: Mutex<HubInner>,
    max_history_per_chat: usize,
}

impl ChatHub {
    pub fn new(max_history_per_chat: usize) -> Self {
        Self {
            inner: Mutex::new(HubInner {
                pending: HashMap::new(),
                history: HashMap::new(),
                sent_message_ids: HashSet::new(),
                engaged_until: HashMap::new(),
                active_turns: HashMap::new(),
            }),
            max_history_per_chat: max_history_per_chat.max(10),
        }
    }

    /// 本号自发消息仅写入历史与 `sent_message_ids`，**绝不**入防抖队列、绝不自触发（#607）。
    pub fn record_self_message(
        &self,
        chat: &ChatTarget,
        bot_qq: &str,
        text: &str,
        message_id: Option<i64>,
        now_ms: u64,
    ) {
        let mut guard = self.inner.lock();
        if let Some(mid) = message_id {
            if mid != 0 {
                guard.sent_message_ids.insert(mid);
            }
        }
        let entry = BufferedMessage {
            message_id,
            sender_id: bot_qq.to_string(),
            sender_name: "我".to_string(),
            text: text.to_string(),
            timestamp_ms: now_ms,
            is_self: true,
            from_owner: false,
            filtered_title: None,
            images: Vec::new(),
            stickers: Vec::new(),
        };
        let hist = guard.history.entry(chat.chat_id.clone()).or_default();
        hist.push_back(entry);
        while hist.len() > self.max_history_per_chat {
            hist.pop_front();
        }
    }

    /// 检查消息是否属于本号自发回声（#607 防止自触发循环）。
    pub fn is_self_echo(&self, sender_id: &str, bot_qq: &str, message_id: Option<i64>) -> bool {
        if !bot_qq.is_empty() && sender_id == bot_qq {
            return true;
        }
        if let Some(mid) = message_id {
            if mid != 0 && self.inner.lock().sent_message_ids.contains(&mid) {
                return true;
            }
        }
        false
    }

    /// 推入一条入站消息到防抖合并缓冲与历史；若是自发回声则返回 `false` 不入队。
    pub fn ingest_message(
        &self,
        cfg: &AurabotConfig,
        chat: ChatTarget,
        msg: BufferedMessage,
    ) -> bool {
        if msg.is_self || self.is_self_echo(&msg.sender_id, &cfg.bot_qq, msg.message_id) {
            return false;
        }

        let mut guard = self.inner.lock();

        // 受控头衔消息立刻清掉本群的追聊窗口，杜绝顺势连续追聊
        if msg.filtered_title.is_some() {
            if let Some(gid) = &chat.group_id {
                guard.engaged_until.remove(gid);
            }
        }

        // 记录历史
        {
            let hist = guard.history.entry(chat.chat_id.clone()).or_default();
            hist.push_back(msg.clone());
            while hist.len() > self.max_history_per_chat {
                hist.pop_front();
            }
        }

        // 合并进入防抖桶
        let bucket = guard
            .pending
            .entry(chat.chat_id.clone())
            .or_insert_with(|| DebounceBucket {
                chat: chat.clone(),
                first_at_ms: msg.timestamp_ms,
                last_at_ms: msg.timestamp_ms,
                messages: Vec::new(),
                senders: HashSet::new(),
                has_owner: false,
                from_filtered_title: None,
            });

        bucket.last_at_ms = msg.timestamp_ms;
        bucket.senders.insert(msg.sender_id.clone());
        if msg.from_owner || (!cfg.owner_qq.is_empty() && msg.sender_id == cfg.owner_qq) {
            bucket.has_owner = true;
        }
        bucket.messages.push(msg);
        // 仅当桶内全部消息均为受控头衔触发时，回合级 from_filtered_title 才置 Some；
        // 混合回合（含普通群友）置 None，由 filtered_senders / filtered_message_ids 做精准逐人隔离。
        if !bucket.messages.is_empty() && bucket.messages.iter().all(|m| m.filtered_title.is_some())
        {
            bucket.from_filtered_title = bucket
                .messages
                .iter()
                .find_map(|m| m.filtered_title.clone());
        } else {
            bucket.from_filtered_title = None;
        }
        true
    }

    /// 检查并取出所有已满足防抖条件的桶，生成不可变的 `TurnSnapshot`（锁定 `chatId` 防串群 #159）。
    pub fn flush_ready_turns(
        &self,
        cfg: &AurabotConfig,
        session_id_for: impl Fn(&ChatTarget) -> String,
        now_ms: u64,
    ) -> Vec<TurnSnapshot> {
        let mut guard = self.inner.lock();
        let ready_keys: Vec<String> = guard
            .pending
            .iter()
            .filter(|(_, b)| b.is_ready(cfg, now_ms))
            .map(|(k, _)| k.clone())
            .collect();

        let mut turns = Vec::with_capacity(ready_keys.len());
        for key in ready_keys {
            if let Some(bucket) = guard.pending.remove(&key) {
                let session_id = session_id_for(&bucket.chat);
                let prompt_text = build_turn_prompt(&bucket);
                let filtered_senders: HashSet<String> = bucket
                    .messages
                    .iter()
                    .filter(|m| m.filtered_title.is_some())
                    .map(|m| m.sender_id.clone())
                    .collect();
                let filtered_message_ids: HashSet<String> = bucket
                    .messages
                    .iter()
                    .filter(|m| m.filtered_title.is_some())
                    .filter_map(|m| m.message_id.map(|id| id.to_string()))
                    .collect();
                let media_segments = collect_bucket_media_segments(&bucket.messages);
                let authored_start_utf16 = single_author_start(&bucket, &prompt_text);
                let snap = TurnSnapshot {
                    session_id: session_id.clone(),
                    chat: bucket.chat,
                    senders: bucket.senders,
                    turn_has_owner: bucket.has_owner,
                    from_filtered_title: bucket.from_filtered_title,
                    filtered_senders,
                    filtered_message_ids,
                    started_at_ms: now_ms,
                    prompt_text,
                    authored_start_utf16,
                    media_segments,
                };
                guard.active_turns.insert(session_id, snap.clone());
                turns.push(snap);
            }
        }
        turns
    }

    /// 查询某会话当前回合是否包含主人发言（供生图分权冷却与群管鉴权使用）。
    pub fn turn_has_owner(&self, session_id: &str) -> bool {
        self.inner
            .lock()
            .active_turns
            .get(session_id)
            .map(|t| t.turn_has_owner)
            .unwrap_or(false)
    }

    /// 查询某会话当前回合快照（保证回包只能发往快照绑定的 `chat_id` #159）。
    pub fn active_turn(&self, session_id: &str) -> Option<TurnSnapshot> {
        self.inner.lock().active_turns.get(session_id).cloned()
    }

    /// 结束回合；若为普通群回复且单群生效策略 `engage_sec > 0` 且非纯受控头衔回合，则刷新追聊窗口。
    pub fn finish_turn(&self, cfg: &AurabotConfig, session_id: &str, replied: bool, now_ms: u64) {
        let mut guard = self.inner.lock();
        if let Some(turn) = guard.active_turns.remove(session_id) {
            if replied && turn.chat.kind == ChatKind::Group {
                if let Some(gid) = &turn.chat.group_id {
                    let eff_engage_sec =
                        policy_for(&cfg.group.policy, &cfg.group.overrides, gid).engage_sec;
                    if turn.from_filtered_title.is_some() || eff_engage_sec == 0 {
                        guard.engaged_until.remove(gid);
                    } else {
                        let until = now_ms.saturating_add(eff_engage_sec * 1000);
                        guard.engaged_until.insert(gid.clone(), until);
                    }
                }
            }
        }
    }

    pub fn engaged_until(&self, group_id: &str) -> u64 {
        self.inner
            .lock()
            .engaged_until
            .get(group_id)
            .copied()
            .unwrap_or(0)
    }

    pub fn clear_engaged(&self, group_id: &str) {
        self.inner.lock().engaged_until.remove(group_id);
    }

    pub fn recent_history(&self, chat_id: &str) -> Vec<BufferedMessage> {
        self.inner
            .lock()
            .history
            .get(chat_id)
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// 通过 `OutboxGateway` 发送某回合的清洗后回复：
    /// 1. 使用回合快照 `turn.chat.chat_id`（防串群）；
    /// 2. 经 `clean_outbound_text` 防泄露清洗；
    /// 3. 对受控头衔成员执行乒乓链斩断（剥除 `<at:QQ>`、`At`、`Reply`）；
    /// 4. 检查 `cfg.enabled` 与 `cfg.dry_run`；
    /// 5. 经 `gateway.send_segments` 发包（`EgressMode::Off` 时拒绝发送，绝不直连）；
    /// 6. 成功后调用 `record_self_message` 留痕不自触发。
    pub async fn deliver_turn_reply(
        &self,
        cfg: &AurabotConfig,
        turn: &TurnSnapshot,
        raw_reply: &str,
        extra_segments: Vec<OneBotSegment>,
        title_filter: Option<&TitleFilter>,
        gateway: &dyn OutboxGateway,
    ) -> Result<Option<i64>, OutboxGatewayError> {
        if !cfg.enabled || cfg.dry_run {
            return Ok(None);
        }

        let cleaned = clean_outbound_text(raw_reply);
        let mut segs = Vec::new();
        if !cleaned.is_empty() {
            segs.push(OneBotSegment::text(cleaned.clone()));
        }
        segs.extend(extra_segments);

        let gid = turn.chat.group_id.as_deref().unwrap_or("");
        let is_filtered = |uid: &str| -> bool {
            if turn.filtered_senders.contains(uid) {
                return true;
            }
            if gid.is_empty() {
                return false;
            }
            title_filter
                .map(|tf| tf.is_cached_title_hit(cfg, gid, uid))
                .unwrap_or(false)
        };
        // 混合回合下：仅剥除指向受控头衔消息的 Reply，保留对普通群友的 Reply；
        // 纯受控回合（turn.from_filtered_title.is_some()）剥除全部 Reply。
        let pre_filtered: Vec<OneBotSegment> = segs
            .into_iter()
            .filter(|seg| match seg {
                OneBotSegment::Reply { id } => !turn.filtered_message_ids.contains(id.trim()),
                _ => true,
            })
            .collect();
        let sanitized = sanitize_outbound_segments_for_filtered_title(
            pre_filtered,
            turn.from_filtered_title.is_some(),
            is_filtered,
        );
        if sanitized.is_empty() {
            return Ok(None);
        }

        let mid = gateway
            .send_segments(&turn.chat.chat_id, &sanitized, &cleaned)
            .await?;

        self.record_self_message(&turn.chat, &cfg.bot_qq, &cleaned, mid, now_millis());
        Ok(mid)
    }
}

// A debounce bucket can contain several people or several distinct messages
// from one person. In either case there is no single addressable statement.
// Derive the offset from the original frame, never by parsing its nickname.
fn single_author_start(bucket: &DebounceBucket, prompt: &str) -> Option<usize> {
    let [message] = bucket.messages.as_slice() else {
        return None;
    };
    if bucket.chat.kind != ChatKind::Group
        || message.is_self
        || message.filtered_title.is_some()
        || message.sender_id.trim().is_empty()
        || message.text.trim().is_empty()
        || bucket.senders.len() != 1
        || !bucket.senders.contains(&message.sender_id)
    {
        return None;
    }
    let prefix = prompt.strip_suffix(message.text.as_str())?;
    Some(prefix.encode_utf16().count())
}

#[cfg(test)]
mod single_author_tests {
    use super::*;

    #[test]
    fn require_one_unfiltered_message_and_measure_utf16_not_bytes() {
        let msg = BufferedMessage {
            message_id: Some(1),
            sender_id: "s1".into(),
            sender_name: "水手 🌙 [2]".into(),
            text: "更正 #seq=1 端口为 4400。".into(),
            timestamp_ms: 10,
            is_self: false,
            from_owner: false,
            filtered_title: None,
            images: vec![],
            stickers: vec![],
        };
        let mut bucket = DebounceBucket {
            chat: ChatTarget::group("room", "潮汐 🌊"),
            first_at_ms: 10,
            last_at_ms: 10,
            messages: vec![msg.clone()],
            senders: HashSet::from([msg.sender_id.clone()]),
            has_owner: false,
            from_filtered_title: None,
        };
        let prompt = build_turn_prompt(&bucket);
        let offset = single_author_start(&bucket, &prompt).unwrap();
        let text =
            String::from_utf16(&prompt.encode_utf16().skip(offset).collect::<Vec<_>>()).unwrap();
        assert_eq!(text, msg.text);
        assert_eq!(single_author_start(&bucket, "missing"), None);
        bucket.messages[0].filtered_title = Some("bot".into());
        assert_eq!(single_author_start(&bucket, &prompt), None);
        bucket.messages[0].filtered_title = None;
        bucket.messages.push(msg);
        assert_eq!(
            single_author_start(&bucket, &build_turn_prompt(&bucket)),
            None
        );
        bucket.messages[1].sender_id = "s2".into();
        bucket.senders.insert("s2".into());
        assert_eq!(
            single_author_start(&bucket, &build_turn_prompt(&bucket)),
            None
        );
    }
}

/// 拼装本回合投递给模型的上下文文本：
/// - 群聊中为受控头衔成员标 `[头衔:...]`，并附加简短接话不追问提示防止多 AI 互撩；
/// - 私聊中保留 `【私聊】昵称(QQ)：正文`。
pub fn build_turn_prompt(bucket: &DebounceBucket) -> String {
    if bucket.chat.kind == ChatKind::Private {
        return bucket
            .messages
            .iter()
            .map(|m| format!("【私聊】{}({})：{}", m.sender_name, m.sender_id, m.text))
            .collect::<Vec<_>>()
            .join("\n");
    }

    let mut lines = Vec::with_capacity(bucket.messages.len());
    for (idx, m) in bucket.messages.iter().enumerate() {
        let speaker_tag = m
            .filtered_title
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| format!("[其他AI][头衔:{t}] "))
            .unwrap_or_else(|| "[他人] ".to_string());
        lines.push(format!(
            "[{}] {}{}({})：{}",
            idx + 1,
            speaker_tag,
            m.sender_name,
            m.sender_id,
            m.text
        ));
    }

    let any_filtered = bucket
        .messages
        .iter()
        .find_map(|m| m.filtered_title.as_deref().filter(|t| !t.is_empty()));

    let filtered_hint = if let Some(ref ft) = bucket.from_filtered_title {
        format!(
            "\n（注意：刚才 @ 你的是带「{ft}」头衔的其他机器人/受控成员，简短自然接一句就好，不要反问、不要追问、也不要 @ 或引用对方）"
        )
    } else if let Some(ft) = any_filtered {
        format!(
            "\n（注意：本轮消息中带有「[头衔:{ft}]」的是受控成员，请不要 @ 或引用该受控成员，对普通群友正常回复即可）"
        )
    } else {
        String::new()
    };

    format!(
        "【群聊 {}】刚才新说的（{} 条）{}\n{}",
        bucket.chat.title,
        bucket.messages.len(),
        filtered_hint,
        lines.join("\n")
    )
}

/// 从防抖合并桶中按 `[...m.stickers, ...m.images]` 顺序收集媒体段，按非空 `url`/`file` 去重并截断至 `MAX_TURN_IMAGES`。
fn collect_bucket_media_segments(messages: &[BufferedMessage]) -> Vec<InboundMediaSegment> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<InboundMediaSegment> = Vec::new();
    for m in messages {
        for seg in m.stickers.iter().chain(m.images.iter()) {
            let key = seg
                .url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let f = seg.file.trim();
                    (!f.is_empty()).then_some(f)
                });
            let Some(k) = key else {
                continue;
            };
            if seen.insert(k.to_string()) {
                out.push(seg.clone());
                if out.len() >= MAX_TURN_IMAGES {
                    return out;
                }
            }
        }
    }
    out
}

/// 便于多模块共享的 `ChatHub` 引用别名。
pub type SharedChatHub = Arc<ChatHub>;
