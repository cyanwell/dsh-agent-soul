//! 一个远程会话的时间线：`soul_llm::acp::fold::Transcript` 加上界面要的 key、帧号、门牌（§1.18 F）。
//!
//! - key：消息 `m:<u|a|t>:<消息 id>`，工具调用 `t:<toolCallId>`；对方没给消息 id 时 `x:<代>:<下标>`，只在两次 reset 之间有效。
//! - 手机发出的用户消息：先插一条，消息 id 用 `q:<requestId>`。回放出来的用户消息只要分片的 `_meta` 带同一个
//!   requestId，就把它的消息 id 记成别名、改写成 `q:<requestId>` 再归并，key 不换。
//! - 回放（[`Timeline::begin_replay`]）：每次载入取一个新的「载入代号」。带 `seq` 的分片碰到一条消息，而这条在这一代里
//!   还没被回放碰过，就先清空再拼；同一代里的后续分片接着拼。实时回合先拼成了全文，断线重连以后 load(afterSeq) 又整条
//!   回放一遍，不清空就会重复。实时分片不带 `seq`，照常追加。按代号而不是按窗口判断，所以回放分片比载入的响应晚到
//!   （中间多一跳转发）也不会重复；[`Timeline::end_replay`] 只结束计数。
//! - 对账补拉（[`Timeline::begin_check`]，§1.19 D 定时同步）：增量回放之外，再看回放和本地拼出来的对不上没有：
//!   - 回放里出现 `seq <= afterSeq` 的分片：电脑端的帧号和本地记的接不上（改写过、没认 afterSeq）；
//!   - 回放新建了项，而本地已有、这次回放没碰到的项里还有实时拼的（没有 seq）：同一段内容电脑端换了个 id，
//!     增量拼上就会重复一段（作者统一 messageId 之前，电脑端实时 `m_<sid>_t<n>_a`、回放 `m_<sid>_<seq>_a`）。
//!
//!   电脑端不回放的帧（会话头、没文字的回答）会让 seq 自然跳号，所以跳号本身不算对不上。

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use soul_llm::acp::content::{ContentBlock, ContentChunk, SessionUpdate, ToolCall, ToolCallContent};
use soul_llm::acp::ext::meta;
use soul_llm::acp::fold::{Applied, MessageItem, Role, TimelineItem, Transcript};
use soul_llm::acp::Meta;

use super::types::{RemoteItem, RemoteItemKind, RemotePlanEntry, RemoteUsage};

/// 工具输出文字的上限（字）。
pub const TOOL_TEXT_MAX: usize = 16_000;

/// `apply` 的结果：界面要收到什么。
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Item { item: RemoteItem, inserted: bool },
    Plan(Vec<RemotePlanEntry>),
    Usage(RemoteUsage),
    /// 配置项、模式变了（状态在连接上，见 `AcpConnection::session_config`）。
    Config,
    None,
}

fn role_letter(r: Role) -> char {
    match r {
        Role::User => 'u',
        Role::Agent => 'a',
        Role::Thought => 't',
    }
}

fn meta_u64(m: &Option<Meta>, key: &str) -> Option<u64> {
    m.as_ref()?.get(key)?.as_u64()
}

fn meta_str<'a>(m: &'a Option<Meta>, key: &str) -> Option<&'a str> {
    m.as_ref()?.get(key)?.as_str()
}

