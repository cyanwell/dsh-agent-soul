//! LLM 客户端（移植仓库 `client.mjs` 的 `LlmClient`，DESIGN.md §2.11）。openai 兼容、anthropic、gemini 三种协议。
//!
//! 一次 openai 兼容调用的流程（`chat`；anthropic / gemini 见 `chat_anthropic` / `chat_gemini`）：
//! 1. 解析档案；没地址、没 key 又不是免 key 的端点 → `NotConfigured`（发出前就失败，不重试）。
//! 2. 组装请求体；这个「地址 + 模型」之前拒收过「工具结果 → user」的话，包尾直接并进工具结果。
//! 3. 严格模板兜底：400 / 422 / 500 且报错是「角色顺序 / 模板渲染」类，把包尾并进最后一条工具结果重发一次；
//!    成功了按「地址 + 模型」记住（最多记 64 个，满了清空）。
//! 4. 400 降级，最多 2 轮：只去掉报错里点名的扩展字段；一个都没点名但说了 unknown / unsupported 之类就全去掉；
//!    这一轮一个都没去掉而请求体里还有扩展字段，也全去掉再试一次（简陋网关只回 bad request）。
//!    DeepSeek 特例：报错只点名 `reasoning_effort` 时，改发一次 `thinking: enabled`。
//!    上下文超长的 400 不降级，原样报错（交给上层压缩自愈）。
//! 5. 关思考兼容（逐模型覆写 `disable_thinking_compat`，电脑端 `strictNoThinking`）：DeepSeek、挡位 off 时
//!    在 `reasoning_effort: "none"`、`thinking: disabled`、什么都不发三种写法间试探，按「地址 + 模型」记住实测可用的写法。
//! 6. 读流或读 JSON。
//!
//! `chat_retry` 在外面包一层退避重试：只重试发出前的网络失败、429 和 5xx，其余直接停。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_TYPE, HeaderName, HeaderValue};
use http::Method;
use regex::Regex;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::body::{
    ChatRequest, OffThinkingMode, WireBody, build_openai_body_with, has_extensions, merge_tail_into_tool_result, strip_reasoning_content,
};
use crate::body_anthropic::build_anthropic_body;
use crate::body_gemini::{build_gemini_body, encode_path_segment, strip_thinking_config};
use crate::error::{LlmError, is_context_overflow, provider_error_excerpt, safe_error_text};
use crate::http::{Http, Resolver, Sent, Timeouts};
use crate::model_profile::ModelOverride;
use crate::presets::resolve_provider_preset;
use crate::profile::{
    AuthStyle, DEFAULT_TEMPERATURE, Profile, Protocol, ProviderConfig, effort, is_deepseek, is_deepseek_v4_or_flash, is_official_deepseek_endpoint,
    normalize_provider_profile, preset_profile, valid_temperature,
};
use crate::sse::{Delta, OpenAiStream, Parsed, SseDecoder, ToolCall, parse_non_stream};
use crate::sse_anthropic::{AnthropicStream, parse_anthropic_message};
use crate::sse_gemini::{GeminiStream, parse_gemini_response};
use crate::usage::{Usage, UsageAcc};

/// anthropic Messages API 必填的版本头（电脑端 `ANTHROPIC_VERSION`）。
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
/// 非流式响应体的上限。
const MAX_JSON_BODY: usize = 16 * 1024 * 1024;

/// 按引用取出明文 key（`keystore:<槽位>`）。只在组装请求时调用，用完即清（`Zeroizing`）。
pub trait KeySource: Send + Sync {
    fn reveal(&self, key_ref: &str) -> Result<Option<Zeroizing<String>>, LlmError>;
}

/// 客户端的全部配置（不含任何密钥原文）。`reconfigure` 一次性整体替换。
#[derive(Debug, Clone)]
pub struct ClientSettings {
    /// 默认供应商。
    pub provider: String,
    /// 默认模型；不填用供应商自己的默认模型。
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    /// 用户配置过的供应商（预设和自定义）。没配置过的预设按预设补全。
    pub providers: Vec<ProviderConfig>,
    pub stream: bool,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub prompt_cache: bool,
    pub prompt_cache_key: Option<String>,
    /// 逐模型覆写：供应商 id → 模型名 → 覆写（已校验）。只影响请求里的思考挡位和 `max_tokens`。
    pub model_overrides: BTreeMap<String, BTreeMap<String, ModelOverride>>,
    /// 只写模型名、不分供应商的覆写（FFI 19 §1.19 F，已校验）：模型名 → 覆写。优先级在「供应商 + 模型」的覆写之后。
    pub global_model_overrides: BTreeMap<String, ModelOverride>,
    /// 探测时记下的上游窗口：供应商 id → 模型 id → 窗口（FFI 19 §1.19 F，来源 Upstream）。
    pub upstream_windows: BTreeMap<String, BTreeMap<String, u64>>,
}

impl ClientSettings {
    /// 这个模型「供应商 + 模型」的覆写（不含只写模型名的那层）。
    pub fn model_override(&self, provider: &str, model: &str) -> Option<&ModelOverride> {
        self.model_overrides.get(provider).and_then(|m| m.get(model))
    }

    /// 只写模型名的覆写（精确匹配模型名，同电脑端 llm.modelOverrides[mid]）。
    pub fn global_model_override(&self, model: &str) -> Option<&ModelOverride> {
        self.global_model_overrides.get(model.trim())
    }

    /// 两层覆写合起来（供应商 + 模型的逐项优先），请求里的思考挡位、`max_tokens` 用它。
    pub fn merged_override(&self, provider: &str, model: &str) -> ModelOverride {
        crate::model_profile::layered_override(self.model_override(provider, model), self.global_model_override(model))
    }

