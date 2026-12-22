//! FocusState 的读取与置顶（FFI 20 A 节，内核 K-04 `soul_core::agent::focus`）。界面：「聚焦」弹层。

use soul_core::agent::focus::{self, FocusState, PinKind};

use crate::engine::SoulEngine;
use crate::error::SoulError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FocusPinKind {
    Goal,
    Constraint,
    File,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusPinInput {
    pub kind: FocusPinKind,
    #[uniffi(default = None)]
    pub id: Option<String>,
    #[uniffi(default = None)]
    pub text: Option<String>,
    #[uniffi(default = None)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusGoal {
    /// 固定是 `goal`。
    pub pin_id: String,
    pub text: String,
    /// `auto` / `manual`。
    pub source: String,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusConstraint {
    pub pin_id: String,
    pub text: String,
    /// `hard_constraint` / `high_surprise` / `manual`。
    pub source: String,
    /// 出处门牌。
    pub reference: Option<String>,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusFile {
    /// `file:<path>`。
    pub pin_id: String,
    pub path: String,
    /// `read` / `write`。
    pub op: String,
    pub pinned: bool,
    /// 毫秒时间戳。
    pub touched_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusStep {
    pub title: String,
    /// `pending` / `running` / `done`。
    pub status: String,
    pub completed: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusNote {
    pub pin_id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FocusStateView {
    pub goal: Option<FocusGoal>,
    pub constraints: Vec<FocusConstraint>,
    pub active_files: Vec<FocusFile>,
    pub current_step: Option<FocusStep>,
    pub notes: Vec<FocusNote>,
    /// 本地时区 ISO 8601。
    pub updated_at: Option<String>,
    /// 下一步包尾里这一段约多少 token（按「有更早的历史」估）；0 表示不渲染。
    pub render_tokens: u32,
    /// 没置顶的项被预算挤掉了一部分。
    pub truncated: bool,
}

fn view(s: &FocusState) -> FocusStateView {
    let r = focus::render_detail(s, "", true);
    let render_tokens = r.text.as_deref().map(|t| soul_core::agent::context::estimate_tokens(&format!("===== {} =====\n{t}", focus::TITLE))).unwrap_or(0) as u32;
    FocusStateView {
        goal: (!s.goal.text.is_empty()).then(|| FocusGoal {
            pin_id: "goal".into(),
            text: s.goal.text.clone(),
            source: if s.goal.source.is_empty() { "auto".into() } else { s.goal.source.clone() },
            pinned: s.goal.pinned,
        }),
        constraints: s
            .constraints
            .iter()
            .map(|c| FocusConstraint { pin_id: c.id.clone(), text: c.text.clone(), source: c.source.clone(), reference: c.reference.clone(), pinned: c.pinned })
            .collect(),
        active_files: s
            .active_files
            .iter()
            .map(|f| FocusFile { pin_id: format!("file:{}", f.path), path: f.path.clone(), op: f.op.clone(), pinned: f.pinned, touched_at: f.touched_at })
            .collect(),
        current_step: s.current_step.as_ref().map(|c| FocusStep { title: c.title.clone(), status: c.status.clone(), completed: c.completed, total: c.total }),
        notes: s.notes.iter().map(|n| FocusNote { pin_id: n.id.clone(), text: n.text.clone() }).collect(),
        updated_at: s.updated_at.clone(),
        render_tokens,
        truncated: r.truncated,
    }
}

impl SoulEngine {
    fn focus_dir(&self, sid: &str) -> Result<std::path::PathBuf, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, sid) else {
            return Err(SoulError::NotFound { what: format!("会话 {sid}") });
        };
        store.dir(sid).map_err(|e| SoulError::Io { detail: e.to_string() })
    }

    fn focus_save(&self, dir: &std::path::Path, s: &FocusState) -> Result<(), SoulError> {
        focus::save(dir, s).map_err(|e| SoulError::Io { detail: e.to_string() })
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 这个会话的聚焦态。没有 `focus.json` 时给空的；会话不存在报 `NotFound`。
    pub fn focus_state(&self, session_id: String) -> Result<FocusStateView, SoulError> {
        let dir = self.focus_dir(&session_id)?;
        Ok(view(&focus::load(&dir, &session_id)))
    }

    /// 置顶一项（目标 / 约束 / 文件 / 便签），从下一步起生效。便签每条 ≤ 200 字、最多 8 条（`Invalid(FOCUS_PIN_LIMIT)`），
    /// 置顶合计 ≤ 600 token（`Invalid(FOCUS_PIN_BUDGET)`），超了不写入。整体只读报 `ReadOnly`。
    pub fn focus_pin(&self, session_id: String, input: FocusPinInput) -> Result<FocusStateView, SoulError> {
        let dir = self.focus_dir(&session_id)?;
        self.inner.writable()?;
        let kind = match input.kind {
            FocusPinKind::Goal => PinKind::Goal,
            FocusPinKind::Constraint => PinKind::Constraint,
            FocusPinKind::File => PinKind::File,
            FocusPinKind::Note => PinKind::Note,
        };
        let cur = focus::load(&dir, &session_id);
        let now_ms = soul_core::session::frame::now_ms();
        let next = focus::pin(&cur, kind, input.id.as_deref(), input.text.as_deref(), input.path.as_deref(), &soul_core::clock::now_local_iso(), now_ms)
            .map_err(|e| SoulError::invalid(e.code, e.field, e.message))?;
        self.focus_save(&dir, &next)?;
        Ok(view(&next))
    }

    /// 取消置顶（`pinId` 用 `FocusStateView` 里给的）；便签是删除。找不到原样返回。整体只读报 `ReadOnly`。
    pub fn focus_unpin(&self, session_id: String, pin_id: String) -> Result<FocusStateView, SoulError> {
        let dir = self.focus_dir(&session_id)?;
        self.inner.writable()?;
        let cur = focus::load(&dir, &session_id);
        let next = focus::unpin(&cur, &pin_id, &soul_core::clock::now_local_iso());
        if next != cur {
            self.focus_save(&dir, &next)?;
        }
        Ok(view(&next))
    }
}
