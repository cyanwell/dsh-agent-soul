//! OpenAI / DeepSeek 请求体组装（移植仓库 `client.mjs` 的 `buildOpenAIBody`、`toOpenAIMessages`、
//! `appendTailToOpenAIMessages`、`mergeTailIntoToolResult`，DESIGN.md §2.10、§2.11）。

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::profile::{Profile, is_deepseek, is_deepseek_v4_or_flash, is_native_openai, is_official_deepseek_endpoint};

/// 一次调用要发的内容。
///
/// 消息是 OpenAI 形状的 JSON（`role` / `content` / `tool_calls` / `tool_call_id`）；
/// `content` 可以是字符串，也可以是 `[{type:"text"}, {type:"image"|"image_url"}]` 这样的内容块。
#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    pub messages: Vec<Value>,
    /// OpenAI function 形状的工具定义。
    pub tools: Vec<Value>,
    /// 包尾：只随这一次调用走，接在正文最后（P3 起由包尾提供者生成）。
    pub tail: Option<String>,
}

/// 包尾在线上报文里的位置。偏移量按字节计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailMode {
    /// 单独一条 user。
    Message,
    /// 并进了最后一条 user 的文字，从 `offset` 起是包尾。
    MergedText { offset: usize },
    /// 最后一条 user 是内容块，包尾是第 `part_index` 块。
    MergedPart { part_index: usize },
    /// 严格模板兜底：并进了最后一条工具结果的文字。
    MergedTool { offset: usize },
    MergedToolPart { part_index: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TailMeta {
    pub wire_index: usize,
    pub mode: TailMode,
}

/// 组装好的请求体，外加包尾的位置。
#[derive(Debug, Clone, PartialEq)]
pub struct WireBody {
    pub body: Value,
    pub tail: Option<TailMeta>,
}

/// `data:<type>;base64,<data>` → (type, data)。
fn split_data_url(url: &str) -> Option<(String, String)> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)^data:([^;]+);base64,(.+)$").expect("合法正则"));
    RE.captures(url).map(|c| (c[1].to_string(), c[2].to_string()))
}

/// 归一化后的图片（仓库 `normalizeImageBlock`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Image {
    /// base64 数据和媒体类型。
    Data { media: String, data: String },
    /// 原样的 http 地址。
    Url(String),
}

/// 图片块（`image` / `image_url`）→ 归一化的图片；空的、认不出的返回 None。
pub(crate) fn normalize_image(b: &Map<String, Value>) -> Option<Image> {
    let str_of = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
    match b.get("type").and_then(Value::as_str) {
        Some("image") => {
            let data = {
                let d = str_of(b.get("data"));
                if d.is_empty() { str_of(b.get("base64")) } else { d }
            };
            let data = data.trim().to_string();
            if data.is_empty() {
                return None;
            }
            let media = [b.get("mediaType"), b.get("mimeType")]
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find(|s| !s.is_empty())
                .unwrap_or("image/png")
                .to_string();
            Some(Image::Data { media, data })
        }
        Some("image_url") => {
            let u = match b.get("image_url") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Object(o)) => str_of(o.get("url")),
                _ => String::new(),
            };
            if let Some((media, data)) = split_data_url(&u) {
                return Some(Image::Data { media, data });
            }
            (!u.is_empty()).then_some(Image::Url(u))
        }
        _ => None,
    }
}

/// 图片块 → 线上的 url（data URL 或原样的 http 地址）。
fn image_url_of(b: &Map<String, Value>) -> Option<String> {
    match normalize_image(b)? {
        Image::Data { media, data } => Some(format!("data:{media};base64,{data}")),
        Image::Url(u) => Some(u),
    }
}

