//! `soul_recall`：按关键词检索历史会话帧（跨会话、原文级），每条命中可带前后几帧。
//!
//! 照电脑端 AgentSoul `src/adapters/mcp-tools.mjs` 的 `soul_recall`：参数 `query`（必填）、`limit`（默认 20，上限 200）、
//! `session`（只搜一个会话）、`context`（每条命中前后各带几帧，0–10，默认 0）；输出是文本：
//! 每条命中一行 `[门牌] (帧类型) 正文前 300 字`，前后文缩进一行 `  ↑ #seq (类型) 前 160 字` / `  ↓ …`。
//!
//! - 检索走 2-gram 索引（`search_opts`，打分同电脑端会话检索：整串命中 1 分，否则按命中词比例，低于 0.34 不要），
//!   并补扫每个会话索引游标之后、还没进索引的尾帧（`fresh`）：**刚说过的话也能搜到**；
//! - 前后文走 [`crate::echo::open::open_ptr`]，和 `soul_frame` 看到的是同一份原文；
//! - 只读、可并发，整体只读时也能用。
//!
//! 与电脑端的偏离：
//! - 命中行用可回取的门牌 `v4log:<会话>#seq=<n>`（电脑端写 `<会话>#<seq>`），拿去直接给 `soul_frame`；
//! - `session` 不合法时明确报错（电脑端照搜，搜不到）；
//! - 前后文的跨帧读取在归档区也成立（会话先找活动区、再找归档区）。

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::echo::ngram::{SearchOpts, Surface, search_opts};
use crate::echo::open::open_ptr;
use crate::session::frame::is_session_id;

pub const RECALL_DEFAULT_LIMIT: usize = 20;
pub const RECALL_MAX_LIMIT: usize = 200;
pub const RECALL_MAX_CONTEXT: usize = 10;

fn head(s: &str, n: usize) -> String {
    s.chars().take(n).map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect()
}

fn seq_of(ptr: &str) -> Option<u64> {
    ptr.rsplit_once("#seq=").and_then(|(_, s)| s.parse().ok())
}

