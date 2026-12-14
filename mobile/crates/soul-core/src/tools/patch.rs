//! `patch_file`：精确块替换（照电脑端 AgentSoul 2.5.0 `src/harness/coder-tools.mjs` 的 `patch_file`）。
//!
//! - 参数、匹配规则、报错措辞、返回结构（`replaced`、`bytesBefore/After`、`hunk`、`diff`）同电脑端：
//!   `target` 按原文子串精确匹配（不重叠计数）；0 处报未匹配；多处且没给 `replaceAll` 报出前 10 处的行号；
//!   先按「公共前缀 / 公共后缀」算一段统一行号 diff 摘要（上下文 2 行，最多 120 行），再原子写盘。
//! - 手机端：路径沙箱、等级（L2）、整体只读拒写都和 `edit_file` 完全一致——路径走 `files::resolve`，
//!   写回走 `files::write_inside`（建完目录再核一次沙箱 + `fsx::atomic_write`）；`read_only_ok` 不覆写（默认 false），
//!   整体只读时由回合循环先拒绝。另在工具内多挡一层（纵深防御，不改变放行结果）。
//! - 偏离：文件不是合法 UTF-8 时拒绝修改（电脑端按 utf8 读会把坏字节换成 U+FFFD 再写回，等于悄悄改坏文件）。

use std::fs;
use std::io::Read;
use std::path::Path;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::files::{rel_of, resolve, write_inside};
use super::{Tool, ToolCtx, ToolOutput, arg_str};
use crate::capability::Level;

/// diff 摘要最多多少行（电脑端 `MAX_DIFF_LINES`）。
pub const MAX_DIFF_LINES: usize = 120;
/// 多处匹配时最多报几个行号（电脑端 `findOccurrenceLines` 的 `maxShow`）。
const MAX_SHOW_LINES: usize = 10;
/// diff 上下文行数。
const DIFF_CONTEXT: usize = 2;

/// 电脑端 `BINARY_EXTS`：按扩展名直接当二进制。
const BINARY_EXTS: [&str; 48] = [
    "png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "tiff", "pdf", "zip", "gz", "bz2", "xz", "zst", "zstd", "tar", "7z", "rar", "exe",
    "dll", "so", "dylib", "bin", "obj", "o", "a", "lib", "wasm", "sqlite", "sqlite3", "db", "mdb", "mp3", "mp4", "wav", "flac", "ogg", "avi",
    "mov", "mkv", "woff", "woff2", "ttf", "otf", "eot", "pyc", "class", "jar",
];

/// 电脑端 `isLikelyBinaryFile`：扩展名在表里，或前 8KB 里有 NUL（读不了也当二进制）。
fn likely_binary(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default();
    if BINARY_EXTS.contains(&ext.as_str()) {
        return true;
    }
    let Ok(f) = fs::File::open(p) else { return true };
    let mut buf = Vec::with_capacity(8192);
    if f.take(8192).read_to_end(&mut buf).is_err() {
        return true;
    }
    buf.contains(&0)
}

/// 按 `\r?\n` 切行（同电脑端 `split(/\r?\n/)`）。
pub(crate) fn split_lines(s: &str) -> Vec<&str> {
    s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect()
}

/// `needle` 每次出现所在的行号（1 起），最多 `max` 个。
fn occurrence_lines(text: &str, needle: &str, max: usize) -> Vec<usize> {
    text.match_indices(needle).take(max).map(|(i, _)| text[..i].matches('\n').count() + 1).collect()
}

struct DiffSummary {
    diff: String,
    truncated: bool,
    hunk: Value,
}

