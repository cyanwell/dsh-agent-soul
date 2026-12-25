//! `workspace/right_inspector.rs` —— 唯一可拖宽 (`360..620px`) 可收纳 (`Ctrl+\`) 多 Tab 右翼检查器。
//!
//! 消灭双右栏叠罗汉的核心承载容器，统一收纳 5 大高频副视图：
//! 1. **产物审阅 (Artifact)**：列表 + `GET /api/artifacts/:id` 详情 + 行内批注表单 + `Proceed / Comment / Reject` 门禁回注会话；
//! 2. **Code Diff**：红绿双栏 / 统一视图 Diff 解析与行级对比；
//! 3. **画廊媒体 (Media)**：消息内嵌图 + 待发图 + Artifact 图像，**单击即开** + 滚轮缩放 (`0.25x..5.0x`) + 拖拽平移 + 复制路径 + **A/B 卷帘对比滑块**；
//! 4. **灵境舞台 (SoulRig)**：宽舞台实时 3D/Live2D 渲染（**彻底修正 PiP 点击热区偏移**：统一基于 `draw_rect = stage_rect.shrink(3.0)` 计算 `(nx, ny)`）+ 声波光环 + 一键 TTS 朗读 + 快捷编舞动作；
//! 5. **引擎遥测 (Telemetry)**：优雅融合原 Powertools 128 粒子状态球/任务进度/子智能体/当前额度 + 99% 前缀缓存环 + 星枢 6 槽位 + 子任务树 + 实时工具轨迹。

use crate::api::ApiHub;
use crate::chat_panel::{ChatCompanionContext, ChatPanelState, ToolTraceEntry};
use crate::live2d::Live2DAction;
use crate::models::{
    ArtifactItem, CacheTelemetrySnapshot, CodingCockpitSnapshot, CodingHookTestResponse,
    ContextVitalsResponse, HarnessSubtaskItem, SessionEngineSnapshot, SixSlotBreakdown,
};
use crate::powertools::PowertoolsNav;
use crate::soul_gfx::{self, SdfSurfaceStyle};
use crate::stage::{compute_grounded_contain_rect, BottomFeather, StageAffectiveInput};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_assets::{compute_cover_uv, paint_rounded_image};
use crate::ui_kit::{
    action_pill_button, bold_text, interactive_chip, micro_pill_button, mono_meta,
    paint_fading_hairline, paint_metric_ring, paint_themed_control_surface, semantic_badge,
    ControlRole, IconKind,
};
use super::project_index::{DraftVersion, GroupStatus, RegionAnnotation};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit,
    TextureId, Ui, Vec2,
};
use serde_json::json;
use std::collections::HashMap;

fn render_decision_badge(ui: &mut Ui, text: &str, color: Color32) {
    Frame::NONE
        .fill(palette::with_alpha(color, 36))
        .stroke(Stroke::new(0.6_f32, color))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(type_scale::MICRO).color(color));
        });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    DraftReview,
    Artifact,
    Diff,
    Media,
    SoulRig,
    Telemetry,
    Runs,
}

impl InspectorTab {
    #[allow(dead_code)]
    pub const ALL: [Self; 7] = [
        Self::DraftReview,
        Self::SoulRig,
        Self::Artifact,
        Self::Diff,
        Self::Media,
        Self::Telemetry,
        Self::Runs,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::DraftReview => "三稿",
            Self::SoulRig => "灵境",
            Self::Artifact => "产物",
            Self::Diff => "Diff",
            Self::Media => "媒体",
            Self::Telemetry => "遥测",
            Self::Runs => "工程",
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::DraftReview => tp.accent_primary,
            Self::SoulRig => tp.accent_primary,
            Self::Artifact => tp.accent_highlight,
            Self::Diff => tp.semantic_ok,
            Self::Media => tp.accent_secondary,
            Self::Telemetry => tp.accent_warm,
            Self::Runs => tp.semantic_info,
        }
    }
}

/// 三稿评选子视图模式：初筛（甲/乙/丙固定三列等权并排） vs 细看（固定基准对照）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DraftReviewMode {
    #[default]
    Triage,
    Compare,
}

/// 覆写前确认草稿上下文（列出受影响文件，允许另存新版或取消且不丢草稿）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverwriteConfirmDraft {
    pub project_id: String,
    pub round_id: String,
    pub group_id: String,
    pub group_label: String,
    pub source_version: u32,
    pub affected_path: String,
    pub instruction: String,
}

/// 右翼三稿评选动作回传队列，由 `workspace/mod.rs` 统一落盘与调度。
#[derive(Debug, Clone)]
pub enum DraftReviewAction {
    SelectDraft {
        project_id: String,
        round_id: String,
        group_id: String,
        version: u32,
    },
    AddAnnotation {
        project_id: String,
        round_id: String,
        group_id: String,
        version: u32,
        rect_norm: [f32; 4],
        note: String,
    },
    RemoveAnnotation {
        project_id: String,
        round_id: String,
        group_id: String,
        version: u32,
        annotation_id: String,
    },
    ContinueFromDraft {
        project_id: String,
        round_id: String,
        group_id: String,
        source_version: u32,
        instruction: String,
    },
    RetryGroup {
        project_id: String,
        round_id: String,
        group_id: String,
    },
    AttachGalleryToGroup {
        project_id: String,
        round_id: String,
        group_id: String,
        gallery_idx: usize,
    },
    ExitReview,
    ReturnToChatMessage,
}

/// 仅当两张图尺寸完全一致且非零时允许启用 A/B 卷帘对比。
pub fn dimensions_allow_ab_curtain(
    size_a: Option<[usize; 2]>,
    size_b: Option<[usize; 2]>,
) -> bool {
    match (size_a, size_b) {
        (Some([wa, ha]), Some([wb, hb])) => wa > 0 && ha > 0 && wa == wb && ha == hb,
        _ => false,
    }
}

/// 按原比例完整适配容器（零裁切），叠加缩放与平移。
pub fn compute_fit_contain_rect(
    bounds: Rect,
    img_size: [usize; 2],
    zoom: f32,
    pan: Vec2,
) -> Rect {
    let iw = img_size[0].max(1) as f32;
    let ih = img_size[1].max(1) as f32;
    let fit = ((bounds.width() - 8.0).max(16.0) / iw)
        .min((bounds.height() - 8.0).max(16.0) / ih)
        .max(0.02);
    let z = zoom.clamp(0.5, 4.0);
    let draw_sz = vec2(iw * fit * z, ih * fit * z);
    Rect::from_center_size(bounds.center() + pan, draw_sz)
}

/// 将画布拖拽起终点转换为严格夹紧在 `[0.0, 1.0]` 且有序的归一化矩形 `[x0, y0, x1, y1]`。
pub fn pointer_to_normalized_rect(
    draw_rect: Rect,
    start_norm: [f32; 2],
    cur_pos: Pos2,
) -> [f32; 4] {
    let dw = draw_rect.width().max(1.0);
    let dh = draw_rect.height().max(1.0);
    let end_x = ((cur_pos.x - draw_rect.left()) / dw).clamp(0.0, 1.0);
    let end_y = ((cur_pos.y - draw_rect.top()) / dh).clamp(0.0, 1.0);
    RegionAnnotation::normalized_rect([start_norm[0], start_norm[1], end_x, end_y])
}

/// 键盘左右键循环切换甲/乙/丙组索引。
pub fn cycle_group_index(current: usize, delta: isize, total: usize) -> usize {
    if total == 0 {
        return 0;
    }
    ((current as isize + delta).rem_euclid(total as isize)) as usize
}

/// 画廊媒体视图条目（统一承载消息图、待发图与产物图）。
#[derive(Clone)]
pub struct MediaGalleryItem {
    pub id: String,
    pub label: String,
    pub source_desc: String,
    pub tex_id: TextureId,
    pub size: [usize; 2],
    pub copy_hint: String,
}

/// 待提交的 Artifact 行内批注草稿。
#[derive(Debug, Clone)]
pub struct PendingInlineComment {
    pub line: u32,
    pub quote: String,
    pub text: String,
}

/// 右翼 Inspector 完整状态块。
#[derive(Debug, Clone)]
pub struct RightInspectorState {
    pub open: bool,
    pub width: f32,
    pub active_tab: InspectorTab,
    pub checkpoints: Option<crate::models::SessionCheckpoints>,
    pub checkpoint_diff: Option<crate::models::CheckpointDiff>,
    pub selected_checkpoint_id: Option<String>,
    pub rewind_confirm_id: Option<String>,

    // Artifact 审阅器
    pub artifacts: Vec<ArtifactItem>,
    pub artifacts_loading: bool,
    pub selected_artifact_id: Option<String>,
    pub active_artifact: Option<ArtifactItem>,
    pub artifact_loading_detail: bool,
    pub artifact_review_busy: bool,
    pub comment_line_input: String,
    pub comment_quote_input: String,
    pub comment_text_input: String,
    pub pending_comments: Vec<PendingInlineComment>,

    // Code Diff 视图
    pub diff_side_by_side: bool,
    pub diff_custom_text: String,

    // Media 画廊与 A/B 卷帘对比
    pub media_selected_idx: usize,
    pub media_zoom: f32,
    pub media_pan: Vec2,
    pub media_ab_compare: bool,
    pub media_ab_other_idx: usize,
    pub media_ab_split: f32,

    // 三稿等权并排初筛 + 固定基准细看 + 画布圈选批注
    pub review_mode: DraftReviewMode,
    pub review_project_id: Option<String>,
    pub review_round_id: Option<String>,
    pub review_selected_group_id: Option<String>,
    pub review_selected_version: Option<u32>,
    pub review_pinned_group_id: Option<String>,
    pub review_pinned_version: Option<u32>,
    pub review_compare_group_id: Option<String>,
    pub review_zoom_left: f32,
    pub review_zoom_right: f32,
    pub review_pan_left: Vec2,
    pub review_pan_right: Vec2,
    pub review_linked_zoom: bool,
    pub review_curtain_enabled: bool,
    pub review_curtain_split: f32,
    pub review_annotate_tool: bool,
    pub review_drag_start_norm: Option<[f32; 2]>,
    pub review_pending_rect_norm: Option<[f32; 4]>,
    pub review_annotation_note: String,
    pub review_continue_note: String,
    pub review_overwrite_confirm: Option<OverwriteConfirmDraft>,
    pub review_stale_confirm_old: bool,
    pub pending_review_actions: Vec<DraftReviewAction>,

    // Harness v4 工程驾驶舱 (Runs / Worktrees / Review / Hooks)
    pub coding_loaded: bool,
    pub coding_loading: bool,
    pub coding_needs_refresh: bool,
    pub coding_cockpit: Option<CodingCockpitSnapshot>,
    pub coding_error: Option<String>,
    pub coding_action_busy: Option<String>,
    pub coding_hook_results: HashMap<String, CodingHookTestResponse>,

    // v4.5.2 只读寄生透镜摘要观测缓存（严格 grantsPermission: false）
    pub v452_echo_pulse_status: Option<String>,
    pub v452_redacted_count: usize,
    pub v452_one_hop_active: usize,
    pub v452_one_hop_withdrawn: usize,
}

impl Default for RightInspectorState {
    fn default() -> Self {
        Self {
            open: false,
            width: 360.0,
            active_tab: InspectorTab::SoulRig,
            checkpoints: None,
            checkpoint_diff: None,
            selected_checkpoint_id: None,
            rewind_confirm_id: None,
            artifacts: Vec::new(),
            artifacts_loading: false,
            selected_artifact_id: None,
            active_artifact: None,
            artifact_loading_detail: false,
            artifact_review_busy: false,
            comment_line_input: String::new(),
            comment_quote_input: String::new(),
            comment_text_input: String::new(),
            pending_comments: Vec::new(),
            diff_side_by_side: true,
            diff_custom_text: String::new(),
            media_selected_idx: 0,
            media_zoom: 1.0,
            media_pan: Vec2::ZERO,
            media_ab_compare: false,
            media_ab_other_idx: 1,
            media_ab_split: 0.5,
            review_mode: DraftReviewMode::Triage,
            review_project_id: None,
            review_round_id: None,
            review_selected_group_id: None,
            review_selected_version: None,
            review_pinned_group_id: None,
            review_pinned_version: None,
            review_compare_group_id: None,
            review_zoom_left: 1.0,
            review_zoom_right: 1.0,
            review_pan_left: Vec2::ZERO,
            review_pan_right: Vec2::ZERO,
            review_linked_zoom: true,
            review_curtain_enabled: false,
            review_curtain_split: 0.5,
            review_annotate_tool: true,
            review_drag_start_norm: None,
            review_pending_rect_norm: None,
            review_annotation_note: String::new(),
            review_continue_note: String::new(),
            review_overwrite_confirm: None,
            review_stale_confirm_old: false,
            pending_review_actions: Vec::new(),
            coding_loaded: false,
            coding_loading: false,
            coding_needs_refresh: false,
            coding_cockpit: None,
            coding_error: None,
            coding_action_busy: None,
            coding_hook_results: HashMap::new(),
            v452_echo_pulse_status: None,
            v452_redacted_count: 0,
            v452_one_hop_active: 0,
            v452_one_hop_withdrawn: 0,
        }
    }
}

impl RightInspectorState {
    #[allow(dead_code)]
    pub fn sync_v452_snapshot(
        &mut self,
        echo_pulse_status: Option<String>,
        redacted_count: usize,
        one_hop_active: usize,
        one_hop_withdrawn: usize,
    ) {
        self.v452_echo_pulse_status = echo_pulse_status;
        self.v452_redacted_count = redacted_count;
        self.v452_one_hop_active = one_hop_active;
        self.v452_one_hop_withdrawn = one_hop_withdrawn;
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn open_media_index(&mut self, idx: usize) {
        self.open = true;
        self.active_tab = InspectorTab::Media;
        self.media_selected_idx = idx;
        self.media_zoom = 1.0;
        self.media_pan = Vec2::ZERO;
    }

    #[allow(dead_code)]
    pub fn open_artifact(&mut self, artifact_id: String, api: &ApiHub) {
        self.open = true;
        self.active_tab = InspectorTab::Artifact;
        self.selected_artifact_id = Some(artifact_id.clone());
        self.artifact_loading_detail = true;
        api.get_artifact(artifact_id);
    }

    pub fn open_soulrig(&mut self) {
        self.open = true;
        self.active_tab = InspectorTab::SoulRig;
    }

    pub fn open_draft_review(
        &mut self,
        project_id: Option<String>,
        round_id: Option<String>,
        group_id: Option<String>,
        version: Option<u32>,
    ) {
        self.open = true;
        self.active_tab = InspectorTab::DraftReview;
        self.review_mode = DraftReviewMode::Triage;
        if project_id.is_some() {
            self.review_project_id = project_id;
        }
        if round_id.is_some() {
            self.review_round_id = round_id;
        }
        if group_id.is_some() {
            self.review_selected_group_id = group_id;
        }
        if version.is_some() {
            self.review_selected_version = version;
        }
        self.review_stale_confirm_old = false;
        self.review_overwrite_confirm = None;
    }
}

/// 渲染唯一右翼 Inspector 抽屉正文。返回可选 Powertools 导航请求（如打开设置页）。
#[allow(clippy::too_many_arguments)]
pub fn render_right_inspector(
    ui: &mut Ui,
    api: &ApiHub,
    inspector: &mut RightInspectorState,
    chat_snapshot: &ChatPanelState,
    session_id: Option<&str>,
    latest_reply_text: Option<&str>,
    gallery: &[MediaGalleryItem],
    cache_snap: Option<&CacheTelemetrySnapshot>,
    six_slots: Option<&SixSlotBreakdown>,
    context_vitals: Option<&ContextVitalsResponse>,
    engine_snap: Option<&SessionEngineSnapshot>,
    tool_trace: &[ToolTraceEntry],
    mut companion: Option<&mut ChatCompanionContext<'_>>,
    elapsed: f32,
) -> (Option<PowertoolsNav>, Option<(String, bool)>, bool) {
    let tp = active_palette();
    let mut pt_nav = None;
    let mut toast_out: Option<(String, bool)> = None;
    let mut open_floating_req = false;

    // 1. 极简 1 行顶栏 5 Tab 切换器（`灵境 | 产物 | Diff | 媒体 | 遥测` + 收起）
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let tab_bar_bg = if inspector.active_tab == InspectorTab::SoulRig {
        match cur_theme {
            ThemeId::SpatialAstralStudy
            | ThemeId::AbyssalBiolume
            | ThemeId::AstrolabeLattice
            | ThemeId::GoldenDuskStudy
            | ThemeId::GeminiStarcat
            | ThemeId::HorizonVoid => palette::with_alpha(tp.bg_chrome, 120),
            ThemeId::ObsidianPrism
            | ThemeId::P3rReload
            | ThemeId::EndfieldIndustrial
            | ThemeId::IonTide
            | ThemeId::WeaveIndigoNight => palette::with_alpha(tp.surface_0, 215),
            ThemeId::NeoCeladonEditorial
            | ThemeId::SunlitConservatory
            | ThemeId::HorizonPorcelain
            | ThemeId::TideLetterR2
            | ThemeId::WeaveLinenDay => palette::with_alpha(tp.surface_0, 232),
        }
    } else {
        Color32::TRANSPARENT
    };

    let ion = crate::ion::active(&tp);
    const PRIMARY_TABS: [InspectorTab; 4] = [
        InspectorTab::DraftReview,
        InspectorTab::SoulRig,
        InspectorTab::Artifact,
        InspectorTab::Diff,
    ];
    const OVERFLOW_TABS: [InspectorTab; 3] = [
        InspectorTab::Media,
        InspectorTab::Telemetry,
        InspectorTab::Runs,
    ];
    let more_open_id = Id::new("inspector_more_tabs_open");
    let more_skip_id = Id::new("inspector_more_tabs_skip");
    let mut more_open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(more_open_id).unwrap_or(false));
    let mut more_btn_rect: Option<Rect> = None;

    let tab_label_with_count = |tab: InspectorTab, dense: bool| -> String {
        if dense {
            return tab.label_zh().to_string();
        }
        if tab == InspectorTab::Artifact && !inspector.artifacts.is_empty() {
            format!("{}({})", tab.label_zh(), inspector.artifacts.len())
        } else if tab == InspectorTab::Media && !gallery.is_empty() {
            format!("{}({})", tab.label_zh(), gallery.len())
        } else if tab == InspectorTab::Runs {
            if let Some(cnt) = inspector
                .coding_cockpit
                .as_ref()
                .map(|c| c.runs.len())
                .filter(|&n| n > 0)
            {
                format!("{}({cnt})", tab.label_zh())
            } else {
                tab.label_zh().to_string()
            }
        } else {
            tab.label_zh().to_string()
        }
    };

