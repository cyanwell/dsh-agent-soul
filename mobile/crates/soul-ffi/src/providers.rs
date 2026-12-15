//! 供应商与密钥（DESIGN.md §2.11、§5.3、§6.5）。
//!
//! - [`Vault`]：`config/secrets.bin` 里的密文 + Kotlin 的 Keystore。明文只在组装请求那一刻解出来，
//!   放在 `Zeroizing` 里，用完即清；解不开就把这个槽位记成「需要重新输入」。
//! - [`Llm`]：配置（`providers.json`）、密钥柜、LLM 客户端和探测客户端放在一起，实现供应商相关的接口。
//!
//! 槽位名就是供应商 id（规范写法，预设用别名时先换成正式 id），`apiKeyRef` 写成 `keystore:<槽位>`。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::json;
use soul_core::agent::StepProfile;
use soul_core::config::{self, LlmSettings, ModelOverrideSpec, ProviderSpec};
use soul_core::doctor::{LlmSummary, SecretsHealth};
use soul_core::paths::Paths;
use soul_llm::body::ChatRequest;
use soul_llm::custom::{CustomProviderInput, MAX_MODEL_ID_LEN, validate_api_key, validate_custom_provider};
use soul_llm::http::{Http, Resolver, SystemLookup, Timeouts};
use soul_llm::model_profile::{EffectiveModel, ModelOverride as LlmModelOverride, WindowInputs, effective_model_with, layered_override, validate_override};
use soul_llm::presets::{normalize_reasoning_effort, presets, resolve_provider_preset};
use soul_llm::probe::{ProbeOutcome, ProbeRequest, SavedKey, probe_guard, probe_models, upstream_window_for};
use soul_llm::profile::{Profile, ProviderConfig};
use soul_llm::sse::Delta;
use soul_llm::{CallOpts, ClientSettings, KeySource, LlmClient, LlmError};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::callbacks::SecretCipher;
use crate::engine::CIPHER_ALIAS;
use crate::error::SoulError;
use crate::types::*;

const KEY_REF_PREFIX: &str = "keystore:";
const DEFAULT_PROVIDER: &str = "deepseek-official";

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SlotState {
    Ok,
    Broken(String),
}

/// 密钥柜：secrets.bin 里的密文 + Keystore。
pub struct Vault {
    paths: Paths,
    cipher: Arc<dyn SecretCipher>,
    writable: bool,
    /// 槽位 → 最近一次核对的结果。
    states: Mutex<BTreeMap<String, SlotState>>,
    io: Mutex<()>,
}

impl Vault {
    fn new(paths: Paths, cipher: Arc<dyn SecretCipher>, writable: bool) -> Self {
        Self { paths, cipher, writable, states: Mutex::new(BTreeMap::new()), io: Mutex::new(()) }
    }

    fn load(&self) -> Result<config::SecretsFile, SoulError> {
        let loaded = config::load_secrets(&self.paths, self.writable)?;
        if let Some(note) = loaded.recovered {
            log::warn!("{note}");
        }
        Ok(loaded.value)
    }

    /// 加密后写进槽位。明文不落盘、不进日志；密文里要是原样出现了明文就拒绝。
    pub fn store(&self, slot: &str, plain: &Zeroizing<String>) -> Result<(), SoulError> {
        let bytes = Zeroizing::new(plain.as_bytes().to_vec());
        let sealed = self.cipher.encrypt(CIPHER_ALIAS.into(), bytes.to_vec())?;
        if !bytes.is_empty() && sealed.windows(bytes.len()).any(|w| w == bytes.as_slice()) {
            return Err(SoulError::Cipher { detail: "密文里原样出现了明文，拒绝保存".into() });
        }
        let _g = lock(&self.io);
        let mut file = self.load()?;
        file.slots.insert(slot.to_string(), BASE64.encode(&sealed));
        config::save_secrets(&self.paths, &file)?;
        lock(&self.states).insert(slot.to_string(), SlotState::Ok);
        Ok(())
    }

    pub fn remove(&self, slot: &str) -> Result<(), SoulError> {
        let _g = lock(&self.io);
        let mut file = self.load()?;
        if file.slots.remove(slot).is_some() {
            config::save_secrets(&self.paths, &file)?;
        }
        lock(&self.states).remove(slot);
        Ok(())
    }

