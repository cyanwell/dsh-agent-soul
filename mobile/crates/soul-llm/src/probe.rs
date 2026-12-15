//! 探测端点上有哪些模型（移植仓库 `src/web/server.mjs` 的 `/api/llm/probe-models`，DESIGN.md §2.11）。
//!
//! - 地址和鉴权：openai 用 `<base>/models` 加 Bearer；anthropic 用 `<base>/v1/models` 加 `x-api-key`；
//!   gemini 用 `<base>/v1beta/models`，key 只放在请求头 `x-goog-api-key` 里，绝不拼进查询串。
//! - 不跟随重定向，12 秒超时，响应不超过 2MB（报错正文不超过 256KB），最多返回 500 个模型 id，排好序。
//! - key 只用这次请求带来的；没带时，只有已保存供应商的地址和探测地址**同源**，才用它保存的 key。
//!   绝不退回去用当前供应商或全局的 key。
//! - **放行局域网和本机，只拦云元数据地址、链路本地、未指定、多播和保留地址**（和 `web_fetch` 是两套规则）。
//!   域名在校验时解析一遍，连接时解析器再拦一遍（防 DNS 重绑定）。

use std::net::IpAddr;
use std::time::Duration;

use bytes::Bytes;
use http::Method;
use http::header::{ACCEPT, AUTHORIZATION, HeaderName, HeaderValue};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::custom::{MAX_MODEL_ID_LEN, ValidationError, is_valid_provider_id};
use crate::error::{LlmError, safe_error_text, utf16_len};
use crate::http::{Http, Resolver, TooLarge};
use crate::weburl::{Host, UrlError, WebUrl};

pub const PROBE_TIMEOUT: Duration = Duration::from_secs(12);
pub const MAX_PROBE_BODY: usize = 2 * 1024 * 1024;
pub const MAX_PROBE_MODELS: usize = 500;
const FORBIDDEN_PROBE_HOSTNAMES: [&str; 4] = ["metadata.google.internal", "metadata.goog", "metadata.azure.internal", "instance-data"];

/// 探测不许连的地址（仓库 `checkProbeIpForbidden`；手机上没有本地服务端口，不需要「回环探测自身端口」那一条）。
pub fn check_probe_ip(ip: IpAddr) -> Option<&'static str> {
    let v4 = match ip {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped(),
    };
    if let Some(v4) = v4 {
        let [a, b, ..] = v4.octets();
        return match (a, b) {
            (0, _) => Some("禁止探测未指定地址（0.0.0.0/8）"),
            (169, 254) => Some("禁止探测链路本地/云元数据地址（169.254.0.0/16）"),
            (100, 64..=127) => Some("禁止探测 CGNAT/云元数据地址（100.64.0.0/10）"),
            (224..=255, _) => Some("禁止探测多播或保留网段"),
            _ => None,
        };
    }
    let IpAddr::V6(v6) = ip else { return None };
    let seg0 = v6.segments()[0];
    if v6.is_unspecified() {
        Some("禁止探测未指定 IPv6 地址（::）")
    } else if seg0 & 0xffc0 == 0xfe80 {
        Some("禁止探测 IPv6 链路本地地址（fe80::/10）")
    } else if seg0 & 0xff00 == 0xff00 {
        Some("禁止探测 IPv6 多播地址")
    } else {
        None
    }
}

/// 探测时用的解析器挂上这条过滤。
pub fn probe_guard(ip: IpAddr) -> Option<&'static str> {
    check_probe_ip(ip)
}

#[derive(Debug, Clone)]
pub struct ProbeRequest {
    pub protocol: String,
    pub base_url: String,
    /// 这次请求自带的 key。
    pub api_key: Option<Zeroizing<String>>,
    /// 已保存的供应商 id：没带 key 时，同源才用它保存的 key。
    pub provider: Option<String>,
}

