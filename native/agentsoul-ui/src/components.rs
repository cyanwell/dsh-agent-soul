//! The 8 master AgentSoul Harness UI components (state models + invariants).
//!
//! 1. Floating Island Top Bar
//! 2. ION 1px Gradient Chamfer Composer
//! 3. Tool-Group Collapsible Card with honest `上下文已折叠 / 展开全文 / 已钉住 📌` badges
//! 4. Streaming Thinking Capsule
//! 5. Hunk-level Diff Review Card
//! 6. Dynamic Folding Watermark Pill (`🟢/🟡/🔴 % · 📌 x/5`)
//! 7. Permission Gate Card (Low-risk inline amber banner vs High-risk focal modal)
//! 8. Pause & Take Over Bar (mid-task course correction)

/// Honest folding badge semantics (never conflate model-context folding with UI truncation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoldingBadge {
    /// Context was folded in the model prompt (`上下文已折叠`).
    ContextFolded,
    /// Full content is currently expanded for inspection (`展开全文`).
    ExpandFull,
    /// Pinned against automatic eviction/folding (`已钉住 📌`).
    Pinned,
}

impl FoldingBadge {
    pub const fn label(self) -> &'static str {
        match self {
            FoldingBadge::ContextFolded => "上下文已折叠",
            FoldingBadge::ExpandFull => "展开全文",
            FoldingBadge::Pinned => "已钉住 📌",
        }
    }
}

/// (1) Floating Island Top Bar state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatingIslandTopBar {
    pub title: String,
    pub session_tag: String,
    pub mode_label: String,
    pub hotkey_hint: String,
}

impl Default for FloatingIslandTopBar {
    fn default() -> Self {
        Self {
            title: "AgentSoul 正规军".to_string(),
            session_tag: "v5 · GPUI Zero-WebView".to_string(),
            mode_label: "FOCUS".to_string(),
            hotkey_hint: "Ctrl+K".to_string(),
        }
    }
}

/// (2) ION 1px Gradient Chamfer Composer state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IonComposer {
    pub draft: String,
    pub placeholder: String,
    pub send_shortcut: String,
    pub is_streaming: bool,
    pub paused_for_takeover: bool,
}

impl Default for IonComposer {
    fn default() -> Self {
        Self {
            draft: String::new(),
            placeholder: "输入指令、@文件 或 /命令…".to_string(),
            send_shortcut: "Ctrl+Enter".to_string(),
            is_streaming: false,
            paused_for_takeover: false,
        }
    }
}

impl IonComposer {
    pub fn toggle_pause_takeover(&mut self) {
        self.paused_for_takeover = !self.paused_for_takeover;
    }
}

/// Single tool invocation inside a collapsible group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallEntry {
    pub name: String,
    pub target: String,
    pub duration_ms: u32,
    pub ok: bool,
    pub context_folded: bool,
    pub pinned: bool,
    pub preview_truncated: bool,
    pub output_preview: String,
}

/// (3) Tool-Group Collapsible Card state with honest folding badges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolGroupCard {
    pub group_title: String,
    pub expanded: bool,
    pub calls: Vec<ToolCallEntry>,
}