    /// 解出一个槽位的明文；没有这个槽位返回 None。解不开就记成「需要重新输入」。
    pub fn reveal_slot(&self, slot: &str) -> Result<Option<Zeroizing<String>>, LlmError> {
        let file = self.load().map_err(|e| LlmError::KeyUnavailable(format!("读不了 secrets.bin：{e}")))?;
        let Some(b64) = file.slots.get(slot) else {
            lock(&self.states).remove(slot);
            return Ok(None);
        };
        let broken = |why: String| {
            lock(&self.states).insert(slot.to_string(), SlotState::Broken(why.clone()));
            LlmError::KeyUnavailable(why)
        };
        let sealed = BASE64.decode(b64).map_err(|_| broken("密文不是合法的 base64".into()))?;
        let opened = self.cipher.decrypt(CIPHER_ALIAS.into(), sealed).map_err(|e| broken(e.to_string()))?;
        let opened = Zeroizing::new(opened);
        let text = String::from_utf8(opened.to_vec()).map_err(|_| broken("解出来的不是 UTF-8".into()))?;
        lock(&self.states).insert(slot.to_string(), SlotState::Ok);
        Ok(Some(Zeroizing::new(text)))
    }

    /// 逐个解一遍（明文立刻丢掉），刷新每个槽位的状态。
    pub fn verify_all(&self) -> SecretsHealth {
        let slots: Vec<String> = match self.load() {
            Ok(f) => f.slots.into_keys().collect(),
            Err(e) => {
                log::warn!("读不了 secrets.bin：{e}");
                return SecretsHealth { slots: 0, unreadable: vec!["secrets.bin".into()] };
            }
        };
        let mut unreadable = Vec::new();
        for s in &slots {
            if self.reveal_slot(s).is_err() {
                unreadable.push(s.clone());
            }
        }
        lock(&self.states).retain(|k, _| slots.contains(k));
        SecretsHealth { slots: slots.len() as u32, unreadable }
    }

    fn state(&self, slot: &str) -> Option<SlotState> {
        lock(&self.states).get(slot).cloned()
    }

    /// 解出全部能解开的密钥明文（导出时在内存里比对用，比完由调用方立即丢掉，`Zeroizing` 负责清零）。
    pub fn reveal_all(&self) -> Vec<Zeroizing<String>> {
        let slots: Vec<String> = self.load().map(|f| f.slots.into_keys().collect()).unwrap_or_default();
        slots.iter().filter_map(|s| self.reveal_slot(s).ok().flatten()).filter(|k| !k.is_empty()).collect()
    }
}

impl KeySource for Vault {
    fn reveal(&self, key_ref: &str) -> Result<Option<Zeroizing<String>>, LlmError> {
        match key_ref.strip_prefix(KEY_REF_PREFIX) {
            Some(slot) => self.reveal_slot(slot),
            None => Ok(None),
        }
    }
}

/// 把 providers.json 换成客户端的配置。
fn client_settings(s: &LlmSettings) -> ClientSettings {
    ClientSettings {
        provider: s.provider.clone().unwrap_or_else(|| DEFAULT_PROVIDER.into()),
        model: s.model.clone(),
        reasoning_effort: s.reasoning_effort.clone(),
        providers: s
            .providers
            .values()
            .map(|p| ProviderConfig {
                id: p.provider.clone(),
                name: p.provider_name.clone(),
                protocol: p.protocol.clone(),
                base_url: p.base_url.clone(),
                model: p.model.clone(),
                models: p.models.clone(),
                key_ref: p.api_key_ref.clone().filter(|r| r.starts_with(KEY_REF_PREFIX)),
                enabled: p.enabled,
                custom: p.custom,
                created_at: p.created_at,
                // FFI 17：温度和鉴权写法原样透传，不合法的由 soul-llm 宽松回落到默认值
                temperature: p.temperature,
                auth_style: p.auth_style.clone(),
                // FFI 19 §1.19 F：供应商级默认窗口
                context_window: p.context_window,
            })
            .collect(),
        stream: true,
        // FFI 19 §1.19 F：只写模型名的覆写（不合法的忽略，同 model_overrides）、探测记下的上游窗口
        global_model_overrides: s
            .global_model_overrides
            .iter()
            .filter_map(|(m, spec)| match validate_override(&override_from_spec(spec)) {
                Ok(ov) => Some((m.clone(), ov)),
                Err(e) => {
                    log::warn!("{m} 的全局模型覆写不合法，忽略：{} {}", e.field, e.message);
                    None
                }
            })
            .collect(),
        upstream_windows: s.upstream_windows.clone(),
        model_overrides: s
            .model_overrides
            .iter()
            .map(|(pid, models)| {
                let models = models
                    .iter()
                    .filter_map(|(m, spec)| match validate_override(&override_from_spec(spec)) {
                        Ok(ov) => Some((m.clone(), ov)),
                        Err(e) => {
                            // 落盘文件被手改坏了：这一项不生效，其余照常（不让整个客户端起不来）
                            log::warn!("{pid}/{m} 的模型覆写不合法，忽略：{} {}", e.field, e.message);
                            None
                        }
                    })
                    .collect();
                (pid.clone(), models)
            })
            .collect(),
        ..Default::default()
    }
}

