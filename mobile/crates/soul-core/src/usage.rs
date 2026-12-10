//! 模型请求用量落盘与汇总（FFI 17，UI-CONTRACT §1.17 D）：`hub/usage/requests-<年-月>.jsonl`，不记提示词和回复正文。
//!
//! 口径照电脑端 `src/powertools/store.mjs`、`aggregate.mjs`：
//! - 每一次实际发出的模型请求一行，成功、失败都记。一行只有时间、会话、回合、发起方、供应商、模型、各项 token、
//!   耗时、成败、错误码；**不记**提示词、回复正文、key、请求地址。花费不落盘，查询时按当前价目现算
//!   （改了价目，历史花费跟着变）。
//! - 按记录时间 `t` 的本地年月分文件，只追加：文件末尾不是换行（上次写到一半被杀）就先补一个换行再写，
//!   写坏的半行原样留着、读的时候跳过；不截断、不改写已有内容。
//! - 整体只读时一个字节都不写（连目录都不建）。
//! - 读：解析不了、缺字段、时间不合法、发起方不认识的行一律跳过，一行坏数据不拖垮整张统计。

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::paths::Paths;

/// 发起方（与回合的 origin 一一对应，落盘用小写）。
pub const ORIGINS: [&str; 3] = ["user", "resume", "autonomy"];

/// 一次模型请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestRecord {
    /// 请求发出的时刻：本地 ISO 时间，带时区偏移。
    pub t: String,
    pub session_id: String,
    /// 回合 id；不属于任何回合的请求（手动换气时的模型填写）为空。
    pub turn_id: String,
    /// [`ORIGINS`] 之一。
    pub origin: String,
    pub provider: String,
    pub model: String,
    /// 含缓存的有效输入。
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    /// 缓存命中。
    #[serde(default)]
    pub cached_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    #[serde(default)]
    pub latency_ms: u64,
    pub ok: bool,
    #[serde(default)]
    pub error_code: Option<String>,
}

impl RequestRecord {
    /// 记录时间；不合法返回 None。
    pub fn time(&self) -> Option<DateTime<FixedOffset>> {
        DateTime::parse_from_rfc3339(&self.t).ok()
    }

    /// 记录时的本地日期（按 `t` 自带的偏移，不按现在的时区重算）。
    pub fn day(&self) -> Option<NaiveDate> {
        self.time().map(|t| t.date_naive())
    }

    /// 有没有用量（任一项 token 不为 0）。没有用量的请求（多半是失败的）不计花费，也不算「没有价目」。
    pub fn has_usage(&self) -> bool {
        self.prompt_tokens + self.completion_tokens + self.cached_tokens + self.cache_write_tokens + self.reasoning_tokens > 0
    }

    fn valid(&self) -> bool {
        self.time().is_some() && ORIGINS.contains(&self.origin.as_str())
    }
}

/// `hub/usage/`。
pub fn usage_dir(paths: &Paths) -> PathBuf {
    paths.hub().join("usage")
}

/// 月份文件名：`requests-2026-12.jsonl`。
pub fn month_file_name(year: i32, month: u32) -> String {
    format!("requests-{year:04}-{month:02}.jsonl")
}

fn parse_month_file(name: &str) -> Option<(i32, u32)> {
    let ym = name.strip_prefix("requests-")?.strip_suffix(".jsonl")?;
    let (y, m) = ym.split_once('-')?;
    if y.len() != 4 || m.len() != 2 {
        return None;
    }
    let (y, m) = (y.parse::<i32>().ok()?, m.parse::<u32>().ok()?);
    (1..=12).contains(&m).then_some((y, m))
}

