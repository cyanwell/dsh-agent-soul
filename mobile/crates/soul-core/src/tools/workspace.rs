//! `workspace_status`：只读的工作区概览（移植电脑端 2.5.0 `src/harness/coder-tools.mjs` 的同名工具，约 774-876 行）。
//!
//! 手机端的工作区就是数据根下的 `workspace/`（文件工具的沙箱），所以这个工具在手机上有对应的东西：
//! 目录结构摘要、文件 / 目录计数、扩展名统计。和电脑端的差别：
//! - 不跟随符号链接（手机端的文件工具一律如此）；
//! - Git 信息只看 `.git/HEAD`（是不是仓库、在哪个分支），不解析提交——手机上没有 git，也不该为它引依赖。

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::files::{rel_of, resolve};
use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;

/// 最多扫描多少个条目（同电脑端 `MAX_SCAN_ENTRIES`）。
pub const MAX_SCAN_ENTRIES: usize = 30_000;
/// 跳过的目录名（电脑端 `SKIP_DIRS` 里和手机工作区相关的部分）。
const SKIP_DIRS: [&str; 6] = [".git", "node_modules", "target", ".gradle", "build", "__pycache__"];

struct Walk {
    tree: Vec<String>,
    dirs: u64,
    files: u64,
    exts: HashMap<String, u64>,
    visited: usize,
    capped: bool,
    depth_cap: usize,
    entry_cap: usize,
}

impl Walk {
    fn walk(&mut self, root: &Path, dir: &Path, depth: usize) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut ents: Vec<_> = rd.flatten().filter_map(|e| e.file_type().ok().map(|ft| (e, ft))).collect();
        // 目录在前，同类按名字（同电脑端）
        ents.sort_by(|(a, fa), (b, fb)| fb.is_dir().cmp(&fa.is_dir()).then_with(|| a.file_name().cmp(&b.file_name())));
        for (e, ft) in ents {
            if self.visited >= MAX_SCAN_ENTRIES {
                self.capped = true;
                return;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if SKIP_DIRS.contains(&name.as_str()) || ft.is_symlink() {
                continue;
            }
            self.visited += 1;
            let p = e.path();
            let rel = rel_of(root, &p);
            if ft.is_dir() {
                self.dirs += 1;
                if depth <= self.depth_cap && self.tree.len() < self.entry_cap {
                    self.tree.push(format!("{rel}/"));
                }
                self.walk(root, &p, depth + 1);
            } else if ft.is_file() {
                self.files += 1;
                let ext = Path::new(&name).extension().map(|x| format!(".{}", x.to_string_lossy().to_lowercase())).unwrap_or_else(|| "(no-ext)".into());
                *self.exts.entry(ext).or_insert(0) += 1;
                if depth <= self.depth_cap && self.tree.len() < self.entry_cap {
                    self.tree.push(rel);
                }
            }
        }
    }
}

/// `.git/HEAD` 里的分支名；不是仓库返回 `{"isRepo": false}`。
fn git_overview(dir: &Path) -> Value {
    let head = dir.join(".git").join("HEAD");
    match fs::read_to_string(&head) {
        Ok(s) => {
            let s = s.trim();
            match s.strip_prefix("ref: refs/heads/") {
                Some(b) => json!({"isRepo": true, "branch": b, "detached": false}),
                None => json!({"isRepo": true, "branch": null, "detached": true}),
            }
        }
        Err(_) => json!({"isRepo": false}),
    }
}

