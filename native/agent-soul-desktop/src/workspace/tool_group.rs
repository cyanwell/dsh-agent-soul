//! `workspace/tool_group.rs` —— Antigravity 风格折叠工具调用聚合摘要条 + 按需拉取完整输出 + 内联 `ask_user` 审批卡。
//!
//! 设计原则：
//! - 连续的 `ChatEntry::ToolCall` 自动聚合为一个紧凑的高级摘要条（如 `执行耗时 2.4s · 3 次工具调用`），默认折叠，彻底告别工具调用刷屏；
//! - 点击摘要条通过 `paint_chevron_rotated` 矢量箭头平滑展开每条工具调用明细；
//! - 每条被截断或带 `call_id` 的工具结果提供「展开完整输出」按钮，按需请求 `GET /api/sessions/:id/tool-outputs/:callId`；
//! - 当会话存在待拍板的 `ask_user` 问题时，直接在中栏消息流底部呈现内联审批卡片（支持一键推荐项与自定义回复）。

use crate::api::ApiHub;
use crate::chat_panel::ChatEntry;
use crate::models::{PtcCheckpointItem, QuestionItem, ToolOutputResponse};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_kit::{
    action_pill_button, bold_text, mono_meta, paint_chevron_rotated, paint_icon, semantic_badge,
    IconKind,
};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id,
    Margin, RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// 工具调用聚合段：对应 `messages[start..end]` 中连续的一组 `ChatEntry::ToolCall`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolGroupSpan {
    pub start: usize,
    pub end: usize,
    pub total_count: usize,
    pub ok_count: usize,
    pub err_count: usize,
    pub running_count: usize,
    pub total_duration_ms: u64,
    pub primary_names: Vec<String>,
}

/// 将连续的 `ChatEntry::ToolCall` 索引区间归并为聚合段列表，保留非工具消息的原序。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowRenderSegment {
    Single(usize),
    ToolGroup(ToolGroupSpan),
}

