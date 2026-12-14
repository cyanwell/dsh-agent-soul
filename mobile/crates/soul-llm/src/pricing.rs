//! 模型价目（FFI 17，UI-CONTRACT §1.17 D）：内置价目照电脑端 `src/powertools/pricing.mjs`，用户自定义的覆盖内置的。
//!
//! - 单价是每百万 token 的价格，币种只收 `CNY` / `USD`。
//! - 合并（[`merged`]）：用户自定义的整张表在前（保持原顺序）；内置项和用户某一项的 provider + model 相同
//!   （不分大小写，通配写法按原文比）就被覆盖，不再出现。内置的删不掉，只能覆盖。
//! - 查价（[`lookup`]）：provider + model 精确匹配优先；其次是 model 末尾带 `*` 的前缀匹配，前缀越长越优先。
//!   provider、model 都不分大小写（电脑端按模型名小写比较）。
//! - 算钱（[`cost`]，电脑端 `costOfTokens`）：输入是含缓存的有效输入（同 [`crate::usage::Usage::input_tokens`]），
//!   未命中部分 = 输入 − 缓存命中 − 缓存写入；命中按 `cachedInputPerM`、写入按 `cacheWritePerM`，留空都按 `inputPerM`；
//!   输出按 `outputPerM`。
//! - 本 crate 不碰文件：`config/pricing.json` 的读写在 soul-ffi，这里只管解析、校验、序列化。

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// 收的币种。
pub const CURRENCIES: [&str; 2] = ["CNY", "USD"];
/// 用户自定义价目最多多少条。
pub const MAX_PRICES: usize = 500;
/// provider 最长多少字符。
pub const MAX_PROVIDER_CHARS: usize = 64;
/// model 最长多少字符（模型名上限 160，再加末尾的 `*`）。
pub const MAX_MODEL_CHARS: usize = 161;
/// `config/pricing.json` 的格式版本。
pub const FILE_VERSION: u64 = 1;

/// 价目从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Preset,
    User,
}

/// 一条价目。`model` 末尾可以带 `*` 表示前缀匹配。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Price {
    pub provider: String,
    pub model: String,
    pub currency: String,
    pub input_per_m: f64,
    pub output_per_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_per_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_per_m: Option<f64>,
}

/// 内置价目的一行（静态表用）。
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    pub provider: &'static str,
    pub model: &'static str,
    pub currency: &'static str,
    pub input_per_m: f64,
    pub output_per_m: f64,
    pub cached_input_per_m: Option<f64>,
    pub cache_write_per_m: Option<f64>,
}

impl Preset {
    pub fn to_price(&self) -> Price {
        Price {
            provider: self.provider.into(),
            model: self.model.into(),
            currency: self.currency.into(),
            input_per_m: self.input_per_m,
            output_per_m: self.output_per_m,
            cached_input_per_m: self.cached_input_per_m,
            cache_write_per_m: self.cache_write_per_m,
        }
    }
}

/// 内置价目。
///
/// 来源：电脑端 `src/powertools/pricing.mjs` 的 `defaultPricing()`（v2.6.1，`8dd2015`）——**空表**。
/// 电脑端的原话是「不编造价格：仓库里没有可核实的官方价格数据，所以默认价格表是空表，由界面提示用户按服务商官网填写」，
/// `docs/powertools-api.md` §4 也写明核过 `src/`、`docs/`、`native/` 和供应商目录，都没有价格数据。
/// 手机端照搬这个立场，不内置任何数字：没有价目的请求花费是「不知道」（null），不是 0。
/// 表的形状、匹配和覆盖规则都已就位，以后有了可核实、注明出处的价目，直接往这里加行。
pub const PRESETS: &[Preset] = &[];

/// 内置价目（转成 [`Price`]）。
pub fn presets() -> Vec<Price> {
    PRESETS.iter().map(Preset::to_price).collect()
}

/// 两条价目是不是同一个 provider + model（不分大小写；`*` 按原文比）。
pub fn same_key(a: &Price, b: &Price) -> bool {
    a.provider.trim().eq_ignore_ascii_case(b.provider.trim()) && a.model.trim().eq_ignore_ascii_case(b.model.trim())
}

/// 合并后的整张表：用户的在前（保持原顺序），再接没被用户覆盖的内置项。
pub fn merged(user: &[Price], presets: &[Price]) -> Vec<(Price, Source)> {
    let mut out: Vec<(Price, Source)> = user.iter().cloned().map(|p| (p, Source::User)).collect();
    out.extend(presets.iter().filter(|p| !user.iter().any(|u| same_key(u, p))).cloned().map(|p| (p, Source::Preset)));
    out
}

