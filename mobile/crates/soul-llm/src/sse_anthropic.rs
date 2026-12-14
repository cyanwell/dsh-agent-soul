//! Anthropic Messages 响应解析（移植电脑端 2.5.0 `#chatAnthropic` 的读流部分和 `fromAnthropicMessage`）。
//!
//! - 事件类型取 `event:` 行，没有就取负载里的 `type`；`error` 事件直接报错。
//! - `message_start` / `message_delta` 记用量（anthropic 口径）。
//! - `content_block_start` 建块（text / thinking / redacted_thinking / tool_use），`content_block_delta` 往块里追加：
//!   `text_delta`、`thinking_delta`、`signature_delta`、`input_json_delta`。
//!   有的中转网关省略 `content_block_start`，按增量类型懒建块，绝不吞字。
//! - 结束时按块下标排序：带签名的 thinking 块、带 data 的 redacted_thinking 块按原顺序进思考载荷；tool_use 进工具调用。

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::error::{LlmError, provider_error_excerpt, truncate_utf16};
use crate::sse::{Delta, Parsed, ToolCall, parse_args, random_id};
use crate::usage::UsageAcc;

#[derive(Debug, Default)]
struct Block {
    kind: String,
    id: String,
    name: String,
    json: String,
    thinking: String,
    signature: String,
    data: String,
}

