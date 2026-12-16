//! `panels/codex_deck_panel.rs` —— 「Codex 专家台 v3.0」原生内核组件库。
//!
//! 深度融于「团队作战群聊室（Team War-Room Group Chat）」，提供：
//! - 三池分时电价雷达卡片（5 档路由快切 / 官方 5h & 7d 额度条 & 清冷却 / DeepSeek 0.5x 闲时 vs 1x 高峰 / 累计省钱）
//! - 可折叠 4 合 1 行内发起工坊（单兵 5 大角色预设 / 红蓝对抗议会 / 串联接力流水线 / 历史会话打捞）
//! - 串联流水线 `1 -> 2 -> 3` 阶段灯带
//! - 群聊内 Codex 专家气泡（三池色柱 / 头像色徽 / 遥测微条 / 内嵌 Diff 快捷徽章 / 卡顿看门狗告警 + 一键「升 GPT 接管」）
//! - 右栏透视抽屉子视图（成员名册单席操控 / 源码 Diff 红绿着色审查器 / 实时输出控制台 + 工具轨迹时间轴）

use super::{render_empty_glass_notice, render_semantic_accent_card, themed_glass_card, truncate_chars};
use crate::api::ApiHub;
use crate::models::{
    CodexAgentDto, CodexChatMessageDto, CodexDeckOverviewResponse, CodexDiffFileDto,
    CodexDiffResponse, CodexPipelineDto, CodexPoolStatus, CodexRolePresetDto,
    CodexSessionSalvageDto, TeamLogEntry,
};
use crate::theme::{active_palette, palette, type_scale, ThemePalette};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, micro_pill_button, mono_meta,
    paint_icon, semantic_badge, status_beacon, IconKind,
};
use egui::{
    vec2, Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui,
};
use serde_json::json;

/// 行内发起工坊模式（点击左栏 4 个一键开群动作时在主区顶部展开/折叠）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodexWorkshopMode {
    Spawn,
    Council,
    Pipeline,
    Salvage,
}

impl CodexWorkshopMode {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Spawn => "派发专家",
            Self::Council => "红蓝议会",
            Self::Pipeline => "串联流水线",
            Self::Salvage => "历史打捞",
        }
    }
}

/// 团队作战群聊室右侧透视抽屉页签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodexDrawerTab {
    #[default]
    Members,
    Diff,
    LogsTimeline,
}

impl CodexDrawerTab {
    pub const ALL: [Self; 3] = [Self::Members, Self::Diff, Self::LogsTimeline];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Members => "成员名册",
            Self::Diff => "源码 Diff",
            Self::LogsTimeline => "日志与轨迹",
        }
    }
}

/// 本地即时上屏的用户群聊发言气泡记录。
#[derive(Debug, Clone)]
pub struct LocalChatMessage {
    pub room_key: String,
    pub target_mention: Option<String>,
    pub text: String,
    pub at_label: String,
}

/// Codex 专家气泡交互回传事件（供外层群聊室统一联动 @ 选中 / 打开 Diff 抽屉）。
#[derive(Debug, Clone, Default)]
pub struct CodexBubbleAction {
    pub mention_agent_id: Option<String>,
    pub open_diff_agent_id: Option<String>,
    pub inspect_logs_agent_id: Option<String>,
}

/// Codex 专家台 v3.0 原生状态机（挂在 `PanelsState.codex_deck`）。
#[derive(Debug, Clone)]
pub struct CodexDeckState {
    pub loaded: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub overview: Option<CodexDeckOverviewResponse>,

    // 4 合 1 行内发起工坊状态
    pub workshop_mode: Option<CodexWorkshopMode>,
    /// 派发引擎：`"dual"`（双引擎并发 CLI + Soul）| `"codex"`（仅 Codex CLI）| `"soul"`（仅 Soul 本体会话）
    pub spawn_engine: String,
    /// 可选绑定的现有 Swarm 群 ID（拉人入现有联合作战群时生效）
    pub spawn_target_swarm_id: Option<String>,
    /// 新建群聊时的可选群标题（留空自动生成）
    pub spawn_swarm_title: String,
    /// 双引擎并发模式：CLI 侧拉起人数（1/2/3）
    pub dual_cli_count: u64,
    /// 双引擎并发模式：Soul 本体侧拉起人数（1/2/3）
    pub dual_soul_count: u64,
    /// 联合作战群内定向 @CLI 专家时的目标 Codex ID（发往 targetCodexId）
    pub swarm_steer_codex_id: Option<String>,
    pub spawn_role: String,
    pub spawn_name: String,
    pub spawn_cwd: String,
    pub spawn_prompt: String,
    pub spawn_provider: String,
    pub spawn_permission: String,
    pub spawn_reasoning: String,

    pub council_topic: String,
    pub council_cwd: String,
    pub council_include_researcher: bool,

    pub pipeline_preset: String,
    pub pipeline_goal: String,
    pub pipeline_cwd: String,

    // 历史会话打捞
    pub sessions_loading: bool,
    pub sessions_query: String,
    pub sessions: Vec<CodexSessionSalvageDto>,
    pub selected_session_id: Option<String>,
    pub salvage_prompt: String,
    pub salvage_provider: String,

    // 源码 Diff 审查器
    pub diff_loading: bool,
    pub diff_agent_id: Option<String>,
    pub diff_selected_file: Option<String>,
    pub diff_summary: Option<CodexDiffResponse>,
    pub diff_file_content: Option<CodexDiffResponse>,

    // 专家聚焦与右侧透视抽屉
    pub selected_agent_id: Option<String>,
    pub right_drawer_open: bool,
    pub right_drawer_tab: CodexDrawerTab,
    pub logs_show_timeline: bool,
    pub logs_auto_scroll: bool,

    // 群聊本地即时用户发言气泡
    pub local_user_messages: Vec<LocalChatMessage>,
}

impl Default for CodexDeckState {
    fn default() -> Self {
        Self {
            loaded: false,
            busy: false,
            error: None,
            overview: None,

            workshop_mode: None,
            spawn_engine: "dual".to_string(),
            spawn_target_swarm_id: None,
            spawn_swarm_title: String::new(),
            dual_cli_count: 1,
            dual_soul_count: 1,
            swarm_steer_codex_id: None,
            spawn_role: "coder".to_string(),
            spawn_name: String::new(),
            spawn_cwd: String::new(),
            spawn_prompt: String::new(),
            spawn_provider: "auto".to_string(),
            spawn_permission: "full".to_string(),
            spawn_reasoning: "high".to_string(),

            council_topic: String::new(),
            council_cwd: String::new(),
            council_include_researcher: true,

            pipeline_preset: "build_audit_fix".to_string(),
            pipeline_goal: String::new(),
            pipeline_cwd: String::new(),

            sessions_loading: false,
            sessions_query: String::new(),
            sessions: Vec::new(),
            selected_session_id: None,
            salvage_prompt: "请接续上次进度，核对当前工作区状态并继续推进。".to_string(),
            salvage_provider: "auto".to_string(),

            diff_loading: false,
            diff_agent_id: None,
            diff_selected_file: None,
            diff_summary: None,
            diff_file_content: None,

            selected_agent_id: None,
            right_drawer_open: true,
            right_drawer_tab: CodexDrawerTab::Members,
            logs_show_timeline: false,
            logs_auto_scroll: true,

            local_user_messages: Vec::new(),
        }
    }
}

impl CodexDeckState {
    /// 是否存在运行中的 Codex 专家或活跃流水线（供主循环按需轮询，静止零空转）。
    pub fn has_active_work(&self) -> bool {
        let Some(ref ov) = self.overview else {
            return false;
        };
        ov.agents.iter().any(CodexAgentDto::is_running)
            || ov.effective_pipelines().iter().any(CodexPipelineDto::is_active)
            || ov.pool.totals.running_agents > 0
    }

    pub fn agents(&self) -> &[CodexAgentDto] {
        self.overview
            .as_ref()
            .map(|o| o.agents.as_slice())
            .unwrap_or(&[])
    }

    pub fn find_agent(&self, id: &str) -> Option<&CodexAgentDto> {
        self.agents().iter().find(|a| a.id == id)
    }

    pub fn push_local_user_message(
        &mut self,
        room_key: impl Into<String>,
        target_mention: Option<String>,
        text: impl Into<String>,
    ) {
        self.local_user_messages.push(LocalChatMessage {
            room_key: room_key.into(),
            target_mention,
            text: text.into(),
            at_label: "刚刚".to_string(),
        });
        if self.local_user_messages.len() > 80 {
            let excess = self.local_user_messages.len() - 80;
            self.local_user_messages.drain(0..excess);
        }
    }

    pub fn apply_role_preset(&mut self, preset: &CodexRolePresetDto) {
        self.spawn_role = preset.id.clone();
        if !preset.default_provider.trim().is_empty() {
            self.spawn_provider = preset.default_provider.clone();
        }
        if !preset.default_permission.trim().is_empty() {
            self.spawn_permission = preset.default_permission.clone();
        }
        if !preset.default_reasoning.trim().is_empty() {
            self.spawn_reasoning = preset.default_reasoning.clone();
        }
    }

    /// 切换展开/收起 4 合 1 行内发起工坊；切到打捞时自动扫描历史会话。
    pub fn toggle_workshop(&mut self, mode: CodexWorkshopMode, api: &ApiHub) {
        if self.workshop_mode == Some(mode) {
            self.workshop_mode = None;
            return;
        }
        self.workshop_mode = Some(mode);
        if mode == CodexWorkshopMode::Salvage && self.sessions.is_empty() && !self.sessions_loading {
            self.sessions_loading = true;
            let q = self.sessions_query.trim();
            api.fetch_codex_sessions(if q.is_empty() {
                None
            } else {
                Some(q.to_string())
            });
        }
    }

    /// 是否处于「双引擎并发 (CLI + Soul)」派发引擎模式。
    pub fn is_dual_spawn_engine(&self) -> bool {
        self.spawn_engine.trim().eq_ignore_ascii_case("dual")
    }

    /// 是否处于「Soul 本体会话」派发引擎模式。
    pub fn is_soul_spawn_engine(&self) -> bool {
        self.spawn_engine.trim().eq_ignore_ascii_case("soul")
    }

    /// 打开派发工坊并预选「双引擎并发 (CLI + Soul)」模式，可选绑定目标 Swarm 群 ID。
    pub fn open_dual_spawn_workshop(&mut self, swarm_id: Option<String>) {
        self.workshop_mode = Some(CodexWorkshopMode::Spawn);
        self.spawn_engine = "dual".to_string();
        self.spawn_target_swarm_id = swarm_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }

    /// 打开派发工坊并预选「仅 Codex CLI」引擎，可选绑定目标 Swarm 群 ID。
    pub fn open_codex_spawn_workshop(&mut self, swarm_id: Option<String>) {
        self.workshop_mode = Some(CodexWorkshopMode::Spawn);
        self.spawn_engine = "codex".to_string();
        self.spawn_target_swarm_id = swarm_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }

    /// 打开派发工坊并预选「Soul 本体会话」引擎，可选绑定目标 Swarm 群 ID。
    pub fn open_soul_spawn_workshop(&mut self, swarm_id: Option<String>) {
        self.workshop_mode = Some(CodexWorkshopMode::Spawn);
        self.spawn_engine = "soul".to_string();
        self.spawn_target_swarm_id = swarm_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }

    /// 聚焦某位 Codex 专家并打开源码 Diff 抽屉。
    pub fn open_diff_for_agent(&mut self, agent_id: String, api: &ApiHub) {
        let changed = self.diff_agent_id.as_deref() != Some(agent_id.as_str());
        self.selected_agent_id = Some(agent_id.clone());
        self.diff_agent_id = Some(agent_id.clone());
        self.right_drawer_open = true;
        self.right_drawer_tab = CodexDrawerTab::Diff;
        if changed {
            self.diff_selected_file = None;
            self.diff_file_content = None;
        }
        self.diff_loading = true;
        api.fetch_codex_diff(agent_id, None);
    }
}

/// 三池专属主题色（Official 翡翠绿 / SSLL-GPT 琥珀金 / DeepSeek 极光青）。
pub fn provider_accent(provider: &str) -> Color32 {
    let tp = active_palette();
    match provider.trim().to_ascii_lowercase().as_str() {
        "official" => tp.semantic_ok,
        "ssll" | "ssll-gpt" | "gpt" => tp.semantic_warn,
        "deepseek" | "ssll_deepseek" => tp.accent_secondary,
        _ => tp.accent_primary,
    }
}

pub fn provider_label_zh(provider: &str) -> &'static str {
    match provider.trim().to_ascii_lowercase().as_str() {
        "official" => "官方池",
        "ssll" | "ssll-gpt" => "SSLL-GPT",
        "deepseek" | "ssll_deepseek" => "DeepSeek",
        "smart" => "智能三池",
        "auto" => "经典自动",
        _ => "自动池",
    }
}

pub fn role_label_zh(role: &str) -> &'static str {
    match role.trim().to_ascii_lowercase().as_str() {
        "architect" => "架构总师",
        "coder" => "全栈主力",
        "worker" => "高频苦力",
        "auditor" => "红队QA",
        "researcher" => "极速调研",
        _ => "专家",
    }
}

pub fn codex_status_accent(status: &str) -> Color32 {
    let tp = active_palette();
    match status.trim().to_ascii_lowercase().as_str() {
        "running" | "working" | "thinking" | "active" | "starting" => tp.semantic_ok,
        "queued" | "pending" | "waiting" => tp.semantic_warn,
        "failed" | "error" | "stopped" | "killed" | "aborted" => tp.semantic_err,
        "done" | "completed" => tp.accent_highlight,
        _ => tp.text_secondary,
    }
}