    let tab_bar_slot = ui.painter().add(Shape::Noop);
    let mut active_tab_blade: Option<(Rect, Color32)> = None;
    let tab_bar_inner = Frame::NONE
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let dense = ui.available_width() < 340.0;
                for tab in PRIMARY_TABS {
                    let active = inspector.active_tab == tab;
                    let lbl = tab_label_with_count(tab, dense);
                    let tab_accent = if ion { tp.accent_primary } else { tab.accent() };
                    let font = if active {
                        FontId::new(type_scale::MICRO + 1.0, crate::theme::font_family_bold())
                    } else {
                        FontId::proportional(type_scale::MICRO + 1.0)
                    };
                    let text_col = if active {
                        if tp.is_light || cur_theme == ThemeId::ObsidianPrism {
                            tab_accent
                        } else {
                            tp.text_primary
                        }
                    } else {
                        tp.text_muted
                    };
                    let galley = ui.painter().layout_no_wrap(lbl, font, text_col);
                    let w = if dense {
                        (galley.size().x + 10.0).max(36.0).ceil()
                    } else {
                        (galley.size().x + 14.0).max(42.0).ceil()
                    };
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
                    if active {
                        active_tab_blade = Some((rect, tab_accent));
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if ui.is_rect_visible(rect) {
                        paint_themed_control_surface(
                            ui.painter(),
                            rect,
                            &tp,
                            ControlRole::SubtleTab,
                            tab_accent,
                            active,
                            resp.hovered(),
                            None,
                        );
                        let fg = if active {
                            text_col
                        } else if resp.hovered() {
                            tp.text_primary
                        } else {
                            tp.text_muted
                        };
                        let tpos = pos2(
                            rect.center().x - galley.size().x * 0.5,
                            rect.center().y - galley.size().y * 0.5 - 0.5,
                        );
                        ui.painter().galley(tpos, galley, fg);
                    }
                    if resp.clicked() {
                        inspector.active_tab = tab;
                        more_open = false;
                        if tab == InspectorTab::Artifact {
                            inspector.artifacts_loading = true;
                            api.list_artifacts(session_id.map(str::to_string), None);
                        }
                    }
                }

                // 轻量「更多」下拉按钮（容纳 媒体 / 遥测 / 工程，选中任一子项时高亮显示该子项名）
                let overflow_active = OVERFLOW_TABS.contains(&inspector.active_tab);
                let more_lbl = if overflow_active {
                    tab_label_with_count(inspector.active_tab, dense)
                } else {
                    "更多".to_string()
                };
                let more_accent = if overflow_active {
                    if ion {
                        tp.accent_primary
                    } else {
                        inspector.active_tab.accent()
                    }
                } else {
                    tp.accent_secondary
                };
                let more_font = if overflow_active {
                    FontId::new(type_scale::MICRO + 1.0, crate::theme::font_family_bold())
                } else {
                    FontId::proportional(type_scale::MICRO + 1.0)
                };
                let more_text_col = if overflow_active {
                    if tp.is_light || cur_theme == ThemeId::ObsidianPrism {
                        more_accent
                    } else {
                        tp.text_primary
                    }
                } else {
                    tp.text_muted
                };
                let more_galley = ui
                    .painter()
                    .layout_no_wrap(more_lbl, more_font, more_text_col);
                let more_w = (more_galley.size().x + 24.0).max(52.0).ceil();
                let (mrect, mresp) = ui.allocate_exact_size(vec2(more_w, 26.0), Sense::click());
                more_btn_rect = Some(mrect);
                if overflow_active {
                    active_tab_blade = Some((mrect, more_accent));
                }
                let mresp = mresp.on_hover_text("展开更多检查器页签（媒体 / 遥测 / 工程）");
                if mresp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if ui.is_rect_visible(mrect) {
                    paint_themed_control_surface(
                        ui.painter(),
                        mrect,
                        &tp,
                        ControlRole::SubtleTab,
                        more_accent,
                        overflow_active || more_open,
                        mresp.hovered(),
                        None,
                    );
                    let fg = if overflow_active || more_open {
                        more_text_col
                    } else if mresp.hovered() {
                        tp.text_primary
                    } else {
                        tp.text_muted
                    };
                    let tpos = pos2(
                        mrect.left() + 8.0,
                        mrect.center().y - more_galley.size().y * 0.5 - 0.5,
                    );
                    ui.painter().galley(tpos, more_galley, fg);
                    // 纯矢量向下尖角（零豆腐块）
                    let cx = mrect.right() - 9.0;
                    let cy = mrect.center().y;
                    let pts = if more_open {
                        vec![
                            pos2(cx - 3.0, cy + 1.5),
                            pos2(cx, cy - 2.0),
                            pos2(cx + 3.0, cy + 1.5),
                        ]
                    } else {
                        vec![
                            pos2(cx - 3.0, cy - 1.5),
                            pos2(cx, cy + 2.0),
                            pos2(cx + 3.0, cy - 1.5),
                        ]
                    };
                    ui.painter().add(Shape::line(pts, Stroke::new(1.25_f32, fg)));
                }
                if mresp.clicked() {
                    more_open = !more_open;
                    if more_open {
                        ui.ctx().data_mut(|d| d.insert_temp(more_skip_id, true));
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close_galley = ui.painter().layout_no_wrap(
                        "收起".to_string(),
                        FontId::proportional(type_scale::MICRO),
                        tp.text_muted,
                    );
                    let cw = (close_galley.size().x + 12.0).max(34.0).ceil();
                    let (crect, cresp) = ui.allocate_exact_size(vec2(cw, 24.0), Sense::click());
                    let cresp = cresp.on_hover_text("收起右翼检查器 (Ctrl+\\)");
                    if cresp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if ui.is_rect_visible(crect) {
                        paint_themed_control_surface(
                            ui.painter(),
                            crect,
                            &tp,
                            ControlRole::SubtleTab,
                            tp.text_secondary,
                            false,
                            cresp.hovered(),
                            None,
                        );
                        let tpos = pos2(
                            crect.center().x - close_galley.size().x * 0.5,
                            crect.center().y - close_galley.size().y * 0.5,
                        );
                        ui.painter().galley(
                            tpos,
                            close_galley,
                            if cresp.hovered() {
                                tp.text_primary
                            } else {
                                tp.text_muted
                            },
                        );
                    }
                    if cresp.clicked() {
                        more_open = false;
                        inspector.open = false;
                        if inspector.active_tab == InspectorTab::DraftReview {
                            inspector
                                .pending_review_actions
                                .push(DraftReviewAction::ExitReview);
                        }
                    }
                });
            });
        });

    // 右翼顶栏玻璃底面 + 145ms SNAPPY_TAB 滑动指示光刃（Full 物理弹簧 / Reduced 90ms / Focus 0ms 休眠）
    let bar_rect = tab_bar_inner.response.rect;
    let ion_focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    if ion || tab_bar_bg.a() > 0 {
        let mut bar_st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if ion { 15.0 } else { 0.0 }),
            Some(if ion { tp.bg_glass_strong } else { tab_bar_bg }),
            None,
            None,
            false,
            None,
        );
        if ion {
            bar_st.border_width = 0.8;
            bar_st.border_color = palette::with_alpha(tp.specular_rim, 48);
        } else {
            bar_st.border_width = 0.0;
        }
        bar_st.shadow_blur = 0.0;
        bar_st.shadow_color = Color32::TRANSPARENT;
        if !ion_focus_solid && tp.glass_refraction > 0.005 {
            bar_st = bar_st.with_inner_l1_glass(&tp, 0.78);
        }
        soul_gfx::paint_sdf_surface_into_slot(ui.painter(), tab_bar_slot, bar_rect, &bar_st);
    }
    if let Some((target_r, blade_col)) = active_tab_blade {
        let motion_mode = crate::theme::active_motion_mode();
        let (bx, _) = crate::ui_motion::spring_value(
            ui.ctx(),
            Id::new("ws_inspector_tab_blade_x"),
            target_r.left() + 6.0,
            target_r.left() + 6.0,
            crate::ui_motion::SpringConfig::SNAPPY_TAB,
            motion_mode,
        );
        let (bw, _) = crate::ui_motion::spring_value(
            ui.ctx(),
            Id::new("ws_inspector_tab_blade_w"),
            (target_r.width() - 12.0).max(14.0),
            (target_r.width() - 12.0).max(14.0),
            crate::ui_motion::SpringConfig::SNAPPY_TAB,
            motion_mode,
        );
        let blade_y = target_r.bottom() - 2.0;
        let blade_rect = Rect::from_min_size(pos2(bx, blade_y), vec2(bw, 2.0));
        ui.painter()
            .rect_filled(blade_rect, CornerRadius::same(1), blade_col);
    }

    // 渲染「更多」轻量下拉菜单（媒体 / 遥测 / 工程）
    if let (true, Some(btn_rect)) = (more_open, more_btn_rect) {
        let screen = ui.ctx().screen_rect();
        let popup_w = 128.0_f32;
        let popup_pos = pos2(
            btn_rect
                .left()
                .min(screen.right() - popup_w - 8.0)
                .max(8.0),
            (btn_rect.bottom() + 4.0).min(screen.bottom() - 110.0),
        );
        let mut close_popup = false;
        let area_resp = egui::Area::new(Id::new("inspector_more_tabs_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(popup_pos)
            .show(ui.ctx(), |ui| {
                let p_slot = ui.painter().add(Shape::Noop);
                let p_inner = Frame::NONE.inner_margin(Margin::same(5)).show(ui, |ui| {
                    ui.set_width(popup_w - 10.0);
                    for tab in OVERFLOW_TABS {
                        let is_cur = inspector.active_tab == tab;
                        let lbl = tab_label_with_count(tab, false);
                        let accent = if ion { tp.accent_primary } else { tab.accent() };
                        if crate::ui_kit::styled_dropdown_option(ui, &lbl, is_cur, accent).clicked()
                        {
                            inspector.active_tab = tab;
                            if tab == InspectorTab::Runs {
                                inspector.coding_loaded = true;
                                inspector.coding_loading = true;
                                inspector.coding_needs_refresh = false;
                                api.fetch_coding_cockpit();
                            }
                            close_popup = true;
                        }
                    }
                });
                let p_st = SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(tp.bg_glass_strong),
                    Some(tp.accent_secondary),
                    None,
                    true,
                    None,
                );
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    p_slot,
                    p_inner.response.rect,
                    &p_st,
                );
            });

        let skip_frame = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(more_skip_id).unwrap_or(false));
        if skip_frame {
            ui.ctx().data_mut(|d| d.insert_temp(more_skip_id, false));
        }
        let clicked_outside = !skip_frame
            && ui.ctx().input(|i| i.pointer.any_click())
            && !area_resp.response.contains_pointer();
        if close_popup || clicked_outside || ui.ctx().input(|i| i.key_pressed(Key::Escape)) {
            more_open = false;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(more_open_id, more_open));

    let sep_y = ui.cursor().top();
    if ion {
        ui.add_space(1.5);
    } else if is_editorial {
        ui.painter().line_segment(
            [
                pos2(ui.max_rect().left(), sep_y),
                pos2(ui.max_rect().right(), sep_y),
            ],
            Stroke::new(0.65_f32, palette::with_alpha(tp.hairline, 210)),
        );
    } else {
        paint_fading_hairline(
            ui.painter(),
            ui.max_rect().left() + 2.0,
            ui.max_rect().right() - 2.0,
            sep_y,
            1.0,
            palette::with_alpha(tp.hairline, 165),
        );
    }

    // 2. 分发 5 大子视图：SoulRig 100% 全高无内边距落地，其余 4 个检查器保留舒适边距
    match inspector.active_tab {
        InspectorTab::SoulRig => {
            let (t, fl) = render_soulrig_wide_stage_tab(
                ui,
                chat_snapshot,
                latest_reply_text,
                companion.as_deref_mut(),
                elapsed,
            );
            if t.is_some() {
                toast_out = t;
            }
            open_floating_req = fl;
        }
        other_tab => {
            Frame::NONE
                .inner_margin(Margin::symmetric(11, 8))
                .show(ui, |ui| {
                    render_v452_readonly_summary_chips(
                        ui,
                        inspector,
                        chat_snapshot,
                        context_vitals,
                        cache_snap,
                    );
                    ui.add_space(6.0);
                    match other_tab {
                    InspectorTab::DraftReview => {
                        if let Some(t) =
                            render_draft_review_tab(ui, inspector, chat_snapshot, gallery, elapsed)
                        {
                            toast_out = Some(t);
                        }
                    }
                    InspectorTab::Artifact => {
                        render_artifact_tab(ui, api, inspector, session_id, elapsed);
                    }
                    InspectorTab::Diff => {
                        render_diff_tab(ui, inspector, elapsed);
                    }
                    InspectorTab::Media => {
                        if let Some(t) = render_media_tab(ui, inspector, gallery) {
                            toast_out = Some(t);
                        }
                    }
                    InspectorTab::Telemetry => {
                        pt_nav = render_telemetry_tab(
                            ui,
                            api,
                            inspector,
                            chat_snapshot,
                            session_id,
                            cache_snap,
                            six_slots,
                            context_vitals,
                            engine_snap,
                            tool_trace,
                            companion,
                            elapsed,
                        );
                    }
                    InspectorTab::Runs => {
                        if let Some(t) = render_runs_tab(ui, api, inspector, elapsed) {
                            toast_out = Some(t);
                        }
                    }
                    InspectorTab::SoulRig => {}
                }
                });
        }
    }

    (pt_nav, toast_out, open_floating_req)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct V452InspectorSummary {
    echo_pulse_chip: String,
    echo_pulse_ok: bool,
    huanqi_epoch_chip: String,
    huanqi_ok: bool,
    durability_hop_chip: String,
    grants_permission: bool,
}

fn derive_v452_inspector_summary(
    inspector: &RightInspectorState,
    chat_snapshot: &ChatPanelState,
    context_vitals: Option<&ContextVitalsResponse>,
    cache_snap: Option<&CacheTelemetrySnapshot>,
) -> V452InspectorSummary {
    let (echo_pulse_chip, echo_pulse_ok) = if let Some(dsb) = context_vitals
        .and_then(|v| v.dsb_decision_summary.as_ref())
    {
        (
            format!(
                "ECHO-Pulse: +{} / 0:{} / -1:{} · 屏蔽 {}",
                dsb.counts.full,
                dsb.counts.pointer,
                dsb.counts.conflict_warning,
                inspector.v452_redacted_count
            ),
            dsb.counts.conflict_warning == 0 && inspector.v452_redacted_count == 0,
        )
    } else if let Some(status) = inspector.v452_echo_pulse_status.as_deref() {
        (
            format!("ECHO-Pulse: {status} · 屏蔽 {}", inspector.v452_redacted_count),
            inspector.v452_redacted_count == 0,
        )
    } else {
        (
            format!("ECHO-Pulse: 只读待采样 · 屏蔽 {}", inspector.v452_redacted_count),
            false,
        )
    };

    let latest_seq = inspector
        .checkpoints
        .as_ref()
        .and_then(|c| c.checkpoints.last().map(|cp| cp.seq))
        .unwrap_or(0);
    let prefix_stable = cache_snap
        .map(|s| s.prefix_stable)
        .or_else(|| {
            context_vitals
                .and_then(|v| v.six_slots.as_ref())
                .map(|s| s.prefix_cache_boundary.prefix_stable)
        });
    let (huanqi_epoch_chip, huanqi_ok) = if latest_seq > 0 || prefix_stable.is_some() {
        let state_txt = match prefix_stable {
            Some(true) => "前缀锁定",
            Some(false) => "已重建",
            None => chat_snapshot
                .last_compact_note
                .as_deref()
                .unwrap_or("代际对齐"),
        };
        (format!("Huanqi 纪元: e#{latest_seq} · {state_txt}"), true)
    } else if let Some(note) = chat_snapshot.last_compact_note.as_deref() {
        (format!("Huanqi 纪元: {}", note.chars().take(18).collect::<String>()), true)
    } else {
        ("Huanqi 纪元: 未取证".to_string(), false)
    };

    let stable_constraints = context_vitals
        .and_then(|v| v.dsb_decision_summary.as_ref())
        .map(|d| d.decisions.iter().filter(|x| x.is_hard_constraint).count())
        .unwrap_or(0);
    let durability_hop_chip = format!(
        "Durability 1-Hop: {} 活 / {} 撤 (stable:{})",
        inspector.v452_one_hop_active,
        inspector.v452_one_hop_withdrawn,
        stable_constraints,
    );

    V452InspectorSummary {
        echo_pulse_chip,
        echo_pulse_ok,
        huanqi_epoch_chip,
        huanqi_ok,
        durability_hop_chip,
        grants_permission: false,
    }
}

fn render_v452_readonly_summary_chips(
    ui: &mut Ui,
    inspector: &RightInspectorState,
    chat_snapshot: &ChatPanelState,
    context_vitals: Option<&ContextVitalsResponse>,
    cache_snap: Option<&CacheTelemetrySnapshot>,
) {
    let tp = active_palette();
    let summary = derive_v452_inspector_summary(inspector, chat_snapshot, context_vitals, cache_snap);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
        semantic_badge(
            ui,
            &tp,
            &summary.echo_pulse_chip,
            if summary.echo_pulse_ok {
                tp.semantic_ok
            } else {
                tp.accent_secondary
            },
        );
        semantic_badge(
            ui,
            &tp,
            &summary.huanqi_epoch_chip,
            if summary.huanqi_ok {
                tp.accent_primary
            } else {
                tp.text_muted
            },
        );
        semantic_badge(
            ui,
            &tp,
            &summary.durability_hop_chip,
            if inspector.v452_one_hop_withdrawn > 0 {
                tp.semantic_warn
            } else {
                tp.text_secondary
            },
        );
        semantic_badge(
            ui,
            &tp,
            if summary.grants_permission {
                "grantsPermission: true"
            } else {
                "只读 · grantsPermission: false"
            },
            tp.text_muted,
        );
    });
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 0: 三稿等权并排初筛 + 固定基准对照 + 画布拖拽圈选批注 + 作决定边界
// ═════════════════════════════════════════════════════════════════════════════

fn resolve_draft_visual<'a>(
    draft: Option<&DraftVersion>,
    chat_snapshot: &'a ChatPanelState,
    gallery: &'a [MediaGalleryItem],
) -> Option<(TextureId, [usize; 2])> {
    let path = draft?.asset_path.as_deref()?.trim();
    if path.is_empty() {
        return None;
    }
    if let Some(idx_str) = path.strip_prefix("gallery:") {
        if let Ok(idx) = idx_str.parse::<usize>() {
            if let Some(item) = gallery.get(idx) {
                return Some((item.tex_id, item.size));
            }
        }
    }
    if let Some(item) = gallery
        .iter()
        .find(|g| g.id == path || g.copy_hint.contains(path) || g.label == path)
    {
        return Some((item.tex_id, item.size));
    }
    chat_snapshot.peek_draft_asset_texture(path)
}

fn paint_draft_canvas_with_annotations(
    ui: &mut Ui,
    canvas_id: Id,
    canvas_size: Vec2,
    visual: Option<(TextureId, [usize; 2])>,
    placeholder_title: &str,
    placeholder_sub: &str,
    zoom: f32,
    pan: &mut Vec2,
    annotations: &[&RegionAnnotation],
    allow_draw_rect: bool,
    drag_start_norm: &mut Option<[f32; 2]>,
    pending_rect_norm: &mut Option<[f32; 4]>,
    zoom_out: &mut f32,
    tp: &crate::theme::ThemePalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(canvas_size, Sense::click_and_drag());
    let painter = ui.painter();
    let cr = CornerRadius::same(if tp.use_chamfer { 3 } else { 8 });
    painter.rect_filled(
        rect,
        cr,
        palette::mix_color(tp.bg_deep, tp.surface_1, 0.36, 238),
    );

    if resp.hovered() {
        let scroll_y = ui.ctx().input(|i| i.raw_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            let factor = if scroll_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
            *zoom_out = (*zoom_out * factor).clamp(0.5, 4.0);
        }
    }

    let draw_rect = if let Some((tex_id, img_sz)) = visual {
        let dr = compute_fit_contain_rect(rect, img_sz, zoom, *pan);
        let clip_p = painter.with_clip_rect(rect.shrink(1.0));
        let vis = dr.intersect(rect.shrink(1.0));
        if vis.width() > 1.0 && vis.height() > 1.0 {
            let dw = dr.width().max(1.0);
            let dh = dr.height().max(1.0);
            let u0 = ((vis.left() - dr.left()) / dw).clamp(0.0, 1.0);
            let u1 = ((vis.right() - dr.left()) / dw).clamp(0.0, 1.0);
            let v0 = ((vis.top() - dr.top()) / dh).clamp(0.0, 1.0);
            let v1 = ((vis.bottom() - dr.top()) / dh).clamp(0.0, 1.0);
            if u1 > u0 && v1 > v0 {
                paint_rounded_image(
                    &clip_p,
                    vis,
                    tex_id,
                    Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
                    if tp.use_chamfer { 2.0 } else { 6.0 },
                    Color32::WHITE,
                );
            }
        }
        dr
    } else {
        painter.text(
            pos2(rect.center().x, rect.center().y - 10.0),
            Align2::CENTER_CENTER,
            placeholder_title,
            FontId::new(type_scale::CAPTION, crate::theme::font_family_bold()),
            tp.text_secondary,
        );
        if !placeholder_sub.is_empty() {
            painter.text(
                pos2(rect.center().x, rect.center().y + 12.0),
                Align2::CENTER_CENTER,
                placeholder_sub,
                FontId::proportional(type_scale::MICRO),
                tp.text_muted,
            );
        }
        rect.shrink(8.0)
    };

    // 交互：允许圈选时拖拽绘矩形框；否则拖拽平移画布
    let _ = canvas_id;
    if allow_draw_rect {
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                let nx = ((p.x - draw_rect.left()) / draw_rect.width().max(1.0)).clamp(0.0, 1.0);
                let ny = ((p.y - draw_rect.top()) / draw_rect.height().max(1.0)).clamp(0.0, 1.0);
                *drag_start_norm = Some([nx, ny]);
                *pending_rect_norm = Some([nx, ny, nx, ny]);
            }
        } else if resp.dragged() {
            if let (Some(start), Some(cur)) = (*drag_start_norm, resp.interact_pointer_pos()) {
                *pending_rect_norm = Some(pointer_to_normalized_rect(draw_rect, start, cur));
            }
        } else if resp.drag_stopped() {
            if let Some(rn) = *pending_rect_norm {
                if (rn[2] - rn[0]).abs() < 0.02 && (rn[3] - rn[1]).abs() < 0.02 {
                    *pending_rect_norm = None;
                }
            }
            *drag_start_norm = None;
        }
    } else if resp.dragged() {
        *pan += resp.drag_delta();
    }

    // 绘制已绑定版本的区域批注框与编号标签
    let clip_p = painter.with_clip_rect(rect.shrink(1.0));
    let denorm = |rn: [f32; 4]| -> Rect {
        Rect::from_min_max(
            pos2(
                draw_rect.left() + rn[0] * draw_rect.width(),
                draw_rect.top() + rn[1] * draw_rect.height(),
            ),
            pos2(
                draw_rect.left() + rn[2] * draw_rect.width(),
                draw_rect.top() + rn[3] * draw_rect.height(),
            ),
        )
    };
    for (idx, ann) in annotations.iter().enumerate() {
        let ar = denorm(ann.rect_norm);
        clip_p.rect_filled(
            ar,
            CornerRadius::same(3),
            palette::with_alpha(tp.accent_highlight, 34),
        );
        clip_p.rect_stroke(
            ar,
            CornerRadius::same(3),
            Stroke::new(1.6_f32, tp.accent_highlight),
            StrokeKind::Inside,
        );
        let badge_pos = pos2(ar.left() + 2.0, (ar.top() - 16.0).max(rect.top() + 2.0));
        let badge_r = Rect::from_min_size(badge_pos, vec2(22.0, 15.0));
        clip_p.rect_filled(badge_r, CornerRadius::same(4), tp.accent_highlight);
        clip_p.text(
            badge_r.center(),
            Align2::CENTER_CENTER,
            format!("#{}", idx + 1),
            FontId::monospace(type_scale::MICRO),
            crate::theme::contrast_on(tp.accent_highlight),
        );
    }

    // 绘制当前拖拽中的未保存圈选框
    if let Some(rn) = *pending_rect_norm {
        let pr = denorm(rn);
        clip_p.rect_filled(
            pr,
            CornerRadius::same(3),
            palette::with_alpha(tp.accent_primary, 42),
        );
        clip_p.rect_stroke(
            pr,
            CornerRadius::same(3),
            Stroke::new(1.8_f32, tp.accent_primary),
            StrokeKind::Inside,
        );
    }

    painter.rect_stroke(
        rect,
        cr,
        Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 190)),
        StrokeKind::Inside,
    );
    resp
}

