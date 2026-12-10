//! `soul_self`：SELF 装配体检，照电脑端 AgentSoul `src/adapters/mcp-tools.mjs` 的 `soul_self`（判据在 `src/tools/self.mjs`）。
//!
//! - 判据在 [`crate::doctor::p4::audit_self`]（体检项 `self` 也用同一份）：⓪ 这一页在哪、① 没有「详见某某」的指向、
//!   ② 没超预算、③ 活体段是自动生成的；
//! - 输出同电脑端的行格式：第一行是结论代码，第二行是提示，之后每条判据一行 `[✓]` / `[✗]`；没检查的判据单列「跳过」。
//! - 只读、可并发，整体只读时也能用；不写 SELF.md。
//!
//! 与电脑端的偏离：
//! - 不收 `file` 参数：手机端的 SELF 固定由 `hub/SELF.src.md` + `USER.md` + `MEMORY.md` 装配，查的是装配结果，不读任意路径；
//! - `budget` 只能往严里调（超过装配上限 12288 时按 12288 算），电脑端可以调大；
//! - 判据③的手机端口径见 `audit_self_text` 的说明（没有活体段算过，有手写活体段才不过）；
//! - 每条判据下面多列出明细（哪一行有指向、字节数），电脑端只列标题和理由。

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput};
use crate::capability::Level;
use crate::doctor::p4::audit_self;

pub struct SoulSelf;
impl Tool for SoulSelf {
    fn name(&self) -> &'static str {
        "soul_self"
    }
    fn description(&self) -> &'static str {
        "SELF 装配体检（只读）：检查自我层有没有被静默丢掉：装配出来是不是空的 / 有没有「详见某某」这种指向会消失的地方 / 超没超 12288 字节预算 / 有没有手写的活体段。时间、未结这类每轮在变的信息由回合包尾自动生成，不该手写进 SELF。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "budget": {"type": "integer", "minimum": 1, "description": "字节预算（只能比 12288 更严）"}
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
            let budget = args
                .get("budget")
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
                .filter(|f| f.is_finite() && *f >= 1.0)
                .map(|f| f as usize)
                .unwrap_or(0);
            let a = audit_self(&ctx.env.paths, budget);
            let mut lines = vec![format!("{}  hub/SELF.md（{} / {} 字节，{}%）", a.code, a.bytes, a.budget, a.pct), a.hint.clone()];
            for c in &a.checks {
                lines.push(format!("  [{}] {}  {}", if c.ok { "✓" } else { "✗" }, c.title, c.why));
                for d in &c.detail {
                    lines.push(format!("      {d}"));
                }
            }
            if !a.skipped.is_empty() {
                lines.push(format!("  跳过：{}  ← 没检查不等于通过", a.skipped.join(",")));
            }
            ToolOutput::ok(lines.join("\n"))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::tools::files::tests::env;

    async fn call(env: &crate::tools::ToolEnv, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        SoulSelf.run(&args, &ctx).await
    }

    #[tokio::test]
    async fn empty_self_reports_missing_and_skipped() {
        let (_d, env) = env();
        let out = call(&env, json!({})).await;
        assert!(out.ok);
        assert!(out.content.starts_with("MISSING"), "{}", out.content);
        assert!(out.content.contains("跳过：links,budget,live"), "{}", out.content);
    }

    #[tokio::test]
    async fn flags_link_and_tightened_budget() {
        let (_d, env) = env();
        fs::create_dir_all(env.paths.hub()).unwrap();
        fs::write(env.paths.hub().join("SELF.src.md"), "# 我\n做事规矩详见 rules.md\n").unwrap();
        let out = call(&env, json!({"budget": 10})).await;
        assert!(out.content.starts_with("ISSUES"), "{}", out.content);
        assert!(out.content.contains("[✗] ① 没有「详见某某」的指向"), "{}", out.content);
        assert!(out.content.contains("2: 做事规矩详见 rules.md"), "{}", out.content);
        assert!(out.content.contains("[✗] ② 没超预算"), "{}", out.content);
        // SELF.md 不会被写
        assert!(!env.paths.hub().join("SELF.md").exists());
    }

    #[tokio::test]
    async fn clean_self_is_ok() {
        let (_d, env) = env();
        fs::create_dir_all(env.paths.hub()).unwrap();
        fs::write(env.paths.hub().join("SELF.src.md"), "# 我\n我叫小墨。\n").unwrap();
        let out = call(&env, json!({})).await;
        assert!(out.content.starts_with("OK"), "{}", out.content);
        assert!(!out.content.contains("[✗]"), "{}", out.content);
    }
}
