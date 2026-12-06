//! 遇到 HTTP 400 时的定向降级（DESIGN.md §2.11；对照仓库 `client.mjs:1214-1278` 和
//! `p0-core-fixes-regression.test.mjs` 任务 5b-2）。

mod mock;

use mock::*;
use serde_json::{Value, json};
use soul_llm::body::ChatRequest;
use soul_llm::http::Timeouts;
use soul_llm::{CallOpts, LlmError};
use tokio_util::sync::CancellationToken;

fn hi() -> ChatRequest {
    ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }
}

fn effort(e: &str) -> CallOpts {
    CallOpts { reasoning_effort: Some(e.into()), ..Default::default() }
}

fn has(b: &Value, k: &str) -> bool {
    b.get(k).is_some()
}

fn err400(msg: &str) -> Reply {
    json_reply(400, json!({"error": {"message": msg}}))
}

/// 只去掉报错里点名的字段；最多 2 轮；一个都没点名就全去掉；不是 400 不降级。
#[tokio::test]
async fn targeted_max_two_rounds() {
    let keys = MapKeys::with(&[("keystore:custom-relay", "mock-k"), ("keystore:openai", "mock-k")]);
    let cancel = CancellationToken::new();

    // ① 只点名 stream_options：只去掉它，思考参数原样保留
    let srv = start(|req, _| {
        if req.json().get("stream_options").is_some() {
            err400("Unrecognized request argument supplied: stream_options")
        } else {
            sse_text(&["好"])
        }
    })
    .await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys.clone(), Timeouts::default());
    let out = cli.chat(&hi(), &effort("high"), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.text, "好");
    let b = srv.bodies();
    assert_eq!(b.len(), 2);
    assert!(has(&b[0], "stream_options") && has(&b[0], "reasoning_effort"));
    assert!(!has(&b[1], "stream_options"));
    assert_eq!(b[1]["reasoning_effort"], "high", "没点名的字段不动");

    // ② 每次只拒一个字段：最多降级 2 轮，第 3 次的 400 直接报错
    let srv = start(|req, _| {
        let b = req.json();
        for k in ["reasoning_effort", "prompt_cache_key", "stream_options"] {
            if b.get(k).is_some() {
                return err400(&format!("unknown field: {k}"));
            }
        }
        sse_text(&["不该走到这里"])
    })
    .await;
    let mut settings = soul_llm::ClientSettings {
        prompt_cache_key: Some("cache-k".into()),
        ..client(&srv.url, "openai", "o4-mini", true, keys.clone(), Timeouts::default()).settings()
    };
    settings.reasoning_effort = Some("max".into());
    let cli = soul_llm::LlmClient::with_http(settings, keys.clone(), http(Timeouts::default()));
    let err = cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap_err();
    assert!(matches!(&err, LlmError::Http { status: 400, excerpt } if excerpt.contains("stream_options")), "{err}");
    let b = srv.bodies();
    assert_eq!(b.len(), 3, "原始一次 + 最多降级重发 2 次");
    assert!(has(&b[0], "reasoning_effort") && has(&b[0], "prompt_cache_key") && has(&b[0], "stream_options"));
    assert!(!has(&b[1], "reasoning_effort") && has(&b[1], "prompt_cache_key"));
    assert!(!has(&b[2], "prompt_cache_key") && has(&b[2], "stream_options"));
    assert!(!has(&b[1], "thinking"), "不是 DeepSeek，不改发 thinking");

    // ③ 简陋网关只回 bad request：一个都没点名，全部去掉再试一次；还是 400 就报错
    let srv = start(|_, _| err400("bad request")).await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys.clone(), Timeouts::default());
    assert!(matches!(cli.chat(&hi(), &effort("high"), &mut |_| {}, &cancel).await, Err(LlmError::Http { status: 400, .. })));
    let b = srv.bodies();
    assert_eq!(b.len(), 2);
    for k in ["stream_options", "reasoning_effort", "thinking", "prompt_cache_key"] {
        assert!(!has(&b[1], k), "第二次应去掉全部扩展字段：{k}");
    }

    // ④ 报错没点名、但说了 unsupported：一轮全去掉，然后成功
    let srv = start(|req, _| {
        let b = req.json();
        if b.get("stream_options").is_some() || b.get("reasoning_effort").is_some() {
            err400("unsupported parameter in request")
        } else {
            sse_text(&["好"])
        }
    })
    .await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys.clone(), Timeouts::default());
    assert_eq!(cli.chat(&hi(), &effort("low"), &mut |_| {}, &cancel).await.unwrap().text, "好");
    assert_eq!(srv.count(), 2);

    // ⑤ 不是 400（422）：不降级，原样报错
    let srv = start(|_, _| json_reply(422, json!({"error": {"message": "unknown field: stream_options"}}))).await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", true, keys.clone(), Timeouts::default());
    assert!(matches!(cli.chat(&hi(), &effort("low"), &mut |_| {}, &cancel).await, Err(LlmError::Http { status: 422, .. })));
    assert_eq!(srv.count(), 1);

    // ⑥ 400 但请求体里没有任何扩展字段：不降级
    let srv = start(|_, _| err400("unknown field: stream_options")).await;
    let cli = client(&srv.url, "custom-relay", "deepseek-chat", false, keys, Timeouts::default());
    assert!(matches!(cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &cancel).await, Err(LlmError::Http { status: 400, .. })));
    assert_eq!(srv.count(), 1);
}

