//! 内置供应商预设与模型元数据（移植仓库 `src/llm/providers.mjs`，DESIGN.md §2.11）。
//!
//! 预设表不手抄：`mobile/tools/gen-presets.mjs` 从 `providers.mjs` 生成 `assets/presets.json`，这里用 `include_str!` 嵌进来。
//! （目录不叫 `data/`：仓库根的 .gitignore 会忽略所有叫 data 的目录。）
//! 防漂移：生成时记下源文件的 sha256（按 LF 换行算），测试重算一遍，仓库一改就失败，提醒重新生成。

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningSpec {
    pub efforts: Vec<String>,
    pub default_effort: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub id: String,
    pub name: String,
    pub context_window: u64,
    pub max_tokens: u64,
    pub input_modalities: Vec<String>,
    pub reasoning: Option<ReasoningSpec>,
    #[serde(default)]
    pub supports_reasoning: Option<bool>,
    #[serde(default)]
    pub supports_cache: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub models: Vec<ModelSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetTable {
    pub source: String,
    pub source_sha256: String,
    /// 抽出来的预设数据逐字节相同的其他源文件版本（例如 dev 与 v4main 两条线），防漂移测试也认（见 gen-presets.mjs）。
    #[serde(default)]
    pub equivalent_source_sha256: Vec<String>,
    pub generator: String,
    pub protocols: Vec<String>,
    pub reasoning_effort_levels: Vec<String>,
    pub default_base: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, String>,
    pub presets: Vec<Preset>,
}

/// 生成好的预设表原文。
pub const PRESETS_JSON: &str = include_str!("../assets/presets.json");

static TABLE: LazyLock<PresetTable> =
    LazyLock::new(|| serde_json::from_str(PRESETS_JSON).expect("内嵌的预设表一定能解析（见 gen-presets.mjs）"));

pub fn table() -> &'static PresetTable {
    &TABLE
}

pub fn presets() -> &'static [Preset] {
    &TABLE.presets
}

/// 按 id 或常见别名查找内置预设（大小写不敏感）；找不到返回 None。
pub fn resolve_provider_preset(provider_id: &str) -> Option<&'static Preset> {
    let key = provider_id.trim().to_lowercase();
    if key.is_empty() {
        return None;
    }
    let canonical = TABLE.aliases.get(&key).map(String::as_str).unwrap_or(&key);
    TABLE.presets.iter().find(|p| p.id == canonical)
}

/// 协议的默认地址（仓库 `DEFAULT_BASE`）。
pub fn default_base(protocol: &str) -> &'static str {
    TABLE.default_base.get(protocol).map(String::as_str).unwrap_or("https://api.deepseek.com")
}

/// 归一化 5 档思考强度：返回 `off` / `low` / `medium` / `high` / `max`，无效值返回空串。
/// 别名照电脑端 dev `5773650` 的 `normalizeReasoningEffort`：`xhigh` / `extra_high` / `extra-high` 归 `max`，
/// `minimal` / `min` 归 `low`（别家 API 的档位名，导入配置或电脑端同步过来时会遇到）。
pub fn normalize_reasoning_effort(raw: &str) -> &'static str {
    let s = raw.trim().to_lowercase();
    match s.as_str() {
        "" => "",
        "none" | "disabled" | "false" | "0" | "off" => "off",
        "xhigh" | "extra_high" | "extra-high" => "max",
        "minimal" | "min" => "low",
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "max" => "max",
        _ => "",
    }
}

/// 一个模型的能力元数据（仓库 `resolveStaticModelInfo` 的返回值）。
#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub provider: String,
    pub id: String,
    pub name: String,
    pub context_window: u64,
    pub max_tokens: u64,
    /// None 表示不知道（交给默认策略决定），不是「只收文字」。
    pub input_modalities: Option<Vec<String>>,
    pub reasoning: Option<ReasoningSpec>,
    pub supports_reasoning: bool,
    pub supports_cache: bool,
}

fn info_from(provider: String, m: &ModelSpec) -> ModelInfo {
    ModelInfo {
        provider,
        id: m.id.clone(),
        name: m.name.clone(),
        context_window: m.context_window,
        max_tokens: m.max_tokens,
        input_modalities: Some(m.input_modalities.clone()),
        reasoning: m.reasoning.clone(),
        supports_reasoning: m.supports_reasoning.unwrap_or(m.reasoning.is_some()),
        supports_cache: m.supports_cache.unwrap_or(true),
    }
}

