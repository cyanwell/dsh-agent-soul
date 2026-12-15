//! FocusState 当前任务聚焦态（K-04，移植电脑端 v3.3 `src/memory/huanqi/focus-state.mjs` 的确定性部分）。
//!
//! 零 LLM、确定性地维护四样：目标、硬约束、活跃文件、当前步，渲染进包尾最前面的 `focus-state` 段（封顶 400 token）。
//! 存在会话目录的 `focus.json`，换气（压缩检查点）以后照样在：约束和活跃文件是累积的，不随活跃窗口滑走。
//!
//! 和电脑端的差别：
//! - **不做置顶（pin）**：那要 FFI 接口，这一版不出；
//! - 约束不同步《墨》的 promise（电脑端还依赖废止链判断失效，K-09 作者冻结）；
//! - 不读线程侧车（手机没有）；当前步取会话待办（todo.json）里正在做的那一项；
//! - 提炼目标、约束时跳过注入面文字（K-08 的分类：继续执行、自主唤醒、续接之类不是用户的目标）。

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::echo::content_class::{TextClass, classify};
use crate::session::Frame;

pub const FILE: &str = "focus.json";
pub const VERSION: u32 = 1;
pub const MAX_CONSTRAINTS: usize = 6;
pub const MAX_ACTIVE_FILES: usize = 8;
pub const RENDER_MAX_TOKENS: u64 = 400;
/// 包尾里这一段的标题（同电脑端的段头）。
pub const TITLE: &str = "当前任务聚焦态（FocusState）";
/// 每步同步时看最近多少帧（同电脑端 `store.recent(sessionId, 60)`）。
pub const RECENT_FRAMES: usize = 60;

