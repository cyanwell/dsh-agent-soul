//! 会话存储：`sessions/<sid>/frames.jsonl`（权威源，只追加）+ `index.jsonl`（衍生物）。
//!
//! - 每追加一帧就在提交点 `sync_data`（§6.1「写完即提交」）；末行写了一半由 `AppendLog::open` 修复。
//! - 索引每帧一行：字节偏移、长度、类型、预览（120 字）、图片张数。翻页只读索引，再按偏移读需要的帧。
//! - 进程内对同一个存储的追加串行执行（seq 由这里分配，不会重复）。
//! - **同一个会话目录的写帧和重建索引在整个进程里串行**（每个目录一把锁，见 `dir_lock`）。写一帧是两步：先写帧，再追加它的索引行。
//!   读方发现索引没盖到帧文件末尾时，可能正赶上这两步之间；它要先等写方写完、再看一次，确实对不上才重建。
//!   否则读方把新帧收进重建的索引，写方再追加一行，索引里就有了重复的帧。
//! - 索引一致 = 每行都解析得了、偏移严格递增、最后一行正好收在帧文件末尾。重复行（偏移不递增）会被当作不一致，下次读时自愈。

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::frame::{Frame, FrameType, derived_actor_uuid, is_session_id, new_session_id, now_ms};
use crate::fsx::AppendLog;
use crate::paths::Paths;

pub const FRAMES_FILE: &str = "frames.jsonl";
pub const INDEX_FILE: &str = "index.jsonl";
pub const PREVIEW_CHARS: usize = 120;

/// 索引的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexLine {
    pub seq: u64,
    /// 这一帧在 frames.jsonl 里的起始字节偏移。
    pub off: u64,
    /// 这一帧的字节数（不含换行）。
    pub len: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub preview: String,
    pub images: u32,
}

/// 会话概况。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMeta {
    pub id: String,
    pub actor_uuid: String,
    pub title: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
    /// 帧数（含第 0 帧会话头）。
    pub frames: u64,
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.into())
}

fn preview_of(frame: &Frame) -> String {
    let flat: String = frame.extract_text().chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    flat.chars().take(PREVIEW_CHARS).collect()
}

fn index_line(frame: &Frame, off: u64, len: u64) -> IndexLine {
    IndexLine { seq: frame.seq, off, len, kind: frame.kind.clone(), preview: preview_of(frame), images: frame.image_count() }
}

fn encode_index(line: &IndexLine) -> String {
    serde_json::to_string(line).expect("索引行一定能序列化")
}

/// 每个会话目录一把锁：同一个目录的「写帧（帧 + 索引行）」和「重建索引」在整个进程里串行，
/// 不同的 `SessionStore` 实例看同一个目录时也互斥；不同会话互不等待。
static INDEX_LOCKS: Mutex<std::collections::BTreeMap<PathBuf, std::sync::Arc<Mutex<()>>>> = Mutex::new(std::collections::BTreeMap::new());

fn dir_lock(dir: &Path) -> std::sync::Arc<Mutex<()>> {
    INDEX_LOCKS.lock().unwrap_or_else(|p| p.into_inner()).entry(dir.to_path_buf()).or_default().clone()
}

fn hold(lock: &Mutex<()>) -> std::sync::MutexGuard<'_, ()> {
    lock.lock().unwrap_or_else(|p| p.into_inner())
}

/// 读整份索引；一致才返回（每行解析得了、偏移严格递增、最后一行正好收在帧文件末尾）。
fn read_index_if_consistent(dir: &Path) -> io::Result<Option<Vec<IndexLine>>> {
    let frames_len = fs::metadata(dir.join(FRAMES_FILE))?.len();
    let Ok(text) = fs::read_to_string(dir.join(INDEX_FILE)) else { return Ok(None) };
    let Ok(lines) = text.lines().filter(|l| !l.trim().is_empty()).map(serde_json::from_str).collect::<Result<Vec<IndexLine>, _>>() else {
        return Ok(None);
    };
    let increasing = lines.windows(2).all(|w| w[1].off > w[0].off);
    let ends_at_eof = lines.last().map(|l| l.off + l.len + 1 == frames_len).unwrap_or(frames_len == 0);
    Ok((increasing && ends_at_eof).then_some(lines))
}

/// 写帧前的快速核对：只读索引末尾几 KB，看最后一行是不是正好收在帧文件末尾（`frames_len` 是追加前的长度）。
fn index_tail_matches(dir: &Path, frames_len: u64) -> io::Result<bool> {
    let mut f = match fs::File::open(dir.join(INDEX_FILE)) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(frames_len == 0),
        Err(e) => return Err(e),
    };
    let len = f.metadata()?.len();
    if len == 0 {
        return Ok(frames_len == 0);
    }
    f.seek(SeekFrom::Start(len.saturating_sub(8192)))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    if buf.last() != Some(&b'\n') {
        return Ok(false);
    }
    let text = String::from_utf8_lossy(&buf);
    Ok(text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<IndexLine>(l).ok())
        .is_some_and(|l| l.off + l.len + 1 == frames_len))
}

pub struct SessionStore {
    paths: Paths,
    /// 会话目录的根：`sessions/`，归档的是 `sessions-archive/`。
    root: PathBuf,
    /// 会话 id → 下一个 seq（第一次追加时从索引或帧文件里算出来）。
    next_seq: Mutex<HashMap<String, u64>>,
    /// 整体只读：索引对不上时只在内存里重建，不落盘（一个字节都不写）。
    read_only: std::sync::atomic::AtomicBool,
}

impl SessionStore {
    pub fn new(paths: Paths) -> Self {
        let root = paths.sessions();
        Self { paths, root, next_seq: Mutex::new(HashMap::new()), read_only: std::sync::atomic::AtomicBool::new(false) }
    }

    /// 归档区（`sessions-archive/`）上的同一套读写。
    pub fn archive(paths: Paths) -> Self {
        let root = paths.root().join("sessions-archive");
        Self { paths, root, next_seq: Mutex::new(HashMap::new()), read_only: std::sync::atomic::AtomicBool::new(false) }
    }

