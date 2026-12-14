//! `session/update` 的内容：内容块、消息分片、工具调用、计划、用量。
//!
//! 只把这一期用到的种类解析成结构体；其余（`available_commands_update`、`notice`、`compaction_update`、
//! 音频 / 内嵌资源内容块、终端类工具内容……）原样保留在 `Other` 里，不丢、也不报错，再转发时一字不改。

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::config::{ConfigOptionUpdate, CurrentModeUpdate};
use super::de::{Meta, lenient, lenient_opt_vec, lenient_vec, str_enum, tag_of, tagged};

// —— 内容块 ——

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextContent {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub annotations: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageContent {
    /// base64。
    pub data: String,
    pub mime_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub annotations: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLink {
    pub name: String,
    pub uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub size: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub annotations: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 内容块（判别字段 `type`）。
#[derive(Debug, Clone, PartialEq)]
pub enum ContentBlock {
    Text(TextContent),
    Image(ImageContent),
    ResourceLink(ResourceLink),
    /// `audio`、`resource` 和以后新增的种类：原样保留。
    Other { kind: String, raw: Value },
}

impl ContentBlock {
    pub fn text(s: impl Into<String>) -> Self {
        ContentBlock::Text(TextContent { text: s.into(), ..Default::default() })
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ContentBlock::Text(t) => Some(&t.text),
            _ => None,
        }
    }
    pub fn kind(&self) -> &str {
        match self {
            ContentBlock::Text(_) => "text",
            ContentBlock::Image(_) => "image",
            ContentBlock::ResourceLink(_) => "resource_link",
            ContentBlock::Other { kind, .. } => kind,
        }
    }
}

impl Serialize for ContentBlock {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = match self {
            ContentBlock::Text(b) => tagged("type", "text", b),
            ContentBlock::Image(b) => tagged("type", "image", b),
            ContentBlock::ResourceLink(b) => tagged("type", "resource_link", b),
            ContentBlock::Other { raw, .. } => Ok(raw.clone()),
        }
        .map_err(S::Error::custom)?;
        v.serialize(s)
    }
}

impl<'de> Deserialize<'de> for ContentBlock {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let kind = tag_of(&v, "type").ok_or_else(|| D::Error::custom("内容块缺 type"))?.to_string();
        fn from<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(v: Value) -> Result<T, D::Error> {
            serde_json::from_value(v).map_err(D::Error::custom)
        }
        Ok(match kind.as_str() {
            "text" => ContentBlock::Text(from::<D, _>(v)?),
            "image" => ContentBlock::Image(from::<D, _>(v)?),
            "resource_link" => ContentBlock::ResourceLink(from::<D, _>(v)?),
            _ => ContentBlock::Other { kind, raw: v },
        })
    }
}

/// 消息 / 思考 / 用户消息的一片。`messageId` 相同的片属于同一条消息（v2 的做法，v1 里是可选字段）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentChunk {
    pub content: ContentBlock,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub message_id: Option<String>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— 工具调用 ——

str_enum!(
    /// 工具类别，给界面挑图标用。
    ToolKind {
        Read = "read",
        Edit = "edit",
        Delete = "delete",
        Move = "move",
        Search = "search",
        Execute = "execute",
        Think = "think",
        Fetch = "fetch",
        SwitchMode = "switch_mode",
        Other = "other",
    }
);

#[allow(clippy::derivable_impls)] // 枚举由宏生成，没法在变体上标 #[default]
impl Default for ToolKind {
    fn default() -> Self {
        ToolKind::Other
    }
}

str_enum!(ToolCallStatus { Pending = "pending", InProgress = "in_progress", Completed = "completed", Failed = "failed" });