    /// 这个模型窗口的其余来源：只写模型名的覆写、供应商级默认窗口、探测记下的上游窗口。
    pub fn window_inputs(&self, provider: &str, model: &str) -> crate::model_profile::WindowInputs<'_> {
        crate::model_profile::WindowInputs {
            global_override: self.global_model_override(model),
            provider_window: self.providers.iter().find(|c| c.id.trim() == provider).and_then(|c| c.context_window),
            upstream_window: self.upstream_windows.get(provider).and_then(|m| crate::probe::upstream_window_for(m, model)),
        }
    }

    /// 合成这个模型实际怎么用：六级窗口优先级都算上（见 [`crate::model_profile`] 模块说明）。
    pub fn effective_model(&self, provider: &str, model: &str) -> crate::model_profile::EffectiveModel {
        crate::model_profile::effective_model_with(provider, model, self.model_override(provider, model), self.window_inputs(provider, model))
    }
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            provider: "deepseek-official".into(),
            model: None,
            reasoning_effort: None,
            providers: Vec::new(),
            stream: true,
            max_tokens: None,
            temperature: None,
            prompt_cache: true,
            prompt_cache_key: None,
            model_overrides: BTreeMap::new(),
            global_model_overrides: BTreeMap::new(),
            upstream_windows: BTreeMap::new(),
        }
    }
}

/// 单次调用的覆盖项。
#[derive(Debug, Clone, Default)]
pub struct CallOpts {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub prompt_cache_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatResult {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Option<Usage>,
    /// 本次回复的「协议原样思考载荷」（电脑端 `thinkingPayload`），供同一回合后续步骤以 `__thinking` 回传：
    /// - openai：`{"protocol":"openai","reasoningContent":"…"}`（有思考文字时）；
    /// - anthropic：`{"protocol":"anthropic","blocks":[{"type":"thinking","thinking":"…","signature":"…"}, {"type":"redacted_thinking","data":"…"}]}`
    ///   （按收到的顺序，只收带签名的 thinking 和带 data 的 redacted_thinking）；
    /// - gemini：`{"protocol":"gemini","thoughtParts":[{"thought":true,"text":"…","thoughtSignature":"…"}],"callSignatures":{"<工具调用 id>":"<签名>"}}`
    ///   （收到过任何签名才有）。
    pub thinking: Option<Value>,
}

impl ChatResult {
    fn from_parsed(p: Parsed, usage: Option<Usage>) -> Self {
        Self { text: p.text, reasoning: p.reasoning, tool_calls: p.tool_calls, usage, thinking: p.thinking }
    }
}

/// 运行统计（绝不含密钥）。`reconfigure` 不清零。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClientStats {
    pub calls: u64,
    pub failures: u64,
    pub last_call_at_ms: Option<u64>,
    pub last_ok_at_ms: Option<u64>,
    pub last_latency_ms: Option<u64>,
    pub last_error: Option<String>,
    pub usage: Option<Usage>,
}

struct Resolved {
    settings: ClientSettings,
    profiles: BTreeMap<String, Profile>,
}

impl Resolved {
    fn build(settings: ClientSettings) -> Resolved {
        let mut profiles = BTreeMap::new();
        for raw in &settings.providers {
            // 坏的供应商项跳过，不让整个客户端起不来（同仓库）
            if let Ok(p) = normalize_provider_profile(raw) {
                profiles.insert(p.id.clone(), p);
            }
        }
        Resolved { settings, profiles }
    }

    /// 按 id 或别名找档案：先找配置过的，再按预设补全。
    fn find(&self, id: &str) -> Option<Profile> {
        let id = id.trim();
        if let Some(p) = self.profiles.get(id) {
            return Some(p.clone());
        }
        let preset = resolve_provider_preset(id)?;
        self.profiles.get(&preset.id).cloned().or_else(|| preset_profile(&preset.id))
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 「角色顺序 / 模板渲染」类的报错（仓库 `STRICT_TEMPLATE_REJECT_RE`）。
static STRICT_TEMPLATE_REJECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)roles must alternate|must alternate (?:between )?(?:user|roles)|after the optional system message|unexpected (?:message )?role|after role ['"]?tool|(?:jinja|chat[ _-]?template)[^\n]{0,80}(?:error|exception|fail|raise)|error rendering prompt"#)
        .expect("合法正则")
});
const STRICT_TEMPLATE_STATUSES: [u16; 3] = [400, 422, 500];
const MAX_STRICT_TEMPLATES: usize = 64;
/// 关思考写法、gemini 拒收 `thinkingBudget: 0` 这两份记忆的上限（满了清空，同严格模板）。
const MAX_REMEMBERED: usize = 64;

/// 一次 HTTP 往返的结果：还没读的响应，或已经读出来的报错正文（严格模板判断时读过一次）。
enum Resp {
    Live(Sent),
    Buffered { status: u16, text: String },
}

impl Resp {
    fn status(&self) -> u16 {
        match self {
            Resp::Live(s) => s.status,
            Resp::Buffered { status, .. } => *status,
        }
    }

    fn ok(&self) -> bool {
        (200..300).contains(&self.status())
    }

    async fn text(self, cancel: &CancellationToken) -> String {
        match self {
            Resp::Live(s) => s.error_text(cancel).await,
            Resp::Buffered { text, .. } => text,
        }
    }
}

pub struct LlmClient {
    http: Http,
    state: RwLock<Arc<Resolved>>,
    strict_templates: Mutex<HashSet<String>>,
    /// 关思考兼容：「地址 + 模型」→ 实测可用的关思考写法（电脑端 `#offThinkingModes`）。
    off_thinking_modes: Mutex<HashMap<String, OffThinkingMode>>,
    /// 拒收 gemini `thinkingBudget: 0` 的「地址 + 模型」：记住后挡位 off 时直接不发 thinkingConfig（电脑端 `#noGeminiThinkingOff`）。
    no_gemini_thinking_off: Mutex<HashSet<String>>,
    stats: Mutex<ClientStats>,
    keys: Arc<dyn KeySource>,
}

