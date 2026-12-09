//! FFI 8（对齐电脑端 2.5.0 期 A）：逐模型覆写进请求；轮内回传的 `reasoning_content` 原样发出，
//! 网关不认时按 400 降级去掉，报「缺了它」时不去掉。

mod mock;

use std::collections::BTreeMap;

use mock::*;
use serde_json::{Value, json};
use soul_llm::CallOpts;
use soul_llm::body::ChatRequest;
use soul_llm::http::Timeouts;
use soul_llm::model_profile::ModelOverride;
use tokio_util::sync::CancellationToken;

fn err400(msg: &str) -> Reply {
    json_reply(400, json!({"error": {"message": msg}}))
}

/// 一轮里调过工具、带着上一步思考的请求。
fn with_passback() -> ChatRequest {
    ChatRequest {
        messages: vec![
            json!({"role": "user", "content": "看目录"}),
            json!({"role": "assistant", "content": "", "reasoning_content": "先看看目录",
                   "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "list_dir", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "a.txt"}),
        ],
        ..Default::default()
    }
}

fn rc_count(b: &Value) -> usize {
    b["messages"].as_array().map(|ms| ms.iter().filter(|m| m.get("reasoning_content").is_some()).count()).unwrap_or(0)
}

/// 覆写的默认挡位和最大输出进请求；调用方显式给的优先；别的模型不受影响。
#[tokio::test]
async fn override_effort_and_max_tokens_reach_the_wire() {
    let keys = MapKeys::with(&[("keystore:custom-relay", "mock-k")]);
    let srv = start(|_, _| sse_text(&["好"])).await;
    let base = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys.clone(), Timeouts::default()).settings();
    let mut models = BTreeMap::new();
    models.insert(
        "deepseek-v4.1-flash".to_string(),
        ModelOverride { max_output_tokens: Some(2048), default_reasoning_effort: Some("low".into()), ..Default::default() },
    );
    let mut settings = soul_llm::ClientSettings { reasoning_effort: Some("high".into()), ..base };
    settings.model_overrides.insert("custom-relay".into(), models);
    let cli = soul_llm::LlmClient::with_http(settings, keys.clone(), http(Timeouts::default()));
    let cancel = CancellationToken::new();
    let msg = ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() };

    cli.chat(&msg, &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap();
    cli.chat(&msg, &CallOpts { reasoning_effort: Some("max".into()), max_tokens: Some(64), ..Default::default() }, &mut |_| {}, &cancel).await.unwrap();
    cli.chat(&msg, &CallOpts { model: Some("other-model".into()), ..Default::default() }, &mut |_| {}, &cancel).await.unwrap();
    let b = srv.bodies();
    assert_eq!((b[0]["max_tokens"].as_u64(), b[0]["reasoning_effort"].as_str()), (Some(2048), Some("low")), "覆写 > 全局");
    assert_eq!((b[1]["max_tokens"].as_u64(), b[1]["reasoning_effort"].as_str()), (Some(64), Some("high")), "显式给的 > 覆写（max → high）");
    assert_eq!((b[2]["max_tokens"].as_u64(), b[2]["reasoning_effort"].as_str()), (Some(4096), Some("high")), "别的模型用全局");
}

/// 网关不认 `reasoning_content`：点名时去掉再发一次，别的扩展字段不动；
/// 报「缺了 reasoning_content」时不去掉（那正是它要的），直接报错。
#[tokio::test]
async fn reasoning_content_downgrade() {
    let keys = MapKeys::with(&[("keystore:custom-relay", "mock-k")]);
    let cancel = CancellationToken::new();

    let srv = start(|req, _| if rc_count(&req.json()) > 0 { err400("Unrecognized field: reasoning_content") } else { sse_text(&["好"]) }).await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys.clone(), Timeouts::default());
    let out = cli.chat(&with_passback(), &CallOpts { reasoning_effort: Some("high".into()), ..Default::default() }, &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.text, "好");
    let b = srv.bodies();
    assert_eq!((b.len(), rc_count(&b[0]), rc_count(&b[1])), (2, 1, 0));
    assert_eq!(b[1]["reasoning_effort"], "high", "没点名的字段不动");

    let srv = start(|_, _| err400("Missing `reasoning_content` field in the assistant message")).await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys.clone(), Timeouts::default());
    let err = cli.chat(&with_passback(), &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap_err();
    assert!(matches!(err, soul_llm::LlmError::Http { status: 400, .. }), "{err}");
    assert!(srv.bodies().iter().all(|b| rc_count(b) == 1), "缺它的报错里不去掉它");

    // 原样发出：没有报错时一个字都不改
    let srv = start(|_, _| sse_text(&["好"])).await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys, Timeouts::default());
    cli.chat(&with_passback(), &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(srv.bodies()[0]["messages"][1]["reasoning_content"], "先看看目录");
}