/// 落盘形状 → 客户端用的覆写。
pub(crate) fn override_from_spec(s: &ModelOverrideSpec) -> LlmModelOverride {
    LlmModelOverride {
        context_window: s.context_window,
        max_output_tokens: s.max_tokens,
        supports_vision: s.supports_vision,
        supports_reasoning: s.supports_reasoning,
        reasoning_efforts: s.reasoning_efforts.clone(),
        default_reasoning_effort: s.default_reasoning_effort.clone(),
        disable_thinking_compat: s.disable_thinking_compat,
    }
}

/// 落盘的覆写过一遍校验再用：文件被手改坏（比如窗口写成天文数字）时这一项不生效，不让后面的算式溢出。
fn checked_override(s: &ModelOverrideSpec) -> Option<LlmModelOverride> {
    validate_override(&override_from_spec(s)).ok()
}

/// 按六级优先算一个模型生效后的样子（FFI 19 §1.19 F）：供应商 + 模型覆写 > 只写模型名覆写 > 供应商级窗口 > 上游 > 预设 > 默认。
/// 第二项是「供应商 + 模型」那层覆写（界面上「我的设置」显示的就是它）。
fn effective_in(s: &LlmSettings, pid: &str, mid: &str) -> (EffectiveModel, Option<LlmModelOverride>) {
    let ov = s.model_overrides.get(pid).and_then(|m| m.get(mid)).and_then(checked_override);
    let global = s.global_model_overrides.get(mid.trim()).and_then(checked_override);
    let inputs = WindowInputs {
        global_override: global.as_ref(),
        provider_window: s.providers.get(pid).and_then(|p| p.context_window),
        upstream_window: s.upstream_windows.get(pid).and_then(|m| upstream_window_for(m, mid)),
    };
    (effective_model_with(pid, mid, ov.as_ref(), inputs), ov)
}

/// 两个接口地址是不是同一个（去掉首尾空白和末尾的 `/`，不分大小写）。
fn same_url(a: &str, b: &str) -> bool {
    let n = |s: &str| s.trim().trim_end_matches('/').to_lowercase();
    n(a) == n(b)
}

/// 窗口值的校验沿用模型覆写的范围。
fn check_window(field: &'static str, w: Option<u64>) -> Result<Option<u64>, SoulError> {
    let Some(w) = w else { return Ok(None) };
    validate_override(&LlmModelOverride { context_window: Some(w), ..Default::default() })
        .map(|o| o.context_window)
        .map_err(|e| SoulError::invalid("INVALID_INPUT", field, e.message))
}

fn spec_from_override(o: &LlmModelOverride) -> ModelOverrideSpec {
    ModelOverrideSpec {
        context_window: o.context_window,
        max_tokens: o.max_output_tokens,
        supports_vision: o.supports_vision,
        supports_reasoning: o.supports_reasoning,
        reasoning_efforts: o.reasoning_efforts.clone(),
        default_reasoning_effort: o.default_reasoning_effort.clone(),
        disable_thinking_compat: o.disable_thinking_compat,
    }
}

fn validate_model_id(model: &str) -> Result<&str, SoulError> {
    let m = model.trim();
    if m.is_empty() || soul_llm::error::utf16_len(m) > MAX_MODEL_ID_LEN || m.contains(['\r', '\n', '\0']) {
        return Err(SoulError::invalid("INVALID_INPUT", "model", "模型名不能为空、不超过 160 字符、不含换行"));
    }
    Ok(m)
}

fn usage_view(u: Option<soul_llm::usage::Usage>) -> UsageView {
    let u = u.unwrap_or_default();
    UsageView {
        prompt_tokens: u.input_tokens.unwrap_or(0),
        completion_tokens: u.output_tokens.unwrap_or(0),
        cached_tokens: u.cache_read_tokens,
        reasoning_tokens: u.reasoning_tokens.unwrap_or(0),
        calls: 1,
        cache_write_tokens: u.cache_write_tokens,
        cache_miss_tokens: u.cache_miss_tokens.unwrap_or(0),
    }
}

/// 供应商相关的全部状态。
pub struct Llm {
    paths: Paths,
    pub vault: Arc<Vault>,
    settings: Mutex<LlmSettings>,
    pub client: LlmClient,
    probe_http: Http,
    probe_resolver: Resolver,
    /// 还没保存的供应商最近一次探测到的上游窗口：(地址, 模型 → 窗口)。保存同一地址的供应商时记到它名下（FFI 19 F）。
    pending_windows: Mutex<Option<(String, BTreeMap<String, u64>)>>,
}

