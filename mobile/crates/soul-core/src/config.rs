//! 配置与密钥的落盘（DESIGN.md §3.3、§6.5）。
//!
//! - `config/providers.json`：形状对齐仓库 `config.json` 里的 `llm` 段，但**结构上就没有放 key 原文的字段**，
//!   只有 `apiKeyRef: "keystore:<槽位>"`。读到别的字段（比如从桌面版带来的 `apiKey`）一律丢弃，不会被写回。
//! - `config/secrets.bin`：`{"slots":{"<槽位>":"<base64 密文>"}}`，只存 Keystore 加密后的密文。
//! - 两个文件都原子写。读到坏文件时另存一份 `.corrupt-<毫秒>` 再从空白开始（只读打开时不写副本）。

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;

use crate::fsx::atomic_write;
use crate::paths::Paths;

/// 一个供应商的配置（自定义供应商，或给预设存了 key / 改过的预设）。
/// FFI 17 加了 `temperature`、`authStyle`：老文件里没有就是 None（按默认），写回时也不出现。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSpec {
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// `keystore:<槽位>`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_ref: Option<String>,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub created_at: u64,
    /// 温度（0..=2）；None 用默认 0.7。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    /// 鉴权写法：`bearer` / `x-api-key` / `both` / `api-key` / `query` / `none`；None 按协议默认（auto）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_style: Option<String>,
    /// 供应商级默认窗口（FFI 19 §1.19 F）：这个供应商下没有更具体覆写的模型都用它。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
}

fn enabled_default() -> bool {
    true
}

impl ProviderSpec {
    pub fn new(id: &str) -> Self {
        Self {
            provider: id.to_string(),
            provider_name: None,
            protocol: None,
            base_url: None,
            model: None,
            models: Vec::new(),
            api_key_ref: None,
            enabled: true,
            custom: false,
            created_at: 0,
            temperature: None,
            auth_style: None,
            context_window: None,
        }
    }

    /// 只剩一个 id、别的什么都没配的预设项（清掉 key 之后就没必要留着）。
    pub fn is_bare(&self) -> bool {
        !self.custom
            && self.provider_name.is_none()
            && self.protocol.is_none()
            && self.base_url.is_none()
            && self.model.is_none()
            && self.models.is_empty()
            && self.api_key_ref.is_none()
            && self.enabled
            && self.temperature.is_none()
            && self.auth_style.is_none()
            && self.context_window.is_none()
    }
}

/// `providers.json` 的全部内容。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmSettings {
    /// 默认供应商；None 表示用内置默认（DeepSeek 官方）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderSpec>,
    /// 逐模型覆写（FFI 8）：供应商 id → 模型名 → 覆写。嵌套两层而不是拼成 `provider/model`，
    /// 因为模型名里本来就可能带斜杠（如 openrouter 的 `anthropic/claude-…`）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_overrides: BTreeMap<String, BTreeMap<String, ModelOverrideSpec>>,
    /// 只写模型名、不分供应商的覆写（FFI 19 §1.19 F）：模型名 → 覆写。
    /// 优先级在「供应商 + 模型」覆写之下、供应商级窗口之上，逐字段合并。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub global_model_overrides: BTreeMap<String, ModelOverrideSpec>,
    /// 探测时从上游模型列表读到的窗口（FFI 19 §1.19 F）：供应商 id → 模型名 → 窗口。
    /// 落盘是为了重启后不必再探测；只作为「上游」这一级，低于所有用户设置。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub upstream_windows: BTreeMap<String, BTreeMap<String, u64>>,
}

/// 一个模型的覆写，落盘形状（键名对齐电脑端 `normalizeModelOverrideEntry`）。`None` = 不覆写。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOverrideSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_vision: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_efforts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_thinking_compat: Option<bool>,
}

/// `secrets.bin` 的全部内容：槽位 → base64 密文。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretsFile {
    #[serde(default)]
    pub slots: BTreeMap<String, String>,
}

/// 读出来的结果，外加「文件坏了、已另存副本」的说明。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Loaded<T> {
    pub value: T,
    pub recovered: Option<String>,
}

