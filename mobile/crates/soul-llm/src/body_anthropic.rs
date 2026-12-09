//! Anthropic Messages 请求体组装（移植电脑端 2.5.0 `client.mjs` 的 `toAnthropicMessages`、`toAnthropicTools`、
//! `markAnthropicBodyEndBreakpoint` 和 `body()`）。
//!
//! - system 不是一条消息，拆到顶层 `system`；相邻同角色消息合并；工具结果变成 user 里的 `tool_result` 块；
//!   第一条不是 user 时补一条「（会话开始）」。
//! - 轮内思考回填：assistant 消息上的 `__thinking` 是 anthropic 载荷、且这次思考没关（挡位不是 off）时，
//!   把带签名的 `thinking` 块和带 `data` 的 `redacted_thinking` 块按原顺序放在这条消息内容的最前面；
//!   没有签名的不回填，不伪造。`__thinking` 本身绝不外发。
//! - 三处 `cache_control: ephemeral` 断点：system、最后一个工具定义、正文末尾（有包尾时打在包尾之前）。
//! - 思考预算：low 2048 / medium 6144 / high 12288 / max 24576；开思考时 temperature 固定 1，
//!   `max_tokens` 不大于预算时抬到「预算 + max(2048, min(4096, max_tokens))」。

use serde_json::{Map, Value, json};

use crate::body::{ChatRequest, Image, TailMeta, TailMode, WireBody, canonicalize_tools, content_as_text, normalize_image};
use crate::profile::Profile;
use crate::sse::random_id;

/// anthropic 的思考预算（电脑端 `ANTHROPIC_THINKING_BUDGETS`；手机端挡位只有 low..max）。
pub fn anthropic_thinking_budget(effort: &str) -> u32 {
    match effort {
        "minimal" => 1024,
        "low" => 2048,
        "medium" => 6144,
        "high" => 12288,
        "max" => 24576,
        "xhigh" => 32768,
        _ => 0,
    }
}

/// system 消息的文字：字符串原样，内容块只取文字块、按换行拼。
pub(crate) fn system_text(m: &Map<String, Value>) -> String {
    match m.get("content") {
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .map(|b| b.get("text").and_then(Value::as_str).unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// 工具调用的参数：字符串按 JSON 解析（解析不了留成 `{"__raw": …}`），本来就是对象的原样用。
pub(crate) fn call_args(f: &Value) -> Value {
    match f.get("arguments") {
        Some(Value::String(s)) if !s.is_empty() => serde_json::from_str(s).unwrap_or_else(|_| json!({"__raw": s})),
        Some(v @ Value::Object(_)) => v.clone(),
        _ => json!({}),
    }
}

/// 把块追加到最后一条同角色消息上，否则新起一条（空块列表不产生消息）。
fn push(out: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last["role"] == role
        && let Some(arr) = last["content"].as_array_mut()
    {
        arr.extend(blocks);
        return;
    }
    out.push(json!({"role": role, "content": blocks}));
}

/// OpenAI 形状的消息 → (system, anthropic 消息)。`include_thinking`：这次思考没关，才回填签名块。
pub fn to_anthropic_messages(messages: &[Value], include_thinking: bool) -> (String, Vec<Value>) {
    let mut sys_parts: Vec<String> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for m in messages {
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
            let mut blocks: Vec<Value> = Vec::new();
            if include_thinking
                && let Some(t) = m.get("__thinking").filter(|t| t.get("protocol").and_then(Value::as_str) == Some("anthropic"))
                && let Some(list) = t.get("blocks").and_then(Value::as_array)
            {
                for b in list {
                    match b.get("type").and_then(Value::as_str) {
                        Some("thinking") => {
                            if let Some(sig) = b.get("signature").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                                let text = b.get("thinking").and_then(Value::as_str).unwrap_or("");
                                blocks.push(json!({"type": "thinking", "thinking": text, "signature": sig}));
                            }
                        }
                        Some("redacted_thinking") => {
                            if let Some(data) = b.get("data").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                                blocks.push(json!({"type": "redacted_thinking", "data": data}));
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Some(t) = m.get("content").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                blocks.push(json!({"type": "text", "text": t}));
            }
            for c in m.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
                let f = c.get("function").cloned().unwrap_or(Value::Null);
                let id = c.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| random_id("toolu_"));
                let name = f.get("name").and_then(Value::as_str).unwrap_or("");
                blocks.push(json!({"type": "tool_use", "id": id, "name": name, "input": call_args(&f)}));
            }
            push(&mut out, "assistant", blocks);
            continue;
        }
        if role == "tool" {
            let id = m.get("tool_call_id").and_then(Value::as_str).unwrap_or("");
            push(&mut out, "user", vec![json!({"type": "tool_result", "tool_use_id": id, "content": content_as_text(m.get("content"))})]);
            continue;
        }
        match m.get("content") {
            Some(Value::Array(parts)) => {
                let mut blocks = Vec::new();
                for b in parts {
                    let Some(b) = b.as_object() else { continue };
                    match b.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(t) = b.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                                blocks.push(json!({"type": "text", "text": t}));
                            }
                        }
                        Some("image") | Some("image_url") => match normalize_image(b) {
                            Some(Image::Data { media, data }) => {
                                blocks.push(json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}}));
                            }
                            Some(Image::Url(url)) => blocks.push(json!({"type": "image", "source": {"type": "url", "url": url}})),
                            None => {}
                        },
                        _ => {}
                    }
                }
                push(&mut out, "user", blocks);
            }
            Some(Value::String(t)) if !t.is_empty() => push(&mut out, "user", vec![json!({"type": "text", "text": t})]),
            _ => {}
        }
    }
    if out.first().is_some_and(|m| m["role"] != "user") {
        out.insert(0, json!({"role": "user", "content": [{"type": "text", "text": "（会话开始）"}]}));
    }
    (sys_parts.join("\n\n"), out)
}

