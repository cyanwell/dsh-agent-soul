//! 包尾前缀基准（移植仓库 `tools/harness-tail-prefix-bench.mjs`）：模拟一个多步多回合会话，
//! 统计相邻两次上传报文的「公共前缀字节占比」（= 下一次请求能命中前缀缓存的上限）。
//!
//! ```text
//! cargo run -p soul-core --example tail_prefix_bench
//! ```
//!
//! - 真 `AgentLoop`，LLM 是按剧本回复的 `ScriptedLlm`（剧本与仓库一致：回合 1 读 4 段 + 收尾；回合 2 同参轮询两次、
//!   中途插话纠偏、再读一段 + 收尾；回合 3 直接回答）；
//! - 每回合都变的临时注入：时空运行态（时钟）、本轮运行时上下文、第 1 步的提供者段（模拟记忆召回）、
//!   步数近限提醒、换策略提醒、插话纠偏；
//! - 口径同仓库：报文按 OpenAI 协议序列化（tools + messages，包尾是最后一条 user），公共前缀按 UTF-8 字节计，
//!   ratio = 公共前缀 / 本次请求，reuse = 公共前缀 / 上一次请求。
//! - 验收：全部相邻请求的加权 ratio ≥ 90%（不达标时退出码为 1）。

use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use soul_core::agent::tail::{TailOutput, TailProvider, TailQuery};
use soul_core::agent::{AgentLoop, LlmUsage, LoopConfig, Phase, Script, ScriptedLlm, SystemPrompt, ToolNote, TurnInput, TurnIo};
use soul_core::agent::{ApprovalAsk, ApprovalReply, AskReply, AskRequest};
use soul_core::capability::{Level, TicketGate};
use soul_core::session::SessionStore;
use soul_core::tools::{Tool, ToolCtx, ToolEnv, ToolOutput, ToolRegistry};
use tokio_util::sync::CancellationToken;

const PASS_RATIO: f64 = 0.90;

fn chunk_text(i: u64) -> String {
    (1..=24).map(|k| format!("[chunk {i}] line {k}: module=A cache=hit latency={}ms status=ok", (i * 7 + k) % 97)).collect::<Vec<_>>().join("\n")
}

fn self_skeleton() -> String {
    let mut v = vec!["# SELF".to_string(), "我是长期存在的助手，说话直接、做事先核对证据。".to_string()];
    for i in 1..=60 {
        v.push(format!("- 约定 {i}：遇到第 {i} 类情况先查门牌原文，再下结论；不确定就明说不确定，不编造。"));
    }
    v.join("\n")
}

const EXTRA: [&str; 12] = [
    "soul_echo_search", "soul_echo_open", "soul_ledger_x", "soul_frame", "soul_query", "soul_grep", "soul_self", "soul_context", "list_dir_x",
    "grep_files", "workspace_status", "run_shell",
];

struct Fixed {
    name: &'static str,
    desc: &'static str,
    params: Value,
    kind: u8, // 0 = 固定回 {"ok":true}，1 = read_chunk，2 = poll_job
    steers: Arc<Mutex<Vec<String>>>,
    steer_sent: Arc<Mutex<bool>>,
}

impl Tool for Fixed {
    fn name(&self) -> &'static str {
        self.name
    }
    fn description(&self) -> &'static str {
        self.desc
    }
    fn parameters(&self) -> Value {
        self.params.clone()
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
    fn run<'a>(&'a self, args: &'a Value, _ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            match self.kind {
                1 => ToolOutput::ok(chunk_text(args["i"].as_u64().unwrap_or(0))),
                2 => {
                    let mut sent = self.steer_sent.lock().unwrap();
                    if !*sent {
                        *sent = true;
                        self.steers.lock().unwrap().push("改为只看接口层，别再读实现细节。".into());
                    }
                    ToolOutput::ok("job b: running（进度不变）")
                }
                _ => ToolOutput::ok("{\"ok\":true}"),
            }
        })
    }
}

struct BenchIo {
    steers: Arc<Mutex<Vec<String>>>,
}