pub fn group_message_flow(
    messages: &[ChatEntry],
    durations_by_call: &HashMap<String, u64>,
) -> Vec<FlowRenderSegment> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < messages.len() {
        if matches!(messages[i], ChatEntry::ToolCall { .. }) {
            let start = i;
            let mut ok_count = 0usize;
            let mut err_count = 0usize;
            let mut running_count = 0usize;
            let mut total_duration_ms = 0u64;
            let mut names = Vec::new();

            while i < messages.len() {
                if let ChatEntry::ToolCall {
                    call_id, name, ok, ..
                } = &messages[i]
                {
                    match ok {
                        Some(true) => ok_count += 1,
                        Some(false) => err_count += 1,
                        None => running_count += 1,
                    }
                    if let Some(cid) = call_id {
                        if let Some(&ms) = durations_by_call.get(cid) {
                            total_duration_ms = total_duration_ms.saturating_add(ms);
                        }
                    }
                    if names.len() < 3 && !names.iter().any(|n: &String| n == name) {
                        names.push(name.clone());
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(FlowRenderSegment::ToolGroup(ToolGroupSpan {
                start,
                end: i,
                total_count: i - start,
                ok_count,
                err_count,
                running_count,
                total_duration_ms,
                primary_names: names,
            }));
        } else {
            out.push(FlowRenderSegment::Single(i));
            i += 1;
        }
    }
    out
}

/// 工具输出按需缓存与展开态状态块。
#[derive(Default)]
pub struct ToolGroupUiState {
    pub expanded_groups: HashSet<usize>,
    pub durations_by_call: HashMap<String, u64>,
    pub truncated_calls: HashSet<String>,
    pub context_folded_calls: HashSet<String>,
    pub context_unfolded_calls: HashSet<String>,
    pub pinned_calls: HashSet<String>,
    pub preview_truncated_calls: HashSet<String>,
    pub full_lengths: HashMap<String, usize>,
    pub output_refs: HashMap<String, String>,
    pub full_outputs: HashMap<String, ToolOutputResponse>,
    pub loading_refs: HashSet<String>,
    /// v3.2.0 按需增强版 PTC 检查点（按工具 `call_id` 索引 + 活跃会话流式缓冲）
    pub ptc_checkpoints_by_call: HashMap<String, Vec<PtcCheckpointItem>>,
    pub ptc_description_by_call: HashMap<String, String>,
    pub active_ptc_checkpoints: Vec<PtcCheckpointItem>,
    pub active_ptc_description: Option<String>,
}

impl ToolGroupUiState {
    pub fn record_tool_meta(
        &mut self,
        call_id: Option<&str>,
        duration_ms: Option<u64>,
        truncated: bool,
        full_length: Option<usize>,
        output_ref: Option<&str>,
    ) {
        if let Some(cid) = call_id.filter(|s| !s.trim().is_empty()) {
            if let Some(ms) = duration_ms {
                self.durations_by_call.insert(cid.to_string(), ms);
            }
            if truncated {
                self.truncated_calls.insert(cid.to_string());
            }
            if let Some(fl) = full_length {
                self.full_lengths.insert(cid.to_string(), fl);
            }
            if let Some(oref) = output_ref.filter(|s| !s.trim().is_empty()) {
                self.output_refs.insert(cid.to_string(), oref.to_string());
            }
        }
    }

    /// Separately tracks `context_folded`, `pinned`, and `preview_truncated` flags so
    /// the UI never conflates a truncated preview or `tool_log_read` output with context folding.
    pub fn record_tool_folding_meta(
        &mut self,
        call_id: Option<&str>,
        context_folded: Option<bool>,
        pinned: Option<bool>,
        preview_truncated: Option<bool>,
    ) {
        let Some(cid) = call_id.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        match context_folded {
            Some(true) => {
                self.context_folded_calls.insert(cid.to_string());
                self.context_unfolded_calls.remove(cid);
            }
            Some(false) => {
                self.context_folded_calls.remove(cid);
                self.context_unfolded_calls.insert(cid.to_string());
            }
            None => {}
        }
        match pinned {
            Some(true) => {
                self.pinned_calls.insert(cid.to_string());
            }
            Some(false) => {
                self.pinned_calls.remove(cid);
            }
            None => {}
        }
        match preview_truncated {
            Some(true) => {
                self.preview_truncated_calls.insert(cid.to_string());
            }
            Some(false) => {
                self.preview_truncated_calls.remove(cid);
            }
            None => {}
        }
    }

    pub fn context_folded_state(&self, call_id: Option<&str>) -> Option<bool> {
        let cid = call_id.filter(|s| !s.trim().is_empty())?;
        if self.context_folded_calls.contains(cid) {
            Some(true)
        } else if self.context_unfolded_calls.contains(cid) {
            Some(false)
        } else {
            None
        }
    }

    /// 挂载单条实时 `ptc_checkpoint` 进度到指定 `call_id`（并同步追加至活跃 PTC 轨迹）。
    pub fn record_ptc_checkpoint(
        &mut self,
        call_id: Option<&str>,
        description: &str,
        cp: PtcCheckpointItem,
    ) {
        let desc_trim = description.trim();
        if !desc_trim.is_empty() {
            self.active_ptc_description = Some(desc_trim.to_string());
        }
        self.active_ptc_checkpoints.push(cp.clone());
        if self.active_ptc_checkpoints.len() > 40 {
            let drain_n = self.active_ptc_checkpoints.len() - 40;
            self.active_ptc_checkpoints.drain(0..drain_n);
        }
        if let Some(cid) = call_id.filter(|s| !s.trim().is_empty()) {
            if !desc_trim.is_empty() {
                self.ptc_description_by_call
                    .insert(cid.to_string(), desc_trim.to_string());
            }
            let list = self
                .ptc_checkpoints_by_call
                .entry(cid.to_string())
                .or_default();
            list.push(cp);
            if list.len() > 40 {
                let drain_n = list.len() - 40;
                list.drain(0..drain_n);
            }
        }
    }

    /// 将当前活跃 PTC 检查点关联到新启动或刚完成的 `soul_ptc_exec` 调用，并可按需清空活跃态。
    pub fn clear_active_ptc(&mut self) {
        self.active_ptc_checkpoints.clear();
        self.active_ptc_description = None;
    }

    pub fn checkpoints_for_call(
        &self,
        call_id: Option<&str>,
        is_ptc_tool: bool,
        is_running: bool,
    ) -> &[PtcCheckpointItem] {
        if let Some(cid) = call_id.filter(|s| !s.trim().is_empty()) {
            if let Some(list) = self.ptc_checkpoints_by_call.get(cid) {
                if !list.is_empty() {
                    return list.as_slice();
                }
            }
        }
        if is_ptc_tool && is_running && !self.active_ptc_checkpoints.is_empty() {
            return self.active_ptc_checkpoints.as_slice();
        }
        &[]
    }

    pub fn ingest_full_output(&mut self, output_ref: &str, resp: ToolOutputResponse) {
        self.loading_refs.remove(output_ref);
        if let Some(cid) = resp.call_id.as_deref().filter(|s| !s.is_empty()) {
            self.loading_refs.remove(cid);
            self.full_outputs.insert(cid.to_string(), resp.clone());
        }
        self.full_outputs.insert(output_ref.to_string(), resp);
    }

    pub fn mark_load_failed(&mut self, output_ref: &str) {
        self.loading_refs.remove(output_ref);
    }
}

/// Honest folding / preview badge classification for a tool call row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FoldingBadge {
    Pinned,
    ContextFolded { label: String },
    ExpandFull { label: String },
}

/// 从工具摘要/输出文本中识别 HuanQi v3.0 无损指针标签（[TOOL_REF ...] / [STEP_MASK ...] / v4log:...#seq=N）。
fn extract_lossless_pointer_badge(text: Option<&str>) -> Option<String> {
    let raw = text?.trim();
    if raw.is_empty() {
        return None;
    }
    let has_marker = raw.contains("[TOOL_REF")
        || raw.contains("[STEP_MASK")
        || raw.contains("[TOOL_SUPERSEDED")
        || raw.contains("v4log:");
    if !has_marker {
        return None;
    }
    if let Some(pos) = raw.find("#seq=") {
        let rest = raw.get(pos + 5..).unwrap_or("");
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return Some(format!("上下文已折叠 #seq={digits}"));
        }
    }
    Some("上下文已折叠".to_string())
}

