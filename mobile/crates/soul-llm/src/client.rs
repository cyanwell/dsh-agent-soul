//! LLM 客户端（移植仓库 `client.mjs` 的 `LlmClient`，DESIGN.md §2.11）。P2 实现 openai 兼容协议。
//!
//! 一次调用的流程（`chat`）：
//! 1. 解析档案；没地址、没 key 又不是免 key 的端点 → `NotConfigured`（发出前就失败，不重试）。
//! 2. 组装请求体；这个「地址 + 模型」之前拒收过「工具结果 → user」的话，包尾直接并进工具结果。
//! 3. 严格模板兜底：400 / 422 / 500 且报错是「角色顺序 / 模板渲染」类，把包尾并进最后一条工具结果重发一次；
//!    成功了按「地址 + 模型」记住（最多记 64 个，满了清空）。
//! 4. 400 降级，最多 2 轮：只去掉报错里点名的扩展字段；一个都没点名但说了 unknown / unsupported 之类就全去掉；
//!    这一轮一个都没去掉而请求体里还有扩展字段，也全去掉再试一次（简陋网关只回 bad request）。
//!    DeepSeek 特例：报错只点名 `reasoning_effort` 时，改发一次 `thinking: enabled`。
//! 5. 读流或读 JSON。
//!
//! `chat_retry` 在外面包一层退避重试：只重试发出前的网络失败、429 和 5xx，其余直接停。

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_TYPE, HeaderName, HeaderValue};
use http::Method;
use regex::Regex;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::body::{ChatRequest, WireBody, build_openai_body, has_extensions, merge_tail_into_tool_result, strip_reasoning_content};
use crate::error::{LlmError, provider_error_excerpt, safe_error_text};
use crate::http::{Http, Resolver, Sent, Timeouts};
use crate::model_profile::ModelOverride;
use crate::presets::resolve_provider_preset;
use crate::profile::{Profile, ProviderConfig, effort, is_deepseek, normalize_provider_profile, preset_profile};
use crate::sse::{Delta, OpenAiStream, SseDecoder, ToolCall, parse_non_stream};
use crate::usage::{Usage, UsageAcc};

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
}

impl ClientSettings {
    /// 这个模型的覆写。
    pub fn model_override(&self, provider: &str, model: &str) -> Option<&ModelOverride> {
        self.model_overrides.get(provider).and_then(|m| m.get(model))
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
        // 逐模型覆写（电脑端 client.mjs:921-928）：调用方显式给的 > 这个模型的覆写 > 全局设置
        let ov = s.model_override(&p.id, &p.model);
        let ov_effort = ov.and_then(|o| o.default_reasoning_effort.as_deref()).filter(|e| !e.is_empty());
        p.reasoning_effort = effort(opts.reasoning_effort.as_deref().or(ov_effort).or(s.reasoning_effort.as_deref()));
        p.max_tokens = opts.max_tokens.or(ov.and_then(|o| o.max_output_tokens)).or(s.max_tokens).unwrap_or(4096);
        p.temperature = opts.temperature.or(s.temperature).unwrap_or(0.7);
        p.prompt_cache = s.prompt_cache;
        p.prompt_cache_key = opts.prompt_cache_key.clone().or_else(|| s.prompt_cache_key.clone()).unwrap_or_default().trim().to_string();
        Ok(p)
    }

    /// 组装请求体（会用到严格模板记忆）。
    pub fn build_body(&self, req: &ChatRequest, prof: &Profile) -> WireBody {
        let strict = self.strict_templates.lock().unwrap_or_else(|p| p.into_inner()).contains(&strict_key(prof));
        build_openai_body(req, prof, self.current().settings.stream, strict)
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
        self.chat_openai(req, &prof, &key, on_delta, cancel).await
    }

    /// openai 兼容协议的请求头：Bearer 鉴权（anthropic / gemini 的 x-api-key、x-goog-api-key 随协议在 P6 前补上）。
    fn headers(key: &str) -> Result<Vec<(HeaderName, HeaderValue)>, LlmError> {
        let mut auth = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| LlmError::NotConfigured("API Key 里有不能放进请求头的字符".into()))?;
        auth.set_sensitive(true);
        Ok(vec![(CONTENT_TYPE, HeaderValue::from_static("application/json")), (AUTHORIZATION, auth)])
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
        let url = format!("{}/chat/completions", prof.base_url);
        let headers = Self::headers(key)?;
        let mut resp = self.post(&url, &headers, &wire.body, cancel).await?;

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
                    && want != "off"
                {
                    obj.insert("thinking".into(), serde_json::json!({"type": "enabled"}));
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
        }

        if !resp.ok() {
            let status = resp.status();
            let t = resp.text(cancel).await;
            return Err(LlmError::Http { status, excerpt: provider_error_excerpt(&t) });
        }
        let Resp::Live(mut sent) = resp else { unreachable!("成功的响应一定还没读") };

        let mut usage = UsageAcc::default();
        let (text, reasoning, tool_calls) = if stream {
            let mut dec = SseDecoder::default();
            let mut acc = OpenAiStream::default();
            while let Some(chunk) = sent.next_chunk(cancel).await? {
                for data in dec.push(&chunk)? {
                    acc.feed_data(&data, &mut usage, on_delta);
                }
            }
            acc.finish()
        } else {
            let body = match sent.read_limited(16 * 1024 * 1024, cancel).await? {
                Ok(b) => b,
                Err(_) => return Err(LlmError::Decode("响应体超过 16MB".into())),
            };
            parse_non_stream(&String::from_utf8_lossy(&body), &mut usage, on_delta)?
        };
        Ok(ChatResult { text, reasoning, tool_calls, usage: usage.usage })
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

/// 严格模板记忆的键：地址 + 模型。
fn strict_key(prof: &Profile) -> String {
    format!("{}\n{}", prof.base_url, prof.model)
}