impl LlmClient {
    pub fn new(settings: ClientSettings, keys: Arc<dyn KeySource>) -> Result<Self, LlmError> {
        let tls = crate::tls_client_config()?;
        Ok(Self::with_http(settings, keys, Http::new(tls, Resolver::system(), Timeouts::default())))
    }

    /// 测试用：换 TLS 信任根、解析器或超时。
    pub fn with_http(settings: ClientSettings, keys: Arc<dyn KeySource>, http: Http) -> Self {
        Self {
            http,
            state: RwLock::new(Arc::new(Resolved::build(settings))),
            strict_templates: Mutex::new(HashSet::new()),
            off_thinking_modes: Mutex::new(HashMap::new()),
            no_gemini_thinking_off: Mutex::new(HashSet::new()),
            stats: Mutex::new(ClientStats::default()),
            keys,
        }
    }

    /// 热重载：一次性替换全部配置，运行统计和严格模板记忆都保留。
    pub fn reconfigure(&self, settings: ClientSettings) {
        let next = Arc::new(Resolved::build(settings));
        *self.state.write().unwrap_or_else(|p| p.into_inner()) = next;
    }

    fn current(&self) -> Arc<Resolved> {
        self.state.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn settings(&self) -> ClientSettings {
        self.current().settings.clone()
    }

    pub fn stats(&self) -> ClientStats {
        self.stats.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// 单次调用最终生效的档案。
    pub fn resolve_profile(&self, opts: &CallOpts) -> Result<Profile, LlmError> {
        let r = self.current();
        let s = &r.settings;
        let id = opts.provider.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&s.provider);
        let mut p = r.find(id).ok_or_else(|| LlmError::NotConfigured(format!("没有这个供应商：{id}")))?;
        let is_default = r.find(&s.provider).is_some_and(|d| d.id == p.id);
        if let Some(m) = opts.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            p.model = m.to_string();
        } else if is_default && let Some(m) = s.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            p.model = m.to_string();
        }
        // 逐模型覆写（电脑端 client.mjs:921-928）：调用方显式给的 > 这个模型的覆写（供应商 + 模型 > 只写模型名，逐项）> 全局设置
        let merged = s.merged_override(&p.id, &p.model);
        let ov = Some(&merged);
        let ov_effort = ov.and_then(|o| o.default_reasoning_effort.as_deref()).filter(|e| !e.is_empty());
        p.reasoning_effort = effort(opts.reasoning_effort.as_deref().or(ov_effort).or(s.reasoning_effort.as_deref()));
        p.strict_no_thinking = ov.and_then(|o| o.disable_thinking_compat).unwrap_or(false);
        p.max_tokens = opts.max_tokens.or(ov.and_then(|o| o.max_output_tokens)).or(s.max_tokens).unwrap_or(4096);
        // 温度：调用方显式给的 > 这个供应商自己配的 > 全局设置 > 0.7（电脑端 `c.temperature ?? baseProf.temperature`）
        let own = s.providers.iter().find(|c| c.id.trim() == p.id).and_then(|c| valid_temperature(c.temperature));
        p.temperature = opts.temperature.or(own).or(s.temperature).unwrap_or(DEFAULT_TEMPERATURE);
        p.prompt_cache = s.prompt_cache;
        p.prompt_cache_key = opts.prompt_cache_key.clone().or_else(|| s.prompt_cache_key.clone()).unwrap_or_default().trim().to_string();
        Ok(p)
    }

    /// 组装请求体（按协议；会用到严格模板、关思考写法、gemini 关思考这几份记忆）。
    pub fn build_body(&self, req: &ChatRequest, prof: &Profile) -> WireBody {
        let stream = self.current().settings.stream;
        match prof.protocol {
            Protocol::OpenAi => {
                let key = strict_key(prof);
                let strict = self.strict_templates.lock().unwrap_or_else(|p| p.into_inner()).contains(&key);
                let off_mode = self.off_thinking_modes.lock().unwrap_or_else(|p| p.into_inner()).get(&key).copied();
                build_openai_body_with(req, prof, stream, strict, off_mode)
            }
            Protocol::Anthropic => build_anthropic_body(req, prof, stream, prof.prompt_cache),
            Protocol::Gemini => build_gemini_body(req, prof, self.gemini_effort(prof)),
        }
    }

    /// 关思考兼容记住的写法（测试和排障用）。
    pub fn remembered_off_thinking(&self, prof: &Profile) -> Option<OffThinkingMode> {
        self.off_thinking_modes.lock().unwrap_or_else(|p| p.into_inner()).get(&strict_key(prof)).copied()
    }

    fn remember_off_thinking(&self, prof: &Profile, mode: OffThinkingMode) {
        let key = strict_key(prof);
        let mut map = self.off_thinking_modes.lock().unwrap_or_else(|p| p.into_inner());
        if map.len() >= MAX_REMEMBERED && !map.contains_key(&key) {
            map.clear();
        }
        map.insert(key, mode);
    }

    /// gemini 这次实际用的挡位：端点拒收过 `thinkingBudget: 0` 时，off 换成空串（不发 thinkingConfig）。
    fn gemini_effort(&self, prof: &Profile) -> &'static str {
        let eff = prof.reasoning_effort;
        if eff == "off" && self.no_gemini_thinking_off.lock().unwrap_or_else(|p| p.into_inner()).contains(&strict_key(prof)) { "" } else { eff }
    }

    /// 一次调用（不重试）。
    pub async fn chat(
        &self,
        req: &ChatRequest,
        opts: &CallOpts,
        on_delta: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatResult, LlmError> {
        let t0 = Instant::now();
        {
            let mut st = self.stats.lock().unwrap_or_else(|p| p.into_inner());
            st.calls += 1;
            st.last_call_at_ms = Some(now_ms());
        }
        let result = self.chat_inner(req, opts, on_delta, cancel).await;
        let mut st = self.stats.lock().unwrap_or_else(|p| p.into_inner());
        st.last_latency_ms = Some(t0.elapsed().as_millis() as u64);
        match &result {
            Ok(r) => {
                st.last_ok_at_ms = Some(now_ms());
                if r.usage.is_some() {
                    st.usage = r.usage.clone();
                }
            }
            Err(e) => {
                st.failures += 1;
                st.last_error = Some(safe_error_text(&e.to_string()));
            }
        }
        result
    }

    async fn chat_inner(
        &self,
        req: &ChatRequest,
        opts: &CallOpts,
        on_delta: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatResult, LlmError> {
        let prof = self.resolve_profile(opts)?;
        if !prof.protocol.implemented() {
            return Err(LlmError::ProtocolNotImplemented(prof.protocol.as_str().into()));
        }
        let key: Zeroizing<String> = match prof.key_ref.as_deref() {
            Some(r) => self.keys.reveal(r)?.unwrap_or_default(),
            None => Zeroizing::new(String::new()),
        };
        let key = if prof.base_url.is_empty() || key.is_empty() {
            // 本机免 key 端点（Ollama / LM Studio / vLLM / 回环地址）给占位 key
            if prof.keyless() {
                Zeroizing::new("local".to_string())
            } else {
                return Err(LlmError::NotConfigured(format!("缺 baseUrl 或 apiKey（provider={}）", prof.id)));
            }
        } else {
            key
        };
        let r = match prof.protocol {
            Protocol::OpenAi => self.chat_openai(req, &prof, &key, on_delta, cancel).await,
            Protocol::Anthropic => self.chat_anthropic(req, &prof, &key, on_delta, cancel).await,
            Protocol::Gemini => self.chat_gemini(req, &prof, &key, on_delta, cancel).await,
        };
        // 上游报错正文可能原样回显 key（有的网关 401 会这样）：按字面值抹掉，不靠格式猜
        let r = r.map_err(|e| redact_key_in_error(e, &key));
        if prof.auth_style == AuthStyle::Query {
            // key 在地址里：报错回显的地址里可能是转义过的 key，也可能是很短的 key；连同 `key=` 参数一起抹掉
            return r.map_err(|e| redact_query_key(redact_key_in_error(e, &encode_path_segment(&key))));
        }
        r
    }

    /// 请求头（电脑端 `headers()`），key 一律标成敏感值（不进 Debug 输出）。按鉴权写法：
    /// - `none` / `query`：不带鉴权头（`query` 的 key 在地址里，见 [`Self::request_url`]）；
    /// - `api-key`：`api-key: <key>`（三种协议都一样）；
    /// - 其余按协议：
    ///   - openai：`bearer` 发 `Authorization: Bearer`，`x-api-key` 发 `x-api-key`，`both` 两个都发；
    ///   - anthropic：`anthropic-version: 2023-06-01`，按写法带 `x-api-key`（Bearer 以外）和 / 或 `Authorization: Bearer`（Bearer、Both）；
    ///   - gemini：`x-goog-api-key`（同电脑端，gemini 不看这三种写法）。
    fn headers(prof: &Profile, key: &str) -> Result<Vec<(HeaderName, HeaderValue)>, LlmError> {
        let secret = |s: String| -> Result<HeaderValue, LlmError> {
            let mut v = HeaderValue::from_str(&s).map_err(|_| LlmError::NotConfigured("API Key 里有不能放进请求头的字符".into()))?;
            v.set_sensitive(true);
            Ok(v)
        };
        let mut h = vec![(CONTENT_TYPE, HeaderValue::from_static("application/json"))];
        if prof.protocol == Protocol::Anthropic {
            h.push((HeaderName::from_static("anthropic-version"), HeaderValue::from_static(ANTHROPIC_VERSION)));
        }
        let style = prof.auth_style;
        match (prof.protocol, style) {
            (_, AuthStyle::None | AuthStyle::Query) => {}
            (_, AuthStyle::ApiKey) => h.push((HeaderName::from_static("api-key"), secret(key.to_string())?)),
            (Protocol::Gemini, _) => h.push((HeaderName::from_static("x-goog-api-key"), secret(key.to_string())?)),
            (Protocol::OpenAi | Protocol::Anthropic, _) => {
                if style != AuthStyle::Bearer {
                    h.push((HeaderName::from_static("x-api-key"), secret(key.to_string())?));
                }
                if matches!(style, AuthStyle::Bearer | AuthStyle::Both) {
                    h.push((AUTHORIZATION, secret(format!("Bearer {key}"))?));
                }
            }
        }
        Ok(h)
    }

    /// 实际发请求的地址：鉴权写法是 `query` 时在端点后面加 `key=<key>`（转义过）。
    /// 这个地址只交给 HTTP 层，不进日志、不进报错、不进 [`ClientStats`]；用完清零。
    fn request_url(&self, prof: &Profile, key: &str) -> Zeroizing<String> {
        let url = self.endpoint(prof);
        if prof.auth_style != AuthStyle::Query {
            return Zeroizing::new(url);
        }
        let sep = if url.contains('?') { '&' } else { '?' };
        Zeroizing::new(format!("{url}{sep}key={}", encode_path_segment(key)))
    }

    /// 这次调用的端点（电脑端 `endpoint()`）。
    pub fn endpoint(&self, prof: &Profile) -> String {
        match prof.protocol {
            Protocol::OpenAi => format!("{}/chat/completions", prof.base_url),
            Protocol::Anthropic => {
                if prof.base_url.ends_with("/v1") { format!("{}/messages", prof.base_url) } else { format!("{}/v1/messages", prof.base_url) }
            }
            Protocol::Gemini => {
                let model = if prof.model.is_empty() { "gemini-2.5-flash" } else { prof.model.as_str() };
                let tail = if self.current().settings.stream { ":streamGenerateContent?alt=sse" } else { ":generateContent" };
                format!("{}/models/{}{tail}", prof.base_url, encode_path_segment(model))
            }
        }
    }

    async fn post(&self, url: &str, headers: &[(HeaderName, HeaderValue)], body: &Value, cancel: &CancellationToken) -> Result<Resp, LlmError> {
        let bytes = Bytes::from(serde_json::to_vec(body).map_err(|e| LlmError::Decode(e.to_string()))?);
        Ok(Resp::Live(self.http.send(Method::POST, url, headers.to_vec(), bytes, cancel).await?))
    }

    fn remember_strict(&self, prof: &Profile) {
        let mut set = self.strict_templates.lock().unwrap_or_else(|p| p.into_inner());
        if set.len() >= MAX_STRICT_TEMPLATES {
            set.clear();
        }
        set.insert(strict_key(prof));
    }

    async fn chat_openai(
        &self,
        req: &ChatRequest,
        prof: &Profile,
        key: &str,
        on_delta: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatResult, LlmError> {
        let stream = self.current().settings.stream;
        let mut wire = self.build_body(req, prof);
        let url = self.request_url(prof, key);
        let headers = Self::headers(prof, key)?;
        let mut resp = self.post(&url, &headers, &wire.body, cancel).await?;
        // 关思考兼容：这次是否按「关思考」发了 reasoning_effort: none 或 thinking: disabled，以及最初用的写法
        let sent_off_thinking = prof.strict_no_thinking
            && prof.reasoning_effort == "off"
            && OffThinkingMode::of_body(&wire.body) != OffThinkingMode::Omit;
        let initial_off_mode = OffThinkingMode::of_body(&wire.body);

        // 严格聊天模板兜底
        if !resp.ok() && STRICT_TEMPLATE_STATUSES.contains(&resp.status())
            && let Some(merged) = merge_tail_into_tool_result(&wire)
        {
            let status = resp.status();
            let err_text = resp.text(cancel).await;
            if STRICT_TEMPLATE_REJECT.is_match(&err_text) {
                wire = merged;
                resp = self.post(&url, &headers, &wire.body, cancel).await?;
                if resp.ok() {
                    self.remember_strict(prof);
                }
            } else {
                resp = Resp::Buffered { status, text: err_text };
            }
        }

        // 400 定向降级，最多 2 轮
        static GENERIC_UNKNOWN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)unknown|unrecognized|extra_forbidden|not\s+supported|unsupported|invalid\s+param|unexpected").expect("合法正则")
        });
        static MENTIONS_STREAM_OPTIONS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)stream_options|include_usage").expect("合法正则"));
        static MENTIONS_THINKING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)thinking").expect("合法正则"));
        static MENTIONS_EFFORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)reasoning_effort|reasoning\s+effort").expect("合法正则"));
        static MENTIONS_CACHE_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)prompt_cache_key").expect("合法正则"));
        static MENTIONS_RC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)reasoning_content").expect("合法正则"));
        // 「缺了 reasoning_content」类的报错：要的正是它，不能去掉
        static RC_REQUIRED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)missing|required|must\s+(?:be\s+)?(?:include|provide|pass)").expect("合法正则"));
        let mut fallback_to_thinking_tried = false;
        for _ in 0..2 {
            if resp.ok() || resp.status() != 400 || !has_extensions(&wire.body) {
                break;
            }
            let err_text = resp.text(cancel).await;
            // 上下文超长：不降级重发，原样报错（交给上层压缩自愈）
            if is_context_overflow(400, &err_text, "openai") {
                return Err(LlmError::Http { status: 400, excerpt: provider_error_excerpt(&err_text) });
            }
            let mut retry = wire.body.clone();
            let obj = retry.as_object_mut().expect("请求体是对象");
            let had_thinking = obj.contains_key("thinking");
            let mut stripped = false;
            let mentions_stream_options = MENTIONS_STREAM_OPTIONS.is_match(&err_text);
            let mentions_thinking = MENTIONS_THINKING.is_match(&err_text);
            let mentions_effort = MENTIONS_EFFORT.is_match(&err_text);
            let mentions_cache_key = MENTIONS_CACHE_KEY.is_match(&err_text);
            let mentions_rc = MENTIONS_RC.is_match(&err_text);
            let mentions_specific = mentions_stream_options || mentions_thinking || mentions_effort || mentions_cache_key || mentions_rc;
            let wildcard = !mentions_specific && GENERIC_UNKNOWN.is_match(&err_text);

            if obj.contains_key("stream_options") && (mentions_stream_options || wildcard) {
                obj.remove("stream_options");
                stripped = true;
            }
            if had_thinking && (mentions_thinking || wildcard) {
                obj.remove("thinking");
                stripped = true;
            }
            if obj.contains_key("reasoning_effort") && (mentions_effort || wildcard) {
                obj.remove("reasoning_effort");
                stripped = true;
                let want = prof.reasoning_effort;
                if is_deepseek(prof)
                    && !had_thinking
                    && !obj.contains_key("thinking")
                    && !mentions_thinking
                    && mentions_effort
                    && !fallback_to_thinking_tried
                    && !want.is_empty()
                {
                    // 关思考兼容下拒收 reasoning_effort: none 时改发 thinking: disabled（电脑端 2.5.0）
                    let kind = if want == "off" { "disabled" } else { "enabled" };
                    obj.insert("thinking".into(), json!({"type": kind}));
                    fallback_to_thinking_tried = true;
                }
            }
            if obj.contains_key("prompt_cache_key") && (mentions_cache_key || wildcard) {
                obj.remove("prompt_cache_key");
                stripped = true;
            }
            // 轮内回传的思考：网关不认这个字段才去掉；报「缺了它」时留着（去掉只会更糟）
            let rc_unwanted = (mentions_rc && !RC_REQUIRED.is_match(&err_text)) || wildcard;
            if rc_unwanted && strip_reasoning_content(&mut retry) {
                stripped = true;
            }
            if !stripped && has_extensions(&retry) && !(mentions_rc && RC_REQUIRED.is_match(&err_text)) {
                // 简陋网关只回 bad request、不点名字段：去掉全部扩展字段再试一次
                let obj = retry.as_object_mut().expect("请求体是对象");
                for k in ["stream_options", "reasoning_effort", "thinking", "prompt_cache_key"] {
                    obj.remove(k);
                }
                strip_reasoning_content(&mut retry);
                stripped = true;
            }
            if !stripped {
                return Err(LlmError::Http { status: 400, excerpt: provider_error_excerpt(&err_text) });
            }
            wire.body = retry;
            resp = self.post(&url, &headers, &wire.body, cancel).await?;
            // 关思考兼容：降级重发成功了，记住这次实际用的写法（含「什么都不发」）
            if resp.ok() && sent_off_thinking {
                self.remember_off_thinking(prof, OffThinkingMode::of_body(&wire.body));
            }
        }

        let sent = into_live(resp, cancel).await?;
        let mut usage = UsageAcc::default();
        let (text, reasoning, tool_calls) = if stream {
            let mut sent = sent;
            let mut dec = SseDecoder::default();
            let mut acc = OpenAiStream::default();
            while let Some(chunk) = sent.next_chunk(cancel).await? {
                for data in dec.push(&chunk)? {
                    acc.feed_data(&data, &mut usage, on_delta);
                }
            }
            acc.finish()
        } else {
            parse_non_stream(&read_json_body(sent, cancel).await?, &mut usage, on_delta)?
        };
        if sent_off_thinking {
            self.observe_off_thinking(prof, initial_off_mode, &reasoning);
        }
        let thinking = (!reasoning.is_empty()).then(|| json!({"protocol": "openai", "reasoningContent": reasoning}));
        Ok(ChatResult { text, reasoning, tool_calls, usage: usage.usage, thinking })
    }

    /// 关思考兼容：第一次就成功时看效果再记（电脑端 `observeOffThinkingEffect`）。
    /// 还没记住写法时：没出思考 → 记住最初的写法；出了思考 → 换一种（`none` 换 `disabled`；
    /// V4 / Flash 走中转站时 `disabled` 换 `none`）。
    fn observe_off_thinking(&self, prof: &Profile, initial: OffThinkingMode, reasoning: &str) {
        if initial == OffThinkingMode::Omit || !is_deepseek(prof) || self.remembered_off_thinking(prof).is_some() {
            return;
        }
        if reasoning.is_empty() {
            self.remember_off_thinking(prof, initial);
        } else if initial == OffThinkingMode::ReasoningEffortNone {
            self.remember_off_thinking(prof, OffThinkingMode::ThinkingDisabled);
        } else if initial == OffThinkingMode::ThinkingDisabled && is_deepseek_v4_or_flash(&prof.model) && !is_official_deepseek_endpoint(prof) {
            self.remember_off_thinking(prof, OffThinkingMode::ReasoningEffortNone);
        }
    }

    /// anthropic Messages（电脑端 `#chatAnthropic`）。400 且报错点名 `cache_control` 时去掉全部缓存断点重发一次；
    /// 别的 400（含上下文超长）原样报错。
    async fn chat_anthropic(
        &self,
        req: &ChatRequest,
        prof: &Profile,
        key: &str,
        on_delta: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatResult, LlmError> {
        static MENTIONS_CACHE_CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)cache_control").expect("合法正则"));
        let stream = self.current().settings.stream;
        let url = self.request_url(prof, key);
        let headers = Self::headers(prof, key)?;
        let wire = self.build_body(req, prof);
        let mut resp = self.post(&url, &headers, &wire.body, cancel).await?;
        if !resp.ok() && resp.status() == 400 && prof.prompt_cache {
            let err_text = resp.text(cancel).await;
            if !MENTIONS_CACHE_CONTROL.is_match(&err_text) {
                return Err(LlmError::Http { status: 400, excerpt: provider_error_excerpt(&err_text) });
            }
            let retry = build_anthropic_body(req, prof, stream, false);
            resp = self.post(&url, &headers, &retry.body, cancel).await?;
        }
        let sent = into_live(resp, cancel).await?;
        let mut usage = UsageAcc::default();
        let parsed = if stream {
            let mut sent = sent;
            let mut dec = SseDecoder::default();
            let mut acc = AnthropicStream::default();
            while let Some(chunk) = sent.next_chunk(cancel).await? {
                for ev in dec.push_events(&chunk)? {
                    acc.feed_event(&ev.event, &ev.data, &mut usage, on_delta)?;
                }
            }
            acc.finish()
        } else {
            parse_anthropic_message(&read_json_body(sent, cancel).await?, &mut usage, on_delta)?
        };
        Ok(ChatResult::from_parsed(parsed, usage.usage))
    }

    /// gemini generateContent（电脑端 `#chatGemini`）。400 / 422 且请求里有 thinkingConfig、报错像是不认思考参数
    /// （不是上下文超长）时，去掉 thinkingConfig 重发一次；挡位 off 时这样成功了，按「地址 + 模型」记住以后不再发。
    async fn chat_gemini(
        &self,
        req: &ChatRequest,
        prof: &Profile,
        key: &str,
        on_delta: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
    ) -> Result<ChatResult, LlmError> {
        static MENTIONS_THINKING: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)thinking|budget|unknown|unrecognized|unsupported|invalid").expect("合法正则"));
        let stream = self.current().settings.stream;
        let url = self.request_url(prof, key);
        let headers = Self::headers(prof, key)?;
        let wire = self.build_body(req, prof);
        let mut resp = self.post(&url, &headers, &wire.body, cancel).await?;
        let has_thinking_config = wire.body.pointer("/generationConfig/thinkingConfig").is_some();
        if !resp.ok() && matches!(resp.status(), 400 | 422) && has_thinking_config {
            let status = resp.status();
            let err_text = resp.text(cancel).await;
            if is_context_overflow(status, &err_text, "gemini") || !MENTIONS_THINKING.is_match(&err_text) {
                return Err(LlmError::Http { status, excerpt: provider_error_excerpt(&err_text) });
            }
            let mut retry = wire.body.clone();
            strip_thinking_config(&mut retry);
            resp = self.post(&url, &headers, &retry, cancel).await?;
            if resp.ok() && prof.reasoning_effort == "off" {
                let mut set = self.no_gemini_thinking_off.lock().unwrap_or_else(|p| p.into_inner());
                if set.len() >= MAX_REMEMBERED {
                    set.clear();
                }
                set.insert(strict_key(prof));
            }
        }
        let sent = into_live(resp, cancel).await?;
        let mut usage = UsageAcc::default();
        let parsed = if stream {
            let mut sent = sent;
            let mut dec = SseDecoder::default();
            let mut acc = GeminiStream::default();
            while let Some(chunk) = sent.next_chunk(cancel).await? {
                for data in dec.push(&chunk)? {
                    acc.feed_data(&data, &mut usage, on_delta)?;
                }
            }
            acc.finish()
        } else {
            parse_gemini_response(&read_json_body(sent, cancel).await?, &mut usage, on_delta)?
        };
        Ok(ChatResult::from_parsed(parsed, usage.usage))
    }

    /// 带退避的重试：`tries` 次以内，只重试发出前的网络失败、429 和 5xx；取消、未配置、其余 4xx、
    /// 发出后结果不明的失败都直接停。最后一次失败后不再白等一轮退避。
    pub async fn chat_retry(
        &self,
        req: &ChatRequest,
        opts: &CallOpts,
        on_delta: &mut (dyn FnMut(Delta) + Send),
        cancel: &CancellationToken,
        tries: u32,
    ) -> Result<ChatResult, LlmError> {
        let tries = tries.max(1);
        let mut last = None;
        for i in 0..tries {
            match self.chat(req, opts, on_delta, cancel).await {
                Ok(r) => return Ok(r),
                Err(e) => {
                    let stop = cancel.is_cancelled() || !e.retryable() || i + 1 >= tries;
                    last = Some(e);
                    if stop {
                        break;
                    }
                    let backoff = Duration::from_millis(400 * 2u64.pow(i));
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(backoff) => {}
                    }
                }
            }
        }
        Err(last.unwrap_or(LlmError::Cancelled))
    }
}