fn render_draft_review_tab(
    ui: &mut Ui,
    inspector: &mut RightInspectorState,
    chat_snapshot: &ChatPanelState,
    gallery: &[MediaGalleryItem],
    elapsed: f32,
) -> Option<(String, bool)> {
    let tp = active_palette();
    let toast: Option<(String, bool)> = None;

    // 1. 顶部操作条：全页审阅返回原消息锚点 + 初筛/细看模式切换 + 退出评选
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if chat_snapshot.fullpage_review_active {
            let (btn_r, btn_resp) = ui.allocate_exact_size(vec2(106.0, 26.0), Sense::click());
            if btn_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(btn_r) {
                paint_themed_control_surface(
                    ui.painter(),
                    btn_r,
                    &tp,
                    ControlRole::PrimaryCta,
                    tp.accent_primary,
                    true,
                    btn_resp.hovered(),
                    None,
                );
                // 纯矢量向左箭头 + 返回原消息（零豆腐块）
                let ax = btn_r.left() + 14.0;
                let ay = btn_r.center().y;
                let fg = if tp.is_light {
                    tp.accent_primary
                } else {
                    tp.text_primary
                };
                ui.painter().line_segment(
                    [pos2(ax - 3.0, ay), pos2(ax + 5.0, ay)],
                    Stroke::new(1.4_f32, fg),
                );
                ui.painter().add(Shape::line(
                    vec![
                        pos2(ax + 0.5, ay - 3.5),
                        pos2(ax - 3.2, ay),
                        pos2(ax + 0.5, ay + 3.5),
                    ],
                    Stroke::new(1.4_f32, fg),
                ));
                ui.painter().text(
                    pos2(btn_r.left() + 25.0, ay),
                    Align2::LEFT_CENTER,
                    "返回原消息",
                    FontId::proportional(type_scale::CAPTION),
                    fg,
                );
            }
            if btn_resp.clicked() {
                inspector
                    .pending_review_actions
                    .push(DraftReviewAction::ReturnToChatMessage);
            }
        }

        if interactive_chip(
            ui,
            &tp,
            "三稿并排",
            inspector.review_mode == DraftReviewMode::Triage,
            tp.accent_primary,
        )
        .clicked()
        {
            inspector.review_mode = DraftReviewMode::Triage;
        }
        if interactive_chip(
            ui,
            &tp,
            "固定对比",
            inspector.review_mode == DraftReviewMode::Compare,
            tp.accent_secondary,
        )
        .clicked()
        {
            inspector.review_mode = DraftReviewMode::Compare;
            if inspector.review_pinned_group_id.is_none() {
                inspector.review_pinned_group_id = inspector.review_selected_group_id.clone();
                inspector.review_pinned_version = inspector.review_selected_version;
            }
        }

        ui.scope(|ui| {
            if micro_pill_button(ui, "退出评选", tp.text_secondary, false).clicked() {
                inspector
                    .pending_review_actions
                    .push(DraftReviewAction::ExitReview);
            }
        });
    });
    ui.add_space(6.0);

    // 2. 定位当前评审项目与轮次（若未指定则自动选择最近活跃轮次）
    let resolved_proj = inspector
        .review_project_id
        .as_deref()
        .and_then(|pid| chat_snapshot.project_index.find_project(pid))
        .or_else(|| {
            chat_snapshot
                .active_project_id
                .as_deref()
                .and_then(|pid| chat_snapshot.project_index.find_project(pid))
        })
        .or_else(|| chat_snapshot.project_index.projects.first());

    let Some(proj) = resolved_proj else {
        Frame::NONE
            .fill(tp.surface_1)
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.label(bold_text(
                    "尚未建立三稿评选轮次",
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "在左栏「项目与轮次」点击「+ 新建项目」并建立甲/乙/丙一轮后，即可在此等权并排初筛、固定基准对照、并在图上拖拽圈选区域批注。",
                    )
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
                );
            });
        return toast;
    };

    let resolved_round = inspector
        .review_round_id
        .as_deref()
        .and_then(|rid| proj.rounds.iter().find(|r| r.id == rid))
        .or_else(|| {
            proj.active_round_id
                .as_deref()
                .and_then(|rid| proj.rounds.iter().find(|r| r.id == rid))
        })
        .or_else(|| proj.rounds.last());

    let Some(round) = resolved_round else {
        Frame::NONE
            .fill(tp.surface_1)
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "项目「{}」尚未建立轮次。请在左栏点「+ 新一轮」建立甲/乙/丙三组。",
                        proj.name
                    ))
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
                );
            });
        return toast;
    };

    inspector.review_project_id = Some(proj.id.clone());
    inspector.review_round_id = Some(round.id.clone());

    // 确定当前选中的组别与版本
    let sel_group_idx = inspector
        .review_selected_group_id
        .as_deref()
        .and_then(|gid| round.groups.iter().position(|g| g.id == gid))
        .or_else(|| {
            round
                .last_selected_group_id
                .as_deref()
                .and_then(|gid| round.groups.iter().position(|g| g.id == gid))
        })
        .unwrap_or(0);

    // 键盘快捷键：左右键换稿、Esc 返回初筛或退出评选（输入框无焦点时）
    if !ui.ctx().wants_keyboard_input() && !round.groups.is_empty() {
        let (go_left, go_right, go_esc) = ui.ctx().input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Escape),
            )
        });
        if go_left || go_right {
            let delta = if go_left { -1 } else { 1 };
            let next_i = cycle_group_index(sel_group_idx, delta, round.groups.len());
            if let Some(g) = round.groups.get(next_i) {
                let ver = g.latest_version_num().unwrap_or(1);
                inspector.review_selected_group_id = Some(g.id.clone());
                inspector.review_selected_version = Some(ver);
                inspector.review_stale_confirm_old = false;
                inspector
                    .pending_review_actions
                    .push(DraftReviewAction::SelectDraft {
                        project_id: proj.id.clone(),
                        round_id: round.id.clone(),
                        group_id: g.id.clone(),
                        version: ver,
                    });
            }
        } else if go_esc {
            if inspector.review_mode == DraftReviewMode::Compare {
                inspector.review_mode = DraftReviewMode::Triage;
            } else {
                inspector
                    .pending_review_actions
                    .push(DraftReviewAction::ExitReview);
            }
        }
    }

    // 轮次抬头信息
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
        ui.label(bold_text(
            format!("{} / {}", proj.name, round.title),
            type_scale::CAPTION,
            tp.text_primary,
        ));
        semantic_badge(ui, &tp, &round.progress_label(), tp.accent_secondary);
        if !round.goal.is_empty() {
            ui.label(mono_meta(&round.goal, type_scale::MICRO, tp.text_muted));
        }
    });
    ui.add_space(6.0);

    ScrollArea::vertical()
        .id_salt("inspector_draft_review_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            match inspector.review_mode {
                DraftReviewMode::Triage => {
                    // ── A. 初筛模式：甲/乙/丙固定 3 列等权并排（标签全部在图外，未完组固定占位不跳动）──
                    let col_count = round.groups.len().clamp(1, 3);
                    ui.columns(col_count, |cols| {
                        for (idx, group) in round.groups.iter().take(col_count).enumerate() {
                            let col_ui = &mut cols[idx];
                            let is_sel = idx == sel_group_idx;
                            let active_ver = if is_sel {
                                inspector
                                    .review_selected_version
                                    .filter(|v| group.version(*v).is_some())
                                    .or_else(|| group.latest_version_num())
                            } else {
                                group.latest_version_num()
                            };
                            let active_draft = active_ver.and_then(|v| group.version(v));
                            let st_col = match group.status {
                                GroupStatus::Ready => tp.semantic_ok,
                                GroupStatus::Running => tp.accent_primary,
                                GroupStatus::Failed => tp.semantic_err,
                                GroupStatus::NeedsDecision => tp.semantic_warn,
                                GroupStatus::Idle => tp.text_muted,
                            };

                            let card_border = if is_sel {
                                Stroke::new(1.8_f32, tp.accent_primary)
                            } else {
                                Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165))
                            };
                            Frame::NONE
                                .fill(palette::mix_color(
                                    tp.surface_1,
                                    if is_sel { tp.accent_primary } else { tp.surface_1 },
                                    if is_sel { 0.06 } else { 0.0 },
                                    236,
                                ))
                                .stroke(card_border)
                                .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 8 }))
                                .inner_margin(Margin::same(6))
                                .show(col_ui, |ui| {
                                    // 图外标签顶行（绝不遮挡画面人脸/标题）
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
                                        let title = match active_ver {
                                            Some(v) => format!("{}稿 v{v}", group.label),
                                            None => format!("{}组", group.label),
                                        };
                                        ui.label(bold_text(
                                            &title,
                                            type_scale::CAPTION,
                                            if is_sel {
                                                tp.accent_primary
                                            } else {
                                                tp.text_primary
                                            },
                                        ));
                                        semantic_badge(ui, &tp, group.status.label_zh(), st_col);
                                    });
                                    ui.label(mono_meta(
                                        group.ref_source_summary(&proj.shared_refs),
                                        type_scale::MICRO,
                                        tp.text_muted,
                                    ));
                                    ui.add_space(4.0);

                                    // 原比例等权画布容器（固定高度不因到稿顺序跳动）
                                    let thumb_w = ui.available_width().max(84.0);
                                    let thumb_h = (thumb_w * 0.85).clamp(112.0, 200.0);
                                    let visual =
                                        resolve_draft_visual(active_draft, chat_snapshot, gallery);
                                    let (tr, tresp) = ui.allocate_exact_size(
                                        vec2(thumb_w, thumb_h),
                                        Sense::click(),
                                    );
                                    if tresp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    ui.painter().rect_filled(
                                        tr,
                                        CornerRadius::same(6),
                                        palette::mix_color(tp.bg_deep, tp.surface_2, 0.35, 232),
                                    );
                                    if let Some((tex_id, sz)) = visual {
                                        let fit_r = compute_fit_contain_rect(tr, sz, 1.0, Vec2::ZERO);
                                        paint_rounded_image(
                                            ui.painter(),
                                            fit_r,
                                            tex_id,
                                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                            5.0,
                                            Color32::WHITE,
                                        );
                                    } else {
                                        let ph_title = match group.status {
                                            GroupStatus::Running => "正在生成…",
                                            GroupStatus::Failed => "本组生成失败",
                                            GroupStatus::NeedsDecision => "等待你的决定",
                                            GroupStatus::Ready => active_draft
                                                .map(|d| d.title.as_str())
                                                .unwrap_or("已交稿"),
                                            GroupStatus::Idle => "占位等待中",
                                        };
                                        let ph_sub = active_draft
                                            .map(|d| d.summary.as_str())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or(
                                                group
                                                    .failure_reason
                                                    .as_deref()
                                                    .unwrap_or("固定列位不跳动"),
                                            );
                                        ui.painter().text(
                                            pos2(tr.center().x, tr.center().y - 10.0),
                                            Align2::CENTER_CENTER,
                                            ph_title,
                                            FontId::new(
                                                type_scale::CAPTION,
                                                crate::theme::font_family_bold(),
                                            ),
                                            st_col,
                                        );
                                        ui.painter().text(
                                            pos2(tr.center().x, tr.center().y + 10.0),
                                            Align2::CENTER_CENTER,
                                            ph_sub.chars().take(16).collect::<String>(),
                                            FontId::proportional(type_scale::MICRO),
                                            tp.text_muted,
                                        );
                                    }
                                    // 单击卡片仅选中，不自动建版、不写记忆
                                    if tresp.clicked() {
                                        let ver = active_ver.unwrap_or(1);
                                        inspector.review_selected_group_id = Some(group.id.clone());
                                        inspector.review_selected_version = Some(ver);
                                        inspector.review_stale_confirm_old = false;
                                        inspector.pending_review_actions.push(
                                            DraftReviewAction::SelectDraft {
                                                project_id: proj.id.clone(),
                                                round_id: round.id.clone(),
                                                group_id: group.id.clone(),
                                                version: ver,
                                            },
                                        );
                                    }

                                    ui.add_space(4.0);
                                    // 图外底部：版本切换 + 失败重试 / 绑定画廊图
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                                        for dv in &group.versions {
                                            let vsel = is_sel && active_ver == Some(dv.version);
                                            if micro_pill_button(
                                                ui,
                                                &format!("v{}", dv.version),
                                                if vsel {
                                                    tp.accent_primary
                                                } else {
                                                    tp.text_secondary
                                                },
                                                vsel,
                                            )
                                            .clicked()
                                            {
                                                inspector.review_selected_group_id =
                                                    Some(group.id.clone());
                                                inspector.review_selected_version =
                                                    Some(dv.version);
                                                inspector.review_stale_confirm_old = false;
                                                inspector.pending_review_actions.push(
                                                    DraftReviewAction::SelectDraft {
                                                        project_id: proj.id.clone(),
                                                        round_id: round.id.clone(),
                                                        group_id: group.id.clone(),
                                                        version: dv.version,
                                                    },
                                                );
                                            }
                                        }
                                        if group.status == GroupStatus::Failed {
                                            if micro_pill_button(
                                                ui,
                                                "只重试该组",
                                                tp.semantic_err,
                                                true,
                                            )
                                            .clicked()
                                            {
                                                inspector.pending_review_actions.push(
                                                    DraftReviewAction::RetryGroup {
                                                        project_id: proj.id.clone(),
                                                        round_id: round.id.clone(),
                                                        group_id: group.id.clone(),
                                                    },
                                                );
                                            }
                                        }
                                        if visual.is_none() && !gallery.is_empty() {
                                            let pick_idx = idx.min(gallery.len() - 1);
                                            if micro_pill_button(
                                                ui,
                                                "关联会话图",
                                                tp.accent_secondary,
                                                false,
                                            )
                                            .on_hover_text("将当前会话中的图像关联为该组新稿件")
                                            .clicked()
                                            {
                                                inspector.pending_review_actions.push(
                                                    DraftReviewAction::AttachGalleryToGroup {
                                                        project_id: proj.id.clone(),
                                                        round_id: round.id.clone(),
                                                        group_id: group.id.clone(),
                                                        gallery_idx: pick_idx,
                                                    },
                                                );
                                            }
                                        }
                                    });
                                });
                        }
                    });
                }

                DraftReviewMode::Compare => {
                    // ── B. 细看模式：固定基准稿（如乙）+ 右侧候选对照 + 独立/联动缩放 + 同尺寸 A/B 卷帘 ──
                    let pinned_idx = inspector
                        .review_pinned_group_id
                        .as_deref()
                        .and_then(|gid| round.groups.iter().position(|g| g.id == gid))
                        .unwrap_or(sel_group_idx);
                    let compare_idx = inspector
                        .review_compare_group_id
                        .as_deref()
                        .and_then(|gid| round.groups.iter().position(|g| g.id == gid))
                        .filter(|&i| i != pinned_idx)
                        .unwrap_or_else(|| {
                            (0..round.groups.len())
                                .find(|&i| i != pinned_idx)
                                .unwrap_or(pinned_idx)
                        });
                    if let (Some(base_g), Some(cand_g)) =
                        (round.groups.get(pinned_idx), round.groups.get(compare_idx))
                    {
                        inspector.review_pinned_group_id = Some(base_g.id.clone());
                        inspector.review_compare_group_id = Some(cand_g.id.clone());
                        let base_ver = inspector
                            .review_pinned_version
                            .filter(|v| base_g.version(*v).is_some())
                            .or_else(|| base_g.latest_version_num())
                            .unwrap_or(1);
                        let cand_ver = cand_g.latest_version_num().unwrap_or(1);
                        let base_draft = base_g.version(base_ver);
                        let cand_draft = cand_g.version(cand_ver);
                        let base_vis = resolve_draft_visual(base_draft, chat_snapshot, gallery);
                        let cand_vis = resolve_draft_visual(cand_draft, chat_snapshot, gallery);
                        let can_curtain = dimensions_allow_ab_curtain(
                            base_vis.map(|(_, s)| s),
                            cand_vis.map(|(_, s)| s),
                        );
                        if !can_curtain {
                            inspector.review_curtain_enabled = false;
                        }

                        // 对照控制行：基准名 + 选对比组 + 联动缩放 + 同尺寸卷帘提示
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            semantic_badge(
                                ui,
                                &tp,
                                &format!("基准: {}稿 v{base_ver}", base_g.label),
                                tp.accent_primary,
                            );
                            for (i, g) in round.groups.iter().enumerate() {
                                if i == pinned_idx {
                                    continue;
                                }
                                if interactive_chip(
                                    ui,
                                    &tp,
                                    &format!("对照 {}稿", g.label),
                                    i == compare_idx,
                                    tp.accent_secondary,
                                )
                                .clicked()
                                {
                                    inspector.review_compare_group_id = Some(g.id.clone());
                                }
                            }
                            if interactive_chip(
                                ui,
                                &tp,
                                "联动缩放",
                                inspector.review_linked_zoom,
                                tp.accent_highlight,
                            )
                            .clicked()
                            {
                                inspector.review_linked_zoom = !inspector.review_linked_zoom;
                                if inspector.review_linked_zoom {
                                    inspector.review_zoom_right = inspector.review_zoom_left;
                                    inspector.review_pan_right = inspector.review_pan_left;
                                }
                            }
                            if micro_pill_button(ui, "1:1 复位", tp.text_secondary, false).clicked()
                            {
                                inspector.review_zoom_left = 1.0;
                                inspector.review_zoom_right = 1.0;
                                inspector.review_pan_left = Vec2::ZERO;
                                inspector.review_pan_right = Vec2::ZERO;
                            }
                            if can_curtain {
                                if interactive_chip(
                                    ui,
                                    &tp,
                                    "A/B 卷帘",
                                    inspector.review_curtain_enabled,
                                    tp.semantic_ok,
                                )
                                .on_hover_text("两图尺寸一致，可拖动卷帘比对细节")
                                .clicked()
                                {
                                    inspector.review_curtain_enabled =
                                        !inspector.review_curtain_enabled;
                                }
                            } else {
                                ui.label(mono_meta(
                                    "尺寸未对齐，卷帘已关闭",
                                    type_scale::MICRO,
                                    tp.text_muted,
                                ));
                            }
                        });
                        ui.add_space(6.0);

                        if inspector.review_curtain_enabled && can_curtain {
                            if let (Some((tex_a, sz_a)), Some((tex_b, _))) = (base_vis, cand_vis) {
                                ui.horizontal(|ui| {
                                    ui.label(bold_text(
                                        format!("左：{}稿 v{base_ver}", base_g.label),
                                        type_scale::MICRO,
                                        tp.accent_primary,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(bold_text(
                                            format!("右：{}稿 v{cand_ver}", cand_g.label),
                                            type_scale::MICRO,
                                            tp.accent_secondary,
                                        ));
                                    });
                                });
                                let cw = ui.available_width().max(220.0);
                                let ch = 260.0_f32;
                                let (crect, cresp) =
                                    ui.allocate_exact_size(vec2(cw, ch), Sense::click_and_drag());
                                if cresp.dragged() {
                                    if let Some(p) = cresp.interact_pointer_pos() {
                                        inspector.review_curtain_split =
                                            ((p.x - crect.left()) / crect.width().max(1.0))
                                                .clamp(0.05, 0.95);
                                    }
                                }
                                ui.painter().rect_filled(
                                    crect,
                                    CornerRadius::same(8),
                                    palette::mix_color(tp.bg_deep, tp.surface_1, 0.35, 240),
                                );
                                let dr = compute_fit_contain_rect(
                                    crect,
                                    sz_a,
                                    inspector.review_zoom_left,
                                    inspector.review_pan_left,
                                );
                                let split_x =
                                    crect.left() + crect.width() * inspector.review_curtain_split;
                                let clip_left = ui.painter().with_clip_rect(Rect::from_min_max(
                                    crect.min,
                                    pos2(split_x, crect.bottom()),
                                ));
                                let clip_right = ui.painter().with_clip_rect(Rect::from_min_max(
                                    pos2(split_x, crect.top()),
                                    crect.max,
                                ));
                                paint_rounded_image(
                                    &clip_left,
                                    dr,
                                    tex_a,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    6.0,
                                    Color32::WHITE,
                                );
                                paint_rounded_image(
                                    &clip_right,
                                    dr,
                                    tex_b,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    6.0,
                                    Color32::WHITE,
                                );
                                ui.painter().line_segment(
                                    [pos2(split_x, crect.top()), pos2(split_x, crect.bottom())],
                                    Stroke::new(2.0_f32, tp.accent_highlight),
                                );
                            }
                        } else {
                            let prev_zl = inspector.review_zoom_left;
                            let prev_zr = inspector.review_zoom_right;
                            let prev_pl = inspector.review_pan_left;
                            let prev_pr = inspector.review_pan_right;
                            let base_anns = base_g.annotations_for_version(base_ver);
                            let cand_anns = cand_g.annotations_for_version(cand_ver);

                            ui.columns(2, |cols| {
                                // 左：固定基准稿
                                cols[0].horizontal(|ui| {
                                    ui.label(bold_text(
                                        format!("{}稿 v{base_ver} (固定)", base_g.label),
                                        type_scale::MICRO,
                                        tp.accent_primary,
                                    ));
                                    ui.label(mono_meta(
                                        format!("{:.0}%", inspector.review_zoom_left * 100.0),
                                        type_scale::MICRO,
                                        tp.text_muted,
                                    ));
                                    if micro_pill_button(ui, "+", tp.accent_secondary, false)
                                        .clicked()
                                    {
                                        inspector.review_zoom_left =
                                            (inspector.review_zoom_left * 1.2).min(4.0);
                                    }
                                    if micro_pill_button(ui, "-", tp.accent_secondary, false)
                                        .clicked()
                                    {
                                        inspector.review_zoom_left =
                                            (inspector.review_zoom_left / 1.2).max(0.5);
                                    }
                                });
                                let lw = cols[0].available_width().max(110.0);
                                let mut zl = inspector.review_zoom_left;
                                paint_draft_canvas_with_annotations(
                                    &mut cols[0],
                                    Id::new("compare_left_canvas"),
                                    vec2(lw, 220.0),
                                    base_vis,
                                    &format!("{}稿 v{base_ver}", base_g.label),
                                    "基准稿",
                                    inspector.review_zoom_left,
                                    &mut inspector.review_pan_left,
                                    &base_anns,
                                    inspector.review_annotate_tool,
                                    &mut inspector.review_drag_start_norm,
                                    &mut inspector.review_pending_rect_norm,
                                    &mut zl,
                                    &tp,
                                );
                                inspector.review_zoom_left = zl;

                                // 右：候选对比稿
                                cols[1].horizontal(|ui| {
                                    ui.label(bold_text(
                                        format!("{}稿 v{cand_ver} (对照)", cand_g.label),
                                        type_scale::MICRO,
                                        tp.accent_secondary,
                                    ));
                                    ui.label(mono_meta(
                                        format!("{:.0}%", inspector.review_zoom_right * 100.0),
                                        type_scale::MICRO,
                                        tp.text_muted,
                                    ));
                                    if micro_pill_button(ui, "+", tp.accent_secondary, false)
                                        .clicked()
                                    {
                                        inspector.review_zoom_right =
                                            (inspector.review_zoom_right * 1.2).min(4.0);
                                    }
                                    if micro_pill_button(ui, "-", tp.accent_secondary, false)
                                        .clicked()
                                    {
                                        inspector.review_zoom_right =
                                            (inspector.review_zoom_right / 1.2).max(0.5);
                                    }
                                });
                                let rw = cols[1].available_width().max(110.0);
                                let mut zr = inspector.review_zoom_right;
                                let mut dummy_start = None;
                                let mut dummy_rect = None;
                                paint_draft_canvas_with_annotations(
                                    &mut cols[1],
                                    Id::new("compare_right_canvas"),
                                    vec2(rw, 220.0),
                                    cand_vis,
                                    &format!("{}稿 v{cand_ver}", cand_g.label),
                                    "候选对照稿",
                                    inspector.review_zoom_right,
                                    &mut inspector.review_pan_right,
                                    &cand_anns,
                                    false,
                                    &mut dummy_start,
                                    &mut dummy_rect,
                                    &mut zr,
                                    &tp,
                                );
                                inspector.review_zoom_right = zr;
                            });

                            if inspector.review_linked_zoom {
                                if (inspector.review_zoom_left - prev_zl).abs() > 0.001
                                    || inspector.review_pan_left != prev_pl
                                {
                                    inspector.review_zoom_right = inspector.review_zoom_left;
                                    inspector.review_pan_right = inspector.review_pan_left;
                                } else if (inspector.review_zoom_right - prev_zr).abs() > 0.001
                                    || inspector.review_pan_right != prev_pr
                                {
                                    inspector.review_zoom_left = inspector.review_zoom_right;
                                    inspector.review_pan_left = inspector.review_pan_right;
                                }
                            }
                        }
                    }
                }
            }

            ui.add_space(8.0);

            // ── C. 选中稿件画布圈选批注区 & 作决定边界（以该稿继续 / 覆写前确认）──
            if let Some(sel_group) = round.groups.get(sel_group_idx) {
                let sel_ver = inspector
                    .review_selected_version
                    .filter(|v| sel_group.version(*v).is_some())
                    .or_else(|| sel_group.latest_version_num())
                    .unwrap_or(1);
                inspector.review_selected_group_id = Some(sel_group.id.clone());
                inspector.review_selected_version = Some(sel_ver);
                let sel_draft = sel_group.version(sel_ver);
                let sel_vis = resolve_draft_visual(sel_draft, chat_snapshot, gallery);
                let version_anns = sel_group.annotations_for_version(sel_ver);

                // 旧版本标注冲突守卫（防旧标注悄悄贴到新版图上！）
                let conflict = chat_snapshot.project_index.check_annotation_version_conflict(
                    &proj.id,
                    &round.id,
                    &sel_group.id,
                    sel_ver,
                );
                if let Some(conf) = conflict.as_ref() {
                    Frame::NONE
                        .fill(palette::mix_color(
                            tp.surface_2,
                            tp.semantic_warn,
                            0.14,
                            238,
                        ))
                        .stroke(Stroke::new(
                            1.1_f32,
                            palette::with_alpha(tp.semantic_warn, 190),
                        ))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(bold_text(
                                format!(
                                    "版本变更提示：当前查看 {}稿 第 {} 版，该组已有更新的第 {} 版",
                                    conf.group_label, conf.annotated_version, conf.latest_version
                                ),
                                type_scale::MICRO,
                                tp.semantic_warn,
                            ));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if interactive_chip(
                                    ui,
                                    &tp,
                                    &format!("继续从第 {} 版改", conf.annotated_version),
                                    inspector.review_stale_confirm_old,
                                    tp.semantic_warn,
                                )
                                .clicked()
                                {
                                    inspector.review_stale_confirm_old = true;
                                }
                                if interactive_chip(
                                    ui,
                                    &tp,
                                    &format!("查看新版 (v{})", conf.latest_version),
                                    false,
                                    tp.accent_primary,
                                )
                                .clicked()
                                {
                                    inspector.review_selected_version = Some(conf.latest_version);
                                    inspector.review_stale_confirm_old = false;
                                    inspector.review_pending_rect_norm = None;
                                    inspector.pending_review_actions.push(
                                        DraftReviewAction::SelectDraft {
                                            project_id: proj.id.clone(),
                                            round_id: round.id.clone(),
                                            group_id: sel_group.id.clone(),
                                            version: conf.latest_version,
                                        },
                                    );
                                }
                            });
                        });
                    ui.add_space(6.0);
                }

                // 初筛模式下展示选中稿的交互式画布圈选区
                if inspector.review_mode == DraftReviewMode::Triage {
                    Frame::NONE
                        .fill(tp.surface_1)
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                ui.label(bold_text(
                                    format!("已选中：{}稿 v{sel_ver}", sel_group.label),
                                    type_scale::CAPTION,
                                    tp.accent_primary,
                                ));
                                if interactive_chip(
                                    ui,
                                    &tp,
                                    if inspector.review_annotate_tool {
                                        "画布圈选: 开"
                                    } else {
                                        "画布平移"
                                    },
                                    inspector.review_annotate_tool,
                                    tp.accent_highlight,
                                )
                                .on_hover_text("开启后在下方画布拖拽矩形圈出要修改的区域")
                                .clicked()
                                {
                                    inspector.review_annotate_tool =
                                        !inspector.review_annotate_tool;
                                }
                                if micro_pill_button(
                                    ui,
                                    &format!("固定{}稿对比", sel_group.label),
                                    tp.accent_secondary,
                                    false,
                                )
                                .clicked()
                                {
                                    inspector.review_pinned_group_id = Some(sel_group.id.clone());
                                    inspector.review_pinned_version = Some(sel_ver);
                                    inspector.review_mode = DraftReviewMode::Compare;
                                }
                            });
                            ui.add_space(5.0);
                            let cw = ui.available_width().max(200.0);
                            let mut z = inspector.review_zoom_left;
                            paint_draft_canvas_with_annotations(
                                ui,
                                Id::new("triage_detail_canvas"),
                                vec2(cw, 196.0),
                                sel_vis,
                                &format!("{}稿 v{sel_ver} 圈选画布", sel_group.label),
                                "鼠标拖拽画出矩形区域，填写修改意见",
                                inspector.review_zoom_left,
                                &mut inspector.review_pan_left,
                                &version_anns,
                                inspector.review_annotate_tool,
                                &mut inspector.review_drag_start_norm,
                                &mut inspector.review_pending_rect_norm,
                                &mut z,
                                &tp,
                            );
                            inspector.review_zoom_left = z;
                        });
                    ui.add_space(6.0);
                }

                // 圈选批注表单（支持发送前添加与删除，严格绑定 group_id + version）
                Frame::NONE
                    .fill(tp.surface_2)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 160)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold_text(
                                format!(
                                    "区域批注 (绑定 {}稿 v{sel_ver} · {} 条)",
                                    sel_group.label,
                                    version_anns.len()
                                ),
                                type_scale::MICRO,
                                tp.text_primary,
                            ));
                        });
                        if let Some(rn) = inspector.review_pending_rect_norm {
                            ui.add_space(4.0);
                            ui.label(mono_meta(
                                format!(
                                    "已框选区域: [{:.2}, {:.2}] -> [{:.2}, {:.2}]",
                                    rn[0], rn[1], rn[2], rn[3]
                                ),
                                type_scale::MICRO,
                                tp.accent_primary,
                            ));
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    vec2((ui.available_width() - 122.0).max(110.0), 22.0),
                                    TextEdit::singleline(&mut inspector.review_annotation_note)
                                        .hint_text("写下此处修改意见，如 只重排标题"),
                                );
                                if micro_pill_button(ui, "保存批注", tp.accent_primary, true)
                                    .clicked()
                                    && !inspector.review_annotation_note.trim().is_empty()
                                {
                                    inspector.pending_review_actions.push(
                                        DraftReviewAction::AddAnnotation {
                                            project_id: proj.id.clone(),
                                            round_id: round.id.clone(),
                                            group_id: sel_group.id.clone(),
                                            version: sel_ver,
                                            rect_norm: rn,
                                            note: inspector.review_annotation_note.trim().to_string(),
                                        },
                                    );
                                    inspector.review_annotation_note.clear();
                                    inspector.review_pending_rect_norm = None;
                                }
                                if micro_pill_button(ui, "取消", tp.text_secondary, false).clicked()
                                {
                                    inspector.review_pending_rect_norm = None;
                                }
                            });
                        }

                        if !version_anns.is_empty() {
                            ui.add_space(4.0);
                            for (ai, ann) in version_anns.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(mono_meta(
                                        format!(
                                            "#{} [{:.2},{:.2}-{:.2},{:.2}] {}",
                                            ai + 1,
                                            ann.rect_norm[0],
                                            ann.rect_norm[1],
                                            ann.rect_norm[2],
                                            ann.rect_norm[3],
                                            ann.note
                                        ),
                                        type_scale::MICRO,
                                        tp.text_secondary,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if micro_pill_button(ui, "删除", tp.semantic_err, false)
                                            .clicked()
                                        {
                                            inspector.pending_review_actions.push(
                                                DraftReviewAction::RemoveAnnotation {
                                                    project_id: proj.id.clone(),
                                                    round_id: round.id.clone(),
                                                    group_id: sel_group.id.clone(),
                                                    version: sel_ver,
                                                    annotation_id: ann.id.clone(),
                                                },
                                            );
                                        }
                                    });
                                });
                            }
                        }

                        ui.add_space(6.0);
                        ui.add_sized(
                            vec2(ui.available_width().max(140.0), 24.0),
                            TextEdit::singleline(&mut inspector.review_continue_note).hint_text(
                                format!(
                                    "基于 {}稿 v{sel_ver} 的继续修改要求（可选）...",
                                    sel_group.label
                                ),
                            ),
                        );
                        ui.add_space(6.0);

                        // 覆写前确认条（存在原资产路径时展示受影响文件 + 另存新版 / 取消，保留草稿）
                        if let Some(conf) = inspector.review_overwrite_confirm.clone() {
                            Frame::NONE
                                .fill(palette::mix_color(
                                    tp.surface_1,
                                    tp.semantic_warn,
                                    0.12,
                                    238,
                                ))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(tp.semantic_warn, 175),
                                ))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.label(bold_text(
                                        format!(
                                            "保存前确认：原稿文件 {}",
                                            conf.affected_path
                                        ),
                                        type_scale::MICRO,
                                        tp.semantic_warn,
                                    ));
                                    ui.label(
                                        RichText::new(
                                            "将另存为新版本草稿，原稿及其他组别完好保留可随时回看。",
                                        )
                                        .size(type_scale::MICRO)
                                        .color(tp.text_secondary),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Check),
                                            &format!("另存新版 (v{})", conf.source_version + 1),
                                            tp.accent_primary,
                                            true,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            inspector.pending_review_actions.push(
                                                DraftReviewAction::ContinueFromDraft {
                                                    project_id: conf.project_id,
                                                    round_id: conf.round_id,
                                                    group_id: conf.group_id,
                                                    source_version: conf.source_version,
                                                    instruction: conf.instruction,
                                                },
                                            );
                                            inspector.review_overwrite_confirm = None;
                                            inspector.review_continue_note.clear();
                                        }
                                        if micro_pill_button(ui, "取消", tp.text_secondary, false)
                                            .clicked()
                                        {
                                            inspector.review_overwrite_confirm = None;
                                        }
                                    });
                                });
                        } else {
                            let stale_blocked =
                                conflict.is_some() && !inspector.review_stale_confirm_old;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                let cta_lbl = format!("以{}稿继续", sel_group.label);
                                ui.add_enabled_ui(!stale_blocked, |ui| {
                                    if action_pill_button(
                                        ui,
                                        Some(IconKind::Play),
                                        &cta_lbl,
                                        tp.accent_primary,
                                        true,
                                        elapsed,
                                    )
                                    .on_hover_text(
                                        "创建 v(N+1) 新草稿并携带版本/坐标批注发往目标组，旧稿与其他组原样保留",
                                    )
                                    .on_disabled_hover_text(
                                        "请先在上方版本变更提示中选择「继续从旧版改」或「查看新版」",
                                    )
                                    .clicked()
                                    {
                                        let instr = inspector.review_continue_note.trim().to_string();
                                        if let Some(asset_path) = sel_draft
                                            .and_then(|d| d.asset_path.clone())
                                            .filter(|p| !p.trim().is_empty())
                                        {
                                            inspector.review_overwrite_confirm =
                                                Some(OverwriteConfirmDraft {
                                                    project_id: proj.id.clone(),
                                                    round_id: round.id.clone(),
                                                    group_id: sel_group.id.clone(),
                                                    group_label: sel_group.label.clone(),
                                                    source_version: sel_ver,
                                                    affected_path: asset_path,
                                                    instruction: instr,
                                                });
                                        } else {
                                            inspector.pending_review_actions.push(
                                                DraftReviewAction::ContinueFromDraft {
                                                    project_id: proj.id.clone(),
                                                    round_id: round.id.clone(),
                                                    group_id: sel_group.id.clone(),
                                                    source_version: sel_ver,
                                                    instruction: instr,
                                                },
                                            );
                                            inspector.review_continue_note.clear();
                                        }
                                    }
                                });
                                ui.label(mono_meta(
                                    "旧稿与其他组均原样保留",
                                    type_scale::MICRO,
                                    tp.text_muted,
                                ));
                            });
                        }
                    });
            }
        });

    toast
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 1: Artifact 审阅器（行内批注 + Proceed / Comment / Reject 门禁）
// ═════════════════════════════════════════════════════════════════════════════

