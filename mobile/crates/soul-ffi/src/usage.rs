//! 用量与价格（FFI 17，UI-CONTRACT §1.17 D）：`usageOverview`、`requestEvents`、`pricing`、`setPricing`、`spendSummary`。
//!
//! - 记账：每一次实际发出的模型请求记一行（成功、失败、半路取消都记；重试按实际发出的次数记；检查点填写也记），
//!   存储和汇总在 soul-core 的 `usage`。会话、回合、发起方由开回合的地方（`turns.rs` 的用户 / 续跑回合、
//!   `p4.rs` 的 S8 自主回合、`harness.rs` 的手动换气）用任务局部变量（[`scope`]）带到后端，不用改 soul-core 的
//!   `LlmBackend` 接口；没有这份上下文的调用（测试连接、宪章闸的判官）不在回合里，不记。
//! - 一行只有时间、会话、回合、发起方、供应商、模型、各项 token、耗时、成败、错误码：不记提示词和回复正文、
//!   不记 key、不记地址，错误也只记错误码，不记报错原文。
//! - 价目：内置表在 soul-llm 的 `pricing`（照电脑端，目前是空表）；用户自定义的整表存 `config/pricing.json`。
//!   花费按**当前**价目现算，不落盘。
//! - 读盘一律放阻塞线程。

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, NaiveDate};
use soul_core::paths::Paths;
use soul_core::usage::{Cost, GroupBy, RecentQuery, RequestRecord, Totals, UsageLog};
use soul_llm::body::ChatRequest;
use soul_llm::pricing::{self, Price, Source};
use soul_llm::sse::Delta;
use soul_llm::{CallOpts, ChatResult, LlmError};
use tokio_util::sync::CancellationToken;

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::providers::Llm;
use crate::types::TurnOrigin;

/// 用户自定义价目的文件名（在 `config/` 下）。
pub const PRICING_FILE: &str = "pricing.json";
/// `requestEvents` 一次最多多少条。
pub const EVENTS_MAX: u32 = 500;

// —— 记账 ——

/// 一次模型请求是替谁发的：会话、回合、发起方，以及记到哪里。
#[derive(Debug, Clone)]
pub(crate) struct RequestCtx {
    log: UsageLog,
    session_id: String,
    turn_id: String,
    origin: TurnOrigin,
}

tokio::task_local! {
    static REQUEST_CTX: RequestCtx;
}

impl RequestCtx {
    pub(crate) fn new(inner: &Inner, session_id: &str, turn_id: &str, origin: TurnOrigin) -> Self {
        Self {
            log: UsageLog::new(&inner.paths, inner.whole_read_only.is_some()),
            session_id: session_id.to_string(),
            turn_id: turn_id.to_string(),
            origin,
        }
    }

    /// S8 自主回合：没有 TurnCore，现编一个回合 id，同一次 S8 里的几次请求共用。
    pub(crate) fn autonomy(inner: &Inner, session_id: &str) -> Self {
        let n = inner.turn_counter.fetch_add(1, Ordering::Relaxed);
        let id = soul_core::session::frame::new_session_id();
        let hex: String = id.chars().skip(2).take(8).collect();
        Self::new(inner, session_id, &format!("t_auto_{hex}_{n}"), TurnOrigin::Autonomy)
    }
}

/// 在这份上下文里跑 `f`：`f` 里（同一个任务里）经后端发出的模型请求都记在它名下。
pub(crate) fn scope<F: Future>(ctx: RequestCtx, f: F) -> impl Future<Output = F::Output> {
    REQUEST_CTX.scope(ctx, f)
}

fn current() -> Option<RequestCtx> {
    REQUEST_CTX.try_with(Clone::clone).ok()
}

fn origin_code(o: TurnOrigin) -> &'static str {
    match o {
        TurnOrigin::User => "user",
        TurnOrigin::Resume => "resume",
        TurnOrigin::Autonomy => "autonomy",
    }
}

fn origin_of(code: &str) -> TurnOrigin {
    match code {
        "resume" => TurnOrigin::Resume,
        "autonomy" => TurnOrigin::Autonomy,
        _ => TurnOrigin::User,
    }
}