fn deepseek_v4_friendly_name(model_id: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^deepseek[-_ ]?v(4(?:\.[0-9]+)?)(?:[-_ ]?(flash|pro|lite|chat|reasoner|thinking))?(?:[-_ ]?(.+))?$")
            .expect("合法正则")
    });
    static FLASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^deepseek[-_ ]?flash$").expect("合法正则"));
    let raw = model_id.trim();
    if raw.is_empty() {
        return String::new();
    }
    let tail = raw.rsplit_once('/').map(|(_, t)| t).unwrap_or(raw);
    let low = tail.to_lowercase();
    if FLASH.is_match(&low) {
        return "DeepSeek V4.1 Flash".into();
    }
    let Some(c) = RE.captures(&low) else { return String::new() };
    let mut parts = vec!["DeepSeek".to_string(), format!("V{}", &c[1])];
    if let Some(v) = c.get(2) {
        let v = v.as_str();
        let mut chars = v.chars();
        if let Some(first) = chars.next() {
            parts.push(first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase());
        }
    }
    if let Some(extra) = c.get(3).map(|m| m.as_str().trim()).filter(|s| !s.is_empty()) {
        parts.push(extra.to_string());
    }
    parts.join(" ")
}

/// 只查预设表：先查所在供应商的预设，再查全部预设；都没有返回 None（不做名称推断）。
/// 窗口解析要靠它区分「预设」和「默认」两种来源。
pub fn lookup_preset_model(provider_id: &str, model_id: &str) -> Option<ModelInfo> {
    let m_key = model_id.trim();
    if m_key.is_empty() {
        return None;
    }
    if let Some(p) = resolve_provider_preset(provider_id)
        && let Some(exact) = p.models.iter().find(|m| m.id == m_key)
    {
        return Some(info_from(p.id.clone(), exact));
    }
    for p in presets() {
        if let Some(hit) = p.models.iter().find(|m| m.id == m_key) {
            let provider = if provider_id.is_empty() { p.id.clone() } else { provider_id.to_string() };
            return Some(info_from(provider, hit));
        }
    }
    None
}

