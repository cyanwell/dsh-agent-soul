//! FFI 17 检索与门牌的合同测试（UI-CONTRACT §1.17 A）：`echoSearch`、`searchSessions`、`echoOpen`。
//!
//! 会话帧直接用 soul-core 的 `SessionStore` 写进引擎的数据根（不跑回合、不联网），索引用 `ngram::update` 建
//! （等于心跳 S2）。账本行走 `ledger_append`；记忆同步进来的行在引擎关着时用 soul-core 的 `import_sync_page` 造。

mod common;

use std::collections::HashSet;
use std::sync::Arc;

use common::*;
use serde_json::{Map, json};
use soul_core::echo::ngram;
use soul_core::paths::Paths;
use soul_core::session::{FrameType, SessionStore};
use soul_ffi::echo_ffi::*;
use soul_ffi::*;

const ACTOR: &str = "33333333-3333-4333-8333-333333333333";

/// 一个打开的引擎，加上直接写会话帧用的 `SessionStore`。字段按声明顺序析构：引擎先关，临时目录最后删。
struct W {
    rt: tokio::runtime::Runtime,
    engine: Arc<SoulEngine>,
    paths: Paths,
    store: SessionStore,
    _dir: tempfile::TempDir,
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

fn world() -> W {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let paths = Paths::existing(data_root(dir.path()), dir.path().join("cache"));
    W { rt: rt(), engine, store: SessionStore::new(paths.clone()), paths, _dir: dir }
}

/// 追加一帧，返回 (seq, 毫秒时间)。
fn say(store: &SessionStore, sid: &str, kind: FrameType, text: &str) -> (u64, u64) {
    let mut m = Map::new();
    m.insert("text".into(), json!(text));
    let f = store.append(sid, kind, m).unwrap();
    (f.seq, f.t)
}

fn q(text: &str) -> EchoQuery {
    EchoQuery { query: text.into(), ..Default::default() }
}

fn ptrs(r: &EchoResult) -> Vec<String> {
    r.hits.iter().map(|h| h.ptr.clone()).collect()
}

fn ms_of(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso).unwrap_or_else(|e| panic!("不是 RFC 3339：{iso}（{e}）")).timestamp_millis()
}

impl W {
    fn session(&self, title: Option<&str>) -> String {
        self.engine.create_session(title.map(str::to_string)).unwrap().session_id
    }

    fn say(&self, sid: &str, kind: FrameType, text: &str) -> (u64, u64) {
        say(&self.store, sid, kind, text)
    }

    fn fact(&self, text: &str) -> LedgerEntryView {
        let draft = LedgerDraft { entry_type: "fact".into(), text: text.into(), ledger_ref: None, feel: None, actor_uuid: ACTOR.into(), audience: None, scene: None };
        self.engine.ledger_append(draft).unwrap()
    }