fn day_key(d: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

/// 同一进程里的追加串行（几个回合可能同时记账）。
static APPEND: Mutex<()> = Mutex::new(());

/// 用量记录的读写。整体只读打开的引擎给 `read_only = true`：只读不写。
#[derive(Debug, Clone)]
pub struct UsageLog {
    dir: PathBuf,
    read_only: bool,
}

/// 最近请求明细的查询条件。
#[derive(Debug, Clone, Default)]
pub struct RecentQuery {
    pub limit: usize,
    pub session_id: Option<String>,
    pub failed_only: bool,
    /// 只要严格早于这个时刻的。
    pub before: Option<DateTime<FixedOffset>>,
}

impl UsageLog {
    pub fn new(paths: &Paths, read_only: bool) -> Self {
        Self { dir: usage_dir(paths), read_only }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 追加一行。整体只读时什么都不做，返回 `Ok(false)`；写了返回 `Ok(true)`。
    pub fn append(&self, rec: &RequestRecord) -> io::Result<bool> {
        if self.read_only {
            return Ok(false);
        }
        let t = rec.time().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "用量记录的时间不合法"))?;
        // serde_json 的紧凑输出不会有换行：一条记录就是一行
        let line = serde_json::to_string(rec).map_err(io::Error::other)?;
        let _g = APPEND.lock().unwrap_or_else(|p| p.into_inner());
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(month_file_name(t.year(), t.month()));
        let mut f = OpenOptions::new().create(true).read(true).append(true).open(&path)?;
        let len = f.metadata()?.len();
        let mut buf = Vec::with_capacity(line.len() + 2);
        if len > 0 {
            let mut last = [0u8; 1];
            f.seek(SeekFrom::Start(len - 1))?;
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                // 上次写到一半被杀：先补个换行，把半行和这一行隔开（半行读的时候跳过）
                buf.push(b'\n');
            }
        }
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        f.write_all(&buf)?;
        Ok(true)
    }

    /// 现有的月份文件（年, 月），从旧到新。目录不存在就是空的。
    pub fn months(&self) -> Vec<(i32, u32)> {
        let mut out: Vec<(i32, u32)> = fs::read_dir(&self.dir)
            .map(|rd| rd.flatten().filter_map(|e| parse_month_file(&e.file_name().to_string_lossy())).collect())
            .unwrap_or_default();
        out.sort_unstable();
        out
    }

    /// 一个月的全部有效记录（文件顺序）；坏行跳过，文件不存在给空。
    pub fn read_month(&self, year: i32, month: u32) -> Vec<RequestRecord> {
        let Ok(f) = fs::File::open(self.dir.join(month_file_name(year, month))) else { return Vec::new() };
        let mut r = BufReader::new(f);
        let mut out = Vec::new();
        let mut line = Vec::new();
        loop {
            line.clear();
            match r.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let s = line.trim_ascii();
            if s.is_empty() {
                continue;
            }
            if let Ok(rec) = serde_json::from_slice::<RequestRecord>(s)
                && rec.valid()
            {
                out.push(rec);
            }
        }
        out
    }

    /// [`since`, `until`]（本地日期，闭区间；None 表示不限）里的记录，从旧月份到新月份、文件顺序。
    pub fn read_range(&self, since: Option<NaiveDate>, until: Option<NaiveDate>) -> Vec<RequestRecord> {
        let ym = |d: NaiveDate| (d.year(), d.month());
        let mut out = Vec::new();
        for (y, m) in self.months() {
            if since.is_some_and(|s| (y, m) < ym(s)) || until.is_some_and(|u| (y, m) > ym(u)) {
                continue;
            }
            out.extend(self.read_month(y, m).into_iter().filter(|r| {
                let d = r.day();
                since.is_none_or(|s| d.is_some_and(|d| d >= s)) && until.is_none_or(|u| d.is_some_and(|d| d <= u))
            }));
        }
        out
    }

    /// 最近的请求明细，按时间倒序（同一时刻的，文件里靠后的在前），最多 `limit` 条。
    /// 从最新的月份往前读，够数了就不再读更早的月份。
    pub fn recent(&self, q: &RecentQuery) -> Vec<RequestRecord> {
        let keep = |r: &RequestRecord| {
            (!q.failed_only || !r.ok)
                && q.session_id.as_deref().is_none_or(|s| r.session_id == s)
                && q.before.is_none_or(|b| r.time().is_some_and(|t| t < b))
        };
        let mut out: Vec<RequestRecord> = Vec::new();
        for (y, m) in self.months().into_iter().rev() {
            let mut recs: Vec<RequestRecord> = self.read_month(y, m).into_iter().filter(&keep).collect();
            recs.reverse();
            out.extend(recs);
            if out.len() >= q.limit {
                break;
            }
        }
        // 稳定排序：同一时刻保持上面「文件里靠后的在前」
        out.sort_by_cached_key(|r| std::cmp::Reverse(r.time()));
        out.truncate(q.limit);
        out
    }
}

// —— 汇总 ——

/// 按什么分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupBy {
    Day,
    Model,
    Provider,
    Session,
    Origin,
}

/// 一条记录按当前价目算出来的花费。
#[derive(Debug, Clone, PartialEq)]
pub struct Cost {
    pub amount: f64,
    pub currency: String,
}

