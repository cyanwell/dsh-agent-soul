//! 检索与门牌（FFI 17，UI-CONTRACT §1.17 A）：`echoSearch`、`searchSessions`、`echoOpen`。
//!
//! 薄桥：检索走 `soul_core::echo::ngram::search_opts`，回取走 `soul_core::echo::open::open_ptr`，
//! 这里只做参数校验、类型映射和命中的补充字段（会话标题、归档、时间、片段、来源）。
//!
//! - 只读：不写索引、不写会话，整体只读时照样能用。
//! - 检索是挂起方法，读盘放在引擎运行时的阻塞线程上，不占异步工作线程。
//! - 删除的会话一律搜不到（`search_opts` 按会话是否还在过滤）、打不开（`open_ptr` 报找不到）。
//! - `EchoQuery.mode` 没有默认值：UniFFI 0.33 的过程宏只能给数字、字符串、布尔、空列表、`None` 写默认值，
//!   枚举字段的默认值生成 Kotlin / Swift 绑定时会失败，所以界面构造查询时要显式给 `mode`（契约默认 `All`）。

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone};
use soul_core::echo::ngram::{self, Hit, SearchOpts, Surface};
use soul_core::echo::open::{OpenError, Opened, OpenedKind, open_ptr};
use soul_core::memsync::{self, MemsyncState};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;

/// 默认最多返回几条。
pub const ECHO_DEFAULT_LIMIT: u32 = 50;
/// 最多返回几条（超出按上限算）。
pub const ECHO_MAX_LIMIT: u32 = 200;
/// 命中片段最多多少字（含两头的省略号）。
pub const SNIPPET_MAX_CHARS: usize = 300;
/// 片段里命中位置之前留多少字。
const SNIPPET_LEAD: usize = 60;

// —— 类型 ——

/// 检索面。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum EchoSurface {
    /// 会话帧，门牌 `v4log:<会话>#seq=<n>`。
    Sessions,
    /// 账本，门牌 `墨:<行>`。
    Ledger,
    /// 书房（`soul/` 下的 .md），门牌 `file:soul/<路径>:<行>`。
    Docs,
}

impl From<EchoSurface> for Surface {
    fn from(s: EchoSurface) -> Self {
        match s {
            EchoSurface::Sessions => Surface::Sessions,
            EchoSurface::Ledger => Surface::Ledger,
            EchoSurface::Docs => Surface::Docs,
        }
    }
}

impl From<Surface> for EchoSurface {
    fn from(s: Surface) -> Self {
        match s {
            Surface::Sessions => EchoSurface::Sessions,
            Surface::Ledger => EchoSurface::Ledger,
            Surface::Docs => EchoSurface::Docs,
        }
    }
}

/// 多个词怎么算命中。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum SearchMode {
    /// 整串命中，或者每个词都命中。
    #[default]
    All,
    /// 部分命中也算（命中词的比例 ≥ 0.34），同电脑端的老口径。
    Any,
}

impl From<SearchMode> for ngram::SearchMode {
    fn from(m: SearchMode) -> Self {
        match m {
            SearchMode::All => ngram::SearchMode::All,
            SearchMode::Any => ngram::SearchMode::Any,
        }
    }
}