impl TurnIo for BenchIo {
    fn phase(&self, _: Phase) {}
    fn text(&self, _: &str) {}
    fn reasoning(&self, _: &str) {}
    fn tool(&self, _: ToolNote) {}
    fn usage(&self, _: LlmUsage, _: u32) {}
    fn ask_user<'a>(&'a self, _: AskRequest) -> BoxFuture<'a, AskReply> {
        Box::pin(async { AskReply::Dismissed })
    }
    fn request_approval<'a>(&'a self, _: ApprovalAsk) -> BoxFuture<'a, ApprovalReply> {
        Box::pin(async { ApprovalReply::Denied })
    }
    fn take_steers(&self) -> Vec<String> {
        std::mem::take(&mut *self.steers.lock().unwrap())
    }
}

/// 模拟记忆召回：每回合第 1 步给一段随回合变化的链。
struct Recall {
    turn: Arc<Mutex<u32>>,
}

impl TailProvider for Recall {
    fn id(&self) -> &str {
        "hmm-recall"
    }
    fn collect<'a>(&'a self, q: &'a TailQuery) -> BoxFuture<'a, Result<Option<TailOutput>, String>> {
        Box::pin(async move {
            let v = *self.turn.lock().unwrap();
            Ok(Some(TailOutput::Section {
                id: Some("hmm-chain".into()),
                title: None,
                text: format!(
                    "===== ECHO 动态推理链（chain-bench · 阶段 v{v}） =====\n主证据门牌：log:{}#seq={}（装载权重 0.9{v}）\n可追溯推理链：\n  1. [轮#{v}] w:{v} log:{}#seq={}",
                    q.session_id,
                    v * 3,
                    q.session_id,
                    v * 3
                ),
            }))
        })
    }
}

/// 按线上报文的样子序列化（同 soul-llm `append_tail`）：最后一条正文是纯文字的 user 时，包尾并进它的文字
/// （隔一个空行），否则单独一条 user 接在最后。
fn wire(req: &soul_core::agent::LlmRequest) -> String {
    let mut msgs = req.messages.clone();
    if let Some(t) = &req.tail {
        match msgs.last_mut() {
            Some(last) if last["role"] == "user" && last["content"].is_string() => {
                let base = last["content"].as_str().unwrap_or("").to_string();
                last["content"] = Value::String(if base.is_empty() { t.clone() } else { format!("{base}\n\n{t}") });
            }
            _ => msgs.push(json!({"role": "user", "content": t})),
        }
    }
    let tools: Vec<Value> = req.tools.clone();
    format!("{}{}", soul_core::agent::context::canonical_json(&Value::Array(tools)), serde_json::to_string(&msgs).unwrap())
}