/// Resolves honest badges from separate `context_folded`, `pinned`, and `preview_truncated` signals.
/// - Pinned items show `已钉住` with a crisp vector pin icon (zero emoji to satisfy the desktop tofu gate).
/// - Only genuinely context-folded items show `上下文已折叠`.
/// - Un-folded truncated previews (including `tool_log_read`) show `展开全文` instead of `已折叠`.
pub fn resolve_tool_folding_badges(
    tool_name: &str,
    result_summary: Option<&str>,
    context_folded: Option<bool>,
    pinned: bool,
    preview_truncated: bool,
    legacy_truncated: bool,
    full_length: Option<usize>,
) -> Vec<FoldingBadge> {
    let mut badges = Vec::new();
    if pinned {
        badges.push(FoldingBadge::Pinned);
    }

    let pointer_label = if tool_name == "tool_log_read" {
        None
    } else {
        extract_lossless_pointer_badge(result_summary)
    };

    let is_folded = match context_folded {
        Some(true) => true,
        Some(false) => false,
        None => pointer_label.is_some(),
    };

    if is_folded {
        let label = pointer_label.unwrap_or_else(|| {
            full_length
                .map(|fl| format!("上下文已折叠 {:.1}KB", fl as f64 / 1024.0))
                .unwrap_or_else(|| "上下文已折叠".to_string())
        });
        badges.push(FoldingBadge::ContextFolded { label });
    } else if preview_truncated || legacy_truncated {
        let label = full_length
            .map(|fl| format!("展开全文 {:.1}KB", fl as f64 / 1024.0))
            .unwrap_or_else(|| "展开全文".to_string());
        badges.push(FoldingBadge::ExpandFull { label });
    }

    badges
}

