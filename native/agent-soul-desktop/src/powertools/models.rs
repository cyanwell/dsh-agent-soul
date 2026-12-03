//! `/api/powertools/*` 接口约定（`wt/CONTRACT-powertools.md` v1）的客户端数据结构。
//!
//! ★ 约定只承诺「字段可以增加，不能删除或改义」，而原生端要同时面对新旧内核：
//!   - 每个字段都带默认值，缺字段不报错；未知字段直接忽略；
//!   - 数值字段同时接受数字、数字字符串和 `null`，类型不符时回退默认值而不是让整份响应解析失败；
//!   - 数组里个别元素解析失败只丢弃该元素。
//! ★ 价格表需要整表回写（POST），所以 `PricingTable` / `PriceModel` 用 `extra` 原样保留未知字段，避免回写时丢掉内核新增的字段。

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// 宽容反序列化助手：全部先读成 `serde_json::Value` 再按需转换，任何形状都不会让上层解析失败。
pub mod lenient {
    use super::*;

    pub fn value_to_f64(v: &Value) -> Option<f64> {
        let n = match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }?;
        n.is_finite().then_some(n)
    }

    pub fn opt_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
        Ok(value_to_f64(&Value::deserialize(d)?))
    }

    pub fn u64_or_zero<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        Ok(value_to_f64(&Value::deserialize(d)?)
            .filter(|n| *n > 0.0)
            .map(|n| n.round().min(u64::MAX as f64) as u64)
            .unwrap_or(0))
    }

    pub fn opt_u64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        Ok(value_to_f64(&Value::deserialize(d)?)
            .filter(|n| *n >= 0.0)
            .map(|n| n.round().min(u64::MAX as f64) as u64))
    }

    pub fn string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::String(s) => s,
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => String::new(),
        })
    }

    /// `null`、空串和非标量都视为缺失。
    pub fn opt_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::String(s) if !s.trim().is_empty() => Some(s),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
    }

    pub fn bool_or_false<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::Bool(b) => b,
            Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
            Value::String(s) => {
                matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
            }
            _ => false,
        })
    }

    /// 数值数组：非数字元素按 0 处理，保持下标（sparkline 的时间桶位置）不错位。
    pub fn vec_f64<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::Array(items) => items
                .iter()
                .map(|v| value_to_f64(v).unwrap_or(0.0))
                .collect(),
            _ => Vec::new(),
        })
    }

    pub fn vec_string<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
        Ok(match Value::deserialize(d)? {
            Value::Array(items) => items
                .into_iter()
                .filter_map(|v| match v {
                    Value::String(s) if !s.trim().is_empty() => Some(s),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        })
    }

    /// 对象数组：逐个元素解析，坏元素丢弃，不拖垮整份响应。
    pub fn vec_of<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: DeserializeOwned,
    {
        Ok(match Value::deserialize(d)? {
            Value::Array(items) => items
                .into_iter()
                .filter_map(|v| serde_json::from_value::<T>(v).ok())
                .collect(),
            _ => Vec::new(),
        })
    }

    /// 可选对象：`null` 或形状不符都视为缺失。
    pub fn opt_of<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: DeserializeOwned,
    {
        Ok(match Value::deserialize(d)? {
            Value::Null => None,
            v => serde_json::from_value::<T>(v).ok(),
        })
    }

    /// 必有对象：形状不符时用默认值。
    pub fn obj_or_default<'de, D, T>(d: D) -> Result<T, D::Error>
    where
        D: Deserializer<'de>,
        T: DeserializeOwned + Default,
    {
        Ok(serde_json::from_value::<T>(Value::deserialize(d)?).unwrap_or_default())
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// GET /api/powertools/overview?range=24h|7d|30d
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OverviewResponse {
    #[serde(deserialize_with = "lenient::string")]
    pub range: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub generated_at: Option<f64>,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub kpis: Vec<KpiItem>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub cache_hit_ratio: Option<f64>,
    #[serde(deserialize_with = "lenient::obj_or_default")]
    pub heatmap: HeatmapData,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub health: Vec<HealthRow>,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub distribution: Vec<DistItem>,
}

impl OverviewResponse {
    pub fn kpi(&self, key: &str) -> Option<&KpiItem> {
        self.kpis.iter().find(|k| k.key.eq_ignore_ascii_case(key))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KpiItem {
    #[serde(deserialize_with = "lenient::string")]
    pub key: String,
    #[serde(deserialize_with = "lenient::string")]
    pub label: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub value: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_string")]
    pub display: Option<String>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub delta_pct: Option<f64>,
    #[serde(deserialize_with = "lenient::vec_f64")]
    pub series: Vec<f64>,
    /// 仅 `cost`：没有定价的请求数
    #[serde(deserialize_with = "lenient::opt_u64")]
    pub unpriced: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HeatmapData {
    #[serde(deserialize_with = "lenient::vec_of")]
    pub cells: Vec<HeatCell>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HeatCell {
    #[serde(deserialize_with = "lenient::string")]
    pub date: String,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub requests: u64,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub tokens: u64,
    /// 0 = 当天无请求，1..=4 = 设计稿四档主色；缺失时由客户端按当前指标自行分档
    #[serde(deserialize_with = "lenient::opt_u64")]
    pub level: Option<u64>,
    /// 约定之外的可选字段：按日费用（有则启用「费用」热力图）
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HealthRow {
    #[serde(deserialize_with = "lenient::string")]
    pub model: String,
    #[serde(deserialize_with = "lenient::string")]
    pub provider: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub ok_ratio: Option<f64>,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub buckets: Vec<HealthBucket>,
}

impl HealthRow {
    pub fn totals(&self) -> (u64, u64) {
        self.buckets.iter().fold((0, 0), |(ok, err), b| {
            (ok.saturating_add(b.ok), err.saturating_add(b.error))
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HealthBucket {
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub start: Option<f64>,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub ok: u64,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub error: u64,
    /// `ok` / `error` / `mixed` / `empty`
    #[serde(deserialize_with = "lenient::string")]
    pub state: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DistItem {
    #[serde(deserialize_with = "lenient::string")]
    pub model: String,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub requests: u64,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub tokens: u64,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub cost_usd: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub share: Option<f64>,
}

// ═════════════════════════════════════════════════════════════════════════════
// GET /api/powertools/events
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EventsResponse {
    #[serde(deserialize_with = "lenient::vec_of")]
    pub items: Vec<RequestEvent>,
    #[serde(deserialize_with = "lenient::opt_string")]
    pub next_before: Option<String>,
    #[serde(deserialize_with = "lenient::vec_string")]
    pub models: Vec<String>,
    #[serde(deserialize_with = "lenient::vec_string")]
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RequestEvent {
    #[serde(deserialize_with = "lenient::string")]
    pub id: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub ts: Option<f64>,
    #[serde(deserialize_with = "lenient::string")]
    pub session_id: String,
    #[serde(deserialize_with = "lenient::string")]
    pub source: String,
    #[serde(deserialize_with = "lenient::string")]
    pub provider: String,
    #[serde(deserialize_with = "lenient::string")]
    pub model: String,
    #[serde(deserialize_with = "lenient::opt_string")]
    pub thinking: Option<String>,
    /// `ok` / `error` / `aborted`
    #[serde(deserialize_with = "lenient::string")]
    pub status: String,
    #[serde(deserialize_with = "lenient::opt_u64")]
    pub http_status: Option<u64>,
    #[serde(deserialize_with = "lenient::opt_string")]
    pub error: Option<String>,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub input_tokens: u64,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub output_tokens: u64,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub cache_read_tokens: u64,
    #[serde(deserialize_with = "lenient::u64_or_zero")]
    pub cache_write_tokens: u64,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub cache_hit_ratio: Option<f64>,
    #[serde(deserialize_with = "lenient::bool_or_false")]
    pub cache_drop: bool,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub latency_ms: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub duration_ms: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub tokens_per_sec: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub cost_usd: Option<f64>,
}

// ═════════════════════════════════════════════════════════════════════════════
// GET / POST /api/powertools/pricing（单价单位：美元 / 百万 Token）
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PricingTable {
    #[serde(deserialize_with = "lenient::string")]
    pub currency: String,
    /// `standard` / `discount`
    #[serde(deserialize_with = "lenient::string")]
    pub mode: String,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub models: Vec<PriceModel>,
    #[serde(deserialize_with = "lenient::vec_string")]
    pub notes: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl PricingTable {
    pub fn is_discount(&self) -> bool {
        self.mode.trim().eq_ignore_ascii_case("discount")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PriceModel {
    #[serde(deserialize_with = "lenient::string")]
    pub group: String,
    #[serde(deserialize_with = "lenient::string")]
    pub model: String,
    #[serde(deserialize_with = "lenient::vec_string")]
    pub thinking_tags: Vec<String>,
    #[serde(deserialize_with = "lenient::opt_of")]
    pub standard: Option<PriceSet>,
    #[serde(deserialize_with = "lenient::opt_of")]
    pub discount: Option<PriceSet>,
    #[serde(deserialize_with = "lenient::string")]
    pub note: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl PriceModel {
    /// 当前口径下的生效价：`discount` 模式下逐项优先取优惠价，缺失时回退标准价。
    pub fn effective(&self, discount_mode: bool) -> PriceSet {
        let std = self.standard.clone().unwrap_or_default();
        if !discount_mode {
            return std;
        }
        match &self.discount {
            Some(d) => PriceSet {
                input: d.input.or(std.input),
                cache_read: d.cache_read.or(std.cache_read),
                cache_write: d.cache_write.or(std.cache_write),
                output: d.output.or(std.output),
            },
            None => std,
        }
    }

    /// 是否在优惠口径下真的命中了比标准价低的优惠价。
    pub fn has_discount(&self) -> bool {
        let Some(d) = &self.discount else {
            return false;
        };
        let std = self.standard.clone().unwrap_or_default();
        let lower = |dv: Option<f64>, sv: Option<f64>| match (dv, sv) {
            (Some(a), Some(b)) => a < b,
            (Some(_), None) => true,
            _ => false,
        };
        lower(d.input, std.input)
            || lower(d.output, std.output)
            || lower(d.cache_read, std.cache_read)
            || lower(d.cache_write, std.cache_write)
    }

    /// 没有任何单价（例如编排模型按实际执行模型计价）。
    pub fn is_unpriced(&self) -> bool {
        self.standard.as_ref().map(|s| s.is_empty()).unwrap_or(true)
            && self.discount.as_ref().map(|s| s.is_empty()).unwrap_or(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PriceSet {
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub input: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub cache_read: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub cache_write: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub output: Option<f64>,
}

impl PriceSet {
    pub fn is_empty(&self) -> bool {
        self.input.is_none()
            && self.cache_read.is_none()
            && self.cache_write.is_none()
            && self.output.is_none()
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// GET /api/powertools/live?sessionId=
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveResponse {
    #[serde(deserialize_with = "lenient::opt_string")]
    pub session_id: Option<String>,
    #[serde(deserialize_with = "lenient::obj_or_default")]
    pub orb: LiveOrb,
    #[serde(deserialize_with = "lenient::opt_of")]
    pub task: Option<LiveTask>,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub timeline: Vec<TimelineItem>,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub subagents: Vec<SubagentItem>,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub background: Vec<BackgroundItem>,
    #[serde(deserialize_with = "lenient::vec_of")]
    pub quotas: Vec<QuotaItem>,
}

impl LiveResponse {
    /// 回合是否仍在进行（决定 1 秒快轮询还是 5 秒慢轮询）。
    pub fn turn_active(&self) -> bool {
        let task_running = self
            .task
            .as_ref()
            .map(|t| is_running_status(&t.status))
            .unwrap_or(false);
        let orb_animated = matches!(
            self.orb.mode.trim().to_ascii_lowercase().as_str(),
            "solving" | "searching" | "working" | "composing" | "connecting" | "breathing"
        );
        task_running || orb_animated
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveOrb {
    #[serde(deserialize_with = "lenient::string")]
    pub mode: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub since: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveTask {
    #[serde(deserialize_with = "lenient::string")]
    pub title: String,
    #[serde(deserialize_with = "lenient::string")]
    pub status: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub started_at: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub elapsed_ms: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_u64")]
    pub steps: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TimelineItem {
    #[serde(deserialize_with = "lenient::string")]
    pub id: String,
    /// `tool` / `think` / `reply` / `compact` / `error`
    #[serde(deserialize_with = "lenient::string")]
    pub kind: String,
    #[serde(deserialize_with = "lenient::string")]
    pub name: String,
    #[serde(deserialize_with = "lenient::string")]
    pub status: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub started_at: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub duration_ms: Option<f64>,
    #[serde(deserialize_with = "lenient::string")]
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubagentItem {
    #[serde(deserialize_with = "lenient::string")]
    pub id: String,
    #[serde(deserialize_with = "lenient::string")]
    pub title: String,
    #[serde(deserialize_with = "lenient::string")]
    pub status: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub elapsed_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackgroundItem {
    #[serde(deserialize_with = "lenient::string")]
    pub id: String,
    #[serde(deserialize_with = "lenient::string")]
    pub title: String,
    #[serde(deserialize_with = "lenient::string")]
    pub status: String,
    /// 0..=1（也兼容 0..=100）；`null` 表示没有明确进度
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub progress: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuotaItem {
    #[serde(deserialize_with = "lenient::string")]
    pub key: String,
    #[serde(deserialize_with = "lenient::string")]
    pub label: String,
    #[serde(deserialize_with = "lenient::string")]
    pub window: String,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub used: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub limit: Option<f64>,
    #[serde(deserialize_with = "lenient::opt_f64")]
    pub pct: Option<f64>,
    /// `ok` / `warn` / `error`
    #[serde(deserialize_with = "lenient::string")]
    pub level: String,
}

/// 运行中的状态词（内核各处可能用 running / active / pending / streaming）。
pub fn is_running_status(status: &str) -> bool {
    matches!(
        status.trim().to_ascii_lowercase().as_str(),
        "running" | "active" | "pending" | "streaming" | "in_progress" | "working" | "waiting"
    )
}

/// 失败类状态词。
pub fn is_error_status(status: &str) -> bool {
    matches!(
        status.trim().to_ascii_lowercase().as_str(),
        "error" | "failed" | "fail" | "timeout"
    )
}

/// 已完成类状态词。
pub fn is_done_status(status: &str) -> bool {
    matches!(
        status.trim().to_ascii_lowercase().as_str(),
        "ok" | "done" | "complete" | "completed" | "success" | "succeeded" | "finished"
    )
}
