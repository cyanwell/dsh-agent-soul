//! 实网测试（DESIGN.md §8 P2）：只在本机手动跑，平时不跑。
//!
//! ```text
//! $env:SOUL_TEST_DEEPSEEK_KEY = '<你的 key>'          # 只在当前终端里设，用完关掉终端
//! cargo test -p soul-llm --test live_deepseek -- --ignored --nocapture
//! ```
//!
//! 可选 `SOUL_TEST_DEEPSEEK_MODEL`（默认 deepseek-chat）、`SOUL_TEST_DEEPSEEK_BASE`（默认官方 https://api.deepseek.com；
//! 走 OpenAI 兼容中转站时填到 `/v1` 为止，比如 `https://relay.example.com/v1`）。key 不打印、不落盘。
//! 会把这次的原始流录到 `target/tmp/live/deepseek-stream.sse`（流里没有 key），以后可以做成解析测试的样本。

mod mock;

use std::time::Instant;

use bytes::Bytes;
use http::Method;
use http::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use mock::*;
use serde_json::json;
use soul_llm::body::{ChatRequest, build_openai_body};
use soul_llm::http::{Http, Resolver, Timeouts};
use soul_llm::probe::{ProbeOutcome, ProbeRequest, SavedKey, probe_guard, probe_models};
use soul_llm::{CallOpts, LlmError};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

#[tokio::test]
#[ignore = "实网测试：需要 SOUL_TEST_DEEPSEEK_KEY，只在本机手动跑"]
async fn live_deepseek() {
    let key = Zeroizing::new(std::env::var("SOUL_TEST_DEEPSEEK_KEY").expect("先在当前终端设置环境变量 SOUL_TEST_DEEPSEEK_KEY"));
    let model = std::env::var("SOUL_TEST_DEEPSEEK_MODEL").unwrap_or_else(|_| "deepseek-chat".into());
    let base = std::env::var("SOUL_TEST_DEEPSEEK_BASE").ok().map(|s| s.trim().trim_end_matches('/').to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "https://api.deepseek.com".into());
    println!("endpoint：{base}");
    let cancel = CancellationToken::new();

    // 1. 探测模型清单
    let resolver = Resolver::new(std::sync::Arc::new(soul_llm::http::SystemLookup), Some(probe_guard));
    let probe_http = Http::new(soul_llm::tls_client_config().unwrap(), resolver.clone(), Timeouts::default());
    let req = ProbeRequest { protocol: "openai".into(), base_url: base.clone(), api_key: Some(key.clone()), provider: None };
    let mut never = |_: &str| -> Result<Option<SavedKey>, LlmError> { Ok(None) };
    let out = probe_models(&probe_http, &resolver, &req, &mut never, &cancel).await.unwrap();
    match &out {
        ProbeOutcome::Ok { models, .. } => println!("探测到 {} 个模型：{models:?}", models.len()),
        ProbeOutcome::Failed { error, hint, .. } => panic!("探测失败：{error}（{hint:?}）"),
    }

    // 2. 流式对话（思考关闭），文字不为空、用量记到了
    let keys = MapKeys::with(&[("keystore:deepseek-official", key.as_str())]);
    let cli = client(&base, "deepseek-official", &model, true, keys, Timeouts::default());
    let chat = ChatRequest { messages: vec![json!({"role": "user", "content": "用一句话打个招呼。"})], ..Default::default() };
    let opts = CallOpts { reasoning_effort: Some("off".into()), max_tokens: Some(64), ..Default::default() };
    let t0 = Instant::now();
    let mut chunks = 0;
    let r = cli.chat_retry(&chat, &opts, &mut |_| chunks += 1, &cancel, 3).await.unwrap();
    println!("模型 {model} 回复（{} 毫秒，{chunks} 个增量）：{}", t0.elapsed().as_millis(), r.text);
    assert!(!r.text.trim().is_empty() || !r.reasoning.is_empty(), "回复为空");
    let u = r.usage.expect("流里应该带 usage");
    println!("用量：输入 {:?}，输出 {:?}，缓存命中 {}，命中率 {}", u.input_tokens, u.output_tokens, u.cache_read_tokens, u.cache_hit_ratio);
    assert!(u.input_tokens.unwrap_or(0) > 0);

    // 3. 录一份原始流
    let prof = cli.resolve_profile(&opts).unwrap();
    let body = build_openai_body(&chat, &prof, true, false).body;
    let mut auth = HeaderValue::from_str(&format!("Bearer {}", key.as_str())).unwrap();
    auth.set_sensitive(true);
    let headers = vec![(CONTENT_TYPE, HeaderValue::from_static("application/json")), (AUTHORIZATION, auth)];
    let mut sent = mock::http(Timeouts::default())
        .send(Method::POST, &format!("{base}/chat/completions"), headers, Bytes::from(body.to_string()), &cancel)
        .await
        .unwrap();
    assert!(sent.ok(), "HTTP {}", sent.status);
    let mut raw = Vec::new();
    while let Some(c) = sent.next_chunk(&cancel).await.unwrap() {
        raw.extend_from_slice(&c);
    }
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("live");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("deepseek-stream.sse");
    std::fs::write(&file, &raw).unwrap();
    println!("原始流 {} 字节已录到 {}", raw.len(), file.display());
}