/// 检索条件。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EchoQuery {
    /// 查询串（大小写不敏感）。去掉首尾空白后不能为空。
    pub query: String,
    /// 只搜这些面；空表示全部。给了 `session_id` 时只搜那一个会话，这一项不起作用。
    #[uniffi(default = [])]
    pub surfaces: Vec<EchoSurface>,
    /// 只搜这个会话（活动区、归档区都行）。
    #[uniffi(default = None)]
    pub session_id: Option<String>,
    /// 契约默认 `All`（见模块文档：枚举字段写不了默认值）。
    pub mode: SearchMode,
    /// ISO 8601：带偏移或 `Z` 的 RFC 3339 按它的偏移换算成 UTC 毫秒比较；只写日期 `YYYY-MM-DD` 时按本地时区，
    /// `since` 取当天 0 点，`until` 取次日 0 点（不含）。书房没有时间，不受过滤。
    #[uniffi(default = None)]
    pub since: Option<String>,
    #[uniffi(default = None)]
    pub until: Option<String>,
    /// 只要这些帧类型或账本类型（如 `user`、`assistant`、`fact`）；空表示全部。
    #[uniffi(default = [])]
    pub kinds: Vec<String>,
    /// 1..=200，超出按边界算。
    #[uniffi(default = 50)]
    pub limit: u32,
    /// 也查还没进索引的最新几帧（只读，不更新索引）。
    #[uniffi(default = true)]
    pub fresh: bool,
    /// 每条命中带上白盒归因（FFI 19 §1.19 B）。
    #[uniffi(default = false)]
    pub explain: bool,
    /// 也要注入面：续接、继续执行、自主唤醒、系统注入块这类文字（FFI 20，K-08）。默认不要。
    #[uniffi(default = false)]
    pub include_injected: bool,
    /// 也要二手转录：跨会话群聊 / 私聊的合帧转录（FFI 20，K-08）。默认不要。
    #[uniffi(default = false)]
    pub include_transcripts: bool,
}

impl Default for EchoQuery {
    /// 契约的默认值（`query` 为空，调用方要填）。
    fn default() -> Self {
        Self {
            query: String::new(),
            surfaces: vec![],
            session_id: None,
            mode: SearchMode::All,
            since: None,
            until: None,
            kinds: vec![],
            limit: ECHO_DEFAULT_LIMIT,
            fresh: true,
            explain: false,
            include_injected: false,
            include_transcripts: false,
        }
    }
}

/// 一条命中。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EchoHit {
    pub ptr: String,
    pub surface: EchoSurface,
    /// 会话帧命中才有。
    pub session_id: Option<String>,
    pub session_title: Option<String>,
    pub seq: Option<u64>,
    /// 账本命中才有。
    pub row: Option<u64>,
    /// 帧类型、账本类型，书房为 `doc`。
    pub kind: String,
    /// 本地时区 ISO 8601（毫秒、带偏移）；书房为空。
    pub t: Option<String>,
    /// 命中处前后截出来的片段，不超过 300 字，换行压成空格。
    pub snippet: String,
    pub score: f64,
    /// 会话在归档区。
    pub archived: bool,
    /// 记忆同步进来的账本行：「来自 <电脑名>」。
    pub origin: Option<String>,
    /// 白盒归因（`EchoQuery.explain` 为 true 时才有；FFI 19）。
    #[uniffi(default = None)]
    pub explain: Option<EchoExplain>,
    /// 内容面（FFI 20，K-08）：`dialogue` / `injection` / `secondhand_transcript`。开了 `EchoQuery` 的两个开关以后据此打标签。
    #[uniffi(default = "dialogue")]
    pub content_class: String,
}

/// 一条命中的白盒归因（FFI 19 §1.19 B）。手机只有 n-gram 词面和时间加分两路，照实给。
/// 最终分：`EchoHit.score = lexical_score + temporal_boost`。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EchoExplain {
    /// `phrase`（整串命中，词面分记 1）/ `terms`（命中词数 ÷ 总词数）/ `symbol`（精确符号那一路给的分，K-16）。
    pub match_kind: String,
    pub matched_terms: u32,
    pub total_terms: u32,
    /// 命中了哪几个词（内核切的词）。
    pub matched_term_list: Vec<String>,
    pub lexical_score: f64,
    pub temporal_boost: f64,
    /// `in_window` / `outside_window` / `no_time`；查询没有时间意图时为 null。
    pub temporal_reason: Option<String>,
    /// 最终名次（从 1 数）。
    pub rank: u32,
    /// 恒有 `ngram`；查询有时间意图时多一个 `temporal`；查询里的精确符号命中了多一个 `symbol`（K-16）。
    pub channels: Vec<String>,
}