/// 已保存供应商的地址和 key（由调用方从 Keystore 取出，只在需要时取）。
pub struct SavedKey {
    pub base_url: String,
    pub key: Zeroizing<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    Ok {
        models: Vec<String>,
        /// 上游顺带给了窗口的模型：模型 id（同 `models` 里的写法）→ 窗口（FFI 19 §1.19 F，来源 Upstream）。
        windows: std::collections::BTreeMap<String, u64>,
        endpoint: String,
    },
    Failed {
        error: String,
        detail: Option<String>,
        endpoint: String,
        hint: Option<String>,
    },
}

fn bad(message: impl Into<String>) -> ValidationError {
    ValidationError { field: "baseUrl", message: message.into() }
}

/// 校验探测地址（仓库 `validateProbeBaseUrl`）。域名会解析一遍，命中受限地址就拒绝。
pub async fn validate_probe_base_url(raw: &str, resolver: &Resolver) -> Result<WebUrl, ValidationError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(bad("Base URL 不能为空"));
    }
    let u = match WebUrl::parse(raw) {
        Ok(u) => u,
        Err(UrlError::UnsupportedScheme) => return Err(bad("Base URL 只支持 http:// 或 https://")),
        Err(UrlError::Invalid) => return Err(bad("Base URL 格式无效")),
    };
    if u.has_userinfo {
        return Err(bad("Base URL 不允许内嵌用户名或密码"));
    }
    if u.has_query || u.has_fragment {
        return Err(bad("Base URL 不允许包含查询参数或锚点"));
    }
    let host = u.hostname();
    if FORBIDDEN_PROBE_HOSTNAMES.contains(&host.as_str()) {
        return Err(bad(format!("禁止探测云元数据域名：{host}")));
    }
    match &u.host {
        Host::V4(ip) => {
            if let Some(why) = check_probe_ip(IpAddr::V4(*ip)) {
                return Err(bad(why));
            }
        }
        Host::V6(ip) => {
            if let Some(why) = check_probe_ip(IpAddr::V6(*ip)) {
                return Err(bad(why));
            }
        }
        Host::Domain(d) if d == "localhost" || d.ends_with(".localhost") => {}
        Host::Domain(d) => {
            // 解析失败交给后面的请求如实报「连不上」；命中受限地址直接拒绝
            if let Err(e) = resolver.resolve(d).await
                && e.kind() == std::io::ErrorKind::PermissionDenied
            {
                return Err(bad(e.to_string()));
            }
        }
    }
    Ok(u)
}

fn endpoint_for(protocol: &str, clean_base: &str) -> String {
    match protocol {
        "anthropic" => {
            if clean_base.ends_with("/v1") { format!("{clean_base}/models") } else { format!("{clean_base}/v1/models") }
        }
        "gemini" => {
            if clean_base.ends_with("/v1beta") { format!("{clean_base}/models") } else { format!("{clean_base}/v1beta/models") }
        }
        _ => format!("{clean_base}/models"),
    }
}

fn auth_headers(protocol: &str, key: &str) -> Result<Vec<(HeaderName, HeaderValue)>, ValidationError> {
    let mut h = vec![(ACCEPT, HeaderValue::from_static("application/json"))];
    if key.is_empty() {
        return Ok(h);
    }
    let v = |s: String| -> Result<HeaderValue, ValidationError> {
        let mut v = HeaderValue::from_str(&s).map_err(|_| ValidationError { field: "apiKey", message: "API Key 里有不能放进请求头的字符".into() })?;
        v.set_sensitive(true);
        Ok(v)
    };
    match protocol {
        "anthropic" => {
            h.push((HeaderName::from_static("x-api-key"), v(key.to_string())?));
            h.push((HeaderName::from_static("anthropic-version"), HeaderValue::from_static("2023-06-01")));
        }
        "gemini" => h.push((HeaderName::from_static("x-goog-api-key"), v(key.to_string())?)),
        _ => h.push((AUTHORIZATION, v(format!("Bearer {key}"))?)),
    }
    Ok(h)
}

