//! `soul_echo_search`：按关键词搜过往对话（以及账本、书房），只读。
//!
//! 参照电脑端 AgentSoul 2.5.0 `src/adapters/mcp-tools.mjs` 的 `soul_echo_search`（ECHO 派生索引检索）：
//! 参数 `query`（必填）、`surface`、`limit`（默认 10，上限 50）、`since`/`until`（ISO-8601，含端点）；
//! 返回带门牌的命中（`v4log:<sid>#seq=<n>`）与是否「扫到底」的说明，`readonly: true`。
//!
//! 手机端的数据是 `echo/ngram.rs` 的 2-gram 分片索引（心跳 S2 增量更新，`hub/index/`），所以：
//! - `surface` 换成手机端的三类来源：`sessions`（会话帧）/ `ledger`（账本，门牌 `墨:<行>`）/ `docs`（书房，门牌 `file:<路径>:<行>`），默认 `all`；
//!   电脑端的 `words`/`summaries` 两面、`echoSourceId`、`includeNonDialogue` 在手机端没有对应物，不收；
//! - 另加 `sessionId`：只搜某一个会话；
//! - 打分同 `ngram::search`（整串命中 1 分，否则命中词比例，低于 0.34 不要；分数降序、时间升序）；
//! - 索引不存在或为空时回 ok + 明确提示（心跳还没建索引），不当错误；
//! - 读不到会话原文就只给索引里存的正文片段：命中的原文用 `tool_log_read` 按门牌读；
//! - 账本命中的是导入行时带 `imported: true`；是记忆同步进来的（FFI 15），再带 `origin`（「来自 <电脑名>」）
//!   和原始门牌 `originPtr`（`墨@<电脑名>:<对端行号>`），不会被当成本机自己写的。

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::echo::ngram;
use crate::session::frame::is_session_id;

pub const ECHO_DEFAULT_LIMIT: usize = 10;
pub const ECHO_MAX_LIMIT: usize = 50;
/// 摘要片段最多多少个字符。
pub const SNIPPET_CHARS: usize = 160;
/// 片段里命中位置之前留多少个字符。
const SNIPPET_LEAD: usize = 40;

fn surface_of(source: &str) -> &'static str {
    if source.starts_with("session-") {
        "sessions"
    } else if source == ngram::LEDGER_SOURCE {
        "ledger"
    } else {
        "docs"
    }
}

fn parse_time(args: &Value, key: &str) -> Result<Option<u64>, ToolOutput> {
    match arg_str(args, key).map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => {
            // 允许只写日期（按当天 0 点 UTC 算）
            let parsed = chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp_millis()).ok().or_else(|| {
                chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)).map(|d| d.and_utc().timestamp_millis())
            });
            match parsed {
                Some(ms) => Ok(Some(ms.max(0) as u64)),
                None => Err(ToolOutput::fail(format!("{key} 不是 ISO-8601 时间：{s}"))),
            }
        }
    }
}