fn meta_pointers(m: &Option<Meta>) -> Vec<String> {
    match m.as_ref().and_then(|m| m.get(meta::POINTERS)) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

/// 截到 `max` 个字，超出加「…」。
pub fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

fn tool_text(t: &ToolCall) -> (String, u32) {
    let mut parts = Vec::new();
    let mut blocks = 0u32;
    for c in &t.content {
        match c {
            ToolCallContent::Content { content: ContentBlock::Text(x), .. } => parts.push(x.text.clone()),
            ToolCallContent::Content { .. } => blocks += 1,
            ToolCallContent::Diff(d) => parts.push(format!("（改动）{}", d.path)),
            ToolCallContent::Other { .. } => {}
        }
    }
    (clip(&parts.join("\n"), TOOL_TEXT_MAX), blocks)
}

#[derive(Debug, Default)]
pub struct Timeline {
    tx: Transcript,
    /// 第几代（每次 reset 加一）：没有消息 id 的项用它拼 key。
    generation: u64,
    /// 和 `tx.items` 一一对应。
    keys: Vec<String>,
    seqs: Vec<Option<u64>>,
    pointers: Vec<Vec<String>>,
    /// (角色, 改写后的消息 id) → 下标。
    by_message: HashMap<(char, String), usize>,
    /// 回放出来的用户消息 id → `q:<requestId>`。
    aliases: HashMap<String, String>,
    /// 当前的载入代号（0 = 还没载入过）。
    load_gen: u64,
    /// 和 `tx.items` 一一对应：这一项最近一次被哪一代回放清空过。
    cleared: Vec<u64>,
    /// 计数窗口（`RemoteLoadResult.items`）：开着时记下碰过的项。
    counting: Option<HashSet<usize>>,
    max_seq: Option<u64>,
    /// 对账补拉进行中（[`Timeline::begin_check`]）。
    check: Option<Check>,
}

/// 一次对账补拉的记录。
#[derive(Debug)]
struct Check {
    after: u64,
    /// 开始时已有几项。
    pre_len: usize,
    /// 回放新建过项。
    inserted: bool,
    conflict: Option<Mismatch>,
}

/// 对账补拉发现的对不上（见模块注释）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// 回放出现了 `seq <= afterSeq` 的分片。
    Seq,
    /// 同一段内容电脑端换了 id。
    Id,
}

impl Timeline {
    pub fn new(generation: u64) -> Self {
        Self { generation, ..Self::default() }
    }

    /// 见过的最大帧号（断线补拉用）。
    pub fn max_seq(&self) -> Option<u64> {
        self.max_seq
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.keys.len()
    }

    /// 开始一次载入：取新的载入代号，打开计数窗口。
    pub fn begin_replay(&mut self) {
        self.load_gen += 1;
        self.counting = Some(HashSet::new());
    }

    /// 结束计数，返回这次载入碰到的项数。代号不收回：晚到的回放分片照样按这一代处理。
    pub fn end_replay(&mut self) -> u32 {
        self.counting.take().map(|w| w.len() as u32).unwrap_or(0)
    }

    /// 开始一次对账补拉（按 `after` 增量回放）：同 [`Self::begin_replay`]，另外记下对不上的地方。
    pub fn begin_check(&mut self, after: u64) {
        self.begin_replay();
        self.check = Some(Check { after, pre_len: self.keys.len(), inserted: false, conflict: None });
    }

    /// 结束对账补拉：返回（碰到的项数，对不上的原因）。
    pub fn end_check(&mut self) -> (u32, Option<Mismatch>) {
        let check = self.check.take();
        let touched = self.counting.take().unwrap_or_default();
        let n = touched.len() as u32;
        let Some(c) = check else { return (n, None) };
        if c.conflict.is_some() {
            return (n, c.conflict);
        }
        let stale_live = (0..c.pre_len.min(self.seqs.len())).any(|i| self.seqs[i].is_none() && !touched.contains(&i));
        (n, (c.inserted && stale_live).then_some(Mismatch::Id))
    }

    /// 某个工具调用的 key（审批、提问挂在它上面时用）。
    pub fn tool_key(tool_call_id: &str) -> String {
        format!("t:{tool_call_id}")
    }

    /// 手机发出的用户消息：先插进时间线。返回要推给界面的项。
    pub fn insert_local_user(&mut self, request_id: &str, text: &str) -> Out {
        let chunk = ContentChunk { content: ContentBlock::text(text), message_id: Some(format!("q:{request_id}")), meta: None };
        self.apply(&SessionUpdate::UserMessageChunk(chunk))
    }