    /// 标成整体只读：之后读路径不再落盘（索引对不上时只在内存里重建）。写帧本来就由上层拦着。
    pub fn set_read_only(&self, ro: bool) {
        self.read_only.store(ro, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn dir(&self, sid: &str) -> io::Result<PathBuf> {
        if !is_session_id(sid) {
            return Err(bad(format!("会话 id 不合法：{sid}")));
        }
        Ok(self.root.join(sid))
    }

    pub fn exists(&self, sid: &str) -> bool {
        self.dir(sid).map(|d| d.join(FRAMES_FILE).is_file()).unwrap_or(false)
    }

    /// 新建会话：写第 0 帧会话头（带 `actorUuid`）。
    pub fn create(&self, title: Option<&str>) -> io::Result<SessionMeta> {
        let id = new_session_id();
        let dir = self.dir(&id)?;
        fs::create_dir_all(&dir)?;
        let actor = uuid::Uuid::new_v4().hyphenated().to_string();
        let mut fields = Map::new();
        fields.insert("v".into(), json!(1));
        fields.insert("id".into(), json!(id));
        fields.insert("cwd".into(), json!("workspace"));
        fields.insert("persona".into(), Value::Null);
        fields.insert("actorUuid".into(), json!(actor));
        if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
            fields.insert("title".into(), json!(t.chars().take(80).collect::<String>()));
        }
        let header = Frame { seq: 0, t: now_ms(), kind: FrameType::Session.as_str().into(), fields };
        self.write_frame(&id, &header)?;
        self.lock_seq().insert(id.clone(), 1);
        self.meta(&id)
    }

    fn lock_seq(&self) -> std::sync::MutexGuard<'_, HashMap<String, u64>> {
        self.next_seq.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn write_frame(&self, sid: &str, frame: &Frame) -> io::Result<()> {
        let dir = self.dir(sid)?;
        let line = serde_json::to_string(frame).map_err(io::Error::other)?;
        // 帧和它的索引行一起写完之前，别人不许重建这个索引（见文件头）
        let lock = dir_lock(&dir);
        let _io = hold(&lock);
        let (mut log, report) = AppendLog::open(&dir.join(FRAMES_FILE))?;
        if report.truncated_bytes > 0 {
            tracing::warn!("会话 {sid} 的末行写了一半，已截掉 {} 字节", report.truncated_bytes);
        }
        // 末行被截过（索引可能多记了一行），或者上次写完帧、没写索引就被杀了（索引少一行）：先重建，再追加
        let frames_len = fs::metadata(dir.join(FRAMES_FILE))?.len();
        if report.truncated_bytes > 0 || !index_tail_matches(&dir, frames_len)? {
            rebuild_index_unlocked(&dir)?;
        }
        let off = log.append_line(&line)?;
        log.commit()?;
        let mut idx = OpenOptions::new().create(true).append(true).open(dir.join(INDEX_FILE))?;
        let entry = encode_index(&index_line(frame, off, line.len() as u64));
        idx.write_all(format!("{entry}\n").as_bytes())?;
        Ok(())
    }

    /// 追加一帧，返回落盘的帧（seq、时间由这里分配）。
    pub fn append(&self, sid: &str, kind: FrameType, fields: Map<String, Value>) -> io::Result<Frame> {
        if !self.exists(sid) {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("没有这个会话：{sid}")));
        }
        let mut seqs = self.lock_seq();
        let seq = match seqs.get(sid) {
            Some(s) => *s,
            None => self.load(sid)?.last().map(|f| f.seq + 1).unwrap_or(0),
        };
        let frame = Frame { seq, t: now_ms(), kind: kind.as_str().into(), fields };
        self.write_frame(sid, &frame)?;
        seqs.insert(sid.to_string(), seq + 1);
        Ok(frame)
    }

    /// 读出全部帧。解析不了的行跳过（写了一半的末行在下次追加时修复）。
    pub fn load(&self, sid: &str) -> io::Result<Vec<Frame>> {
        #[cfg(test)]
        probe::with(|p| p.full_loads += 1);
        let path = self.dir(sid)?.join(FRAMES_FILE);
        let file = fs::File::open(&path)?;
        let mut out = Vec::new();
        for line in BufReader::new(file).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Frame>(&line) {
                Ok(f) => out.push(f),
                Err(e) => tracing::warn!("会话 {sid} 有一行解析不了：{e}"),
            }
        }
        Ok(out)
    }

    pub fn header(&self, sid: &str) -> io::Result<Frame> {
        let path = self.dir(sid)?.join(FRAMES_FILE);
        let mut first = String::new();
        BufReader::new(fs::File::open(&path)?).read_line(&mut first)?;
        let f: Frame = serde_json::from_str(first.trim()).map_err(|e| bad(format!("会话头解析不了：{e}")))?;
        if !f.is(FrameType::Session) {
            return Err(bad("第 0 帧不是会话头"));
        }
        Ok(f)
    }

    /// 这个会话写账本用的身份：会话头里的 `actorUuid`；没有就按会话 id 推一个固定的。
    pub fn actor_uuid(&self, sid: &str) -> io::Result<String> {
        let h = self.header(sid)?;
        Ok(h.str_field("actorUuid").filter(|u| crate::ledger::is_canonical_uuid(u)).map(str::to_string).unwrap_or_else(|| derived_actor_uuid(sid)))
    }

    /// 会话概况。`title`：会话头里显式给的优先，没有就从前几条用户帧的预览推自动标题（读时推导，不写盘，见 `title.rs`）。
    pub fn meta(&self, sid: &str) -> io::Result<SessionMeta> {
        let h = self.header(sid)?;
        let dir = self.dir(sid)?;
        let idx = self.index(sid)?;
        let frames = idx.len() as u64;
        let updated_ms = fs::metadata(dir.join(FRAMES_FILE))?
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(h.t);
        Ok(SessionMeta {
            id: sid.to_string(),
            actor_uuid: self.actor_uuid(sid)?,
            title: super::title::effective_title(h.str_field("title"), &idx),
            created_ms: h.t,
            updated_ms,
            frames,
        })
    }

    /// 只要标题时用（规则同 [`Self::meta`]）。
    pub fn title(&self, sid: &str) -> io::Result<Option<String>> {
        let h = self.header(sid)?;
        let idx = self.index(sid)?;
        Ok(super::title::effective_title(h.str_field("title"), &idx))
    }

    /// 全部会话，最近更新的在前。读不了的会话跳过。
    pub fn list(&self) -> io::Result<Vec<SessionMeta>> {
        let mut out = Vec::new();
        let root = self.root.clone();
        if !root.is_dir() {
            return Ok(out);
        }
        for e in fs::read_dir(root)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if is_session_id(&name)
                && let Ok(m) = self.meta(&name)
            {
                out.push(m);
            }
        }
        out.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }

    /// 索引；不存在或和帧文件对不上时重建。
    pub fn index(&self, sid: &str) -> io::Result<Vec<IndexLine>> {
        let dir = self.dir(sid)?;
        if let Some(lines) = read_index_if_consistent(&dir)? {
            return Ok(lines);
        }
        // 对不上：可能正赶上写方刚写完帧、还没写索引行。等它写完再看一次，确实对不上才重建
        let lock = dir_lock(&dir);
        let _io = hold(&lock);
        if let Some(lines) = read_index_if_consistent(&dir)? {
            return Ok(lines);
        }
        if self.read_only.load(std::sync::atomic::Ordering::SeqCst) {
            // 整体只读：在内存里算一份，不写 index.jsonl
            let text = build_index_text(&dir)?;
            return text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(io::Error::other)).collect();
        }
        rebuild_index_unlocked(&dir)?;
        let text = fs::read_to_string(dir.join(INDEX_FILE))?;
        text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(io::Error::other)).collect()
    }

    /// 按索引里记的偏移读一帧，不碰别的帧。
    pub fn read_frame_at(&self, sid: &str, line: &IndexLine) -> io::Result<Frame> {
        let mut f = fs::File::open(self.dir(sid)?.join(FRAMES_FILE))?;
        f.seek(SeekFrom::Start(line.off))?;
        let mut buf = vec![0u8; line.len as usize];
        f.read_exact(&mut buf)?;
        serde_json::from_slice(&buf).map_err(io::Error::other)
    }

    /// 从 frames.jsonl 逐字节重建索引（确定性：同样的帧文件总是得到同样的索引）。
    pub fn rebuild_index(&self, sid: &str) -> io::Result<()> {
        rebuild_index_at(&self.dir(sid)?)
    }

    fn open_at(&self, sid: &str, line: &IndexLine) -> io::Result<io::Take<BufReader<fs::File>>> {
        let mut f = fs::File::open(self.dir(sid)?.join(FRAMES_FILE))?;
        f.seek(SeekFrom::Start(line.off))?;
        Ok(BufReader::new(f).take(line.len))
    }

    /// 按偏移流式读一帧的轻量视图：`images` 字段整个跳过，不分配、不解码 base64（§5.2「翻页不碰图片」）。
    pub fn read_lite_at(&self, sid: &str, line: &IndexLine) -> io::Result<FrameLite> {
        serde_json::from_reader(self.open_at(sid, line)?).map_err(io::Error::other)
    }

    /// 最后 `n` 帧的轻量视图（判定中断用）：只读索引和这几帧，不碰图片原文。
    pub fn recent(&self, sid: &str, n: usize) -> io::Result<Vec<Frame>> {
        let idx = self.index(sid)?;
        let start = idx.len().saturating_sub(n);
        idx[start..].iter().map(|l| self.read_lite_at(sid, l).map(FrameLite::into_frame)).collect()
    }

    /// 翻页：`before_seq` 之前（不含）的最后 `limit` 帧，按 seq 升序；不读其余的帧。
    pub fn page(&self, sid: &str, before_seq: Option<u64>, limit: usize) -> io::Result<Page> {
        let idx = self.index(sid)?;
        let upto: Vec<&IndexLine> = idx.iter().filter(|l| before_seq.is_none_or(|b| l.seq < b)).collect();
        let start = upto.len().saturating_sub(limit.max(1));
        let mut items = Vec::with_capacity(upto.len() - start);
        for l in &upto[start..] {
            items.push(((*l).clone(), self.read_lite_at(sid, l)?));
        }
        Ok(Page { items, has_more: start > 0 })
    }

    /// 索引的最后 `n` 行（S-03 尾读用）。只读 `index.jsonl` 末尾的一段，长会话不必整读索引：
    /// 读到的这几行都能解析、偏移首尾相接、最后一行正好收在帧文件末尾，就直接用；
    /// 否则（正赶上写方写到一半、索引坏了、帧文件里有解析不了的行）退回 [`Self::index`]，由它等写方、必要时重建。
    pub fn index_tail(&self, sid: &str, n: usize) -> io::Result<Vec<IndexLine>> {
        if n == 0 {
            return Ok(Vec::new());
        }
        let dir = self.dir(sid)?;
        if n <= INDEX_TAIL_FAST_MAX
            && let Some(lines) = read_index_tail(&dir, n)?
        {
            return Ok(lines);
        }
        let mut idx = self.index(sid)?;
        idx.drain(..idx.len().saturating_sub(n));
        Ok(idx)
    }

    /// 按索引偏移读这几帧（S-03）：一个文件句柄逐帧 seek，不碰别的帧。解析不了的帧跳过（同 [`Self::load`]），读盘出错照实报。
    ///
    /// 图片按 `images` 处理：要原样读的帧整帧解析；其余带图的帧流式解析，`images` 里每张只留占位
    /// （`{"mediaType", "omitted": true}`，张数不变），base64 原文跳过、不分配。
    pub fn read_frames(&self, sid: &str, lines: &[IndexLine], images: ImagePolicy) -> io::Result<Vec<Frame>> {
        let mut file = fs::File::open(self.dir(sid)?.join(FRAMES_FILE))?;
        let mut out: Vec<Option<Frame>> = (0..lines.len()).map(|_| None).collect();
        let mut done = vec![false; lines.len()];
        if images == ImagePolicy::LatestUser {
            // 回合只重放「最新一条带图、而且图里真有数据」的 user 帧（同 frames_to_dialog_with 的取法），只有它要原样读
            for (i, l) in lines.iter().enumerate().rev() {
                if l.kind != "user" || l.images == 0 {
                    continue;
                }
                done[i] = true;
                let Some(f) = parse_logged(sid, l, read_full(&mut file, l)?) else { continue };
                let replayable = f.fields.get("images").and_then(Value::as_array).is_some_and(|a| a.iter().any(crate::agent::context::has_image_payload));
                out[i] = Some(f);
                #[cfg(test)]
                probe::with(|p| p.full_image_frames += 1);
                if replayable {
                    break;
                }
            }
        }
        for (i, l) in lines.iter().enumerate() {
            if done[i] {
                continue;
            }
            let parsed = if l.images > 0 { read_stub(&mut file, l)? } else { read_full(&mut file, l)? };
            #[cfg(test)]
            probe::with(|p| p.stubbed_image_frames += usize::from(l.images > 0));
            out[i] = parse_logged(sid, l, parsed);
        }
        #[cfg(test)]
        probe::with(|p| p.tail_reads.push(lines.len()));
        Ok(out.into_iter().flatten().collect())
    }

    /// 尾读：只按索引偏移读最后 `n` 帧（S-03，代替「整读帧文件再截尾」）。图片按 `images` 处理，见 [`Self::read_frames`]。
    pub fn load_tail(&self, sid: &str, n: usize, images: ImagePolicy) -> io::Result<Vec<Frame>> {
        let lines = self.index_tail(sid, n)?;
        self.read_frames(sid, &lines, images)
    }

    /// 按需取一帧里的第 `index` 张图：返回 (媒体类型, base64 原文)。只把这一张读进内存，其余的跳过。
    pub fn frame_image(&self, sid: &str, seq: u64, index: usize) -> io::Result<Option<(String, String)>> {
        let idx = self.index(sid)?;
        let Some(line) = idx.iter().find(|l| l.seq == seq) else { return Ok(None) };
        if index >= line.images as usize {
            return Ok(None);
        }
        let mut de = serde_json::Deserializer::from_reader(self.open_at(sid, line)?);
        let picked = serde::Deserializer::deserialize_map(&mut de, image_pick::FramePick(index)).map_err(io::Error::other)?;
        Ok(picked.and_then(|v| {
            let data = v.get("data").and_then(Value::as_str)?.to_string();
            let media = v.get("mediaType").or_else(|| v.get("media_type")).and_then(Value::as_str).unwrap_or("image/png").to_string();
            Some((media, data))
        }))
    }
}

