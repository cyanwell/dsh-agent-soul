//! anthropic Messages 协议（逐语义对照电脑端 2.5.0 `client.mjs` 的 `toAnthropicMessages`、`body()`、`#chatAnthropic`、
//! `fromAnthropicMessage`）：请求体、鉴权头、流式 / 非流式解析、思考签名块回传、cache_control 降级。

mod mock;

use std::time::Duration;

use mock::*;
use serde_json::{Value, json};
use soul_llm::body::{ChatRequest, TailMode};
use soul_llm::sse::Delta;
use soul_llm::{CallOpts, LlmError};
use tokio_util::sync::CancellationToken;

const KEY: &str = "test-fake-anthropic-key-EXAMPLE";
const TAIL: &str = "<runtime_tail>现在 10:00</runtime_tail>";

fn keys() -> std::sync::Arc<MapKeys> {
    MapKeys::with(&[("keystore:my-claude", KEY)])
}

fn effort(e: &str) -> CallOpts {
    CallOpts { reasoning_effort: Some(e.into()), ..Default::default() }
}

/// 一段 anthropic 流：每个事件带 `event:` 行。
fn sse(events: &[Value]) -> Reply {
    let chunks = events
        .iter()
        .map(|e| format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap(), e))
        .collect();
    Reply::Sse { chunks, delay: Duration::ZERO }
}

fn simple_reply() -> Reply {
    sse(&[
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 5, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "好"}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 2}}),
        json!({"type": "message_stop"}),
    ])
}

/// 一轮里调过工具、带着上一步签名思考的请求（OpenAI 形状，soul-core 交给我们的样子）。
fn turn_request() -> ChatRequest {
    ChatRequest {
        messages: vec![
            json!({"role": "system", "content": "你是灵魂。"}),
            json!({"role": "system", "content": [{"type": "text", "text": "第二段"}]}),
            json!({"role": "user", "content": [
                {"type": "text", "text": "看图"},
                {"type": "image", "data": "QUJD", "mediaType": "image/jpeg"},
                {"type": "image_url", "image_url": {"url": "https://img.example/x.png"}}
            ]}),
            json!({"role": "assistant", "content": "我查一下。", "tool_calls": [
                {"id": "toolu_1", "type": "function", "function": {"name": "list_dir", "arguments": "{\"path\":\".\"}"}}
            ], "__thinking": {"protocol": "anthropic", "blocks": [
                {"type": "thinking", "thinking": "先想", "signature": "sig-AAA"},
                {"type": "thinking", "thinking": "没签名的不回填"},
                {"type": "redacted_thinking", "data": "REDACTED-1"}
            ]}}),
            json!({"role": "tool", "tool_call_id": "toolu_1", "content": "a.txt"}),
        ],
        tools: vec![
            json!({"type": "function", "function": {"name": "zeta", "description": "z", "parameters": {"type": "object", "properties": {}}}}),
            json!({"type": "function", "function": {"name": "list_dir", "description": "列目录", "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}}}),
        ],
        tail: Some(TAIL.into()),
    }
}

/// 请求体快照：system 拆分、图片、tool_use / tool_result 往返、思考预算、签名块回填（且 `__thinking` 绝不外发）、
/// 三处缓存断点、包尾位置；鉴权头和地址。
#[tokio::test]
async fn request_body_and_headers() {
    let srv = start(|_, _| simple_reply()).await;
    let cli = client_proto(&srv.url, "my-claude", "claude-haiku-4-5", "anthropic", true, keys());
    let cancel = CancellationToken::new();
    let out = cli.chat(&turn_request(), &effort("high"), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.text, "好");

    let req = &srv.captured()[0];
    assert_eq!((req.method.as_str(), req.path.as_str()), ("POST", "/v1/messages"));
    assert_eq!(req.header("x-api-key"), Some(KEY));
    assert_eq!(req.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(req.header("authorization"), None, "默认只发 x-api-key，不同时发 Bearer");
    let raw = String::from_utf8_lossy(&req.body).into_owned();
    assert!(!raw.contains("__thinking") && !raw.contains("没签名的不回填"), "__thinking 不外发，没签名的思考不回填");

    let b = req.json();
    assert_eq!(b["model"], "claude-haiku-4-5");
    assert_eq!(b["stream"], true);
    assert_eq!(b["thinking"], json!({"type": "enabled", "budget_tokens": 12288}));
    assert_eq!(b["max_tokens"], 12288 + 4096, "max_tokens 不大于预算时抬到 预算 + max(2048, min(4096, max_tokens))");
    assert_eq!(b["temperature"], 1, "开思考时 temperature 固定 1");
    assert_eq!(b["system"], json!([{"type": "text", "text": "你是灵魂。\n\n第二段", "cache_control": {"type": "ephemeral"}}]));
    assert_eq!(b["tool_choice"], json!({"type": "auto"}));
    assert_eq!(
        b["tools"],
        json!([
            {"name": "list_dir", "description": "列目录", "input_schema": {"properties": {"path": {"type": "string"}}, "type": "object"}},
            {"name": "zeta", "description": "z", "input_schema": {"properties": {}, "type": "object"}, "cache_control": {"type": "ephemeral"}}
        ]),
        "工具按名字排序，最后一个打缓存断点"
    );
    assert_eq!(
        b["messages"],
        json!([
            {"role": "user", "content": [
                {"type": "text", "text": "看图"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "QUJD"}},
                {"type": "image", "source": {"type": "url", "url": "https://img.example/x.png"}}
            ]},
            {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "先想", "signature": "sig-AAA"},
                {"type": "redacted_thinking", "data": "REDACTED-1"},
                {"type": "text", "text": "我查一下。"},
                {"type": "tool_use", "id": "toolu_1", "name": "list_dir", "input": {"path": "."}}
            ]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "toolu_1", "content": "a.txt", "cache_control": {"type": "ephemeral"}},
                {"type": "text", "text": TAIL}
            ]}
        ]),
        "签名块按原顺序放在 assistant 最前面；工具结果和包尾并进同一条 user；断点打在包尾之前"
    );

    // 包尾位置
    let prof = cli.resolve_profile(&effort("high")).unwrap();
    let wire = cli.build_body(&turn_request(), &prof);
    assert_eq!(wire.tail.unwrap().wire_index, 2);
    assert_eq!(wire.tail.unwrap().mode, TailMode::MergedPart { part_index: 1 });
}