/// OpenAI 形状的工具 → anthropic 的 `{name, description, input_schema}`。
pub fn to_anthropic_tools(tools: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for t in tools {
        let f = t.get("function").unwrap_or(t);
        let Some(name) = f.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) else { continue };
        let schema = f
            .get("parameters")
            .or_else(|| f.get("input_schema"))
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
        out.push(json!({
            "name": name,
            "description": f.get("description").and_then(Value::as_str).unwrap_or(""),
            "input_schema": schema,
        }));
    }
    out
}

fn is_thinking_block(b: &Value) -> bool {
    matches!(b.get("type").and_then(Value::as_str), Some("thinking") | Some("redacted_thinking"))
}

fn mark_ephemeral(b: &mut Value) {
    if let Some(o) = b.as_object_mut() {
        o.insert("cache_control".into(), json!({"type": "ephemeral"}));
    }
}

/// 有包尾时的断点 3：打在包尾块之前最后一个非 thinking 块上（正文末尾），绝不落在包尾里。
fn mark_body_end_breakpoint(msgs: &mut [Value]) {
    let n = msgs.len();
    for mi in (0..n).rev() {
        let Some(content) = msgs[mi].get_mut("content").and_then(Value::as_array_mut) else { continue };
        let len = content.len() as isize;
        let start = if mi == n - 1 { len - 2 } else { len - 1 };
        let mut bi = start;
        while bi >= 0 {
            let blk = &mut content[bi as usize];
            if blk.is_object() && !is_thinking_block(blk) {
                mark_ephemeral(blk);
                return;
            }
            bi -= 1;
        }
    }
}