/// 发出前就失败（没配好、协议没实现、key 解不开）：请求根本没到服务商，不算一次请求（电脑端 `store.mjs` 的 preflight）。
fn preflight(e: &LlmError) -> bool {
    matches!(e, LlmError::NotConfigured(_) | LlmError::UnknownProtocol(_) | LlmError::ProtocolNotImplemented(_) | LlmError::KeyUnavailable(_))
}

/// 错误码，和回合报给界面的一致（`backend::map_failure`）。只记码，不记报错原文。
fn error_code(e: &LlmError) -> String {
    match e {
        LlmError::Cancelled => "CANCELLED".into(),
        LlmError::Http { status, .. } => format!("HTTP_{status}"),
        LlmError::Decode(_) => "UNCONFIRMED".into(),
        e if e.unconfirmed() => "UNCONFIRMED".into(),
        e => e.code().into(),
    }
}

/// 这次请求实际用的供应商和模型：按调用覆盖项解析出的档案；解析不了就退回全局设置。只取 id 和模型名，不取地址和 key。
fn target(llm: &Llm, opts: &CallOpts) -> (String, String) {
    match llm.client.resolve_profile(opts) {
        Ok(p) => (p.id, p.model),
        Err(_) => {
            let s = llm.client.settings();
            (opts.provider.clone().unwrap_or(s.provider), opts.model.clone().or(s.model).unwrap_or_default())
        }
    }
}

/// 一次实际发出的请求：开始时记下时刻、供应商和模型，结束时落一行。
/// 请求的 future 半路被丢掉（回合取消、过程熔断掐断这次请求）时由 Drop 补记一行 `CANCELLED`。
struct Attempt {
    ctx: Option<RequestCtx>,
    t: String,
    started: Instant,
    provider: String,
    model: String,
}

impl Attempt {
    fn start(ctx: Option<RequestCtx>, llm: &Llm, opts: &CallOpts) -> Self {
        let (provider, model) = if ctx.is_some() { target(llm, opts) } else { Default::default() };
        Self { ctx, t: soul_core::clock::now_local_iso(), started: Instant::now(), provider, model }
    }

    fn record(&self, ctx: &RequestCtx, usage: Option<&soul_llm::usage::Usage>, error_code: Option<String>) -> RequestRecord {
        let u = usage.cloned().unwrap_or_default();
        RequestRecord {
            t: self.t.clone(),
            session_id: ctx.session_id.clone(),
            turn_id: ctx.turn_id.clone(),
            origin: origin_code(ctx.origin).into(),
            provider: self.provider.clone(),
            model: self.model.clone(),
            prompt_tokens: u.input_tokens.unwrap_or(0),
            completion_tokens: u.output_tokens.unwrap_or(0),
            cached_tokens: u.cache_read_tokens,
            cache_write_tokens: u.cache_write_tokens,
            reasoning_tokens: u.reasoning_tokens.unwrap_or(0),
            latency_ms: self.started.elapsed().as_millis() as u64,
            ok: error_code.is_none(),
            error_code,
        }
    }

    fn finish(mut self, r: &Result<ChatResult, LlmError>) {
        let Some(ctx) = self.ctx.take() else { return };
        let rec = match r {
            Ok(c) => self.record(&ctx, c.usage.as_ref(), None),
            Err(e) if preflight(e) => return,
            Err(e) => self.record(&ctx, None, Some(error_code(e))),
        };
        write(&ctx, &rec);
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        if let Some(ctx) = self.ctx.take() {
            let rec = self.record(&ctx, None, Some("CANCELLED".into()));
            write(&ctx, &rec);
        }
    }
}

/// 记账失败只记日志，绝不影响回合。
fn write(ctx: &RequestCtx, rec: &RequestRecord) {
    if let Err(e) = ctx.log.append(rec) {
        log::warn!("用量记录没写进去（不影响回合）：{e}");
    }
}

/// 发一次请求（不重试），并记一行。检查点填写用。
pub(crate) async fn chat_logged(
    llm: &Llm,
    req: &ChatRequest,
    opts: &CallOpts,
    on_delta: &mut (dyn FnMut(Delta) + Send),
    cancel: &CancellationToken,
) -> Result<ChatResult, LlmError> {
    let attempt = Attempt::start(current(), llm, opts);
    let r = llm.client.chat(req, opts, on_delta, cancel).await;
    attempt.finish(&r);
    r
}

