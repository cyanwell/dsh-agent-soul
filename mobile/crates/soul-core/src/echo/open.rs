//! 门牌回取：给一个门牌，取回它指的原文和前后文。
//!
//! 模型工具（`soul_frame`、`soul_echo_open`、`soul_query` 的 open、`soul_ledger_trace`）和 FFI 17 的 `echoOpen`
//! 共用这一套，界面和模型看到的是同一份原文。
//!
//! 支持的门牌：
//! - `v4log:<sid>#seq=<n>`：一帧，加前后各 `context` 帧；
//! - `v4log:<sid>#seq=<a>-<b>`：一段帧（最多 [`MAX_RANGE_FRAMES`] 帧，多了截断），也带前后文；
//! - `墨:<k>`：账本一行，加前后各 `context` 行；
//! - `file:<相对路径>:<行>`：书房文件的一行，加前后各 `context` 行；`file:<相对路径>` 取整个文件。
//!
//! 只读，不写任何东西。会话先在活动区找，找不到再到归档区找。`file:` 只能打开书房（数据根下的 `soul/`），
//! 配置、密钥柜、会话目录一律不给（索引里的 `file:` 门牌也只来自书房）。

use std::fmt;
use std::fs;

use crate::agent::context::content_string;
use crate::ledger::Ledger;
use crate::paths::{Paths, resolve_inside};
use crate::session::{FrameLite, SessionStore};

/// 一次最多取多少帧（范围门牌）。
pub const MAX_RANGE_FRAMES: u64 = 50;
/// 前后文最多各取多少帧 / 行。
pub const MAX_CONTEXT: usize = 20;
/// 门牌本身指的那一段最多多少字。
pub const FOCUS_CHARS: usize = 12_000;
/// 前后文每段最多多少字。
pub const CONTEXT_CHARS: usize = 1_500;
/// 一次回取合计最多多少字。
pub const TOTAL_CHARS: usize = 40_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenedKind {
    /// 会话帧（`v4log:`）。
    Frames,
    /// 账本行（`墨:`）。
    Ledger,
    /// 书房文件（`file:`）。
    File,
}

/// 回取结果里的一段：一帧、一行账本或一行文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// 这一段自己的门牌。
    pub ptr: String,
    /// 给人看的标签，如「#12 · user」「墨:34 · fact」「第 34 行」。
    pub label: String,
    pub text: String,
    /// 是门牌本身指的那一段（不是前后文）。
    pub focus: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// 规范化后的门牌。
    pub ptr: String,
    pub kind: OpenedKind,
    /// 会话 id、账本行号或文件相对路径。
    pub source: String,
    /// 会话在归档区。
    pub archived: bool,
    pub segments: Vec<Segment>,
    /// 有段落被截断，或者范围超过上限被截短。
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// 门牌格式不认识，或者指向不允许打开的地方。
    Invalid(String),
    /// 格式对，但指向的东西不存在。
    NotFound(String),
    Io(String),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(s) => write!(f, "门牌不对：{s}"),
            Self::NotFound(s) => write!(f, "找不到：{s}"),
            Self::Io(s) => write!(f, "读取失败：{s}"),
        }
    }
}

impl std::error::Error for OpenError {}

fn io_err(e: std::io::Error) -> OpenError {
    OpenError::Io(e.to_string())
}

/// 按字数截断；返回是否截断了。
fn cap(text: String, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        (text, false)
    } else {
        (text.chars().take(max).collect::<String>() + "…", true)
    }
}

/// 帧的可读正文：工具调用写成 `名字(参数)`，工具结果取内容，事件写成 `[代码] 消息`，其余取 text。
pub fn frame_text(f: &FrameLite) -> String {
    let raw = match f.kind.as_str() {
        "tool_call" => {
            let args = f.args.as_ref().map(|a| a.to_string()).unwrap_or_default();
            format!("{}({args})", f.name.as_deref().unwrap_or("?"))
        }
        "tool_result" => content_string(f.content.as_ref()),
        "event" | "error" => {
            let msg = f.message.as_deref().or(f.text.as_deref()).unwrap_or("");
            match f.code.as_deref() {
                Some(c) if !c.is_empty() => format!("[{c}] {msg}"),
                _ => msg.to_string(),
            }
        }
        _ => f.text.clone().unwrap_or_else(|| content_string(f.content.as_ref())),
    };
    crate::echo::ngram::strip_base64(&raw)
}

fn frame_label(f: &FrameLite) -> String {
    let mut s = format!("#{} · {}", f.seq, f.kind);
    if let Some(k) = f.sub_kind.as_deref().filter(|k| !k.is_empty()) {
        s.push_str(" · ");
        s.push_str(k);
    }
    if let Some(n) = f.name.as_deref().filter(|n| !n.is_empty()) {
        s.push_str(" · ");
        s.push_str(n);
    }
    s
}

