//! 按次记用量（移植仓库 `client.mjs` 的 `#recordUsage`：openai / gemini 口径，以及 anthropic 口径）。
//!
//! 流式响应里 usage 可能分几次到（DeepSeek 只在最后一块带），这里按「本次调用自己的账本」合并：
//! 新的一块缺的字段沿用上一块的值。缓存命中和缓存写入严格分开，不混在一起。

use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usage {
    /// 服务商报的原始输入数。
    pub raw_input_tokens: Option<u64>,
    /// 有效输入（openai / gemini 口径下已含缓存命中，与原始值相同；anthropic 是未缓存 + 命中 + 写入）。
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cache_miss_tokens: Option<u64>,
    /// 缓存命中率，0–1，保留 6 位小数。
    pub cache_hit_ratio: f64,
    pub total_tokens: Option<u64>,
    /// 思考用掉的输出数（`completion_tokens_details.reasoning_tokens`，gemini 的 `thoughtsTokenCount`）。
    pub reasoning_tokens: Option<u64>,
}

fn num(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as u64))
}

fn pick(vals: &[Option<&Value>]) -> Option<u64> {
    vals.iter().find_map(|v| num(*v))
}

/// 一次调用自己的用量账本。
#[derive(Debug, Clone, Default)]
pub struct UsageAcc {
    pub usage: Option<Usage>,
}

impl UsageAcc {
    /// openai / gemini 口径：输入数已含缓存命中。
    pub fn record(&mut self, raw: &Value) {
        self.record_with(raw, false);
    }

    /// anthropic 口径（电脑端 `#recordUsage('anthropic')`）：`input_tokens` 不含缓存读写，
    /// 有效输入 = 未缓存 + 缓存命中 + 缓存写入；未命中 = 未缓存 + 缓存写入。
    pub fn record_anthropic(&mut self, raw: &Value) {
        self.record_with(raw, true);
    }

