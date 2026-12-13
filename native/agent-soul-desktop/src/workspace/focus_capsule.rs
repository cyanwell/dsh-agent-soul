//! `workspace/focus_capsule.rs` —— Live Focus 悬浮胶囊 & 可向上展开 Live Steps 打勾清单。
//!
//! 设计特性：
//! - 停靠于超级输入舱正上方居中，呈现微缩呼吸光环 + 当前执行焦点文案（如“正在检索 ECHO 图记忆” / “正在编辑 workspace 模块”）；
//! - 焦点文案变更时执行 **180ms 纵向平滑切文案**（旧文案向上淡出、新文案自下淡入，零生硬跳闪）；
//! - 当存在后端 `steps_update` 步骤清单时，点击胶囊可向上平滑展开实时打勾步骤清单（纯矢量勾选/脉冲圆点绘制，零豆腐块）。

use crate::models::PlanStepItem;
use crate::soul_gfx::{self, BlurSourceLayer, ClipShape, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_kit::{bold_text, paint_chevron_rotated, semantic_badge};
use egui::{
    pos2, vec2, Align, Align2, CursorIcon, FontId, Frame, Id, Layout, Margin, Rect, Sense, Shape,
    Stroke, Ui,
};

const FOCUS_SWAP_DURATION: f32 = 0.18;

/// Live Focus 悬浮胶囊与实时步骤状态。
#[derive(Debug, Clone)]
pub struct FocusCapsuleState {
    pub current_label: String,
    pub previous_label: Option<String>,
    pub swap_progress: f32,
    pub phase: String,
    pub tool_name: Option<String>,
    pub steps: Vec<PlanStepItem>,
    pub steps_drawer_open: bool,
}

impl Default for FocusCapsuleState {
    fn default() -> Self {
        Self {
            current_label: String::new(),
            previous_label: None,
            swap_progress: 1.0,
            phase: String::new(),
            tool_name: None,
            steps: Vec::new(),
            steps_drawer_open: false,
        }
    }
}

impl FocusCapsuleState {
    /// 收到 `FocusUpdate` 或工具/阶段变化时触发 180ms 纵向平滑切换。
    pub fn update_focus(
        &mut self,
        label: impl Into<String>,
        phase: Option<&str>,
        tool: Option<&str>,
    ) {
        let next = label.into().trim().to_string();
        if let Some(p) = phase {
            self.phase = p.to_string();
        }
        if let Some(t) = tool {
            self.tool_name = if t.trim().is_empty() {
                None
            } else {
                Some(t.to_string())
            };
        }
        if !next.is_empty() && next != self.current_label {
            if !self.current_label.is_empty() {
                self.previous_label = Some(std::mem::replace(&mut self.current_label, next));
                self.swap_progress = 0.0;
            } else {
                self.current_label = next;
                self.previous_label = None;
                self.swap_progress = 1.0;
            }
        }
    }

    pub fn update_steps(&mut self, steps: Vec<PlanStepItem>) {
        self.steps = steps;
    }

    pub fn clear_turn(&mut self) {
        self.current_label.clear();
        self.previous_label = None;
        self.swap_progress = 1.0;
        self.phase.clear();
        self.tool_name = None;
    }

    /// 推进 180ms 纵向平滑文案切换动画。
    pub fn tick(&mut self, ctx: &egui::Context, dt: f32) {
        if self.swap_progress < 1.0 {
            self.swap_progress = (self.swap_progress + dt / FOCUS_SWAP_DURATION).min(1.0);
            if self.swap_progress >= 1.0 {
                self.previous_label = None;
            } else {
                ctx.request_repaint();
            }
        }
    }

    pub fn has_visible_content(&self, streaming: bool) -> bool {
        streaming || !self.current_label.is_empty() || !self.steps.is_empty()
    }
}

/// 渲染 Live Focus 悬浮胶囊及可向上滑出的 Live Steps 步骤清单。
pub fn render_focus_capsule(
    ui: &mut Ui,
    state: &mut FocusCapsuleState,
    streaming: bool,
    current_step: u32,
    active_max_steps: u32,
    elapsed: f32,
) {
    if !state.has_visible_content(streaming) {
        return;
    }

    let tp = active_palette();
    let cur_theme = active_theme();
    let accent = if streaming {
        tp.accent_primary
    } else if state
        .steps
        .iter()
        .any(|s| s.status == "error" || s.status == "failed")
    {
        tp.semantic_err
    } else {
        tp.semantic_ok
    };

    let done_count = state
        .steps
        .iter()
        .filter(|s| matches!(s.status.as_str(), "done" | "completed" | "ok"))
        .count();
    let total_steps = state.steps.len();

    let drawer_t = crate::ui_motion::animate_bool(
        ui.ctx(),
        Id::new("live_steps_drawer_t"),
        state.steps_drawer_open && total_steps > 0,
        0.18,
    );

    // 1. 向上滑出的 Live Steps 清单卡片（仅展开时呈现；内置限高滚动区，绝不把输入舱顶出屏幕）
    if drawer_t > 0.03 && total_steps > 0 {
        ui.scope(|ui| {
            ui.multiply_opacity(drawer_t);
            let drawer_slot = ui.painter().add(Shape::Noop);
            let drawer_inner = Frame::NONE
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(bold_text(
                            "Live Steps 执行清单",
                            type_scale::CAPTION,
                            tp.text_primary,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if crate::ui_kit::interactive_chip(
                                ui,
                                &tp,
                                "收起",
                                false,
                                tp.text_secondary,
                            )
                            .clicked()
                            {
                                state.steps_drawer_open = false;
                            }
                            semantic_badge(
                                ui,
                                &tp,
                                &format!("{done_count} / {total_steps}"),
                                accent,
                            );
                        });
                    });
                    ui.add_space(5.0);
                    egui::ScrollArea::vertical()
                        .id_salt("live_steps_drawer_scroll")
                        .max_height(128.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for step in &state.steps {
                                let st = step.status.trim().to_ascii_lowercase();
                                let is_done = matches!(st.as_str(), "done" | "completed" | "ok");
                                let is_run =
                                    matches!(st.as_str(), "running" | "in_progress" | "active");
                                let is_err = matches!(st.as_str(), "error" | "failed");
                                let dot_col = if is_done {
                                    tp.semantic_ok
                                } else if is_run {
                                    tp.semantic_warn
                                } else if is_err {
                                    tp.semantic_err
                                } else {
                                    tp.text_muted
                                };

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 7.0;
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                                    let c = r.center();
                                    if is_done {
                                        ui.painter().circle_filled(
                                            c,
                                            5.5,
                                            palette::with_alpha(dot_col, 42),
                                        );
                                        // 纯矢量打勾对号
                                        ui.painter().line_segment(
                                            [
                                                pos2(c.x - 3.0, c.y + 0.2),
                                                pos2(c.x - 0.8, c.y + 2.6),
                                            ],
                                            Stroke::new(1.5_f32, dot_col),
                                        );
                                        ui.painter().line_segment(
                                            [
                                                pos2(c.x - 0.8, c.y + 2.6),
                                                pos2(c.x + 3.4, c.y - 2.4),
                                            ],
                                            Stroke::new(1.5_f32, dot_col),
                                        );
                                    } else if is_run {
                                        let p = 0.5 + 0.5 * (elapsed * 4.6).sin();
                                        ui.painter().circle_filled(
                                            c,
                                            5.0 + p * 1.8,
                                            palette::with_alpha(dot_col, 72),
                                        );
                                        ui.painter().circle_filled(c, 3.0, dot_col);
                                    } else {
                                        ui.painter().circle_stroke(
                                            c,
                                            4.0,
                                            Stroke::new(1.2_f32, dot_col),
                                        );
                                    }

                                    let text_col = if is_done {
                                        tp.text_secondary
                                    } else if is_run {
                                        tp.text_primary
                                    } else {
                                        tp.text_muted
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&step.title)
                                                .size(type_scale::CAPTION)
                                                .color(text_col),
                                        )
                                        .wrap(),
                                    );
                                });
                            }
                        });
                });
            let mut dst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(palette::mix_color(tp.surface_1, accent, 0.05, 232)),
                Some(accent),
                Some(accent),
                true,
                None,
            );
            dst.left_bar_width = 2.5;
            if tp.glass_refraction > 0.02 {
                dst.blur_layer = BlurSourceLayer::L1StageBackdrop;
            }
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                drawer_slot,
                drawer_inner.response.rect,
                &dst,
            );
        });
        ui.add_space(5.0);
    }

    // 2. Live Focus 悬浮主胶囊
    let cap_w = ui.available_width().min(540.0).max(220.0);
    let cap_h = 30.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(cap_w, cap_h), Sense::click());
    if resp.hovered() && total_steps > 0 {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() && total_steps > 0 {
        state.steps_drawer_open = !state.steps_drawer_open;
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = palette::mix_color(
            tp.surface_2,
            accent,
            if tp.is_light { 0.06 } else { 0.14 },
            if tp.is_light { 236 } else { 218 },
        );
        let mut st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.is_light { 4.0 } else { 15.0 }),
            Some(fill),
            Some(accent),
            None,
            streaming,
            ui.ctx().input(|i| i.pointer.hover_pos()),
        );
        if cur_theme == ThemeId::ObsidianPrism {
            st.shape = ClipShape::Chamfer45 {
                corners: [9.0, 9.0, 9.0, 9.0],
            };
            st.border_color = palette::with_alpha(accent, 185);
            st.border_width = 1.0;
        } else if cur_theme == ThemeId::AstrolabeLattice {
            st.shape = ClipShape::Chamfer45 {
                corners: [6.0, 6.0, 6.0, 6.0],
            };
        } else {
            st.border_color = palette::with_alpha(accent, 155);
        }
        if tp.glass_refraction > 0.02 {
            st.blur_layer = BlurSourceLayer::L1StageBackdrop;
        }
        soul_gfx::paint_sdf_surface(p, rect, &st);

        // 微缩呼吸光环
        let orb_c = pos2(rect.left() + 16.0, rect.center().y);
        if streaming {
            let pulse = 0.5 + 0.5 * (elapsed * 3.8).sin();
            p.circle_filled(orb_c, 7.2 + pulse * 2.4, palette::with_alpha(accent, 42));
            p.circle_stroke(
                orb_c,
                5.4 + pulse * 1.4,
                Stroke::new(1.1_f32, palette::with_alpha(accent, 155)),
            );
            p.circle_filled(orb_c, 3.0, accent);
        } else {
            p.circle_filled(orb_c, 3.2, accent);
        }

        // 180ms 纵向平滑切文案区域（带垂直裁剪）
        let label_text = if !state.current_label.is_empty() {
            state.current_label.clone()
        } else if streaming {
            if current_step > 0 {
                if active_max_steps > 0 {
                    format!("思考与推进中 · 第 {current_step}/{active_max_steps} 步")
                } else {
                    format!("无限续航执行中 · 第 {current_step} 步")
                }
            } else {
                "正在连接模型与推理中...".to_string()
            }
        } else {
            format!("本轮任务步骤已完成 ({done_count}/{total_steps})")
        };

        let right_reserve = if total_steps > 0 { 92.0 } else { 16.0 };
        let clip_rect = Rect::from_min_max(
            pos2(rect.left() + 30.0, rect.top() + 3.0),
            pos2(
                (rect.right() - right_reserve).max(rect.left() + 60.0),
                rect.bottom() - 3.0,
            ),
        );
        let clipped_p = p.with_clip_rect(clip_rect);
        let ease = 1.0 - (1.0 - state.swap_progress).powi(3);

        if let Some(prev) = &state.previous_label {
            let old_y = clip_rect.center().y - ease * 14.0;
            let old_a = ((1.0 - ease) * 230.0).clamp(0.0, 255.0) as u8;
            clipped_p.text(
                pos2(clip_rect.left(), old_y),
                Align2::LEFT_CENTER,
                prev,
                FontId::proportional(type_scale::CAPTION),
                palette::with_alpha(tp.text_secondary, old_a),
            );
        }
        let cur_y = clip_rect.center().y + (1.0 - ease) * 14.0;
        let cur_a = (ease * 255.0).clamp(0.0, 255.0) as u8;
        clipped_p.text(
            pos2(clip_rect.left(), cur_y),
            Align2::LEFT_CENTER,
            label_text,
            FontId::proportional(type_scale::CAPTION),
            palette::with_alpha(tp.text_primary, cur_a),
        );

        // 右侧步骤计数与展开箭头
        if total_steps > 0 {
            let cnt_txt = format!("步骤 {done_count}/{total_steps}");
            p.text(
                pos2(rect.right() - 24.0, rect.center().y),
                Align2::RIGHT_CENTER,
                cnt_txt,
                FontId::monospace(type_scale::MICRO),
                accent,
            );
            paint_chevron_rotated(
                p,
                pos2(rect.right() - 13.0, rect.center().y),
                10.0,
                drawer_t,
                accent,
            );
        }
    }
}
