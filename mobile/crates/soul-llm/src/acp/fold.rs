//! 把一串 `session/update` 归并成一份时间线，给界面直接画。形状照 ACP v2 的做法：
//! - 消息按 `messageId` 归并：同 id 的片接到同一条消息上；没有 id（v1 的老 agent）时，连续的同类片并成一条；
//! - 工具调用按 `toolCallId` upsert：`tool_call` 新建或整条替换，`tool_call_update` 只改给了的字段
//!   （`content`、`locations` 给了就整组替换）；先来 update、后来 tool_call 也能对上；
//! - 计划每次全量替换；用量取最后一次；配置项、模式和其余种类只计数（配置状态由连接按会话保存）。
//! - 回放窗口（[`Transcript::begin_replay`] / [`Transcript::end_replay`]）：断线重连后 `session/load(afterSeq)` 会把
//!   一条已经实时拼过的消息整条再放一遍。窗口里，某条**已有**消息（同角色 + 同 `messageId`）第一次收到片时先清空再拼，
//!   之后的片照常接上（电脑端可能把一条消息拆成几片回放）；窗口外照旧追加。没有 id 的消息对不上，
//!   第三方 agent 全量回放前请先 [`Transcript::reset`]。
//!
//! 以后切到 v2（`session/resume` + 回放、按 id 的增量），上层只认这份时间线，不用跟着改。

use std::collections::{HashMap, HashSet};