impl Llm {
    /// 读配置、核对每个密钥能不能解开、建客户端。`writable` 为 false（整体只读）时一个字节都不写。
    pub fn open(paths: &Paths, cipher: Arc<dyn SecretCipher>, writable: bool) -> Result<Llm, SoulError> {
        let loaded = config::load_llm_settings(paths, writable)?;
        if let Some(note) = &loaded.recovered {
            log::warn!("{note}");
        }
        let vault = Arc::new(Vault::new(paths.clone(), cipher, writable));
        let health = vault.verify_all();
        if !health.unreadable.is_empty() {
            log::warn!("{} 个密钥解不开，需要重新输入", health.unreadable.len());
        }
        let client = LlmClient::new(client_settings(&loaded.value), vault.clone())?;
        let probe_resolver = Resolver::new(Arc::new(SystemLookup), Some(probe_guard));
        let probe_http = Http::new(soul_llm::tls_client_config()?, probe_resolver.clone(), Timeouts::default());
        Ok(Llm { paths: paths.clone(), vault, settings: Mutex::new(loaded.value), client, probe_http, probe_resolver, pending_windows: Mutex::new(None) })
    }

    fn commit(&self, s: &LlmSettings) -> Result<(), SoulError> {
        config::save_llm_settings(&self.paths, s)?;
        self.client.reconfigure(client_settings(s));
        Ok(())
    }

    /// 已知的供应商 id：预设（别名换成正式 id）或已保存的自定义供应商。
    fn known_id(&self, provider: &str) -> Result<String, SoulError> {
        let p = provider.trim();
        if let Some(preset) = resolve_provider_preset(p) {
            return Ok(preset.id.clone());
        }
        if lock(&self.settings).providers.contains_key(p) {
            return Ok(p.to_string());
        }
        Err(SoulError::NotFound { what: format!("供应商 {p}") })
    }

    fn key_state(&self, prof: &Profile) -> KeyState {
        let slot = prof.key_ref.as_deref().and_then(|r| r.strip_prefix(KEY_REF_PREFIX));
        match slot.map(|s| self.vault.state(s)) {
            Some(Some(SlotState::Ok)) => KeyState::Stored,
            Some(Some(SlotState::Broken(_))) => KeyState::NeedsReentry,
            _ if prof.keyless() => KeyState::NotNeeded,
            _ => KeyState::Missing,
        }
    }

    fn usable(&self, prof: &Profile) -> (bool, Option<String>) {
        let state = self.key_state(prof);
        if !prof.protocol.implemented() {
            return (false, Some(format!("{} 协议在手机端还没实现", prof.protocol.as_str())));
        }
        if !prof.enabled {
            return (false, Some("这个供应商停用了".into()));
        }
        match state {
            KeyState::Stored | KeyState::NotNeeded => (true, None),
            KeyState::NeedsReentry => (false, Some("密钥需要重新输入".into())),
            KeyState::Missing => (false, Some("还没有填 API Key".into())),
        }
    }

    fn active_profile(&self) -> Profile {
        self.client
            .resolve_profile(&CallOpts::default())
            .or_else(|_| self.client.resolve_profile(&CallOpts { provider: Some(DEFAULT_PROVIDER.into()), ..Default::default() }))
            .expect("内置默认供应商一定在预设表里")
    }

    pub fn readiness(&self) -> LlmReadiness {
        self.readiness_of(&self.active_profile())
    }

    /// 某个会话开回合前的就绪判定：设了会话级模型就看它，否则看全局（FFI 17）。
    pub fn readiness_for(&self, sid: Option<&str>) -> LlmReadiness {
        self.readiness_of(&self.profile_for(sid))
    }

    fn readiness_of(&self, prof: &Profile) -> LlmReadiness {
        let (ready, reason) = self.usable(prof);
        let state = self.key_state(prof);
        LlmReadiness {
            ready,
            keyless: prof.keyless(),
            key_source: match state {
                KeyState::Stored | KeyState::NeedsReentry => "keystore",
                KeyState::NotNeeded => "keyless",
                KeyState::Missing => "none",
            }
            .into(),
            provider: prof.id.clone(),
            model: prof.model.clone(),
            reasoning_effort: (!prof.reasoning_effort.is_empty()).then(|| prof.reasoning_effort.to_string()),
            reason,
        }
    }