fn render_artifact_tab(
    ui: &mut Ui,
    api: &ApiHub,
    inspector: &mut RightInspectorState,
    session_id: Option<&str>,
    elapsed: f32,
) {
    let tp = active_palette();

    ui.horizontal(|ui| {
        ui.label(bold_text(
            "Artifact 产物审阅器",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "刷新",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                inspector.artifacts_loading = true;
                api.list_artifacts(session_id.map(str::to_string), None);
            }
        });
    });
    ui.add_space(6.0);

    if inspector.artifacts.is_empty() {
        Frame::NONE
            .fill(tp.surface_1)
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("当前会话暂无可审阅产物。当 Agent 生成实施计划、Diff 或文档产物时，将自动出现在此处供你行内批注与 Proceed 门禁审批。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            });
        return;
    }

    // 产物清单横向滚动药丸
    ScrollArea::horizontal()
        .id_salt("inspector_artifact_list")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for art in &inspector.artifacts {
                    let is_sel =
                        inspector.selected_artifact_id.as_deref() == Some(art.artifact_id.as_str());
                    let lbl = if art.title.trim().is_empty() {
                        art.artifact_id.chars().take(12).collect::<String>()
                    } else {
                        art.title.chars().take(16).collect::<String>()
                    };
                    if interactive_chip(ui, &tp, &lbl, is_sel, tp.accent_primary).clicked() {
                        inspector.selected_artifact_id = Some(art.artifact_id.clone());
                        inspector.active_artifact = Some(art.clone());
                        inspector.artifact_loading_detail = true;
                        api.get_artifact(art.artifact_id.clone());
                    }
                }
            });
        });
    ui.add_space(8.0);

    let Some(art) = inspector
        .active_artifact
        .clone()
        .or_else(|| inspector.artifacts.first().cloned())
    else {
        return;
    };

    // 状态头 + Proceed / Comment / Reject 门禁操作
    let st_col = match art.status.to_ascii_lowercase().as_str() {
        "approved" | "proceed" | "accepted" => tp.semantic_ok,
        "rejected" | "changes_requested" => tp.semantic_err,
        _ => tp.semantic_warn,
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(bold_text(&art.title, type_scale::SUBTITLE, tp.text_primary));
        semantic_badge(ui, &tp, &art.kind, tp.accent_secondary);
        semantic_badge(ui, &tp, &art.status, st_col);
    });
    ui.add_space(6.0);

    // 审阅正文（带行号，点击行可快速填入行内批注行号）
    ScrollArea::vertical()
        .id_salt("inspector_artifact_body")
        .max_height((ui.available_height() - 205.0).max(150.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::NONE
                .fill(tp.surface_1)
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 175)))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    let body = art
                        .content
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| {
                            if !art.rel_path.is_empty() {
                                art.rel_path.as_str()
                            } else {
                                "(暂无正文内容)"
                            }
                        });
                    for (idx, line) in body.lines().enumerate() {
                        let ln = idx + 1;
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let ln_btn = ui
                                .add(
                                    egui::Button::new(mono_meta(
                                        format!("{ln:>3}"),
                                        type_scale::MICRO,
                                        tp.text_muted,
                                    ))
                                    .fill(Color32::TRANSPARENT)
                                    .frame(false),
                                )
                                .on_hover_text("点击为此行添加批注");
                            if ln_btn.clicked() {
                                inspector.comment_line_input = ln.to_string();
                                inspector.comment_quote_input = line.chars().take(48).collect();
                            }
                            ui.label(
                                RichText::new(line)
                                    .font(FontId::monospace(type_scale::MICRO + 0.5))
                                    .color(tp.text_primary),
                            );
                        });
                    }
                });

            // 已有历史批注
            if !art.comments.is_empty() {
                ui.add_space(6.0);
                ui.label(bold_text(
                    format!("已有批注 ({})", art.comments.len()),
                    type_scale::MICRO,
                    tp.text_secondary,
                ));
                for c in &art.comments {
                    ui.label(mono_meta(
                        format!(
                            "L{} [{}]: {}",
                            c.line.unwrap_or(0),
                            if c.author.is_empty() {
                                "reviewer"
                            } else {
                                c.author.as_str()
                            },
                            c.text
                        ),
                        type_scale::MICRO,
                        tp.text_secondary,
                    ));
                }
            }
        });

    ui.add_space(6.0);

    // 行内批注表单
    Frame::NONE
        .fill(tp.surface_2)
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 160)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(mono_meta("行号:", type_scale::MICRO, tp.text_muted));
                ui.add_sized(
                    vec2(48.0, 22.0),
                    TextEdit::singleline(&mut inspector.comment_line_input).hint_text("12"),
                );
                ui.add_sized(
                    vec2((ui.available_width() - 62.0).max(90.0), 22.0),
                    TextEdit::singleline(&mut inspector.comment_text_input)
                        .hint_text("写下针对该行的批注意见..."),
                );
                if crate::ui_kit::micro_pill_button(ui, "+ 批注", tp.accent_primary, true).clicked()
                    && !inspector.comment_text_input.trim().is_empty()
                {
                    let line = inspector
                        .comment_line_input
                        .trim()
                        .parse::<u32>()
                        .unwrap_or(0);
                    inspector.pending_comments.push(PendingInlineComment {
                        line,
                        quote: inspector.comment_quote_input.trim().to_string(),
                        text: inspector.comment_text_input.trim().to_string(),
                    });
                    inspector.comment_text_input.clear();
                    inspector.comment_quote_input.clear();
                }
            });

            if !inspector.pending_comments.is_empty() {
                ui.add_space(4.0);
                for (ci, pc) in inspector.pending_comments.iter().enumerate() {
                    ui.label(mono_meta(
                        format!("待提交 #{}: L{} · {}", ci + 1, pc.line, pc.text),
                        type_scale::MICRO,
                        tp.accent_highlight,
                    ));
                }
            }

            ui.add_space(6.0);
            let build_comments_payload = |ins: &mut RightInspectorState| -> Vec<serde_json::Value> {
                let mut arr: Vec<serde_json::Value> = ins
                    .pending_comments
                    .drain(..)
                    .map(|c| {
                        json!({
                            "line": c.line,
                            "quote": c.quote,
                            "text": c.text,
                        })
                    })
                    .collect();
                if !ins.comment_text_input.trim().is_empty() {
                    let line = ins.comment_line_input.trim().parse::<u32>().unwrap_or(0);
                    arr.push(json!({
                        "line": line,
                        "quote": ins.comment_quote_input.trim(),
                        "text": ins.comment_text_input.trim(),
                    }));
                    ins.comment_text_input.clear();
                }
                arr
            };

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    "Proceed 通过执行",
                    tp.semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !inspector.artifact_review_busy
                {
                    let comments = build_comments_payload(inspector);
                    inspector.artifact_review_busy = true;
                    api.review_artifact_full(
                        art.artifact_id.clone(),
                        "proceed".to_string(),
                        comments,
                        session_id.map(str::to_string),
                    );
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    "提交批注",
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !inspector.artifact_review_busy
                {
                    let comments = build_comments_payload(inspector);
                    inspector.artifact_review_busy = true;
                    api.review_artifact_full(
                        art.artifact_id.clone(),
                        "comment".to_string(),
                        comments,
                        session_id.map(str::to_string),
                    );
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::Error),
                    "退回修改",
                    tp.semantic_err,
                    false,
                    elapsed,
                )
                .clicked()
                    && !inspector.artifact_review_busy
                {
                    let comments = build_comments_payload(inspector);
                    inspector.artifact_review_busy = true;
                    api.review_artifact_full(
                        art.artifact_id.clone(),
                        "reject".to_string(),
                        comments,
                        session_id.map(str::to_string),
                    );
                }
            });
        });
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 2: Code Diff 红绿双栏 / 统一视图对比
// ═════════════════════════════════════════════════════════════════════════════