/// 查询里解析出的时间意图（FFI 19）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EchoTemporal {
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    /// `latest` / `earliest` / `chronological`。
    pub direction: Option<String>,
    pub phrases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EchoResult {
    /// 分数降序、时间升序。
    pub hits: Vec<EchoHit>,
    /// 索引里的检索单元总数（meta 里全部分片的 units 之和）。
    pub indexed_units: u64,
    /// 索引最后一次提交的时间（`hub/index/meta.json` 的修改时间）；还没建过索引为空。
    pub index_updated_at: Option<String>,
    /// 查询有时间意图时给出解析结果（FFI 19）。
    #[uniffi(default = None)]
    pub temporal: Option<EchoTemporal>,
    /// CRAG 裁决和原因（FFI 19 先占位，恒为 null，等弃权门控 K-13）。
    #[uniffi(default = None)]
    pub verdict: Option<String>,
    #[uniffi(default = None)]
    pub verdict_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EchoOpenKind {
    /// 会话帧（`v4log:`）。
    Frames,
    /// 账本行（`墨:`）。
    Ledger,
    /// 书房文件（`file:`）。
    File,
}

/// 回取结果里的一段：一帧、一行账本或一行文件。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EchoSegment {
    /// 这一段自己的门牌。
    pub ptr: String,
    /// 给人看的标签，如「#12 · user」「墨:34 · fact · <时间>」「第 34 行」。
    pub label: String,
    pub text: String,
    /// 是门牌本身指的那一段（不是前后文）。
    pub focus: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EchoOpened {
    /// 规范化后的门牌。
    pub ptr: String,
    pub kind: EchoOpenKind,
    /// 会话 id、账本行号或文件相对路径。
    pub source: String,
    /// 会话在归档区。
    pub archived: bool,
    pub segments: Vec<EchoSegment>,
    /// 有段落被截断（单段 12000 字、前后文 1500 字、合计 40000 字），或者范围超过 50 帧被截短。
    pub truncated: bool,
}

// —— 参数 ——

fn invalid(field: &str, detail: impl Into<String>) -> SoulError {
    SoulError::invalid("INVALID_INPUT", field, detail)
}

/// 本地时区的日期时间 → 毫秒。夏令时跳过的时刻按 UTC 算（只影响那一个小时）。
fn local_ms(nd: NaiveDateTime) -> i64 {
    Local.from_local_datetime(&nd).earliest().map(|d| d.timestamp_millis()).unwrap_or_else(|| nd.and_utc().timestamp_millis())
}

/// ISO 8601 → UTC 毫秒（检索按闭区间比较）：
/// - 带偏移或 `Z` 的 RFC 3339（如 `2026-12-02T10:22:33+08:00`）按它自己的偏移换算；
/// - 不带偏移的日期时间按本地时区（`chrono::Local`）；
/// - 只写日期 `YYYY-MM-DD`：`since` 取当天本地 0 点；`until` 取次日本地 0 点（不含），即那一刻减 1 毫秒。
fn parse_time(field: &str, s: Option<&str>, is_until: bool) -> Result<Option<u64>, SoulError> {
    let Some(s) = s.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    let bad = || invalid(field, format!("{field} 不是 ISO 8601 时间：{s}"));
    let ms = if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        d.timestamp_millis()
    } else if let Some(nd) = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"].iter().find_map(|f| NaiveDateTime::parse_from_str(s, f).ok()) {
        local_ms(nd)
    } else if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        if is_until {
            local_ms(d.succ_opt().ok_or_else(bad)?.and_time(chrono::NaiveTime::MIN)) - 1
        } else {
            local_ms(d.and_time(chrono::NaiveTime::MIN))
        }
    } else {
        return Err(bad());
    };
    Ok(Some(ms.max(0) as u64))
}

/// 校验过、整理好的检索条件（搬到阻塞线程上用）。
struct Plan {
    query: String,
    surfaces: Vec<Surface>,
    session: Option<String>,
    mode: ngram::SearchMode,
    since_ms: Option<u64>,
    until_ms: Option<u64>,
    kinds: Vec<String>,
    limit: usize,
    fresh: bool,
    explain: bool,
    include_injected: bool,
    include_transcripts: bool,
    /// 「现在」定在建计划的这一刻：检索和归因解析时间用同一个时刻。
    now_ms: i64,
}

