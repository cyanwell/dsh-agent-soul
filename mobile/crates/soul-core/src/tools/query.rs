//! 记忆之门：`soul_query`（三层检索 + 按门牌取回原文）和 `soul_file`（书房检索 + 打开）。
//!
//! 照电脑端 AgentSoul `src/tools/query.mjs`（Query）与 `src/adapters/mcp-tools.mjs` 的 `soul_query` / `soul_file`，判据不改：
//! - **只回门牌 + 逐字片段，不做转述**：片段是原文的连续子串（只把换行压成空格），命中位置前留 40 字、总长 130 字；
//! - **多个词是 AND**：每个词都要是原文的子串（大小写不敏感）；
//! - **三层不比分数，按层配额**：账本、会话、书房先各给一条（有的话），剩下的按层内分数轮转补齐——三层的分数不是一把尺子；
//! - **拿不到就说拿不到，不猜**：没搜到要说清搜了哪些范围；打不开的门牌回原因。
//!
//! 三层的数据源（都是权威源，不只是索引）：
//! - 账本：逐行读《墨》，门牌 `墨:<行号>`；
//! - 会话：2-gram 索引召回（`search_opts` 的 All 模式，并补扫还没进索引的尾帧），再在内存里逐词核对子串，门牌 `v4log:<会话>#seq=<n>`；
//! - 书房：直接读数据根 `soul/` 下的文本文件（.md / .txt / .json，单个 ≤ 1MB，跳过符号链接），按行匹配，门牌 `file:<路径>:<行>`。
//!
//! 取回原文走 [`crate::echo::open::open_ptr`]（`soul_frame`、FFI 的 `echoOpen` 也用它）。
//!
//! 与电脑端的偏离：
//! - 会话门牌是手机端自己的 `v4log:`（电脑端是 `log:`，有宿主 seq 与容器 seq 两套；手机端只有一套 seq，没有歧义要报）；
//! - 会话层先走索引召回再核对，召回用全部词（电脑端只用最长的一个词召回，会漏）；
//! - 书房层手机端直接读文件，不维护单独的书房缓存；`soul_file` 的 `root` 参数不收（手机端书房固定是 `soul/`）；
//! - 书房只收 .md / .txt / .json（电脑端还收 mjs / ts / html 等代码文件：手机书房里没有这些）。

use std::fs;
use std::path::Path;
use std::time::Instant;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::frame::open_error_json;
use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::echo::ngram::{SearchMode, SearchOpts, Surface, search_opts};
use crate::echo::open::{OpenError, Opened, open_ptr};
use crate::paths::Paths;

/// 片段：命中位置之前留多少字（同电脑端）。
pub const FRAG_LEAD: usize = 40;
/// 片段总长（同电脑端）。
pub const FRAG_LEN: usize = 130;
pub const QUERY_DEFAULT_LIMIT: usize = 8;
pub const QUERY_MAX_LIMIT: usize = 50;
pub const FILE_DEFAULT_LIMIT: usize = 15;
/// 书房里单个文件超过这个大小就不读。
pub const DOC_MAX_BYTES: u64 = 1024 * 1024;
const DOC_EXTS: [&str; 3] = ["md", "txt", "json"];

/// 词归一：数组每个元素一个词，字符串按空白切；去空、去重、小写。
pub fn as_terms(v: Option<&Value>) -> Vec<String> {
    let raw: Vec<String> = match v {
        Some(Value::Array(a)) => a.iter().map(|x| match x {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }).collect(),
        Some(Value::String(s)) => s.split_whitespace().map(str::to_string).collect(),
        _ => vec![],
    };
    let mut out: Vec<String> = Vec::new();
    for t in raw {
        let s = t.trim().to_lowercase();
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn count_of(hay: &str, needle: &str) -> usize {
    if needle.is_empty() { 0 } else { hay.matches(needle).count() }
}

/// 从命中位置截一段（同电脑端 `clipAt`）：换行压成空格，首尾去空白，被截的一端加「…」。`at` 是字符下标。
pub fn clip_at(text: &str, at: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let s = at.min(chars.len()).saturating_sub(FRAG_LEAD);
    let e = (s + FRAG_LEN).min(chars.len());
    let body: String = chars[s..e].iter().map(|c| if *c == '\n' || *c == '\r' { ' ' } else { *c }).collect();
    format!("{}{}{}", if s > 0 { "…" } else { "" }, body.trim(), if e < chars.len() { "…" } else { "" })
}

/// 第一个词在原文里的字符下标（按小写比较；小写后长度变了的个别字符按字符数近似）。
fn first_at(text: &str, low: &str, term: &str) -> usize {
    low.find(term).map(|b| low[..b].chars().count().min(text.chars().count())).unwrap_or(0)
}

/// 每个词都是子串（`low` 已小写）。
fn all_terms(low: &str, terms: &[String]) -> bool {
    terms.iter().all(|t| low.contains(t.as_str()))
}

#[derive(Debug, Clone)]
struct QHit {
    layer: &'static str,
    ptr: String,
    when: String,
    kind: String,
    snippet: String,
    score: usize,
}

/// 书房里的文本文件：（相对数据根的路径、绝对路径），按路径排序。跳过符号链接和超大文件。
fn soul_docs(paths: &Paths) -> Vec<(String, std::path::PathBuf)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, std::path::PathBuf)>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                walk(base, &p, out);
            } else if ft.is_file()
                && p.extension().and_then(|x| x.to_str()).is_some_and(|x| DOC_EXTS.contains(&x.to_ascii_lowercase().as_str()))
                && e.metadata().map(|m| m.len() <= DOC_MAX_BYTES).unwrap_or(false)
            {
                let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                out.push((rel, p));
            }
        }
    }
    let mut out = Vec::new();
    walk(paths.root(), &paths.soul(), &mut out);
    out.sort();
    out
}