/// `model` 是否以 `prefix` 开头（不分 ASCII 大小写）。
fn starts_with_ci(model: &str, prefix: &str) -> bool {
    model.len() >= prefix.len() && model.is_char_boundary(prefix.len()) && model[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// 在合并表里查价：provider + model 精确匹配优先，其次 model 末尾 `*` 的前缀匹配（前缀越长越优先，
/// 一样长取表里靠前的）。都不分大小写。查不到返回 None（花费记「不知道」）。
pub fn lookup<'a>(table: &'a [(Price, Source)], provider: &str, model: &str) -> Option<&'a Price> {
    let (provider, model) = (provider.trim(), model.trim());
    let mine = table.iter().map(|(p, _)| p).filter(|p| p.provider.trim().eq_ignore_ascii_case(provider));
    if let Some(p) = mine.clone().find(|p| !p.model.ends_with('*') && p.model.trim().eq_ignore_ascii_case(model)) {
        return Some(p);
    }
    let mut best: Option<(usize, &Price)> = None;
    for p in mine {
        let Some(prefix) = p.model.trim().strip_suffix('*') else { continue };
        if starts_with_ci(model, prefix) && best.is_none_or(|(n, _)| prefix.len() > n) {
            best = Some((prefix.len(), p));
        }
    }
    best.map(|(_, p)| p)
}

/// 一次请求的花费（这条价目的币种），保留 6 位小数。
/// `prompt` 是含缓存的有效输入；未命中 = `prompt − cached − cache_write`（不够减按 0）。
pub fn cost(p: &Price, prompt: u64, completion: u64, cached: u64, cache_write: u64) -> f64 {
    let uncached = prompt.saturating_sub(cached).saturating_sub(cache_write);
    let read_rate = p.cached_input_per_m.unwrap_or(p.input_per_m);
    let write_rate = p.cache_write_per_m.unwrap_or(p.input_per_m);
    let total =
        (uncached as f64 * p.input_per_m + cached as f64 * read_rate + cache_write as f64 * write_rate + completion as f64 * p.output_per_m) / 1e6;
    (total * 1e6).round() / 1e6
}

/// 校验没过：第几条（从 0 数）、哪个字段（界面上的字段名）、给人看的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceError {
    pub index: usize,
    pub field: &'static str,
    pub message: String,
}

/// 校验并规整一条：provider、model 去首尾空白、不能为空；`*` 只能出现在 model 末尾；
/// 币种不分大小写、存大写，只收 CNY / USD；单价必须是有限的非负数。
fn check_one(mut p: Price) -> Result<Price, (&'static str, String)> {
    p.provider = p.provider.trim().to_string();
    if p.provider.is_empty() || p.provider.chars().count() > MAX_PROVIDER_CHARS || p.provider.chars().any(char::is_control) {
        return Err(("provider", format!("provider 不能为空、不超过 {MAX_PROVIDER_CHARS} 个字符、不含控制字符")));
    }
    p.model = p.model.trim().to_string();
    if p.model.is_empty() {
        return Err(("model", "model 不能为空".into()));
    }
    if p.model.chars().count() > MAX_MODEL_CHARS || p.model.chars().any(char::is_control) {
        return Err(("model", format!("model 不超过 {MAX_MODEL_CHARS} 个字符、不含控制字符")));
    }
    if p.model.trim_end_matches('*').contains('*') || p.model.ends_with("**") {
        return Err(("model", "`*` 只能写在 model 末尾，表示前缀匹配".into()));
    }
    p.currency = p.currency.trim().to_ascii_uppercase();
    if !CURRENCIES.contains(&p.currency.as_str()) {
        return Err(("currency", "币种只收 CNY 或 USD".into()));
    }
    let rates = [
        ("inputPerM", Some(p.input_per_m)),
        ("outputPerM", Some(p.output_per_m)),
        ("cachedInputPerM", p.cached_input_per_m),
        ("cacheWritePerM", p.cache_write_per_m),
    ];
    for (field, v) in rates {
        if let Some(v) = v
            && (!v.is_finite() || v < 0.0)
        {
            return Err((field, format!("{field} 必须是不小于 0 的数（每百万 token 的价格）")));
        }
    }
    Ok(p)
}

