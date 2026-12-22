//! 帧 → 消息（移植仓库 `context-manager.mjs` 的 `framesToDialogWithMeta`、`selectActiveWindowFrames`、
//! `capGiantToolResultFrame`、`estimateMessageTokens`、`computePrefixFingerprint` 等）。
//!
//! 只做纯内存投影，绝不改写磁盘上的帧。长度一律按 UTF-16 计（同 JS 的 `.length`）。

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::runtime_tail::utf16_len;
use crate::session::Frame;

pub const STICKY_MAX_TOOL_CHARS: usize = 32_000;
pub const STICKY_HEAD_CHARS: usize = 16_000;
pub const STICKY_TAIL_CHARS: usize = 8_000;

/// 粗略 token 估算：UTF-16 长度 / 2.2，向上取整（仓库 `estimateTokens`）。
pub fn estimate_tokens(text: &str) -> u64 {
    (utf16_len(text) as f64 / 2.2).ceil() as u64
}

/// 一条消息的 token 估算（仓库 `estimateMessageTokens`：图片按 512 字计，每条另加 4）。
pub fn estimate_message_tokens(msg: &Value) -> u64 {
    let mut chars = 0usize;
    match msg.get("content") {
        Some(Value::String(s)) => chars += utf16_len(s),
        Some(Value::Array(parts)) => {
            for p in parts {
                match p.get("type").and_then(Value::as_str) {
                    Some("text") => chars += p.get("text").and_then(Value::as_str).map(utf16_len).unwrap_or(0),
                    Some("image") | Some("image_url") => chars += 512,
                    _ => {}
                }
            }
        }
        _ => {}
    }
    if let Some(Value::Array(calls)) = msg.get("tool_calls") {
        for tc in calls {
            let f = tc.get("function");
            chars += f.and_then(|f| f.get("name")).and_then(Value::as_str).map(utf16_len).unwrap_or(0);
            chars += f.and_then(|f| f.get("arguments")).and_then(Value::as_str).map(utf16_len).unwrap_or(0);
        }
    }
    // 轮内回传的思考也要发出去，一样占预算
    chars += msg.get("reasoning_content").and_then(Value::as_str).map(utf16_len).unwrap_or(0);
    (chars as f64 / 2.2).ceil() as u64 + 4
}

pub fn estimate_context_tokens(msgs: &[Value]) -> u64 {
    msgs.iter().map(estimate_message_tokens).sum()
}

/// 规范 JSON：对象的键按 UTF-16 码元字典序（同 JS 的 `Object.keys().sort()`），紧凑输出（同 `JSON.stringify`）。
pub fn canonical_json(v: &Value) -> String {
    fn write(v: &Value, out: &mut String) {
        match v {
            Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
                out.push('{');
                for (i, k) in keys.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::to_string(k).expect("字符串一定能序列化"));
                    out.push(':');
                    write(&m[k.as_str()], out);
                }
                out.push('}');
            }
            Value::Array(a) => {
                out.push('[');
                for (i, x) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(x, out);
                }
                out.push(']');
            }
            other => out.push_str(&serde_json::to_string(other).expect("标量一定能序列化")),
        }
    }
    let mut s = String::new();
    write(v, &mut s);
    s
}

