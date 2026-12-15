//! 协议、地址规范化、免 key 判定和供应商档案（移植仓库 `client.mjs` 的同名函数）。

use std::sync::LazyLock;

use regex::Regex;

use crate::error::LlmError;
use crate::presets::{default_base, normalize_reasoning_effort, resolve_provider_preset};
use crate::weburl::WebUrl;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Protocol {
    OpenAi,
    Anthropic,
    Gemini,
}

impl Protocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Protocol::OpenAi => "openai",
            Protocol::Anthropic => "anthropic",
            Protocol::Gemini => "gemini",
        }
    }

    /// 手机端已经实现的协议：openai 兼容、anthropic Messages、gemini generateContent 三种都已移植（电脑端 2.5.0）。
    pub fn implemented(&self) -> bool {
        matches!(self, Protocol::OpenAi | Protocol::Anthropic | Protocol::Gemini)
    }
}

/// 协议名归一化；不认识的写法报错，不静默退回 openai。
pub fn normalize_protocol(p: &str) -> Result<Protocol, LlmError> {
    match p.trim().to_lowercase().as_str() {
        "" | "openai" | "openai-chat" | "chat-completions" | "openai-completions" => Ok(Protocol::OpenAi),
        "anthropic" | "anthropic-messages" | "messages" | "claude" => Ok(Protocol::Anthropic),
        "gemini" | "google" | "google-gemini" | "generative-language" => Ok(Protocol::Gemini),
        _ => Err(LlmError::UnknownProtocol(p.to_string())),
    }
}

/// 一种协议的地址清理规则：(正则, 替换成什么)，按顺序执行。
type UrlRules = Vec<(Regex, &'static str)>;

/// 地址规范化：去尾斜杠、去掉「把整条端点粘进来」造成的重复；留空按预设或协议取默认地址。
pub fn normalize_base_url(base_url: &str, protocol: Protocol, provider_id: Option<&str>) -> String {
    static RULES: LazyLock<[(Protocol, UrlRules); 3]> = LazyLock::new(|| {
        let re = |s: &str| Regex::new(s).expect("合法正则");
        [
            (
                Protocol::Anthropic,
                vec![(re(r"(?i)/v1/messages$"), ""), (re(r"(?i)/messages$"), ""), (re(r"(?i)/v1$"), "")],
            ),
            (
                Protocol::Gemini,
                vec![(re(r"(?i)/models/[^/]+:(?:stream)?generateContent$"), ""), (re(r"(?i)/models$"), "")],
            ),
            (
                Protocol::OpenAi,
                vec![(re(r"(?i)/chat/completions$"), ""), (re(r"(?i)/v1/chat/completions$"), "/v1")],
            ),
        ]
    });
    let s = base_url.trim();
    if s.is_empty() {
        if let Some(preset) = provider_id.and_then(resolve_provider_preset)
            && normalize_protocol(&preset.protocol).ok() == Some(protocol)
            && !preset.base_url.is_empty()
        {
            return preset.base_url.clone();
        }
        return default_base(protocol.as_str()).to_string();
    }
    let mut s = s.trim_end_matches('/').to_string();
    for (p, rules) in RULES.iter() {
        if *p == protocol {
            for (re, rep) in rules {
                s = re.replace(&s, *rep).into_owned();
            }
        }
    }
    s.trim_end_matches('/').to_string()
}

const KEYLESS_PROVIDER_IDS: [&str; 5] = ["ollama", "lmstudio", "lm-studio", "vllm", "local"];

fn is_loopback_host(h: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^127\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}$").expect("合法正则"));
    h == "localhost" || h == "::1" || RE.is_match(h)
}

fn is_private_host(h: &str) -> bool {
    static V4: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([0-9]{1,3})\.([0-9]{1,3})\.[0-9]{1,3}\.[0-9]{1,3}$").expect("合法正则"));
    static V6: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^f[cd][0-9a-f]{2}:|^fe80:|\.local$").expect("合法正则"));
    if let Some(c) = V4.captures(h) {
        let a: u32 = c[1].parse().unwrap_or(999);
        let b: u32 = c[2].parse().unwrap_or(999);
        return a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) || (a == 169 && b == 254);
    }
    V6.is_match(h)
}

