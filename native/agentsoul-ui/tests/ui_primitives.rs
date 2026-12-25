use agentsoul_assets::{ColorMode, MotionTokens, SurfaceTier, ThemeArchetype};
use agentsoul_ui::{
    snap_to_grid_4px, AsyncPreviewMode, AsyncState, AtomicUiWaker, DevInspectorState,
    DiffHunkDecision, DiffReviewCard, FoldingBadge, MotionBeat, MotionClock, MotionMode,
    NoopUiWaker, ThinkingCapsule, ToolGroupCard, UiTheme, UiWaker, WatermarkLevel, WatermarkPill,
};
use std::time::{Duration, Instant};

#[test]
fn ui_waker_respects_visibility_gate() {
    let noop = NoopUiWaker;
    assert!(noop.wake_if_visible());

    let waker = AtomicUiWaker::new(false);
    assert!(!waker.wake_if_visible());
    assert_eq!(waker.wake_count(), 0);
    assert!(!waker.take_dirty());

    waker.set_visible(true);
    assert!(waker.wake_if_visible());
    assert_eq!(waker.wake_count(), 1);
    assert!(waker.take_dirty());
    assert!(!waker.take_dirty());
}

#[test]
fn monotonic_motion_clock_skips_stalled_frames_without_dragging() {
    let tokens = MotionTokens::default();
    let t0 = Instant::now();
    let clock = MotionClock::start(t0, MotionBeat::Recall, MotionMode::Full, tokens);

    assert_eq!(clock.progress(t0), 0.0);
    // Simulate a stalled 160ms frame: must jump straight to 0.50 (NOT clamped to 25ms!)
    let t160 = t0 + Duration::from_millis(160);
    let p = clock.progress(t160);
    assert!((p - 0.5).abs() < 0.02, "expected ~0.50 after 160ms, got {p}");

    // Completion at 320ms
    let t320 = t0 + Duration::from_millis(320);
    assert!(clock.is_complete(t320));
    assert_eq!(clock.eased(t320), 1.0);

    // Off mode completes immediately (0ms)
    let off = MotionClock::start(t0, MotionBeat::Commit, MotionMode::Off, tokens);
    assert!(off.is_complete(t0));
}

#[test]
fn grid_snap_aligns_to_4px() {
    assert_eq!(snap_to_grid_4px(0.0), 0.0);
    assert_eq!(snap_to_grid_4px(1.0), 4.0);
    assert_eq!(snap_to_grid_4px(6.0), 8.0);
    assert_eq!(snap_to_grid_4px(13.0), 12.0);
    assert_eq!(snap_to_grid_4px(16.0), 16.0);
}

#[test]
fn all_archetypes_build_ui_theme_and_enforce_lg002() {
    for arch in ThemeArchetype::ALL {
        for mode in [ColorMode::Dark, ColorMode::Light] {
            let theme = UiTheme::from_archetype(arch, mode);
            assert!(theme.source.apca_report.passed);
            assert_eq!(theme.effective_blur_px(SurfaceTier::EmbeddedRelief, false), 0.0);
            assert_eq!(theme.effective_blur_px(SurfaceTier::FloatingChrome, true), 0.0);
        }
    }
}

#[test]
fn harness_components_honest_badges_and_state_machines() {
    let mut group = ToolGroupCard::sample();
    assert_eq!(group.count_label(), "3 CALLS");
    let badges = group.summary_badges();
    assert!(badges.contains(&FoldingBadge::ContextFolded));
    assert!(badges.contains(&FoldingBadge::ExpandFull));
    assert!(badges.contains(&FoldingBadge::Pinned));
    assert_eq!(FoldingBadge::ContextFolded.label(), "上下文已折叠");
    assert_eq!(FoldingBadge::ExpandFull.label(), "展开全文");
    assert_eq!(FoldingBadge::Pinned.label(), "已钉住 📌");

    group.toggle();
    assert!(group.expanded);
    assert!(!group.summary_badges().contains(&FoldingBadge::ExpandFull));

    let mut thinking = ThinkingCapsule::sample();
    assert_eq!(thinking.visible_lines().len(), 3);
    thinking.toggle();
    assert_eq!(thinking.visible_lines().len(), 4);

    let mut diff = DiffReviewCard::sample();
    assert_eq!(diff.hunks[0].decision, DiffHunkDecision::Pending);
    diff.set_decision(0, DiffHunkDecision::Accepted);
    assert_eq!(diff.hunks[0].decision, DiffHunkDecision::Accepted);
    diff.set_decision(0, DiffHunkDecision::Rejected);
    assert_eq!(diff.hunks[0].decision, DiffHunkDecision::Rejected);
    diff.undo(0);
    assert_eq!(diff.hunks[0].decision, DiffHunkDecision::Pending);
}

