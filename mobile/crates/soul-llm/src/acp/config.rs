//! 会话配置项（`configOptions`）和会话模式（`modes`）：模型、思考档位、权限模式这类「每个会话一份」的设置。
//!
//! 规范要点（`protocol/v1/session-config-options`）：
//! - 配置项有 `select`（单选，默认支持）和 `boolean`（要在握手时声明 `session.configOptions.boolean`）两种；
//! - `select` 的可选值可以平铺，也可以分组（两种不混用）；
//! - 设值时 **必须** 是列表里的值。这里的 [`resolve_choice`] 和连接上的 `set_config_option` 都保证绝不发列表外的值；
//! - `category`（mode / model / model_config / speed / thought_level）只用于界面，不能靠它保证正确，不认识的照样收；
//! - 配置项可能随时被 `config_option_update` 整份替换（比如换了模型，可选的思考档位跟着变），所以设值前要看最新的一份。
//! - 模式（`modes`）是旧接口，规范说支持配置项的客户端应以配置项为准；这里两样都收，界面优先用配置项。
//!
//! 宽松读：缺 `type` 时按字段猜（`currentValue` 是布尔就是 boolean，有 `options` 就是 select）；缺 `name` 时用 `id`。
//! 有的后端（以及电脑端插件的测试夹具）就是这样写的；猜不出来的整项丢掉（数组里坏元素跳过）。

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

use super::de::{Meta, lenient, lenient_vec, str_enum};

str_enum!(
    /// 配置项的语义类别（只用于界面）。
    ConfigCategory {
        Mode = "mode",
        Model = "model",
        ModelConfig = "model_config",
        Speed = "speed",
        ThoughtLevel = "thought_level",
    }
);

impl ConfigCategory {
    /// 算不算「思考档位」：规范的 `thought_level`，加上个别后端自己写的 `reasoning_effort` / `effort`（不以 `_` 开头的名字本来
    /// 留给规范，这里只用来认，不会发出去）。
    pub fn is_thought_level(&self) -> bool {
        match self {
            ConfigCategory::ThoughtLevel => true,
            ConfigCategory::Unknown(s) => matches!(s.as_str(), "reasoning_effort" | "effort"),
            _ => false,
        }
    }
}

/// 单选里的一个值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectChoice {
    pub value: String,
    pub name: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 单选里的一组值。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectGroup {
    pub group: String,
    pub name: String,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub options: Vec<SelectChoice>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 单选的可选值：平铺或分组。
#[derive(Debug, Clone, PartialEq)]
pub enum SelectOptions {
    Flat(Vec<SelectChoice>),
    Grouped(Vec<SelectGroup>),
}

impl SelectOptions {
    /// 所有可选值（分组的按组展开），按 agent 给的顺序。
    pub fn choices(&self) -> Vec<&SelectChoice> {
        match self {
            SelectOptions::Flat(v) => v.iter().collect(),
            SelectOptions::Grouped(g) => g.iter().flat_map(|g| g.options.iter()).collect(),
        }
    }
    pub fn contains(&self, value: &str) -> bool {
        self.choices().iter().any(|c| c.value == value)
    }
}

impl Serialize for SelectOptions {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            SelectOptions::Flat(v) => v.serialize(s),
            SelectOptions::Grouped(g) => g.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for SelectOptions {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Value::Array(items) = Value::deserialize(d)? else { return Err(D::Error::custom("options 要是数组")) };
        // 两种不混用：有一项带 group 就按分组读
        if items.iter().any(|x| x.get("group").is_some()) {
            Ok(SelectOptions::Grouped(items.into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect()))
        } else {
            Ok(SelectOptions::Flat(items.into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect()))
        }
    }
}

/// 配置项的形式（判别字段 `type`）。
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigKind {
    Select { current_value: String, options: SelectOptions },
    Boolean { current_value: bool },
    /// 规范以后新增的形式：原样保留，界面忽略它（规范：不认识的 type 应当忽略，agent 照旧用它的 currentValue）。
    Other { kind: String },
}

/// 一个配置项。相等比较不看 `raw`。
#[derive(Debug, Clone)]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub category: Option<ConfigCategory>,
    pub kind: ConfigKind,
    pub meta: Option<Meta>,
    /// 原文（`Other` 形式再发出去时用）。
    raw: Value,
}

