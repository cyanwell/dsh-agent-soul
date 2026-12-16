//! soul-llm —— Agent Soul 的 LLM 客户端（DESIGN.md §2.11）。
//!
//! - P0：TLS 自检，证明 rustls + ring + webpki-roots 这条链能在目标设备上编译、链接、运行。
//! - P2：openai 兼容的流式协议（[`client`]），预设表（[`presets`]），请求体与思考参数（[`body`]），
//!   流式解析（[`sse`]），发出前 / 发出后两种失败（[`error`]、[`http`]），免 key 规则（[`profile`]），
//!   自定义供应商校验（[`custom`]），模型探测（[`probe`]）。
//! - anthropic（[`body_anthropic`]、[`sse_anthropic`]）、gemini（[`body_gemini`]、[`sse_gemini`]）两种协议
//!   逐语义移植电脑端 2.5.0，含轮内思考回传（`ChatResult::thinking` / 请求侧 `__thinking`）和关思考兼容。
//!
//! 本 crate 不碰文件：密钥由调用方通过 [`client::KeySource`] 按引用提供，配置由调用方整体传入。

use std::sync::Arc;

pub mod acp;
pub mod body;
pub mod body_anthropic;
pub mod body_gemini;
pub mod client;
pub mod custom;
pub mod error;
pub mod http;
pub mod link;
pub mod model_profile;
pub mod presets;
pub mod pricing;
pub mod probe;
pub mod profile;
pub mod sse;
pub mod sse_anthropic;
pub mod sse_gemini;
pub mod tts;
pub mod usage;
pub mod weburl;

pub use client::{CallOpts, ChatResult, ClientSettings, ClientStats, KeySource, LlmClient};
pub use error::{LlmError, SendPhase};
pub use link::{
    FEDERATED_OPEN_TIMEOUT, FEDERATED_RECALL_TIMEOUT, HttpsLink, RemotePointerOpened, RemotePointerSegment,
    RemoteRecallItem, RemoteRecallResponse, normalize_federated_base_url, remote_memory_recall, remote_pointer_open,
};

/// TLS 自检的结果。
#[derive(Debug, Clone)]
pub struct TlsSelftest {
    /// 加密后端，固定是 ring（aws-lc-rs 被禁用）。
    pub provider: &'static str,
    /// webpki-roots 里的根证书数量。
    pub roots: usize,
    pub cipher_suites: usize,
    pub kx_groups: usize,
    pub protocol_versions: Vec<String>,
    /// ring 的随机数源能出非零字节。
    pub random_ok: bool,
    /// hyper-rustls 的 HTTPS 连接器和 hyper-util 客户端都建得起来。
    pub client_built: bool,
}

impl TlsSelftest {
    pub fn summary(&self) -> String {
        format!(
            "provider={} roots={} suites={} kx={} versions=[{}] random={} client={}",
            self.provider,
            self.roots,
            self.cipher_suites,
            self.kx_groups,
            self.protocol_versions.join(", "),
            if self.random_ok { "ok" } else { "FAIL" },
            if self.client_built { "ok" } else { "FAIL" },
        )
    }
}

/// 这条 TLS 链的构成（`info()` 报给界面）。改了下面的后端或信任根，这里要一起改。
pub const TLS_STACK: &str = "rustls-0.23+ring+webpki-roots";

/// 只用 ring 的加密后端。
///
/// rustls 0.23.48 起把 `ring::default_provider` 标为弃用，理由是 ring 不支持后量子密钥交换
/// （X25519MLKEM768）。支持后量子的 aws-lc-rs 要用 cmake 编 C，违反核心层约束（DESIGN.md §0.2），
/// 所以这里**有意**继续用 ring：连接只用经典的 X25519 / ECDHE 密钥交换。升级到 rustls 0.24 时再评估。
#[allow(deprecated)]
pub fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// 用 webpki-roots 作为信任根的客户端 TLS 配置（不读系统证书库）。
pub fn tls_client_config() -> Result<rustls::ClientConfig, LlmError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(crypto_provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| LlmError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(config)
}

/// 不联网的 TLS 自检。
pub fn tls_selftest() -> Result<TlsSelftest, LlmError> {
    let provider = crypto_provider();
    let mut buf = [0u8; 32];
    provider.secure_random.fill(&mut buf).map_err(|_| LlmError::Random)?;
    let random_ok = buf.iter().any(|b| *b != 0);

    let roots = webpki_roots::TLS_SERVER_ROOTS.len();
    let config = tls_client_config()?;
    let connector = hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(config)
        .https_only()
        .enable_http1()
        .enable_http2()
        .build();
    let _client: hyper_util::client::legacy::Client<_, http_body_util::Empty<bytes::Bytes>> =
        hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new()).build(connector);

    Ok(TlsSelftest {
        provider: "ring",
        roots,
        cipher_suites: provider.cipher_suites.len(),
        kx_groups: provider.kx_groups.len(),
        protocol_versions: rustls::DEFAULT_VERSIONS.iter().map(|v| format!("{:?}", v.version)).collect(),
        random_ok,
        client_built: true,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn selftest_passes_on_host() {
        let r = super::tls_selftest().unwrap();
        assert_eq!(r.provider, "ring");
        assert!(r.roots > 50, "webpki-roots 根证书太少：{}", r.roots);
        assert!(r.random_ok);
        assert!(r.protocol_versions.iter().any(|v| v.contains("TLSv1_3")), "{:?}", r.protocol_versions);
    }
}