impl ToolGroupCard {
    pub fn sample() -> Self {
        Self {
            group_title: "Inspect workspace & verify guards".to_string(),
            expanded: false,
            calls: vec![
                ToolCallEntry {
                    name: "read_file".into(),
                    target: "tokens.schema.json".into(),
                    duration_ms: 14,
                    ok: true,
                    context_folded: true,
                    pinned: false,
                    preview_truncated: true,
                    output_preview: "Schema v1.0.0 · 10 palette slots · 5 decor roles".into(),
                },
                ToolCallEntry {
                    name: "check_font_bytes".into(),
                    target: "Aa不凡星爵.ttf".into(),
                    duration_ms: 9,
                    ok: true,
                    context_folded: false,
                    pinned: true,
                    preview_truncated: false,
                    output_preview: "BLOCKED (BlockedCopyrightHash)".into(),
                },
                ToolCallEntry {
                    name: "validate_apca".into(),
                    target: "4 archetypes × 2 modes".into(),
                    duration_ms: 4,
                    ok: true,
                    context_folded: false,
                    pinned: false,
                    preview_truncated: true,
                    output_preview: "PASS · body Lc>=75, muted Lc>=60, ctrl Lc>=45".into(),
                },
            ],
        }
    }

    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
    }

    pub fn total_duration_ms(&self) -> u32 {
        self.calls.iter().map(|c| c.duration_ms).sum()
    }

    /// Singular/plural-aware count label per Constitution Rule 9.
    pub fn count_label(&self) -> String {
        match self.calls.len() {
            1 => "1 CALL".to_string(),
            n => format!("{n} CALLS"),
        }
    }

    /// Derive the exact honest badge set for an entry without mislabeling.
    pub fn entry_badges(entry: &ToolCallEntry) -> Vec<FoldingBadge> {
        let mut out = Vec::new();
        if entry.context_folded {
            out.push(FoldingBadge::ContextFolded);
        }
        if entry.preview_truncated {
            out.push(FoldingBadge::ExpandFull);
        }
        if entry.pinned {
            out.push(FoldingBadge::Pinned);
        }
        out
    }

    /// Summary badges across the whole group.
    pub fn summary_badges(&self) -> Vec<FoldingBadge> {
        let mut out = Vec::new();
        if self.calls.iter().any(|c| c.context_folded) {
            out.push(FoldingBadge::ContextFolded);
        }
        if self.calls.iter().any(|c| c.preview_truncated) && !self.expanded {
            out.push(FoldingBadge::ExpandFull);
        }
        if self.calls.iter().any(|c| c.pinned) {
            out.push(FoldingBadge::Pinned);
        }
        out
    }
}

/// (4) Streaming Thinking Capsule state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThinkingCapsule {
    pub expanded: bool,
    pub streaming: bool,
    pub elapsed_ms: u32,
    pub lines: Vec<String>,
}

impl ThinkingCapsule {
    pub fn sample() -> Self {
        Self {
            expanded: false,
            streaming: true,
            elapsed_ms: 420,
            lines: vec![
                "1. Verify OKLCH gamut clamping preserves perceptual hue on dark bases.".into(),
                "2. Check APCA polarity: BoW >= +75, WoB <= -75 for body copy.".into(),
                "3. Keep LG-002 embedded relief blur_mix strictly at 0.0.".into(),
                "4. Confirm monotonic Instant clock skips missed frames instead of dragging.".into(),
            ],
        }
    }

    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
    }

    /// Collapsed capsule caps preview to 3 lines (drawer height hygiene).
    pub fn visible_lines(&self) -> &[String] {
        if self.expanded || self.lines.len() <= 3 {
            &self.lines
        } else {
            &self.lines[..3]
        }
    }
}

/// Diff line classification for Hunk review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub kind: DiffLineKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffHunkDecision {
    Pending,
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub decision: DiffHunkDecision,
    pub lines: Vec<DiffLine>,
}

/// (5) Hunk-level Diff Review Card with per-hunk Accept / Reject / Undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffReviewCard {
    pub file_path: String,
    pub hunks: Vec<DiffHunk>,
}

impl DiffReviewCard {
    pub fn sample() -> Self {
        Self {
            file_path: "native/agentsoul-ui/src/tokens.rs".to_string(),
            hunks: vec![DiffHunk {
                header: "@@ -118,4 +118,5 @@ impl MotionClock".to_string(),
                decision: DiffHunkDecision::Pending,
                lines: vec![
                    DiffLine {
                        old_line: Some(118),
                        new_line: Some(118),
                        kind: DiffLineKind::Context,
                        text: "pub fn progress(&self, now: Instant) -> f32 {".into(),
                    },
                    DiffLine {
                        old_line: Some(119),
                        new_line: None,
                        kind: DiffLineKind::Removed,
                        text: "    let dt = self.last.elapsed().min(Duration::from_millis(25));".into(),
                    },
                    DiffLine {
                        old_line: None,
                        new_line: Some(119),
                        kind: DiffLineKind::Added,
                        text: "    let elapsed = now.saturating_duration_since(self.started_at);".into(),
                    },
                    DiffLine {
                        old_line: None,
                        new_line: Some(120),
                        kind: DiffLineKind::Added,
                        text: "    (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0)".into(),
                    },
                    DiffLine {
                        old_line: Some(120),
                        new_line: Some(121),
                        kind: DiffLineKind::Context,
                        text: "}".into(),
                    },
                ],
            }],
        }
    }