/// 电脑端 `buildUnifiedDiffSummary`：一段 hunk，公共前缀与公共后缀之间算改动，前后各带 2 行上下文。
fn diff_summary(rel: &str, before: &str, after: &str) -> DiffSummary {
    let old = split_lines(before);
    let new = split_lines(after);
    let min_len = old.len().min(new.len());
    let mut prefix = 0;
    while prefix < min_len && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len() - prefix && suffix < new.len() - prefix && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix] {
        suffix += 1;
    }
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    let ctx_start = prefix.saturating_sub(DIFF_CONTEXT);
    let old_ctx_end = old.len().min(old_end + DIFF_CONTEXT);
    let new_ctx_end = new.len().min(new_end + DIFF_CONTEXT);
    let (old_count, new_count) = (old_ctx_end - ctx_start, new_ctx_end - ctx_start);

    let mut lines = vec![
        format!("--- a/{rel}"),
        format!("+++ b/{rel}"),
        format!("@@ -{},{old_count} +{},{new_count} @@", ctx_start + 1, ctx_start + 1),
    ];
    lines.extend(old[ctx_start..prefix].iter().map(|l| format!(" {l}")));
    lines.extend(old[prefix..old_end].iter().map(|l| format!("-{l}")));
    lines.extend(new[prefix..new_end].iter().map(|l| format!("+{l}")));
    lines.extend(old[old_end..old_ctx_end].iter().map(|l| format!(" {l}")));

    let total = lines.len();
    let truncated = total > MAX_DIFF_LINES;
    if truncated {
        lines.truncate(MAX_DIFF_LINES);
        lines.push(format!("... (diff truncated, total {total} lines)"));
    }
    DiffSummary {
        diff: lines.join("\n"),
        truncated,
        hunk: json!({
            "oldStart": ctx_start + 1,
            "oldCount": old_count,
            "newStart": ctx_start + 1,
            "newCount": new_count,
            "removedLines": old_end - prefix,
            "addedLines": new_end - prefix,
        }),
    }
}

