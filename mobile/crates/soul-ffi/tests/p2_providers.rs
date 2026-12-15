//! P2 的 FFI 合同测试（主机上跑）：供应商与密钥（DESIGN.md §2.11、§5.3、§6.5）。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::*;
use serde_json::json;
use soul_ffi::*;

const KEY: &str = "sk-test-plaintext-marker-0123456789";

/// 和 Kotlin 的 KeystoreCipher 一样会失效的加解密：`broken` 打开后解密一律失败（模拟换机、Keystore 被清空）。
#[derive(Default)]
struct FlakyCipher {
    broken: AtomicBool,
}

impl SecretCipher for FlakyCipher {
    fn encrypt(&self, _alias: String, plaintext: Vec<u8>) -> Result<Vec<u8>, CipherError> {
        let mut out = vec![1u8];
        out.extend(plaintext.into_iter().map(|b| b ^ 0x5a));
        Ok(out)
    }
    fn decrypt(&self, _alias: String, ciphertext: Vec<u8>) -> Result<Vec<u8>, CipherError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(CipherError::KeyUnavailable { detail: "Keystore 里没有这个别名的密钥".into() });
        }
        Ok(ciphertext.into_iter().skip(1).map(|b| b ^ 0x5a).collect())
    }
}

fn open_with(dir: &Path, cipher: Arc<FlakyCipher>) -> (Arc<SoulEngine>, Arc<Events>) {
    let events = Arc::new(Events::default());
    let engine = SoulEngine::open(config(dir, true), cipher, events.clone()).unwrap();
    (engine, events)
}

/// 数据根和缓存目录里有没有出现这串字节。
fn plaintext_hits(dir: &Path, needle: &str) -> Vec<String> {
    let mut hits = Vec::new();
    for root in [data_root(dir), dir.join("cache")] {
        for (rel, bytes) in snapshot(&root) {
            if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                hits.push(rel);
            }
        }
    }
    hits
}

fn provider<'a>(list: &'a [ProviderView], id: &str) -> &'a ProviderView {
    list.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("列表里没有 {id}"))
}

fn invalid_field<T: std::fmt::Debug>(r: Result<T, SoulError>) -> (String, String) {
    match r {
        Err(SoulError::Invalid { code, field, .. }) => (code, field),
        other => panic!("应返回 Invalid，实际 {other:?}"),
    }
}

#[test]
fn api_key_never_lands_in_plaintext_and_readiness_follows() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let llm = engine.status().llm;
    assert_eq!((llm.ready, llm.provider.as_str(), llm.model.as_str(), llm.key_source.as_str()), (false, "deepseek-official", "deepseek-flash", "none"));
    assert_eq!(llm.reason.as_deref(), Some("还没有填 API Key"));

    engine.set_api_key("deepseek".into(), format!("  {KEY}  ")).unwrap(); // 别名、首尾空白都认
    let llm = engine.status().llm;
    assert!(llm.ready && llm.reason.is_none(), "{llm:?}");
    assert_eq!(llm.key_source, "keystore");

    let list = engine.providers();
    let ds = provider(&list, "deepseek-official");
    assert_eq!((ds.key_state, ds.configured, ds.active, ds.preset), (KeyState::Stored, true, true, true));
    let ollama = provider(&list, "ollama");
    assert_eq!((ollama.key_state, ollama.configured, ollama.keyless), (KeyState::NotNeeded, true, true), "本机 Ollama 免 key");
    let anthropic = provider(&list, "anthropic");
    assert!(anthropic.protocol_supported && !anthropic.configured, "期 C 起 anthropic 协议已实现；没填 key 所以还不能用");
    assert_eq!(list.len(), 13, "13 个预设");
    assert!(!format!("{list:?}").contains(KEY), "供应商列表里绝不能有 key");

    // 数据根下绝对不出现明文 key：providers.json 只有引用，secrets.bin 只有密文
    assert!(plaintext_hits(dir.path(), KEY).is_empty(), "明文出现在：{:?}", plaintext_hits(dir.path(), KEY));
    let providers_json = std::fs::read_to_string(data_root(dir.path()).join("config/providers.json")).unwrap();
    assert!(providers_json.contains("keystore:deepseek-official"), "{providers_json}");
    let secrets = std::fs::read_to_string(data_root(dir.path()).join("config/secrets.bin")).unwrap();
    assert!(secrets.contains("\"deepseek-official\""), "{secrets}");

    // 重开还在
    drop(engine);
    let (engine, _events) = open(dir.path(), true);
    assert!(engine.status().llm.ready);

    // 清掉 key：槽位和引用都删掉，只剩 id 的预设项也不留
    engine.clear_api_key("deepseek-official".into()).unwrap();
    assert!(!engine.status().llm.ready);
    let secrets = std::fs::read_to_string(data_root(dir.path()).join("config/secrets.bin")).unwrap();
    assert!(!secrets.contains("deepseek-official"), "{secrets}");
    let providers_json = std::fs::read_to_string(data_root(dir.path()).join("config/providers.json")).unwrap();
    assert!(!providers_json.contains("deepseek-official"), "{providers_json}");

    // 坏 key、空 key、不认识的供应商
    assert_eq!(invalid_field(engine.set_api_key("deepseek-official".into(), "sk abc".into())).1, "apiKey");
    assert_eq!(invalid_field(engine.set_api_key("deepseek-official".into(), "   ".into())).1, "apiKey");
    assert_eq!(invalid_field(engine.set_api_key("deepseek-official".into(), "k".repeat(513))).1, "apiKey");
    assert!(matches!(engine.set_api_key("nope".into(), KEY.into()), Err(SoulError::NotFound { .. })));
}