impl Plan {
    fn new(q: EchoQuery) -> Result<Self, SoulError> {
        let query = q.query.trim().to_string();
        if query.is_empty() {
            return Err(invalid("query", "查询串是空的"));
        }
        Ok(Self {
            since_ms: parse_time("since", q.since.as_deref(), false)?,
            until_ms: parse_time("until", q.until.as_deref(), true)?,
            query,
            surfaces: q.surfaces.into_iter().map(Surface::from).collect(),
            session: q.session_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            mode: q.mode.into(),
            kinds: q.kinds.into_iter().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect(),
            limit: q.limit.clamp(1, ECHO_MAX_LIMIT) as usize,
            fresh: q.fresh,
            explain: q.explain,
            include_injected: q.include_injected,
            include_transcripts: q.include_transcripts,
            now_ms: soul_core::session::frame::now_ms() as i64,
        })
    }
}

// —— 命中的补充字段 ——

/// 毫秒 → 本地时区 ISO 8601（同 `soul_core::clock::now_local_iso` 的格式）；0（书房）为空。
fn local_iso(ms: u64) -> Option<String> {
    if ms == 0 {
        return None;
    }
    Local.timestamp_millis_opt(i64::try_from(ms).ok()?).single().map(|d| d.to_rfc3339_opts(SecondsFormat::Millis, false))
}

/// 命中位置（原文第几个字）：整串优先，其次最靠前的检索词。逐字小写后比较，再换算回原文的位置。
fn hit_pos(chars: &[char], query: &str, terms: &[String]) -> Option<usize> {
    let mut low = Vec::with_capacity(chars.len());
    let mut owner = Vec::with_capacity(chars.len());
    for (i, c) in chars.iter().enumerate() {
        for l in c.to_lowercase() {
            low.push(l);
            owner.push(i);
        }
    }
    let find = |needle: &str| -> Option<usize> {
        let n: Vec<char> = needle.chars().collect();
        if n.is_empty() || n.len() > low.len() {
            return None;
        }
        low.windows(n.len()).position(|w| w == n.as_slice()).map(|p| owner[p])
    };
    find(&query.to_lowercase()).or_else(|| terms.iter().filter_map(|t| find(t)).min())
}

/// 片段：短的整段给；长的以命中处为中心截 [`SNIPPET_MAX_CHARS`] 字，截掉的一头补「…」。换行压成空格。
fn snippet(text: &str, query: &str, terms: &[String]) -> String {
    let chars: Vec<char> = text.chars().map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }).collect();
    if chars.len() <= SNIPPET_MAX_CHARS {
        return chars.into_iter().collect();
    }
    let at = hit_pos(&chars, query, terms).unwrap_or(0);
    let body = SNIPPET_MAX_CHARS - 2; // 两头各留一个省略号的位置
    let end = (at.saturating_sub(SNIPPET_LEAD) + body).min(chars.len());
    let start = end.saturating_sub(body);
    let mut s = String::with_capacity(SNIPPET_MAX_CHARS * 3);
    if start > 0 {
        s.push('…');
    }
    s.extend(&chars[start..end]);
    if end < chars.len() {
        s.push('…');
    }
    s
}

/// `v4log:<sid>#seq=<n>` → (sid, n)。
fn parse_frame_ptr(ptr: &str) -> Option<(&str, u64)> {
    let (sid, seq) = ptr.strip_prefix("v4log:")?.split_once("#seq=")?;
    Some((sid, seq.parse().ok()?))
}

/// 会话标题和是否归档（一次检索里按会话缓存）。
fn session_info(inner: &Inner, sid: &str) -> (Option<String>, bool) {
    match crate::p5::store_for(inner, sid) {
        // 标题和会话列表同一个规则：显式标题优先，没有就用自动标题
        Some((store, archived)) => (store.title(sid).ok().flatten(), archived),
        None => (None, false),
    }
}