/// 书房逐行检索：每个词都在这一行里才算命中。
fn search_docs(paths: &Paths, terms: &[String], limit: usize) -> (Vec<QHit>, usize) {
    let docs = soul_docs(paths);
    let mut hits = Vec::new();
    'files: for (rel, p) in &docs {
        let Ok(text) = fs::read_to_string(p) else { continue };
        for (i, line) in text.lines().enumerate() {
            let low = line.to_lowercase();
            if !all_terms(&low, terms) {
                continue;
            }
            hits.push(QHit {
                layer: "soul",
                ptr: format!("file:{rel}:{}", i + 1),
                when: String::new(),
                kind: String::new(),
                snippet: clip_at(line, first_at(line, &low, &terms[0])),
                score: 1,
            });
            if hits.len() >= limit {
                break 'files;
            }
        }
    }
    (hits, docs.len())
}

fn iso_ms(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp_millis(ms as i64).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)).unwrap_or_default()
}

/// 按层配额排：每层先给一条（账本 → 会话 → 书房），剩下的按层内分数轮转补齐。
fn rank_by_layer(hits: Vec<QHit>, limit: usize) -> Vec<QHit> {
    let order = ["ledger", "log", "soul"];
    let mut by: Vec<Vec<QHit>> = order.iter().map(|l| hits.iter().filter(|h| h.layer == *l).cloned().collect()).collect();
    for v in &mut by {
        v.sort_by_key(|h| std::cmp::Reverse(h.score));
    }
    let mut used = [0usize; 3];
    let mut page = Vec::new();
    let mut more = true;
    while page.len() < limit && more {
        more = false;
        for k in 0..3 {
            if page.len() >= limit {
                break;
            }
            if used[k] < by[k].len() {
                page.push(by[k][used[k]].clone());
                used[k] += 1;
                more = true;
            }
        }
    }
    page
}

fn opened_text(o: &Opened) -> String {
    o.segments.iter().filter(|s| s.focus).map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n")
}

fn why_of(e: &OpenError) -> String {
    open_error_json(e)["why"].as_str().unwrap_or("").to_string()
}

