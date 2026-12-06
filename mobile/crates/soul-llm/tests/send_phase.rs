//! 请求失败按发出前后区分，以及重试口径（DESIGN.md §2.11；对照仓库 `outbox.mjs:107-151`、`client.mjs` 的 `chatRetry`）。

mod mock;

use std::time::{Duration, Instant};

use mock::*;
use serde_json::json;
use soul_llm::body::ChatRequest;
use soul_llm::http::Timeouts;
use soul_llm::sse::Delta;
use soul_llm::{CallOpts, LlmError, SendPhase};
use tokio_util::sync::CancellationToken;

fn hi() -> ChatRequest {
    ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }
}

fn phase(e: &LlmError) -> Option<SendPhase> {
    match e {
        LlmError::Network { phase, .. } => Some(*phase),
        _ => None,
    }
}

/// 发出前就失败的可以退避重试；发出后结果不明的记为 unconfirmed，永不自动重试。
#[tokio::test]
async fn before_send_retryable_after_send_unconfirmed() {
    let keys = MapKeys::with(&[("keystore:p", "mock-k")]);
    let cancel = CancellationToken::new();
    let opts = CallOpts::default();

    // ① 发出前：连接被拒 → BeforeSend，按 400ms、800ms 退避重试，一共 3 次
    let base = format!("http://127.0.0.1:{}", closed_port());
    let cli = client(&base, "p", "m", true, keys.clone(), Timeouts::default());
    let t0 = Instant::now();
    let err = cli.chat_retry(&hi(), &opts, &mut |_| {}, &cancel, 3).await.unwrap_err();
    assert_eq!(phase(&err), Some(SendPhase::BeforeSend), "{err}");
    assert!(err.retryable() && !err.unconfirmed());
    assert_eq!(cli.stats().calls, 3, "发出前的失败要重试");
    assert!(t0.elapsed() >= Duration::from_millis(1200), "退避 400 + 800 毫秒，实际 {:?}", t0.elapsed());

    // ② 发出后：服务器读完请求就断开 → AfterSend，不重试
    let srv = start(|_, _| Reply::CloseWithoutResponse).await;
    let cli = client(&srv.url, "p", "m", true, keys.clone(), Timeouts::default());
    let err = cli.chat_retry(&hi(), &opts, &mut |_| {}, &cancel, 3).await.unwrap_err();
    assert_eq!(phase(&err), Some(SendPhase::AfterSend), "{err}");
    assert!(err.unconfirmed() && !err.retryable());
    assert_eq!(srv.count(), 1, "结果不明的请求绝不自动重发");

    // ③ 发出后：流读到一半断了 → AfterSend；断之前收到的增量已经交给调用方
    let srv = start(|_, _| Reply::SseThenDrop {
        chunks: vec![format!("data: {}\n\n", json!({"choices": [{"delta": {"content": "半"}}]}))],
    })
    .await;
    let cli = client(&srv.url, "p", "m", true, keys.clone(), Timeouts::default());
    let mut got = Vec::new();
    let err = cli.chat_retry(&hi(), &opts, &mut |d| got.push(d), &cancel, 3).await.unwrap_err();
    assert_eq!(phase(&err), Some(SendPhase::AfterSend), "{err}");
    assert_eq!(got, [Delta::Text("半".into())]);
    assert_eq!(srv.count(), 1);

    // ④ 发出后：一直等不到响应头 → AfterSend
    let srv = start(|_, _| Reply::Hang).await;
    let short = Timeouts { headers: Duration::from_millis(300), ..Timeouts::default() };
    let cli = client(&srv.url, "p", "m", true, keys.clone(), short);
    let err = cli.chat_retry(&hi(), &opts, &mut |_| {}, &cancel, 3).await.unwrap_err();
    assert_eq!(phase(&err), Some(SendPhase::AfterSend), "{err}");
    assert!(err.to_string().contains("等响应超时"), "{err}");
    assert_eq!(srv.count(), 1);

    // ⑤ 发出后：两块数据之间停太久 → AfterSend
    let srv = start(|_, _| Reply::Sse {
        chunks: vec![
            format!("data: {}\n\n", json!({"choices": [{"delta": {"content": "一"}}]})),
            format!("data: {}\n\n", json!({"choices": [{"delta": {"content": "二"}}]})),
        ],
        delay: Duration::from_millis(600),
    })
    .await;
    let idle = Timeouts { idle: Duration::from_millis(200), ..Timeouts::default() };
    let cli = client(&srv.url, "p", "m", true, keys, idle);
    let err = cli.chat_retry(&hi(), &opts, &mut |_| {}, &cancel, 3).await.unwrap_err();
    assert_eq!(phase(&err), Some(SendPhase::AfterSend), "{err}");
    assert_eq!(srv.count(), 1);
}