/// 带退避的重试，每一次实际发出的请求各记一行。重试策略和 soul-llm 的 `LlmClient::chat_retry` 逐行一致
/// （`tries` 次以内只重试发出前的网络失败、429 和 5xx；最后一次失败后不再白等一轮退避），改那边时这里要跟着改。
pub(crate) async fn chat_retry_logged(
    llm: &Llm,
    req: &ChatRequest,
    opts: &CallOpts,
    on_delta: &mut (dyn FnMut(Delta) + Send),
    cancel: &CancellationToken,
    tries: u32,
) -> Result<ChatResult, LlmError> {
    let tries = tries.max(1);
    let mut last = None;
    for i in 0..tries {
        match chat_logged(llm, req, opts, on_delta, cancel).await {
            Ok(r) => return Ok(r),
            Err(e) => {
                let stop = cancel.is_cancelled() || !e.retryable() || i + 1 >= tries;
                last = Some(e);
                if stop {
                    break;
                }
                let backoff = Duration::from_millis(400 * 2u64.pow(i));
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = tokio::time::sleep(backoff) => {}
                }
            }
        }
    }
    Err(last.unwrap_or(LlmError::Cancelled))
}

// —— 界面上的类型 ——

/// 汇总按什么分组。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum UsageGroup {
    #[default]
    Day,
    Model,
    Provider,
    Session,
    Origin,
}

/// 汇总的范围。`since` / `until` 是本地日期 `YYYY-MM-DD`，闭区间，不填表示不限。
/// UniFFI 0.33 的记录字段不能给枚举写默认值（Kotlin 绑定会生成不合法的代码），`groupBy` 必填；
/// Rust 这边的 `Default` 是按天。
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct UsageRange {
    #[uniffi(default = None)]
    pub since: Option<String>,
    #[uniffi(default = None)]
    pub until: Option<String>,
    pub group_by: UsageGroup,
}

/// 一组请求的合计。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UsageTotals {
    pub requests: u64,
    /// 失败的请求数（含半路取消）。
    pub failures: u64,
    /// 含缓存的有效输入。
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// 缓存命中。
    pub cached_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    /// 花费：有价目的请求的合计，没价目的不进来（数目见 `UsageOverview.unpricedRequests`）。
    /// 混了币种、或者有用量的请求全都没有价目时为 null；一条有用量的都没有为 0。
    pub cost: Option<f64>,
}

/// 一组。键和显示名的写法见 `Labels`：按天是 `YYYY-MM-DD`；按模型键是 `<provider>/<model>`、显示名是模型名；
/// 按供应商键是 id、显示名是供应商显示名；按会话键是会话 id、显示名是标题（没有就用 id 前 8 位）；
/// 按发起方键是 `user` / `resume` / `autonomy`、显示名是「对话 / 续跑 / 自主」。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UsageRow {
    pub key: String,
    pub label: String,
    pub totals: UsageTotals,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UsageOverview {
    pub totals: UsageTotals,
    /// 按天的从早到晚；其余按请求数从多到少。
    pub rows: Vec<UsageRow>,
    /// 有价请求都是同一币种时给出（`CNY` / `USD`）；混了币种或没有价目时为 null。
    pub currency: Option<String>,
    /// 有用量但没有价目的请求数。
    pub unpriced_requests: u64,
}

/// 最近请求明细的查询条件。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RequestQuery {
    /// 1..=500。
    #[uniffi(default = 100)]
    pub limit: u32,
    #[uniffi(default = None)]
    pub session_id: Option<String>,
    #[uniffi(default = false)]
    pub failed_only: bool,
    /// 只要严格早于这个时刻的（ISO 8601，带时区偏移）：翻页时传上一页最后一条的 `t`。
    #[uniffi(default = None)]
    pub before: Option<String>,
}

impl Default for RequestQuery {
    fn default() -> Self {
        Self { limit: 100, session_id: None, failed_only: false, before: None }
    }
}