fn run_search(inner: &Inner, plan: &Plan) -> Result<EchoResult, SoulError> {
    if let Some(sid) = plan.session.as_deref()
        && crate::p5::store_for(inner, sid).is_none()
    {
        return Err(SoulError::NotFound { what: format!("会话 {sid}") });
    }
    let kinds: Vec<&str> = plan.kinds.iter().map(String::as_str).collect();
    let opts = SearchOpts {
        mode: plan.mode,
        surfaces: &plan.surfaces,
        session: plan.session.as_deref(),
        kinds: (!kinds.is_empty()).then_some(kinds.as_slice()),
        since_ms: plan.since_ms,
        until_ms: plan.until_ms,
        limit: plan.limit,
        fresh: plan.fresh,
        now_ms: Some(plan.now_ms),
        // K-08：注入面和二手转录默认不进检索（同电脑端）；FFI 20 起界面可以打开
        include_injected: plan.include_injected,
        include_transcripts: plan.include_transcripts,
    };
    let hits = ngram::search_opts(&inner.paths, &plan.query, &opts)?;
    let spec = soul_core::echo::temporal::extract(&plan.query, plan.now_ms, soul_core::echo::temporal::local_offset_ms());
    let temporal = spec.has_temporal.then(|| EchoTemporal {
        start_ms: spec.window.map(|w| w.start_ms),
        end_ms: spec.window.map(|w| w.end_ms),
        direction: spec.direction.map(|d| match d {
            soul_core::echo::temporal::Direction::Latest => "latest".to_string(),
            soul_core::echo::temporal::Direction::Earliest => "earliest".to_string(),
            soul_core::echo::temporal::Direction::Chronological => "chronological".to_string(),
        }),
        phrases: spec.phrases.clone(),
    });
    let explains = plan.explain.then(|| ngram::explain_hits(&plan.query, &hits, Some(plan.now_ms)));
    let gate_hits: Vec<ngram::Hit> = hits.iter().take(3).cloned().collect();
    let meta = ngram::load_meta(&inner.paths);
    let indexed_units = meta.sources.values().flat_map(|s| s.shards.iter()).map(|s| s.units).sum();
    let index_updated_at = std::fs::metadata(inner.paths.hub().join("index").join(ngram::META_FILE))
        .and_then(|m| m.modified())
        .ok()
        .map(|t| DateTime::<Local>::from(t).to_rfc3339_opts(SecondsFormat::Millis, false));
    let mut out = decorate(inner, plan, hits);
    if let Some(ex) = explains {
        let has_time = spec.has_temporal;
        for (i, (h, e)) in out.iter_mut().zip(ex).enumerate() {
            let mut channels = vec!["ngram".to_string()];
            if has_time {
                channels.push("temporal".into());
            }
            // K-16：查询里的精确符号命中了，多一路 symbol；词面分是符号那一路给的，matchKind 记 symbol
            if !e.symbols.is_empty() {
                channels.push("symbol".into());
            }
            h.explain = Some(EchoExplain {
                match_kind: if e.by_symbol { "symbol" } else if e.phrase { "phrase" } else { "terms" }.into(),
                matched_terms: e.matched_terms.len() as u32,
                total_terms: e.total_terms,
                matched_term_list: e.matched_terms,
                lexical_score: e.lexical,
                temporal_boost: e.temporal_boost,
                temporal_reason: e.temporal_reason.map(str::to_string),
                rank: i as u32 + 1,
                channels,
            });
        }
    }
    // CRAG 裁决（K-13）：界面检索照样给出全部命中，只附上裁决；模型用的检索工具在弃权时才不给结果
    let (verdict, verdict_reason) = if out.is_empty() {
        (None, None)
    } else {
        let g = ngram::gate(&plan.query, &gate_hits, Some(plan.now_ms));
        (Some(g.verdict.as_str().to_string()), g.reason)
    };
    Ok(EchoResult { hits: out, indexed_units, index_updated_at, temporal, verdict, verdict_reason })
}

