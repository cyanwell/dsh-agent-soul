//! 远程灵魂的映射与校验：ACP 错误 → `SoulError`、配置项 → 界面记录、表单校验、鉴权参数校验（§1.18 A、D、E、G）。

use serde_json::{Map, Value};
use soul_llm::acp::config::{ConfigKind, SelectOptions};
use soul_llm::acp::rpc::code;
use soul_llm::acp::transport::TransportError;
use soul_llm::acp::{AcpError, RequestId, SessionConfigState};

use super::types::*;
use crate::error::{SendPhase, SoulError};

// —— 错误 ——

/// ACP 层的错误 → 方法抛出的异常。`sent`：请求是不是已经发出去了（断线发生在发出后 = 结果不明）。
pub(crate) fn acp_error(e: AcpError, sent: bool) -> SoulError {
    match e {
        AcpError::Rpc { method, error } => match error.code {
            code::RESOURCE_NOT_FOUND => SoulError::NotFound { what: format!("远程会话（{method}：{}）", error.message) },
            code::AUTH_REQUIRED => SoulError::Gate { code: "ACP_AUTH_REQUIRED".into(), detail: format!("电脑上的这个后端要先登录（{method}）") },
            c => SoulError::Gate { code: "ACP_RPC".into(), detail: format!("{method} 失败：{c} {}", error.message) },
        },
        AcpError::Timeout { method } => SoulError::Network { phase: SendPhase::AfterSend, detail: format!("ACP_TIMEOUT：{method} 超时，结果不明") },
        AcpError::Cancelled { .. } => SoulError::Cancelled,
        AcpError::Closed { reason } if sent => SoulError::Network { phase: SendPhase::AfterSend, detail: format!("ACP_CLOSED：连接断了，结果不明{}", reason.map(|r| format!("（{r}）")).unwrap_or_default()) },
        AcpError::Closed { reason } => SoulError::Gate { code: "ACP_CLOSED".into(), detail: reason.unwrap_or_else(|| "还没连上电脑上的灵魂".into()) },
        AcpError::Decode { method, detail } => SoulError::Gate { code: "ACP_DECODE".into(), detail: format!("{method} 的结果看不懂：{detail}") },
        e @ AcpError::Version { .. } => SoulError::Gate { code: "ACP_VERSION".into(), detail: e.to_string() },
        e @ AcpError::Unsupported { .. } => SoulError::Gate { code: "ACP_UNSUPPORTED".into(), detail: e.to_string() },
        AcpError::Invalid(d) => SoulError::invalid("ACP_INVALID", "value", d),
        AcpError::Transport(t) => transport_error(t),
    }
}

/// 回调里用的错误码（没有异常类型，`Tls` 写成 `LINK_TLS`，连不上写成 `LINK_UNREACHABLE`）。
pub(crate) fn error_code(e: &SoulError) -> String {
    match e {
        SoulError::ReadOnly { code, .. } | SoulError::Busy { code, .. } | SoulError::Gate { code, .. } | SoulError::NotConfigured { code, .. } | SoulError::Invalid { code, .. } => code.clone(),
        SoulError::NotFound { .. } => "NOT_FOUND".into(),
        SoulError::Network { phase: SendPhase::BeforeSend, .. } => "LINK_UNREACHABLE".into(),
        SoulError::Network { detail, .. } if detail.starts_with("ACP_TIMEOUT") => "ACP_TIMEOUT".into(),
        SoulError::Network { .. } => "ACP_CLOSED".into(),
        SoulError::Http { status, .. } => format!("HTTP_{status}"),
        SoulError::Tls { .. } => "LINK_TLS".into(),
        SoulError::Cipher { .. } => "LINK_UNPAIRED".into(),
        SoulError::Cancelled => "CANCELLED".into(),
        SoulError::Io { .. } | SoulError::Internal { .. } => "INTERNAL".into(),
    }
}

/// 连接（建传输）失败。
pub(crate) fn transport_error(e: TransportError) -> SoulError {
    match e {
        TransportError::Connect(d) => SoulError::Network { phase: SendPhase::BeforeSend, detail: format!("连不上电脑上的灵魂：{d}") },
        TransportError::Io(d) => SoulError::Network { phase: SendPhase::AfterSend, detail: format!("ACP_CLOSED：{d}") },
        TransportError::FrameTooLarge(n) => SoulError::Gate { code: "ACP_DECODE".into(), detail: format!("对端发来的一条消息有 {n} 字节，超过上限") },
        TransportError::Replay(d) => SoulError::internal(format!("回放对不上：{d}")),
        TransportError::Http { status, code } => {
            let c = code.map(|c| format!("（{c}）")).unwrap_or_default();
            match status {
                401 => SoulError::Gate { code: "LINK_UNPAIRED".into(), detail: format!("电脑端不认这台设备的凭证{c}，请重新配对") },
                403 => SoulError::Gate { code: "LINK_FORBIDDEN".into(), detail: format!("电脑端拒绝了这台设备{c}") },
                404 => SoulError::NotConfigured { code: "REMOTE_NOT_AVAILABLE".into(), detail: format!("电脑端没开远程灵魂的端点{c}") },
                421 => SoulError::Gate { code: "LINK_HOST_REJECTED".into(), detail: format!("电脑端不认这个地址{c}：要用电脑本机网卡的地址") },
                s => SoulError::Http { status: s, detail: format!("连接被拒绝{c}") },
            }
        }
        TransportError::Tls(d) => SoulError::Tls { detail: d },
    }
}

