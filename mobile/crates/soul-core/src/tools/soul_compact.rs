//! `soul_compact`：压缩当前会话（规则版，不调模型），回合结束后生效。完整性-内核 T-36。
//!
//! 电脑端（`src/adapters/mcp-tools.mjs` 的同名工具）：`compactRange(store, session, {start, end, format: thread-timeline-v1})`，
//! 当场生成带门牌的压缩帧，不依赖模型。手机端的偏离：
//! - **回合结束后才压**：工具是在回合里被调用的，回合循环还在往同一个会话写帧，当场压会和它抢。所以这里只在
//!   [`super::post_turn::PostTurnQueue`] 登记，运行时在回合跑完、增量索引之前执行；那时这个会话要是又有回合在跑、
//!   或者正在换气，就跳过（和手动换气同一套忙碌判定）。
//! - **只压当前会话**：给了别的 `session` 报错；不支持 `start` / `end`，按换气设置压整段、保留热尾（同手动换气，
//!   原因记 `tool-soul-compact`，帧数不够也压）。
//! - 原帧不删，检查点帧里带被压区间的门牌，`soul_frame` / `soul_echo_open` 照样能回取。
//!
//! 登记 L1：效果等同运行时自己做的换气，不删原文、不动账本和书房；整体只读时拒绝。

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::post_turn::PostTurn;
use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;

pub struct SoulCompact;

impl Tool for SoulCompact {
    fn name(&self) -> &'static str {
        "soul_compact"
    }
    fn description(&self) -> &'static str {
        "压缩当前会话（规则版，不调模型）：本回合结束后执行，下一轮生效。按换气设置压掉较早的一段、保留最近的热尾，写一帧带门牌的检查点；被压的原帧不删，按门牌（soul_frame / soul_echo_open）照样能取回原文。只压当前会话，不支持 start / end；到时会话正忙（别的回合在跑、正在换气）就跳过。上下文快满、又不想等自动换气时用。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "session": {"type": "string", "description": "只能是当前会话（不给就是当前会话）"}
        }})
    }
    fn level(&self) -> Level {
        Level::L1
    }
    fn parallel_safe(&self, _: &Value) -> bool {
        true
    }
    fn read_only_ok(&self, _: &Value) -> bool {
        false
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let me = ctx.session_id;
            if let Some(s) = arg_str(args, "session").map(str::trim).filter(|s| !s.is_empty())
                && s != me
            {
                return ToolOutput::fail(format!("只能压当前会话（{me}），不能压别的会话（{s}）"));
            }
            if args.get("start").is_some() || args.get("end").is_some() {
                return ToolOutput::fail("手机端不支持 start / end：按换气设置压当前会话较早的一段、保留最近的热尾。去掉这两个参数再调");
            }
            if ctx.env.whole_read_only {
                return ToolOutput::fail("整体只读：现在不能压缩会话");
            }
            if !ctx.env.sessions.exists(me) {
                return ToolOutput::fail(format!("会话不存在：{me}"));
            }
            if !ctx.env.post_turn.push(me, PostTurn::CompactRules) {
                return ToolOutput::ok(format!("这一轮已经登记过了：本回合结束后会压缩当前会话 {me}，不用重复登记。"));
            }
            ToolOutput::ok(format!(
                "已登记：本回合结束后用规则压缩当前会话 {me}（不调模型），下一轮生效。\n\
                 - 压缩比例和保留的热尾帧数照换气设置；帧数不够也压（热尾减半）。\n\
                 - 压完写一帧检查点，里面带被压区间的门牌；原帧不删，按门牌能取回原文。\n\
                 - 到时这个会话还有别的回合在跑、或者正在换气，这次就跳过。"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::session::FrameType;
    use crate::tools::ToolEnv;
    use crate::tools::files::tests::env;
    use tokio_util::sync::CancellationToken;

    async fn call(env: &ToolEnv, sid: &str, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: sid, call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        SoulCompact.run(&args, &ctx).await
    }

    fn say(env: &ToolEnv, sid: &str, kind: FrameType, text: &str) {
        let mut m = serde_json::Map::new();
        m.insert("text".into(), json!(text));
        env.sessions.append(sid, kind, m).unwrap();
    }

    fn new_session(env: &ToolEnv) -> String {
        let sid = env.sessions.create(None).unwrap().id;
        say(env, &sid, FrameType::User, "你好");
        sid
    }

    #[tokio::test]
    async fn registers_once_for_current_session_only() {
        let (_d, env) = env();
        let sid = new_session(&env);
        let before = env.sessions.load(&sid).unwrap().len();
        let r = call(&env, &sid, json!({})).await;
        assert!(r.ok && r.content.starts_with("已登记") && r.content.contains(&sid), "{r:?}");
        assert_eq!(env.post_turn.pending(&sid), vec![PostTurn::CompactRules]);
        // 重复登记：照样成功，但只排一次
        let r = call(&env, &sid, json!({"session": sid})).await;
        assert!(r.ok && r.content.contains("已经登记过了"), "{r:?}");
        assert_eq!(env.post_turn.pending(&sid).len(), 1);
        // 不当场压：会话帧数没变
        assert_eq!(env.sessions.load(&sid).unwrap().len(), before, "只登记，不动帧");
    }

    #[tokio::test]
    async fn rejects_other_sessions_ranges_and_read_only() {
        let (_d, mut env) = env();
        let sid = new_session(&env);
        let r = call(&env, &sid, json!({"session": "s_00000000000000ff"})).await;
        assert!(!r.ok && r.content.contains("只能压当前会话"), "{r:?}");
        for args in [json!({"start": 1}), json!({"end": 9}), json!({"start": 1, "end": 2})] {
            let r = call(&env, &sid, args).await;
            assert!(!r.ok && r.content.contains("不支持 start / end"), "{r:?}");
        }
        let r = call(&env, "s_00000000000000ee", json!({})).await;
        assert!(!r.ok && r.content.contains("会话不存在"), "{r:?}");
        env.whole_read_only = true;
        let r = call(&env, &sid, json!({})).await;
        assert!(!r.ok && r.content.contains("整体只读"), "{r:?}");
        assert!(env.post_turn.pending(&sid).is_empty(), "失败的调用什么都不登记");
        assert_eq!(SoulCompact.level(), Level::L1);
        assert!(!SoulCompact.read_only_ok(&json!({})) && SoulCompact.parallel_safe(&json!({})));
    }

    /// 运行时取出来以后照 `compact_options` 用规则压：帧数够时真的写出检查点。
    #[test]
    fn queued_compaction_runs_with_rules() {
        let (_d, env) = env();
        let sid = env.sessions.create(None).unwrap().id;
        for i in 0..40 {
            let (ty, text) = if i % 2 == 0 { (FrameType::User, format!("第 {i} 句：今天聊了模块 A 的日志。")) } else { (FrameType::Assistant, format!("第 {i} 句：收到，记下了。")) };
            say(&env, &sid, ty, &text);
        }
        assert!(env.post_turn.push(&sid, PostTurn::CompactRules));
        for a in env.post_turn.take(&sid) {
            assert_eq!(a, PostTurn::CompactRules);
            let out = crate::compact::compact_session_rules(&env.sessions, &sid, &super::super::post_turn::compact_options(0.5, 12), 1_765_000_000_000).unwrap();
            assert!(out.compacted, "{out:?}");
            assert_eq!(out.reason, super::super::post_turn::COMPACT_REASON);
        }
        assert!(env.post_turn.pending(&sid).is_empty());
    }
}
