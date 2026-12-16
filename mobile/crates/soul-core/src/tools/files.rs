//! 沙盒文件工具：全部限定在数据根的 `workspace/` 之下（DESIGN.md v0.1 §2.10、§3.1 `SandboxRoot`）。
//! 路径一律经 [`crate::paths::resolve_inside`]：拒绝空串、绝对路径、盘符、反斜杠、`..`、NUL 和途经的符号链接；
//! 遍历（`glob`、`grep`、`list_dir`）不跟随符号链接。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;
use crate::paths::resolve_inside;

/// 读文件最多返回多少个字符。
pub const READ_MAX_CHARS: usize = 100_000;
pub const GLOB_MAX: usize = 500;
pub const GREP_MAX: usize = 200;
/// grep 跳过超过这个大小的文件。
pub const GREP_FILE_MAX: u64 = 2 * 1024 * 1024;

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(ReadFile),
        Arc::new(ReadFileRange),
        Arc::new(WriteFile),
        Arc::new(EditFile),
        Arc::new(ListDir),
        Arc::new(Glob),
        Arc::new(Grep),
    ]
}

fn workspace(ctx: &ToolCtx<'_>) -> Result<PathBuf, ToolOutput> {
    let root = ctx.env.paths.workspace();
    if !ctx.env.whole_read_only {
        fs::create_dir_all(&root).map_err(|e| ToolOutput::fail(format!("建不了工作区：{e}")))?;
    }
    Ok(root)
}

/// 解析工具参数里的路径；`.` 或不填表示工作区根。
pub(crate) fn resolve(ctx: &ToolCtx<'_>, rel: Option<&str>, allow_root: bool) -> Result<(PathBuf, PathBuf), ToolOutput> {
    let root = workspace(ctx)?;
    let rel = rel.map(str::trim).unwrap_or("");
    if allow_root && (rel.is_empty() || rel == ".") {
        return Ok((root.clone(), root));
    }
    let p = resolve_inside(&root, rel).map_err(|e| ToolOutput::fail(e.to_string()))?;
    Ok((root, p))
}

pub(crate) fn rel_of(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

fn read_text(p: &Path) -> Result<String, ToolOutput> {
    let meta = fs::symlink_metadata(p).map_err(|e| ToolOutput::fail(format!("读不到：{e}")))?;
    if !meta.is_file() {
        return Err(ToolOutput::fail("不是普通文件"));
    }
    let bytes = fs::read(p).map_err(|e| ToolOutput::fail(format!("读不到：{e}")))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn cap_chars(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max).collect();
    format!("{head}\n[…… 文件共 {n} 个字符，只显示了前 {max} 个；用 read_file_range 读后面的部分]")
}

/// 遍历工作区（不跟随符号链接），返回普通文件的绝对路径，排好序。
fn walk_files(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= limit {
            return;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let p = e.path();
        if ft.is_dir() {
            walk_files(&p, out, limit);
        } else if ft.is_file() {
            out.push(p);
        }
    }
}

macro_rules! schema {
    ($($t:tt)*) => { json!({"type": "object", $($t)*}) };
}

pub struct ReadFile;
impl Tool for ReadFile {
    fn name(&self) -> &'static str {
        "read_file"
    }
    fn description(&self) -> &'static str {
        "读取工作区（workspace/）里的一个文本文件。路径相对工作区根。"
    }
    fn parameters(&self) -> Value {
        schema!("properties": {"path": {"type": "string", "description": "相对工作区根的路径"}}, "required": ["path"])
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
            let (_, p) = match resolve(ctx, arg_str(args, "path"), false) {
                Ok(x) => x,
                Err(e) => return e,
            };
            match read_text(&p) {
                Ok(t) => ToolOutput::ok(cap_chars(&t, READ_MAX_CHARS)),
                Err(e) => e,
            }
        })
    }
}