/// 翻页用的帧视图（不含图片原文）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FrameLite {
    pub seq: u64,
    pub t: u64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, rename = "kind")]
    pub sub_kind: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub transient: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, rename = "callId")]
    pub call_id: Option<String>,
    #[serde(default)]
    pub args: Option<Value>,
    #[serde(default)]
    pub content: Option<Value>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub ptr: Option<String>,
    #[serde(default)]
    pub steer: Option<bool>,
    /// 续接帧的装填时间（启动对账用）。
    #[serde(default, rename = "armedAt")]
    pub armed_at: Option<String>,
}

impl FrameLite {
    /// 转成 [`Frame`]（只带轻量视图里有的字段）。
    pub fn into_frame(self) -> Frame {
        let mut fields = Map::new();
        let mut put = |k: &str, v: Option<Value>| {
            if let Some(v) = v {
                fields.insert(k.to_string(), v);
            }
        };
        put("kind", self.sub_kind.map(Value::String));
        put("text", self.text.map(Value::String));
        put("transient", self.transient.map(Value::Bool));
        put("name", self.name.map(Value::String));
        put("callId", self.call_id.map(Value::String));
        put("args", self.args);
        put("content", self.content);
        put("message", self.message.map(Value::String));
        put("code", self.code.map(Value::String));
        put("ptr", self.ptr.map(Value::String));
        put("steer", self.steer.map(Value::Bool));
        put("armedAt", self.armed_at.map(Value::String));
        Frame { seq: self.seq, t: self.t, kind: self.kind, fields }
    }
}