    pub fn apply(&mut self, update: &SessionUpdate) -> Out {
        match update {
            SessionUpdate::UserMessageChunk(c) => self.chunk(Role::User, c),
            SessionUpdate::AgentMessageChunk(c) => self.chunk(Role::Agent, c),
            SessionUpdate::AgentThoughtChunk(c) => self.chunk(Role::Thought, c),
            SessionUpdate::ToolCall(t) => {
                let applied = self.tx.apply(update);
                self.after(applied, meta_u64(&t.meta, meta::SEQ), meta_pointers(&t.meta))
            }
            SessionUpdate::ToolCallUpdate(u) => {
                let applied = self.tx.apply(update);
                self.after(applied, meta_u64(&u.meta, meta::SEQ), meta_pointers(&u.meta))
            }
            SessionUpdate::Plan(p) => {
                self.tx.apply(update);
                Out::Plan(p.entries.iter().map(|e| RemotePlanEntry { content: e.content.clone(), priority: e.priority.as_str().into(), status: e.status.as_str().into() }).collect())
            }
            SessionUpdate::UsageUpdate(u) => {
                self.tx.apply(update);
                Out::Usage(RemoteUsage { used: u.used, size: u.size, cost_amount: u.cost.as_ref().map(|c| c.amount), cost_currency: u.cost.as_ref().map(|c| c.currency.clone()) })
            }
            SessionUpdate::ConfigOptionUpdate(_) | SessionUpdate::CurrentModeUpdate(_) => Out::Config,
            SessionUpdate::Other { .. } => Out::None,
        }
    }

    fn chunk(&mut self, role: Role, c: &ContentChunk) -> Out {
        let seq = meta_u64(&c.meta, meta::SEQ);
        let pointers = meta_pointers(&c.meta);
        let mut c = c.clone();
        if role == Role::User {
            match (meta_str(&c.meta, meta::REQUEST_ID).filter(|r| !r.is_empty()), c.message_id.clone()) {
                (Some(rid), id) => {
                    let q = format!("q:{rid}");
                    if let Some(id) = id
                        && id != q
                    {
                        self.aliases.insert(id, q.clone());
                    }
                    c.message_id = Some(q);
                }
                (None, Some(id)) => {
                    if let Some(q) = self.aliases.get(&id) {
                        c.message_id = Some(q.clone());
                    }
                }
                (None, None) => {}
            }
        }
        // 回放：带 seq 的分片碰到一条这一代还没清空过的已有消息，先清空再拼
        if seq.is_some()
            && self.load_gen > 0
            && let Some(id) = c.message_id.as_ref()
            && let Some(&idx) = self.by_message.get(&(role_letter(role), id.clone()))
            && self.cleared[idx] != self.load_gen
            && let Some(TimelineItem::Message(m)) = self.tx.items.get_mut(idx)
        {
            m.text.clear();
            m.blocks.clear();
            self.cleared[idx] = self.load_gen;
        }
        let applied = self.tx.apply(&match role {
            Role::User => SessionUpdate::UserMessageChunk(c),
            Role::Agent => SessionUpdate::AgentMessageChunk(c),
            Role::Thought => SessionUpdate::AgentThoughtChunk(c),
        });
        self.after(applied, seq, pointers)
    }

    fn key_for(&self, idx: usize) -> String {
        match &self.tx.items[idx] {
            TimelineItem::Message(MessageItem { role, message_id: Some(id), .. }) => format!("m:{}:{id}", role_letter(*role)),
            TimelineItem::Message(_) => format!("x:{}:{idx}", self.generation),
            TimelineItem::ToolCall(t) => Self::tool_key(&t.tool_call_id),
        }
    }

    fn after(&mut self, applied: Applied, seq: Option<u64>, pointers: Vec<String>) -> Out {
        let (idx, inserted) = match applied {
            Applied::Inserted(i) => (i, true),
            Applied::Changed(i) => (i, false),
            _ => return Out::None,
        };
        if inserted {
            debug_assert_eq!(idx, self.keys.len(), "Transcript 只会往后加");
            let key = self.key_for(idx);
            if let TimelineItem::Message(MessageItem { role, message_id: Some(id), .. }) = &self.tx.items[idx] {
                self.by_message.insert((role_letter(*role), id.clone()), idx);
            }
            self.keys.push(key);
            self.seqs.push(None);
            self.pointers.push(Vec::new());
            // 回放新建的项：这一代算已清空，后续分片接着拼
            self.cleared.push(if seq.is_some() { self.load_gen } else { 0 });
        }
        if let Some(win) = self.counting.as_mut() {
            win.insert(idx);
        }
        // 对账：只看回放分片（带 seq），实时分片照常
        if let (Some(c), Some(s)) = (self.check.as_mut(), seq) {
            if s <= c.after {
                c.conflict.get_or_insert(Mismatch::Seq);
            }
            c.inserted |= inserted;
        }
        if let Some(s) = seq {
            let cur = &mut self.seqs[idx];
            *cur = Some(cur.map_or(s, |c| c.max(s)));
            self.max_seq = Some(self.max_seq.map_or(s, |m| m.max(s)));
        }
        for p in pointers {
            if !self.pointers[idx].contains(&p) {
                self.pointers[idx].push(p);
            }
        }
        Out::Item { item: self.item(idx), inserted }
    }