pub fn providers_file(paths: &Paths) -> PathBuf {
    paths.config().join("providers.json")
}

pub fn secrets_file(paths: &Paths) -> PathBuf {
    paths.config().join("secrets.bin")
}

fn load<T: DeserializeOwned + Default>(path: &Path, writable: bool) -> io::Result<Loaded<T>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(value) => Ok(Loaded { value, recovered: None }),
        Err(e) => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut note = format!("{name} 解析不了（{e}），从空白开始");
            if writable {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let keep = path.with_file_name(format!("{name}.corrupt-{stamp}"));
                std::fs::copy(path, &keep)?;
                note.push_str("；原文件已另存一份 .corrupt 副本");
            }
            Ok(Loaded { value: T::default(), recovered: Some(note) })
        }
    }
}

fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    bytes.push(b'\n');
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    atomic_write(path, &bytes)
}

pub fn load_llm_settings(paths: &Paths, writable: bool) -> io::Result<Loaded<LlmSettings>> {
    load(&providers_file(paths), writable)
}

pub fn save_llm_settings(paths: &Paths, settings: &LlmSettings) -> io::Result<()> {
    save(&providers_file(paths), settings)
}

pub fn load_secrets(paths: &Paths, writable: bool) -> io::Result<Loaded<SecretsFile>> {
    load(&secrets_file(paths), writable)
}

