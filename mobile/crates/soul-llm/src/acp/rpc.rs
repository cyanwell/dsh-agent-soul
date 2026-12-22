//! JSON-RPC 2.0 的信封：请求、通知、响应三种消息，按行编解码。
//!
//! ACP v1 的 stdio 传输：每条消息一行，UTF-8，**不得含内嵌换行**；`serde_json::to_string` 不加缩进，
//! 字符串里的换行会转义成 `\n`，天然满足。别的传输（内存、以后的 WebSocket）也按「一帧一条消息」走。
//!
//! 不支持批量（数组）：ACP 不用，收到按无效请求回 -32600。

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

pub const JSONRPC_VERSION: &str = "2.0";

/// 规范里的标准错误码（schema `ErrorCode`）。其他整数也合法。
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    /// `$/cancel_request` 之后的标准回复。
    pub const REQUEST_CANCELLED: i64 = -32800;
    pub const AUTH_REQUIRED: i64 = -32000;
    pub const RESOURCE_NOT_FOUND: i64 = -32002;
}

/// 请求 id：整数、字符串或 null（schema `RequestId`）。我们发出去的一律是递增整数。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RequestId {
    Number(i64),
    Str(String),
    Null,
}

impl RequestId {
    pub fn to_value(&self) -> Value {
        match self {
            RequestId::Number(n) => json!(n),
            RequestId::Str(s) => json!(s),
            RequestId::Null => Value::Null,
        }
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        match v {
            Value::Null => Some(RequestId::Null),
            Value::String(s) => Some(RequestId::Str(s.clone())),
            Value::Number(n) => n.as_i64().map(RequestId::Number),
            _ => None,
        }
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RequestId::Number(n) => write!(f, "{n}"),
            RequestId::Str(s) => write!(f, "{s:?}"),
            RequestId::Null => f.write_str("null"),
        }
    }
}

impl Serialize for RequestId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(s)
    }
}

impl<'de> Deserialize<'de> for RequestId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        RequestId::from_value(&v).ok_or_else(|| serde::de::Error::custom("请求 id 只能是整数、字符串或 null"))
    }
}

/// 错误对象（schema `Error`，没有 `_meta`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), data: None }
    }
    pub fn method_not_found() -> Self {
        Self::new(code::METHOD_NOT_FOUND, "Method not found")
    }
    pub fn invalid_params(detail: impl Into<String>) -> Self {
        Self::new(code::INVALID_PARAMS, detail)
    }
    pub fn cancelled() -> Self {
        Self::new(code::REQUEST_CANCELLED, "Request cancelled")
    }

    /// 电脑端（`src/acp-server`）放在 `data.code` 里的大写码，比如 `SESSION_BUSY`、`RUNTIME_UNAVAILABLE`、
    /// `SESSION_NOT_FOUND`、`INVALID_REQUEST_ID`。只认 `[A-Z0-9_]`、1 到 64 个字符，别的（含第三方 agent 的 data）一律 `None`，
    /// 上层再按 JSON-RPC 的 `code` 兜底。
    pub fn data_code(&self) -> Option<&str> {
        let c = self.data.as_ref()?.get("code")?.as_str()?;
        (!c.is_empty() && c.len() <= 64 && c.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')).then_some(c)
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}（{}）", self.message, self.code)
    }
}

/// 一条 JSON-RPC 消息。
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Request { id: RequestId, method: String, params: Option<Value> },
    Notification { method: String, params: Option<Value> },
    Response { id: RequestId, result: Result<Value, RpcError> },
}

/// 解码失败：分成「不是 JSON」（-32700）和「是 JSON 但不是合法消息」（-32600）。
#[derive(Debug, Clone, PartialEq)]
pub enum DecodeError {
    Parse(String),
    Invalid { id: Option<RequestId>, detail: String },
}

impl DecodeError {
    /// 按 JSON-RPC 规范该回的错误响应。
    pub fn to_response(&self) -> Message {
        match self {
            DecodeError::Parse(_) => Message::Response { id: RequestId::Null, result: Err(RpcError::new(code::PARSE_ERROR, "Parse error")) },
            DecodeError::Invalid { id, .. } => Message::Response {
                id: id.clone().unwrap_or(RequestId::Null),
                result: Err(RpcError::new(code::INVALID_REQUEST, "Invalid request")),
            },
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Parse(d) => write!(f, "不是合法的 JSON：{d}"),
            DecodeError::Invalid { detail, .. } => write!(f, "不是合法的 JSON-RPC 消息：{detail}"),
        }
    }
}

