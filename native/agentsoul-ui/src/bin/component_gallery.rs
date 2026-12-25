//! Standalone runnable GPUI native desktop **Component Gallery** with
//! Linear-style built-in **Dev Visual Inspector** and all 6 master AgentSoul
//! Harness components (zero WebView).

use agentsoul_assets::{ColorMode, ThemeArchetype};
use agentsoul_ui::{
    AsyncPreviewMode, Density, DevInspectorState, DiffHunkDecision, DiffLineKind, DiffReviewCard,
    FloatingIslandTopBar, FoldingBadge, IonComposer, MotionMode, ThinkingCapsule, ToolGroupCard,
    UiTheme, WatermarkPill,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    label::Label,
};
use gpui_kit::*;

struct ComponentGallery {
    inspector: DevInspectorState,
    top_bar: FloatingIslandTopBar,
    composer: IonComposer,
    tool_group: ToolGroupCard,
    thinking: ThinkingCapsule,
    diff_card: DiffReviewCard,
    watermark: WatermarkPill,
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
        }
    }
}

impl ComponentGallery {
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
        let dashed = mode.requires_dashed_baseline();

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
                    .child(Label::new(format!("异步状态：{}", mode.label())))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.muted)
                            .child(if dashed {
                                "1px 虚线基线（禁虚假曲线）"
                            } else {
                                "实时 / 缓存样本有效"
                            }),
                    ),
            )
            .child(if dashed {
                div()
                    .w_full()
                    .h(px(1.0))
                    .border_b_1()
                    .border_dashed()
                    .border_color(theme.muted)
            } else {
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded(px(2.0))
                    .bg(theme.accent)
            })
    }
}

impl Render for ComponentGallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = UiTheme::from_archetype(self.inspector.archetype, self.inspector.mode);
        let gap = self.inspector.density.gap_px();

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(gap))
            .bg(theme.paper)
            .text_color(theme.text);

        root = root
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
            .child(self.section_header("06", "Async 6-State Honesty Strip", &theme))
            .child(self.render_async_strip(&theme));

        if self.inspector.show_grid_overlay {
            // Non-blocking 4px baseline indicator footer strip showing active grid & APCA pass
            root = root.child(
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
                                "GRID 4PX ACTIVE · ARCH={} · APCA={} · BLUR_L1={}px · RELIEF_BLUR=0.0",
                                self.inspector.archetype.as_str(),
                                if theme.source.apca_report.passed { "PASS" } else { "FAIL" },
                                theme.effective_blur_px(
                                    agentsoul_assets::SurfaceTier::FloatingChrome,
                                    self.inspector.de_decorated
                                )
                            )),
                    ),
            );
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