pub fn codex_status_label_zh(status: &str, phase: &str) -> String {
    let p = phase.trim();
    if !p.is_empty() && status.eq_ignore_ascii_case("running") {
        return truncate_chars(p, 18);
    }
    match status.trim().to_ascii_lowercase().as_str() {
        "running" | "working" | "active" => "执行中".to_string(),
        "thinking" => "思考中".to_string(),
        "starting" => "启动中".to_string(),
        "queued" | "pending" => "排队中".to_string(),
        "done" | "completed" => "已完成".to_string(),
        "stopped" | "killed" | "aborted" => "已停止".to_string(),
        "failed" | "error" => "异常".to_string(),
        other if !other.is_empty() => truncate_chars(other, 14),
        _ => "待命".to_string(),
    }
}

pub fn default_role_presets() -> Vec<CodexRolePresetDto> {
    vec![
        CodexRolePresetDto {
            id: "architect".to_string(),
            name: "架构总师".to_string(),
            description: "第一性深度架构设计、疑难根因定位与重型改造".to_string(),
            default_provider: "auto".to_string(),
            default_permission: "full".to_string(),
            default_reasoning: "xhigh".to_string(),
        },
        CodexRolePresetDto {
            id: "coder".to_string(),
            name: "全栈主力".to_string(),
            description: "端到端代码实现、测试验证与交付收口".to_string(),
            default_provider: "auto".to_string(),
            default_permission: "full".to_string(),
            default_reasoning: "high".to_string(),
        },
        CodexRolePresetDto {
            id: "worker".to_string(),
            name: "高频苦力".to_string(),
            description: "明确边界内的批量编码、单测补充与重构（DeepSeek 省钱优先）".to_string(),
            default_provider: "deepseek".to_string(),
            default_permission: "workspace".to_string(),
            default_reasoning: "medium".to_string(),
        },
        CodexRolePresetDto {
            id: "auditor".to_string(),
            name: "红队QA".to_string(),
            description: "只读深度审查、安全与竞态狩猎，输出分级证据".to_string(),
            default_provider: "auto".to_string(),
            default_permission: "readonly".to_string(),
            default_reasoning: "high".to_string(),
        },
        CodexRolePresetDto {
            id: "researcher".to_string(),
            name: "极速调研".to_string(),
            description: "只读全仓扫描与一手证据收集，低成本极速返航".to_string(),
            default_provider: "deepseek".to_string(),
            default_permission: "readonly".to_string(),
            default_reasoning: "medium".to_string(),
        },
    ]
}

fn short_time_text(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return "-".to_string();
    }
    if t.len() >= 19 && t.contains('T') {
        return t[11..19].to_string();
    }
    // 毫秒时间戳转换为简短标记
    if t.chars().all(|c| c.is_ascii_digit()) && t.len() >= 10 {
        return format!("ts:{}", &t[t.len().saturating_sub(6)..]);
    }
    truncate_chars(t, 16)
}

fn paint_quota_bar(ui: &mut Ui, tp: &ThemePalette, label: &str, pct: Option<f64>) {
    let val = pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let col = if val >= 92.0 {
        tp.semantic_err
    } else if val >= 75.0 {
        tp.semantic_warn
    } else {
        tp.semantic_ok
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(mono_meta(label, type_scale::MICRO, tp.text_muted));
        let bar_w = 46.0_f32;
        let (rect, _) = ui.allocate_exact_size(vec2(bar_w, 6.0), Sense::hover());
        let cr = CornerRadius::same(3);
        ui.painter()
            .rect_filled(rect, cr, palette::with_alpha(tp.surface_3, 210));
        if pct.is_some() {
            let fill_w = (rect.width() * (val as f32 / 100.0)).max(2.0);
            let fill_rect = egui::Rect::from_min_size(rect.min, vec2(fill_w, rect.height()));
            ui.painter().rect_filled(fill_rect, cr, col);
        }
        let txt = pct
            .map(|p| format!("{p:.0}%"))
            .unwrap_or_else(|| "--".to_string());
        ui.label(mono_meta(txt, type_scale::MICRO, col));
    });
}

/// 左栏顶部：紧凑「Codex 三池分时电价雷达」卡片。
#[allow(dead_code)]
pub fn render_pool_radar_card(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut CodexDeckState,
    pool_fallback: Option<&CodexPoolStatus>,
    elapsed: f32,
) {
    let tp = active_palette();
    let pool = state
        .overview
        .as_ref()
        .map(|o| &o.pool)
        .or(pool_fallback)
        .cloned()
        .unwrap_or_default();

    let is_offpeak = pool.deepseek_pricing.is_offpeak();
    let pricing_col = if is_offpeak {
        tp.semantic_ok
    } else {
        tp.semantic_warn
    };

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 244 } else { 224 },
        ))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(pricing_col, if tp.is_light { 120 } else { 145 }),
        ))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::symmetric(9, 8))
        .show(ui, |ui| {
            // 第一行：DeepSeek 分时电价徽章 + 累计花费/省钱
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                let dp_label = format!("DS {}", pool.deepseek_pricing.display_label());
                semantic_badge(ui, &tp, &dp_label, pricing_col);
                let saved_txt = format!("省 ¥{:.2}", pool.totals.total_saved_cny);
                semantic_badge(ui, &tp, &saved_txt, tp.accent_highlight);
                if pool.totals.total_cost_cny > 0.0 {
                    ui.label(mono_meta(
                        format!("¥{:.2}", pool.totals.total_cost_cny),
                        type_scale::MICRO,
                        tp.text_muted,
                    ));
                }
            });

            let switch_hint = pool.deepseek_pricing.switch_hint();
            if !switch_hint.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(truncate_chars(switch_hint, 34))
                        .size(type_scale::MICRO)
                        .color(tp.text_muted),
                );
            }

            ui.add_space(5.0);

            // 第二行：5 档路由模式快切芯片
            let active_mode = pool.effective_routing_mode().to_ascii_lowercase();
            let modes = [
                ("smart", "智能", tp.accent_primary),
                ("auto", "自动", tp.accent_secondary),
                ("official", "官方", tp.semantic_ok),
                ("ssll", "SSLL", tp.semantic_warn),
                ("deepseek", "DS", tp.accent_secondary),
            ];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for (id, lbl, col) in modes {
                    let selected = active_mode == id;
                    if interactive_chip(ui, &tp, lbl, selected, col).clicked() && !selected {
                        state.busy = true;
                        api.update_codex_pool(Some(id.to_string()), false);
                    }
                }
            });

            ui.add_space(5.0);

            // 第三行：官方 5h / 7d 额度进度条 + 冷却提示与清冷却按钮
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 3.0);
                paint_quota_bar(ui, &tp, "5h", pool.official_quota.primary_used_pct);
                paint_quota_bar(ui, &tp, "7d", pool.official_quota.secondary_used_pct);
            });

            if pool.is_official_cooling_down() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                    let reason = pool
                        .cooling_reason_text()
                        .unwrap_or("官方额度冷却中，自动切 SSLL/DS");
                    semantic_badge(ui, &tp, &truncate_chars(reason, 22), tp.semantic_warn);
                    if micro_pill_button(ui, "清冷却", tp.semantic_ok, true).clicked() {
                        state.busy = true;
                        api.update_codex_pool(None, true);
                    }
                });
            }

            if state.loaded && !pool.available && !pool.codex_binary_found {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ir.center(),
                        11.0,
                        IconKind::Warn,
                        tp.semantic_warn,
                        elapsed,
                    );
                    ui.label(
                        RichText::new("未检测到 codex CLI")
                            .size(type_scale::MICRO)
                            .color(tp.semantic_warn),
                    );
                });
            }
        });
}

/// 微信 / 钉钉风格圆角方形群/成员头像徽章（支持右上角 7px 呼吸在线圆点，字体严格 >= 11.0px）。
pub fn paint_im_avatar_badge(
    ui: &mut Ui,
    size: f32,
    label: &str,
    accent: Color32,
    online_dot: Option<Color32>,
    clickable: bool,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let sense = if clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), sense);
    let corner = if tp.use_chamfer {
        CornerRadius::same(4)
    } else {
        CornerRadius::same((size * 0.26).clamp(6.0, 10.0) as u8)
    };
    let bg = palette::mix_color(
        tp.surface_2,
        accent,
        if tp.is_light { 0.18 } else { 0.30 },
        245,
    );
    ui.painter().rect_filled(rect, corner, bg);
    ui.painter().rect_stroke(
        rect,
        corner,
        Stroke::new(1.0_f32, palette::with_alpha(accent, if tp.is_light { 165 } else { 200 })),
        egui::StrokeKind::Inside,
    );

    let short = label.trim();
    let char_cnt = short.chars().count();
    let font_px = if char_cnt >= 3 {
        11.0_f32
    } else if size >= 32.0 {
        13.0_f32
    } else {
        11.5_f32
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        short,
        egui::FontId::proportional(font_px),
        accent,
    );

    if let Some(dot_col) = online_dot {
        let dot_center = egui::pos2(rect.max.x - 2.0, rect.min.y + 2.0);
        let pulse = 0.5 + 0.5 * (elapsed * 4.2).sin();
        ui.painter().circle_filled(
            dot_center,
            4.8 + pulse * 1.4,
            palette::with_alpha(dot_col, 72),
        );
        ui.painter()
            .circle_filled(dot_center, 3.5, dot_col);
        ui.painter().circle_stroke(
            dot_center,
            3.5,
            Stroke::new(1.0_f32, tp.surface_1),
        );
    }

    if clickable && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// 左栏顶部超紧凑「三池省钱与路由微条」（折叠成 2 紧凑行，不挤压下方 IM 群聊列表高度）。
pub fn render_compact_pool_bar(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut CodexDeckState,
    pool_fallback: Option<&CodexPoolStatus>,
    elapsed: f32,
) {
    let tp = active_palette();
    let pool = state
        .overview
        .as_ref()
        .map(|o| &o.pool)
        .or(pool_fallback)
        .cloned()
        .unwrap_or_default();

    let is_offpeak = pool.deepseek_pricing.is_offpeak();
    let pricing_col = if is_offpeak {
        tp.semantic_ok
    } else {
        tp.semantic_warn
    };

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 244 } else { 222 },
        ))
        .stroke(Stroke::new(
            0.9_f32,
            palette::with_alpha(pricing_col, if tp.is_light { 105 } else { 130 }),
        ))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 8 }))
        .inner_margin(Margin::symmetric(7, 6))
        .show(ui, |ui| {
            // 第 1 行：DS 峰/闲 · 省 ¥x.xx · 5h/7d 额度百分比 + 可选清冷却
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                let dp_short = if is_offpeak { "DS 闲时" } else { "DS 高峰" };
                semantic_badge(ui, &tp, dp_short, pricing_col);
                let saved_txt = format!("省 ¥{:.2}", pool.totals.total_saved_cny);
                semantic_badge(ui, &tp, &saved_txt, tp.accent_highlight);
                let q5 = pool
                    .official_quota
                    .primary_used_pct
                    .map(|p| format!("{p:.0}%"))
                    .unwrap_or_else(|| "--".to_string());
                let q7 = pool
                    .official_quota
                    .secondary_used_pct
                    .map(|p| format!("{p:.0}%"))
                    .unwrap_or_else(|| "--".to_string());
                ui.label(mono_meta(
                    format!("5h {q5} / 7d {q7}"),
                    type_scale::MICRO,
                    tp.text_muted,
                ));
                if pool.is_official_cooling_down()
                    && micro_pill_button(ui, "清冷却", tp.semantic_ok, true).clicked()
                {
                    state.busy = true;
                    api.update_codex_pool(None, true);
                }
            });

            ui.add_space(4.0);

            // 第 2 行：路由快切微芯片
            let active_mode = pool.effective_routing_mode().to_ascii_lowercase();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                for (id, lbl, col) in [
                    ("smart", "智能", tp.accent_primary),
                    ("auto", "自动", tp.accent_secondary),
                    ("official", "官方", tp.semantic_ok),
                    ("ssll", "SSLL", tp.semantic_warn),
                    ("deepseek", "DS", tp.accent_secondary),
                ] {
                    let selected = active_mode == id;
                    if micro_pill_button(ui, lbl, col, selected).clicked() && !selected {
                        state.busy = true;
                        api.update_codex_pool(Some(id.to_string()), false);
                    }
                }
            });

            let _ = elapsed;
        });
}

/// 主区顶部：可折叠 4 合 1 行内发起工坊（不弹窗遮挡视野）。
pub fn render_workshop_drawer(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut CodexDeckState,
    elapsed: f32,
) {
    let Some(mode) = state.workshop_mode else {
        return;
    };
    let tp = active_palette();
    let accent = match mode {
        CodexWorkshopMode::Spawn => tp.accent_primary,
        CodexWorkshopMode::Council => tp.seal_red,
        CodexWorkshopMode::Pipeline => tp.semantic_ok,
        CodexWorkshopMode::Salvage => tp.accent_secondary,
    };

    block_card(ui, &tp, Some(accent), |ui| {
        // 工坊页头 + 模式快速切换 + 收起按钮
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            for m in [
                CodexWorkshopMode::Spawn,
                CodexWorkshopMode::Council,
                CodexWorkshopMode::Pipeline,
                CodexWorkshopMode::Salvage,
            ] {
                if interactive_chip(ui, &tp, m.label_zh(), m == mode, accent).clicked() && m != mode
                {
                    state.toggle_workshop(m, api);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if micro_pill_button(ui, "收起", tp.text_secondary, false).clicked() {
                    state.workshop_mode = None;
                }
            });
        });
        ui.add_space(8.0);

        match mode {
            CodexWorkshopMode::Spawn => render_workshop_spawn(ui, api, state, elapsed),
            CodexWorkshopMode::Council => render_workshop_council(ui, api, state, elapsed),
            CodexWorkshopMode::Pipeline => render_workshop_pipeline(ui, api, state, elapsed),
            CodexWorkshopMode::Salvage => render_workshop_salvage(ui, api, state, elapsed),
        }
    });
    ui.add_space(8.0);
}

