//! Standalone runnable GPUI native desktop **Component Gallery** with
//! Linear-style built-in **Dev Visual Inspector**, full-canvas 4px grid overlay,
//! interactive 4-Beat Monotonic Motion Sandbox, JOUSKA 4.6.1 Optical Spec Panel,
//! and all 8 master AgentSoul Harness components (zero WebView).

use agentsoul_assets::{ColorMode, MotionTokens, SurfaceTier, ThemeArchetype};
use agentsoul_ui::{
    AsyncPreviewMode, Density, DevInspectorState, DiffHunkDecision, DiffLineKind, DiffReviewCard,
    FloatingIslandTopBar, FoldingBadge, HarnessPrimitive, InteractionState, IonComposer,
    MotionBeat, MotionClock, MotionMode, OpticalSpec, PauseTakeoverBar, PermissionDecision,
    PermissionGateCard, TakeoverState, ThinkingCapsule, ToolGroupCard, UiTheme, WatermarkPill,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    label::Label,
};
use gpui_kit::*;
use std::time::Instant;

struct ComponentGallery {
    inspector: DevInspectorState,
    top_bar: FloatingIslandTopBar,
    composer: IonComposer,
    tool_group: ToolGroupCard,
    thinking: ThinkingCapsule,
    diff_card: DiffReviewCard,
    watermark: WatermarkPill,
    perm_low: PermissionGateCard,
    perm_high: PermissionGateCard,
    show_high_risk_modal: bool,
    takeover_bar: PauseTakeoverBar,
    /// Monotonic clocks for the 5 sandbox beats (`120 / 320 / 420 / 580 cap / 640 ring`).
    motion_clocks: [Option<MotionClock>; 5],
}

impl Default for ComponentGallery {
    fn default() -> Self {
        Self {
            inspector: DevInspectorState::default(),
            top_bar: FloatingIslandTopBar::default(),
            composer: IonComposer::default(),
            tool_group: ToolGroupCard::sample(),
            thinking: ThinkingCapsule::sample(),
            diff_card: DiffReviewCard::sample(),
            watermark: WatermarkPill::new(64, 2),
            perm_low: PermissionGateCard::sample_low(),
            perm_high: PermissionGateCard::sample_high(),
            show_high_risk_modal: false,
            takeover_bar: PauseTakeoverBar::sample(),
            motion_clocks: [None; 5],
        }
    }
}

impl ComponentGallery {
    fn trigger_beat(&mut self, idx: usize) {
        let now = Instant::now();
        let tokens = MotionTokens::default();
        if let Some(&beat) = MotionBeat::SANDBOX_ALL.get(idx) {
            self.motion_clocks[idx] =
                Some(MotionClock::start(now, beat, self.inspector.motion_mode, tokens));
        }
    }

    fn trigger_all_beats(&mut self) {
        let now = Instant::now();
        let tokens = MotionTokens::default();
        for (idx, &beat) in MotionBeat::SANDBOX_ALL.iter().enumerate() {
            self.motion_clocks[idx] =
                Some(MotionClock::start(now, beat, self.inspector.motion_mode, tokens));
        }
    }

    fn reset_beats(&mut self) {
        self.motion_clocks = [None; 5];
    }