/// 把若干段装进结果，按单段和合计上限截断。
struct Builder {
    segments: Vec<Segment>,
    total: usize,
    truncated: bool,
}

impl Builder {
    fn new() -> Self {
        Self { segments: vec![], total: 0, truncated: false }
    }

    fn push(&mut self, ptr: String, label: String, text: String, focus: bool) {
        if self.total >= TOTAL_CHARS {
            self.truncated = true;
            return;
        }
        let room = TOTAL_CHARS - self.total;
        let (text, cut) = cap(text, (if focus { FOCUS_CHARS } else { CONTEXT_CHARS }).min(room));
        self.truncated |= cut;
        self.total += text.chars().count();
        self.segments.push(Segment { ptr, label, text, focus });
    }
}

/// 回取一个门牌。`context` 是前后各取几帧 / 几行（超过 [`MAX_CONTEXT`] 按上限算）。
pub fn open_ptr(paths: &Paths, sessions: &SessionStore, ledger: &Ledger, ptr: &str, context: usize) -> Result<Opened, OpenError> {
    let ptr = ptr.trim();
    let context = context.min(MAX_CONTEXT);
    if let Some(rest) = ptr.strip_prefix("v4log:") {
        open_frames(paths, sessions, rest, context)
    } else if let Some(rest) = ptr.strip_prefix("墨:") {
        open_ledger(ledger, rest, context)
    } else if let Some(rest) = ptr.strip_prefix("file:") {
        open_file(paths, rest, context)
    } else {
        Err(OpenError::Invalid(format!("只认 v4log: / 墨: / file: 三种门牌，收到「{}」", ptr.chars().take(80).collect::<String>())))
    }
}

fn open_frames(paths: &Paths, sessions: &SessionStore, rest: &str, context: usize) -> Result<Opened, OpenError> {
    let (sid, spec) = rest.split_once("#seq=").ok_or_else(|| OpenError::Invalid("v4log 门牌要写成 v4log:<会话>#seq=<n> 或 #seq=<a>-<b>".into()))?;
    if !crate::session::frame::is_session_id(sid) {
        return Err(OpenError::Invalid(format!("会话 id 不合法：{sid}")));
    }
    let parse = |s: &str| s.trim().parse::<u64>().map_err(|_| OpenError::Invalid(format!("seq 不是数字：{s}")));
    let (a, b) = match spec.split_once('-') {
        Some((a, b)) => (parse(a)?, parse(b)?),
        None => {
            let n = parse(spec)?;
            (n, n)
        }
    };
    if a > b {
        return Err(OpenError::Invalid(format!("范围起点比终点大：{a}-{b}")));
    }
    let archive = SessionStore::archive(paths.clone());
    let (store, archived) = if sessions.exists(sid) {
        (sessions, false)
    } else if archive.exists(sid) {
        (&archive, true)
    } else {
        return Err(OpenError::NotFound(format!("会话 {sid}")));
    };
    let idx = store.index(sid).map_err(io_err)?;
    let mut truncated = false;
    let b_cap = if b - a + 1 > MAX_RANGE_FRAMES {
        truncated = true;
        a + MAX_RANGE_FRAMES - 1
    } else {
        b
    };
    let Some(first) = idx.iter().position(|l| l.seq >= a && l.seq <= b_cap) else {
        return Err(OpenError::NotFound(format!("会话 {sid} 里没有 seq {a}{}", if a == b { String::new() } else { format!("-{b}") })));
    };
    let last = idx.iter().rposition(|l| l.seq >= a && l.seq <= b_cap).unwrap_or(first);
    let from = first.saturating_sub(context);
    let to = (last + context).min(idx.len() - 1);
    let mut out = Builder::new();
    for line in &idx[from..=to] {
        let f = store.read_lite_at(sid, line).map_err(io_err)?;
        let focus = line.seq >= a && line.seq <= b_cap;
        // 会话头（seq 0）没有正文：被点名时照给，当前后文时跳过，免得多出一段空文本
        if !focus && f.kind == "session" {
            continue;
        }
        out.push(format!("v4log:{sid}#seq={}", f.seq), frame_label(&f), frame_text(&f), focus);
    }
    let norm = if a == b { format!("v4log:{sid}#seq={a}") } else { format!("v4log:{sid}#seq={a}-{b}") };
    Ok(Opened { ptr: norm, kind: OpenedKind::Frames, source: sid.to_string(), archived, segments: out.segments, truncated: truncated || out.truncated })
}