pub fn save_secrets(paths: &Paths, secrets: &SecretsFile) -> io::Result<()> {
    save(&secrets_file(paths), secrets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let p = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        (dir, p)
    }

    #[test]
    fn roundtrip_and_no_place_for_plaintext_keys() {
        let (_d, p) = paths();
        assert_eq!(load_llm_settings(&p, true).unwrap().value, LlmSettings::default(), "没有文件就是空白");
        let mut s = LlmSettings { provider: Some("my-relay".into()), model: Some("deepseek-v4.1-flash".into()), ..Default::default() };
        let mut spec = ProviderSpec::new("my-relay");
        spec.custom = true;
        spec.base_url = Some("https://relay.example/v1".into());
        spec.api_key_ref = Some("keystore:my-relay".into());
        s.providers.insert("my-relay".into(), spec);
        save_llm_settings(&p, &s).unwrap();
        assert_eq!(load_llm_settings(&p, true).unwrap().value, s);

        // 桌面版配置里的 apiKey 原文：读进来就丢掉，写回去也不会有
        std::fs::write(
            providers_file(&p),
            r#"{"provider":"x","providers":{"x":{"provider":"x","apiKey":"sk-should-vanish-test","apiKeyRef":"keystore:x"}}}"#,
        )
        .unwrap();
        let loaded = load_llm_settings(&p, true).unwrap().value;
        save_llm_settings(&p, &loaded).unwrap();
        let text = std::fs::read_to_string(providers_file(&p)).unwrap();
        assert!(!text.contains("sk-should-vanish-test") && text.contains("keystore:x"), "{text}");
    }

    /// 逐模型覆写：嵌套两层落盘，模型名带斜杠也不会混；旧文件没有这个键照样能读。
    #[test]
    fn model_overrides_roundtrip() {
        let (_d, p) = paths();
        std::fs::create_dir_all(p.config()).unwrap();
        std::fs::write(providers_file(&p), r#"{"provider":"x","providers":{}}"#).unwrap();
        let mut s = load_llm_settings(&p, true).unwrap().value;
        assert!(s.model_overrides.is_empty(), "旧文件没有 modelOverrides");
        let spec = ModelOverrideSpec { context_window: Some(32_768), supports_vision: Some(true), ..Default::default() };
        s.model_overrides.entry("openrouter".into()).or_default().insert("anthropic/claude-x".into(), spec.clone());
        save_llm_settings(&p, &s).unwrap();
        let text = std::fs::read_to_string(providers_file(&p)).unwrap();
        assert!(text.contains("\"modelOverrides\"") && text.contains("\"contextWindow\": 32768") && !text.contains("maxTokens"), "{text}");
        assert_eq!(load_llm_settings(&p, true).unwrap().value.model_overrides["openrouter"]["anthropic/claude-x"], spec);
    }

    /// FFI 19 §1.19 F：供应商级窗口、只写模型名的覆写、上游窗口。老文件没有这些键照样能读，
    /// 没设时写回也不出现；设了能往返；配了供应商级窗口的预设项不算光秃秃。
    #[test]
    fn context_window_layers_roundtrip() {
        let (_d, p) = paths();
        std::fs::create_dir_all(p.config()).unwrap();
        std::fs::write(providers_file(&p), r#"{"providers":{"r":{"provider":"r","custom":true}}}"#).unwrap();
        let mut s = load_llm_settings(&p, true).unwrap().value;
        assert!(s.providers["r"].context_window.is_none() && s.global_model_overrides.is_empty() && s.upstream_windows.is_empty());
        save_llm_settings(&p, &s).unwrap();
        let text = std::fs::read_to_string(providers_file(&p)).unwrap();
        assert!(!text.contains("contextWindow") && !text.contains("globalModelOverrides") && !text.contains("upstreamWindows"), "{text}");
        s.providers.get_mut("r").unwrap().context_window = Some(200_000);
        s.global_model_overrides.insert("glm-4.6".into(), ModelOverrideSpec { context_window: Some(131_072), ..Default::default() });
        s.upstream_windows.entry("r".into()).or_default().insert("vendor/m-1".into(), 64_000);
        save_llm_settings(&p, &s).unwrap();
        let text = std::fs::read_to_string(providers_file(&p)).unwrap();
        assert!(text.contains("\"globalModelOverrides\"") && text.contains("\"upstreamWindows\"") && text.contains("\"contextWindow\": 200000"), "{text}");
        assert_eq!(load_llm_settings(&p, true).unwrap().value, s);
        let mut bare = ProviderSpec::new("deepseek-official");
        bare.context_window = Some(65_536);
        assert!(!bare.is_bare(), "配了供应商级窗口就不是光秃秃的预设项");
    }

    /// FFI 17：温度和鉴权写法。老文件没有这两个键照样能读（None）；没设时写回也不出现；设了能往返。
    #[test]
    fn temperature_and_auth_style_roundtrip() {
        let (_d, p) = paths();
        std::fs::create_dir_all(p.config()).unwrap();
        std::fs::write(providers_file(&p), r#"{"providers":{"r":{"provider":"r","custom":true,"baseUrl":"https://r.example/v1"}}}"#).unwrap();
        let mut s = load_llm_settings(&p, true).unwrap().value;
        assert_eq!((s.providers["r"].temperature, s.providers["r"].auth_style.as_deref()), (None, None));
        save_llm_settings(&p, &s).unwrap();
        let text = std::fs::read_to_string(providers_file(&p)).unwrap();
        assert!(!text.contains("temperature") && !text.contains("authStyle"), "{text}");
        let spec = s.providers.get_mut("r").unwrap();
        spec.temperature = Some(1.2);
        spec.auth_style = Some("query".into());
        save_llm_settings(&p, &s).unwrap();
        let text = std::fs::read_to_string(providers_file(&p)).unwrap();
        assert!(text.contains("\"temperature\": 1.2") && text.contains("\"authStyle\": \"query\""), "{text}");
        assert_eq!(load_llm_settings(&p, true).unwrap().value, s);
        let mut bare = ProviderSpec::new("deepseek-official");
        assert!(bare.is_bare());
        bare.temperature = Some(0.3);
        assert!(!bare.is_bare(), "配了温度就不是光秃秃的预设项");
    }

    #[test]
    fn corrupt_file_is_kept_aside_only_when_writable() {
        let (_d, p) = paths();
        std::fs::create_dir_all(p.config()).unwrap();
        std::fs::write(secrets_file(&p), b"{ not json").unwrap();
        let ro = load_secrets(&p, false).unwrap();
        assert!(ro.recovered.is_some() && ro.value.slots.is_empty());
        let count = || std::fs::read_dir(p.config()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains(".corrupt-")).count();
        assert_eq!(count(), 0, "只读打开时一个字节都不写");
        load_secrets(&p, true).unwrap();
        assert_eq!(count(), 1);
    }
}