/// 免 key 判定（仓库 `isKeylessProfile`）：
/// - 回环地址（localhost、127.x、::1）一律免 key；
/// - 内置本地供应商（ollama、lmstudio、vllm、local）用 openai 协议、地址在局域网时也免 key——手机连电脑上的 Ollama 很常见。
pub fn is_keyless(provider_id: &str, base_url: &str, protocol: &str) -> bool {
    let Ok(u) = WebUrl::parse(base_url) else { return false };
    let host = u.hostname();
    if is_loopback_host(&host) {
        return true;
    }
    let id = provider_id.trim().to_lowercase();
    let proto = match protocol.trim().to_lowercase() {
        p if p.is_empty() => "openai".to_string(),
        p => p,
    };
    KEYLESS_PROVIDER_IDS.contains(&id.as_str()) && proto == "openai" && is_private_host(&host)
}

/// 鉴权的写法（电脑端 setup 的 `authStyle`：auto / bearer / x-api-key / both / api-key / query / none）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthStyle {
    /// `Authorization: Bearer <key>`。
    Bearer,
    /// `x-api-key: <key>`。
    XApiKey,
    /// 两个头都带。
    Both,
    /// `api-key: <key>`（Azure 风格的网关）。
    ApiKey,
    /// 地址查询参数 `key=<key>`；不带鉴权头。带 key 的地址绝不进日志和报错。
    Query,
    /// 不发任何鉴权（自建网关、内网服务），也不要求填 key。
    None,
}

/// 合法的鉴权写法（含表示「按协议默认」的 `auto`）。
pub const AUTH_STYLES: [&str; 7] = ["auto", "bearer", "x-api-key", "both", "api-key", "query", "none"];

impl AuthStyle {
    pub fn default_for(protocol: Protocol) -> AuthStyle {
        match protocol {
            Protocol::Anthropic => AuthStyle::XApiKey,
            _ => AuthStyle::Bearer,
        }
    }

    /// 解析用户填的写法：空串和 `auto` 是 `Ok(None)`（按协议默认）；不认识的写法报错。
    pub fn parse(s: &str) -> Result<Option<AuthStyle>, String> {
        match s.trim().to_lowercase().as_str() {
            "" | "auto" => Ok(None),
            "bearer" => Ok(Some(AuthStyle::Bearer)),
            "x-api-key" => Ok(Some(AuthStyle::XApiKey)),
            "both" => Ok(Some(AuthStyle::Both)),
            "api-key" => Ok(Some(AuthStyle::ApiKey)),
            "query" => Ok(Some(AuthStyle::Query)),
            "none" => Ok(Some(AuthStyle::None)),
            other => Err(format!("不认识的鉴权写法：{other}（只能是 {}）", AUTH_STYLES.join(" / "))),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            AuthStyle::Bearer => "bearer",
            AuthStyle::XApiKey => "x-api-key",
            AuthStyle::Both => "both",
            AuthStyle::ApiKey => "api-key",
            AuthStyle::Query => "query",
            AuthStyle::None => "none",
        }
    }
}

/// 默认温度（电脑端 `temperature == null ? 0.7`）。
pub const DEFAULT_TEMPERATURE: f64 = 0.7;

/// 合法的温度（0..=2，有限值）；不合法返回 None。
pub fn valid_temperature(t: Option<f64>) -> Option<f64> {
    t.filter(|v| v.is_finite() && (0.0..=2.0).contains(v))
}

/// 一个供应商的配置，不含任何密钥原文（密钥按 `key_ref` 在组装请求时才取）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderConfig {
    pub id: String,
    pub name: Option<String>,
    pub protocol: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub models: Vec<String>,
    /// `keystore:<槽位>`；没有就是 None。
    pub key_ref: Option<String>,
    pub enabled: bool,
    pub custom: bool,
    pub created_at: u64,
    /// 温度（0..=2）；None 用默认 0.7。
    pub temperature: Option<f64>,
    /// 鉴权写法（见 [`AuthStyle::parse`]）；None 或 `auto` 按协议默认。
    pub auth_style: Option<String>,
    /// 供应商级默认窗口（FFI 19 §1.19 F）：这个供应商的模型没有更具体的覆写时用它，来源记 User。
    pub context_window: Option<u64>,
}

/// 单次调用最终生效的档案。
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub base_url: String,
    pub model: String,
    pub models: Vec<String>,
    pub key_ref: Option<String>,
    pub max_tokens: u32,
    pub temperature: f64,
    /// 已归一化：空串表示不发任何思考参数。
    pub reasoning_effort: &'static str,
    /// 关思考兼容（逐模型覆写 `disable_thinking_compat`，电脑端 `strictNoThinking`）。
    pub strict_no_thinking: bool,
    pub prompt_cache: bool,
    pub prompt_cache_key: String,
    pub force_prompt_cache_key: bool,
    pub auth_style: AuthStyle,
    pub enabled: bool,
    pub custom: bool,
    pub created_at: u64,
}