fn open_ledger(ledger: &Ledger, rest: &str, context: usize) -> Result<Opened, OpenError> {
    let k: u64 = rest.trim().parse().map_err(|_| OpenError::Invalid(format!("墨: 后面要跟行号，收到「{rest}」")))?;
    if ledger.get(k).is_none() {
        return Err(OpenError::NotFound(format!("账本第 {k} 行")));
    }
    let mut out = Builder::new();
    for row in k.saturating_sub(context as u64).max(1)..=k.saturating_add(context as u64) {
        let Some(e) = ledger.get(row) else { continue };
        let mut text = e.text.clone();
        if let Some(feel) = e.feel.as_deref().filter(|f| !f.trim().is_empty()) {
            text.push_str("\n— ");
            text.push_str(feel);
        }
        out.push(format!("墨:{row}"), format!("墨:{row} · {} · {}", e.entry_type, e.t), text, row == k);
    }
    Ok(Opened { ptr: format!("墨:{k}"), kind: OpenedKind::Ledger, source: k.to_string(), archived: false, segments: out.segments, truncated: out.truncated })
}

fn open_file(paths: &Paths, rest: &str, context: usize) -> Result<Opened, OpenError> {
    let (rel, line) = match rest.rsplit_once(':') {
        Some((p, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => (p, Some(n.parse::<usize>().map_err(|_| OpenError::Invalid(format!("行号太大：{n}")))?)),
        _ => (rest, None),
    };
    let rel = rel.trim().replace('\\', "/");
    if !rel.starts_with("soul/") {
        return Err(OpenError::Invalid(format!("file: 只能打开书房（soul/ 下）的文件，收到「{rel}」")));
    }
    let full = resolve_inside(paths.root(), &rel).map_err(|e| OpenError::Invalid(e.to_string()))?;
    if !full.starts_with(paths.soul()) {
        return Err(OpenError::Invalid(format!("file: 只能打开书房（soul/ 下）的文件，收到「{rel}」")));
    }
    if !full.is_file() {
        return Err(OpenError::NotFound(format!("文件 {rel}")));
    }
    let bytes = fs::read(&full).map_err(io_err)?;
    let text = String::from_utf8(bytes).map_err(|_| OpenError::Invalid(format!("{rel} 不是 UTF-8 文本")))?;
    let mut out = Builder::new();
    let ptr = match line {
        None => {
            out.push(format!("file:{rel}"), rel.clone(), text, true);
            format!("file:{rel}")
        }
        Some(n) => {
            let lines: Vec<&str> = text.lines().collect();
            if n == 0 || n > lines.len() {
                return Err(OpenError::NotFound(format!("{rel} 第 {n} 行（共 {} 行）", lines.len())));
            }
            let from = n.saturating_sub(context).max(1);
            let to = (n + context).min(lines.len());
            for i in from..=to {
                out.push(format!("file:{rel}:{i}"), format!("第 {i} 行"), lines[i - 1].to_string(), i == n);
            }
            format!("file:{rel}:{n}")
        }
    };
    Ok(Opened { ptr, kind: OpenedKind::File, source: rel, archived: false, segments: out.segments, truncated: out.truncated })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::AppendRequest;
    use crate::session::FrameType;
    use crate::session::store::move_session;
    use serde_json::{Map, json};

    struct W {
        _d: tempfile::TempDir,
        paths: Paths,
        sessions: SessionStore,
        ledger: Ledger,
    }

    fn w() -> W {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let ledger = Ledger::open(&paths.ledger_dir(), &paths.import_batches()).unwrap();
        fs::create_dir_all(paths.soul().join("10-宪章")).unwrap();
        fs::write(paths.soul().join("10-宪章/01-我是谁.md"), "# 我是谁\n第二行\n第三行\n第四行\n").unwrap();
        fs::create_dir_all(paths.root().join("config")).unwrap();
        fs::write(paths.root().join("config/app.json"), "{}").unwrap();
        W { sessions: SessionStore::new(paths.clone()), paths, ledger, _d: d }
    }

    fn say(w: &W, sid: &str, kind: FrameType, text: &str) -> u64 {
        let mut m = Map::new();
        m.insert("text".into(), json!(text));
        w.sessions.append(sid, kind, m).unwrap().seq
    }

    #[test]
    fn opens_one_frame_with_context_and_a_range() {
        let w = w();
        let sid = w.sessions.create(Some("回取")).unwrap().id;
        let seqs: Vec<u64> = (0..6).map(|i| say(&w, &sid, if i % 2 == 0 { FrameType::User } else { FrameType::Assistant }, &format!("第 {i} 句"))).collect();
        let o = open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq={}", seqs[2]), 1).unwrap();
        assert_eq!(o.kind, OpenedKind::Frames);
        assert_eq!(o.segments.iter().map(|s| (s.text.as_str(), s.focus)).collect::<Vec<_>>(), [("第 1 句", false), ("第 2 句", true), ("第 3 句", false)]);
        assert!(o.segments[1].label.starts_with(&format!("#{} · user", seqs[2])));
        // 第一句的前文是会话头，没有正文，不给空段
        let h = open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq={}", seqs[0]), 1).unwrap();
        assert_eq!(h.segments.iter().map(|s| (s.text.as_str(), s.focus)).collect::<Vec<_>>(), [("第 0 句", true), ("第 1 句", false)]);
        let r =open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq={}-{}", seqs[1], seqs[3]), 0).unwrap();
        assert_eq!(r.segments.len(), 3);
        assert!(r.segments.iter().all(|s| s.focus) && !r.truncated && !r.archived);
        assert!(matches!(open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq=999"), 0), Err(OpenError::NotFound(_))));
        assert!(matches!(open_ptr(&w.paths, &w.sessions, &w.ledger, "v4log:s_bad#seq=1", 0), Err(OpenError::Invalid(_))));
        assert!(matches!(open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq=5-2"), 0), Err(OpenError::Invalid(_))));
        // 归档区的会话也打得开
        move_session(&w.sessions, &SessionStore::archive(w.paths.clone()), &sid).unwrap();
        let a = open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq={}", seqs[0]), 0).unwrap();
        assert!(a.archived && a.segments[0].text == "第 0 句");
    }

    #[test]
    fn long_range_and_long_text_are_truncated() {
        let w = w();
        let sid = w.sessions.create(None).unwrap().id;
        for i in 0..60 {
            say(&w, &sid, FrameType::User, &format!("{i}"));
        }
        let big = say(&w, &sid, FrameType::Assistant, &"长".repeat(FOCUS_CHARS + 10));
        let r = open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq=1-60"), 0).unwrap();
        assert!(r.truncated && r.segments.len() == MAX_RANGE_FRAMES as usize);
        let b = open_ptr(&w.paths, &w.sessions, &w.ledger, &format!("v4log:{sid}#seq={big}"), 0).unwrap();
        assert!(b.truncated && b.segments[0].text.chars().count() == FOCUS_CHARS + 1);
    }

    #[test]
    fn opens_ledger_rows_with_context() {
        let mut w = w();
        for t in ["一", "二", "三"] {
            let req = AppendRequest { entry_type: "fact".into(), text: format!("事实{t}"), feel: Some("平静".into()), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() };
            w.ledger.append(req).unwrap();
        }
        let o = open_ptr(&w.paths, &w.sessions, &w.ledger, "墨:2", 1).unwrap();
        assert_eq!(o.kind, OpenedKind::Ledger);
        assert_eq!(o.segments.iter().map(|s| (s.ptr.as_str(), s.focus)).collect::<Vec<_>>(), [("墨:1", false), ("墨:2", true), ("墨:3", false)]);
        assert!(o.segments[1].text.starts_with("事实二") && o.segments[1].text.contains("平静"));
        assert!(matches!(open_ptr(&w.paths, &w.sessions, &w.ledger, "墨:99", 0), Err(OpenError::NotFound(_))));
        assert!(matches!(open_ptr(&w.paths, &w.sessions, &w.ledger, "墨:x", 0), Err(OpenError::Invalid(_))));
    }

    #[test]
    fn opens_only_study_files() {
        let w = w();
        let o = open_ptr(&w.paths, &w.sessions, &w.ledger, "file:soul/10-宪章/01-我是谁.md:3", 1).unwrap();
        assert_eq!(o.segments.iter().map(|s| (s.text.as_str(), s.focus)).collect::<Vec<_>>(), [("第二行", false), ("第三行", true), ("第四行", false)]);
        let whole = open_ptr(&w.paths, &w.sessions, &w.ledger, "file:soul/10-宪章/01-我是谁.md", 0).unwrap();
        assert!(whole.segments[0].text.starts_with("# 我是谁"));
        for bad in ["file:config/app.json:1", "file:soul/../config/app.json", "file:/etc/passwd", "file:soul/10-宪章/01-我是谁.md:99"] {
            assert!(open_ptr(&w.paths, &w.sessions, &w.ledger, bad, 0).is_err(), "应拒绝：{bad}");
        }
        assert!(matches!(open_ptr(&w.paths, &w.sessions, &w.ledger, "file:config/app.json:1", 0), Err(OpenError::Invalid(_))));
        assert!(matches!(open_ptr(&w.paths, &w.sessions, &w.ledger, "http://x", 0), Err(OpenError::Invalid(_))));
    }
}