fn render_workshop_spawn(ui: &mut Ui, api: &ApiHub, state: &mut CodexDeckState, elapsed: f32) {
    let tp = active_palette();
    let presets: Vec<CodexRolePresetDto> = state
        .overview
        .as_ref()
        .filter(|o| !o.role_presets.is_empty())
        .map(|o| o.role_presets.clone())
        .unwrap_or_else(default_role_presets);

    // 0. 三档引擎切换芯片（双引擎并发主推 / 仅 Codex CLI / 仅 Soul 本体会话）
    let is_dual = state.is_dual_spawn_engine();
    let is_soul = state.is_soul_spawn_engine();
    let is_codex = !is_dual && !is_soul;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.label(bold_text("开群引擎:", type_scale::MICRO, tp.text_secondary));
        let dual_chip = interactive_chip(
            ui,
            &tp,
            "双引擎并发 (CLI + Soul 同时拉起)",
            is_dual,
            tp.semantic_ok,
        )
        .on_hover_text("一键同时拉起 Codex CLI 专家与 Soul 本体分身进入同一个联合作战群讨论协作");
        if dual_chip.clicked() && !is_dual {
            state.spawn_engine = "dual".to_string();
        }
        let codex_chip = interactive_chip(
            ui,
            &tp,
            "仅 Codex CLI (GPT / DeepSeek)",
            is_codex,
            tp.accent_primary,
        )
        .on_hover_text("走三池智能路由唤起本机 Codex CLI，强在全仓工程 / Diff / 省钱");
        if codex_chip.clicked() && !is_codex {
            state.spawn_engine = "codex".to_string();
        }
        let soul_chip = interactive_chip(
            ui,
            &tp,
            "仅 Soul 本体会话 (共享 ECHO)",
            is_soul,
            tp.accent_secondary,
        )
        .on_hover_text("调用原生 /api/team/soul/spawn 唤起 AgentSoul 本体分身，共享记忆、人格、技能与书房上下文");
        if soul_chip.clicked() && !is_soul {
            state.spawn_engine = "soul".to_string();
        }
    });
    ui.add_space(3.0);
    ui.label(
        RichText::new(if is_dual {
            "联合作战群：填一个任务目标，同时拉起 CLI 侧（强工程/Diff）+ Soul 本体侧（共享 ECHO 记忆与人格）同群并发讨论。"
        } else if is_soul {
            "AgentSoul 本体分身：共享 ECHO 记忆、人格、技能与书房上下文，直接加入 Swarm 群聊协作。"
        } else {
            "本机 Codex CLI 三池路由：支持 Official / SSLL-GPT / DeepSeek 智能切换、源码 Diff 与看门狗护航。"
        })
        .size(type_scale::MICRO)
        .color(tp.text_muted),
    );
    ui.add_space(6.0);

    if is_dual {
        // ── 模式 A：双引擎并发 (CLI + Soul 同时拉起) ──
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            if let Some(ref target_sid) = state.spawn_target_swarm_id.clone() {
                semantic_badge(
                    ui,
                    &tp,
                    &format!("并入现有群: {}", truncate_chars(target_sid, 16)),
                    tp.semantic_ok,
                );
                if micro_pill_button(ui, "改为新建群", tp.text_secondary, false).clicked() {
                    state.spawn_target_swarm_id = None;
                }
            } else {
                ui.label(RichText::new("群标题").size(type_scale::MICRO).color(tp.text_muted));
                ui.add_sized(
                    vec2(170.0, 24.0),
                    TextEdit::singleline(&mut state.spawn_swarm_title)
                        .hint_text("任务群名称（留空自动生成）"),
                );
            }
            ui.label(RichText::new("CLI 工作区").size(type_scale::MICRO).color(tp.text_muted));
            let cwd_w = (ui.available_width() - 90.0).clamp(150.0, 300.0);
            ui.add_sized(
                vec2(cwd_w, 24.0),
                TextEdit::singleline(&mut state.spawn_cwd).hint_text("可选工作目录（Soul 自动继承书房）"),
            );
        });
        ui.add_space(5.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
            ui.label(bold_text("CLI 侧人数:", type_scale::MICRO, tp.accent_primary));
            for n in [1u64, 2, 3] {
                let lbl = format!("{n} 人");
                if micro_pill_button(ui, &lbl, tp.accent_primary, state.dual_cli_count == n)
                    .clicked()
                {
                    state.dual_cli_count = n;
                }
            }
            ui.add_space(4.0);
            ui.label(RichText::new("算力池:").size(type_scale::MICRO).color(tp.text_muted));
            for (id, lbl) in [
                ("auto", "自动"),
                ("official", "官方"),
                ("ssll", "SSLL"),
                ("deepseek", "DeepSeek"),
            ] {
                let sel = state.spawn_provider == id;
                if micro_pill_button(ui, lbl, provider_accent(id), sel).clicked() {
                    state.spawn_provider = id.to_string();
                }
            }
            ui.add_space(8.0);
            ui.label(bold_text("Soul 侧人数:", type_scale::MICRO, tp.accent_secondary));
            for n in [1u64, 2, 3] {
                let lbl = format!("{n} 人");
                if micro_pill_button(ui, &lbl, tp.accent_secondary, state.dual_soul_count == n)
                    .clicked()
                {
                    state.dual_soul_count = n;
                }
            }
        });
        ui.add_space(6.0);

        let prompt_w = ui.available_width().max(180.0);
        ui.add_sized(
            vec2(prompt_w, 54.0),
            TextEdit::multiline(&mut state.spawn_prompt)
                .desired_rows(2)
                .hint_text("输入联合作战总目标（CLI 侧攻工程与 Diff，Soul 本体侧带 ECHO 记忆同群讨论）..."),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            let can_send = !state.busy && !state.spawn_prompt.trim().is_empty();
            let btn_lbl = if state.busy {
                "并发拉起中..."
            } else {
                "同时拉起两批专家入群"
            };
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                btn_lbl,
                tp.semantic_ok,
                can_send,
                elapsed,
            )
            .clicked()
                && can_send
            {
                let goal = state.spawn_prompt.trim().to_string();
                let title = if !state.spawn_swarm_title.trim().is_empty() {
                    state.spawn_swarm_title.trim().to_string()
                } else {
                    format!("联合作战 · {}", truncate_chars(&goal, 18))
                };
                let target_swarm = state.spawn_target_swarm_id.clone();
                let room_key = target_swarm
                    .as_deref()
                    .map(|sid| format!("swarm:{sid}"))
                    .unwrap_or_else(|| "lobby".to_string());
                state.busy = true;
                state.push_local_user_message(
                    room_key,
                    None,
                    format!(
                        "[双引擎并发 CLI {} + Soul {}] {goal}",
                        state.dual_cli_count, state.dual_soul_count
                    ),
                );
                api.spawn_dual_batch_team(
                    title,
                    goal,
                    state.spawn_cwd.trim().to_string(),
                    state.spawn_provider.trim().to_string(),
                    state.dual_cli_count.clamp(1, 3),
                    state.dual_soul_count.clamp(1, 3),
                    target_swarm,
                );
                state.spawn_prompt.clear();
                state.workshop_mode = None;
            }
            ui.label(mono_meta(
                format!(
                    "预计拉起: CLI {} 席 + Soul 本体 {} 席",
                    state.dual_cli_count, state.dual_soul_count
                ),
                type_scale::MICRO,
                tp.text_muted,
            ));
        });
        return;
    }

    // ── 模式 B/C：仅 Codex CLI 或 仅 Soul 本体会话 ──
    // 1. 5 大角色一键预设芯片（对双引擎均生效）
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.label(bold_text("角色预设:", type_scale::MICRO, tp.text_secondary));
        for p in &presets {
            let active = state.spawn_role == p.id;
            let col = if is_soul {
                tp.accent_secondary
            } else {
                provider_accent(&p.default_provider)
            };
            let resp = interactive_chip(ui, &tp, &p.name, active, col);
            if !p.description.is_empty() {
                let _ = resp.clone().on_hover_text(&p.description);
            }
            if resp.clicked() {
                state.apply_role_preset(p);
            }
        }
    });
    ui.add_space(6.0);

    // 2. 名称 + 工作区（Soul 引擎自动隐藏工作区输入并标明继承书房与记忆）
    if is_soul {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(RichText::new("分身名").size(type_scale::MICRO).color(tp.text_muted));
            ui.add_sized(
                vec2(124.0, 24.0),
                TextEdit::singleline(&mut state.spawn_name).hint_text("留空按角色命名"),
            );
            semantic_badge(ui, &tp, "自动继承当前 Soul 书房与记忆", tp.accent_secondary);
            if let Some(ref target_sid) = state.spawn_target_swarm_id.clone() {
                semantic_badge(
                    ui,
                    &tp,
                    &format!("入现有群: {}", truncate_chars(target_sid, 16)),
                    tp.semantic_ok,
                );
                if micro_pill_button(ui, "改为新建群", tp.text_secondary, false).clicked() {
                    state.spawn_target_swarm_id = None;
                }
            } else {
                ui.label(RichText::new("群标题").size(type_scale::MICRO).color(tp.text_muted));
                let title_w = (ui.available_width() - 60.0).clamp(130.0, 240.0);
                ui.add_sized(
                    vec2(title_w, 24.0),
                    TextEdit::singleline(&mut state.spawn_swarm_title)
                        .hint_text("可选，留空自动生成"),
                );
            }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(RichText::new("名称").size(type_scale::MICRO).color(tp.text_muted));
            ui.add_sized(
                vec2(120.0, 24.0),
                TextEdit::singleline(&mut state.spawn_name).hint_text("自动命名"),
            );
            ui.label(RichText::new("工作区").size(type_scale::MICRO).color(tp.text_muted));
            let cwd_w = (ui.available_width() - 120.0).clamp(150.0, 320.0);
            ui.add_sized(
                vec2(cwd_w, 24.0),
                TextEdit::singleline(&mut state.spawn_cwd).hint_text("工作目录路径"),
            );
            if let Some(ref target_sid) = state.spawn_target_swarm_id.clone() {
                semantic_badge(
                    ui,
                    &tp,
                    &format!("关联群: {}", truncate_chars(target_sid, 14)),
                    tp.semantic_ok,
                );
                if micro_pill_button(ui, "解绑群", tp.text_secondary, false).clicked() {
                    state.spawn_target_swarm_id = None;
                }
            }
        });
        ui.add_space(5.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
            ui.label(RichText::new("算力池:").size(type_scale::MICRO).color(tp.text_muted));
            for (id, lbl) in [
                ("auto", "自动"),
                ("official", "官方"),
                ("ssll", "SSLL"),
                ("deepseek", "DeepSeek"),
            ] {
                let sel = state.spawn_provider == id;
                if micro_pill_button(ui, lbl, provider_accent(id), sel).clicked() {
                    state.spawn_provider = id.to_string();
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("权限:").size(type_scale::MICRO).color(tp.text_muted));
            for (id, lbl) in [("readonly", "只读"), ("workspace", "工作区"), ("full", "全权限")] {
                let sel = state.spawn_permission == id;
                if micro_pill_button(ui, lbl, tp.accent_secondary, sel).clicked() {
                    state.spawn_permission = id.to_string();
                }
            }
            ui.add_space(6.0);
            ui.label(RichText::new("深度:").size(type_scale::MICRO).color(tp.text_muted));
            for (id, lbl) in [("medium", "中"), ("high", "高"), ("xhigh", "极深")] {
                let sel = state.spawn_reasoning == id;
                if micro_pill_button(ui, lbl, tp.accent_highlight, sel).clicked() {
                    state.spawn_reasoning = id.to_string();
                }
            }
        });
    }
    ui.add_space(6.0);

    let prompt_w = ui.available_width().max(180.0);
    let prompt_hint = if is_soul {
        "输入交给 Soul 本体会话专家的任务或讨论议题（自动共享 ECHO 记忆与书房上下文）..."
    } else {
        "输入派发给 Codex 专家的任务指令（支持中文与文件路径）..."
    };
    ui.add_sized(
        vec2(prompt_w, 54.0),
        TextEdit::multiline(&mut state.spawn_prompt)
            .desired_rows(2)
            .hint_text(prompt_hint),
    );
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        let can_send = !state.busy && !state.spawn_prompt.trim().is_empty();
        let btn_label = if is_soul {
            if state.busy {
                "唤起中..."
            } else {
                "唤起 Soul 本体专家入群"
            }
        } else if state.busy {
            "派发中..."
        } else {
            "立即派发专家"
        };
        let btn_accent = if is_soul {
            tp.accent_secondary
        } else {
            tp.accent_primary
        };
        if action_pill_button(
            ui,
            Some(IconKind::Sparkles),
            btn_label,
            btn_accent,
            can_send,
            elapsed,
        )
        .clicked()
            && can_send
        {
            let prompt = state.spawn_prompt.trim().to_string();
            if is_soul {
                let role_id = state.spawn_role.trim().to_string();
                let role_zh = role_label_zh(&role_id);
                let member_name = if !state.spawn_name.trim().is_empty() {
                    state.spawn_name.trim().to_string()
                } else {
                    role_zh.to_string()
                };
                let title = if !state.spawn_swarm_title.trim().is_empty() {
                    state.spawn_swarm_title.trim().to_string()
                } else {
                    format!("Soul 协作 · {}", truncate_chars(&prompt, 18))
                };
                let target_swarm = state.spawn_target_swarm_id.clone();
                let room_key = target_swarm
                    .as_deref()
                    .map(|sid| format!("swarm:{sid}"))
                    .unwrap_or_else(|| "lobby".to_string());
                state.busy = true;
                state.push_local_user_message(
                    room_key,
                    None,
                    format!("[唤起 Soul {role_zh}] {prompt}"),
                );
                api.spawn_soul_team_member(title, member_name, role_id, prompt, target_swarm);
                state.spawn_prompt.clear();
                state.workshop_mode = None;
            } else {
                let mut payload = json!({
                    "name": state.spawn_name.trim(),
                    "rolePreset": state.spawn_role.trim(),
                    "provider": state.spawn_provider.trim(),
                    "permissionPreset": state.spawn_permission.trim(),
                    "reasoningEffort": state.spawn_reasoning.trim(),
                    "cwd": state.spawn_cwd.trim(),
                    "prompt": prompt,
                });
                if let Some(ref target_sid) = state.spawn_target_swarm_id {
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("swarmId".to_string(), serde_json::Value::String(target_sid.clone()));
                    }
                }
                let room_key = state
                    .spawn_target_swarm_id
                    .as_deref()
                    .map(|sid| format!("swarm:{sid}"))
                    .unwrap_or_else(|| "lobby".to_string());
                state.busy = true;
                state.push_local_user_message(
                    room_key,
                    None,
                    format!("[派发 {}] {prompt}", role_label_zh(&state.spawn_role)),
                );
                api.spawn_codex_agent(payload);
                state.spawn_prompt.clear();
                state.workshop_mode = None;
            }
        }
    });
}