/// 从探测结果里取模型 id：`data` / `models` / 顶层数组；去 `models/` 前缀；最长 160；去重；最多 500；排序。
pub fn extract_model_ids(payload: &Value) -> Vec<String> {
    let list = payload
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| payload.get("models").and_then(Value::as_array))
        .or_else(|| payload.as_array());
    let mut ids: Vec<String> = Vec::new();
    for m in list.into_iter().flatten() {
        let raw = match m {
            Value::String(s) => s.trim().to_string(),
            _ => ["id", "name", "model"]
                .iter()
                .find_map(|k| m.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
                .unwrap_or("")
                .trim()
                .to_string(),
        };
        if raw.is_empty() {
            continue;
        }
        let clean = raw.strip_prefix("models/").unwrap_or(&raw).trim().to_string();
        if !clean.is_empty() && utf16_len(&clean) <= MAX_MODEL_ID_LEN && !ids.contains(&clean) {
            ids.push(clean);
            if ids.len() >= MAX_PROBE_MODELS {
                break;
            }
        }
    }
    ids.sort();
    ids
}

/// 一个模型元数据里的上下文窗口（照电脑端 v4.2.4 `context-window.mjs` 的 extractContextWindowFromModelEntry）：
/// OpenAI / OpenRouter / vLLM / LM Studio / Gemini / Anthropic / Ollama 的各种写法，按先后取第一个合法的
/// （2048 到 1000 万，同 [`crate::model_profile::MAX_CONTEXT_WINDOW`]）。
pub fn extract_context_window(entry: &Value) -> Option<u64> {
    use crate::model_profile::{MAX_CONTEXT_WINDOW, MIN_CONTEXT_WINDOW};
    let valid = |v: Option<&Value>| -> Option<u64> {
        let n = match v? {
            Value::Number(n) => n.as_f64()?,
            Value::String(s) => s.trim().parse::<f64>().ok()?,
            _ => return None,
        };
        (n.is_finite() && n >= MIN_CONTEXT_WINDOW as f64 && n <= MAX_CONTEXT_WINDOW as f64).then_some(n.floor() as u64)
    };
    let obj = entry.as_object()?;
    let direct = [
        obj.get("context_length"),
        obj.get("context_window"),
        obj.get("contextWindow"),
        obj.get("max_context_length"),
        obj.get("max_model_len"),
        obj.get("inputTokenLimit"),
        obj.get("input_token_limit"),
        obj.get("max_input_tokens"),
        obj.get("max_context_tokens"),
        obj.get("n_ctx_train"),
        entry.pointer("/top_provider/context_length"),
        entry.pointer("/limits/context"),
        entry.pointer("/architecture/context_length"),
    ];
    if let Some(w) = direct.into_iter().find_map(valid) {
        return Some(w);
    }
    // Ollama /api/show：model_info 里的「<架构>.context_length」
    if let Some(info) = obj.get("model_info").and_then(Value::as_object)
        && let Some(w) = info.iter().filter(|(k, _)| k.eq_ignore_ascii_case("context_length") || k.to_ascii_lowercase().ends_with(".context_length")).find_map(|(_, v)| valid(Some(v)))
    {
        return Some(w);
    }
    // Ollama /api/show：parameters 文本里的「num_ctx 32768」
    let params = obj.get("parameters").and_then(Value::as_str)?;
    let mut it = params.split_whitespace();
    while let Some(tok) = it.next() {
        if tok.eq_ignore_ascii_case("num_ctx") {
            let n = it.next()?;
            if (4..=8).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) {
                return valid(Some(&Value::String(n.to_string())));
            }
        }
    }
    None
}