fn relay(id: &str, key: Option<&str>) -> ProviderInput {
    ProviderInput {
        id: id.into(),
        name: "我的中转".into(),
        protocol: "openai".into(),
        base_url: "https://relay.example/v1/".into(),
        model: Some("deepseek-v4.1-flash".into()),
        models: Some(vec!["deepseek-v4.1-flash".into(), "deepseek-v4.1-pro".into()]),
        api_key: key.map(str::to_string),
        temperature: None,
        auth_style: None,
        context_window: None,
    }
}

#[test]
fn custom_providers_validation_selection_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);

    let v = engine.save_provider(relay("my-relay", Some(KEY))).unwrap();
    assert_eq!((v.base_url.as_str(), v.key_state, v.custom, v.preset), ("https://relay.example/v1", KeyState::Stored, true, false));
    let created = v.created_at;
    assert!(created > 0);
    // 再存一次不带 key：保留原来的 key 和创建时间
    let v = engine.save_provider(relay("my-relay", None)).unwrap();
    assert_eq!((v.key_state, v.created_at), (KeyState::Stored, created));
    assert_eq!(engine.providers().last().unwrap().id, "my-relay", "自定义供应商排在预设后面");

    // 校验
    assert_eq!(invalid_field(engine.save_provider(relay("Bad", None))).1, "id");
    assert_eq!(invalid_field(engine.save_provider(relay("deepseek", None))).1, "id", "不能占用预设（含别名）");
    let mut anth = relay("my-claude", None);
    anth.protocol = "anthropic".into();
    // 期 C 起自定义供应商也可以用 anthropic / gemini 协议（以前这里断言 PROTOCOL_NOT_IMPLEMENTED）
    let v = engine.save_provider(anth).unwrap();
    assert_eq!((v.protocol.as_str(), v.protocol_supported), ("anthropic", true));
    engine.remove_provider("my-claude".into()).unwrap();
    let mut unknown = relay("my-grpc", None);
    unknown.protocol = "grpc".into();
    assert_eq!(invalid_field(engine.save_provider(unknown)).1, "protocol", "不认识的协议照样拒绝");
    let mut bad_url = relay("r2", None);
    bad_url.base_url = "https://relay.example/v1?x=1".into();
    assert_eq!(invalid_field(engine.save_provider(bad_url)).1, "baseUrl");
    let mut bad_key = relay("r3", Some("sk with space"));
    bad_key.id = "r3".into();
    assert_eq!(invalid_field(engine.save_provider(bad_key)).1, "apiKey");
    assert!(engine.providers().iter().all(|p| p.id != "r3"), "校验没过就什么都不存");

    // 选定模型：配好的可以选；没配好的拒绝（不做空切换）；免 key 的可以选
    let r = engine
        .select_model(ModelSelection { provider: "my-relay".into(), model: "deepseek-v4.1-pro".into(), reasoning_effort: Some("max".into()) })
        .unwrap();
    assert_eq!((r.ready, r.provider.as_str(), r.model.as_str(), r.reasoning_effort.as_deref()), (true, "my-relay", "deepseek-v4.1-pro", Some("max")));
    assert!(provider(&engine.providers(), "my-relay").active);
    match engine.select_model(ModelSelection { provider: "openai".into(), model: "gpt-5.2".into(), reasoning_effort: None }) {
        Err(SoulError::NotConfigured { code, .. }) => assert_eq!(code, "PROVIDER_UNCONFIGURED"),
        other => panic!("{other:?}"),
    }
    assert_eq!(invalid_field(engine.select_model(ModelSelection { provider: "my-relay".into(), model: "m".into(), reasoning_effort: Some("turbo".into()) })).1, "reasoningEffort");
    assert_eq!(invalid_field(engine.select_model(ModelSelection { provider: "my-relay".into(), model: " ".into(), reasoning_effort: None })).1, "model");
    // 重开后选择还在
    drop(engine);
    let (engine, _events) = open(dir.path(), true);
    assert_eq!(engine.status().llm.model, "deepseek-v4.1-pro");

    // 删除：连同 key 一起删；删的是当前供应商就退回默认
    engine.remove_provider("my-relay".into()).unwrap();
    let secrets = std::fs::read_to_string(data_root(dir.path()).join("config/secrets.bin")).unwrap();
    assert!(!secrets.contains("my-relay"), "{secrets}");
    assert_eq!(engine.status().llm.provider, "deepseek-official");
    assert!(matches!(engine.remove_provider("my-relay".into()), Err(SoulError::NotFound { .. })));
    assert_eq!(invalid_field(engine.remove_provider("deepseek-official".into())).1, "id", "预设不能删");

    let r = engine.select_model(ModelSelection { provider: "ollama".into(), model: "qwen3:14b".into(), reasoning_effort: None }).unwrap();
    assert!(r.ready && r.keyless && r.key_source == "keyless", "{r:?}");
}

