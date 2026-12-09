//! 关思考兼容（逐模型覆写 `disable_thinking_compat`，电脑端 2.5.0 `strictNoThinking`，client.mjs:851、1497-1515、1682-1715）
//! 和 openai 协议的轮内思考载荷（`ChatResult::thinking` / 请求侧 `__thinking`）。

mod mock;

use std::collections::BTreeMap;
use std::time::Duration;

use mock::*;
use serde_json::{Value, json};
use soul_llm::body::{ChatRequest, OffThinkingMode};
use soul_llm::model_profile::ModelOverride;
use soul_llm::{CallOpts, LlmError};
use tokio_util::sync::CancellationToken;

const RELAY: &str = "custom-relay";
const FLASH: &str = "deepseek-v4.1-flash";

fn hi() -> ChatRequest {
    ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }
}

fn off() -> CallOpts {
    CallOpts { reasoning_effort: Some("off".into()), ..Default::default() }
}

fn err400(msg: &str) -> Reply {
    json_reply(400, json!({"error": {"message": msg}}))
}

/// 带思考文字的 openai 流。
fn sse_with_reasoning(reasoning: &str, text: &str) -> Reply {
    let chunks = vec![
        format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"reasoning_content": reasoning}}]})),
        format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": text}}]})),
        "data: [DONE]\n\n".to_string(),
    ];
    Reply::Sse { chunks, delay: Duration::ZERO }
}

/// 打开了关思考兼容的客户端（中转站上的 DeepSeek V4.1 Flash）。
fn compat_client(base: &str, model: &str, compat: bool) -> soul_llm::LlmClient {
    let mut settings = settings_for(base, RELAY, model, "openai", true);
    let mut models = BTreeMap::new();
    models.insert(model.to_string(), ModelOverride { disable_thinking_compat: Some(compat), ..Default::default() });
    settings.model_overrides.insert(RELAY.into(), models);
    soul_llm::LlmClient::with_http(settings, MapKeys::with(&[("keystore:custom-relay", "test-fake-key")]), http(Default::default()))
}

fn mode_of(b: &Value) -> (Option<Value>, Option<Value>) {
    (b.get("reasoning_effort").cloned(), b.get("thinking").cloned())
}

/// 第一次就成功、没出思考：记住最初的写法（V4 / Flash 走中转站是 reasoning_effort: none）。
#[tokio::test]
async fn first_try_ok_remembers_initial_mode() {
    let srv = start(|_, _| sse_text(&["好"])).await;
    let cli = compat_client(&srv.url, FLASH, true);
    let cancel = CancellationToken::new();
    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    let prof = cli.resolve_profile(&off()).unwrap();
    assert!(prof.strict_no_thinking);
    assert_eq!(mode_of(&srv.bodies()[0]), (Some(json!("none")), None));
    assert_eq!(cli.remembered_off_thinking(&prof), Some(OffThinkingMode::ReasoningEffortNone));
    // 挡位不是 off 时不受影响
    cli.chat(&hi(), &CallOpts { reasoning_effort: Some("high".into()), ..Default::default() }, &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(mode_of(&srv.bodies()[1]), (Some(json!("high")), None));
}

/// 拒收 reasoning_effort：改发 thinking: disabled 成功 → 记住；下一次直接发 thinking: disabled，不再先吃 400。
#[tokio::test]
async fn rejects_effort_then_disabled_is_remembered() {
    let srv = start(|req, _| if req.json().get("reasoning_effort").is_some() { err400("unknown parameter: reasoning_effort") } else { sse_text(&["好"]) }).await;
    let cli = compat_client(&srv.url, FLASH, true);
    let cancel = CancellationToken::new();
    assert_eq!(cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap().text, "好");
    let b = srv.bodies();
    assert_eq!(b.len(), 2);
    assert_eq!(mode_of(&b[0]), (Some(json!("none")), None));
    assert_eq!(mode_of(&b[1]), (None, Some(json!({"type": "disabled"}))), "拒收 none 时改发 thinking: disabled");
    let prof = cli.resolve_profile(&off()).unwrap();
    assert_eq!(cli.remembered_off_thinking(&prof), Some(OffThinkingMode::ThinkingDisabled));

    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(srv.count(), 3, "记住了就不再先吃 400");
    assert_eq!(mode_of(&srv.bodies()[2]), (None, Some(json!({"type": "disabled"}))));
}

/// 两种写法都被拒：第三次什么都不发 → 成功 → 记住「不发」；下一次直接发标准报文。
#[tokio::test]
async fn rejects_both_then_omit_is_remembered() {
    let srv = start(|req, _| {
        let b = req.json();
        if b.get("reasoning_effort").is_some() {
            err400("unknown parameter: reasoning_effort")
        } else if b.get("thinking").is_some() {
            err400("unknown parameter: thinking")
        } else {
            sse_text(&["好"])
        }
    })
    .await;
    let cli = compat_client(&srv.url, FLASH, true);
    let cancel = CancellationToken::new();
    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    let b = srv.bodies();
    assert_eq!(b.len(), 3);
    assert_eq!(mode_of(&b[2]), (None, None));
    let prof = cli.resolve_profile(&off()).unwrap();
    assert_eq!(cli.remembered_off_thinking(&prof), Some(OffThinkingMode::Omit));
    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(srv.count(), 4);
    assert_eq!(mode_of(&srv.bodies()[3]), (None, None));
    assert!(srv.bodies()[3].get("stream_options").is_some(), "只省掉关思考字段，别的照发");
}

/// 收下了 reasoning_effort: none 却照样出思考：换成 thinking: disabled 记住；旧模型（非 V4 / Flash）默认发 thinking: disabled，
/// 出了思考也没有别的写法可换，不记。
#[tokio::test]
async fn reasoning_despite_off_switches_mode() {
    let srv = start(|_, _| sse_with_reasoning("还是想了", "好")).await;
    let cli = compat_client(&srv.url, FLASH, true);
    let cancel = CancellationToken::new();
    let out = cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.reasoning, "还是想了");
    let prof = cli.resolve_profile(&off()).unwrap();
    assert_eq!(cli.remembered_off_thinking(&prof), Some(OffThinkingMode::ThinkingDisabled));
    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(mode_of(&srv.bodies()[1]), (None, Some(json!({"type": "disabled"}))));

    let srv = start(|_, _| sse_with_reasoning("想", "好")).await;
    let cli = compat_client(&srv.url, "deepseek-chat", true);
    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(mode_of(&srv.bodies()[0]), (None, Some(json!({"type": "disabled"}))));
    assert_eq!(cli.remembered_off_thinking(&cli.resolve_profile(&off()).unwrap()), None);
}