/// 校验一整张用户价目表（setPricing 用）：逐条 [`check_one`]，不能超过 [`MAX_PRICES`] 条，provider + model 不能重复。
pub fn validate(prices: Vec<Price>) -> Result<Vec<Price>, PriceError> {
    if prices.len() > MAX_PRICES {
        return Err(PriceError { index: MAX_PRICES, field: "prices", message: format!("价目最多 {MAX_PRICES} 条") });
    }
    let mut out: Vec<Price> = Vec::with_capacity(prices.len());
    for (index, p) in prices.into_iter().enumerate() {
        let p = check_one(p).map_err(|(field, message)| PriceError { index, field, message })?;
        if out.iter().any(|q| same_key(q, &p)) {
            return Err(PriceError { index, field: "model", message: format!("{} / {} 重复了", p.provider, p.model) });
        }
        out.push(p);
    }
    Ok(out)
}

/// `config/pricing.json` 的内容 → 用户价目。文件坏了给空表；坏行、重复行跳过，最多取 [`MAX_PRICES`] 条
/// （电脑端 `normalizeStored`：文件被手改坏时不让整页挂掉）。
pub fn parse_user_file(bytes: &[u8]) -> Vec<Price> {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return Vec::new() };
    let Some(rows) = v.get("prices").and_then(Value::as_array) else { return Vec::new() };
    let mut out: Vec<Price> = Vec::new();
    for row in rows {
        if out.len() >= MAX_PRICES {
            break;
        }
        let Ok(p) = serde_json::from_value::<Price>(row.clone()) else { continue };
        let Ok(p) = check_one(p) else { continue };
        if !out.iter().any(|q| same_key(q, &p)) {
            out.push(p);
        }
    }
    out
}