/// DeepSeek 特例：报错只点名 reasoning_effort 时，改发一次 thinking: enabled；thinking 也被拒就彻底去掉。
#[tokio::test]
async fn deepseek_effort_special_case() {
    let keys = MapKeys::with(&[("keystore:custom-relay", "mock-k"), ("keystore:my-relay", "mock-k")]);
    let cancel = CancellationToken::new();

    // A：拒 reasoning_effort，改发 thinking 后成功
    let srv = start(|req, _| {
        if req.json().get("reasoning_effort").is_some() {
            err400("unknown parameter: reasoning_effort")
        } else {
            openai_json("回退到 thinking 成功")
        }
    })
    .await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", false, keys.clone(), Timeouts::default());
    assert_eq!(cli.chat(&hi(), &effort("medium"), &mut |_| {}, &cancel).await.unwrap().text, "回退到 thinking 成功");
    let b = srv.bodies();
    assert_eq!(b.len(), 2);
    assert_eq!(b[0]["reasoning_effort"], "medium");
    assert!(!has(&b[1], "reasoning_effort"));
    assert_eq!(b[1]["thinking"], json!({"type": "enabled"}));

    // B：thinking 也被拒：第三次两个都不带
    let srv = start(|req, _| {
        let b = req.json();
        if b.get("reasoning_effort").is_some() {
            err400("unknown parameter: reasoning_effort")
        } else if b.get("thinking").is_some() {
            err400("unknown parameter: thinking")
        } else {
            openai_json("彻底剥离成功")
        }
    })
    .await;
    let cli = client(&srv.url, "custom-relay", "deepseek-v4.1-flash", false, keys.clone(), Timeouts::default());
    assert_eq!(cli.chat(&hi(), &effort("high"), &mut |_| {}, &cancel).await.unwrap().text, "彻底剥离成功");
    let b = srv.bodies();
    assert_eq!(b.len(), 3);
    assert_eq!(b[0]["reasoning_effort"], "high");
    assert_eq!(b[1]["thinking"], json!({"type": "enabled"}));
    assert!(!has(&b[2], "reasoning_effort") && !has(&b[2], "thinking"));

    // C：不是 DeepSeek 的模型，同样的报错不改发 thinking
    let srv = start(|req, _| {
        if req.json().get("reasoning_effort").is_some() { err400("unknown parameter: reasoning_effort") } else { openai_json("好") }
    })
    .await;
    let cli = client(&srv.url, "my-relay", "qwen3-max", false, keys, Timeouts::default());
    assert_eq!(cli.chat(&hi(), &effort("medium"), &mut |_| {}, &cancel).await.unwrap().text, "好");
    let b = srv.bodies();
    assert_eq!(b.len(), 2);
    assert!(!has(&b[1], "thinking") && !has(&b[1], "reasoning_effort"));
}