fn render_diff_tab(ui: &mut Ui, inspector: &mut RightInspectorState, _elapsed: f32) {
    let tp = active_palette();

    ui.horizontal(|ui| {
        ui.label(bold_text(
            "Code Diff 审阅视图",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if interactive_chip(
                ui,
                &tp,
                if inspector.diff_side_by_side {
                    "双栏模式"
                } else {
                    "统一模式"
                },
                true,
                tp.semantic_ok,
            )
            .clicked()
            {
                inspector.diff_side_by_side = !inspector.diff_side_by_side;
            }
        });
    });
    ui.add_space(6.0);

    // 优先使用当前选中的 diff 类 Artifact，否则允许用户粘贴 unified diff 审阅
    let artifact_diff = inspector
        .active_artifact
        .as_ref()
        .and_then(|a| {
            let txt = a.content.as_deref()?;
            if a.kind.eq_ignore_ascii_case("diff")
                || txt.contains("\n@@ ")
                || txt.starts_with("--- ")
            {
                Some(txt)
            } else {
                None
            }
        })
        .or_else(|| {
            inspector.artifacts.iter().find_map(|a| {
                let txt = a.content.as_deref()?;
                if a.kind.eq_ignore_ascii_case("diff") || txt.contains("\n@@ ") {
                    Some(txt)
                } else {
                    None
                }
            })
        });

    let diff_source = artifact_diff.unwrap_or(inspector.diff_custom_text.as_str());

    if diff_source.trim().is_empty() {
        ui.label(
            RichText::new("暂无 Diff 产物，可在下方直接粘贴 Unified Diff 实时红绿双栏审阅：")
                .size(type_scale::MICRO)
                .color(tp.text_muted),
        );
        ui.add_space(4.0);
        ui.add_sized(
            vec2(ui.available_width().max(160.0), 110.0),
            TextEdit::multiline(&mut inspector.diff_custom_text)
                .font(FontId::monospace(type_scale::MICRO))
                .hint_text("--- a/file.rs\n+++ b/file.rs\n@@ -1,2 +1,2 @@\n-old line\n+new line"),
        );
        return;
    }

    let add_bg = palette::mix_color(
        tp.surface_1,
        tp.semantic_ok,
        if tp.is_light { 0.14 } else { 0.18 },
        235,
    );
    let del_bg = palette::mix_color(
        tp.surface_1,
        tp.semantic_err,
        if tp.is_light { 0.14 } else { 0.18 },
        235,
    );
    let hunk_bg = palette::mix_color(tp.surface_2, tp.accent_secondary, 0.14, 235);

    ScrollArea::both()
        .id_salt("inspector_code_diff_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if inspector.diff_side_by_side {
                let mut left_rows: Vec<(Option<u32>, &str, Color32, Color32)> = Vec::new();
                let mut right_rows: Vec<(Option<u32>, &str, Color32, Color32)> = Vec::new();
                let mut lno = 1u32;
                let mut rno = 1u32;
                for line in diff_source.lines() {
                    if line.starts_with("@@") || line.starts_with("---") || line.starts_with("+++")
                    {
                        left_rows.push((None, line, hunk_bg, tp.accent_secondary));
                        right_rows.push((None, line, hunk_bg, tp.accent_secondary));
                    } else if let Some(body) = line.strip_prefix('-') {
                        left_rows.push((Some(lno), body, del_bg, tp.semantic_err));
                        right_rows.push((None, "", Color32::TRANSPARENT, tp.text_muted));
                        lno += 1;
                    } else if let Some(body) = line.strip_prefix('+') {
                        left_rows.push((None, "", Color32::TRANSPARENT, tp.text_muted));
                        right_rows.push((Some(rno), body, add_bg, tp.semantic_ok));
                        rno += 1;
                    } else {
                        let body = line.strip_prefix(' ').unwrap_or(line);
                        left_rows.push((Some(lno), body, Color32::TRANSPARENT, tp.text_primary));
                        right_rows.push((Some(rno), body, Color32::TRANSPARENT, tp.text_primary));
                        lno += 1;
                        rno += 1;
                    }
                }

                ui.columns(2, |cols| {
                    cols[0].label(bold_text(
                        "改动前 (Removed)",
                        type_scale::MICRO,
                        tp.semantic_err,
                    ));
                    cols[1].label(bold_text(
                        "改动后 (Added)",
                        type_scale::MICRO,
                        tp.semantic_ok,
                    ));
                    // 窄右翼逐行 Diff：固定行高 + 单行截断，保证左右两列逐行严格对齐。
                    let row_h = crate::theme::scaled_px(type_scale::MICRO) + 4.0;
                    for (&(ln, lt, lbg, lfg), &(rn, rt, rbg, rfg)) in
                        left_rows.iter().zip(right_rows.iter())
                    {
                        Frame::NONE
                            .fill(lbg)
                            .inner_margin(Margin::symmetric(4, 1))
                            .show(&mut cols[0], |ui| {
                                let pre = ln
                                    .map(|n| format!("{n:>3} "))
                                    .unwrap_or_else(|| "    ".to_string());
                                let full = format!("{pre}{lt}");
                                ui.set_min_height(row_h);
                                ui.add(
                                    egui::Label::new(mono_meta(&full, type_scale::MICRO, lfg))
                                        .truncate(),
                                )
                                .on_hover_text(&full);
                            });
                        Frame::NONE
                            .fill(rbg)
                            .inner_margin(Margin::symmetric(4, 1))
                            .show(&mut cols[1], |ui| {
                                let pre = rn
                                    .map(|n| format!("{n:>3} "))
                                    .unwrap_or_else(|| "    ".to_string());
                                let full = format!("{pre}{rt}");
                                ui.set_min_height(row_h);
                                ui.add(
                                    egui::Label::new(mono_meta(&full, type_scale::MICRO, rfg))
                                        .truncate(),
                                )
                                .on_hover_text(&full);
                            });
                    }
                });
            } else {
                for (idx, line) in diff_source.lines().enumerate() {
                    let (bg, fg) = if line.starts_with("@@")
                        || line.starts_with("---")
                        || line.starts_with("+++")
                    {
                        (hunk_bg, tp.accent_secondary)
                    } else if line.starts_with('+') {
                        (add_bg, tp.semantic_ok)
                    } else if line.starts_with('-') {
                        (del_bg, tp.semantic_err)
                    } else {
                        (Color32::TRANSPARENT, tp.text_primary)
                    };
                    Frame::NONE
                        .fill(bg)
                        .inner_margin(Margin::symmetric(6, 1))
                        .show(ui, |ui| {
                            ui.label(mono_meta(
                                format!("{:>3}  {line}", idx + 1),
                                type_scale::MICRO,
                                fg,
                            ));
                        });
                }
            }
        });
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 3: 画廊媒体（单击即开 + 滚轮缩放 0.25x..5x + 拖拽平移 + A/B 卷帘对比）
// ═════════════════════════════════════════════════════════════════════════════

fn render_media_tab(
    ui: &mut Ui,
    inspector: &mut RightInspectorState,
    gallery: &[MediaGalleryItem],
) -> Option<(String, bool)> {
    let tp = active_palette();
    let mut toast = None;

    if gallery.is_empty() {
        Frame::NONE
            .fill(tp.surface_1)
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("当前对话暂无图像资产。粘贴或拖入图片、或在消息流中单击任意内嵌图片，即可在此滚轮缩放、拖拽细看或 A/B 卷帘对比。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            });
        return None;
    }

    inspector.media_selected_idx = inspector.media_selected_idx.min(gallery.len().saturating_sub(1));
    let Some(active_item) = gallery.get(inspector.media_selected_idx) else {
        return None;
    };

    // 顶栏工具条：缩放倍率 + 复位 + 复制信息 + A/B 卷帘开关
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        semantic_badge(
            ui,
            &tp,
            &format!("{:.0}%", inspector.media_zoom * 100.0),
            tp.accent_highlight,
        );
        if crate::ui_kit::micro_pill_button(ui, "1:1 复位", tp.accent_secondary, false).clicked()
        {
            inspector.media_zoom = 1.0;
            inspector.media_pan = Vec2::ZERO;
        }
        if crate::ui_kit::micro_pill_button(ui, "复制信息", tp.text_secondary, false).clicked()
        {
            ui.ctx().copy_text(active_item.copy_hint.clone());
            toast = Some(("已复制图像路径 / 元信息".to_string(), true));
        }
        if gallery.len() >= 2 {
            if interactive_chip(
                ui,
                &tp,
                "A/B 卷帘对比",
                inspector.media_ab_compare,
                tp.accent_primary,
            )
            .clicked()
            {
                inspector.media_ab_compare = !inspector.media_ab_compare;
                if inspector.media_ab_other_idx == inspector.media_selected_idx
                    || inspector.media_ab_other_idx >= gallery.len()
                {
                    inspector.media_ab_other_idx =
                        (inspector.media_selected_idx + 1) % gallery.len();
                }
            }
        }
    });
    ui.add_space(6.0);

    // 主画布区（支持滚轮缩放与鼠标拖拽平移）
    let canvas_w = ui.available_width().max(220.0);
    let canvas_h = (ui.available_height() - 110.0).clamp(200.0, 460.0);
    let (canvas_rect, resp) =
        ui.allocate_exact_size(vec2(canvas_w, canvas_h), Sense::click_and_drag());

    ui.painter().rect_filled(
        canvas_rect,
        CornerRadius::same(tp.chip_radius()),
        palette::mix_color(tp.bg_deep, tp.surface_1, 0.35, 240),
    );

    if resp.hovered() {
        let scroll_y = ui.ctx().input(|i| i.raw_scroll_delta.y);
        if scroll_y.abs() > 0.1 {
            let factor = if scroll_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
            inspector.media_zoom = (inspector.media_zoom * factor).clamp(0.25, 5.0);
        }
    }
    if resp.dragged() {
        if inspector.media_ab_compare {
            if let Some(pos) = resp.interact_pointer_pos() {
                inspector.media_ab_split =
                    ((pos.x - canvas_rect.left()) / canvas_rect.width().max(1.0)).clamp(0.05, 0.95);
            }
        } else {
            inspector.media_pan += resp.drag_delta();
        }
    }

    let img_w = active_item.size[0].max(1) as f32;
    let img_h = active_item.size[1].max(1) as f32;
    let fit_scale = ((canvas_rect.width() - 16.0) / img_w)
        .min((canvas_rect.height() - 16.0) / img_h)
        .max(0.05);
    let draw_sz = vec2(
        img_w * fit_scale * inspector.media_zoom,
        img_h * fit_scale * inspector.media_zoom,
    );
    let draw_rect = Rect::from_center_size(canvas_rect.center() + inspector.media_pan, draw_sz);

    let inner_canvas = canvas_rect.shrink(1.0);
    let paint_zoomed_clipped =
        |painter: &egui::Painter, clip_box: Rect, tex_id: TextureId, rounding: f32| {
            let vis = draw_rect.intersect(clip_box);
            if vis.width() < 1.0 || vis.height() < 1.0 {
                return;
            }
            let dw = draw_rect.width().max(1.0);
            let dh = draw_rect.height().max(1.0);
            let u0 = ((vis.left() - draw_rect.left()) / dw).clamp(0.0, 1.0);
            let u1 = ((vis.right() - draw_rect.left()) / dw).clamp(0.0, 1.0);
            let v0 = ((vis.top() - draw_rect.top()) / dh).clamp(0.0, 1.0);
            let v1 = ((vis.bottom() - draw_rect.top()) / dh).clamp(0.0, 1.0);
            if u1 > u0 && v1 > v0 {
                paint_rounded_image(
                    painter,
                    vis,
                    tex_id,
                    Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
                    rounding,
                    Color32::WHITE,
                );
            }
        };

    let clip_p = ui.painter().with_clip_rect(inner_canvas);
    let media_r = if tp.use_chamfer { 3.0 } else { 9.0 };
    if inspector.media_ab_compare && gallery.len() >= 2 {
        let other_idx = inspector.media_ab_other_idx.min(gallery.len().saturating_sub(1));
        let Some(other) = gallery.get(other_idx) else {
            return toast;
        };
        let split_x = inner_canvas.left() + inner_canvas.width() * inspector.media_ab_split;
        // 左侧 A 图（UV 精确裁切 + 真圆角防刺穿）
        let left_clip = Rect::from_min_max(inner_canvas.min, pos2(split_x, inner_canvas.bottom()));
        paint_zoomed_clipped(&clip_p, left_clip, active_item.tex_id, media_r);
        // 右侧 B 图（UV 精确裁切 + 真圆角防刺穿）
        let right_clip = Rect::from_min_max(pos2(split_x, inner_canvas.top()), inner_canvas.max);
        paint_zoomed_clipped(&clip_p, right_clip, other.tex_id, media_r);
        // 卷帘中分线与拖拽手柄
        clip_p.line_segment(
            [
                pos2(split_x, inner_canvas.top()),
                pos2(split_x, inner_canvas.bottom()),
            ],
            Stroke::new(2.0_f32, tp.accent_highlight),
        );
        clip_p.circle_filled(
            pos2(split_x, inner_canvas.center().y),
            10.0,
            tp.bg_glass_strong,
        );
        clip_p.circle_stroke(
            pos2(split_x, inner_canvas.center().y),
            10.0,
            Stroke::new(1.5_f32, tp.accent_highlight),
        );
    } else {
        paint_zoomed_clipped(&clip_p, inner_canvas, active_item.tex_id, media_r);
    }

    ui.painter().rect_stroke(
        canvas_rect,
        CornerRadius::same(tp.chip_radius()),
        Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 190)),
        StrokeKind::Inside,
    );

    ui.add_space(6.0);
    ui.label(mono_meta(
        format!(
            "{} · {}x{} · {}",
            active_item.label, active_item.size[0], active_item.size[1], active_item.source_desc
        ),
        type_scale::MICRO,
        tp.text_secondary,
    ));

    // 底部缩略图胶片条
    ui.add_space(6.0);
    ScrollArea::horizontal()
        .id_salt("inspector_media_filmstrip")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (idx, item) in gallery.iter().enumerate() {
                    let is_sel = idx == inspector.media_selected_idx;
                    let (r, rresp) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::click());
                    if rresp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    paint_rounded_image(
                        ui.painter(),
                        r,
                        item.tex_id,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        7.0,
                        Color32::WHITE,
                    );
                    let bd = if is_sel {
                        Stroke::new(2.0_f32, tp.accent_highlight)
                    } else {
                        Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 160))
                    };
                    ui.painter()
                        .rect_stroke(r, CornerRadius::same(7), bd, StrokeKind::Inside);
                    if rresp.clicked() {
                        inspector.media_selected_idx = idx;
                        inspector.media_zoom = 1.0;
                        inspector.media_pan = Vec2::ZERO;
                    }
                }
            });
        });

    toast
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 4: 无框 30% 落地活体陪伴舞台（2K 右焦实景 + StageController 追视互动 + 底部 88px 悬停微控浮条）
// ═════════════════════════════════════════════════════════════════════════════