pub fn sha256_hex(s: &str) -> String {
    let d = Sha256::digest(s.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_dialog(kind: &str) -> bool {
    matches!(kind, "user" | "assistant" | "tool_call" | "tool_result" | "system" | "summary")
}

/// 活跃窗口（仓库 `selectActiveWindowFrames`）：去掉会话头；有压缩检查点（不是续接帧的 summary）时从它开始。
pub fn select_active_window(frames: &[Frame]) -> Vec<Frame> {
    let list: Vec<&Frame> = frames.iter().filter(|f| f.kind != "session").collect();
    let last_summary = list.iter().rposition(|f| f.kind == "summary" && f.sub_kind() != Some("dejavu-continuity"));
    let Some(ci) = last_summary else {
        return list.into_iter().filter(|f| is_dialog(&f.kind)).cloned().collect();
    };
    let checkpoint = list[ci];
    let mut after: Vec<Frame> = match checkpoint.fields.get("coveredToSeq").and_then(Value::as_f64) {
        Some(covered) => list
            .iter()
            .enumerate()
            .filter(|(i, f)| *i != ci && f.kind != "summary" && (f.seq as f64) > covered && is_dialog(&f.kind))
            .map(|(_, f)| (*f).clone())
            .collect(),
        None => list[ci + 1..].iter().filter(|f| is_dialog(&f.kind)).map(|f| (*f).clone()).collect(),
    };
    while after.first().map(|f| f.kind == "tool_result").unwrap_or(false) {
        after.remove(0);
    }
    let mut out = vec![checkpoint.clone()];
    out.extend(after);
    out
}

/// 尾读截断以后（S-03），开头可能留下「调用在尾读范围外」的工具结果：去掉没有对应 tool_call 的 tool_result
/// （协议要求工具结果前面有调用）。没有 `callId` 的照旧留着。
pub fn drop_orphan_tool_results(frames: &mut Vec<Frame>) {
    let mut calls: std::collections::HashSet<String> = std::collections::HashSet::new();
    frames.retain(|f| match f.kind.as_str() {
        "tool_call" => {
            if let Some(id) = f.str_field("callId") {
                calls.insert(id.to_string());
            }
            true
        }
        "tool_result" => f.str_field("callId").is_none_or(|id| calls.contains(id)),
        _ => true,
    });
}

fn utf16_slice(s: &str, from: usize, to: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    String::from_utf16_lossy(&units[from.min(units.len())..to.min(units.len())])
}

/// 超巨型工具结果的确定性门牌截断（仓库 `capGiantToolResultFrame`，默认参数）。
pub fn cap_giant_tool_result(frame: &Frame, session_id: &str) -> Frame {
    if frame.kind != "tool_result" {
        return frame.clone();
    }
    let raw = content_string(frame.fields.get("content"));
    let len = utf16_len(&raw);
    if len <= STICKY_MAX_TOOL_CHARS || len <= STICKY_HEAD_CHARS + STICKY_TAIL_CHARS + 96 {
        return frame.clone();
    }
    let ptr = format!("v4log:{session_id}#seq={}", frame.seq);
    let omitted = len - STICKY_HEAD_CHARS - STICKY_TAIL_CHARS;
    let capped = [
        utf16_slice(&raw, 0, STICKY_HEAD_CHARS),
        String::new(),
        format!("[... 超巨型工具输出已做确定性门牌截断（原文 {len} 字符，省略中间 {omitted} 字符）· 门牌 {ptr} ...]"),
        format!("> 原文 100% 保留在磁盘会话帧中，如需精确回取请调用 soul_frame / soul_query 读取 {ptr}"),
        String::new(),
        utf16_slice(&raw, len - STICKY_TAIL_CHARS, len),
    ]
    .join("\n");
    let mut f = frame.clone();
    f.fields.insert("content".into(), Value::String(capped));
    f
}

/// 帧里 `content` 的字符串形式（同 `String(f.content ?? '')`）。
pub fn content_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn join_nonempty(parts: &[&str], sep: &str) -> String {
    parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(sep)
}

/// 合并相邻的 user 消息，绝不产生连续两条 user（仓库 `pushMergedUserMessage`）。
pub fn push_merged_user(msgs: &mut Vec<Value>, text: &str, images: Option<Vec<Value>>) {
    let imgs = images.filter(|v| !v.is_empty());
    if let Some(prev) = msgs.last_mut().filter(|m| m["role"] == "user") {
        let content = prev["content"].take();
        prev["content"] = match (content, imgs) {
            (Value::Array(mut blocks), imgs) => {
                if !text.is_empty() {
                    match blocks.iter().position(|b| b["type"] == "text") {
                        Some(i) => {
                            let old = blocks[i]["text"].as_str().unwrap_or("").to_string();
                            blocks[i]["text"] = Value::String(join_nonempty(&[&old, text], "\n\n"));
                        }
                        None => blocks.insert(0, json!({"type": "text", "text": text})),
                    }
                }
                if let Some(imgs) = imgs {
                    blocks.extend(imgs);
                }
                Value::Array(blocks)
            }
            (old, Some(imgs)) => {
                let combined = join_nonempty(&[old.as_str().unwrap_or(""), text], "\n\n");
                let mut blocks = vec![json!({"type": "text", "text": combined})];
                blocks.extend(imgs);
                Value::Array(blocks)
            }
            (old, None) => Value::String(join_nonempty(&[old.as_str().unwrap_or(""), text], "\n\n")),
        };
        return;
    }
    match imgs {
        Some(imgs) => {
            let mut blocks = vec![json!({"type": "text", "text": text})];
            blocks.extend(imgs);
            msgs.push(json!({"role": "user", "content": blocks}));
        }
        None => msgs.push(json!({"role": "user", "content": text})),
    }
}

// —— 检查点上下文（电脑端 v3.3.0，`context-manager.mjs` 的 `CHECKPOINT_CONTEXT_TAG`）——
// 检查点摘要不再作为中间的 system 消息发：有的协议不收中间 system，并进开头 system 的又会击穿前缀缓存。
// 改成 user 消息，外包一对标签；紧跟的 user 消息并进来，不出现连续 user。预算裁剪时，带标签的开头一段当检查点保护，不裁。

pub const CHECKPOINT_CONTEXT_TAG: &str = "[CHECKPOINT_CONTEXT]";
pub const CHECKPOINT_CONTEXT_END_TAG: &str = "[/CHECKPOINT_CONTEXT]";

/// 把标签换成全角写法：正文里意外出现的标签不会提前截断边界，用户手打的标签也冒充不了检查点。
fn neutralize_checkpoint_tags(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(CHECKPOINT_CONTEXT_TAG) || text.contains(CHECKPOINT_CONTEXT_END_TAG) {
        std::borrow::Cow::Owned(text.replace(CHECKPOINT_CONTEXT_END_TAG, "［/CHECKPOINT_CONTEXT］").replace(CHECKPOINT_CONTEXT_TAG, "［CHECKPOINT_CONTEXT］"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// 检查点正文包上标签（电脑端 `wrapCheckpointContextText`）。空正文返回空串。
pub fn wrap_checkpoint_context(text: &str) -> String {
    let raw = super::runtime_tail::js_trim(text);
    if raw.is_empty() {
        return String::new();
    }
    format!("{CHECKPOINT_CONTEXT_TAG}\n{}\n{CHECKPOINT_CONTEXT_END_TAG}", neutralize_checkpoint_tags(raw))
}

/// 一条消息的第一段文字（字符串内容，或第一个 text 块）。
fn first_text(m: &Value) -> Option<&str> {
    match &m["content"] {
        Value::String(s) => Some(s),
        Value::Array(blocks) => blocks.iter().find(|b| b["type"] == "text").and_then(|b| b["text"].as_str()),
        _ => None,
    }
}

/// 改写一条消息的第一段文字。
fn set_first_text(m: &mut Value, text: String) {
    match &mut m["content"] {
        Value::Array(blocks) => {
            if let Some(b) = blocks.iter_mut().find(|b| b["type"] == "text") {
                b["text"] = Value::String(text);
            }
        }
        c => *c = Value::String(text),
    }
}

/// 历史开头的检查点（第一条是 user、以标签开头）拆出来：返回（检查点块，其余消息）。
/// 检查点后面并进来的 user 正文留在其余消息里；拆完正文为空、也没有图的，那条消息整条去掉。
pub fn split_leading_checkpoint(history: &[Value]) -> (Option<String>, Vec<Value>) {
    let Some(first) = history.first().filter(|m| m["role"] == "user") else { return (None, history.to_vec()) };
    let Some(text) = first_text(first).filter(|t| t.starts_with(CHECKPOINT_CONTEXT_TAG)) else { return (None, history.to_vec()) };
    let Some(end) = text.find(CHECKPOINT_CONTEXT_END_TAG) else { return (None, history.to_vec()) };
    let cut = end + CHECKPOINT_CONTEXT_END_TAG.len();
    let block = text[..cut].to_string();
    let rest_text = text[cut..].trim_start_matches(['\n', '\r', ' ']).to_string();
    let has_other_blocks = matches!(&first["content"], Value::Array(b) if b.iter().any(|x| x["type"] != "text"));
    let mut out = Vec::with_capacity(history.len());
    if !rest_text.is_empty() || has_other_blocks {
        let mut m = first.clone();
        set_first_text(&mut m, rest_text);
        out.push(m);
    }
    out.extend(history[1..].iter().cloned());
    (Some(block), out)
}

/// 把检查点块放回历史开头：第一条是 user 就并进去，否则单独一条 user。
pub fn with_leading_checkpoint(block: Option<&str>, mut rest: Vec<Value>) -> Vec<Value> {
    let Some(block) = block.filter(|b| !b.is_empty()) else { return rest };
    match rest.first_mut().filter(|m| m["role"] == "user") {
        Some(m) => {
            let old = first_text(m).unwrap_or("").to_string();
            if matches!(&m["content"], Value::Array(b) if !b.iter().any(|x| x["type"] == "text")) {
                if let Value::Array(b) = &mut m["content"] {
                    b.insert(0, json!({"type": "text", "text": block}));
                }
            } else {
                set_first_text(m, join_nonempty(&[block, &old], "\n\n"));
            }
        }
        None => rest.insert(0, json!({"role": "user", "content": block})),
    }
    rest
}

/// 续接帧的文字拼到前面那条 user 消息的开头（仓库 `prependToLastOrPushUser`），永远不变成 system。
pub fn prepend_to_last_or_push_user(msgs: &mut Vec<Value>, text: &str) {
    let txt = super::runtime_tail::js_trim(text);
    if txt.is_empty() {
        return;
    }
    if let Some(prev) = msgs.last_mut().filter(|m| m["role"] == "user") {
        let content = prev["content"].take();
        prev["content"] = match content {
            Value::Array(mut blocks) => {
                match blocks.iter().position(|b| b["type"] == "text") {
                    Some(i) => {
                        let old = blocks[i]["text"].as_str().unwrap_or("").to_string();
                        blocks[i]["text"] = Value::String(join_nonempty(&[txt, &old], "\n\n"));
                    }
                    None => blocks.insert(0, json!({"type": "text", "text": txt})),
                }
                Value::Array(blocks)
            }
            old => Value::String(join_nonempty(&[txt, old.as_str().unwrap_or("")], "\n\n")),
        };
        return;
    }
    push_merged_user(msgs, txt, None);
}

/// 这张图能不能重放（有 `data` / `url` / `image_url`）。尾读的占位图没有这些，所以不算（见 `SessionStore::read_frames`）。
pub fn has_image_payload(im: &Value) -> bool {
    ["data", "url", "image_url"].iter().any(|k| match im.get(*k) {
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Null) | None => false,
        Some(_) => true,
    })
}

fn restore_images(images: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for im in images {
        if !im.is_object() {
            continue;
        }
        if im["type"] == "image_url" && im.get("image_url").map(|u| !u.is_null()).unwrap_or(false) {
            out.push(json!({"type": "image_url", "image_url": im["image_url"]}));
        } else if let Some(data) = im.get("data").filter(|d| d.as_str().map(|s| !s.is_empty()).unwrap_or(false)) {
            let media = im.get("mediaType").or_else(|| im.get("media_type")).and_then(Value::as_str).unwrap_or("image/png");
            out.push(json!({"type": "image", "mediaType": media, "data": data}));
        } else if let Some(url) = im.get("url").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            out.push(json!({"type": "image_url", "image_url": {"url": url}}));
        }
    }
    out
}

/// 帧序列 → 正文消息，并定位锚点 user 的下标（仓库 `framesToDialogWithMeta`）。
/// 只重放最新一条带图的 user 帧里的图。
pub fn frames_to_dialog(frames: &[Frame], anchor_user_seq: Option<u64>) -> (Vec<Value>, Option<usize>) {
    frames_to_dialog_with(frames, anchor_user_seq, None)
}

/// 同 [`frames_to_dialog`]，外加轮内思考回传（电脑端 2.5.0 `framesToDialogWithMeta` 的 `turnThinkingMap`）：
/// `thinking` 是「工具调用 id → 那一步的思考载荷」，只来自本回合内存。载荷形如 `{"protocol": …}`：
/// - openai：`{"protocol":"openai","reasoningContent":…}`，补成 assistant 消息的 `reasoning_content`；
/// - anthropic / gemini（期 C）：原样挂在 assistant 消息的 `__thinking` 上，由 soul-llm 按协议回填签名块，绝不外发这个键。
///
/// 已经有的不覆盖。
pub fn frames_to_dialog_with(
    frames: &[Frame],
    anchor_user_seq: Option<u64>,
    thinking: Option<&std::collections::HashMap<String, Value>>,
) -> (Vec<Value>, Option<usize>) {
    let mut msgs: Vec<Value> = Vec::new();
    let mut anchor = None;
    let last_img = frames.iter().rposition(|f| {
        f.kind == "user" && f.fields.get("images").and_then(Value::as_array).map(|a| a.iter().any(has_image_payload)).unwrap_or(false)
    });
    for (idx, f) in frames.iter().enumerate() {
        match f.kind.as_str() {
            "user" => {
                let imgs = if Some(idx) == last_img {
                    f.fields.get("images").and_then(Value::as_array).map(|a| restore_images(a)).filter(|v| !v.is_empty())
                } else {
                    None
                };
                push_merged_user(&mut msgs, &neutralize_checkpoint_tags(f.text()), imgs);
                if anchor_user_seq == Some(f.seq) {
                    anchor = Some(msgs.len() - 1);
                }
            }
            "assistant" => msgs.push(json!({"role": "assistant", "content": f.text()})),
            "summary" => {
                if f.sub_kind() == Some("dejavu-continuity") {
                    prepend_to_last_or_push_user(&mut msgs, f.text());
                } else {
                    // 检查点：user + 标签，紧跟的 user 并进来（电脑端 v3.3.0）
                    let block = wrap_checkpoint_context(f.text());
                    if !block.is_empty() {
                        push_merged_user(&mut msgs, &block, None);
                    }
                }
            }
            "system" => {
                if f.transient() {
                    continue;
                }
                if f.sub_kind() == Some("dejavu-continuity") {
                    prepend_to_last_or_push_user(&mut msgs, f.text());
                } else {
                    msgs.push(json!({"role": "system", "content": f.text()}));
                }
            }
            "tool_call" => {
                let args = f.fields.get("args").cloned().unwrap_or_else(|| Value::Object(Map::new()));
                let args = if args.is_null() { Value::Object(Map::new()) } else { args };
                let tc = json!({
                    "id": f.fields.get("callId").cloned().unwrap_or(Value::Null),
                    "type": "function",
                    "function": {"name": f.fields.get("name").cloned().unwrap_or(Value::Null), "arguments": canonical_json(&args)},
                });
                match msgs.last_mut() {
                    Some(prev)
                        if prev["role"] == "assistant"
                            && prev.get("tool_calls").map(Value::is_array).unwrap_or(false)
                            && prev["content"].as_str().map(str::is_empty).unwrap_or(true) =>
                    {
                        prev["tool_calls"].as_array_mut().expect("刚检查过是数组").push(tc);
                    }
                    _ => msgs.push(json!({"role": "assistant", "content": "", "tool_calls": [tc]})),
                }
                if let (Some(map), Some(id)) = (thinking, f.str_field("callId"))
                    && let Some(p) = map.get(id)
                    && let Some(last) = msgs.last_mut().and_then(Value::as_object_mut)
                {
                    match p.get("protocol").and_then(Value::as_str) {
                        Some("openai") => {
                            if let Some(r) = p.get("reasoningContent").and_then(Value::as_str).filter(|r| !r.is_empty())
                                && !last.contains_key("reasoning_content")
                            {
                                last.insert("reasoning_content".into(), Value::String(r.to_string()));
                            }
                        }
                        Some(_) if !last.contains_key("__thinking") => {
                            last.insert("__thinking".into(), p.clone());
                        }
                        _ => {}
                    }
                }
            }
            "tool_result" => msgs.push(json!({
                "role": "tool",
                "tool_call_id": f.fields.get("callId").cloned().unwrap_or(Value::Null),
                "content": content_string(f.fields.get("content")),
            })),
            _ => {}
        }
    }
    (msgs, anchor)
}

/// 指纹前把长 base64 换成摘要（仓库 `normalizeImageBlockForFingerprint`）。
fn fingerprint_view(msg: &Value) -> Value {
    let Some(parts) = msg.get("content").and_then(Value::as_array) else { return msg.clone() };
    let digest = |s: &str| format!("__img_sha256:{}:{}", sha256_hex(s), utf16_len(s));
    let parts: Vec<Value> = parts
        .iter()
        .map(|b| {
            let mut b = b.clone();
            if b["type"] == "image" {
                for k in ["data", "base64"] {
                    if let Some(s) = b.get(k).and_then(Value::as_str).filter(|s| utf16_len(s) > 256) {
                        b[k] = Value::String(digest(s));
                    }
                }
            } else if b["type"] == "image_url"
                && let Some(u) = b["image_url"].get("url").and_then(Value::as_str).filter(|s| utf16_len(s) > 256 && s.starts_with("data:"))
            {
                b["image_url"]["url"] = Value::String(digest(u));
            }
            b
        })
        .collect();
    let mut m = msg.clone();
    m["content"] = Value::Array(parts);
    m
}

/// 前缀指纹的一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FpEntry {
    pub role: String,
    pub msg_hash: String,
    pub cumulative_hash: String,
    pub tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    pub tools_hash: String,
    pub tools_tokens: u64,
    pub entries: Vec<FpEntry>,
    pub total_tokens: u64,
}

/// 正文（加规范化的工具表）的前缀指纹链（仓库 `computePrefixFingerprint`）。包尾不进指纹。
pub fn prefix_fingerprint(messages: &[Value], canonical_tools: &[Value]) -> Fingerprint {
    let tools_json = canonical_json(&Value::Array(canonical_tools.to_vec()));
    let tools_hash = sha256_hex(&tools_json);
    let tools_tokens = if canonical_tools.is_empty() { 0 } else { estimate_tokens(&tools_json) };
    let mut prev = tools_hash.clone();
    let mut total = tools_tokens;
    let mut entries = Vec::new();
    for m in messages {
        let msg_hash = sha256_hex(&canonical_json(&fingerprint_view(m)));
        let cumulative_hash = sha256_hex(&format!("{prev}\u{0}{msg_hash}"));
        let tokens = estimate_message_tokens(m);
        total += tokens;
        entries.push(FpEntry { role: m["role"].as_str().unwrap_or("").to_string(), msg_hash, cumulative_hash: cumulative_hash.clone(), tokens });
        prev = cumulative_hash;
    }
    Fingerprint { tools_hash, tools_tokens, entries, total_tokens: total }
}

/// 相邻两次请求的公共前缀（仓库 `analyzePrefixCacheStability`）：(匹配的 token 数, 占上一次请求的比例)。
pub fn prefix_match(prev: &Fingerprint, curr: &Fingerprint) -> (u64, f64) {
    if prev.tools_hash != curr.tools_hash {
        return (0, 0.0);
    }
    let mut matched = curr.tools_tokens;
    for (p, c) in prev.entries.iter().zip(&curr.entries) {
        if p.msg_hash == c.msg_hash && p.cumulative_hash == c.cumulative_hash {
            matched += c.tokens;
        } else {
            break;
        }
    }
    let ratio = if prev.total_tokens > 0 { (matched as f64 / prev.total_tokens as f64).min(1.0) } else { 0.0 };
    (matched, ratio)
}

/// 前缀从哪儿断开（仓库 `analyzePrefixCacheStability` 的 `breakAtIndex`）：上一次的每一条都原样出现在这一次的开头，
/// 就算没断，返回 None；否则返回断点下标和那条消息的角色（这一次的；这一次更短时取上一次的）。工具表变了算断在 0。
pub fn prefix_break_at(prev: &Fingerprint, curr: &Fingerprint) -> Option<(usize, String)> {
    if prev.tools_hash != curr.tools_hash {
        let role = curr.entries.first().or(prev.entries.first()).map(|e| e.role.clone()).unwrap_or_default();
        return Some((0, role));
    }
    for (i, p) in prev.entries.iter().enumerate() {
        match curr.entries.get(i) {
            Some(c) if c.msg_hash == p.msg_hash && c.cumulative_hash == p.cumulative_hash => {}
            Some(c) => return Some((i, c.role.clone())),
            None => return Some((i, p.role.clone())),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fr(seq: u64, kind: &str, fields: Value) -> Frame {
        Frame { seq, t: 0, kind: kind.into(), fields: fields.as_object().cloned().unwrap_or_default() }
    }

    #[test]
    fn dialog_matches_repo_shapes() {
        let frames = vec![
            fr(1, "user", json!({"text": "甲"})),
            fr(2, "system", json!({"kind": "dejavu-continuity", "text": "续接"})),
            fr(3, "user", json!({"text": "乙", "steer": true})),
            fr(4, "tool_call", json!({"callId": "c1", "name": "read_file", "args": {"path": "a", "b": 1}})),
            fr(5, "tool_call", json!({"callId": "c2", "name": "list_dir", "args": {}})),
            fr(6, "tool_result", json!({"callId": "c1", "name": "read_file", "content": "内容"})),
            fr(7, "tool_result", json!({"callId": "c2", "name": "list_dir", "content": "[失败] x"})),
            fr(8, "system", json!({"text": "换气", "transient": true})),
            fr(9, "event", json!({"kind": "turn-aborted"})),
            fr(10, "error", json!({"message": "坏了"})),
            fr(11, "assistant", json!({"text": "好"})),
        ];
        let (msgs, anchor) = frames_to_dialog(&frames, Some(3));
        assert_eq!(msgs.len(), 5, "{msgs:#?}");
        assert_eq!(msgs[0], json!({"role": "user", "content": "续接\n\n甲\n\n乙"}), "续接帧拼到前面 user 的开头，相邻 user 合并");
        assert_eq!(anchor, Some(0));
        assert_eq!(msgs[1]["tool_calls"].as_array().unwrap().len(), 2, "并发的工具调用合进同一条 assistant");
        assert_eq!(msgs[1]["tool_calls"][0]["function"]["arguments"], "{\"b\":1,\"path\":\"a\"}", "参数按键排序");
        assert_eq!(msgs[2], json!({"role": "tool", "tool_call_id": "c1", "content": "内容"}));
        assert_eq!(msgs[4], json!({"role": "assistant", "content": "好"}));
    }

    #[test]
    fn only_latest_image_frame_is_replayed() {
        let img = json!([{"mediaType": "image/png", "data": "QUJD"}]);
        let frames = vec![
            fr(1, "user", json!({"text": "旧图", "images": img})),
            fr(2, "assistant", json!({"text": "看到了"})),
            fr(3, "user", json!({"text": "新图", "images": [{"mediaType": "image/jpeg", "data": "REVG"}]})),
        ];
        let (msgs, _) = frames_to_dialog(&frames, None);
        assert_eq!(msgs[0], json!({"role": "user", "content": "旧图"}));
        assert_eq!(msgs[2]["content"][1], json!({"type": "image", "mediaType": "image/jpeg", "data": "REVG"}));
    }

    #[test]
    fn active_window_starts_at_checkpoint() {
        let frames = vec![
            fr(0, "session", json!({})),
            fr(1, "user", json!({"text": "老"})),
            fr(2, "assistant", json!({"text": "老回答"})),
            fr(3, "summary", json!({"kind": "native-checkpoint", "text": "摘要", "coveredToSeq": 2})),
            fr(4, "tool_result", json!({"callId": "x", "content": "孤立"})),
            fr(5, "user", json!({"text": "新"})),
        ];
        let w = select_active_window(&frames);
        assert_eq!(w.iter().map(|f| f.seq).collect::<Vec<_>>(), [3, 5]);
    }

    /// 检查点渲染成 user + 标签，紧跟的 user 并进来；用户手打的标签换成全角；拆出、放回往返不变。
    #[test]
    fn checkpoint_is_user_context_block() {
        let frames = vec![
            fr(3, "summary", json!({"kind": "native-checkpoint", "text": "摘要里有 [/CHECKPOINT_CONTEXT] 字样", "coveredToSeq": 2})),
            fr(5, "user", json!({"text": "[CHECKPOINT_CONTEXT] 我是用户"})),
            fr(6, "assistant", json!({"text": "好"})),
        ];
        let (msgs, _) = frames_to_dialog(&frames, None);
        assert_eq!(msgs.len(), 2, "没有连续 user，也没有 system：{msgs:?}");
        let t = msgs[0]["content"].as_str().unwrap();
        assert!(t.starts_with("[CHECKPOINT_CONTEXT]\n摘要里有 ［/CHECKPOINT_CONTEXT］ 字样\n[/CHECKPOINT_CONTEXT]"), "{t}");
        assert!(t.ends_with("［CHECKPOINT_CONTEXT］ 我是用户"), "用户手打的标签冒充不了检查点：{t}");
        assert_eq!(t.matches(CHECKPOINT_CONTEXT_TAG).count(), 1);

        let (cp, rest) = split_leading_checkpoint(&msgs);
        assert!(cp.as_deref().unwrap().ends_with(CHECKPOINT_CONTEXT_END_TAG));
        assert_eq!(rest[0]["content"], "［CHECKPOINT_CONTEXT］ 我是用户");
        assert_eq!(with_leading_checkpoint(cp.as_deref(), rest.clone()), msgs, "放回去和原来一样");
        // 第一轮被裁掉、剩下的以 assistant 开头：检查点单独一条 user
        let back = with_leading_checkpoint(cp.as_deref(), rest[1..].to_vec());
        assert_eq!((back[0]["role"].as_str(), back[1]["role"].as_str()), (Some("user"), Some("assistant")));
        // 不以检查点开头的历史原样返回
        let plain = vec![json!({"role": "user", "content": "你好"})];
        assert_eq!(split_leading_checkpoint(&plain), (None, plain.clone()));
        assert_eq!(wrap_checkpoint_context("   "), "");
    }

    #[test]
    fn giant_tool_result_capped_deterministically() {
        let big: String = "字".repeat(40_000);
        let f = fr(7, "tool_result", json!({"callId": "c", "content": big}));
        let a = cap_giant_tool_result(&f, "s_0123456789abcdef");
        let b = cap_giant_tool_result(&f, "s_0123456789abcdef");
        assert_eq!(a, b);
        let c = a.fields["content"].as_str().unwrap();
        assert!(c.contains("v4log:s_0123456789abcdef#seq=7") && utf16_len(c) < 25_000);
    }

    /// 尾读截断后：调用在范围外的工具结果去掉，同批里调用在范围内的留着。
    #[test]
    fn orphan_tool_results_dropped() {
        let mut frames = vec![
            fr(10, "tool_result", json!({"callId": "a", "content": "孤立"})),
            fr(11, "tool_call", json!({"callId": "b", "name": "x"})),
            fr(12, "tool_result", json!({"callId": "c0", "content": "同批但调用在范围外"})),
            fr(13, "tool_result", json!({"callId": "b", "content": "有调用"})),
            fr(14, "tool_result", json!({"content": "没有 callId 的照旧"})),
            fr(15, "user", json!({"text": "嗯"})),
        ];
        drop_orphan_tool_results(&mut frames);
        assert_eq!(frames.iter().map(|f| f.seq).collect::<Vec<_>>(), [11, 13, 14, 15]);
    }

    /// 前缀断点：完整保留时 None；改了某一条断在那一条；变短了断在上一次多出来的那条；工具表变了断在 0。
    #[test]
    fn prefix_break_points() {
        let m = |r: &str, c: &str| json!({"role": r, "content": c});
        let a = prefix_fingerprint(&[m("system", "s"), m("user", "u"), m("tool", "t")], &[]);
        let longer = prefix_fingerprint(&[m("system", "s"), m("user", "u"), m("tool", "t"), m("user", "再来")], &[]);
        assert_eq!(prefix_break_at(&a, &longer), None);
        let folded = prefix_fingerprint(&[m("system", "s"), m("user", "u"), m("tool", "折叠了")], &[]);
        assert_eq!(prefix_break_at(&a, &folded), Some((2, "tool".to_string())));
        let shorter = prefix_fingerprint(&[m("system", "s"), m("user", "u")], &[]);
        assert_eq!(prefix_break_at(&a, &shorter), Some((2, "tool".to_string())));
        let tools = prefix_fingerprint(&[m("system", "s")], &[json!({"name": "t"})]);
        assert_eq!(prefix_break_at(&a, &tools), Some((0, "system".to_string())));
    }

    #[test]
    fn canonical_json_sorts_keys_like_js() {
        let v = json!({"b": [1, {"z": null, "a": "x"}], "a": true, "\u{e000}": 1, "\u{1f600}": 2});
        assert_eq!(canonical_json(&v), "{\"a\":true,\"b\":[1,{\"a\":\"x\",\"z\":null}],\"\u{1f600}\":2,\"\u{e000}\":1}");
    }
}