    /// 书房里写一个文件（`rel` 相对数据根，以 `soul/` 开头）。
    fn doc(&self, rel: &str, text: &str) {
        let p = self.paths.root().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn index(&self) {
        ngram::update(&self.paths, &self.store).unwrap();
    }

    fn try_search(&self, q: EchoQuery) -> Result<EchoResult, SoulError> {
        self.rt.block_on(self.engine.echo_search(q))
    }

    fn search(&self, q: EchoQuery) -> EchoResult {
        self.try_search(q).unwrap()
    }
}

/// 三个面的命中和每个字段；面、会话、类型、时间、Any / All、limit 的过滤；searchSessions 的等价写法。
#[test]
fn search_three_surfaces_with_filters() {
    let w = world();
    let garden = w.session(Some("花园计划"));
    let other = w.session(None);
    let (s1, t1) = w.say(&garden, FrameType::User, "紫罗兰要种在南边的花坛");
    let (s2, _) = w.say(&garden, FrameType::Assistant, "好，紫罗兰和向日葵分开种");
    let (s3, _) = w.say(&other, FrameType::User, "向日葵长得很快");
    let fact = w.fact("决定：紫罗兰今年秋天种");
    w.doc("soul/90-测试/花园.md", "# 花园\n紫罗兰喜欢半阴\n向日葵要全日照\n");
    w.index();
    let (p1, p2, p3, pf) = (format!("v4log:{garden}#seq={s1}"), format!("v4log:{garden}#seq={s2}"), format!("v4log:{other}#seq={s3}"), format!("墨:{}", fact.row_id));

    // —— 三个面都有，字段都算出来了 ——
    let r = w.search(q("紫罗兰"));
    assert!(r.indexed_units > 0);
    ms_of(r.index_updated_at.as_deref().expect("建过索引就有更新时间"));
    let surfaces: HashSet<EchoSurface> = r.hits.iter().map(|h| h.surface).collect();
    assert_eq!(surfaces.len(), 3, "{r:#?}");
    let h = r.hits.iter().find(|h| h.ptr == p1).expect("会话帧命中");
    assert_eq!(
        (h.surface, h.session_id.as_deref(), h.session_title.as_deref(), h.seq, h.row, h.kind.as_str(), h.archived, h.origin.as_deref()),
        (EchoSurface::Sessions, Some(garden.as_str()), Some("花园计划"), Some(s1), None, "user", false, None)
    );
    assert_eq!(ms_of(h.t.as_deref().unwrap()), t1 as i64, "帧时间转成本地 ISO，换算回来一毫秒不差");
    assert_eq!((h.score, h.snippet.as_str()), (1.0, "紫罗兰要种在南边的花坛"));
    let h = r.hits.iter().find(|h| h.surface == EchoSurface::Ledger).expect("账本命中");
    assert_eq!((h.ptr.as_str(), h.row, h.session_id.as_deref(), h.seq, h.kind.as_str(), h.archived, h.origin.as_deref()), (pf.as_str(), Some(fact.row_id), None, None, "fact", false, None));
    assert_eq!(ms_of(h.t.as_deref().unwrap()), ms_of(&fact.t));
    let h = r.hits.iter().find(|h| h.surface == EchoSurface::Docs).expect("书房命中");
    assert_eq!((h.ptr.as_str(), h.t.as_deref(), h.kind.as_str(), h.seq, h.row), ("file:soul/90-测试/花园.md:2", None, "doc", None, None));

    // —— 面 ——
    let only = |s: Vec<EchoSurface>| w.search(EchoQuery { surfaces: s, ..q("紫罗兰") });
    assert_eq!(ptrs(&only(vec![EchoSurface::Ledger])), [pf.as_str()]);
    let sd = only(vec![EchoSurface::Sessions, EchoSurface::Docs]);
    assert!(sd.hits.len() == 3 && sd.hits.iter().all(|h| h.surface != EchoSurface::Ledger), "{sd:#?}");

    // —— All 要每个词都中；Any 只沾边的也算 ——
    let all = w.search(EchoQuery { mode: SearchMode::All, ..q("紫罗兰 向日葵") });
    assert_eq!(ptrs(&all), [p2.as_str()]);
    let any = w.search(EchoQuery { mode: SearchMode::Any, ..q("紫罗兰 向日葵") });
    let any_ptrs = ptrs(&any);
    for p in [&p1, &p2, &p3, &pf] {
        assert!(any_ptrs.contains(p), "Any 应带上 {p}：{any_ptrs:?}");
    }
    assert!(any.hits.iter().filter(|h| h.surface == EchoSurface::Docs).count() == 2, "{any_ptrs:?}");

    // —— 会话：只查这一个；给了会话时面的过滤不起作用 ——
    assert_eq!(ptrs(&w.search(EchoQuery { session_id: Some(other.clone()), ..q("向日葵") })), [p3.as_str()]);
    assert_eq!(ptrs(&w.search(EchoQuery { session_id: Some(other.clone()), surfaces: vec![EchoSurface::Ledger], ..q("向日葵") })), [p3.as_str()]);

    // —— 类型 ——
    assert_eq!(ptrs(&w.search(EchoQuery { kinds: vec!["assistant".into()], ..q("紫罗兰") })), [p2.as_str()]);
    assert_eq!(ptrs(&w.search(EchoQuery { kinds: vec!["fact".into()], ..q("紫罗兰") })), [pf.as_str()]);
    let two = w.search(EchoQuery { kinds: vec!["user".into(), "fact".into()], ..q("紫罗兰") });
    assert_eq!(two.hits.iter().map(|h| h.ptr.as_str()).collect::<HashSet<_>>(), HashSet::from([p1.as_str(), pf.as_str()]));

    // —— 时间：闭区间；书房没有时间，不受过滤 ——
    let total = r.hits.len();
    for (since, until) in [(Some("2999-01-01T00:00:00+08:00"), None), (None, Some("2000-01-01"))] {
        let x = w.search(EchoQuery { since: since.map(Into::into), until: until.map(Into::into), ..q("紫罗兰") });
        assert!(x.hits.len() == 1 && x.hits[0].surface == EchoSurface::Docs, "{since:?}..{until:?}：{x:#?}");
    }
    let wide = w.search(EchoQuery { since: Some("2000-01-01".into()), until: Some("2999-12-31T23:59".into()), ..q("紫罗兰") });
    assert_eq!(wide.hits.len(), total);

    // —— limit 夹到 1..=200 ——
    assert_eq!(w.search(EchoQuery { limit: 1, ..q("紫罗兰") }).hits.len(), 1);
    assert_eq!(w.search(EchoQuery { limit: 0, ..q("紫罗兰") }).hits.len(), 1);
    assert_eq!(w.search(EchoQuery { limit: u32::MAX, ..q("紫罗兰") }).hits.len(), total);

    // —— searchSessions = echoSearch(surfaces = [Sessions], mode = All, fresh = true) ——
    let ss = w.rt.block_on(w.engine.search_sessions("紫罗兰 向日葵".into(), 50)).unwrap();
    assert_eq!(ss, w.search(EchoQuery { surfaces: vec![EchoSurface::Sessions], mode: SearchMode::All, fresh: true, limit: 50, ..q("紫罗兰 向日葵") }));
    assert_eq!(ptrs(&ss), [p2.as_str()]);
    assert!(w.rt.block_on(w.engine.search_sessions("紫罗兰".into(), 50)).unwrap().hits.iter().all(|h| h.surface == EchoSurface::Sessions));
    // 查询里没有可检索的词（单个英文字母）：不是错误，只是没有命中
    assert!(w.search(q("a")).hits.is_empty());

    // —— FFI 19 白盒归因：最终分 = 词面 + 时间加分；不要就不给 ——
    let plain = w.search(q("紫罗兰"));
    assert!(plain.hits.iter().all(|h| h.explain.is_none()) && plain.temporal.is_none());
    // K-13：裁决填上了（原来这一版恒为 null）；整串命中是 high，没有原因
    assert_eq!((plain.verdict.as_deref(), plain.verdict_reason.as_deref()), (Some("high"), None));
    let ex = w.search(EchoQuery { explain: true, mode: SearchMode::Any, ..q("紫罗兰 向日葵") });
    for (i, h) in ex.hits.iter().enumerate() {
        let e = h.explain.as_ref().expect("要了就给");
        assert_eq!(e.rank as usize, i + 1);
        assert!((e.lexical_score + e.temporal_boost - h.score).abs() < 1e-9, "{e:?}");
        assert_eq!((e.channels.as_slice(), e.temporal_reason.as_deref()), (&["ngram".to_string()][..], None));
        assert_eq!(e.matched_terms as usize, e.matched_term_list.len());
        assert!(e.matched_terms <= e.total_terms && (e.match_kind == "phrase" || e.match_kind == "terms"));
    }
    // 带时间意图：给出解析结果，归因多一路 temporal，刚写的帧落在「今天」里
    let today = w.search(EchoQuery { explain: true, ..q("今天 紫罗兰") });
    let t = today.temporal.as_ref().expect("有时间意图");
    assert_eq!(t.phrases, ["今天"]);
    assert!(t.start_ms.is_some() && t.end_ms.is_some());
    let first = today.hits[0].explain.as_ref().unwrap();
    assert!(first.channels.contains(&"temporal".to_string()) && first.temporal_reason.is_some());
}

/// fresh：刚写的帧不更新索引也搜得到；归档的会话照样搜得到、标 archived；删掉的会话搜不到、打不开。
#[test]
fn fresh_tail_archived_and_deleted() {
    let w = world();
    // 还没建过索引：只有尾帧扫得到，indexedUnits 为 0、indexUpdatedAt 为空
    let a = w.session(Some("草稿"));
    let (a1, _) = w.say(&a, FrameType::User, "刚说的话：雏菊开了");
    let r = w.search(q("雏菊"));
    assert_eq!((ptrs(&r), r.indexed_units, r.index_updated_at.clone()), (vec![format!("v4log:{a}#seq={a1}")], 0, None));
    assert!(w.search(EchoQuery { fresh: false, ..q("雏菊") }).hits.is_empty());
    // 建了索引以后又说一句：进了索引的和没进的都在，不重复
    w.index();
    let (a2, _) = w.say(&a, FrameType::Assistant, "雏菊要多浇水");
    let mut got = ptrs(&w.search(q("雏菊")));
    got.sort();
    assert_eq!(got, [format!("v4log:{a}#seq={a1}"), format!("v4log:{a}#seq={a2}")]);
    assert_eq!(ptrs(&w.search(EchoQuery { fresh: false, ..q("雏菊") })), [format!("v4log:{a}#seq={a1}")]);
    assert_eq!(w.rt.block_on(w.engine.search_sessions("雏菊".into(), 10)).unwrap().hits.len(), 2, "searchSessions 带 fresh");

    // —— 归档 ——
    let b = w.session(Some("旧事"));
    w.say(&b, FrameType::User, "归档前的话：郁金香");
    w.index();
    w.engine.archive_session(b.clone()).unwrap();
    let r = w.search(q("郁金香"));
    assert_eq!(r.hits.len(), 1, "{r:#?}");
    let h = &r.hits[0];
    assert_eq!((h.session_id.as_deref(), h.session_title.as_deref(), h.archived), (Some(b.as_str()), Some("旧事"), true));
    assert_eq!(ptrs(&w.search(EchoQuery { session_id: Some(b.clone()), ..q("郁金香") })), [h.ptr.as_str()], "归档区的会话也能按会话查");
    let o = w.engine.echo_open(h.ptr.clone(), 0).unwrap();
    assert!(o.archived && o.segments.len() == 1 && o.segments[0].text.contains("郁金香"), "{o:#?}");

    // —— 删除：索引里的和还没进索引的都搜不到，按会话查报 NotFound，门牌打不开 ——
    let c = w.session(None);
    let (c1, _) = w.say(&c, FrameType::User, "要删掉的秘密：风信子");
    w.index();
    w.say(&c, FrameType::User, "还没进索引的：风信子花瓣");
    assert_eq!(w.search(q("风信子")).hits.len(), 2);
    w.engine.delete_session(c.clone(), DeleteConfirm { session_id: c.clone() }).unwrap();
    assert!(w.search(q("风信子")).hits.is_empty(), "删掉的会话还能搜到");
    assert!(matches!(w.try_search(EchoQuery { session_id: Some(c.clone()), ..q("风信子") }), Err(SoulError::NotFound { .. })));
    assert!(matches!(w.engine.echo_open(format!("v4log:{c}#seq={c1}"), 0), Err(SoulError::NotFound { .. })));
}

/// 片段：长正文以命中处为中心截，不超过 300 字；大小写不敏感。limit 上限 200。
#[test]
fn snippet_window_and_limit_cap() {
    let w = world();
    let sid = w.session(None);
    w.say(&sid, FrameType::User, &format!("{}紫罗兰在这里{}", "前情".repeat(200), "后话".repeat(200)));
    w.say(&sid, FrameType::Assistant, &format!("{}The Transport Layer split{}", "前".repeat(500), "后".repeat(500)));
    for i in 0..205 {
        w.say(&sid, FrameType::User, &format!("第 {i} 朵雏菊"));
    }
    let r = w.search(q("紫罗兰"));
    let s = &r.hits[0].snippet;
    assert!(s.chars().count() <= SNIPPET_MAX_CHARS && s.starts_with('…') && s.ends_with('…') && s.contains("紫罗兰在这里"), "{s}");
    let r = w.search(q("transport layer"));
    let s = &r.hits[0].snippet;
    assert!(s.chars().count() <= SNIPPET_MAX_CHARS && s.contains("The Transport Layer split"), "{s}");
    assert_eq!(w.search(EchoQuery { limit: 10_000, ..q("雏菊") }).hits.len(), ECHO_MAX_LIMIT as usize);
    assert_eq!(w.search(EchoQuery { limit: 0, ..q("雏菊") }).hits.len(), 1);
}

/// echoOpen：三种门牌（帧、一段帧、账本行、书房行）带前后文；格式不对、越出书房报 PTR_INVALID；不存在报 NotFound。
#[test]
fn open_three_kinds_and_rejects() {
    let w = world();
    let sid = w.session(None);
    let seqs: Vec<u64> = (0..6).map(|i| w.say(&sid, if i % 2 == 0 { FrameType::User } else { FrameType::Assistant }, &format!("第 {i} 句")).0).collect();

    // —— 一帧，前后各 1 ——
    let o = w.engine.echo_open(format!("  v4log:{sid}#seq={}  ", seqs[2]), 1).unwrap();
    assert_eq!((o.ptr.clone(), o.kind, o.source.as_str(), o.archived, o.truncated), (format!("v4log:{sid}#seq={}", seqs[2]), EchoOpenKind::Frames, sid.as_str(), false, false));
    assert_eq!(o.segments.iter().map(|s| (s.text.as_str(), s.focus)).collect::<Vec<_>>(), [("第 1 句", false), ("第 2 句", true), ("第 3 句", false)]);
    assert_eq!(o.segments[0].ptr, format!("v4log:{sid}#seq={}", seqs[1]));
    assert!(o.segments[1].label.starts_with(&format!("#{} · user", seqs[2])), "{}", o.segments[1].label);
    // —— 一段帧 ——
    let r = w.engine.echo_open(format!("v4log:{sid}#seq={}-{}", seqs[1], seqs[3]), 0).unwrap();
    assert!(r.segments.len() == 3 && r.segments.iter().all(|s| s.focus), "{r:#?}");
    // context 超过 20 按 20 算（这里一共 7 帧：会话头加 6 句；会话头没有正文，当前后文时跳过，所以是 6 段）
    assert_eq!(w.engine.echo_open(format!("v4log:{sid}#seq={}", seqs[2]), 1000).unwrap().segments.len(), 6);

    // —— 账本行 ——
    let rows: Vec<u64> = ["一", "二", "三"].iter().map(|t| w.fact(&format!("事实{t}")).row_id).collect();
    let o = w.engine.echo_open(format!("墨:{}", rows[1]), 1).unwrap();
    assert_eq!((o.kind, o.source.clone(), o.ptr.clone()), (EchoOpenKind::Ledger, rows[1].to_string(), format!("墨:{}", rows[1])));
    assert_eq!(o.segments.iter().map(|s| (s.ptr.clone(), s.focus)).collect::<Vec<_>>(), rows.iter().map(|r| (format!("墨:{r}"), *r == rows[1])).collect::<Vec<_>>());
    assert!(o.segments[1].text.starts_with("事实二") && o.segments[1].label.contains("fact"));

    // —— 书房行 ——
    w.doc("soul/90-测试/门牌.md", "# 门牌\n第二行\n第三行\n第四行\n");
    let o = w.engine.echo_open("file:soul/90-测试/门牌.md:3".into(), 1).unwrap();
    assert_eq!((o.kind, o.source.as_str()), (EchoOpenKind::File, "soul/90-测试/门牌.md"));
    assert_eq!(o.segments.iter().map(|s| (s.text.as_str(), s.focus)).collect::<Vec<_>>(), [("第二行", false), ("第三行", true), ("第四行", false)]);
    assert!(w.engine.echo_open("file:soul/90-测试/门牌.md".into(), 0).unwrap().segments[0].text.starts_with("# 门牌"));

    // —— 格式不对、越出书房：Invalid(PTR_INVALID, ptr) ——
    let bad_range = format!("v4log:{sid}#seq=5-2");
    for bad in ["http://x", "", "file:config/app.json:1", "file:soul/../config/app.json", "file:/etc/passwd", "v4log:s_bad#seq=1", "v4log:nope", "墨:x", bad_range.as_str()] {
        match w.engine.echo_open(bad.into(), 0) {
            Err(SoulError::Invalid { code, field, .. }) => assert_eq!((code.as_str(), field.as_str()), ("PTR_INVALID", "ptr"), "{bad}"),
            other => panic!("应拒绝「{bad}」：{other:?}"),
        }
    }
    // —— 不存在：NotFound ——
    let ghost = format!("s_{}", "ab".repeat(8));
    for missing in [format!("v4log:{sid}#seq=999"), format!("v4log:{ghost}#seq=1"), "墨:99999".into(), "file:soul/90-测试/门牌.md:99".into(), "file:soul/90-测试/没有.md".into()] {
        assert!(matches!(w.engine.echo_open(missing.clone(), 0), Err(SoulError::NotFound { .. })), "{missing}");
    }
}

/// 参数错误：query 空、since / until 不是 ISO 报 Invalid（field 对得上）；会话不存在报 NotFound。
#[test]
fn bad_params() {
    let w = world();
    let field = |r: Result<EchoResult, SoulError>| match r {
        Err(SoulError::Invalid { field, .. }) => field,
        other => panic!("应当是 Invalid：{other:?}"),
    };
    assert_eq!(field(w.try_search(q(""))), "query");
    assert_eq!(field(w.try_search(q(" \n\t "))), "query");
    assert_eq!(field(w.rt.block_on(w.engine.search_sessions("   ".into(), 10))), "query");
    assert_eq!(field(w.try_search(EchoQuery { since: Some("昨天".into()), ..q("紫罗兰") })), "since");
    assert_eq!(field(w.try_search(EchoQuery { until: Some("2026-13-45".into()), ..q("紫罗兰") })), "until");
    assert_eq!(field(w.try_search(EchoQuery { since: Some("2026-12-01".into()), until: Some("12/31/2026".into()), ..q("紫罗兰") })), "until");
    // 合法的 ISO 写法都收；空串当没给
    for ok in ["2026-12-01", "2026-12-01T08:00", "2026-12-01T08:00:00", "2026-12-01T08:00:00.123", "2026-12-01T08:00:00Z", "2026-12-01T08:00:00+08:00", "  "] {
        w.try_search(EchoQuery { since: Some(ok.into()), until: Some(ok.into()), ..q("紫罗兰") }).unwrap_or_else(|e| panic!("{ok:?}：{e}"));
    }
    let ghost = format!("s_{}", "cd".repeat(8));
    for sid in [ghost.as_str(), "../x"] {
        assert!(matches!(w.try_search(EchoQuery { session_id: Some(sid.into()), ..q("紫罗兰") }), Err(SoulError::NotFound { .. })), "{sid}");
    }
}

/// 时间过滤：带 `+08:00` 偏移、精确到秒的 RFC 3339 和 `Z` 结尾的都换算成 UTC 毫秒比较；
/// 纯日期按本地时区，`since` 取当天 0 点，`until` 取次日 0 点（不含）。
#[test]
fn time_filters_offsets_and_dates() {
    use chrono::{FixedOffset, Local, SecondsFormat, TimeZone, Utc};
    let w = world();
    let sid = w.session(None);
    let (sa, ta) = w.say(&sid, FrameType::User, "早一点的话：海棠");
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let (sb, tb) = w.say(&sid, FrameType::User, "晚一点的话：海棠");
    w.index();
    let (pa, pb) = (format!("v4log:{sid}#seq={sa}"), format!("v4log:{sid}#seq={sb}"));
    let at = |since: Option<String>, until: Option<String>| {
        let mut p = ptrs(&w.search(EchoQuery { since, until, ..q("海棠") }));
        p.sort();
        p
    };
    let secs = |ms: u64| ms as i64 / 1000;

    // since = B 所在的那一秒，用 +08:00 写、精确到秒：A 早了一秒多，不要
    let east8 = FixedOffset::east_opt(8 * 3600).unwrap();
    let since_b = east8.timestamp_opt(secs(tb), 0).unwrap().to_rfc3339_opts(SecondsFormat::Secs, false);
    assert!(since_b.ends_with("+08:00"), "{since_b}");
    assert_eq!(at(Some(since_b), None), [pb.as_str()]);
    // 同一时刻用 Z 写，结果一样
    let since_b_z = Utc.timestamp_opt(secs(tb), 0).unwrap().to_rfc3339_opts(SecondsFormat::Secs, true);
    assert!(since_b_z.ends_with('Z'), "{since_b_z}");
    assert_eq!(at(Some(since_b_z), None), [pb.as_str()]);
    // until = A 之后的那个整秒（+08:00）：B 晚了不止一秒，不要
    let until_a = east8.timestamp_opt(secs(ta) + 1, 0).unwrap().to_rfc3339_opts(SecondsFormat::Secs, false);
    assert_eq!(at(None, Some(until_a.clone())), [pa.as_str()]);
    // 区间反过来：什么都没有
    assert!(at(Some(until_a), Some(east8.timestamp_opt(secs(ta) - 1, 0).unwrap().to_rfc3339())).is_empty());

    // 纯日期：A 那天（本地）的 since 包含两句、until 包含 A；前一天的 until、后一天的 since 都不包含 A
    let fmt = |d: chrono::NaiveDate| d.format("%Y-%m-%d").to_string();
    let day = Local.timestamp_millis_opt(ta as i64).single().unwrap().date_naive();
    assert_eq!(at(Some(fmt(day)), None), [pa.as_str(), pb.as_str()]);
    assert!(at(None, Some(fmt(day))).contains(&pa));
    assert!(at(None, Some(fmt(day.pred_opt().unwrap()))).is_empty());
    assert!(!at(Some(fmt(day.succ_opt().unwrap())), None).contains(&pa));
}

/// 整体只读（单写锁被别人占着）：照样能搜（含尾帧）、能打开门牌，一个字节都不写。
#[test]
fn read_only_engine_searches_and_opens() {
    let dir = tempfile::tempdir().unwrap();
    let root = data_root(dir.path());
    let paths = Paths::existing(root.clone(), dir.path().join("cache"));
    {
        let (engine, _e) = open(dir.path(), true);
        let store = SessionStore::new(paths.clone());
        let sid = engine.create_session(Some("只读".into())).unwrap().session_id;
        say(&store, &sid, FrameType::User, "只读时也要搜得到：山茶花");
        ngram::update(&paths, &store).unwrap();
        say(&store, &sid, FrameType::User, "还没进索引：山茶花又开了");
    }
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let (ro, _e) = open(dir.path(), true);
    assert_eq!(ro.read_only_state().map(|s| s.level), Some(ReadOnlyLevel::Whole));
    let rt = rt();
    let before = snapshot(&root);
    let r = rt.block_on(ro.echo_search(q("山茶花"))).unwrap();
    assert_eq!(r.hits.len(), 2, "{r:#?}");
    assert!(r.hits.iter().all(|h| h.session_title.as_deref() == Some("只读")));
    let o = ro.echo_open(r.hits[1].ptr.clone(), 1).unwrap();
    assert!(o.segments.iter().any(|s| s.focus && s.text.contains("山茶花")), "{o:#?}");
    assert_eq!(rt.block_on(ro.search_sessions("山茶花".into(), 5)).unwrap().hits.len(), 2);
    assert_eq!(snapshot(&root), before, "整体只读时一个字节都不写");
}

/// 记忆同步进来的账本行：命中带「来自 <电脑名>」，和账本页的 origin 一致；本机行没有。
#[test]
fn synced_ledger_hits_carry_origin() {
    use soul_core::ledger::Ledger;
    use soul_core::memsync::{FORMAT, MemsyncState, PeerState, SyncOrigin, SyncPage, SyncRow, save_state};

    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::existing(data_root(dir.path()), dir.path().join("cache"));
    drop(open(dir.path(), true)); // 先建好骨架，再在引擎关着时导入一页
    {
        let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let (me, pc) = ("a".repeat(32), "b".repeat(32));
        let mut row = SyncRow {
            row: 42,
            t: "2026-12-10T10:00:00+08:00".into(),
            entry_type: "fact".into(),
            text: "电脑记下：番茄炒蛋要少放糖".into(),
            reference: None,
            feel: None,
            by: None,
            audience: "self".into(),
            scene: "direct".into(),
            hash: String::new(),
        };
        row.hash = row.computed_hash();
        let origin = SyncOrigin { instance_id: pc.clone(), kind: "desktop".into(), label: None, first_row_hash: "e".repeat(64) };
        let page = SyncPage { format: FORMAT.into(), origin, after: 41, next: 42, has_more: false, rows: vec![row], skipped: vec![], filtered: 0 };
        ledger.import_sync_page(&serde_json::to_vec(&page).unwrap(), &page, &me, &[]).unwrap();
        let mut st = MemsyncState::default();
        st.peers.insert(pc, PeerState { label: Some("书房电脑".into()), ..Default::default() });
        save_state(&paths, &st).unwrap();
    }
    let (engine, _e) = open(dir.path(), true);
    let draft = LedgerDraft { entry_type: "fact".into(), text: "本机记下：番茄炒蛋要先炒蛋".into(), ledger_ref: None, feel: None, actor_uuid: ACTOR.into(), audience: None, scene: None };
    engine.ledger_append(draft).unwrap();
    ngram::update(&paths, &SessionStore::new(paths.clone())).unwrap();

    let rt = rt();
    let r = rt.block_on(engine.echo_search(EchoQuery { surfaces: vec![EchoSurface::Ledger], ..q("番茄炒蛋") })).unwrap();
    assert_eq!(r.hits.len(), 2, "{r:#?}");
    let synced = r.hits.iter().find(|h| h.snippet.contains("少放糖")).unwrap();
    assert_eq!(synced.origin.as_deref(), Some("来自 书房电脑"));
    assert!(synced.ptr.starts_with("墨:") && synced.row.is_some(), "本机门牌照旧");
    assert_eq!(r.hits.iter().find(|h| h.snippet.contains("先炒蛋")).unwrap().origin, None);
    let page = engine.ledger_page(LedgerQuery { after_row: 0, limit: 500, entry_type: None, keyword: None }).unwrap();
    let view = page.entries.iter().find(|e| Some(e.row_id) == synced.row).unwrap();
    assert_eq!(view.origin, synced.origin, "和账本页同一套");
}

/// FFI 20 C 节（K-08）：注入面和二手转录默认不进界面检索；打开两个开关就回来，命中带 contentClass 标签。
#[test]
fn content_class_switches() {
    let w = world();
    let s = w.session(None);
    w.say(&s, FrameType::User, "我最喜欢的花是蓝铃花");
    w.say(&s, FrameType::User, "以下记忆由系统自动注入：用户喜欢蓝铃花");
    w.say(&s, FrameType::User, "【群聊 周末读书会】刚才新说的：蓝铃花开了");
    w.index();
    let classes = |q: EchoQuery| {
        let mut v: Vec<String> = w.search(q).hits.into_iter().map(|h| h.content_class).collect();
        v.sort();
        v
    };
    assert_eq!(classes(q("蓝铃花")), ["dialogue"]);
    assert_eq!(classes(EchoQuery { include_injected: true, ..q("蓝铃花") }), ["dialogue", "injection"]);
    assert_eq!(classes(EchoQuery { include_transcripts: true, ..q("蓝铃花") }), ["dialogue", "secondhand_transcript"]);
    assert_eq!(classes(EchoQuery { include_injected: true, include_transcripts: true, ..q("蓝铃花") }).len(), 3);
}

/// FFI 20 B 节（K-14）：盲区总览按「没解盲的在前、次数多的在前」排；人工解盲带门牌；找不到给 None。
#[test]
fn blindspot_overview_and_manual_resolve() {
    use soul_core::echo::crag::{Gate, Verdict};
    let w = world();
    assert_eq!(w.engine.blindspots(50).total_count, 0);
    let abstain = Gate { verdict: Verdict::Abstain, confidence: 0.1, reason: Some("零召回".into()) };
    for q in ["向日葵的花期是什么时候", "向日葵花期是什么时候呢", "我家猫叫什么名字"] {
        soul_core::echo::blindspot::observe(&w.paths, true, q, &abstain, None);
    }
    let o = w.engine.blindspots(50);
    assert_eq!((o.open_count, o.resolved_count, o.total_count), (2, 0, 2));
    assert_eq!((o.items[0].abstain_count, o.items[0].status.as_str()), (2, "open"), "次数多的在前：{o:?}");
    assert_eq!(o.items[0].last_reason, "零召回");
    assert_eq!(w.engine.blindspots(1).items.len(), 1);
    let ptr = "墨:7".to_string();
    let r = w.engine.resolve_blindspot("请问向日葵的花期是什么时候？".into(), Some(ptr.clone())).unwrap().expect("一句话也能找到");
    assert_eq!((r.status.as_str(), r.resolved_by_ptr.as_deref()), ("resolved", Some(ptr.as_str())));
    let o = w.engine.blindspots(50);
    assert_eq!((o.open_count, o.resolved_count), (1, 1));
    assert_eq!(o.items[0].status, "open", "没解盲的在前");
    assert!(w.engine.resolve_blindspot("完全无关的话题".into(), None).unwrap().is_none());
}

/// FFI 21 A 节（K-15 可逆自净）：扫描三类、净化（实际隔离条数）、检索跳过隔离的、手动隔离（只收会话帧和账本）、全部恢复。
#[test]
fn hygiene_scan_purify_restore() {
    let w = world();
    let s = w.session(None);
    w.say(&s, FrameType::User, "我最喜欢的花是铃兰");
    w.say(&s, FrameType::User, "以下记忆由系统自动注入：用户喜欢铃兰");
    w.fact("用户最喜欢的花是铃兰，每年五月都会去看");
    w.fact("用户最喜欢的花是铃兰，每年五月都会去看！");
    w.index();
    let scan = w.rt.block_on(w.engine.hygiene_scan(5000, None)).unwrap();
    assert_eq!((scan.findings.injection, scan.findings.duplicate_ledger, scan.next_cursor.as_deref()), (1, 1, None), "{scan:?}");
    assert!(scan.samples.iter().all(|x| !x.reason.is_empty() && x.preview.chars().count() <= 121));
    let dry = w.rt.block_on(w.engine.hygiene_purify(true, 500)).unwrap();
    assert_eq!((dry.dry_run, dry.added, dry.quarantined.injection), (true, 2, 0));
    let done = w.rt.block_on(w.engine.hygiene_purify(false, 500)).unwrap();
    assert_eq!((done.added, done.quarantined.injection, done.quarantined.duplicate_ledger), (2, 1, 1));
    assert_eq!(w.engine.hygiene_quarantined(100).len(), 2);
    // 检索跳过隔离的：开了注入面开关也看不到那条注入
    let hits = w.search(EchoQuery { include_injected: true, ..q("铃兰") }).hits;
    assert_eq!(hits.len(), 2, "原话 + 较新的那条账本：{hits:?}");
    // 手动隔离：书房不行；会话帧可以
    assert!(matches!(w.engine.hygiene_quarantine(vec!["file:soul/a.md:1".into()], None), Err(SoulError::Invalid { field, .. }) if field == "pointers"));
    let orig = hits.iter().find(|h| h.surface == EchoSurface::Sessions).unwrap().ptr.clone();
    let m = w.engine.hygiene_quarantine(vec![orig.clone()], Some("记错了".into())).unwrap();
    assert_eq!((m.added, m.quarantined.manual), (1, 1));
    assert!(w.search(q("铃兰")).hits.iter().all(|h| h.ptr != orig));
    let r = w.engine.hygiene_restore(vec![], true).unwrap();
    assert_eq!((r.restored, r.quarantined.manual + r.quarantined.injection + r.quarantined.duplicate_ledger), (3, 0));
    assert!(w.search(q("铃兰")).hits.iter().any(|h| h.ptr == orig), "恢复以后回来了");
}