/// 推断模型能力：先查所在供应商的预设，再查全部预设，最后按名称关键词给保守的猜测（不猜图片支持）。
pub fn resolve_static_model_info(provider_id: &str, model_id: &str) -> ModelInfo {
    static V4: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)deepseek[-_/]?(?:v4|flash)").expect("合法正则"));
    static VISION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)claude-3|claude-(?:sonnet|opus|haiku)-4|gemini|gpt-4o|gpt-4\.1|gpt-5|qwen.*vl|glm-4v").expect("合法正则")
    });
    static REASONING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:reasoner|r1|o1|o3|o4|thinking|claude-3-7|claude-(?:sonnet|opus|haiku)-4|gemini-(?:2\.5|3)|deepseek-(?:chat|flash|v4)|gpt-5|qwen3|glm-4\.[567])")
            .expect("合法正则")
    });
    static CACHE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:deepseek|claude|gpt-4|gpt-5|o1|o3|o4|gemini|kimi|qwen|glm)").expect("合法正则"));

    let m_key = model_id.trim();
    if let Some(hit) = lookup_preset_model(provider_id, model_id) {
        return hit;
    }
    let low = m_key.to_lowercase();
    let is_v4 = V4.is_match(&low);
    let v4_name = if is_v4 { deepseek_v4_friendly_name(m_key) } else { String::new() };
    ModelInfo {
        provider: if provider_id.is_empty() { "custom".into() } else { provider_id.to_string() },
        id: m_key.to_string(),
        name: if !v4_name.is_empty() {
            v4_name
        } else if !m_key.is_empty() {
            m_key.to_string()
        } else {
            "custom-model".into()
        },
        context_window: if is_v4 { 1_048_576 } else { 128_000 },
        max_tokens: if is_v4 { 32_768 } else { 4096 },
        input_modalities: VISION.is_match(&low).then(|| vec!["text".to_string(), "image".to_string()]),
        reasoning: is_v4.then(|| ReasoningSpec {
            efforts: ["low", "medium", "high", "max"].iter().map(|s| s.to_string()).collect(),
            default_effort: "medium".into(),
        }),
        supports_reasoning: is_v4 || REASONING.is_match(&low),
        supports_cache: is_v4 || CACHE.is_match(&low),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    /// 防漂移：仓库的 providers.mjs 一改，这里就失败。处理办法：`node mobile/tools/gen-presets.mjs` 重新生成，再复核差异。
    #[test]
    fn presets_match_repo_source() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/llm/providers.mjs");
        let text = std::fs::read_to_string(&src).unwrap_or_else(|e| panic!("读不到仓库的 {}：{e}", src.display()));
        let normalized = text.replace("\r\n", "\n");
        let sha: String = Sha256::digest(normalized.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let t = table();
        assert!(
            sha == t.source_sha256 || t.equivalent_source_sha256.contains(&sha),
            "仓库的 providers.mjs 变了（sha256={sha}）：运行 node mobile/tools/gen-presets.mjs 重新生成 assets/presets.json，再复核差异"
        );
    }

    #[test]
    fn table_invariants() {
        let t = table();
        assert_eq!(t.presets.len(), 13, "2.1.0 的预设是 13 个");
        let mut ids: Vec<_> = t.presets.iter().map(|p| p.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), t.presets.len(), "预设 id 不能重复");
        for p in &t.presets {
            assert!(t.protocols.contains(&p.protocol), "{} 的协议 {} 不认识", p.id, p.protocol);
            assert!(!p.models.is_empty(), "{} 没有模型", p.id);
        }
        // DeepSeek：新模型排在前面，旧的标 Legacy
        let ds = resolve_provider_preset("deepseek-official").unwrap();
        let order: Vec<_> = ds.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(order, ["deepseek-flash", "deepseek-v4-pro", "deepseek-chat", "deepseek-reasoner"]);
        assert!(ds.models[2].name.contains("Legacy") && ds.models[3].name.contains("Legacy"));
        for (alias, target) in &t.aliases {
            assert_eq!(resolve_provider_preset(alias).map(|p| p.id.as_str()), Some(target.as_str()));
        }
        assert_eq!(resolve_provider_preset("DeepSeek").unwrap().id, "deepseek-official", "大小写不敏感");
        assert!(resolve_provider_preset("nope").is_none() && resolve_provider_preset("  ").is_none());
        assert_eq!(default_base("openai"), "https://api.deepseek.com");
    }

    #[test]
    fn reasoning_effort_normalization() {
        for (raw, want) in [
            ("", ""),
            ("none", "off"),
            ("Disabled", "off"),
            ("false", "off"),
            ("0", "off"),
            ("MAX", "max"),
            ("medium", "medium"),
            ("turbo", ""),
            // 电脑端 dev 5773650 加的别名
            ("xhigh", "max"),
            ("Extra-High", "max"),
            ("extra_high", "max"),
            ("minimal", "low"),
            ("min", "low"),
        ] {
            assert_eq!(normalize_reasoning_effort(raw), want, "{raw:?}");
        }
    }

    /// 对照仓库 `p0-core-fixes-regression.test.mjs` 的任务 5a。
    #[test]
    fn model_info_matches_repo_expectations() {
        let flash = resolve_static_model_info("my-relay", "deepseek-v4.1-flash");
        assert_eq!(flash.name, "DeepSeek V4.1 Flash");
        assert_eq!(flash.context_window, 1_048_576);
        assert!(flash.supports_reasoning && flash.supports_cache);
        assert_eq!(flash.reasoning.unwrap().efforts, ["low", "medium", "high", "max"]);
        assert_eq!(resolve_static_model_info("custom", "deepseek-v4-flash").name, "DeepSeek V4 Flash");
        assert_eq!(resolve_static_model_info("custom", "deepseek-v4.1").name, "DeepSeek V4.1");
        assert_eq!(resolve_static_model_info("custom", "deepseek-v4.1-pro").name, "DeepSeek V4.1 Pro");
        // 预设里有的：按预设报
        let chat = resolve_static_model_info("deepseek", "deepseek-chat");
        assert_eq!((chat.provider.as_str(), chat.max_tokens), ("deepseek-official", 8192));
        // 别的预设里有的：provider 用调用方给的
        assert_eq!(resolve_static_model_info("my-relay", "gpt-4.1").provider, "my-relay");
        // 不认识的：保守，不猜图片
        let unknown = resolve_static_model_info("", "my-model");
        assert_eq!((unknown.provider.as_str(), unknown.input_modalities.clone(), unknown.context_window), ("custom", None, 128_000));
        assert_eq!(resolve_static_model_info("x", "").name, "custom-model");
    }
}
