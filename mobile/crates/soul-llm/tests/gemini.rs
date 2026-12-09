//! gemini generateContent 协议（逐语义对照电脑端 2.5.0 `client.mjs` 的 `toGeminiRequest`、`#chatGemini`）：
//! 请求体、鉴权头和地址、流式 / 非流式解析、thoughtSignature 回传、thinkingConfig 降级。

mod mock;

use std::time::Duration;

use mock::*;
use serde_json::{Value, json};
use soul_llm::body::{ChatRequest, TailMode};
use soul_llm::sse::Delta;
use soul_llm::{CallOpts, LlmError};
use tokio_util::sync::CancellationToken;

const KEY: &str = "test-fake-gemini-key-EXAMPLE";
const TAIL: &str = "<runtime_tail>现在 10:00</runtime_tail>";
const MODEL: &str = "gemini-3.8-flash";

fn keys() -> std::sync::Arc<MapKeys> {
    MapKeys::with(&[("keystore:my-gemini", KEY)])
}

fn effort(e: &str) -> CallOpts {
    CallOpts { reasoning_effort: Some(e.into()), ..Default::default() }
}

fn hi() -> ChatRequest {
    ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }
}

/// 一段 gemini 流：每条 `data:` 是一个完整响应。
fn sse(events: &[Value]) -> Reply {
    Reply::Sse { chunks: events.iter().map(|e| format!("data: {e}\r\n\r\n")).collect(), delay: Duration::ZERO }
}

fn simple_reply() -> Reply {
    sse(&[
        json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "好"}]}}]}),
        json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "的"}]}, "finishReason": "STOP"}], "usageMetadata": {"promptTokenCount": 5, "candidatesTokenCount": 2, "totalTokenCount": 7}}),
    ])
}