/// 用户价目 → `config/pricing.json` 的内容（带格式版本，缩进两格，末尾换行）。
pub fn user_file_bytes(prices: &[Price]) -> Vec<u8> {
    let mut b = serde_json::to_vec_pretty(&json!({"version": FILE_VERSION, "prices": prices})).unwrap_or_default();
    b.push(b'\n');
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn price(provider: &str, model: &str, currency: &str, input: f64, output: f64) -> Price {
        Price {
            provider: provider.into(),
            model: model.into(),
            currency: currency.into(),
            input_per_m: input,
            output_per_m: output,
            cached_input_per_m: None,
            cache_write_per_m: None,
        }
    }

    /// 内置表照电脑端是空表（不编造价格）；转换函数本身照常可用。
    #[test]
    fn presets_follow_desktop_empty_table() {
        assert!(PRESETS.is_empty(), "电脑端 defaultPricing() 是空表，手机端不自己编价格");
        assert!(presets().is_empty());
        let p = Preset { provider: "p", model: "m*", currency: "USD", input_per_m: 1.0, output_per_m: 2.0, cached_input_per_m: Some(0.1), cache_write_per_m: None };
        assert_eq!(p.to_price().cached_input_per_m, Some(0.1));
    }

    /// 精确优先于前缀；前缀越长越优先；provider 必须对上；不分大小写。
    #[test]
    fn lookup_exact_then_longest_prefix() {
        let table = merged(
            &[],
            &[
                price("deepseek", "deepseek-*", "CNY", 1.0, 2.0),
                price("deepseek", "deepseek-chat", "CNY", 3.0, 4.0),
                price("deepseek", "deepseek-reasoner*", "CNY", 5.0, 6.0),
                price("other", "deepseek-chat", "USD", 7.0, 8.0),
            ],
        );
        assert_eq!(lookup(&table, "deepseek", "deepseek-chat").map(|p| p.input_per_m), Some(3.0), "精确匹配优先");
        assert_eq!(lookup(&table, "DeepSeek", "DEEPSEEK-CHAT").map(|p| p.input_per_m), Some(3.0), "不分大小写");
        assert_eq!(lookup(&table, "deepseek", "deepseek-reasoner-0528").map(|p| p.input_per_m), Some(5.0), "长前缀优先");
        assert_eq!(lookup(&table, "deepseek", "deepseek-v4").map(|p| p.input_per_m), Some(1.0), "短前缀兜底");
        assert_eq!(lookup(&table, "other", "deepseek-chat").map(|p| p.currency.as_str()), Some("USD"), "按 provider 分开");
        assert!(lookup(&table, "other", "deepseek-v4").is_none(), "别的 provider 的前缀不算");
        assert!(lookup(&table, "deepseek", "qwen-max").is_none());
        // 「*」单独一个：这个 provider 的所有模型
        let all = merged(&[price("local", "*", "CNY", 0.0, 0.0)], &[]);
        assert!(lookup(&all, "local", "anything").is_some());
    }

    /// 用户的覆盖同 provider + model 的内置项；没覆盖的内置项照样生效；用户的排在前面。
    #[test]
    fn user_overrides_preset() {
        let presets = vec![price("deepseek", "deepseek-chat", "CNY", 2.0, 8.0), price("deepseek", "deepseek-reasoner", "CNY", 4.0, 16.0)];
        let user = vec![price("DeepSeek", "deepseek-chat", "USD", 0.5, 1.0)];
        let table = merged(&user, &presets);
        assert_eq!(table.len(), 2, "被覆盖的内置项不再出现");
        assert_eq!(table[0].1, Source::User);
        assert_eq!(table[1], (presets[1].clone(), Source::Preset));
        assert_eq!(lookup(&table, "deepseek", "deepseek-chat").map(|p| (p.currency.as_str(), p.input_per_m)), Some(("USD", 0.5)));
        assert_eq!(lookup(&table, "deepseek", "deepseek-reasoner").map(|p| p.input_per_m), Some(4.0));
    }

    /// 算钱：命中、写入留空时按输入价；未命中 = 输入 − 命中 − 写入。
    #[test]
    fn cost_splits_cache_read_and_write() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let mut p = price("x", "m", "USD", 2.0, 8.0);
        // 100 万输入里 40 万命中、10 万写入：未命中 50 万
        assert!(close(cost(&p, 1_000_000, 500_000, 400_000, 100_000), 2.0 + 4.0));
        p.cached_input_per_m = Some(0.5);
        p.cache_write_per_m = Some(2.5);
        assert!(close(cost(&p, 1_000_000, 500_000, 400_000, 100_000), 0.5 * 2.0 + 0.4 * 0.5 + 0.1 * 2.5 + 0.5 * 8.0));
        assert!(close(cost(&p, 10, 0, 50, 0), 50.0 * 0.5 / 1e6), "命中比输入还多时未命中按 0");
        assert_eq!(cost(&p, 0, 0, 0, 0), 0.0);
    }

    /// setPricing 的校验：字段名对得上界面。
    #[test]
    fn validate_reports_field() {
        let ok = validate(vec![price(" deepseek ", " deepseek-* ", "cny", 1.0, 2.0)]).unwrap();
        assert_eq!((ok[0].provider.as_str(), ok[0].model.as_str(), ok[0].currency.as_str()), ("deepseek", "deepseek-*", "CNY"));
        let field = |p: Price| validate(vec![price("a", "b", "USD", 1.0, 1.0), p]).unwrap_err();
        assert_eq!(field(price("a", "  ", "USD", 1.0, 1.0)).field, "model");
        assert_eq!(field(price("", "m", "USD", 1.0, 1.0)).field, "provider");
        assert_eq!(field(price("a", "m", "EUR", 1.0, 1.0)).field, "currency");
        assert_eq!(field(price("a", "m", "USD", -0.1, 1.0)).field, "inputPerM");
        assert_eq!(field(price("a", "m", "USD", 1.0, f64::NAN)).field, "outputPerM");
        assert_eq!(field(Price { cached_input_per_m: Some(-1.0), ..price("a", "m", "USD", 1.0, 1.0) }).field, "cachedInputPerM");
        assert_eq!(field(Price { cache_write_per_m: Some(f64::INFINITY), ..price("a", "m", "USD", 1.0, 1.0) }).field, "cacheWritePerM");
        assert_eq!(field(price("a", "a*b", "USD", 1.0, 1.0)).field, "model");
        let dup = field(price("A", "B", "CNY", 1.0, 1.0));
        assert_eq!((dup.index, dup.field), (1, "model"), "provider + model 重复");
        assert_eq!(validate(vec![price("a", "b", "USD", 1.0, 1.0); MAX_PRICES + 1]).unwrap_err().field, "prices");
        assert!(validate(vec![]).unwrap().is_empty(), "空表是合法的（清空自定义）");
    }

    /// 文件往返；坏文件给空表，坏行、重复行跳过。
    #[test]
    fn user_file_roundtrip_and_bad_rows() {
        let prices = vec![Price { cached_input_per_m: Some(0.1), ..price("a", "m*", "USD", 1.0, 2.0) }, price("b", "n", "CNY", 3.0, 4.0)];
        let bytes = user_file_bytes(&prices);
        assert!(String::from_utf8_lossy(&bytes).contains("\"version\": 1"));
        assert_eq!(parse_user_file(&bytes), prices);
        assert!(parse_user_file(b"{ not json").is_empty());
        assert!(parse_user_file(b"[]").is_empty());
        let messy = br#"{"prices":[{"provider":"a","model":"m","currency":"USD","inputPerM":1,"outputPerM":2},
            {"provider":"a","model":"x","currency":"EUR","inputPerM":1,"outputPerM":2},
            {"model":"y"},
            "garbage",
            {"provider":"A","model":"M","currency":"USD","inputPerM":9,"outputPerM":9}]}"#;
        let got = parse_user_file(messy);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].input_per_m, 1.0);
    }
}