#[allow(clippy::derivable_impls)]
impl Default for ToolCallStatus {
    fn default() -> Self {
        ToolCallStatus::Pending
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub old_text: Option<String>,
    pub new_text: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 工具调用产出的内容（判别字段 `type`）。
#[derive(Debug, Clone, PartialEq)]
pub enum ToolCallContent {
    Content { content: ContentBlock, meta: Option<Meta> },
    Diff(Diff),
    /// `terminal`、`session` 和以后新增的种类。
    Other { kind: String, raw: Value },
}

#[derive(Serialize, Deserialize)]
struct ContentWrap {
    content: ContentBlock,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    meta: Option<Meta>,
}

impl Serialize for ToolCallContent {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = match self {
            ToolCallContent::Content { content, meta } => tagged("type", "content", &ContentWrap { content: content.clone(), meta: meta.clone() }),
            ToolCallContent::Diff(d) => tagged("type", "diff", d),
            ToolCallContent::Other { raw, .. } => Ok(raw.clone()),
        }
        .map_err(S::Error::custom)?;
        v.serialize(s)
    }
}

impl<'de> Deserialize<'de> for ToolCallContent {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let kind = tag_of(&v, "type").ok_or_else(|| D::Error::custom("工具内容缺 type"))?.to_string();
        Ok(match kind.as_str() {
            "content" => {
                let w: ContentWrap = serde_json::from_value(v).map_err(D::Error::custom)?;
                ToolCallContent::Content { content: w.content, meta: w.meta }
            }
            "diff" => ToolCallContent::Diff(serde_json::from_value(v).map_err(D::Error::custom)?),
            _ => ToolCallContent::Other { kind, raw: v },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallLocation {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub line: Option<u32>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 新出现的工具调用（`sessionUpdate: tool_call`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub tool_call_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub kind: ToolKind,
    #[serde(default, deserialize_with = "lenient")]
    pub status: ToolCallStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "lenient_vec")]
    pub content: Vec<ToolCallContent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "lenient_vec")]
    pub locations: Vec<ToolCallLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_output: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 工具调用的增量（`sessionUpdate: tool_call_update`；也用在审批请求里）。只带变了的字段；
/// `content`、`locations` 给了就整组替换。按 `toolCallId` 合并（upsert），见 [`super::fold`]。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallUpdate {
    pub tool_call_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub kind: Option<ToolKind>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub status: Option<ToolCallStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_opt_vec")]
    pub content: Option<Vec<ToolCallContent>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_opt_vec")]
    pub locations: Option<Vec<ToolCallLocation>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_output: Option<Value>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— 计划、用量 ——

str_enum!(PlanEntryPriority { High = "high", Medium = "medium", Low = "low" });
str_enum!(PlanEntryStatus { Pending = "pending", InProgress = "in_progress", Completed = "completed" });

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    pub content: String,
    pub priority: PlanEntryPriority,
    pub status: PlanEntryStatus,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 整份计划：每次都是全量，替换上一份。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    #[serde(default, deserialize_with = "lenient_vec")]
    pub entries: Vec<PlanEntry>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cost {
    pub amount: f64,
    pub currency: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 上下文用量：`used` / `size` 是 token 数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageUpdate {
    pub used: u64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub cost: Option<Cost>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

// —— session/update ——

/// `session/update` 的 `update`（判别字段 `sessionUpdate`）。
#[derive(Debug, Clone, PartialEq)]
pub enum SessionUpdate {
    UserMessageChunk(ContentChunk),
    AgentMessageChunk(ContentChunk),
    AgentThoughtChunk(ContentChunk),
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCallUpdate),
    Plan(Plan),
    UsageUpdate(UsageUpdate),
    /// 配置项整份替换（模型、思考档位……）。连接按会话记下最新一份。
    ConfigOptionUpdate(ConfigOptionUpdate),
    /// 会话模式变了（旧接口）。
    CurrentModeUpdate(CurrentModeUpdate),
    /// 这一期不解析的种类（命令列表、会话信息、提示、换气、子代理……）：原样保留。
    Other { kind: String, raw: Value },
}

impl SessionUpdate {
    pub fn kind(&self) -> &str {
        match self {
            SessionUpdate::UserMessageChunk(_) => "user_message_chunk",
            SessionUpdate::AgentMessageChunk(_) => "agent_message_chunk",
            SessionUpdate::AgentThoughtChunk(_) => "agent_thought_chunk",
            SessionUpdate::ToolCall(_) => "tool_call",
            SessionUpdate::ToolCallUpdate(_) => "tool_call_update",
            SessionUpdate::Plan(_) => "plan",
            SessionUpdate::UsageUpdate(_) => "usage_update",
            SessionUpdate::ConfigOptionUpdate(_) => "config_option_update",
            SessionUpdate::CurrentModeUpdate(_) => "current_mode_update",
            SessionUpdate::Other { kind, .. } => kind,
        }
    }
}

impl Serialize for SessionUpdate {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let k = self.kind().to_string();
        let v = match self {
            SessionUpdate::UserMessageChunk(c) | SessionUpdate::AgentMessageChunk(c) | SessionUpdate::AgentThoughtChunk(c) => tagged("sessionUpdate", &k, c),
            SessionUpdate::ToolCall(t) => tagged("sessionUpdate", &k, t),
            SessionUpdate::ToolCallUpdate(t) => tagged("sessionUpdate", &k, t),
            SessionUpdate::Plan(p) => tagged("sessionUpdate", &k, p),
            SessionUpdate::UsageUpdate(u) => tagged("sessionUpdate", &k, u),
            SessionUpdate::ConfigOptionUpdate(c) => tagged("sessionUpdate", &k, c),
            SessionUpdate::CurrentModeUpdate(c) => tagged("sessionUpdate", &k, c),
            SessionUpdate::Other { raw, .. } => Ok(raw.clone()),
        }
        .map_err(S::Error::custom)?;
        v.serialize(s)
    }
}

impl<'de> Deserialize<'de> for SessionUpdate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        let kind = tag_of(&v, "sessionUpdate").ok_or_else(|| D::Error::custom("update 缺 sessionUpdate"))?.to_string();
        fn from<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(v: Value) -> Result<T, D::Error> {
            serde_json::from_value(v).map_err(D::Error::custom)
        }
        Ok(match kind.as_str() {
            "user_message_chunk" => SessionUpdate::UserMessageChunk(from::<D, _>(v)?),
            "agent_message_chunk" => SessionUpdate::AgentMessageChunk(from::<D, _>(v)?),
            "agent_thought_chunk" => SessionUpdate::AgentThoughtChunk(from::<D, _>(v)?),
            "tool_call" => SessionUpdate::ToolCall(from::<D, _>(v)?),
            "tool_call_update" => SessionUpdate::ToolCallUpdate(from::<D, _>(v)?),
            "plan" => SessionUpdate::Plan(from::<D, _>(v)?),
            "usage_update" => SessionUpdate::UsageUpdate(from::<D, _>(v)?),
            "config_option_update" => SessionUpdate::ConfigOptionUpdate(from::<D, _>(v)?),
            "current_mode_update" => SessionUpdate::CurrentModeUpdate(from::<D, _>(v)?),
            _ => SessionUpdate::Other { kind, raw: v },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rt<T: Serialize + serde::de::DeserializeOwned + std::fmt::Debug + PartialEq>(v: Value) -> T {
        let t: T = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&t).unwrap(), v, "原样往返");
        t
    }

