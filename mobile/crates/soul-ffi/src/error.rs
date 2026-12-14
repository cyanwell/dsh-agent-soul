//! 错误（DESIGN.md §5.5）。
//!
//! `code` 一律沿用仓库的错误码名，方便两端对照。字段名避开 `message` / `cause`：
//! Kotlin 里错误会变成 `Throwable` 子类，同名字段会和 `Throwable.message` 冲突。

/// 网络失败发生在请求发出前还是发出后（§2.11、§6.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SendPhase {
    /// 发出前就确定失败（连接被拒、DNS 失败、地址不合法）：可以退避重试。
    BeforeSend,
    /// 发出后结果不明（超时、中止、连接重置、读到一半断开）：unconfirmed，永不自动重试。
    AfterSend,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SoulError {
    #[error("{code}: {detail}")]
    ReadOnly { code: String, detail: String },
    #[error("{code}: {detail}")]
    Busy { code: String, detail: String },
    #[error("{code}: {detail}")]
    Gate { code: String, detail: String },
    #[error("{code}: {detail}")]
    NotConfigured { code: String, detail: String },
    #[error("{code} ({field}): {detail}")]
    Invalid { code: String, field: String, detail: String },
    #[error("not found: {what}")]
    NotFound { what: String },
    #[error("io: {detail}")]
    Io { detail: String },
    #[error("network ({phase:?}): {detail}")]
    Network { phase: SendPhase, detail: String },
    #[error("http {status}: {detail}")]
    Http { status: u16, detail: String },
    #[error("tls: {detail}")]
    Tls { detail: String },
    #[error("cipher: {detail}")]
    Cipher { detail: String },
    #[error("cancelled")]
    Cancelled,
    #[error("internal: {detail}")]
    Internal { detail: String },
}

impl SoulError {
    pub fn busy(code: &str, detail: impl Into<String>) -> Self {
        Self::Busy { code: code.into(), detail: detail.into() }
    }

    pub fn invalid(code: &str, field: &str, detail: impl Into<String>) -> Self {
        Self::Invalid { code: code.into(), field: field.into(), detail: detail.into() }
    }

    pub fn internal(detail: impl Into<String>) -> Self {
        Self::Internal { detail: detail.into() }
    }
}

impl From<std::io::Error> for SoulError {
    fn from(e: std::io::Error) -> Self {
        Self::Io { detail: e.to_string() }
    }
}

impl From<CipherError> for SoulError {
    fn from(e: CipherError) -> Self {
        Self::Cipher { detail: e.to_string() }
    }
}

impl From<soul_llm::SendPhase> for SendPhase {
    fn from(p: soul_llm::SendPhase) -> Self {
        match p {
            soul_llm::SendPhase::BeforeSend => SendPhase::BeforeSend,
            soul_llm::SendPhase::AfterSend => SendPhase::AfterSend,
        }
    }
}

fn safe(s: &str) -> String {
    soul_llm::error::safe_error_text(s)
}

/// LLM 客户端的错误 → FFI 错误（§5.5）。密钥解不开按设计报 `Cipher`。
impl From<soul_llm::LlmError> for SoulError {
    fn from(e: soul_llm::LlmError) -> Self {
        use soul_llm::LlmError as L;
        let code = e.code().to_string();
        match e {
            L::NotConfigured(d) => Self::NotConfigured { code, detail: d },
            L::ProtocolNotImplemented(_) => Self::NotConfigured { code, detail: e.to_string() },
            L::UnknownProtocol(_) => Self::Invalid { code, field: "protocol".into(), detail: e.to_string() },
            L::KeyUnavailable(_) => Self::Cipher { detail: e.to_string() },
            // 上游报错正文可能回显 key：一律过脱敏（回合路径在 backend::map_failure 里也过了同一个函数）
            L::Http { status, excerpt } => Self::Http { status, detail: safe(&excerpt) },
            L::Network { phase, detail } => Self::Network { phase: phase.into(), detail: safe(&detail) },
            L::Cancelled => Self::Cancelled,
            L::Tls(d) => Self::Tls { detail: safe(&d) },
            L::Decode(d) => Self::Internal { detail: safe(&format!("响应解析失败：{d}")) },
            L::Random => Self::Internal { detail: e.to_string() },
        }
    }
}

/// 参数校验没过（自定义供应商、探测地址、API Key）。
impl From<soul_llm::custom::ValidationError> for SoulError {
    fn from(e: soul_llm::custom::ValidationError) -> Self {
        Self::Invalid { code: "INVALID_INPUT".into(), field: e.field.into(), detail: e.message }
    }
}

/// `SecretCipher`（Kotlin 的 Keystore 实现）的错误。
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CipherError {
    /// 密钥不可用（被清空、换机、恢复出厂）：需要用户重新输入 API Key。
    #[error("key unavailable: {detail}")]
    KeyUnavailable { detail: String },
    #[error("cipher failed: {detail}")]
    Failed { detail: String },
    /// Kotlin 侧抛了没声明的异常，UniFFI 转成这个。
    #[error("unexpected: {detail}")]
    Unexpected { detail: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for CipherError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Unexpected { detail: e.reason }
    }
}

/// 界面回调（`TurnObserver`、`EngineEvents`）的错误。Rust 收到它只记日志，绝不 panic、不打断回合（§5.2）。
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum UiCallbackError {
    #[error("unexpected: {detail}")]
    Unexpected { detail: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for UiCallbackError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Unexpected { detail: e.reason }
    }
}