/// 通用内容块 → OpenAI chat.completions 的消息（只有一个文字块时退回字符串）。
///
/// 轮内思考回传：assistant 消息自带非空的 `reasoning_content` 就原样透传；没有时，`__thinking` 是 openai 载荷
/// 就把其中的 `reasoningContent` 写成 `reasoning_content`（电脑端 `toOpenAIMessages`）。`__thinking` 一律不外发。
pub fn to_openai_messages(messages: &[Value]) -> Vec<Value> {
    let mut out = Vec::with_capacity(messages.len());
    for m in messages {
        let Some(obj) = m.as_object() else { continue };
        let obj = if obj.contains_key("__thinking") {
            let mut clean = obj.clone();
            let thinking = clean.remove("__thinking");
            let has_rc = clean.get("reasoning_content").and_then(Value::as_str).is_some_and(|s| !s.is_empty());
            if !has_rc
                && clean.get("role").and_then(Value::as_str) == Some("assistant")
                && let Some(t) = thinking.as_ref().filter(|t| t.get("protocol").and_then(Value::as_str) == Some("openai"))
                && let Some(rc) = t.get("reasoningContent").and_then(Value::as_str).filter(|s| !s.is_empty())
            {
                clean.insert("reasoning_content".into(), Value::String(rc.to_string()));
            }
            std::borrow::Cow::Owned(clean)
        } else {
            std::borrow::Cow::Borrowed(obj)
        };
        let Some(Value::Array(blocks)) = obj.get("content") else {
            out.push(Value::Object(obj.into_owned()));
            continue;
        };
        let mut parts: Vec<Value> = Vec::new();
        for b in blocks {
            let Some(b) = b.as_object() else { continue };
            match b.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = b.get("text").filter(|t| !t.is_null()) {
                        let text = t.as_str().map(str::to_string).unwrap_or_else(|| t.to_string());
                        parts.push(json!({"type": "text", "text": text}));
                    }
                }
                Some("image") | Some("image_url") => {
                    if let Some(url) = image_url_of(b) {
                        parts.push(json!({"type": "image_url", "image_url": {"url": url}}));
                    }
                }
                _ => {}
            }
        }
        let mut next: Map<String, Value> = (*obj).clone();
        let content = if parts.len() == 1 && parts[0]["type"] == "text" { parts[0]["text"].clone() } else { Value::Array(parts) };
        next.insert("content".into(), content);
        out.push(Value::Object(next));
    }
    out
}

pub(crate) fn content_as_text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// 包尾接在正文最后：最后一条是 user 就并进去（不产生连续两条 user），否则单独追加一条 user。
fn append_tail(out: &mut Vec<Value>, tail: &str) -> TailMeta {
    let last_is_user = out.last().and_then(|m| m.get("role")).and_then(Value::as_str) == Some("user");
    if last_is_user && out.last().is_some_and(Value::is_object) {
        let index = out.len() - 1;
        let last = out[index].as_object_mut().expect("刚判断过是对象");
        if let Some(Value::Array(parts)) = last.get_mut("content") {
            let part_index = parts.len();
            parts.push(json!({"type": "text", "text": tail}));
            return TailMeta { wire_index: index, mode: TailMode::MergedPart { part_index } };
        }
        let base = content_as_text(last.get("content"));
        let sep = if base.is_empty() { "" } else { "\n\n" };
        let offset = base.len() + sep.len();
        last.insert("content".into(), Value::String(format!("{base}{sep}{tail}")));
        return TailMeta { wire_index: index, mode: TailMode::MergedText { offset } };
    }
    out.push(json!({"role": "user", "content": tail}));
    TailMeta { wire_index: out.len() - 1, mode: TailMode::Message }
}

