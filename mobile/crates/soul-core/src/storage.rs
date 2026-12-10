//! 数据目录各部分占用统计（FFI 17，UI-CONTRACT §1.17 F，完整性审计 R-24 / X-38）。
//!
//! - 按顶层目录分部分：会话、归档、账本、检索索引（`hub/index`）、hub 的其余部分、书房、事件、配置、工作区、缓存根；
//!   数据根下剩下的（`install.json` 之类的零散文件、没登记的目录）归「其他」。各部分互不重叠，加起来就是总数。
//! - 每部分最多数 [`FILE_LIMIT`] 个文件，数到上限就停，记 `complete = false`；有子目录读不了也记 `complete = false`。
//! - 不跟符号链接（链接本身也不计），只数普通文件的长度；目录本身不算文件。
//! - 只读：不写盘、不建目录，目录不存在就记 0。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::paths::Paths;

/// 每部分最多数多少个文件。
pub const FILE_LIMIT: usize = 200_000;

/// 一部分的占用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// `sessions` / `sessions-archive` / `ledger` / `hub/index` / `hub`（hub 下除 index 以外）/ `soul` / `events` /
    /// `config` / `workspace` / `cache`（缓存根）/ `other`。
    pub name: &'static str,
    pub bytes: u64,
    pub files: u64,
    /// 数完了。数到上限或有目录读不了时为 false，这时 `bytes`、`files` 只是已数到的部分。
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    /// 各部分之和。
    pub total_bytes: u64,
    /// 数据根所在分区的剩余空间；当前平台查不了、或者查失败时为 `None`。
    pub free_bytes: Option<u64>,
    pub parts: Vec<Part>,
}

/// 数据根下有专门一部分的顶层目录（其余的归 `other`）。
const NAMED_TOP: [&str; 8] = ["sessions", "sessions-archive", "ledger", "hub", "soul", "events", "config", "workspace"];

