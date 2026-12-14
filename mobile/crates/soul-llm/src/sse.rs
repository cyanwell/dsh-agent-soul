//! OpenAI / DeepSeek 流式响应解析（移植仓库 `#chatOpenAI` 的读流部分）。
//!
//! - 按 `\n` 切行，每行去首尾空白（所以 `\r\n` 也认）；只认 `data:` 开头的行；`[DONE]` 跳过；坏 JSON 跳过。
//! - 先攒字节、切出完整的一行再解码，一个 UTF-8 字符被切在两块之间也不会坏。
//! - `tool_calls` 按 `index` 拼接：名字和参数都是追加，id 有就覆盖；参数最后解析不了时原样保留为 `{"__raw": …}`。
//! - 和仓库一样，流在没有换行的半行处结束时，这半行丢弃（服务商的流总以空行收尾）。

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::error::LlmError;
use crate::usage::UsageAcc;

/// 流式增量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    Text(String),
    Reasoning(String),
}

/// 模型要调用的一个工具。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// 解析好的参数；解析不了时是 `{"__raw": "<原文>"}`。
    pub args: Value,
}

/// 一次回复解析出来的东西（anthropic / gemini 的解析器用）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parsed {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    /// 协议原样的思考载荷（见 `ChatResult::thinking`）。
    pub thinking: Option<Value>,
}

/// 一行里最多攒多少字节（防止服务商发来一条永远不换行的流把内存吃光）。
pub const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// 把字节流切成 `data:` 负载。
#[derive(Debug, Default)]
pub struct SseDecoder {
    buf: Vec<u8>,
    /// 当前事件名（`event:` 行），空行时清掉（anthropic 流按它分派，同电脑端 `sseEvents`）。
    event: String,
}

/// 一条 SSE 事件：事件名（可能为空）和 `data:` 负载。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

impl SseDecoder {
    /// 喂进一块字节，取出这一块里完整行的 `data:` 负载（不含 `[DONE]`）。
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, LlmError> {
        Ok(self.push_events(chunk)?.into_iter().map(|e| e.data).collect())
    }

    /// 同 [`push`](Self::push)，外加每条负载所属的事件名。
    pub fn push_events(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, LlmError> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        let mut start = 0;
        while let Some(rel) = self.buf[start..].iter().position(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(&self.buf[start..start + rel]).into_owned();
            start += rel + 1;
            let line = js_trim(&line);
            if line.is_empty() {
                self.event.clear();
            } else if let Some(ev) = line.strip_prefix("event:") {
                self.event = js_trim(ev).to_string();
            } else if let Some(data) = line.strip_prefix("data:") {
                let data = js_trim(data);
                if data != "[DONE]" {
                    out.push(SseEvent { event: self.event.clone(), data: data.to_string() });
                }
            }
        }
        self.buf.drain(..start);
        if self.buf.len() > MAX_LINE_BYTES {
            return Err(LlmError::Decode(format!("SSE 单行超过 {} MB", MAX_LINE_BYTES >> 20)));
        }
        Ok(out)
    }
}

#[derive(Debug, Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

fn random_call_id() -> String {
    random_id("call_")
}

/// 补一个随机 id：前缀 + 8 位 base36（anthropic 用 `toolu_`，gemini 用 `gcall_`）。
pub(crate) fn random_id(prefix: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(SEQ.fetch_add(1, Ordering::Relaxed));
    let mut n = h.finish();
    let mut s = String::from(prefix);
    for _ in 0..8 {
        let d = (n % 36) as u32;
        s.push(char::from_digit(d, 36).expect("0–35"));
        n /= 36;
    }
    s
}

pub(crate) fn parse_args(raw: &str) -> Value {
    if raw.is_empty() {
        return json!({});
    }
    serde_json::from_str(raw).unwrap_or_else(|_| json!({"__raw": raw}))
}

/// 攒一次流式响应：正文、思考、工具调用、用量。
#[derive(Debug, Default)]
pub struct OpenAiStream {
    pub text: String,
    pub reasoning: String,
    calls: BTreeMap<u64, PartialCall>,
}

impl OpenAiStream {
    /// 处理一个 `data:` 负载。坏 JSON 直接跳过。
    pub fn feed_data(&mut self, data: &str, usage: &mut UsageAcc, on_delta: &mut (dyn FnMut(Delta) + Send)) {
        let Ok(json) = serde_json::from_str::<Value>(data) else { return };
        self.feed(&json, usage, on_delta);
    }

