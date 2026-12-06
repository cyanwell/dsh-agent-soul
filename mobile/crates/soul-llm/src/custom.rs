//! 自定义供应商的校验（移植仓库 `src/web/server.mjs` 的 `isValidProviderId`、`normalizeProviderModels`、
//! `validateCustomProviderBaseUrl` 和 `/api/llm/custom-providers` 的保存规则，DESIGN.md §2.11）。
//!
//! 长度一律按 UTF-16 码元算（与 JS 的 `.length` 一致）。

use std::sync::LazyLock;

use regex::Regex;
use zeroize::Zeroizing;

use crate::error::utf16_len;
use crate::presets::resolve_provider_preset;
use crate::weburl::{UrlError, WebUrl};

pub const MAX_PROVIDER_MODELS: usize = 200;
pub const MAX_MODEL_ID_LEN: usize = 160;
pub const MAX_NAME_LEN: usize = 80;
pub const MAX_API_KEY_LEN: usize = 512;
const FORBIDDEN_PROVIDER_KEYS: [&str; 3] = ["__proto__", "constructor", "prototype"];

/// 校验不通过：哪个字段、为什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub field: &'static str,
    pub message: String,
}

fn bad(field: &'static str, message: impl Into<String>) -> ValidationError {
    ValidationError { field, message: message.into() }
}

/// 供应商 id：小写字母或数字开头，只含小写字母、数字、`_`、`-`，1–48 位，不能是保留名。
pub fn is_valid_provider_id(id: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9_-]{0,47}$").expect("合法正则"));
    RE.is_match(id) && !FORBIDDEN_PROVIDER_KEYS.contains(&id)
}

fn has_control(s: &str) -> bool {
    s.contains(['\r', '\n', '\0'])
}

/// 模型清单：最多 200 项（按原始条数算）；每项去空白、空的跳过、不超过 160、不含换行和 NUL；去重保序。
pub fn normalize_models(raw: &[String]) -> Result<Vec<String>, ValidationError> {
    if raw.len() > MAX_PROVIDER_MODELS {
        return Err(bad("models", format!("models 数量超过上限（最多 {MAX_PROVIDER_MODELS} 项）")));
    }
    let mut out: Vec<String> = Vec::new();
    for m in raw {
        let v = m.trim();
        if v.is_empty() {
            continue;
        }
        if utf16_len(v) > MAX_MODEL_ID_LEN {
            return Err(bad("models", format!("模型名过长（单条最多 {MAX_MODEL_ID_LEN} 字符）")));
        }
        if has_control(v) {
            return Err(bad("models", "模型名包含非法控制字符"));
        }
        if !out.iter().any(|x| x == v) {
            out.push(v.to_string());
        }
    }
    Ok(out)
}

/// 自定义供应商的地址：只能 http / https，不能带用户名密码、查询参数或锚点。返回 `origin + pathname` 去尾斜杠。
pub fn validate_custom_base_url(raw: &str) -> Result<String, ValidationError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(bad("baseUrl", "Base URL 不能为空"));
    }
    let u = match WebUrl::parse(raw) {
        Ok(u) => u,
        Err(UrlError::UnsupportedScheme) => return Err(bad("baseUrl", "Base URL 必须 http:// 或 https:// 开头")),
        Err(UrlError::Invalid) => return Err(bad("baseUrl", "Base URL 格式无效")),
    };
    if u.has_userinfo {
        return Err(bad("baseUrl", "Base URL 不允许内嵌用户名或密码"));
    }
    if u.has_query || u.has_fragment {
        return Err(bad("baseUrl", "Base URL 不允许包含查询参数或锚点"));
    }
    Ok(u.clean_base())
}

/// API Key：去首尾空白后不能含空白、不超过 512。空串返回 None（表示这次不改 key）。
pub fn validate_api_key(raw: &str) -> Result<Option<Zeroizing<String>>, ValidationError> {
    let k = raw.trim();
    if k.is_empty() {
        return Ok(None);
    }
    if k.chars().any(char::is_whitespace) || utf16_len(k) > MAX_API_KEY_LEN {
        return Err(bad("apiKey", "API Key 不能包含空白字符且不超过 512 字符"));
    }
    Ok(Some(Zeroizing::new(k.to_string())))
}

/// 保存自定义供应商时提交的内容。
#[derive(Debug, Clone, Default)]
pub struct CustomProviderInput {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub model: Option<String>,
    /// None 表示没提交模型清单。
    pub models: Option<Vec<String>>,
}

/// 校验通过、规范化之后的自定义供应商（不含 key：key 单独走 `validate_api_key`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanCustomProvider {
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub base_url: String,
    pub model: Option<String>,
    pub models: Vec<String>,
}