/// 一次模型请求。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RequestEvent {
    /// 请求发出的时刻，本地 ISO 时间带偏移。
    pub t: String,
    pub session_id: String,
    /// 不属于任何回合的请求（手动换气的模型填写）为空。
    pub turn_id: String,
    pub origin: TurnOrigin,
    pub provider: String,
    pub model: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    pub latency_ms: u64,
    pub ok: bool,
    /// 失败时的错误码，同回合的错误码：`HTTP_429`、`UNCONFIRMED`、`CANCELLED`……
    pub error_code: Option<String>,
    /// 按当前价目算的花费（这条价目的币种）；没有价目或没有用量时为 null。
    pub cost: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PriceSource {
    Preset,
    User,
}

/// 一条价目，单价都是每百万 token。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ModelPrice {
    pub provider: String,
    /// 末尾可以带 `*` 表示前缀匹配。
    pub model: String,
    /// `CNY` / `USD`。
    pub currency: String,
    pub input_per_m: f64,
    pub output_per_m: f64,
    /// 缓存命中的单价；不填按 `inputPerM`。
    #[uniffi(default = None)]
    pub cached_input_per_m: Option<f64>,
    /// 缓存写入的单价；不填按 `inputPerM`。
    #[uniffi(default = None)]
    pub cache_write_per_m: Option<f64>,
    /// `setPricing` 时忽略。
    pub source: PriceSource,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SpendSummary {
    pub today: UsageTotals,
    /// 本月 1 号到今天。
    pub month: UsageTotals,
    /// 本月有价请求都是同一币种时给出；否则为 null。
    pub currency: Option<String>,
}

// —— 换算 ——

fn totals_view(t: &Totals) -> UsageTotals {
    UsageTotals {
        requests: t.requests,
        failures: t.failures,
        prompt_tokens: t.prompt_tokens,
        completion_tokens: t.completion_tokens,
        cached_tokens: t.cached_tokens,
        cache_write_tokens: t.cache_write_tokens,
        reasoning_tokens: t.reasoning_tokens,
        cost: t.cost(),
    }
}

fn event_view(r: RequestRecord, cost: Option<Cost>) -> RequestEvent {
    RequestEvent {
        origin: origin_of(&r.origin),
        t: r.t,
        session_id: r.session_id,
        turn_id: r.turn_id,
        provider: r.provider,
        model: r.model,
        prompt_tokens: r.prompt_tokens,
        completion_tokens: r.completion_tokens,
        cached_tokens: r.cached_tokens,
        cache_write_tokens: r.cache_write_tokens,
        reasoning_tokens: r.reasoning_tokens,
        latency_ms: r.latency_ms,
        ok: r.ok,
        error_code: r.error_code,
        cost: cost.map(|c| c.amount),
    }
}

fn price_view(p: Price, s: Source) -> ModelPrice {
    ModelPrice {
        provider: p.provider,
        model: p.model,
        currency: p.currency,
        input_per_m: p.input_per_m,
        output_per_m: p.output_per_m,
        cached_input_per_m: p.cached_input_per_m,
        cache_write_per_m: p.cache_write_per_m,
        source: match s {
            Source::Preset => PriceSource::Preset,
            Source::User => PriceSource::User,
        },
    }
}

fn price_of(m: ModelPrice) -> Price {
    Price {
        provider: m.provider,
        model: m.model,
        currency: m.currency,
        input_per_m: m.input_per_m,
        output_per_m: m.output_per_m,
        cached_input_per_m: m.cached_input_per_m,
        cache_write_per_m: m.cache_write_per_m,
    }
}

fn group_of(g: UsageGroup) -> GroupBy {
    match g {
        UsageGroup::Day => GroupBy::Day,
        UsageGroup::Model => GroupBy::Model,
        UsageGroup::Provider => GroupBy::Provider,
        UsageGroup::Session => GroupBy::Session,
        UsageGroup::Origin => GroupBy::Origin,
    }
}

fn usage_log(inner: &Inner) -> UsageLog {
    UsageLog::new(&inner.paths, inner.whole_read_only.is_some())
}

/// 用户自定义的价目；文件不存在或坏了给空表（坏行跳过）。
fn user_prices(paths: &Paths) -> Vec<Price> {
    fs::read(paths.config().join(PRICING_FILE)).map(|b| pricing::parse_user_file(&b)).unwrap_or_default()
}

/// 当前生效的价目，同一次查询里按 provider + model 缓存查价结果。
struct PriceBook {
    table: Vec<(Price, Source)>,
    memo: HashMap<(String, String), Option<Price>>,
}