fn iso(ms: u64) -> Option<String> {
    if ms == 0 {
        return None;
    }
    chrono::DateTime::from_timestamp_millis(ms as i64).map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

/// 摘要片段：以第一个命中（整串优先，其次任一检索词）为中心截一段，换行压成空格。
fn snippet(text: &str, needle: &str, terms: &[String]) -> String {
    let low = text.to_lowercase();
    let pos = low.find(needle).or_else(|| terms.iter().filter_map(|t| low.find(t.as_str())).min()).unwrap_or(0);
    // 小写后个别字符长度会变，这里按字符数近似换算，越界时夹住
    let chars: Vec<char> = text.chars().collect();
    let at = low[..pos].chars().count().min(chars.len());
    let start = at.saturating_sub(SNIPPET_LEAD);
    let end = chars.len().min(start + SNIPPET_CHARS);
    let mut s: String = chars[start..end].iter().map(|c| if *c == '\n' || *c == '\r' { ' ' } else { *c }).collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

pub struct SoulEchoSearch;
impl Tool for SoulEchoSearch {
    fn name(&self) -> &'static str {
        "soul_echo_search"
    }
    fn description(&self) -> &'static str {
        "回声检索（只读）：按关键词搜过往对话，也可搜账本、书房。连续汉字按 2 字切词、英文数字按词；整串命中记 1 分，否则按命中词比例，低于 0.34 不要。结果带门牌（会话帧 v4log:<会话id>#seq=<n>、账本 墨:<行>、书房 file:<路径>:<行>）和摘要片段；要看会话帧原文用 tool_log_read 读门牌。账本命中如果是从电脑同步来的，带 origin（来自 <电脑名>）和原始门牌 originPtr（墨@<电脑名>:<行>）：那是电脑上的灵魂记下的，不是你自己写的。索引由心跳增量更新，最新几句可能还没进索引。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "query": {"type": "string", "description": "查询串（大小写不敏感）"},
            "surface": {"type": "string", "enum": ["all", "sessions", "ledger", "docs"], "description": "搜哪一类来源（默认 all）：sessions 会话帧 / ledger 账本 / docs 书房"},
            "limit": {"type": "integer", "minimum": 1, "maximum": ECHO_MAX_LIMIT, "description": "最多几条（默认 10，上限 50）"},
            "sessionId": {"type": "string", "description": "只搜这一个会话（s_ 加 16 位十六进制）"},
            "since": {"type": "string", "description": "起始时间 ISO-8601（含）"},
            "until": {"type": "string", "description": "截止时间 ISO-8601（含）"}
        }, "required": ["query"]})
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
            let Some(query) = arg_str(args, "query").map(str::trim).filter(|q| !q.is_empty()) else {
                return ToolOutput::fail("缺少 query");
            };
            let limit = args
                .get("limit")
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
                .filter(|f| f.is_finite())
                .map(|f| f.clamp(1.0, ECHO_MAX_LIMIT as f64) as usize)
                .unwrap_or(ECHO_DEFAULT_LIMIT);
            let surface = arg_str(args, "surface").map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).unwrap_or_else(|| "all".into());
            if !["all", "sessions", "ledger", "docs"].contains(&surface.as_str()) {
                return ToolOutput::fail(format!("不认识的 surface：{surface}（可用 all / sessions / ledger / docs）"));
            }
            let session_filter = arg_str(args, "sessionId").map(str::trim).filter(|s| !s.is_empty());
            if let Some(s) = session_filter
                && !is_session_id(s)
            {
                return ToolOutput::fail(format!("sessionId 不合法：{s}"));
            }
            let (since, until) = match (parse_time(args, "since"), parse_time(args, "until")) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(e), _) | (_, Err(e)) => return e,
            };
            let tokens = ngram::tokenize(query);
            let paths = &ctx.env.paths;
            let meta = ngram::load_meta(paths);
            let shards: usize = meta.sources.values().map(|s| s.shards.len()).sum();
            let units: u64 = meta.sources.values().flat_map(|s| s.shards.iter()).map(|s| s.units).sum();
            let index = json!({"sources": meta.sources.len(), "shards": shards, "units": units});
            let base = json!({"ok": true, "readonly": true, "query": query, "tokens": tokens, "surface": surface, "index": index});
            let with = |extra: Value| {
                let mut b = base.clone();
                if let (Some(o), Value::Object(e)) = (b.as_object_mut(), extra) {
                    o.extend(e);
                }
                ToolOutput::ok(serde_json::to_string_pretty(&b).unwrap_or_default())
            };
            let want_remote = session_filter.is_none()
                && since.is_none()
                && until.is_none()
                && ctx.env.remote_recall.as_ref().is_some_and(|r| r.is_enabled());
            let remote_fut = async {
                if !want_remote {
                    return Vec::new();
                }
                let Some(provider) = ctx.env.remote_recall.as_ref() else {
                    return Vec::new();
                };
                let remote_cancel = ctx.cancel.child_token();
                match tokio::time::timeout(Duration::from_millis(1500), provider.recall(query, limit, &remote_cancel)).await {
                    Ok(items) => items,
                    Err(_) => {
                        remote_cancel.cancel();
                        Vec::new()
                    }
                }
            };
            let local_fut = async {
                if units == 0 || tokens.is_empty() {
                    return Ok(Vec::new());
                }
                ngram::search(paths, query, usize::MAX)
            };
            let (local_res, remote_hits) = tokio::join!(local_fut, remote_fut);
            if units == 0 && remote_hits.is_empty() {
                return with(json!({
                    "indexReady": false,
                    "total": 0,
                    "results": [],
                    "note": "回声索引还没建好或是空的（由心跳增量更新：刚装好、刚导入或还没有对话时会这样）。这不是错误；稍后再查，或先用 tool_log_read 按门牌直接读帧。"
                }));
            }
            if tokens.is_empty() && remote_hits.is_empty() {
                return with(json!({
                    "indexReady": true,
                    "total": 0,
                    "results": [],
                    "note": "查询里没有可检索的词：需要汉字，或至少 2 个字符的英文 / 数字。"
                }));
            }
            let hits = match local_res {
                Ok(h) => h,
                Err(e) => return ToolOutput::fail(format!("读不了回声索引：{e}")),
            };
            let want_source = session_filter.map(|s| format!("session-{s}"));
            let filtered: Vec<ngram::Hit> = hits
                .into_iter()
                .filter(|h| surface == "all" || surface_of(&h.source) == surface)
                .filter(|h| want_source.as_ref().is_none_or(|w| &h.source == w))
                .filter(|h| since.is_none_or(|s| h.t >= s) && until.is_none_or(|u| h.t <= u))
                .collect();
            let needle = query.to_lowercase();
            let mut titles: BTreeMap<String, Option<String>> = BTreeMap::new();
            let sync_state = crate::memsync::load_state(paths);
            let mut combined: Vec<(f64, String, Value, Option<Value>)> = Vec::with_capacity(filtered.len() + remote_hits.len());
            for h in filtered {
                let score = (h.score * 100.0).round() / 100.0;
                let mut r = json!({
                    "ptr": h.ptr,
                    "surface": surface_of(&h.source),
                    "kind": h.kind,
                    "score": score,
                    "snippet": snippet(&h.text, &needle, &tokens),
                });
                if let Some(t) = iso(h.t) {
                    r["time"] = json!(t);
                }
                if let Some((sid, seq)) = h.ptr.strip_prefix("v4log:").and_then(|x| x.split_once("#seq=")) {
                    r["sessionId"] = json!(sid);
                    r["seq"] = json!(seq.parse::<u64>().ok());
                    let title = titles.entry(sid.to_string()).or_insert_with(|| ctx.env.sessions.meta(sid).ok().and_then(|m| m.title)).clone();
                    if let Some(t) = title {
                        r["sessionTitle"] = json!(t);
                    }
                }
                if let Some(n) = h.ptr.strip_prefix("墨:").and_then(|n| n.parse::<u64>().ok()) {
                    let ledger = ctx.env.ledger();
                    if let Some(e) = ledger.get(n).filter(|e| !e.is_local()) {
                        r["imported"] = json!(true);
                        if let (Some(src), Some(line)) = (ledger.sync_source(e), e.legacy_line) {
                            let name = sync_state.peer_name(src);
                            r["origin"] = json!(crate::memsync::origin_text(&name));
                            r["originPtr"] = json!(crate::memsync::origin_ptr(&name, line));
                        }
                    }
                }
                combined.push((h.score, h.ptr, r, None));
            }
            for rh in remote_hits {
                let r_surface = if rh.ptr.starts_with("墨:") || rh.source == "ledger" {
                    "ledger"
                } else if rh.ptr.starts_with("file:") || rh.source == "docs" {
                    "docs"
                } else {
                    "sessions"
                };
                if surface != "all" && r_surface != surface {
                    continue;
                }
                let eff_score = rh.effective_score();
                let score = (eff_score * 100.0).round() / 100.0;
                let origin_tag = if rh.origin.is_empty() { "pc" } else { rh.origin.as_str() };
                // 当轮模型临时可见版（含远端 snippet）
                let mut model_item = json!({
                    "ptr": rh.ptr,
                    "surface": r_surface,
                    "kind": "remote",
                    "score": score,
                    "snippet": rh.snippet,
                    "origin": origin_tag,
                    "authority": "pc",
                    "readonlyRef": true,
                    "channels": rh.channels,
                });
                // P0-22：可落盘净化版——严禁包含远端原文 snippet，仅保留来源限定门牌 ptr、origin 与脱敏最小元信息
                let mut persisted_item = json!({
                    "ptr": rh.ptr,
                    "surface": r_surface,
                    "kind": "remote",
                    "score": score,
                    "origin": origin_tag,
                    "authority": "pc",
                    "readonlyRef": true,
                    "ephemeral": true,
                    "channels": rh.channels,
                });
                if let Some(t) = rh.t {
                    model_item["time"] = json!(t);
                    persisted_item["time"] = json!(t);
                }
                combined.push((eff_score, rh.ptr, model_item, Some(persisted_item)));
            }
            combined.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut seen_ptrs = HashSet::new();
            combined.retain(|(_, ptr, _, _)| seen_ptrs.insert(ptr.clone()));
            let total = combined.len();
            let selected: Vec<(Value, Option<Value>)> = combined.into_iter().take(limit).map(|(_, _, m, p)| (m, p)).collect();
            let has_remote_ephemeral = selected.iter().any(|(_, p)| p.is_some());
            let exhausted = total <= limit;
            let note = if total == 0 {
                "没有命中（索引由心跳增量更新，最新几句可能还没进索引）。".to_string()
            } else if exhausted {
                "全部命中都在这里了（就这份索引而言）。会话帧原文用 tool_log_read 读门牌。".to_string()
            } else {
                format!("还有 {} 条没列出：放大 limit（上限 {ECHO_MAX_LIMIT}），或用 surface / sessionId / since / until 缩小范围。", total - limit)
            };
            if !has_remote_ephemeral {
                let results: Vec<Value> = selected.into_iter().map(|(m, _)| m).collect();
                return with(json!({"indexReady": units > 0 || total > 0, "total": total, "exhausted": exhausted, "results": results, "note": note}));
            }
            let mut model_results = Vec::with_capacity(selected.len());
            let mut persisted_results = Vec::with_capacity(selected.len());
            for (m, p) in selected {
                persisted_results.push(p.unwrap_or_else(|| m.clone()));
                model_results.push(m);
            }
            let make_json = |results: Vec<Value>| {
                let mut b = base.clone();
                if let (Some(o), Value::Object(e)) = (
                    b.as_object_mut(),
                    json!({"indexReady": units > 0 || total > 0, "total": total, "exhausted": exhausted, "results": results, "note": note}),
                ) {
                    o.extend(e);
                }
                serde_json::to_string_pretty(&b).unwrap_or_default()
            };
            ToolOutput::ok_ephemeral(make_json(model_results), make_json(persisted_results))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::ledger::AppendRequest;
    use crate::session::FrameType;
    use crate::tools::files::tests::env;
    use crate::tools::{ToolEnv, ToolRegistry};
    use serde_json::Map;
    use tokio_util::sync::CancellationToken;

    async fn call(env: &ToolEnv, args: Value) -> ToolOutput {
        let reg = ToolRegistry::standard();
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        reg.get("soul_echo_search").unwrap().run(&args, &ctx).await
    }

    fn say(env: &ToolEnv, sid: &str, kind: FrameType, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        env.sessions.append(sid, kind, m).unwrap();
    }

    fn parse(r: &ToolOutput) -> Value {
        assert!(r.ok, "{r:?}");
        serde_json::from_str(&r.content).unwrap()
    }

    #[tokio::test]
    async fn hits_with_ptrs_and_filters() {
        let (_d, env) = env();
        let a = env.sessions.create(Some("架构讨论")).unwrap().id;
        let b = env.sessions.create(None).unwrap().id;
        say(&env, &a, FrameType::User, "传输层拆分这件事还没定");
        say(&env, &a, FrameType::Assistant, "好，先记下传输层的方案");
        say(&env, &a, FrameType::User, "说点别的：今天下雨");
        say(&env, &b, FrameType::User, &format!("{}另一个会话也聊到传输层拆分{}", "前情".repeat(60), "后话".repeat(100)));
        let req = AppendRequest { entry_type: "fact".into(), text: "决定：传输层拆分按两步走".into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
        env.ledger().append(req).unwrap();
        ngram::update(&env.paths, &env.sessions).unwrap();

        let v = parse(&call(&env, json!({"query": "传输层拆分"})).await);
        assert_eq!(v["indexReady"], true);
        assert_eq!(v["readonly"], true);
        let res = v["results"].as_array().unwrap();
        assert!(res.len() >= 3, "{v}");
        assert_eq!(v["total"].as_u64().unwrap() as usize, res.len());
        assert_eq!(v["exhausted"], true);
        let first_a = res.iter().find(|r| r["sessionId"] == a.as_str()).unwrap();
        assert_eq!(first_a["ptr"], format!("v4log:{a}#seq=1"));
        assert_eq!(first_a["seq"], 1);
        assert_eq!(first_a["surface"], "sessions");
        assert_eq!(first_a["sessionTitle"], "架构讨论");
        assert_eq!(first_a["score"], 1.0);
        assert!(first_a["time"].as_str().unwrap().ends_with('Z'));
        assert!(res.iter().any(|r| r["ptr"].as_str().unwrap().starts_with("墨:")), "{v}");
        // 长正文：片段以命中为中心、有长度上限
        let long = res.iter().find(|r| r["sessionId"] == b.as_str()).unwrap()["snippet"].as_str().unwrap().to_string();
        assert!(long.starts_with('…') && long.ends_with('…') && long.contains("传输层拆分"), "{long}");
        assert!(long.chars().count() <= SNIPPET_CHARS + 2);

        // surface、sessionId、limit
        let v = parse(&call(&env, json!({"query": "传输层拆分", "surface": "ledger"})).await);
        assert!(v["results"].as_array().unwrap().iter().all(|r| r["surface"] == "ledger" && r["ptr"].as_str().unwrap().starts_with("墨:")));
        assert_eq!(v["total"], 1);
        let v = parse(&call(&env, json!({"query": "传输层", "sessionId": b})).await);
        assert!(v["results"].as_array().unwrap().iter().all(|r| r["sessionId"] == b.as_str()));
        assert_eq!(v["total"], 1);
        let v = parse(&call(&env, json!({"query": "传输层拆分", "limit": 1})).await);
        assert_eq!(v["results"].as_array().unwrap().len(), 1);
        assert_eq!(v["exhausted"], false);
        let v = parse(&call(&env, json!({"query": "传输层拆分", "limit": 999})).await);
        assert!(v["results"].as_array().unwrap().len() <= ECHO_MAX_LIMIT);
        // 时间过滤：未来的 since 一条都不剩
        let v = parse(&call(&env, json!({"query": "传输层拆分", "since": "2999-01-01T00:00:00Z"})).await);
        assert_eq!(v["total"], 0);
        let v = parse(&call(&env, json!({"query": "传输层拆分", "until": "2999-01-01"})).await);
        assert!(v["total"].as_u64().unwrap() >= 3);
        // 没命中
        let v = parse(&call(&env, json!({"query": "量子纠缠"})).await);
        assert_eq!((v["total"].as_u64(), v["results"].as_array().map(Vec::len)), (Some(0), Some(0)));
        // 参数不合法
        assert!(!call(&env, json!({"query": "  "})).await.ok);
        assert!(!call(&env, json!({"query": "x", "surface": "words"})).await.ok);
        assert!(!call(&env, json!({"query": "x", "since": "昨天"})).await.ok);
        assert!(!call(&env, json!({"query": "x", "sessionId": "../x"})).await.ok);
    }

    /// 记忆同步进来的账本行：命中时带「来自 <电脑名>」和原始门牌 `墨@<电脑名>:<对端行号>`；
    /// 电脑名没记下时退回 `sync:<前 8 位>`；本机行不带这些字段。
    #[tokio::test]
    async fn synced_ledger_hits_carry_origin() {
        use crate::memsync::{FORMAT, MemsyncState, PeerState, SyncOrigin, SyncPage, SyncRow, save_state};
        let (_d, env) = env();
        let req = AppendRequest { entry_type: "fact".into(), text: "本机记下：番茄炒蛋要先炒蛋".into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
        env.ledger().append(req).unwrap();
        let (me, pc, other) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
        let page = |from: &str, row: u64, text: &str| {
            let mut r = SyncRow { row, t: "2026-12-10T10:00:00+08:00".into(), entry_type: "fact".into(), text: text.into(), reference: None, feel: None, by: None, audience: "self".into(), scene: "direct".into(), hash: String::new() };
            r.hash = r.computed_hash();
            let p = SyncPage { format: FORMAT.into(), origin: SyncOrigin { instance_id: from.into(), kind: "desktop".into(), label: None, first_row_hash: "e".repeat(64) }, after: row - 1, next: row, has_more: false, rows: vec![r], skipped: vec![], filtered: 0 };
            (serde_json::to_vec(&p).unwrap(), p)
        };
        let (raw, p) = page(&pc, 42, "电脑记下：番茄炒蛋要少放糖");
        env.ledger().import_sync_page(&raw, &p, &me, &[]).unwrap();
        let (raw, p) = page(&other, 7, "另一台：番茄炒蛋配米饭");
        env.ledger().import_sync_page(&raw, &p, &me, &[]).unwrap();
        let mut st = MemsyncState::default();
        st.peers.insert(pc.clone(), PeerState { label: Some("书房电脑".into()), ..Default::default() });
        save_state(&env.paths, &st).unwrap();
        ngram::update(&env.paths, &env.sessions).unwrap();

        let v = parse(&call(&env, json!({"query": "番茄炒蛋", "surface": "ledger"})).await);
        let res = v["results"].as_array().unwrap();
        assert_eq!(res.len(), 3, "{v}");
        let by_text = |needle: &str| res.iter().find(|r| r["snippet"].as_str().unwrap().contains(needle)).unwrap().clone();
        let local = by_text("先炒蛋");
        assert!(local.get("origin").is_none() && local.get("originPtr").is_none() && local.get("imported").is_none(), "{local}");
        let synced = by_text("少放糖");
        assert_eq!((synced["origin"].as_str(), synced["originPtr"].as_str(), synced["imported"].as_bool()), (Some("来自 书房电脑"), Some("墨@书房电脑:42"), Some(true)));
        assert!(synced["ptr"].as_str().unwrap().starts_with("墨:"), "本机门牌照旧");
        let unnamed = by_text("配米饭");
        assert_eq!((unnamed["origin"].as_str(), unnamed["originPtr"].as_str()), (Some("来自 sync:cccccccc"), Some("墨@sync:cccccccc:7")));
    }

    #[tokio::test]
    async fn empty_index_gives_hint_not_error() {
        let (_d, env) = env();
        let v = parse(&call(&env, json!({"query": "传输层"})).await);
        assert_eq!(v["indexReady"], false);
        assert_eq!(v["results"], json!([]));
        assert!(v["note"].as_str().unwrap().contains("还没建好"));
        // 有会话但索引还没跑过：一样
        let sid = env.sessions.create(None).unwrap().id;
        say(&env, &sid, FrameType::User, "传输层");
        assert_eq!(parse(&call(&env, json!({"query": "传输层"})).await)["indexReady"], false);
        // 查询里没有可检索的词
        ngram::update(&env.paths, &env.sessions).unwrap();
        let v = parse(&call(&env, json!({"query": "a"})).await);
        assert_eq!(v["indexReady"], true);
        assert!(v["note"].as_str().unwrap().contains("没有可检索的词"));
        // 登记：只读、可并发、L1
        let reg = ToolRegistry::standard();
        let t = reg.get("soul_echo_search").unwrap();
        assert!(t.read_only_ok(&json!({})) && t.parallel_safe(&json!({})));
        assert_eq!(reg.required_level("soul_echo_search", &json!({"query": "x"})), Level::L1);
    }
}