fn render_workshop_council(ui: &mut Ui, api: &ApiHub, state: &mut CodexDeckState, elapsed: f32) {
    let tp = active_palette();
    ui.label(
        RichText::new("一键拉起蓝方架构总师 + 红方独立 QA 并发交锋（可选 3 号位 DeepSeek 极速调研）")
            .size(type_scale::MICRO)
            .color(tp.text_secondary),
    );
    ui.add_space(6.0);

    let w = ui.available_width().max(180.0);
    ui.add_sized(
        vec2(w, 48.0),
        TextEdit::multiline(&mut state.council_topic)
            .desired_rows(2)
            .hint_text("输入红蓝对抗议题（例如：审查本次支付并发与状态机边界漏洞）..."),
    );
    ui.add_space(5.0);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.label(RichText::new("工作区").size(type_scale::MICRO).color(tp.text_muted));
        ui.add_sized(
            vec2(220.0, 24.0),
            TextEdit::singleline(&mut state.council_cwd),
        );
        if interactive_chip(
            ui,
            &tp,
            if state.council_include_researcher {
                "已含 3 号位 DeepSeek 调研"
            } else {
                "+ 3 号位 DeepSeek 调研"
            },
            state.council_include_researcher,
            tp.accent_secondary,
        )
        .clicked()
        {
            state.council_include_researcher = !state.council_include_researcher;
        }
        let can_send = !state.busy && !state.council_topic.trim().is_empty();
        if action_pill_button(
            ui,
            Some(IconKind::CommitteeGroup),
            if state.busy { "开席中..." } else { "启动红蓝对抗议会" },
            tp.seal_red,
            can_send,
            elapsed,
        )
        .clicked()
            && can_send
        {
            let topic = state.council_topic.trim().to_string();
            let cwd = state.council_cwd.trim().to_string();
            state.busy = true;
            state.push_local_user_message("lobby", None, format!("[红蓝议会] {topic}"));
            api.start_codex_council(topic, cwd, state.council_include_researcher);
            state.council_topic.clear();
            state.workshop_mode = None;
        }
    });
}

fn render_workshop_pipeline(ui: &mut Ui, api: &ApiHub, state: &mut CodexDeckState, elapsed: f32) {
    let tp = active_palette();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.label(bold_text("接力预设:", type_scale::MICRO, tp.text_secondary));
        for (id, lbl) in [
            ("build_audit_fix", "实现 -> 红队审计 -> 修复终验"),
            ("research_build_verify", "调研 -> 实现 -> 补测"),
        ] {
            let sel = state.pipeline_preset == id;
            if interactive_chip(ui, &tp, lbl, sel, tp.semantic_ok).clicked() {
                state.pipeline_preset = id.to_string();
            }
        }
    });
    ui.add_space(6.0);

    let w = ui.available_width().max(180.0);
    ui.add_sized(
        vec2(w, 48.0),
        TextEdit::multiline(&mut state.pipeline_goal)
            .desired_rows(2)
            .hint_text("输入串联流水线总目标，完成后自动交接给下一阶段专家..."),
    );
    ui.add_space(5.0);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        ui.label(RichText::new("工作区").size(type_scale::MICRO).color(tp.text_muted));
        ui.add_sized(
            vec2(220.0, 24.0),
            TextEdit::singleline(&mut state.pipeline_cwd),
        );
        let can_send = !state.busy && !state.pipeline_goal.trim().is_empty();
        if action_pill_button(
            ui,
            Some(IconKind::Play),
            if state.busy { "启动中..." } else { "启动串联接力" },
            tp.semantic_ok,
            can_send,
            elapsed,
        )
        .clicked()
            && can_send
        {
            let goal = state.pipeline_goal.trim().to_string();
            let cwd = state.pipeline_cwd.trim().to_string();
            state.busy = true;
            state.push_local_user_message("lobby", None, format!("[串联流水线] {goal}"));
            api.start_codex_pipeline(state.pipeline_preset.clone(), goal, cwd);
            state.pipeline_goal.clear();
            state.workshop_mode = None;
        }
    });
}

fn render_workshop_salvage(ui: &mut Ui, api: &ApiHub, state: &mut CodexDeckState, elapsed: f32) {
    let tp = active_palette();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.add_sized(
            vec2(210.0, 24.0),
            TextEdit::singleline(&mut state.sessions_query)
                .hint_text("按路径 / 会话 ID / 关键词过滤..."),
        );
        if action_pill_button(
            ui,
            Some(IconKind::RefreshSync),
            if state.sessions_loading {
                "扫描中..."
            } else {
                "扫描近 14 天会话"
            },
            tp.accent_secondary,
            true,
            elapsed,
        )
        .clicked()
            && !state.sessions_loading
        {
            state.sessions_loading = true;
            let q = state.sessions_query.trim();
            api.fetch_codex_sessions(if q.is_empty() {
                None
            } else {
                Some(q.to_string())
            });
        }
        ui.label(mono_meta(
            format!("已发现 {} 条", state.sessions.len()),
            type_scale::MICRO,
            tp.text_muted,
        ));
    });
    ui.add_space(6.0);

    if state.sessions.is_empty() {
        ui.label(
            RichText::new("点击「扫描近 14 天会话」从 ~/.codex/sessions/ 打捞历史对话并一键接管续跑。")
                .size(type_scale::MICRO)
                .color(tp.text_muted),
        );
        return;
    }

    let q_low = state.sessions_query.trim().to_lowercase();
    let sessions_snapshot: Vec<CodexSessionSalvageDto> = state
        .sessions
        .iter()
        .filter(|s| {
            q_low.is_empty()
                || s.session_id.to_lowercase().contains(&q_low)
                || s.cwd.to_lowercase().contains(&q_low)
                || s.first_prompt.to_lowercase().contains(&q_low)
                || s.last_message.to_lowercase().contains(&q_low)
        })
        .take(20)
        .cloned()
        .collect();

    ScrollArea::vertical()
        .id_salt("codex_salvage_sessions_scroll")
        .max_height(150.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for s in &sessions_snapshot {
                let sel = state.selected_session_id.as_deref() == Some(s.session_id.as_str());
                let p_col = provider_accent(&s.provider_guess);
                let resp = Frame::NONE
                    .fill(if sel {
                        palette::mix_color(tp.surface_2, p_col, 0.14, 240)
                    } else {
                        tp.surface_1
                    })
                    .stroke(Stroke::new(
                        if sel { 1.25_f32 } else { 0.85_f32 },
                        palette::with_alpha(if sel { p_col } else { tp.hairline }, 180),
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            semantic_badge(ui, &tp, provider_label_zh(&s.provider_guess), p_col);
                            ui.label(mono_meta(
                                truncate_chars(&s.session_id, 14),
                                type_scale::MICRO,
                                tp.text_primary,
                            ));
                            ui.label(mono_meta(
                                format!("{} · {} tok", truncate_chars(&s.model, 18), s.total_tokens),
                                type_scale::MICRO,
                                tp.text_muted,
                            ));
                        });
                        if !s.first_prompt.trim().is_empty() {
                            ui.label(
                                RichText::new(truncate_chars(&s.first_prompt, 84))
                                    .size(type_scale::MICRO)
                                    .color(tp.text_secondary),
                            );
                        }
                    })
                    .response
                    .interact(Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    state.selected_session_id = Some(s.session_id.clone());
                }
                ui.add_space(4.0);
            }
        });

    if let Some(sel_id) = state.selected_session_id.clone() {
        let sel_cwd = state
            .sessions
            .iter()
            .find(|s| s.session_id == sel_id)
            .map(|s| s.cwd.clone())
            .unwrap_or_default();
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            let input_w = (ui.available_width() - 180.0).max(160.0);
            ui.add_sized(
                vec2(input_w, 26.0),
                TextEdit::singleline(&mut state.salvage_prompt).hint_text("输入续跑指令..."),
            );
            for (pid, lbl) in [("auto", "自动"), ("official", "官方"), ("ssll", "SSLL"), ("deepseek", "DS")] {
                let active = state.salvage_provider == pid;
                if micro_pill_button(ui, lbl, provider_accent(pid), active).clicked() {
                    state.salvage_provider = pid.to_string();
                }
            }
            if action_pill_button(
                ui,
                Some(IconKind::Play),
                "一键接管续跑",
                tp.accent_secondary,
                !state.busy,
                elapsed,
            )
            .clicked()
                && !state.busy
            {
                let prompt = if state.salvage_prompt.trim().is_empty() {
                    "请继续执行上一会话任务。".to_string()
                } else {
                    state.salvage_prompt.trim().to_string()
                };
                state.busy = true;
                api.resume_codex_session(
                    sel_id,
                    prompt,
                    sel_cwd,
                    Some(state.salvage_provider.clone()),
                );
                state.workshop_mode = None;
            }
        });
    }
}

/// 串联流水线 `1 -> 2 -> 3` 阶段灯条。
pub fn render_pipeline_progress_strip(ui: &mut Ui, pipeline: &CodexPipelineDto, elapsed: f32) {
    let tp = active_palette();
    let p_col = codex_status_accent(&pipeline.status);
    Frame::NONE
        .fill(palette::mix_color(
            tp.surface_1,
            p_col,
            if tp.is_light { 0.05 } else { 0.09 },
            235,
        ))
        .stroke(Stroke::new(0.9_f32, palette::with_alpha(p_col, 150)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                semantic_badge(ui, &tp, "串联流水线", p_col);
                ui.label(bold_text(
                    truncate_chars(
                        if pipeline.goal.trim().is_empty() {
                            &pipeline.preset
                        } else {
                            &pipeline.goal
                        },
                        36,
                    ),
                    type_scale::MICRO,
                    tp.text_primary,
                ));
                ui.add_space(4.0);
                for (idx, st) in pipeline.stages.iter().enumerate() {
                    if idx > 0 {
                        ui.label(mono_meta("->", type_scale::MICRO, tp.text_muted));
                    }
                    let sc = codex_status_accent(&st.status);
                    let is_cur = idx == pipeline.current_stage_idx && pipeline.is_active();
                    let lbl = format!(
                        "{}. {}",
                        idx + 1,
                        if st.name.trim().is_empty() {
                            role_label_zh(&st.role_preset)
                        } else {
                            st.name.as_str()
                        }
                    );
                    if is_cur {
                        status_beacon(ui, &lbl, sc, true, elapsed);
                    } else {
                        semantic_badge(ui, &tp, &lbl, sc);
                    }
                }
            });
        });
}