#[derive(Debug, Clone)]
pub struct Page {
    pub items: Vec<(IndexLine, FrameLite)>,
    /// 前面还有更早的帧。
    pub has_more: bool,
}

/// 尾读时图片怎么读（S-03）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImagePolicy {
    /// 图片一律只留占位：张数不变（`image_count`、压缩里的「[附带 N 张图片]」照旧），原文不读进内存。
    Stub,
    /// 最新一条带图的 user 帧原样读（回合只重放它的图），其余带图的帧只留占位。
    LatestUser,
}

/// [`SessionStore::index_tail`] 走快路径的上限：要的行数再多就直接整读索引。
const INDEX_TAIL_FAST_MAX: usize = 4096;
/// 估一行索引的字节数（预览 120 字加别的字段）：快路径第一次从末尾读「行数 × 它」这么多，不够再放大。
const INDEX_LINE_GUESS: u64 = 512;

/// 只读 index.jsonl 末尾，取最后 `n` 行；对不上（见 [`SessionStore::index_tail`]）就返回 None，调用方退回整读。
fn read_index_tail(dir: &Path, n: usize) -> io::Result<Option<Vec<IndexLine>>> {
    let frames_len = fs::metadata(dir.join(FRAMES_FILE))?.len();
    let mut f = match fs::File::open(dir.join(INDEX_FILE)) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = f.metadata()?.len();
    if len == 0 {
        return Ok(None);
    }
    let mut want = (n as u64 + 1) * INDEX_LINE_GUESS;
    loop {
        let from = len.saturating_sub(want);
        f.seek(SeekFrom::Start(from))?;
        let mut buf = Vec::new();
        Read::take(&mut f, len - from).read_to_end(&mut buf)?;
        if buf.last() != Some(&b'\n') {
            return Ok(None);
        }
        let mut rows: Vec<&[u8]> = buf.split(|b| *b == b'\n').filter(|r| !r.iter().all(u8::is_ascii_whitespace)).collect();
        if from > 0 && !rows.is_empty() {
            // 起点多半落在某一行中间：第一段不完整，丢掉
            rows.remove(0);
        }
        if rows.len() < n && from > 0 {
            want = want.saturating_mul(4);
            continue;
        }
        let mut lines = Vec::with_capacity(n.min(rows.len()));
        for r in &rows[rows.len().saturating_sub(n)..] {
            match serde_json::from_slice::<IndexLine>(r) {
                Ok(l) => lines.push(l),
                Err(_) => return Ok(None),
            }
        }
        let contiguous = lines.windows(2).all(|w| w[1].off == w[0].off + w[0].len + 1);
        let ends_at_eof = lines.last().is_some_and(|l| l.off + l.len + 1 == frames_len);
        return Ok((contiguous && ends_at_eof).then_some(lines));
    }
}

/// 按偏移整帧读出来解析（不带图的帧都很小）。外层是读盘错误，内层是解析错误。
fn read_full(file: &mut fs::File, l: &IndexLine) -> io::Result<Result<Frame, serde_json::Error>> {
    file.seek(SeekFrom::Start(l.off))?;
    let mut buf = vec![0u8; l.len as usize];
    file.read_exact(&mut buf)?;
    Ok(serde_json::from_slice(&buf))
}

