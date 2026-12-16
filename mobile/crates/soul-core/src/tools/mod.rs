//! 工具注册表（对应仓库 `tools/registry.mjs`；DESIGN.md §2.12、v0.1 §2.10 的手机端工具清单）。
//!
//! - 每个工具注册时**显式登记**能力等级；调用时只能往严里调（[`Tool::call_level`]）；没登记的按 L3；
//! - 守卫只能否决：能力闸、整体只读、审批票据都在回合循环里先判，工具本身不放行任何东西；
//! - 整体只读时按「工具 × 动作」判定（[`Tool::read_only_ok`]），表外一律当写操作拒绝；
//! - 工具结果的落盘形式同仓库：成功是正文，失败是 `[失败] 原因`。
//!
//! 这一版带的工具：
//! - 沙盒文件工具 `read_file`、`read_file_range`、`write_file`、`edit_file`、`patch_file`、`list_dir`、`glob`、`grep`、`workspace_status`；
//! - `todo_write`、`todo_read`，`ask_user`；
//! - 账本：`soul_ledger`（只读，含 stats）、`soul_ledger_append`（唯一能写账本的）、`soul_ledger_trace`（按 ref 溯源）；
//! - 回取与检索：`tool_log_read`（工具原文分页 / grep）、`soul_frame`（帧与范围门牌）、`soul_echo_open`、`soul_echo_search`、
//!   `soul_recall`（带前后帧、含尾帧）、`soul_query`（账本 + 会话 + 书房，多词 AND）、`soul_file`（书房）、`soul_echo_stats`；
//! - 自省：`soul_health`、`soul_self`、`soul_persona`、`soul_context`、`soul_sessions`、`soul_autonomy`、`soul_diagnose`、`soul_skill`；
//! - 事件层：`soul_guard`（宪章闸；配了判官才跑模糊层）、`soul_waker`（收件箱四视图；写判定还没有底层接口）；
//! - 上下文：`soul_compact`（规则版压缩当前会话，登记在 [`post_turn`]，回合结束后由运行时执行）。
//!
//! 不做或暂缓的（理由见 `android-port/parity/完整性-内核.md` 的 T 块）：
//! `soul_echo_graph` / `soul_echo_pulse`（要先建结构图）、`report_to_lead`、`web_fetch`、`run_shell`。

pub mod ask;
pub mod charter;
pub mod diagnose;
pub mod echo;
pub mod files;
pub mod frame;
pub mod introspect;
pub mod patch;
pub mod post_turn;
pub mod query;
pub mod recall;
pub mod sessions;
pub mod skills;
pub mod soul;
pub mod soul_compact;
pub mod soul_self;
pub mod todo;
pub mod tool_log;
pub mod workspace;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::agent::io::TurnIo;
use crate::agent::tail::NoteSink;
use crate::capability::Level;
use crate::ledger::Ledger;
use crate::paths::Paths;
use crate::session::SessionStore;

/// 默认工具超时（仓库 registry 默认 300 秒）。
pub const DEFAULT_TOOL_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub ok: bool,
    /// 成功时是模型本轮可见的结果正文，失败时是原因。
    pub content: String,
    /// P0-22：可选的落盘净化版内容。为 `Some` 时写入本地会话文件（`frames.jsonl` / `index.jsonl`），
    /// 而 `content` 仅进入当轮纯内存模型上下文，回合结束后自动释放、绝不落盘。
    pub persisted_content: Option<String>,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self { ok: true, content: content.into(), persisted_content: None }
    }

    /// 成功且分离「模型临时可见内容」与「本地可落盘净化内容」（远端联邦片段严禁落盘原文）。
    pub fn ok_ephemeral(model_content: impl Into<String>, persisted_content: impl Into<String>) -> Self {
        Self { ok: true, content: model_content.into(), persisted_content: Some(persisted_content.into()) }
    }

    pub fn fail(reason: impl Into<String>) -> Self {
        Self { ok: false, content: reason.into(), persisted_content: None }
    }

    /// 当轮喂给模型的 tool_result 内容（仓库：`r.ok ? content : '[失败] ' + reason`）。
    pub fn frame_content(&self) -> String {
        if self.ok { self.content.clone() } else { format!("[失败] {}", self.content) }
    }

    /// 实际写入磁盘 `FrameType::ToolResult`（`frames.jsonl` / `index.jsonl`）的内容。
    /// 若设置了 `persisted_content`，则仅落盘净化版，绝不落盘远端临时原文。
    pub fn persisted_frame_content(&self) -> String {
        if self.ok {
            self.persisted_content.clone().unwrap_or_else(|| self.content.clone())
        } else {
            format!("[失败] {}", self.content)
        }
    }

    /// 是否存在仅限当轮内存模型可见的临时覆写内容。
    pub fn has_ephemeral_override(&self) -> bool {
        self.ok && self.persisted_content.is_some()
    }
}