#[test]
fn watermark_pill_thresholds_and_pin_cap() {
    let g = WatermarkPill::new(24, 1);
    assert_eq!(g.level(), WatermarkLevel::Green);
    assert_eq!(g.formatted(), "🟢 24% · 📌 1/5");

    let y = WatermarkPill::new(42, 3);
    assert_eq!(y.level(), WatermarkLevel::Yellow);
    assert_eq!(y.formatted(), "🟡 42% · 📌 3/5");

    let r = WatermarkPill::new(60, 9); // capped at 5
    assert_eq!(r.level(), WatermarkLevel::Red);
    assert_eq!(r.formatted(), "🔴 60% · 📌 5/5");
}

#[test]
fn async_six_state_honesty_and_inspector_toggles() {
    let states: [AsyncState<u32>; 6] = [
        AsyncState::Unloaded,
        AsyncState::Empty,
        AsyncState::TrueZero,
        AsyncState::Disconnected {
            reason: "offline".into(),
        },
        AsyncState::Cached {
            value: 7,
            age_label: "12s".into(),
        },
        AsyncState::Ready(7),
    ];
    let dashed_count = states.iter().filter(|s| s.requires_dashed_baseline()).count();
    assert_eq!(dashed_count, 4);

    assert!(AsyncPreviewMode::TrueZero.requires_dashed_baseline());
    assert!(!AsyncPreviewMode::Ready.requires_dashed_baseline());

    let mut insp = DevInspectorState::default();
    assert_eq!(insp.mode, ColorMode::Dark);
    insp.toggle_mode();
    assert_eq!(insp.mode, ColorMode::Light);
    insp.toggle_de_decorated();
    assert!(insp.de_decorated);
    insp.toggle_grid_overlay();
    assert!(insp.show_grid_overlay);
}

#[test]
fn optical_constants_match_jouska_461_bounds() {
    use agentsoul_ui::optical::{
        compute_glass_gloss, compute_ion_frost, vibrancy_saturation_boost, FROST_CLAMP_MAX,
        HUD_MAJOR_GRID_PT, HUD_MINOR_GRID_PT, NOISE_GRAIN_HARD_CAP, REFRACTION_HARD_CAP,
    };
    assert_eq!(REFRACTION_HARD_CAP, 0.06);
    assert_eq!(NOISE_GRAIN_HARD_CAP, 0.0078);
    assert_eq!(vibrancy_saturation_boost(ColorMode::Light), 1.16);
    assert_eq!(vibrancy_saturation_boost(ColorMode::Dark), 1.42);
    assert_eq!((HUD_MINOR_GRID_PT, HUD_MAJOR_GRID_PT), (24.0, 48.0));

    let dark_frost = compute_ion_frost(1.0, 1.0, 0.05);
    let bright_frost = compute_ion_frost(1.0, 1.0, 0.90);
    assert!(dark_frost > bright_frost, "dark backing must scatter more than bright highlight");
    assert!(compute_ion_frost(99.0, 1.0, 0.0) <= FROST_CLAMP_MAX);
    assert!(compute_glass_gloss(1.0, 0.0, 0.0, ColorMode::Dark) > compute_glass_gloss(1.0, 1.0, 1.0, ColorMode::Dark));
}