impl PartialEq for ConfigOption {
    fn eq(&self, o: &Self) -> bool {
        (&self.id, &self.name, &self.description, &self.category, &self.kind, &self.meta) == (&o.id, &o.name, &o.description, &o.category, &o.kind, &o.meta)
    }
}

impl ConfigOption {
    pub fn select(id: &str, name: &str, category: Option<ConfigCategory>, current: &str, options: SelectOptions) -> Self {
        let mut o = Self { id: id.into(), name: name.into(), description: None, category, kind: ConfigKind::Select { current_value: current.into(), options }, meta: None, raw: Value::Null };
        o.raw = serde_json::to_value(&o).unwrap_or(Value::Null);
        o
    }

    pub fn is_thought_level(&self) -> bool {
        self.category.as_ref().is_some_and(ConfigCategory::is_thought_level)
    }

    /// 单选的当前值。
    pub fn current_choice(&self) -> Option<&str> {
        match &self.kind {
            ConfigKind::Select { current_value, .. } => Some(current_value),
            _ => None,
        }
    }
}

impl Serialize for ConfigOption {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = match (&self.kind, &self.raw) {
            (ConfigKind::Other { .. }, Value::Object(o)) => o.clone(),
            _ => Map::new(),
        };
        m.insert("id".into(), json!(self.id));
        m.insert("name".into(), json!(self.name));
        if let Some(d) = &self.description {
            m.insert("description".into(), json!(d));
        }
        if let Some(c) = &self.category {
            m.insert("category".into(), json!(c.as_str()));
        }
        match &self.kind {
            ConfigKind::Select { current_value, options } => {
                m.insert("type".into(), json!("select"));
                m.insert("currentValue".into(), json!(current_value));
                m.insert("options".into(), serde_json::to_value(options).map_err(S::Error::custom)?);
            }
            ConfigKind::Boolean { current_value } => {
                m.insert("type".into(), json!("boolean"));
                m.insert("currentValue".into(), json!(current_value));
            }
            ConfigKind::Other { kind } => {
                m.insert("type".into(), json!(kind));
            }
        }
        if let Some(meta) = &self.meta {
            m.insert("_meta".into(), Value::Object(meta.clone()));
        }
        Value::Object(m).serialize(s)
    }
}

impl<'de> Deserialize<'de> for ConfigOption {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        let id = raw.get("id").and_then(Value::as_str).ok_or_else(|| D::Error::custom("配置项缺 id"))?.to_string();
        let name = raw.get("name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| id.clone());
        let description = raw.get("description").and_then(Value::as_str).map(str::to_string);
        let category = raw.get("category").and_then(Value::as_str).map(ConfigCategory::parse);
        let meta = raw.get("_meta").and_then(Value::as_object).cloned();
        let current = raw.get("currentValue");
        let ty = match raw.get("type").and_then(Value::as_str) {
            Some(t) => t.to_string(),
            // 缺 type：按字段猜
            None if current.is_some_and(Value::is_boolean) => "boolean".into(),
            None if raw.get("options").is_some() => "select".into(),
            None => return Err(D::Error::custom("配置项缺 type，也猜不出来")),
        };
        let kind = match ty.as_str() {
            "select" => {
                let current_value = current.and_then(Value::as_str).ok_or_else(|| D::Error::custom("单选缺 currentValue"))?.to_string();
                let options: SelectOptions = serde_json::from_value(raw.get("options").cloned().unwrap_or(Value::Array(vec![]))).map_err(D::Error::custom)?;
                ConfigKind::Select { current_value, options }
            }
            "boolean" => ConfigKind::Boolean { current_value: current.and_then(Value::as_bool).ok_or_else(|| D::Error::custom("开关缺 currentValue"))? },
            _ => ConfigKind::Other { kind: ty },
        };
        Ok(Self { id, name, description, category, kind, meta, raw })
    }
}