/// 严格模板兜底：把「工具结果之后单独一条 user」的包尾并进最后一条工具结果。不适用时返回 None。
pub fn merge_tail_into_tool_result(wire: &WireBody) -> Option<WireBody> {
    let meta = wire.tail?;
    if meta.mode != TailMode::Message {
        return None;
    }
    let msgs = wire.body.get("messages")?.as_array()?;
    let ti = meta.wire_index;
    if ti == 0 || ti != msgs.len() - 1 {
        return None;
    }
    let tool = msgs[ti - 1].as_object()?;
    let tail_text = msgs[ti].get("content")?.as_str()?;
    if tool.get("role").and_then(Value::as_str) != Some("tool") {
        return None;
    }
    let mut merged = tool.clone();
    let mode = if let Some(Value::Array(parts)) = tool.get("content") {
        let mut parts = parts.clone();
        let part_index = parts.len();
        parts.push(json!({"type": "text", "text": tail_text}));
        merged.insert("content".into(), Value::Array(parts));
        TailMode::MergedToolPart { part_index }
    } else {
        let base = content_as_text(tool.get("content"));
        let sep = if base.is_empty() { "" } else { "\n\n" };
        merged.insert("content".into(), Value::String(format!("{base}{sep}{tail_text}")));
        TailMode::MergedTool { offset: base.len() + sep.len() }
    };
    let mut next_msgs: Vec<Value> = msgs[..ti - 1].to_vec();
    next_msgs.push(Value::Object(merged));
    let mut body = wire.body.clone();
    body["messages"] = Value::Array(next_msgs);
    Some(WireBody { body, tail: Some(TailMeta { wire_index: ti - 1, mode }) })
}

/// 递归把对象的键按字母序排好（仓库 `canonicalizeJsonValue`）。
fn canonical(v: &Value) -> Value {
    match v {
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let mut m = Map::new();
            for k in keys {
                m.insert(k.clone(), canonical(&o[k]));
            }
            Value::Object(m)
        }
        Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// 工具定义按名字排序、键按字母序（仓库 `canonicalizeTools`）：注册顺序变了，前缀缓存也不失配。
pub fn canonicalize_tools(tools: &[Value]) -> Vec<Value> {
    let mut named: Vec<(String, Value)> = tools
        .iter()
        .filter(|t| t.is_object())
        .map(|t| {
            let name = t
                .pointer("/function/name")
                .or_else(|| t.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            (name, canonical(t))
        })
        .collect();
    named.sort_by(|a, b| a.0.cmp(&b.0));
    named.into_iter().map(|(_, v)| v).collect()
}

/// 关思考兼容（`disable_thinking_compat`，电脑端 `strictNoThinking`）下，这个「地址 + 模型」实测可用的关思考写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OffThinkingMode {
    /// `reasoning_effort: "none"`。
    ReasoningEffortNone,
    /// `thinking: {type: "disabled"}`。
    ThinkingDisabled,
    /// 什么都不发（端点拒收全部关思考字段）。
    Omit,
}

impl OffThinkingMode {
    /// 从请求体里看出这次实际用的是哪种写法。
    pub(crate) fn of_body(body: &Value) -> OffThinkingMode {
        if body.get("reasoning_effort").and_then(Value::as_str) == Some("none") {
            OffThinkingMode::ReasoningEffortNone
        } else if body.pointer("/thinking/type").and_then(Value::as_str) == Some("disabled") {
            OffThinkingMode::ThinkingDisabled
        } else {
            OffThinkingMode::Omit
        }
    }
}

/// 组装 OpenAI / DeepSeek 请求体：消息、stream_options、思考参数、prompt_cache_key、工具，以及包尾。
///
/// `strict_merge`：这个「地址 + 模型」之前明确拒收过「工具结果 → user」，包尾直接并进最后一条工具结果。
pub fn build_openai_body(req: &ChatRequest, prof: &Profile, stream: bool, strict_merge: bool) -> WireBody {
    build_openai_body_with(req, prof, stream, strict_merge, None)
}

/// 同 [`build_openai_body`]，外加关思考兼容记住的写法 `off_mode`（只在 `prof.strict_no_thinking` 时用到）。
///
/// 关思考兼容（电脑端 `buildOpenAIBody` 的 `strictNoThinking` 分支）：DeepSeek、挡位 off、不是固定推理模型时，
/// 记住了写法就照记住的发；没记住时，V4 / Flash 走中转站发 `reasoning_effort: "none"`，其余发 `thinking: disabled`。
pub fn build_openai_body_with(req: &ChatRequest, prof: &Profile, stream: bool, strict_merge: bool, off_mode: Option<OffThinkingMode>) -> WireBody {
    static FIXED_REASONER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)reasoner|(?-u:\b)r1(?-u:\b)").expect("合法正则"));
    let mut messages = to_openai_messages(&req.messages);
    let tail = req.tail.as_deref().map(|t| append_tail(&mut messages, t));

    let mut body = Map::new();
    body.insert("model".into(), json!(prof.model));
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), json!(stream));
    body.insert("max_tokens".into(), json!(prof.max_tokens));
    body.insert("temperature".into(), json!(prof.temperature));
    if stream {
        body.insert("stream_options".into(), json!({"include_usage": true}));
    }

    let eff = prof.reasoning_effort;
    let wire_effort = |e: &str| if e == "max" { "high".to_string() } else { e.to_string() };
    if !eff.is_empty() {
        if is_deepseek(prof) {
            let fixed_reasoner = FIXED_REASONER.is_match(&prof.model);
            if eff == "off" {
                if !fixed_reasoner {
                    let mode = if prof.strict_no_thinking {
                        off_mode.unwrap_or(if is_deepseek_v4_or_flash(&prof.model) && !is_official_deepseek_endpoint(prof) {
                            OffThinkingMode::ReasoningEffortNone
                        } else {
                            OffThinkingMode::ThinkingDisabled
                        })
                    } else {
                        OffThinkingMode::ThinkingDisabled
                    };
                    match mode {
                        OffThinkingMode::ReasoningEffortNone => {
                            body.insert("reasoning_effort".into(), json!("none"));
                        }
                        OffThinkingMode::ThinkingDisabled => {
                            body.insert("thinking".into(), json!({"type": "disabled"}));
                        }
                        OffThinkingMode::Omit => {}
                    }
                }
            } else if is_deepseek_v4_or_flash(&prof.model) {
                // V4 / Flash：发细粒度 reasoning_effort；官方地址同时发 thinking（报 400 时由降级逻辑处理）
                body.insert("reasoning_effort".into(), json!(wire_effort(eff)));
                if is_official_deepseek_endpoint(prof) {
                    body.insert("thinking".into(), json!({"type": "enabled"}));
                }
            } else {
                body.insert("thinking".into(), json!({"type": "enabled"}));
            }
        } else if eff != "off" {
            body.insert("reasoning_effort".into(), json!(wire_effort(eff)));
        }
    }

    if prof.prompt_cache && !prof.prompt_cache_key.is_empty() && (is_native_openai(prof) || prof.force_prompt_cache_key) {
        let key: String = prof.prompt_cache_key.chars().take(128).collect();
        body.insert("prompt_cache_key".into(), json!(key));
    }

    let tools = canonicalize_tools(&req.tools);
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(tools));
        body.insert("tool_choice".into(), json!("auto"));
    }

    let wire = WireBody { body: Value::Object(body), tail };
    if strict_merge && tail.is_some() {
        return merge_tail_into_tool_result(&wire).unwrap_or(wire);
    }
    wire
}