fn render_soulrig_wide_stage_tab(
    ui: &mut Ui,
    chat_snapshot: &ChatPanelState,
    latest_reply_text: Option<&str>,
    companion: Option<&mut ChatCompanionContext<'_>>,
    elapsed: f32,
) -> (Option<(String, bool)>, bool) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let mut toast_out = None;
    let mut open_floating = false;

    let Some(comp) = companion else {
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.label(
                RichText::new("灵境舞台上下文未挂载")
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
            );
        });
        return (None, false);
    };

    // 纯白极简低功耗模式：物理跳过 2K 背景图、SoulRig GL 与 .microrig 活体渲染，呈现清爽极简状态卡片
    if crate::theme::is_low_power_lite_mode() {
        Frame::NONE
            .fill(tp.surface_0)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    Frame::NONE
                        .fill(tp.surface_1)
                        .stroke(Stroke::new(1.0_f32, tp.border_glass))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(16, 14))
                        .show(ui, |ui| {
                            ui.set_max_width((ui.available_width() - 16.0).max(200.0));
                            ui.label(
                                RichText::new("纯白极简低功耗模式")
                                    .font(FontId::new(
                                        crate::theme::scaled_px(type_scale::SUBTITLE),
                                        crate::theme::bold_family_for(ui.ctx()),
                                    ))
                                    .color(tp.text_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(
                                    "已释放灵境活体模型与 2K/4K 大背景纹理，当前处于零显存、零模糊着色器、零粒子空转的省电流畅状态。",
                                )
                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                .color(tp.text_secondary),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(
                                    "如需查看活体舞台，随时可点击顶栏/底栏「极简省电」或前往主题中心一键切回华丽模式。",
                                )
                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                .color(tp.text_muted),
                            );
                        });
                });
            });
        return (None, false);
    }

    // 100% 占满右翼剩余全高作为无框通透落地舞台
    let stage_w = ui.available_width().max(220.0);
    let stage_h = ui.available_height().max(260.0);
    let (stage_rect, stage_resp) = ui.allocate_exact_size(vec2(stage_w, stage_h), Sense::click());
    // 提案 A：每帧精确注册 Chat 右翼 SoulRig 锚点矩形，供共享坐标镜头推移实时跟踪纠偏
    comp.live2d.last_registered_chat_wing_rect = Some(stage_rect);
    let stage_painter = ui.painter().with_clip_rect(stage_rect);

    // 实时眼珠追视：优先采样全局指针位置，即使在中栏打字也能温柔追视
    let global_hover = ui.ctx().input(|i| i.pointer.hover_pos());
    if let Some(pos) = stage_resp.hover_pos().or(global_hover) {
        let nx = ((pos.x - stage_rect.center().x) / (stage_rect.width().max(1.0) * 0.5))
            .clamp(-1.0, 1.0);
        let ny = ((pos.y - stage_rect.center().y) / (stage_rect.height().max(1.0) * 0.5))
            .clamp(-1.0, 1.0);
        comp.live2d.set_pointer_normalized(nx, ny);
    }

    // 1. 铺设当前主题 2K 实景背景（横向偏右焦点 focus_x = 0.72 裁切 + 极轻边缘暗角保护）
    if cur_theme == ThemeId::IonTide {
        if let Some(sea) = comp.live2d_bank.ion_scenery(ui.ctx(), false) {
            let uv = compute_cover_uv(stage_rect, sea.size(), 0.36, 0.40);
            if crate::ion::active(&tp) {
                paint_rounded_image(
                    &stage_painter,
                    stage_rect,
                    sea.id(),
                    uv,
                    19.,
                    Color32::WHITE,
                );
                stage_painter.rect_stroke(
                    stage_rect,
                    CornerRadius::same(19),
                    Stroke::new(0.82_f32, palette::with_alpha(tp.specular_rim, 61)),
                    StrokeKind::Inside,
                );
            } else {
                stage_painter.image(sea.id(), stage_rect, uv, Color32::WHITE);
            }
        } else {
            crate::ui_kit::paint_ion_sky(&stage_painter, stage_rect, false);
        }
    } else if let Some(bg_tex) = comp.live2d_bank.backdrop_for_theme(cur_theme) {
        let uv = compute_cover_uv(stage_rect, bg_tex.size(), 0.72, 0.45);
        let bg_tint = if tp.is_light {
            Color32::from_rgba_unmultiplied(255, 255, 255, 245)
        } else {
            Color32::from_rgba_unmultiplied(245, 248, 255, 242)
        };
        stage_painter.image(bg_tex.id(), stage_rect, uv, bg_tint);

        // 极轻上下边缘保护渐隐 + 液态玻璃主题左侧柔化接缝
        let top_h = (stage_rect.height() * 0.14).min(76.0);
        let bot_h = (stage_rect.height() * 0.18).min(112.0);
        let edge_base = if tp.is_light {
            tp.surface_0
        } else {
            tp.bg_deep
        };
        let top_alpha = if tp.is_light { 52u8 } else { 118u8 };
        let bot_alpha = if tp.is_light { 44u8 } else { 132u8 };
        paint_vertical_gradient_strip(
            &stage_painter,
            Rect::from_min_size(stage_rect.min, vec2(stage_rect.width(), top_h)),
            palette::with_alpha(edge_base, top_alpha),
            palette::with_alpha(edge_base, 0),
        );
        paint_vertical_gradient_strip(
            &stage_painter,
            Rect::from_min_max(
                pos2(stage_rect.left(), stage_rect.bottom() - bot_h),
                stage_rect.right_bottom(),
            ),
            palette::with_alpha(edge_base, 0),
            palette::with_alpha(edge_base, bot_alpha),
        );
        if matches!(
            cur_theme,
            ThemeId::SpatialAstralStudy
                | ThemeId::AbyssalBiolume
                | ThemeId::AstrolabeLattice
                | ThemeId::GoldenDuskStudy
                | ThemeId::GeminiStarcat
                | ThemeId::P3rReload
                | ThemeId::HorizonVoid
        ) {
            let left_fade_w = 24.0_f32.min(stage_rect.width() * 0.12);
            paint_horizontal_gradient_strip(
                &stage_painter,
                Rect::from_min_size(stage_rect.min, vec2(left_fade_w, stage_rect.height())),
                palette::with_alpha(tp.bg_deep, 96),
                palette::with_alpha(tp.bg_deep, 0),
            );
        }
    } else if cur_theme == ThemeId::EndfieldIndustrial {
        crate::soul_gfx::paint_endfield_industrial_backdrop(
            &stage_painter,
            stage_rect,
            &tp,
            false,
            false,
        );
    } else {
        // 无 2K 背景资产时的主题氛围底光优雅回退
        crate::ui_kit::paint_ambient_panel_backdrop(
            &stage_painter,
            stage_rect,
            tp.accent_primary,
            elapsed,
        );
    }

    // 2. 活体演员 3 级渲染优先级：SoulRig > StageController(.microrig/微动) > Live2D 3:4 贴底回退
    // 提案 A 防重影：当置顶共享镜头推移层 (`hero_morph_overlay_active`) 处于活跃期时，跳过槽内立绘绘制
    let mut painted = false;
    let mut hit_draw_rect = stage_rect;

    if !comp.live2d.hero_morph_overlay_active {
        if comp.soulrig.is_render_active() {
            painted = comp.soulrig.paint_gl_pip(
                &stage_painter,
                comp.frame_id,
                stage_rect,
                stage_rect,
                comp.live2d,
                comp.dt,
            );
        }

        if !painted {
            if let Some(stage_ctrl) = comp.stage_ctrl.as_deref_mut() {
                let aff_input = StageAffectiveInput::from_live2d(
                    comp.frame_id.max(1),
                    comp.dt,
                    comp.live2d,
                    chat_snapshot.affective.current_state(),
                    chat_snapshot.affective.current_modulation(),
                    chat_snapshot.zen_mode,
                    &tp,
                    BottomFeather::NONE,
                );
                stage_ctrl.sync_companion_input(&aff_input);
                hit_draw_rect = stage_ctrl.compute_grounded_draw_rect(stage_rect, 0.0);
                painted = stage_ctrl.paint_companion_stage(
                    &stage_painter,
                    stage_rect,
                    BottomFeather::NONE,
                );
            }
        }

        if !painted {
            if let Some(tex) = comp.live2d_bank.texture_for_action(comp.live2d.action) {
                let sz = tex.size();
                let contain_rect = compute_grounded_contain_rect(
                    stage_rect,
                    sz[0].max(1) as u32,
                    sz[1].max(1) as u32,
                    0.0,
                    0.0,
                );
                hit_draw_rect = contain_rect;
                stage_painter.image(
                    tex.id(),
                    contain_rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                stage_painter.text(
                    stage_rect.center(),
                    Align2::CENTER_CENTER,
                    "灵境舞台已就绪",
                    FontId::proportional(crate::theme::scaled_px(type_scale::CAPTION)),
                    tp.text_muted,
                );
            }
        }
    }

    // 语音播报态：顶部极简灵动光丝（不套厚重边框）
    let speaking = comp.soulrig.is_voice_playing()
        || comp.soulrig.lip_level() > 0.08
        || comp.live2d.mouth_val > 0.08;
    if speaking {
        let pulse = crate::ui_motion::motion_pulse(elapsed as f64, 5.2);
        let bar_w = stage_rect.width() * (0.45 + 0.35 * pulse);
        let bar = Rect::from_center_size(
            pos2(stage_rect.center().x, stage_rect.top() + 1.5),
            vec2(bar_w, 2.2),
        );
        stage_painter.rect_filled(
            bar,
            CornerRadius::same(1),
            palette::with_alpha(tp.accent_primary, (155.0 + 95.0 * pulse) as u8),
        );
    }

    // 3. 底部 88px 悬停微控浮条（平时 0 按钮遮挡立绘！）
    let hot_zone = Rect::from_min_max(
        pos2(
            stage_rect.left(),
            (stage_rect.bottom() - 88.0).max(stage_rect.top()),
        ),
        stage_rect.right_bottom(),
    );
    let in_hot_zone = global_hover.is_some_and(|p| hot_zone.contains(p));
    let dock_alpha = crate::ui_motion::animate_bool(
        ui.ctx(),
        Id::new("soulrig_stage_bottom_dock_alpha"),
        in_hot_zone,
        0.18,
    );

    let mut dock_consumed_click = false;
    if dock_alpha > 0.02 {
        let dock_w = (stage_rect.width() - 28.0).clamp(186.0, 264.0);
        let dock_h = 34.0_f32;
        let slide_y = (1.0 - dock_alpha) * 10.0;
        let dock_rect = Rect::from_center_size(
            pos2(stage_rect.center().x, stage_rect.bottom() - 26.0 + slide_y),
            vec2(dock_w, dock_h),
        );

        let mut st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.use_chamfer {
                0.0
            } else if tp.is_light {
                6.0
            } else {
                17.0
            }),
            Some(palette::with_alpha(
                tp.bg_glass_strong,
                ((if tp.is_light { 232.0 } else { 206.0 }) * dock_alpha) as u8,
            )),
            Some(tp.accent_primary),
            None,
            true,
            global_hover,
        );
        st.border_color = palette::with_alpha(
            st.border_color,
            (st.border_color.a() as f32 * dock_alpha) as u8,
        );
        st.shadow_color = palette::with_alpha(
            st.shadow_color,
            (st.shadow_color.a() as f32 * dock_alpha) as u8,
        );
        st = st.with_outer_l1_glass(&tp);
        if dock_alpha < 0.995 {
            st.refraction_strength *= dock_alpha;
        }
        soul_gfx::paint_sdf_surface(&stage_painter, dock_rect, &st);

        let btn_specs: [(&str, Color32, bool); 3] = [
            (
                if comp.soulrig.is_voice_playing() || comp.soulrig.is_tts_busy() {
                    "播报中"
                } else {
                    "试声"
                },
                tp.accent_primary,
                comp.soulrig.is_voice_playing() || comp.soulrig.is_tts_busy(),
            ),
            (
                if comp.floating_open {
                    "已悬浮"
                } else {
                    "悬浮"
                },
                tp.accent_highlight,
                comp.floating_open,
            ),
            ("摸头", tp.accent_secondary, false),
        ];
        let inner = dock_rect.shrink2(vec2(6.0, 4.0));
        let gap = 5.0_f32;
        let each_w = ((inner.width() - gap * 2.0) / 3.0).max(48.0);
        for (idx, (lbl, accent, is_active)) in btn_specs.into_iter().enumerate() {
            let bx = inner.left() + idx as f32 * (each_w + gap);
            let brect = Rect::from_min_size(pos2(bx, inner.top()), vec2(each_w, inner.height()));
            let bresp = ui.interact(
                brect,
                Id::new(("soulrig_hover_dock_btn", idx)),
                Sense::click(),
            );
            if bresp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            paint_themed_control_surface(
                &stage_painter,
                brect,
                &tp,
                ControlRole::SubtleTab,
                palette::with_alpha(accent, (255.0 * dock_alpha) as u8),
                is_active,
                bresp.hovered(),
                None,
            );
            let fg = if is_active || bresp.hovered() {
                if tp.is_light {
                    accent
                } else {
                    tp.text_primary
                }
            } else {
                tp.text_secondary
            };
            stage_painter.text(
                brect.center(),
                Align2::CENTER_CENTER,
                lbl,
                FontId::proportional(type_scale::MICRO + 0.5),
                palette::with_alpha(fg, (255.0 * dock_alpha) as u8),
            );
            if bresp.clicked() {
                dock_consumed_click = true;
                match idx {
                    0 => {
                        let sample =
                            latest_reply_text.unwrap_or("AgentSoul 灵境伴侣已就位，随时为你守候。");
                        match comp.soulrig.start_voice_test(Some(sample)) {
                            Ok(()) => {
                                toast_out = Some(("正在合成并播放回复语音".to_string(), true));
                            }
                            Err(e) => {
                                toast_out = Some((format!("语音朗读不可用: {e}"), false));
                            }
                        }
                    }
                    1 => {
                        open_floating = true;
                    }
                    _ => {
                        let mut triggered_msg: Option<String> = None;
                        if let Some(stage_ctrl) = comp.stage_ctrl.as_deref_mut() {
                            if let Some(hit) = stage_ctrl.hit_test_and_interact(0.50, 0.22) {
                                triggered_msg = hit.whisper;
                            } else {
                                let _ = stage_ctrl.trigger_motion("head_pat");
                            }
                        }
                        if comp.soulrig.is_render_active() {
                            let _ = comp.soulrig.play_motion("shy_fidget");
                        }
                        comp.live2d.set_action(Live2DAction::Happy);
                        let whisper = triggered_msg
                            .unwrap_or_else(|| "轻轻摸了摸头，眼眸弯成了月牙。".to_string());
                        comp.live2d.speak(whisper.clone(), 3.0);
                        toast_out = Some((whisper, true));
                    }
                }
            }
        }
    }

    // 4. 立绘直接点击交互（精确基于 hit_draw_rect 归一化 [0.0, 1.0]，避开底部微控浮条点击）
    if stage_resp.clicked() && !dock_consumed_click {
        if let Some(pos) = stage_resp.interact_pointer_pos() {
            let nx =
                ((pos.x - hit_draw_rect.left()) / hit_draw_rect.width().max(1.0)).clamp(0.0, 1.0);
            let ny =
                ((pos.y - hit_draw_rect.top()) / hit_draw_rect.height().max(1.0)).clamp(0.0, 1.0);
            let mut handled = false;
            if comp.soulrig.is_render_active() {
                if let Some(outcome) = comp.soulrig.interact_manifest_at(nx, ny) {
                    comp.live2d.speak(outcome.whisper.clone(), 3.2);
                    toast_out = Some((outcome.whisper, true));
                    handled = true;
                }
            }
            if !handled {
                if let Some(stage_ctrl) = comp.stage_ctrl.as_deref_mut() {
                    if let Some(outcome) = stage_ctrl.hit_test_and_interact(nx, ny) {
                        comp.live2d.set_action(Live2DAction::Happy);
                        if let Some(w) = outcome.whisper {
                            comp.live2d.speak(w.clone(), 3.2);
                            toast_out = Some((w, true));
                        }
                        handled = true;
                    } else if ny <= 0.36 {
                        let _ = stage_ctrl.trigger_motion("head_pat");
                        comp.live2d.set_action(Live2DAction::Happy);
                        let w = "发梢微微晃动了一下。".to_string();
                        comp.live2d.speak(w.clone(), 2.6);
                        toast_out = Some((w, true));
                        handled = true;
                    }
                }
            }
            if !handled {
                comp.live2d.set_action(Live2DAction::Happy);
            }
        }
    }

    (toast_out, open_floating)
}

fn paint_vertical_gradient_strip(
    painter: &egui::Painter,
    rect: Rect,
    top_col: Color32,
    bot_col: Color32,
) {
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    let tl = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_top(),
        uv: egui::epaint::WHITE_UV,
        color: top_col,
    });
    let tr = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_top(),
        uv: egui::epaint::WHITE_UV,
        color: top_col,
    });
    let br = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: bot_col,
    });
    let bl = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: bot_col,
    });
    mesh.add_triangle(tl, tr, br);
    mesh.add_triangle(tl, br, bl);
    painter.add(Shape::mesh(mesh));
}

fn paint_horizontal_gradient_strip(
    painter: &egui::Painter,
    rect: Rect,
    left_col: Color32,
    right_col: Color32,
) {
    if rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    let tl = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_top(),
        uv: egui::epaint::WHITE_UV,
        color: left_col,
    });
    let tr = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_top(),
        uv: egui::epaint::WHITE_UV,
        color: right_col,
    });
    let br = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: right_col,
    });
    let bl = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_bottom(),
        uv: egui::epaint::WHITE_UV,
        color: left_col,
    });
    mesh.add_triangle(tl, tr, br);
    mesh.add_triangle(tl, br, bl);
    painter.add(Shape::mesh(mesh));
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 5: 引擎遥测（融合 Powertools 128 粒子 Orb & 额度 + 99% 前缀缓存环 + 星枢 6 槽位 + 子任务树 + 工具轨迹）
// ═════════════════════════════════════════════════════════════════════════════

#[allow(clippy::too_many_arguments)]
fn render_telemetry_tab(
    ui: &mut Ui,
    api: &ApiHub,
    inspector: &mut RightInspectorState,
    chat_snapshot: &ChatPanelState,
    session_id: Option<&str>,
    cache_snap: Option<&CacheTelemetrySnapshot>,
    six_slots: Option<&SixSlotBreakdown>,
    context_vitals: Option<&ContextVitalsResponse>,
    engine_snap: Option<&SessionEngineSnapshot>,
    tool_trace: &[ToolTraceEntry],
    companion: Option<&mut ChatCompanionContext<'_>>,
    elapsed: f32,
) -> Option<PowertoolsNav> {
    let tp = active_palette();
    let mut pt_nav = None;

    ScrollArea::vertical()
        .id_salt("inspector_telemetry_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 1. 嵌入原 Powertools 概览体（128 粒子状态球 / 子智能体 / 后台任务 / 任务进度 / 额度 / 打开完整仪表盘）
            if let Some(comp) = companion {
                if let Some(pt) = comp.powertools.as_deref_mut() {
                    if let Some(nav) = pt.render_embedded_telemetry(ui, chat_snapshot) {
                        pt_nav = Some(nav);
                    }
                    ui.add_space(10.0);
                }
            }

            // 2. 99% 前缀缓存遥测环
            ui.horizontal(|ui| {
                ui.label(bold_text(
                    "99% 前缀缓存遥测",
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(sid) = session_id {
                        if crate::ui_kit::micro_pill_button(
                            ui,
                            "刷新引擎",
                            tp.accent_secondary,
                            false,
                        )
                        .clicked()
                        {
                            api.fetch_harness_engine(sid.to_string());
                        }
                    }
                });
            });
            ui.add_space(5.0);

            let cache_slot = ui.painter().add(Shape::Noop);
            let cache_inner = Frame::NONE.inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if let Some(snap) = cache_snap {
                    let ratio = snap
                        .cache_hit_ratio
                        .unwrap_or(snap.prefix_match_ratio)
                        .clamp(0.0, 1.0) as f32;
                    let col = if snap.prefix_stable && ratio >= 0.85 {
                        tp.semantic_ok
                    } else if ratio >= 0.5 {
                        tp.semantic_warn
                    } else {
                        tp.semantic_err
                    };
                    ui.horizontal(|ui| {
                        let (rr, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            rr.center(),
                            28.0,
                            ratio,
                            col,
                            4.5,
                            "命中",
                            &format!("{:.0}%", ratio * 100.0),
                        );
                        ui.vertical(|ui| {
                            semantic_badge(
                                ui,
                                &tp,
                                if snap.prefix_stable {
                                    "前缀已锁定"
                                } else {
                                    "前缀已重建"
                                },
                                col,
                            );
                            ui.add_space(3.0);
                            ui.label(mono_meta(
                                format!(
                                    "读缓存 {} · 写缓存 {} · 匹配 {}",
                                    snap.cache_read_tokens,
                                    snap.cache_write_tokens,
                                    snap.prefix_match_tokens
                                ),
                                type_scale::MICRO,
                                tp.text_secondary,
                            ));
                        });
                    });
                } else {
                    ui.label(
                        RichText::new("等待首轮对话完成缓存遥测采样...")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                }
            });
            let cache_style = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.surface_1),
                Some(tp.accent_secondary),
                None,
                false,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                cache_slot,
                cache_inner.response.rect,
                &cache_style,
            );

            ui.add_space(10.0);

            if let Some(vitals) = context_vitals {
                if let Some(slots) = &vitals.six_slots {
                    let eff = slots.effective_slots();
                    ui.label(bold_text("六槽令牌分布", type_scale::CAPTION, tp.text_primary));
                    ui.add_space(4.0);
                    let values = [
                        eff.system,
                        eff.tools,
                        eff.static_skeleton,
                        eff.history,
                        eff.dynamic_tail,
                        eff.memory,
                    ];
                    let total = slots.budget_tokens.max(1) as f32;
                    let motion = crate::theme::active_motion_mode();
                    let spring_id = Id::new(("telemetry_six_slots", session_id.unwrap_or("none")));
                    let mut smooth = ui.ctx().data(|d| d.get_temp::<[crate::ui_motion::SpringState; 6]>(spring_id))
                        .unwrap_or_else(|| std::array::from_fn(|idx| {
                            let initial = values[idx] as f32 / total;
                            let mut spring = crate::ui_motion::SpringState::new(initial, initial, crate::ui_motion::SpringConfig::SNAPPY_TAB);
                            spring.snap(initial); spring
                        }));
                    let mut spring_active = false;
                    for (idx, spring) in smooth.iter_mut().enumerate() {
                        spring.set_target(values[idx] as f32 / total);
                        if motion == crate::theme::MotionMode::Full {
                            spring_active |= spring.step_with_mode(ui.input(|i| i.stable_dt).clamp(0.0, 0.05), motion);
                        } else { spring.snap(values[idx] as f32 / total); }
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(spring_id, smooth));
                    if spring_active { ui.ctx().request_repaint(); }
                    let colors = [
                        tp.accent_primary,
                        tp.accent_secondary,
                        tp.accent_highlight,
                        tp.semantic_ok,
                        tp.accent_warm,
                        tp.semantic_warn,
                    ];
                    let names = ["系统", "工具", "静态骨架", "历史", "动态包尾", "记忆"];
                    let bar_w = ui.available_width().max(1.0);
                    let (bar, _) = ui.allocate_exact_size(vec2(bar_w, 14.0), Sense::hover());
                    ui.painter().rect_filled(bar, 3.0, tp.surface_3);
                    let mut x = bar.left();
                    for (spring, color) in smooth.iter().zip(colors) {
                        let width = (bar.width() * spring.value)
                            .clamp(0.0, (bar.right() - x).max(0.0));
                        if width > 0.0 {
                            ui.painter().rect_filled(
                                Rect::from_min_size(pos2(x, bar.top()), vec2(width, bar.height())),
                                2.0,
                                color,
                            );
                        }
                        x += width;
                    }
                    let boundary_ratio = if slots.prefix_cache_boundary.locked_budget_ratio > 0.0 {
                        slots.prefix_cache_boundary.locked_budget_ratio
                    } else {
                        slots.prefix_cache_boundary.locked_prefix_ratio
                    };
                    let boundary_x =
                        bar.left() + bar.width() * boundary_ratio.clamp(0.0, 1.0) as f32;
                    ui.painter().line_segment(
                        [
                            pos2(boundary_x, bar.top() - 3.0),
                            pos2(boundary_x, bar.bottom() + 3.0),
                        ],
                        Stroke::new(1.5_f32, tp.text_primary),
                    );
                    let prism_y = bar.top() - 4.0;
                    let pulse = if chat_snapshot.streaming { 0.72 + 0.28 * (elapsed * 3.0).sin().abs() } else { 0.88 };
                    let diamond = vec![pos2(boundary_x, prism_y - 2.5), pos2(boundary_x + 2.5, prism_y), pos2(boundary_x, prism_y + 2.5), pos2(boundary_x - 2.5, prism_y)];
                    ui.painter().add(Shape::convex_polygon(diamond, palette::with_alpha(tp.accent_highlight, (245.0 * pulse) as u8), Stroke::new(0.6_f32, tp.text_primary)));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (idx, name) in names.iter().enumerate() {
                            ui.label(mono_meta(
                                format!("{name}:{}", values[idx]),
                                type_scale::MICRO,
                                colors[idx],
                            ));
                        }
                    });
                    ui.label(mono_meta(
                        format!(
                            "前缀锁定 {} tokens · {}",
                            slots.prefix_cache_boundary.locked_prefix_tokens,
                            slots
                                .prefix_cache_boundary
                                .prefix_cache_mode
                                .as_deref()
                                .unwrap_or("默认")
                        ),
                        type_scale::MICRO,
                        tp.text_secondary,
                    ));
                    ui.add_space(6.0);
                }
                if let Some(dsb) = &vitals.dsb_decision_summary {
                    ui.label(bold_text(
                        "dSB 三态打包决策",
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        render_decision_badge(
                            ui,
                            &format!("+1 全文 {}", dsb.counts.full),
                            tp.semantic_ok,
                        );
                        render_decision_badge(
                            ui,
                            &format!("0 门牌 {}", dsb.counts.pointer),
                            tp.accent_secondary,
                        );
                        render_decision_badge(
                            ui,
                            &format!("-1 警示 {}", dsb.counts.conflict_warning),
                            tp.semantic_warn,
                        );
                        render_decision_badge(
                            ui,
                            &format!("{}/{} tokens", dsb.used_tokens, dsb.budget_tokens),
                            tp.text_secondary,
                        );
                    });
                    egui::CollapsingHeader::new("dSB 三态打包决策明细")
                        .default_open(false)
                        .show(ui, |ui| {
                            for decision in &dsb.decisions {
                                let has_warn = decision
                                    .warning_line
                                    .as_deref()
                                    .is_some_and(|w| !w.trim().is_empty())
                                    || decision.state_code() == Some(-1);
                                let id_or_lbl = if !decision.id.is_empty() {
                                    decision.id.as_str()
                                } else if !decision.label.is_empty() {
                                    decision.label.as_str()
                                } else {
                                    "记忆项"
                                };
                                ui.label(mono_meta(
                                    format!(
                                        "{} · {} · {} tokens",
                                        id_or_lbl,
                                        decision.display_state(),
                                        decision.token_cost
                                    ),
                                    type_scale::MICRO,
                                    if has_warn {
                                        tp.semantic_warn
                                    } else {
                                        tp.text_secondary
                                    },
                                ));
                            }
                        });
                    ui.add_space(6.0);
                }
                egui::CollapsingHeader::new("换气时间轴 · 检查点时间旅行")
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if crate::ui_kit::micro_pill_button(ui, "刷新", tp.accent_secondary, false).clicked() {
                                if let Some(sid) = session_id { api.fetch_session_checkpoints(sid.to_string()); }
                            }
                            if crate::ui_kit::micro_pill_button(ui, "打书签", tp.accent_primary, false).clicked() {
                                if let Some(sid) = session_id { api.create_session_checkpoint(sid.to_string(), None, Some("manual".into())); }
                            }
                        });
                        if let Some(list) = &inspector.checkpoints {
                            for cp in &list.checkpoints {
                                let kind = if cp.is_auto_safety_snapshot { "安全快照" } else if cp.reason.as_deref().is_some_and(|r| r.contains("manual")) { "手动书签" } else { "换气点" };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(mono_meta(format!("{kind} · #{} · {} 帧 · {} tokens", cp.seq, cp.frame_count, cp.estimated_tokens), type_scale::MICRO, tp.text_secondary));
                                    if crate::ui_kit::micro_pill_button(ui, "对比当前", tp.accent_secondary, false).clicked() {
                                        inspector.selected_checkpoint_id = Some(cp.checkpoint_id.clone());
                                        inspector.checkpoint_diff = None;
                                        if let Some(sid) = session_id { api.fetch_checkpoint_diff(sid.to_string(), cp.checkpoint_id.clone()); }
                                    }
                                    let confirm = inspector.rewind_confirm_id.as_deref() == Some(cp.checkpoint_id.as_str());
                                    if crate::ui_kit::micro_pill_button(ui, if confirm { "确认回溯（自动留保护点）" } else { "安全回溯" }, tp.semantic_warn, false).clicked() {
                                        if confirm {
                                            inspector.rewind_confirm_id = None;
                                            if let Some(sid) = session_id { api.rewind_session_checkpoint(sid.to_string(), cp.checkpoint_id.clone()); }
                                        } else { inspector.rewind_confirm_id = Some(cp.checkpoint_id.clone()); }
                                    }
                                });
                                if let Some(summary) = cp.summary.as_deref().filter(|s| !s.trim().is_empty()) {
                                    ui.label(mono_meta(summary.chars().take(160).collect::<String>(), type_scale::MICRO, tp.text_muted));
                                }
                            }
                        } else { ui.label(RichText::new("暂无检查点，请刷新读取当前会话时间轴").size(type_scale::CAPTION).color(tp.text_muted)); }
                        if let Some(diff) = &inspector.checkpoint_diff {
                            ui.label(mono_meta(format!("当前差异：{} 帧 · {} tokens", diff.diff.delta_frames, diff.diff.delta_tokens), type_scale::MICRO, tp.accent_secondary));
                            for preview in diff.diff.added_previews.iter().take(8) {
                                ui.label(mono_meta(format!("{} {}: {}", preview.seq, preview.kind, preview.preview.chars().take(120).collect::<String>()), type_scale::MICRO, tp.text_muted));
                            }
                        }
                        ui.label(RichText::new("回溯前会自动创建保护点，原始对话帧完整保留。零丢原话。") .size(type_scale::MICRO).color(tp.semantic_ok));
                    });
                if let Some(watchdog) = &vitals.watchdog {
                    ui.label(bold_text(
                        "Watchdog 行为监督",
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.add_space(3.0);
                    ui.label(mono_meta(
                        format!(
                            "轻推 {}/{} · 写操作 {} · 测试 {} · 写宽限 +{} · 停滞上限 {} · 硬刹车 {}",
                            watchdog.nudge_count,
                            watchdog.max_nudges,
                            watchdog.write_calls_in_window,
                            watchdog.test_calls_in_window,
                            watchdog.active_write_step_bonus,
                            watchdog.effective_no_progress_step_limit,
                            if watchdog.behavior_broken {
                                "已触发"
                            } else {
                                "正常"
                            }
                        ),
                        type_scale::MICRO,
                        if watchdog.behavior_broken {
                            tp.semantic_warn
                        } else {
                            tp.text_secondary
                        },
                    ));
                }
            }

            ui.add_space(10.0);

            // 3. 星枢 6 槽位分布
            ui.label(bold_text(
                "星枢 6 槽位令牌分布",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(5.0);
            let slots_bg_slot = ui.painter().add(Shape::Noop);
            let slots_inner = Frame::NONE.inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if let Some(slots) = six_slots {
                    let total = slots.total_tokens().max(1);
                    let items = [
                        ("人格", slots.persona, tp.accent_primary),
                        ("手册", slots.manual, tp.accent_secondary),
                        ("索引", slots.index, tp.accent_highlight),
                        ("历史", slots.history, tp.semantic_ok),
                        ("材料", slots.material, tp.semantic_warn),
                        ("输入", slots.input, tp.seal_red),
                    ];
                    let bw = ui.available_width().max(160.0);
                    let (bar_r, _) = ui.allocate_exact_size(vec2(bw, 10.0), Sense::hover());
                    ui.painter()
                        .rect_filled(bar_r, CornerRadius::same(5), tp.surface_3);
                    let mut x = bar_r.left();
                    for &(_, tok, col) in &items {
                        let w = bw * (tok as f32 / total as f32);
                        if w > 1.0 {
                            ui.painter().rect_filled(
                                Rect::from_min_size(pos2(x, bar_r.top()), vec2(w, 10.0)),
                                CornerRadius::same(3),
                                col,
                            );
                            x += w;
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        for &(name, tok, col) in &items {
                            ui.label(mono_meta(format!("{name}:{tok}"), type_scale::MICRO, col));
                        }
                    });
                } else {
                    ui.label(
                        RichText::new("等待引擎快照...")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                }
            });
            let slots_style = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.surface_1),
                Some(tp.accent_primary),
                None,
                false,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                slots_bg_slot,
                slots_inner.response.rect,
                &slots_style,
            );

            // 4. 活跃子任务树
            if let Some(eng) = engine_snap {
                if !eng.subtasks.is_empty() {
                    ui.add_space(10.0);
                    ui.label(bold_text(
                        format!("活跃子任务树 ({})", eng.subtasks.len()),
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.add_space(4.0);
                    for node in &eng.subtasks {
                        render_subtask_row(ui, node, 0);
                    }
                }
            }

            // 5. 最近工具调用轨迹
            if !tool_trace.is_empty() {
                ui.add_space(10.0);
                ui.label(bold_text(
                    format!("最近工具轨迹 ({})", tool_trace.len()),
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                ui.add_space(4.0);
                for tr in tool_trace.iter().rev().take(12) {
                    let col = match tr.ok {
                        Some(true) => tp.semantic_ok,
                        Some(false) => tp.semantic_err,
                        None => tp.semantic_warn,
                    };
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 2.8, col);
                        ui.label(bold_text(&tr.name, type_scale::MICRO, tp.text_primary));
                        ui.label(mono_meta(
                            tr.summary.chars().take(36).collect::<String>(),
                            type_scale::MICRO,
                            tp.text_muted,
                        ));
                    });
                }
            }
            let _ = elapsed;
        });

    pt_nav
}