/// 统计数据目录各部分的占用。`limit` 是每部分最多数的文件数，正常用 [`FILE_LIMIT`]。
pub fn usage(paths: &Paths, limit: usize) -> Usage {
    let root = paths.root();
    let index = paths.hub().join("index");
    let mut parts = vec![
        walk("sessions", &[paths.sessions()], &[], limit),
        walk("sessions-archive", &[root.join("sessions-archive")], &[], limit),
        walk("ledger", &[root.join("ledger")], &[], limit),
        walk("hub/index", std::slice::from_ref(&index), &[], limit),
        walk("hub", &[paths.hub()], std::slice::from_ref(&index), limit),
        walk("soul", &[paths.soul()], &[], limit),
        walk("events", &[paths.events()], &[], limit),
        walk("config", &[paths.config()], &[], limit),
        walk("workspace", &[paths.workspace()], &[], limit),
        walk("cache", &[paths.cache().to_path_buf()], &[], limit),
    ];
    // 其他：数据根下不属于上面各部分的条目（缓存根万一放在数据根里，也不重复算）
    let mut others = Vec::new();
    let mut other_complete = true;
    match fs::read_dir(root) {
        Ok(rd) => {
            for ent in rd {
                match ent {
                    Ok(ent) => {
                        let name = ent.file_name();
                        let p = ent.path();
                        if !NAMED_TOP.iter().any(|n| name.as_os_str() == *n) && p != paths.cache() {
                            others.push(p);
                        }
                    }
                    Err(_) => other_complete = false,
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => other_complete = false,
    }
    let mut other = walk("other", &others, &[], limit);
    other.complete &= other_complete;
    parts.push(other);
    Usage {
        total_bytes: parts.iter().map(|p| p.bytes).sum(),
        free_bytes: crate::doctor::free_bytes(root).ok().flatten(),
        parts,
    }
}

/// 从 `starts` 往下数（跳过 `skip` 里的路径）。
fn walk(name: &'static str, starts: &[PathBuf], skip: &[PathBuf], limit: usize) -> Part {
    let mut part = Part { name, bytes: 0, files: 0, complete: true };
    let mut dirs: Vec<PathBuf> = Vec::new();
    for s in starts.iter().filter(|s| !skip.contains(s)) {
        match fs::symlink_metadata(s) {
            Ok(m) if m.is_dir() => dirs.push(s.clone()),
            Ok(m) if m.is_file() => {
                if !count(&mut part, m.len(), limit) {
                    return part;
                }
            }
            Ok(_) => {} // 符号链接和特殊文件不计
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => part.complete = false,
        }
    }
    while let Some(d) = dirs.pop() {
        if !scan_dir(&d, skip, limit, &mut part, &mut dirs) {
            break;
        }
    }
    part
}

/// 数一层目录：文件当场计入，子目录压栈。返回 false 表示数到了上限，该停了。
fn scan_dir(dir: &Path, skip: &[PathBuf], limit: usize, part: &mut Part, dirs: &mut Vec<PathBuf>) -> bool {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
        Err(_) => {
            part.complete = false;
            return true;
        }
    };
    for ent in rd {
        // file_type 不跟符号链接
        let Ok((ent, ft)) = ent.and_then(|e| e.file_type().map(|ft| (e, ft))) else {
            part.complete = false;
            continue;
        };
        if ft.is_dir() {
            let p = ent.path();
            if !skip.contains(&p) {
                dirs.push(p);
            }
        } else if ft.is_file() {
            match ent.metadata() {
                Ok(m) => {
                    if !count(part, m.len(), limit) {
                        return false;
                    }
                }
                Err(_) => part.complete = false,
            }
        }
    }
    true
}

/// 计入一个文件；已经数到上限就不计，记没数完，返回 false。
fn count(part: &mut Part, len: u64, limit: usize) -> bool {
    if part.files >= limit as u64 {
        part.complete = false;
        return false;
    }
    part.files += 1;
    part.bytes += len;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        (d, p)
    }

    fn put(path: PathBuf, len: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![b'x'; len]).unwrap();
    }

    fn part<'a>(u: &'a Usage, name: &str) -> &'a Part {
        u.parts.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("缺少 {name}"))
    }

    /// 各部分互不重叠：hub/index 不算进 hub；没登记的顶层条目归 other；缓存根单算；总数是各部分之和。
    #[test]
    fn parts_do_not_overlap_and_sum_up() {
        let (_d, p) = world();
        put(p.sessions().join("s_0000000000000001").join("frames.jsonl"), 100);
        put(p.sessions().join("s_0000000000000001").join("todo.json"), 10);
        put(p.root().join("sessions-archive").join("s_0000000000000002").join("frames.jsonl"), 7);
        put(p.ledger_dir().join("seg-000001.jsonl"), 300);
        put(p.hub().join("index").join("meta.json"), 40);
        put(p.hub().join("index").join("shards").join("a.jsonl"), 60);
        put(p.hub().join("SELF.md"), 5);
        put(p.soul().join("50-日记").join("2026-12-01.md"), 3);
        put(p.events().join("envelopes.jsonl"), 4);
        put(p.config().join("app.json"), 2);
        put(p.workspace().join("notes.txt"), 9);
        put(p.cache().join("exports").join("x.zip"), 11);
        put(p.root().join("install.json"), 1);
        put(p.root().join("stray").join("a.bin"), 6);

        let u = usage(&p, FILE_LIMIT);
        let got: Vec<(&str, u64, u64, bool)> = u.parts.iter().map(|x| (x.name, x.bytes, x.files, x.complete)).collect();
        assert_eq!(
            got,
            vec![
                ("sessions", 110, 2, true),
                ("sessions-archive", 7, 1, true),
                ("ledger", 300, 1, true),
                ("hub/index", 100, 2, true),
                ("hub", 5, 1, true),
                ("soul", 3, 1, true),
                ("events", 4, 1, true),
                ("config", 2, 1, true),
                ("workspace", 9, 1, true),
                ("cache", 11, 1, true),
                ("other", 7, 2, true),
            ]
        );
        assert_eq!(u.total_bytes, 558);
        assert_eq!(usage(&p, FILE_LIMIT).parts, u.parts, "只读，数两遍结果一样");
    }

    /// 数到上限就停，complete = false；正好等于上限还算数完。目录不存在记 0、算数完。
    #[test]
    fn limit_marks_incomplete() {
        let (_d, p) = world();
        for i in 0..3 {
            put(p.sessions().join(format!("s_000000000000000{i}")).join("frames.jsonl"), 10);
        }
        put(p.ledger_dir().join("a.jsonl"), 1);
        put(p.ledger_dir().join("b.jsonl"), 1);
        let u = usage(&p, 2);
        let s = part(&u, "sessions");
        assert_eq!((s.files, s.bytes, s.complete), (2, 20, false), "第 3 个文件超了上限");
        let l = part(&u, "ledger");
        assert_eq!((l.files, l.complete), (2, true), "正好等于上限算数完");
        let w = part(&u, "workspace");
        assert_eq!((w.files, w.bytes, w.complete), (0, 0, true), "目录不存在");
        assert!(part(&usage(&p, FILE_LIMIT), "sessions").complete);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let (d, p) = world();
        let outside = d.path().join("outside");
        put(outside.join("big.bin"), 1000);
        fs::create_dir_all(p.workspace()).unwrap();
        std::os::unix::fs::symlink(&outside, p.workspace().join("link")).unwrap();
        let u = usage(&p, FILE_LIMIT);
        assert_eq!(part(&u, "workspace").bytes, 0);
    }
}