/// 按偏移流式解析一帧，`images` 里每张图只留占位（见 [`image_stub`]），base64 原文跳过、不分配。
fn read_stub(file: &mut fs::File, l: &IndexLine) -> io::Result<Result<Frame, serde_json::Error>> {
    file.seek(SeekFrom::Start(l.off))?;
    let mut de = serde_json::Deserializer::from_reader(BufReader::new(Read::take(&mut *file, l.len)));
    let parsed = serde::Deserializer::deserialize_map(&mut de, image_stub::FrameStub).and_then(|m| serde_json::from_value::<Frame>(Value::Object(m)));
    match parsed {
        Err(e) if e.is_io() => Err(io::Error::other(e)),
        r => Ok(r),
    }
}

/// 解析不了的帧跳过并记一笔（同 [`SessionStore::load`]）。
fn parse_logged(sid: &str, l: &IndexLine, r: Result<Frame, serde_json::Error>) -> Option<Frame> {
    match r {
        Ok(f) => Some(f),
        Err(e) => {
            tracing::warn!("会话 {sid} 第 {} 帧解析不了：{e}", l.seq);
            None
        }
    }
}

/// 尾读用的反序列化器：整帧照常解析，只有 `images` 里每张图换成占位 `{"mediaType", "omitted": true}`
/// （只留 `mediaType` / `media_type` / `type`），`data`、`url` 之类一律 `IgnoredAny` 跳过。
/// 占位没有 `data` / `url` / `image_url`，所以不会被当成能重放的图；张数不变。
mod image_stub {
    use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
    use serde_json::{Map, Value};
    use std::fmt;

    pub struct FrameStub;

    impl<'de> Visitor<'de> for FrameStub {
        type Value = Map<String, Value>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("一帧（JSON 对象）")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Map::new();
            while let Some(key) = map.next_key::<String>()? {
                let v = if key == "images" { map.next_value_seed(Images)? } else { map.next_value::<Value>()? };
                out.insert(key, v);
            }
            Ok(out)
        }
    }

    /// `images` 字段：数组里每一项换成占位；不是数组就当没有（同 `Frame::image_count` 的口径）。
    struct Images;

    impl<'de> DeserializeSeed<'de> for Images {
        type Value = Value;
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
            d.deserialize_any(self)
        }
    }

    impl<'de> Visitor<'de> for Images {
        type Value = Value;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("图片数组")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
            let mut v = Vec::new();
            while let Some(stub) = seq.next_element_seed(Image)? {
                v.push(stub);
            }
            Ok(Value::Array(v))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(Value::Null)
        }
        fn visit_unit<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_str<E>(self, _: &str) -> Result<Value, E> {
            Ok(Value::Null)
        }
    }

    /// 一张图的占位。
    struct Image;

    impl<'de> DeserializeSeed<'de> for Image {
        type Value = Value;
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
            d.deserialize_any(self)
        }
    }

    impl<'de> Visitor<'de> for Image {
        type Value = Value;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("一张图")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut m = Map::new();
            while let Some(key) = map.next_key::<String>()? {
                if matches!(key.as_str(), "mediaType" | "media_type" | "type") {
                    let v = map.next_value::<Value>()?;
                    m.insert(key, v);
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            m.insert("omitted".into(), Value::Bool(true));
            Ok(Value::Object(m))
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(Value::Null)
        }
        fn visit_unit<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_bool<E>(self, _: bool) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_i64<E>(self, _: i64) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_u64<E>(self, _: u64) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_f64<E>(self, _: f64) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_str<E>(self, _: &str) -> Result<Value, E> {
            Ok(Value::Null)
        }
    }
}

/// 测试用：记下本线程里读了哪些帧（S-03「每一步读的帧数不超过 N」）。只在测试里编进来。
#[cfg(test)]
pub(crate) mod probe {
    use std::cell::RefCell;

    #[derive(Debug, Default, Clone, PartialEq, Eq)]
    pub struct ReadProbe {
        /// 整读帧文件（[`super::SessionStore::load`]）的次数。
        pub full_loads: usize,
        /// 每一次 [`super::SessionStore::read_frames`] 读了几帧。
        pub tail_reads: Vec<usize>,
        /// 原样读了图片的帧数。
        pub full_image_frames: usize,
        /// 图片只留占位的带图帧数。
        pub stubbed_image_frames: usize,
    }

    thread_local! {
        static PROBE: RefCell<ReadProbe> = RefCell::new(ReadProbe::default());
    }

    pub(crate) fn with(f: impl FnOnce(&mut ReadProbe)) {
        PROBE.with(|p| f(&mut p.borrow_mut()));
    }

    /// 取走本线程的记录并清零。
    pub fn take() -> ReadProbe {
        PROBE.with(|p| std::mem::take(&mut *p.borrow_mut()))
    }
}

/// 只挑出 `images[index]` 的反序列化器：别的字段、别的图一律 `IgnoredAny` 跳过。
mod image_pick {
    use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
    use serde_json::Value;
    use std::fmt;

    pub struct FramePick(pub usize);

    impl<'de> Visitor<'de> for FramePick {
        type Value = Option<Value>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("一帧（JSON 对象）")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut found = None;
            while let Some(key) = map.next_key::<String>()? {
                if key == "images" {
                    found = map.next_value_seed(SeqPick(self.0))?;
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(found)
        }
    }

    struct SeqPick(usize);

    impl<'de> DeserializeSeed<'de> for SeqPick {
        type Value = Option<Value>;
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }
    }

    impl<'de> Visitor<'de> for SeqPick {
        type Value = Option<Value>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("图片数组")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut i = 0;
            let mut found = None;
            loop {
                if i == self.0 {
                    match seq.next_element::<Value>()? {
                        Some(v) => found = Some(v),
                        None => break,
                    }
                } else if seq.next_element::<IgnoredAny>()?.is_none() {
                    break;
                }
                i += 1;
            }
            Ok(found)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }
}

/// 把一个会话从一个区搬到另一个区（归档 / 恢复）：整个目录一次改名，同一个文件系统上是原子的。
pub fn move_session(from: &SessionStore, to: &SessionStore, sid: &str) -> io::Result<()> {
    let src = from.dir(sid)?;
    let dst = to.dir(sid)?;
    if !src.join(FRAMES_FILE).is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("没有这个会话：{sid}")));
    }
    if dst.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("目标区已经有 {sid}")));
    }
    fs::create_dir_all(to.root())?;
    fs::rename(&src, &dst)?;
    from.lock_seq().remove(sid);
    Ok(())
}