    pub fn feed(&mut self, json: &Value, usage: &mut UsageAcc, on_delta: &mut (dyn FnMut(Delta) + Send)) {
        if let Some(u) = json.get("usage").filter(|u| u.is_object()) {
            usage.record(u);
        }
        let Some(ch) = json.get("choices").and_then(|c| c.get(0)) else { return };
        let Some(d) = ch.get("delta") else { return };
        if let Some(t) = d.get("content").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            self.text.push_str(t);
            on_delta(Delta::Text(t.to_string()));
        }
        if let Some(t) = d.get("reasoning_content").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            self.reasoning.push_str(t);
            on_delta(Delta::Reasoning(t.to_string()));
        }
        if let Some(tcs) = d.get("tool_calls").and_then(Value::as_array) {
            for tc in tcs {
                let index = match tc.get("index") {
                    Some(v) if v.is_number() => match v.as_u64() {
                        Some(i) => i,
                        None => continue, // 负数、小数：仓库里会变成数组的非下标属性，最后被丢掉
                    },
                    _ => self.calls.last_key_value().map(|(k, _)| k + 1).unwrap_or(0),
                };
                let c = self.calls.entry(index).or_default();
                if let Some(id) = tc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    c.id = id.to_string();
                }
                if let Some(f) = tc.get("function") {
                    if let Some(n) = f.get("name").and_then(Value::as_str) {
                        c.name.push_str(n);
                    }
                    if let Some(a) = f.get("arguments").and_then(Value::as_str) {
                        c.args.push_str(a);
                    }
                }
            }
        }
    }

    /// 流结束：按 index 顺序整理工具调用。
    pub fn finish(self) -> (String, String, Vec<ToolCall>) {
        let calls = self
            .calls
            .into_values()
            .map(|c| ToolCall {
                id: if c.id.is_empty() { random_call_id() } else { c.id },
                name: c.name,
                args: parse_args(&c.args),
            })
            .collect();
        (self.text, self.reasoning, calls)
    }
}