impl Message {
    pub fn request(id: RequestId, method: impl Into<String>, params: Option<Value>) -> Self {
        Message::Request { id, method: method.into(), params }
    }
    pub fn notification(method: impl Into<String>, params: Option<Value>) -> Self {
        Message::Notification { method: method.into(), params }
    }
    pub fn ok(id: RequestId, result: Value) -> Self {
        Message::Response { id, result: Ok(result) }
    }
    pub fn err(id: RequestId, error: RpcError) -> Self {
        Message::Response { id, result: Err(error) }
    }

    pub fn method(&self) -> Option<&str> {
        match self {
            Message::Request { method, .. } | Message::Notification { method, .. } => Some(method),
            Message::Response { .. } => None,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("jsonrpc".into(), json!(JSONRPC_VERSION));
        match self {
            Message::Request { id, method, params } => {
                m.insert("id".into(), id.to_value());
                m.insert("method".into(), json!(method));
                if let Some(p) = params {
                    m.insert("params".into(), p.clone());
                }
            }
            Message::Notification { method, params } => {
                m.insert("method".into(), json!(method));
                if let Some(p) = params {
                    m.insert("params".into(), p.clone());
                }
            }
            Message::Response { id, result } => {
                m.insert("id".into(), id.to_value());
                match result {
                    Ok(v) => {
                        m.insert("result".into(), v.clone());
                    }
                    Err(e) => {
                        m.insert("error".into(), serde_json::to_value(e).unwrap_or(Value::Null));
                    }
                }
            }
        }
        Value::Object(m)
    }

    /// 编成一行（不含结尾换行；字符串里的换行已转义）。
    pub fn encode(&self) -> String {
        self.to_value().to_string()
    }

    /// 解一行。
    pub fn decode(line: &str) -> Result<Message, DecodeError> {
        let v: Value = serde_json::from_str(line.trim_end_matches(['\r', '\n'])).map_err(|e| DecodeError::Parse(e.to_string()))?;
        Self::from_value(v)
    }

    pub fn from_value(v: Value) -> Result<Message, DecodeError> {
        let Value::Object(mut m) = v else {
            let detail = if v.is_array() { "不支持批量消息" } else { "消息不是对象" };
            return Err(DecodeError::Invalid { id: None, detail: detail.into() });
        };
        let id = match m.get("id") {
            None => None,
            Some(raw) => Some(RequestId::from_value(raw).ok_or(DecodeError::Invalid { id: None, detail: "id 只能是整数、字符串或 null".into() })?),
        };
        let invalid = |detail: &str| DecodeError::Invalid { id: id.clone(), detail: detail.into() };
        match m.get("jsonrpc") {
            None => {} // 有的实现不带，宽松接受
            Some(Value::String(s)) if s == JSONRPC_VERSION => {}
            Some(_) => return Err(invalid("jsonrpc 必须是 \"2.0\"")),
        }
        let params = m.remove("params");
        if let Some(p) = &params
            && !(p.is_object() || p.is_array() || p.is_null())
        {
            return Err(invalid("params 必须是对象或数组"));
        }
        if let Some(method) = m.remove("method") {
            let Value::String(method) = method else { return Err(invalid("method 必须是字符串")) };
            return Ok(match id {
                Some(id) => Message::Request { id, method, params },
                None => Message::Notification { method, params },
            });
        }
        let Some(id) = id else { return Err(invalid("既没有 method，也没有 id")) };
        match (m.remove("result"), m.remove("error")) {
            (Some(r), None) => Ok(Message::Response { id, result: Ok(r) }),
            (None, Some(e)) => {
                let e: RpcError = serde_json::from_value(e).map_err(|err| DecodeError::Invalid { id: Some(id.clone()), detail: format!("error 对象不合法：{err}") })?;
                Ok(Message::Response { id, result: Err(e) })
            }
            (Some(_), Some(_)) => Err(DecodeError::Invalid { id: Some(id), detail: "result 和 error 不能同时出现".into() }),
            (None, None) => Err(DecodeError::Invalid { id: Some(id), detail: "响应里既没有 result 也没有 error".into() }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_code_reads_desktop_uppercase_codes_only() {
        let e = |data: Value| RpcError { code: -32001, message: "x".into(), data: Some(data) };
        // 电脑端联调实测过的几种（1e483d4）
        assert_eq!(e(serde_json::json!({"code": "SESSION_BUSY"})).data_code(), Some("SESSION_BUSY"));
        assert_eq!(e(serde_json::json!({"code": "RUNTIME_UNAVAILABLE", "hint": "…"})).data_code(), Some("RUNTIME_UNAVAILABLE"));
        for bad in [serde_json::json!({"code": "sk-not-a-code"}), serde_json::json!({"code": 42}), serde_json::json!({"code": ""}), serde_json::json!("SESSION_BUSY"), serde_json::json!({"code": "A".repeat(65)})] {
            assert_eq!(e(bad.clone()).data_code(), None, "{bad}");
        }
        assert_eq!(RpcError::new(-32601, "Method not found").data_code(), None);
    }

    #[test]
    fn round_trips_all_three_kinds() {
        let msgs = [
            Message::request(RequestId::Number(7), "session/prompt", Some(json!({"sessionId": "s", "prompt": [{"type": "text", "text": "a\nb"}]}))),
            Message::request(RequestId::Str("agent-1".into()), "session/request_permission", None),
            Message::notification("session/cancel", Some(json!({"sessionId": "s"}))),
            Message::ok(RequestId::Number(1), json!({"stopReason": "end_turn"})),
            Message::err(RequestId::Null, RpcError::new(code::PARSE_ERROR, "Parse error")),
        ];
        for m in msgs {
            let line = m.encode();
            assert!(!line.contains('\n'), "一条消息一行：{line}");
            assert!(line.contains("\"jsonrpc\":\"2.0\""), "{line}");
            assert_eq!(Message::decode(&line).unwrap(), m);
        }
    }

    #[test]
    fn decode_classifies_errors_like_jsonrpc() {
        let e = Message::decode("{not json").unwrap_err();
        assert!(matches!(e, DecodeError::Parse(_)));
        assert_eq!(e.to_response().to_value(), json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}}));

        let e = Message::decode(r#"[{"jsonrpc":"2.0","method":"x"}]"#).unwrap_err();
        assert!(matches!(e, DecodeError::Invalid { id: None, .. }), "不支持批量");
        let e = Message::decode(r#"{"jsonrpc":"2.0","id":5,"result":1,"error":{"code":1,"message":"x"}}"#).unwrap_err();
        assert_eq!(e.to_response().to_value()["id"], json!(5), "能读出 id 就带回去");
        assert_eq!(e.to_response().to_value()["error"]["code"], json!(code::INVALID_REQUEST));
        assert!(Message::decode(r#"{"jsonrpc":"1.0","method":"x"}"#).is_err());
        assert!(Message::decode(r#"{"jsonrpc":"2.0","method":3}"#).is_err());
        assert!(Message::decode(r#"{"jsonrpc":"2.0","id":1.5,"result":{}}"#).is_err(), "id 不收小数");
        assert!(Message::decode(r#"{"jsonrpc":"2.0","method":"x","params":"s"}"#).is_err());
        assert!(Message::decode(r#"{"jsonrpc":"2.0","id":2}"#).is_err());
    }

    #[test]
    fn tolerant_where_harmless() {
        // 不带 jsonrpc、行尾带 \r\n、id 为 null 的请求都收
        assert_eq!(Message::decode("{\"method\":\"x\"}\r\n").unwrap(), Message::notification("x", None));
        assert_eq!(Message::decode(r#"{"jsonrpc":"2.0","id":null,"method":"x"}"#).unwrap(), Message::request(RequestId::Null, "x", None));
        let m = Message::decode(r#"{"jsonrpc":"2.0","id":"a","error":{"code":-32800,"message":"Request cancelled","data":{"k":1}}}"#).unwrap();
        let Message::Response { result: Err(e), .. } = m else { panic!() };
        assert_eq!((e.code, e.data), (code::REQUEST_CANCELLED, Some(json!({"k": 1}))));
    }
}