/// 校验顺序与仓库保存路由一致：id → 不能占用预设 → 名称 → 协议 → 地址 → 默认模型 → 模型清单。
pub fn validate_custom_provider(input: &CustomProviderInput) -> Result<CleanCustomProvider, ValidationError> {
    let id = input.id.trim();
    if !is_valid_provider_id(id) {
        return Err(bad("id", "id 必须以小写字母或数字开头，仅含小写字母/数字/_/-，1~48 位，且禁用保留键名"));
    }
    if resolve_provider_preset(id).is_some() {
        return Err(bad("id", format!("不能占用内置供应商 id：{id}")));
    }
    let name = input.name.trim();
    if name.is_empty() || utf16_len(name) > MAX_NAME_LEN {
        return Err(bad("name", "名字不能为空且不超过 80 字符"));
    }
    let protocol = match input.protocol.trim().to_lowercase() {
        p if p.is_empty() => "openai".to_string(),
        p => p,
    };
    if !["openai", "anthropic", "gemini"].contains(&protocol.as_str()) {
        return Err(bad("protocol", "协议只能是 openai / anthropic / gemini"));
    }
    let base_url = validate_custom_base_url(&input.base_url)?;
    let model = input.model.as_deref().map(str::trim).unwrap_or("");
    if utf16_len(model) > MAX_MODEL_ID_LEN || has_control(model) {
        return Err(bad("model", "默认模型名格式不合法"));
    }
    let models = match &input.models {
        Some(list) => normalize_models(list)?,
        None => Vec::new(),
    };
    Ok(CleanCustomProvider {
        id: id.to_string(),
        name: name.to_string(),
        protocol,
        base_url,
        model: (!model.is_empty()).then(|| model.to_string()),
        models,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(id: &str) -> CustomProviderInput {
        CustomProviderInput {
            id: id.into(),
            name: "我的中转".into(),
            protocol: "openai".into(),
            base_url: "https://relay.example/v1/".into(),
            model: Some("deepseek-v4.1-flash".into()),
            models: None,
        }
    }

    /// 自定义供应商的校验规则（DESIGN.md §2.11，对照仓库 server.mjs）。
    #[test]
    fn custom_validation_rules() {
        let ok = validate_custom_provider(&input("my-relay")).unwrap();
        assert_eq!((ok.base_url.as_str(), ok.protocol.as_str()), ("https://relay.example/v1", "openai"));

        // id
        for bad_id in ["", "My-Relay", "-relay", "_x", "a.b", "中转", "__proto__", "constructor", "prototype", &"a".repeat(49)] {
            assert_eq!(validate_custom_provider(&input(bad_id)).unwrap_err().field, "id", "{bad_id:?}");
        }
        assert!(is_valid_provider_id(&"a".repeat(48)) && is_valid_provider_id("0relay_x-1"));
        // 不能占用预设（含别名）
        for preset in ["deepseek-official", "deepseek", "claude", "kimi", "ollama"] {
            let e = validate_custom_provider(&input(preset)).unwrap_err();
            assert!(e.message.contains("内置供应商"), "{preset}：{e:?}");
        }
        // 名称 1–80（按 UTF-16 算）
        let mut i = input("r1");
        i.name = "  ".into();
        assert_eq!(validate_custom_provider(&i).unwrap_err().field, "name");
        i.name = "名".repeat(80);
        assert!(validate_custom_provider(&i).is_ok());
        i.name = "名".repeat(81);
        assert_eq!(validate_custom_provider(&i).unwrap_err().field, "name");
        i.name = "😀".repeat(41);
        assert_eq!(validate_custom_provider(&i).unwrap_err().field, "name", "41 个表情是 82 个码元");
        // 协议
        let mut i = input("r2");
        i.protocol = "grpc".into();
        assert_eq!(validate_custom_provider(&i).unwrap_err().field, "protocol");
        i.protocol = "".into();
        assert_eq!(validate_custom_provider(&i).unwrap().protocol, "openai");
        // 地址
        for (url, msg) in [
            ("", "不能为空"),
            ("relay.example", "格式无效"),
            ("ftp://relay.example", "http:// 或 https://"),
            ("https://u:p@relay.example/v1", "用户名或密码"),
            ("https://relay.example/v1?x=1", "查询参数或锚点"),
            ("https://relay.example/v1#a", "查询参数或锚点"),
        ] {
            let mut i = input("r3");
            i.base_url = url.into();
            let e = validate_custom_provider(&i).unwrap_err();
            assert!(e.field == "baseUrl" && e.message.contains(msg), "{url:?} → {e:?}");
        }
        // 默认模型
        let mut i = input("r4");
        i.model = Some("m".repeat(161));
        assert_eq!(validate_custom_provider(&i).unwrap_err().field, "model");
        i.model = Some("a\nb".into());
        assert_eq!(validate_custom_provider(&i).unwrap_err().field, "model");
        i.model = Some("  ".into());
        assert_eq!(validate_custom_provider(&i).unwrap().model, None);
        // 模型清单
        let mut i = input("r5");
        i.models = Some(vec![" a ".into(), "".into(), "a".into(), "b".into()]);
        assert_eq!(validate_custom_provider(&i).unwrap().models, ["a", "b"], "去空白、去重、保序");
        i.models = Some(vec!["x".into(); 201]);
        assert!(validate_custom_provider(&i).unwrap_err().message.contains("上限"));
        i.models = Some(vec!["m".repeat(161)]);
        assert!(validate_custom_provider(&i).unwrap_err().message.contains("过长"));
        i.models = Some(vec!["a\0b".into()]);
        assert!(validate_custom_provider(&i).unwrap_err().message.contains("控制字符"));
        // API Key
        assert_eq!(validate_api_key("  ").unwrap(), None);
        assert_eq!(validate_api_key(" sk-abc ").unwrap().as_deref().map(String::as_str), Some("sk-abc"));
        assert!(validate_api_key("sk abc").is_err() && validate_api_key("sk-\tabc").is_err());
        assert!(validate_api_key(&"k".repeat(512)).is_ok() && validate_api_key(&"k".repeat(513)).is_err());
    }
}