    #[test]
    fn content_blocks_round_trip_and_keep_unknown_kinds() {
        let t: ContentBlock = rt(json!({"type": "text", "text": "你好"}));
        assert_eq!(t.as_text(), Some("你好"));
        let i: ContentBlock = rt(json!({"type": "image", "data": "AAAA", "mimeType": "image/png"}));
        assert_eq!(i.kind(), "image");
        let a: ContentBlock = rt(json!({"type": "audio", "data": "AAAA", "mimeType": "audio/wav"}));
        assert!(matches!(a, ContentBlock::Other { ref kind, .. } if kind == "audio"));
        assert!(serde_json::from_value::<ContentBlock>(json!({"text": "没 type"})).is_err());
    }

    #[test]
    fn every_kind_of_update_round_trips() {
        let cases = [
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "收到："}, "messageId": "m1"}),
            json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "想一想"}}),
            json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "hi"}, "_meta": {"dev.agentsoul/seq": 3}}),
            json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "读账本", "kind": "read", "status": "pending", "rawInput": {"limit": 3}}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed",
                   "content": [{"type": "content", "content": {"type": "text", "text": "三条"}}, {"type": "diff", "path": "a.md", "newText": "x"}],
                   "rawOutput": {"rows": 3}}),
            json!({"sessionUpdate": "plan", "entries": [{"content": "回答", "priority": "high", "status": "completed"}]}),
            json!({"sessionUpdate": "usage_update", "used": 100, "size": 1000, "cost": {"amount": 0.01, "currency": "USD"}}),
            json!({"sessionUpdate": "available_commands_update", "availableCommands": [{"name": "体检", "description": "x"}]}),
            json!({"sessionUpdate": "config_option_update", "configOptions": [
                {"id": "effort", "name": "思考", "category": "thought_level", "type": "select", "currentValue": "high",
                 "options": [{"value": "low", "name": "低"}, {"value": "high", "name": "高"}]},
                {"id": "brave", "name": "大胆", "type": "boolean", "currentValue": false}]}),
            json!({"sessionUpdate": "current_mode_update", "currentModeId": "code"}),
        ];
        for c in cases {
            let u: SessionUpdate = rt(c.clone());
            assert_eq!(u.kind(), c["sessionUpdate"].as_str().unwrap());
        }
    }

    #[test]
    fn lenient_fields_and_items() {
        // kind / status 不认识的值保留；坏的 location 跳过；title 类型不对当没给
        let u: SessionUpdate = serde_json::from_value(json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "c1", "kind": "teleport", "status": 7, "title": 9,
            "locations": [{"path": "a"}, {"line": 3}], "content": "oops"
        }))
        .unwrap();
        let SessionUpdate::ToolCallUpdate(t) = u else { panic!() };
        assert_eq!(t.kind, Some(ToolKind::Unknown("teleport".into())));
        assert_eq!((t.status, t.title, t.content), (None, None, None));
        assert_eq!(t.locations.unwrap().len(), 1);
        // tool_call 缺 kind / status 时用规范默认值
        let u: SessionUpdate = serde_json::from_value(json!({"sessionUpdate": "tool_call", "toolCallId": "c", "title": "t"})).unwrap();
        let SessionUpdate::ToolCall(t) = u else { panic!() };
        assert_eq!((t.kind, t.status), (ToolKind::Other, ToolCallStatus::Pending));
        // 已知种类缺必填字段：报错（由连接层记成 Malformed，不吞掉）
        assert!(serde_json::from_value::<SessionUpdate>(json!({"sessionUpdate": "tool_call", "title": "t"})).is_err());
    }
}