/// 渲染单个聚合工具调用折叠条及展开详情。
pub fn render_tool_group_card(
    ui: &mut Ui,
    api: &ApiHub,
    session_id: Option<&str>,
    span: &ToolGroupSpan,
    messages: &mut [ChatEntry],
    group_state: &mut ToolGroupUiState,
    elapsed: f32,
) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let is_open = group_state.expanded_groups.contains(&span.start);
    let open_t = crate::ui_motion::animate_bool(
        ui.ctx(),
        Id::new("tool_group_open").with(span.start),
        is_open,
        0.16,
    );

    // 01 玄曜标志性左侧信号橙 / 翡翠青，全面跟随当前 ThemePalette
    let accent = if span.err_count > 0 {
        tp.semantic_err
    } else if cur_theme == ThemeId::ObsidianPrism {
        tp.accent_warm
    } else if span.running_count > 0 {
        tp.semantic_warn
    } else {
        tp.semantic_ok
    };

    let bg = palette::mix_color(
        tp.surface_1,
        accent,
        if tp.is_light { 0.03 } else { 0.055 },
        if tp.is_light { 228 } else { 212 },
    );

    let bg_slot = ui.painter().add(Shape::Noop);
    let inner_margin = if is_editorial {
        Margin::symmetric(6, 6)
    } else {
        Margin {
            left: 15,
            right: 11,
            top: 7,
            bottom: 7,
        }
    };
    let card_inner = Frame::NONE.inner_margin(inner_margin).show(ui, |ui| {
        // 折叠摘要头行
        let hdr_w = ui.available_width().max(180.0);
        let (hdr_rect, hdr_resp) = ui.allocate_exact_size(vec2(hdr_w, 24.0), Sense::click());
        if hdr_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if hdr_resp.clicked() {
            if is_open {
                group_state.expanded_groups.remove(&span.start);
            } else {
                group_state.expanded_groups.insert(span.start);
            }
        }

        paint_chevron_rotated(
            ui.painter(),
            pos2(hdr_rect.left() + 8.0, hdr_rect.center().y),
            11.0,
            open_t,
            accent,
        );

        // 状态脉冲点
        let dot_c = pos2(hdr_rect.left() + 23.0, hdr_rect.center().y);
        if span.running_count > 0 {
            let pulse = 0.5 + 0.5 * (elapsed * 4.5).sin();
            ui.painter()
                .circle_filled(dot_c, 5.2 + pulse * 1.8, palette::with_alpha(accent, 75));
        }
        ui.painter().circle_filled(dot_c, 3.1, accent);

        let dur_str = if span.total_duration_ms >= 1000 {
            format!("{:.1}s", span.total_duration_ms as f64 / 1000.0)
        } else if span.total_duration_ms > 0 {
            format!("{}ms", span.total_duration_ms)
        } else if span.running_count > 0 {
            "执行中".to_string()
        } else {
            "已完成".to_string()
        };
        let summary = if span.running_count > 0 {
            format!(
                "正在执行工具 · {} 次调用 (进行中 {})",
                span.total_count, span.running_count
            )
        } else if span.err_count > 0 {
            format!(
                "执行耗时 {dur_str} · {} 次工具调用 ({} 异常)",
                span.total_count, span.err_count
            )
        } else {
            format!("执行耗时 {dur_str} · {} 次工具调用", span.total_count)
        };

        // 统计该工具组关联的 PTC 检查点进度（折叠态亦可见一步一回头进展）
        let mut ptc_cp_total = 0usize;
        let mut ptc_last_label: Option<String> = None;
        for idx in span.start..span.end {
            if let Some(ChatEntry::ToolCall {
                call_id, name, ok, ..
            }) = messages.get(idx)
            {
                let is_ptc = name == "soul_ptc_exec";
                let cps =
                    group_state.checkpoints_for_call(call_id.as_deref(), is_ptc, ok.is_none());
                if !cps.is_empty() {
                    ptc_cp_total += cps.len();
                    if let Some(last) = cps.last() {
                        ptc_last_label = Some(format!("#{} {}", last.index, last.label));
                    }
                }
            }
        }
        let summary_line = if ptc_cp_total > 0 {
            if let Some(lbl) = ptc_last_label.as_deref() {
                let clip_lbl: String = lbl.chars().take(24).collect();
                format!("{summary} · PTC {ptc_cp_total} 步 ({clip_lbl})")
            } else {
                format!("{summary} · PTC {ptc_cp_total} 步")
            }
        } else {
            summary
        };

        ui.painter().text(
            pos2(hdr_rect.left() + 34.0, hdr_rect.center().y),
            Align2::LEFT_CENTER,
            summary_line,
            if cur_theme == ThemeId::ObsidianPrism {
                FontId::monospace(type_scale::CAPTION - 0.5)
            } else {
                FontId::proportional(type_scale::CAPTION)
            },
            tp.text_primary,
        );

        if !span.primary_names.is_empty() {
            let preview = span.primary_names.join(", ");
            let clip: String = preview.chars().take(34).collect();
            ui.painter().text(
                pos2(hdr_rect.right() - 4.0, hdr_rect.center().y),
                Align2::RIGHT_CENTER,
                clip,
                FontId::monospace(type_scale::MICRO),
                tp.text_muted,
            );
        }

        if open_t <= 0.03 {
            return;
        }

        ui.add_space(6.0);
        for idx in span.start..span.end {
            let Some(ChatEntry::ToolCall {
                call_id,
                name,
                args_summary,
                result_summary,
                ok,
                parallel,
                expanded,
            }) = messages.get_mut(idx)
            else {
                continue;
            };

            let row_col = match ok {
                Some(true) => tp.semantic_ok,
                Some(false) => tp.semantic_err,
                None => tp.semantic_warn,
            };
            let cid_opt = call_id.clone();
            let dur_ms = cid_opt
                .as_deref()
                .and_then(|c| group_state.durations_by_call.get(c).copied());
            let is_trunc = cid_opt
                .as_deref()
                .is_some_and(|c| group_state.truncated_calls.contains(c));
            let full_len = cid_opt
                .as_deref()
                .and_then(|c| group_state.full_lengths.get(c).copied());
            let lookup_key = cid_opt
                .as_deref()
                .and_then(|c| group_state.output_refs.get(c).cloned())
                .or_else(|| cid_opt.clone());
            let cached_full = cid_opt
                .as_deref()
                .and_then(|c| group_state.full_outputs.get(c))
                .or_else(|| {
                    lookup_key
                        .as_deref()
                        .and_then(|k| group_state.full_outputs.get(k))
                })
                .cloned();
            let is_loading = lookup_key
                .as_deref()
                .is_some_and(|k| group_state.loading_refs.contains(k));
            let context_folded = group_state.context_folded_state(cid_opt.as_deref());
            let is_pinned = cid_opt
                .as_deref()
                .is_some_and(|c| group_state.pinned_calls.contains(c));
            let is_preview_trunc = cid_opt
                .as_deref()
                .is_some_and(|c| group_state.preview_truncated_calls.contains(c));
            let folding_badges = resolve_tool_folding_badges(
                name.as_str(),
                result_summary.as_deref(),
                context_folded,
                is_pinned,
                is_preview_trunc,
                is_trunc,
                full_len,
            );
            let is_context_folded = folding_badges
                .iter()
                .any(|b| matches!(b, FoldingBadge::ContextFolded { .. }));
            let has_expand_full = folding_badges
                .iter()
                .any(|b| matches!(b, FoldingBadge::ExpandFull { .. }));
            let is_ptc_tool = name == "soul_ptc_exec";
            let ptc_cps: Vec<PtcCheckpointItem> = group_state
                .checkpoints_for_call(cid_opt.as_deref(), is_ptc_tool, ok.is_none())
                .to_vec();
            let ptc_desc = cid_opt
                .as_deref()
                .and_then(|c| group_state.ptc_description_by_call.get(c).cloned())
                .or_else(|| {
                    if is_ptc_tool && ok.is_none() {
                        group_state.active_ptc_description.clone()
                    } else {
                        None
                    }
                });

            let row_slot = ui.painter().add(Shape::Noop);
            let row_inner = Frame::NONE
                .inner_margin(Margin {
                    left: 12,
                    right: 9,
                    top: 6,
                    bottom: 6,
                })
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (dr, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                        ui.painter().circle_filled(dr.center(), 2.8, row_col);
                        ui.label(bold_text(
                            name.as_str(),
                            type_scale::CAPTION,
                            tp.text_primary,
                        ));
                        if *parallel {
                            semantic_badge(ui, &tp, "并行", tp.accent_highlight);
                        }
                        if !ptc_cps.is_empty() {
                            semantic_badge(
                                ui,
                                &tp,
                                &format!("PTC {} 步", ptc_cps.len()),
                                tp.accent_primary,
                            );
                        }
                        if let Some(ms) = dur_ms {
                            ui.label(mono_meta(
                                format!("{ms}ms"),
                                type_scale::MICRO,
                                tp.text_muted,
                            ));
                        }
                        let st_txt = match ok {
                            Some(true) => "成功",
                            Some(false) => "异常",
                            None => "运行中",
                        };
                        semantic_badge(ui, &tp, st_txt, row_col);
                        for badge in &folding_badges {
                            match badge {
                                FoldingBadge::Pinned => {
                                    // Crisp vector pin glyph + text badge (no emoji — avoids tofu squares in Noto Sans SC).
                                    let (pin_rect, _) =
                                        ui.allocate_exact_size(vec2(10.0, 12.0), Sense::hover());
                                    let p = ui.painter();
                                    let c = pin_rect.center();
                                    p.circle_filled(
                                        pos2(c.x, c.y - 2.5),
                                        2.6,
                                        tp.accent_highlight,
                                    );
                                    p.line_segment(
                                        [pos2(c.x, c.y + 0.1), pos2(c.x, c.y + 4.2)],
                                        Stroke::new(1.3_f32, tp.accent_highlight),
                                    );
                                    semantic_badge(ui, &tp, "已钉住", tp.accent_highlight);
                                }
                                FoldingBadge::ContextFolded { label } => {
                                    semantic_badge(ui, &tp, label, tp.accent_secondary);
                                }
                                FoldingBadge::ExpandFull { label } => {
                                    semantic_badge(ui, &tp, label, tp.semantic_warn);
                                }
                            }
                        }

                        ui.scope(|ui| {
                            let toggle_lbl = if *expanded {
                                "收起详情"
                            } else {
                                "查看详情"
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(toggle_lbl)
                                            .size(type_scale::MICRO)
                                            .color(tp.accent_secondary),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .frame(false),
                                )
                                .clicked()
                            {
                                *expanded = !*expanded;
                            }

                            // 按需拉取完整输出按钮（优先使用 callId / outputRef，无损指针态显示「无损回页」）
                            if let (Some(sid), Some(oref)) = (session_id, lookup_key.clone()) {
                                if cached_full.is_none()
                                    && (is_context_folded || has_expand_full || result_summary.is_some())
                                {
                                    let lbl = if is_loading {
                                        "回页中..."
                                    } else if is_context_folded {
                                        "无损回页"
                                    } else if has_expand_full {
                                        "展开全文"
                                    } else {
                                        "完整输出"
                                    };
                                    let resp = ui.add(
                                        egui::Button::new(
                                            RichText::new(lbl)
                                                .size(type_scale::MICRO)
                                                .color(tp.accent_primary),
                                        )
                                        .fill(palette::mix_color(
                                            tp.surface_3,
                                            tp.accent_primary,
                                            0.10,
                                            220,
                                        ))
                                        .corner_radius(
                                            CornerRadius::same(if tp.use_chamfer { 2 } else { 5 }),
                                        ),
                                    );
                                    if resp.clicked() && !is_loading {
                                        group_state.loading_refs.insert(oref.clone());
                                        *expanded = true;
                                        api.get_tool_output(sid.to_string(), oref);
                                    }
                                }
                            }
                        });
                    });

                    // PTC 检查点实时进展清单（有检查点即直接展示每一步进展）
                    if !ptc_cps.is_empty() {
                        ui.add_space(5.0);
                        Frame::NONE
                            .fill(palette::mix_color(
                                tp.surface_3,
                                tp.accent_primary,
                                if tp.is_light { 0.05 } else { 0.09 },
                                218,
                            ))
                            .stroke(Stroke::new(
                                1.0_f32,
                                palette::with_alpha(tp.accent_primary, 110),
                            ))
                            .corner_radius(CornerRadius::same(if tp.use_chamfer { 2 } else { 6 }))
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                                    ui.label(bold_text(
                                        "PTC 阶段进度",
                                        type_scale::MICRO,
                                        tp.accent_primary,
                                    ));
                                    if let Some(desc) =
                                        ptc_desc.as_deref().filter(|s| !s.trim().is_empty())
                                    {
                                        let clip: String = desc.chars().take(44).collect();
                                        ui.label(mono_meta(clip, type_scale::MICRO, tp.text_muted));
                                    }
                                });
                                ui.add_space(3.0);
                                for cp in &ptc_cps {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(5.0, 2.0);
                                        ui.label(mono_meta(
                                            format!("#{}", cp.index),
                                            type_scale::MICRO,
                                            tp.accent_highlight,
                                        ));
                                        ui.label(bold_text(
                                            cp.label.as_str(),
                                            type_scale::MICRO,
                                            tp.text_primary,
                                        ));
                                        if !cp.data_summary.is_empty() {
                                            let clip: String =
                                                cp.data_summary.chars().take(96).collect();
                                            ui.label(mono_meta(
                                                clip,
                                                type_scale::MICRO,
                                                tp.text_secondary,
                                            ));
                                        }
                                        if cp.truncated {
                                            semantic_badge(ui, &tp, "已截断", tp.semantic_warn);
                                        }
                                    });
                                }
                            });
                    }

                    if *expanded {
                        if !args_summary.trim().is_empty() {
                            ui.add_space(4.0);
                            ui.label(mono_meta(
                                format!("入参: {args_summary}"),
                                type_scale::MICRO,
                                tp.text_secondary,
                            ));
                        }
                        if let Some(full) = cached_full {
                            let body = if !full.content.is_empty() {
                                full.content.as_str()
                            } else {
                                full.error.as_deref().unwrap_or("(无输出内容)")
                            };
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(bold_text(
                                    format!(
                                        "完整工具输出 ({} 字符)",
                                        full.full_length.unwrap_or_else(|| body.chars().count())
                                    ),
                                    type_scale::MICRO,
                                    tp.semantic_ok,
                                ));
                                if crate::ui_kit::micro_pill_button(
                                    ui,
                                    "复制输出",
                                    tp.accent_secondary,
                                    false,
                                )
                                .clicked()
                                {
                                    ui.ctx().copy_text(body.to_string());
                                }
                            });
                            ScrollArea::vertical()
                                .id_salt(format!("tool_full_out_{idx}"))
                                .max_height(220.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.label(mono_meta(body, type_scale::MICRO, tp.text_primary));
                                });
                        } else if let Some(res) = result_summary.as_deref() {
                            if !res.trim().is_empty() {
                                ui.add_space(4.0);
                                ui.label(mono_meta(
                                    format!("摘要: {res}"),
                                    type_scale::MICRO,
                                    tp.text_secondary,
                                ));
                            }
                        }
                    }
                });
            let mut row_st = SdfSurfaceStyle::from_theme(
                &tp,
                Some(if tp.use_chamfer {
                    0.0
                } else if is_editorial {
                    4.0
                } else {
                    7.0
                }),
                Some(palette::with_alpha(
                    tp.surface_2,
                    if tp.is_light { 224 } else { 188 },
                )),
                Some(row_col),
                Some(row_col),
                false,
                None,
            );
            row_st.left_bar_width = 2.5;
            row_st.shadow_blur = 0.0;
            row_st.shadow_color = Color32::TRANSPARENT;
            row_st.blur_layer = BlurSourceLayer::None;
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                row_slot,
                row_inner.response.rect,
                &row_st,
            );
            ui.add_space(4.0);
        }
    });

    let card_rect = card_inner.response.rect;
    if is_editorial && !is_open {
        // 03 天青 / 08 白昼温室折叠态：无厚重卡片，以极简 0.65px 上下乌丝横线呈现杂志风研究行
        let line_stroke = Stroke::new(0.65_f32, palette::with_alpha(tp.hairline, 185));
        ui.painter().set(
            bg_slot,
            Shape::Vec(vec![
                Shape::line_segment([card_rect.left_top(), card_rect.right_top()], line_stroke),
                Shape::line_segment(
                    [card_rect.left_bottom(), card_rect.right_bottom()],
                    line_stroke,
                ),
            ]),
        );
    } else {
        let mut st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.use_chamfer {
                0.0
            } else if is_editorial {
                4.0
            } else {
                10.0
            }),
            Some(bg),
            Some(accent),
            Some(accent),
            is_open || span.running_count > 0,
            ui.ctx().input(|i| i.pointer.hover_pos()),
        );
        st.left_bar_width = 3.0;
        if !is_editorial && tp.glass_refraction > 0.005 {
            st = st.with_inner_l1_glass(&tp, 0.70);
        }
        soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, card_rect, &st);
    }
}