/// 4xx 里只重试 429；5xx 重试；中止、未配置不重试；免 key 端点给占位 key。
#[tokio::test]
async fn retry_policy_and_preflight() {
    let keys = MapKeys::with(&[("keystore:p", "mock-k")]);
    let cancel = CancellationToken::new();
    let opts = CallOpts::default();
    for (status, want_hits) in [(429u16, 3usize), (500, 3), (503, 3), (401, 1), (404, 1)] {
        let srv = start(move |_, _| json_reply(status, json!({"error": {"message": "x"}}))).await;
        let cli = client(&srv.url, "p", "m", true, keys.clone(), Timeouts::default());
        let err = cli.chat_retry(&hi(), &opts, &mut |_| {}, &cancel, 3).await.unwrap_err();
        assert!(matches!(err, LlmError::Http { status: s, .. } if s == status), "{err}");
        assert_eq!(srv.count(), want_hits, "HTTP {status}");
    }

    // 取消：等响应时被取消，立刻返回 Cancelled，不重试
    let srv = start(|_, _| Reply::Hang).await;
    let cli = client(&srv.url, "p", "m", true, keys.clone(), Timeouts::default());
    let c2 = CancellationToken::new();
    let trigger = c2.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        trigger.cancel();
    });
    let t0 = Instant::now();
    assert!(matches!(cli.chat_retry(&hi(), &opts, &mut |_| {}, &c2, 3).await, Err(LlmError::Cancelled)));
    assert!(t0.elapsed() < Duration::from_secs(3));
    assert_eq!(srv.count(), 1);

    // 未配置：没有 key 又不是免 key 的地址，发出前就失败，一个请求都不发
    let srv = start(|_, _| sse_text(&["不该到这里"])).await;
    let remote_like = format!("{}/v1", srv.url.replace("127.0.0.1", "localhost.example"));
    let cli = client(&remote_like, "p", "m", true, MapKeys::with(&[]), Timeouts::default());
    let err = cli.chat_retry(&hi(), &opts, &mut |_| {}, &cancel, 3).await.unwrap_err();
    assert!(matches!(err, LlmError::NotConfigured(_)), "{err}");
    assert_eq!((cli.stats().calls, srv.count()), (1, 0));

    // 免 key：回环地址上的服务不用 key，发占位的 Bearer local
    let srv = start(|_, _| sse_text(&["好"])).await;
    let cli = client(&srv.url, "my-local", "qwen3:14b", true, MapKeys::with(&[]), Timeouts::default());
    assert_eq!(cli.chat(&hi(), &opts, &mut |_| {}, &cancel).await.unwrap().text, "好");
    assert_eq!(srv.captured()[0].header("authorization"), Some("Bearer local"));

    // 有 key：Bearer 带上真 key；用量按次记下
    let srv = start(|_, _| sse_text(&["你", "好"])).await;
    let cli = client(&srv.url, "p", "m", true, keys, Timeouts::default());
    let out = cli.chat(&hi(), &opts, &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.text, "你好");
    assert_eq!(srv.captured()[0].header("authorization"), Some("Bearer mock-k"));
    assert_eq!(out.usage.unwrap().output_tokens, Some(2));
    assert_eq!(cli.stats().usage.unwrap().output_tokens, Some(2));
}