    pub fn set_decision(&mut self, hunk_idx: usize, decision: DiffHunkDecision) {
        if let Some(hunk) = self.hunks.get_mut(hunk_idx) {
            hunk.decision = decision;
        }
    }

    pub fn undo(&mut self, hunk_idx: usize) {
        self.set_decision(hunk_idx, DiffHunkDecision::Pending);
    }
}

/// Watermark severity tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WatermarkLevel {
    /// `< 30%` (aligned with backend dynamic adaptive folding v4.0)
    Green,
    /// `30% ..= 59%`
    Yellow,
    /// `>= 60%`
    Red,
}

impl WatermarkLevel {
    pub const fn from_pct(pct: u8) -> Self {
        if pct >= 60 {
            WatermarkLevel::Red
        } else if pct >= 30 {
            WatermarkLevel::Yellow
        } else {
            WatermarkLevel::Green
        }
    }

    pub const fn indicator(self) -> &'static str {
        match self {
            WatermarkLevel::Green => "🟢",
            WatermarkLevel::Yellow => "🟡",
            WatermarkLevel::Red => "🔴",
        }
    }
}

/// (6) Dynamic Folding Watermark Pill (`🟢/🟡/🔴 % · 📌 x/5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatermarkPill {
    pub usage_pct: u8,
    pub pinned_count: u8,
    pub pin_cap: u8,
}

impl WatermarkPill {
    pub fn new(usage_pct: u8, pinned_count: u8) -> Self {
        let pin_cap = 5;
        Self {
            usage_pct: usage_pct.min(100),
            pinned_count: pinned_count.min(pin_cap),
            pin_cap,
        }
    }

    pub const fn level(&self) -> WatermarkLevel {
        WatermarkLevel::from_pct(self.usage_pct)
    }

    pub fn formatted(&self) -> String {
        format!(
            "{} {}% · 📌 {}/{}",
            self.level().indicator(),
            self.usage_pct,
            self.pinned_count,
            self.pin_cap
        )
    }
}

impl Default for WatermarkPill {
    fn default() -> Self {
        Self::new(42, 2)
    }
}

/// Risk tier for [`PermissionGateCard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionRisk {
    /// Low-risk action: rendered as an inline amber banner inside the flow.
    Low,
    /// High-risk / destructive action: rendered as a focal modal overlay.
    High,
}

impl PermissionRisk {
    pub const fn presentation_label(self) -> &'static str {
        match self {
            PermissionRisk::Low => "INLINE AMBER BANNER",
            PermissionRisk::High => "FOCAL MODAL",
        }
    }

    pub const fn risk_label(self) -> &'static str {
        match self {
            PermissionRisk::Low => "LOW RISK",
            PermissionRisk::High => "HIGH RISK",
        }
    }
}

/// Decision lifecycle for [`PermissionGateCard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionDecision {
    Pending,
    Approved,
    Rejected,
    EditedAndApproved,
}

impl PermissionDecision {
    pub const fn label(self) -> &'static str {
        match self {
            PermissionDecision::Pending => "PENDING",
            PermissionDecision::Approved => "APPROVED",
            PermissionDecision::Rejected => "REJECTED",
            PermissionDecision::EditedAndApproved => "EDITED & APPROVED",
        }
    }
}

/// (7) Permission Gate Card: Low-risk inline amber banner vs High-risk focal modal
/// with `Approve` / `Reject` / `Edit & Approve` states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionGateCard {
    pub id: String,
    pub risk: PermissionRisk,
    pub tool_name: String,
    pub command_preview: String,
    pub edited_command: String,
    pub rationale: String,
    pub decision: PermissionDecision,
    pub editing: bool,
}