/// 专家气泡内部共享组件：顶行头像、名字、角色/三池/模型/回合标签与状态灯或时间戳。
#[allow(dead_code, clippy::too_many_arguments)]
fn render_codex_bubble_header(
    ui: &mut Ui,
    tp: &ThemePalette,
    agent: &CodexAgentDto,
    provider_override: Option<&str>,
    model_override: Option<&str>,
    turn_label: Option<&str>,
    right_time_label: Option<&str>,
    show_live_beacon: bool,
    elapsed: f32,
    act: &mut CodexBubbleAction,
) {
    let eff_provider = provider_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(agent.provider.as_str());
    let eff_model = model_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(agent.model.as_str());
    let p_col = provider_accent(eff_provider);
    let st_col = codex_status_accent(&agent.status);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
        let (av_rect, av_resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
        ui.painter()
            .circle_filled(av_rect.center(), 10.5, palette::with_alpha(p_col, 48));
        ui.painter().circle_stroke(
            av_rect.center(),
            10.5,
            Stroke::new(1.1_f32, palette::with_alpha(p_col, 210)),
        );
        let initial = agent
            .display_name()
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "C".to_string());
        ui.painter().text(
            av_rect.center(),
            egui::Align2::CENTER_CENTER,
            initial,
            egui::FontId::proportional(11.0),
            p_col,
        );
        if av_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if av_resp.clicked() {
            act.mention_agent_id = Some(agent.id.clone());
        }

        let name_resp = ui
            .add(
                egui::Label::new(bold_text(
                    truncate_chars(agent.display_name(), 24),
                    type_scale::CAPTION,
                    tp.text_primary,
                ))
                .sense(Sense::click()),
            )
            .on_hover_text("点击在底部输入舱 @ 此专家");
        if name_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if name_resp.clicked() {
            act.mention_agent_id = Some(agent.id.clone());
        }

        if !agent.role_preset.trim().is_empty() {
            semantic_badge(ui, tp, role_label_zh(&agent.role_preset), tp.accent_primary);
        }
        semantic_badge(ui, tp, provider_label_zh(eff_provider), p_col);
        if let Some(tl) = turn_label.filter(|s| !s.is_empty()) {
            semantic_badge(ui, tp, tl, tp.accent_highlight);
        }
        if !eff_model.trim().is_empty() {
            ui.label(mono_meta(
                truncate_chars(eff_model, 20),
                type_scale::MICRO,
                tp.text_muted,
            ));
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if show_live_beacon {
                let st_lbl = codex_status_label_zh(&agent.status, &agent.phase);
                status_beacon(ui, &st_lbl, st_col, agent.is_running(), elapsed);
            }
            if let Some(ts) = right_time_label.filter(|s| !s.is_empty() && *s != "-") {
                ui.label(mono_meta(ts, type_scale::MICRO, tp.text_muted));
            }
        });
    });
}

/// 专家气泡底部共享组件：遥测微条 + 预算熔断 + 看门狗一键「升 GPT 接管」+ 近期工具轨迹 + Diff/日志/@Ta 按钮。
fn render_codex_bubble_footer(
    ui: &mut Ui,
    tp: &ThemePalette,
    api: &ApiHub,
    agent: &CodexAgentDto,
    elapsed: f32,
    act: &mut CodexBubbleAction,
) {
    // 遥测微条：缓存命中% · 速度 tok/s · 花费/省钱 · 耗时
    let dur_txt = if agent.duration_ms >= 60_000 {
        format!("{:.1}m", agent.duration_ms as f64 / 60_000.0)
    } else if agent.duration_ms >= 1000 {
        format!("{:.1}s", agent.duration_ms as f64 / 1000.0)
    } else {
        "-".to_string()
    };
    let saved_seg = if agent.saved_cny > 0.0005 {
        format!(" · 省 ¥{:.2}", agent.saved_cny)
    } else {
        String::new()
    };
    ui.label(mono_meta(
        format!(
            "缓存 {:.0}% · {:.1} tok/s · ¥{:.3}{} · {} · 权限 {}",
            agent.cache_hit_pct,
            agent.tok_per_sec,
            agent.cost_cny,
            saved_seg,
            dur_txt,
            if agent.permission_preset.is_empty() {
                "default"
            } else {
                agent.permission_preset.as_str()
            }
        ),
        type_scale::MICRO,
        tp.text_muted,
    ));

    // 预算熔断提示
    if agent.budget_exceeded {
        ui.add_space(4.0);
        semantic_badge(ui, tp, "已触发输出预算熔断保护", tp.semantic_err);
    }

    // 卡顿看门狗告警条 + 一键「升 GPT 接管」按钮
    if let Some(ref warn) = agent.stall_warning {
        ui.add_space(5.0);
        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                tp.semantic_warn,
                if tp.is_light { 0.14 } else { 0.22 },
                245,
            ))
            .stroke(Stroke::new(1.0_f32, tp.semantic_warn))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ir.center(),
                        13.0,
                        IconKind::Warn,
                        tp.semantic_warn,
                        elapsed,
                    );
                    let msg = if agent.stall_seconds > 0 {
                        format!(
                            "看门狗告警 ({}s): {}",
                            agent.stall_seconds,
                            truncate_chars(warn, 54)
                        )
                    } else {
                        format!("看门狗告警: {}", truncate_chars(warn, 60))
                    };
                    ui.label(bold_text(msg, type_scale::MICRO, tp.semantic_warn));
                    if micro_pill_button(ui, "升 GPT 接管", tp.semantic_warn, true).clicked() {
                        api.switch_codex_agent_provider(agent.id.clone(), "auto".to_string());
                    }
                });
            });
    }

    // 近期工具轨迹微条（最后 2 条关键动作）
    if !agent.timeline.is_empty() {
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
            for ev in agent.timeline.iter().rev().take(2).rev() {
                let ec = timeline_kind_color(&ev.kind, tp);
                let txt = if !ev.title.trim().is_empty() {
                    format!("{} {}", ev.kind, truncate_chars(&ev.title, 22))
                } else {
                    truncate_chars(&ev.detail, 26)
                };
                semantic_badge(ui, tp, &txt, ec);
            }
        });
    }

    // 底行动作：内嵌可点击「查看源码 Diff (+X/-Y)」徽章 + 查看日志 + @Ta
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if let Some(ref ds) = agent.diff_summary {
            if ds.changed_files > 0 || !ds.files.is_empty() {
                let cf = ds.changed_files.max(ds.files.len());
                let lbl = format!(
                    "查看源码 Diff ({cf} 文件 +{} / -{})",
                    ds.insertions, ds.deletions
                );
                if micro_pill_button(ui, &lbl, tp.semantic_ok, true).clicked() {
                    act.open_diff_agent_id = Some(agent.id.clone());
                }
            }
        } else if micro_pill_button(ui, "源码 Diff", tp.accent_secondary, false).clicked() {
            act.open_diff_agent_id = Some(agent.id.clone());
        }

        if micro_pill_button(ui, "日志与轨迹", tp.text_secondary, false).clicked() {
            act.inspect_logs_agent_id = Some(agent.id.clone());
        }
        if micro_pill_button(ui, "@Ta 追问", tp.accent_primary, false).clicked() {
            act.mention_agent_id = Some(agent.id.clone());
        }
    });
}

/// 群聊消息流中的单条 Codex 专家气泡卡片（无多轮 `messages` 时的兼容视图）。
#[allow(dead_code)]
pub fn render_codex_agent_bubble(
    ui: &mut Ui,
    api: &ApiHub,
    agent: &CodexAgentDto,
    highlighted: bool,
    elapsed: f32,
) -> CodexBubbleAction {
    let mut act = CodexBubbleAction::default();
    let tp = active_palette();
    let p_col = provider_accent(&agent.provider);

    render_semantic_accent_card(ui, p_col, highlighted, |ui| {
        render_codex_bubble_header(
            ui, &tp, agent, None, None, None, None, true, elapsed, &mut act,
        );
        ui.add_space(6.0);

        // 主体发言内容（优先 last_message，否则取 output_tail 末尾摘要）
        let body = if !agent.last_message.trim().is_empty() {
            agent.last_message.trim().to_string()
        } else if !agent.output_tail.trim().is_empty() {
            let tail = agent.output_tail.trim();
            let lines: Vec<&str> = tail.lines().rev().take(6).collect();
            lines.into_iter().rev().collect::<Vec<_>>().join("\n")
        } else if agent.is_running() {
            "正在分析上下文并执行工具链...".to_string()
        } else {
            "任务已结束，可点击右侧「日志与轨迹」或「源码 Diff」查验完整输出。".to_string()
        };

        ui.label(
            RichText::new(truncate_chars(&body, 420))
                .size(type_scale::CAPTION)
                .color(tp.text_primary),
        );

        ui.add_space(6.0);
        render_codex_bubble_footer(ui, &tp, api, agent, elapsed, &mut act);
    });

    act
}

/// 渲染居中浅色 IM 系统事件胶囊（对应 `agent.messages` 中 `role == "system"`，如入群/切池事件）。
fn render_codex_system_strip(ui: &mut Ui, tp: &ThemePalette, msg: &CodexChatMessageDto) {
    let text = msg.text.trim();
    if text.is_empty() {
        return;
    }
    let ts = short_time_text(&msg.at);
    let label = if ts != "-" {
        format!("--- {} ({ts}) ---", truncate_chars(text, 160))
    } else {
        format!("--- {} ---", truncate_chars(text, 160))
    };
    ui.horizontal(|ui| {
        let avail = ui.available_width().max(120.0);
        ui.allocate_ui_with_layout(vec2(avail, 0.0), Layout::top_down(Align::Center), |ui| {
            Frame::NONE
                .fill(palette::with_alpha(
                    tp.surface_2,
                    if tp.is_light { 205 } else { 155 },
                ))
                .stroke(Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 115)))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(12, 4))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(label)
                            .size(type_scale::MICRO)
                            .color(tp.text_muted),
                    );
                });
        });
    });
}

/// 微信 / 钉钉风格右对齐用户气泡（主色轻填充气泡 + 右侧 `"我"` 28×28 圆角头像）。
fn render_im_user_bubble_inner(
    ui: &mut Ui,
    tp: &ThemePalette,
    target_mention: Option<&str>,
    turn_badge: Option<&str>,
    time_label: &str,
    text: &str,
    elapsed: f32,
) {
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        paint_im_avatar_badge(ui, 28.0, "我", tp.accent_primary, None, false, elapsed);
        let max_w = (ui.available_width() * 0.76).max(180.0);
        ui.allocate_ui_with_layout(vec2(max_w, 0.0), Layout::top_down(Align::Max), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 2.0);
                ui.label(bold_text("我", type_scale::MICRO, tp.accent_primary));
                if let Some(tgt) = target_mention.filter(|s| !s.trim().is_empty()) {
                    semantic_badge(ui, tp, &format!("@{tgt}"), tp.accent_highlight);
                }
                if let Some(tb) = turn_badge.filter(|s| !s.trim().is_empty()) {
                    semantic_badge(ui, tp, tb, tp.accent_highlight);
                }
                if !time_label.trim().is_empty() && time_label != "-" {
                    ui.label(mono_meta(time_label, type_scale::MICRO, tp.text_muted));
                }
            });
            ui.add_space(3.0);
            Frame::NONE
                .fill(palette::mix_color(
                    tp.surface_2,
                    tp.accent_primary,
                    if tp.is_light { 0.14 } else { 0.24 },
                    244,
                ))
                .stroke(Stroke::new(
                    0.95_f32,
                    palette::with_alpha(tp.accent_primary, 175),
                ))
                .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 11 }))
                .inner_margin(Margin::symmetric(11, 8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(text)
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                });
        });
    });
}

/// 渲染后端 `role == "user"` 的右对齐用户气泡（标题严格为 `"我"`）。
fn render_backend_user_bubble(
    ui: &mut Ui,
    tp: &ThemePalette,
    msg: &CodexChatMessageDto,
    elapsed: f32,
) {
    let ts = short_time_text(&msg.at);
    let turn_badge = if msg.turn_index > 0 {
        Some(format!("第 {} 轮", msg.turn_index))
    } else {
        None
    };
    render_im_user_bubble_inner(
        ui,
        tp,
        None,
        turn_badge.as_deref(),
        &ts,
        msg.text.trim(),
        elapsed,
    );
}

