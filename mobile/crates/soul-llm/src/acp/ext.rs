//! 自家扩展的命名（草案，调研报告 `ACP与Agents-Anywhere解析.md` §8，等和作者对齐后定稿）。
//!
//! 规范的规矩（`protocol/v1/extensibility`）：
//! - 扩展方法名以 `_` 开头；不认识的扩展请求回 -32601，不认识的扩展通知忽略；
//! - `_meta` 只能挂在定义了它的类型上；根键 `traceparent` / `tracestate` / `baggage` 留给 W3C 追踪；
//! - 自家键用自己控制的域名反写作前缀。我们用 `dev.agentsoul`（同安卓 applicationId）；
//! - 能力在 `agentCapabilities._meta["dev.agentsoul/ext"]` 里声明，手机按它显示或隐藏对应入口。
//!
//! 标准 ACP 能表达的一律用标准方法；这里只放 soul 专有的。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::de::lenient_vec;
use super::types::AgentCapabilities;

/// 命名空间。
pub const NAMESPACE: &str = "dev.agentsoul";
/// 扩展方法名的前缀。
pub const METHOD_PREFIX: &str = "_dev.agentsoul/";
/// 能力声明在 `agentCapabilities._meta` 里的键。
pub const CAPABILITY_KEY: &str = "dev.agentsoul/ext";

/// `_meta` 里的键。
pub mod meta {
    /// 审批请求：能力等级 `"L1"` / `"L2"` / `"L3"`。L3 在手机上批准前要过本机生物识别。
    pub const LEVEL: &str = "dev.agentsoul/level";
    /// `session/load`：只回放这一帧之后的历史（断线补拉）。
    pub const AFTER_SEQ: &str = "dev.agentsoul/afterSeq";
    /// 回放出来的每一片：它在电脑端会话里的帧号。
    pub const SEQ: &str = "dev.agentsoul/seq";
    /// `session/prompt`：手机端生成的发送 id，电脑端据此去重（v1 没有 `idempotencyKey`）。
    pub const REQUEST_ID: &str = "dev.agentsoul/requestId";
    /// 工具结果、消息里带的门牌（`v4log:…`、`墨:<行号>`、`file:soul/…`）。
    pub const POINTERS: &str = "dev.agentsoul/pointers";
}

/// 扩展请求（要回结果）。
pub mod method {
    pub const LEDGER_LIST: &str = "_dev.agentsoul/ledger/list";
    pub const LEDGER_APPEND: &str = "_dev.agentsoul/ledger/append";
    pub const LEDGER_STATS: &str = "_dev.agentsoul/ledger/stats";
    pub const ECHO_SEARCH: &str = "_dev.agentsoul/echo/search";
    pub const ECHO_OPEN: &str = "_dev.agentsoul/echo/open";
    pub const POINTER_OPEN: &str = "_dev.agentsoul/pointer/open";
    pub const DOCTOR_RUN: &str = "_dev.agentsoul/doctor/run";
}

/// 扩展通知（agent → 手机）。
pub mod notify {
    /// 主动想起（对应手机端的 `onMemoryRecall`）。
    pub const MEMORY_RECALL: &str = "_dev.agentsoul/memory_recall";
    /// 情绪 / 灵境。
    pub const AFFECT: &str = "_dev.agentsoul/affect";
}

/// 任何扩展方法（含别家的）。
pub fn is_ext_method(method: &str) -> bool {
    method.starts_with('_')
}

/// 我们自家的扩展方法。
pub fn is_agentsoul_method(method: &str) -> bool {
    method.starts_with(METHOD_PREFIX)
}

/// agent 声明的自家扩展能力（`agentCapabilities._meta["dev.agentsoul/ext"]`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtCapability {
    #[serde(default)]
    pub version: u32,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub methods: Vec<String>,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub notifications: Vec<String>,
    /// 新建会话用的 cwd（手机不知道电脑上的路径）。不是字符串就当没给。
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "super::de::lenient")]
    pub default_cwd: Option<String>,
}

impl ExtCapability {
    pub fn supports(&self, method: &str) -> bool {
        self.methods.iter().any(|m| m == method) || self.notifications.iter().any(|m| m == method)
    }
}

/// 从握手结果里取自家扩展能力；没声明（第三方 agent、旧版电脑端）就是 `None`，界面按「不支持」处理。
pub fn capability(caps: &AgentCapabilities) -> Option<ExtCapability> {
    let v: &Value = caps.meta.as_ref()?.get(CAPABILITY_KEY)?;
    serde_json::from_value(v.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_follow_spec_rules() {
        for m in [method::LEDGER_LIST, method::LEDGER_APPEND, method::LEDGER_STATS, method::ECHO_SEARCH, method::ECHO_OPEN, method::POINTER_OPEN, method::DOCTOR_RUN, notify::MEMORY_RECALL, notify::AFFECT] {
            assert!(is_ext_method(m) && is_agentsoul_method(m), "{m}");
        }
        for k in [meta::LEVEL, meta::AFTER_SEQ, meta::SEQ, meta::REQUEST_ID, meta::POINTERS, CAPABILITY_KEY] {
            assert!(k.starts_with("dev.agentsoul/"), "{k}");
        }
        assert!(!is_ext_method("session/prompt") && !is_agentsoul_method("_aa/operate"));
    }

    #[test]
    fn reads_capability_from_meta() {
        let caps: AgentCapabilities = serde_json::from_value(json!({
            "_meta": {"dev.agentsoul/ext": {"version": 1, "methods": ["_dev.agentsoul/ledger/stats", 3], "notifications": ["_dev.agentsoul/affect"]}}
        }))
        .unwrap();
        let c = capability(&caps).unwrap();
        assert_eq!(c.version, 1);
        assert!(c.supports(method::LEDGER_STATS) && c.supports(notify::AFFECT) && !c.supports(method::ECHO_SEARCH));
        assert_eq!(c.default_cwd, None);
        assert_eq!(capability(&AgentCapabilities::default()), None);
        let with_cwd = |v: serde_json::Value| -> Option<String> {
            let caps: AgentCapabilities = serde_json::from_value(json!({"_meta": {"dev.agentsoul/ext": {"version": 1, "defaultCwd": v}}})).unwrap();
            capability(&caps).unwrap().default_cwd
        };
        assert_eq!(with_cwd(json!("/soul")).as_deref(), Some("/soul"));
        assert_eq!(with_cwd(json!(3)), None, "不是字符串当没给，整份声明照样能读");
    }
}