impl PermissionGateCard {
    pub fn sample_low() -> Self {
        let cmd = "write_file native/agentsoul-ui/docs/notes.md".to_string();
        Self {
            id: "perm-low-1".into(),
            risk: PermissionRisk::Low,
            tool_name: "write_file".into(),
            edited_command: cmd.clone(),
            command_preview: cmd,
            rationale: "Creates a workspace documentation file inside allowed scope.".into(),
            decision: PermissionDecision::Pending,
            editing: false,
        }
    }

    pub fn sample_high() -> Self {
        let cmd = "cargo clean --manifest-path native/agentsoul-ui/Cargo.toml".to_string();
        Self {
            id: "perm-high-1".into(),
            risk: PermissionRisk::High,
            tool_name: "run_command".into(),
            edited_command: format!("{cmd} --dry-run"),
            command_preview: cmd,
            rationale: "Deletes compiled build cache across all targets; review before running.".into(),
            decision: PermissionDecision::Pending,
            editing: false,
        }
    }

    pub const fn is_modal(&self) -> bool {
        matches!(self.risk, PermissionRisk::High)
    }

    pub const fn presentation_label(&self) -> &'static str {
        self.risk.presentation_label()
    }

    pub const fn decision_label(&self) -> &'static str {
        self.decision.label()
    }

    pub fn effective_command(&self) -> &str {
        if self.decision == PermissionDecision::EditedAndApproved {
            &self.edited_command
        } else {
            &self.command_preview
        }
    }

    pub fn approve(&mut self) {
        self.editing = false;
        self.decision = PermissionDecision::Approved;
    }

    pub fn reject(&mut self) {
        self.editing = false;
        self.decision = PermissionDecision::Rejected;
    }

    pub fn begin_edit(&mut self) {
        self.editing = true;
    }

    pub fn cancel_edit(&mut self) {
        self.editing = false;
    }

    pub fn set_edited_command(&mut self, cmd: impl Into<String>) {
        self.edited_command = cmd.into();
    }

    pub fn approve_edited(&mut self) {
        self.editing = false;
        if self.edited_command.trim().is_empty() {
            self.edited_command = self.command_preview.clone();
        }
        self.decision = PermissionDecision::EditedAndApproved;
    }

    pub fn reset(&mut self) {
        self.editing = false;
        self.decision = PermissionDecision::Pending;
    }
}

/// Lifecycle state for [`PauseTakeoverBar`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TakeoverState {
    Running,
    Paused,
    TakingOver,
    Resumed,
}

impl TakeoverState {
    pub const fn label(self) -> &'static str {
        match self {
            TakeoverState::Running => "RUNNING",
            TakeoverState::Paused => "PAUSED",
            TakeoverState::TakingOver => "USER TAKEOVER",
            TakeoverState::Resumed => "RESUMED",
        }
    }
}

/// (8) Pause & Take Over mid-task course correction bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PauseTakeoverBar {
    pub state: TakeoverState,
    pub active_step: String,
    pub step_index: u32,
    pub total_steps: u32,
    pub correction_note: String,
    pub submitted_correction: Option<String>,
}

impl PauseTakeoverBar {
    pub fn sample() -> Self {
        Self {
            state: TakeoverState::Running,
            active_step: "Verify APCA luminance contrast across 8 DesktopCanvas palettes".into(),
            step_index: 3,
            total_steps: 5,
            correction_note: "Keep light-mode accent hues unchanged; nudge lightness only.".into(),
            submitted_correction: None,
        }
    }

    pub const fn is_agent_halted(&self) -> bool {
        matches!(self.state, TakeoverState::Paused | TakeoverState::TakingOver)
    }

