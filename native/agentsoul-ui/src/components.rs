//! The 6 master AgentSoul Harness UI components (state models + invariants).
//!
//! 1. Floating Island Top Bar
//! 2. ION 1px Gradient Chamfer Composer
//! 3. Tool-Group Collapsible Card with honest `上下文已折叠 / 展开全文 / 已钉住 📌` badges
//! 4. Streaming Thinking Capsule
//! 5. Hunk-level Diff Review Card
//! 6. Dynamic Folding Watermark Pill (`🟢/🟡/🔴 % · 📌 x/5`)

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
    /// `< 60%`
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