/// 成功的响应交出去读；失败的读出报错正文，变成 `LlmError::Http`。
async fn into_live(resp: Resp, cancel: &CancellationToken) -> Result<Sent, LlmError> {
    match resp {
        Resp::Live(s) if s.ok() => Ok(s),
        other => {
            let status = other.status();
            let t = other.text(cancel).await;
            Err(LlmError::Http { status, excerpt: provider_error_excerpt(&t) })
        }
    }
}

/// 读非流式响应体（最多 16MB）。
async fn read_json_body(sent: Sent, cancel: &CancellationToken) -> Result<String, LlmError> {
    match sent.read_limited(MAX_JSON_BODY, cancel).await? {
        Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
        Err(_) => Err(LlmError::Decode("响应体超过 16MB".into())),
    }
}

/// 把错误文本里出现的 key 原文换成 `***`（key 太短时不做，免得误伤普通文字）。
fn redact_key_in_error(e: LlmError, key: &str) -> LlmError {
    if key.chars().count() < 8 {
        return e;
    }
    let r = |s: String| s.replace(key, "***");
    match e {
        LlmError::Http { status, excerpt } => LlmError::Http { status, excerpt: r(excerpt) },
        LlmError::Network { phase, detail } => LlmError::Network { phase, detail: r(detail) },
        LlmError::Decode(d) => LlmError::Decode(r(d)),
        LlmError::Tls(d) => LlmError::Tls(r(d)),
        other => other,
    }
}

