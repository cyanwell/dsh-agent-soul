//! SELF 装配（心跳 S3，DESIGN.md v0.1 §5.2）：`hub/SELF.src.md` + `hub/USER.md` + `hub/MEMORY.md` → `hub/SELF.md`（衍生物）。
//!
//! - 去掉 HTML 注释（模板里的说明），空段落不拼；
//! - **不超过 12288 字节；超了判 error，不截断**——旧的 SELF.md 原样留着，不写一个被砍掉一截的版本；
//! - 确定性：同样的三份源文件总是得到同样的 SELF.md（删掉可以逐字节重建）。

use std::fs;
use std::io;
use std::sync::LazyLock;

use regex::Regex;

use crate::fsx::atomic_write;
use crate::paths::Paths;

pub const SELF_BUDGET_BYTES: usize = 12_288;

static HTML_COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").expect("合法正则"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfReport {
    pub bytes: usize,
    /// 内容有变化，写了新的 SELF.md。
    pub written: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum SelfError {
    #[error("SELF 装配后 {bytes} 字节，超过上限 {SELF_BUDGET_BYTES}：判 error，不截断（旧的 SELF.md 原样保留）")]
    OverBudget { bytes: usize },
    #[error("SELF 装配读写失败：{0}")]
    Io(#[from] io::Error),
}

fn section(paths: &Paths, file: &str) -> String {
    let raw = fs::read_to_string(paths.hub().join(file)).unwrap_or_default();
    HTML_COMMENT.replace_all(&raw, "").trim().to_string()
}

/// 装配出 SELF.md 的内容（不写盘）。
pub fn render(paths: &Paths) -> String {
    let mut parts = Vec::new();
    let src = section(paths, "SELF.src.md");
    if !src.is_empty() {
        parts.push(src);
    }
    let user = section(paths, "USER.md");
    if !user.is_empty() {
        parts.push(format!("## 关于他（USER.md）\n{user}"));
    }
    let mem = section(paths, "MEMORY.md");
    if !mem.is_empty() {
        parts.push(format!("## 热记忆（MEMORY.md）\n{mem}"));
    }
    let mut s = parts.join("\n\n");
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// 装配并写入 `hub/SELF.md`。超预算返回 error，不写。
pub fn assemble(paths: &Paths) -> Result<SelfReport, SelfError> {
    let text = render(paths);
    if text.len() > SELF_BUDGET_BYTES {
        return Err(SelfError::OverBudget { bytes: text.len() });
    }
    let path = paths.hub().join("SELF.md");
    if fs::read(&path).ok().as_deref() == Some(text.as_bytes()) {
        return Ok(SelfReport { bytes: text.len(), written: false });
    }
    atomic_write(&path, text.as_bytes())?;
    Ok(SelfReport { bytes: text.len(), written: true })
}

/// `authority::REBUILDERS` 用。
pub fn rebuild(paths: &Paths, _rel: &str) -> io::Result<()> {
    assemble(paths).map(|_| ()).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        fs::create_dir_all(p.hub()).unwrap();
        (d, p)
    }

    #[test]
    fn assembles_deterministically_without_comments() {
        let (_d, p) = paths();
        fs::write(p.hub().join("SELF.src.md"), "# 我\n<!-- 说明：填你的名字 -->\n我叫小墨。\n").unwrap();
        fs::write(p.hub().join("USER.md"), "他喜欢喝茶。").unwrap();
        fs::write(p.hub().join("MEMORY.md"), "").unwrap();
        let r = assemble(&p).unwrap();
        assert!(r.written);
        let text = fs::read_to_string(p.hub().join("SELF.md")).unwrap();
        assert_eq!(text, "# 我\n\n我叫小墨。\n\n## 关于他（USER.md）\n他喜欢喝茶。\n");
        assert!(!assemble(&p).unwrap().written, "没变化不重写");
        fs::remove_file(p.hub().join("SELF.md")).unwrap();
        rebuild(&p, "hub/SELF.md").unwrap();
        assert_eq!(fs::read_to_string(p.hub().join("SELF.md")).unwrap(), text, "删掉可以逐字节重建");
    }

    /// 超过 12288 字节判 error，不截断：旧的 SELF.md 原样留着。
    #[test]
    fn over_12288_is_error_not_truncated() {
        let (_d, p) = paths();
        fs::write(p.hub().join("SELF.src.md"), "旧的自我。").unwrap();
        assemble(&p).unwrap();
        let old = fs::read(p.hub().join("SELF.md")).unwrap();
        fs::write(p.hub().join("SELF.src.md"), "很长的自我。".repeat(800)).unwrap();
        match assemble(&p) {
            Err(SelfError::OverBudget { bytes }) => assert!(bytes > SELF_BUDGET_BYTES),
            other => panic!("应判超预算：{other:?}"),
        }
        assert_eq!(fs::read(p.hub().join("SELF.md")).unwrap(), old, "不写截断版");
    }
}