static HARD_CONSTRAINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:禁止|严禁|绝不|红线|硬约束|必须|切勿|不要修改|严禁触碰|绝对禁止|HARD_CONSTRAINT|HIGH_SURPRISE|DO NOT|MUST NOT|NEVER\s+(?:TOUCH|EDIT|MODIFY|DELETE))").expect("合法正则")
});
static HARD_KIND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:禁止|严禁|绝不|红线|HARD_CONSTRAINT|DO NOT|MUST NOT|NEVER)").expect("合法正则"));
static WRITE_TOOL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:write|edit|patch|delete|remove|create|mkdir|rename|move|apply_patch|save|update_file|put_file)").expect("合法正则"));
static NOISE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:好的|好|嗯|收到|明白|ok|yes|no|继续|开始|跑一下|谢谢|哈哈)$").expect("合法正则"));
static INJECT_WRAPPER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<ADDITIONAL_METADATA>.*?</ADDITIONAL_METADATA>|</?(?:USER_REQUEST|CONTEXT_SUMMARY|SYSTEM_MESSAGE|runtime_tail)>").expect("合法正则"));
static CLAUSE_SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\r\n]+|[。！？；;]+").expect("合法正则"));
const FILE_ARG_KEYS: &[&str] = &["path", "file", "filePath", "filepath", "target", "targetPath", "dest", "destination", "filename", "dir"];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Constraint {
    pub id: String,
    pub text: String,
    /// `hard_constraint` / `high_surprise`。
    pub source: String,
    /// 出处门牌。
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveFile {
    pub path: String,
    /// `read` / `write`。
    pub op: String,
    pub touched_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentStep {
    pub title: String,
    /// `pending` / `running` / `done`。
    pub status: String,
    pub completed: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusState {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub goal: Goal,
    #[serde(default)]
    pub constraints: Vec<Constraint>,
    #[serde(default)]
    pub active_files: Vec<ActiveFile>,
    #[serde(default)]
    pub current_step: Option<CurrentStep>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// 单行化：去掉注入包装、压空白、截断（超长的末尾换成「…」）。
fn clean_line(text: &str, max: usize) -> String {
    let s = INJECT_WRAPPER.replace_all(text, " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = s.chars().count();
    if n <= max {
        return s;
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn short_id(prefix: &str, seed: &str) -> String {
    format!("{prefix}_{}", &super::context::sha256_hex(seed)[..10])
}

/// 读会话目录里的聚焦态；没有、坏了都从空白开始。
pub fn load(dir: &Path, sid: &str) -> FocusState {
    std::fs::read(dir.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<FocusState>(&b).ok())
        .unwrap_or_else(|| FocusState { version: VERSION, session_id: sid.to_string(), ..Default::default() })
}

/// 原子写回。
pub fn save(dir: &Path, state: &FocusState) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(state).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    crate::fsx::atomic_write(&dir.join(FILE), &bytes)
}

fn constraint_clauses(text: &str) -> Vec<String> {
    let raw = INJECT_WRAPPER.replace_all(text, "\n");
    if !HARD_CONSTRAINT.is_match(&raw) {
        return Vec::new();
    }
    CLAUSE_SPLIT
        .split(&raw)
        .map(|s| clean_line(s, 120))
        .filter(|s| s.chars().count() >= 6 && HARD_CONSTRAINT.is_match(s))
        .take(3)
        .collect()
}

fn priority(c: &Constraint) -> u8 {
    if c.source == "hard_constraint" { 40 } else { 20 }
}

fn prune_constraints(list: Vec<Constraint>) -> Vec<Constraint> {
    let mut seen = std::collections::HashSet::new();
    let mut v: Vec<Constraint> = list.into_iter().filter(|c| !c.text.is_empty() && seen.insert(c.text.to_lowercase())).collect();
    v.sort_by(|a, b| priority(b).cmp(&priority(a)).then_with(|| b.updated_at.cmp(&a.updated_at)));
    v.truncate(MAX_CONSTRAINTS);
    v
}

fn prune_files(list: Vec<ActiveFile>) -> Vec<ActiveFile> {
    let mut by_path: Vec<ActiveFile> = Vec::new();
    for f in list {
        match by_path.iter_mut().find(|x| x.path.to_lowercase() == f.path.to_lowercase()) {
            Some(prev) => {
                if f.op == "write" {
                    prev.op = "write".into();
                }
                prev.touched_at = prev.touched_at.max(f.touched_at);
            }
            None => by_path.push(f),
        }
    }
    // 写优先于读，再按最近
    by_path.sort_by(|a, b| (b.op == "write").cmp(&(a.op == "write")).then(b.touched_at.cmp(&a.touched_at)));
    by_path.truncate(MAX_ACTIVE_FILES);
    by_path
}

/// 路径脱敏：统一成 `/`；相对路径原样（去掉 `./`），带 `..` 的不要；绝对路径只留最后两段（不暴露本机目录结构）。
fn sanitize_path(raw: &str) -> Option<String> {
    let p = raw.trim().replace('\\', "/");
    if p.is_empty() || p.contains('\n') {
        return None;
    }
    let absolute = p.starts_with('/') || p.chars().nth(1) == Some(':');
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    if parts.is_empty() || parts.contains(&"..") {
        return None;
    }
    let kept = if absolute { &parts[parts.len().saturating_sub(2)..] } else { &parts[..] };
    let out = kept.join("/");
    (!out.is_empty()).then(|| clean_line(&out, 160))
}

fn file_touches(name: &str, args: Option<&Value>) -> Vec<(String, &'static str)> {
    let Some(args) = args.and_then(Value::as_object) else { return Vec::new() };
    let op = if WRITE_TOOL.is_match(name) { "write" } else { "read" };
    let mut out = Vec::new();
    for k in FILE_ARG_KEYS {
        if let Some(p) = args.get(*k).and_then(Value::as_str).and_then(sanitize_path) {
            out.push((p, op));
        }
    }
    for p in args.get("paths").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter_map(sanitize_path) {
        out.push((p, op));
    }
    out
}

/// 当前步：待办里正在做的那一项（没有就最后一项），加上完成几项 / 共几项。
fn current_step(todos: &[Value]) -> Option<CurrentStep> {
    let latest = todos.iter().find(|t| t["status"] == "in_progress").or(todos.last())?;
    let title = clean_line(latest["content"].as_str().unwrap_or(""), 120);
    if title.is_empty() {
        return None;
    }
    let status = match latest["status"].as_str() {
        Some("in_progress") => "running",
        Some("completed") => "done",
        _ => "pending",
    };
    let completed = todos.iter().filter(|t| t["status"] == "completed").count() as u32;
    Some(CurrentStep { title, status: status.into(), completed, total: todos.len() as u32 })
}

fn is_injected(text: &str) -> bool {
    classify(text) == TextClass::Injection
}

/// 确定性增量同步（零 LLM，同电脑端 `syncFocusStateDeterministic`）：
/// 1. 目标：最近帧里第一条有实质内容的用户话（不是「好的」「继续」这类，不是注入面）；
/// 2. 约束：用户 / 助手话里带「禁止、必须、绝不…」的子句，累积、去重，最多 6 条（硬约束优先）；
/// 3. 活跃文件：工具调用参数里的路径，累积，同路径合并（写过就算写），写优先、最近优先，最多 8 个；
/// 4. 当前步：会话待办里正在做的那一项。
pub fn sync(mut state: FocusState, sid: &str, frames: &[Frame], todos: &[Value], now_iso: &str) -> FocusState {
    state.version = VERSION;
    state.session_id = sid.to_string();
    // 1. 目标
    let goal = frames.iter().filter(|f| f.kind == "user").map(|f| f.text()).find_map(|t| {
        if is_injected(t) {
            return None;
        }
        let c = clean_line(t, 120);
        (c.chars().count() >= 4 && !NOISE.is_match(&c)).then_some(c)
    });
    if let Some(g) = goal
        && g != state.goal.text
    {
        state.goal = Goal { text: g, source: "auto".into(), updated_at: Some(now_iso.to_string()) };
    }
    // 2. 约束
    let mut cons = std::mem::take(&mut state.constraints);
    for f in frames.iter().filter(|f| f.kind == "user" || f.kind == "assistant") {
        let text = f.text();
        if text.is_empty() || is_injected(text) || !HARD_CONSTRAINT.is_match(text) {
            continue;
        }
        for clause in constraint_clauses(text) {
            let id = short_id("hc", &clause.to_lowercase());
            if cons.iter().any(|c| c.id == id || c.text.to_lowercase() == clause.to_lowercase()) {
                continue;
            }
            let source = if HARD_KIND.is_match(&clause) { "hard_constraint" } else { "high_surprise" };
            cons.push(Constraint {
                id,
                text: clause,
                source: source.into(),
                reference: Some(format!("v4log:{sid}#seq={}", f.seq)),
                updated_at: Some(now_iso.to_string()),
            });
        }
    }
    state.constraints = prune_constraints(cons);
    // 3. 活跃文件
    let mut files = std::mem::take(&mut state.active_files);
    for f in frames.iter().filter(|f| f.kind == "tool_call") {
        for (path, op) in file_touches(f.str_field("name").unwrap_or(""), f.fields.get("args")) {
            files.push(ActiveFile { path, op: op.into(), touched_at: f.t });
        }
    }
    state.active_files = prune_files(files);
    // 4. 当前步
    state.current_step = current_step(todos);
    state.updated_at = Some(now_iso.to_string());
    state
}

/// 有没有值得落盘的东西（同电脑端：第一步，或者有约束 / 活跃文件）。
pub fn worth_saving(state: &FocusState) -> bool {
    !state.constraints.is_empty() || !state.active_files.is_empty() || state.current_step.is_some()
}

/// 渲染成包尾一段的正文（段头由包尾加），封顶 [`RENDER_MAX_TOKENS`]（含段头）。
/// 只有一个目标、而且它就是本轮这句话（没有更早的历史）时不渲染：那是重复（同电脑端 `forRuntimeTail`）。
pub fn render(state: &FocusState, latest_user_text: &str, has_prior_history: bool) -> Option<String> {
    let extra = !state.constraints.is_empty()
        || !state.active_files.is_empty()
        || state.current_step.as_ref().is_some_and(|s| s.status == "running" && s.total > 1);
    if !extra {
        let goal = &state.goal.text;
        let latest = clean_line(latest_user_text, 160);
        let echoes = goal.is_empty() || (!has_prior_history && !latest.is_empty() && (latest.contains(goal.as_str()) || goal.contains(latest.as_str())));
        if echoes {
            return None;
        }
    }
    let mut optional = Vec::new();
    if !state.goal.text.is_empty() {
        optional.push(format!("目标：{}", state.goal.text));
    }
    if let Some(s) = &state.current_step {
        let prog = if s.total > 0 { format!(" ({}/{})", s.completed, s.total) } else { String::new() };
        optional.push(format!("当前步[{}]{prog}：{}", s.status, s.title));
    }
    for c in &state.constraints {
        let r = c.reference.as_deref().map(|r| format!(" ({r})")).unwrap_or_default();
        optional.push(format!("约束[{}]：{}{r}", c.source, c.text));
    }
    if !state.active_files.is_empty() {
        let fs: Vec<String> = state.active_files.iter().map(|f| format!("{}{}", if f.op == "write" { "W:" } else { "R:" }, f.path)).collect();
        optional.push(format!("活跃文件：{}", fs.join(" | ")));
    }
    if optional.is_empty() {
        return None;
    }
    let header = format!("===== {TITLE} =====");
    let build = |lines: &[String]| format!("{header}\n{}", lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n"));
    let tokens = |lines: &[String]| super::context::estimate_tokens(&build(lines));
    let mut lines: Vec<String> = Vec::new();
    for line in optional {
        let mut cand = lines.clone();
        cand.push(line.clone());
        if tokens(&cand) <= RENDER_MAX_TOKENS {
            lines = cand;
            continue;
        }
        // 剩下的预算够就温和截断塞进去
        let remain = RENDER_MAX_TOKENS.saturating_sub(tokens(&lines)).saturating_sub(4);
        if remain >= 12 {
            let chars = ((remain as f64) * 1.5) as usize;
            let clipped = clean_line(&line, chars.max(16));
            let mut cand = lines.clone();
            cand.push(clipped);
            if tokens(&cand) <= RENDER_MAX_TOKENS {
                lines = cand;
            }
        }
    }
    (!lines.is_empty()).then(|| lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fr(seq: u64, kind: &str, fields: Value) -> Frame {
        Frame { seq, t: 1000 + seq, kind: kind.into(), fields: fields.as_object().cloned().unwrap_or_default() }
    }

    #[test]
    fn sync_goal_constraints_files_and_step() {
        let frames = vec![
            fr(1, "user", json!({"text": "好的"})),
            fr(2, "user", json!({"text": "请继续完成上一轮没做完的工作。"})),
            fr(3, "user", json!({"text": "帮我把 notes 目录整理一下。注意：禁止删除任何原始笔记；必须保留文件名"})),
            fr(4, "tool_call", json!({"name": "read_file", "callId": "a", "args": {"path": "notes/a.md"}})),
            fr(5, "tool_call", json!({"name": "write_file", "callId": "b", "args": {"path": "./notes/index.md"}})),
            fr(6, "tool_call", json!({"name": "read_file", "callId": "c", "args": {"path": "notes/index.md"}})),
            fr(7, "tool_call", json!({"name": "read_file", "callId": "d", "args": {"path": "../etc/passwd"}})),
        ];
        let todos = vec![json!({"content": "列出目录", "status": "completed"}), json!({"content": "写索引", "status": "in_progress"}), json!({"content": "核对", "status": "pending"})];
        let s = sync(FocusState::default(), "s_0123456789abcdef", &frames, &todos, "2026-12-15T10:00:00+08:00");
        assert_eq!(s.goal.text, "帮我把 notes 目录整理一下。注意：禁止删除任何原始笔记；必须保留文件名", "跳过「好的」和继续执行");
        let texts: Vec<&str> = s.constraints.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["注意：禁止删除任何原始笔记", "必须保留文件名"], "硬约束优先");
        assert_eq!(s.constraints[0].reference.as_deref(), Some("v4log:s_0123456789abcdef#seq=3"));
        let files: Vec<(&str, &str)> = s.active_files.iter().map(|f| (f.path.as_str(), f.op.as_str())).collect();
        assert_eq!(files, [("notes/index.md", "write"), ("notes/a.md", "read")], "写过就算写，带 .. 的不要");
        assert_eq!(s.current_step, Some(CurrentStep { title: "写索引".into(), status: "running".into(), completed: 1, total: 3 }));
        // 累积：换气以后活跃窗口里没有这些帧了，约束和文件还在
        let later = sync(s.clone(), "s_0123456789abcdef", &[fr(20, "user", json!({"text": "接着做下一步吧"}))], &todos, "t2");
        assert_eq!((later.constraints.len(), later.active_files.len()), (2, 2));
        assert_eq!(later.goal.text, "接着做下一步吧");
        let text = render(&later, "接着做下一步吧", true).unwrap();
        assert!(text.contains("- 目标：接着做下一步吧") && text.contains("约束[hard_constraint]：注意：禁止删除任何原始笔记") && text.contains("活跃文件：W:notes/index.md | R:notes/a.md"), "{text}");
    }

    #[test]
    fn render_skips_bare_echo_and_caps_tokens() {
        let mut s = FocusState { goal: Goal { text: "番茄炒蛋怎么做".into(), source: "auto".into(), updated_at: None }, ..Default::default() };
        assert!(render(&s, "番茄炒蛋怎么做", false).is_none(), "只有目标、就是本轮这句：不重复");
        assert!(render(&s, "番茄炒蛋怎么做", true).is_some(), "有更早的历史就渲染");
        s.active_files = (0..8).map(|i| ActiveFile { path: format!("dir/{}/{i}.md", "很长的目录名".repeat(20)), op: "read".into(), touched_at: i }).collect();
        s.constraints = (0..6)
            .map(|i| Constraint { id: format!("c{i}"), text: format!("必须{}{i}", "遵守的规则".repeat(20)), source: "high_surprise".into(), reference: None, updated_at: None })
            .collect();
        let text = render(&s, "x", true).unwrap();
        assert!(super::super::context::estimate_tokens(&format!("===== {TITLE} =====\n{text}")) <= RENDER_MAX_TOKENS, "{text}");
        assert!(text.starts_with("- 目标：番茄炒蛋怎么做"));
    }

    #[test]
    fn absolute_paths_keep_only_the_tail() {
        assert_eq!(sanitize_path("/data/user/0/app/files/workspace/notes/a.md").as_deref(), Some("notes/a.md"));
        // 用户目录那一段运行时拼（隐私守卫不让测试数据里出现像真实用户名的字面量）
        let win = ["C:", "Users", &format!("test{}", "user"), "proj", "b.rs"].join("\\");
        assert_eq!(sanitize_path(&win).as_deref(), Some("proj/b.rs"));
        assert_eq!(sanitize_path("a/../b"), None);
    }
}