/// 一组记录的合计。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Totals {
    pub requests: u64,
    pub failures: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    /// 有用量、有价目的请求数。
    pub priced: u64,
    /// 有用量、没有价目的请求数。
    pub unpriced: u64,
    amount: f64,
    currency: Option<String>,
    mixed: bool,
}

/// 保留 6 位小数（电脑端同样的取整）。
pub fn round6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

impl Totals {
    /// 记一条。`cost` 只看有用量的记录：`Some` 是有价目，`None` 是没有价目。
    pub fn add(&mut self, r: &RequestRecord, cost: Option<&Cost>) {
        self.requests += 1;
        if !r.ok {
            self.failures += 1;
        }
        self.prompt_tokens += r.prompt_tokens;
        self.completion_tokens += r.completion_tokens;
        self.cached_tokens += r.cached_tokens;
        self.cache_write_tokens += r.cache_write_tokens;
        self.reasoning_tokens += r.reasoning_tokens;
        if !r.has_usage() {
            return;
        }
        match cost {
            None => self.unpriced += 1,
            Some(c) => {
                self.priced += 1;
                self.amount += c.amount;
                match &self.currency {
                    None => self.currency = Some(c.currency.clone()),
                    Some(cur) if *cur != c.currency => self.mixed = true,
                    Some(_) => {}
                }
            }
        }
    }

    /// 花费（电脑端 `aggregate.mjs` 的口径）：
    /// - 混了币种没法相加，为 None；
    /// - 有有价请求就给它们的合计（没价目的不进花费，数目看 [`Totals::unpriced`]）；
    /// - 有用量的请求全都没有价目，为 None（「不知道」不是 0）；
    /// - 一条有用量的都没有，为 0。
    pub fn cost(&self) -> Option<f64> {
        if self.mixed {
            return None;
        }
        if self.priced > 0 {
            return Some(round6(self.amount));
        }
        if self.unpriced > 0 { None } else { Some(0.0) }
    }

    /// 有价请求都是同一币种时给出这个币种；混了币种或者没有有价请求为 None。
    pub fn currency(&self) -> Option<&str> {
        if self.mixed { None } else { self.currency.as_deref() }
    }
}

/// 一组。
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub key: String,
    pub totals: Totals,
}

/// 分组的键。按模型分时是 `<provider>/<model>`（供应商 id 里没有 `/`，按第一个 `/` 拆得回来；模型名里可能有 `/`），
/// 同名模型在不同供应商下分开算。
fn group_key(r: &RequestRecord, by: GroupBy) -> String {
    match by {
        GroupBy::Day => r.day().map(day_key).unwrap_or_default(),
        GroupBy::Model => format!("{}/{}", r.provider, r.model),
        GroupBy::Provider => r.provider.clone(),
        GroupBy::Session => r.session_id.clone(),
        GroupBy::Origin => r.origin.clone(),
    }
}