pub struct ReadFileRange;
impl Tool for ReadFileRange {
    fn name(&self) -> &'static str {
        "read_file_range"
    }
    fn description(&self) -> &'static str {
        "按行读取工作区里文件的一段（行号从 1 开始，含首尾）。"
    }
    fn parameters(&self) -> Value {
        schema!("properties": {
            "path": {"type": "string"},
            "start_line": {"type": "integer", "minimum": 1},
            "end_line": {"type": "integer", "minimum": 1}
        }, "required": ["path", "start_line"])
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
            let (_, p) = match resolve(ctx, arg_str(args, "path"), false) {
                Ok(x) => x,
                Err(e) => return e,
            };
            let text = match read_text(&p) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let start = args.get("start_line").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
            let lines: Vec<&str> = text.lines().collect();
            let end = args.get("end_line").and_then(Value::as_u64).map(|e| e as usize).unwrap_or(lines.len()).min(lines.len());
            if start > lines.len() || start > end {
                return ToolOutput::fail(format!("行号超出范围：文件共 {} 行", lines.len()));
            }
            ToolOutput::ok(cap_chars(&lines[start - 1..end].join("\n"), READ_MAX_CHARS))
        })
    }
}

pub(crate) fn write_inside(root: &Path, p: &Path, bytes: &[u8]) -> Result<(), ToolOutput> {
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| ToolOutput::fail(format!("建不了目录：{e}")))?;
        // 建完再核一次：途经的每一段都不许是符号链接（防止与外部并发换成链接）
        let rel = rel_of(root, p);
        resolve_inside(root, &rel).map_err(|e| ToolOutput::fail(e.to_string()))?;
    }
    if fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(ToolOutput::fail("这是一个目录"));
    }
    crate::fsx::atomic_write(p, bytes).map_err(|e| ToolOutput::fail(format!("写不进去：{e}")))
}

pub struct WriteFile;
impl Tool for WriteFile {
    fn name(&self) -> &'static str {
        "write_file"
    }
    fn description(&self) -> &'static str {
        "在工作区里写一个文本文件（整个覆盖；上级目录不存在会自动建）。"
    }
    fn parameters(&self) -> Value {
        schema!("properties": {"path": {"type": "string"}, "content": {"type": "string"}}, "required": ["path", "content"])
    }
    fn level(&self) -> Level {
        Level::L2
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let (root, p) = match resolve(ctx, arg_str(args, "path"), false) {
                Ok(x) => x,
                Err(e) => return e,
            };
            let Some(content) = arg_str(args, "content") else { return ToolOutput::fail("缺少 content") };
            match write_inside(&root, &p, content.as_bytes()) {
                Ok(()) => ToolOutput::ok(format!("已写入 {}（{} 字节）", rel_of(&root, &p), content.len())),
                Err(e) => e,
            }
        })
    }
}

pub struct EditFile;
impl Tool for EditFile {
    fn name(&self) -> &'static str {
        "edit_file"
    }
    fn description(&self) -> &'static str {
        "把工作区里某个文件中的一段原文替换成新文字。原文必须恰好出现一次，除非 replace_all 为 true。"
    }
    fn parameters(&self) -> Value {
        schema!("properties": {
            "path": {"type": "string"},
            "old_text": {"type": "string"},
            "new_text": {"type": "string"},
            "replace_all": {"type": "boolean"}
        }, "required": ["path", "old_text", "new_text"])
    }
    fn level(&self) -> Level {
        Level::L2
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            let (root, p) = match resolve(ctx, arg_str(args, "path"), false) {
                Ok(x) => x,
                Err(e) => return e,
            };
            let (Some(old), Some(new)) = (arg_str(args, "old_text"), arg_str(args, "new_text")) else {
                return ToolOutput::fail("缺少 old_text 或 new_text");
            };
            if old.is_empty() {
                return ToolOutput::fail("old_text 不能为空");
            }
            let text = match read_text(&p) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let n = text.matches(old).count();
            let all = args.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
            if n == 0 {
                return ToolOutput::fail("没找到 old_text");
            }
            if n > 1 && !all {
                return ToolOutput::fail(format!("old_text 出现了 {n} 次；要全部替换请设 replace_all"));
            }
            let out = text.replace(old, new);
            match write_inside(&root, &p, out.as_bytes()) {
                Ok(()) => ToolOutput::ok(format!("已修改 {}（替换 {n} 处）", rel_of(&root, &p))),
                Err(e) => e,
            }
        })
    }
}