/// 密钥失效（换机、恢复出厂、Keystore 被清空）：重开后进入「需要重新输入」，体检报 error，测试连接报 Cipher；重新输入就恢复。
#[tokio::test]
async fn key_invalidation_needs_reentry() {
    let dir = tempfile::tempdir().unwrap();
    let cipher = Arc::new(FlakyCipher::default());
    let (engine, _events) = open_with(dir.path(), cipher.clone());
    engine.set_api_key("deepseek-official".into(), KEY.into()).unwrap();
    assert!(engine.status().llm.ready);
    drop(engine);

    cipher.broken.store(true, Ordering::SeqCst);
    let (engine, _events) = open_with(dir.path(), cipher.clone());
    let llm = engine.status().llm;
    assert_eq!((llm.ready, llm.reason.as_deref(), llm.key_source.as_str()), (false, Some("密钥需要重新输入"), "keystore"));
    assert_eq!(provider(&engine.providers(), "deepseek-official").key_state, KeyState::NeedsReentry);

    let report = engine.run_doctor(DoctorMode::Fast).await;
    let secrets = report.checks.iter().find(|c| c.id == "secrets").unwrap();
    assert_eq!((secrets.status, secrets.evidence.clone()), (CheckStatus::Error, vec!["槽位 deepseek-official".to_string()]));
    assert_eq!(report.overall, CheckStatus::Error);
    assert!(!format!("{report:?}").contains(KEY));

    assert!(matches!(engine.test_provider("deepseek-official".into()).await, Err(SoulError::Cipher { .. })), "解不开就报 Cipher，不发请求");

    // 重新输入：Keystore 会生成新密钥加密，状态恢复
    cipher.broken.store(false, Ordering::SeqCst);
    engine.set_api_key("deepseek-official".into(), KEY.into()).unwrap();
    assert!(engine.status().llm.ready);
    assert_eq!(engine.run_doctor(DoctorMode::Fast).await.checks.iter().find(|c| c.id == "secrets").unwrap().status, CheckStatus::Ok);
}