    fn view(&self, prof: &Profile, active_id: &str) -> ProviderView {
        let state = self.key_state(prof);
        let (temperature, auth_style, context_window) = lock(&self.settings)
            .providers
            .get(&prof.id)
            .map(|s| (soul_llm::profile::valid_temperature(s.temperature), s.auth_style.clone(), s.context_window))
            .unwrap_or((None, None, None));
        ProviderView {
            temperature,
            context_window,
            auth_style: auth_style.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "auto".into()),
            id: prof.id.clone(),
            name: prof.name.clone(),
            protocol: prof.protocol.as_str().into(),
            protocol_supported: prof.protocol.implemented(),
            base_url: prof.base_url.clone(),
            default_model: prof.model.clone(),
            models: prof.models.clone(),
            configured: self.usable(prof).0,
            keyless: prof.keyless(),
            key_state: state,
            active: prof.id == active_id,
            preset: resolve_provider_preset(&prof.id).is_some(),
            custom: prof.custom,
            created_at: prof.created_at,
        }
    }

    /// 预设按预设表的顺序，自定义供应商按创建时间排在后面。
    pub fn providers(&self) -> Vec<ProviderView> {
        let active = self.active_profile().id;
        let resolve = |id: &str| self.client.resolve_profile(&CallOpts { provider: Some(id.into()), ..Default::default() }).ok();
        let mut out: Vec<ProviderView> = presets().iter().filter_map(|p| resolve(&p.id)).map(|p| self.view(&p, &active)).collect();
        let mut custom: Vec<ProviderSpec> = lock(&self.settings).providers.values().filter(|s| resolve_provider_preset(&s.provider).is_none()).cloned().collect();
        custom.sort_by(|a, b| (a.created_at, &a.provider).cmp(&(b.created_at, &b.provider)));
        out.extend(custom.iter().filter_map(|s| resolve(&s.provider)).map(|p| self.view(&p, &active)));
        out
    }

    pub fn save_provider(&self, input: ProviderInput) -> Result<ProviderView, SoulError> {
        // FFI 17：温度 0..=2；鉴权写法只认那 7 种（auto 存成不填）
        let temperature = match input.temperature {
            None => None,
            Some(t) => Some(
                soul_llm::profile::valid_temperature(Some(t))
                    .ok_or_else(|| SoulError::invalid("INVALID_INPUT", "temperature", format!("温度要在 0 到 2 之间（收到 {t}）")))?,
            ),
        };
        let auth_style = match input.auth_style.as_deref() {
            None => None,
            Some(s) => soul_llm::profile::AuthStyle::parse(s)
                .map_err(|e| SoulError::invalid("INVALID_INPUT", "authStyle", e))?
                .map(|st| st.as_str().to_string()),
        };
        let context_window = check_window("contextWindow", input.context_window)?;
        let key = Zeroizing::new(input.api_key.unwrap_or_default());
        let clean = validate_custom_provider(&CustomProviderInput {
            id: input.id,
            name: input.name,
            protocol: input.protocol,
            base_url: input.base_url,
            model: input.model,
            models: input.models,
        })?;
        // 期 C 起 openai、anthropic、gemini 三种协议都实现了；这里只拦「认识但还没实现」的协议
        if !soul_llm::profile::normalize_protocol(&clean.protocol).map(|p| p.implemented()).unwrap_or(false) {
            return Err(SoulError::invalid("PROTOCOL_NOT_IMPLEMENTED", "protocol", format!("{} 协议在手机端还没实现", clean.protocol)));
        }
        let key = validate_api_key(&key)?;
        let mut s = lock(&self.settings);
        let prev = s.providers.get(&clean.id).cloned();
        if let Some(k) = &key {
            self.vault.store(&clean.id, k)?;
        }
        let api_key_ref = match &key {
            Some(_) => Some(format!("{KEY_REF_PREFIX}{}", clean.id)),
            None => prev.as_ref().and_then(|p| p.api_key_ref.clone()),
        };
        let spec = ProviderSpec {
            provider: clean.id.clone(),
            provider_name: Some(clean.name),
            protocol: Some(clean.protocol),
            base_url: Some(clean.base_url),
            model: clean.model,
            models: clean.models,
            api_key_ref,
            enabled: true,
            custom: true,
            created_at: prev.as_ref().map(|p| p.created_at).filter(|t| *t > 0).unwrap_or_else(now_ms),
            temperature,
            auth_style,
            // FFI 19 §1.19 F：供应商级默认窗口
            context_window,
        };
        // 保存前刚探测过同一地址：把探到的上游窗口记到这个供应商名下
        let pending = lock(&self.pending_windows).take();
        if let Some((url, windows)) = pending {
            if spec.base_url.as_deref().is_some_and(|b| same_url(b, &url)) && !windows.is_empty() {
                s.upstream_windows.insert(clean.id.clone(), windows);
            } else {
                *lock(&self.pending_windows) = Some((url, windows));
            }
        }
        s.providers.insert(clean.id.clone(), spec);
        self.commit(&s)?;
        drop(s);
        let prof = self.client.resolve_profile(&CallOpts { provider: Some(clean.id), ..Default::default() })?;
        Ok(self.view(&prof, &self.active_profile().id))
    }

    pub fn remove_provider(&self, provider: &str) -> Result<(), SoulError> {
        let id = provider.trim();
        if !soul_llm::custom::is_valid_provider_id(id) {
            return Err(SoulError::invalid("INVALID_INPUT", "id", "id 格式不合法"));
        }
        if resolve_provider_preset(id).is_some() {
            return Err(SoulError::invalid("INVALID_INPUT", "id", format!("不能删除内置供应商：{id}")));
        }
        let mut s = lock(&self.settings);
        if s.providers.remove(id).is_none() {
            return Err(SoulError::NotFound { what: format!("自定义供应商 {id}") });
        }
        // 连同它的密钥、逐模型覆写、探测记下的上游窗口一起删
        self.vault.remove(id)?;
        s.model_overrides.remove(id);
        s.upstream_windows.remove(id);
        if s.provider.as_deref() == Some(id) {
            s.provider = None;
            s.model = None;
            s.reasoning_effort = None;
        }
        self.commit(&s)
    }

    pub fn set_api_key(&self, provider: &str, api_key: Zeroizing<String>) -> Result<(), SoulError> {
        let id = self.known_id(provider)?;
        let key = validate_api_key(&api_key)?.ok_or_else(|| SoulError::invalid("INVALID_INPUT", "apiKey", "API Key 不能为空"))?;
        self.vault.store(&id, &key)?;
        let mut s = lock(&self.settings);
        let spec = s.providers.entry(id.clone()).or_insert_with(|| ProviderSpec::new(&id));
        spec.api_key_ref = Some(format!("{KEY_REF_PREFIX}{id}"));
        self.commit(&s)
    }

    pub fn clear_api_key(&self, provider: &str) -> Result<(), SoulError> {
        let id = self.known_id(provider)?;
        self.vault.remove(&id)?;
        let mut s = lock(&self.settings);
        if let Some(spec) = s.providers.get_mut(&id) {
            spec.api_key_ref = None;
            if spec.is_bare() {
                s.providers.remove(&id);
            }
        }
        self.commit(&s)
    }

    /// 选定默认供应商和模型。没配好（没 key 又不是免 key 的地址）就拒绝，不做「空切换」。
    pub fn select_model(&self, sel: ModelSelection) -> Result<LlmReadiness, SoulError> {
        let clean = self.validate_selection(&sel)?;
        let mut s = lock(&self.settings);
        s.provider = Some(clean.provider);
        s.model = Some(clean.model);
        s.reasoning_effort = clean.reasoning_effort;
        self.commit(&s)?;
        drop(s);
        Ok(self.readiness())
    }

    /// 规范化并校验一个模型选择（全局 `select_model` 和会话级模型共用）：供应商要认识（别名换成正式 id），
    /// 模型名合规，思考强度合法（空串当不填）；没配好（没 key 又不是免 key 的）报 `PROVIDER_UNCONFIGURED`。
    pub fn validate_selection(&self, sel: &ModelSelection) -> Result<ModelSelection, SoulError> {
        let id = self.known_id(&sel.provider)?;
        let model = validate_model_id(&sel.model)?.to_string();
        let effort = match sel.reasoning_effort.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(e) => match normalize_reasoning_effort(e) {
                "" => return Err(SoulError::invalid("INVALID_INPUT", "reasoningEffort", "思考强度只能是 off / low / medium / high / max")),
                n => Some(n.to_string()),
            },
        };
        let prof = self.client.resolve_profile(&CallOpts { provider: Some(id.clone()), model: Some(model.clone()), ..Default::default() })?;
        if let (false, Some(why)) = self.usable(&prof) {
            return Err(SoulError::NotConfigured { code: "PROVIDER_UNCONFIGURED".into(), detail: format!("{id} 还不能用：{why}") });
        }
        Ok(ModelSelection { provider: id, model, reasoning_effort: effort })
    }

    // —— 会话级模型（FFI 17，UI-CONTRACT §1.17 B）——

    /// 这个会话单独设的模型（`sessions/<sid>/model.json`）；没设、读不了都是 None（跟随全局）。
    pub fn session_selection(&self, sid: &str) -> Option<ModelSelection> {
        if !soul_core::session::frame::is_session_id(sid) {
            return None;
        }
        crate::control::read_model_file(&self.paths.sessions().join(sid))
    }

    /// 会话级选择 → 调用参数。没填思考强度时取这个模型覆写里的默认挡位，再没有就不发思考参数
    /// （不落回全局的挡位：全局挡位是给全局那个模型选的）。
    fn selection_opts(&self, sel: &ModelSelection) -> CallOpts {
        let effort = sel.reasoning_effort.clone().filter(|e| !e.trim().is_empty()).or_else(|| {
            // 两层覆写逐项合并（供应商 + 模型 > 只写模型名，FFI 19 F）
            let s = lock(&self.settings);
            let specific = s.model_overrides.get(&sel.provider).and_then(|m| m.get(&sel.model)).and_then(checked_override);
            let global = s.global_model_overrides.get(sel.model.trim()).and_then(checked_override);
            layered_override(specific.as_ref(), global.as_ref()).default_reasoning_effort
        });
        CallOpts { provider: Some(sel.provider.clone()), model: Some(sel.model.clone()), reasoning_effort: Some(effort.unwrap_or_default()), ..Default::default() }
    }

    /// 这个会话每一步的调用参数：设了会话级模型（而且它的供应商还在）就用它，否则跟随全局。
    pub fn session_call_opts(&self, sid: Option<&str>) -> CallOpts {
        sid.and_then(|s| self.session_selection(s))
            .map(|sel| self.selection_opts(&sel))
            .filter(|o| self.client.resolve_profile(o).is_ok())
            .unwrap_or_default()
    }

    /// 这个会话实际会用的档案（会话级模型 > 全局）。
    pub fn profile_for(&self, sid: Option<&str>) -> Profile {
        let opts = self.session_call_opts(sid);
        if opts.provider.is_none() {
            return self.active_profile();
        }
        self.client.resolve_profile(&opts).unwrap_or_else(|_| self.active_profile())
    }

    /// 这个会话实际会用的供应商和模型。
    pub fn model_for(&self, sid: Option<&str>) -> (String, String) {
        let p = self.profile_for(sid);
        (p.id, p.model)
    }

    pub async fn probe(&self, input: ProbeInput, cancel: &CancellationToken) -> Result<ProbeResult, SoulError> {
        let base_url = input.base_url.clone();
        let provider = input.provider.clone();
        let req = ProbeRequest {
            protocol: input.protocol,
            base_url: input.base_url,
            api_key: input.api_key.map(Zeroizing::new),
            provider: input.provider,
        };
        let mut saved = |pid: &str| -> Result<Option<SavedKey>, LlmError> {
            let Ok(id) = self.known_id(pid) else { return Ok(None) };
            let Ok(prof) = self.client.resolve_profile(&CallOpts { provider: Some(id.clone()), ..Default::default() }) else { return Ok(None) };
            Ok(self.vault.reveal_slot(&id)?.map(|key| SavedKey { base_url: prof.base_url.clone(), key }))
        };
        let out = probe_models(&self.probe_http, &self.probe_resolver, &req, &mut saved, cancel).await?;
        Ok(match out {
            ProbeOutcome::Ok { models, windows, endpoint } => {
                let context_windows = windows.iter().map(|(m, w)| ProbedWindow { model: m.clone(), context_window: *w }).collect();
                self.remember_upstream(provider.as_deref(), &base_url, windows);
                ProbeResult { ok: true, models, endpoint, error: None, detail: None, hint: None, context_windows }
            }
            ProbeOutcome::Failed { error, detail, endpoint, hint } => {
                ProbeResult { ok: false, models: vec![], endpoint, error: Some(error), detail, hint, context_windows: vec![] }
            }
        })
    }

    /// 记下探测到的上游窗口（FFI 19 F）：已保存的供应商（地址没变）直接落盘；还没保存的先放在内存里，保存同一地址时再记。
    /// 尽力而为：整体只读或写不进去只记日志，不影响探测结果。
    fn remember_upstream(&self, provider: Option<&str>, base_url: &str, windows: BTreeMap<String, u64>) {
        // 整体只读（打开时定的，和密钥库同一个开关）：一个字节都不写
        if windows.is_empty() || !self.vault.writable {
            return;
        }
        let saved = provider.and_then(|p| self.known_id(p).ok()).filter(|id| {
            self.client.resolve_profile(&CallOpts { provider: Some(id.clone()), ..Default::default() }).is_ok_and(|p| same_url(&p.base_url, base_url))
        });
        let Some(id) = saved else {
            *lock(&self.pending_windows) = Some((base_url.to_string(), windows));
            return;
        };
        let mut s = lock(&self.settings);
        if s.upstream_windows.get(&id) == Some(&windows) {
            return;
        }
        s.upstream_windows.insert(id, windows);
        if let Err(e) = self.commit(&s) {
            log::warn!("上游窗口没记下：{e:?}");
        }
    }

    /// 测试连接：发一条很短的消息（关掉思考，最多 64 个输出），不重试，好让人看到真实的第一次结果。
    pub async fn test(&self, provider: &str, cancel: &CancellationToken) -> Result<ProviderCheck, SoulError> {
        let id = self.known_id(provider)?;
        let opts = CallOpts { provider: Some(id), reasoning_effort: Some("off".into()), max_tokens: Some(64), ..Default::default() };
        let prof = self.client.resolve_profile(&opts)?;
        let req = ChatRequest { messages: vec![json!({"role": "user", "content": "请只回复两个字：在的"})], ..Default::default() };
        let t0 = Instant::now();
        let mut reasoning_chars = 0u32;
        let r = self
            .client
            .chat_retry(&req, &opts, &mut |d| {
                if let Delta::Reasoning(s) = d {
                    reasoning_chars += s.chars().count() as u32;
                }
            }, cancel, 1)
            .await?;
        Ok(ProviderCheck {
            provider: prof.id,
            model: prof.model,
            latency_ms: t0.elapsed().as_millis() as u64,
            reply_preview: r.text.chars().take(80).collect(),
            reasoning_chars,
            usage: usage_view(r.usage),
        })
    }

    // —— 逐模型配置（FFI 8）——

    /// 规范化 (供应商, 模型)：供应商要认识（预设别名换成正式 id），模型名要合规。
    pub fn model_key(&self, provider: &str, model: &str) -> Result<(String, String), SoulError> {
        Ok((self.known_id(provider)?, validate_model_id(model)?.to_string()))
    }

    /// 某个模型合成后的样子（六级优先，见 [`effective_in`]）。第二项是「供应商 + 模型」那层覆写。
    pub fn effective(&self, provider: &str, model: &str) -> Result<(EffectiveModel, Option<LlmModelOverride>), SoulError> {
        let (pid, mid) = self.model_key(provider, model)?;
        Ok(effective_in(&lock(&self.settings), &pid, &mid))
    }

    /// 只写模型名的覆写（FFI 19 F），按模型名排好序；坏了的条目不列。
    pub fn global_model_overrides(&self) -> Vec<(String, LlmModelOverride)> {
        lock(&self.settings).global_model_overrides.iter().filter_map(|(m, spec)| checked_override(spec).map(|o| (m.clone(), o))).collect()
    }

    /// 写入只写模型名的覆写（已由调用方校验）；None 或全空等于删除。
    pub fn put_global_model_override(&self, model: &str, ov: Option<LlmModelOverride>) -> Result<(), SoulError> {
        let mid = validate_model_id(model)?.to_string();
        let mut s = lock(&self.settings);
        match ov.filter(|o| !o.is_empty()) {
            Some(o) => {
                s.global_model_overrides.insert(mid, spec_from_override(&o));
            }
            None => {
                s.global_model_overrides.remove(&mid);
            }
        }
        self.commit(&s)
    }

    /// 写入覆写（已由调用方校验）；全空等于清除。
    pub fn put_model_override(&self, provider: &str, model: &str, ov: Option<LlmModelOverride>) -> Result<(), SoulError> {
        let (pid, mid) = self.model_key(provider, model)?;
        let mut s = lock(&self.settings);
        match ov.filter(|o| !o.is_empty()) {
            Some(o) => {
                s.model_overrides.entry(pid).or_default().insert(mid, spec_from_override(&o));
            }
            None => {
                if let Some(m) = s.model_overrides.get_mut(&pid) {
                    m.remove(&mid);
                    if m.is_empty() {
                        s.model_overrides.remove(&pid);
                    }
                }
            }
        }
        self.commit(&s)
    }

    /// 当前选中的供应商和模型。
    pub fn current_model(&self) -> (String, String) {
        let p = self.active_profile();
        (p.id, p.model)
    }

    /// 回合循环每一步要的当前模型：窗口、请求里的 max_tokens、协议，以及「换没换模型 / 挡位」的键。
    pub fn step_profile(&self) -> StepProfile {
        self.step_profile_for(None)
    }

    /// 同 [`Self::step_profile`]，按会话：设了会话级模型就按它算窗口（FFI 17）。
    pub fn step_profile_for(&self, sid: Option<&str>) -> StepProfile {
        let p = self.profile_for(sid);
        let (eff, _) = effective_in(&lock(&self.settings), &p.id, &p.model);
        StepProfile {
            key: format!("{}\n{}\n{}", p.id, p.model, p.reasoning_effort),
            protocol: p.protocol.as_str().to_string(),
            context_window: eff.context_window,
            max_output: u64::from(p.max_tokens),
        }
    }

    /// 体检要用的两样：每个密钥能不能解开、当前供应商能不能用。
    pub fn doctor_inputs(&self) -> (SecretsHealth, LlmSummary) {
        let secrets = self.vault.verify_all();
        let r = self.readiness();
        (secrets, LlmSummary { provider: r.provider, model: r.model, ready: r.ready, keyless: r.keyless, reason: r.reason })
    }
}
