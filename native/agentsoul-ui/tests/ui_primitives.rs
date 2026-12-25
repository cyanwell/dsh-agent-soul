use agentsoul_assets::{ColorMode, MotionTokens, SurfaceTier, ThemeArchetype};
use agentsoul_ui::{
    snap_to_grid_4px, wcag_contrast_ratio, AsyncPreviewMode, AsyncState, AtomicUiWaker,
    DashedBaselineSpec, DevInspectorState, DiffHunkDecision, DiffReviewCard,
    FloatingIslandTopBar, FoldingBadge, HarnessPrimitive, InteractionState, IonComposer,
    MotionBeat, MotionClock, MotionMode, NoopUiWaker, OpticalSpec, PauseTakeoverBar,
    PermissionDecision, PermissionGateCard, PermissionRisk, TakeoverState, ThinkingCapsule,
    ToolGroupCard, UiTheme, UiWaker, WatermarkLevel, WatermarkPill,
};
use agentsoul_assets::Rgba8;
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

    for arch in ThemeArchetype::ALL {
        for mode in [ColorMode::Dark, ColorMode::Light] {
            let theme = UiTheme::from_archetype(arch, mode);
            let spec = OpticalSpec::from_surface(mode, &theme.source.surface);
            assert!(
                spec.is_within_bounds(),
                "optical spec out of bounds for {arch:?} {mode:?}: {spec:?}"
            );
            assert_eq!(spec.hud_minor_pt, 24.0);
            assert_eq!(spec.hud_major_pt, 48.0);
            assert_eq!(spec.noise_cap, 0.0078);
        }
    }
}

#[test]
fn sandbox_motion_beats_cover_four_beat_plus_cap_and_ring() {
    let tokens = MotionTokens::default();
    let expected = [120u32, 320, 420, 580, 640];
    let actual: Vec<u32> = MotionBeat::SANDBOX_ALL
        .iter()
        .map(|b| b.duration_ms(tokens))
        .collect();
    assert_eq!(actual, expected);

    let t0 = Instant::now();
    let cap = MotionClock::start(t0, MotionBeat::ConcurrentCap, MotionMode::Full, tokens);
    assert_eq!(cap.duration_ms(), 580);
    assert_eq!(cap.elapsed_ms(t0 + Duration::from_millis(290)), 290);
    assert!((cap.progress(t0 + Duration::from_millis(290)) - 0.5).abs() < 0.02);
    assert!(cap.is_complete(t0 + Duration::from_millis(580)));

    let reduced = MotionClock::start(t0, MotionBeat::Ring, MotionMode::Reduced, tokens);
    assert_eq!(reduced.duration_ms(), 90);
    assert!(reduced.is_complete(t0 + Duration::from_millis(90)));

    let off = MotionClock::start(t0, MotionBeat::Ring, MotionMode::Off, tokens);
    assert_eq!(off.duration_ms(), 0);
    assert!(off.is_complete(t0));
}

#[test]
fn permission_gate_card_low_and_high_risk_states() {
    let mut low = PermissionGateCard::sample_low();
    assert_eq!(low.risk, PermissionRisk::Low);
    assert!(!low.is_modal());
    assert_eq!(low.presentation_label(), "INLINE AMBER BANNER");
    assert_eq!(low.decision, PermissionDecision::Pending);
    low.approve();
    assert_eq!(low.decision, PermissionDecision::Approved);
    assert_eq!(low.decision_label(), "APPROVED");
    low.reject();
    assert_eq!(low.decision, PermissionDecision::Rejected);
    low.reset();
    assert_eq!(low.decision, PermissionDecision::Pending);

    let mut high = PermissionGateCard::sample_high();
    assert_eq!(high.risk, PermissionRisk::High);
    assert!(high.is_modal());
    assert_eq!(high.presentation_label(), "FOCAL MODAL");
    high.begin_edit();
    assert!(high.editing);
    high.set_edited_command("cargo clean --dry-run");
    high.approve_edited();
    assert!(!high.editing);
    assert_eq!(high.decision, PermissionDecision::EditedAndApproved);
    assert_eq!(high.effective_command(), "cargo clean --dry-run");
}

