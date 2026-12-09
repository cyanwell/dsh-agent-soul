//! Gemini generateContent 请求体组装（移植电脑端 2.5.0 `client.mjs` 的 `toGeminiRequest`）。
//!
//! - system → 顶层 `systemInstruction`；assistant → `model`；工具结果 → user 里的 `functionResponse`
//!   （名字按工具调用 id 找回来，内容能解析成 JSON 对象就用对象，否则包成 `{result: …}`）；图片 → `inlineData` / `fileData`。
//! - 相邻同角色合并；一条内容都没有时补一条「（会话开始）」。包尾作为最后一条 user 接在正文后（并进前一个 user 回合）。
//! - 思考：off → `thinkingConfig: {thinkingBudget: 0}`；其余挡位 → `{thinkingBudget, includeThoughts: true}`，
//!   预算 low 1024 / medium 4096 / high 10240 / max 20480。
//! - 轮内思考回填：挡位不是 off、assistant 消息的 `__thinking` 是 gemini 载荷时，
//!   `thoughtParts` 按原顺序回填成 `{thought: true, text?, thoughtSignature?}`，放在这条消息最前面；
//!   `callSignatures`（工具调用 id → 签名）回填到对应 `functionCall` 部件的 `thoughtSignature`。`__thinking` 绝不外发。

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::body::{ChatRequest, Image, TailMeta, TailMode, WireBody, canonicalize_tools, normalize_image};
use crate::body_anthropic::{call_args, system_text};
use crate::profile::Profile;

/// gemini 的思考预算（电脑端 `GEMINI_THINKING_BUDGETS`）；不认识的挡位返回 None（不发 thinkingConfig）。
pub fn gemini_thinking_budget(effort: &str) -> Option<u32> {
    match effort {
        "off" => Some(0),
        "minimal" => Some(512),
        "low" => Some(1024),
        "medium" => Some(4096),
        "high" => Some(10240),
        "max" => Some(20480),
        "xhigh" => Some(24576),
        _ => None,
    }
}

fn push(contents: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
    if parts.is_empty() {
        return;
    }
    if let Some(last) = contents.last_mut()
        && last["role"] == role
        && let Some(arr) = last["parts"].as_array_mut()
    {
        arr.extend(parts);
        return;
    }
    contents.push(json!({"role": role, "parts": parts}));
}

