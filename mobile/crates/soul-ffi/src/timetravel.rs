//! 检查点时间旅行（FFI 19，UI-CONTRACT §1.19 A）。内核在 `soul_core::session::timetravel`，这里只做类型、规则和两步确认。
//!
//! - 书签、回溯都是只追加的事件帧，原话一帧不删；回溯只移动活跃视图。
//! - 回溯分两步：`rewind_preview` 给一个确认令牌（120 秒、只能用一次、绑定会话 + 检查点 + 当前活跃头），
//!   `rewind_to_checkpoint` 带着它执行；中间又说了话（活跃头变了）报 `Gate(REWIND_STALE)`。
//! - 对回溯时自动打的保护书签再回溯一次就是撤销。

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use soul_core::session::timetravel as tt;

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;

/// 确认令牌的有效期。
pub const REWIND_TOKEN_TTL: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CheckpointInfo {
    pub checkpoint_id: String,
    pub seq: u64,
    /// ISO 8601（本地时区）；「会话开头」为空串。
    pub created_at: String,
    /// `bookmark` / `safety` / `compaction` / `base`。
    pub kind: String,
    pub reason: String,
    /// 最多 180 字，脱敏。
    pub label: String,
    pub frame_count: u32,
    pub estimated_tokens: u64,
    /// 时间轴上要高亮的那一个（当前活跃视图所在分支上最近的检查点）；整条时间轴恰好一个。
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CheckpointStat {
    pub frame_count: u32,
    pub estimated_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiffPreview {
    pub seq: u64,
    pub kind: String,
    pub preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CheckpointDiff {
    pub from_id: String,
    pub to_id: String,
    pub from: CheckpointStat,
    pub to: CheckpointStat,
    pub delta_frames: i64,
    pub delta_tokens: i64,
    pub added_kinds: HashMap<String, u32>,
    pub removed_kinds: HashMap<String, u32>,
    pub added_previews: Vec<DiffPreview>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RewindPreview {
    pub checkpoint_id: String,
    pub target_seq: u64,
    pub hidden_frames: u32,
    pub hidden_tokens: u64,
    pub confirm_token: String,
    pub expires_in_sec: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RewindResult {
    pub safety_checkpoint_id: String,
    pub active_frame_count: u32,
}

/// `frames()` 里回溯控制帧的说明（`FrameView.kind = "rewind"`）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RewindMark {
    pub target_checkpoint_id: String,
    pub label: String,
    pub hidden_frames: u32,
    pub safety_checkpoint_id: String,
}

/// 一张确认令牌。
#[derive(Debug, Clone)]
pub(crate) struct Ticket {
    sid: String,
    checkpoint: String,
    head: u64,
    expires: Instant,
}

#[derive(Default)]
pub(crate) struct Tickets(Mutex<HashMap<String, Ticket>>);

impl Tickets {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Ticket>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn io_err(e: std::io::Error) -> SoulError {
    if e.kind() == std::io::ErrorKind::NotFound {
        return SoulError::NotFound { what: e.to_string() };
    }
    SoulError::Io { detail: e.to_string() }
}

fn local_iso(ms: u64) -> String {
    use chrono::TimeZone;
    if ms == 0 {
        return String::new();
    }
    chrono::Local.timestamp_millis_opt(ms as i64).single().map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Millis, false)).unwrap_or_default()
}

fn store<'a>(inner: &'a Inner, sid: &str) -> Result<&'a soul_core::session::SessionStore, SoulError> {
    crate::p5::store_for(inner, sid).map(|(s, _)| s).ok_or_else(|| SoulError::NotFound { what: format!("会话 {sid}") })
}

fn view(c: tt::Checkpoint) -> CheckpointInfo {
    CheckpointInfo {
        checkpoint_id: c.id,
        seq: c.seq,
        created_at: local_iso(c.t),
        kind: c.kind.into(),
        reason: c.reason,
        label: c.label,
        frame_count: c.frame_count,
        estimated_tokens: c.estimated_tokens,
        current: c.current,
    }
}

/// 回溯控制帧 → `RewindMark`（`frames()` 用）。
pub(crate) fn rewind_mark(fields: &serde_json::Map<String, serde_json::Value>) -> RewindMark {
    let s = |k: &str| fields.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    RewindMark {
        target_checkpoint_id: s("targetCheckpointId"),
        label: s("label"),
        hidden_frames: fields.get("hiddenFrames").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        safety_checkpoint_id: s("safetyCheckpointId"),
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 时间轴（时间升序）：书签、保护书签、压缩检查点，没有书签时另给「会话开头」。只给元数据和脱敏摘要。
    pub fn checkpoints(&self, session_id: String) -> Result<Vec<CheckpointInfo>, SoulError> {
        self.inner.alive()?;
        let s = store(&self.inner, &session_id)?;
        Ok(tt::list(s, &session_id).map_err(io_err)?.into_iter().map(view).collect())
    }

    /// 在当前活跃头打一个书签。回合在跑、正在换气报 `Busy(TURN_ACTIVE)`；整体只读报 `ReadOnly`。
    #[uniffi::method(default(label = None))]
    pub fn create_checkpoint(&self, session_id: String, label: Option<String>) -> Result<CheckpointInfo, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let s = store(&self.inner, &session_id)?;
        crate::p5::while_idle(&self.inner, &session_id, || {
            tt::create(s, &session_id, label.as_deref().unwrap_or("").trim(), "manual", false).map(view).map_err(io_err)
        })
    }

    /// 比较两个检查点，或者一个检查点和当前（`to_id = "current"`）。
    pub fn checkpoint_diff(&self, session_id: String, from_id: String, to_id: String) -> Result<CheckpointDiff, SoulError> {
        self.inner.alive()?;
        let s = store(&self.inner, &session_id)?;
        let d = tt::diff(s, &session_id, &from_id, &to_id).map_err(io_err)?;
        let stat = |x: tt::Stat| CheckpointStat { frame_count: x.frame_count, estimated_tokens: x.estimated_tokens };
        Ok(CheckpointDiff {
            delta_frames: i64::from(d.to.frame_count) - i64::from(d.from.frame_count),
            delta_tokens: d.to.estimated_tokens as i64 - d.from.estimated_tokens as i64,
            from: stat(d.from),
            to: stat(d.to),
            from_id,
            to_id,
            added_kinds: d.added_kinds.into_iter().collect(),
            removed_kinds: d.removed_kinds.into_iter().collect(),
            added_previews: d.added_previews.into_iter().map(|(seq, kind, preview)| DiffPreview { seq, kind, preview }).collect(),
        })
    }

    /// 回溯第一步：会跳过多少帧、多少 token，和一个确认令牌（120 秒、只能用一次）。
    pub fn rewind_preview(&self, session_id: String, checkpoint_id: String) -> Result<RewindPreview, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let s = store(&self.inner, &session_id)?;
        crate::p5::busy(&self.inner, &session_id)?;
        let p = tt::preview(s, &session_id, &checkpoint_id).map_err(io_err)?;
        let token = format!("rw_{}", uuid_like());
        let mut t = self.inner.rewind_tickets.lock();
        t.retain(|_, v| v.expires > Instant::now());
        t.insert(token.clone(), Ticket { sid: session_id, checkpoint: checkpoint_id.clone(), head: p.head, expires: Instant::now() + REWIND_TOKEN_TTL });
        Ok(RewindPreview {
            checkpoint_id,
            target_seq: p.target_seq,
            hidden_frames: p.hidden.frame_count,
            hidden_tokens: p.hidden.estimated_tokens,
            confirm_token: token,
            expires_in_sec: REWIND_TOKEN_TTL.as_secs() as u32,
        })
    }

    /// 回溯第二步：带着预览给的令牌执行。先自动打保护书签，再落回溯帧。对保护书签再回溯一次就是撤销。
    pub fn rewind_to_checkpoint(&self, session_id: String, checkpoint_id: String, confirm_token: String) -> Result<RewindResult, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let s = store(&self.inner, &session_id)?;
        let ticket = self.inner.rewind_tickets.lock().remove(&confirm_token);
        let Some(ticket) = ticket.filter(|t| t.sid == session_id && t.checkpoint == checkpoint_id && t.expires > Instant::now()) else {
            return Err(SoulError::invalid("REWIND_TOKEN_INVALID", "confirmToken", "确认令牌不对、过期了或者已经用过：请重新预览"));
        };
        crate::p5::while_idle(&self.inner, &session_id, || {
            let now = tt::preview(s, &session_id, &checkpoint_id).map_err(io_err)?;
            if now.head != ticket.head {
                return Err(SoulError::Gate { code: "REWIND_STALE".into(), detail: "预览以后会话又有了新内容：请重新预览".into() });
            }
            let r = tt::rewind(s, &session_id, &checkpoint_id).map_err(io_err)?;
            Ok(RewindResult { safety_checkpoint_id: r.safety_id, active_frame_count: r.active_frames })
        })
    }
}

fn uuid_like() -> String {
    use ring::rand::SecureRandom;
    let mut b = [0u8; 12];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}