    fn has_active_motion(&self, now: Instant) -> bool {
        self.motion_clocks
            .iter()
            .filter_map(|c| c.as_ref())
            .any(|clock| !clock.is_complete(now))
    }
    fn section_header(&self, num: &str, title: &str, theme: &UiTheme) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(if de_dec { theme.text } else { theme.accent })
                    .child(format!("{num}")),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child(title.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .h(px(1.0))
                    .bg(if de_dec { theme.line } else { theme.line.opacity(0.55) }),
            )
    }

    fn badge(&self, text: &str, fg: Hsla, bg: Hsla, border: Hsla) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_size(px(12.0))
            .text_color(fg)
            .child(text.to_string())
    }

    fn render_inspector_bar(&self, theme: &UiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let active_arch = self.inspector.archetype;
        let active_density = self.inspector.density;
        let active_async = self.inspector.async_preview;
        let active_motion = self.inspector.motion_mode;
        let active_state = self.inspector.preview_state;

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(12.0))
            .w_full()
            .rounded(px(if de_dec { 0.0 } else { 8.0 }))
            .border_1()
            .border_color(theme.line)
            .bg(if de_dec { theme.paper } else { theme.surface_0 })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.muted)
                            .child("DEV INSPECTOR"),
                    )
                    .children(ThemeArchetype::ALL.into_iter().map(|arch| {
                        let selected = arch == active_arch;
                        let mut btn = Button::new(SharedString::from(format!("arch-{}", arch.as_str())))
                            .label(arch.display_name());
                        if selected {
                            btn = btn.primary();
                        }
                        btn.on_click(cx.listener(move |this, _, _, cx| {
                            this.inspector.archetype = arch;
                            cx.notify();
                        }))
                    }))
                    .child(
                        Button::new("toggle-mode")
                            .label(match self.inspector.mode {
                                ColorMode::Dark => "Mode: Dark",
                                ColorMode::Light => "Mode: Light",
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.inspector.toggle_mode();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("toggle-dedec")
                            .label(if self.inspector.de_decorated {
                                "De-Decorated: ON"
                            } else {
                                "De-Decorated: OFF"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.inspector.toggle_de_decorated();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("toggle-grid")
                            .label(if self.inspector.show_grid_overlay {
                                "4px Grid: ON"
                            } else {
                                "4px Grid: OFF"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.inspector.toggle_grid_overlay();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child("DENSITY"),
                    )
                    .children(Density::ALL.into_iter().map(|d| {
                        let selected = d == active_density;
                        let mut btn = Button::new(SharedString::from(format!("den-{}", d.label())))
                            .label(d.label());
                        if selected {
                            btn = btn.primary();
                        }
                        btn.on_click(cx.listener(move |this, _, _, cx| {
                            this.inspector.density = d;
                            cx.notify();
                        }))
                    }))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child("MOTION"),
                    )
                    .children(MotionMode::ALL.into_iter().map(|m| {
                        let selected = m == active_motion;
                        let mut btn = Button::new(SharedString::from(format!("mot-{}", m.label())))
                            .label(m.label());
                        if selected {
                            btn = btn.primary();
                        }
                        btn.on_click(cx.listener(move |this, _, _, cx| {
                            this.inspector.motion_mode = m;
                            cx.notify();
                        }))
                    }))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child("ASYNC"),
                    )
                    .children(AsyncPreviewMode::ALL.into_iter().map(|a| {
                        let selected = a == active_async;
                        let mut btn = Button::new(SharedString::from(format!("async-{}", a.label())))
                            .label(a.label());
                        if selected {
                            btn = btn.primary();
                        }
                        btn.on_click(cx.listener(move |this, _, _, cx| {
                            this.inspector.async_preview = a;
                            cx.notify();
                        }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child("STATE"),
                    )
                    .children(InteractionState::ALL.into_iter().map(|st| {
                        let selected = st == active_state;
                        let mut btn = Button::new(SharedString::from(format!("st-{}", st.label())))
                            .label(st.label());
                        if selected {
                            btn = btn.primary();
                        }
                        btn.on_click(cx.listener(move |this, _, _, cx| {
                            this.inspector.preview_state = st;
                            cx.notify();
                        }))
                    })),
            )
    }

    fn render_top_bar(&self, theme: &UiTheme) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let radius = if de_dec {
            0.0
        } else {
            theme.source.geometry.radii_px.capsule
        };
        let bg = if de_dec {
            theme.paper
        } else {
            theme.floating_chrome_bg
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(16.0))
            .py(px(10.0))
            .rounded(px(radius.min(24.0)))
            .border_1()
            .border_color(if de_dec { theme.line } else { theme.accent.opacity(0.45) })
            .bg(bg)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(8.0))
                            .h(px(8.0))
                            .rounded(px(4.0))
                            .bg(theme.accent),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(self.top_bar.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child(self.top_bar.session_tag.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.badge(
                        &self.top_bar.mode_label,
                        theme.accent,
                        theme.mark,
                        theme.line,
                    ))
                    .child(self.badge(
                        &self.top_bar.hotkey_hint,
                        theme.muted,
                        theme.soft,
                        theme.line,
                    ))
                    .child(self.render_watermark_pill(theme)),
            )
    }

    fn render_composer(&self, theme: &UiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let use_chamfer = !de_dec && theme.use_chamfer();
        let radius = if de_dec || use_chamfer {
            4.0
        } else {
            theme.source.geometry.radii_px.lg
        };
        let outer_border = if de_dec { theme.line } else { theme.accent };

        // 1px gradient-style chamfer frame wrapping the embedded composer interior
        div()
            .p(px(1.0))
            .rounded(px(radius))
            .bg(outer_border)
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .px(px(self.inspector.density.card_pad_px()))
                    .py(px(12.0))
                    .rounded(px((radius - 1.0).max(0.0)))
                    .bg(if de_dec { theme.paper } else { theme.surface_1 })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme.muted)
                                    .child(self.composer.placeholder.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted)
                                    .child(if use_chamfer {
                                        "Shape Grammar: use_chamfer = true · 1px gradient rim"
                                    } else {
                                        "Shape Grammar: use_chamfer = false · restrained radius"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(self.badge(
                                &self.composer.send_shortcut,
                                theme.muted,
                                theme.soft,
                                theme.line,
                            ))
                            .child(
                                Button::new("pause-takeover")
                                    .label(if self.composer.paused_for_takeover {
                                        "Resume Agent"
                                    } else {
                                        "Pause & Take Over"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.composer.toggle_pause_takeover();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }

    fn render_tool_group(&self, theme: &UiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let pad = self.inspector.density.card_pad_px();
        let badges = self.tool_group.summary_badges();

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(pad))
            .w_full()
            .rounded(px(if de_dec { 0.0 } else { theme.source.geometry.radii_px.md }))
            .border_1()
            .border_color(theme.line)
            .bg(if de_dec { theme.paper } else { theme.embedded_card_bg })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text)
                                    .child(self.tool_group.group_title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted)
                                    .child(format!(
                                        "{} · {}ms",
                                        self.tool_group.count_label(),
                                        self.tool_group.total_duration_ms()
                                    )),
                            )
                            .children(badges.into_iter().map(|b| {
                                let fg = match b {
                                    FoldingBadge::ContextFolded => theme.warn,
                                    FoldingBadge::ExpandFull => theme.accent,
                                    FoldingBadge::Pinned => theme.ok,
                                };
                                self.badge(b.label(), fg, theme.surface_1, theme.line)
                            })),
                    )
                    .child(
                        Button::new("toggle-tool-group")
                            .label(if self.tool_group.expanded {
                                "收起"
                            } else {
                                "展开全文"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tool_group.toggle();
                                cx.notify();
                            })),
                    ),
            );

        if self.tool_group.expanded {
            for entry in &self.tool_group.calls {
                let entry_badges = ToolGroupCard::entry_badges(entry);
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(12.0))
                        .py(px(8.0))
                        .border_t_1()
                        .border_color(theme.line)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(theme.text)
                                        .child(format!("{} · {}", entry.name, entry.target)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.muted)
                                        .child(entry.output_preview.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .children(entry_badges.into_iter().map(|b| {
                                    let fg = match b {
                                        FoldingBadge::ContextFolded => theme.warn,
                                        FoldingBadge::ExpandFull => theme.accent,
                                        FoldingBadge::Pinned => theme.ok,
                                    };
                                    self.badge(b.label(), fg, theme.surface_1, theme.line)
                                }))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(theme.muted)
                                        .child(format!("{}ms", entry.duration_ms)),
                                ),
                        ),
                );
            }
        }

        card
    }

    fn render_thinking_capsule(&self, theme: &UiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(if de_dec { 0.0 } else { theme.source.geometry.radii_px.md }))
            .border_1()
            .border_color(if de_dec { theme.line } else { theme.accent.opacity(0.35) })
            .bg(if de_dec { theme.paper } else { theme.embedded_card_bg })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(self.badge(
                                if self.thinking.streaming {
                                    "THINKING · LIVE"
                                } else {
                                    "THOUGHT"
                                },
                                theme.accent,
                                theme.mark,
                                theme.line,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted)
                                    .child(format!("{}ms", self.thinking.elapsed_ms)),
                            ),
                    )
                    .child(
                        Button::new("toggle-thinking")
                            .label(if self.thinking.expanded {
                                "折叠"
                            } else {
                                "展开推理"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.thinking.toggle();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(self.thinking.visible_lines().iter().map(|line| {
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.muted)
                            .child(line.clone())
                    })),
            )
    }

    fn render_diff_card(&self, theme: &UiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let hunk = &self.diff_card.hunks[0];
        let decision_label = match hunk.decision {
            DiffHunkDecision::Pending => "PENDING",
            DiffHunkDecision::Accepted => "ACCEPTED",
            DiffHunkDecision::Rejected => "REJECTED",
        };
        let decision_color = match hunk.decision {
            DiffHunkDecision::Pending => theme.muted,
            DiffHunkDecision::Accepted => theme.ok,
            DiffHunkDecision::Rejected => theme.danger,
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(if de_dec { 0.0 } else { theme.source.geometry.radii_px.md }))
            .border_1()
            .border_color(theme.line)
            .bg(if de_dec { theme.paper } else { theme.embedded_card_bg })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text)
                                    .child(self.diff_card.file_path.clone()),
                            )
                            .child(self.badge(
                                decision_label,
                                decision_color,
                                theme.surface_1,
                                theme.line,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("diff-accept")
                                    .primary()
                                    .label("Accept")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.diff_card.set_decision(0, DiffHunkDecision::Accepted);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("diff-reject")
                                    .label("Reject")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.diff_card.set_decision(0, DiffHunkDecision::Rejected);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("diff-undo")
                                    .label("Undo")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.diff_card.undo(0);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.muted)
                    .child(hunk.header.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .bg(theme.surface_0)
                    .children(hunk.lines.iter().map(|line| {
                        let (prefix, color) = match line.kind {
                            DiffLineKind::Context => (" ", theme.muted),
                            DiffLineKind::Added => ("+", theme.ok),
                            DiffLineKind::Removed => ("-", theme.danger),
                        };
                        let old_s = line
                            .old_line
                            .map(|n| format!("{n:>3}"))
                            .unwrap_or_else(|| "   ".into());
                        let new_s = line
                            .new_line
                            .map(|n| format!("{n:>3}"))
                            .unwrap_or_else(|| "   ".into());
                        div()
                            .text_size(px(12.0))
                            .text_color(color)
                            .child(format!("{old_s} {new_s} {prefix} {}", line.text))
                    })),
            )
    }

    fn render_watermark_pill(&self, theme: &UiTheme) -> impl IntoElement {
        let color = match self.watermark.level() {
            agentsoul_ui::WatermarkLevel::Green => theme.ok,
            agentsoul_ui::WatermarkLevel::Yellow => theme.warn,
            agentsoul_ui::WatermarkLevel::Red => theme.danger,
        };
        self.badge(&self.watermark.formatted(), color, theme.surface_1, theme.line)
    }

    fn render_async_strip(&self, theme: &UiTheme) -> impl IntoElement {
        let mode = self.inspector.async_preview;
        let sample = mode.to_sample_state();
        let dashed = sample.requires_dashed_baseline();

        let render_async_card = |m: AsyncPreviewMode| {
            let st = m.to_sample_state();
            let is_active = m == mode;
            let needs_dash = st.requires_dashed_baseline();
            let detail = match &st {
                agentsoul_ui::AsyncState::Disconnected { reason } => reason.clone(),
                agentsoul_ui::AsyncState::Cached { value, age_label } => {
                    format!("{value} sessions · {age_label}")
                }
                agentsoul_ui::AsyncState::Ready(v) => format!("{v} sessions · live"),
                agentsoul_ui::AsyncState::TrueZero => "0 (measured)".to_string(),
                _ => st.detail_hint().to_string(),
            };
            let accent_col = match m {
                AsyncPreviewMode::Disconnected => theme.danger,
                AsyncPreviewMode::Cached => theme.warn,
                AsyncPreviewMode::Ready => theme.ok,
                _ => theme.muted,
            };
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(8.0))
                .w(px(212.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if is_active { theme.accent } else { theme.line })
                .bg(if self.inspector.de_decorated {
                    theme.paper
                } else {
                    theme.surface_0
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(self.badge(st.state_label(), accent_col, theme.surface_1, theme.line))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.muted)
                                .child(if needs_dash { "1px DASH" } else { "LIVE BAR" }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.muted)
                        .child(detail),
                )
                .child(if needs_dash {
                    div()
                        .w_full()
                        .h(px(1.0))
                        .border_b_1()
                        .border_dashed()
                        .border_color(accent_col)
                } else {
                    div()
                        .w_full()
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(accent_col)
                })
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(4.0))
            .border_1()
            .border_color(theme.line)
            .bg(if self.inspector.de_decorated {
                theme.paper
            } else {
                theme.embedded_card_bg
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(Label::new(format!("异步状态：{}（当前选中）", sample.state_label())))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child(if dashed {
                                "1px 虚线基线（4px/4px · 禁虚假曲线）"
                            } else {
                                "实时 / 缓存样本有效"
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .children(AsyncPreviewMode::ALL.into_iter().map(render_async_card)),
            )
    }

    fn render_seven_state_matrix(&self, theme: &UiTheme) -> impl IntoElement {
        let ring = theme.focus_ring_style();
        let active_st = self.inspector.preview_state;
        let shortcuts = [
            self.top_bar.shortcut_hint(),
            self.composer.shortcut_hint(),
            self.tool_group.shortcut_hint(),
            self.thinking.shortcut_hint(),
            self.diff_card.shortcut_hint(),
            self.watermark.shortcut_hint(),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(if self.inspector.de_decorated {
                0.0
            } else {
                theme.source.geometry.radii_px.md
            }))
            .border_1()
            .border_color(theme.line)
            .bg(if self.inspector.de_decorated {
                theme.paper
            } else {
                theme.embedded_card_bg
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child(format!(
                                "Focus Ring: {:.0}px · offset {:.0}px · contrast {:.2}:1 ({}) · root_shift = 0px · shortcuts: {}",
                                ring.thickness_px,
                                ring.offset_px,
                                ring.contrast_ratio,
                                if ring.meets_min_contrast { "PASS >= 3:1" } else { "FAIL" },
                                shortcuts.join(" / ")
                            )),
                    )
                    .child(self.badge(
                        &format!("ACTIVE: {}", active_st.label()),
                        theme.accent,
                        theme.surface_0,
                        theme.line,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .children(InteractionState::ALL.into_iter().map(|st| {
                        let style = theme.state_surface(st, false);
                        let is_selected_in_inspector = st == active_st;
                        let inner = div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(style.border)
                            .bg(style.bg)
                            .opacity(style.opacity)
                            .text_size(px(12.0))
                            .text_color(style.fg)
                            .child(format!(
                                "{} · shift {:.0}px · motion {}",
                                st.label(),
                                style.root_shift_px,
                                if style.allows_motion { "ON" } else { "OFF" }
                            ));
                        if let Some(fr) = style.focus_ring {
                            div()
                                .p(px(fr.offset_px))
                                .rounded(px(6.0))
                                .border_2()
                                .border_color(fr.color)
                                .child(inner)
                        } else if is_selected_in_inspector {
                            div()
                                .p(px(2.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_dashed()
                                .border_color(theme.accent)
                                .child(inner)
                        } else {
                            inner
                        }
                    })),
            )
    }

    fn render_permission_gate_body(
        &self,
        card: &PermissionGateCard,
        theme: &UiTheme,
        is_low: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let de_dec = self.inspector.de_decorated;
        let border_col = if de_dec {
            theme.line
        } else if is_low {
            theme.warn
        } else {
            theme.danger
        };
        let accent_fg = if is_low { theme.warn } else { theme.danger };
        let decision_fg = match card.decision {
            PermissionDecision::Pending => theme.muted,
            PermissionDecision::Approved | PermissionDecision::EditedAndApproved => theme.ok,
            PermissionDecision::Rejected => theme.danger,
        };
        let prefix = if is_low { "perm-low" } else { "perm-high" };

        let mut container = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(if de_dec {
                0.0
            } else {
                theme.source.geometry.radii_px.md
            }))
            .border_1()
            .border_color(border_col)
            .bg(if de_dec {
                theme.paper
            } else if is_low {
                theme.warn.opacity(0.08)
            } else {
                theme.surface_2
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(self.badge(
                                card.risk.risk_label(),
                                accent_fg,
                                theme.surface_0,
                                border_col,
                            ))
                            .child(self.badge(
                                card.presentation_label(),
                                theme.muted,
                                theme.soft,
                                theme.line,
                            ))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text)
                                    .child(card.tool_name.clone()),
                            )
                            .child(self.badge(
                                card.decision_label(),
                                decision_fg,
                                theme.surface_0,
                                theme.line,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-approve")))
                                    .primary()
                                    .label("Approve")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_low {
                                            this.perm_low.approve();
                                        } else {
                                            this.perm_high.approve();
                                            this.show_high_risk_modal = false;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-reject")))
                                    .danger()
                                    .label("Reject")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_low {
                                            this.perm_low.reject();
                                        } else {
                                            this.perm_high.reject();
                                            this.show_high_risk_modal = false;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-edit")))
                                    .label("Edit & Approve")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_low {
                                            this.perm_low.begin_edit();
                                        } else {
                                            this.perm_high.begin_edit();
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-reset")))
                                    .ghost()
                                    .label("Reset")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_low {
                                            this.perm_low.reset();
                                        } else {
                                            this.perm_high.reset();
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.muted)
                    .child(card.rationale.clone()),
            )
            .child(
                div()
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(theme.line)
                    .bg(theme.surface_0)
                    .text_size(px(12.0))
                    .text_color(theme.text)
                    .child(card.effective_command().to_string()),
            );

        if card.editing {
            let safe_variant = if is_low {
                "write_file docs/notes.md --append-only".to_string()
            } else {
                format!("{} --dry-run", card.command_preview)
            };
            container = container.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_dashed()
                    .border_color(theme.accent)
                    .bg(theme.surface_1)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.accent)
                            .child(format!("Edited command: {}", card.edited_command)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-safe")))
                                    .label("Apply Safe Flag")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_low {
                                            this.perm_low.set_edited_command(safe_variant.clone());
                                        } else {
                                            this.perm_high.set_edited_command(safe_variant.clone());
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-confirm-edit")))
                                    .primary()
                                    .label("Confirm Edit & Approve")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_low {
                                            this.perm_low.approve_edited();
                                        } else {
                                            this.perm_high.approve_edited();
                                            this.show_high_risk_modal = false;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("{prefix}-cancel-edit")))
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_low {
                                            this.perm_low.cancel_edit();
                                        } else {
                                            this.perm_high.cancel_edit();
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }

        container
    }

    fn render_permission_gates(&self, theme: &UiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w_full()
            .child(self.render_permission_gate_body(&self.perm_low, theme, true, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.muted)
                                    .child("High-risk PermissionGateCard (inline preview + focal modal overlay):"),
                            )
                            .child(
                                Button::new("open-high-risk-modal")
                                    .danger()
                                    .label(if self.show_high_risk_modal {
                                        "Close Focal Modal"
                                    } else {
                                        "Preview Focal Modal"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_high_risk_modal = !this.show_high_risk_modal;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(self.render_permission_gate_body(&self.perm_high, theme, false, cx)),
            )
    }

    fn render_pause_takeover_bar(
        &self,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let halted = self.takeover_bar.is_agent_halted();
        let status_color = match self.takeover_bar.state {
            TakeoverState::Running => theme.accent,
            TakeoverState::Paused => theme.warn,
            TakeoverState::TakingOver => theme.danger,
            TakeoverState::Resumed => theme.ok,
        };

        let mut bar = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(if de_dec {
                0.0
            } else {
                theme.source.geometry.radii_px.md
            }))
            .border_1()
            .border_color(if de_dec {
                theme.line
            } else if halted {
                status_color
            } else {
                theme.line
            })
            .bg(if de_dec {
                theme.paper
            } else {
                theme.floating_chrome_bg
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(self.badge(
                                self.takeover_bar.status_label(),
                                status_color,
                                theme.surface_0,
                                theme.line,
                            ))
                            .child(self.badge(
                                &self.takeover_bar.progress_label(),
                                theme.muted,
                                theme.soft,
                                theme.line,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme.text)
                                    .child(self.takeover_bar.active_step.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("ptb-pause-resume")
                                    .label(if halted { "Resume" } else { "Pause" })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.takeover_bar.toggle_pause();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("ptb-takeover")
                                    .warning()
                                    .label("Take Over")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.takeover_bar.begin_takeover();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("ptb-reset")
                                    .ghost()
                                    .label("Reset")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.takeover_bar.reset();
                                        cx.notify();
                                    })),
                            ),
                    ),
            );

        if self.takeover_bar.state == TakeoverState::TakingOver {
            bar = bar.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_dashed()
                    .border_color(theme.warn)
                    .bg(theme.surface_0)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.text)
                            .child(format!(
                                "Course correction draft: {}",
                                self.takeover_bar.correction_note
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                Button::new("ptb-note-a")
                                    .label("Preset: Preserve Hue")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.takeover_bar.set_correction_note(
                                            "Keep accent hues intact; nudge OKLCH L only.",
                                        );
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("ptb-note-b")
                                    .label("Preset: Check Dark First")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.takeover_bar.set_correction_note(
                                            "Prioritize Dark WoB Lc <= -75 checks before Light mode.",
                                        );
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("ptb-submit")
                                    .primary()
                                    .label("Apply Correction & Resume")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.takeover_bar.submit_correction();
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        } else if let Some(ref note) = self.takeover_bar.submitted_correction {
            bar = bar.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.ok)
                    .child(format!("Applied course correction: {note}")),
            );
        }

        bar
    }

    fn render_motion_sandbox(
        &self,
        theme: &UiTheme,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let tokens = MotionTokens::default();
        let active_motion = self.inspector.motion_mode;
        let running = self.has_active_motion(now);

        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(if de_dec {
                0.0
            } else {
                theme.source.geometry.radii_px.md
            }))
            .border_1()
            .border_color(if de_dec {
                theme.line
            } else if running {
                theme.accent
            } else {
                theme.line
            })
            .bg(if de_dec {
                theme.paper
            } else {
                theme.embedded_card_bg
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("motion-trigger-all")
                                    .primary()
                                    .label("Trigger All 4-Beat + Cap")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.trigger_all_beats();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("motion-reset")
                                    .ghost()
                                    .label("Reset")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reset_beats();
                                        cx.notify();
                                    })),
                            )
                            .child(self.badge(
                                if running {
                                    "ANIMATING · INSTANT"
                                } else {
                                    "0Hz IDLE"
                                },
                                if running { theme.accent } else { theme.ok },
                                theme.surface_0,
                                theme.line,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .children(MotionMode::ALL.into_iter().map(|m| {
                                let selected = m == active_motion;
                                let mut btn = Button::new(SharedString::from(format!(
                                    "sandbox-mot-{}",
                                    m.label()
                                )))
                                .label(m.label());
                                if selected {
                                    btn = btn.primary();
                                }
                                btn.on_click(cx.listener(move |this, _, _, cx| {
                                    this.inspector.motion_mode = m;
                                    this.trigger_all_beats();
                                    cx.notify();
                                }))
                            })),
                    ),
            );

        for (idx, &beat) in MotionBeat::SANDBOX_ALL.iter().enumerate() {
            let nominal_ms = beat.duration_ms(tokens);
            let effective_ms = active_motion.effective_duration_ms(beat, tokens);
            let (progress, eased, elapsed_ms, state_tag) = match self.motion_clocks[idx] {
                Some(clock) => {
                    let p = clock.progress(now);
                    let e = clock.eased(now);
                    let el = clock.elapsed_ms(now);
                    let tag = if p >= 1.0 { "DONE" } else { "LIVE" };
                    (p, e, el, tag)
                }
                None => (0.0, 0.0, 0, "READY"),
            };

            let bar_color = match beat {
                MotionBeat::Feedback => theme.accent,
                MotionBeat::Recall => theme.ok,
                MotionBeat::Commit => theme.warm,
                MotionBeat::ConcurrentCap => theme.danger,
                MotionBeat::Ring => theme.accent,
                MotionBeat::ErrorPreempt => theme.danger,
            };

            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .bg(theme.surface_0)
                    .border_1()
                    .border_color(theme.line)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text)
                                            .child(format!("{} ({nominal_ms}ms)", beat.label())),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.muted)
                                            .child(format!(
                                                "{elapsed_ms}/{effective_ms}ms · linear {:.0}% · eased {:.0}% · {state_tag}",
                                                progress * 100.0,
                                                eased * 100.0
                                            )),
                                    ),
                            )
                            .child(
                                Button::new(SharedString::from(format!("fire-beat-{idx}")))
                                    .label("Fire")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.trigger_beat(idx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded(px(4.0))
                            .bg(theme.surface_2)
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(4.0))
                                    .bg(bar_color)
                                    .w(relative(eased.clamp(0.0, 1.0))),
                            ),
                    ),
            );
        }

        panel
    }

    fn render_optical_spec_panel(&self, theme: &UiTheme) -> impl IntoElement {
        let de_dec = self.inspector.de_decorated;
        let spec = OpticalSpec::from_surface(theme.source.mode, &theme.source.surface);
        let bounds_ok = spec.is_within_bounds();

        let metric_row = |label: &str, value: String, status: &str, ok: bool| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(4.0))
                .bg(theme.surface_0)
                .border_1()
                .border_color(theme.line)
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(theme.muted)
                                .child(value),
                        )
                        .child(self.badge(
                            status,
                            if ok { theme.ok } else { theme.danger },
                            theme.surface_1,
                            theme.line,
                        )),
                )
        };

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(self.inspector.density.card_pad_px()))
            .w_full()
            .rounded(px(if de_dec {
                0.0
            } else {
                theme.source.geometry.radii_px.md
            }))
            .border_1()
            .border_color(theme.line)
            .bg(if de_dec {
                theme.paper
            } else {
                theme.embedded_card_bg
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(format!(
                                "Theme: {} ({:?}) · Style Override: {}",
                                theme.source.archetype.display_name(),
                                spec.mode,
                                spec.style_label()
                            )),
                    )
                    .child(self.badge(
                        if bounds_ok {
                            "JOUSKA 4.6.1 BOUNDS: PASS"
                        } else {
                            "BOUNDS: FAIL"
                        },
                        if bounds_ok { theme.ok } else { theme.danger },
                        theme.surface_0,
                        theme.line,
                    )),
            )
            .child(metric_row(
                "u_ion_frost (luma 0.05 / 0.90)",
                format!(
                    "{:.4} / {:.4} (clamp <= {:.2})",
                    spec.u_ion_frost_dark, spec.u_ion_frost_bright, spec.frost_clamp_max
                ),
                "BOUNDED",
                spec.u_ion_frost_dark <= spec.frost_clamp_max
                    && spec.u_ion_frost_bright <= spec.frost_clamp_max,
            ))
            .child(metric_row(
                "Rec.709 Vibrancy (1.42x Dark / 1.16x Light)",
                format!(
                    "mode target {:.2}x · active theme {:.2}x",
                    spec.vibrancy_target, spec.theme_saturate
                ),
                if (spec.theme_saturate - 1.0).abs() < 1e-4 {
                    "PAPER"
                } else {
                    "VIBRANT"
                },
                true,
            ))
            .child(metric_row(
                "135° u_glass_gloss (TL / BR) & Dispersion",
                format!(
                    "TL {:.4} / BR {:.4} · disp {:.4}",
                    spec.gloss_135_tl, spec.gloss_135_br, spec.dispersion_factor
                ),
                "2-BAND",
                spec.gloss_135_tl > spec.gloss_135_br,
            ))
            .child(metric_row(
                "TacticalHud Arithmetic Grid",
                format!(
                    "{:.0}pt minor dots + {:.0}pt major crosshairs",
                    spec.hud_minor_pt, spec.hud_major_pt
                ),
                "HUD",
                spec.hud_minor_pt == 24.0 && spec.hud_major_pt == 48.0,
            ))
            .child(metric_row(
                "Anti-Banding Grain (noiseAmount <= 0.0078)",
                format!("{:.4} <= {:.4}", spec.noise_amount, spec.noise_cap),
                if spec.noise_amount <= spec.noise_cap {
                    "PASS"
                } else {
                    "OVER"
                },
                spec.noise_amount <= spec.noise_cap,
            ))
            .child(metric_row(
                "LG-002 Glass Refraction & Blur Mix",
                format!(
                    "refract {:.3} <= {:.2} · L1 blur {:.0}px · relief blur {:.1}",
                    spec.refraction,
                    spec.refraction_cap,
                    theme.effective_blur_px(
                        SurfaceTier::FloatingChrome,
                        self.inspector.de_decorated
                    ),
                    spec.embedded_blur_mix
                ),
                if spec.refraction <= spec.refraction_cap && spec.embedded_blur_mix == 0.0 {
                    "PASS"
                } else {
                    "FAIL"
                },
                spec.refraction <= spec.refraction_cap && spec.embedded_blur_mix == 0.0,
            ))
    }

    fn render_full_canvas_grid_overlay(&self, theme: &UiTheme) -> impl IntoElement {
        let fine_color = theme.accent.opacity(0.06);
        let sub_color = theme.accent.opacity(0.14);
        let major_color = theme.accent.opacity(0.28);

        div().absolute().inset_0().child(
            canvas(
                move |_, _, _| (),
                move |bounds, _, window, _| {
                    let origin_x = bounds.origin.x;
                    let origin_y = bounds.origin.y;
                    let w = f32::from(bounds.size.width).max(0.0);
                    let h = f32::from(bounds.size.height).max(0.0);

                    // Vertical mesh lines (4px fine / 16px sub / 48px TacticalHud major)
                    let mut x = 0.0_f32;
                    while x <= w {
                        let ix = x.round() as i32;
                        let color = if ix % 48 == 0 {
                            major_color
                        } else if ix % 16 == 0 {
                            sub_color
                        } else {
                            fine_color
                        };
                        window.paint_quad(fill(
                            Bounds {
                                origin: point(origin_x + px(x), origin_y),
                                size: size(px(1.0), bounds.size.height),
                            },
                            color,
                        ));
                        x += 4.0;
                    }

                    // Horizontal mesh lines (4px fine / 16px sub / 48px TacticalHud major)
                    let mut y = 0.0_f32;
                    while y <= h {
                        let iy = y.round() as i32;
                        let color = if iy % 48 == 0 {
                            major_color
                        } else if iy % 16 == 0 {
                            sub_color
                        } else {
                            fine_color
                        };
                        window.paint_quad(fill(
                            Bounds {
                                origin: point(origin_x, origin_y + px(y)),
                                size: size(bounds.size.width, px(1.0)),
                            },
                            color,
                        ));
                        y += 4.0;
                    }
                },
            )
            .size_full(),
        )
    }

    fn render_high_risk_modal_overlay(
        &self,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .bg(theme.overlay)
            .child(
                div()
                    .w(px(640.0))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded(px(theme.source.geometry.radii_px.lg))
                    .border_1()
                    .border_color(theme.danger)
                    .bg(theme.surface_1)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.danger)
                                    .child("HIGH-RISK FOCAL PERMISSION MODAL"),
                            )
                            .child(
                                Button::new("close-modal-btn")
                                    .ghost()
                                    .label("Close")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_high_risk_modal = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(self.render_permission_gate_body(&self.perm_high, theme, false, cx)),
            )
    }
}