impl PriceBook {
    fn load(paths: &Paths) -> Self {
        Self { table: pricing::merged(&user_prices(paths), &pricing::presets()), memo: HashMap::new() }
    }

    /// 一条有用量的记录的花费；没有价目为 None。
    fn cost(&mut self, r: &RequestRecord) -> Option<Cost> {
        let Self { table, memo } = self;
        let p = memo.entry((r.provider.clone(), r.model.clone())).or_insert_with(|| pricing::lookup(table, &r.provider, &r.model).cloned());
        p.as_ref().map(|p| Cost {
            amount: pricing::cost(p, r.prompt_tokens, r.completion_tokens, r.cached_tokens, r.cache_write_tokens),
            currency: p.currency.clone(),
        })
    }

    /// 没有用量的记录不查价（花费是「没有」，不是「不知道」）。
    fn cost_if_used(&mut self, r: &RequestRecord) -> Option<Cost> {
        if r.has_usage() { self.cost(r) } else { None }
    }
}

/// 分组的显示名：
/// - `Day`：键和显示名都是 `YYYY-MM-DD`；
/// - `Model`：键是 `<provider>/<model>`，显示名是模型名（按第一个 `/` 拆，模型名里可能还有 `/`）；
/// - `Provider`：键是供应商 id，显示名是供应商显示名（找不到就用 id）；
/// - `Session`：键是会话 id，显示名是会话标题；没有标题（含已删除的会话）用 id 前 8 位；
/// - `Origin`：键是发起方代码，显示名是「对话 / 续跑 / 自主」。
struct Labels {
    by: GroupBy,
    names: HashMap<String, String>,
}

impl Labels {
    fn new(inner: &Inner, by: GroupBy) -> Self {
        let names = match by {
            GroupBy::Provider => inner.llm.providers().into_iter().map(|p| (p.id, p.name)).collect(),
            GroupBy::Session => inner
                .sessions
                .list()
                .unwrap_or_default()
                .into_iter()
                .chain(inner.archive.list().unwrap_or_default())
                .filter_map(|m| Some((m.id, m.title.filter(|t| !t.trim().is_empty())?)))
                .collect(),
            _ => HashMap::new(),
        };
        Self { by, names }
    }

    fn label(&self, key: &str) -> String {
        match self.by {
            GroupBy::Day => key.to_string(),
            GroupBy::Model => key.split_once('/').map(|(_, m)| m).unwrap_or(key).to_string(),
            GroupBy::Provider => self.names.get(key).cloned().unwrap_or_else(|| key.to_string()),
            GroupBy::Session => self.names.get(key).cloned().unwrap_or_else(|| key.chars().take(8).collect()),
            GroupBy::Origin => match key {
                "resume" => "续跑",
                "autonomy" => "自主",
                _ => "对话",
            }
            .into(),
        }
    }
}

fn parse_day(v: Option<&str>, field: &str) -> Result<Option<NaiveDate>, SoulError> {
    match v.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .map(Some)
            .map_err(|_| SoulError::invalid("INVALID_INPUT", field, format!("{field} 要写成本地日期 YYYY-MM-DD"))),
    }
}

fn overview(inner: &Inner, since: Option<NaiveDate>, until: Option<NaiveDate>, by: GroupBy) -> UsageOverview {
    let records = usage_log(inner).read_range(since, until);
    let mut book = PriceBook::load(&inner.paths);
    let (totals, groups) = soul_core::usage::summarize(&records, by, |r| book.cost(r));
    let labels = Labels::new(inner, by);
    UsageOverview {
        currency: totals.currency().map(str::to_string),
        unpriced_requests: totals.unpriced,
        rows: groups.into_iter().map(|g| UsageRow { label: labels.label(&g.key), key: g.key, totals: totals_view(&g.totals) }).collect(),
        totals: totals_view(&totals),
    }
}