/// 一个会话模式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMode {
    pub id: String,
    pub name: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 会话模式的现状（新建 / 载入 / 恢复的结果里带）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionModeState {
    pub current_mode_id: String,
    #[serde(default, deserialize_with = "lenient_vec")]
    pub available_modes: Vec<SessionMode>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// `session/update` 的 `config_option_update`：整份替换。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOptionUpdate {
    #[serde(default, deserialize_with = "lenient_vec")]
    pub config_options: Vec<ConfigOption>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// `session/update` 的 `current_mode_update`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentModeUpdate {
    pub current_mode_id: String,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 要设的值。
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigValue {
    /// 单选：值的 id（必须在列表里）。
    Choice(String),
    /// 开关。
    Bool(bool),
}

/// `session/set_config_option` 的参数。开关要带 `type: "boolean"`。
#[derive(Debug, Clone, PartialEq)]
pub struct SetSessionConfigOptionRequest {
    pub session_id: String,
    pub config_id: String,
    pub value: ConfigValue,
    pub meta: Option<Meta>,
}

impl Serialize for SetSessionConfigOptionRequest {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = Map::new();
        m.insert("sessionId".into(), json!(self.session_id));
        m.insert("configId".into(), json!(self.config_id));
        match &self.value {
            ConfigValue::Choice(v) => {
                m.insert("value".into(), json!(v));
            }
            ConfigValue::Bool(b) => {
                m.insert("type".into(), json!("boolean"));
                m.insert("value".into(), json!(b));
            }
        }
        if let Some(meta) = &self.meta {
            m.insert("_meta".into(), Value::Object(meta.clone()));
        }
        Value::Object(m).serialize(s)
    }
}

/// `session/set_config_option` 的结果：设完以后的整份配置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSessionConfigOptionResponse {
    #[serde(default, deserialize_with = "lenient_vec")]
    pub config_options: Vec<ConfigOption>,
    #[serde(rename = "_meta", default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub meta: Option<Meta>,
}

/// 思考档位从低到高（各家写法不一，统一按这个梯子比高低）。
const LEVEL_LADDER: [&[&str]; 7] = [&["off", "none", "disabled"], &["minimal"], &["low"], &["medium"], &["high"], &["xhigh"], &["max", "maximum"]];

fn level_rank(v: &str) -> Option<usize> {
    let low = v.trim().to_lowercase();
    LEVEL_LADDER.iter().position(|names| names.contains(&low.as_str()))
}