/// 非流式响应（`stream: false`）。
pub fn parse_non_stream(
    body: &str,
    usage: &mut UsageAcc,
    on_delta: &mut (dyn FnMut(Delta) + Send),
) -> Result<(String, String, Vec<ToolCall>), LlmError> {
    let j: Value = serde_json::from_str(body).map_err(|e| LlmError::Decode(format!("返回的不是 JSON：{e}")))?;
    if let Some(u) = j.get("usage").filter(|u| u.is_object()) {
        usage.record(u);
    }
    let msg = j.pointer("/choices/0/message").cloned().unwrap_or(Value::Null);
    let text = msg.get("content").and_then(Value::as_str).unwrap_or("").to_string();
    let reasoning = msg.get("reasoning_content").and_then(Value::as_str).unwrap_or("").to_string();
    if !reasoning.is_empty() {
        on_delta(Delta::Reasoning(reasoning.clone()));
    }
    if !text.is_empty() {
        on_delta(Delta::Text(text.clone()));
    }
    let calls = msg
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|tc| {
                    let raw = tc.pointer("/function/arguments");
                    let args = match raw {
                        Some(Value::String(s)) => parse_args(s),
                        None | Some(Value::Null) => json!({}),
                        Some(other) => json!({"__raw": other}),
                    };
                    ToolCall {
                        id: tc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(random_call_id),
                        name: tc.pointer("/function/name").and_then(Value::as_str).unwrap_or("").to_string(),
                        args,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((text, reasoning, calls))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 把一段流按给定的切点切成几块喂进去，返回 (正文, 思考, 工具调用, 用量, 收到的增量)。
    fn run(stream: &[u8], cuts: &[usize]) -> (String, String, Vec<ToolCall>, UsageAcc, Vec<Delta>) {
        let mut dec = SseDecoder::default();
        let mut acc = OpenAiStream::default();
        let mut usage = UsageAcc::default();
        let mut deltas = Vec::new();
        let mut on = |d: Delta| deltas.push(d);
        let mut last = 0;
        for &c in cuts.iter().chain(std::iter::once(&stream.len())) {
            for data in dec.push(&stream[last..c]).unwrap() {
                acc.feed_data(&data, &mut usage, &mut on);
            }
            last = c;
        }
        let (t, r, calls) = acc.finish();
        (t, r, calls, usage, deltas)
    }

    /// DeepSeek 风格的流（字段照官方文档的 chat.completion.chunk）。
    const DEEPSEEK_STREAM: &str = concat!(
        "data: {\"id\":\"a1\",\"object\":\"chat.completion.chunk\",\"model\":\"deepseek-reasoner\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":null,\"reasoning_content\":\"\"},\"finish_reason\":null}]}\r\n\r\n",
        "data: {\"id\":\"a1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":null,\"reasoning_content\":\"先想一想\"},\"finish_reason\":null}]}\r\n\r\n",
        ": keep-alive\r\n\r\n",
        "data: {\"id\":\"a1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"你好，\",\"reasoning_content\":null},\"finish_reason\":null}]}\r\n\r\n",
        "data: {\"id\":\"a1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"灵魂。\"},\"finish_reason\":\"stop\"}]}\r\n\r\n",
        "data: {\"id\":\"a1\",\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":9,\"total_tokens\":21,\"prompt_cache_hit_tokens\":0,\"prompt_cache_miss_tokens\":12,\"completion_tokens_details\":{\"reasoning_tokens\":4}}}\r\n\r\n",
        "data: [DONE]\r\n\r\n",
    );

    #[test]
    fn crlf_reasoning_usage_only_chunk_and_done() {
        let (text, reasoning, calls, usage, deltas) = run(DEEPSEEK_STREAM.as_bytes(), &[]);
        assert_eq!((text.as_str(), reasoning.as_str()), ("你好，灵魂。", "先想一想"));
        assert!(calls.is_empty());
        assert_eq!(deltas[0], Delta::Reasoning("先想一想".into()));
        let u = usage.usage.unwrap();
        assert_eq!((u.input_tokens, u.output_tokens, u.reasoning_tokens), (Some(12), Some(9), Some(4)), "只含 usage 的块也要记");
    }

    /// 一个 UTF-8 字符被切在两块之间：在每一个字节处切开都要得到同样的结果。
    #[test]
    fn utf8_split_across_chunks() {
        let bytes = DEEPSEEK_STREAM.as_bytes();
        let want = run(bytes, &[]).0;
        for cut in 1..bytes.len() {
            assert_eq!(run(bytes, &[cut]).0, want, "在第 {cut} 字节处切开");
        }
        let mut every_byte: Vec<usize> = (1..bytes.len()).collect();
        every_byte.dedup();
        assert_eq!(run(bytes, &every_byte).1, "先想一想", "逐字节喂也一样");
    }

    #[test]
    fn tool_calls_by_index_and_raw_args() {
        let stream = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_a\",\"type\":\"function\",\"function\":{\"name\":\"gr\",\"arguments\":\"\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"id\":\"call_b\",\"function\":{\"name\":\"todo_write\",\"arguments\":\"{\\\"items\\\":\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"ep\",\"arguments\":\"{\\\"q\\\":\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"灵魂\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"function\":{\"arguments\":\"[1,2\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":2,\"function\":{\"name\":\"noid\"}}]}}]}\n\n",
            "data: {not json}\n\n",
            "data: [DONE]\n\n",
        );
        let (_, _, calls, _, _) = run(stream.as_bytes(), &[]);
        assert_eq!(calls.len(), 3);
        assert_eq!((calls[0].id.as_str(), calls[0].name.as_str()), ("call_a", "grep"), "名字按 index 拼接");
        assert_eq!(calls[0].args, json!({"q": "灵魂"}));
        assert_eq!(calls[1].args, json!({"__raw": "{\"items\":[1,2"}), "解析不了的参数原样保留为 __raw");
        assert!(calls[2].id.starts_with("call_") && calls[2].id.len() == 13, "没有 id 时补一个：{}", calls[2].id);
        assert_eq!(calls[2].args, json!({}));
    }

    #[test]
    fn unterminated_tail_is_dropped_and_huge_line_rejected() {
        let (text, ..) = run(b"data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"b\"}}]}", &[]);
        assert_eq!(text, "a", "没有换行的半行丢弃（同仓库）");
        let mut dec = SseDecoder::default();
        assert!(dec.push(&vec![b'x'; MAX_LINE_BYTES + 1]).is_err());
    }

    #[test]
    fn non_stream_response() {
        let mut usage = UsageAcc::default();
        let mut seen = Vec::new();
        let body = r#"{"choices":[{"message":{"role":"assistant","content":"好","reasoning_content":"想","tool_calls":[{"id":"c1","function":{"name":"f","arguments":"{\"a\":1}"}},{"function":{"name":"g","arguments":"oops"}}]}}],"usage":{"prompt_tokens":3,"completion_tokens":1}}"#;
        let (t, r, calls) = parse_non_stream(body, &mut usage, &mut |d| seen.push(d)).unwrap();
        assert_eq!((t.as_str(), r.as_str()), ("好", "想"));
        assert_eq!(seen, [Delta::Reasoning("想".into()), Delta::Text("好".into())]);
        assert_eq!(calls[0].args, json!({"a": 1}));
        assert_eq!(calls[1].args, json!({"__raw": "oops"}));
        assert!(parse_non_stream("<html>", &mut usage, &mut |_| {}).is_err());
    }
}