/// 探测结果里每个模型的窗口：模型 id 的写法同 [`extract_model_ids`]（去 `models/` 前缀）；没给窗口的模型不出现。
pub fn extract_model_windows(payload: &Value) -> std::collections::BTreeMap<String, u64> {
    let list = payload.get("data").and_then(Value::as_array).or_else(|| payload.get("models").and_then(Value::as_array)).or_else(|| payload.as_array());
    let mut out = std::collections::BTreeMap::new();
    for m in list.into_iter().flatten() {
        let Some(id) = ["id", "name", "model"].iter().find_map(|k| m.get(*k).and_then(Value::as_str).filter(|s| !s.trim().is_empty())) else { continue };
        let id = id.trim();
        let clean = id.strip_prefix("models/").unwrap_or(id).trim();
        if clean.is_empty() || utf16_len(clean) > MAX_MODEL_ID_LEN || out.len() >= MAX_PROBE_MODELS {
            continue;
        }
        if let Some(w) = extract_context_window(m) {
            out.entry(clean.to_string()).or_insert(w);
        }
    }
    out
}

/// 在探测记下的窗口表里找某个模型（照电脑端 extractUpstreamContextWindowFromModelPayload）：
/// 先不分大小写精确匹配，再认去掉供应商前缀的裸名（openrouter 的 `deepseek/deepseek-v4` 对 `deepseek-v4`，反过来也行）。
pub fn upstream_window_for(windows: &std::collections::BTreeMap<String, u64>, model: &str) -> Option<u64> {
    let norm = |s: &str| s.trim().strip_prefix("models/").unwrap_or(s.trim()).to_lowercase();
    let want = norm(model);
    if want.is_empty() {
        return None;
    }
    let mut loose = None;
    for (id, w) in windows {
        let n = norm(id);
        if n == want {
            return Some(*w);
        }
        if loose.is_none() && (n.ends_with(&format!("/{want}")) || want.ends_with(&format!("/{n}"))) {
            loose = Some(*w);
        }
    }
    loose
}