/// 删除一个会话：先整个目录改名进 `sessions-trash/`（运行时区），再删掉；删到一半被杀也只在回收站里留残骸。
/// 然后立即摘掉它在 2-gram 索引里的来源和分片：索引分片里存着正文，不摘的话删掉的话还能被检索到、还会进导出包。
/// 摘索引失败只记日志——会话已经没了，下一次索引更新会再摘一遍，检索时也会按会话是否还在过滤。
pub fn delete_session(store: &SessionStore, sid: &str) -> io::Result<()> {
    let src = store.dir(sid)?;
    if !src.join(FRAMES_FILE).is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("没有这个会话：{sid}")));
    }
    let trash = store.paths.root().join("sessions-trash");
    fs::create_dir_all(&trash)?;
    let dst = trash.join(format!("{sid}-{}", super::frame::now_ms()));
    fs::rename(&src, &dst)?;
    store.lock_seq().remove(sid);
    fs::remove_dir_all(&dst)?;
    if let Err(e) = crate::echo::ngram::forget_session(&store.paths, sid) {
        tracing::warn!("删除会话后摘索引失败（下一次索引更新会再摘）：{e}");
    }
    Ok(())
}
/// 重建一个会话目录的索引（和写帧互斥）。
pub fn rebuild_index_at(dir: &Path) -> io::Result<()> {
    let lock = dir_lock(dir);
    let _io = hold(&lock);
    rebuild_index_unlocked(dir)
}

/// 重建索引本身；调用方已经拿着这个目录的锁（[`dir_lock`]）。
fn rebuild_index_unlocked(dir: &Path) -> io::Result<()> {
    crate::fsx::atomic_write(&dir.join(INDEX_FILE), build_index_text(dir)?.as_bytes())
}

/// 按帧文件算出索引全文（不落盘）。
fn build_index_text(dir: &Path) -> io::Result<String> {
    let bytes = fs::read(dir.join(FRAMES_FILE))?;
    let mut out = String::new();
    let mut off = 0u64;
    for raw in bytes.split(|b| *b == b'\n') {
        let len = raw.len() as u64;
        if !raw.is_empty()
            && let Ok(frame) = serde_json::from_slice::<Frame>(raw)
        {
            out.push_str(&encode_index(&index_line(&frame, off, len)));
            out.push('\n');
        }
        off += len + 1;
    }
    Ok(out)
}