// —— 请求 key ——

/// JSON-RPC id → 界面原样带回的 requestKey：整数 `n:12`，字符串 `s:agent-1`。
pub(crate) fn request_key(id: &RequestId) -> String {
    match id {
        RequestId::Number(n) => format!("n:{n}"),
        RequestId::Str(s) => format!("s:{s}"),
        RequestId::Null => "null".into(),
    }
}

// —— 配置项 ——

pub(crate) fn config_view(st: &SessionConfigState) -> RemoteConfig {
    let options = st
        .options
        .iter()
        .filter_map(|o| {
            let (kind, current, choices) = match &o.kind {
                ConfigKind::Select { current_value, options } => {
                    let choices = match options {
                        SelectOptions::Flat(v) => v.iter().map(|c| RemoteChoice { value: c.value.clone(), name: c.name.clone(), description: None, group: None }).collect(),
                        SelectOptions::Grouped(g) => g
                            .iter()
                            .flat_map(|g| g.options.iter().map(|c| RemoteChoice { value: c.value.clone(), name: c.name.clone(), description: None, group: Some(g.name.clone()) }))
                            .collect(),
                    };
                    ("select", current_value.clone(), choices)
                }
                ConfigKind::Boolean { current_value } => ("boolean", current_value.to_string(), Vec::new()),
                // 规范以后新增的形式：界面不认识，不给
                ConfigKind::Other { .. } => return None,
            };
            Some(RemoteConfigOption {
                id: o.id.clone(),
                name: o.name.clone(),
                description: o.description.clone(),
                category: o.category.as_ref().map(|c| c.as_str().to_string()),
                kind: kind.into(),
                current,
                choices,
            })
        })
        .collect();
    let mode = st.modes.as_ref().map(|m| m.available_modes.iter().find(|x| x.id == m.current_mode_id).map(|x| x.name.clone()).unwrap_or_else(|| m.current_mode_id.clone()));
    RemoteConfig { options, model_option_id: st.model().map(|o| o.id.clone()), thought_level_option_id: st.thought_level().map(|o| o.id.clone()), mode }
}

// —— 表单 ——

/// 校验表单提问的回答（§1.18 E）：JSON 对象，值只能是字符串 / 数字 / 布尔 / 字符串数组，必填项要齐，键要在 schema 里。
pub(crate) fn check_form(schema: &Value, content_json: Option<&str>) -> Result<Map<String, Value>, SoulError> {
    let bad = |d: String| SoulError::invalid("REMOTE_FORM_INVALID", "contentJson", d);
    let raw = content_json.ok_or_else(|| bad("表单提问要带 contentJson".into()))?;
    let Ok(Value::Object(content)) = serde_json::from_str::<Value>(raw) else { return Err(bad("contentJson 要是一个 JSON 对象".into())) };
    let props = schema.get("properties").and_then(Value::as_object);
    for (k, v) in &content {
        let prop = match props {
            Some(p) => p.get(k).ok_or_else(|| bad(format!("表单里没有「{k}」这一项")))?,
            None => &Value::Null,
        };
        let ok_shape = match v {
            Value::String(_) | Value::Number(_) | Value::Bool(_) => true,
            Value::Array(a) => a.iter().all(Value::is_string),
            _ => false,
        };
        if !ok_shape {
            return Err(bad(format!("「{k}」的值只能是字符串、数字、布尔或字符串数组")));
        }
        let ty_ok = match prop.get("type").and_then(Value::as_str) {
            Some("string") => v.is_string(),
            Some("number") => v.is_number(),
            Some("integer") => v.is_i64() || v.is_u64(),
            Some("boolean") => v.is_boolean(),
            Some("array") => v.is_array(),
            _ => true,
        };
        if !ty_ok {
            return Err(bad(format!("「{k}」的类型和表单要求的不一致")));
        }
    }
    if let Some(req) = schema.get("required").and_then(Value::as_array) {
        for r in req.iter().filter_map(Value::as_str) {
            if !content.contains_key(r) {
                return Err(bad(format!("必填项「{r}」没填")));
            }
        }
    }
    Ok(content)
}

// —— 参数校验 ——

/// `requestId`：1..=64 个字符，只能是字母、数字、`-`、`_`。
pub(crate) fn check_request_id(id: &str) -> Result<(), SoulError> {
    let ok = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok { Ok(()) } else { Err(SoulError::invalid("INVALID_INPUT", "requestId", "requestId 要 1..=64 个字符，只能是字母、数字、- 和 _")) }
}