/// 汇总：总计 + 按 `by` 分组（键见 `group_key`）。`cost` 只对有用量的记录调用，返回 None 表示没有价目。
/// 分组顺序：按天的从早到晚；其余按请求数从多到少，一样多按键排。
pub fn summarize(records: &[RequestRecord], by: GroupBy, mut cost: impl FnMut(&RequestRecord) -> Option<Cost>) -> (Totals, Vec<Group>) {
    let mut total = Totals::default();
    let mut groups: HashMap<String, Totals> = HashMap::new();
    for r in records {
        let c = if r.has_usage() { cost(r) } else { None };
        total.add(r, c.as_ref());
        groups.entry(group_key(r, by)).or_default().add(r, c.as_ref());
    }
    let mut rows: Vec<Group> = groups.into_iter().map(|(key, totals)| Group { key, totals }).collect();
    match by {
        GroupBy::Day => rows.sort_by(|a, b| a.key.cmp(&b.key)),
        _ => rows.sort_by(|a, b| b.totals.requests.cmp(&a.totals.requests).then_with(|| a.key.cmp(&b.key))),
    }
    (total, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(t: &str, session: &str, model: &str, ok: bool, prompt: u64) -> RequestRecord {
        RequestRecord {
            t: t.into(),
            session_id: session.into(),
            turn_id: "t_1".into(),
            origin: "user".into(),
            provider: "p".into(),
            model: model.into(),
            prompt_tokens: prompt,
            completion_tokens: if ok { 10 } else { 0 },
            cached_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            latency_ms: 5,
            ok,
            error_code: (!ok).then(|| "HTTP_500".into()),
        }
    }

    fn log() -> (tempfile::TempDir, Paths, UsageLog) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        let log = UsageLog::new(&paths, false);
        (dir, paths, log)
    }

    /// 按 `t` 的年月分文件；字段齐全、驼峰命名；一条一行。
    #[test]
    fn append_by_month_one_line_each() {
        let (_d, _p, log) = log();
        assert!(log.append(&rec("2026-11-30T23:59:59.000+08:00", "s_a", "m1", true, 100)).unwrap());
        assert!(log.append(&rec("2026-12-01T00:00:01.000+08:00", "s_a", "m1", false, 0)).unwrap());
        assert!(log.append(&rec("2026-12-02T08:00:00.000+08:00", "s_b", "m2", true, 7)).unwrap());
        assert_eq!(log.months(), vec![(2026, 11), (2026, 12)]);
        let dec = fs::read_to_string(log.dir().join("requests-2026-12.jsonl")).unwrap();
        assert_eq!(dec.lines().count(), 2);
        let v: serde_json::Value = serde_json::from_str(dec.lines().next().unwrap()).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        for k in [
            "t", "sessionId", "turnId", "origin", "provider", "model", "promptTokens", "completionTokens", "cachedTokens", "cacheWriteTokens",
            "reasoningTokens", "latencyMs", "ok", "errorCode",
        ] {
            assert!(keys.contains(&k), "少了 {k}：{keys:?}");
        }
        assert_eq!(keys.len(), 14, "只有这 14 个字段：{keys:?}");
        assert_eq!(v["errorCode"], "HTTP_500");
        assert!(log.append(&rec("不是时间", "s", "m", true, 1)).is_err(), "时间不合法不写");
    }

    /// 坏行跳过：解析不了、缺字段、时间不对、发起方不认识、写了一半的末行；之后的追加不受影响。
    #[test]
    fn bad_lines_are_skipped() {
        let (_d, _p, log) = log();
        log.append(&rec("2026-12-01T10:00:00.000+08:00", "s_a", "m", true, 1)).unwrap();
        let path = log.dir().join("requests-2026-12.jsonl");
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"not json\n{\"t\":\"2026-12-01T10:00:00+08:00\"}\n").unwrap();
        let mut bad_origin = serde_json::to_value(rec("2026-12-01T10:00:00.000+08:00", "s", "m", true, 1)).unwrap();
        bad_origin["origin"] = "martian".into();
        let mut bad_time = bad_origin.clone();
        bad_time["origin"] = "user".into();
        bad_time["t"] = "昨天".into();
        f.write_all(format!("{bad_origin}\n{bad_time}\n\n{{\"t\":\"2026-12-01T1").as_bytes()).unwrap();
        drop(f);
        // 末尾是半行：追加时先补换行，半行留着
        log.append(&rec("2026-12-01T11:00:00.000+08:00", "s_b", "m", true, 2)).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("{\"t\":\"2026-12-01T1\n{"), "半行原样留着，新行另起一行");
        let got = log.read_month(2026, 12);
        assert_eq!(got.iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(), ["s_a", "s_b"]);
    }

    /// 整体只读：一个字节都不写，连目录都不建。
    #[test]
    fn read_only_writes_nothing() {
        let (_d, paths, _) = log();
        let ro = UsageLog::new(&paths, true);
        assert!(!ro.append(&rec("2026-12-01T10:00:00.000+08:00", "s", "m", true, 1)).unwrap());
        assert!(!usage_dir(&paths).exists());
        assert!(ro.months().is_empty() && ro.read_range(None, None).is_empty());
    }

    /// 日期范围（闭区间）、跨月；最近明细倒序、按会话 / 只看失败 / before 过滤、limit。
    #[test]
    fn range_and_recent() {
        let (_d, _p, log) = log();
        for (t, s, ok) in [
            ("2026-11-30T09:00:00.000+08:00", "s_a", true),
            ("2026-12-01T09:00:00.000+08:00", "s_a", false),
            ("2026-12-01T10:00:00.000+08:00", "s_b", true),
            ("2026-12-03T09:00:00.000+08:00", "s_a", true),
        ] {
            log.append(&rec(t, s, "m", ok, 1)).unwrap();
        }
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(log.read_range(None, None).len(), 4);
        assert_eq!(log.read_range(Some(d("2026-12-01")), Some(d("2026-12-01"))).len(), 2, "闭区间");
        assert_eq!(log.read_range(Some(d("2026-11-30")), Some(d("2026-12-02"))).len(), 3, "跨月");
        assert_eq!(log.read_range(Some(d("2026-12-02")), None).len(), 1);
        let all = log.recent(&RecentQuery { limit: 10, ..Default::default() });
        assert_eq!(all.iter().map(|r| &r.t[..10]).collect::<Vec<_>>(), ["2026-12-03", "2026-12-01", "2026-12-01", "2026-11-30"]);
        assert_eq!(all[1].session_id, "s_b", "同一天里晚的在前");
        assert_eq!(log.recent(&RecentQuery { limit: 2, ..Default::default() }).len(), 2);
        let a = log.recent(&RecentQuery { limit: 10, session_id: Some("s_a".into()), ..Default::default() });
        assert_eq!(a.len(), 3);
        let failed = log.recent(&RecentQuery { limit: 10, failed_only: true, ..Default::default() });
        assert_eq!((failed.len(), failed[0].ok), (1, false));
        let before = DateTime::parse_from_rfc3339("2026-12-01T10:00:00+08:00").unwrap();
        let older = log.recent(&RecentQuery { limit: 10, before: Some(before), ..Default::default() });
        assert_eq!(older.len(), 2, "严格早于");
    }

    /// 按天 / 模型 / 会话 / 发起方汇总；花费：有价的合计、没价的计数、混币种为 None、没有用量为 0。
    #[test]
    fn summarize_groups_and_costs() {
        let mut rs = vec![
            rec("2026-12-01T09:00:00.000+08:00", "s_a", "cny-model", true, 1000),
            rec("2026-12-01T10:00:00.000+08:00", "s_b", "cny-model", true, 1000),
            rec("2026-12-02T09:00:00.000+08:00", "s_a", "usd-model", true, 1000),
            rec("2026-12-02T10:00:00.000+08:00", "s_a", "free-model", true, 1000),
            rec("2026-12-02T11:00:00.000+08:00", "s_a", "cny-model", false, 0),
        ];
        rs[3].origin = "autonomy".into();
        let price = |r: &RequestRecord| match r.model.as_str() {
            "cny-model" => Some(Cost { amount: 1.5, currency: "CNY".into() }),
            "usd-model" => Some(Cost { amount: 0.25, currency: "USD".into() }),
            _ => None,
        };
        let (total, days) = summarize(&rs, GroupBy::Day, price);
        assert_eq!((total.requests, total.failures, total.priced, total.unpriced), (5, 1, 3, 1));
        assert_eq!((total.cost(), total.currency()), (None, None), "混了币种");
        assert_eq!(days.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(), ["2026-12-01", "2026-12-02"]);
        assert_eq!((days[0].totals.cost(), days[0].totals.currency()), (Some(3.0), Some("CNY")));
        assert_eq!(days[1].totals.requests, 3);

        let (_, models) = summarize(&rs, GroupBy::Model, price);
        assert_eq!(models[0].key, "p/cny-model", "请求数多的在前；键是 <provider>/<model>");
        assert_eq!((models[0].totals.requests, models[0].totals.failures, models[0].totals.cost()), (3, 1, Some(3.0)));
        let free = models.iter().find(|g| g.key == "p/free-model").unwrap();
        assert_eq!((free.totals.cost(), free.totals.unpriced), (None, 1), "有用量但没价目：不知道");

        let (_, sessions) = summarize(&rs, GroupBy::Session, price);
        assert_eq!(sessions.iter().map(|g| (g.key.as_str(), g.totals.requests)).collect::<Vec<_>>(), [("s_a", 4), ("s_b", 1)]);
        let (_, origins) = summarize(&rs, GroupBy::Origin, price);
        assert_eq!(origins.iter().map(|g| (g.key.as_str(), g.totals.requests)).collect::<Vec<_>>(), [("user", 4), ("autonomy", 1)]);
        let (_, providers) = summarize(&rs, GroupBy::Provider, price);
        assert_eq!(providers.len(), 1);

        // 只有失败（没有用量）：花费 0，不算没价目
        let (only_failed, _) = summarize(&rs[4..], GroupBy::Day, |_| None);
        assert_eq!((only_failed.cost(), only_failed.unpriced), (Some(0.0), 0));
        assert_eq!(round6(0.1234567), 0.123457);
    }
}