/// 鉴权写法是 `query` 时：错误文本里一切 `key=<值>` 查询参数（含转义成 `key%3D` 的）都换成 `key=***`，不管 key 多长。
fn redact_query_key(e: LlmError) -> LlmError {
    static QUERY_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)(key(?:=|%3D))[^&\s"'<>\\]*"#).expect("合法正则"));
    let r = |s: String| QUERY_KEY.replace_all(&s, "${1}***").into_owned();
    match e {
        LlmError::Http { status, excerpt } => LlmError::Http { status, excerpt: r(excerpt) },
        LlmError::Network { phase, detail } => LlmError::Network { phase, detail: r(detail) },
        LlmError::Decode(d) => LlmError::Decode(r(d)),
        LlmError::Tls(d) => LlmError::Tls(r(d)),
        LlmError::NotConfigured(d) => LlmError::NotConfigured(r(d)),
        other => other,
    }
}

/// 严格模板记忆的键：地址 + 模型。
fn strict_key(prof: &Profile) -> String {
    format!("{}\n{}", prof.base_url, prof.model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prof(protocol: &str, style: AuthStyle) -> Profile {
        let mut p = normalize_provider_profile(&ProviderConfig {
            id: "p".into(),
            protocol: Some(protocol.into()),
            base_url: Some("https://x.example".into()),
            enabled: true,
            ..Default::default()
        })
        .unwrap();
        p.auth_style = style;
        p
    }

    fn names(h: &[(HeaderName, HeaderValue)]) -> Vec<String> {
        h.iter().map(|(k, _)| k.as_str().to_string()).collect()
    }

    /// 鉴权头（电脑端 `headers()`）：anthropic 按写法带 x-api-key / Bearer；key 一律是敏感值，不进 Debug 输出。
    #[test]
    fn auth_headers_per_protocol() {
        const KEY: &str = "sk-test-fake-EXAMPLE-1234";
        let h = LlmClient::headers(&prof("anthropic", AuthStyle::XApiKey), KEY).unwrap();
        assert_eq!(names(&h), ["content-type", "anthropic-version", "x-api-key"]);
        assert_eq!(prof("anthropic", AuthStyle::XApiKey).auth_style, AuthStyle::default_for(Protocol::Anthropic));
        let both = LlmClient::headers(&prof("anthropic", AuthStyle::Both), KEY).unwrap();
        assert_eq!(names(&both), ["content-type", "anthropic-version", "x-api-key", "authorization"]);
        assert_eq!(both[3].1.to_str().unwrap(), format!("Bearer {KEY}"));
        let bearer = LlmClient::headers(&prof("anthropic", AuthStyle::Bearer), KEY).unwrap();
        assert_eq!(names(&bearer), ["content-type", "anthropic-version", "authorization"]);
        let g = LlmClient::headers(&prof("gemini", AuthStyle::Bearer), KEY).unwrap();
        assert_eq!(names(&g), ["content-type", "x-goog-api-key"], "gemini 只用 x-goog-api-key");
        let o = LlmClient::headers(&prof("openai", AuthStyle::Bearer), KEY).unwrap();
        assert_eq!(names(&o), ["content-type", "authorization"]);
        for h in [h, both, bearer, g, o] {
            for (k, v) in &h {
                if k != CONTENT_TYPE && k.as_str() != "anthropic-version" {
                    assert!(v.is_sensitive(), "{k} 应标为敏感值");
                }
            }
            assert!(!format!("{h:?}").contains(KEY), "Debug 输出不含 key");
        }
    }

    /// FFI 17 新增的三种写法：api-key 头、查询参数、不发鉴权；openai 也认 x-api-key / both。
    #[test]
    fn extra_auth_styles() {
        const KEY: &str = "fake-EXAMPLE-key/+=1";
        for proto in ["openai", "anthropic", "gemini"] {
            let api = LlmClient::headers(&prof(proto, AuthStyle::ApiKey), KEY).unwrap();
            assert_eq!(api.last().map(|(k, _)| k.as_str()), Some("api-key"), "{proto}");
            assert!(api.last().unwrap().1.is_sensitive());
            for style in [AuthStyle::Query, AuthStyle::None] {
                let h = LlmClient::headers(&prof(proto, style), KEY).unwrap();
                assert!(names(&h).iter().all(|n| n != "authorization" && n != "x-api-key" && n != "x-goog-api-key" && n != "api-key"), "{proto} {style:?}: {h:?}");
            }
        }
        assert_eq!(names(&LlmClient::headers(&prof("openai", AuthStyle::XApiKey), KEY).unwrap()), ["content-type", "x-api-key"]);
        assert_eq!(names(&LlmClient::headers(&prof("openai", AuthStyle::Both), KEY).unwrap()), ["content-type", "x-api-key", "authorization"]);
        assert!(names(&LlmClient::headers(&prof("anthropic", AuthStyle::None), KEY).unwrap()).contains(&"anthropic-version".to_string()), "版本头照发");

        // 查询参数：key 转义后接在端点后面（gemini 流式端点已经有 ?alt=sse）
        let cli = LlmClient::with_http(ClientSettings::default(), Arc::new(NoKeys), Http::new(crate::tls_client_config().unwrap(), Resolver::system(), Timeouts::default()));
        let q = cli.request_url(&prof("gemini", AuthStyle::Query), KEY);
        assert!(q.ends_with(":streamGenerateContent?alt=sse&key=fake-EXAMPLE-key%2F%2B%3D1"), "{}", q.as_str());
        let o = cli.request_url(&prof("openai", AuthStyle::Query), KEY);
        assert!(o.ends_with("/chat/completions?key=fake-EXAMPLE-key%2F%2B%3D1"), "{}", o.as_str());
        assert!(!cli.request_url(&prof("openai", AuthStyle::Bearer), KEY).contains("key="), "别的写法不进地址");
        assert!(!cli.endpoint(&prof("openai", AuthStyle::Query)).contains("key="), "对外报的端点不含 key");

        // 报错脱敏：转义前后的 key、短 key 都抹掉
        let e = redact_query_key(LlmError::Http { status: 401, excerpt: "bad url https://x.example/v1?alt=sse&key=abc&x=1 key%3Dzz".into() });
        let s = e.to_string();
        assert!(!s.contains("abc") && !s.contains("zz") && s.contains("key=***"), "{s}");
    }

    struct NoKeys;
    impl KeySource for NoKeys {
        fn reveal(&self, _: &str) -> Result<Option<Zeroizing<String>>, LlmError> {
            Ok(None)
        }
    }
}