/// 渲染中栏内联 `ask_user` 拍板审批卡（不遮挡视线、可直接选推荐选项或输入回复）。
pub fn render_inline_ask_user_cards(
    ui: &mut Ui,
    api: &ApiHub,
    open_questions: &[QuestionItem],
    drafts: &mut BTreeMap<String, String>,
    answering_id: &mut Option<String>,
    elapsed: f32,
) {
    if open_questions.is_empty() {
        return;
    }
    let tp = active_palette();

    for q in open_questions {
        let is_busy = answering_id.as_deref() == Some(q.id.as_str());
        let ask_slot = ui.painter().add(Shape::Noop);
        let ask_inner = Frame::NONE
            .inner_margin(Margin {
                left: 16,
                right: 12,
                top: 11,
                bottom: 11,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ir.center(),
                        14.0,
                        IconKind::DualCoreShield,
                        tp.semantic_warn,
                        elapsed,
                    );
                    ui.label(bold_text(
                        "待你拍板 ask_user",
                        type_scale::CAPTION,
                        tp.semantic_warn,
                    ));
                    if !q.detail.trim().is_empty() {
                        ui.label(mono_meta(
                            q.detail.trim().chars().take(48).collect::<String>(),
                            type_scale::MICRO,
                            tp.text_muted,
                        ));
                    }
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new(&q.question)
                        .size(type_scale::BODY)
                        .color(tp.text_primary),
                );

                // 快捷推荐选项
                if !q.options.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        for opt in &q.options {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Check),
                                opt,
                                tp.accent_primary,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !is_busy
                            {
                                *answering_id = Some(q.id.clone());
                                api.answer_question(q.id.clone(), opt.clone());
                            }
                        }
                    });
                }

                ui.add_space(6.0);
                let draft = drafts.entry(q.id.clone()).or_default();
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 96.0).max(140.0);
                    ui.add_sized(
                        vec2(w, 28.0),
                        TextEdit::singleline(draft).hint_text("输入自定义拍板指示..."),
                    );
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        if is_busy {
                            "提交中..."
                        } else {
                            "提交拍板"
                        },
                        tp.semantic_warn,
                        true,
                        elapsed,
                    )
                    .clicked()
                        && !is_busy
                        && !draft.trim().is_empty()
                    {
                        *answering_id = Some(q.id.clone());
                        api.answer_question(q.id.clone(), draft.trim().to_string());
                    }
                });
            });
        let ask_st = SdfSurfaceStyle::from_theme(
            &tp,
            None,
            Some(palette::mix_color(
                tp.surface_1,
                tp.semantic_warn,
                if tp.is_light { 0.06 } else { 0.11 },
                238,
            )),
            Some(tp.semantic_warn),
            Some(tp.semantic_warn),
            true,
            None,
        );
        soul_gfx::paint_sdf_surface_into_slot(
            ui.painter(),
            ask_slot,
            ask_inner.response.rect,
            &ask_st,
        );
        ui.add_space(6.0);
    }
}