/// `RemoteAuth` 的头名和前缀（§1.18 A）。`debug_tools` 时才收 `none`。
pub(crate) fn check_auth(a: &RemoteAuth, debug_tools: bool) -> Result<(), SoulError> {
    let bad = |field: &str, d: &str| SoulError::invalid("REMOTE_AUTH_INVALID", field, d);
    let h = a.header.as_str();
    let tchar = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    if h.is_empty() || h.len() > 64 || !h.bytes().all(tchar) {
        return Err(bad("header", "头名只能是 HTTP 头名允许的字符，最多 64 个"));
    }
    let lower = h.to_ascii_lowercase();
    if ["host", "origin", "connection", "upgrade", "content-length"].contains(&lower.as_str()) || lower.starts_with("sec-websocket-") {
        return Err(bad("header", "这个头由连接本身使用，不能拿来放凭证"));
    }
    if a.prefix.chars().count() > 32 || !a.prefix.bytes().all(|b| b == b' ' || (0x21..=0x7e).contains(&b)) {
        return Err(bad("prefix", "前缀最多 32 个字符，只能是可见 ASCII 和空格"));
    }
    match a.source.as_str() {
        SOURCE_DEVICE | SOURCE_ACP => Ok(()),
        SOURCE_NONE if debug_tools => Ok(()),
        SOURCE_NONE => Err(bad("source", "不带凭证只能在 debug 构建里用")),
        _ => Err(bad("source", "取值来源只能是 device-token、acp-token 或 none")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn form_rules() {
        let schema = json!({"type": "object", "properties": {"name": {"type": "string"}, "age": {"type": "integer"}, "tags": {"type": "array"}}, "required": ["name"]});
        let ok = check_form(&schema, Some(r#"{"name": "小明", "age": 3, "tags": ["a"]}"#)).unwrap();
        assert_eq!(ok.len(), 3);
        let code = |r: Result<Map<String, Value>, SoulError>| match r {
            Err(SoulError::Invalid { code, field, .. }) => format!("{code}/{field}"),
            other => format!("{other:?}"),
        };
        assert_eq!(code(check_form(&schema, None)), "REMOTE_FORM_INVALID/contentJson");
        assert_eq!(code(check_form(&schema, Some("[1]"))), "REMOTE_FORM_INVALID/contentJson", "要是对象");
        assert_eq!(code(check_form(&schema, Some(r#"{"age": 3}"#))), "REMOTE_FORM_INVALID/contentJson", "必填");
        assert_eq!(code(check_form(&schema, Some(r#"{"name": "a", "x": 1}"#))), "REMOTE_FORM_INVALID/contentJson", "多出来的键");
        assert_eq!(code(check_form(&schema, Some(r#"{"name": 1}"#))), "REMOTE_FORM_INVALID/contentJson", "类型不对");
        assert_eq!(code(check_form(&schema, Some(r#"{"name": "a", "age": 1.5}"#))), "REMOTE_FORM_INVALID/contentJson", "整数");
        assert_eq!(code(check_form(&schema, Some(r#"{"name": {"x": 1}}"#))), "REMOTE_FORM_INVALID/contentJson", "嵌套对象");
    }

    #[test]
    fn auth_and_request_id_rules() {
        assert!(check_auth(&RemoteAuth::default(), false).is_ok());
        assert!(check_auth(&RemoteAuth { header: "X-Chat-Token".into(), prefix: String::new(), source: SOURCE_DEVICE.into() }, false).is_ok());
        let field = |a: RemoteAuth, dbg: bool| match check_auth(&a, dbg) {
            Err(SoulError::Invalid { code, field, .. }) if code == "REMOTE_AUTH_INVALID" => field,
            other => format!("{other:?}"),
        };
        let with = |h: &str, p: &str, s: &str| RemoteAuth { header: h.into(), prefix: p.into(), source: s.into() };
        assert_eq!(field(with("Origin", "", SOURCE_DEVICE), false), "header");
        assert_eq!(field(with("sec-websocket-protocol", "", SOURCE_DEVICE), false), "header");
        assert_eq!(field(with("X Bad", "", SOURCE_DEVICE), false), "header");
        assert_eq!(field(with("Authorization", "Bearer\n", SOURCE_DEVICE), false), "prefix");
        assert_eq!(field(with("Authorization", "Bearer ", "keychain"), false), "source");
        assert_eq!(field(with("Authorization", "Bearer ", SOURCE_NONE), false), "source", "release 不收 none");
        assert!(check_auth(&with("Authorization", "Bearer ", SOURCE_NONE), true).is_ok());
        assert!(check_request_id("req_01-abc").is_ok());
        for bad in ["", "有中文", "a b", &"x".repeat(65)] {
            assert!(check_request_id(bad).is_err(), "{bad}");
        }
        assert_eq!(request_key(&RequestId::Number(12)), "n:12");
        assert_eq!(request_key(&RequestId::Str("agent-1".into())), "s:agent-1");
    }
}