pub struct SoulQuery;
impl Tool for SoulQuery {
    fn name(&self) -> &'static str {
        "soul_query"
    }
    fn description(&self) -> &'static str {
        "记忆之门（只读）：按关键词查记忆（账本 + 会话 + 书房），只回门牌 + 逐字片段，不做转述。多个词是 AND（都出现才算命中，中文不用空格）。门牌三种：墨:<行号> / v4log:<会话>#seq=<n> / file:<路径>:<行号>。拿到门牌后用 open 取回原文（也可以用 soul_frame）。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "terms": {"type": "array", "items": {"type": "string"}, "description": "关键词，多个 = AND"},
            "limit": {"type": "integer", "minimum": 1, "maximum": QUERY_MAX_LIMIT, "description": "最多几条（默认 8）"},
            "open": {"type": "string", "description": "给一个门牌，直接取回原文（给了就不搜）"}
        }})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, _: &Value) -> bool {
        true
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        true
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let env = ctx.env;
            if let Some(p) = arg_str(args, "open").map(str::trim).filter(|s| !s.is_empty()) {
                let ledger = env.ledger();
                return match open_ptr(&env.paths, &env.sessions, &ledger, p, 0) {
                    Ok(o) => ToolOutput::ok(format!("{}\n{}", o.ptr, opened_text(&o))),
                    Err(e) => ToolOutput::fail(format!("打不开 {p}：{}", why_of(&e))),
                };
            }
            let terms = as_terms(args.get("terms"));
            if terms.is_empty() {
                return ToolOutput::fail("[NO_TERMS] 给一个词。中文不用空格；多个词是 AND（都出现才算命中）。");
            }
            let limit = args.get("limit").and_then(Value::as_u64).map(|n| (n as usize).clamp(1, QUERY_MAX_LIMIT)).unwrap_or(QUERY_DEFAULT_LIMIT);
            let mut hits: Vec<QHit> = Vec::new();

            // ① 账本：逐行，每条都是可裁决的一手记录
            let ledger_rows = {
                let ledger = env.ledger();
                for e in ledger.entries() {
                    let low = e.text.to_lowercase();
                    if !all_terms(&low, &terms) {
                        continue;
                    }
                    hits.push(QHit {
                        layer: "ledger",
                        ptr: format!("墨:{}", e.row_id),
                        when: e.t.clone(),
                        kind: if e.is_local() { e.entry_type.clone() } else { format!("{}·导入", e.entry_type) },
                        snippet: clip_at(&e.text, first_at(&e.text, &low, &terms[0])),
                        score: terms.iter().map(|t| count_of(&low, t)).sum(),
                    });
                }
                ledger.len()
            };

            // ② 会话：索引召回（全部词）+ 尾帧补扫，再逐词核对子串
            let query = terms.join(" ");
            let opts = SearchOpts { mode: SearchMode::All, surfaces: &[Surface::Sessions], limit: (limit * 20).max(200), fresh: true, ..Default::default() };
            let session_note = match search_opts(&env.paths, &query, &opts) {
                Ok(raw) => {
                    for h in raw {
                        let low = h.text.to_lowercase();
                        if !all_terms(&low, &terms) {
                            continue;
                        }
                        let at = first_at(&h.text, &low, &terms[0]);
                        hits.push(QHit {
                            layer: "log",
                            ptr: h.ptr,
                            when: iso_ms(h.t),
                            kind: h.kind,
                            snippet: clip_at(&h.text, at),
                            score: terms.iter().map(|t| count_of(&low, t)).sum(),
                        });
                    }
                    None
                }
                Err(e) => Some(format!("会话层读不了索引：{e}")),
            };

            // ③ 书房
            let (doc_hits, doc_files) = search_docs(&env.paths, &terms, limit);
            hits.extend(doc_hits);

            let total = hits.len();
            let page = rank_by_layer(hits, limit);
            let label = |l: &str| match l {
                "ledger" => "账本",
                "log" => "会话",
                _ => "书房",
            };
            let sessions = env.sessions.list().map(|l| l.len()).unwrap_or(0);
            let scope = format!("范围：账本 {ledger_rows} 行 · 会话 {sessions} 个（含还没进索引的尾帧）· 书房 {doc_files} 个文件");
            if page.is_empty() {
                let mut s = format!("没有命中「{}」\n★ 这是「搜了、没有」，不是「搜不到」——{scope}", terms.join(" + "));
                if let Some(n) = session_note {
                    s.push_str(&format!("\n  ⚠ {n}"));
                }
                return ToolOutput::ok(s);
            }
            let mut spread: Vec<String> = Vec::new();
            for l in ["ledger", "log", "soul"] {
                let n = page.iter().filter(|h| h.layer == l).count();
                if n > 0 {
                    spread.push(format!("{} {n}", label(l)));
                }
            }
            let mut lines = vec![format!("{} 条（{}{}）", page.len(), spread.join(" · "), if total > page.len() { format!(" / 共 {total}") } else { String::new() })];
            for h in &page {
                let meta = [h.when.as_str(), h.kind.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
                let snip: String = h.snippet.chars().take(120).collect();
                lines.push(format!("  [{}] {}  {}{}", label(h.layer), h.ptr, if meta.is_empty() { String::new() } else { format!("（{meta}）") }, snip));
            }
            if let Some(n) = session_note {
                lines.push(format!("  ⚠ {n}"));
            }
            lines.push(format!("  {scope}"));
            ToolOutput::ok(lines.join("\n"))
        })
    }
}