    pub const fn status_label(&self) -> &'static str {
        self.state.label()
    }

    pub fn progress_label(&self) -> String {
        format!("STEP {}/{}", self.step_index, self.total_steps.max(1))
    }

    pub fn pause(&mut self) {
        self.state = TakeoverState::Paused;
    }

    pub fn toggle_pause(&mut self) {
        if self.is_agent_halted() {
            self.resume();
        } else {
            self.pause();
        }
    }

    pub fn begin_takeover(&mut self) {
        self.state = TakeoverState::TakingOver;
    }

    pub fn set_correction_note(&mut self, note: impl Into<String>) {
        self.correction_note = note.into();
    }

    pub fn submit_correction(&mut self) {
        let trimmed = self.correction_note.trim();
        if !trimmed.is_empty() {
            self.submitted_correction = Some(trimmed.to_string());
        }
        self.state = TakeoverState::Resumed;
    }

    pub fn resume(&mut self) {
        self.state = TakeoverState::Resumed;
    }

    pub fn reset(&mut self) {
        self.state = TakeoverState::Running;
        self.submitted_correction = None;
    }
}

/// Shared contract ensuring all master AgentSoul Harness primitives support
/// seven-state consistency (`idle/hover/press/focus/selected/disabled/reduced-motion`)
/// and discoverable keyboard shortcuts (Constitution Rule 6 & Rule 7).
pub trait HarnessPrimitive {
    fn primitive_id(&self) -> &'static str;
    fn display_title(&self) -> &'static str;
    fn shortcut_hint(&self) -> &'static str;

    fn supports_seven_states(&self) -> bool {
        true
    }

    fn resolve_interaction(
        &self,
        hovered: bool,
        pressed: bool,
        focused: bool,
        selected: bool,
        disabled: bool,
        reduced_motion: bool,
    ) -> crate::tokens::InteractionState {
        crate::tokens::InteractionState::resolve(
            hovered,
            pressed,
            focused,
            selected,
            disabled,
            reduced_motion,
        )
    }
}

impl HarnessPrimitive for FloatingIslandTopBar {
    fn primitive_id(&self) -> &'static str {
        "floating_island_top_bar"
    }
    fn display_title(&self) -> &'static str {
        "Floating Island Top Bar"
    }
    fn shortcut_hint(&self) -> &'static str {
        "Ctrl+K"
    }
}

impl HarnessPrimitive for IonComposer {
    fn primitive_id(&self) -> &'static str {
        "ion_composer"
    }
    fn display_title(&self) -> &'static str {
        "ION Chamfer Composer"
    }
    fn shortcut_hint(&self) -> &'static str {
        "Ctrl+Enter"
    }
}

impl HarnessPrimitive for ToolGroupCard {
    fn primitive_id(&self) -> &'static str {
        "tool_group_card"
    }
    fn display_title(&self) -> &'static str {
        "Tool-Group Collapsible Card"
    }
    fn shortcut_hint(&self) -> &'static str {
        "Enter / Space"
    }
}

impl HarnessPrimitive for ThinkingCapsule {
    fn primitive_id(&self) -> &'static str {
        "thinking_capsule"
    }
    fn display_title(&self) -> &'static str {
        "Streaming Thinking Capsule"
    }
    fn shortcut_hint(&self) -> &'static str {
        "Alt+T"
    }
}

impl HarnessPrimitive for DiffReviewCard {
    fn primitive_id(&self) -> &'static str {
        "diff_review_card"
    }
    fn display_title(&self) -> &'static str {
        "Hunk Diff Review Card"
    }
    fn shortcut_hint(&self) -> &'static str {
        "A / R / U"
    }
}

impl HarnessPrimitive for WatermarkPill {
    fn primitive_id(&self) -> &'static str {
        "watermark_pill"
    }
    fn display_title(&self) -> &'static str {
        "Dynamic Folding Watermark Pill"
    }
    fn shortcut_hint(&self) -> &'static str {
        "Ctrl+Shift+M"
    }
}

impl HarnessPrimitive for PermissionGateCard {
    fn primitive_id(&self) -> &'static str {
        "permission_gate_card"
    }
    fn display_title(&self) -> &'static str {
        "Permission Gate Card"
    }
    fn shortcut_hint(&self) -> &'static str {
        "Y / N / E"
    }
}

impl HarnessPrimitive for PauseTakeoverBar {
    fn primitive_id(&self) -> &'static str {
        "pause_takeover_bar"
    }
    fn display_title(&self) -> &'static str {
        "Pause & Take Over Bar"
    }
    fn shortcut_hint(&self) -> &'static str {
        "Esc / Space"
    }
}