/// 微信 / 钉钉风格左对齐 CLI 专家单条消息气泡（左侧 28×28 圆角头像 + 上排昵称/CLI 徽章 + 76% 限宽柔和气泡框）。
#[allow(clippy::too_many_arguments)]
fn render_im_codex_left_bubble(
    ui: &mut Ui,
    tp: &ThemePalette,
    api: &ApiHub,
    agent: &CodexAgentDto,
    provider_str: &str,
    model_str: &str,
    turn_label: Option<&str>,
    time_label: Option<&str>,
    body_text: &str,
    highlighted: bool,
    show_footer: bool,
    elapsed: f32,
    act: &mut CodexBubbleAction,
) {
    let p_col = provider_accent(provider_str);
    let st_col = codex_status_accent(&agent.status);
    let online_dot = if agent.is_running() {
        Some(tp.semantic_ok)
    } else {
        None
    };
    let initial = agent
        .display_name()
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "C".to_string());

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let av_resp =
            paint_im_avatar_badge(ui, 28.0, &initial, p_col, online_dot, true, elapsed)
                .on_hover_text("点击在底部输入区 @ 此 CLI 专家");
        if av_resp.clicked() {
            act.mention_agent_id = Some(agent.id.clone());
        }

        let max_w = (ui.available_width() * 0.78).max(210.0);
        ui.allocate_ui_with_layout(vec2(max_w, 0.0), Layout::top_down(Align::Min), |ui| {
            // 上排：专家昵称 + CLI · 算力池徽章 + 角色 + 第 N 轮 + 时间/实时状态灯
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 2.0);
                let name_resp = ui
                    .add(
                        egui::Label::new(bold_text(
                            truncate_chars(agent.display_name(), 22),
                            type_scale::MICRO + 0.5,
                            tp.text_primary,
                        ))
                        .sense(Sense::click()),
                    )
                    .on_hover_text("点击在底部输入区 @ 此 CLI 专家");
                if name_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if name_resp.clicked() {
                    act.mention_agent_id = Some(agent.id.clone());
                }

                let cli_badge = format!("CLI · {}", provider_label_zh(provider_str));
                semantic_badge(ui, tp, &cli_badge, p_col);
                if !agent.role_preset.trim().is_empty() {
                    semantic_badge(ui, tp, role_label_zh(&agent.role_preset), tp.accent_primary);
                }
                if let Some(tl) = turn_label.filter(|s| !s.is_empty()) {
                    semantic_badge(ui, tp, tl, tp.accent_highlight);
                }
                if !model_str.trim().is_empty() {
                    ui.label(mono_meta(
                        truncate_chars(model_str, 18),
                        type_scale::MICRO,
                        tp.text_muted,
                    ));
                }
                if let Some(ts) = time_label.filter(|s| !s.is_empty() && *s != "-") {
                    ui.label(mono_meta(ts, type_scale::MICRO, tp.text_muted));
                }
                if show_footer {
                    let st_lbl = codex_status_label_zh(&agent.status, &agent.phase);
                    status_beacon(ui, &st_lbl, st_col, agent.is_running(), elapsed);
                }
            });
            ui.add_space(3.0);

            // 柔和 IM 气泡框
            let fill = if highlighted {
                palette::mix_color(
                    tp.surface_2,
                    p_col,
                    if tp.is_light { 0.08 } else { 0.14 },
                    244,
                )
            } else {
                palette::with_alpha(tp.surface_1, if tp.is_light { 248 } else { 228 })
            };
            Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(
                    if highlighted { 1.15_f32 } else { 0.85_f32 },
                    palette::with_alpha(
                        if highlighted { p_col } else { tp.hairline },
                        if highlighted { 195 } else { 145 },
                    ),
                ))
                .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 11 }))
                .inner_margin(Margin::symmetric(11, 8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(truncate_chars(body_text, 2400))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    if show_footer {
                        ui.add_space(6.0);
                        render_codex_bubble_footer(ui, tp, api, agent, elapsed, act);
                    }
                });
        });
    });
}

/// 完整渲染 Codex 专家的多轮交替 IM 对话流（`agent.messages`）；无 `messages` 时同样以 IM 气泡呈现。
pub fn render_codex_agent_conversation(
    ui: &mut Ui,
    api: &ApiHub,
    agent: &CodexAgentDto,
    highlighted: bool,
    elapsed: f32,
) -> CodexBubbleAction {
    let mut act = CodexBubbleAction::default();
    let tp = active_palette();

    if agent.messages.is_empty() {
        let body = if !agent.last_message.trim().is_empty() {
            agent.last_message.trim().to_string()
        } else if !agent.output_tail.trim().is_empty() {
            let tail = agent.output_tail.trim();
            let lines: Vec<&str> = tail.lines().rev().take(6).collect();
            lines.into_iter().rev().collect::<Vec<_>>().join("\n")
        } else if agent.is_running() {
            "正在分析上下文并执行工具链...".to_string()
        } else {
            "任务已结束，可点击右侧「日志与轨迹」或「源码 Diff」查验完整输出。".to_string()
        };
        render_im_codex_left_bubble(
            ui,
            &tp,
            api,
            agent,
            &agent.provider,
            &agent.model,
            None,
            None,
            &body,
            highlighted,
            true,
            elapsed,
            &mut act,
        );
        return act;
    }

    let last_assistant_idx = agent.messages.iter().rposition(|m| {
        let r = m.role.trim();
        r.is_empty() || r.eq_ignore_ascii_case("assistant")
    });

    let mut assistant_turn_seq: usize = 0;

    for (idx, msg) in agent.messages.iter().enumerate() {
        let role = msg.role.trim().to_ascii_lowercase();
        if role == "user" {
            let trimmed = msg.text.trim();
            if trimmed.contains("\n\n[双引擎联合作战 · CLI 侧分工")
                || trimmed.contains("[双引擎联合作战 · CLI 侧分工")
            {
                let dispatch_strip = CodexChatMessageDto {
                    id: msg.id.clone(),
                    role: "system".to_string(),
                    text: format!("已派发分工给 {}", agent.display_name()),
                    at: msg.at.clone(),
                    turn_index: msg.turn_index,
                    provider: msg.provider.clone(),
                    model: msg.model.clone(),
                };
                render_codex_system_strip(ui, &tp, &dispatch_strip);
                ui.add_space(5.0);
            } else {
                render_backend_user_bubble(ui, &tp, msg, elapsed);
                ui.add_space(6.0);
            }
        } else if role == "system" {
            render_codex_system_strip(ui, &tp, msg);
            ui.add_space(5.0);
        } else {
            assistant_turn_seq += 1;
            let turn_num = if msg.turn_index > 0 {
                msg.turn_index
            } else {
                assistant_turn_seq
            };
            let turn_lbl = format!("第 {turn_num} 轮");
            let is_last_assistant = Some(idx) == last_assistant_idx;
            let eff_provider = if !msg.provider.trim().is_empty() {
                msg.provider.as_str()
            } else {
                agent.provider.as_str()
            };
            let eff_model = if !msg.model.trim().is_empty() {
                msg.model.as_str()
            } else {
                agent.model.as_str()
            };
            let ts = short_time_text(&msg.at);
            let text_body = if !msg.text.trim().is_empty() {
                msg.text.trim().to_string()
            } else if is_last_assistant && agent.is_running() {
                "正在分析上下文并执行工具链...".to_string()
            } else {
                "(无文本输出)".to_string()
            };

            render_im_codex_left_bubble(
                ui,
                &tp,
                api,
                agent,
                eff_provider,
                eff_model,
                Some(&turn_lbl),
                if ts == "-" { None } else { Some(ts.as_str()) },
                &text_body,
                highlighted && is_last_assistant,
                is_last_assistant,
                elapsed,
                &mut act,
            );
            ui.add_space(6.0);
        }
    }

    // 若消息流中尚未出现任何 assistant 回复（例如刚发送指令，专家正在执行），在末尾补一张活跃 IM 气泡保留遥测/看门狗/Diff
    if last_assistant_idx.is_none() {
        let body = if !agent.last_message.trim().is_empty() {
            agent.last_message.trim().to_string()
        } else if !agent.output_tail.trim().is_empty() {
            let tail = agent.output_tail.trim();
            let lines: Vec<&str> = tail.lines().rev().take(6).collect();
            lines.into_iter().rev().collect::<Vec<_>>().join("\n")
        } else if agent.is_running() {
            "正在分析上下文并执行工具链...".to_string()
        } else {
            "等待专家回复...".to_string()
        };
        render_im_codex_left_bubble(
            ui,
            &tp,
            api,
            agent,
            &agent.provider,
            &agent.model,
            None,
            None,
            &body,
            highlighted,
            true,
            elapsed,
            &mut act,
        );
        ui.add_space(6.0);
    }

    act
}

/// 剥离本地乐观消息前缀（如 `[派发 全栈主力] xxx` / `[双引擎并发 ...]`）以便与后端 `agent.messages` 做正文去重。
fn normalize_local_prompt_body(raw: &str) -> &str {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix('[') {
        if let Some(close_idx) = rest.find(']') {
            let prefix = &rest[..close_idx];
            if prefix.starts_with("派发 ")
                || prefix.starts_with("唤起 ")
                || prefix.starts_with("双引擎并发")
                || prefix.starts_with("红蓝议会")
                || prefix.starts_with("串联流水线")
            {
                return rest[close_idx + 1..].trim();
            }
        }
    }
    s
}

/// 比较后端消息正文是否已覆盖本地乐观消息（支持精确相等、去前缀匹配及核心正文前缀/包含匹配）。
fn backend_text_covers_local(candidate: &str, raw_trimmed: &str, norm: &str) -> bool {
    let mt = candidate.trim();
    if mt.is_empty() {
        return false;
    }
    if mt == raw_trimmed || (!norm.is_empty() && (mt == norm || mt.starts_with(norm))) {
        return true;
    }
    if norm.chars().count() >= 4 && mt.contains(norm) {
        return true;
    }
    false
}

/// 判断一条本地乐观用户消息是否已经出现在后端 `agent.messages`（按 `role == "user"` 正文去重）。
pub fn is_local_msg_covered_by_agents(msg: &LocalChatMessage, agents: &[CodexAgentDto]) -> bool {
    let raw_trimmed = msg.text.trim();
    if raw_trimmed.is_empty() {
        return true;
    }
    let norm = normalize_local_prompt_body(raw_trimmed);
    agents.iter().any(|ag| {
        ag.messages.iter().any(|m| {
            m.role.trim().eq_ignore_ascii_case("user")
                && backend_text_covers_local(&m.text, raw_trimmed, norm)
        })
    })
}

/// 判断一条本地乐观用户消息是否已经出现在后端 Swarm `board` / `recent_logs` 中（防双引擎或 Soul 群聊重复出现 `"我"` 气泡）。
pub fn is_local_msg_covered_by_team_logs(msg: &LocalChatMessage, logs: &[TeamLogEntry]) -> bool {
    let raw_trimmed = msg.text.trim();
    if raw_trimmed.is_empty() {
        return true;
    }
    let norm = normalize_local_prompt_body(raw_trimmed);
    logs.iter().any(|entry| {
        let sender_low = entry
            .agent
            .as_deref()
            .or(entry.worker_name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(entry.source.trim())
            .to_ascii_lowercase();
        let kind_low = entry.kind.trim().to_ascii_lowercase();
        let is_user_or_dispatch = matches!(
            sender_low.as_str(),
            "team-mission-control" | "user" | "lead" | "me" | "system"
        ) || matches!(
            kind_low.as_str(),
            "system" | "steer" | "broadcast" | "dispatch" | "user" | "post" | "message"
        );
        is_user_or_dispatch && backend_text_covers_local(&entry.text, raw_trimmed, norm)
    })
}

/// 微信 / 钉钉风格右对齐用户发言气泡（右侧带 `"我"` 28×28 圆角头像）。
pub fn render_user_chat_bubble(ui: &mut Ui, msg: &LocalChatMessage) {
    let tp = active_palette();
    render_im_user_bubble_inner(
        ui,
        &tp,
        msg.target_mention.as_deref(),
        None,
        &msg.at_label,
        &msg.text,
        0.0,
    );
}

/// 右栏「成员名册」里的单席 Codex 专家控制卡（支持跨池热切 / 停止 / 定向 @ / 查看 Diff）。
pub fn render_codex_member_control_card(
    ui: &mut Ui,
    api: &ApiHub,
    agent: &CodexAgentDto,
    is_selected: bool,
    elapsed: f32,
) -> CodexBubbleAction {
    let mut act = CodexBubbleAction::default();
    let tp = active_palette();
    let p_col = provider_accent(&agent.provider);
    let st_col = codex_status_accent(&agent.status);

    Frame::NONE
        .fill(if is_selected {
            palette::mix_color(tp.surface_2, p_col, 0.12, 240)
        } else {
            tp.surface_1
        })
        .stroke(Stroke::new(
            if is_selected { 1.25_f32 } else { 0.85_f32 },
            palette::with_alpha(if is_selected { p_col } else { tp.hairline }, 175),
        ))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 9 }))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text(
                    truncate_chars(agent.display_name(), 18),
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                semantic_badge(ui, &tp, provider_label_zh(&agent.provider), p_col);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status_beacon(
                        ui,
                        &codex_status_label_zh(&agent.status, &agent.phase),
                        st_col,
                        agent.is_running(),
                        elapsed,
                    );
                });
            });
            ui.add_space(3.0);
            ui.label(mono_meta(
                format!(
                    "{} · 缓存 {:.0}% · ¥{:.3}",
                    role_label_zh(&agent.role_preset),
                    agent.cache_hit_pct,
                    agent.cost_cny
                ),
                type_scale::MICRO,
                tp.text_muted,
            ));
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                if micro_pill_button(ui, "@Ta", tp.accent_primary, is_selected).clicked() {
                    act.mention_agent_id = Some(agent.id.clone());
                }
                if micro_pill_button(ui, "切官方", tp.semantic_ok, false).clicked() {
                    api.switch_codex_agent_provider(agent.id.clone(), "official".to_string());
                }
                if micro_pill_button(ui, "切SSLL", tp.semantic_warn, false).clicked() {
                    api.switch_codex_agent_provider(agent.id.clone(), "ssll".to_string());
                }
                if micro_pill_button(ui, "切DS", tp.accent_secondary, false).clicked() {
                    api.switch_codex_agent_provider(agent.id.clone(), "deepseek".to_string());
                }
                if agent.is_running()
                    && micro_pill_button(ui, "停止", tp.semantic_err, true).clicked()
                {
                    api.stop_codex_agent(agent.id.clone());
                }
                if micro_pill_button(ui, "Diff", tp.semantic_ok, false).clicked() {
                    act.open_diff_agent_id = Some(agent.id.clone());
                }
                if micro_pill_button(ui, "日志", tp.text_secondary, false).clicked() {
                    act.inspect_logs_agent_id = Some(agent.id.clone());
                }
            });
        });

    act
}