pub struct SoulFile;
impl Tool for SoulFile {
    fn name(&self) -> &'static str {
        "soul_file"
    }
    fn description(&self) -> &'static str {
        "书房检索（只读）：搜数据根 soul/ 下写的东西（宪章、日记、状态……的 .md / .txt / .json）的正文，返回门牌 file:<路径>:<行号> + 逐字片段。多个词是 AND。带 ptr 时直接读原文（自动给前后各 3 行），不搜。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "terms": {"type": "array", "items": {"type": "string"}, "description": "关键词（多个 = AND）"},
            "ptr": {"type": "string", "description": "要打开的门牌 file:<路径>:<行号>。给了就只读，不搜"},
            "limit": {"type": "integer", "minimum": 1, "maximum": QUERY_MAX_LIMIT, "description": "最多几条（默认 15）"}
        }})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, _: &Value) -> bool {
        true
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        true
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let env = ctx.env;
            if let Some(p) = arg_str(args, "ptr").map(str::trim).filter(|s| !s.is_empty()) {
                if !p.starts_with("file:") {
                    return ToolOutput::fail(format!("打不开：{p}（soul_file 只开书房门牌 file:<路径>:<行号>；会话帧用 soul_frame，账本用 soul_query 的 open）"));
                }
                let ledger = env.ledger();
                return match open_ptr(&env.paths, &env.sessions, &ledger, p, 3) {
                    Ok(o) => {
                        // 段门牌是 file:<路径>:<行>；整个文件时没有行号，算「全文」（同电脑端）
                        let line_of = |p: &str| p.rsplit_once(':').and_then(|(_, n)| n.parse::<usize>().ok());
                        let hit = o.segments.iter().find(|s| s.focus).and_then(|s| line_of(&s.ptr));
                        let head = match (hit, o.segments.first().and_then(|s| line_of(&s.ptr)), o.segments.last().and_then(|s| line_of(&s.ptr))) {
                            (Some(n), Some(a), Some(b)) => format!("第 {a}–{b} 行（命中第 {n} 行）"),
                            _ => "全文".to_string(),
                        };
                        let body: Vec<String> = o.segments.iter().map(|s| format!("{}{}", if s.focus { "→ " } else { "  " }, s.text)).collect();
                        ToolOutput::ok(format!("{head}\n{}\n\n{}", o.source, body.join("\n")))
                    }
                    Err(e) => ToolOutput::fail(format!("打不开：{p}（{}）", why_of(&e))),
                };
            }
            let terms = as_terms(args.get("terms"));
            if terms.is_empty() {
                return ToolOutput::fail("[NO_TERMS] 给一个词（多个 = AND），或给 ptr 打开一个门牌。");
            }
            let limit = args.get("limit").and_then(Value::as_u64).map(|n| (n as usize).clamp(1, QUERY_MAX_LIMIT)).unwrap_or(FILE_DEFAULT_LIMIT);
            let started = Instant::now();
            let docs = soul_docs(&env.paths);
            let bytes: u64 = docs.iter().filter_map(|(_, p)| fs::metadata(p).ok()).map(|m| m.len()).sum();
            let (hits, files) = search_docs(&env.paths, &terms, limit);
            let head = format!("书房 {files} 个文件 / {:.2}MB（直接读盘，不缓存）", bytes as f64 / 1024.0 / 1024.0);
            if hits.is_empty() {
                return ToolOutput::ok(format!("{head}\n搜不到「{}」", terms.join(" ")));
            }
            let mut lines = vec![head, format!("命中 {} 条 / {}ms", hits.len(), started.elapsed().as_millis()), String::new()];
            for h in &hits {
                let loc = h.ptr.trim_start_matches("file:");
                lines.push(format!("{loc}  →  {}", h.ptr));
                lines.push(format!("  {}", h.snippet));
            }
            ToolOutput::ok(lines.join("\n"))
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, json};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::ledger::AppendRequest;
    use crate::session::FrameType;
    use crate::tools::ToolEnv;
    use crate::tools::files::tests::env;

    async fn call(t: &dyn Tool, env: &ToolEnv, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        t.run(&args, &ctx).await
    }

    fn fact(env: &ToolEnv, text: &str) -> u64 {
        let req = AppendRequest { entry_type: "fact".into(), text: text.into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
        env.ledger().append(req).unwrap().row_id
    }

    fn say(env: &ToolEnv, sid: &str, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        env.sessions.append(sid, FrameType::User, m).unwrap();
    }

    fn doc(env: &ToolEnv, rel: &str, text: &str) {
        let p = env.paths.root().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    fn terms_and_clip_follow_desktop() {
        assert_eq!(as_terms(Some(&json!(["传输层", " 拆分 ", "传输层", ""]))), vec!["传输层", "拆分"]);
        assert_eq!(as_terms(Some(&json!("Alpha beta  ALPHA"))), vec!["alpha", "beta"]);
        assert!(as_terms(None).is_empty());
        let long = format!("{}命中{}", "前".repeat(60), "后".repeat(200));
        let c = clip_at(&long, 60);
        assert!(c.starts_with('…') && c.ends_with('…'));
        assert_eq!(c.trim_matches('…').chars().count(), FRAG_LEN);
        assert!(c.contains("命中"));
        assert_eq!(clip_at("a\nb", 0), "a b");
    }

    /// 三层各有命中时，每层先给一条（不比分数），会话层的高分不会把书房挤掉。
    #[tokio::test]
    async fn and_terms_across_three_layers_with_layer_quota() {
        let (_d, env) = env();
        fact(&env, "传输层拆分上个月定了");
        fact(&env, "只提到传输层");
        let sid = env.sessions.create(None).unwrap().id;
        for _ in 0..5 {
            say(&env, &sid, "传输层拆分 传输层拆分 传输层拆分");
        }
        doc(&env, "soul/10-宪章/01-我是谁.md", "# 我是谁\n传输层拆分是上个月定下的。\n别的话\n");
        let out = call(&SoulQuery, &env, json!({"terms": ["传输层", "拆分"], "limit": 3})).await;
        assert!(out.ok, "{}", out.content);
        let lines: Vec<&str> = out.content.lines().collect();
        assert!(lines[0].starts_with("3 条（账本 1 · 会话 1 · 书房 1 / 共 7）"), "{}", out.content);
        assert!(out.content.contains("[账本] 墨:1"), "只提到一个词的那条不算：{}", out.content);
        assert!(!out.content.contains("墨:2"));
        assert!(out.content.contains(&format!("v4log:{sid}#seq=")));
        assert!(out.content.contains("file:soul/10-宪章/01-我是谁.md:2"));
    }

    #[tokio::test]
    async fn open_returns_original_text_and_no_terms_fails() {
        let (_d, env) = env();
        let row = fact(&env, "他喜欢喝茶");
        let out = call(&SoulQuery, &env, json!({"open": format!("墨:{row}")})).await;
        assert!(out.ok);
        assert_eq!(out.content, format!("墨:{row}\n他喜欢喝茶"));
        let bad = call(&SoulQuery, &env, json!({"open": "墨:999"})).await;
        assert!(!bad.ok);
        assert!(bad.content.starts_with("打不开 墨:999"));
        let none = call(&SoulQuery, &env, json!({"terms": []})).await;
        assert!(!none.ok);
        assert!(none.content.starts_with("[NO_TERMS]"));
    }

    #[tokio::test]
    async fn no_hit_says_searched_not_blind() {
        let (_d, env) = env();
        let out = call(&SoulQuery, &env, json!({"terms": ["不存在的词"]})).await;
        assert!(out.ok);
        assert!(out.content.contains("搜了、没有"), "{}", out.content);
        assert!(out.content.contains("范围：账本 0 行"));
    }

    /// 刚说的话还没进索引（心跳没跑）也能搜到：尾帧补扫。
    #[tokio::test]
    async fn fresh_frames_without_index_are_found() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        say(&env, &sid, "番茄炒蛋要先炒蛋");
        let out = call(&SoulQuery, &env, json!({"terms": "番茄 炒蛋"})).await;
        assert!(out.content.contains(&format!("v4log:{sid}#seq=1")), "{}", out.content);
    }

    #[tokio::test]
    async fn soul_file_search_and_open_with_three_lines_context() {
        let (_d, env) = env();
        doc(&env, "soul/20-档案/日记.md", "一\n二\n三\n今天写了传输层拆分\n五\n六\n七\n八\n");
        doc(&env, "soul/x.bin", "传输层拆分");
        let out = call(&SoulFile, &env, json!({"terms": ["传输层", "拆分"]})).await;
        assert!(out.ok, "{}", out.content);
        assert!(out.content.contains("soul/20-档案/日记.md:4  →  file:soul/20-档案/日记.md:4"), "{}", out.content);
        assert!(!out.content.contains("x.bin"), "只收文本文件");
        let open = call(&SoulFile, &env, json!({"ptr": "file:soul/20-档案/日记.md:4"})).await;
        assert!(open.ok, "{}", open.content);
        assert!(open.content.starts_with("第 1–7 行（命中第 4 行）\nsoul/20-档案/日记.md\n"), "{}", open.content);
        assert!(open.content.contains("→ 今天写了传输层拆分"));
        assert!(open.content.contains("  一") && open.content.contains("  七") && !open.content.contains("八"));
        let not_file = call(&SoulFile, &env, json!({"ptr": "墨:1"})).await;
        assert!(!not_file.ok);
        let outside = call(&SoulFile, &env, json!({"ptr": "file:config/link.json:1"})).await;
        assert!(!outside.ok);
    }
}
