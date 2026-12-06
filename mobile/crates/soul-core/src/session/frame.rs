//! 一帧（移植仓库 `src/session/frame.mjs`）。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 帧类型（与桌面版一致，另加 `summary`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    Session,
    User,
    Assistant,
    ToolCall,
    ToolResult,
    System,
    Error,
    Event,
    Summary,
}

impl FrameType {
    pub fn as_str(&self) -> &'static str {
        match self {
            FrameType::Session => "session",
            FrameType::User => "user",
            FrameType::Assistant => "assistant",
            FrameType::ToolCall => "tool_call",
            FrameType::ToolResult => "tool_result",
            FrameType::System => "system",
            FrameType::Error => "error",
            FrameType::Event => "event",
            FrameType::Summary => "summary",
        }
    }
}

/// 一帧。除 `seq`、`t`、`type` 以外的字段都在 `fields` 里，读进来什么、写回去就是什么。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub seq: u64,
    /// 毫秒时间戳（同桌面版 `Date.now()`）。
    pub t: u64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

impl Frame {
    pub fn is(&self, t: FrameType) -> bool {
        self.kind == t.as_str()
    }

    pub fn str_field(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(Value::as_str)
    }

    pub fn text(&self) -> &str {
        self.str_field("text").unwrap_or("")
    }

    /// system / summary / event 帧的 `kind`。
    pub fn sub_kind(&self) -> Option<&str> {
        self.str_field("kind")
    }

    pub fn transient(&self) -> bool {
        self.fields.get("transient").and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn image_count(&self) -> u32 {
        self.fields.get("images").and_then(Value::as_array).map(|a| a.len() as u32).unwrap_or(0)
    }

    /// 可检索文本（仓库 `extractText`）：给索引和预览用。
    pub fn extract_text(&self) -> String {
        fn trunc(s: &str, n: usize) -> String {
            if s.chars().count() > n { s.chars().take(n).collect::<String>() + "…" } else { s.to_string() }
        }
        match self.kind.as_str() {
            "user" | "assistant" | "system" | "summary" => self.text().to_string(),
            "tool_call" => {
                let args = self.fields.get("args").map(|a| trunc(&a.to_string(), 500)).unwrap_or_default();
                format!("[工具] {} {args}", self.str_field("name").unwrap_or(""))
            }
            "tool_result" => {
                let c = match self.fields.get("content") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                };
                format!("[结果] {}", trunc(&c, 2000))
            }
            "error" => format!("[错误] {}", self.str_field("message").unwrap_or("")),
            "event" => match self.str_field("text") {
                Some(t) if !t.is_empty() => t.to_string(),
                _ => format!("[事件] {}", self.str_field("eventType").or(self.sub_kind()).unwrap_or("")),
            },
            _ => String::new(),
        }
    }
}

/// 现在的毫秒时间戳。
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 新会话 id：`s_` + 16 位十六进制（同桌面版 `newSessionId`）。
pub fn new_session_id() -> String {
    format!("s_{}", &uuid::Uuid::new_v4().simple().to_string()[..16])
}

/// 会话 id 是否合法：`s_` 加 16 位小写十六进制。
pub fn is_session_id(id: &str) -> bool {
    id.len() == 18 && id.starts_with("s_") && id[2..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 从会话 id 推一个固定的写入者 UUID（桌面版建的会话头里没有 `actorUuid` 时用）。
pub fn derived_actor_uuid(session_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(format!("agentsoul-actor:{session_id}").as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&d[..16]);
    b[6] = (b[6] & 0x0f) | 0x40; // 版本 4
    b[8] = (b[8] & 0x3f) | 0x80; // RFC 4122 变体
    uuid::Uuid::from_bytes(b).hyphenated().to_string()
}