/// 组装 anthropic 请求体。`cache`：打 `cache_control` 断点（报错点名 cache_control 时关掉重发）。
pub fn build_anthropic_body(req: &ChatRequest, prof: &Profile, stream: bool, cache: bool) -> WireBody {
    let eff = prof.reasoning_effort;
    let mut messages = req.messages.clone();
    if let Some(t) = req.tail.as_deref() {
        messages.push(json!({"role": "user", "content": t}));
    }
    let (system, mut msgs) = to_anthropic_messages(&messages, eff != "off");

    if cache && req.tail.is_some() {
        mark_body_end_breakpoint(&mut msgs);
    } else if cache && msgs.len() >= 2 {
        let n = msgs.len();
        if let Some(content) = msgs[n - 2].get_mut("content").and_then(Value::as_array_mut)
            && let Some(blk) = content.iter_mut().rev().find(|b| b.is_object() && !is_thinking_block(b))
        {
            mark_ephemeral(blk);
        }
    }

    let budget = if eff.is_empty() || eff == "off" { 0 } else { anthropic_thinking_budget(eff) };
    let mut max_tokens = if prof.max_tokens == 0 { 4096 } else { prof.max_tokens };
    if budget > 0 && max_tokens <= budget {
        max_tokens = budget + max_tokens.clamp(2048, 4096);
    }

    let tail = if req.tail.is_some() && !msgs.is_empty() {
        let wire_index = msgs.len() - 1;
        let len = msgs[wire_index]["content"].as_array().map(Vec::len).unwrap_or(1);
        Some(TailMeta {
            wire_index,
            mode: if len > 1 { TailMode::MergedPart { part_index: len - 1 } } else { TailMode::Message },
        })
    } else {
        None
    };

    let mut body = Map::new();
    body.insert("model".into(), json!(prof.model));
    body.insert("max_tokens".into(), json!(max_tokens));
    if budget > 0 {
        body.insert("temperature".into(), json!(1));
    } else {
        body.insert("temperature".into(), json!(prof.temperature));
    }
    body.insert("messages".into(), Value::Array(msgs));
    body.insert("stream".into(), json!(stream));
    if budget > 0 {
        body.insert("thinking".into(), json!({"type": "enabled", "budget_tokens": budget}));
    }
    if !system.is_empty() {
        let sys = if cache { json!([{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}]) } else { json!(system) };
        body.insert("system".into(), sys);
    }
    let mut tools = to_anthropic_tools(&canonicalize_tools(&req.tools));
    if !tools.is_empty() {
        if cache && let Some(last) = tools.last_mut() {
            mark_ephemeral(last);
        }
        body.insert("tools".into(), Value::Array(tools));
        body.insert("tool_choice".into(), json!({"type": "auto"}));
    }
    WireBody { body: Value::Object(body), tail }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_and_max_tokens() {
        assert_eq!(
            ["low", "medium", "high", "max"].map(anthropic_thinking_budget),
            [2048, 6144, 12288, 24576],
            "同电脑端 ANTHROPIC_THINKING_BUDGETS"
        );
        assert_eq!(anthropic_thinking_budget("off"), 0);
    }

    #[test]
    fn unsigned_thinking_is_not_replayed() {
        let msgs = vec![
            json!({"role": "assistant", "content": "", "__thinking": {"protocol": "anthropic", "blocks": [
                {"type": "thinking", "thinking": "无签名"},
                {"type": "thinking", "thinking": "有签名", "signature": "sig-1"},
                {"type": "redacted_thinking", "data": ""},
                {"type": "redacted_thinking", "data": "R"}
            ]}, "tool_calls": [{"id": "t1", "type": "function", "function": {"name": "f", "arguments": "{\"a\":1}"}}]}),
        ];
        let (_, out) = to_anthropic_messages(&msgs, true);
        assert_eq!(out[0]["content"][0]["text"], "（会话开始）");
        let blocks = out[1]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0], json!({"type": "thinking", "thinking": "有签名", "signature": "sig-1"}));
        assert_eq!(blocks[1], json!({"type": "redacted_thinking", "data": "R"}));
        assert_eq!(blocks[2]["input"], json!({"a": 1}));
        let (_, off) = to_anthropic_messages(&msgs, false);
        assert_eq!(off[1]["content"].as_array().unwrap().len(), 1, "关思考时不回填");
        assert!(!serde_json::to_string(&out).unwrap().contains("__thinking"));
    }
}