pub struct WorkspaceStatus;
impl Tool for WorkspaceStatus {
    fn name(&self) -> &'static str {
        "workspace_status"
    }
    fn description(&self) -> &'static str {
        "快速只读工作区概览：目录结构摘要、是否 Git 仓库与分支、文件 / 扩展名统计。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "dir": {"type": "string", "description": "相对工作区目录，默认 ."},
            "maxDepth": {"type": "integer", "description": "目录摘要最大深度，默认 2（上限 4）"},
            "maxEntries": {"type": "integer", "description": "目录摘要最多列多少项，默认 80（上限 300）"}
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
            let dir_arg = arg_str(args, "dir");
            let (root, dir) = match resolve(ctx, dir_arg, true) {
                Ok(x) => x,
                Err(e) => return e,
            };
            match fs::symlink_metadata(&dir) {
                Ok(m) if m.is_dir() => {}
                Ok(_) => return ToolOutput::fail(format!("dir 必须是目录：{}", dir_arg.unwrap_or("."))),
                Err(_) => return ToolOutput::fail(format!("目录不存在：{}", dir_arg.unwrap_or("."))),
            }
            let num = |k: &str, d: i64| args.get(k).and_then(Value::as_i64).filter(|n| *n > 0).unwrap_or(d);
            let mut w = Walk {
                tree: Vec::new(),
                dirs: 0,
                files: 0,
                exts: HashMap::new(),
                visited: 0,
                capped: false,
                depth_cap: num("maxDepth", 2).clamp(1, 4) as usize,
                entry_cap: num("maxEntries", 80).clamp(10, 300) as usize,
            };
            w.walk(&dir, &dir, 1);
            let mut exts: Vec<(String, u64)> = w.exts.into_iter().collect();
            exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let top: Vec<Value> = exts.into_iter().take(10).map(|(ext, count)| json!({"ext": ext, "count": count})).collect();
            let rel = if dir == root { ".".to_string() } else { rel_of(&root, &dir) };
            let out = json!({
                "ok": true,
                "dir": rel,
                "git": git_overview(&dir),
                "stats": {"totalFiles": w.files, "totalDirs": w.dirs, "scanCapped": w.capped, "topExtensions": top},
                "treeTruncated": w.tree.len() >= w.entry_cap,
                "tree": w.tree,
            });
            ToolOutput::ok(serde_json::to_string_pretty(&out).unwrap_or_default())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::io::NullIo;
    use crate::agent::tail::NoteSink;
    use crate::tools::files::tests::env;
    use crate::tools::ToolEnv;
    use tokio_util::sync::CancellationToken;

    async fn run(env: &ToolEnv, args: Value) -> ToolOutput {
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        WorkspaceStatus.run(&args, &ctx).await
    }

    #[tokio::test]
    async fn overview_counts_tree_and_git() {
        let (_d, env) = env();
        let ws = env.paths.workspace();
        fs::create_dir_all(ws.join("src/deep/deeper")).unwrap();
        fs::write(ws.join("README.md"), "x").unwrap();
        fs::write(ws.join("src/a.rs"), "x").unwrap();
        fs::write(ws.join("src/b.rs"), "x").unwrap();
        fs::write(ws.join("src/deep/deeper/c.txt"), "x").unwrap();
        fs::create_dir_all(ws.join("node_modules/pkg")).unwrap();
        fs::write(ws.join("node_modules/pkg/i.js"), "x").unwrap();
        fs::create_dir_all(ws.join(".git")).unwrap();
        fs::write(ws.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let out = run(&env, json!({})).await;
        assert!(out.ok, "{}", out.content);
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["git"], json!({"isRepo": true, "branch": "main", "detached": false}));
        assert_eq!((v["stats"]["totalFiles"].as_u64(), v["stats"]["totalDirs"].as_u64()), (Some(4), Some(3)), "跳过 .git 和 node_modules");
        assert_eq!(v["stats"]["topExtensions"][0], json!({"ext": ".rs", "count": 2}));
        let tree: Vec<&str> = v["tree"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
        assert_eq!(tree.first().copied(), Some("src/"), "目录在前");
        assert!(tree.contains(&"src/a.rs") && !tree.iter().any(|t| t.contains("deeper/")), "默认深度 2：{tree:?}");
        // 子目录、不存在的目录、越界路径
        let sub = run(&env, json!({"dir": "src", "maxDepth": 4})).await;
        let v: Value = serde_json::from_str(&sub.content).unwrap();
        assert_eq!((v["dir"].as_str(), v["git"]["isRepo"].as_bool()), (Some("src"), Some(false)));
        assert!(v["tree"].as_array().unwrap().iter().any(|x| x == "deep/deeper/c.txt"));
        assert!(!run(&env, json!({"dir": "nope"})).await.ok);
        assert!(!run(&env, json!({"dir": "../x"})).await.ok);
    }
}