fn common_prefix_bytes(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count()
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let dir = tempfile::tempdir().expect("临时目录");
    let paths = soul_core::paths::Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
    let ledger = soul_core::ledger::Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
    let sessions = Arc::new(SessionStore::new(paths.clone()));
    let sid = sessions.create(Some("tail bench")).unwrap().id;

    let steers = Arc::new(Mutex::new(Vec::new()));
    let steer_sent = Arc::new(Mutex::new(false));
    let mk = |name: &'static str, desc: String, params: Value, kind: u8| -> Arc<dyn Tool> {
        Arc::new(Fixed { name, desc: Box::leak(desc.into_boxed_str()), params, kind, steers: steers.clone(), steer_sent: steer_sent.clone() })
    };
    let mut reg = ToolRegistry::new();
    reg.register(mk("read_chunk", "读一段模块日志".into(), json!({"type": "object", "properties": {"i": {"type": "integer"}}}), 1));
    reg.register(mk("poll_job", "查看后台任务进度".into(), json!({"type": "object", "properties": {"job": {"type": "string"}}}), 2));
    for (idx, name) in EXTRA.iter().enumerate() {
        let desc = format!("示例工具 {name}：{}", "按参数读取或检索会话、记忆、工作区里的内容，返回结构化 JSON，失败时给出可读原因。".repeat(3));
        let params = json!({"type": "object", "properties": {
            "query": {"type": "string", "description": "检索词或门牌（log:<会话>#seq=<n>）"},
            "limit": {"type": "integer", "description": format!("最多返回条数，默认 {}", 10 + idx)},
            "scope": {"type": "string", "enum": ["session", "echo", "workspace"], "description": "检索范围"}
        }});
        reg.register(mk(name, desc, params, 0));
    }

    let call = |n: u32, tool: &str, args: Value| Script::tools(vec![Script::call(&format!("call_{n}"), tool, args)]);
    let script = vec![
        call(0, "read_chunk", json!({"i": 1})),
        call(1, "read_chunk", json!({"i": 2})),
        call(2, "read_chunk", json!({"i": 3})),
        call(3, "read_chunk", json!({"i": 4})),
        Script::text("模块 A 分析完成：入口、配置、缓存三处都已核对。"),
        call(5, "poll_job", json!({"job": "b"})),
        call(6, "poll_job", json!({"job": "b"})),
        call(7, "read_chunk", json!({"i": 5})),
        Script::text("模块 B 检查完成，已按你的纠偏只看接口层。"),
        Script::text("总结：A 与 B 均已核对，无阻塞问题。"),
    ];
    let expected = script.len();
    let llm = Arc::new(ScriptedLlm::new(script));
    let turn = Arc::new(Mutex::new(1u32));
    let env = Arc::new(ToolEnv {
        paths,
        sessions: sessions.clone(),
        ledger: Arc::new(Mutex::new(ledger)),
        whole_read_only: false,
        charter_judge: None,
        post_turn: Default::default(),
        remote_recall: None,
    });
    let lp = AgentLoop::new(
        sessions,
        llm.clone(),
        Arc::new(reg),
        env,
        vec![Arc::new(Recall { turn: turn.clone() })],
        Arc::new(Mutex::new(TicketGate::new())),
        SystemPrompt { persona: format!("===== 自我层（SELF） =====\n{}", self_skeleton()), index: String::new() },
        LoopConfig { max_steps: 6, repeat_limit: 2, max_tokens: 120_000, ..Default::default() },
    );
    let io = BenchIo { steers: steers.clone() };
    let inputs = ["请逐个读取模块 A 的四段日志并分析问题。", "继续检查模块 B 的后台任务。", "总结一下今天的结论。"];
    let mut turn_of_request = Vec::new();
    for (i, text) in inputs.iter().enumerate() {
        *turn.lock().unwrap() = i as u32 + 1;
        let before = llm.calls();
        let mut input = TurnInput::user(&sid, text);
        input.runtime_context = Some(format!("上次有人说话：{} 分钟前\n【水位】还剩 {}K", (i + 1) * 3, 900 - (i + 1) * 40));
        let r = lp.run(input, &io, &CancellationToken::new()).await;
        if !matches!(r.outcome, soul_core::agent::Outcome::Completed) {
            eprintln!("回合 {} 没有正常结束：{:?}", i + 1, r.outcome);
            std::process::exit(2);
        }
        turn_of_request.extend(std::iter::repeat_n(i + 1, llm.calls() - before));
    }

    let reqs = llm.requests();
    println!("[openai] 请求 {} 次（剧本 {expected} 次）；ratio = 公共前缀 / 本次请求，reuse = 公共前缀 / 上一次请求", reqs.len());
    let wires: Vec<String> = reqs.iter().map(wire).collect();
    let (mut sum_common, mut sum_bytes, mut min_ratio, mut mean) = (0usize, 0usize, f64::MAX, 0.0);
    for i in 1..wires.len() {
        let (prev, curr) = (&wires[i - 1], &wires[i]);
        let common = common_prefix_bytes(prev, curr);
        let ratio = common as f64 / curr.len() as f64;
        let reuse = common as f64 / prev.len() as f64;
        let cross = turn_of_request[i] != turn_of_request[i - 1];
        println!(
            "  {:>2}→{:<2} 回合{}{}  {:>6} / {:>6} B  ratio {:>5.1}%  reuse {:>5.1}%",
            i,
            i + 1,
            turn_of_request[i],
            if cross { "（跨回合）" } else { "          " },
            common,
            curr.len(),
            ratio * 100.0,
            reuse * 100.0
        );
        sum_common += common;
        sum_bytes += curr.len();
        min_ratio = min_ratio.min(ratio);
        mean += ratio;
    }
    let pairs = (wires.len() - 1) as f64;
    let weighted = sum_common as f64 / sum_bytes as f64;
    println!("  全部  ratio 平均 {:.1}% / 加权 {:.1}% / 最低 {:.1}%", mean / pairs * 100.0, weighted * 100.0, min_ratio * 100.0);
    if reqs.len() != expected {
        eprintln!("请求次数和剧本对不上");
        std::process::exit(1);
    }
    if weighted < PASS_RATIO {
        eprintln!("未达标：加权公共前缀 {:.1}% < {:.0}%", weighted * 100.0, PASS_RATIO * 100.0);
        std::process::exit(1);
    }
    println!("通过：加权公共前缀 {:.1}% ≥ {:.0}%", weighted * 100.0, PASS_RATIO * 100.0);
}