/// 攒一次 anthropic 流式响应。
#[derive(Debug, Default)]
pub struct AnthropicStream {
    text: String,
    reasoning: String,
    blocks: BTreeMap<u64, Block>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

impl AnthropicStream {
    /// 处理一条事件。坏 JSON 跳过；`error` 事件返回错误。
    pub fn feed_event(&mut self, event: &str, data: &str, usage: &mut UsageAcc, on_delta: &mut (dyn FnMut(Delta) + Send)) -> Result<(), LlmError> {
        if data.is_empty() {
            return Ok(());
        }
        let Ok(j) = serde_json::from_str::<Value>(data) else { return Ok(()) };
        let t = if event.is_empty() { j.get("type").and_then(Value::as_str).unwrap_or("") } else { event };
        match t {
            "error" => {
                let msg = j.pointer("/error/message").and_then(Value::as_str).unwrap_or(data);
                Err(LlmError::Decode(format!("LLM 流错误：{}", truncate_utf16(&provider_error_excerpt(msg), 300))))
            }
            "message_start" => {
                if let Some(u) = j.pointer("/message/usage").or_else(|| j.get("usage")) {
                    usage.record_anthropic(u);
                }
                Ok(())
            }
            "message_delta" => {
                if let Some(u) = j.get("usage") {
                    usage.record_anthropic(u);
                }
                Ok(())
            }
            "content_block_start" => {
                let b = j.get("content_block").cloned().unwrap_or(Value::Null);
                let idx = j.get("index").and_then(Value::as_u64).unwrap_or(self.blocks.len() as u64);
                let kind = s(&b, "type");
                let text = s(&b, "text");
                let thinking = s(&b, "thinking");
                if kind == "text" && !text.is_empty() {
                    self.text.push_str(&text);
                    on_delta(Delta::Text(text));
                } else if kind == "thinking" && !thinking.is_empty() {
                    self.reasoning.push_str(&thinking);
                    on_delta(Delta::Reasoning(thinking.clone()));
                }
                self.blocks.insert(
                    idx,
                    Block { kind, id: s(&b, "id"), name: s(&b, "name"), json: String::new(), thinking, signature: s(&b, "signature"), data: s(&b, "data") },
                );
                Ok(())
            }
            "content_block_delta" => {
                let idx = j.get("index").and_then(Value::as_u64).unwrap_or(0);
                let d = j.get("delta").cloned().unwrap_or(Value::Null);
                let dt = s(&d, "type");
                let rec = self.blocks.entry(idx).or_insert_with(|| Block {
                    kind: match dt.as_str() {
                        "thinking_delta" | "signature_delta" => "thinking",
                        "input_json_delta" => "tool_use",
                        _ => "text",
                    }
                    .to_string(),
                    id: s(&d, "id"),
                    name: s(&d, "name"),
                    ..Default::default()
                });
                if dt == "text_delta" || (dt.is_empty() && d.get("text").is_some_and(Value::is_string)) {
                    let piece = s(&d, "text");
                    if !piece.is_empty() {
                        self.text.push_str(&piece);
                        on_delta(Delta::Text(piece));
                    }
                } else if dt == "input_json_delta" {
                    if rec.kind.is_empty() {
                        rec.kind = "tool_use".into();
                    }
                    rec.json.push_str(&s(&d, "partial_json"));
                } else if dt == "thinking_delta" {
                    if rec.kind.is_empty() {
                        rec.kind = "thinking".into();
                    }
                    let piece = s(&d, "thinking");
                    rec.thinking.push_str(&piece);
                    if !piece.is_empty() {
                        self.reasoning.push_str(&piece);
                        on_delta(Delta::Reasoning(piece));
                    }
                } else if dt == "signature_delta" {
                    if rec.kind.is_empty() {
                        rec.kind = "thinking".into();
                    }
                    rec.signature.push_str(&s(&d, "signature"));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// 流结束：按块下标整理思考载荷和工具调用。
    pub fn finish(self) -> Parsed {
        let mut tool_calls = Vec::new();
        let mut blocks = Vec::new();
        for rec in self.blocks.into_values() {
            match rec.kind.as_str() {
                "thinking" if !rec.signature.is_empty() => {
                    blocks.push(json!({"type": "thinking", "thinking": rec.thinking, "signature": rec.signature}));
                }
                "redacted_thinking" if !rec.data.is_empty() => blocks.push(json!({"type": "redacted_thinking", "data": rec.data})),
                "tool_use" => tool_calls.push(ToolCall {
                    id: if rec.id.is_empty() { random_id("toolu_") } else { rec.id },
                    name: rec.name,
                    args: parse_args(&rec.json),
                }),
                _ => {}
            }
        }
        Parsed { text: self.text, reasoning: self.reasoning, tool_calls, thinking: thinking_payload(blocks) }
    }
}

fn thinking_payload(blocks: Vec<Value>) -> Option<Value> {
    (!blocks.is_empty()).then(|| json!({"protocol": "anthropic", "blocks": blocks}))
}

/// 非流式响应（`stream: false`）→ 与流式同一个形状。
pub fn parse_anthropic_message(body: &str, usage: &mut UsageAcc, on_delta: &mut (dyn FnMut(Delta) + Send)) -> Result<Parsed, LlmError> {
    let j: Value = serde_json::from_str(body).map_err(|e| LlmError::Decode(format!("返回的不是 JSON：{e}")))?;
    if let Some(u) = j.get("usage") {
        usage.record_anthropic(u);
    }
    let mut out = Parsed::default();
    let mut blocks = Vec::new();
    for b in j.get("content").and_then(Value::as_array).into_iter().flatten() {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                let t = s(b, "text");
                if !t.is_empty() {
                    out.text.push_str(&t);
                    on_delta(Delta::Text(t));
                }
            }
            Some("thinking") => {
                let t = s(b, "thinking");
                if !t.is_empty() {
                    out.reasoning.push_str(&t);
                    on_delta(Delta::Reasoning(t.clone()));
                }
                let sig = s(b, "signature");
                if !sig.is_empty() {
                    blocks.push(json!({"type": "thinking", "thinking": t, "signature": sig}));
                }
            }
            Some("redacted_thinking") => {
                let d = s(b, "data");
                if !d.is_empty() {
                    blocks.push(json!({"type": "redacted_thinking", "data": d}));
                }
            }
            Some("tool_use") => out.tool_calls.push(ToolCall {
                id: b.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| random_id("toolu_")),
                name: s(b, "name"),
                args: b.get("input").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!({})),
            }),
            _ => {}
        }
    }
    out.thinking = thinking_payload(blocks);
    Ok(out)
}