fn render_subtask_row(ui: &mut Ui, node: &HarnessSubtaskItem, depth: usize) {
    let tp = active_palette();
    let indent = (depth as f32 * 12.0).min(36.0);
    let col = match node.status.to_ascii_lowercase().as_str() {
        "running" | "active" => tp.semantic_warn,
        "done" | "completed" | "ok" => tp.semantic_ok,
        "failed" | "error" => tp.semantic_err,
        _ => tp.text_muted,
    };
    ui.horizontal(|ui| {
        if indent > 0.0 {
            ui.add_space(indent);
        }
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 2.6, col);
        ui.label(mono_meta(
            format!("{} ({} 步)", node.label, node.steps),
            type_scale::MICRO,
            tp.text_primary,
        ));
    });
    for c in &node.children {
        render_subtask_row(ui, c, depth + 1);
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// Tab 6: Harness v4 工程驾驶舱（SQLite WAL TaskRun / Worktree / ReviewEngine / Hooks）
// ═════════════════════════════════════════════════════════════════════════════

fn render_runs_tab(
    ui: &mut Ui,
    api: &ApiHub,
    inspector: &mut RightInspectorState,
    elapsed: f32,
) -> Option<(String, bool)> {
    let tp = active_palette();
    let mut toast_out: Option<(String, bool)> = None;

    if (!inspector.coding_loaded || inspector.coding_needs_refresh) && !inspector.coding_loading {
        inspector.coding_loaded = true;
        inspector.coding_loading = true;
        inspector.coding_needs_refresh = false;
        api.fetch_coding_cockpit();
    }

    let persistence_raw = inspector
        .coding_cockpit
        .as_ref()
        .and_then(|c| c.persistence.as_deref())
        .or_else(|| {
            inspector
                .coding_cockpit
                .as_ref()
                .and_then(|c| c.runs.first())
                .and_then(|r| r.persistence.as_deref())
        });
    let (persist_label, persist_col) = match persistence_raw {
        Some("sqlite-wal") => ("SQLite WAL", tp.semantic_ok),
        Some("memory-sqlite") => ("Memory SQLite", tp.semantic_warn),
        Some("memory") => ("Memory", tp.semantic_warn),
        Some(other) if !other.trim().is_empty() => (other, tp.accent_secondary),
        _ => ("未连接", tp.text_muted),
    };

    // 顶行标题 + 持久化徽章 + 一键刷新 & 触发审阅
    ui.horizontal_wrapped(|ui| {
        ui.label(bold_text(
            "Harness v4 工程驾驶舱",
            type_scale::CAPTION,
            tp.text_primary,
        ));
        semantic_badge(ui, &tp, persist_label, persist_col);
        ui.scope(|ui| {
            let busy_review = inspector.coding_action_busy.as_deref() == Some("review");
            if crate::ui_kit::micro_pill_button(
                ui,
                if busy_review {
                    "审阅中..."
                } else {
                    "触发审阅"
                },
                tp.accent_highlight,
                false,
            )
            .clicked()
                && inspector.coding_action_busy.is_none()
            {
                inspector.coding_action_busy = Some("review".to_string());
                api.coding_trigger_review(None);
            }
            if crate::ui_kit::micro_pill_button(
                ui,
                if inspector.coding_loading {
                    "刷新中..."
                } else {
                    "刷新"
                },
                tp.accent_secondary,
                false,
            )
            .clicked()
                && !inspector.coding_loading
            {
                inspector.coding_loading = true;
                inspector.coding_error = None;
                api.fetch_coding_cockpit();
                api.fetch_harness_projects(true);
            }
        });
    });
    ui.add_space(6.0);

    // 首次进入工程控制面自动懒加载（消除“进页空态还要手点刷新”的割裂感）
    {
        let mut hp_store = ui.ctx().data_mut(|d| {
            d.get_temp::<HarnessProjectsStore>(egui::Id::new("c1_harness_projects_store"))
                .unwrap_or_default()
        });
        if !hp_store.loaded_once {
            hp_store.loaded_once = true;
            hp_store.loading = true;
            api.fetch_harness_projects(true);
            if inspector.coding_cockpit.is_none() && !inspector.coding_loading {
                inspector.coding_loading = true;
                api.fetch_coding_cockpit();
            }
        }
        hp_store.drain(api);
        render_harness_projects_ledger_card(ui, api, &mut hp_store);
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new("c1_harness_projects_store"), hp_store);
        });
    }
    ui.add_space(6.0);

    if let Some(err) = inspector.coding_error.as_deref() {
        Frame::NONE
            .fill(palette::with_alpha(tp.semantic_err, 22))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.semantic_err, 120),
            ))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(9, 6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("工程控制面提示：{err}"))
                        .size(type_scale::MICRO)
                        .color(tp.semantic_err),
                );
            });
        ui.add_space(6.0);
    }

    let Some(cockpit) = inspector.coding_cockpit.clone() else {
        Frame::NONE
            .fill(tp.surface_1)
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(if inspector.coding_loading {
                        "正在连接本机 Harness v4 工程控制面 (/api/coding/*)..."
                    } else {
                        "暂未拉取到工程控制面数据。点击右上角「刷新」连接 SQLite WAL 持久化任务、Worktree 隔离分支、ReviewEngine 与项目钩子。"
                    })
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
                );
            });
        let _ = elapsed;
        return toast_out;
    };

    let mut run_action_req: Option<(String, &'static str)> = None;
    let mut hook_test_req: Option<String> = None;
    let mut jump_to_diff: Option<(String, Option<u64>, String, String)> = None;

    ScrollArea::vertical()
        .id_salt("inspector_runs_cockpit_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // ── 1. 工程任务列表 + 步骤时间轴 ─────────────────────────────────
            ui.label(bold_text(
                format!("工程任务 TaskRun ({})", cockpit.runs.len()),
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(4.0);
            if cockpit.runs.is_empty() {
                Frame::NONE
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 150)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(9))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("暂无工程任务记录。通过 /api/coding/runs 创建持久任务后，可在此实时追踪步骤时间轴与检查点，并一键暂停、继续或中止。")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                    });
            } else {
                for run in cockpit.runs.iter().take(8) {
                    let st_col = match run.status.as_str() {
                        "running" => tp.semantic_ok,
                        "paused" => tp.semantic_warn,
                        "aborted" | "failed" | "cancelled" => tp.semantic_err,
                        "completed" | "done" => tp.accent_secondary,
                        _ => tp.text_muted,
                    };
                    let busy_this = inspector.coding_action_busy.as_deref() == Some(run.id.as_str());
                    Frame::NONE
                        .fill(tp.surface_1)
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(st_col, 110)))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(9, 7))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bold_text(&run.title, type_scale::MICRO + 0.5, tp.text_primary));
                                semantic_badge(ui, &tp, &run.status, st_col);
                                semantic_badge(
                                    ui,
                                    &tp,
                                    &format!("检查点 #{}", run.checkpoint_seq.max(run.checkpoints_count)),
                                    tp.accent_primary,
                                );
                            });
                            ui.add_space(3.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(mono_meta(
                                    format!(
                                        "{} · 分支 {} · 代理 {}/{}",
                                        run.id, run.branch, run.active_agents, run.max_agents
                                    ),
                                    type_scale::MICRO,
                                    tp.text_muted,
                                ));
                                ui.scope(|ui| {
                                    let is_terminal = matches!(
                                        run.status.as_str(),
                                        "aborted" | "completed" | "failed" | "cancelled"
                                    );
                                    if !is_terminal {
                                        if crate::ui_kit::micro_pill_button(
                                            ui,
                                            if busy_this { "..." } else { "中止" },
                                            tp.semantic_err,
                                            false,
                                        )
                                        .clicked()
                                            && inspector.coding_action_busy.is_none()
                                        {
                                            run_action_req = Some((run.id.clone(), "abort"));
                                        }
                                    }
                                    if run.status == "paused" {
                                        if crate::ui_kit::micro_pill_button(
                                            ui,
                                            "继续",
                                            tp.semantic_ok,
                                            true,
                                        )
                                        .clicked()
                                            && inspector.coding_action_busy.is_none()
                                        {
                                            run_action_req = Some((run.id.clone(), "resume"));
                                        }
                                    } else if !is_terminal {
                                        if crate::ui_kit::micro_pill_button(
                                            ui,
                                            "暂停",
                                            tp.semantic_warn,
                                            false,
                                        )
                                        .clicked()
                                            && inspector.coding_action_busy.is_none()
                                        {
                                            run_action_req = Some((run.id.clone(), "pause"));
                                        }
                                    }
                                });
                            });
                            if !run.steps.is_empty() {
                                ui.add_space(4.0);
                                for step in &run.steps {
                                    let step_col = match step.status.as_str() {
                                        "done" | "completed" => tp.semantic_ok,
                                        "running" | "verifying" => tp.accent_primary,
                                        "blocked" | "waiting_lock" => tp.semantic_warn,
                                        "failed" => tp.semantic_err,
                                        _ => tp.text_muted,
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        let (dot_r, _) =
                                            ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                                        ui.painter().circle_filled(dot_r.center(), 2.5, step_col);
                                        ui.label(mono_meta(
                                            format!(
                                                "{} · {} [{}] · seq {}",
                                                step.step_id,
                                                step.title,
                                                step.status,
                                                step.updated_seq
                                            ),
                                            type_scale::MICRO,
                                            tp.text_secondary,
                                        ));
                                    });
                                }
                            }
                        });
                    ui.add_space(5.0);
                }
            }

            ui.add_space(8.0);

            // ── 2. Git Worktree 隔离分支列表 ──────────────────────────────────
            ui.label(bold_text(
                format!("Git Worktree 隔离分支 ({})", cockpit.worktrees.len()),
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(4.0);
            if cockpit.worktrees.is_empty() {
                Frame::NONE
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 150)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(9))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("暂无隔离 Worktree 分支。多代理并行修改仓库时，隔离工作树与锁状态将在此实时呈现。")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                    });
            } else {
                for wt in cockpit.worktrees.iter().take(6) {
                    let wt_col = if wt.locked {
                        tp.semantic_warn
                    } else if wt.status == "integrated" {
                        tp.semantic_ok
                    } else if wt.status == "blocked" {
                        tp.semantic_err
                    } else {
                        tp.accent_secondary
                    };
                    Frame::NONE
                        .fill(tp.surface_1)
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(wt_col, 95)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(9, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bold_text(&wt.branch, type_scale::MICRO, tp.text_primary));
                                semantic_badge(ui, &tp, &wt.status, wt_col);
                                if wt.dirty {
                                    semantic_badge(ui, &tp, "未提交变更", tp.semantic_warn);
                                }
                                if wt.locked {
                                    semantic_badge(ui, &tp, "已锁定", tp.semantic_err);
                                }
                            });
                            ui.label(mono_meta(
                                format!("基线 {} · 路径 {}", wt.base_ref, wt.workspace_rel),
                                type_scale::MICRO,
                                tp.text_muted,
                            ));
                        });
                    ui.add_space(4.0);
                }
            }

            ui.add_space(8.0);

            // ── 3. ReviewEngine 审阅记录 ──────────────────────────────────────
            ui.label(bold_text(
                format!("ReviewEngine 独立审阅 ({})", cockpit.review_runs.len()),
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(4.0);
            if cockpit.review_runs.is_empty() {
                Frame::NONE
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 150)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(9))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("暂无独立代码审阅记录，可点击右上角「触发审阅」运行快照哈希与门禁核验。")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                    });
            } else {
                for rev in cockpit.review_runs.iter().take(6) {
                    let passed = rev.is_passed();
                    let rev_col = if passed {
                        tp.semantic_ok
                    } else {
                        tp.semantic_warn
                    };
                    let short_hash = rev
                        .effective_snapshot_hash()
                        .map(|h| h.chars().take(12).collect::<String>())
                        .unwrap_or_else(|| "-".to_string());
                    Frame::NONE
                        .fill(tp.surface_1)
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(rev_col, 100)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(9, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                semantic_badge(
                                    ui,
                                    &tp,
                                    if passed { "审阅通过" } else { "待修改" },
                                    rev_col,
                                );
                                ui.label(mono_meta(
                                    format!("快照 {short_hash}"),
                                    type_scale::MICRO,
                                    tp.accent_secondary,
                                ));
                                ui.label(mono_meta(
                                    format!(
                                        "P0:{} P1:{} P2:{} P3:{}",
                                        rev.counts.p0,
                                        rev.counts.p1,
                                        rev.counts.p2,
                                        rev.counts.p3
                                    ),
                                    type_scale::MICRO,
                                    tp.text_muted,
                                ));
                            });
                            if !rev.findings.is_empty() {
                                ui.add_space(4.0);
                                for finding in rev.findings.iter().take(6) {
                                    let f_col = match finding.severity.as_str() {
                                        "P0" => tp.semantic_err,
                                        "P1" => tp.semantic_warn,
                                        _ => tp.accent_secondary,
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        render_decision_badge(ui, &finding.severity, f_col);
                                        if !finding.file.trim().is_empty() {
                                            let loc = match finding.line {
                                                Some(ln) => format!("{}:{}", finding.file, ln),
                                                None => finding.file.clone(),
                                            };
                                            if crate::ui_kit::micro_pill_button(
                                                ui,
                                                &loc,
                                                tp.accent_primary,
                                                false,
                                            )
                                            .clicked()
                                            {
                                                jump_to_diff = Some((
                                                    finding.file.clone(),
                                                    finding.line,
                                                    finding.severity.clone(),
                                                    finding.title.clone(),
                                                ));
                                            }
                                        }
                                        ui.label(
                                            RichText::new(&finding.title)
                                                .size(type_scale::MICRO)
                                                .color(tp.text_secondary),
                                        );
                                    });
                                }
                            }
                        });
                    ui.add_space(4.0);
                }
            }

            ui.add_space(8.0);

            // ── 4. 项目生命周期 Hooks 与一键测试 ──────────────────────────────
            ui.label(bold_text(
                format!("生命周期钩子 Hooks ({})", cockpit.hooks.len()),
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(4.0);
            if cockpit.hooks.is_empty() {
                Frame::NONE
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 150)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(9))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("暂无已注册的工程生命周期钩子。")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                    });
            } else {
                for hook in &cockpit.hooks {
                    let st_col = match hook.last_status.as_str() {
                        "passed" => tp.semantic_ok,
                        "failed" => tp.semantic_err,
                        _ => tp.text_muted,
                    };
                    let busy_hook =
                        inspector.coding_action_busy.as_deref() == Some(hook.id.as_str());
                    Frame::NONE
                        .fill(tp.surface_1)
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 155)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(9, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(bold_text(&hook.name, type_scale::MICRO, tp.text_primary));
                                semantic_badge(ui, &tp, &hook.lifecycle, tp.accent_secondary);
                                semantic_badge(ui, &tp, &hook.last_status, st_col);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if hook.trusted {
                                        if crate::ui_kit::micro_pill_button(
                                            ui,
                                            if busy_hook { "测试中..." } else { "测试" },
                                            tp.accent_primary,
                                            false,
                                        )
                                        .clicked()
                                            && inspector.coding_action_busy.is_none()
                                        {
                                            hook_test_req = Some(hook.id.clone());
                                        }
                                    } else {
                                        semantic_badge(ui, &tp, "未受信任", tp.semantic_warn);
                                    }
                                });
                            });
                            if !hook.summary.is_empty() {
                                ui.label(
                                    RichText::new(&hook.summary)
                                        .size(type_scale::MICRO)
                                        .color(tp.text_muted),
                                );
                            }
                            if let Some(res) = inspector.coding_hook_results.get(&hook.id) {
                                let files_txt = res
                                    .checked_files
                                    .map(|n| format!(" · 检查文件 {n}"))
                                    .unwrap_or_default();
                                let msg_txt = res.message.as_deref().unwrap_or("执行完成");
                                ui.label(mono_meta(
                                    format!(
                                        "{} · 耗时 {}ms{} · {}",
                                        if res.passed { "通过" } else { "阻断" },
                                        res.duration_ms,
                                        files_txt,
                                        msg_txt
                                    ),
                                    type_scale::MICRO,
                                    if res.passed {
                                        tp.semantic_ok
                                    } else {
                                        tp.semantic_err
                                    },
                                ));
                            }
                        });
                    ui.add_space(4.0);
                }
            }
        });

    if let Some((run_id, action)) = run_action_req {
        inspector.coding_action_busy = Some(run_id.clone());
        api.coding_run_action(run_id, action);
    }
    if let Some(hook_id) = hook_test_req {
        inspector.coding_action_busy = Some(hook_id.clone());
        api.coding_test_hook(hook_id);
    }
    if let Some((file, line, severity, title)) = jump_to_diff {
        let line_no = line.unwrap_or(1);
        inspector.diff_custom_text = format!(
            "--- a/{file}\n+++ b/{file}\n@@ -{line_no},1 +{line_no},1 @@\n- // 审阅定位 [{severity}] {file}:{line_no}\n+ // {title}\n"
        );
        inspector.active_tab = InspectorTab::Diff;
        toast_out = Some((format!("已切换至 Diff 视图定位 {file}:{line_no}"), true));
    }

    let _ = elapsed;
    toast_out
}