impl Profile {
    /// 不需要 key：本机 / 局域网免 key 端点，或者鉴权写法是 `none`（不发鉴权）。
    pub fn keyless(&self) -> bool {
        self.auth_style == AuthStyle::None || is_keyless(&self.id, &self.base_url, self.protocol.as_str())
    }

    /// 配好了：启用、有地址、有 key 或免 key（仓库 `ready(providerId)`）。
    pub fn configured(&self) -> bool {
        self.enabled && !self.base_url.is_empty() && (self.key_ref.is_some() || self.keyless())
    }
}

/// 把一条供应商配置补全成档案（仓库 `normalizeProviderProfile`）。
pub fn normalize_provider_profile(raw: &ProviderConfig) -> Result<Profile, LlmError> {
    let protocol = normalize_protocol(raw.protocol.as_deref().unwrap_or(""))?;
    let id = match raw.id.trim() {
        "" => match protocol {
            Protocol::Anthropic => "anthropic".to_string(),
            Protocol::Gemini => "gemini".to_string(),
            Protocol::OpenAi => "deepseek-official".to_string(),
        },
        s => s.to_string(),
    };
    let preset = resolve_provider_preset(&id);
    // 模型列表照电脑端（v4.2.4 `providers.mjs:352-359`）：自己写的 model、自己的 models、预设的模型，依次去重合并；
    // 默认模型（下面）是自己写的 model，没写取列表第一个，也和电脑端的 `defaultModel` 一致
    let mut models: Vec<String> = Vec::new();
    let preset_ids = preset.into_iter().flat_map(|p| p.models.iter().map(|m| m.id.as_str()));
    for m in raw.model.iter().map(String::as_str).chain(raw.models.iter().map(String::as_str)).chain(preset_ids) {
        let m = m.trim();
        if !m.is_empty() && !models.iter().any(|x| x == m) {
            models.push(m.to_string());
        }
    }
    let model = raw
        .model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .or_else(|| models.first().cloned())
        .unwrap_or_else(|| match protocol {
            Protocol::Gemini => "gemini-2.5-flash".into(),
            Protocol::Anthropic => "claude-sonnet-4-5".into(),
            Protocol::OpenAi => "deepseek-chat".into(),
        });
    Ok(Profile {
        name: raw.name.clone().filter(|n| !n.trim().is_empty()).or_else(|| preset.map(|p| p.name.clone())).unwrap_or_else(|| id.clone()),
        base_url: normalize_base_url(raw.base_url.as_deref().unwrap_or(""), protocol, Some(&id)),
        protocol,
        model,
        models,
        key_ref: raw.key_ref.clone().filter(|r| !r.trim().is_empty()),
        max_tokens: 4096,
        temperature: valid_temperature(raw.temperature).unwrap_or(DEFAULT_TEMPERATURE),
        reasoning_effort: "",
        strict_no_thinking: false,
        prompt_cache: true,
        prompt_cache_key: String::new(),
        force_prompt_cache_key: false,
        // 写法不认识（文件被手改坏）时按协议默认，不让整个供应商不可用
        auth_style: raw.auth_style.as_deref().and_then(|s| AuthStyle::parse(s).ok().flatten()).unwrap_or(AuthStyle::default_for(protocol)),
        enabled: raw.enabled,
        custom: raw.custom && preset.is_none(),
        created_at: raw.created_at,
        id,
    })
}

/// 预设对应的档案（还没有任何用户配置时）。
pub fn preset_profile(id: &str) -> Option<Profile> {
    let p = resolve_provider_preset(id)?;
    normalize_provider_profile(&ProviderConfig {
        id: p.id.clone(),
        protocol: Some(p.protocol.clone()),
        enabled: true,
        ..Default::default()
    })
    .ok()
}

pub(crate) fn is_deepseek(p: &Profile) -> bool {
    let id = p.id.to_lowercase();
    let model = p.model.to_lowercase();
    let base = p.base_url.to_lowercase();
    id.contains("deepseek") || model.contains("deepseek") || base.contains("api.deepseek.com")
}

pub(crate) fn is_official_deepseek_endpoint(p: &Profile) -> bool {
    match WebUrl::parse(&p.base_url) {
        Ok(u) => {
            let host = u.hostname();
            host == "api.deepseek.com" || host.ends_with(".deepseek.com")
        }
        Err(_) => p.base_url.to_lowercase().contains("api.deepseek.com"),
    }
}