/// `authority::REBUILDERS` 用：重建 `sessions/<sid>/index.jsonl`。
pub fn rebuild_index_file(paths: &Paths, rel: &str) -> io::Result<()> {
    let dir = Path::new(rel).parent().ok_or_else(|| bad("索引路径没有上级目录"))?;
    rebuild_index_at(&paths.root().join(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, SessionStore) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
        (dir, SessionStore::new(paths))
    }

    fn text(t: &str) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("text".into(), json!(t));
        m
    }

    /// 会话头带规范 UUID 的 actorUuid；桌面版没有这个字段的会话按 id 推一个固定的。
    #[test]
    fn actor_uuid_in_header() {
        let (_d, s) = store();
        let m = s.create(Some("第一个会话")).unwrap();
        assert!(crate::ledger::is_canonical_uuid(&m.actor_uuid), "{}", m.actor_uuid);
        assert!(is_session_id(&m.id));
        let h = s.header(&m.id).unwrap();
        assert_eq!(h.str_field("actorUuid"), Some(m.actor_uuid.as_str()));
        assert_eq!((h.seq, h.kind.as_str(), h.fields["v"].as_u64(), h.str_field("title")), (0, "session", Some(1), Some("第一个会话")));
        // 桌面版写的会话头：没有 actorUuid
        let sid = "s_0123456789abcdef";
        let dir = s.dir(sid).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(FRAMES_FILE), "{\"seq\":0,\"t\":1,\"type\":\"session\",\"v\":1,\"id\":\"s_0123456789abcdef\",\"cwd\":\"D:/x\",\"persona\":null}\n").unwrap();
        let a = s.actor_uuid(sid).unwrap();
        assert!(crate::ledger::is_canonical_uuid(&a));
        assert_eq!(a, s.actor_uuid(sid).unwrap(), "推出来的身份是固定的");
        assert_ne!(a, derived_actor_uuid("s_1111111111111111"));
    }

    #[test]
    fn append_assigns_seq_keeps_unknown_fields_and_index_matches() {
        let (_d, s) = store();
        let m = s.create(None).unwrap();
        s.append(&m.id, FrameType::User, text("你好")).unwrap();
        let mut f = text("回答");
        f.insert("someFutureField".into(), json!({"a": [1, 2]}));
        s.append(&m.id, FrameType::Assistant, f).unwrap();
        let frames = s.load(&m.id).unwrap();
        assert_eq!(frames.iter().map(|f| f.seq).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(frames[2].fields["someFutureField"], json!({"a": [1, 2]}), "不认识的字段原样保留");
        let idx = s.index(&m.id).unwrap();
        assert_eq!(idx.len(), 3);
        assert_eq!(s.read_frame_at(&m.id, &idx[1]).unwrap().text(), "你好", "按偏移读出来的就是那一帧");
        // 索引删掉重建：逐字节一致
        let dir = s.dir(&m.id).unwrap();
        let before = fs::read(dir.join(INDEX_FILE)).unwrap();
        fs::remove_file(dir.join(INDEX_FILE)).unwrap();
        s.rebuild_index(&m.id).unwrap();
        assert_eq!(fs::read(dir.join(INDEX_FILE)).unwrap(), before);
        // 新开一个存储（模拟重启）接着追加，seq 接得上
        let s2 = SessionStore::new(s.paths().clone());
        assert_eq!(s2.append(&m.id, FrameType::User, text("再来")).unwrap().seq, 3);
        assert_eq!(s2.list().unwrap()[0].frames, 4);
    }

    #[test]
    fn torn_tail_is_repaired_on_next_append() {
        let (_d, s) = store();
        let m = s.create(None).unwrap();
        s.append(&m.id, FrameType::User, text("完整的一帧")).unwrap();
        let path = s.dir(&m.id).unwrap().join(FRAMES_FILE);
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"seq\":2,\"t\":1,\"type\":\"assi").unwrap();
        drop(f);
        let s2 = SessionStore::new(s.paths().clone());
        let fr = s2.append(&m.id, FrameType::Assistant, text("接着写")).unwrap();
        assert_eq!(fr.seq, 2);
        let frames = s2.load(&m.id).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(s2.index(&m.id).unwrap().len(), 3, "索引跟着修好");
    }

    /// 确定性复现：写方「写完帧、还没写索引行」的那一刻，另一个存储实例来读。
    /// 读方必须等写方写完再判断；旧实现会当场自己重建，写方随后再追加一行，索引里就多出一行重复的。
    #[test]
    fn reader_waits_for_writer_between_frame_and_index_line() {
        let (_d, s) = store();
        let m = s.create(None).unwrap();
        s.append(&m.id, FrameType::User, text("一")).unwrap();
        let dir = s.dir(&m.id).unwrap();
        // 扮演写方：拿着这个目录的锁，先把帧写进帧文件
        let lock = dir_lock(&dir);
        let io = hold(&lock);
        let frame = Frame { seq: 2, t: now_ms(), kind: FrameType::User.as_str().into(), fields: text("二") };
        let line = serde_json::to_string(&frame).unwrap();
        let off = fs::metadata(dir.join(FRAMES_FILE)).unwrap().len();
        OpenOptions::new().append(true).open(dir.join(FRAMES_FILE)).unwrap().write_all(format!("{line}\n").as_bytes()).unwrap();
        // 这时另一个实例来读
        let reader = SessionStore::new(s.paths().clone());
        let sid = m.id.clone();
        let h = std::thread::spawn(move || reader.index(&sid).unwrap().iter().map(|l| l.seq).collect::<Vec<u64>>());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!h.is_finished(), "读方发现索引落后时要等写方写完，不能自己先重建");
        // 写方补上索引行、放锁
        let entry = encode_index(&index_line(&frame, off, line.len() as u64));
        OpenOptions::new().append(true).open(dir.join(INDEX_FILE)).unwrap().write_all(format!("{entry}\n").as_bytes()).unwrap();
        drop(io);
        assert_eq!(h.join().unwrap(), [0, 1, 2]);
        let seqs: Vec<u64> = s.index(&m.id).unwrap().iter().map(|l| l.seq).collect();
        assert_eq!(seqs, [0, 1, 2], "索引里没有重复的帧");
    }

    /// 压力：一边追加、一边有别的线程（另一个存储实例，像心跳那样）翻页和列会话，读到的帧永远严格递增、不重复。
    /// （竞争窗口很窄，这条不保证能复现旧问题；确定性的复现在上面那条。）
    #[test]
    fn concurrent_reads_never_duplicate_index_lines() {
        let (_d, s) = store();
        let s = std::sync::Arc::new(s);
        let sid = s.create(None).unwrap().id;
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let readers: Vec<_> = (0..3)
            .map(|k| {
                let reader = SessionStore::new(s.paths().clone());
                let (sid, done) = (sid.clone(), done.clone());
                std::thread::spawn(move || {
                    let mut checks = 0u32;
                    while !done.load(std::sync::atomic::Ordering::Relaxed) || checks == 0 {
                        let seqs: Vec<u64> = if k == 0 {
                            reader.page(&sid, None, 50).unwrap().items.iter().map(|(l, _)| l.seq).collect()
                        } else {
                            let _ = reader.list().unwrap();
                            reader.index(&sid).unwrap().iter().map(|l| l.seq).collect()
                        };
                        assert!(seqs.windows(2).all(|w| w[1] > w[0]), "读到重复或乱序的帧：{seqs:?}");
                        checks += 1;
                    }
                    checks
                })
            })
            .collect();
        for i in 0..150 {
            s.append(&sid, FrameType::User, text(&format!("第 {i} 帧"))).unwrap();
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        for r in readers {
            assert!(r.join().unwrap() > 0);
        }
        let idx = s.index(&sid).unwrap();
        assert_eq!(idx.len(), 151, "头帧加 150 帧，一行不多一行不少");
        assert!(idx.windows(2).all(|w| w[1].seq == w[0].seq + 1));
    }

    /// 已经落盘的坏索引会自愈：重复的行（偏移不递增）在读时重建；写完帧没写索引就被杀（少一行），下次追加前补上。
    #[test]
    fn duplicate_or_missing_index_lines_self_heal() {
        let (_d, s) = store();
        let m = s.create(None).unwrap();
        for t in ["一", "二", "三"] {
            s.append(&m.id, FrameType::User, text(t)).unwrap();
        }
        let path = s.dir(&m.id).unwrap().join(INDEX_FILE);
        let good = fs::read_to_string(&path).unwrap();
        // 重复的末行：最后一行照样收在帧文件末尾，旧实现会把它当成一致的
        let last = good.lines().last().unwrap().to_string();
        fs::write(&path, format!("{good}{last}\n")).unwrap();
        let s2 = SessionStore::new(s.paths().clone());
        assert_eq!(s2.page(&m.id, None, 10).unwrap().items.len(), 4, "读的时候重建，不再有重复");
        assert_eq!(fs::read_to_string(&path).unwrap(), good, "盘上的索引也修好了");
        // 少一行（写完帧、没写索引就被杀）：接着追加，先补齐再写
        let mut lines: Vec<&str> = good.lines().collect();
        lines.pop();
        fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();
        let s3 = SessionStore::new(s.paths().clone());
        s3.append(&m.id, FrameType::User, text("四")).unwrap();
        let seqs: Vec<u64> = s3.index(&m.id).unwrap().iter().map(|l| l.seq).collect();
        assert_eq!(seqs, [0, 1, 2, 3, 4], "缺的那一行补上了，没有被新的一行盖住");
    }

    /// 翻页只读索引、按偏移流式读需要的帧，`images` 整个跳过：图片数据就算根本不是合法 base64 也照样翻得动；
    /// 原图只通过 frame_image 按需取，且只取那一张。
    #[test]
    fn paging_never_decodes_base64() {
        let (_d, s) = store();
        let m = s.create(None).unwrap();
        let junk = "!".repeat(3 * 1024 * 1024); // 3MB、不是 base64：一旦有人去解码就会报错
        for i in 0..30 {
            let mut f = text(&format!("第 {i} 帧"));
            if i % 10 == 5 {
                f.insert("images".into(), json!([{"mediaType": "image/png", "data": junk}, {"mediaType": "image/jpeg", "data": "QUJD"}]));
            }
            s.append(&m.id, FrameType::User, f).unwrap();
        }
        let t0 = std::time::Instant::now();
        let p = s.page(&m.id, None, 10).unwrap();
        assert!(p.has_more);
        assert_eq!(p.items.iter().map(|(l, _)| l.seq).collect::<Vec<_>>(), (21..=30).collect::<Vec<u64>>());
        let (line, lite) = &p.items[5]; // seq 26 = 第 25 帧，带图
        assert_eq!((line.images, lite.text.as_deref()), (2, Some("第 25 帧")));
        let p2 = s.page(&m.id, Some(21), 10).unwrap();
        assert_eq!(p2.items.first().unwrap().0.seq, 11);
        let all = s.page(&m.id, Some(11), 100).unwrap();
        assert!(!all.has_more && all.items.len() == 11, "最前面是会话头");
        assert!(t0.elapsed() < std::time::Duration::from_secs(5));
        // 按需取图：只取那一张
        assert_eq!(s.frame_image(&m.id, 26, 1).unwrap(), Some(("image/jpeg".to_string(), "QUJD".to_string())));
        assert_eq!(s.frame_image(&m.id, 26, 0).unwrap().unwrap().1.len(), junk.len());
        assert_eq!(s.frame_image(&m.id, 26, 2).unwrap(), None);
        assert_eq!(s.frame_image(&m.id, 25, 0).unwrap(), None, "这帧没图");
    }

    /// S-03 尾读：索引只读末尾一段，结果和整读索引取尾一致；没图的帧和整读帧文件逐字段一致；
    /// 索引对不上（重复的末行）时退回整读、顺手修好。
    #[test]
    fn tail_read_matches_full_read() {
        let (_d, s) = store();
        let m = s.create(None).unwrap();
        for i in 0..300 {
            let mut f = text(&format!("第 {i} 帧：{}", "字".repeat(i % 7 * 30)));
            f.insert("someFutureField".into(), json!({"i": i}));
            s.append(&m.id, if i % 2 == 0 { FrameType::User } else { FrameType::Assistant }, f).unwrap();
        }
        let full = s.load(&m.id).unwrap();
        let idx = s.index(&m.id).unwrap();
        for n in [1, 7, 160, 301, 500] {
            let tail = s.index_tail(&m.id, n).unwrap();
            assert_eq!(tail, idx[idx.len().saturating_sub(n)..].to_vec(), "n = {n}");
            let frames = s.load_tail(&m.id, n, ImagePolicy::LatestUser).unwrap();
            assert_eq!(frames, full[full.len().saturating_sub(n)..].to_vec(), "n = {n}");
        }
        assert!(s.index_tail(&m.id, 0).unwrap().is_empty());
        // 重复的末行：快路径发现偏移不首尾相接，退回整读，整读那边会重建
        let path = s.dir(&m.id).unwrap().join(INDEX_FILE);
        let good = fs::read_to_string(&path).unwrap();
        let last = good.lines().last().unwrap().to_string();
        fs::write(&path, format!("{good}{last}\n")).unwrap();
        let s2 = SessionStore::new(s.paths().clone());
        assert_eq!(s2.index_tail(&m.id, 3).unwrap().iter().map(|l| l.seq).collect::<Vec<_>>(), [298, 299, 300]);
        assert_eq!(fs::read_to_string(&path).unwrap(), good, "盘上的索引也修好了");
    }

    /// S-03 尾读不碰旧图：带图的旧帧只留占位（张数不变、没有 data），只有最新一条带图的 user 帧原样读；
    /// 图片数据就算根本不是合法 base64、几 MB 大，也不会被解析成字符串。
    #[test]
    fn tail_read_stubs_old_images() {
        let (_d, s) = store();
        let m = s.create(None).unwrap();
        let junk = "!".repeat(3 * 1024 * 1024);
        for i in 0..40 {
            let mut f = text(&format!("第 {i} 帧"));
            if i % 10 == 5 {
                let data = if i == 35 { "QUJD".to_string() } else { junk.clone() };
                f.insert("images".into(), json!([{"mediaType": "image/png", "data": data}, {"type": "image_url", "image_url": {"url": "data:x"}}]));
            }
            s.append(&m.id, FrameType::User, f).unwrap();
        }
        probe::take();
        let frames = s.load_tail(&m.id, 30, ImagePolicy::LatestUser).unwrap();
        assert_eq!(frames.len(), 30);
        let by_seq = |seq: u64| frames.iter().find(|f| f.seq == seq).unwrap().clone();
        // seq 36 = 第 35 帧：最新带图的 user，原样
        assert_eq!(by_seq(36).fields["images"][0]["data"], "QUJD");
        assert_eq!(by_seq(36).fields["images"][1]["image_url"]["url"], "data:x");
        // seq 26 / 16 = 第 25 / 15 帧：只留占位
        for seq in [26, 16] {
            let f = by_seq(seq);
            assert_eq!(f.image_count(), 2);
            assert_eq!(f.fields["images"], json!([{"mediaType": "image/png", "omitted": true}, {"type": "image_url", "omitted": true}]));
            assert_eq!(f.text(), format!("第 {} 帧", seq - 1));
        }
        let p = probe::take();
        assert_eq!((p.tail_reads, p.full_image_frames, p.stubbed_image_frames, p.full_loads), (vec![30], 1, 2, 0));
        // 一律占位：最新的那条也只留占位
        let stubbed = s.load_tail(&m.id, 30, ImagePolicy::Stub).unwrap();
        assert_eq!(stubbed.iter().find(|f| f.seq == 36).unwrap().fields["images"][0], json!({"mediaType": "image/png", "omitted": true}));
        // 最新那条带图帧的图没有数据（不会被重放）：再往前找一条有数据的原样读
        let mut f = text("新图但没数据");
        f.insert("images".into(), json!([{"mediaType": "image/png", "data": ""}]));
        s.append(&m.id, FrameType::User, f).unwrap();
        let frames = s.load_tail(&m.id, 30, ImagePolicy::LatestUser).unwrap();
        assert_eq!(frames.iter().find(|f| f.seq == 36).unwrap().fields["images"][0]["data"], "QUJD");
    }

    #[test]
    fn bad_ids_rejected() {
        let (_d, s) = store();
        for id in ["", "../x", "s_XYZ", "s_0123456789abcdeg", "s_0123456789abcdef0"] {
            assert!(s.dir(id).is_err(), "{id}");
        }
    }
}