    fn record_with(&mut self, raw: &Value, anthropic: bool) {
        if !raw.is_object() {
            return;
        }
        let details = raw.get("prompt_tokens_details");
        let prompt = pick(&[raw.get("prompt_tokens"), raw.get("input_tokens"), raw.get("promptTokenCount")]);
        let completion = pick(&[raw.get("completion_tokens"), raw.get("output_tokens"), raw.get("candidatesTokenCount")]);
        let cache_read = pick(&[
            raw.get("cache_read_input_tokens"),
            raw.get("prompt_cache_hit_tokens"),
            details.and_then(|d| d.get("cached_tokens")),
            raw.get("cachedContentTokenCount"),
        ]);
        let cache_write = pick(&[raw.get("cache_creation_input_tokens"), details.and_then(|d| d.get("cache_creation_tokens"))]);
        let explicit_miss = pick(&[raw.get("prompt_cache_miss_tokens")]);
        let total = pick(&[raw.get("total_tokens"), raw.get("totalTokenCount")]);
        let reasoning = pick(&[raw.pointer("/completion_tokens_details/reasoning_tokens"), raw.get("thoughtsTokenCount")]);
        if prompt.is_none() && completion.is_none() && total.is_none() && cache_read.is_none() && cache_write.is_none() {
            return;
        }
        let prev = self.usage.as_ref();
        let raw_input = prompt.or_else(|| prev.and_then(|p| p.raw_input_tokens));
        let out = completion.or_else(|| prev.and_then(|p| p.output_tokens));
        let read = cache_read.unwrap_or_else(|| prev.map(|p| p.cache_read_tokens).unwrap_or(0));
        let write = cache_write.unwrap_or_else(|| prev.map(|p| p.cache_write_tokens).unwrap_or(0));
        let (effective, miss) = if anthropic {
            if raw_input.is_some() || read > 0 || write > 0 {
                let uncached = raw_input.unwrap_or(0);
                (Some(uncached + read + write), explicit_miss.or(Some(uncached + write)))
            } else {
                (raw_input, explicit_miss)
            }
        } else {
            (raw_input, explicit_miss.or_else(|| raw_input.map(|i| i.saturating_sub(read))))
        };
        let ratio = match effective {
            Some(e) if e > 0 => ((read as f64 / e as f64).clamp(0.0, 1.0) * 1e6).round() / 1e6,
            _ => 0.0,
        };
        let total = total.or_else(|| match (effective, out) {
            (Some(e), Some(o)) => Some(e + o),
            _ => prev.and_then(|p| p.total_tokens),
        });
        self.usage = Some(Usage {
            raw_input_tokens: raw_input,
            input_tokens: effective,
            output_tokens: out,
            cache_read_tokens: read,
            cache_write_tokens: write,
            cache_miss_tokens: miss.or_else(|| prev.and_then(|p| p.cache_miss_tokens)),
            cache_hit_ratio: ratio,
            total_tokens: total,
            reasoning_tokens: reasoning.or_else(|| prev.and_then(|p| p.reasoning_tokens)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deepseek_cache_fields() {
        let mut acc = UsageAcc::default();
        acc.record(&json!({"prompt_tokens": 1000, "completion_tokens": 50, "total_tokens": 1050,
            "prompt_cache_hit_tokens": 800, "prompt_cache_miss_tokens": 200,
            "completion_tokens_details": {"reasoning_tokens": 30}}));
        let u = acc.usage.unwrap();
        assert_eq!((u.input_tokens, u.output_tokens, u.cache_read_tokens, u.cache_miss_tokens, u.total_tokens), (Some(1000), Some(50), 800, Some(200), Some(1050)));
        assert_eq!((u.cache_hit_ratio, u.reasoning_tokens), (0.8, Some(30)));
    }

    #[test]
    fn openai_details_and_partial_merge() {
        let mut acc = UsageAcc::default();
        acc.record(&json!({"prompt_tokens": 300, "prompt_tokens_details": {"cached_tokens": 100}}));
        acc.record(&json!({"completion_tokens": 7}));
        let u = acc.usage.unwrap();
        assert_eq!((u.input_tokens, u.output_tokens, u.cache_read_tokens, u.cache_miss_tokens, u.total_tokens), (Some(300), Some(7), 100, Some(200), Some(307)));
        assert_eq!(u.cache_hit_ratio, 0.333333);
        let mut empty = UsageAcc::default();
        empty.record(&json!({"foo": 1}));
        assert!(empty.usage.is_none(), "没有任何用量字段就不记");
    }

    /// anthropic：message_start 给输入和缓存，message_delta 只给输出；有效输入 = 未缓存 + 命中 + 写入。
    #[test]
    fn anthropic_split_usage() {
        let mut acc = UsageAcc::default();
        acc.record_anthropic(&json!({"input_tokens": 100, "cache_read_input_tokens": 800, "cache_creation_input_tokens": 100, "output_tokens": 1}));
        acc.record_anthropic(&json!({"output_tokens": 42}));
        let u = acc.usage.unwrap();
        assert_eq!((u.raw_input_tokens, u.input_tokens, u.output_tokens), (Some(100), Some(1000), Some(42)));
        assert_eq!((u.cache_read_tokens, u.cache_write_tokens, u.cache_miss_tokens, u.total_tokens), (800, 100, Some(200), Some(1042)));
        assert_eq!(u.cache_hit_ratio, 0.8);
    }

    #[test]
    fn gemini_usage_metadata() {
        let mut acc = UsageAcc::default();
        acc.record(&json!({"promptTokenCount": 50, "candidatesTokenCount": 7, "cachedContentTokenCount": 10, "thoughtsTokenCount": 20, "totalTokenCount": 77}));
        let u = acc.usage.unwrap();
        assert_eq!((u.input_tokens, u.output_tokens, u.cache_read_tokens, u.cache_miss_tokens, u.total_tokens, u.reasoning_tokens), (Some(50), Some(7), 10, Some(40), Some(77), Some(20)));
    }
}