/// 流式执行 `soul_ptc_exec` 期间渲染轻量实时 PTC 检查点进度条（回合结束后自动收纳进工具卡片）。
pub fn render_active_ptc_progress_strip(
    ui: &mut Ui,
    group_state: &ToolGroupUiState,
    streaming: bool,
    elapsed: f32,
) {
    if !streaming || group_state.active_ptc_checkpoints.is_empty() {
        return;
    }
    let tp = active_palette();
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 14,
            right: 10,
            top: 7,
            bottom: 7,
        })
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
                let (dr, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                let pulse = 0.5 + 0.5 * (elapsed * 4.2).sin();
                ui.painter().circle_filled(
                    dr.center(),
                    4.5 + pulse * 1.4,
                    palette::with_alpha(tp.accent_primary, 75),
                );
                ui.painter()
                    .circle_filled(dr.center(), 2.8, tp.accent_primary);
                ui.label(bold_text(
                    format!(
                        "PTC 实时检查点 ({} 步)",
                        group_state.active_ptc_checkpoints.len()
                    ),
                    type_scale::CAPTION,
                    tp.accent_primary,
                ));
                if let Some(desc) = group_state
                    .active_ptc_description
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    let clip: String = desc.chars().take(48).collect();
                    ui.label(mono_meta(clip, type_scale::MICRO, tp.text_secondary));
                }
            });
            ui.add_space(4.0);
            let total = group_state.active_ptc_checkpoints.len();
            let start = total.saturating_sub(5);
            for cp in group_state.active_ptc_checkpoints.get(start..).unwrap_or(&[]) {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                    ui.label(mono_meta(
                        format!("#{}", cp.index),
                        type_scale::MICRO,
                        tp.accent_highlight,
                    ));
                    ui.label(bold_text(
                        cp.label.as_str(),
                        type_scale::MICRO,
                        tp.text_primary,
                    ));
                    if !cp.data_summary.is_empty() {
                        let clip: String = cp.data_summary.chars().take(90).collect();
                        ui.label(mono_meta(clip, type_scale::MICRO, tp.text_secondary));
                    }
                    if cp.truncated {
                        semantic_badge(ui, &tp, "已截断", tp.semantic_warn);
                    }
                });
            }
        });
    let mut st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.use_chamfer { 0.0 } else { 9.0 }),
        Some(palette::mix_color(
            tp.surface_1,
            tp.accent_primary,
            if tp.is_light { 0.04 } else { 0.08 },
            224,
        )),
        Some(tp.accent_primary),
        Some(tp.accent_primary),
        true,
        None,
    );
    st.left_bar_width = 3.0;
    soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_consecutive_tool_calls_aggregated_into_single_group() {
        let msgs = vec![
            ChatEntry::User {
                text: "帮我查一下体征".to_string(),
                time: None,
                is_steer: false,
                images: vec![],
            },
            ChatEntry::ToolCall {
                call_id: Some("c1".to_string()),
                name: "soul_health".to_string(),
                args_summary: "{}".to_string(),
                result_summary: Some("ok".to_string()),
                ok: Some(true),
                parallel: true,
                expanded: false,
            },
            ChatEntry::ToolCall {
                call_id: Some("c2".to_string()),
                name: "soul_echo_search".to_string(),
                args_summary: "{\"q\":\"v22\"}".to_string(),
                result_summary: Some("3 hits".to_string()),
                ok: Some(true),
                parallel: true,
                expanded: false,
            },
            ChatEntry::ToolCall {
                call_id: Some("c3".to_string()),
                name: "read_file".to_string(),
                args_summary: "a.rs".to_string(),
                result_summary: Some("err".to_string()),
                ok: Some(false),
                parallel: false,
                expanded: false,
            },
            ChatEntry::Assistant {
                text: "检查完毕".to_string(),
                reasoning: String::new(),
                reasoning_open: false,
                streaming: false,
                time: None,
            },
        ];
        let mut durs = HashMap::new();
        durs.insert("c1".to_string(), 120);
        durs.insert("c2".to_string(), 380);
        durs.insert("c3".to_string(), 90);

        let segs = group_message_flow(&msgs, &durs);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0], FlowRenderSegment::Single(0));
        assert_eq!(segs[2], FlowRenderSegment::Single(4));
        match &segs[1] {
            FlowRenderSegment::ToolGroup(g) => {
                assert_eq!(g.start, 1);
                assert_eq!(g.end, 4);
                assert_eq!(g.total_count, 3);
                assert_eq!(g.ok_count, 2);
                assert_eq!(g.err_count, 1);
                assert_eq!(g.running_count, 0);
                assert_eq!(g.total_duration_ms, 590);
                assert_eq!(g.primary_names.len(), 3);
            }
            other => panic!("expected ToolGroup, got {other:?}"),
        }
    }

    #[test]
    fn test_honest_folding_badges_separate_folded_pinned_and_truncated_preview() {
        // 1. tool_log_read truncated preview must show 展开全文, never 已折叠
        let read_badges = resolve_tool_folding_badges(
            "tool_log_read",
            Some("[TOOL_REF call=1] partial slice"),
            None,
            false,
            true,
            true,
            Some(8192),
        );
        assert_eq!(
            read_badges,
            vec![FoldingBadge::ExpandFull {
                label: "展开全文 8.0KB".to_string()
            }]
        );

        // 2. Explicitly unfolded truncated preview shows 展开全文
        let unfolded_badges = resolve_tool_folding_badges(
            "shell_exec",
            Some("[TOOL_REF call=2]"),
            Some(false),
            false,
            true,
            true,
            None,
        );
        assert_eq!(
            unfolded_badges,
            vec![FoldingBadge::ExpandFull {
                label: "展开全文".to_string()
            }]
        );

        // 3. Pinned + genuinely folded shows Pinned badge and 上下文已折叠
        let pinned_folded = resolve_tool_folding_badges(
            "shell_exec",
            Some("[TOOL_REF v4log:s1#seq=42]"),
            Some(true),
            true,
            false,
            false,
            Some(12288),
        );
        assert_eq!(
            pinned_folded,
            vec![
                FoldingBadge::Pinned,
                FoldingBadge::ContextFolded {
                    label: "上下文已折叠 #seq=42".to_string()
                }
            ]
        );

        // 4. Legacy truncated output without lossless pointer shows 展开全文, not 已折叠
        let legacy_trunc = resolve_tool_folding_badges(
            "read_file",
            Some("normal output truncated for UI"),
            None,
            false,
            false,
            true,
            Some(4096),
        );
        assert_eq!(
            legacy_trunc,
            vec![FoldingBadge::ExpandFull {
                label: "展开全文 4.0KB".to_string()
            }]
        );
    }
}