/// 挡位 off：不发 thinking、不回填签名块、temperature 照设置；别的协议的载荷一律忽略；关缓存时 system 是字符串。
#[tokio::test]
async fn off_and_foreign_payloads_are_ignored() {
    let srv = start(|_, _| simple_reply()).await;
    let mut settings = settings_for(&srv.url, "my-claude", "claude-haiku-4-5", "anthropic", true);
    settings.prompt_cache = false;
    let cli = soul_llm::LlmClient::with_http(settings, keys(), http(Default::default()));
    let cancel = CancellationToken::new();
    let mut req = turn_request();
    req.tail = None;
    cli.chat(&req, &effort("off"), &mut |_| {}, &cancel).await.unwrap();
    // 别的协议的载荷：挡位开着也不回填
    req.messages[3]["__thinking"] = json!({"protocol": "gemini", "thoughtParts": [{"thought": true, "text": "x", "thoughtSignature": "g"}]});
    cli.chat(&req, &effort("low"), &mut |_| {}, &cancel).await.unwrap();

    let b = srv.bodies();
    assert!(b[0].get("thinking").is_none());
    assert_eq!((b[0]["temperature"].as_f64(), b[0]["max_tokens"].as_u64()), (Some(0.7), Some(4096)));
    assert_eq!(b[0]["system"], "你是灵魂。\n\n第二段", "关缓存时 system 是字符串");
    assert!(!b[0].to_string().contains("cache_control"), "关缓存时一个断点都不打");
    let first_block = |b: &Value| b["messages"][1]["content"][0]["type"].as_str().unwrap().to_string();
    assert_eq!(first_block(&b[0]), "text", "挡位 off 不回填签名块");
    assert_eq!(b[1]["thinking"], json!({"type": "enabled", "budget_tokens": 2048}));
    assert_eq!(first_block(&b[1]), "text", "gemini 的载荷不回填到 anthropic");
    for body in &b {
        assert!(!body.to_string().contains("__thinking"));
    }
}