/// 对着本地模拟服务器测试连接和探测模型；失败分发出前、发出后。
#[tokio::test]
async fn test_and_probe_against_local_server() {
    let srv = mock::start(|req, _| match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/v1/chat/completions") => mock::sse_text(&["在", "的"]),
        ("GET", "/v1/models") => mock::json_reply(200, json!({"data": [{"id": "m2"}, {"id": "m1"}]})),
        _ => mock::json_reply(404, json!({})),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let mut input = relay("local-relay", Some(KEY));
    input.base_url = format!("{}/v1", srv.url);
    input.model = Some("m1".into());
    engine.save_provider(input).unwrap();

    let check = engine.test_provider("local-relay".into()).await.unwrap();
    assert_eq!((check.provider.as_str(), check.model.as_str(), check.reply_preview.as_str()), ("local-relay", "m1", "在的"));
    assert!(check.usage.completion_tokens > 0);
    let sent = srv.captured();
    assert_eq!(sent[0].header("authorization"), Some(format!("Bearer {KEY}").as_str()), "key 只在请求头里出现");
    let body = sent[0].json();
    assert_eq!((body["max_tokens"].as_u64(), body.get("reasoning_effort").is_none()), (Some(64), true));

    // 探测：没带 key、指定了同源的已保存供应商 → 用它的 key
    let out = engine
        .probe_models(ProbeInput { protocol: "openai".into(), base_url: format!("{}/v1", srv.url), api_key: None, provider: Some("local-relay".into()) })
        .await
        .unwrap();
    assert!(out.ok, "{out:?}");
    assert_eq!(out.models, ["m1", "m2"]);
    assert_eq!(srv.captured().last().unwrap().header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    // 参数不对是错误；连不上在结果里报
    assert!(matches!(engine.probe_models(ProbeInput { protocol: "openai".into(), base_url: "http://169.254.169.254/".into(), api_key: None, provider: None }).await, Err(SoulError::Invalid { .. })));
    let closed = format!("http://127.0.0.1:{}", mock::closed_port());
    let out = engine.probe_models(ProbeInput { protocol: "openai".into(), base_url: closed.clone(), api_key: None, provider: None }).await.unwrap();
    assert!(!out.ok && out.error.unwrap().starts_with("连不上"));

    // 测试连接的失败：HTTP 状态、发出前、发出后
    let unauthorized = mock::start(|_, _| mock::json_reply(401, json!({"error": {"message": "bad key"}}))).await;
    let hangup = mock::start(|_, _| mock::Reply::CloseWithoutResponse).await;
    for (id, base) in [("r401", unauthorized.url.clone()), ("rclosed", closed), ("rhangup", hangup.url.clone())] {
        let mut i = relay(id, Some(KEY));
        i.base_url = base;
        engine.save_provider(i).unwrap();
    }
    assert!(matches!(engine.test_provider("r401".into()).await, Err(SoulError::Http { status: 401, .. })));
    assert!(matches!(engine.test_provider("rclosed".into()).await, Err(SoulError::Network { phase: SendPhase::BeforeSend, .. })));
    assert!(matches!(engine.test_provider("rhangup".into()).await, Err(SoulError::Network { phase: SendPhase::AfterSend, .. })));
    assert_eq!(hangup.count(), 1, "发出后结果不明的不重试");
}

fn window_only(w: Option<u64>) -> ModelOverride {
    ModelOverride {
        provider: String::new(),
        model: String::new(),
        context_window: w,
        max_output_tokens: None,
        supports_vision: None,
        supports_reasoning: None,
        reasoning_efforts: None,
        default_reasoning_effort: None,
        disable_thinking_compat: None,
    }
}

/// FFI 19 §1.19 F 上下文窗：上游（探测记下）< 供应商级 < 只写模型名的覆写 < 供应商 + 模型的覆写；
/// 还没保存的供应商先探测、再保存同一地址时，探到的窗口记到它名下；越界的窗口整包拒绝。
#[tokio::test]
async fn context_window_layers() {
    let srv = mock::start(|req, _| match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/v1/models") => mock::json_reply(200, json!({"data": [{"id": "m1", "context_length": 64000}, {"id": "m2"}]})),
        _ => mock::json_reply(404, json!({})),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    let base = format!("{}/v1", srv.url);
    let input = ProviderInput { base_url: base.clone(), model: Some("m1".into()), models: None, ..relay("w-relay", Some(KEY)) };
    engine.save_provider(input.clone()).unwrap();
    let win = |p: &str, m: &str| {
        let v = engine.model_profile(p.into(), m.into()).unwrap();
        (v.context_window, v.window_source)
    };
    assert_eq!(win("w-relay", "m1").1, WindowSource::Default);
    // 已保存的供应商：探测到的窗口直接记下
    let out = engine.probe_models(ProbeInput { protocol: "openai".into(), base_url: base.clone(), api_key: None, provider: Some("w-relay".into()) }).await.unwrap();
    assert_eq!(out.context_windows, [ProbedWindow { model: "m1".into(), context_window: 64000 }]);
    assert_eq!(win("w-relay", "m1"), (64000, WindowSource::Upstream));
    assert_eq!(win("w-relay", "m2").1, WindowSource::Default, "上游没给窗口的模型照旧");
    // 供应商级 > 上游
    let v = engine.save_provider(ProviderInput { context_window: Some(200_000), ..input.clone() }).unwrap();
    assert_eq!(v.context_window, Some(200_000));
    assert_eq!(win("w-relay", "m1"), (200_000, WindowSource::User));
    assert_eq!(win("w-relay", "m2"), (200_000, WindowSource::User));
    // 只写模型名 > 供应商级；不分供应商
    engine.set_global_model_override("m1".into(), Some(window_only(Some(100_000)))).unwrap();
    assert_eq!(win("w-relay", "m1"), (100_000, WindowSource::User));
    assert_eq!(win("w-relay", "m2"), (200_000, WindowSource::User));
    let g = engine.global_model_overrides();
    assert_eq!((g.len(), g[0].provider.as_str(), g[0].model.as_str(), g[0].context_window), (1, "", "m1", Some(100_000)));
    // 供应商 + 模型 > 只写模型名
    engine.set_model_override(ModelOverride { provider: "w-relay".into(), model: "m1".into(), ..window_only(Some(50_000)) }).unwrap();
    assert_eq!(win("w-relay", "m1"), (50_000, WindowSource::User));
    // 越界整包拒绝
    assert!(matches!(engine.set_global_model_override("m1".into(), Some(window_only(Some(10)))), Err(SoulError::Invalid { .. })));
    assert!(matches!(engine.save_provider(ProviderInput { context_window: Some(10), ..input.clone() }), Err(SoulError::Invalid { field, .. }) if field == "contextWindow"));
    // 删掉：传 None
    engine.clear_model_override("w-relay".into(), "m1".into()).unwrap();
    engine.set_global_model_override("m1".into(), None).unwrap();
    assert!(engine.global_model_overrides().is_empty());
    assert_eq!(win("w-relay", "m1"), (200_000, WindowSource::User));
    // 还没保存的供应商：先探测，再保存同一地址
    let out = engine.probe_models(ProbeInput { protocol: "openai".into(), base_url: base.clone(), api_key: Some(KEY.into()), provider: None }).await.unwrap();
    assert!(out.ok && out.context_windows.len() == 1);
    engine.save_provider(ProviderInput { base_url: format!("{base}/"), ..relay("w-two", Some(KEY)) }).unwrap();
    assert_eq!(win("w-two", "m1"), (64000, WindowSource::Upstream));
    // 删掉供应商连同上游窗口
    engine.remove_provider("w-relay".into()).unwrap();
    engine.save_provider(ProviderInput { model: Some("m1".into()), models: None, ..relay("w-relay", Some(KEY)) }).unwrap();
    assert_eq!(win("w-relay", "m1").1, WindowSource::Default);
}

/// 整体只读时供应商相关的写一律拒绝，一个字节都不写；读照常。
#[test]
fn whole_read_only_rejects_provider_writes() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path(), true));
    let root = data_root(dir.path());
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let before = snapshot(&root);
    let (engine, _events) = open(dir.path(), true);
    let ro = |r: Result<(), SoulError>| matches!(r, Err(SoulError::ReadOnly { .. }));
    assert!(ro(engine.set_api_key("deepseek-official".into(), KEY.into())));
    assert!(ro(engine.clear_api_key("deepseek-official".into())));
    assert!(ro(engine.save_provider(relay("my-relay", Some(KEY))).map(|_| ())));
    assert!(ro(engine.remove_provider("my-relay".into())));
    assert!(ro(engine.select_model(ModelSelection { provider: "ollama".into(), model: "qwen3:14b".into(), reasoning_effort: None }).map(|_| ())));
    assert_eq!(engine.providers().len(), 13, "读照常");
    assert_eq!(snapshot(&root), before, "整体只读：一个字节都不能写");
}