/// 工具能用到的引擎资源。
pub struct ToolEnv {
    pub paths: Paths,
    pub sessions: Arc<SessionStore>,
    pub ledger: Arc<Mutex<Ledger>>,
    /// 整体只读（拿不到单写锁）。
    pub whole_read_only: bool,
    /// 宪章闸模糊层的 LLM 判官（`soul_guard` 用）。`None` 表示没配：模糊层不跑，需要判断的一律 ask，不静默 pass。
    /// soul-ffi 用当前供应商实现（`p4.rs` 的 `LlmJudge`）。
    pub charter_judge: Option<Arc<dyn crate::events::charter::CharterJudge>>,
    /// 回合结束后要做的事（`soul_compact` 登记的压缩）。运行时（soul-ffi）在回合收尾时按会话取走执行，见 [`post_turn`]。
    pub post_turn: post_turn::PostTurnQueue,
    /// v4.3 联网联邦召回提供者（由 soul-ffi 注入；None 或未配对/离线时完全走本地独立记忆库）。
    pub remote_recall: Option<Arc<dyn crate::agent::recall::RemoteRecallProvider>>,
}

impl ToolEnv {
    pub fn ledger(&self) -> std::sync::MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// 一次调用的上下文。
pub struct ToolCtx<'a> {
    pub session_id: &'a str,
    pub call_id: &'a str,
    pub env: &'a ToolEnv,
    pub io: &'a dyn TurnIo,
    /// 工具的一次性回执交给包尾，不写进会落盘的工具结果（仓库 `runtimeTailSink`）。
    pub notes: &'a NoteSink,
    pub cancel: &'a CancellationToken,
    /// 这次调用核销过审批票据（人在界面上批准了）。
    pub approved: bool,
}

pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    /// JSON Schema。
    fn parameters(&self) -> Value;
    /// 显式登记的等级。
    fn level(&self) -> Level;
    /// 这次调用按参数要求的等级（只会和登记等级取高者，所以只能往严里调）。
    fn call_level(&self, _args: &Value) -> Level {
        Level::L1
    }
    /// 可以和别的只读调用同批并发（仓库 `READ_ONLY_PARALLEL_TOOLS` 加参数检查）。
    fn parallel_safe(&self, _args: &Value) -> bool {
        false
    }
    /// 整体只读时还能用（不写任何东西）。默认不能。
    fn read_only_ok(&self, _args: &Value) -> bool {
        false
    }
    /// `None` 表示不设超时（等用户回答的工具）。
    fn timeout(&self) -> Option<Duration> {
        Some(DEFAULT_TOOL_TIMEOUT)
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput>;
}

#[derive(Default, Clone)]
pub struct ToolRegistry {
    tools: BTreeMap<&'static str, Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册；名字重复是编程错误。
    pub fn register(&mut self, t: Arc<dyn Tool>) {
        let name = t.name();
        assert!(self.tools.insert(name, t).is_none(), "工具重复注册：{name}");
    }

    /// 手机端这一版的标准工具集。
    pub fn standard() -> Self {
        let mut r = Self::new();
        for t in files::all() {
            r.register(t);
        }
        r.register(Arc::new(todo::TodoWrite));
        r.register(Arc::new(todo::TodoRead));
        r.register(Arc::new(ask::AskUser));
        r.register(Arc::new(soul::SoulLedger));
        r.register(Arc::new(soul::SoulLedgerAppend));
        r.register(Arc::new(soul::SoulHealth));
        r.register(Arc::new(patch::PatchFile));
        r.register(Arc::new(tool_log::ToolLogRead));
        r.register(Arc::new(echo::SoulEchoSearch));
        r.register(Arc::new(workspace::WorkspaceStatus));
        r.register(Arc::new(diagnose::SoulDiagnose));
        r.register(Arc::new(soul_self::SoulSelf));
        r.register(Arc::new(soul_compact::SoulCompact));
        r.register(Arc::new(skills::SoulSkill));
        r.register(Arc::new(frame::SoulFrame));
        r.register(Arc::new(frame::SoulEchoOpen));
        r.register(Arc::new(frame::SoulLedgerTrace));
        r.register(Arc::new(query::SoulQuery));
        r.register(Arc::new(query::SoulFile));
        r.register(Arc::new(recall::SoulRecall));
        r.register(Arc::new(sessions::SoulSessions));
        r.register(Arc::new(sessions::SoulAutonomy));
        r.register(Arc::new(introspect::SoulPersona));
        r.register(Arc::new(introspect::SoulContext));
        r.register(Arc::new(introspect::SoulEchoStats));
        r.register(Arc::new(charter::SoulGuard));
        r.register(Arc::new(charter::SoulWaker));
        r
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.tools.keys().copied().collect()
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.get(name)
    }

    /// 这次调用需要的等级：没登记的按 L3；登记了的取「登记等级」与「按参数要求的等级」中更高的。
    pub fn required_level(&self, name: &str, args: &Value) -> Level {
        match self.tools.get(name) {
            None => Level::L3,
            Some(t) => t.level().max(t.call_level(args)),
        }
    }

    pub fn parallel_safe(&self, name: &str, args: &Value) -> bool {
        self.tools.get(name).map(|t| t.parallel_safe(args)).unwrap_or(false)
    }

    /// 给模型的工具表（按名字排好；soul-llm 发送前还会再规范化一次）。
    pub fn specs(&self) -> Vec<Value> {
        self.tools
            .values()
            .map(|t| json!({"type": "function", "function": {"name": t.name(), "description": t.description(), "parameters": t.parameters()}}))
            .collect()
    }
}

/// 取字符串参数。
pub(crate) fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

/// 参数预览（界面与审批弹窗用）：最多 200 字。
pub fn args_preview(args: &Value) -> String {
    let s = crate::agent::context::canonical_json(args);
    let mut out: String = s.chars().take(200).collect();
    if s.chars().count() > 200 {
        out.push('…');
    }
    out
}
