//! 实网测试：anthropic、gemini 两种协议经 SSLL 中转站跑通（只在本机手动跑，平时不跑）。
//!
//! ```text
//! $env:SOUL_TEST_SSLL_KEY = '<你的 key>'          # 只在当前终端里设，用完关掉终端
//! cargo test -p soul-llm --test live_anthropic_gemini -- --ignored --nocapture
//! ```
//!
//! 可选：`SOUL_TEST_SSLL_BASE`（默认 https://api2.ssll.asia）、`SOUL_TEST_SSLL_GEMINI_BASE`（默认 `<BASE>/v1beta`）、
//! `SOUL_TEST_ANTHROPIC_MODEL`（默认 claude-haiku-4-5）、`SOUL_TEST_GEMINI_MODEL`（默认 gemini-3.8-flash）。
//! key 不打印、不落盘；输出里只有回复文字摘要和用量。上游会额外注入约 5 千 token 的系统提示，所以不断言具体 token 数。

mod mock;

use std::time::Instant;

use mock::*;
use serde_json::{Value, json};
use soul_llm::body::ChatRequest;
use soul_llm::{CallOpts, ChatResult, LlmClient};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const PROVIDER: &str = "ssll-live";

fn key() -> Option<Zeroizing<String>> {
    match std::env::var("SOUL_TEST_SSLL_KEY") {
        Ok(k) if !k.trim().is_empty() => Some(Zeroizing::new(k.trim().to_string())),
        _ => {
            println!("跳过：没有设置 SOUL_TEST_SSLL_KEY");
            None
        }
    }
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| default.to_string())
}

fn base() -> String {
    env_or("SOUL_TEST_SSLL_BASE", "https://api2.ssll.asia").trim_end_matches('/').to_string()
}

fn live_client(protocol: &str, base: &str, model: &str, key: &str) -> LlmClient {
    let slot = format!("keystore:{PROVIDER}");
    let keys = MapKeys::with(&[(slot.as_str(), key)]);
    LlmClient::with_http(settings_for(base, PROVIDER, model, protocol, true), keys, http(Default::default()))
}

/// 只打印前 80 个字，免得刷屏。
fn brief(s: &str) -> String {
    let t: String = s.chars().take(80).collect();
    t.replace('\n', " ")
}

fn report(label: &str, r: &ChatResult, ms: u128) {
    println!(
        "[{label}] {ms} 毫秒；正文：{}；思考 {} 字；工具调用 {:?}；载荷 {}",
        brief(&r.text),
        r.reasoning.chars().count(),
        r.tool_calls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        r.thinking.as_ref().and_then(|t| t.get("protocol")).and_then(Value::as_str).unwrap_or("无"),
    );
    if let Some(u) = &r.usage {
        println!("[{label}] 用量：输入 {:?}，输出 {:?}，缓存命中 {}，思考 {:?}", u.input_tokens, u.output_tokens, u.cache_read_tokens, u.reasoning_tokens);
    }
}

async fn chat(cli: &LlmClient, req: &ChatRequest, effort: &str, label: &str) -> ChatResult {
    let opts = CallOpts { reasoning_effort: Some(effort.into()), max_tokens: Some(2048), ..Default::default() };
    let t0 = Instant::now();
    let r = cli.chat_retry(req, &opts, &mut |_| {}, &CancellationToken::new(), 2).await;
    match r {
        Ok(r) => {
            report(label, &r, t0.elapsed().as_millis());
            r
        }
        // 错误文本已经脱敏（safe_error_text / provider_error_excerpt），不含 key
        Err(e) => panic!("[{label}] 调用失败：{e}"),
    }
}

fn time_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "get_time",
        "description": "查询当前时间，返回 ISO 8601 字符串。",
        "parameters": {"type": "object", "properties": {"city": {"type": "string", "description": "城市名"}}, "required": ["city"]}
    }})
}

/// 普通对话 → 开思考调工具并把思考载荷回传 → 关思考。
async fn run(protocol: &str, base: &str, model: &str, key: &str) {
    let cli = live_client(protocol, base, model, key);
    println!("== {protocol} / {model} @ {}", cli.endpoint(&cli.resolve_profile(&CallOpts::default()).unwrap()));

    // 1. 普通对话
    let hello = ChatRequest { messages: vec![json!({"role": "user", "content": "用一句话打个招呼。"})], ..Default::default() };
    let r = chat(&cli, &hello, "", &format!("{protocol} 普通")).await;
    assert!(!r.text.trim().is_empty(), "回复为空");
    assert!(r.usage.as_ref().and_then(|u| u.input_tokens).unwrap_or(0) > 0, "应该记到输入用量");

    // 2. 开思考：模型调工具，拿到思考载荷；第二步把载荷挂回 assistant 上（__thinking）连同工具结果一起发
    let ask = vec![
        json!({"role": "system", "content": "需要时间信息时必须调用 get_time 工具，不要自己编。"}),
        json!({"role": "user", "content": "北京现在几点？请先调用工具查询。"}),
    ];
    let step1 = ChatRequest { messages: ask.clone(), tools: vec![time_tool()], tail: None };
    let r1 = chat(&cli, &step1, "low", &format!("{protocol} 思考·第一步")).await;
    assert!(!r1.tool_calls.is_empty(), "应该调用 get_time");
    let payload = r1.thinking.clone().expect("开思考时应拿到协议原样的思考载荷");
    assert_eq!(payload["protocol"], protocol);
    let mut msgs = ask;
    let calls: Vec<Value> = r1
        .tool_calls
        .iter()
        .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args.to_string()}}))
        .collect();
    msgs.push(json!({"role": "assistant", "content": r1.text, "tool_calls": calls, "__thinking": payload}));
    for c in &r1.tool_calls {
        msgs.push(json!({"role": "tool", "tool_call_id": c.id, "content": "{\"now\":\"2026-12-09T10:30:00+08:00\"}"}));
    }
    let step2 = ChatRequest { messages: msgs, tools: vec![time_tool()], tail: None };
    let prof = cli.resolve_profile(&CallOpts { reasoning_effort: Some("low".into()), ..Default::default() }).unwrap();
    assert!(!cli.build_body(&step2, &prof).body.to_string().contains("__thinking"), "__thinking 不外发");
    let r2 = chat(&cli, &step2, "low", &format!("{protocol} 思考·第二步")).await;
    assert!(!r2.text.trim().is_empty() || !r2.tool_calls.is_empty(), "第二步应有回复");

    // 3. 关思考
    let r3 = chat(&cli, &hello, "off", &format!("{protocol} 关思考")).await;
    assert!(!r3.text.trim().is_empty(), "回复为空");
    assert!(r3.reasoning.is_empty(), "关思考时不应有思考文字");
}

#[tokio::test]
#[ignore = "实网测试：需要 SOUL_TEST_SSLL_KEY，只在本机手动跑"]
async fn live_anthropic() {
    let Some(key) = key() else { return };
    let model = env_or("SOUL_TEST_ANTHROPIC_MODEL", "claude-haiku-4-5");
    run("anthropic", &base(), &model, key.as_str()).await;
}

#[tokio::test]
#[ignore = "实网测试：需要 SOUL_TEST_SSLL_KEY，只在本机手动跑"]
async fn live_gemini() {
    let Some(key) = key() else { return };
    let model = env_or("SOUL_TEST_GEMINI_MODEL", "gemini-3.8-flash");
    let gemini_base = env_or("SOUL_TEST_SSLL_GEMINI_BASE", &format!("{}/v1beta", base()));
    run("gemini", &gemini_base, &model, key.as_str()).await;
}
