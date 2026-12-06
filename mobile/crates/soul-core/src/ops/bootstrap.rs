//! 首次启动时初始化骨架（DESIGN.md §3.2）。
//!
//! `ensure` 是幂等的：已有的文件一个字都不动，也没有强制覆盖的选项（v3 scaffold 的原则）。
//! 步骤：建目录 → 写模板与空文件 → 首装种子 → 刷新 install.json。任何一步被杀，重跑一遍结果都一样。

use std::fs;
use std::io;

use crate::fsx::{atomic_write, cleanup_orphans, failpoint::hit};
use crate::install_marker;
use crate::ledger::{Ledger, SeedInfo, SeedOutcome};
use crate::paths::Paths;
use crate::skeleton::{DIRS, EMPTY_FILES, TEMPLATES};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootstrapReport {
    pub created: Vec<String>,
    pub skipped: Vec<String>,
    pub seed: Option<SeedOutcome>,
    /// 种子没写成时的原因（例如账本只读）。
    pub seed_error: Option<String>,
}

pub fn ensure(paths: &Paths, ledger: &mut Ledger, seed: &SeedInfo, app_version: &str, now: &str) -> io::Result<BootstrapReport> {
    let mut report = BootstrapReport::default();
    let root = paths.root();

    for d in DIRS {
        let p = root.join(d);
        if p.is_dir() {
            report.skipped.push(format!("dir:{d}"));
        } else {
            fs::create_dir_all(&p)?;
            report.created.push(format!("dir:{d}"));
        }
    }
    hit("bootstrap.after_dirs")?;

    for t in TEMPLATES {
        let p = root.join(t.path);
        if p.exists() {
            report.skipped.push(t.path.to_string());
            continue;
        }
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir)?;
            cleanup_orphans(dir)?;
        }
        atomic_write(&p, t.content.as_bytes())?;
        report.created.push(t.path.to_string());
    }
    for f in EMPTY_FILES {
        let p = root.join(f);
        if p.exists() {
            report.skipped.push(f.to_string());
        } else {
            atomic_write(&p, b"")?;
            report.created.push(format!("{f}:empty"));
        }
    }
    hit("bootstrap.after_files")?;

    match ledger.ensure_first_install_seed(seed) {
        Ok(o) => report.seed = Some(o),
        Err(e) => report.seed_error = Some(e.to_string()),
    }

    install_marker::touch(paths, app_version, now)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> SeedInfo {
        SeedInfo { device_model: "test".into(), platform: "android/x86_64".into(), android_api: 35, app_version: "0.1.0".into() }
    }

    fn fresh() -> (tempfile::TempDir, Paths, Ledger) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        let ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        (dir, paths, ledger)
    }

    /// 数据根下所有文件的 (相对路径, 内容)；install.json 与账本的时间戳会变，只比较「有没有」。
    #[cfg(feature = "failpoints")]
    fn snapshot(paths: &Paths) -> Vec<(String, Vec<u8>)> {
        fn walk(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else {
                    let rel = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                    let volatile = rel == "install.json" || rel.starts_with("ledger/");
                    out.push((rel, if volatile { vec![] } else { fs::read(&p).unwrap() }));
                }
            }
        }
        let mut out = Vec::new();
        walk(paths.root(), paths.root(), &mut out);
        out.sort();
        out
    }

    #[test]
    fn idempotent_never_overwrites() {
        let (_d, paths, mut ledger) = fresh();
        let first = ensure(&paths, &mut ledger, &seed(), "0.1.0", "t1").unwrap();
        assert!(first.created.len() >= TEMPLATES.len() + DIRS.len());
        assert!(first.seed.as_ref().is_some_and(|s| s.seeded));
        // 用户改了一份宪章
        let charter = paths.root().join("soul/10-宪章/01-我是谁.md");
        fs::write(&charter, "我自己写的").unwrap();
        let second = ensure(&paths, &mut ledger, &seed(), "0.1.0", "t2").unwrap();
        assert!(second.created.is_empty(), "第二遍不应再建任何东西：{:?}", second.created);
        assert_eq!(fs::read_to_string(&charter).unwrap(), "我自己写的", "用户改过的文件一个字都不能动");
        assert_eq!(second.seed.unwrap().reason, Some("LEDGER_NOT_EMPTY"));
        assert_eq!(ledger.len(), 2);
    }

    #[test]
    fn templates_written_byte_exact() {
        let (_d, paths, mut ledger) = fresh();
        ensure(&paths, &mut ledger, &seed(), "0.1.0", "t").unwrap();
        for t in TEMPLATES {
            assert_eq!(fs::read(paths.root().join(t.path)).unwrap(), t.content.as_bytes(), "{}", t.path);
        }
    }

    /// DESIGN.md §3.2：在任何一步被杀，重跑后的结果与一次跑完相同。
    #[cfg(feature = "failpoints")]
    #[test]
    fn killed_midway_recovers() {
        use crate::fsx::failpoint;
        let (_d0, clean_paths, mut clean_ledger) = fresh();
        ensure(&clean_paths, &mut clean_ledger, &seed(), "0.1.0", "t").unwrap();
        let want = snapshot(&clean_paths);
        for step in ["bootstrap.after_dirs", "atomic.after_write", "atomic.after_rename", "bootstrap.after_files"] {
            let (_d, paths, mut ledger) = fresh();
            failpoint::arm(step);
            let r = ensure(&paths, &mut ledger, &seed(), "0.1.0", "t");
            failpoint::disarm();
            assert!(r.is_err(), "{step}：应模拟被杀");
            // 重启：重新打开账本，再跑一遍
            let mut ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
            ensure(&paths, &mut ledger, &seed(), "0.1.0", "t").unwrap();
            assert_eq!(snapshot(&paths), want, "{step}：重跑后应与一次跑完相同");
            assert_eq!(ledger.len(), 2, "{step}：种子只写一次");
        }
    }
}