pub struct SoulRecall;
impl Tool for SoulRecall {
    fn name(&self) -> &'static str {
        "soul_recall"
    }
    fn description(&self) -> &'static str {
        "按关键词检索历史对话（只读，跨会话、跨帧，原文级），刚说过、还没进索引的话也能搜到。返回命中的帧和它的门牌 v4log:<会话>#seq=<n>；context 给每条命中带前后几帧（0–10）。要看整帧原文把门牌交给 soul_frame。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "query": {"type": "string", "description": "关键词"},
            "limit": {"type": "integer", "minimum": 1, "maximum": RECALL_MAX_LIMIT, "description": "最多几条（默认 20）"},
            "session": {"type": "string", "description": "只搜这一个会话"},
            "context": {"type": "integer", "minimum": 0, "maximum": RECALL_MAX_CONTEXT, "description": "每条命中前后各带几帧（默认 0）"}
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
            let num = |key: &str| args.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))).filter(|f| f.is_finite());
            let limit = num("limit").filter(|f| *f >= 1.0).map(|f| (f as usize).min(RECALL_MAX_LIMIT)).unwrap_or(RECALL_DEFAULT_LIMIT);
            let radius = num("context").map(|f| f.floor().clamp(0.0, RECALL_MAX_CONTEXT as f64) as usize).unwrap_or(0);
            let session = arg_str(args, "session").map(str::trim).filter(|s| !s.is_empty());
            if let Some(s) = session
                && !is_session_id(s)
            {
                return ToolOutput::fail(format!("session 不合法：{s}（s_ 加 16 位十六进制）"));
            }
            let env = ctx.env;
            let opts = SearchOpts { surfaces: &[Surface::Sessions], session, limit, fresh: true, ..Default::default() };
            let hits = match search_opts(&env.paths, query, &opts) {
                Ok(h) => h,
                Err(e) => return ToolOutput::fail(format!("读不了索引：{e}")),
            };
            // CRAG 弃权门控（K-13）：搜到的都对不上就弃权，不把噪音交给模型；元认知盲区（K-14）同时登记 / 解盲
            let gate = crate::echo::ngram::gate(query, &hits, None);
            let advisory = crate::echo::blindspot::observe(&env.paths, !env.whole_read_only, query, &gate, hits.first().map(|h| h.ptr.as_str()));
            let tip = advisory.map(|a| format!("\n{a}")).unwrap_or_default();
            if hits.is_empty() {
                return ToolOutput::ok(format!("没有命中「{query}」{tip}"));
            }
            if gate.verdict == crate::echo::crag::Verdict::Abstain {
                return ToolOutput::ok(format!(
                    "「{query}」没有足够可靠的命中，已弃权（{}）。换更精确的说法或专有名词再查；确实没有就照实说不记得。{tip}",
                    gate.reason.unwrap_or_default()
                ));
            }
            let ledger = env.ledger();
            let mut lines = Vec::new();
            for h in hits.iter().take(limit) {
                lines.push(format!("[{}] ({}) {}", h.ptr, h.kind, head(&h.text, 300)));
                if radius == 0 {
                    continue;
                }
                let Some(hit_seq) = seq_of(&h.ptr) else { continue };
                let Ok(o) = open_ptr(&env.paths, &env.sessions, &ledger, &h.ptr, radius) else { continue };
                for s in o.segments.iter().filter(|s| !s.focus) {
                    let Some(seq) = seq_of(&s.ptr) else { continue };
                    let mark = if seq < hit_seq { "  ↑" } else { "  ↓" };
                    let kind = s.label.split(" · ").nth(1).unwrap_or("");
                    lines.push(format!("{mark} #{seq} ({kind}) {}", head(&s.text, 160)));
                }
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
    use crate::echo::ngram;
    use crate::session::FrameType;
    use crate::tools::ToolEnv;
    use crate::tools::files::tests::env;

    async fn call(env: &ToolEnv, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        SoulRecall.run(&args, &ctx).await
    }

    fn say(env: &ToolEnv, sid: &str, kind: FrameType, text: &str) {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        env.sessions.append(sid, kind, m).unwrap();
    }

    #[tokio::test]
    async fn finds_indexed_and_fresh_frames_with_context() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        say(&env, &sid, FrameType::User, "先聊点别的");
        say(&env, &sid, FrameType::Assistant, "番茄炒蛋要先炒蛋");
        say(&env, &sid, FrameType::User, "然后呢");
        ngram::update(&env.paths, &env.sessions).unwrap();
        // 建完索引之后才说的：只能靠尾帧补扫
        say(&env, &sid, FrameType::User, "番茄最后放");
        let out = call(&env, json!({"query": "番茄", "context": 1})).await;
        assert!(out.ok, "{}", out.content);
        assert!(out.content.contains(&format!("[v4log:{sid}#seq=2] (assistant) 番茄炒蛋要先炒蛋")), "{}", out.content);
        assert!(out.content.contains(&format!("[v4log:{sid}#seq=4] (user) 番茄最后放")), "尾帧也要搜到：{}", out.content);
        assert!(out.content.contains("  ↑ #1 (user) 先聊点别的"), "{}", out.content);
        assert!(out.content.contains("  ↓ #3 (user) 然后呢"), "{}", out.content);
    }

    #[tokio::test]
    async fn session_filter_limit_and_misses() {
        let (_d, env) = env();
        let a = env.sessions.create(None).unwrap().id;
        let b = env.sessions.create(None).unwrap().id;
        say(&env, &a, FrameType::User, "旅行计划去海边");
        say(&env, &b, FrameType::User, "旅行计划去山里");
        let only_b = call(&env, json!({"query": "旅行计划", "session": b})).await;
        assert!(only_b.content.contains(&b) && !only_b.content.contains(&a), "{}", only_b.content);
        let one = call(&env, json!({"query": "旅行计划", "limit": 1})).await;
        assert_eq!(one.content.lines().count(), 1, "{}", one.content);
        let miss = call(&env, json!({"query": "完全不相干的词语"})).await;
        assert!(miss.content.starts_with("没有命中"));
        assert!(!call(&env, json!({"query": "x", "session": "../etc"})).await.ok);
        assert!(!call(&env, json!({})).await.ok);
    }
}
