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
    if protocol == "gemini" {
        gemini_raw_probe(&cli, &step1, key).await;
    }
    let r1 = chat(&cli, &step1, "low", &format!("{protocol} 思考·第一步")).await;
    assert!(!r1.tool_calls.is_empty(), "应该调用 get_time");
    // anthropic 必须拿到带签名的思考块；gemini 经中转站时上游可能把 thought / thoughtSignature 剥掉：
    // 有载荷就必须是本协议、并且下面原样回传；没有就跳过回传这一段（打印提示，不算失败）
    let payload = match (protocol, r1.thinking.clone()) {
        (_, Some(p)) => Some(p),
        ("gemini", None) => {
            println!("[gemini 思考·第一步] 回复里没有 thoughtSignature（见上面的原始部件键名），跳过思考回传这一段");
            None
        }
        _ => panic!("开思考时应拿到协议原样的思考载荷"),
    };
    if let Some(p) = &payload {
        assert_eq!(p["protocol"], protocol);
    }
    let mut msgs = ask;
    let calls: Vec<Value> = r1
        .tool_calls
        .iter()
        .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args.to_string()}}))
        .collect();
    let mut assistant = json!({"role": "assistant", "content": r1.text, "tool_calls": calls});
    if let Some(p) = payload {
        assistant["__thinking"] = p;
    }
    msgs.push(assistant);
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

/// gemini 排查用：用同一个请求体发一次非流式 generateContent，只打印生成配置和回复里各部件的**键名**
/// （text / functionCall / thought / thoughtSignature …），不打印任何值，也不打印请求头。
async fn gemini_raw_probe(cli: &LlmClient, req: &ChatRequest, key: &str) {
    let prof = cli.resolve_profile(&CallOpts { reasoning_effort: Some("low".into()), max_tokens: Some(2048), ..Default::default() }).unwrap();
    let wire = cli.build_body(req, &prof);
    println!("[gemini 原始] 请求的 generationConfig：{}", wire.body.get("generationConfig").cloned().unwrap_or(Value::Null));
    let url = cli.endpoint(&prof).replace(":streamGenerateContent?alt=sse", ":generateContent");
    let mut k = http::HeaderValue::from_str(key).expect("key 能放进请求头");
    k.set_sensitive(true);
    let headers = vec![(http::header::CONTENT_TYPE, http::HeaderValue::from_static("application/json")), (http::HeaderName::from_static("x-goog-api-key"), k)];
    let body = bytes::Bytes::from(serde_json::to_vec(&wire.body).unwrap());
    let cancel = CancellationToken::new();
    let sent = match http(Default::default()).send(http::Method::POST, &url, headers, body, &cancel).await {
        Ok(s) => s,
        Err(e) => return println!("[gemini 原始] 发送失败：{e}"),
    };
    let status = sent.status;
    let raw = sent.read_limited(4 * 1024 * 1024, &cancel).await.ok().and_then(|r| r.ok()).unwrap_or_default();
    let v: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    let parts: Vec<Vec<String>> = v
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .map(|ps| ps.iter().map(|p| p.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default()).collect())
        .unwrap_or_default();
    let usage_keys: Vec<String> = v.get("usageMetadata").and_then(Value::as_object).map(|o| o.keys().cloned().collect()).unwrap_or_default();
    println!("[gemini 原始] HTTP {status}；各部件的键名：{parts:?}；usageMetadata 的键名：{usage_keys:?}");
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