/// 流式解析：文字、思考、签名、redacted、工具调用（input_json_delta 拼接）、用量（anthropic 口径），
/// 以及省略 content_block_start 的网关。
#[tokio::test]
async fn stream_parsing() {
    let srv = start(|_, _| {
        sse(&[
            json!({"type": "message_start", "message": {"id": "m1", "usage": {"input_tokens": 100, "cache_read_input_tokens": 800, "cache_creation_input_tokens": 100, "output_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "先看"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "目录"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig-"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "XYZ"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "redacted_thinking", "data": "RED"}}),
            json!({"type": "content_block_stop", "index": 1}),
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "text_delta", "text": "我来"}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "text_delta", "text": "看看。"}}),
            json!({"type": "content_block_start", "index": 3, "content_block": {"type": "tool_use", "id": "toolu_9", "name": "list_dir", "input": {}}}),
            json!({"type": "content_block_delta", "index": 3, "delta": {"type": "input_json_delta", "partial_json": "{\"pa"}}),
            json!({"type": "content_block_delta", "index": 3, "delta": {"type": "input_json_delta", "partial_json": "th\":\"灵魂\"}"}}),
            json!({"type": "content_block_stop", "index": 3}),
            // 没有 content_block_start 的未签名思考块：照样出文字，但不进载荷
            json!({"type": "content_block_delta", "index": 4, "delta": {"type": "thinking_delta", "thinking": "再想"}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 42}}),
            json!({"type": "message_stop"}),
        ])
    })
    .await;
    let cli = client_proto(&srv.url, "my-claude", "claude-haiku-4-5", "anthropic", true, keys());
    let cancel = CancellationToken::new();
    let mut deltas = Vec::new();
    let out = cli.chat(&ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }, &effort("low"), &mut |d| deltas.push(d), &cancel).await.unwrap();
    assert_eq!(out.text, "我来看看。");
    assert_eq!(out.reasoning, "先看目录再想");
    assert_eq!(deltas[0], Delta::Reasoning("先看".into()));
    assert_eq!(out.tool_calls.len(), 1);
    assert_eq!((out.tool_calls[0].id.as_str(), out.tool_calls[0].name.as_str()), ("toolu_9", "list_dir"));
    assert_eq!(out.tool_calls[0].args, json!({"path": "灵魂"}));
    assert_eq!(
        out.thinking,
        Some(json!({"protocol": "anthropic", "blocks": [
            {"type": "thinking", "thinking": "先看目录", "signature": "sig-XYZ"},
            {"type": "redacted_thinking", "data": "RED"}
        ]})),
        "按块顺序原样保留；没签名的不进载荷"
    );
    let u = out.usage.unwrap();
    assert_eq!((u.raw_input_tokens, u.input_tokens, u.output_tokens), (Some(100), Some(1000), Some(42)));
    assert_eq!((u.cache_read_tokens, u.cache_write_tokens, u.cache_miss_tokens), (800, 100, Some(200)));
    assert_eq!(cli.stats().usage, Some(u));

    // 第二步：把载荷挂回 assistant 上，签名块原样回到线上
    let next = ChatRequest {
        messages: vec![
            json!({"role": "user", "content": "hi"}),
            json!({"role": "assistant", "content": out.text, "tool_calls": [{"id": "toolu_9", "type": "function", "function": {"name": "list_dir", "arguments": "{\"path\":\"灵魂\"}"}}], "__thinking": out.thinking}),
            json!({"role": "tool", "tool_call_id": "toolu_9", "content": "a.txt"}),
        ],
        ..Default::default()
    };
    cli.chat(&next, &effort("low"), &mut |_| {}, &cancel).await.unwrap();
    let b = &srv.bodies()[1];
    let blocks = b["messages"][1]["content"].as_array().unwrap();
    assert_eq!(blocks[0], json!({"type": "thinking", "thinking": "先看目录", "signature": "sig-XYZ"}));
    assert_eq!(blocks[1], json!({"type": "redacted_thinking", "data": "RED"}));
    assert_eq!(blocks[3]["type"], "tool_use");
    assert!(!b.to_string().contains("__thinking"));
}

/// 流里的 error 事件：报错，不当成功。
#[tokio::test]
async fn stream_error_event() {
    let srv = start(|_, _| sse(&[json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})])).await;
    let cli = client_proto(&srv.url, "my-claude", "claude-haiku-4-5", "anthropic", true, keys());
    let err = cli.chat(&ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }, &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap_err();
    assert!(err.to_string().contains("Overloaded"), "{err}");
}