/// 给命中补上会话标题、归档、时间、片段和来源。
fn decorate(inner: &Inner, plan: &Plan, hits: Vec<Hit>) -> Vec<EchoHit> {
    let terms = ngram::tokenize(&plan.query);
    let mut sessions: HashMap<String, (Option<String>, bool)> = HashMap::new();
    // 账本命中才拿账本锁；记忆同步状态（电脑名）有导入行才读，同 `ledger_page` 给 `LedgerEntryView.origin` 的做法
    let ledger = hits.iter().any(|h| h.ptr.starts_with("墨:")).then(|| inner.ledger());
    let mut sync: Option<MemsyncState> = None;
    let mut out = Vec::with_capacity(hits.len());
    for h in hits {
        let frame = parse_frame_ptr(&h.ptr).map(|(sid, n)| (sid.to_string(), n));
        let (session_title, archived) = match &frame {
            Some((sid, _)) => sessions.entry(sid.clone()).or_insert_with(|| session_info(inner, sid)).clone(),
            None => (None, false),
        };
        let row = h.ptr.strip_prefix("墨:").and_then(|n| n.parse::<u64>().ok());
        let origin = row.and_then(|k| {
            let l = ledger.as_deref()?;
            let id = l.sync_source(l.get(k).filter(|e| !e.is_local())?)?;
            let s = sync.get_or_insert_with(|| memsync::load_state(&inner.paths));
            Some(memsync::origin_text(&s.peer_name(id)))
        });
        let (session_id, seq) = frame.map(|(sid, n)| (Some(sid), Some(n))).unwrap_or_default();
        out.push(EchoHit {
            surface: Surface::of_source(&h.source).map(EchoSurface::from).unwrap_or(EchoSurface::Docs),
            session_id,
            session_title,
            seq,
            row,
            t: local_iso(h.t),
            snippet: snippet(&h.text, &plan.query, &terms),
            score: h.score,
            archived,
            origin,
            content_class: soul_core::echo::content_class::classify(&h.text).as_str().to_string(),
            kind: h.kind,
            ptr: h.ptr,
            explain: None,
        });
    }
    out
}

// —— 门牌 ——

fn open_error(e: OpenError) -> SoulError {
    match e {
        OpenError::Invalid(d) => SoulError::invalid("PTR_INVALID", "ptr", d),
        OpenError::NotFound(what) => SoulError::NotFound { what },
        OpenError::Io(detail) => SoulError::Io { detail },
    }
}