fn turn_request() -> ChatRequest {
    ChatRequest {
        messages: vec![
            json!({"role": "system", "content": "你是灵魂。"}),
            json!({"role": "user", "content": [
                {"type": "text", "text": "看图"},
                {"type": "image", "data": "QUJD", "mediaType": "image/jpeg"},
                {"type": "image_url", "image_url": "https://img.example/x.png"}
            ]}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "gcall_1", "type": "function", "function": {"name": "list_dir", "arguments": "{\"path\":\".\"}"}},
                {"id": "gcall_2", "type": "function", "function": {"name": "read", "arguments": "{}"}}
            ], "__thinking": {"protocol": "gemini",
                "thoughtParts": [{"thought": true, "text": "先想", "thoughtSignature": "tsig-1"}, {"thought": true, "text": ""}],
                "callSignatures": {"gcall_1": "csig-1"}}}),
            json!({"role": "tool", "tool_call_id": "gcall_1", "content": "{\"files\":[\"a.txt\"]}"}),
            json!({"role": "tool", "tool_call_id": "gcall_2", "content": "纯文字结果"}),
        ],
        tools: vec![json!({"type": "function", "function": {"name": "list_dir", "description": "列目录", "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}}})],
        tail: Some(TAIL.into()),
    }
}

/// 请求体快照：systemInstruction、角色映射、图片、functionCall / functionResponse 往返、思考预算、
/// 签名回填（且 `__thinking` 绝不外发）、包尾；地址和鉴权头（key 只在 x-goog-api-key，绝不进查询串）。
#[tokio::test]
async fn request_body_and_headers() {
    let srv = start(|_, _| simple_reply()).await;
    let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
    let out = cli.chat(&turn_request(), &effort("high"), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    assert_eq!(out.text, "好的");
    let u = out.usage.unwrap();
    assert_eq!((u.input_tokens, u.output_tokens, u.total_tokens), (Some(5), Some(2), Some(7)));

    let req = &srv.captured()[0];
    assert_eq!(req.path, format!("/models/{MODEL}:streamGenerateContent?alt=sse"));
    assert_eq!(req.header("x-goog-api-key"), Some(KEY));
    assert_eq!(req.header("authorization"), None);
    assert!(!req.path.contains("key="), "key 绝不进查询串");
    let raw = String::from_utf8_lossy(&req.body).into_owned();
    assert!(!raw.contains("__thinking"));

    let b = req.json();
    assert_eq!(b["systemInstruction"], json!({"parts": [{"text": "你是灵魂。"}]}));
    assert_eq!(b["generationConfig"], json!({"maxOutputTokens": 4096, "temperature": 0.7, "thinkingConfig": {"thinkingBudget": 10240, "includeThoughts": true}}));
    assert_eq!(b["tools"], json!([{"functionDeclarations": [{"name": "list_dir", "description": "列目录", "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}}]}]));
    assert_eq!(
        b["contents"],
        json!([
            {"role": "user", "parts": [
                {"text": "看图"},
                {"inlineData": {"mimeType": "image/jpeg", "data": "QUJD"}},
                {"fileData": {"fileUri": "https://img.example/x.png"}}
            ]},
            {"role": "model", "parts": [
                {"thought": true, "text": "先想", "thoughtSignature": "tsig-1"},
                {"functionCall": {"name": "list_dir", "args": {"path": "."}}, "thoughtSignature": "csig-1"},
                {"functionCall": {"name": "read", "args": {}}}
            ]},
            {"role": "user", "parts": [
                {"functionResponse": {"name": "list_dir", "response": {"files": ["a.txt"]}}},
                {"functionResponse": {"name": "read", "response": {"result": "纯文字结果"}}},
                {"text": TAIL}
            ]}
        ]),
        "思考部件在最前面、调用签名按 id 回填；工具结果名字按调用 id 找回；包尾并进最后一个 user 回合"
    );
    let prof = cli.resolve_profile(&effort("high")).unwrap();
    let tail = cli.build_body(&turn_request(), &prof).tail.unwrap();
    assert_eq!((tail.wire_index, tail.mode), (2, TailMode::MergedPart { part_index: 2 }));
}

/// 挡位 off：thinkingBudget 0，不回填思考部件和调用签名；别的协议的载荷忽略；没设挡位不发 thinkingConfig。
#[tokio::test]
async fn off_and_foreign_payloads() {
    let srv = start(|_, _| simple_reply()).await;
    let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
    let cancel = CancellationToken::new();
    cli.chat(&turn_request(), &effort("off"), &mut |_| {}, &cancel).await.unwrap();
    let mut foreign = turn_request();
    foreign.messages[2]["__thinking"] = json!({"protocol": "anthropic", "blocks": [{"type": "thinking", "thinking": "x", "signature": "s"}]});
    cli.chat(&foreign, &effort("low"), &mut |_| {}, &cancel).await.unwrap();
    cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap();

    let b = srv.bodies();
    assert_eq!(b[0]["generationConfig"]["thinkingConfig"], json!({"thinkingBudget": 0}));
    let model_parts = |b: &Value| b["contents"][1]["parts"].as_array().unwrap().clone();
    assert!(model_parts(&b[0]).iter().all(|p| p.get("thought").is_none() && p.get("thoughtSignature").is_none()), "off 不回填");
    assert_eq!(b[1]["generationConfig"]["thinkingConfig"], json!({"thinkingBudget": 1024, "includeThoughts": true}));
    assert!(model_parts(&b[1]).iter().all(|p| p.get("thoughtSignature").is_none()), "anthropic 的载荷不回填到 gemini");
    assert!(b[2]["generationConfig"].get("thinkingConfig").is_none(), "没设挡位不发 thinkingConfig");
    for body in &b {
        assert!(!body.to_string().contains("__thinking"));
    }
}

/// 流式解析：思考文字、思考签名、正文、带签名的 functionCall、usageMetadata；载荷里的调用签名用补的 id，
/// 第二步回传时签名回到对应的 functionCall 上。
#[tokio::test]
async fn stream_parsing_and_passback() {
    let srv = start(|_, seq| {
        if seq > 0 {
            return simple_reply();
        }
        sse(&[
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "先看", "thought": true}]}}]}),
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "目录", "thought": true, "thoughtSignature": "tsig-A"}]}}]}),
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "我来看看。"}]}}]}),
            json!({"candidates": [{"content": {"role": "model", "parts": [{"functionCall": {"name": "list_dir", "args": {"path": "灵魂"}}, "thoughtSignature": "csig-B"}]}}]}),
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": ""}]}, "finishReason": "STOP"}],
                   "usageMetadata": {"promptTokenCount": 50, "candidatesTokenCount": 7, "cachedContentTokenCount": 10, "thoughtsTokenCount": 20, "totalTokenCount": 77}}),
        ])
    })
    .await;
    let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
    let cancel = CancellationToken::new();
    let mut deltas = Vec::new();
    let out = cli.chat(&hi(), &effort("medium"), &mut |d| deltas.push(d), &cancel).await.unwrap();
    assert_eq!((out.text.as_str(), out.reasoning.as_str()), ("我来看看。", "先看目录"));
    assert_eq!(deltas[..2], [Delta::Reasoning("先看".into()), Delta::Reasoning("目录".into())]);
    assert_eq!(out.tool_calls.len(), 1);
    let call = &out.tool_calls[0];
    assert!(call.id.starts_with("gcall_"), "{}", call.id);
    assert_eq!((call.name.as_str(), &call.args), ("list_dir", &json!({"path": "灵魂"})));
    let mut sigs = serde_json::Map::new();
    sigs.insert(call.id.clone(), json!("csig-B"));
    assert_eq!(
        out.thinking,
        Some(json!({"protocol": "gemini", "thoughtParts": [{"thought": true, "text": "先看目录", "thoughtSignature": "tsig-A"}], "callSignatures": sigs})),
        "没签名的思考文字接在同一段上，签名到了收口"
    );
    let u = out.usage.unwrap();
    assert_eq!((u.input_tokens, u.output_tokens, u.cache_read_tokens, u.reasoning_tokens, u.total_tokens), (Some(50), Some(7), 10, Some(20), Some(77)));

    let next = ChatRequest {
        messages: vec![
            json!({"role": "user", "content": "hi"}),
            json!({"role": "assistant", "content": out.text, "tool_calls": [{"id": call.id, "type": "function", "function": {"name": "list_dir", "arguments": "{\"path\":\"灵魂\"}"}}], "__thinking": out.thinking}),
            json!({"role": "tool", "tool_call_id": call.id, "content": "a.txt"}),
        ],
        ..Default::default()
    };
    cli.chat(&next, &effort("medium"), &mut |_| {}, &cancel).await.unwrap();
    let b = &srv.bodies()[1];
    assert_eq!(
        b["contents"][1]["parts"],
        json!([
            {"thought": true, "text": "先看目录", "thoughtSignature": "tsig-A"},
            {"text": "我来看看。"},
            {"functionCall": {"name": "list_dir", "args": {"path": "灵魂"}}, "thoughtSignature": "csig-B"}
        ])
    );
    assert_eq!(b["contents"][2]["parts"][0], json!({"functionResponse": {"name": "list_dir", "response": {"result": "a.txt"}}}));
    assert!(!b.to_string().contains("__thinking"));

    // 没有任何签名：不给载荷
    let srv = start(|_, _| sse(&[json!({"candidates": [{"content": {"parts": [{"text": "想", "thought": true}, {"text": "好"}]}}]})])).await;
    let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
    let out = cli.chat(&hi(), &effort("low"), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!((out.text.as_str(), out.reasoning.as_str(), out.thinking), ("好", "想", None));
}

