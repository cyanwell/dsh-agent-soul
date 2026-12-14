//! 宽松的反序列化工具，对应 schema 里的几个标注：
//! - `x-deserialize-default-on-error`：字段类型不对就当没给（取默认值），不让整条消息失败；
//! - `x-deserialize-skip-invalid-items`：数组里个别坏元素跳过，其余照收；
//! - 字符串枚举遇到规范以后新增的值，原样保留成 `Unknown(String)`，再发出去时一字不改。
//!
//! 带判别字段的联合（`sessionUpdate`、`type`、`outcome` …）由各类型手写 (de)serialize：
//! 已知种类解析成结构体，未知种类整个 JSON 原样保留。

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// `_meta`：任意键值。根键 `traceparent` / `tracestate` / `baggage` 留给 W3C 追踪，自家扩展一律带 `dev.agentsoul/` 前缀。
pub type Meta = Map<String, Value>;

/// 类型不对就取默认值（`Option` 就是 `None`）。字段要同时标 `#[serde(default)]`，缺字段时才不报错。
pub fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let v = Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

/// 数组：不是数组当空；坏元素跳过。
pub fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Array(a) => a.into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect(),
        _ => Vec::new(),
    })
}

/// 可为 null 的数组：null / 缺 / 不是数组都是 `None`；是数组就跳过坏元素。
pub fn lenient_opt_vec<'de, D, T>(d: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Array(a) => Some(a.into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect()),
        _ => None,
    })
}

/// 把结构体序列化成对象，再插上判别字段。
pub fn tagged<T: Serialize>(tag_key: &str, tag: &str, body: &T) -> Result<Value, serde_json::Error> {
    let mut v = serde_json::to_value(body)?;
    match &mut v {
        Value::Object(m) => {
            m.insert(tag_key.to_string(), Value::String(tag.to_string()));
        }
        _ => {
            let mut m = Map::new();
            m.insert(tag_key.to_string(), Value::String(tag.to_string()));
            v = Value::Object(m);
        }
    }
    Ok(v)
}

/// 读判别字段。
pub fn tag_of<'a>(v: &'a Value, tag_key: &str) -> Option<&'a str> {
    v.get(tag_key).and_then(Value::as_str)
}

/// 字符串枚举：规范里列出的值各一个变体，另加 `Unknown(String)` 收以后新增的值。
macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vm])* $var,)+
            /// 这一版不认识的值，原样保留，再发出去时一字不改。
            Unknown(String),
        }
        impl $name {
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$var => $s,)+
                    Self::Unknown(s) => s,
                }
            }
            pub fn parse(s: &str) -> Self {
                match s {
                    $($s => Self::$var,)+
                    _ => Self::Unknown(s.to_string()),
                }
            }
        }
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = <String as serde::Deserialize>::deserialize(d)?;
                Ok(Self::parse(&s))
            }
        }
    };
}
pub(crate) use str_enum;

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Debug, Default, Deserialize)]
    struct Probe {
        #[serde(default, deserialize_with = "lenient")]
        title: Option<String>,
        #[serde(default, deserialize_with = "lenient")]
        flag: bool,
        #[serde(default, deserialize_with = "lenient_vec")]
        items: Vec<u32>,
        #[serde(default, deserialize_with = "lenient_opt_vec")]
        maybe: Option<Vec<u32>>,
    }

    #[test]
    fn wrong_types_fall_back_to_defaults() {
        let p: Probe = serde_json::from_value(json!({"title": 3, "flag": "yes", "items": [1, "x", 2], "maybe": "no"})).unwrap();
        assert_eq!(p.title, None);
        assert!(!p.flag);
        assert_eq!(p.items, vec![1, 2], "坏元素跳过，其余照收");
        assert_eq!(p.maybe, None);
        let p: Probe = serde_json::from_value(json!({"title": "t", "flag": true, "maybe": [5, null]})).unwrap();
        assert_eq!((p.title.as_deref(), p.flag, p.maybe), (Some("t"), true, Some(vec![5])));
        let p: Probe = serde_json::from_value(json!({})).unwrap();
        assert!(p.items.is_empty() && p.maybe.is_none());
    }

    str_enum!(Color { Red = "red", DarkBlue = "dark_blue" });

    #[test]
    fn str_enum_keeps_unknown_values() {
        let c: Vec<Color> = serde_json::from_value(json!(["red", "dark_blue", "ultra_violet"])).unwrap();
        assert_eq!(c, vec![Color::Red, Color::DarkBlue, Color::Unknown("ultra_violet".into())]);
        assert_eq!(serde_json::to_value(&c).unwrap(), json!(["red", "dark_blue", "ultra_violet"]));
    }

    #[test]
    fn tagged_inserts_discriminator() {
        #[derive(Serialize)]
        struct B {
            text: &'static str,
        }
        assert_eq!(tagged("type", "text", &B { text: "hi" }).unwrap(), json!({"type": "text", "text": "hi"}));
        assert_eq!(tag_of(&json!({"type": "x"}), "type"), Some("x"));
        assert_eq!(tag_of(&json!({"type": 1}), "type"), None);
    }
}