/// 请求体里还剩哪些可剥离的扩展字段（含消息里轮内回传的 `reasoning_content`）。
pub(crate) fn has_extensions(body: &Value) -> bool {
    ["stream_options", "thinking", "prompt_cache_key", "reasoning_effort"].iter().any(|k| body.get(*k).is_some()) || has_reasoning_content(body)
}

/// 消息里有没有轮内回传的思考（`reasoning_content`）。
pub(crate) fn has_reasoning_content(body: &Value) -> bool {
    body.get("messages").and_then(Value::as_array).is_some_and(|ms| ms.iter().any(|m| m.get("reasoning_content").is_some()))
}

/// 去掉全部消息里的 `reasoning_content`（不认这个字段的网关报 400 时用，同电脑端 `stripReasoningContent`）。
pub(crate) fn strip_reasoning_content(body: &mut Value) -> bool {
    let mut stripped = false;
    if let Some(ms) = body.get_mut("messages").and_then(Value::as_array_mut) {
        for m in ms {
            if let Some(o) = m.as_object_mut() {
                stripped |= o.remove("reasoning_content").is_some();
            }
        }
    }
    stripped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{ProviderConfig, normalize_provider_profile};

    fn prof(id: &str, base: &str, model: &str, effort: &'static str) -> Profile {
        let mut p = normalize_provider_profile(&ProviderConfig {
            id: id.into(),
            base_url: Some(base.into()),
            model: Some(model.into()),
            key_ref: Some(format!("keystore:{id}")),
            enabled: true,
            ..Default::default()
        })
        .unwrap();
        p.reasoning_effort = effort;
        p
    }

    fn user(text: &str) -> ChatRequest {
        ChatRequest { messages: vec![json!({"role": "user", "content": text})], ..Default::default() }
    }

    fn pick(body: &Value) -> (Option<Value>, Option<Value>) {
        (body.get("thinking").cloned(), body.get("reasoning_effort").cloned())
    }

    /// 思考参数的三种情况（DESIGN.md §2.11 的表；对照仓库 `p0-core-fixes-regression` 任务 5b）。
    #[test]
    fn thinking_matrix_snapshots() {
        let enabled = Some(json!({"type": "enabled"}));
        let disabled = Some(json!({"type": "disabled"}));
        let eff = |s: &str| Some(json!(s));

        // ① DeepSeek 旧模型：只发 thinking；关闭时发 disabled，reasoner / r1 例外
        let b = |model, e| build_openai_body(&user("hi"), &prof("deepseek-official", "https://api.deepseek.com", model, e), true, false).body;
        assert_eq!(pick(&b("deepseek-chat", "high")), (enabled.clone(), None));
        assert_eq!(pick(&b("deepseek-chat", "max")), (enabled.clone(), None));
        assert_eq!(pick(&b("deepseek-chat", "off")), (disabled.clone(), None));
        assert_eq!(pick(&b("deepseek-reasoner", "off")), (None, None), "reasoner 关不掉思考，不发 disabled");
        assert_eq!(pick(&b("deepseek-r1", "off")), (None, None));

        // ② DeepSeek V4 / Flash：发 reasoning_effort（max → high）；只有官方地址同时发 thinking
        assert_eq!(pick(&b("deepseek-flash", "max")), (enabled.clone(), eff("high")));
        assert_eq!(pick(&b("deepseek-v4-pro", "low")), (enabled.clone(), eff("low")));
        let relay = |e| build_openai_body(&user("hi"), &prof("custom-relay", "https://api2.relay.example/v1", "deepseek-v4.1-flash", e), true, false).body;
        for (e, want) in [("low", "low"), ("medium", "medium"), ("high", "high"), ("max", "high")] {
            assert_eq!(pick(&relay(e)), (None, eff(want)), "中转站 V4.1 Flash 档位 {e}");
        }
        assert_eq!(pick(&relay("off")), (disabled.clone(), None));

        // ③ 其他供应商：只发 reasoning_effort（max → high），关闭时什么都不发
        let other = |e| build_openai_body(&user("hi"), &prof("openai", "https://api.openai.com/v1", "o4-mini", e), true, false).body;
        assert_eq!(pick(&other("max")), (None, eff("high")));
        assert_eq!(pick(&other("medium")), (None, eff("medium")));
        assert_eq!(pick(&other("off")), (None, None));
        assert_eq!(pick(&other("")), (None, None), "没设思考强度就什么都不发");
    }

    #[test]
    fn stream_options_cache_key_and_tools() {
        let mut p = prof("openai", "https://api.openai.com/v1", "gpt-5.2", "");
        p.prompt_cache_key = "k".repeat(200);
        let req = ChatRequest {
            messages: vec![json!({"role": "user", "content": "hi"})],
            tools: vec![
                json!({"type": "function", "function": {"name": "zeta", "parameters": {"type": "object", "properties": {}}}}),
                json!({"type": "function", "function": {"name": "alpha", "description": "a", "parameters": {"type": "object"}}}),
            ],
            tail: None,
        };
        let b = build_openai_body(&req, &p, true, false).body;
        assert_eq!(b["stream_options"], json!({"include_usage": true}));
        assert_eq!(b["prompt_cache_key"].as_str().unwrap().len(), 128, "最长 128 个字符");
        assert_eq!(b["tool_choice"], "auto");
        let names: Vec<_> = b["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["alpha", "zeta"], "工具按名字排序");
        assert!(build_openai_body(&req, &p, false, false).body.get("stream_options").is_none());
        let mut ds = prof("deepseek-official", "https://api.deepseek.com", "deepseek-chat", "");
        ds.prompt_cache_key = "k".into();
        assert!(build_openai_body(&req, &ds, true, false).body.get("prompt_cache_key").is_none(), "prompt_cache_key 只发给原生 OpenAI");
    }

    #[test]
    fn image_blocks_and_single_text_collapse() {
        let req = ChatRequest {
            messages: vec![
                json!({"role": "user", "content": [{"type": "text", "text": "只有一段字"}]}),
                json!({"role": "user", "content": [
                    {"type": "text", "text": "看图"},
                    {"type": "image", "data": " QUJD ", "mediaType": "image/jpeg"},
                    {"type": "image_url", "image_url": {"url": "data:image/png;base64,RUZH"}},
                    {"type": "image_url", "image_url": "https://img.example/x.png"},
                    {"type": "image", "data": ""}
                ]}),
            ],
            ..Default::default()
        };
        let msgs = to_openai_messages(&req.messages);
        assert_eq!(msgs[0]["content"], "只有一段字");
        let parts = msgs[1]["content"].as_array().unwrap();
        assert_eq!(parts.len(), 4, "空图片块丢掉");
        assert_eq!(parts[1]["image_url"]["url"], "data:image/jpeg;base64,QUJD");
        assert_eq!(parts[2]["image_url"]["url"], "data:image/png;base64,RUZH");
        assert_eq!(parts[3]["image_url"]["url"], "https://img.example/x.png");
    }

    #[test]
    fn tail_placement_and_strict_merge() {
        let p = prof("deepseek-official", "https://api.deepseek.com", "deepseek-chat", "");
        let after_tools = vec![
            json!({"role": "user", "content": "查一下"}),
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c2", "type": "function", "function": {"name": "grep", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c2", "content": "{\"hits\":2}"}),
        ];
        let req = ChatRequest { messages: after_tools.clone(), tools: vec![], tail: Some("<runtime_tail>现在 10:00</runtime_tail>".into()) };
        let w = build_openai_body(&req, &p, true, false);
        assert_eq!(w.tail, Some(TailMeta { wire_index: 3, mode: TailMode::Message }));
        assert_eq!(w.body["messages"][3]["role"], "user");

        let merged = merge_tail_into_tool_result(&w).unwrap();
        let meta = merged.tail.unwrap();
        let TailMode::MergedTool { offset } = meta.mode else { panic!("{meta:?}") };
        let last = &merged.body["messages"][2];
        assert_eq!((meta.wire_index, last["role"].as_str(), last["tool_call_id"].as_str()), (2, Some("tool"), Some("c2")));
        assert_eq!(&last["content"].as_str().unwrap()[offset..], req.tail.as_deref().unwrap(), "按记下的起点切出来的就是包尾");
        assert_eq!(last["content"].as_str().unwrap(), format!("{{\"hits\":2}}\n\n{}", req.tail.as_deref().unwrap()));
        assert_eq!(merged.body["messages"].as_array().unwrap()[..2], w.body["messages"].as_array().unwrap()[..2], "包尾之前的正文不动");
        assert!(merged.body.get("stream_options").is_some(), "只挪包尾，扩展字段不动");
        assert_eq!(build_openai_body(&req, &p, true, true), merged, "记住了以后直接并");

        // 正文末尾是 user：并进这一条，不产生两条 user
        let at_user = ChatRequest { messages: vec![json!({"role": "user", "content": "问"})], tools: vec![], tail: Some("T".into()) };
        let w = build_openai_body(&at_user, &p, true, true);
        assert_eq!(w.tail.unwrap().mode, TailMode::MergedText { offset: "问\n\n".len() });
        assert_eq!(w.body["messages"][0]["content"], "问\n\nT");
        assert!(merge_tail_into_tool_result(&w).is_none(), "不是单独一条，不适用");
        // 没有包尾：严格模板也不改任何东西
        let no_tail = ChatRequest { messages: after_tools, tools: vec![], tail: None };
        assert_eq!(build_openai_body(&no_tail, &p, true, true).tail, None);
    }
}