#[test]
fn pause_takeover_bar_lifecycle_and_correction() {
    let mut bar = PauseTakeoverBar::sample();
    assert_eq!(bar.state, TakeoverState::Running);
    assert!(!bar.is_agent_halted());
    assert_eq!(bar.progress_label(), "STEP 3/5");

    bar.pause();
    assert_eq!(bar.state, TakeoverState::Paused);
    assert!(bar.is_agent_halted());

    bar.begin_takeover();
    assert_eq!(bar.state, TakeoverState::TakingOver);
    assert!(bar.is_agent_halted());

    bar.set_correction_note("Switch to APCA WoB >= 75 check first.");
    bar.submit_correction();
    assert_eq!(bar.state, TakeoverState::Resumed);
    assert!(!bar.is_agent_halted());
    assert_eq!(
        bar.submitted_correction.as_deref(),
        Some("Switch to APCA WoB >= 75 check first.")
    );

    bar.reset();
    assert_eq!(bar.state, TakeoverState::Running);
    assert!(bar.submitted_correction.is_none());
}

#[test]
fn six_master_harness_primitives_support_seven_states_and_focus_ring() {
    let top_bar = FloatingIslandTopBar::default();
    let composer = IonComposer::default();
    let tool_group = ToolGroupCard::sample();
    let thinking = ThinkingCapsule::sample();
    let diff = DiffReviewCard::sample();
    let watermark = WatermarkPill::default();
    let perm = PermissionGateCard::sample_high();
    let takeover = PauseTakeoverBar::sample();

    let all: [&dyn HarnessPrimitive; 8] = [
        &top_bar,
        &composer,
        &tool_group,
        &thinking,
        &diff,
        &watermark,
        &perm,
        &takeover,
    ];
    for p in all {
        assert!(p.supports_seven_states());
        assert!(!p.primitive_id().is_empty());
        assert!(!p.shortcut_hint().is_empty());
        // Deterministic precedence across all 7 states
        assert_eq!(
            p.resolve_interaction(true, true, true, true, true, true),
            InteractionState::Disabled
        );
        assert_eq!(
            p.resolve_interaction(true, true, true, true, false, false),
            InteractionState::Press
        );
        assert_eq!(
            p.resolve_interaction(true, false, true, true, false, false),
            InteractionState::Focus
        );
        assert_eq!(
            p.resolve_interaction(true, false, false, true, false, false),
            InteractionState::Selected
        );
        assert_eq!(
            p.resolve_interaction(true, false, false, false, false, false),
            InteractionState::Hover
        );
        assert_eq!(
            p.resolve_interaction(false, false, false, false, false, true),
            InteractionState::ReducedMotion
        );
        assert_eq!(
            p.resolve_interaction(false, false, false, false, false, false),
            InteractionState::Idle
        );
    }

    assert_eq!(InteractionState::ALL.len(), 7);
    assert!(InteractionState::Focus.has_focus_ring());
    assert!(!InteractionState::Hover.has_focus_ring());
    assert!(!InteractionState::Disabled.is_interactive());
    assert!(!InteractionState::ReducedMotion.allows_motion());
}

#[test]
fn focus_ring_contrast_and_zero_root_shift_across_all_archetypes() {
    let bw = wcag_contrast_ratio(Rgba8::rgb(0, 0, 0), Rgba8::rgb(255, 255, 255));
    assert!((bw - 21.0).abs() < 0.1);

    for arch in ThemeArchetype::ALL {
        for mode in [ColorMode::Dark, ColorMode::Light] {
            let theme = UiTheme::from_archetype(arch, mode);
            let ring = theme.focus_ring_style();
            assert!(
                ring.meets_min_contrast && ring.contrast_ratio >= 3.0,
                "focus ring contrast below 3:1 for {arch:?} {mode:?}: {:.2}",
                ring.contrast_ratio
            );
            assert_eq!(ring.thickness_px, 2.0);

            for st in InteractionState::ALL {
                let s = theme.state_surface(st, false);
                assert_eq!(
                    s.root_shift_px, 0.0,
                    "root container must never shift for {st:?}"
                );
                assert_eq!(s.focus_ring.is_some(), st.has_focus_ring());
                assert_eq!(s.allows_motion, st.allows_motion());
            }
        }
    }
}

#[test]
fn async_preview_modes_roundtrip_and_baseline_spec() {
    assert_eq!(AsyncPreviewMode::ALL.len(), 6);
    for mode in AsyncPreviewMode::ALL {
        let st = mode.to_sample_state();
        assert_eq!(mode.requires_dashed_baseline(), st.requires_dashed_baseline());
        if mode.requires_dashed_baseline() {
            let spec = st.baseline_spec().expect("dashed baseline spec required");
            assert_eq!(spec, DashedBaselineSpec::STANDARD);
            assert_eq!(spec.stroke_px, 1.0);
            assert!(spec.forbid_fake_curve);
        } else {
            assert!(st.baseline_spec().is_none());
        }
    }
}
