//! 本地 rustls 测试服务器（DESIGN.md v0.1 P2「本地 TLS 测试」）：
//! 用现场生成的测试 CA 能连上；换成生产配置（webpki-roots）时，测试 CA 签的证书会被拒绝。
//! 证书都在内存里生成，不落任何文件、也不进仓库。

mod mock;

use std::sync::Arc;

use mock::*;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::json;
use soul_llm::body::ChatRequest;
use soul_llm::http::{Http, Resolver, Timeouts};
use soul_llm::{CallOpts, LlmError, SendPhase};
use tokio_util::sync::CancellationToken;

struct TestPki {
    ca: CertificateDer<'static>,
    leaf: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

fn test_pki() -> TestPki {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    ca_params.distinguished_name.push(DnType::CommonName, "AgentSoul Test CA");
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca_params, ca_key);

    let leaf_key = KeyPair::generate().unwrap();
    let mut leaf_params = CertificateParams::new(vec!["127.0.0.1".to_string(), "localhost".to_string()]).unwrap();
    leaf_params.distinguished_name.push(DnType::CommonName, "127.0.0.1");
    let leaf = leaf_params.signed_by(&leaf_key, &issuer).unwrap();
    TestPki {
        ca: ca_cert.der().clone(),
        leaf: leaf.der().clone(),
        key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
    }
}

fn acceptor(pki: &TestPki) -> tokio_rustls::TlsAcceptor {
    let mut cfg = rustls::ServerConfig::builder_with_provider(soul_llm::crypto_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![pki.leaf.clone()], pki.key.clone_key())
        .unwrap();
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    tokio_rustls::TlsAcceptor::from(Arc::new(cfg))
}

fn trusting(ca: &CertificateDer<'static>) -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(ca.clone()).unwrap();
    rustls::ClientConfig::builder_with_provider(soul_llm::crypto_provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth()
}

#[tokio::test]
async fn local_ca_accepted_webpki_rejects_test_ca() {
    let pki = test_pki();
    let srv = start_tls(acceptor(&pki), |_, _| sse_text(&["加密", "通道"])).await;
    let keys = MapKeys::with(&[("keystore:p", "mock-k")]);
    let req = ChatRequest { messages: vec![json!({"role": "user", "content": "hi"})], ..Default::default() };
    let cancel = CancellationToken::new();

    // 信任测试 CA：连得上，流式输出完整
    let settings = client(&srv.url, "p", "m", true, keys.clone(), Timeouts::default()).settings();
    let http = Http::new(trusting(&pki.ca), Resolver::system(), Timeouts::default());
    let cli = soul_llm::LlmClient::with_http(settings.clone(), keys.clone(), http);
    let out = cli.chat(&req, &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap();
    assert_eq!(out.text, "加密通道");
    assert_eq!(srv.captured()[0].header("authorization"), Some("Bearer mock-k"), "key 只在加密通道里发");

    // 生产配置（webpki-roots）：测试 CA 签的证书被拒绝，算发出前失败，请求没有发到服务器
    let cli = soul_llm::LlmClient::with_http(settings, keys, http_default());
    let err = cli.chat(&req, &CallOpts::default(), &mut |_| {}, &cancel).await.unwrap_err();
    let LlmError::Network { phase, detail } = &err else { panic!("{err}") };
    assert_eq!(*phase, SendPhase::BeforeSend);
    assert!(detail.contains("certificate") || detail.contains("UnknownIssuer"), "{detail}");
    assert_eq!(srv.count(), 1, "被拒的连接上一个请求都没发");
}

fn http_default() -> Http {
    http(Timeouts::default())
}

/// 起一个 TLS 服务器（证书由调用方给）。
async fn start_tls(acceptor: tokio_rustls::TlsAcceptor, handler: impl Fn(&Captured, usize) -> Reply + Send + Sync + 'static) -> Mock {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler: Arc<Handler> = Arc::new(handler);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let hits = Arc::new(AtomicUsize::new(0));
    let (h, r, c) = (handler.clone(), requests.clone(), hits.clone());
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { break };
            let (acceptor, h, r, c) = (acceptor.clone(), h.clone(), r.clone(), c.clone());
            tokio::spawn(async move {
                if let Ok(tls) = acceptor.accept(sock).await {
                    serve_conn(tls, h, r, c).await;
                }
            });
        }
    });
    Mock { url: format!("https://127.0.0.1:{port}"), port, requests, hits }
}