fn opened_view(o: Opened, archived: bool) -> EchoOpened {
    EchoOpened {
        ptr: o.ptr,
        kind: match o.kind {
            OpenedKind::Frames => EchoOpenKind::Frames,
            OpenedKind::Ledger => EchoOpenKind::Ledger,
            OpenedKind::File => EchoOpenKind::File,
        },
        source: o.source,
        archived: o.archived || archived,
        segments: o.segments.into_iter().map(|s| EchoSegment { ptr: s.ptr, label: s.label, text: s.text, focus: s.focus }).collect(),
        truncated: o.truncated,
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 查会话、账本、书房三个面。参数不对报 `Invalid`（`field` 为 `query` / `since` / `until`）；
    /// 给了 `session_id` 但活动区、归档区都没有这个会话报 `NotFound`。
    pub async fn echo_search(&self, query: EchoQuery) -> Result<EchoResult, SoulError> {
        self.inner.alive()?;
        let plan = Plan::new(query)?;
        let inner: Arc<Inner> = self.inner.clone();
        let task = self.inner.rt().spawn_blocking(move || run_search(&inner, &plan));
        task.await.map_err(|e| SoulError::internal(format!("检索任务异常结束：{e}")))?
    }

    /// 会话正文全文检索：等于 `echo_search(surfaces = [Sessions], mode = All, fresh = true)`。
    pub async fn search_sessions(&self, query: String, limit: u32) -> Result<EchoResult, SoulError> {
        self.inner.alive()?;
        self.echo_search(EchoQuery { query, surfaces: vec![EchoSurface::Sessions], mode: SearchMode::All, limit, fresh: true, ..Default::default() }).await
    }

    /// 打开一个门牌，取回原文和前后各 `context` 帧 / 行（最多 20）。和模型工具 `soul_frame`、`soul_echo_open` 同一套。
    /// 门牌格式不对或指向书房以外报 `Invalid(code = PTR_INVALID, field = ptr)`，不存在报 `NotFound`。
    ///
    /// 参数不能叫 `ptr`：UniFFI 生成的底层声明里，对象句柄参数就叫 `ptr`，同名会让 Kotlin 报 REDECLARATION、
    /// C 头文件重复定义参数（tests/p17_ffi_names.rs 的守卫测试会拦）。报错里的 `field` 仍写 `ptr`，那是「门牌」这个字段的名字。
    pub fn echo_open(&self, pointer: String, context: u32) -> Result<EchoOpened, SoulError> {
        self.inner.alive()?;
        let ptr = pointer;
        let inner = &self.inner;
        // 归档区的会话：直接把引擎自己的归档区交给 open_ptr（它先查传进去的这一区），
        // 这样读路径带着引擎的整体只读标记，索引对不上时也只在内存里重建
        let archived = ptr
            .trim()
            .strip_prefix("v4log:")
            .and_then(|r| r.split_once("#seq="))
            .is_some_and(|(sid, _)| !inner.sessions.exists(sid) && inner.archive.exists(sid));
        let store = if archived { &inner.archive } else { &inner.sessions };
        let ledger = inner.ledger();
        let opened = open_ptr(&inner.paths, store, &ledger, &ptr, context as usize).map_err(open_error)?;
        drop(ledger);
        Ok(opened_view(opened, archived))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    /// 时间边界：偏移和 Z 换算成同一个 UTC 毫秒；纯日期按本地时区，until 是次日 0 点减 1 毫秒。
    #[test]
    fn parse_time_offsets_and_dates() {
        let at = Utc.with_ymd_and_hms(2026, 12, 2, 2, 22, 33).unwrap().timestamp_millis() as u64;
        for s in ["2026-12-02T10:22:33+08:00", "2026-12-02T02:22:33Z", "2026-12-02T02:22:33.000+00:00"] {
            assert_eq!(parse_time("since", Some(s), false).unwrap(), Some(at), "{s}");
        }
        let midnight = |d: u32| Local.with_ymd_and_hms(2026, 12, d, 0, 0, 0).earliest().unwrap().timestamp_millis() as u64;
        assert_eq!(parse_time("since", Some("2026-12-02"), false).unwrap(), Some(midnight(2)));
        assert_eq!(parse_time("until", Some("2026-12-02"), true).unwrap(), Some(midnight(3) - 1));
        assert_eq!(parse_time("since", Some(" "), false).unwrap(), None);
        for bad in ["昨天", "2026-13-01", "12/02/2026", "2026-12-02T25:00:00+08:00"] {
            match parse_time("until", Some(bad), true) {
                Err(SoulError::Invalid { field, .. }) => assert_eq!(field, "until", "{bad}"),
                other => panic!("应拒绝「{bad}」：{other:?}"),
            }
        }
    }

    /// 片段：短的整段给（换行压成空格）；长的以命中为中心，不超过上限；大小写不敏感。
    #[test]
    fn snippet_centers_on_hit() {
        assert_eq!(snippet("第一行\n第二行", "第二", &ngram::tokenize("第二")), "第一行 第二行");
        let long = format!("{}ΑΒΓ Needle{}", "前".repeat(400), "后".repeat(400));
        let s = snippet(&long, "needle", &ngram::tokenize("needle"));
        assert!(s.chars().count() <= SNIPPET_MAX_CHARS && s.starts_with('…') && s.ends_with('…') && s.contains("ΑΒΓ Needle"), "{s}");
        // 整串不在，按最靠前的检索词定位
        let s = snippet(&long, "needle 没有", &ngram::tokenize("needle 没有"));
        assert!(s.contains("Needle"), "{s}");
    }
}
