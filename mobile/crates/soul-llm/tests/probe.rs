//! 模型探测（DESIGN.md §2.11；对照仓库 `pr45-hardened-backend.test.mjs` 第 2 条）。

mod mock;

use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use mock::*;
use serde_json::json;
use soul_llm::http::{Http, Lookup, Resolver, SystemLookup, Timeouts};
use soul_llm::probe::{ProbeOutcome, ProbeRequest, SavedKey, probe_guard, probe_models, validate_probe_base_url};
use soul_llm::LlmError;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

fn guarded(lookup: Arc<dyn Lookup>) -> (Http, Resolver) {
    let resolver = Resolver::new(lookup, Some(probe_guard));
    (Http::new(soul_llm::tls_client_config().unwrap(), resolver.clone(), Timeouts::default()), resolver)
}

fn req(base: &str, key: Option<&str>, provider: Option<&str>) -> ProbeRequest {
    ProbeRequest {
        protocol: "openai".into(),
        base_url: base.into(),
        api_key: key.map(|k| Zeroizing::new(k.to_string())),
        provider: provider.map(str::to_string),
    }
}

fn no_saved() -> impl FnMut(&str) -> Result<Option<SavedKey>, LlmError> + Send {
    |_: &str| -> Result<Option<SavedKey>, LlmError> { panic!("不该去取已保存的 key") }
}