/// 探测。参数不合法返回 `Err`；连不上、鉴权没过、不是 JSON 之类返回 `Ok(ProbeOutcome::Failed)`（同仓库返回 200 + ok:false）。
///
/// `saved`：没带 key 时按供应商 id 取已保存的地址和 key；只有在真要用的时候才调用（免得无谓地解密）。
pub async fn probe_models(
    http: &Http,
    resolver: &Resolver,
    req: &ProbeRequest,
    saved: &mut (dyn FnMut(&str) -> Result<Option<SavedKey>, LlmError> + Send),
    cancel: &CancellationToken,
) -> Result<ProbeOutcome, ValidationError> {
    let protocol = match req.protocol.trim().to_lowercase() {
        p if p.is_empty() => "openai".to_string(),
        p => p,
    };
    if !["openai", "anthropic", "gemini"].contains(&protocol.as_str()) {
        return Err(ValidationError { field: "protocol", message: "协议只能是 openai / anthropic / gemini".into() });
    }
    let url = validate_probe_base_url(&req.base_url, resolver).await?;

    let mut key: Zeroizing<String> = req
        .api_key
        .as_ref()
        .map(|k| Zeroizing::new(k.trim().to_string()))
        .unwrap_or_default();
    if key.is_empty()
        && let Some(pid) = req.provider.as_deref().map(str::trim).filter(|p| is_valid_provider_id(p))
        && let Ok(Some(s)) = saved(pid)
        && !s.key.trim().is_empty()
        && WebUrl::parse(&s.base_url).is_ok_and(|b| b.origin() == url.origin())
    {
        key = Zeroizing::new(s.key.trim().to_string());
    }
    let redact = |raw: &str| -> String {
        let mut s = safe_error_text(raw);
        if key.len() >= 4 {
            s = s.replace(key.as_str(), "***");
        }
        s
    };

    let endpoint = endpoint_for(&protocol, &url.clean_base());
    let headers = auth_headers(&protocol, &key)?;
    let failed = |error: String, detail: Option<String>, hint: Option<&str>| ProbeOutcome::Failed {
        error,
        detail,
        endpoint: endpoint.clone(),
        hint: hint.map(str::to_string),
    };
    const UNREACHABLE_HINT: &str = "检查 Base URL 是否可达（已禁止自动重定向与受限地址探测）";

    let work = async {
        let sent = match http.send(Method::GET, &endpoint, headers, Bytes::new(), cancel).await {
            Ok(s) => s,
            Err(e) => return failed(format!("连不上：{}", redact(&e.to_string())), None, Some(UNREACHABLE_HINT)),
        };
        if (300..400).contains(&sent.status) {
            return failed("连不上：端点要求重定向（已禁止自动跟随）".into(), None, Some(UNREACHABLE_HINT));
        }
        if !sent.ok() {
            let status = sent.status;
            let text = sent.error_text(cancel).await;
            let hint = match status {
                401 | 403 => Some("鉴权没过 —— Key 可能不对，或这个端点不认这种鉴权头"),
                404 => Some("这个地址下没有 models 端点"),
                _ => None,
            };
            return failed(format!("端点返回 HTTP {status}"), Some(redact(&text)), hint);
        }
        let body = match sent.read_limited(MAX_PROBE_BODY, cancel).await {
            Ok(Ok(b)) => b,
            Ok(Err(TooLarge)) => return failed("响应体超过 2MB 安全上限".into(), None, None),
            Err(e) => return failed(format!("连不上：{}", redact(&e.to_string())), None, Some(UNREACHABLE_HINT)),
        };
        match serde_json::from_slice::<Value>(&body) {
            Ok(payload) => ProbeOutcome::Ok { models: extract_model_ids(&payload), windows: extract_model_windows(&payload), endpoint: endpoint.clone() },
            Err(_) => failed("返回的不是 JSON".into(), None, None),
        }
    };
    match tokio::time::timeout(PROBE_TIMEOUT, work).await {
        Ok(outcome) => Ok(outcome),
        Err(_) => Ok(failed(format!("连不上：{} 秒内没有完成", PROBE_TIMEOUT.as_secs()), None, Some(UNREACHABLE_HINT))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    /// FFI 19 §1.19 F：各家 /models 的窗口写法（照电脑端 extractContextWindowFromModelEntry），以及按模型名找。
    #[test]
    fn upstream_windows_from_model_lists() {
        use serde_json::json;
        let e = |v: Value| extract_context_window(&v);
        assert_eq!(e(json!({"id": "a", "context_length": 131072})), Some(131_072), "OpenRouter / vLLM");
        assert_eq!(e(json!({"name": "models/gemini-x", "inputTokenLimit": 1048576})), Some(1_048_576), "Gemini");
        assert_eq!(e(json!({"id": "a", "max_model_len": "32768"})), Some(32_768), "字符串数字也认");
        assert_eq!(e(json!({"id": "a", "top_provider": {"context_length": 65536}})), Some(65_536));
        assert_eq!(e(json!({"model_info": {"qwen2.context_length": 32768}})), Some(32_768), "Ollama /api/show");
        assert_eq!(e(json!({"parameters": "temperature 0.7\nnum_ctx 8192"})), Some(8192), "Ollama parameters");
        assert_eq!(e(json!({"id": "a", "context_length": 100})), None, "太小当没有");
        assert_eq!(e(json!({"id": "a", "context_length": 100, "context_window": 200000})), Some(200_000), "不合法的跳过、取下一个");
        assert_eq!(e(json!({"id": "a"})), None);

        let payload = json!({"data": [
            {"id": "deepseek/deepseek-v4", "context_length": 1048576},
            {"id": "models/gemini-x", "inputTokenLimit": 1000000},
            {"id": "no-window"},
        ]});
        let w = extract_model_windows(&payload);
        assert_eq!(w.len(), 2, "没给窗口的不出现：{w:?}");
        assert_eq!(w.get("gemini-x"), Some(&1_000_000), "去 models/ 前缀，和 extract_model_ids 一致");
        assert_eq!(upstream_window_for(&w, "DeepSeek/DeepSeek-V4"), Some(1_048_576), "不分大小写");
        assert_eq!(upstream_window_for(&w, "deepseek-v4"), Some(1_048_576), "裸名认得带供应商前缀的");
        assert_eq!(upstream_window_for(&w, "models/gemini-x"), Some(1_000_000));
        assert_eq!(upstream_window_for(&w, "no-window"), None);
        assert_eq!(upstream_window_for(&w, ""), None);
    }

    #[test]
    fn ip_rules() {
        let v4 = |a, b, c, d| IpAddr::V4(Ipv4Addr::new(a, b, c, d));
        for ok in [v4(192, 168, 1, 20), v4(10, 0, 0, 5), v4(172, 16, 0, 1), v4(127, 0, 0, 1), v4(8, 8, 8, 8), v4(100, 63, 0, 1), v4(100, 128, 0, 1)] {
            assert_eq!(check_probe_ip(ok), None, "{ok} 应放行（局域网和本机都放行）");
        }
        for blocked in [v4(169, 254, 169, 254), v4(0, 0, 0, 0), v4(100, 64, 0, 1), v4(100, 100, 100, 200), v4(224, 0, 0, 1), v4(255, 255, 255, 255)] {
            assert!(check_probe_ip(blocked).is_some(), "{blocked} 应拦截");
        }
        assert!(check_probe_ip(IpAddr::V6(Ipv6Addr::UNSPECIFIED)).is_some());
        assert!(check_probe_ip("fe80::1".parse().unwrap()).is_some());
        assert!(check_probe_ip("febf::1".parse().unwrap()).is_some());
        assert!(check_probe_ip("ff02::1".parse().unwrap()).is_some());
        assert!(check_probe_ip("::ffff:169.254.169.254".parse().unwrap()).is_some(), "IPv4 映射地址也要拦");
        assert_eq!(check_probe_ip("::1".parse().unwrap()), None);
        assert_eq!(check_probe_ip("fd00::1".parse().unwrap()), None, "IPv6 局域网（ULA）放行");
    }

    #[test]
    fn model_id_extraction() {
        let many: Vec<Value> = (0..600).map(|i| serde_json::json!({"id": format!("m{i:03}")})).collect();
        let ids = extract_model_ids(&serde_json::json!({"data": many}));
        assert_eq!(ids.len(), 500, "最多 500 个");
        assert_eq!(ids.first().map(String::as_str), Some("m000"));
        let gemini = serde_json::json!({"models": [{"name": "models/gemini-2.5-flash"}, {"name": "models/gemini-3.0-flash"}, {"name": "models/gemini-2.5-flash"}]});
        assert_eq!(extract_model_ids(&gemini), ["gemini-2.5-flash", "gemini-3.0-flash"]);
        let mixed = serde_json::json!(["z", {"model": "a"}, {"id": "x".repeat(161)}, {"id": ""}, 5]);
        assert_eq!(extract_model_ids(&mixed), ["a", "z"], "过长的、空的、不认识的跳过，结果排序");
    }

    #[test]
    fn endpoints_per_protocol() {
        assert_eq!(endpoint_for("openai", "https://api.deepseek.com"), "https://api.deepseek.com/models");
        assert_eq!(endpoint_for("anthropic", "https://api.anthropic.com"), "https://api.anthropic.com/v1/models");
        assert_eq!(endpoint_for("anthropic", "https://x.example/v1"), "https://x.example/v1/models");
        assert_eq!(endpoint_for("gemini", "https://generativelanguage.googleapis.com/v1beta"), "https://generativelanguage.googleapis.com/v1beta/models");
        assert_eq!(endpoint_for("gemini", "https://g.example"), "https://g.example/v1beta/models");
        let h = auth_headers("gemini", "AIzaTEST").unwrap();
        assert!(h.iter().any(|(k, _)| k == "x-goog-api-key") && !h.iter().any(|(k, _)| k == AUTHORIZATION), "gemini 的 key 只放请求头");
        assert_eq!(auth_headers("openai", "").unwrap().len(), 1, "没有 key 就不发鉴权头");
    }
}