/// 非流式：stream=false，内容块原序解析。
#[tokio::test]
async fn non_stream() {
    let srv = start(|_, _| {
        json_reply(200, json!({
            "id": "msg_1", "type": "message", "role": "assistant",
            "content": [
                {"type": "thinking", "thinking": "想", "signature": "sig-1"},
                {"type": "text", "text": "好"},
                {"type": "tool_use", "id": "toolu_2", "name": "f", "input": {"a": 1}}
            ],
            "usage": {"input_tokens": 10, "output_tokens": 3}
        }))
    })
    .await;
    let cli = client_proto(&srv.url, "my-claude", "claude-haiku-4-5", "anthropic", false, keys());
    let mut seen = Vec::new();
    let out = cli.chat(&ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }, &effort("medium"), &mut |d| seen.push(d), &CancellationToken::new()).await.unwrap();
    assert_eq!(srv.bodies()[0]["stream"], false);
    assert_eq!(srv.bodies()[0]["thinking"]["budget_tokens"], 6144);
    assert_eq!((out.text.as_str(), out.reasoning.as_str()), ("好", "想"));
    assert_eq!(seen, [Delta::Reasoning("想".into()), Delta::Text("好".into())]);
    assert_eq!(out.tool_calls[0].args, json!({"a": 1}));
    assert_eq!(out.thinking, Some(json!({"protocol": "anthropic", "blocks": [{"type": "thinking", "thinking": "想", "signature": "sig-1"}]})));
    assert_eq!(out.usage.unwrap().input_tokens, Some(10));
}

/// 400 点名 cache_control：去掉全部缓存断点重发一次；别的 400（含上下文超长）原样报错、不重发。
#[tokio::test]
async fn cache_control_downgrade() {
    let srv = start(|req, _| {
        if String::from_utf8_lossy(&req.body).contains("cache_control") {
            json_reply(400, json!({"type": "error", "error": {"type": "invalid_request_error", "message": "system.0.cache_control: Extra inputs are not permitted"}}))
        } else {
            simple_reply()
        }
    })
    .await;
    let cli = client_proto(&srv.url, "my-claude", "claude-haiku-4-5", "anthropic", true, keys());
    let cancel = CancellationToken::new();
    let out = cli.chat(&turn_request(), &effort("high"), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.text, "好");
    let b = srv.bodies();
    assert_eq!(b.len(), 2);
    assert!(b[0].to_string().contains("cache_control") && !b[1].to_string().contains("cache_control"));
    assert_eq!(b[1]["system"], "你是灵魂。\n\n第二段");
    assert_eq!(b[1]["thinking"], b[0]["thinking"], "只去缓存断点，别的不动");
    assert_eq!(b[1]["messages"][1]["content"][0]["signature"], "sig-AAA");

    for msg in ["prompt is too long: 210000 tokens > 200000 maximum", "messages: roles must alternate"] {
        let srv = start(move |_, _| json_reply(400, json!({"type": "error", "error": {"message": msg}}))).await;
        let cli = client_proto(&srv.url, "my-claude", "claude-haiku-4-5", "anthropic", true, keys());
        let err = cli.chat(&turn_request(), &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap_err();
        assert!(matches!(&err, LlmError::Http { status: 400, excerpt } if excerpt.contains(&msg[..10])), "{err}");
        assert_eq!(srv.count(), 1, "{msg}：不重发");
    }
}

/// base 以 /v1 结尾时端点是 /v1/messages（不重复）；本机回环地址没 key 时用占位 key。
#[tokio::test]
async fn endpoint_and_keyless() {
    let srv = start(|_, _| simple_reply()).await;
    let cli = client_proto(&format!("{}/v1", srv.url), "my-claude", "claude-haiku-4-5", "anthropic", true, MapKeys::with(&[]));
    cli.chat(&ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }, &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    let req = &srv.captured()[0];
    assert_eq!(req.path, "/v1/messages");
    assert_eq!(req.header("x-api-key"), Some("local"));
    let prof = cli.resolve_profile(&CallOpts::default()).unwrap();
    assert_eq!(cli.endpoint(&prof), format!("{}/v1/messages", srv.url));
}