/// 从可选值里挑一个最接近 `want` 的，**只会返回列表里的值**：
/// 1. 有完全相同的（不分大小写）就用它；
/// 2. 思考档位：`max` 和 `xhigh` 互为替补（照电脑端插件的做法）；
/// 3. 还没有就取梯子上比它低、离它最近的那一档；
/// 4. 都没有（列表里全比它高，或者 `want` 不在梯子上）返回 `None`，调用方就不设，保持 agent 的当前值。
pub fn resolve_choice(options: &SelectOptions, want: &str) -> Option<String> {
    let choices = options.choices();
    let w = want.trim().to_lowercase();
    if let Some(c) = choices.iter().find(|c| c.value.to_lowercase() == w) {
        return Some(c.value.clone());
    }
    let alias = match w.as_str() {
        "max" | "maximum" => Some("xhigh"),
        "xhigh" => Some("max"),
        _ => None,
    };
    if let Some(a) = alias
        && let Some(c) = choices.iter().find(|c| c.value.to_lowercase() == a)
    {
        return Some(c.value.clone());
    }
    let want_rank = level_rank(&w)?;
    choices
        .iter()
        .filter_map(|c| level_rank(&c.value).map(|r| (r, c)))
        .filter(|(r, _)| *r <= want_rank)
        .max_by_key(|(r, _)| *r)
        .map(|(_, c)| c.value.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(values: &[&str]) -> SelectOptions {
        SelectOptions::Flat(values.iter().map(|v| SelectChoice { value: v.to_string(), name: v.to_string(), meta: None }).collect())
    }

    #[test]
    fn options_round_trip_and_tolerate_missing_fields() {
        let select = json!({"id": "model", "name": "模型", "category": "model", "type": "select", "currentValue": "a",
                            "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]});
        let o: ConfigOption = serde_json::from_value(select.clone()).unwrap();
        assert_eq!(serde_json::to_value(&o).unwrap(), select, "原样往返");
        assert_eq!(o.current_choice(), Some("a"));
        let grouped = json!({"id": "m", "name": "M", "type": "select", "currentValue": "x",
                             "options": [{"group": "g1", "name": "一组", "options": [{"value": "x", "name": "X"}, {"bad": 1}]}]});
        let o: ConfigOption = serde_json::from_value(grouped).unwrap();
        let ConfigKind::Select { options, .. } = &o.kind else { panic!() };
        assert!(matches!(options, SelectOptions::Grouped(_)) && options.contains("x") && options.choices().len() == 1, "坏元素跳过");
        let b: ConfigOption = serde_json::from_value(json!({"id": "brave", "name": "Brave", "type": "boolean", "currentValue": true})).unwrap();
        assert_eq!(b.kind, ConfigKind::Boolean { current_value: true });
        // 缺 type / name：按字段猜，name 用 id
        let g: ConfigOption = serde_json::from_value(json!({"id": "effort", "category": "thought_level", "currentValue": "high", "options": [{"value": "high", "name": "高"}]})).unwrap();
        assert!(matches!(g.kind, ConfigKind::Select { .. }) && g.name == "effort" && g.is_thought_level());
        // 不认识的 type：保留、原样往返
        let x = json!({"id": "slider", "name": "S", "type": "range", "min": 0});
        let o: ConfigOption = serde_json::from_value(x.clone()).unwrap();
        assert_eq!(o.kind, ConfigKind::Other { kind: "range".into() });
        assert_eq!(serde_json::to_value(&o).unwrap(), x);
        assert!(serde_json::from_value::<ConfigOption>(json!({"name": "缺 id"})).is_err());
        // 整份更新里坏的项跳过
        let u: ConfigOptionUpdate = serde_json::from_value(json!({"configOptions": [{"id": "ok", "type": "boolean", "currentValue": false}, {"id": "坏的"}]})).unwrap();
        assert_eq!(u.config_options.len(), 1);
    }

    #[test]
    fn categories_and_thought_level_aliases() {
        for (c, yes) in [("thought_level", true), ("reasoning_effort", true), ("effort", true), ("model", false), ("speed", false), ("whatever", false)] {
            assert_eq!(ConfigCategory::parse(c).is_thought_level(), yes, "{c}");
        }
    }

    #[test]
    fn resolve_never_returns_values_outside_the_list() {
        let o = flat(&["low", "medium", "high", "xhigh"]);
        assert_eq!(resolve_choice(&o, "HIGH").as_deref(), Some("high"), "不分大小写");
        assert_eq!(resolve_choice(&o, "max").as_deref(), Some("xhigh"), "max 用 xhigh 替补");
        assert_eq!(resolve_choice(&flat(&["low", "max"]), "xhigh").as_deref(), Some("max"), "xhigh 用 max 替补");
        assert_eq!(resolve_choice(&flat(&["low", "medium"]), "max").as_deref(), Some("medium"), "取比它低、最近的一档");
        assert_eq!(resolve_choice(&flat(&["high", "xhigh"]), "low"), None, "列表里全比它高：不设");
        assert_eq!(resolve_choice(&flat(&["fast", "slow"]), "turbo"), None, "不在梯子上：不设");
        assert_eq!(resolve_choice(&flat(&["off", "on"]), "none").as_deref(), Some("off"), "off / none 同档");
        for want in ["max", "xhigh", "high", "medium", "low", "minimal", "off", "banana"] {
            if let Some(v) = resolve_choice(&o, want) {
                assert!(o.contains(&v), "{want} → {v} 必须在列表里");
            }
        }
    }

    #[test]
    fn set_request_shapes() {
        let r = SetSessionConfigOptionRequest { session_id: "s".into(), config_id: "effort".into(), value: ConfigValue::Choice("high".into()), meta: None };
        assert_eq!(serde_json::to_value(&r).unwrap(), json!({"sessionId": "s", "configId": "effort", "value": "high"}));
        let r = SetSessionConfigOptionRequest { session_id: "s".into(), config_id: "brave".into(), value: ConfigValue::Bool(true), meta: None };
        assert_eq!(serde_json::to_value(&r).unwrap(), json!({"sessionId": "s", "configId": "brave", "type": "boolean", "value": true}));
    }
}