/// 右栏「源码 Diff」审查器（变更文件列表 + 红绿行着色 Diff 预览）。
pub fn render_codex_diff_drawer(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut CodexDeckState,
    target_agent_id: Option<&str>,
    elapsed: f32,
) {
    let tp = active_palette();
    let Some(agent_id) = target_agent_id
        .map(str::to_string)
        .or_else(|| state.diff_agent_id.clone())
        .or_else(|| state.selected_agent_id.clone())
        .or_else(|| state.agents().first().map(|a| a.id.clone()))
    else {
        render_empty_glass_notice(
            ui,
            IconKind::Layers,
            "当前暂无可审查的 Codex 专家工作区。派发或选中一位 Codex 专家后可实时审查变更 Diff。",
            tp.accent_secondary,
            elapsed,
        );
        return;
    };

    // 顶部控制条
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        let agent_name = state
            .find_agent(&agent_id)
            .map(|a| a.display_name().to_string())
            .unwrap_or_else(|| truncate_chars(&agent_id, 14));
        ui.label(bold_text(
            format!("Diff · {agent_name}"),
            type_scale::CAPTION,
            tp.text_primary,
        ));
        if micro_pill_button(
            ui,
            if state.diff_loading { "加载中..." } else { "刷新 Diff" },
            tp.accent_secondary,
            true,
        )
        .clicked()
        {
            state.diff_agent_id = Some(agent_id.clone());
            state.diff_loading = true;
            api.fetch_codex_diff(agent_id.clone(), None);
        }
    });
    ui.add_space(6.0);

    // 汇总变更文件清单（优先 diff_summary 响应，次选 agent.diff_summary）
    let mut files: Vec<CodexDiffFileDto> = Vec::new();
    let mut total_ins = 0usize;
    let mut total_del = 0usize;
    let mut branch: Option<String> = None;
    let mut diff_err: Option<String> = None;

    if let Some(ref resp) = state.diff_summary {
        if resp.agent_id.as_deref() == Some(agent_id.as_str())
            || state.diff_agent_id.as_deref() == Some(agent_id.as_str())
        {
            files = resp.effective_files().to_vec();
            let (_, ins, del) = resp.effective_totals();
            total_ins = ins;
            total_del = del;
            branch = resp
                .branch
                .clone()
                .or_else(|| resp.summary.as_ref().and_then(|s| s.branch.clone()));
            diff_err = resp.error.clone();
        }
    }
    if files.is_empty() {
        if let Some(ag) = state.find_agent(&agent_id) {
            if let Some(ref ds) = ag.diff_summary {
                files = ds.files.clone();
                total_ins = ds.insertions;
                total_del = ds.deletions;
                branch = ds.branch.clone();
            }
        }
    }

    if let Some(err) = diff_err {
        ui.label(
            RichText::new(format!("Diff 读取提示: {err}"))
                .size(type_scale::MICRO)
                .color(tp.semantic_warn),
        );
        ui.add_space(4.0);
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
        if let Some(ref br) = branch {
            semantic_badge(ui, &tp, &format!("分支 {br}"), tp.accent_secondary);
        }
        semantic_badge(ui, &tp, &format!("{} 文件", files.len()), tp.accent_primary);
        semantic_badge(ui, &tp, &format!("+{total_ins}"), tp.semantic_ok);
        semantic_badge(ui, &tp, &format!("-{total_del}"), tp.semantic_err);
    });
    ui.add_space(6.0);

    if files.is_empty() {
        ui.label(
            RichText::new("工作区暂无未提交变更，或点击「刷新 Diff」从后端实时扫描。")
                .size(type_scale::MICRO)
                .color(tp.text_muted),
        );
        return;
    }

    // 文件列表
    ScrollArea::vertical()
        .id_salt("codex_diff_files_scroll")
        .max_height(140.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for f in &files {
                let is_sel = state.diff_selected_file.as_deref() == Some(f.path.as_str());
                let resp = Frame::NONE
                    .fill(if is_sel {
                        palette::mix_color(tp.surface_2, tp.accent_primary, 0.14, 240)
                    } else {
                        tp.surface_1
                    })
                    .stroke(Stroke::new(
                        0.85_f32,
                        palette::with_alpha(
                            if is_sel { tp.accent_primary } else { tp.hairline },
                            170,
                        ),
                    ))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(7, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let st_c = match f.status.trim() {
                                "A" | "??" => tp.semantic_ok,
                                "D" => tp.semantic_err,
                                _ => tp.semantic_warn,
                            };
                            ui.label(mono_meta(&f.status, type_scale::MICRO, st_c));
                            ui.label(mono_meta(
                                truncate_chars(&f.path, 28),
                                type_scale::MICRO,
                                tp.text_primary,
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(mono_meta(
                                    format!("-{}", f.deletions),
                                    type_scale::MICRO,
                                    tp.semantic_err,
                                ));
                                ui.label(mono_meta(
                                    format!("+{}", f.insertions),
                                    type_scale::MICRO,
                                    tp.semantic_ok,
                                ));
                            });
                        });
                    })
                    .response
                    .interact(Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    state.diff_selected_file = Some(f.path.clone());
                    state.diff_agent_id = Some(agent_id.clone());
                    state.diff_loading = true;
                    api.fetch_codex_diff(agent_id.clone(), Some(f.path.clone()));
                }
                ui.add_space(3.0);
            }
        });

    ui.add_space(6.0);

    // 红绿行着色 Diff 预览区（兼容后端嵌套 `fileDiff.diff` 与平铺 `diff`）
    let diff_text = state
        .diff_file_content
        .as_ref()
        .map(|d| d.effective_diff_text())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            state
                .diff_summary
                .as_ref()
                .map(|d| d.effective_diff_text())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or("");

    if diff_text.trim().is_empty() {
        ui.label(
            RichText::new("点击上方任意变更文件查看红绿着色 Diff 预览。")
                .size(type_scale::MICRO)
                .color(tp.text_muted),
        );
        return;
    }

    Frame::NONE
        .fill(tp.code_bg)
        .stroke(Stroke::new(0.9_f32, palette::with_alpha(tp.hairline, 160)))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(6, 6))
        .show(ui, |ui| {
            ScrollArea::both()
                .id_salt("codex_diff_code_scroll")
                .max_height(300.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for line in diff_text.lines().take(400) {
                        let (bg, fg) = if line.starts_with('+') && !line.starts_with("+++") {
                            (
                                Some(palette::mix_color(
                                    tp.code_bg,
                                    tp.semantic_ok,
                                    if tp.is_light { 0.14 } else { 0.22 },
                                    255,
                                )),
                                tp.semantic_ok,
                            )
                        } else if line.starts_with('-') && !line.starts_with("---") {
                            (
                                Some(palette::mix_color(
                                    tp.code_bg,
                                    tp.semantic_err,
                                    if tp.is_light { 0.14 } else { 0.22 },
                                    255,
                                )),
                                tp.semantic_err,
                            )
                        } else if line.starts_with("@@") {
                            (
                                Some(palette::mix_color(
                                    tp.code_bg,
                                    tp.accent_secondary,
                                    if tp.is_light { 0.12 } else { 0.18 },
                                    255,
                                )),
                                tp.accent_secondary,
                            )
                        } else {
                            (None, tp.code_text)
                        };

                        if let Some(fill) = bg {
                            Frame::NONE
                                .fill(fill)
                                .inner_margin(Margin::symmetric(3, 0))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(mono_meta(line, type_scale::MICRO, fg));
                                });
                        } else {
                            ui.label(mono_meta(line, type_scale::MICRO, fg));
                        }
                    }
                });
        });
}

fn timeline_kind_color(kind: &str, tp: &ThemePalette) -> Color32 {
    match kind.trim().to_ascii_lowercase().as_str() {
        "error" | "fail" | "failed" | "budget" => tp.semantic_err,
        "failover" | "stall" | "warn" | "switch" => tp.semantic_warn,
        "done" | "complete" | "completed" => tp.semantic_ok,
        "tool" | "exec" | "diff" => tp.accent_secondary,
        _ => tp.accent_primary,
    }
}

/// 右栏「日志与轨迹」抽屉：支持在实时输出控制台（等宽 + 自动滚动 + 复制）与工具轨迹时间轴之间切换。
pub fn render_codex_logs_and_timeline_drawer(
    ui: &mut Ui,
    state: &mut CodexDeckState,
    agent: Option<&CodexAgentDto>,
    elapsed: f32,
) {
    let tp = active_palette();
    let Some(ag) = agent else {
        render_empty_glass_notice(
            ui,
            IconKind::Layers,
            "未选中 Codex 专家 · 在群聊中点击任意专家气泡即可透视实时输出流与工具轨迹时间轴。",
            tp.accent_primary,
            elapsed,
        );
        return;
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if interactive_chip(ui, &tp, "实时输出流", !state.logs_show_timeline, tp.accent_primary)
            .clicked()
        {
            state.logs_show_timeline = false;
        }
        if interactive_chip(
            ui,
            &tp,
            &format!("工具轨迹 ({})", ag.timeline.len()),
            state.logs_show_timeline,
            tp.accent_secondary,
        )
        .clicked()
        {
            state.logs_show_timeline = true;
        }
        if !state.logs_show_timeline {
            if micro_pill_button(
                ui,
                if state.logs_auto_scroll {
                    "跟随末尾"
                } else {
                    "已暂停跟随"
                },
                tp.semantic_ok,
                state.logs_auto_scroll,
            )
            .clicked()
            {
                state.logs_auto_scroll = !state.logs_auto_scroll;
            }
            if micro_pill_button(ui, "复制输出", tp.text_secondary, false).clicked() {
                let copy_text = if !ag.output_tail.trim().is_empty() {
                    ag.output_tail.clone()
                } else {
                    ag.last_message.clone()
                };
                ui.ctx().copy_text(copy_text);
            }
        }
    });
    ui.add_space(6.0);

    if state.logs_show_timeline {
        if ag.timeline.is_empty() {
            ui.label(
                RichText::new("暂无工具轨迹事件，专家开始思考或调用工具后将按时间轴呈现。")
                    .size(type_scale::MICRO)
                    .color(tp.text_muted),
            );
            return;
        }
        ScrollArea::vertical()
            .id_salt("codex_timeline_drawer_scroll")
            .max_height(380.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for ev in ag.timeline.iter().rev() {
                    let ec = timeline_kind_color(&ev.kind, &tp);
                    Frame::NONE
                        .fill(palette::with_alpha(tp.surface_2, 195))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dr, _) =
                                    ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.0, ec);
                                ui.label(bold_text(
                                    if ev.title.trim().is_empty() {
                                        ev.kind.as_str()
                                    } else {
                                        ev.title.as_str()
                                    },
                                    type_scale::MICRO,
                                    ec,
                                ));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(mono_meta(
                                        short_time_text(&ev.at),
                                        type_scale::MICRO,
                                        tp.text_muted,
                                    ));
                                });
                            });
                            if !ev.detail.trim().is_empty() {
                                ui.label(
                                    RichText::new(truncate_chars(&ev.detail, 160))
                                        .size(type_scale::MICRO)
                                        .color(tp.text_secondary),
                                );
                            }
                        });
                    ui.add_space(4.0);
                }
            });
    } else {
        let log_body = if !ag.output_tail.trim().is_empty() {
            ag.output_tail.as_str()
        } else if !ag.last_message.trim().is_empty() {
            ag.last_message.as_str()
        } else {
            "等待实时输出流..."
        };
        Frame::NONE
            .fill(tp.code_bg)
            .stroke(Stroke::new(0.9_f32, palette::with_alpha(tp.hairline, 160)))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(8, 7))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("codex_raw_output_scroll")
                    .max_height(380.0)
                    .stick_to_bottom(state.logs_auto_scroll)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(mono_meta(log_body, type_scale::MICRO, tp.code_text));
                    });
            });
    }
}