impl Render for ComponentGallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if self.has_active_motion(now) {
            window.request_animation_frame();
        }

        let theme = UiTheme::from_archetype(self.inspector.archetype, self.inspector.mode);
        let gap = self.inspector.density.gap_px();

        let mut content = div()
            .id("gallery-scroll")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(20.0))
            .gap(px(gap))
            .child(self.render_inspector_bar(&theme, cx))
            .child(self.section_header("01", "Floating Island Top Bar & Watermark Pill", &theme))
            .child(self.render_top_bar(&theme))
            .child(self.section_header("02", "ION 1px Gradient Chamfer Composer", &theme))
            .child(self.render_composer(&theme, cx))
            .child(self.section_header("03", "Tool-Group Collapsible Card (Honest Badges)", &theme))
            .child(self.render_tool_group(&theme, cx))
            .child(self.section_header("04", "Streaming Thinking Capsule", &theme))
            .child(self.render_thinking_capsule(&theme, cx))
            .child(self.section_header("05", "Hunk-level Diff Review Card", &theme))
            .child(self.render_diff_card(&theme, cx))
            .child(self.section_header("06", "PermissionGateCard (Low Amber / High Focal Modal)", &theme))
            .child(self.render_permission_gates(&theme, cx))
            .child(self.section_header("07", "PauseTakeoverBar (Mid-Task Course Correction)", &theme))
            .child(self.render_pause_takeover_bar(&theme, cx))
            .child(self.section_header("08", "4-Beat Monotonic Motion Sandbox (120 / 320 / 420 / 580 cap / 640 ring)", &theme))
            .child(self.render_motion_sandbox(&theme, now, cx))
            .child(self.section_header("09", "JOUSKA 4.6.1 Optical Spec Panel", &theme))
            .child(self.render_optical_spec_panel(&theme))
            .child(self.section_header("10", "Async 6-State Honesty Strip (1px Dashed Zero Baseline)", &theme))
            .child(self.render_async_strip(&theme))
            .child(self.section_header("11", "7-State Interaction Matrix & High-Contrast Focus Ring", &theme))
            .child(self.render_seven_state_matrix(&theme));

        if self.inspector.show_grid_overlay {
            content = content.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(4.0))
                    .border_1()
                    .border_dashed()
                    .border_color(theme.accent)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.accent)
                            .child(format!(
                                "GRID 4PX FULL-CANVAS ACTIVE (4px / 16px / 48pt HUD) · ARCH={} · APCA={} · BLUR_L1={}px · RELIEF_BLUR=0.0",
                                self.inspector.archetype.as_str(),
                                if theme.source.apca_report.passed { "PASS" } else { "FAIL" },
                                theme.effective_blur_px(
                                    SurfaceTier::FloatingChrome,
                                    self.inspector.de_decorated
                                )
                            )),
                    ),
            );
        }

        let mut root = div()
            .relative()
            .size_full()
            .bg(theme.paper)
            .text_color(theme.text)
            .child(content);

        if self.show_high_risk_modal {
            root = root.child(self.render_high_risk_modal_overlay(&theme, cx));
        }

        if self.inspector.show_grid_overlay {
            root = root.child(self.render_full_canvas_grid_overlay(&theme));
        }

        root
    }
}

fn main() {
    application()
        .with_assets(assets::Assets)
        .run(|cx| {
            init(cx);
            open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| ComponentGallery::default())
            })
            .detach_and_log_err(cx);
        });
}
