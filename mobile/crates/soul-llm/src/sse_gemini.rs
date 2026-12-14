//! Gemini 响应解析（移植电脑端 2.5.0 `#chatGemini` 的 `consumeCandidate` 和读流部分）。
//!
//! - 流式走 `streamGenerateContent?alt=sse`，每条 `data:` 是一个完整的 GenerateContentResponse；带 `error` 直接报错。
//! - `usageMetadata` 记用量；只看第一个候选的 `content.parts`：
//!   - `thought: true` 的部件是思考：文字进 reasoning；同时攒成 `thoughtParts`（签名到了就收口，没签名的后续文字接在同一段上）；
//!   - 普通 `text` 进正文；`functionCall` 变成工具调用（gemini 不给 id，补 `gcall_` 开头的随机 id），
//!     带 `thoughtSignature` 的记进 `callSignatures`（按补的 id）；
//!   - 别的部件只带签名时，签名补到最后一段还没签名的思考上，或者单独成一段。
//! - 收到过任何签名才给思考载荷 `{"protocol":"gemini","thoughtParts":[…],"callSignatures":{…}}`。

use serde_json::{Map, Value, json};

use crate::error::{LlmError, provider_error_excerpt, truncate_utf16};
use crate::sse::{Delta, Parsed, ToolCall, random_id};
use crate::usage::UsageAcc;

/// 攒一次 gemini 回复（流式和非流式共用）。
#[derive(Debug, Default)]
pub struct GeminiStream {
    text: String,
    reasoning: String,
    tool_calls: Vec<ToolCall>,
    /// 每段 `{thought: true, text, thoughtSignature?}`。
    thought_parts: Vec<Map<String, Value>>,
    call_signatures: Map<String, Value>,
    has_signature: bool,
}

fn last_unsigned(parts: &mut [Map<String, Value>]) -> Option<&mut Map<String, Value>> {
    parts.last_mut().filter(|p| !p.get("thoughtSignature").and_then(Value::as_str).is_some_and(|s| !s.is_empty()))
}

impl GeminiStream {
    /// 处理一个 `data:` 负载。坏 JSON 跳过；带 `error` 返回错误。
    pub fn feed_data(&mut self, data: &str, usage: &mut UsageAcc, on_delta: &mut (dyn FnMut(Delta) + Send)) -> Result<(), LlmError> {
        let Ok(j) = serde_json::from_str::<Value>(data) else { return Ok(()) };
        if let Some(e) = j.get("error").filter(|e| !e.is_null()) {
            let msg = e.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| e.to_string());
            return Err(LlmError::Decode(format!("LLM 流错误：{}", truncate_utf16(&provider_error_excerpt(&msg), 300))));
        }
        self.feed_response(&j, usage, on_delta);
        Ok(())
    }

    /// 处理一个完整的 GenerateContentResponse。
    pub fn feed_response(&mut self, j: &Value, usage: &mut UsageAcc, on_delta: &mut (dyn FnMut(Delta) + Send)) {
        if let Some(u) = j.get("usageMetadata") {
            usage.record(u);
        }
        if let Some(c) = j.pointer("/candidates/0") {
            self.consume_candidate(c, on_delta);
        }
    }

    fn consume_candidate(&mut self, cand: &Value, on_delta: &mut (dyn FnMut(Delta) + Send)) {
        let Some(parts) = cand.pointer("/content/parts").and_then(Value::as_array) else { return };
        for p in parts {
            if !p.is_object() {
                continue;
            }
            let sig = p.get("thoughtSignature").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
            if p.get("thought").and_then(Value::as_bool).unwrap_or(false) {
                let piece = p.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                if !piece.is_empty() {
                    self.reasoning.push_str(&piece);
                    on_delta(Delta::Reasoning(piece.clone()));
                }
                if let Some(last) = last_unsigned(&mut self.thought_parts) {
                    let prev = last.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                    last.insert("text".into(), json!(prev + &piece));
                    if let Some(sig) = sig {
                        last.insert("thoughtSignature".into(), json!(sig));
                        self.has_signature = true;
                    }
                } else if !piece.is_empty() || sig.is_some() {
                    let mut tp = Map::new();
                    tp.insert("thought".into(), json!(true));
                    tp.insert("text".into(), json!(piece));
                    if let Some(sig) = sig {
                        tp.insert("thoughtSignature".into(), json!(sig));
                        self.has_signature = true;
                    }
                    self.thought_parts.push(tp);
                }
                continue;
            }
            if let Some(t) = p.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                self.text.push_str(t);
                on_delta(Delta::Text(t.to_string()));
            }
            if let Some(name) = p.pointer("/functionCall/name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
                let id = random_id("gcall_");
                let args = p.pointer("/functionCall/args").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({}));
                if let Some(sig) = sig {
                    self.call_signatures.insert(id.clone(), json!(sig));
                    self.has_signature = true;
                }
                self.tool_calls.push(ToolCall { id, name: name.to_string(), args });
            } else if let Some(sig) = sig {
                if let Some(last) = last_unsigned(&mut self.thought_parts) {
                    last.insert("thoughtSignature".into(), json!(sig));
                } else {
                    let mut tp = Map::new();
                    tp.insert("thought".into(), json!(true));
                    tp.insert("text".into(), json!(""));
                    tp.insert("thoughtSignature".into(), json!(sig));
                    self.thought_parts.push(tp);
                }
                self.has_signature = true;
            }
        }
    }

    pub fn finish(self) -> Parsed {
        let thinking = self.has_signature.then(|| {
            json!({
                "protocol": "gemini",
                "thoughtParts": self.thought_parts.into_iter().map(Value::Object).collect::<Vec<_>>(),
                "callSignatures": Value::Object(self.call_signatures),
            })
        });
        Parsed { text: self.text, reasoning: self.reasoning, tool_calls: self.tool_calls, thinking }
    }
}

/// 非流式响应（`:generateContent`）。
pub fn parse_gemini_response(body: &str, usage: &mut UsageAcc, on_delta: &mut (dyn FnMut(Delta) + Send)) -> Result<Parsed, LlmError> {
    let j: Value = serde_json::from_str(body).map_err(|e| LlmError::Decode(format!("返回的不是 JSON：{e}")))?;
    let mut acc = GeminiStream::default();
    acc.feed_response(&j, usage, on_delta);
    Ok(acc.finish())
}