fn spend(inner: &Inner, today: NaiveDate) -> SpendSummary {
    let first = today.with_day(1).unwrap_or(today);
    let mut book = PriceBook::load(&inner.paths);
    let (mut day, mut month) = (Totals::default(), Totals::default());
    for r in usage_log(inner).read_range(Some(first), Some(today)) {
        let c = book.cost_if_used(&r);
        month.add(&r, c.as_ref());
        if r.day() == Some(today) {
            day.add(&r, c.as_ref());
        }
    }
    SpendSummary { today: totals_view(&day), month: totals_view(&month), currency: month.currency().map(str::to_string) }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 按天 / 模型 / 供应商 / 会话 / 发起方汇总。日期格式不对、`until` 早于 `since` 报 `Invalid`。
    pub async fn usage_overview(&self, range: UsageRange) -> Result<UsageOverview, SoulError> {
        self.inner.alive()?;
        let since = parse_day(range.since.as_deref(), "since")?;
        let until = parse_day(range.until.as_deref(), "until")?;
        if let (Some(a), Some(b)) = (since, until)
            && b < a
        {
            return Err(SoulError::invalid("INVALID_INPUT", "until", "结束日期不能早于开始日期"));
        }
        let by = group_of(range.group_by);
        let inner = self.inner.clone();
        let task = self.inner.rt().spawn_blocking(move || overview(&inner, since, until, by));
        task.await.map_err(|e| SoulError::internal(format!("用量汇总任务异常结束：{e}")))
    }

    /// 最近的请求明细，按时间倒序。`before` 格式不对报 `Invalid(field = before)`。
    pub async fn request_events(&self, query: RequestQuery) -> Result<Vec<RequestEvent>, SoulError> {
        self.inner.alive()?;
        let before = match query.before.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(s) => Some(DateTime::parse_from_rfc3339(s).map_err(|_| {
                SoulError::invalid("INVALID_INPUT", "before", "before 要写成带时区偏移的 ISO 时间，例如 2026-12-09T21:30:00+08:00")
            })?),
        };
        let q = RecentQuery {
            limit: query.limit.clamp(1, EVENTS_MAX) as usize,
            session_id: query.session_id.filter(|s| !s.trim().is_empty()),
            failed_only: query.failed_only,
            before,
        };
        let inner = self.inner.clone();
        let task = self.inner.rt().spawn_blocking(move || {
            let mut book = PriceBook::load(&inner.paths);
            usage_log(&inner)
                .recent(&q)
                .into_iter()
                .map(|r| {
                    let c = book.cost_if_used(&r);
                    event_view(r, c)
                })
                .collect()
        });
        task.await.map_err(|e| SoulError::internal(format!("请求明细任务异常结束：{e}")))
    }

    /// 今天、本月的用量和花费。
    pub async fn spend_summary(&self) -> SpendSummary {
        let inner = self.inner.clone();
        let task = self.inner.rt().spawn_blocking(move || spend(&inner, chrono::Local::now().date_naive()));
        task.await.unwrap_or_else(|e| {
            log::warn!("花费汇总任务异常结束：{e}");
            let zero = totals_view(&Totals::default());
            SpendSummary { today: zero.clone(), month: zero, currency: None }
        })
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 内置价目加用户自定义的：用户的在前，被用户覆盖（同 provider + model）的内置项不再列出。
    pub fn pricing(&self) -> Vec<ModelPrice> {
        pricing::merged(&user_prices(&self.inner.paths), &pricing::presets()).into_iter().map(|(p, s)| price_view(p, s)).collect()
    }

    /// 整表替换用户自定义的价目（传空表就是清空；内置的删不掉，只能覆盖）。整体只读报 `ReadOnly`；
    /// 校验没过报 `Invalid(code = INVALID_INPUT)`，`field` 是 `prices[<下标>].<字段名>`（下标从 0 开始），
    /// 例如 `prices[2].inputPerM`；条数超过上限时是 `prices`。
    pub fn set_pricing(&self, prices: Vec<ModelPrice>) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let clean = pricing::validate(prices.into_iter().map(price_of).collect()).map_err(|e| {
            let field = if e.field == "prices" { "prices".to_string() } else { format!("prices[{}].{}", e.index, e.field) };
            SoulError::Invalid { code: "INVALID_INPUT".into(), field, detail: e.message }
        })?;
        let dir = self.inner.paths.config();
        fs::create_dir_all(&dir)?;
        soul_core::fsx::atomic_write(&dir.join(PRICING_FILE), &pricing::user_file_bytes(&clean))?;
        Ok(())
    }
}
