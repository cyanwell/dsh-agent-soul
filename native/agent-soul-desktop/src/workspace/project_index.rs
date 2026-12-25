//! Persisted, lightweight project and draft index for the conversation workspace.
#![allow(dead_code)]
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn default_true() -> bool {
    true
}

pub fn now_iso_compact() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("ts-{secs}")
}

pub fn next_unique_id(prefix: &str, seed: usize) -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{prefix}-{ms}-{seed}")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WorkspaceProject {
    pub id: String,
    pub name: String,
    pub shared_refs: Vec<String>,
    pub rounds: Vec<ProjectRound>,
    pub active_round_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProjectRound {
    pub id: String,
    pub title: String,
    pub goal: String,
    pub groups: Vec<RoundGroup>,
    pub last_selected_group_id: Option<String>,
    pub last_selected_version: Option<u32>,
}

impl ProjectRound {
    /// Count of groups that currently have a Ready draft or at least one version ready for review.
    pub fn ready_group_count(&self) -> usize {
        self.groups
            .iter()
            .filter(|g| g.status == GroupStatus::Ready || !g.versions.is_empty())
            .count()
    }

    pub fn progress_label(&self) -> String {
        let total = self.groups.len().max(1);
        format!("{}/{total} 已交稿", self.ready_group_count())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GroupStatus {
    #[default]
    Idle,
    Running,
    Ready,
    Failed,
    NeedsDecision,
}

impl GroupStatus {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Idle => "未开始",
            Self::Running => "生成中",
            Self::Ready => "已交稿",
            Self::Failed => "失败",
            Self::NeedsDecision => "待决策",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RoundGroup {
    pub id: String,
    pub label: String,
    pub session_id: String,
    pub status: GroupStatus,
    pub own_refs: Vec<String>,
    pub versions: Vec<DraftVersion>,
    /// True when this group uses the project's shared references; false when using independent refs.
    #[serde(default = "default_true")]
    pub use_shared_refs: bool,
    /// Highest version the user has explicitly viewed/reviewed (0 means unseen).
    #[serde(default)]
    pub viewed_latest_version: u32,
    /// Optional human-readable failure reason when `status == GroupStatus::Failed`.
    #[serde(default)]
    pub failure_reason: Option<String>,
    /// Optional pending decision summary when `status == GroupStatus::NeedsDecision`.
    #[serde(default)]
    pub decision_prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DraftVersion {
    pub version: u32,
    pub parent_version: Option<u32>,
    pub title: String,
    pub summary: String,
    pub asset_path: Option<String>,
    pub annotations: Vec<RegionAnnotation>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RegionAnnotation {
    pub id: String,
    /// Normalized [x0, y0, x1, y1] in 0.0..=1.0 relative to the image draw rect.
    pub rect_norm: [f32; 4],
    pub note: String,
    pub bound_version: u32,
}

impl RegionAnnotation {
    pub fn normalized_rect(mut rect: [f32; 4]) -> [f32; 4] {
        for v in &mut rect {
            *v = v.clamp(0.0, 1.0);
        }
        let x0 = rect[0].min(rect[2]);
        let y0 = rect[1].min(rect[3]);
        let x1 = rect[0].max(rect[2]);
        let y1 = rect[1].max(rect[3]);
        [x0, y0, x1, y1]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    #[default]
    ThisRound,
    ThisProject,
    GlobalLongTerm,
}

impl MemoryScope {
    pub const ALL: [Self; 3] = [Self::ThisRound, Self::ThisProject, Self::GlobalLongTerm];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ThisRound => "仅本轮",
            Self::ThisProject => "本项目",
            Self::GlobalLongTerm => "全局长期",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PinnedMemoryNote {
    pub id: String,
    pub message_id: String,
    pub excerpt: String,
    pub scope: MemoryScope,
    pub source_session_id: String,
    pub created_at: String,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub round_id: Option<String>,
    /// Honest backend sync status for `GlobalLongTerm` notes (never silently faked).
    #[serde(default)]
    pub backend_sync_status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceResumeState {
    pub last_session_id: Option<String>,
    pub last_project_id: Option<String>,
    pub last_round_id: Option<String>,
    pub last_group_id: Option<String>,
    pub last_version: Option<u32>,
    pub last_scroll_offset: f32,
    pub unsent_drafts: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub restore_enabled: bool,
}

impl Default for WorkspaceResumeState {
    fn default() -> Self {
        Self {
            last_session_id: None,
            last_project_id: None,
            last_round_id: None,
            last_group_id: None,
            last_version: None,
            last_scroll_offset: 0.0,
            unsent_drafts: BTreeMap::new(),
            restore_enabled: true,
        }
    }
}

/// Real resume card payload for the new-chat landing screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeCardInfo {
    pub project_id: String,
    pub project_name: String,
    pub round_id: String,
    pub round_title: String,
    pub group_id: String,
    pub group_label: String,
    pub version: u32,
    pub session_id: String,
}

/// Cross-group pending item surfaced in the Left Rail "等我处理" section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttentionItem {
    pub project_id: String,
    pub project_name: String,
    pub round_id: String,
    pub round_title: String,
    pub group_id: String,
    pub group_label: String,
    pub session_id: String,
    pub status: GroupStatus,
    pub latest_version: Option<u32>,
    pub summary: String,
}

/// Returned when an annotation targets an older version while a newer draft already exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionConflictInfo {
    pub group_id: String,
    pub group_label: String,
    pub annotated_version: u32,
    pub latest_version: u32,
}

/// Per-group reference configuration when creating a new 甲/乙/丙 round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRefSpec {
    pub label: String,
    pub use_shared_refs: bool,
    pub own_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WorkspaceProjectIndex {
    pub projects: Vec<WorkspaceProject>,
    pub pinned_notes: Vec<PinnedMemoryNote>,
    pub resume: WorkspaceResumeState,
}

impl WorkspaceProjectIndex {
    pub fn path_in(prefs_dir: &Path) -> PathBuf {
        prefs_dir.join("workspace-projects.json")
    }

    pub fn load(prefs_dir: &Path) -> Result<Self, String> {
        let path = Self::path_in(prefs_dir);
        match File::open(&path) {
            Ok(mut file) => {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)
                    .map_err(|e| format!("read {}: {e}", path.display()))?;
                serde_json::from_slice(&bytes).map_err(|e| format!("parse {}: {e}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("open {}: {e}", path.display())),
        }
    }

    /// Write-and-sync a sibling temporary file, then atomically replace the index.
    pub fn save_atomic(&self, prefs_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(prefs_dir)
            .map_err(|e| format!("create {}: {e}", prefs_dir.display()))?;
        let path = Self::path_in(prefs_dir);
        let tmp = path.with_extension(format!(
            "json.{}.{}.tmp",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("serialize workspace index: {e}"))?;
        let result = (|| -> std::io::Result<()> {
            let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
            drop(f);
            replace_file_atomically(&tmp, &path)?;
            if let Ok(dir) = File::open(prefs_dir) {
                let _ = dir.sync_all();
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result.map_err(|e| format!("atomic write {}: {e}", path.display()))
    }

    /// Names are labels only. IDs remain independent even when names are identical.
    pub fn insert_project(&mut self, project: WorkspaceProject) {
        self.projects.push(project);
    }

    pub fn create_project(&mut self, name: String, shared_refs: Vec<String>) -> String {
        let id = next_unique_id("proj", self.projects.len() + 1);
        self.projects.push(WorkspaceProject {
            id: id.clone(),
            name: if name.trim().is_empty() {
                "未命名项目".to_string()
            } else {
                name.trim().to_string()
            },
            shared_refs,
            rounds: Vec::new(),
            active_round_id: None,
        });
        id
    }

    /// Create a new round with 甲/乙/丙 groups and explicit shared vs independent refs.
    pub fn create_round(
        &mut self,
        project_id: &str,
        title: String,
        goal: String,
        shared_refs: Vec<String>,
        group_specs: [GroupRefSpec; 3],
    ) -> Option<String> {
        let proj = self.projects.iter_mut().find(|p| p.id == project_id)?;
        for r in shared_refs {
            let clean = r.trim().to_string();
            if !clean.is_empty() && !proj.shared_refs.contains(&clean) {
                proj.shared_refs.push(clean);
            }
        }
        let round_idx = proj.rounds.len() + 1;
        let round_id = next_unique_id("round", round_idx);
        let groups: Vec<RoundGroup> = group_specs
            .into_iter()
            .enumerate()
            .map(|(i, spec)| {
                let gid = format!("{round_id}-g{}", i + 1);
                let default_label = match i {
                    0 => "甲",
                    1 => "乙",
                    _ => "丙",
                };
                let label = if spec.label.trim().is_empty() {
                    default_label.to_string()
                } else {
                    spec.label.trim().to_string()
                };
                RoundGroup {
                    id: gid,
                    label,
                    session_id: String::new(),
                    status: GroupStatus::Idle,
                    own_refs: spec.own_refs,
                    versions: Vec::new(),
                    use_shared_refs: spec.use_shared_refs,
                    viewed_latest_version: 0,
                    failure_reason: None,
                    decision_prompt: None,
                }
            })
            .collect();
        proj.rounds.push(ProjectRound {
            id: round_id.clone(),
            title: if title.trim().is_empty() {
                format!("第 {round_idx} 轮实验")
            } else {
                title.trim().to_string()
            },
            goal: goal.trim().to_string(),
            groups,
            last_selected_group_id: None,
            last_selected_version: None,
        });
        proj.active_round_id = Some(round_id.clone());
        Some(round_id)
    }

    pub fn find_project(&self, project_id: &str) -> Option<&WorkspaceProject> {
        self.projects.iter().find(|p| p.id == project_id)
    }

    pub fn find_project_mut(&mut self, project_id: &str) -> Option<&mut WorkspaceProject> {
        self.projects.iter_mut().find(|p| p.id == project_id)
    }

    pub fn find_round(&self, project_id: &str, round_id: &str) -> Option<&ProjectRound> {
        self.find_project(project_id)?
            .rounds
            .iter()
            .find(|r| r.id == round_id)
    }

    pub fn find_round_mut(
        &mut self,
        project_id: &str,
        round_id: &str,
    ) -> Option<&mut ProjectRound> {
        self.find_project_mut(project_id)?
            .rounds
            .iter_mut()
            .find(|r| r.id == round_id)
    }

    pub fn find_group(
        &self,
        project_id: &str,
        round_id: &str,
        group_id: &str,
    ) -> Option<&RoundGroup> {
        self.find_round(project_id, round_id)?
            .groups
            .iter()
            .find(|g| g.id == group_id)
    }

    pub fn find_group_mut(
        &mut self,
        project_id: &str,
        round_id: &str,
        group_id: &str,
    ) -> Option<&mut RoundGroup> {
        self.find_round_mut(project_id, round_id)?
            .groups
            .iter_mut()
            .find(|g| g.id == group_id)
    }

    pub fn find_by_session_id(
        &self,
        session_id: &str,
    ) -> Option<(&WorkspaceProject, &ProjectRound, &RoundGroup)> {
        if session_id.trim().is_empty() {
            return None;
        }
        for proj in &self.projects {
            for round in &proj.rounds {
                for group in &round.groups {
                    if group.session_id == session_id {
                        return Some((proj, round, group));
                    }
                }
            }
        }
        None
    }

    /// Save unsent draft for a session without touching any other session's draft.
    pub fn save_draft(&mut self, session_key: &str, text: &str) {
        if session_key.is_empty() {
            return;
        }
        if text.is_empty() {
            self.resume.unsent_drafts.remove(session_key);
        } else {
            self.resume
                .unsent_drafts
                .insert(session_key.to_string(), text.to_string());
        }
    }

    pub fn load_draft(&self, session_key: &str) -> String {
        self.resume
            .unsent_drafts
            .get(session_key)
            .cloned()
            .unwrap_or_default()
    }

    /// Record an explicit draft selection (does NOT create a new version or write long-term memory).
    pub fn record_draft_selection(
        &mut self,
        project_id: &str,
        round_id: &str,
        group_id: &str,
        version: u32,
    ) -> bool {
        let Some(proj) = self.projects.iter_mut().find(|p| p.id == project_id) else {
            return false;
        };
        proj.active_round_id = Some(round_id.to_string());
        let Some(round) = proj.rounds.iter_mut().find(|r| r.id == round_id) else {
            return false;
        };
        let Some(group) = round.groups.iter_mut().find(|g| g.id == group_id) else {
            return false;
        };
        let sid = group.session_id.clone();
        if version > group.viewed_latest_version {
            group.viewed_latest_version = version;
        }
        round.last_selected_group_id = Some(group_id.to_string());
        round.last_selected_version = Some(version);
        self.resume.last_project_id = Some(project_id.to_string());
        self.resume.last_round_id = Some(round_id.to_string());
        self.resume.last_group_id = Some(group_id.to_string());
        self.resume.last_version = Some(version);
        if !sid.is_empty() {
            self.resume.last_session_id = Some(sid);
        }
        true
    }

    /// Only returns `Some` when `resume` references a real existing project/round/group/version.
    pub fn resume_card_info(&self) -> Option<ResumeCardInfo> {
        if !self.resume.restore_enabled {
            return None;
        }
        let pid = self.resume.last_project_id.as_deref()?;
        let rid = self.resume.last_round_id.as_deref()?;
        let gid = self.resume.last_group_id.as_deref()?;
        let ver = self.resume.last_version?;
        let proj = self.find_project(pid)?;
        let round = proj.rounds.iter().find(|r| r.id == rid)?;
        let group = round.groups.iter().find(|g| g.id == gid)?;
        if ver == 0 || (!group.versions.is_empty() && !group.versions.iter().any(|v| v.version == ver))
        {
            return None;
        }
        Some(ResumeCardInfo {
            project_id: proj.id.clone(),
            project_name: proj.name.clone(),
            round_id: round.id.clone(),
            round_title: round.title.clone(),
            group_id: group.id.clone(),
            group_label: group.label.clone(),
            version: ver,
            session_id: group.session_id.clone(),
        })
    }

    /// Aggregate cross-group items awaiting user attention: NeedsDecision, Failed, Ready (unseen).
    pub fn pending_attention_items(&self) -> Vec<PendingAttentionItem> {
        let mut items = Vec::new();
        for proj in &self.projects {
            for round in &proj.rounds {
                for group in &round.groups {
                    let latest_ver = group.latest_version_num();
                    let include = match group.status {
                        GroupStatus::NeedsDecision | GroupStatus::Failed => true,
                        GroupStatus::Ready => {
                            latest_ver.is_some_and(|v| v > group.viewed_latest_version)
                                || (latest_ver.is_none() && group.viewed_latest_version == 0)
                        }
                        GroupStatus::Idle | GroupStatus::Running => false,
                    };
                    if !include {
                        continue;
                    }
                    let summary = match group.status {
                        GroupStatus::NeedsDecision => group
                            .decision_prompt
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| format!("{}组等待你的确认", group.label)),
                        GroupStatus::Failed => group
                            .failure_reason
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| format!("{}组执行失败，可单独重试", group.label)),
                        GroupStatus::Ready => {
                            if let Some(v) = latest_ver {
                                format!("{}稿 v{v} 已交稿，待看稿", group.label)
                            } else {
                                format!("{}组已交稿，待看稿", group.label)
                            }
                        }
                        _ => String::new(),
                    };
                    items.push(PendingAttentionItem {
                        project_id: proj.id.clone(),
                        project_name: proj.name.clone(),
                        round_id: round.id.clone(),
                        round_title: round.title.clone(),
                        group_id: group.id.clone(),
                        group_label: group.label.clone(),
                        session_id: group.session_id.clone(),
                        status: group.status,
                        latest_version: latest_ver,
                        summary,
                    });
                }
            }
        }
        // Priority: NeedsDecision -> Failed -> Ready
        items.sort_by_key(|it| match it.status {
            GroupStatus::NeedsDecision => 0u8,
            GroupStatus::Failed => 1u8,
            GroupStatus::Ready => 2u8,
            _ => 3u8,
        });
        items
    }

    /// Create v(N+1) on a group while preserving v1..vN and all other groups intact.
    pub fn create_next_draft_version(
        &mut self,
        project_id: &str,
        round_id: &str,
        group_id: &str,
        parent_version: Option<u32>,
        title: String,
        summary: String,
        asset_path: Option<String>,
    ) -> Option<DraftVersion> {
        let group = self.find_group_mut(project_id, round_id, group_id)?;
        let next_ver = group
            .versions
            .iter()
            .map(|v| v.version)
            .max()
            .unwrap_or(0)
            + 1;
        let draft = DraftVersion {
            version: next_ver,
            parent_version,
            title: if title.trim().is_empty() {
                format!("{}稿 v{next_ver}", group.label)
            } else {
                title.trim().to_string()
            },
            summary: summary.trim().to_string(),
            asset_path,
            annotations: Vec::new(),
            created_at: now_iso_compact(),
        };
        group.versions.push(draft.clone());
        group.status = GroupStatus::Ready;
        Some(draft)
    }

    /// Check if annotating `version` on `(project_id, round_id, group_id)` conflicts with a newer draft.
    pub fn check_annotation_version_conflict(
        &self,
        project_id: &str,
        round_id: &str,
        group_id: &str,
        version: u32,
    ) -> Option<VersionConflictInfo> {
        let group = self.find_group(project_id, round_id, group_id)?;
        let latest = group.latest_version_num()?;
        if latest > version {
            Some(VersionConflictInfo {
                group_id: group.id.clone(),
                group_label: group.label.clone(),
                annotated_version: version,
                latest_version: latest,
            })
        } else {
            None
        }
    }

    /// Add a region annotation strictly bound to `(group_id, version)`.
    pub fn add_region_annotation(
        &mut self,
        project_id: &str,
        round_id: &str,
        group_id: &str,
        version: u32,
        rect_norm: [f32; 4],
        note: String,
    ) -> Option<RegionAnnotation> {
        let group = self.find_group_mut(project_id, round_id, group_id)?;
        let draft = group.versions.iter_mut().find(|v| v.version == version)?;
        let ann = RegionAnnotation {
            id: next_unique_id("ann", draft.annotations.len() + 1),
            rect_norm: RegionAnnotation::normalized_rect(rect_norm),
            note: note.trim().to_string(),
            bound_version: version,
        };
        draft.annotations.push(ann.clone());
        Some(ann)
    }

    pub fn remove_region_annotation(
        &mut self,
        project_id: &str,
        round_id: &str,
        group_id: &str,
        version: u32,
        annotation_id: &str,
    ) -> bool {
        let Some(group) = self.find_group_mut(project_id, round_id, group_id) else {
            return false;
        };
        let Some(draft) = group.versions.iter_mut().find(|v| v.version == version) else {
            return false;
        };
        let before = draft.annotations.len();
        draft.annotations.retain(|a| a.id != annotation_id);
        draft.annotations.len() != before
    }

    pub fn pin_memory_note(
        &mut self,
        message_id: String,
        excerpt: String,
        scope: MemoryScope,
        source_session_id: String,
        project_id: Option<String>,
        round_id: Option<String>,
        backend_sync_status: String,
    ) -> PinnedMemoryNote {
        if let Some(existing) = self
            .pinned_notes
            .iter_mut()
            .find(|n| n.message_id == message_id && n.source_session_id == source_session_id)
        {
            existing.scope = scope;
            existing.excerpt = excerpt;
            existing.project_id = project_id;
            existing.round_id = round_id;
            existing.backend_sync_status = backend_sync_status;
            return existing.clone();
        }
        let note = PinnedMemoryNote {
            id: next_unique_id("pin", self.pinned_notes.len() + 1),
            message_id,
            excerpt,
            scope,
            source_session_id,
            created_at: now_iso_compact(),
            project_id,
            round_id,
            backend_sync_status,
        };
        self.pinned_notes.push(note.clone());
        note
    }

    pub fn unpin_memory_note(&mut self, note_id: &str) -> bool {
        let before = self.pinned_notes.len();
        self.pinned_notes.retain(|n| n.id != note_id);
        self.pinned_notes.len() != before
    }

    pub fn find_pinned_note(
        &self,
        session_id: &str,
        message_id: &str,
    ) -> Option<&PinnedMemoryNote> {
        self.pinned_notes
            .iter()
            .find(|n| n.source_session_id == session_id && n.message_id == message_id)
    }
}

#[cfg(not(windows))]
fn replace_file_atomically(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(source, destination)
}

#[cfg(windows)]
fn replace_file_atomically(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    let source_w: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination_w: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let ok = unsafe {
        MoveFileExW(
            source_w.as_ptr(),
            destination_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl RoundGroup {
    pub fn latest_version_num(&self) -> Option<u32> {
        self.versions.iter().map(|v| v.version).max()
    }

    pub fn version(&self, version: u32) -> Option<&DraftVersion> {
        self.versions.iter().find(|v| v.version == version)
    }

    /// Annotations are version-scoped and never implicitly carried to a newer draft.
    pub fn annotations_for_version(&self, version: u32) -> Vec<&RegionAnnotation> {
        self.versions
            .iter()
            .find(|v| v.version == version)
            .map(|v| {
                v.annotations
                    .iter()
                    .filter(|a| a.bound_version == version)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn ref_source_summary(&self, project_shared_refs: &[String]) -> String {
        if self.use_shared_refs {
            if project_shared_refs.is_empty() {
                "共享参考".to_string()
            } else {
                format!("共享参考({})", project_shared_refs.len())
            }
        } else if let Some(first_ref) = self.own_refs.first() {
            format!("独立参考: {first_ref}")
        } else {
            "独立自行找图".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "as-workspace-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn project_index_round_trips_atomically() {
        let dir = temp_dir("roundtrip");
        let mut index = WorkspaceProjectIndex::default();
        index.projects.push(WorkspaceProject {
            id: "p-1".into(),
            name: "人物实验".into(),
            ..Default::default()
        });
        index
            .resume
            .unsent_drafts
            .insert("s-1".into(), "keep this".into());
        index.save_atomic(&dir).unwrap();
        assert_eq!(WorkspaceProjectIndex::load(&dir).unwrap(), index);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn duplicate_names_keep_distinct_project_ids_and_records() {
        let mut index = WorkspaceProjectIndex::default();
        index.insert_project(WorkspaceProject {
            id: "a".into(),
            name: "same".into(),
            ..Default::default()
        });
        index.insert_project(WorkspaceProject {
            id: "b".into(),
            name: "same".into(),
            ..Default::default()
        });
        assert_eq!(index.projects.len(), 2);
        assert_ne!(index.projects[0].id, index.projects[1].id);
    }

    #[test]
    fn drafts_are_keyed_by_session_and_are_not_cleared_by_switching() {
        let mut index = WorkspaceProjectIndex::default();
        index.save_draft("session-a", "draft A");
        index.save_draft("session-b", "draft B");
        index.resume.last_session_id = Some("session-b".into());
        assert_eq!(index.load_draft("session-a"), "draft A");
        assert_eq!(index.load_draft("session-b"), "draft B");
    }

    #[test]
    fn old_annotations_do_not_attach_to_new_version_and_conflict_is_detected() {
        let mut index = WorkspaceProjectIndex::default();
        let pid = index.create_project("明天有现货".into(), vec!["共享参考.png".into()]);
        let rid = index
            .create_round(
                &pid,
                "人物实验".into(),
                "三组对照人物构图".into(),
                vec![],
                [
                    GroupRefSpec {
                        label: "甲".into(),
                        use_shared_refs: true,
                        own_refs: vec![],
                    },
                    GroupRefSpec {
                        label: "乙".into(),
                        use_shared_refs: false,
                        own_refs: vec!["乙自选.png".into()],
                    },
                    GroupRefSpec {
                        label: "丙".into(),
                        use_shared_refs: false,
                        own_refs: vec![],
                    },
                ],
            )
            .unwrap();
        let gid = index.find_round(&pid, &rid).unwrap().groups[1].id.clone();
        let v1 = index
            .create_next_draft_version(
                &pid,
                &rid,
                &gid,
                None,
                "乙稿 v1".into(),
                "视线交流版本".into(),
                Some("yi_v1.png".into()),
            )
            .unwrap();
        assert_eq!(v1.version, 1);
        index
            .add_region_annotation(
                &pid,
                &rid,
                &gid,
                1,
                [0.1, 0.2, 0.8, 0.35],
                "重排标题区域".into(),
            )
            .unwrap();
        let v2 = index
            .create_next_draft_version(
                &pid,
                &rid,
                &gid,
                Some(1),
                "乙稿 v2".into(),
                "仅改标题".into(),
                Some("yi_v2.png".into()),
            )
            .unwrap();
        assert_eq!(v2.version, 2);
        assert_eq!(v2.parent_version, Some(1));

        let group = index.find_group(&pid, &rid, &gid).unwrap();
        assert_eq!(group.annotations_for_version(1).len(), 1);
        assert!(group.annotations_for_version(2).is_empty());

        let conflict = index
            .check_annotation_version_conflict(&pid, &rid, &gid, 1)
            .expect("must detect newer version conflict");
        assert_eq!(conflict.annotated_version, 1);
        assert_eq!(conflict.latest_version, 2);
    }

    #[test]
    fn resume_card_only_appears_with_real_selection_and_attention_prioritizes_correctly() {
        let mut index = WorkspaceProjectIndex::default();
        assert!(index.resume_card_info().is_none());

        let pid = index.create_project("明天有现货".into(), vec![]);
        let rid = index
            .create_round(
                &pid,
                "人物实验".into(),
                "三稿评选".into(),
                vec![],
                [
                    GroupRefSpec {
                        label: "甲".into(),
                        use_shared_refs: true,
                        own_refs: vec![],
                    },
                    GroupRefSpec {
                        label: "乙".into(),
                        use_shared_refs: true,
                        own_refs: vec![],
                    },
                    GroupRefSpec {
                        label: "丙".into(),
                        use_shared_refs: false,
                        own_refs: vec![],
                    },
                ],
            )
            .unwrap();
        let gids: Vec<String> = index
            .find_round(&pid, &rid)
            .unwrap()
            .groups
            .iter()
            .map(|g| g.id.clone())
            .collect();

        index.create_next_draft_version(
            &pid,
            &rid,
            &gids[1],
            None,
            "乙稿 v1".into(),
            "完成".into(),
            None,
        );
        index.find_group_mut(&pid, &rid, &gids[2]).unwrap().status = GroupStatus::Failed;
        index.find_group_mut(&pid, &rid, &gids[0]).unwrap().status = GroupStatus::NeedsDecision;

        let items = index.pending_attention_items();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].status, GroupStatus::NeedsDecision);
        assert_eq!(items[1].status, GroupStatus::Failed);
        assert_eq!(items[2].status, GroupStatus::Ready);

        // Selecting 乙 v1 enables resume card and marks 乙 v1 viewed.
        assert!(index.record_draft_selection(&pid, &rid, &gids[1], 1));
        let card = index.resume_card_info().expect("resume card should exist");
        assert_eq!(card.project_name, "明天有现货");
        assert_eq!(card.group_label, "乙");
        assert_eq!(card.version, 1);

        let after_items = index.pending_attention_items();
        assert_eq!(after_items.len(), 2);
    }
}