/// 上限（500 个、2MB）、出错时的提示与脱敏、不跟随重定向，以及 key 的来源规则。
#[tokio::test]
async fn limits_and_key_source() {
    let (http, resolver) = guarded(Arc::new(SystemLookup));
    let cancel = CancellationToken::new();

    let srv = start(|req, _| match req.path.as_str() {
        "/many/models" => {
            let data: Vec<_> = (0..600).rev().map(|i| json!({"id": format!("m{i:03}")})).collect();
            json_reply(200, json!({"data": data}))
        }
        "/huge/models" => Reply::Status { status: 200, content_type: "application/json", body: vec![b' '; 2 * 1024 * 1024 + 1], extra: vec![] },
        "/html/models" => text_reply(200, "<html>not json</html>"),
        "/redirect/models" => Reply::Status { status: 302, content_type: "text/plain", body: vec![], extra: vec![("Location", "http://169.254.169.254/".into())] },
        "/auth/models" => {
            // 鉴权没过，并把请求头原样回显：错误详情里不能出现 key
            let echo = req.header("authorization").unwrap_or("").to_string();
            json_reply(401, json!({"error": {"message": format!("invalid key: {echo}")}}))
        }
        _ => json_reply(200, json!({"data": [{"id": "deepseek-flash"}, {"id": "deepseek-v4-pro"}], "auth": req.header("authorization")})),
    })
    .await;
    let base = |p: &str| format!("{}{p}", srv.url);

    // 最多 500 个：按返回的顺序取前 500 个（服务器倒序给 m599…m000，取到 m100 为止），再排序
    let out = probe_models(&http, &resolver, &req(&base("/many"), Some("sk-explicit-test-1234"), None), &mut no_saved(), &cancel).await.unwrap();
    let ProbeOutcome::Ok { models, endpoint, .. } = out else { panic!("{out:?}") };
    assert_eq!((models.len(), models[0].as_str(), models[499].as_str(), endpoint), (500, "m100", "m599", base("/many/models")));
    assert!(models.windows(2).all(|w| w[0] < w[1]), "排好序");
    // 超过 2MB
    let out = probe_models(&http, &resolver, &req(&base("/huge"), None, None), &mut no_saved(), &cancel).await.unwrap();
    assert!(matches!(&out, ProbeOutcome::Failed { error, .. } if error.contains("2MB")), "{out:?}");
    // 不是 JSON
    let out = probe_models(&http, &resolver, &req(&base("/html"), None, None), &mut no_saved(), &cancel).await.unwrap();
    assert!(matches!(&out, ProbeOutcome::Failed { error, .. } if error == "返回的不是 JSON"), "{out:?}");
    // 不跟随重定向
    let out = probe_models(&http, &resolver, &req(&base("/redirect"), None, None), &mut no_saved(), &cancel).await.unwrap();
    assert!(matches!(&out, ProbeOutcome::Failed { error, hint: Some(_), .. } if error.contains("重定向")), "{out:?}");
    // 401：给出鉴权提示，详情里不出现 key 原文
    let key = "sk-explicit-test-1234";
    let out = probe_models(&http, &resolver, &req(&base("/auth"), Some(key), None), &mut no_saved(), &cancel).await.unwrap();
    let ProbeOutcome::Failed { error, detail, hint, .. } = out else { panic!() };
    assert_eq!(error, "端点返回 HTTP 401");
    assert!(hint.unwrap().contains("鉴权没过"));
    assert!(!detail.as_deref().unwrap_or("").contains(key), "详情里不能有 key：{detail:?}");

    // key 来源 ①：请求自带的 key 优先，不去碰已保存的
    probe_models(&http, &resolver, &req(&base("/v1"), Some("sk-explicit-test-1234"), Some("my-relay")), &mut no_saved(), &cancel).await.unwrap();
    assert_eq!(srv.captured().last().unwrap().header("authorization"), Some("Bearer sk-explicit-test-1234"));

    // ②：没带 key、已保存供应商同源 → 用它保存的 key（只取一次）
    let calls = Arc::new(AtomicUsize::new(0));
    let saved_base = base("/v1");
    let c = calls.clone();
    let mut same_origin = move |pid: &str| -> Result<Option<SavedKey>, LlmError> {
        c.fetch_add(1, Ordering::SeqCst);
        assert_eq!(pid, "my-relay");
        Ok(Some(SavedKey { base_url: saved_base.clone(), key: Zeroizing::new("sk-saved-test-5678".into()) }))
    };
    probe_models(&http, &resolver, &req(&base("/other-path"), None, Some("my-relay")), &mut same_origin, &cancel).await.unwrap();
    assert_eq!(srv.captured().last().unwrap().header("authorization"), Some("Bearer sk-saved-test-5678"), "同源（路径不同也算）");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // ③：已保存供应商不同源 → 不带任何 key，绝不退回全局 key
    let mut other_origin = |_: &str| -> Result<Option<SavedKey>, LlmError> {
        Ok(Some(SavedKey { base_url: "https://api.deepseek.com".into(), key: Zeroizing::new("sk-saved-test-5678".into()) }))
    };
    probe_models(&http, &resolver, &req(&base("/v1"), None, Some("deepseek-official")), &mut other_origin, &cancel).await.unwrap();
    assert_eq!(srv.captured().last().unwrap().header("authorization"), None);

    // ④：供应商 id 不合法 → 不查已保存的；没指定供应商 → 不带 key
    probe_models(&http, &resolver, &req(&base("/v1"), None, Some("Bad Id")), &mut no_saved(), &cancel).await.unwrap();
    probe_models(&http, &resolver, &req(&base("/v1"), None, None), &mut no_saved(), &cancel).await.unwrap();
    assert_eq!(srv.captured().last().unwrap().header("authorization"), None);

    // 协议不对、地址不合法：参数错误
    let mut bad_proto = req(&base("/v1"), None, None);
    bad_proto.protocol = "grpc".into();
    assert_eq!(probe_models(&http, &resolver, &bad_proto, &mut no_saved(), &cancel).await.unwrap_err().field, "protocol");
    for bad in ["", "ftp://x.example", "https://u:p@x.example", "https://x.example/?k=1"] {
        assert!(probe_models(&http, &resolver, &req(bad, None, None), &mut no_saved(), &cancel).await.is_err(), "{bad:?}");
    }
}

/// 假 DNS：按域名回固定地址；`rebind.example` 第一次回本机、之后回元数据地址。
struct FakeDns {
    rebind_calls: AtomicUsize,
}