pub(crate) fn is_deepseek_v4_or_flash(model: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)deepseek[-_/]?v4|deepseek[-_/]?flash").expect("合法正则"));
    RE.is_match(model)
}

pub(crate) fn is_native_openai(p: &Profile) -> bool {
    p.id.to_lowercase() == "openai" || p.base_url.to_lowercase().contains("api.openai.com")
}

/// 归一化思考强度（对外入口）。
pub fn effort(raw: Option<&str>) -> &'static str {
    normalize_reasoning_effort(raw.unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_aliases() {
        assert_eq!(normalize_protocol("").unwrap(), Protocol::OpenAi);
        assert_eq!(normalize_protocol("Claude").unwrap(), Protocol::Anthropic);
        assert_eq!(normalize_protocol("google").unwrap(), Protocol::Gemini);
        assert!(matches!(normalize_protocol("grpc"), Err(LlmError::UnknownProtocol(_))));
        for p in [Protocol::OpenAi, Protocol::Anthropic, Protocol::Gemini] {
            assert!(p.implemented(), "{} 协议应已实现", p.as_str());
        }
    }

    #[test]
    fn base_url_normalization() {
        assert_eq!(normalize_base_url("https://x.example/v1/chat/completions/", Protocol::OpenAi, None), "https://x.example/v1");
        assert_eq!(normalize_base_url("https://x.example/chat/completions", Protocol::OpenAi, None), "https://x.example");
        assert_eq!(normalize_base_url("https://x.example/v1/messages", Protocol::Anthropic, None), "https://x.example");
        assert_eq!(normalize_base_url("https://x.example/v1beta/models/gemini-2.5-flash:streamGenerateContent", Protocol::Gemini, None), "https://x.example/v1beta");
        assert_eq!(normalize_base_url("", Protocol::OpenAi, Some("openai")), "https://api.openai.com/v1");
        assert_eq!(normalize_base_url("", Protocol::OpenAi, Some("anthropic")), "https://api.deepseek.com", "预设协议不对时用协议默认值");
        assert_eq!(normalize_base_url("  ", Protocol::OpenAi, None), "https://api.deepseek.com");
        // 同电脑端：anthropic 去掉 /v1，gemini 留空时默认带 /v1beta
        assert_eq!(normalize_base_url("https://x.example/v1/", Protocol::Anthropic, None), "https://x.example");
        assert_eq!(normalize_base_url("", Protocol::Anthropic, Some("claude")), "https://api.anthropic.com");
        assert_eq!(normalize_base_url("", Protocol::Gemini, None), "https://generativelanguage.googleapis.com/v1beta");
        assert_eq!(normalize_base_url("https://g.example/v1beta/models", Protocol::Gemini, None), "https://g.example/v1beta");
    }

    /// 对照仓库 `llm-anthropic-keyless.test.mjs` 的 PR #37 M7A。
    #[test]
    fn keyless_rules() {
        assert!(is_keyless("anything", "http://127.0.0.1:8080/v1", "openai"));
        assert!(is_keyless("anything", "http://localhost:1234/v1", "anthropic"), "回环地址不看协议");
        assert!(is_keyless("x", "http://[::1]:8000", ""));
        assert!(is_keyless("ollama", "http://192.168.1.20:11434/v1", "openai"));
        assert!(is_keyless("lm-studio", "http://10.0.0.5:1234/v1", ""));
        assert!(is_keyless("vllm", "http://172.20.1.1:8000/v1", "openai"));
        assert!(is_keyless("local", "http://mypc.local:11434/v1", "openai"));
        assert!(!is_keyless("ollama", "http://192.168.1.20:11434/v1", "anthropic"), "局域网免 key 只认 openai 协议");
        assert!(!is_keyless("my-relay", "http://192.168.1.20:11434/v1", "openai"), "局域网免 key 只认内置本地供应商");
        assert!(!is_keyless("ollama", "https://ollama.example.com/v1", "openai"));
        assert!(!is_keyless("deepseek-official", "https://api.deepseek.com", "openai"));
        assert!(!is_keyless("ollama", "not a url", "openai"));
    }

    #[test]
    fn profile_defaults_from_preset() {
        let p = preset_profile("deepseek").unwrap();
        assert_eq!((p.id.as_str(), p.model.as_str(), p.base_url.as_str()), ("deepseek-official", "deepseek-flash", "https://api.deepseek.com"));
        assert!(!p.configured(), "没有 key 的预设不算配好");
        let o = preset_profile("ollama").unwrap();
        assert!(o.configured(), "本机 Ollama 免 key");
        let custom = normalize_provider_profile(&ProviderConfig {
            id: "my-relay".into(),
            base_url: Some("https://relay.example/v1/".into()),
            model: Some("deepseek-v4.1-flash".into()),
            key_ref: Some("keystore:my-relay".into()),
            enabled: true,
            custom: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!((custom.base_url.as_str(), custom.models.clone()), ("https://relay.example/v1", vec!["deepseek-v4.1-flash".to_string()]));
        assert!(custom.configured() && custom.custom);
        assert!(is_deepseek(&custom) && !is_official_deepseek_endpoint(&custom) && is_deepseek_v4_or_flash(&custom.model));
    }

    /// 鉴权写法与温度（FFI 17，UI-CONTRACT §1.17 G）：auto 按协议默认；坏值宽松回落；none 不要 key。
    /// H-13：模型列表 = 自己写的 model + 自己的 models + 预设的模型，去重保序；默认模型是 model，没写取列表第一个（同电脑端 defaultModel）。
    #[test]
    fn model_list_merges_like_desktop() {
        let cfg = |id: &str, model: Option<&str>, models: &[&str]| ProviderConfig {
            id: id.into(),
            protocol: Some("openai".into()),
            base_url: Some("https://relay.example/v1".into()),
            model: model.map(str::to_string),
            models: models.iter().map(|m| m.to_string()).collect(),
            enabled: true,
            ..Default::default()
        };
        // 预设：自己加的模型排前面，预设的接在后面，重复的只留一个
        let p = normalize_provider_profile(&cfg("deepseek-official", None, &["my-model", "deepseek-chat"])).unwrap();
        assert_eq!(p.models, ["my-model", "deepseek-chat", "deepseek-flash", "deepseek-v4-pro", "deepseek-reasoner"]);
        assert_eq!(p.model, "my-model", "没写 model：取列表第一个");
        // 自定义：model 不在 models 里也进列表，排第一
        let p = normalize_provider_profile(&cfg("my-relay", Some("x-pro"), &["a", " ", "b", "a"])).unwrap();
        assert_eq!((p.models.clone(), p.model.as_str()), (vec!["x-pro".to_string(), "a".into(), "b".into()], "x-pro"));
        // 什么都没写：预设的第一个；自定义又没预设就按协议默认
        assert_eq!(normalize_provider_profile(&cfg("deepseek-official", None, &[])).unwrap().model, "deepseek-flash");
        let p = normalize_provider_profile(&cfg("my-relay", Some("  "), &[])).unwrap();
        assert!(p.models.is_empty() && p.model == "deepseek-chat", "{p:?}");
    }

    #[test]
    fn auth_style_and_temperature() {
        assert_eq!(AuthStyle::parse(" Auto "), Ok(None));
        assert_eq!(AuthStyle::parse(""), Ok(None));
        for s in &AUTH_STYLES[1..] {
            let st = AuthStyle::parse(s).unwrap().unwrap();
            assert_eq!(st.as_str(), *s, "往返一致");
        }
        assert!(AuthStyle::parse("cookie").is_err());
        let base = |style: Option<&str>, temp: Option<f64>, proto: &str| {
            normalize_provider_profile(&ProviderConfig {
                id: "my-relay".into(),
                protocol: Some(proto.into()),
                base_url: Some("https://relay.example/v1".into()),
                enabled: true,
                custom: true,
                temperature: temp,
                auth_style: style.map(str::to_string),
                ..Default::default()
            })
            .unwrap()
        };
        assert_eq!(base(None, None, "anthropic").auth_style, AuthStyle::XApiKey);
        assert_eq!(base(Some("auto"), None, "openai").auth_style, AuthStyle::Bearer);
        assert_eq!(base(Some("query"), None, "gemini").auth_style, AuthStyle::Query);
        assert_eq!(base(Some("乱写"), None, "anthropic").auth_style, AuthStyle::XApiKey, "坏值按协议默认");
        assert_eq!(base(None, Some(1.3), "openai").temperature, 1.3);
        assert_eq!(base(None, None, "openai").temperature, DEFAULT_TEMPERATURE);
        assert_eq!(base(None, Some(9.0), "openai").temperature, DEFAULT_TEMPERATURE, "越界的温度回落默认");
        assert_eq!(base(None, Some(f64::NAN), "openai").temperature, DEFAULT_TEMPERATURE);
        let none = base(Some("none"), None, "openai");
        assert!(none.keyless() && none.configured(), "不发鉴权的供应商不要 key");
        assert!(!base(Some("query"), None, "openai").keyless());
    }
}