#[derive(Clone, Default)]
struct HarnessProjectsStore {
    loaded_once: bool,
    loading: bool,
    detail_loading: bool,
    available: bool,
    projects: Vec<serde_json::Value>,
    workspace_map: Option<serde_json::Value>,
    selected_project_id: Option<String>,
    selected_events: Vec<serde_json::Value>,
    error: Option<String>,
}

impl HarnessProjectsStore {
    fn drain(&mut self, api: &ApiHub) {
        use serde_json::Value;
        for ev in api.drain_harness_projects_events() {
            match ev {
                crate::api::HarnessProjectsEvent::List(res) => {
                    self.loading = false;
                    match res {
                        Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                            self.available = v
                                .get("available")
                                .and_then(Value::as_bool)
                                .unwrap_or(true);
                            self.projects = v
                                .get("projects")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            self.workspace_map = v.get("workspaceMap").cloned();
                            self.error = None;
                        }
                        Ok(v) => {
                            self.error = Some(
                                v.get("error")
                                    .or_else(|| v.get("message"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("读取项目账本失败")
                                    .to_string(),
                            );
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                crate::api::HarnessProjectsEvent::Detail { project_id, result } => {
                    self.detail_loading = false;
                    if self.selected_project_id.as_deref() == Some(project_id.as_str()) {
                        if let Ok(v) = result {
                            if v.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                                self.selected_events = v
                                    .get("events")
                                    .and_then(Value::as_array)
                                    .cloned()
                                    .unwrap_or_default();
                            }
                        }
                    }
                }
                crate::api::HarnessProjectsEvent::Approvals(_) => {}
            }
        }
    }
}

fn render_harness_projects_ledger_card(
    ui: &mut Ui,
    api: &ApiHub,
    store: &mut HarnessProjectsStore,
) {
    use serde_json::Value;
    let tp = active_palette();
    let header_txt = format!(
        "项目执行账本 · Harness Projects ({})",
        store.projects.len()
    );
    egui::CollapsingHeader::new(bold_text(header_txt, type_scale::CAPTION, tp.text_primary))
        .id_salt("c1_harness_projects_ledger_collapse")
        .default_open(!store.projects.is_empty())
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                semantic_badge(
                    ui,
                    &tp,
                    if store.available {
                        "只读账本在线"
                    } else {
                        "未初始化账本"
                    },
                    if store.available {
                        tp.semantic_ok
                    } else {
                        tp.text_muted
                    },
                );
                if let Some(wm) = store.workspace_map.as_ref() {
                    let root_name = wm
                        .get("name")
                        .or_else(|| wm.get("root"))
                        .and_then(Value::as_str)
                        .unwrap_or("workspace");
                    let files_cnt = wm
                        .get("fileCount")
                        .or_else(|| wm.pointer("/summary/files"))
                        .and_then(Value::as_u64);
                    let map_lbl = match files_cnt {
                        Some(n) => format!("工作区映射: {root_name} ({n} 项)"),
                        None => format!("工作区映射: {root_name}"),
                    };
                    semantic_badge(ui, &tp, &map_lbl, tp.accent_secondary);
                }
                ui.scope(|ui| {
                    if crate::ui_kit::micro_pill_button(
                        ui,
                        if store.loading { "同步中..." } else { "刷新账本" },
                        tp.accent_secondary,
                        false,
                    )
                    .clicked()
                        && !store.loading
                    {
                        store.loading = true;
                        api.fetch_harness_projects(true);
                    }
                });
            });

            if let Some(err) = store.error.as_deref() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("账本提示：{err}"))
                        .size(type_scale::MICRO)
                        .color(tp.semantic_warn),
                );
            }

            ui.add_space(4.0);
            if store.projects.is_empty() {
                ui.label(
                    RichText::new("当前暂无持久化项目记录（执行 Harness 任务后将自动沉淀至 project-ledger.sqlite）。")
                        .size(type_scale::MICRO)
                        .color(tp.text_muted),
                );
            } else {
                let list = store.projects.clone();
                for proj in list.iter().take(6) {
                    let pid = proj
                        .get("projectId")
                        .or_else(|| proj.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("project");
                    let pname = proj
                        .get("name")
                        .or_else(|| proj.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or(pid);
                    let pstatus = proj
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("active");
                    let selected = store.selected_project_id.as_deref() == Some(pid);
                    Frame::NONE
                        .fill(palette::with_alpha(tp.surface_1, 200))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(
                                if selected { tp.accent_primary } else { tp.hairline },
                                130,
                            ),
                        ))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bold_text(pname, type_scale::MICRO + 0.5, tp.text_primary));
                                semantic_badge(ui, &tp, pstatus, tp.accent_secondary);
                                ui.scope(|ui| {
                                    if crate::ui_kit::micro_pill_button(
                                        ui,
                                        if selected { "收起事件" } else { "查看时间线" },
                                        tp.accent_primary,
                                        selected,
                                    )
                                    .clicked()
                                    {
                                        if selected {
                                            store.selected_project_id = None;
                                            store.selected_events.clear();
                                        } else {
                                            store.selected_project_id = Some(pid.to_string());
                                            store.selected_events.clear();
                                            store.detail_loading = true;
                                            api.fetch_harness_project_detail(pid.to_string(), true);
                                        }
                                    }
                                });
                            });
                            if selected {
                                ui.add_space(4.0);
                                if store.detail_loading {
                                    ui.label(
                                        RichText::new("正在拉取项目事件时间线...")
                                            .size(type_scale::MICRO)
                                            .color(tp.text_muted),
                                    );
                                } else if store.selected_events.is_empty() {
                                    ui.label(
                                        RichText::new("该项目暂无事件记录。")
                                            .size(type_scale::MICRO)
                                            .color(tp.text_muted),
                                    );
                                } else {
                                    for ev in store.selected_events.iter().take(6) {
                                        let kind = ev
                                            .get("kind")
                                            .or_else(|| ev.get("type"))
                                            .and_then(Value::as_str)
                                            .unwrap_or("event");
                                        let summary = ev
                                            .get("summary")
                                            .or_else(|| ev.get("message"))
                                            .and_then(Value::as_str)
                                            .unwrap_or("-");
                                        ui.label(
                                            RichText::new(format!("· [{kind}] {summary}"))
                                                .size(type_scale::MICRO)
                                                .color(tp.text_secondary),
                                        );
                                    }
                                }
                            }
                        });
                    ui.add_space(4.0);
                }
            }
        });
}

#[cfg(test)]
mod v42_inspector_tests {
    use super::*;
    use crate::api::ApiExtEvent;
    use crate::models::{
        CodingHookItem, CodingHookTestResponse, CodingReviewCounts, CodingReviewFinding,
        CodingReviewReceipt, CodingReviewRunItem, CodingRunActionResponse, CodingRunItem,
        CodingRunStep, CodingWorktreeItem,
    };
    use crate::theme::{active_theme, apply_theme_for, set_active_theme, ThemeId};

    #[test]
    fn v42_telemetry_and_runs_cockpit_dual_theme_headless_and_events() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let prev = active_theme();

        let vitals: ContextVitalsResponse = serde_json::from_str(r#"{
            "ok": true,
            "sessionId": "s-v42",
            "budgetTokens": 12000,
            "estimatedTokens": 11000,
            "sixSlots": {
                "sampled": true,
                "budgetTokens": 12000,
                "totalTokens": 11000,
                "watermarkRatio": 0.9167,
                "prefixCacheBoundary": {
                    "lockedPrefixTokens": 3840,
                    "lockedPrefixRatio": 0.349,
                    "lockedBudgetRatio": 0.32,
                    "boundarySlot": "staticSkeleton",
                    "prefixStable": true,
                    "prefixMatchRatio": null,
                    "prefixCacheMode": "cache-aware-turn-fold"
                },
                "slots": {
                    "system": { "tokens": 2400, "locked": true },
                    "tools": { "tokens": 960, "locked": true },
                    "staticSkeleton": { "tokens": 480, "locked": true },
                    "history": { "tokens": 6000, "locked": false },
                    "dynamicTail": { "tokens": 760, "locked": false },
                    "memory": { "tokens": 400, "locked": false }
                },
                "tokens": { "system": 2400, "tools": 960, "staticSkeleton": 480, "history": 6000, "dynamicTail": 760, "memory": 400 }
            },
            "dsbDecisionSummary": {
                "ok": true,
                "mode": "dsb",
                "usedTokens": 140,
                "budgetTokens": 200,
                "counts": { "full": 1, "pointer": 1, "omitted": 0, "conflictWarning": 1 },
                "decisions": [
                    { "id": "m1", "state": 1, "label": "full", "tokenCost": 48 },
                    { "id": "m2", "state": 0, "label": "pointer", "tokenCost": 18 },
                    { "id": "m3", "state": -1, "label": "conflict_warning", "tokenCost": 24, "warningLine": "旧配置废弃" }
                ]
            },
            "watchdog": {
                "nudgeCount": 1,
                "maxNudges": 2,
                "writeCallsInWindow": 2,
                "testCallsInWindow": 3,
                "activeWriteStepBonus": 5,
                "effectiveNoProgressStepLimit": 9,
                "behaviorBroken": false
            }
        }"#).unwrap();

        let mut chat = ChatPanelState::default();
        chat.initialized = true;
        chat.context_vitals = Some(vitals);

        let cockpit = CodingCockpitSnapshot {
            persistence: Some("sqlite-wal".to_string()),
            runs: vec![CodingRunItem {
                id: "run-01".to_string(),
                title: "Wave 6 持久化任务".to_string(),
                status: "running".to_string(),
                branch: "v4-dev".to_string(),
                active_agents: 1,
                max_agents: 4,
                checkpoint_seq: 3,
                checkpoints_count: 3,
                persistence: Some("sqlite-wal".to_string()),
                steps: vec![
                    CodingRunStep {
                        step_id: "plan".to_string(),
                        title: "架构拆解".to_string(),
                        owner_agent_id: "lead".to_string(),
                        status: "done".to_string(),
                        updated_seq: 1,
                        ..Default::default()
                    },
                    CodingRunStep {
                        step_id: "build".to_string(),
                        title: "SQLite 装配".to_string(),
                        owner_agent_id: "worker-1".to_string(),
                        status: "running".to_string(),
                        updated_seq: 2,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            worktrees: vec![CodingWorktreeItem {
                id: "wt-1".to_string(),
                branch: "feat/v42-durable".to_string(),
                base_ref: "HEAD".to_string(),
                workspace_rel: "worktrees/wt-1".to_string(),
                status: "active".to_string(),
                ..Default::default()
            }],
            review_runs: vec![CodingReviewRunItem {
                id: "rev-1".to_string(),
                status: "changes_requested".to_string(),
                counts: CodingReviewCounts {
                    p0: 1,
                    p1: 0,
                    p2: 0,
                    p3: 0,
                },
                blocking: true,
                snapshot_hash: Some("0123456789abcdef".to_string()),
                receipt: Some(CodingReviewReceipt {
                    receipt_id: "rc-1".to_string(),
                    snapshot_hash: "0123456789abcdef".to_string(),
                    passed: false,
                    digest: "dg-1".to_string(),
                    issued_at: "2026-12-14T00:00:00Z".to_string(),
                }),
                findings: vec![CodingReviewFinding {
                    id: "F-1".to_string(),
                    severity: "P0".to_string(),
                    file: "src/app.mjs".to_string(),
                    line: Some(18),
                    title: "需要补齐脱敏门禁".to_string(),
                    status: "open".to_string(),
                }],
                ..Default::default()
            }],
            hooks: vec![CodingHookItem {
                id: "privacy-preflight".to_string(),
                name: "Privacy & Secret Preflight".to_string(),
                lifecycle: "pre-commit".to_string(),
                enabled: true,
                trusted: true,
                last_status: "passed".to_string(),
                summary: "隐私与密钥预检".to_string(),
                ..Default::default()
            }],
            errors: Vec::new(),
        };

        // 验证 ChatPanelState::apply_ext_event 事件消费（含 hook durationMs + checkedFiles）
        chat.inspector.coding_loaded = true;
        let _ = chat.apply_ext_event(&ApiExtEvent::CodingCockpit(Ok(cockpit)));
        let hook_toast = chat.apply_ext_event(&ApiExtEvent::CodingHookTested {
            hook_id: "privacy-preflight".to_string(),
            result: Ok(CodingHookTestResponse {
                ok: true,
                hook_id: "privacy-preflight".to_string(),
                lifecycle: "pre-commit".to_string(),
                dry_run: true,
                passed: true,
                duration_ms: 42,
                checked_files: Some(7),
                message: Some("隐私预检通过".to_string()),
                ..Default::default()
            }),
        });
        let (msg, ok) = hook_toast.expect("hook test should return toast");
        assert!(ok && msg.contains("42ms") && msg.contains("7"));

        let run_toast = chat.apply_ext_event(&ApiExtEvent::CodingRunAction {
            run_id: "run-01".to_string(),
            action: "pause".to_string(),
            result: Ok(CodingRunActionResponse {
                ok: true,
                run: Some(CodingRunItem {
                    id: "run-01".to_string(),
                    title: "Wave 6 持久化任务".to_string(),
                    status: "paused".to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        });
        assert!(run_toast.is_some_and(|(_, ok)| ok));
        assert_eq!(
            chat.inspector.coding_cockpit.as_ref().unwrap().runs[0].status,
            "paused"
        );
        chat.inspector.coding_needs_refresh = false;

        // 暗/亮双主题无头渲染 Telemetry 与 Runs（有数据 + 空态）
        for theme in [ThemeId::AbyssalBiolume, ThemeId::NeoCeladonEditorial] {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(440.0, 820.0))),
                ..Default::default()
            };

            let mut ins_tele = chat.inspector.clone();
            ins_tele.active_tab = InspectorTab::Telemetry;
            let out_tele = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_right_inspector(
                        ui,
                        &api,
                        &mut ins_tele,
                        &chat,
                        Some("s-v42"),
                        None,
                        &[],
                        None,
                        None,
                        chat.context_vitals.as_ref(),
                        None,
                        &[],
                        None,
                        1.0,
                    );
                });
            });
            assert!(!out_tele.shapes.is_empty());

            let mut ins_runs = chat.inspector.clone();
            ins_runs.active_tab = InspectorTab::Runs;
            ins_runs.coding_loaded = true;
            ins_runs.coding_needs_refresh = false;
            let out_runs = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_right_inspector(
                        ui,
                        &api,
                        &mut ins_runs,
                        &chat,
                        Some("s-v42"),
                        None,
                        &[],
                        None,
                        None,
                        chat.context_vitals.as_ref(),
                        None,
                        &[],
                        None,
                        1.0,
                    );
                });
            });
            assert!(!out_runs.shapes.is_empty());

            // Runs 空态渲染（绝不假绿、零 panic）
            let mut ins_empty = RightInspectorState::default();
            ins_empty.active_tab = InspectorTab::Runs;
            ins_empty.coding_loaded = true;
            let out_empty = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_right_inspector(
                        ui,
                        &api,
                        &mut ins_empty,
                        &chat,
                        None,
                        None,
                        &[],
                        None,
                        None,
                        None,
                        None,
                        &[],
                        None,
                        1.0,
                    );
                });
            });
            assert!(!out_empty.shapes.is_empty());
        }

        set_active_theme(prev);
    }

    #[test]
    fn draft_review_curtain_gate_aspect_fit_and_normalized_drag_rect() {
        // 仅两图尺寸完全一致时才允许 A/B 卷帘
        assert!(dimensions_allow_ab_curtain(Some([800, 600]), Some([800, 600])));
        assert!(!dimensions_allow_ab_curtain(Some([800, 600]), Some([1024, 768])));
        assert!(!dimensions_allow_ab_curtain(Some([0, 600]), Some([0, 600])));
        assert!(!dimensions_allow_ab_curtain(None, Some([800, 600])));

        // 原比例完整适配容器，无变形裁切
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(208.0, 208.0));
        let fit = compute_fit_contain_rect(bounds, [1600, 800], 1.0, Vec2::ZERO);
        let aspect = fit.width() / fit.height();
        assert!((aspect - 2.0).abs() < 0.01);

        // 画布拖拽矩形归一化并严格夹紧在 [0, 1] 且有序
        let draw = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 100.0));
        let rn = pointer_to_normalized_rect(draw, [0.8, 0.7], pos2(120.0, 30.0));
        assert!((rn[0] - 0.1).abs() < 0.001);
        assert!((rn[1] - 0.0).abs() < 0.001);
        assert!((rn[2] - 0.8).abs() < 0.001);
        assert!((rn[3] - 0.7).abs() < 0.001);

        // 键盘左右键循环切换甲/乙/丙
        assert_eq!(cycle_group_index(0, -1, 3), 2);
        assert_eq!(cycle_group_index(2, 1, 3), 0);
        assert_eq!(cycle_group_index(1, 1, 3), 2);
    }

    #[test]
    fn v452_right_inspector_preserves_seven_tabs_and_renders_readonly_chips() {
        assert_eq!(InspectorTab::ALL.len(), 7);

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut ins = RightInspectorState::default();
        ins.sync_v452_snapshot(Some("fail-closed · 待审 2 / 完成 1".to_string()), 2, 3, 1);
        ins.active_tab = InspectorTab::Telemetry;

        let mut chat = ChatPanelState::default();
        let vitals: ContextVitalsResponse = serde_json::from_str(
            r#"{
            "ok": true,
            "sixSlots": {
                "sampled": true,
                "budgetTokens": 12000,
                "totalTokens": 8000,
                "prefixCacheBoundary": { "prefixStable": true, "lockedPrefixTokens": 3200 }
            },
            "dsbDecisionSummary": {
                "ok": true,
                "counts": { "full": 2, "pointer": 1, "omitted": 0, "conflictWarning": 0 },
                "decisions": [
                    { "id": "c1", "state": 1, "isHardConstraint": true, "tokenCost": 32 }
                ]
            }
        }"#,
        )
        .unwrap();
        chat.context_vitals = Some(vitals);

        let summary = derive_v452_inspector_summary(&ins, &chat, chat.context_vitals.as_ref(), None);
        assert!(summary.echo_pulse_chip.contains("ECHO-Pulse"));
        assert!(summary.echo_pulse_chip.contains("屏蔽 2"));
        assert!(summary.huanqi_epoch_chip.contains("Huanqi 纪元"));
        assert!(summary.durability_hop_chip.contains("3 活 / 1 撤"));
        assert!(summary.durability_hop_chip.contains("stable:1"));
        assert!(!summary.grants_permission);

        let prev = active_theme();
        set_active_theme(ThemeId::IonTide);
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, ThemeId::IonTide);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(440.0, 820.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_right_inspector(
                    ui,
                    &api,
                    &mut ins,
                    &chat,
                    Some("s-v452"),
                    None,
                    &[],
                    None,
                    None,
                    chat.context_vitals.as_ref(),
                    None,
                    &[],
                    None,
                    1.0,
                );
            });
        });
        assert!(!out.shapes.is_empty());
        set_active_theme(prev);
    }
}
