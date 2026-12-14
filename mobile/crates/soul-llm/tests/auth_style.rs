//! FFI 17（UI-CONTRACT §1.17 G）：供应商的鉴权写法和温度走到线上。
//! - `query`：key 只出现在请求地址的 `key=` 参数里，不带鉴权头；上游报错回显地址时，错误文本里绝不含 key；
//! - `api-key`：`api-key: <key>` 头；`none`：什么鉴权都不发；
//! - 温度：供应商自己配的进请求体，调用方显式给的优先，没配是 0.7。

mod mock;

use mock::*;
use serde_json::json;
use soul_llm::body::ChatRequest;
use soul_llm::http::Timeouts;
use soul_llm::{CallOpts, ClientSettings, LlmClient};
use tokio_util::sync::CancellationToken;

const KEY: &str = "fake-EXAMPLE-query-key/9+";
const KEY_ESCAPED: &str = "fake-EXAMPLE-query-key%2F9%2B";

fn hi() -> ChatRequest {
    ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() }
}

fn settings(base: &str, protocol: &str, style: Option<&str>, temperature: Option<f64>) -> ClientSettings {
    let mut s = settings_for(base, "my-relay", "relay-model", protocol, true);
    s.providers[0].auth_style = style.map(str::to_string);
    s.providers[0].temperature = temperature;
    s
}

fn client_with(s: ClientSettings) -> LlmClient {
    LlmClient::with_http(s, MapKeys::with(&[("keystore:my-relay", KEY)]), http(Timeouts::default()))
}

/// query：key 只在地址里；401 回显整条地址（含转义和未转义的 key）时，错误文本、Debug 输出、运行统计里都没有 key。
#[tokio::test]
async fn query_key_never_leaks_into_errors() {
    let srv = start(|req, _| {
        let echo = format!("invalid key for {} (raw {KEY}) key={KEY}", req.path);
        json_reply(401, json!({"error": {"message": echo}}))
    })
    .await;
    for proto in ["openai", "gemini", "anthropic"] {
        let cli = client_with(settings(&srv.url, proto, Some("query"), None));
        let err = cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap_err();
        let text = format!("{err} {err:?} {:?}", cli.stats().last_error);
        assert!(!text.contains(KEY) && !text.contains(KEY_ESCAPED) && !text.contains("query-key"), "{proto}：{text}");
        assert!(text.contains("401"), "{text}");
    }
    for req in srv.captured() {
        assert!(req.path.contains(&format!("key={KEY_ESCAPED}")), "key 在查询参数里：{}", req.path);
        for h in ["authorization", "x-api-key", "x-goog-api-key", "api-key"] {
            assert_eq!(req.header(h), None, "query 写法不带鉴权头 {h}");
        }
    }
    // 成功的请求照样带上 key 参数（gemini 流式端点本来就有 ?alt=sse）
    let ok = start(|_, _| sse_text(&["好"])).await;
    let cli = client_with(settings(&ok.url, "gemini", Some("query"), None));
    let _ = cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await;
    assert!(ok.captured()[0].path.ends_with(&format!(":streamGenerateContent?alt=sse&key={KEY_ESCAPED}")), "{}", ok.captured()[0].path);
}

/// api-key 头、none 不发鉴权（也不要求 key）、openai 的 x-api-key 写法。
#[tokio::test]
async fn api_key_and_none_styles() {
    let srv = start(|_, _| sse_text(&["好"])).await;
    let cli = client_with(settings(&srv.url, "openai", Some("api-key"), None));
    cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    let cli = client_with(settings(&srv.url, "openai", Some("x-api-key"), None));
    cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    // none：配置里连 key 引用都没有，也照样发出去
    let mut s = settings(&srv.url, "openai", Some("none"), None);
    s.providers[0].key_ref = None;
    let cli = LlmClient::with_http(s, MapKeys::with(&[]), http(Timeouts::default()));
    assert!(cli.resolve_profile(&CallOpts::default()).unwrap().keyless());
    cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    let c = srv.captured();
    assert_eq!((c[0].header("api-key"), c[0].header("authorization")), (Some(KEY), None));
    assert_eq!((c[1].header("x-api-key"), c[1].header("authorization")), (Some(KEY), None));
    for h in ["authorization", "x-api-key", "api-key"] {
        assert_eq!(c[2].header(h), None, "none 不发 {h}");
    }
    assert!(!c[2].path.contains("key="));
}

/// 温度：供应商配的进请求体；调用方显式给的优先；没配是 0.7。
#[tokio::test]
async fn provider_temperature_reaches_the_wire() {
    let srv = start(|_, _| sse_text(&["好"])).await;
    let cli = client_with(settings(&srv.url, "openai", None, Some(1.25)));
    cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    cli.chat(&hi(), &CallOpts { temperature: Some(0.1), ..Default::default() }, &mut |_| {}, &CancellationToken::new()).await.unwrap();
    let cli = client_with(settings(&srv.url, "openai", None, None));
    cli.chat(&hi(), &CallOpts::default(), &mut |_| {}, &CancellationToken::new()).await.unwrap();
    let b = srv.bodies();
    assert_eq!((b[0]["temperature"].as_f64(), b[1]["temperature"].as_f64(), b[2]["temperature"].as_f64()), (Some(1.25), Some(0.1), Some(0.7)));
    assert_eq!(srv.captured()[0].header("authorization"), Some(format!("Bearer {KEY}").as_str()), "没配写法按协议默认");
}