/// 独立完整专家台装配入口（同时供回归测试与嵌入复用）。
#[allow(dead_code)]
pub fn render_codex_deck_standalone(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut CodexDeckState,
    elapsed: f32,
) {
    let tp = active_palette();
    render_pool_radar_card(ui, api, state, None, elapsed);
    ui.add_space(8.0);
    render_workshop_drawer(ui, api, state, elapsed);

    let pipelines: Vec<CodexPipelineDto> = state
        .overview
        .as_ref()
        .map(|o| o.effective_pipelines().to_vec())
        .unwrap_or_default();
    for pl in &pipelines {
        render_pipeline_progress_strip(ui, pl, elapsed);
        ui.add_space(6.0);
    }

    let agents: Vec<CodexAgentDto> = state.agents().to_vec();
    if agents.is_empty() {
        themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
            render_empty_glass_notice(
                ui,
                IconKind::Sparkles,
                "Codex 专家台已就绪 · 点击派发专家、红蓝议会或串联流水线即可并发开干。",
                tp.accent_secondary,
                elapsed,
            );
        });
        return;
    }

    let mut open_diff_for: Option<String> = None;
    for ag in &agents {
        let hi = state.selected_agent_id.as_deref() == Some(ag.id.as_str());
        let act = render_codex_agent_conversation(ui, api, ag, hi, elapsed);
        if let Some(id) = act.open_diff_agent_id {
            open_diff_for = Some(id);
        }
        ui.add_space(6.0);
    }
    if let Some(id) = open_diff_for {
        state.open_diff_for_agent(id, api);
    }
    let selected_id = state.selected_agent_id.clone();
    render_codex_diff_drawer(ui, api, state, selected_id.as_deref(), elapsed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        CodexDeepSeekPricing, CodexDiffSummaryDto, CodexOfficialQuota, CodexPipelineStageDto,
        CodexPoolTotals, CodexTimelineEventDto, CodexTokensDto,
    };
    use crate::theme::{apply_theme_for, ThemeId};

    fn sample_active_state() -> CodexDeckState {
        let mut st = CodexDeckState::default();
        st.loaded = true;
        st.workshop_mode = Some(CodexWorkshopMode::Spawn);
        st.selected_agent_id = Some("codex-alpha".to_string());
        st.diff_agent_id = Some("codex-alpha".to_string());
        st.diff_selected_file = Some("src/team/codex-deck.mjs".to_string());
        st.diff_summary = Some(CodexDiffResponse {
            ok: true,
            agent_id: Some("codex-alpha".to_string()),
            is_repo: true,
            branch: Some("main".to_string()),
            changed_files: 2,
            insertions: 48,
            deletions: 7,
            files: vec![
                CodexDiffFileDto {
                    path: "src/team/codex-deck.mjs".to_string(),
                    status: "M".to_string(),
                    insertions: 40,
                    deletions: 5,
                    binary: false,
                },
                CodexDiffFileDto {
                    path: "src/team/team-http.mjs".to_string(),
                    status: "M".to_string(),
                    insertions: 8,
                    deletions: 2,
                    binary: false,
                },
            ],
            file: None,
            diff: String::new(),
            truncated: false,
            summary: None,
            file_diff: None,
            error: None,
        });
        st.diff_file_content = Some(CodexDiffResponse {
            ok: true,
            agent_id: Some("codex-alpha".to_string()),
            is_repo: true,
            file: Some("src/team/codex-deck.mjs".to_string()),
            diff: "@@ -10,4 +10,6 @@\n const mode = 'smart';\n-const legacy = true;\n+const unifiedWarRoom = true;\n+const offpeakMultiplier = 0.5;\n".to_string(),
            ..Default::default()
        });
        st.overview = Some(CodexDeckOverviewResponse {
            ok: true,
            generated_at: Some("2026-12-16T08:40:00Z".to_string()),
            pool: CodexPoolStatus {
                available: true,
                codex_binary_found: true,
                routing_mode: "smart".to_string(),
                auto_threshold_pct: 95,
                official_cooling_down: true,
                official_exhausted_reason: Some("5h 额度接近上限".to_string()),
                official_quota: CodexOfficialQuota {
                    primary_used_pct: Some(92.0),
                    secondary_used_pct: Some(41.0),
                    cooling_down: true,
                    ..Default::default()
                },
                deepseek_pricing: CodexDeepSeekPricing {
                    tier: "offpeak".to_string(),
                    window: "offpeak".to_string(),
                    multiplier: 0.5,
                    label: "闲时 0.5x".to_string(),
                    next_switch_text: "2h10m后进早间高峰".to_string(),
                    ..Default::default()
                },
                totals: CodexPoolTotals {
                    total_agents: 2,
                    running_agents: 1,
                    total_tokens: 34200,
                    total_cost_cny: 0.18,
                    total_saved_cny: 3.45,
                },
                ..Default::default()
            },
            role_presets: default_role_presets(),
            agents: vec![
                CodexAgentDto {
                    id: "codex-alpha".to_string(),
                    name: "蓝方总师".to_string(),
                    role_preset: "architect".to_string(),
                    provider: "deepseek".to_string(),
                    model: "deepseek-v4.1-flash".to_string(),
                    reasoning_effort: "xhigh".to_string(),
                    permission_preset: "full".to_string(),
                    cwd: "/workspace/agent-soul".to_string(),
                    status: "running".to_string(),
                    phase: "tool:rg".to_string(),
                    duration_ms: 48_000,
                    stall_warning: Some("超过 90 秒未输出新 token".to_string()),
                    stall_seconds: 96,
                    tokens: CodexTokensDto {
                        input: 18000,
                        cached_input: 14400,
                        output: 2400,
                        total: 20400,
                    },
                    tok_per_sec: 46.5,
                    cache_hit_pct: 80.0,
                    cost_cny: 0.04,
                    saved_cny: 1.82,
                    last_message: "已完成群聊消息流三池聚合方案初稿，正在校验 Diff 防穿越守卫。".to_string(),
                    output_tail: "[tool] rg -n \"codex\" src/team/\n[done] verified 2 files".to_string(),
                    timeline: vec![CodexTimelineEventDto {
                        at: "2026-12-16T08:39:12Z".to_string(),
                        kind: "tool".to_string(),
                        title: "git diff --numstat".to_string(),
                        detail: "2 files changed, 48 insertions(+), 7 deletions(-)".to_string(),
                    }],
                    messages: vec![
                        CodexChatMessageDto {
                            id: "m1".to_string(),
                            role: "user".to_string(),
                            text: "请核对三池聚合与 Diff 防穿越守卫".to_string(),
                            at: "2026-12-16T08:38:10Z".to_string(),
                            turn_index: 1,
                            provider: String::new(),
                            model: String::new(),
                        },
                        CodexChatMessageDto {
                            id: "m2".to_string(),
                            role: "assistant".to_string(),
                            text: "已完成初稿扫描，未发现路径穿越漏洞，正在补充多轮消息流。".to_string(),
                            at: "2026-12-16T08:38:45Z".to_string(),
                            turn_index: 1,
                            provider: "deepseek".to_string(),
                            model: "deepseek-v4.1-flash".to_string(),
                        },
                        CodexChatMessageDto {
                            id: "m3".to_string(),
                            role: "system".to_string(),
                            text: "算力池保持 DeepSeek 闲时 0.5x 路由".to_string(),
                            at: "2026-12-16T08:39:00Z".to_string(),
                            turn_index: 2,
                            provider: "deepseek".to_string(),
                            model: String::new(),
                        },
                        CodexChatMessageDto {
                            id: "m4".to_string(),
                            role: "user".to_string(),
                            text: "请顺手检查卡顿看门狗告警交互".to_string(),
                            at: "2026-12-16T08:39:05Z".to_string(),
                            turn_index: 2,
                            provider: String::new(),
                            model: String::new(),
                        },
                        CodexChatMessageDto {
                            id: "m5".to_string(),
                            role: "assistant".to_string(),
                            text: "已完成群聊消息流三池聚合方案初稿，正在校验 Diff 防穿越守卫。".to_string(),
                            at: "2026-12-16T08:39:50Z".to_string(),
                            turn_index: 2,
                            provider: "deepseek".to_string(),
                            model: "deepseek-v4.1-flash".to_string(),
                        },
                    ],
                    diff_summary: Some(CodexDiffSummaryDto {
                        is_repo: true,
                        branch: Some("main".to_string()),
                        changed_files: 2,
                        insertions: 48,
                        deletions: 7,
                        files: vec![],
                        error: None,
                    }),
                    council_id: Some("council-1".to_string()),
                    ..Default::default()
                },
                CodexAgentDto {
                    id: "codex-beta".to_string(),
                    name: "红队QA".to_string(),
                    role_preset: "auditor".to_string(),
                    provider: "official".to_string(),
                    model: "gpt-5.3-codex".to_string(),
                    permission_preset: "readonly".to_string(),
                    status: "done".to_string(),
                    last_message: "只读审查通过：未发现密钥外泄与路径穿越风险。".to_string(),
                    council_id: Some("council-1".to_string()),
                    ..Default::default()
                },
            ],
            active_pipelines: vec![CodexPipelineDto {
                id: "pipe-1".to_string(),
                preset: "build_audit_fix".to_string(),
                goal: "团队作战群聊融合落地".to_string(),
                status: "running".to_string(),
                current_stage_idx: 1,
                stages: vec![
                    CodexPipelineStageDto {
                        id: "s1".to_string(),
                        name: "实现".to_string(),
                        role_preset: "coder".to_string(),
                        status: "done".to_string(),
                        ..Default::default()
                    },
                    CodexPipelineStageDto {
                        id: "s2".to_string(),
                        name: "红队审计".to_string(),
                        role_preset: "auditor".to_string(),
                        status: "running".to_string(),
                        ..Default::default()
                    },
                    CodexPipelineStageDto {
                        id: "s3".to_string(),
                        name: "修复终验".to_string(),
                        role_preset: "coder".to_string(),
                        status: "pending".to_string(),
                        ..Default::default()
                    },
                ],
            }],
            pipelines: vec![],
            error: None,
        });
        st
    }

    #[test]
    fn codex_deck_headless_dual_theme_empty_active_stall_and_diff() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();

        for theme in [ThemeId::AbyssalBiolume, ThemeId::NeoCeladonEditorial] {
            apply_theme_for(&ctx, theme);

            // 1. 空态渲染
            let mut empty_st = CodexDeckState::default();
            let out_empty = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_codex_deck_standalone(ui, &api, &mut empty_st, 0.5);
                });
            });
            assert!(!out_empty.shapes.is_empty());

            // 2. 活跃多专家 + 流水线 + 卡顿告警 + Diff 红绿行渲染
            let mut active_st = sample_active_state();
            assert!(active_st.has_active_work());
            let out_active = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_codex_deck_standalone(ui, &api, &mut active_st, 1.2);
                });
            });
            assert!(!out_active.shapes.is_empty());

            // 3. 日志与时间轴抽屉双视图无头渲染
            let agent = active_st.agents()[0].clone();
            active_st.logs_show_timeline = false;
            let out_logs = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_codex_logs_and_timeline_drawer(ui, &mut active_st, Some(&agent), 1.4);
                });
            });
            assert!(!out_logs.shapes.is_empty());

            active_st.logs_show_timeline = true;
            let out_tl = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_codex_logs_and_timeline_drawer(ui, &mut active_st, Some(&agent), 1.6);
                });
            });
            assert!(!out_tl.shapes.is_empty());

            // 4. 三档派发引擎切换（dual / codex / soul + 绑定现有 Swarm 群与新建群）无头渲染
            active_st.open_dual_spawn_workshop(None);
            assert!(active_st.is_dual_spawn_engine());
            active_st.dual_cli_count = 2;
            active_st.dual_soul_count = 2;
            let out_dual = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_compact_pool_bar(ui, &api, &mut active_st, None, 1.7);
                    render_workshop_drawer(ui, &api, &mut active_st, 1.7);
                });
            });
            assert!(!out_dual.shapes.is_empty());

            active_st.open_codex_spawn_workshop(Some("swarm-mix-1".to_string()));
            assert!(!active_st.is_dual_spawn_engine() && !active_st.is_soul_spawn_engine());
            let out_codex = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_workshop_drawer(ui, &api, &mut active_st, 1.75);
                });
            });
            assert!(!out_codex.shapes.is_empty());

            active_st.open_soul_spawn_workshop(Some("swarm-mix-1".to_string()));
            assert!(active_st.is_soul_spawn_engine());
            assert_eq!(
                active_st.spawn_target_swarm_id.as_deref(),
                Some("swarm-mix-1")
            );
            let out_soul_bound = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_workshop_drawer(ui, &api, &mut active_st, 1.8);
                });
            });
            assert!(!out_soul_bound.shapes.is_empty());

            active_st.open_soul_spawn_workshop(None);
            let out_soul_new = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_workshop_drawer(ui, &api, &mut active_st, 2.0);
                });
            });
            assert!(!out_soul_new.shapes.is_empty());
        }

        // 5. 本地乐观用户消息按后端 agent.messages 正文去重校验
        let st = sample_active_state();
        let covered_exact = LocalChatMessage {
            room_key: "codex:codex-alpha".to_string(),
            target_mention: None,
            text: "请顺手检查卡顿看门狗告警交互".to_string(),
            at_label: "刚刚".to_string(),
        };
        assert!(is_local_msg_covered_by_agents(&covered_exact, st.agents()));

        let covered_prefixed = LocalChatMessage {
            room_key: "lobby".to_string(),
            target_mention: None,
            text: "[派发 架构总师] 请核对三池聚合与 Diff 防穿越守卫".to_string(),
            at_label: "刚刚".to_string(),
        };
        assert!(is_local_msg_covered_by_agents(&covered_prefixed, st.agents()));

        let uncovered = LocalChatMessage {
            room_key: "codex:codex-alpha".to_string(),
            target_mention: None,
            text: "这条刚刚发出的追问还没回写到后端".to_string(),
            at_label: "刚刚".to_string(),
        };
        assert!(!is_local_msg_covered_by_agents(&uncovered, st.agents()));

        // 6. 双引擎并发前缀 + 后端附加 CLI 分工尾注 / Swarm board 去重校验
        let dual_agent = CodexAgentDto {
            id: "cx-dual-dup".to_string(),
            name: "CLI-1".to_string(),
            messages: vec![CodexChatMessageDto {
                id: "dm1".to_string(),
                role: "user".to_string(),
                text: "重构群聊消息去重机制\n\n[双引擎联合作战 · CLI 侧分工] 请专注 Rust 代码改动"
                    .to_string(),
                at: "2026-12-16T08:50:00Z".to_string(),
                turn_index: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        let dual_local = LocalChatMessage {
            room_key: "swarm:sw-1".to_string(),
            target_mention: None,
            text: "[双引擎并发 CLI 2 + Soul 2] 重构群聊消息去重机制".to_string(),
            at_label: "刚刚".to_string(),
        };
        assert!(is_local_msg_covered_by_agents(&dual_local, &[dual_agent]));

        let board_logs = vec![TeamLogEntry {
            kind: "steer".to_string(),
            agent: Some("team-mission-control".to_string()),
            text: "请优先核对反序列化边界".to_string(),
            ..Default::default()
        }];
        let soul_local = LocalChatMessage {
            room_key: "swarm:sw-1".to_string(),
            target_mention: None,
            text: "请优先核对反序列化边界".to_string(),
            at_label: "刚刚".to_string(),
        };
        assert!(is_local_msg_covered_by_team_logs(&soul_local, &board_logs));
    }
}