pub struct ListDir;
impl Tool for ListDir {
    fn name(&self) -> &'static str {
        "list_dir"
    }
    fn description(&self) -> &'static str {
        "列出工作区里一个目录的内容（目录名后带 /）。不填 path 表示工作区根。"
    }
    fn parameters(&self) -> Value {
        schema!("properties": {"path": {"type": "string"}})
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
            let (_, p) = match resolve(ctx, arg_str(args, "path"), true) {
                Ok(x) => x,
                Err(e) => return e,
            };
            let rd = match fs::read_dir(&p) {
                Ok(rd) => rd,
                Err(e) => return ToolOutput::fail(format!("读不到目录：{e}")),
            };
            let mut names: Vec<String> = rd
                .flatten()
                .filter_map(|e| {
                    let ft = e.file_type().ok()?;
                    let name = e.file_name().to_string_lossy().into_owned();
                    if ft.is_symlink() {
                        None
                    } else if ft.is_dir() {
                        Some(format!("{name}/"))
                    } else {
                        Some(name)
                    }
                })
                .collect();
            names.sort();
            ToolOutput::ok(if names.is_empty() { "（空目录）".to_string() } else { names.join("\n") })
        })
    }
}

pub struct Glob;
impl Tool for Glob {
    fn name(&self) -> &'static str {
        "glob"
    }
    fn description(&self) -> &'static str {
        "按通配模式（如 **/*.md）在工作区里找文件，返回相对路径。"
    }
    fn parameters(&self) -> Value {
        schema!("properties": {"pattern": {"type": "string"}}, "required": ["pattern"])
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
            let Some(pat) = arg_str(args, "pattern").map(str::trim).filter(|s| !s.is_empty()) else {
                return ToolOutput::fail("缺少 pattern");
            };
            if pat.starts_with('/') || pat.contains("..") || pat.contains('\\') {
                return ToolOutput::fail(format!("SANDBOX_VIOLATION：通配模式只能是工作区内的相对模式：{pat}"));
            }
            let matcher = match globset::GlobBuilder::new(pat).literal_separator(true).build() {
                Ok(g) => g.compile_matcher(),
                Err(e) => return ToolOutput::fail(format!("通配模式不合法：{e}")),
            };
            let root = match workspace(ctx) {
                Ok(r) => r,
                Err(e) => return e,
            };
            let mut files = Vec::new();
            walk_files(&root, &mut files, 20_000);
            let hits: Vec<String> = files.iter().map(|p| rel_of(&root, p)).filter(|r| matcher.is_match(r)).take(GLOB_MAX).collect();
            ToolOutput::ok(if hits.is_empty() { "（没有匹配的文件）".to_string() } else { hits.join("\n") })
        })
    }
}