pub struct PatchFile;
impl Tool for PatchFile {
    fn name(&self) -> &'static str {
        "patch_file"
    }
    fn description(&self) -> &'static str {
        "精确块替换工作区（workspace/）里文件的文本：target 必须原样出现且唯一（除非 replaceAll=true），先算统一行号 diff 摘要再原子写盘。路径相对工作区根。"
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {
            "path": {"type": "string", "description": "相对工作区根的文件路径"},
            "target": {"type": "string", "description": "待替换的精确原文块（不能为空）"},
            "replacement": {"type": "string", "description": "替换后的文本（空字符串表示删除）"},
            "replaceAll": {"type": "boolean", "description": "是否替换所有匹配项，默认 false（要求唯一匹配）"}
        }, "required": ["path", "target", "replacement"]})
    }
    fn level(&self) -> Level {
        Level::L2
    }
    fn run<'a>(&'a self, args: &'a Value, ctx: &'a ToolCtx<'a>) -> BoxFuture<'a, ToolOutput> {
        Box::pin(async move {
            // 纵深防御：整体只读本该在回合循环里就被拒（read_only_ok = false），这里再挡一次
            if ctx.env.whole_read_only {
                return ToolOutput::fail("整体只读：patch_file 是写操作，已拒绝");
            }
            let shown = arg_str(args, "path").unwrap_or("");
            let (root, p) = match resolve(ctx, arg_str(args, "path"), false) {
                Ok(x) => x,
                Err(e) => return e,
            };
            let Ok(meta) = fs::symlink_metadata(&p) else { return ToolOutput::fail(format!("文件不存在: {shown}")) };
            if !meta.is_file() {
                return ToolOutput::fail(format!("目标不是普通文件: {shown}"));
            }
            if likely_binary(&p) {
                return ToolOutput::fail(format!("拒绝修改二进制文件: {shown}"));
            }
            let Some(needle) = arg_str(args, "target") else { return ToolOutput::fail("缺少 target") };
            let Some(repl) = arg_str(args, "replacement") else { return ToolOutput::fail("缺少 replacement") };
            if needle.is_empty() {
                return ToolOutput::fail("target 不能为空字符串");
            }
            let bytes = match fs::read(&p) {
                Ok(b) => b,
                Err(e) => return ToolOutput::fail(format!("读不到：{e}")),
            };
            let Ok(before) = String::from_utf8(bytes) else {
                return ToolOutput::fail(format!("{shown} 不是合法的 UTF-8 文本，拒绝修改（文件未改动）"));
            };
            let rel = rel_of(&root, &p);
            let count = before.matches(needle).count();
            if count == 0 {
                return ToolOutput::fail(format!("target 在 {rel} 中未精确匹配到任何内容（文件未改动）"));
            }
            let all = args.get("replaceAll").and_then(Value::as_bool).unwrap_or(false);
            if count > 1 && !all {
                let lines = occurrence_lines(&before, needle, MAX_SHOW_LINES).iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
                return ToolOutput::fail(format!(
                    "target 在 {rel} 中匹配到 {count} 处（行号: {lines}），非唯一匹配已拒绝。请提供更多上下文或显式传 replaceAll: true。"
                ));
            }
            let after = if all { before.replace(needle, repl) } else { before.replacen(needle, repl, 1) };
            let d = diff_summary(&rel, &before, &after);
            if let Err(e) = write_inside(&root, &p, after.as_bytes()) {
                return e;
            }
            let out = json!({
                "ok": true,
                "path": rel,
                "replaced": if all { count } else { 1 },
                "bytesBefore": before.len(),
                "bytesAfter": after.len(),
                "hunk": d.hunk,
                "diffTruncated": d.truncated,
                "diff": d.diff,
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
    use crate::tools::{ToolEnv, ToolRegistry};
    use tokio_util::sync::CancellationToken;

    async fn call(env: &ToolEnv, args: Value) -> ToolOutput {
        let reg = ToolRegistry::standard();
        let (io, notes, cancel) = (NullIo, NoteSink::default(), CancellationToken::new());
        let ctx = ToolCtx { session_id: "s_0123456789abcdef", call_id: "c", env, io: &io, notes: &notes, cancel: &cancel, approved: false };
        reg.get("patch_file").unwrap().run(&args, &ctx).await
    }

    fn put(env: &ToolEnv, rel: &str, text: &str) -> std::path::PathBuf {
        let p = env.paths.workspace().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        p
    }

    #[tokio::test]
    async fn patch_success_returns_diff() {
        let (_d, env) = env();
        let p = put(&env, "src/a.txt", "第一行\n第二行\n旧的一行\n第四行\n第五行\n第六行\n");
        let r = call(&env, json!({"path": "src/a.txt", "target": "旧的一行", "replacement": "新的一行\n加一行"})).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(fs::read_to_string(&p).unwrap(), "第一行\n第二行\n新的一行\n加一行\n第四行\n第五行\n第六行\n");
        let v: Value = serde_json::from_str(&r.content).unwrap();
        assert_eq!(v["path"], "src/a.txt");
        assert_eq!(v["replaced"], 1);
        assert_eq!(v["hunk"], json!({"oldStart": 1, "oldCount": 5, "newStart": 1, "newCount": 6, "removedLines": 1, "addedLines": 2}));
        assert_eq!(v["diff"], "--- a/src/a.txt\n+++ b/src/a.txt\n@@ -1,5 +1,6 @@\n 第一行\n 第二行\n-旧的一行\n+新的一行\n+加一行\n 第四行\n 第五行");
        assert_eq!(v["diffTruncated"], false);
        // 删除（replacement 为空）+ replaceAll
        put(&env, "b.txt", "x;y;x;z");
        let r = call(&env, json!({"path": "b.txt", "target": "x;", "replacement": "", "replaceAll": true})).await;
        assert!(r.ok, "{r:?}");
        assert_eq!(fs::read_to_string(env.paths.workspace().join("b.txt")).unwrap(), "y;z");
        assert_eq!(serde_json::from_str::<Value>(&r.content).unwrap()["replaced"], 2);
        // 没有残留临时文件（原子写）
        let left: Vec<_> = fs::read_dir(env.paths.workspace()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert!(left.iter().all(|n| !n.to_string_lossy().contains(crate::fsx::atomic::TMP_MARK)), "{left:?}");
    }

    #[tokio::test]
    async fn patch_no_match_and_multi_match_leave_file_untouched() {
        let (_d, env) = env();
        let p = put(&env, "a.md", "甲\n乙\n甲\n丙\n甲\n");
        let r = call(&env, json!({"path": "a.md", "target": "丁", "replacement": "戊"})).await;
        assert!(!r.ok);
        assert_eq!(r.content, "target 在 a.md 中未精确匹配到任何内容（文件未改动）");
        let r = call(&env, json!({"path": "a.md", "target": "甲", "replacement": "戊"})).await;
        assert!(!r.ok);
        assert_eq!(r.content, "target 在 a.md 中匹配到 3 处（行号: 1, 3, 5），非唯一匹配已拒绝。请提供更多上下文或显式传 replaceAll: true。");
        assert!(!call(&env, json!({"path": "a.md", "target": "", "replacement": "x"})).await.ok, "target 不能为空");
        assert_eq!(fs::read_to_string(&p).unwrap(), "甲\n乙\n甲\n丙\n甲\n");
        // 不存在、二进制、坏 UTF-8 都拒绝
        assert_eq!(call(&env, json!({"path": "nope.txt", "target": "a", "replacement": "b"})).await.content, "文件不存在: nope.txt");
        put(&env, "x.bin", "abc");
        assert!(call(&env, json!({"path": "x.bin", "target": "a", "replacement": "b"})).await.content.contains("二进制"));
        let bad = env.paths.workspace().join("bad.txt");
        fs::write(&bad, b"ab\xffcd").unwrap();
        assert!(call(&env, json!({"path": "bad.txt", "target": "ab", "replacement": "x"})).await.content.contains("UTF-8"));
        assert_eq!(fs::read(&bad).unwrap(), b"ab\xffcd");
    }

    /// 沙盒同 edit_file：`..`、绝对路径、盘符、反斜杠、NUL、空串都拒绝，外面一个字节都不改。
    #[tokio::test]
    async fn patch_sandbox_rejects_outside() {
        let (dir, env) = env();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, "外面的秘密").unwrap();
        for bad in ["../outside.txt", "../../outside.txt", "a/../../outside.txt", "/etc/passwd", "C:\\Windows\\win.ini", "C:/x", "\\x", "a\0b", ""] {
            let r = call(&env, json!({"path": bad, "target": "秘密", "replacement": "x"})).await;
            assert!(!r.ok, "{bad:?} 应被拒绝：{r:?}");
        }
        assert!(call(&env, json!({"path": "../outside.txt", "target": "秘密", "replacement": "x"})).await.content.contains("SANDBOX_VIOLATION"));
        assert_eq!(fs::read_to_string(&outside).unwrap(), "外面的秘密");
        #[cfg(unix)]
        {
            let ws = env.paths.workspace();
            std::os::unix::fs::symlink(dir.path(), ws.join("link")).unwrap();
            assert!(!call(&env, json!({"path": "link/outside.txt", "target": "秘密", "replacement": "x"})).await.ok);
            assert_eq!(fs::read_to_string(&outside).unwrap(), "外面的秘密");
        }
    }

    /// 等级、整体只读与 edit_file 一致：L2、不可并发、整体只读时不在放行表里；工具内也不写。
    #[tokio::test]
    async fn patch_level_and_read_only_same_as_edit_file() {
        let reg = ToolRegistry::standard();
        let args = json!({"path": "a.txt", "target": "a", "replacement": "b"});
        let (pf, ef) = (reg.get("patch_file").unwrap(), reg.get("edit_file").unwrap());
        assert_eq!(reg.required_level("patch_file", &args), Level::L2);
        assert_eq!(reg.required_level("patch_file", &args), reg.required_level("edit_file", &json!({"path": "a.txt", "old_text": "a", "new_text": "b"})));
        assert_eq!(pf.read_only_ok(&args), ef.read_only_ok(&args));
        assert!(!pf.read_only_ok(&args));
        assert!(!pf.parallel_safe(&args));
        let (_d, mut env) = env();
        let p = put(&env, "a.txt", "aaa-b");
        env.whole_read_only = true;
        let r = call(&env, json!({"path": "a.txt", "target": "-b", "replacement": "-c"})).await;
        assert!(!r.ok && r.content.contains("整体只读"), "{r:?}");
        assert_eq!(fs::read_to_string(&p).unwrap(), "aaa-b");
    }

    #[test]
    fn diff_truncates_and_handles_crlf() {
        let before: String = (0..200).map(|i| format!("l{i}\r\n")).collect();
        let d = diff_summary("f", &before, "");
        assert!(d.truncated);
        assert_eq!(d.diff.lines().count(), MAX_DIFF_LINES + 1);
        assert!(d.diff.ends_with("... (diff truncated, total 204 lines)"), "{}", d.diff.lines().last().unwrap());
        assert_eq!(occurrence_lines("a\r\nb a\nc", "a", 10), [1, 2]);
    }
}
