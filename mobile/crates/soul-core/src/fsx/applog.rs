//! 帧日志 AppendLog（DESIGN.md §6.1）：追加写 + 提交点刷盘 + 启动时修复写了一半的末行。
//!
//! 帧写入很频繁、单行可能很大（带图时约 16MB），每写一帧就整文件原子替换的代价是平方级的，
//! 所以帧日志用这一套，账本用分段原子替换。
//!
//! - 一帧 = 完整的一行 JSON 加 `\n`；在提交点调用 [`AppendLog::commit`]（`sync_data`）才算提交。
//! - 打开时，末尾不是以 `\n` 结尾，或者最后一行解析不了，就截断到最后一个完整的换行，
//!   截掉的字节数在 [`RepairReport`] 里报告，由调用方记进 `events/errors.jsonl`。
//!   这不算改写权威源：没以换行结尾的半行从来没有提交过。
//! - 修复按流读取：只看文件末尾，不把整个文件读进内存。

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// 打开时的修复结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepairReport {
    /// 截掉的字节数（0 表示不用修）。
    pub truncated_bytes: u64,
    pub reason: Option<String>,
}

pub struct AppendLog {
    path: PathBuf,
    file: File,
    len: u64,
}

/// 从 `end` 往前找最后一个 `\n` 的位置（返回它之后的偏移，即完整内容的长度）。找不到返回 0。
fn last_newline_end(file: &mut File, end: u64) -> io::Result<u64> {
    const CHUNK: u64 = 64 * 1024;
    let mut pos = end;
    let mut buf = vec![0u8; CHUNK as usize];
    while pos > 0 {
        let start = pos.saturating_sub(CHUNK);
        let n = (pos - start) as usize;
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buf[..n])?;
        if let Some(i) = buf[..n].iter().rposition(|b| *b == b'\n') {
            return Ok(start + i as u64 + 1);
        }
        pos = start;
    }
    Ok(0)
}

impl AppendLog {
    /// 打开（不存在就创建），并修复末尾。
    pub fn open(path: &Path) -> io::Result<(Self, RepairReport)> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        let len = file.metadata()?.len();
        let mut report = RepairReport::default();
        let mut good = len;
        if len > 0 {
            let complete = last_newline_end(&mut file, len)?;
            if complete < len {
                good = complete;
                report.reason = Some("末尾不是完整的一行".into());
            }
            // 检查最后一个完整行能否解析
            if good > 0 {
                let prev = last_newline_end(&mut file, good - 1)?;
                let mut line = vec![0u8; (good - 1 - prev) as usize];
                file.seek(SeekFrom::Start(prev))?;
                file.read_exact(&mut line)?;
                if serde_json::from_slice::<serde::de::IgnoredAny>(&line).is_err() {
                    good = prev;
                    report.reason = Some("最后一行解析不了".into());
                }
            }
            if good < len {
                file.set_len(good)?;
                file.sync_data()?;
                report.truncated_bytes = len - good;
            }
        }
        file.seek(SeekFrom::End(0))?;
        Ok((Self { path: path.to_path_buf(), file, len: good }, report))
    }

    /// 追加一行（不含换行；内部补 `\n`）。返回这一行的起始偏移。还没提交，要调用 [`commit`](Self::commit)。
    pub fn append_line(&mut self, line: &str) -> io::Result<u64> {
        if line.contains('\n') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "一帧必须是单行 JSON"));
        }
        let offset = self.len;
        let mut buf = Vec::with_capacity(line.len() + 1);
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        self.file.write_all(&buf)?;
        self.len += buf.len() as u64;
        Ok(offset)
    }

    /// 提交点：刷盘。
    pub fn commit(&mut self) -> io::Result<()> {
        self.file.sync_data()
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn torn_tail_is_truncated_and_logged() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("frames.jsonl");
        {
            let (mut log, rep) = AppendLog::open(&p).unwrap();
            assert_eq!(rep.truncated_bytes, 0);
            log.append_line(r#"{"seq":0,"type":"session"}"#).unwrap();
            log.append_line(r#"{"seq":1,"type":"user","text":"你好"}"#).unwrap();
            log.commit().unwrap();
        }
        let good = std::fs::read(&p).unwrap();
        // 模拟被杀：写了一半的第三行
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(br#"{"seq":2,"type":"assi"#).unwrap();
        drop(f);
        let (log, rep) = AppendLog::open(&p).unwrap();
        assert!(rep.truncated_bytes > 0 && rep.reason.is_some());
        assert_eq!(std::fs::read(&p).unwrap(), good, "截断后应回到最后一个完整行");
        assert_eq!(log.len(), good.len() as u64);
    }

    #[test]
    fn unparsable_last_line_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("frames.jsonl");
        std::fs::write(&p, "{\"seq\":0}\n{\"seq\":1,\n").unwrap();
        let (_log, rep) = AppendLog::open(&p).unwrap();
        assert_eq!(rep.reason.as_deref(), Some("最后一行解析不了"));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"seq\":0}\n");
    }

    #[test]
    fn rejects_multiline_frame() {
        let dir = tempfile::tempdir().unwrap();
        let (mut log, _) = AppendLog::open(&dir.path().join("f.jsonl")).unwrap();
        assert!(log.append_line("{}\n{}").is_err());
    }
}