pub struct Grep;
impl Tool for Grep {
    fn name(&self) -> &'static str {
        "grep"
    }
    fn description(&self) -> &'static str {
        "在工作区的文件里按正则搜索，返回「路径:行号: 内容」。可用 glob 限定文件。"
    }
    fn parameters(&self) -> Value {
        schema!("properties": {
            "pattern": {"type": "string"},
            "glob": {"type": "string"},
            "ignore_case": {"type": "boolean"}
        }, "required": ["pattern"])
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
            let Some(pat) = arg_str(args, "pattern").filter(|s| !s.is_empty()) else { return ToolOutput::fail("缺少 pattern") };
            let ic = args.get("ignore_case").and_then(Value::as_bool).unwrap_or(false);
            let re = match regex::RegexBuilder::new(pat).case_insensitive(ic).size_limit(1 << 20).build() {
                Ok(r) => r,
                Err(e) => return ToolOutput::fail(format!("正则不合法：{e}")),
            };
            let filter = match arg_str(args, "glob").map(str::trim).filter(|s| !s.is_empty()) {
                Some(g) => match globset::GlobBuilder::new(g).literal_separator(false).build() {
                    Ok(g) => Some(g.compile_matcher()),
                    Err(e) => return ToolOutput::fail(format!("glob 不合法：{e}")),
                },
                None => None,
            };
            let root = match workspace(ctx) {
                Ok(r) => r,
                Err(e) => return e,
            };
            let mut files = Vec::new();
            walk_files(&root, &mut files, 20_000);
            let mut out = Vec::new();
            'files: for p in files {
                let rel = rel_of(&root, &p);
                if filter.as_ref().is_some_and(|m| !m.is_match(&rel)) {
                    continue;
                }
                if fs::metadata(&p).map(|m| m.len() > GREP_FILE_MAX).unwrap_or(true) {
                    continue;
                }
                let Ok(bytes) = fs::read(&p) else { continue };
                if bytes.contains(&0) {
                    continue;
                }
                let text = String::from_utf8_lossy(&bytes);
                for (i, line) in text.lines().enumerate() {
                    if re.is_match(line) {
                        let shown: String = line.chars().take(300).collect();
                        out.push(format!("{rel}:{}: {shown}", i + 1));
                        if out.len() >= GREP_MAX {
                            break 'files;
                        }
                    }
                }
            }
            ToolOutput::ok(if out.is_empty() { "（没有匹配）".to_string() } else { out.join("\n") })
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::tools::{ToolEnv, ToolRegistry};
    use tokio_util::sync::CancellationToken;

    pub(crate) fn env() -> (tempfile::TempDir, ToolEnv) {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::paths::Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        let ledger = crate::ledger::Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        let env = ToolEnv {
            sessions: Arc::new(crate::session::SessionStore::new(paths.clone())),
            paths,
            ledger: Arc::new(std::sync::Mutex::new(ledger)),
            whole_read_only: false,
            charter_judge: None,
            post_turn: Default::default(),
            remote_recall: None,
        };
        (dir, env)
    }

    async fn call(env: &ToolEnv, name: &str, args: Value) -> ToolOutput {
        let reg = ToolRegistry::standard();
        let io = NullIo;
        let notes = NoteSink::default();
        let cancel = CancellationToken::new();
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        reg.get(name).unwrap().run(&args, &ctx).await
    }

    /// 沙盒：`..`、绝对路径、盘符、反斜杠、NUL、途经符号链接，读写都拒绝；外面一个字节都不写。
    #[tokio::test]
    async fn sandbox_rejects_dotdot_absolute_symlink() {
        let (dir, env) = env();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, "外面的秘密").unwrap();
        for bad in ["../outside.txt", "../../outside.txt", "a/../../outside.txt", "/etc/passwd", "C:\\Windows\\win.ini", "C:/x", "\\x", "a\0b", ""] {
            let r = call(&env, "read_file", json!({"path": bad})).await;
            assert!(!r.ok, "读 {bad:?} 应被拒绝：{r:?}");
            let w = call(&env, "write_file", json!({"path": bad, "content": "x"})).await;
            assert!(!w.ok, "写 {bad:?} 应被拒绝：{w:?}");
        }
        assert!(call(&env, "read_file", json!({"path": "../outside.txt"})).await.content.contains("SANDBOX_VIOLATION"));
        assert!(!call(&env, "glob", json!({"pattern": "../*"})).await.ok);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "外面的秘密");
        // 正常读写
        assert!(call(&env, "write_file", json!({"path": "notes/a.md", "content": "你好\n世界"})).await.ok);
        assert_eq!(call(&env, "read_file", json!({"path": "notes/a.md"})).await.content, "你好\n世界");
        assert_eq!(call(&env, "read_file_range", json!({"path": "notes/a.md", "start_line": 2})).await.content, "世界");
        assert!(call(&env, "edit_file", json!({"path": "notes/a.md", "old_text": "世界", "new_text": "灵魂"})).await.ok);
        assert_eq!(call(&env, "grep", json!({"pattern": "灵魂"})).await.content, "notes/a.md:2: 灵魂");
        assert_eq!(call(&env, "glob", json!({"pattern": "**/*.md"})).await.content, "notes/a.md");
        assert_eq!(call(&env, "list_dir", json!({})).await.content, "notes/");
        #[cfg(unix)]
        {
            let ws = env.paths.workspace();
            std::os::unix::fs::symlink(dir.path(), ws.join("link")).unwrap();
            let r = call(&env, "read_file", json!({"path": "link/outside.txt"})).await;
            assert!(!r.ok && r.content.contains("符号链接"), "{r:?}");
            let w = call(&env, "write_file", json!({"path": "link/new.txt", "content": "x"})).await;
            assert!(!w.ok);
            assert!(!dir.path().join("new.txt").exists());
            assert_eq!(call(&env, "glob", json!({"pattern": "**/*.txt"})).await.content, "（没有匹配的文件）", "遍历不跟随符号链接");
        }
    }
}