/// 流里带 error：报错。
#[tokio::test]
async fn stream_error() {
    let srv = start(|_, _| sse(&[json!({"error": {"code": 500, "message": "Internal error encountered."}})])).await;
    let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
    let err = cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap_err();
    assert!(err.to_string().contains("Internal error encountered"), "{err}");
}

/// 非流式：`:generateContent`，解析同流式。
#[tokio::test]
async fn non_stream() {
    let srv = start(|_, _| {
        json_reply(200, json!({
            "candidates": [{"content": {"role": "model", "parts": [
                {"text": "想", "thought": true, "thoughtSignature": "s1"},
                {"text": "好"},
                {"functionCall": {"name": "f", "args": {"a": 1}}}
            ]}}],
            "usageMetadata": {"promptTokenCount": 3, "candidatesTokenCount": 1}
        }))
    })
    .await;
    let cli = client_proto(&srv.url, "my-gemini", "models/x y", "gemini", false, keys());
    let out = cli.chat(&hi(), &effort("max"), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    assert_eq!(srv.captured()[0].path, "/models/models%2Fx%20y:generateContent", "模型名按 encodeURIComponent 编码");
    assert_eq!(srv.bodies()[0]["generationConfig"]["thinkingConfig"]["thinkingBudget"], 20480);
    assert_eq!((out.text.as_str(), out.reasoning.as_str()), ("好", "想"));
    assert_eq!(out.tool_calls[0].args, json!({"a": 1}));
    assert_eq!(out.thinking.unwrap()["thoughtParts"], json!([{"thought": true, "text": "想", "thoughtSignature": "s1"}]));
}

/// 400 / 422 且有 thinkingConfig、报错像是不认思考参数：去掉 thinkingConfig 重发一次；挡位 off 时这样成功了就记住，
/// 之后直接不发。上下文超长、跟思考无关的报错原样返回，不重发。
#[tokio::test]
async fn thinking_config_downgrade() {
    let cancel = CancellationToken::new();
    let srv = start(|req, _| {
        if req.json()["generationConfig"].get("thinkingConfig").is_some() {
            json_reply(400, json!({"error": {"code": 400, "message": "Thinking budget is not supported for this model.", "status": "INVALID_ARGUMENT"}}))
        } else {
            simple_reply()
        }
    })
    .await;
    let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
    assert_eq!(cli.chat(&hi(), &effort("off"), &mut |_| {}, &cancel).await.unwrap().text, "好的");
    assert_eq!(srv.count(), 2);
    let b = srv.bodies();
    assert_eq!(b[0]["generationConfig"]["thinkingConfig"], json!({"thinkingBudget": 0}));
    assert!(b[1]["generationConfig"].get("thinkingConfig").is_none());
    assert_eq!(b[1]["generationConfig"]["maxOutputTokens"], 4096, "别的生成参数不动");
    // 记住了：off 直接不发
    cli.chat(&hi(), &effort("off"), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(srv.count(), 3);
    assert!(srv.bodies()[2]["generationConfig"].get("thinkingConfig").is_none());
    // 开思考时照发（被拒再降级一次），且不影响 off 的记忆
    cli.chat(&hi(), &effort("high"), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(srv.count(), 5);
    assert!(srv.bodies()[3]["generationConfig"].get("thinkingConfig").is_some());

    // 开思考时降级成功不记：下次照发
    let srv = start(|req, _| {
        if req.json()["generationConfig"].get("thinkingConfig").is_some() {
            json_reply(422, json!({"error": {"message": "Unknown name \"thinkingConfig\""}}))
        } else {
            simple_reply()
        }
    })
    .await;
    let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
    cli.chat(&hi(), &effort("low"), &mut |_| {}, &cancel).await.unwrap();
    cli.chat(&hi(), &effort("off"), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(srv.count(), 4);

    for msg in ["The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).", "API key not valid"] {
        let srv = start(move |_, _| json_reply(400, json!({"error": {"code": 400, "message": msg}}))).await;
        let cli = client_proto(&srv.url, "my-gemini", MODEL, "gemini", true, keys());
        let err = cli.chat(&hi(), &effort("high"), &mut |_| {}, &cancel).await.unwrap_err();
        assert!(matches!(&err, LlmError::Http { status: 400, excerpt } if excerpt.contains(&msg[..12])), "{err}");
        assert_eq!(srv.count(), 1, "{msg}：不重发");
    }
}