impl Lookup for FakeDns {
    fn lookup(&self, host: String) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> {
        let n = if host == "rebind.example" { self.rebind_calls.fetch_add(1, Ordering::SeqCst) } else { 0 };
        Box::pin(async move {
            let ip: IpAddr = match host.as_str() {
                "evil.example" => "169.254.169.254".parse().unwrap(),
                "lan.example" => "127.0.0.1".parse().unwrap(),
                "rebind.example" if n == 0 => "127.0.0.1".parse().unwrap(),
                "rebind.example" => "169.254.169.254".parse().unwrap(),
                _ => return Err(io::Error::new(io::ErrorKind::NotFound, "no such host")),
            };
            Ok(vec![ip])
        })
    }
}

/// 局域网和本机放行；云元数据、链路本地、未指定、多播一律拦；域名解析到受限地址也拦（连接时再拦一遍）。
#[tokio::test]
async fn lan_allowed_metadata_blocked() {
    let (_, sys) = guarded(Arc::new(SystemLookup));
    for ok in ["http://192.168.1.20:11434/v1", "http://10.0.0.5:8000", "http://172.16.0.9/v1", "http://[fd00::1]:8000", "http://localhost:11434/v1", "http://127.0.0.1:1234"] {
        assert!(validate_probe_base_url(ok, &sys).await.is_ok(), "应放行：{ok}");
    }
    for (bad, why) in [
        ("http://169.254.169.254/latest", "169.254"),
        ("http://metadata.google.internal/", "云元数据域名"),
        ("http://metadata.goog/", "云元数据域名"),
        ("http://100.100.100.200/", "100.64"),
        ("http://0.0.0.0:80/", "0.0.0.0"),
        ("http://[fe80::1]/", "fe80"),
        ("http://[ff02::1]/", "多播"),
        ("http://224.0.0.1/", "多播"),
        ("http://[::ffff:169.254.169.254]/", "169.254"),
    ] {
        let e = validate_probe_base_url(bad, &sys).await.unwrap_err();
        assert!(e.message.contains(why), "{bad} → {}", e.message);
    }

    let dns = Arc::new(FakeDns { rebind_calls: AtomicUsize::new(0) });
    let (http, resolver) = guarded(dns.clone());
    let cancel = CancellationToken::new();
    // 域名解析到元数据地址：校验时就拒绝
    let e = validate_probe_base_url("http://evil.example/v1", &resolver).await.unwrap_err();
    assert!(e.message.contains("受限地址"), "{}", e.message);

    let srv = start(|_, _| json_reply(200, json!({"data": [{"id": "qwen3:14b", "context_length": 40960}]}))).await;
    // 域名解析到本机：放行，探测成功（FFI 19：上游给了 context_length 就一并带回）
    let out = probe_models(&http, &resolver, &req(&format!("http://lan.example:{}/v1", srv.port), None, None), &mut no_saved(), &cancel).await.unwrap();
    assert_eq!(
        out,
        ProbeOutcome::Ok {
            models: vec!["qwen3:14b".into()],
            windows: std::collections::BTreeMap::from([("qwen3:14b".to_string(), 40_960)]),
            endpoint: format!("http://lan.example:{}/v1/models", srv.port)
        }
    );
    // DNS 重绑定：校验时解析到本机，连接时解析到元数据地址 → 连接时被拦
    let out = probe_models(&http, &resolver, &req(&format!("http://rebind.example:{}/v1", srv.port), None, None), &mut no_saved(), &cancel).await.unwrap();
    assert!(matches!(&out, ProbeOutcome::Failed { error, .. } if error.contains("受限地址")), "{out:?}");
    assert!(dns.rebind_calls.load(Ordering::SeqCst) >= 2, "连接时又解析了一次");
    assert_eq!(srv.count(), 1, "被拦的那次一个请求都没发到");
}