/// 组装 gemini 请求体。`effort` 是这次实际用的挡位（端点拒收过 `thinkingBudget: 0` 时，off 已被换成空串）。
pub fn build_gemini_body(req: &ChatRequest, prof: &Profile, effort: &str) -> WireBody {
    let mut sys_parts: Vec<String> = Vec::new();
    let mut contents: Vec<Value> = Vec::new();
    let mut call_names: HashMap<String, String> = HashMap::new();
    let mut messages = req.messages.clone();
    if let Some(t) = req.tail.as_deref() {
        messages.push(json!({"role": "user", "content": t}));
    }

    for m in &messages {
        let Some(m) = m.as_object() else { continue };
        let role = m.get("role").and_then(Value::as_str).unwrap_or("");
        if role == "system" {
            let s = system_text(m);
            if !s.is_empty() {
                sys_parts.push(s);
            }
            continue;
        }
        if role == "assistant" {
            let mut parts: Vec<Value> = Vec::new();
            let think = m.get("__thinking").filter(|t| effort != "off" && t.get("protocol").and_then(Value::as_str) == Some("gemini"));
            for tp in think.and_then(|t| t.get("thoughtParts")).and_then(Value::as_array).into_iter().flatten() {
                if !tp.is_object() {
                    continue;
                }
                let mut part = Map::new();
                part.insert("thought".into(), json!(true));
                if let Some(t) = tp.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    part.insert("text".into(), json!(t));
                }
                if let Some(sig) = tp.get("thoughtSignature").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    part.insert("thoughtSignature".into(), json!(sig));
                }
                if part.len() > 1 {
                    parts.push(Value::Object(part));
                }
            }
            if let Some(t) = m.get("content").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                parts.push(json!({"text": t}));
            }
            let call_sigs = think.and_then(|t| t.get("callSignatures")).and_then(Value::as_object);
            for c in m.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
                let f = c.get("function").cloned().unwrap_or(Value::Null);
                let name = f.get("name").and_then(Value::as_str).unwrap_or("");
                let id = c.get("id").and_then(Value::as_str).unwrap_or("");
                if !id.is_empty() && !name.is_empty() {
                    call_names.insert(id.to_string(), name.to_string());
                }
                let mut part = Map::new();
                part.insert("functionCall".into(), json!({"name": name, "args": call_args(&f)}));
                if !id.is_empty()
                    && let Some(sig) = call_sigs.and_then(|s| s.get(id)).and_then(Value::as_str).filter(|s| !s.is_empty())
                {
                    part.insert("thoughtSignature".into(), json!(sig));
                }
                parts.push(Value::Object(part));
            }
            push(&mut contents, "model", parts);
            continue;
        }
        if role == "tool" {
            let id = m.get("tool_call_id").and_then(Value::as_str).unwrap_or("");
            let name = m
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| call_names.get(id).cloned())
                .unwrap_or_else(|| "tool_result".into());
            let response = match m.get("content") {
                Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
                    Ok(v @ Value::Object(_)) => v,
                    Ok(v) => json!({"result": v}),
                    Err(_) => json!({"result": s}),
                },
                Some(v @ Value::Object(_)) => v.clone(),
                Some(v) => json!({"result": v}),
                None => json!({"result": Value::Null}),
            };
            push(&mut contents, "user", vec![json!({"functionResponse": {"name": name, "response": response}})]);
            continue;
        }
        match m.get("content") {
            Some(Value::Array(blocks)) => {
                let mut parts = Vec::new();
                for b in blocks {
                    let Some(b) = b.as_object() else { continue };
                    match b.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(t) = b.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                                parts.push(json!({"text": t}));
                            }
                        }
                        Some("image") | Some("image_url") => match normalize_image(b) {
                            Some(Image::Data { media, data }) => parts.push(json!({"inlineData": {"mimeType": media, "data": data}})),
                            Some(Image::Url(url)) => parts.push(json!({"fileData": {"fileUri": url}})),
                            None => {}
                        },
                        _ => {}
                    }
                }
                push(&mut contents, "user", parts);
            }
            Some(Value::String(t)) if !t.is_empty() => push(&mut contents, "user", vec![json!({"text": t})]),
            _ => {}
        }
    }

    if contents.is_empty() {
        contents.push(json!({"role": "user", "parts": [{"text": "（会话开始）"}]}));
    }
    let tail = req.tail.as_ref().map(|_| {
        let wire_index = contents.len() - 1;
        let n = contents[wire_index]["parts"].as_array().map(Vec::len).unwrap_or(1);
        TailMeta { wire_index, mode: if n > 1 { TailMode::MergedPart { part_index: n - 1 } } else { TailMode::Message } }
    });

    let mut gen_cfg = Map::new();
    gen_cfg.insert("maxOutputTokens".into(), json!(prof.max_tokens));
    gen_cfg.insert("temperature".into(), json!(prof.temperature));
    if let Some(budget) = gemini_thinking_budget(effort) {
        let cfg = if effort == "off" { json!({"thinkingBudget": 0}) } else { json!({"thinkingBudget": budget, "includeThoughts": true}) };
        gen_cfg.insert("thinkingConfig".into(), cfg);
    }
    let mut body = Map::new();
    body.insert("contents".into(), Value::Array(contents));
    body.insert("generationConfig".into(), Value::Object(gen_cfg));
    if !sys_parts.is_empty() {
        body.insert("systemInstruction".into(), json!({"parts": [{"text": sys_parts.join("\n\n")}]}));
    }
    let mut decls = Vec::new();
    for t in canonicalize_tools(&req.tools) {
        let f = t.get("function").unwrap_or(&t);
        let Some(name) = f.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) else { continue };
        let params = f
            .get("parameters")
            .or_else(|| f.get("input_schema"))
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        decls.push(json!({"name": name, "description": f.get("description").and_then(Value::as_str).unwrap_or(""), "parameters": params}));
    }
    if !decls.is_empty() {
        body.insert("tools".into(), json!([{"functionDeclarations": decls}]));
    }
    WireBody { body: Value::Object(body), tail }
}

/// 去掉 `generationConfig.thinkingConfig`；去掉了返回 true。
pub(crate) fn strip_thinking_config(body: &mut Value) -> bool {
    body.get_mut("generationConfig").and_then(Value::as_object_mut).and_then(|g| g.remove("thinkingConfig")).is_some()
}

/// 模型名放进路径前按 `encodeURIComponent` 编码。
pub(crate) fn encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_and_encoding() {
        assert_eq!(["off", "low", "medium", "high", "max"].map(gemini_thinking_budget), [Some(0), Some(1024), Some(4096), Some(10240), Some(20480)]);
        assert_eq!(gemini_thinking_budget(""), None);
        assert_eq!(encode_path_segment("gemini-2.5-flash"), "gemini-2.5-flash");
        assert_eq!(encode_path_segment("a/b c"), "a%2Fb%20c");
    }
}