    fn item(&self, idx: usize) -> RemoteItem {
        let key = self.keys[idx].clone();
        let seq = self.seqs[idx];
        let pointers = self.pointers[idx].clone();
        match &self.tx.items[idx] {
            TimelineItem::Message(m) => RemoteItem {
                key,
                kind: match m.role {
                    Role::User => RemoteItemKind::User,
                    Role::Agent => RemoteItemKind::Agent,
                    Role::Thought => RemoteItemKind::Thought,
                },
                text: m.text.clone(),
                seq,
                attachments: m.blocks.len() as u32,
                pointers,
                tool_title: None,
                tool_kind: None,
                tool_status: None,
            },
            TimelineItem::ToolCall(t) => {
                let (text, blocks) = tool_text(t);
                RemoteItem {
                    key,
                    kind: RemoteItemKind::Tool,
                    text,
                    seq,
                    attachments: blocks,
                    pointers,
                    tool_title: Some(t.title.clone()),
                    tool_kind: Some(t.kind.as_str().to_string()),
                    tool_status: Some(t.status.as_str().to_string()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn up(v: serde_json::Value) -> SessionUpdate {
        serde_json::from_value(v).unwrap()
    }

    fn item(o: Out) -> (RemoteItem, bool) {
        match o {
            Out::Item { item, inserted } => (item, inserted),
            other => panic!("不是 Item：{other:?}"),
        }
    }

    /// 实时回合拼成全文，重连后按 afterSeq 回放同一条：不重复；本机先插的用户消息和回放出来的认作同一项。
    #[test]
    fn replay_replaces_instead_of_appending() {
        let mut t = Timeline::new(0);
        let (u, ins) = item(t.insert_local_user("r1", "你好"));
        assert!(ins);
        assert_eq!((u.key.as_str(), u.kind, u.text.as_str()), ("m:u:q:r1", RemoteItemKind::User, "你好"));
        for piece in ["收到", "：你好"] {
            t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": piece}, "messageId": "m_s_1_a"})));
        }
        assert_eq!(t.len(), 2);

        t.begin_replay();
        // 回放：用户消息带电脑端自己的 id，第一个分片带 requestId；agent 消息整条回放
        let (u2, ins) = item(t.apply(&up(json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "你好"}, "messageId": "m_s_1_u",
            "_meta": {"dev.agentsoul/seq": 5, "dev.agentsoul/requestId": "r1"}}))));
        assert_eq!((u2.key.as_str(), ins, u2.text.as_str(), u2.seq), ("m:u:q:r1", false, "你好", Some(5)), "key 不换、文字不重复");
        let (a, ins) = item(t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "收到：你好"}, "messageId": "m_s_1_a",
            "_meta": {"dev.agentsoul/seq": 6}}))));
        assert_eq!((a.key.as_str(), ins, a.text.as_str()), ("m:a:m_s_1_a", false, "收到：你好"));
        // 同一条在窗口里的第二片：接着拼
        let (a, _) = item(t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "！"}, "messageId": "m_s_1_a",
            "_meta": {"dev.agentsoul/seq": 6}}))));
        assert_eq!(a.text, "收到：你好！");
        assert_eq!(t.end_replay(), 2);
        assert_eq!((t.len(), t.max_seq()), (2, Some(6)));
        // 别名记下了：之后不带 requestId 的同一条消息分片也归到原来的 key
        let (u3, _) = item(t.apply(&up(json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "。"}, "messageId": "m_s_1_u"}))));
        assert_eq!((u3.key.as_str(), u3.text.as_str()), ("m:u:q:r1", "你好。"));
        // 窗口外的实时分片照常追加
        let (a, _) = item(t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "？"}, "messageId": "m_s_1_a"}))));
        assert_eq!(a.text, "收到：你好！？");
    }

    /// 对账补拉（§1.19 D）：id 对得上、seq 跳号都不算对不上；回放换了 id 重新建项、或者出现 `seq <= afterSeq` 才算。
    #[test]
    fn check_detects_id_and_seq_mismatch() {
        let chunk = |id: &str, text: &str, seq: Option<u64>| {
            let mut v = json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}, "messageId": id});
            if let Some(s) = seq {
                v["_meta"] = json!({"dev.agentsoul/seq": s});
            }
            up(v)
        };
        // 整份载入过两帧，之后实时一轮
        let mut t = Timeline::new(1);
        t.begin_replay();
        t.apply(&chunk("m_s_1_a", "一", Some(1)));
        t.apply(&chunk("m_s_2_a", "二", Some(2)));
        t.end_replay();
        t.insert_local_user("r1", "问");
        t.apply(&chunk("m_s_t1_a", "实时答", None));

        // 回放 id 和实时一样（帧号跳过 3）：对得上
        let mut same = Timeline::new(1);
        same.begin_replay();
        same.apply(&chunk("m_s_2_a", "二", Some(2)));
        same.end_replay();
        same.apply(&chunk("m_s_4_a", "实时", None));
        same.begin_check(2);
        same.apply(&chunk("m_s_4_a", "实时", Some(4)));
        assert_eq!(same.end_check(), (1, None));

        // 回放换了 id：新建了一项，实时拼的那项没被碰到 → Id
        t.begin_check(2);
        t.apply(&up(json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "问"}, "messageId": "m_s_3_u",
            "_meta": {"dev.agentsoul/seq": 3, "dev.agentsoul/requestId": "r1"}})));
        t.apply(&chunk("m_s_4_a", "实时答", Some(4)));
        assert_eq!(t.end_check(), (2, Some(Mismatch::Id)));

        // 回放里出现 seq <= afterSeq → Seq
        let mut back = Timeline::new(1);
        back.begin_check(5);
        back.apply(&chunk("m_s_2_a", "二", Some(2)));
        assert_eq!(back.end_check(), (1, Some(Mismatch::Seq)));

        // 只有新帧、本地没有实时拼的：对得上
        let mut fresh = Timeline::new(1);
        fresh.begin_replay();
        fresh.apply(&chunk("m_s_1_a", "一", Some(1)));
        fresh.end_replay();
        fresh.begin_check(1);
        fresh.apply(&chunk("m_s_9_a", "新", Some(9)));
        assert_eq!(fresh.end_check(), (1, None));
    }

    /// 没有消息 id 的项用代号拼 key；工具调用按 id，输出截断，门牌收集去重。
    #[test]
    fn keys_tools_and_pointers() {
        let mut t = Timeline::new(7);
        let (m, _) = item(t.apply(&up(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "想"}}))));
        assert_eq!((m.key.as_str(), m.kind), ("x:7:0", RemoteItemKind::Thought));
        let (tc, ins) = item(t.apply(&up(json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "读账本", "kind": "read", "status": "pending",
            "_meta": {"dev.agentsoul/pointers": ["墨:3"]}}))));
        assert!(ins);
        assert_eq!((tc.key.as_str(), tc.tool_title.as_deref(), tc.tool_kind.as_deref(), tc.tool_status.as_deref()), ("t:c1", Some("读账本"), Some("read"), Some("pending")));
        let long = "字".repeat(TOOL_TEXT_MAX + 5);
        let (tc, _) = item(t.apply(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed",
            "content": [{"type": "content", "content": {"type": "text", "text": long}}, {"type": "content", "content": {"type": "image", "data": "AA", "mimeType": "image/png"}}],
            "_meta": {"dev.agentsoul/pointers": ["墨:3", "v4log:s#seq=2"]}}))));
        assert_eq!(tc.text.chars().count(), TOOL_TEXT_MAX + 1, "截断并加省略号");
        assert_eq!((tc.attachments, tc.pointers.clone(), tc.tool_status.as_deref()), (1, vec!["墨:3".to_string(), "v4log:s#seq=2".to_string()], Some("completed")));
        assert!(matches!(t.apply(&up(json!({"sessionUpdate": "usage_update", "used": 3, "size": 10, "cost": {"amount": 0.5, "currency": "USD"}}))),
            Out::Usage(RemoteUsage { used: 3, size: 10, cost_amount: Some(_), .. })));
        assert!(matches!(t.apply(&up(json!({"sessionUpdate": "plan", "entries": [{"content": "一", "priority": "high", "status": "pending"}]}))), Out::Plan(ref e) if e.len() == 1));
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "available_commands_update", "availableCommands": []}))), Out::None);
    }
}