use super::content::{ContentBlock, ContentChunk, Plan, SessionUpdate, ToolCall, ToolCallUpdate, UsageUpdate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Agent,
    /// 思考（agent_thought_chunk）。
    Thought,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageItem {
    pub role: Role,
    pub message_id: Option<String>,
    /// 文本片拼起来的全文。
    pub text: String,
    /// 非文本的块（图片、资源链接……）按到达顺序。
    pub blocks: Vec<ContentBlock>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TimelineItem {
    Message(MessageItem),
    ToolCall(ToolCall),
}

/// `apply` 改了什么，界面据此只刷新那一项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// 新加了第 n 项。
    Inserted(usize),
    /// 第 n 项变了。
    Changed(usize),
    Plan,
    Usage,
    /// 这一期不处理的种类。
    Ignored,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transcript {
    pub items: Vec<TimelineItem>,
    pub plan: Option<Plan>,
    pub usage: Option<UsageUpdate>,
    /// 没处理的种类各来了几次（`available_commands_update` 之类）。
    pub ignored: HashMap<String, usize>,
    by_message: HashMap<(RoleKey, String), usize>,
    by_tool: HashMap<String, usize>,
    /// 在回放窗口里。
    replaying: bool,
    /// 这个回放窗口里已经清空过（或新建）的消息，之后的片接着拼。
    replayed: HashSet<usize>,
}

/// `Role` 当哈希键用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RoleKey(u8);

impl From<Role> for RoleKey {
    fn from(r: Role) -> Self {
        RoleKey(match r {
            Role::User => 0,
            Role::Agent => 1,
            Role::Thought => 2,
        })
    }
}

impl Transcript {
    pub fn new() -> Self {
        Self::default()
    }

    /// 清空整份时间线（全量重新载入前用）。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 进入回放窗口：之后已有消息第一次收到片时先清空再拼（见模块说明）。在 `session/load` 之前调。
    pub fn begin_replay(&mut self) {
        self.replaying = true;
        self.replayed.clear();
    }

    /// 离开回放窗口（`session/load` 返回之后，成功失败都要调）。
    pub fn end_replay(&mut self) {
        self.replaying = false;
        self.replayed.clear();
    }

    pub fn is_replaying(&self) -> bool {
        self.replaying
    }

    pub fn apply(&mut self, update: &SessionUpdate) -> Applied {
        match update {
            SessionUpdate::UserMessageChunk(c) => self.chunk(Role::User, c),
            SessionUpdate::AgentMessageChunk(c) => self.chunk(Role::Agent, c),
            SessionUpdate::AgentThoughtChunk(c) => self.chunk(Role::Thought, c),
            SessionUpdate::ToolCall(t) => self.tool_call(t),
            SessionUpdate::ToolCallUpdate(u) => self.tool_update(u),
            SessionUpdate::Plan(p) => {
                self.plan = Some(p.clone());
                Applied::Plan
            }
            SessionUpdate::UsageUpdate(u) => {
                self.usage = Some(u.clone());
                Applied::Usage
            }
            // 配置项、模式是会话状态，不进时间线（连接上另有一份，见 `AcpConnection::session_config`）
            other @ (SessionUpdate::ConfigOptionUpdate(_) | SessionUpdate::CurrentModeUpdate(_) | SessionUpdate::Other { .. }) => {
                *self.ignored.entry(other.kind().to_string()).or_default() += 1;
                Applied::Ignored
            }
        }
    }

    /// 某条工具调用的当前状态。
    pub fn tool(&self, id: &str) -> Option<&ToolCall> {
        match self.items.get(*self.by_tool.get(id)?) {
            Some(TimelineItem::ToolCall(t)) => Some(t),
            _ => None,
        }
    }

    /// 所有消息（不含工具调用），按时间顺序。
    pub fn messages(&self) -> impl Iterator<Item = &MessageItem> {
        self.items.iter().filter_map(|i| match i {
            TimelineItem::Message(m) => Some(m),
            _ => None,
        })
    }

    fn chunk(&mut self, role: Role, c: &ContentChunk) -> Applied {
        let target = match &c.message_id {
            Some(id) => self.by_message.get(&(role.into(), id.clone())).copied(),
            // 没有 id：只接在「最后一项正好是同类、也没有 id 的消息」后面
            None => match self.items.last() {
                Some(TimelineItem::Message(m)) if m.role == role && m.message_id.is_none() => Some(self.items.len() - 1),
                _ => None,
            },
        };
        let idx = match target {
            Some(i) => i,
            None => {
                self.items.push(TimelineItem::Message(MessageItem { role, message_id: c.message_id.clone(), text: String::new(), blocks: Vec::new() }));
                let i = self.items.len() - 1;
                if let Some(id) = &c.message_id {
                    self.by_message.insert((role.into(), id.clone()), i);
                }
                i
            }
        };
        let TimelineItem::Message(m) = &mut self.items[idx] else { unreachable!("by_message 只指向消息") };
        // 回放窗口：这条消息在窗口里第一次出现。已有的（实时拼过）先清空，新建的记下，之后的片都接着拼
        if self.replaying && self.replayed.insert(idx) && target.is_some() && c.message_id.is_some() {
            m.text.clear();
            m.blocks.clear();
        }
        match &c.content {
            ContentBlock::Text(t) => m.text.push_str(&t.text),
            other => m.blocks.push(other.clone()),
        }
        if target.is_some() { Applied::Changed(idx) } else { Applied::Inserted(idx) }
    }

    fn tool_call(&mut self, t: &ToolCall) -> Applied {
        if let Some(&i) = self.by_tool.get(&t.tool_call_id) {
            self.items[i] = TimelineItem::ToolCall(t.clone());
            return Applied::Changed(i);
        }
        self.items.push(TimelineItem::ToolCall(t.clone()));
        let i = self.items.len() - 1;
        self.by_tool.insert(t.tool_call_id.clone(), i);
        Applied::Inserted(i)
    }

    fn tool_update(&mut self, u: &ToolCallUpdate) -> Applied {
        let (i, inserted) = match self.by_tool.get(&u.tool_call_id) {
            Some(&i) => (i, false),
            None => {
                // 先到的 update：按 id 建一条，title 等 tool_call 或后续 update 补
                self.items.push(TimelineItem::ToolCall(ToolCall { tool_call_id: u.tool_call_id.clone(), ..Default::default() }));
                let i = self.items.len() - 1;
                self.by_tool.insert(u.tool_call_id.clone(), i);
                (i, true)
            }
        };
        let TimelineItem::ToolCall(t) = &mut self.items[i] else { unreachable!("by_tool 只指向工具调用") };
        if let Some(v) = &u.kind {
            t.kind = v.clone();
        }
        if let Some(v) = &u.status {
            t.status = v.clone();
        }
        if let Some(v) = &u.title {
            t.title = v.clone();
        }
        if let Some(v) = &u.name {
            t.name = Some(v.clone());
        }
        if let Some(v) = &u.content {
            t.content = v.clone();
        }
        if let Some(v) = &u.locations {
            t.locations = v.clone();
        }
        if let Some(v) = &u.raw_input {
            t.raw_input = Some(v.clone());
        }
        if let Some(v) = &u.raw_output {
            t.raw_output = Some(v.clone());
        }
        if let Some(v) = &u.meta {
            t.meta.get_or_insert_with(Default::default).extend(v.clone());
        }
        if inserted { Applied::Inserted(i) } else { Applied::Changed(i) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::content::{ToolCallContent, ToolCallStatus, ToolKind};
    use serde_json::json;

    fn up(v: serde_json::Value) -> SessionUpdate {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn chunks_merge_by_message_id() {
        let mut t = Transcript::new();
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "想"}, "messageId": "m1t"}))), Applied::Inserted(0));
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "收到："}, "messageId": "m1"}))), Applied::Inserted(1));
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "你好"}, "messageId": "m1"}))), Applied::Changed(1));
        // 中间插了别的东西，同 id 的片仍然接回原来那条
        t.apply(&up(json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "读"})));
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "！"}, "messageId": "m1"}))), Applied::Changed(1));
        let texts: Vec<_> = t.messages().map(|m| (m.role, m.text.as_str())).collect();
        assert_eq!(texts, vec![(Role::Thought, "想"), (Role::Agent, "收到：你好！")]);
    }

    #[test]
    fn chunks_without_id_merge_only_when_contiguous() {
        let mut t = Transcript::new();
        for (kind, text) in [("agent_message_chunk", "a"), ("agent_message_chunk", "b"), ("user_message_chunk", "u"), ("agent_message_chunk", "c")] {
            t.apply(&up(json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}})));
        }
        t.apply(&up(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "image", "data": "AA", "mimeType": "image/png"}})));
        let m: Vec<_> = t.messages().map(|m| (m.text.as_str(), m.blocks.len())).collect();
        assert_eq!(m, vec![("ab", 0), ("u", 0), ("c", 1)]);
    }

    #[test]
    fn tool_calls_upsert_by_id() {
        let mut t = Transcript::new();
        t.apply(&up(json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "读账本", "kind": "read", "status": "pending", "rawInput": {"limit": 3}})));
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "in_progress"}))), Applied::Changed(0));
        t.apply(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed",
                           "content": [{"type": "content", "content": {"type": "text", "text": "三条"}}], "rawOutput": {"rows": 3}})));
        let c = t.tool("c1").unwrap();
        assert_eq!((c.title.as_str(), &c.kind, &c.status), ("读账本", &ToolKind::Read, &ToolCallStatus::Completed));
        assert_eq!(c.raw_input, Some(json!({"limit": 3})), "没给的字段保留");
        assert!(matches!(&c.content[..], [ToolCallContent::Content { .. }]));
        // update 先到：按 id 建起来，后到的 tool_call 整条替换、位置不变
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "tool_call_update", "toolCallId": "c2", "status": "in_progress"}))), Applied::Inserted(1));
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "tool_call", "toolCallId": "c2", "title": "搜", "kind": "search", "status": "completed"}))), Applied::Changed(1));
        assert_eq!(t.tool("c2").unwrap().title, "搜");
        assert_eq!(t.items.len(), 2);
    }

    fn msg(kind: &str, id: Option<&str>, text: &str) -> SessionUpdate {
        let mut v = json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}});
        if let Some(id) = id {
            v["messageId"] = json!(id);
        }
        up(v)
    }

    #[test]
    fn replay_window_replaces_known_messages_once() {
        let mut t = Transcript::new();
        // 实时：用户一条，agent 分两片
        t.apply(&msg("user_message_chunk", Some("u1"), "你好"));
        t.apply(&msg("agent_message_chunk", Some("a1"), "收到："));
        t.apply(&msg("agent_message_chunk", Some("a1"), "你好"));
        // 断线重连后 load(afterSeq) 把 a1 整条（拆成两片）再放一遍，又带出一条新的 a2
        t.begin_replay();
        assert!(t.is_replaying());
        assert_eq!(t.apply(&msg("agent_message_chunk", Some("a1"), "收到：你")), Applied::Changed(1));
        assert_eq!(t.apply(&msg("agent_message_chunk", Some("a1"), "好")), Applied::Changed(1));
        assert_eq!(t.apply(&msg("agent_message_chunk", Some("a2"), "后来")), Applied::Inserted(2));
        assert_eq!(t.apply(&msg("agent_message_chunk", Some("a2"), "的话")), Applied::Changed(2), "窗口里新建的消息，后面的片接着拼");
        // 没有 id 的片对不上，只能追加
        t.apply(&msg("agent_message_chunk", None, "无名"));
        t.end_replay();
        assert!(!t.is_replaying());
        // 窗口外照旧追加
        t.apply(&msg("agent_message_chunk", Some("a1"), "！"));
        let texts: Vec<_> = t.messages().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, vec!["你好", "收到：你好！", "后来的话", "无名"]);

        // 第二个窗口重新计：a1 又被清空一次
        t.begin_replay();
        t.apply(&msg("agent_message_chunk", Some("a1"), "收到：你好！"));
        t.end_replay();
        assert_eq!(t.messages().nth(1).unwrap().text, "收到：你好！");

        t.reset();
        assert!(t.items.is_empty() && t.plan.is_none() && !t.is_replaying());
        assert_eq!(t.apply(&msg("agent_message_chunk", Some("a1"), "新")), Applied::Inserted(0), "reset 后 id 索引也清了");
    }

    #[test]
    fn plan_usage_and_unknown_kinds() {
        let mut t = Transcript::new();
        t.apply(&up(json!({"sessionUpdate": "plan", "entries": [{"content": "一", "priority": "high", "status": "pending"}]})));
        t.apply(&up(json!({"sessionUpdate": "plan", "entries": []})));
        assert_eq!(t.plan.as_ref().unwrap().entries.len(), 0, "计划全量替换");
        t.apply(&up(json!({"sessionUpdate": "usage_update", "used": 1, "size": 10})));
        t.apply(&up(json!({"sessionUpdate": "usage_update", "used": 5, "size": 10})));
        assert_eq!(t.usage.as_ref().unwrap().used, 5);
        assert_eq!(t.apply(&up(json!({"sessionUpdate": "notice", "severity": "info", "message": "x"}))), Applied::Ignored);
        assert_eq!(t.ignored.get("notice"), Some(&1));
        assert!(t.items.is_empty());
    }
}