/// 没开关思考兼容：照旧发 thinking: disabled，什么都不记；不是 DeepSeek 的模型挡位 off 时什么都不发。
#[tokio::test]
async fn without_compat_nothing_changes() {
    let srv = start(|_, _| sse_text(&["好"])).await;
    let cancel = CancellationToken::new();
    let cli = compat_client(&srv.url, FLASH, false);
    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(mode_of(&srv.bodies()[0]), (None, Some(json!({"type": "disabled"}))));
    assert_eq!(cli.remembered_off_thinking(&cli.resolve_profile(&off()).unwrap()), None);

    let cli = compat_client(&srv.url, "qwen3-max", true);
    cli.chat(&hi(), &off(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(mode_of(&srv.bodies()[1]), (None, None));
    assert_eq!(cli.remembered_off_thinking(&cli.resolve_profile(&off()).unwrap()), None);
}

/// 上下文超长的 400：不降级（不剥字段重发），原样报错交给上层压缩自愈。
#[tokio::test]
async fn context_overflow_is_not_swallowed() {
    let srv = start(|_, _| err400("This model's maximum context length is 131072 tokens. However, you requested 140000 tokens.")).await;
    let cli = compat_client(&srv.url, FLASH, true);
    let err = cli.chat(&hi(), &CallOpts { reasoning_effort: Some("high".into()), ..Default::default() }, &mut |_| {}, &CancellationToken::new()).await.unwrap_err();
    assert!(matches!(&err, LlmError::Http { status: 400, excerpt } if excerpt.contains("maximum context length")), "{err}");
    assert_eq!(srv.count(), 1);
}

/// openai 协议的轮内思考：回复有思考时给 openai 载荷；请求里 `__thinking`（openai 载荷）写成 reasoning_content，
/// 自带的 reasoning_content 优先；别的协议的载荷忽略；`__thinking` 一律不外发。
#[tokio::test]
async fn openai_thinking_payload_and_passback() {
    let srv = start(|_, seq| if seq == 0 { sse_with_reasoning("先想一想", "好") } else { sse_text(&["好"]) }).await;
    let cli = compat_client(&srv.url, FLASH, false);
    let cancel = CancellationToken::new();
    let high = CallOpts { reasoning_effort: Some("high".into()), ..Default::default() };
    let out = cli.chat(&hi(), &high, &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.thinking, Some(json!({"protocol": "openai", "reasoningContent": "先想一想"})));

    let call = json!([{"id": "c1", "type": "function", "function": {"name": "list_dir", "arguments": "{}"}}]);
    let req = ChatRequest {
        messages: vec![
            json!({"role": "user", "content": "看目录"}),
            json!({"role": "assistant", "content": "", "tool_calls": call, "__thinking": out.thinking}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "a.txt"}),
            json!({"role": "assistant", "content": "", "tool_calls": call, "reasoning_content": "自带的", "__thinking": {"protocol": "openai", "reasoningContent": "载荷里的"}}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "a.txt"}),
            json!({"role": "assistant", "content": [{"type": "text", "text": "块"}], "__thinking": {"protocol": "anthropic", "blocks": [{"type": "thinking", "thinking": "x", "signature": "s"}]}}),
            json!({"role": "user", "content": "继续"}),
        ],
        ..Default::default()
    };
    let out2 = cli.chat(&req, &high, &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out2.thinking, None, "没有思考文字就没有载荷");
    let b = &srv.bodies()[1];
    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs[1]["reasoning_content"], "先想一想", "openai 载荷写成 reasoning_content");
    assert_eq!(msgs[3]["reasoning_content"], "自带的", "自带的优先");
    assert!(msgs[5].get("reasoning_content").is_none(), "别的协议的载荷忽略");
    assert_eq!(msgs[5]["content"], "块");
    assert!(!String::from_utf8_lossy(&srv.captured()[1].body).contains("__thinking"), "__thinking 不外发");
}
