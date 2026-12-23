//! `panels/team_panel.rs` —— 第一性「团队作战群聊室（Team War-Room Group Chat）」。
//!
//! 将三大智能体团队引擎彻底融于同一群聊工作台：
//! - **Codex 专家台 v3.0**（`/api/team/codex/*`）：三池分时电价雷达、单兵 5 大角色预设、红蓝对抗议会、串联接力流水线、历史打捞、源码 Diff、卡顿看门狗一键升 GPT；
//! - **Swarm 并发编队**（`/api/team/*`）：分身卡片、公告板发言、定向 `@成员` Steer 纠偏与二次确认终止；
//! - **Committee 委员会审议**（`/api/team/*`）：审议发言与裁决入群，并支持一键切入 14 态矢量状态机 & DAG 详图再一键返回。

use super::codex_deck_panel::{
    codex_status_accent, codex_status_label_zh, is_local_msg_covered_by_agents,
    is_local_msg_covered_by_team_logs, paint_im_avatar_badge, provider_accent, provider_label_zh,
    render_codex_agent_conversation, render_codex_diff_drawer,
    render_codex_logs_and_timeline_drawer, render_codex_member_control_card,
    render_compact_pool_bar, render_pipeline_progress_strip, render_user_chat_bubble,
    render_workshop_drawer, role_label_zh, CodexBubbleAction, CodexDrawerTab, CodexWorkshopMode,
    LocalChatMessage,
};
use super::{render_empty_glass_notice, render_semantic_accent_card, truncate_chars, PanelsState};
use crate::api::{ApiHub, SwarmV2Event};
use crate::models::{
    CodexAgentDto, CodexPipelineDto, SwarmChannelInfo, SwarmMemberSeatState, SwarmPlanDoc,
    SwarmTemplateProtocolSpec, SwarmTemplateRoleSpec, SwarmTemplateSpec, TeamInstanceDetailResponse,
    TeamInstanceItem, TeamLogEntry, TeamWorkerInfo,
};
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, micro_pill_button, mono_meta,
    paint_icon, semantic_badge, status_beacon, IconKind,
};
use egui::{
    vec2, Align, Color32, CornerRadius, CursorIcon, Frame, Id, Key, Layout, Margin, RichText,
    ScrollArea, Sense, Stroke, TextEdit, Ui,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// 团队频道引擎筛选器（统一覆盖全部 / Codex / Swarm / 委员会）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TeamKindFilter {
    #[default]
    All,
    Codex,
    Swarm,
    Committee,
}

impl TeamKindFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Codex, Self::Swarm, Self::Committee];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Codex => "Codex",
            Self::Swarm => "Swarm",
            Self::Committee => "委员会",
        }
    }

    pub fn as_param(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Codex => Some("codex"),
            Self::Swarm => Some("swarm"),
            Self::Committee => Some("committee"),
        }
    }

    #[allow(dead_code)]
    pub fn index(self) -> f32 {
        match self {
            Self::All => 0.0,
            Self::Codex => 1.0,
            Self::Swarm => 2.0,
            Self::Committee => 3.0,
        }
    }
}

/// 统一团队群聊频道标识。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TeamRoomId {
    #[default]
    Lobby,
    CodexCouncil(String),
    CodexPipeline(String),
    CodexAgent(String),
    Swarm(String),
    Committee(String),
}

impl TeamRoomId {
    pub fn key(&self) -> String {
        match self {
            Self::Lobby => "lobby".to_string(),
            Self::CodexCouncil(id) => format!("council:{id}"),
            Self::CodexPipeline(id) => format!("pipeline:{id}"),
            Self::CodexAgent(id) => format!("codex:{id}"),
            Self::Swarm(id) => format!("swarm:{id}"),
            Self::Committee(id) => format!("committee:{id}"),
        }
    }
}

fn kind_accent(kind: &str) -> Color32 {
    let tp = active_palette();
    match kind.trim().to_ascii_lowercase().as_str() {
        "committee" => tp.seal_red,
        "codex" => tp.accent_primary,
        _ => tp.accent_secondary,
    }
}

fn status_accent(status: &str) -> Color32 {
    let tp = active_palette();
    match status.trim().to_ascii_lowercase().as_str() {
        "running" | "working" | "active" | "executing" | "deliberating" | "discussing" => {
            tp.semantic_ok
        }
        "attention" | "awaiting_user" | "escalated" | "auditing" | "waiting" => tp.semantic_warn,
        "failed" | "error" | "killed" | "aborted" => tp.semantic_err,
        "done" | "completed" | "closed" | "decided" => tp.accent_highlight,
        _ => tp.text_secondary,
    }
}

fn status_label_zh(status: &str) -> &'static str {
    match status.trim().to_ascii_lowercase().as_str() {
        "running" | "working" | "active" => "运行中",
        "executing" => "执行中",
        "deliberating" => "盲审中",
        "discussing" => "讨论中",
        "awaiting_user" => "待拍板",
        "auditing" => "取证审计",
        "escalated" => "升级阻塞",
        "done" | "completed" => "已完成",
        "closed" => "已结案",
        "killed" | "aborted" => "已终止",
        "failed" | "error" => "异常",
        "idle" | "pending" | "queued" => "待命",
        _ => "活跃",
    }
}

fn swarm_is_active(status: &str, working_count: usize) -> bool {
    match status.trim().to_ascii_lowercase().as_str() {
        "killed" | "aborted" | "done" | "completed" | "closed" | "failed" | "error" => false,
        "running" | "working" | "active" | "executing" => true,
        _ => working_count > 0,
    }
}

fn short_iso_time(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 19 && t.contains('T') {
        let clock = t.get(11..19).unwrap_or(t);
        let zone = if t.ends_with('Z') || t.ends_with('z') {
            "UTC".to_string()
        } else if let Some(offset_start) = t.get(19..).and_then(|tail| {
            tail.find(['+', '-']).map(|idx| 19 + idx)
        }) {
            format!("UTC{}", t.get(offset_start..).unwrap_or(""))
        } else {
            // API timestamps without an explicit suffix are serialized as UTC.
            "UTC".to_string()
        };
        format!("{clock} {zone}")
    } else if t.is_empty() {
        "-".to_string()
    } else {
        truncate_chars(t, 14)
    }
}

#[cfg(test)]
mod swarm_lifecycle_tests {
    use super::swarm_is_active;

    #[test]
    fn terminal_swarm_state_overrides_stale_working_count() {
        assert!(!swarm_is_active("killed", 3));
        assert!(!swarm_is_active("aborted", 1));
        assert!(!swarm_is_active("completed", 4));
        assert!(swarm_is_active("running", 0));
        assert!(swarm_is_active("unknown", 2));
    }
}

#[cfg(test)]
mod team_time_tests {
    use super::short_iso_time;

    #[test]
    fn roundtable_time_displays_timezone_and_preserves_explicit_offset() {
        assert_eq!(short_iso_time("2026-12-22T08:09:10Z"), "08:09:10 UTC");
        assert_eq!(short_iso_time("2026-12-22T08:09:10+11:00"), "08:09:10 UTC+11:00");
        assert_eq!(short_iso_time("2026-12-22T08:09:10"), "08:09:10 UTC");
    }
}

fn swarm_seat_accent(seat: SwarmMemberSeatState) -> Color32 {
    let tp = active_palette();
    match seat {
        SwarmMemberSeatState::Working => tp.semantic_ok,
        SwarmMemberSeatState::Waiting => tp.semantic_warn,
        SwarmMemberSeatState::Stopped => tp.text_muted,
        SwarmMemberSeatState::Killed => tp.semantic_err,
    }
}

fn builtin_swarm_v2_templates() -> Vec<SwarmTemplateSpec> {
    vec![
        SwarmTemplateSpec {
            id: "author-verifier".to_string(),
            name: "红队守门编队（Author + Verifier）".to_string(),
            description: "作者声明独占文件域与工作区，发 [done] 自动触发只读 Verifier 审计，看门狗静默破僵。".to_string(),
            protocol: SwarmTemplateProtocolSpec {
                enforce_file_ownership: true,
                auto_trigger_verifier: true,
                verifier_read_only: true,
                stall_watchdog: true,
            },
            roles: vec![
                SwarmTemplateRoleSpec {
                    role: "author".to_string(),
                    read_only: false,
                    workspace_mode: "share".to_string(),
                    mentions_only: true,
                    channel: "main".to_string(),
                },
                SwarmTemplateRoleSpec {
                    role: "verifier".to_string(),
                    read_only: true,
                    workspace_mode: "inherit".to_string(),
                    mentions_only: true,
                    channel: "main".to_string(),
                },
                SwarmTemplateRoleSpec {
                    role: "monitor".to_string(),
                    read_only: true,
                    workspace_mode: "inherit".to_string(),
                    mentions_only: true,
                    channel: "main".to_string(),
                },
            ],
        },
        SwarmTemplateSpec {
            id: "parallel-feature".to_string(),
            name: "多路并行切片编队（Parallel Shards）".to_string(),
            description: "多 Author 按不重叠 fileOwnership 分频道并行开发，完成后经只读 QA Gate 交叉验证。".to_string(),
            protocol: SwarmTemplateProtocolSpec {
                enforce_file_ownership: true,
                auto_trigger_verifier: true,
                verifier_read_only: true,
                stall_watchdog: true,
            },
            roles: vec![
                SwarmTemplateRoleSpec {
                    role: "author".to_string(),
                    read_only: false,
                    workspace_mode: "branch".to_string(),
                    mentions_only: true,
                    channel: "dev".to_string(),
                },
                SwarmTemplateRoleSpec {
                    role: "verifier".to_string(),
                    read_only: true,
                    workspace_mode: "inherit".to_string(),
                    mentions_only: true,
                    channel: "qa".to_string(),
                },
            ],
        },
        SwarmTemplateSpec {
            id: "research-review".to_string(),
            name: "只读调研与审查编队（Investigators）".to_string(),
            description: "全员只读共享工作区并行调研与审计，零写冲突，统一在 #main 频道汇总结论。".to_string(),
            protocol: SwarmTemplateProtocolSpec {
                enforce_file_ownership: false,
                auto_trigger_verifier: true,
                verifier_read_only: true,
                stall_watchdog: true,
            },
            roles: vec![
                SwarmTemplateRoleSpec {
                    role: "investigator".to_string(),
                    read_only: true,
                    workspace_mode: "inherit".to_string(),
                    mentions_only: true,
                    channel: "research".to_string(),
                },
                SwarmTemplateRoleSpec {
                    role: "verifier".to_string(),
                    read_only: true,
                    workspace_mode: "inherit".to_string(),
                    mentions_only: true,
                    channel: "main".to_string(),
                },
            ],
        },
    ]
}

const SWARM_V2_STORE_KEY: &str = "agentsoul_swarm_v2_panel_store_v1";

/// Swarm v2 桌面端融合状态机（挂载于 `egui::Context` 临时持久化槽，支持离线单测直接驱动）。
#[derive(Debug, Clone)]
pub struct SwarmV2PanelStore {
    pub templates_loaded: bool,
    pub templates: Vec<SwarmTemplateSpec>,
    pub show_template_launcher: bool,
    pub selected_template_id: String,
    pub new_swarm_title: String,
    pub new_swarm_goal: String,

    pub loaded_swarms: BTreeSet<String>,
    pub plans: BTreeMap<String, SwarmPlanDoc>,
    pub channels: BTreeMap<String, Vec<SwarmChannelInfo>>,
    pub board_entries: BTreeMap<String, Vec<TeamLogEntry>>,
    pub board_latest_seq: BTreeMap<String, u64>,

    pub selected_channel: Option<String>,
    pub show_plan_editor: bool,
    pub edit_goal_title: String,
    pub edit_goal_line: String,
    pub show_new_channel_input: bool,
    pub new_channel_name: String,

    pub model_switch_member: Option<String>,
    pub model_switch_input: String,
    pub model_switch_pool: String,

    pub feedback_banner: Option<(String, bool)>,
}

impl Default for SwarmV2PanelStore {
    fn default() -> Self {
        Self {
            templates_loaded: false,
            templates: Vec::new(),
            show_template_launcher: false,
            selected_template_id: "author-verifier".to_string(),
            new_swarm_title: String::new(),
            new_swarm_goal: String::new(),
            loaded_swarms: BTreeSet::new(),
            plans: BTreeMap::new(),
            channels: BTreeMap::new(),
            board_entries: BTreeMap::new(),
            board_latest_seq: BTreeMap::new(),
            selected_channel: None,
            show_plan_editor: false,
            edit_goal_title: String::new(),
            edit_goal_line: String::new(),
            show_new_channel_input: false,
            new_channel_name: String::new(),
            model_switch_member: None,
            model_switch_input: String::new(),
            model_switch_pool: "deepseek".to_string(),
            feedback_banner: None,
        }
    }
}

impl SwarmV2PanelStore {
    pub fn effective_templates(&self) -> Vec<SwarmTemplateSpec> {
        if self.templates.is_empty() {
            builtin_swarm_v2_templates()
        } else {
            self.templates.clone()
        }
    }

    pub fn merge_board_entries(
        &mut self,
        swarm_id: &str,
        since: u64,
        channel: Option<&str>,
        incoming: Vec<TeamLogEntry>,
        latest_seq: u64,
    ) {
        let slot = self.board_entries.entry(swarm_id.to_string()).or_default();
        if since == 0 && channel.is_none() {
            *slot = incoming;
        } else {
            let mut existing_seqs: BTreeSet<u64> = slot.iter().filter_map(|e| e.seq).collect();
            for item in incoming {
                if let Some(seq) = item.seq {
                    if existing_seqs.insert(seq) {
                        slot.push(item);
                    }
                } else {
                    slot.push(item);
                }
            }
        }
        slot.sort_by_key(|e| e.seq.unwrap_or(0));
        if slot.len() > 240 {
            let drain_n = slot.len() - 240;
            slot.drain(0..drain_n);
        }
        // 仅在全频道视图下推进全局 latest_seq 游标，避免单频道拉取越过其他频道尚未同步的 #seq
        if channel.is_none() {
            let max_seen = slot
                .iter()
                .filter_map(|e| e.seq)
                .max()
                .unwrap_or(0)
                .max(latest_seq);
            let cur_max = self
                .board_latest_seq
                .entry(swarm_id.to_string())
                .or_insert(0);
            if max_seen > *cur_max {
                *cur_max = max_seen;
            }
        }
    }

    pub fn filtered_board_entries(
        &self,
        swarm_id: &str,
        detail: Option<&TeamInstanceDetailResponse>,
    ) -> Vec<TeamLogEntry> {
        let source: Vec<TeamLogEntry> = if let Some(cached) = self.board_entries.get(swarm_id) {
            if !cached.is_empty() {
                cached.clone()
            } else if let Some(d) = detail {
                if !d.board.is_empty() {
                    d.board.clone()
                } else {
                    d.recent_logs.clone()
                }
            } else {
                Vec::new()
            }
        } else if let Some(d) = detail {
            if !d.board.is_empty() {
                d.board.clone()
            } else {
                d.recent_logs.clone()
            }
        } else {
            Vec::new()
        };

        match self.selected_channel.as_deref() {
            Some(want_ch) if !want_ch.trim().is_empty() => {
                let norm = want_ch.trim().trim_start_matches('#');
                source
                    .into_iter()
                    .filter(|e| {
                        let ch = e
                            .channel
                            .as_deref()
                            .unwrap_or("main")
                            .trim()
                            .trim_start_matches('#');
                        ch.eq_ignore_ascii_case(norm)
                            || (norm.eq_ignore_ascii_case("main")
                                && ch.eq_ignore_ascii_case("general"))
                    })
                    .collect()
            }
            _ => source,
        }
    }

    pub fn effective_channels(
        &self,
        swarm_id: &str,
        detail: Option<&TeamInstanceDetailResponse>,
    ) -> Vec<SwarmChannelInfo> {
        let mut list = self
            .channels
            .get(swarm_id)
            .cloned()
            .filter(|v| !v.is_empty())
            .or_else(|| detail.map(|d| d.channels.clone()).filter(|v| !v.is_empty()))
            .unwrap_or_default();
        if !list
            .iter()
            .any(|c| c.effective_name().eq_ignore_ascii_case("main"))
        {
            list.insert(
                0,
                SwarmChannelInfo {
                    channel: "main".to_string(),
                    name: "main".to_string(),
                    description: "全局主频道".to_string(),
                    ..Default::default()
                },
            );
        }
        list
    }

    pub fn effective_plan(
        &self,
        swarm_id: &str,
        detail: Option<&TeamInstanceDetailResponse>,
    ) -> Option<SwarmPlanDoc> {
        self.plans
            .get(swarm_id)
            .cloned()
            .or_else(|| detail.and_then(|d| d.plan.clone()))
    }

    pub fn sync_swarm_v2_data(&mut self, api: &ApiHub, swarm_id: &str, force: bool) {
        if !force && self.loaded_swarms.contains(swarm_id) {
            return;
        }
        self.loaded_swarms.insert(swarm_id.to_string());
        api.fetch_swarm_plan(swarm_id.to_string());
        api.fetch_swarm_channels(swarm_id.to_string(), false);
        api.fetch_swarm_board(swarm_id.to_string(), 0, None, None, None, 100);
    }

    pub fn apply_event(&mut self, ev: SwarmV2Event, api: &ApiHub, state: &mut PanelsState) {
        match ev {
            SwarmV2Event::Templates(Ok(resp)) => {
                if resp.ok && !resp.templates.is_empty() {
                    self.templates = resp.templates;
                }
            }
            SwarmV2Event::Templates(Err(_)) => {}
            SwarmV2Event::Plan { swarm_id, result } => match result {
                Ok(resp) if resp.ok => {
                    if let Some(plan) = resp.plan {
                        self.plans.insert(swarm_id, plan);
                    }
                    self.show_plan_editor = false;
                }
                Ok(resp) => {
                    if let Some(err) = resp.error {
                        self.feedback_banner = Some((format!("作战计划同步提示: {err}"), false));
                    }
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("拉取作战计划失败: {e}"), false));
                }
            },
            SwarmV2Event::Channels { swarm_id, result } => match result {
                Ok(resp) if resp.ok => {
                    if !resp.channels.is_empty() {
                        self.channels.insert(swarm_id.clone(), resp.channels);
                    } else if let Some(ch) = resp.channel {
                        let list = self.channels.entry(swarm_id.clone()).or_default();
                        if !list
                            .iter()
                            .any(|x| x.effective_name().eq_ignore_ascii_case(ch.effective_name()))
                        {
                            list.push(ch.clone());
                        }
                        self.feedback_banner = Some((
                            format!("频道 #{} 已就绪", ch.effective_name()),
                            true,
                        ));
                        api.fetch_swarm_channels(swarm_id, false);
                    }
                    self.show_new_channel_input = false;
                    self.new_channel_name.clear();
                }
                Ok(resp) => {
                    if let Some(err) = resp.error {
                        self.feedback_banner = Some((format!("频道操作失败: {err}"), false));
                    }
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("频道同步异常: {e}"), false));
                }
            },
            SwarmV2Event::Board {
                swarm_id,
                since,
                channel,
                result,
            } => match result {
                Ok(resp) if resp.ok => {
                    let head = resp.latest_seq.max(resp.head);
                    self.merge_board_entries(
                        &swarm_id,
                        since,
                        channel.as_deref(),
                        resp.entries,
                        head,
                    );
                    if !resp.channels.is_empty() {
                        self.channels.insert(swarm_id, resp.channels);
                    }
                }
                Ok(resp) => {
                    if let Some(err) = resp.error {
                        self.feedback_banner = Some((format!("读取消息板提示: {err}"), false));
                    }
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("读取消息板失败: {e}"), false));
                }
            },
            SwarmV2Event::BoardPosted {
                swarm_id,
                channel,
                result,
            } => {
                state.team_action_busy = false;
                match result {
                    Ok(resp) if resp.ok => {
                        let seq_tag = resp
                            .seq
                            .or_else(|| resp.entry.as_ref().and_then(|e| e.seq))
                            .map(|s| format!(" #{s}"))
                            .unwrap_or_default();
                        if let Some(entry) = resp.entry {
                            let seq_num = entry.seq.unwrap_or(0);
                            self.merge_board_entries(
                                &swarm_id,
                                1,
                                Some(channel.as_str()),
                                vec![entry],
                                seq_num,
                            );
                        }
                        self.feedback_banner =
                            Some((format!("已发送到 #{channel}{seq_tag}"), true));
                        let since = self.board_latest_seq.get(&swarm_id).copied().unwrap_or(0);
                        api.fetch_swarm_board(swarm_id.clone(), since, None, None, None, 60);
                        api.fetch_team_detail("swarm".to_string(), swarm_id);
                    }
                    Ok(resp) => {
                        let err = resp.error.unwrap_or_else(|| "发送失败".to_string());
                        self.feedback_banner = Some((format!("频道发送失败: {err}"), false));
                    }
                    Err(e) => {
                        self.feedback_banner = Some((format!("频道发送异常: {e}"), false));
                    }
                }
            }
            SwarmV2Event::MemberModelSwitched {
                swarm_id,
                member,
                result,
            } => match result {
                Ok(resp) if resp.ok => {
                    let model_txt = resp.effective_model().unwrap_or("新模型");
                    let ctx_note = if resp.effective_preserved_context() {
                        "（已保留完整上下文）"
                    } else {
                        ""
                    };
                    self.model_switch_member = None;
                    self.feedback_banner = Some((
                        format!("@{member} 已热切至 {model_txt}{ctx_note}"),
                        true,
                    ));
                    api.fetch_team_detail("swarm".to_string(), swarm_id);
                }
                Ok(resp) => {
                    let err = resp
                        .error
                        .or(resp.message)
                        .unwrap_or_else(|| "热切模型未生效".to_string());
                    self.feedback_banner = Some((format!("@{member} 切模失败: {err}"), false));
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("@{member} 切模异常: {e}"), false));
                }
            },
            SwarmV2Event::MemberSeatUpdated {
                swarm_id,
                member,
                action,
                result,
            } => match result {
                Ok(resp) if resp.ok => {
                    let st_txt = resp
                        .effective_status()
                        .unwrap_or(action.as_str());
                    let away_txt = if resp.effective_away() { " · 暂离" } else { "" };
                    self.feedback_banner =
                        Some((format!("@{member} 席位已更新: {st_txt}{away_txt}"), true));
                    api.fetch_team_detail("swarm".to_string(), swarm_id);
                }
                Ok(resp) => {
                    let err = resp
                        .error
                        .or(resp.message)
                        .unwrap_or_else(|| "席位控制未完成".to_string());
                    self.feedback_banner = Some((format!("@{member} 席位更新失败: {err}"), false));
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("@{member} 席位更新异常: {e}"), false));
                }
            },
            SwarmV2Event::Knocked { swarm_id, result } => match result {
                Ok(resp) if resp.ok => {
                    let who = if !resp.woke.is_empty() {
                        resp.woke.join(", ")
                    } else if !resp.targets.is_empty() {
                        resp.targets.join(", ")
                    } else {
                        "目标成员".to_string()
                    };
                    self.feedback_banner = Some((format!("已定向敲门唤醒: {who}"), true));
                    api.fetch_team_detail("swarm".to_string(), swarm_id.clone());
                    let since = self.board_latest_seq.get(&swarm_id).copied().unwrap_or(0);
                    api.fetch_swarm_board(swarm_id, since, None, None, None, 40);
                }
                Ok(resp) => {
                    let err = resp
                        .error
                        .or(resp.message)
                        .unwrap_or_else(|| "敲门未成功".to_string());
                    self.feedback_banner = Some((format!("定向敲门失败: {err}"), false));
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("定向敲门异常: {e}"), false));
                }
            },
            SwarmV2Event::StallChecked { swarm_id, result } => match result {
                Ok(resp) if resp.ok => {
                    let idle_sec = resp.effective_idle_ms() / 1000;
                    let detail_note = resp
                        .effective_message()
                        .map(|m| format!(" · {m}"))
                        .unwrap_or_default();
                    let msg = if resp.stalled {
                        let tail = if resp.deduped {
                            "（同窗口内已去重）"
                        } else if resp.is_alerted() {
                            "，已发送破僵提醒"
                        } else {
                            ""
                        };
                        format!(
                            "破僵巡检触发: 检测到静默停滞（idle={idle_sec}s）{tail}{detail_note}"
                        )
                    } else {
                        resp.effective_message()
                            .map(str::to_string)
                            .unwrap_or_else(|| {
                                if idle_sec > 0 {
                                    format!("破僵巡检正常：蜂群节奏活跃（当前静默 {idle_sec}s）")
                                } else {
                                    "破僵巡检正常：蜂群节奏活跃，无静默阻塞".to_string()
                                }
                            })
                    };
                    self.feedback_banner = Some((msg, !resp.stalled));
                    let since = self.board_latest_seq.get(&swarm_id).copied().unwrap_or(0);
                    api.fetch_swarm_board(swarm_id, since, None, None, None, 40);
                }
                Ok(resp) => {
                    let err = resp
                        .error
                        .or(resp.message)
                        .unwrap_or_else(|| "巡检失败".to_string());
                    self.feedback_banner = Some((format!("破僵巡检失败: {err}"), false));
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("破僵巡检异常: {e}"), false));
                }
            },
            SwarmV2Event::CreatedFromTemplate { template, result } => match result {
                Ok(resp) if resp.ok => {
                    self.show_template_launcher = false;
                    self.new_swarm_title.clear();
                    self.new_swarm_goal.clear();
                    if let Some(sid) = resp.swarm_id {
                        state.team_active_room = TeamRoomId::Swarm(sid.clone());
                        state.team_selected = Some(("swarm".to_string(), sid.clone()));
                        self.selected_channel = None;
                        self.sync_swarm_v2_data(api, &sid, true);
                        api.fetch_team_detail("swarm".to_string(), sid.clone());
                        self.feedback_banner =
                            Some((format!("已按模板 [{template}] 启动蜂群 {sid}"), true));
                    } else {
                        self.feedback_banner =
                            Some((format!("已按模板 [{template}] 发起蜂群"), true));
                    }
                    api.fetch_team_overview();
                    api.fetch_team_instances(state.team_filter.as_param().map(str::to_string));
                }
                Ok(resp) => {
                    let err = resp
                        .error
                        .or(resp.message)
                        .unwrap_or_else(|| "模板建群失败".to_string());
                    self.feedback_banner = Some((format!("模板建群失败: {err}"), false));
                }
                Err(e) => {
                    self.feedback_banner = Some((format!("模板建群异常: {e}"), false));
                }
            },
        }
    }
}

/// 主入口：三引擎统一融合「团队作战群聊室」。
pub fn render_team_panel(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState, elapsed: f32) {
    let tp = active_palette();

    // 首次进入自动并发拉取 Team + Codex 总览
    if !state.team_loaded {
        state.team_loaded = true;
        api.fetch_team_overview();
        api.fetch_team_instances(state.team_filter.as_param().map(str::to_string));
    }
    if !state.codex_deck.loaded {
        state.codex_deck.loaded = true;
        api.fetch_codex_overview();
    }

    // 读取并驱动 Swarm v2 本地持久化状态机（消费非阻塞事件队列）
    let store_id = Id::new(SWARM_V2_STORE_KEY);
    let mut swarm_v2: SwarmV2PanelStore = ui
        .ctx()
        .data_mut(|d| d.get_temp::<SwarmV2PanelStore>(store_id))
        .unwrap_or_default();
    if !swarm_v2.templates_loaded {
        swarm_v2.templates_loaded = true;
        api.fetch_swarm_templates();
    }
    for ev in api.drain_swarm_v2_events() {
        swarm_v2.apply_event(ev, api, state);
    }
    if let TeamRoomId::Swarm(ref sid) = state.team_active_room {
        swarm_v2.sync_swarm_v2_data(api, sid, false);
    }

    // 顶栏错误横幅（若有接口错误，诚实呈现且不吞错）
    if let Some(err) = state
        .team_error
        .as_deref()
        .or(state.codex_deck.error.as_deref())
    {
        Frame::NONE
            .fill(palette::mix_color(tp.surface_1, tp.semantic_err, 0.12, 238))
            .stroke(Stroke::new(0.9_f32, palette::with_alpha(tp.semantic_err, 180)))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ir.center(),
                        13.0,
                        IconKind::Error,
                        tp.semantic_err,
                        elapsed,
                    );
                    ui.label(
                        RichText::new(format!("团队/专家台接口反馈: {err}"))
                            .size(type_scale::CAPTION)
                            .color(tp.semantic_err),
                    );
                });
            });
        ui.add_space(6.0);
    }

    // 顶部通体协作状态轨（去盒化汇总活跃编队 / 实例 / 待决策关注）
    let instance_cnt = state
        .team_overview
        .as_ref()
        .map(|o| o.instances.len())
        .unwrap_or(0);
    let active_wave_cnt = state
        .team_overview
        .as_ref()
        .map(|o| o.active_dag_waves.len())
        .unwrap_or(0);
    let attention_cnt = state
        .team_overview
        .as_ref()
        .map(|o| o.open_attentions.len())
        .unwrap_or(0);
    let room_label = match &state.team_active_room {
        TeamRoomId::Lobby => "综合大厅".to_string(),
        TeamRoomId::CodexAgent(aid) => format!("专家 #{}", truncate_chars(aid, 10)),
        TeamRoomId::Swarm(sid) => format!("编队 #{}", truncate_chars(sid, 10)),
        TeamRoomId::Committee(cid) => format!("会审 #{}", truncate_chars(cid, 10)),
        TeamRoomId::CodexCouncil(cid) => format!("议会 #{}", truncate_chars(cid, 10)),
        TeamRoomId::CodexPipeline(pid) => format!("流水 #{}", truncate_chars(pid, 10)),
    };
    let s_waves = format!("{active_wave_cnt:02}");
    let s_inst = format!("{instance_cnt:02}");
    let s_attn = format!("{attention_cnt:02}");
    crate::ui_kit::unified_status_rail(
        ui,
        &tp,
        &[
            (
                "01 活跃波次",
                s_waves.as_str(),
                if active_wave_cnt > 0 { "运行中" } else { "待命" },
                if active_wave_cnt > 0 { tp.semantic_ok } else { tp.text_muted },
            ),
            (
                "02 协作实例",
                s_inst.as_str(),
                "在线角色",
                tp.accent_primary,
            ),
            (
                "03 待决关注",
                s_attn.as_str(),
                if attention_cnt > 0 { "需留意" } else { "清空" },
                if attention_cnt > 0 { tp.semantic_warn } else { tp.text_secondary },
            ),
            (
                "04 当前频道",
                room_label.as_str(),
                "群聊聚焦",
                tp.accent_secondary,
            ),
        ],
    );
    ui.add_space(6.0);

    // 响应式三档布局：
    // - >= 1040px：三栏（左频道与电价雷达 + 中核心群聊 + 右可折叠透视抽屉）
    // - 760..1040px：双栏（左频道 + 右侧在群聊/抽屉间平滑切换，零挤出）
    // - < 760px：单列紧凑三态切换（群聊 | 频道与电价 | 透视抽屉）
    let avail_w = ui.available_width().max(320.0);
    let avail_h = ui.available_height().max(340.0);

    if avail_w >= 1040.0 {
        let gap = 10.0_f32;
        let left_w = 264.0_f32;
        let show_right = state.codex_deck.right_drawer_open;
        let right_w = if show_right {
            (avail_w * 0.27).clamp(290.0, 340.0)
        } else {
            0.0
        };
        let center_w = (avail_w - left_w - if show_right { right_w + gap * 2.0 } else { gap })
            .max(380.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            // 左栏：IM 群聊与联系人列表（独立柔和侧栏底板与右分隔线）
            let left_r = ui.allocate_ui_with_layout(
                vec2(left_w, avail_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_left_channels_column(ui, api, state, &mut swarm_v2, elapsed);
                },
            );
            crate::spotlight_tour::record_team_left_rect(ui.ctx(), left_r.response.rect);

            // 中栏：IM 群聊顶栏 + 可折叠三档发起工坊 + Swarm v2 Plan/多频道 + 群聊消息流 + 底部 IM 工具栏输入区
            let center_r = ui.allocate_ui_with_layout(
                vec2(center_w, avail_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_center_chat_column(ui, api, state, &mut swarm_v2, avail_h, elapsed, false);
                },
            );
            crate::spotlight_tour::record_team_center_rect(ui.ctx(), center_r.response.rect);

            // 右栏：可折叠「群信息」抽屉（成员四态控制 · 源码 Diff · 日志与轨迹）
            if show_right {
                let right_r = ui.allocate_ui_with_layout(
                    vec2(right_w, avail_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        render_right_inspector_drawer(ui, api, state, &mut swarm_v2, elapsed);
                    },
                );
                crate::spotlight_tour::record_team_right_rect(ui.ctx(), right_r.response.rect);
            }
        });
    } else if avail_w >= 760.0 {
        let gap = 10.0_f32;
        let left_w = 248.0_f32;
        let main_w = (avail_w - left_w - gap).max(360.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                vec2(left_w, avail_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_left_channels_column(ui, api, state, &mut swarm_v2, elapsed);
                },
            );
            ui.allocate_ui_with_layout(
                vec2(main_w, avail_h),
                Layout::top_down(Align::Min),
                |ui| {
                    if state.codex_deck.right_drawer_open && state.team_compact_pane == 2 {
                        ui.horizontal(|ui| {
                            if micro_pill_button(ui, "<- 返回群聊消息流", tp.accent_primary, true)
                                .clicked()
                            {
                                state.team_compact_pane = 0;
                            }
                        });
                        ui.add_space(6.0);
                        render_right_inspector_drawer(ui, api, state, &mut swarm_v2, elapsed);
                    } else {
                        render_center_chat_column(ui, api, state, &mut swarm_v2, avail_h, elapsed, true);
                    }
                },
            );
        });
    } else {
        // 窄屏 < 760px：紧凑顶切芯片（群聊 | 频道与电价 | 透视抽屉）
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            for (idx, lbl, col) in [
                (0u8, "群聊消息", tp.accent_primary),
                (1u8, "频道与电价", tp.accent_secondary),
                (2u8, "成员/Diff/日志", tp.semantic_ok),
            ] {
                if interactive_chip(ui, &tp, lbl, state.team_compact_pane == idx, col).clicked() {
                    state.team_compact_pane = idx;
                }
            }
        });
        ui.add_space(6.0);
        let body_h = (avail_h - 36.0).max(260.0);
        match state.team_compact_pane {
            1 => render_left_channels_column(ui, api, state, &mut swarm_v2, elapsed),
            2 => render_right_inspector_drawer(ui, api, state, &mut swarm_v2, elapsed),
            _ => render_center_chat_column(ui, api, state, &mut swarm_v2, body_h, elapsed, true),
        }
    }

    ui.ctx()
        .data_mut(|d| d.insert_temp(store_id, swarm_v2));
}

/// 左栏：微信 / 钉钉风格 IM 群聊与联系人列表（独立柔和侧栏底板 + 搜索与「+ 发起群聊」+ 超紧凑三池微条 + 34×34 圆角群头像卡片）。
fn render_left_channels_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    swarm_v2: &mut SwarmV2PanelStore,
    elapsed: f32,
) {
    let tp = active_palette();

    let side_resp = Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 228 } else { 196 },
        ))
        .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 135)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::symmetric(8, 8))
        .show(ui, |ui| {
            // 1. 顶部紧凑一栏：搜索过滤框 + 醒目主按钮「+ 发起群聊」（默认预选双引擎并发 CLI + Soul）
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let btn_w = 88.0_f32;
                let search_w = (ui.available_width() - btn_w - 6.0).max(96.0);
                ui.add_sized(
                    vec2(search_w, 26.0),
                    TextEdit::singleline(&mut state.team_search).hint_text("搜索群聊 / 成员..."),
                );
                let spawn_open = state.codex_deck.workshop_mode == Some(CodexWorkshopMode::Spawn);
                if micro_pill_button(ui, "+ 发起群聊", tp.semantic_ok, true)
                    .on_hover_text("一键发起双引擎协作群聊（CLI 侧 + Soul 本体侧同时拉起）")
                    .clicked()
                {
                    if spawn_open && state.codex_deck.is_dual_spawn_engine() {
                        state.codex_deck.workshop_mode = None;
                    } else {
                        state.codex_deck.open_dual_spawn_workshop(None);
                        if state.team_compact_pane == 1 {
                            state.team_compact_pane = 0;
                        }
                    }
                }
            });
            ui.add_space(6.0);

            // 2. 超紧凑三池省钱与路由微条（不挤压下方群聊列表高度）
            let pool_fallback = state
                .team_overview
                .as_ref()
                .and_then(|o| o.codex_pool.as_ref())
                .cloned();
            render_compact_pool_bar(
                ui,
                api,
                &mut state.codex_deck,
                pool_fallback.as_ref(),
                elapsed,
            );
            ui.add_space(5.0);

            // 3. 四个紧凑专项开群按钮（蜂群模板 / 红蓝议会 / 流水线 / 历史打捞）+ 引擎筛选胶囊
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                if micro_pill_button(
                    ui,
                    "蜂群模板",
                    tp.accent_highlight,
                    swarm_v2.show_template_launcher,
                )
                .on_hover_text("按 Swarm v2 内置红队模板新建蜂群（author-verifier / parallel-feature / research-review）")
                .clicked()
                {
                    swarm_v2.show_template_launcher = !swarm_v2.show_template_launcher;
                    if swarm_v2.show_template_launcher {
                        api.fetch_swarm_templates();
                        if state.team_compact_pane == 1 {
                            state.team_compact_pane = 0;
                        }
                    }
                }
                for (mode, lbl, col) in [
                    (CodexWorkshopMode::Council, "红蓝议会", tp.seal_red),
                    (CodexWorkshopMode::Pipeline, "流水线", tp.semantic_ok),
                    (CodexWorkshopMode::Salvage, "历史打捞", tp.accent_secondary),
                ] {
                    let active = state.codex_deck.workshop_mode == Some(mode);
                    if micro_pill_button(ui, lbl, col, active).clicked() {
                        state.codex_deck.toggle_workshop(mode, api);
                        if state.team_compact_pane == 1 {
                            state.team_compact_pane = 0;
                        }
                    }
                }
            });
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for f in TeamKindFilter::ALL {
                    let active = state.team_filter == f;
                    let col = match f {
                        TeamKindFilter::All => tp.accent_primary,
                        TeamKindFilter::Codex => tp.semantic_ok,
                        TeamKindFilter::Swarm => tp.accent_secondary,
                        TeamKindFilter::Committee => tp.seal_red,
                    };
                    if interactive_chip(ui, &tp, f.label_zh(), active, col).clicked() {
                        state.team_filter = f;
                        api.fetch_team_instances(f.as_param().map(str::to_string));
                    }
                }
            });
            ui.add_space(6.0);

            // 4. 微信 / 钉钉风格 IM 群聊列表
            let q = state.team_search.trim().to_lowercase();
            let codex_agents: Vec<CodexAgentDto> = state.codex_deck.agents().to_vec();
            let codex_pipelines: Vec<CodexPipelineDto> = state
                .codex_deck
                .overview
                .as_ref()
                .map(|o| o.effective_pipelines().to_vec())
                .unwrap_or_default();
            let team_instances: Vec<TeamInstanceItem> = state.team_instances.clone();

            let total_running = codex_agents.iter().filter(|a| a.is_running()).count()
                + team_instances
                    .iter()
                    .filter(|i| !i.kind.eq_ignore_ascii_case("codex"))
                    .map(|i| i.working_count)
                    .sum::<usize>();
            let total_alerts = codex_agents
                .iter()
                .filter(|a| a.stall_warning.is_some())
                .count()
                + state
                    .team_overview
                    .as_ref()
                    .map(|o| o.open_attentions.len())
                    .unwrap_or(0);

            let mut councils: BTreeMap<String, Vec<&CodexAgentDto>> = BTreeMap::new();
            let mut standalone_codex: Vec<&CodexAgentDto> = Vec::new();
            for ag in &codex_agents {
                if let Some(cid) = ag.council_id.as_deref().filter(|s| !s.trim().is_empty()) {
                    councils.entry(cid.to_string()).or_default().push(ag);
                } else if ag
                    .pipeline_id
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .is_none()
                {
                    standalone_codex.push(ag);
                }
            }

            let show_codex =
                matches!(state.team_filter, TeamKindFilter::All | TeamKindFilter::Codex);
            let show_swarm =
                matches!(state.team_filter, TeamKindFilter::All | TeamKindFilter::Swarm);
            let show_comm = matches!(
                state.team_filter,
                TeamKindFilter::All | TeamKindFilter::Committee
            );

            ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .id_salt("team_warroom_channels_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // 置顶：全员作战大厅
                    let is_lobby = state.team_active_room == TeamRoomId::Lobby;
                    let lobby_badge = if total_running > 0 {
                        format!("运行 {total_running}")
                    } else {
                        format!("{} 席", codex_agents.len() + team_instances.len())
                    };
                    let lobby_preview = codex_agents
                        .first()
                        .map(|a| {
                            if !a.last_message.trim().is_empty() {
                                format!("{}: {}", a.display_name(), a.last_message.trim())
                            } else {
                                format!("{} · {}", a.display_name(), codex_status_label_zh(&a.status, &a.phase))
                            }
                        })
                        .unwrap_or_else(|| "汇总双引擎群聊与专家动态".to_string());
                    if render_im_channel_card(
                        ui,
                        "厅",
                        "全员作战大厅",
                        &lobby_badge,
                        &lobby_preview,
                        tp.accent_primary,
                        is_lobby,
                        total_running > 0,
                        total_alerts,
                        elapsed,
                    ) {
                        state.team_active_room = TeamRoomId::Lobby;
                        state.team_steer_target = None;
                        state.codex_deck.swarm_steer_codex_id = None;
                        state.team_compact_pane = 0;
                    }
                    ui.add_space(6.0);

                    // 分组 A：联合作战群 & Soul 分身群（Swarm 置前，微信工作群核心体验）
                    if show_swarm {
                        let swarms: Vec<_> = team_instances
                            .iter()
                            .filter(|it| it.kind.eq_ignore_ascii_case("swarm"))
                            .filter(|it| {
                                q.is_empty()
                                    || it.id.to_lowercase().contains(&q)
                                    || it.title.to_lowercase().contains(&q)
                                    || it.last_message_preview.to_lowercase().contains(&q)
                            })
                            .collect();
                        if !swarms.is_empty() {
                            ui.label(bold_text("协作群聊", type_scale::CAPTION, tp.text_muted));
                            ui.add_space(3.0);
                            for it in swarms {
                                let room = TeamRoomId::Swarm(it.id.clone());
                                let title = if it.title.trim().is_empty() {
                                    it.id.as_str()
                                } else {
                                    it.title.as_str()
                                };
                                let is_dual_group = it.linked_codex_count > 0;
                                let avatar_lbl = if is_dual_group { "双" } else { "魂" };
                                let accent = if is_dual_group {
                                    tp.semantic_ok
                                } else {
                                    tp.accent_secondary
                                };
                                let soul_cnt = it.members_count.max(it.workers.len());
                                let right_meta = if is_dual_group {
                                    format!("CLI {} + 魂 {}", it.linked_codex_count, soul_cnt)
                                } else if it.working_count > 0 {
                                    format!("运行 {}/{}", it.working_count, soul_cnt.max(1))
                                } else {
                                    format!("魂 {soul_cnt}")
                                };
                                let preview = if !it.last_message_preview.trim().is_empty() {
                                    it.last_message_preview.trim().to_string()
                                } else if let Some(s) = it.workers.iter().find_map(|w| {
                                    let lm = w.last_message.trim();
                                    if !lm.is_empty() {
                                        Some(lm)
                                    } else {
                                        w.last_output_summary
                                            .as_deref()
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                    }
                                }) {
                                    s.to_string()
                                } else {
                                    format!(
                                        "{} · 点击进入群聊协同",
                                        status_label_zh(&it.status)
                                    )
                                };
                                let running = swarm_is_active(&it.status, it.working_count);
                                if render_im_channel_card(
                                    ui,
                                    avatar_lbl,
                                    title,
                                    &right_meta,
                                    &preview,
                                    accent,
                                    state.team_active_room == room,
                                    running,
                                    it.open_attentions,
                                    elapsed,
                                ) {
                                    state.team_active_room = room;
                                    state.team_selected = Some((it.kind.clone(), it.id.clone()));
                                    state.team_steer_target = None;
                                    state.codex_deck.swarm_steer_codex_id = None;
                                    state.team_kill_confirm = None;
                                    state.team_compact_pane = 0;
                                    swarm_v2.selected_channel = None;
                                    swarm_v2.model_switch_member = None;
                                    swarm_v2.sync_swarm_v2_data(api, &it.id, true);
                                    api.fetch_team_detail(it.kind.clone(), it.id.clone());
                                }
                                ui.add_space(4.0);
                            }
                            ui.add_space(4.0);
                        }
                    }

                    // 分组 B：红蓝对抗议会群
                    if show_codex && !councils.is_empty() {
                        let matching: Vec<_> = councils
                            .iter()
                            .filter(|(cid, members)| {
                                q.is_empty()
                                    || cid.to_lowercase().contains(&q)
                                    || members
                                        .iter()
                                        .any(|m| m.display_name().to_lowercase().contains(&q))
                            })
                            .collect();
                        if !matching.is_empty() {
                            ui.label(bold_text("红蓝对抗议会", type_scale::CAPTION, tp.text_muted));
                            ui.add_space(3.0);
                            for (cid, members) in matching {
                                let room = TeamRoomId::CodexCouncil(cid.clone());
                                let running = members.iter().any(|m| m.is_running());
                                let alerts =
                                    members.iter().filter(|m| m.stall_warning.is_some()).count();
                                let preview = members
                                    .iter()
                                    .find_map(|m| {
                                        let lm = m.last_message.trim();
                                        if lm.is_empty() {
                                            None
                                        } else {
                                            Some(format!("{}: {lm}", m.display_name()))
                                        }
                                    })
                                    .unwrap_or_else(|| "蓝方架构 + 红方QA 并发对抗中".to_string());
                                if render_im_channel_card(
                                    ui,
                                    "CLI",
                                    &format!("红蓝议会 · {}", truncate_chars(cid, 10)),
                                    &format!("{} 席", members.len()),
                                    &preview,
                                    tp.seal_red,
                                    state.team_active_room == room,
                                    running,
                                    alerts,
                                    elapsed,
                                ) {
                                    state.team_active_room = room;
                                    state.codex_deck.selected_agent_id =
                                        members.first().map(|m| m.id.clone());
                                    state.team_steer_target = None;
                                    state.codex_deck.swarm_steer_codex_id = None;
                                    state.team_compact_pane = 0;
                                }
                                ui.add_space(4.0);
                            }
                            ui.add_space(4.0);
                        }
                    }

                    // 分组 C：串联接力流水线群
                    if show_codex && !codex_pipelines.is_empty() {
                        let matching: Vec<_> = codex_pipelines
                            .iter()
                            .filter(|pl| {
                                q.is_empty()
                                    || pl.id.to_lowercase().contains(&q)
                                    || pl.goal.to_lowercase().contains(&q)
                                    || pl.preset.to_lowercase().contains(&q)
                            })
                            .collect();
                        if !matching.is_empty() {
                            ui.label(bold_text("串联流水线", type_scale::CAPTION, tp.text_muted));
                            ui.add_space(3.0);
                            for pl in matching {
                                let room = TeamRoomId::CodexPipeline(pl.id.clone());
                                let title = if pl.goal.trim().is_empty() {
                                    pl.preset.as_str()
                                } else {
                                    pl.goal.as_str()
                                };
                                let badge = format!(
                                    "{}/{}",
                                    (pl.current_stage_idx + 1).min(pl.stages.len().max(1)),
                                    pl.stages.len().max(1)
                                );
                                let preview = format!(
                                    "阶段接力 · {}",
                                    codex_status_label_zh(&pl.status, "")
                                );
                                if render_im_channel_card(
                                    ui,
                                    "CLI",
                                    title,
                                    &badge,
                                    &preview,
                                    tp.semantic_ok,
                                    state.team_active_room == room,
                                    pl.is_active(),
                                    0,
                                    elapsed,
                                ) {
                                    state.team_active_room = room;
                                    state.team_steer_target = None;
                                    state.codex_deck.swarm_steer_codex_id = None;
                                    state.team_compact_pane = 0;
                                }
                                ui.add_space(4.0);
                            }
                            ui.add_space(4.0);
                        }
                    }

                    // 分组 D：独立 Codex 专家私聊席
                    if show_codex && !standalone_codex.is_empty() {
                        let matching: Vec<_> = standalone_codex
                            .iter()
                            .filter(|ag| {
                                q.is_empty()
                                    || ag.id.to_lowercase().contains(&q)
                                    || ag.display_name().to_lowercase().contains(&q)
                                    || ag.role_preset.to_lowercase().contains(&q)
                                    || ag.provider.to_lowercase().contains(&q)
                            })
                            .collect();
                        if !matching.is_empty() {
                            ui.label(bold_text("Codex CLI 专家", type_scale::CAPTION, tp.text_muted));
                            ui.add_space(3.0);
                            for ag in matching {
                                let room = TeamRoomId::CodexAgent(ag.id.clone());
                                let p_col = provider_accent(&ag.provider);
                                let right_meta = if ag.is_running() {
                                    "运行中".to_string()
                                } else {
                                    provider_label_zh(&ag.provider).to_string()
                                };
                                let preview = if !ag.last_message.trim().is_empty() {
                                    ag.last_message.trim().to_string()
                                } else if let Some(last_m) = ag.messages.last() {
                                    last_m.text.trim().to_string()
                                } else {
                                    format!(
                                        "{} · {}",
                                        role_label_zh(&ag.role_preset),
                                        codex_status_label_zh(&ag.status, &ag.phase)
                                    )
                                };
                                if render_im_channel_card(
                                    ui,
                                    "CLI",
                                    ag.display_name(),
                                    &right_meta,
                                    &preview,
                                    p_col,
                                    state.team_active_room == room,
                                    ag.is_running(),
                                    usize::from(ag.stall_warning.is_some()),
                                    elapsed,
                                ) {
                                    state.team_active_room = room;
                                    state.codex_deck.selected_agent_id = Some(ag.id.clone());
                                    state.team_steer_target = None;
                                    state.codex_deck.swarm_steer_codex_id = None;
                                    state.team_kill_confirm = None;
                                    state.team_compact_pane = 0;
                                }
                                ui.add_space(4.0);
                            }
                            ui.add_space(4.0);
                        }
                    }

                    // 分组 E：委员会审议群
                    if show_comm {
                        let comms: Vec<_> = team_instances
                            .iter()
                            .filter(|it| it.kind.eq_ignore_ascii_case("committee"))
                            .filter(|it| {
                                q.is_empty()
                                    || it.id.to_lowercase().contains(&q)
                                    || it.title.to_lowercase().contains(&q)
                            })
                            .collect();
                        if !comms.is_empty() {
                            ui.label(bold_text("委员会审议群", type_scale::CAPTION, tp.text_muted));
                            ui.add_space(3.0);
                            for it in comms {
                                let room = TeamRoomId::Committee(it.id.clone());
                                let title = if it.title.trim().is_empty() {
                                    it.id.as_str()
                                } else {
                                    it.title.as_str()
                                };
                                let badge =
                                    format!("{} 席", it.members_count.max(it.workers.len()));
                                let preview = if !it.last_message_preview.trim().is_empty() {
                                    it.last_message_preview.trim().to_string()
                                } else {
                                    format!("审议状态 · {}", status_label_zh(&it.status))
                                };
                                let running = !matches!(
                                    it.status.to_ascii_lowercase().as_str(),
                                    "closed" | "done" | "completed"
                                );
                                if render_im_channel_card(
                                    ui,
                                    "议",
                                    title,
                                    &badge,
                                    &preview,
                                    tp.seal_red,
                                    state.team_active_room == room,
                                    running,
                                    it.open_attentions,
                                    elapsed,
                                ) {
                                    state.team_active_room = room;
                                    state.team_selected = Some((it.kind.clone(), it.id.clone()));
                                    state.team_steer_target = None;
                                    state.codex_deck.swarm_steer_codex_id = None;
                                    state.team_kill_confirm = None;
                                    state.team_compact_pane = 0;
                                    swarm_v2.selected_channel = None;
                                    swarm_v2.model_switch_member = None;
                                    swarm_v2.sync_swarm_v2_data(api, &it.id, true);
                                    api.fetch_team_detail(it.kind.clone(), it.id.clone());
                                }
                                ui.add_space(4.0);
                            }
                        }
                    }
                });
        })
        .response;

    // 侧栏右侧清晰分隔线（强化 IM 联系人栏与聊天区边界）
    let r = side_resp.rect;
    ui.painter().line_segment(
        [egui::pos2(r.right(), r.top() + 6.0), egui::pos2(r.right(), r.bottom() - 6.0)],
        Stroke::new(0.9_f32, palette::with_alpha(tp.hairline, 150)),
    );
}

/// 标准微信 / 钉钉风格群聊列表卡片：左侧 34×34 圆角方形群头像（含右上角 7px 呼吸在线圆点），右侧两行（群名+状态 / 弱色最新消息预览）。
#[allow(clippy::too_many_arguments)]
fn render_im_channel_card(
    ui: &mut Ui,
    avatar_text: &str,
    title: &str,
    right_badge: &str,
    preview_text: &str,
    accent: Color32,
    selected: bool,
    online: bool,
    alerts: usize,
    elapsed: f32,
) -> bool {
    let tp = active_palette();
    let fill = if selected {
        palette::mix_color(
            tp.surface_2,
            accent,
            if tp.is_light { 0.13 } else { 0.22 },
            244,
        )
    } else {
        palette::with_alpha(tp.surface_0, if tp.is_light { 210 } else { 155 })
    };

    let resp = Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(
            if selected { 1.15_f32 } else { 0.75_f32 },
            if selected {
                palette::with_alpha(accent, 210)
            } else {
                palette::with_alpha(tp.hairline, 115)
            },
        ))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 8 }))
        .inner_margin(Margin::symmetric(7, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let dot = if online { Some(tp.semantic_ok) } else { None };
                paint_im_avatar_badge(ui, 34.0, avatar_text, accent, dot, false, elapsed);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    // 第 1 行：加粗群名 + 右对齐活跃状态/成员计数标签
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let max_title_chars = if alerts > 0 {
                            6
                        } else if right_badge.chars().count() >= 4 {
                            7
                        } else {
                            9
                        };
                        ui.label(bold_text(
                            truncate_chars(title, max_title_chars),
                            type_scale::CAPTION + 0.5,
                            tp.text_primary,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if alerts > 0 {
                                semantic_badge(ui, &tp, &format!("!{alerts}"), tp.semantic_warn);
                            }
                            ui.label(mono_meta(
                                truncate_chars(right_badge, 12),
                                type_scale::CAPTION,
                                if online { accent } else { tp.text_muted },
                            ));
                        });
                    });
                    // 第 2 行：柔和弱色最新消息预览（>= 11.0px）
                    let prev_clean = preview_text.replace('\n', " ");
                    ui.label(
                        RichText::new(truncate_chars(prev_clean.trim(), 20))
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                });
            });
        })
        .response;

    let interact = resp.interact(Sense::click());
    if interact.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    interact.clicked()
}

/// 中栏：群聊顶栏 + 可折叠发起工坊 + Swarm v2 模板/Plan/多频道 + 群聊消息气泡流 + 底部统一群聊输入舱。
fn render_center_chat_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    swarm_v2: &mut SwarmV2PanelStore,
    avail_h: f32,
    elapsed: f32,
    compact_drawer_toggle: bool,
) {
    let tp = active_palette();
    let room = state.team_active_room.clone();
    let room_key = room.key();

    // 1. 群聊顶栏（标题 + 参会成员色点胶囊 + 快捷动作条）
    render_chat_header(ui, api, state, swarm_v2, &room, elapsed, compact_drawer_toggle);
    ui.add_space(6.0);

    // 1.5 Swarm v2 操作回执条
    if let Some((msg, ok)) = swarm_v2.feedback_banner.clone() {
        let accent = if ok { tp.semantic_ok } else { tp.semantic_warn };
        Frame::NONE
            .fill(palette::mix_color(tp.surface_1, accent, 0.12, 236))
            .stroke(Stroke::new(0.85_f32, palette::with_alpha(accent, 175)))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(9, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(msg)
                            .size(type_scale::CAPTION)
                            .color(accent),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if micro_pill_button(ui, "关闭", tp.text_secondary, false).clicked() {
                            swarm_v2.feedback_banner = None;
                        }
                    });
                });
            });
        ui.add_space(5.0);
    }

    // 2. 可折叠 4 合 1 行内发起工坊 + Swarm v2 红队模板创建卡
    render_workshop_drawer(ui, api, &mut state.codex_deck, elapsed);
    if swarm_v2.show_template_launcher {
        render_swarm_v2_template_launcher(ui, api, swarm_v2, elapsed);
        ui.add_space(6.0);
    }

    // 2.5 Swarm v2 Plan 总览卡 + 多频道 #seq 过滤条（仅在 Swarm 群聊中呈现）
    if let TeamRoomId::Swarm(ref sid) = room {
        let active_detail = state
            .team_detail
            .as_ref()
            .filter(|d| d.kind.eq_ignore_ascii_case("swarm") && d.id == *sid)
            .cloned();
        render_swarm_v2_plan_card(ui, api, swarm_v2, sid, active_detail.as_ref(), elapsed);
        ui.add_space(5.0);
        render_swarm_v2_channel_bar(ui, api, swarm_v2, sid, active_detail.as_ref());
        ui.add_space(5.0);
    }

    // 3. 活跃串联流水线进度条（当处于流水线频道，或在全员大厅存在活跃流水线时显示）
    let pipelines_to_show: Vec<CodexPipelineDto> = state
        .codex_deck
        .overview
        .as_ref()
        .map(|o| {
            o.effective_pipelines()
                .iter()
                .filter(|pl| match &room {
                    TeamRoomId::CodexPipeline(pid) => pl.id == *pid,
                    TeamRoomId::Lobby => pl.is_active(),
                    _ => false,
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    for pl in &pipelines_to_show {
        render_pipeline_progress_strip(ui, pl, elapsed);
        ui.add_space(6.0);
    }

    // 4. 群聊消息气泡流（预留底部 IM 工具栏输入区 ~128px 高度）
    let composer_reserve = 128.0_f32;
    let feed_h = (ui.available_height() - composer_reserve)
        .max(140.0)
        .min((avail_h - 150.0).max(140.0));

    let mut deferred_bubble_act = CodexBubbleAction::default();
    let mut deferred_open_room: Option<TeamRoomId> = None;

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_0,
            if tp.is_light { 165 } else { 135 },
        ))
        .stroke(Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 120)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .id_salt(("team_warroom_feed_scroll", &room_key))
                .max_height(feed_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    render_room_message_feed(
                        ui,
                        api,
                        state,
                        swarm_v2,
                        &room,
                        elapsed,
                        &mut deferred_bubble_act,
                        &mut deferred_open_room,
                    );
                });
        });

    // 应用气泡交互（@ 某成员 / 打开 Diff 抽屉 / 打开日志抽屉 / 跳转子群）
    if let Some(aid) = deferred_bubble_act.mention_agent_id {
        let display_nm = find_codex_agent_anywhere(state, &aid)
            .map(|ag| ag.display_name().to_string())
            .unwrap_or_else(|| aid.clone());
        state.team_steer_target = Some(display_nm);
        state.codex_deck.selected_agent_id = Some(aid.clone());
        state.codex_deck.swarm_steer_codex_id = Some(aid);
    }
    if let Some(aid) = deferred_bubble_act.open_diff_agent_id {
        state.codex_deck.open_diff_for_agent(aid, api);
        if compact_drawer_toggle {
            state.team_compact_pane = 2;
        }
    }
    if let Some(aid) = deferred_bubble_act.inspect_logs_agent_id {
        state.codex_deck.selected_agent_id = Some(aid);
        state.codex_deck.right_drawer_open = true;
        state.codex_deck.right_drawer_tab = CodexDrawerTab::LogsTimeline;
        if compact_drawer_toggle {
            state.team_compact_pane = 2;
        }
    }
    if let Some(next_room) = deferred_open_room {
        match &next_room {
            TeamRoomId::Swarm(id) => {
                state.team_selected = Some(("swarm".to_string(), id.clone()));
                state.team_steer_target = None;
                state.codex_deck.swarm_steer_codex_id = None;
                swarm_v2.selected_channel = None;
                swarm_v2.sync_swarm_v2_data(api, id, true);
                api.fetch_team_detail("swarm".to_string(), id.clone());
            }
            TeamRoomId::Committee(id) => {
                state.team_selected = Some(("committee".to_string(), id.clone()));
                state.team_steer_target = None;
                state.codex_deck.swarm_steer_codex_id = None;
                api.fetch_team_detail("committee".to_string(), id.clone());
            }
            _ => {}
        }
        state.team_active_room = next_room;
    }

    ui.add_space(7.0);

    // 5. 微信 / 钉钉风格底部 IM 工具栏输入区
    render_bottom_composer(ui, api, state, swarm_v2, &room, elapsed);
}

fn render_swarm_v2_template_launcher(
    ui: &mut Ui,
    api: &ApiHub,
    swarm_v2: &mut SwarmV2PanelStore,
    elapsed: f32,
) {
    let tp = active_palette();
    let templates = swarm_v2.effective_templates();
    block_card(ui, &tp, Some(tp.accent_highlight), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "Swarm v2 红队编排模板",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if micro_pill_button(ui, "收起", tp.text_secondary, false).clicked() {
                    swarm_v2.show_template_launcher = false;
                }
            });
        });
        ui.add_space(5.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
            for tpl in &templates {
                let selected = swarm_v2.selected_template_id == tpl.id;
                let short_lbl = match tpl.id.as_str() {
                    "author-verifier" => "红队守门 (author-verifier)",
                    "parallel-feature" => "多路切片 (parallel-feature)",
                    "research-review" => "只读调研 (research-review)",
                    _ => tpl.id.as_str(),
                };
                if interactive_chip(ui, &tp, short_lbl, selected, tp.accent_highlight).clicked() {
                    swarm_v2.selected_template_id = tpl.id.clone();
                }
            }
        });

        if let Some(cur) = templates
            .iter()
            .find(|t| t.id == swarm_v2.selected_template_id)
            .or_else(|| templates.first())
        {
            ui.add_space(4.0);
            ui.label(
                RichText::new(&cur.description)
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                if cur.protocol.enforce_file_ownership {
                    semantic_badge(ui, &tp, "文件独占域", tp.accent_primary);
                }
                if cur.protocol.verifier_read_only {
                    semantic_badge(ui, &tp, "只读 Verifier 守门", tp.seal_red);
                }
                if cur.protocol.stall_watchdog {
                    semantic_badge(ui, &tp, "破僵看门狗", tp.semantic_warn);
                }
                for r in &cur.roles {
                    let tag = if r.read_only {
                        format!("{} (只读/#{})", r.role, r.channel)
                    } else {
                        format!("{} ({}/#{})", r.role, r.workspace_mode, r.channel)
                    };
                    semantic_badge(ui, &tp, &tag, tp.accent_secondary);
                }
            });
        }

        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let title_w = (ui.available_width() * 0.34).clamp(120.0, 220.0);
            ui.add_sized(
                vec2(title_w, 26.0),
                TextEdit::singleline(&mut swarm_v2.new_swarm_title)
                    .hint_text("蜂群标题（如 4.5 红队攻坚）"),
            );
            let goal_w = (ui.available_width() - 122.0).max(120.0);
            ui.add_sized(
                vec2(goal_w, 26.0),
                TextEdit::singleline(&mut swarm_v2.new_swarm_goal)
                    .hint_text("作战目标一句话（写入 plan.json goal.line）"),
            );
            let can_create = !swarm_v2.new_swarm_title.trim().is_empty()
                || !swarm_v2.new_swarm_goal.trim().is_empty();
            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                "按模板创建",
                tp.accent_highlight,
                can_create,
                elapsed,
            )
            .clicked()
                && can_create
            {
                api.create_swarm_from_template(
                    swarm_v2.new_swarm_title.clone(),
                    swarm_v2.new_swarm_goal.clone(),
                    swarm_v2.selected_template_id.clone(),
                );
            }
        });
    });
}

fn thread_status_accent(status: &str) -> Color32 {
    let tp = active_palette();
    match status.trim().to_ascii_lowercase().as_str() {
        "done" | "completed" => tp.semantic_ok,
        "blocked" | "cancelled" => tp.semantic_err,
        "review" => tp.accent_highlight,
        "active" | "in_progress" => tp.accent_primary,
        _ => tp.text_muted,
    }
}

fn thread_status_label_zh(status: &str) -> &'static str {
    match status.trim().to_ascii_lowercase().as_str() {
        "done" | "completed" => "已完成",
        "blocked" => "阻塞",
        "review" => "待复核",
        "active" | "in_progress" => "推进中",
        "cancelled" => "已取消",
        _ => "待开始",
    }
}

fn render_swarm_v2_plan_card(
    ui: &mut Ui,
    api: &ApiHub,
    swarm_v2: &mut SwarmV2PanelStore,
    swarm_id: &str,
    detail: Option<&TeamInstanceDetailResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    let plan_opt = swarm_v2.effective_plan(swarm_id, detail);
    let tpl_label = detail.and_then(|d| d.template.as_deref());

    block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
            let title_text = plan_opt
                .as_ref()
                .map(|p| p.goal.title.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("Swarm v2 作战总览 (plan.json)");
            ui.label(bold_text(
                truncate_chars(title_text, 42),
                type_scale::CAPTION,
                tp.text_primary,
            ));
            if let Some(plan) = &plan_opt {
                ui.label(mono_meta(
                    format!("rev {}", plan.revision),
                    type_scale::CAPTION,
                    tp.text_muted,
                ));
            }
            if let Some(tpl) = tpl_label.filter(|s| !s.trim().is_empty()) {
                semantic_badge(ui, &tp, tpl, tp.accent_highlight);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if micro_pill_button(ui, "破僵巡检", tp.semantic_warn, false)
                    .on_hover_text("立即触发 Swarm v2 看门狗巡检 (/stall-check)")
                    .clicked()
                {
                    api.check_swarm_stall(swarm_id.to_string(), true, None);
                }
                if micro_pill_button(ui, "全员敲门", tp.accent_primary, false)
                    .on_hover_text("定向敲门唤醒当前群内全部休眠成员 (/knock)")
                    .clicked()
                {
                    api.knock_swarm_members(
                        swarm_id.to_string(),
                        Vec::new(),
                        true,
                        "请同步当前进展并汇报最新产物".to_string(),
                        swarm_v2.selected_channel.clone(),
                    );
                }
                if micro_pill_button(
                    ui,
                    if swarm_v2.show_plan_editor {
                        "取消编辑"
                    } else {
                        "编辑目标"
                    },
                    tp.text_secondary,
                    swarm_v2.show_plan_editor,
                )
                .clicked()
                {
                    swarm_v2.show_plan_editor = !swarm_v2.show_plan_editor;
                    if swarm_v2.show_plan_editor {
                        if let Some(ref p) = plan_opt {
                            swarm_v2.edit_goal_title = p.goal.title.clone();
                            swarm_v2.edit_goal_line = p.goal.line.clone();
                        }
                    }
                }
            });
        });

        if let Some(line) = plan_opt
            .as_ref()
            .map(|p| p.goal.line.trim())
            .filter(|s| !s.is_empty())
        {
            ui.add_space(2.0);
            ui.label(
                RichText::new(truncate_chars(line, 120))
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
        }

        if swarm_v2.show_plan_editor {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let w1 = (ui.available_width() * 0.32).clamp(110.0, 200.0);
                ui.add_sized(
                    vec2(w1, 24.0),
                    TextEdit::singleline(&mut swarm_v2.edit_goal_title).hint_text("目标标题"),
                );
                let w2 = (ui.available_width() - 78.0).max(120.0);
                ui.add_sized(
                    vec2(w2, 24.0),
                    TextEdit::singleline(&mut swarm_v2.edit_goal_line).hint_text("目标摘要"),
                );
                if action_pill_button(ui, None, "保存", tp.semantic_ok, true, elapsed).clicked() {
                    api.update_swarm_plan(
                        swarm_id.to_string(),
                        json!({
                            "goal": {
                                "title": swarm_v2.edit_goal_title.trim(),
                                "line": swarm_v2.edit_goal_line.trim(),
                            }
                        }),
                    );
                }
            });
        }

        if let Some(plan) = &plan_opt {
            if !plan.threads.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                    for th in &plan.threads {
                        let (done, total) = th.progress_counts();
                        let col = thread_status_accent(&th.status);
                        let ch_suffix = th
                            .channel
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .map(|c| format!(" #{c}"))
                            .unwrap_or_default();
                        let progress = if total > 0 {
                            format!(" {done}/{total}")
                        } else {
                            String::new()
                        };
                        let badge_txt = format!(
                            "{} · {}{}{}",
                            truncate_chars(&th.title, 18),
                            thread_status_label_zh(&th.status),
                            progress,
                            ch_suffix
                        );
                        semantic_badge(ui, &tp, &badge_txt, col);
                    }
                });
            }
            if !plan.tasks.is_empty() {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                    for (member, summary) in plan.tasks.iter().take(4) {
                        ui.label(mono_meta(
                            format!("@{member}: {}", truncate_chars(summary, 28)),
                            type_scale::CAPTION,
                            tp.text_muted,
                        ));
                    }
                });
            }
        }
    });
}

fn render_swarm_v2_channel_bar(
    ui: &mut Ui,
    api: &ApiHub,
    swarm_v2: &mut SwarmV2PanelStore,
    swarm_id: &str,
    detail: Option<&TeamInstanceDetailResponse>,
) {
    let tp = active_palette();
    let channels = swarm_v2.effective_channels(swarm_id, detail);
    let latest_seq = swarm_v2
        .board_latest_seq
        .get(swarm_id)
        .copied()
        .unwrap_or(0);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
        if interactive_chip(
            ui,
            &tp,
            "全部频道",
            swarm_v2.selected_channel.is_none(),
            tp.accent_primary,
        )
        .clicked()
        {
            swarm_v2.selected_channel = None;
        }
        for ch in &channels {
            let cname = ch.effective_name();
            let selected = swarm_v2
                .selected_channel
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(cname));
            let label = if ch.count > 0 {
                format!("#{cname} ({})", ch.count)
            } else {
                format!("#{cname}")
            };
            if interactive_chip(ui, &tp, &label, selected, tp.accent_secondary).clicked() {
                swarm_v2.selected_channel = Some(cname.to_string());
                api.fetch_swarm_board(
                    swarm_id.to_string(),
                    0,
                    None,
                    Some(cname.to_string()),
                    None,
                    100,
                );
            }
        }

        let pull_lbl = format!("增量拉取 (#{latest_seq}+)");
        if micro_pill_button(ui, &pull_lbl, tp.semantic_info, false).clicked() {
            api.fetch_swarm_board(
                swarm_id.to_string(),
                latest_seq,
                None,
                None,
                None,
                80,
            );
        }

        if micro_pill_button(
            ui,
            if swarm_v2.show_new_channel_input {
                "收起"
            } else {
                "+ 频道"
            },
            tp.text_secondary,
            swarm_v2.show_new_channel_input,
        )
        .clicked()
        {
            swarm_v2.show_new_channel_input = !swarm_v2.show_new_channel_input;
        }
    });

    if swarm_v2.show_new_channel_input {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.add_sized(
                vec2(160.0, 24.0),
                TextEdit::singleline(&mut swarm_v2.new_channel_name)
                    .hint_text("新频道名（如 dev / qa）"),
            );
            let clean = swarm_v2
                .new_channel_name
                .trim()
                .trim_start_matches('#')
                .to_string();
            if micro_pill_button(ui, "创建频道", tp.semantic_ok, !clean.is_empty()).clicked()
                && !clean.is_empty()
            {
                api.manage_swarm_channel(
                    swarm_id.to_string(),
                    json!({
                        "action": "create",
                        "name": clean,
                        "channel": clean,
                    }),
                );
            }
        });
    }
}

fn find_codex_agent_anywhere<'a>(state: &'a PanelsState, id: &str) -> Option<&'a CodexAgentDto> {
    state.codex_deck.find_agent(id).or_else(|| {
        state
            .team_detail
            .as_ref()
            .and_then(|d| d.linked_codex_agents.iter().find(|a| a.id == id))
    })
}

fn render_chat_header(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    swarm_v2: &mut SwarmV2PanelStore,
    room: &TeamRoomId,
    elapsed: f32,
    compact_drawer_toggle: bool,
) {
    let tp = active_palette();
    let room_codex_members = collect_room_codex_agents(state, room);
    let room_team_workers = collect_room_team_workers(state, room);
    let cli_count = room_codex_members.len();
    let soul_count = room_team_workers.len();

    let (avatar_lbl, title, subtitle, accent, online) = match room {
        TeamRoomId::Lobby => (
            "厅",
            "全员作战群聊大厅".to_string(),
            format!("CLI {cli_count} 席 · 协作群 {} 个", state.team_instances.len()),
            tp.accent_primary,
            room_codex_members.iter().any(CodexAgentDto::is_running),
        ),
        TeamRoomId::CodexCouncil(cid) => (
            "CLI",
            format!("红蓝对抗议会 · {}", truncate_chars(cid, 16)),
            format!("红蓝双席对抗 · {cli_count} 人参会"),
            tp.seal_red,
            room_codex_members.iter().any(CodexAgentDto::is_running),
        ),
        TeamRoomId::CodexPipeline(pid) => {
            let goal = state
                .codex_deck
                .overview
                .as_ref()
                .and_then(|o| {
                    o.effective_pipelines()
                        .iter()
                        .find(|p| p.id == *pid)
                        .map(|p| {
                            if p.goal.trim().is_empty() {
                                p.preset.clone()
                            } else {
                                p.goal.clone()
                            }
                        })
                })
                .unwrap_or_else(|| pid.clone());
            (
                "CLI",
                truncate_chars(&goal, 24),
                format!("串联自动接力 · {cli_count} 人参会"),
                tp.semantic_ok,
                room_codex_members.iter().any(CodexAgentDto::is_running),
            )
        }
        TeamRoomId::CodexAgent(aid) => {
            let (nm, col, sub, run) = find_codex_agent_anywhere(state, aid)
                .map(|a| {
                    (
                        a.display_name().to_string(),
                        provider_accent(&a.provider),
                        format!(
                            "CLI 专席 · {} · {}",
                            role_label_zh(&a.role_preset),
                            provider_label_zh(&a.provider)
                        ),
                        a.is_running(),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        aid.clone(),
                        tp.accent_primary,
                        "Codex CLI 专家专席".to_string(),
                        false,
                    )
                });
            ("CLI", truncate_chars(&nm, 22), sub, col, run)
        }
        TeamRoomId::Swarm(sid) => {
            let inst = state
                .team_instances
                .iter()
                .find(|i| i.kind.eq_ignore_ascii_case("swarm") && i.id == *sid);
            let t = inst
                .map(|i| {
                    if i.title.trim().is_empty() {
                        i.id.clone()
                    } else {
                        i.title.clone()
                    }
                })
                .or_else(|| {
                    state
                        .team_detail
                        .as_ref()
                        .filter(|d| d.id == *sid && !d.title.trim().is_empty())
                        .map(|d| d.title.clone())
                })
                .unwrap_or_else(|| sid.clone());
            let eff_cli = cli_count.max(inst.map(|i| i.linked_codex_count as usize).unwrap_or(0));
            let eff_soul = soul_count.max(inst.map(|i| i.members_count).unwrap_or(0));
            let is_dual = eff_cli > 0;
            let sub = if is_dual {
                format!("联合作战群 · CLI {eff_cli} 人 + Soul 本体 {eff_soul} 人")
            } else {
                format!("Soul 协作群 · Soul 本体 {eff_soul} 人")
            };
            let swarm_terminal = inst.is_some_and(|i| {
                matches!(
                    i.status.trim().to_ascii_lowercase().as_str(),
                    "killed" | "aborted" | "done" | "completed" | "closed" | "failed" | "error"
                )
            });
            let run = !swarm_terminal
                && (inst.is_some_and(|i| swarm_is_active(&i.status, i.working_count))
                    || room_codex_members.iter().any(CodexAgentDto::is_active)
                    || room_team_workers
                        .iter()
                        .any(|w| !w.killed && w.status.eq_ignore_ascii_case("working")));
            (
                if is_dual { "双" } else { "魂" },
                truncate_chars(&t, 24),
                sub,
                if is_dual {
                    tp.semantic_ok
                } else {
                    tp.accent_secondary
                },
                run,
            )
        }
        TeamRoomId::Committee(cid) => {
            let t = state
                .team_instances
                .iter()
                .find(|i| i.kind.eq_ignore_ascii_case("committee") && i.id == *cid)
                .map(|i| {
                    if i.title.trim().is_empty() {
                        i.id.clone()
                    } else {
                        i.title.clone()
                    }
                })
                .unwrap_or_else(|| cid.clone());
            (
                "议",
                truncate_chars(&t, 24),
                format!("委员会审议群 · {soul_count} 席"),
                tp.seal_red,
                true,
            )
        }
    };

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 246 } else { 226 },
        ))
        .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 150)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            // 第一行：30×30 群头像 + 群名/成员构成副标 + 右侧快捷操作（+ 拉 CLI / + 拉 Soul / 群信息）
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let dot = if online { Some(tp.semantic_ok) } else { None };
                paint_im_avatar_badge(ui, 30.0, avatar_lbl, accent, dot, false, elapsed);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(bold_text(&title, type_scale::BODY - 0.5, tp.text_primary));
                    ui.label(mono_meta(&subtitle, type_scale::CAPTION, tp.text_muted));
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;

                    // 右栏「群信息」抽屉开关
                    let drawer_active = if compact_drawer_toggle {
                        state.team_compact_pane == 2
                    } else {
                        state.codex_deck.right_drawer_open
                    };
                    if micro_pill_button(ui, "群信息", tp.accent_primary, drawer_active).clicked() {
                        if compact_drawer_toggle {
                            state.codex_deck.right_drawer_open = true;
                            state.team_compact_pane =
                                if state.team_compact_pane == 2 { 0 } else { 2 };
                        } else {
                            state.codex_deck.right_drawer_open =
                                !state.codex_deck.right_drawer_open;
                        }
                    }

                    // 快捷拉人：+ 拉 Soul / + 拉 CLI（Swarm 群自动绑定当前 swarmId）
                    let bind_swarm = match room {
                        TeamRoomId::Swarm(sid) => Some(sid.clone()),
                        _ => None,
                    };
                    let soul_open = state.codex_deck.workshop_mode
                        == Some(CodexWorkshopMode::Spawn)
                        && state.codex_deck.is_soul_spawn_engine()
                        && state.codex_deck.spawn_target_swarm_id == bind_swarm;
                    if micro_pill_button(ui, "+ 拉 Soul", tp.accent_secondary, soul_open).clicked()
                    {
                        if soul_open {
                            state.codex_deck.workshop_mode = None;
                        } else {
                            state.codex_deck.open_soul_spawn_workshop(bind_swarm.clone());
                        }
                    }

                    let cli_open = state.codex_deck.workshop_mode
                        == Some(CodexWorkshopMode::Spawn)
                        && !state.codex_deck.is_dual_spawn_engine()
                        && !state.codex_deck.is_soul_spawn_engine()
                        && state.codex_deck.spawn_target_swarm_id == bind_swarm;
                    if micro_pill_button(ui, "+ 拉 CLI", tp.accent_primary, cli_open).clicked() {
                        if cli_open {
                            state.codex_deck.workshop_mode = None;
                        } else {
                            state.codex_deck.open_codex_spawn_workshop(bind_swarm);
                        }
                    }

                    if micro_pill_button(ui, "刷新", tp.text_secondary, false).clicked() {
                        api.fetch_team_overview();
                        api.fetch_team_instances(
                            state.team_filter.as_param().map(str::to_string),
                        );
                        api.fetch_codex_overview();
                        if let TeamRoomId::Swarm(sid) = room {
                            swarm_v2.sync_swarm_v2_data(api, sid, true);
                            api.fetch_team_detail("swarm".to_string(), sid.clone());
                        } else if let Some((k, id)) = state.team_selected.clone() {
                            api.fetch_team_detail(k, id);
                        }
                    }
                });
            });

            // 第二行：轻量工具快捷条（单兵切池 / 导出战报 / 清理已结束 / 14态 DAG / 安全终止）
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 3.0);

                if micro_pill_button(ui, "导出战报", tp.accent_highlight, false).clicked() {
                    api.fetch_codex_report();
                }
                if micro_pill_button(ui, "清理已结束", tp.text_secondary, false).clicked() {
                    api.clear_codex_agents();
                }
                if micro_pill_button(ui, "14态 DAG 详图", tp.seal_red, false).clicked() {
                    state.pending_open_tab = Some("committee".to_string());
                }

                // 单兵 Codex 频道内快捷切池/停止
                if let TeamRoomId::CodexAgent(aid) = room {
                    if let Some(ag) = find_codex_agent_anywhere(state, aid).cloned() {
                        ui.add_space(4.0);
                        if micro_pill_button(ui, "切官方", tp.semantic_ok, false).clicked() {
                            api.switch_codex_agent_provider(ag.id.clone(), "official".to_string());
                        }
                        if micro_pill_button(ui, "切SSLL", tp.semantic_warn, false).clicked() {
                            api.switch_codex_agent_provider(ag.id.clone(), "ssll".to_string());
                        }
                        if micro_pill_button(ui, "切DS", tp.accent_secondary, false).clicked() {
                            api.switch_codex_agent_provider(ag.id.clone(), "deepseek".to_string());
                        }
                        if ag.is_running()
                            && micro_pill_button(ui, "停止", tp.semantic_err, true).clicked()
                        {
                            api.stop_codex_agent(ag.id.clone());
                        }
                    }
                }

                // Swarm / Committee 频道内二次确认安全终止（定向 @CLI 时绝不把 CLI 名误传给 Swarm kill，改为终止整群）
                if let TeamRoomId::Swarm(id) | TeamRoomId::Committee(id) = room {
                    let kind = if matches!(room, TeamRoomId::Committee(_)) {
                        "committee"
                    } else {
                        "swarm"
                    };
                    let targeting_cli = state.codex_deck.swarm_steer_codex_id.is_some();
                    let effective_soul_target = if targeting_cli {
                        None
                    } else {
                        state.team_steer_target.clone()
                    };
                    let confirm_key = format!(
                        "{kind}:{id}:{}",
                        effective_soul_target.as_deref().unwrap_or("ALL")
                    );
                    let confirming =
                        state.team_kill_confirm.as_deref() == Some(confirm_key.as_str());
                    let kill_lbl = if effective_soul_target.is_some() {
                        "终止成员"
                    } else {
                        "终止整群"
                    };
                    let confirm_lbl = if effective_soul_target.is_some() {
                        "确认终止成员"
                    } else {
                        "确认终止整群"
                    };
                    if confirming {
                        if micro_pill_button(ui, confirm_lbl, tp.semantic_err, true).clicked() {
                            let all = effective_soul_target.is_none();
                            api.kill_team_instance(
                                kind.to_string(),
                                id.clone(),
                                effective_soul_target,
                                all,
                            );
                            state.team_kill_confirm = None;
                        }
                        if micro_pill_button(ui, "取消", tp.text_secondary, false).clicked() {
                            state.team_kill_confirm = None;
                        }
                    } else if micro_pill_button(ui, kill_lbl, tp.semantic_err, false).clicked() {
                        state.team_kill_confirm = Some(confirm_key);
                    }
                }
            });
        });
}

fn collect_room_codex_agents(state: &PanelsState, room: &TeamRoomId) -> Vec<CodexAgentDto> {
    let all = state.codex_deck.agents();
    match room {
        TeamRoomId::Lobby => all.to_vec(),
        TeamRoomId::CodexCouncil(cid) => all
            .iter()
            .filter(|a| a.council_id.as_deref() == Some(cid.as_str()))
            .cloned()
            .collect(),
        TeamRoomId::CodexPipeline(pid) => all
            .iter()
            .filter(|a| a.pipeline_id.as_deref() == Some(pid.as_str()))
            .cloned()
            .collect(),
        TeamRoomId::CodexAgent(aid) => all.iter().filter(|a| a.id == *aid).cloned().collect(),
        TeamRoomId::Swarm(sid) => {
            if let Some(ref detail) = state.team_detail {
                if detail.kind.eq_ignore_ascii_case("swarm")
                    && detail.id == *sid
                    && !detail.linked_codex_agents.is_empty()
                {
                    return detail.linked_codex_agents.clone();
                }
            }
            Vec::new()
        }
        TeamRoomId::Committee(_) => Vec::new(),
    }
}

fn collect_room_team_workers(state: &PanelsState, room: &TeamRoomId) -> Vec<TeamWorkerInfo> {
    let (want_kind, want_id) = match room {
        TeamRoomId::Swarm(id) => ("swarm", id.as_str()),
        TeamRoomId::Committee(id) => ("committee", id.as_str()),
        _ => return Vec::new(),
    };
    if let Some(ref d) = state.team_detail {
        if d.kind.eq_ignore_ascii_case(want_kind) && d.id == want_id && !d.workers.is_empty() {
            return d.workers.clone();
        }
    }
    state
        .team_instances
        .iter()
        .find(|i| i.kind.eq_ignore_ascii_case(want_kind) && i.id == want_id)
        .map(|i| i.workers.clone())
        .unwrap_or_default()
}

fn merge_bubble_action(dst: &mut CodexBubbleAction, src: CodexBubbleAction) {
    if src.mention_agent_id.is_some() {
        dst.mention_agent_id = src.mention_agent_id;
    }
    if src.open_diff_agent_id.is_some() {
        dst.open_diff_agent_id = src.open_diff_agent_id;
    }
    if src.inspect_logs_agent_id.is_some() {
        dst.inspect_logs_agent_id = src.inspect_logs_agent_id;
    }
}

fn render_room_message_feed(
    ui: &mut Ui,
    api: &ApiHub,
    state: &PanelsState,
    swarm_v2: &SwarmV2PanelStore,
    room: &TeamRoomId,
    elapsed: f32,
    bubble_act: &mut CodexBubbleAction,
    open_room: &mut Option<TeamRoomId>,
) {
    let tp = active_palette();
    let room_key = room.key();
    let mut rendered_any = false;

    // A. 大厅告警横幅 & DAG 波次摘要条
    if *room == TeamRoomId::Lobby {
        if let Some(ref ov) = state.team_overview {
            if !ov.open_attentions.is_empty() {
                rendered_any = true;
                block_card(ui, &tp, Some(tp.semantic_warn), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(bold_text(
                            format!("待拍板 / Attention 告警 ({})", ov.open_attentions.len()),
                            type_scale::CAPTION,
                            tp.semantic_warn,
                        ));
                        for att in ov.open_attentions.iter().take(4) {
                            let actor = att
                                .agent
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(att.instance_id.as_str());
                            let txt = format!("[{actor}] {}", truncate_chars(&att.summary, 36));
                            semantic_badge(ui, &tp, &txt, tp.semantic_warn);
                        }
                    });
                });
                ui.add_space(6.0);
            }
            if !ov.active_dag_waves.is_empty() {
                rendered_any = true;
                block_card(ui, &tp, Some(tp.accent_secondary), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(bold_text(
                            "DAG 活跃波次:",
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        for wave in &ov.active_dag_waves {
                            let col = if wave.blocked > 0 {
                                tp.semantic_err
                            } else if wave.running > 0 {
                                tp.semantic_warn
                            } else {
                                tp.semantic_ok
                            };
                            let lbl = format!(
                                "{} · 已验 {}/{} (运行 {})",
                                if wave.title.is_empty() {
                                    wave.committee_id.as_str()
                                } else {
                                    wave.title.as_str()
                                },
                                wave.verified,
                                wave.total,
                                wave.running
                            );
                            semantic_badge(ui, &tp, &lbl, col);
                        }
                    });
                });
                ui.add_space(6.0);
            }
        }
    }

    // B. 流水线阶段交接卡片（处于串联流水线频道时）
    if let TeamRoomId::CodexPipeline(pid) = room {
        if let Some(pl) = state
            .codex_deck
            .overview
            .as_ref()
            .and_then(|o| o.effective_pipelines().iter().find(|p| p.id == *pid))
        {
            for (idx, st) in pl.stages.iter().enumerate() {
                if let Some(ref summary) = st.summary.as_deref().filter(|s| !s.trim().is_empty()) {
                    rendered_any = true;
                    let sc = codex_status_accent(&st.status);
                    render_semantic_accent_card(ui, sc, false, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            semantic_badge(
                                ui,
                                &tp,
                                &format!("阶段 {} 交接产物", idx + 1),
                                sc,
                            );
                            ui.label(bold_text(
                                if st.name.trim().is_empty() {
                                    role_label_zh(&st.role_preset)
                                } else {
                                    st.name.as_str()
                                },
                                type_scale::CAPTION,
                                tp.text_primary,
                            ));
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(truncate_chars(summary, 320))
                                .size(type_scale::CAPTION)
                                .color(tp.text_secondary),
                        );
                    });
                    ui.add_space(6.0);
                }
            }
        }
    }

    // C. Codex 专家群聊对话流（大厅 / 红蓝议会 / 串联流水线 / 单兵专席；Swarm 联合作战群在下方 E 区同流融合渲染）
    let codex_list = collect_room_codex_agents(state, room);
    if !matches!(room, TeamRoomId::Swarm(_)) {
        for ag in &codex_list {
            rendered_any = true;
            let hi = state.codex_deck.selected_agent_id.as_deref() == Some(ag.id.as_str());
            let act = render_codex_agent_conversation(ui, api, ag, hi, elapsed);
            merge_bubble_action(bubble_act, act);
            ui.add_space(7.0);
        }
    }

    // D. 大厅中聚合展示 Swarm / Committee 动态气泡（一键进群）
    if *room == TeamRoomId::Lobby {
        for it in state
            .team_instances
            .iter()
            .filter(|i| !i.kind.eq_ignore_ascii_case("codex"))
        {
            rendered_any = true;
            let accent = kind_accent(&it.kind);
            let is_comm = it.kind.eq_ignore_ascii_case("committee");
            render_semantic_accent_card(ui, accent, false, |ui| {
                ui.horizontal_wrapped(|ui| {
                    semantic_badge(ui, &tp, if is_comm { "Committee" } else { "Swarm" }, accent);
                    ui.label(bold_text(
                        if it.title.trim().is_empty() {
                            it.id.as_str()
                        } else {
                            it.title.as_str()
                        },
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        status_beacon(
                            ui,
                            status_label_zh(&it.status),
                            status_accent(&it.status),
                            matches!(
                                it.status.to_ascii_lowercase().as_str(),
                                "running" | "working" | "active" | "executing"
                            ),
                            elapsed,
                        );
                    });
                });
                ui.add_space(4.0);
                ui.label(mono_meta(
                    format!(
                        "分身 {}/{} · 更新 {}",
                        it.working_count,
                        it.members_count.max(it.workers.len()),
                        short_iso_time(it.updated_at.as_deref().unwrap_or(""))
                    ),
                    type_scale::CAPTION,
                    tp.text_muted,
                ));
                if let Some(first_summary) = it
                    .workers
                    .iter()
                    .find_map(|w| w.last_output_summary.as_deref().filter(|s| !s.trim().is_empty()))
                {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(truncate_chars(first_summary, 200))
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                }
                ui.add_space(5.0);
                if micro_pill_button(ui, "进入此群聊", accent, false).clicked() {
                    *open_room = Some(if is_comm {
                        TeamRoomId::Committee(it.id.clone())
                    } else {
                        TeamRoomId::Swarm(it.id.clone())
                    });
                }
            });
            ui.add_space(7.0);
        }
    }

    // E. Swarm 联合作战群 / Committee 频道：同屏融合系统事件胶囊 + Swarm v2 #seq 多频道留言板 + 关联 CLI 专家多轮对话流
    if let TeamRoomId::Swarm(ref id) = room {
        let detail_opt = state
            .team_detail
            .as_ref()
            .filter(|d| d.kind.eq_ignore_ascii_case("swarm") && d.id == *id);
        let entries = swarm_v2.filtered_board_entries(id, detail_opt);
        if !entries.is_empty() {
            for entry in entries.iter().rev().take(60).rev() {
                rendered_any = true;
                render_team_log_bubble(ui, entry, elapsed);
                ui.add_space(6.0);
            }
        } else if detail_opt.is_none() {
            ui.label(
                RichText::new("正在同步群聊消息板与成员动态...")
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
            );
            rendered_any = true;
        }
        if let Some(detail) = detail_opt {
            if !detail.linked_codex_agents.is_empty() {
                for ag in &detail.linked_codex_agents {
                    rendered_any = true;
                    let hi = state.codex_deck.selected_agent_id.as_deref()
                        == Some(ag.id.as_str());
                    let act = render_codex_agent_conversation(ui, api, ag, hi, elapsed);
                    merge_bubble_action(bubble_act, act);
                    ui.add_space(7.0);
                }
            }
        }
    } else if let TeamRoomId::Committee(ref id) = room {
        if let Some(ref detail) = state.team_detail {
            if detail.kind.eq_ignore_ascii_case("committee") && detail.id == *id {
                let entries: Vec<&TeamLogEntry> = if !detail.recent_logs.is_empty() {
                    detail.recent_logs.iter().collect()
                } else {
                    detail.board.iter().collect()
                };
                for entry in entries.iter().rev().take(48).rev() {
                    rendered_any = true;
                    render_team_log_bubble(ui, entry, elapsed);
                    ui.add_space(6.0);
                }
            } else {
                ui.label(
                    RichText::new("正在同步群聊消息板与成员动态...")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
                rendered_any = true;
            }
        }
    }

    // F. 本机用户即时发出的追问 / 纠偏气泡（右对齐；同时按后端 agent.messages 与 Swarm board/recent_logs 双重去重）
    let active_detail_opt = match room {
        TeamRoomId::Swarm(id) => state
            .team_detail
            .as_ref()
            .filter(|d| d.kind.eq_ignore_ascii_case("swarm") && d.id == *id),
        TeamRoomId::Committee(id) => state
            .team_detail
            .as_ref()
            .filter(|d| d.kind.eq_ignore_ascii_case("committee") && d.id == *id),
        _ => None,
    };
    for msg in state
        .codex_deck
        .local_user_messages
        .iter()
        .filter(|m| m.room_key == room_key || (*room == TeamRoomId::Lobby && m.room_key == "lobby"))
        .filter(|m| !is_local_msg_covered_by_agents(m, &codex_list))
        .filter(|m| {
            active_detail_opt.is_none_or(|d| {
                !is_local_msg_covered_by_team_logs(m, &d.recent_logs)
                    && !is_local_msg_covered_by_team_logs(m, &d.board)
            })
        })
    {
        rendered_any = true;
        render_user_chat_bubble(ui, msg);
        ui.add_space(6.0);
    }

    if !rendered_any {
        render_empty_glass_notice(
            ui,
            IconKind::FederationMesh,
            "协作群聊室已就绪 · 点击左上「+ 发起群聊」一键并发拉起 CLI + Soul 两批专家，或在下方输入任务直接开干。",
            tp.accent_primary,
            elapsed,
        );
    }
}

/// 微信 / 钉钉风格群聊日志渲染：
/// - `kind == "system"`：居中浅色系统事件胶囊（如 `--- 已拉起 CLI 侧 1 名 + Soul 本体侧 1 名专家加入群聊 ---`）；
/// - 普通发言：左侧 28×28 圆角头像 + 昵称 + `Soul 本体` 徽章 + 时间戳 + 76% 限宽柔和气泡框。
fn render_team_log_bubble(ui: &mut Ui, entry: &TeamLogEntry, elapsed: f32) {
    let tp = active_palette();
    let kind_low = entry.kind.to_ascii_lowercase();
    let ts_str = entry.at.as_deref().or(entry.time.as_deref()).unwrap_or("");
    let short_ts = short_iso_time(ts_str);

    if kind_low == "system" {
        let sys_text = if short_ts != "-" {
            format!("--- {} ({short_ts}) ---", truncate_chars(entry.text.trim(), 160))
        } else {
            format!("--- {} ---", truncate_chars(entry.text.trim(), 160))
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
                            RichText::new(sys_text)
                                .size(type_scale::CAPTION)
                                .color(tp.text_muted),
                        );
                    });
            });
        });
        return;
    }

    let accent = if kind_low.contains("error") || kind_low.contains("fail") {
        tp.semantic_err
    } else if kind_low.contains("warn") || kind_low.contains("attention") {
        tp.semantic_warn
    } else if kind_low.contains("decision") || kind_low.contains("verdict") {
        tp.seal_red
    } else {
        tp.accent_secondary
    };
    let sender = entry
        .agent
        .as_deref()
        .or(entry.worker_name.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(if entry.source.is_empty() {
            "Soul 分身"
        } else {
            entry.source.as_str()
        });
    let sender_low = sender.trim().to_ascii_lowercase();
    if matches!(
        sender_low.as_str(),
        "team-mission-control" | "user" | "lead" | "me"
    ) {
        let user_msg = LocalChatMessage {
            room_key: String::new(),
            target_mention: None,
            text: entry.text.trim().to_string(),
            at_label: if short_ts == "-" {
                String::new()
            } else {
                short_ts
            },
        };
        render_user_chat_bubble(ui, &user_msg);
        return;
    }
    let initial = sender
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "魂".to_string());

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        paint_im_avatar_badge(ui, 28.0, &initial, accent, None, false, elapsed);

        let max_w = (ui.available_width() * 0.76).max(200.0);
        ui.allocate_ui_with_layout(vec2(max_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 2.0);
                if let Some(seq) = entry.seq {
                    ui.label(mono_meta(
                        format!("#{seq}"),
                        type_scale::CAPTION,
                        tp.accent_primary,
                    ));
                }
                ui.label(bold_text(sender, type_scale::CAPTION + 0.5, tp.text_primary));
                semantic_badge(ui, &tp, "Soul 本体", accent);
                if let Some(ch) = entry
                    .channel
                    .as_deref()
                    .map(|s| s.trim().trim_start_matches('#'))
                    .filter(|s| !s.is_empty())
                {
                    semantic_badge(ui, &tp, &format!("#{ch}"), tp.semantic_info);
                }
                for tag in entry.tags.iter().take(3) {
                    let t_col = match tag.to_ascii_lowercase().as_str() {
                        "done" => tp.semantic_ok,
                        "stall" | "blocked" => tp.semantic_err,
                        "review" | "handoff" => tp.accent_highlight,
                        _ => tp.accent_secondary,
                    };
                    semantic_badge(ui, &tp, &format!("[{tag}]"), t_col);
                }
                if !entry.kind.trim().is_empty() && kind_low != "message" && kind_low != "post" {
                    semantic_badge(ui, &tp, &entry.kind, accent);
                }
                if short_ts != "-" {
                    ui.label(mono_meta(short_ts, type_scale::CAPTION, tp.text_muted));
                }
            });
            ui.add_space(3.0);
            Frame::NONE
                .fill(palette::with_alpha(
                    tp.surface_1,
                    if tp.is_light { 248 } else { 226 },
                ))
                .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 145)))
                .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 11 }))
                .inner_margin(Margin::symmetric(11, 8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(entry.text.trim())
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                });
        });
    });
}

/// 微信 / 钉钉风格底部 IM 工具栏输入区（独立 @ 成员快选区 + 快捷指令芯片 + 多行输入区 + 右下主色发送按钮）。
fn render_bottom_composer(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    swarm_v2: &SwarmV2PanelStore,
    room: &TeamRoomId,
    elapsed: f32,
) {
    let tp = active_palette();
    let mut trigger_send = false;
    let mut quick_text: Option<&'static str> = None;

    let room_codex_members = collect_room_codex_agents(state, room);
    let room_team_workers = collect_room_team_workers(state, room);

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 248 } else { 232 },
        ))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            // 上排：清晰独立的 IM 工具条（@全体双引擎 / @CLI 专家 / @Soul 分身 + 快捷指令胶囊）
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);

                let is_all = state.team_steer_target.is_none()
                    && state.codex_deck.swarm_steer_codex_id.is_none();
                let all_lbl = match room {
                    TeamRoomId::Swarm(_) if !room_codex_members.is_empty() => "@全体双引擎",
                    TeamRoomId::Lobby => "@大厅派发",
                    _ => "@全体",
                };
                if micro_pill_button(ui, all_lbl, tp.accent_primary, is_all).clicked() {
                    state.team_steer_target = None;
                    state.codex_deck.swarm_steer_codex_id = None;
                }

                // 群内 CLI 侧专家 @ 快选（点选后直走 targetCodexId）
                for ag in room_codex_members.iter().take(5) {
                    let is_at =
                        state.codex_deck.swarm_steer_codex_id.as_deref() == Some(ag.id.as_str())
                            || (matches!(room, TeamRoomId::CodexAgent(id) if id == &ag.id)
                                && state.team_steer_target.is_some());
                    let lbl = format!("@CLI:{}", truncate_chars(ag.display_name(), 9));
                    if micro_pill_button(ui, &lbl, provider_accent(&ag.provider), is_at).clicked() {
                        if is_at {
                            state.team_steer_target = None;
                            state.codex_deck.swarm_steer_codex_id = None;
                        } else {
                            state.codex_deck.selected_agent_id = Some(ag.id.clone());
                            state.codex_deck.swarm_steer_codex_id = Some(ag.id.clone());
                            state.team_steer_target = Some(ag.display_name().to_string());
                        }
                    }
                }

                // 群内 Soul 本体分身 @ 快选（点选后走 swarm 定向追问）
                for w in room_team_workers.iter().take(5) {
                    let is_at = state.codex_deck.swarm_steer_codex_id.is_none()
                        && state.team_steer_target.as_deref() == Some(w.name.as_str());
                    let lbl = format!("@魂:{}", truncate_chars(&w.name, 9));
                    if micro_pill_button(ui, &lbl, tp.accent_secondary, is_at).clicked() {
                        if is_at {
                            state.team_steer_target = None;
                        } else {
                            state.codex_deck.swarm_steer_codex_id = None;
                            state.team_steer_target = Some(w.name.clone());
                        }
                    }
                }

                ui.add_space(4.0);
                for (lbl, cmd) in [
                    ("继续推进", "请基于当前上下文继续推进剩余步骤，并验证关键改动。"),
                    ("跑测验真", "请执行真实构建与测试验证改动，汇报实测命令与结果。"),
                    ("汇总交卷", "请汇总当前全部改动文件、验证证据与风险点，准备交卷。"),
                ] {
                    if micro_pill_button(ui, lbl, tp.text_secondary, false).clicked() {
                        quick_text = Some(cmd);
                    }
                }
            });

            if let Some(cmd) = quick_text {
                state.team_steer_input = cmd.to_string();
                trigger_send = true;
            }

            ui.add_space(5.0);

            // 下排：多行输入区 + 右下角主色发送按钮
            ui.horizontal(|ui| {
                let send_w = 88.0_f32;
                let input_w = (ui.available_width() - send_w - 8.0).max(160.0);
                let hint = match room {
                    TeamRoomId::Swarm(_) => {
                        if state.codex_deck.swarm_steer_codex_id.is_some() {
                            "定向追问选定 CLI 专家（直连 codex exec resume，Ctrl+Enter 发送）..."
                        } else if state.team_steer_target.is_some() {
                            "定向追问选定 Soul 本体分身（Ctrl+Enter 发送）..."
                        } else if !room_codex_members.is_empty() {
                            "向联合作战群广播消息（CLI + Soul 双引擎同发，Ctrl+Enter 发送）..."
                        } else {
                            "向群聊成员发送消息（Ctrl+Enter 发送）..."
                        }
                    }
                    TeamRoomId::Lobby => {
                        if state.team_steer_target.is_some() {
                            "向选定成员发送中文追问 / 纠偏指令（Ctrl+Enter 发送）..."
                        } else {
                            "直接输入任务，一键派发专家入群开干（Ctrl+Enter 发送）..."
                        }
                    }
                    _ => "输入群聊追问 / Steer 纠偏指令（Ctrl+Enter 发送）...",
                };
                let edit_resp = ui.add_sized(
                    vec2(input_w, 42.0),
                    TextEdit::multiline(&mut state.team_steer_input)
                        .desired_rows(2)
                        .hint_text(hint),
                );
                if edit_resp.has_focus()
                    && ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Enter))
                {
                    trigger_send = true;
                }

                let busy = state.team_action_busy || state.codex_deck.busy;
                let can_send = !busy && !state.team_steer_input.trim().is_empty();
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    if busy { "发送中" } else { "发送" },
                    tp.accent_primary,
                    can_send,
                    elapsed,
                )
                .clicked()
                    && can_send
                {
                    trigger_send = true;
                }
            });
        });

    if trigger_send {
        let msg = state.team_steer_input.trim().to_string();
        if !msg.is_empty() {
            dispatch_chat_message(api, state, swarm_v2, room, msg);
            state.team_steer_input.clear();
        }
    }
}

/// 按当前群聊频道与 `@` 目标智能路由消息（联合作战群支持 `targetCodexId` / `@Soul` / Swarm v2 `#channel` 发板 / `broadcast` 双引擎同发）。
fn dispatch_chat_message(
    api: &ApiHub,
    state: &mut PanelsState,
    swarm_v2: &SwarmV2PanelStore,
    room: &TeamRoomId,
    msg: String,
) {
    let room_key = room.key();
    let mention_label = state.team_steer_target.clone();
    state
        .codex_deck
        .push_local_user_message(room_key, mention_label, msg.clone());

    match room {
        TeamRoomId::Swarm(id) => {
            state.team_action_busy = true;
            if let Some(codex_id) = state.codex_deck.swarm_steer_codex_id.clone() {
                api.steer_team_instance_ext(
                    "swarm".to_string(),
                    id.clone(),
                    msg,
                    None,
                    Some(codex_id),
                    false,
                );
            } else if let Some(ch) = swarm_v2
                .selected_channel
                .as_deref()
                .map(|s| s.trim().trim_start_matches('#'))
                .filter(|s| !s.is_empty())
            {
                let mentions = state
                    .team_steer_target
                    .clone()
                    .map(|t| vec![t])
                    .unwrap_or_default();
                api.post_swarm_board(id.clone(), ch.to_string(), msg, None, mentions);
            } else {
                let target = state.team_steer_target.clone();
                let broadcast = target.is_none();
                api.steer_team_instance_ext(
                    "swarm".to_string(),
                    id.clone(),
                    msg,
                    target,
                    None,
                    broadcast,
                );
            }
        }
        TeamRoomId::Committee(id) => {
            state.team_action_busy = true;
            let target = state.team_steer_target.clone();
            let broadcast = target.is_none();
            api.steer_team_instance("committee".to_string(), id.clone(), msg, target, broadcast);
        }
        TeamRoomId::CodexAgent(aid) => {
            state.codex_deck.busy = true;
            api.steer_codex_agent(aid.clone(), msg);
        }
        TeamRoomId::CodexCouncil(_) | TeamRoomId::CodexPipeline(_) => {
            let members = collect_room_codex_agents(state, room);
            let target_agent_id = state
                .codex_deck
                .selected_agent_id
                .clone()
                .filter(|sid| members.iter().any(|m| m.id == *sid))
                .or_else(|| members.iter().find(|m| m.is_running()).map(|m| m.id.clone()))
                .or_else(|| members.first().map(|m| m.id.clone()));
            if let Some(aid) = target_agent_id {
                state.codex_deck.busy = true;
                api.steer_codex_agent(aid, msg);
            } else {
                state.codex_deck.busy = true;
                api.spawn_codex_agent(json!({
                    "rolePreset": state.codex_deck.spawn_role,
                    "provider": state.codex_deck.spawn_provider,
                    "cwd": state.codex_deck.spawn_cwd,
                    "prompt": msg,
                }));
            }
        }
        TeamRoomId::Lobby => {
            if state.team_steer_target.is_some() {
                if let Some(aid) = state.codex_deck.selected_agent_id.clone() {
                    state.codex_deck.busy = true;
                    api.steer_codex_agent(aid, msg);
                    return;
                }
            }
            // 大厅未定向 @ 时直接派发一位新 Codex 专家入群开干
            state.codex_deck.busy = true;
            api.spawn_codex_agent(json!({
                "rolePreset": state.codex_deck.spawn_role,
                "provider": state.codex_deck.spawn_provider,
                "permissionPreset": state.codex_deck.spawn_permission,
                "reasoningEffort": state.codex_deck.spawn_reasoning,
                "cwd": state.codex_deck.spawn_cwd,
                "prompt": msg,
            }));
        }
    }
}

/// 右栏：可折叠「群信息」抽屉（成员名册：CLI 侧专家 + Soul 本体分身四态控制 | 源码 Diff | 日志与轨迹）。
fn render_right_inspector_drawer(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    swarm_v2: &mut SwarmV2PanelStore,
    elapsed: f32,
) {
    let tp = active_palette();
    let room = state.team_active_room.clone();

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_1,
            if tp.is_light { 244 } else { 222 },
        ))
        .stroke(Stroke::new(0.85_f32, palette::with_alpha(tp.hairline, 150)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
        .inner_margin(Margin::symmetric(9, 8))
        .show(ui, |ui| {
            // 群信息标题 + 3 页签切换芯片
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                ui.label(bold_text("群信息", type_scale::CAPTION, tp.text_primary));
                for tab in CodexDrawerTab::ALL {
                    let active = state.codex_deck.right_drawer_tab == tab;
                    let col = match tab {
                        CodexDrawerTab::Members => tp.accent_primary,
                        CodexDrawerTab::Diff => tp.semantic_ok,
                        CodexDrawerTab::LogsTimeline => tp.accent_secondary,
                    };
                    if interactive_chip(ui, &tp, tab.label_zh(), active, col).clicked() {
                        state.codex_deck.right_drawer_tab = tab;
                        if tab == CodexDrawerTab::Diff {
                            if let Some(aid) = resolve_focused_codex_agent_id(state, &room)
                                .or_else(|| state.codex_deck.agents().first().map(|a| a.id.clone()))
                            {
                                state.codex_deck.open_diff_for_agent(aid, api);
                            }
                        }
                    }
                }
            });
            ui.add_space(8.0);

            ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .id_salt("team_right_drawer_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| match state.codex_deck.right_drawer_tab {
                    CodexDrawerTab::Members => {
                        render_drawer_members_tab(ui, api, state, swarm_v2, &room, elapsed);
                    }
                    CodexDrawerTab::Diff => {
                        let target_id = resolve_focused_codex_agent_id(state, &room);
                        render_codex_diff_drawer(
                            ui,
                            api,
                            &mut state.codex_deck,
                            target_id.as_deref(),
                            elapsed,
                        );
                    }
                    CodexDrawerTab::LogsTimeline => {
                        let target_id = resolve_focused_codex_agent_id(state, &room);
                        let agent_opt = target_id
                            .as_deref()
                            .and_then(|id| find_codex_agent_anywhere(state, id))
                            .cloned();
                        if agent_opt.is_some()
                            || matches!(
                                room,
                                TeamRoomId::Lobby
                                    | TeamRoomId::CodexAgent(_)
                                    | TeamRoomId::CodexCouncil(_)
                                    | TeamRoomId::CodexPipeline(_)
                            )
                        {
                            render_codex_logs_and_timeline_drawer(
                                ui,
                                &mut state.codex_deck,
                                agent_opt.as_ref(),
                                elapsed,
                            );
                        } else {
                            render_team_dag_drawer_summary(ui, state, elapsed);
                        }
                    }
                });
        });
}

fn resolve_focused_codex_agent_id(state: &PanelsState, room: &TeamRoomId) -> Option<String> {
    if let TeamRoomId::CodexAgent(aid) = room {
        return Some(aid.clone());
    }
    let members = collect_room_codex_agents(state, room);
    if let Some(ref sel) = state.codex_deck.selected_agent_id {
        if members.iter().any(|m| m.id == *sel) {
            return Some(sel.clone());
        }
    }
    members
        .first()
        .map(|m| m.id.clone())
        .or_else(|| state.codex_deck.selected_agent_id.clone())
}

fn render_drawer_members_tab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    swarm_v2: &mut SwarmV2PanelStore,
    room: &TeamRoomId,
    elapsed: f32,
) {
    let tp = active_palette();
    let codex_members = collect_room_codex_agents(state, room);
    let team_workers = collect_room_team_workers(state, room);

    if codex_members.is_empty() && team_workers.is_empty() {
        render_empty_glass_notice(
            ui,
            IconKind::CommitteeGroup,
            "当前群聊暂无在线成员 · 派发专家或选择活跃团队后即可在此逐席切池、停止或定向 @。",
            tp.accent_primary,
            elapsed,
        );
        return;
    }

    let mut act_merged = CodexBubbleAction::default();
    if !codex_members.is_empty() {
        ui.label(bold_text(
            format!("CLI 侧专家 ({})", codex_members.len()),
            type_scale::CAPTION,
            tp.accent_primary,
        ));
        ui.add_space(4.0);
        for ag in &codex_members {
            let sel = state.codex_deck.selected_agent_id.as_deref() == Some(ag.id.as_str());
            let act = render_codex_member_control_card(ui, api, ag, sel, elapsed);
            merge_bubble_action(&mut act_merged, act);
            ui.add_space(5.0);
        }
    }

    if !team_workers.is_empty() {
        let active_swarm_id = match room {
            TeamRoomId::Swarm(sid) => Some(sid.as_str()),
            _ => None,
        };
        ui.label(bold_text(
            format!("Soul 本体分身 ({})", team_workers.len()),
            type_scale::CAPTION,
            tp.accent_secondary,
        ));
        ui.add_space(4.0);
        for w in &team_workers {
            let seat = SwarmMemberSeatState::from_worker(w);
            let col = swarm_seat_accent(seat);
            let is_at = state.codex_deck.swarm_steer_codex_id.is_none()
                && state.team_steer_target.as_deref() == Some(w.name.as_str());
            Frame::NONE
                .fill(if is_at {
                    palette::mix_color(tp.surface_2, col, 0.14, 240)
                } else {
                    tp.surface_0
                })
                .stroke(Stroke::new(
                    0.85_f32,
                    palette::with_alpha(if is_at { col } else { tp.hairline }, 170),
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                        ui.label(bold_text(
                            truncate_chars(
                                if w.role.trim().is_empty() {
                                    &w.name
                                } else {
                                    &w.role
                                },
                                15,
                            ),
                            type_scale::CAPTION + 0.5,
                            tp.text_primary,
                        ));
                        semantic_badge(ui, &tp, seat.label_zh(), col);
                        if w.away {
                            semantic_badge(ui, &tp, "暂离", tp.accent_warm);
                        }
                        if w.read_only {
                            semantic_badge(ui, &tp, "只读", tp.seal_red);
                        }
                    });
                    ui.add_space(3.0);
                    let worker_preview = if !w.last_message.trim().is_empty() {
                        Some(w.last_message.trim())
                    } else {
                        w.last_output_summary
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                    };
                    if let Some(prev) = worker_preview {
                        ui.label(
                            RichText::new(truncate_chars(prev, 64))
                                .size(type_scale::CAPTION)
                                .color(tp.text_secondary),
                        );
                        ui.add_space(2.0);
                    }
                    ui.label(mono_meta(
                        format!(
                            "@{} · {} · {}",
                            w.name,
                            w.host.as_deref().unwrap_or("soul"),
                            w.model
                                .as_deref()
                                .or(w.model_pool.as_deref())
                                .unwrap_or("default")
                        ),
                        type_scale::CAPTION,
                        tp.text_muted,
                    ));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        if micro_pill_button(ui, "@Ta", tp.accent_secondary, is_at).clicked() {
                            state.codex_deck.swarm_steer_codex_id = None;
                            state.team_steer_target =
                                if is_at { None } else { Some(w.name.clone()) };
                        }
                        if let Some(sid) = active_swarm_id {
                            if seat != SwarmMemberSeatState::Killed {
                                if micro_pill_button(ui, "敲门", tp.accent_primary, false)
                                    .on_hover_text("定向敲门提醒成员 (/knock)")
                                    .clicked()
                                {
                                    api.knock_swarm_members(
                                        sid.to_string(),
                                        vec![w.name.clone()],
                                        false,
                                        format!("@{} 请同步最新进度并推进任务", w.name),
                                        swarm_v2.selected_channel.clone(),
                                    );
                                }
                                if w.away
                                    || matches!(
                                        seat,
                                        SwarmMemberSeatState::Waiting
                                            | SwarmMemberSeatState::Stopped
                                    )
                                {
                                    if micro_pill_button(ui, "唤醒", tp.semantic_ok, false)
                                        .on_hover_text("请回并唤醒成员 (/seat action=wake)")
                                        .clicked()
                                    {
                                        api.manage_swarm_member_seat(
                                            sid.to_string(),
                                            w.name.clone(),
                                            "wake".to_string(),
                                            Some("桌面端已唤醒，请继续推进".to_string()),
                                            None,
                                        );
                                    }
                                } else if micro_pill_button(ui, "暂离", tp.accent_warm, false)
                                    .on_hover_text("标记成员暂离席位 (/seat action=away)")
                                    .clicked()
                                {
                                    api.manage_swarm_member_seat(
                                        sid.to_string(),
                                        w.name.clone(),
                                        "away".to_string(),
                                        Some("desktop-marked-away".to_string()),
                                        None,
                                    );
                                }
                                let editing_model =
                                    swarm_v2.model_switch_member.as_deref() == Some(w.name.as_str());
                                if micro_pill_button(
                                    ui,
                                    "热切模型",
                                    tp.accent_highlight,
                                    editing_model,
                                )
                                .on_hover_text("保留会话上下文热切成员模型 (/members/:name/model)")
                                .clicked()
                                {
                                    if editing_model {
                                        swarm_v2.model_switch_member = None;
                                    } else {
                                        swarm_v2.model_switch_member = Some(w.name.clone());
                                        swarm_v2.model_switch_input =
                                            w.model.clone().unwrap_or_default();
                                        swarm_v2.model_switch_pool = w
                                            .model_pool
                                            .clone()
                                            .unwrap_or_else(|| "deepseek".to_string());
                                    }
                                }
                            }
                        }
                    });

                    if let Some(sid) = active_swarm_id {
                        if swarm_v2.model_switch_member.as_deref() == Some(w.name.as_str()) {
                            ui.add_space(5.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                                for (pool_key, lbl) in [
                                    ("deepseek", "DS 池"),
                                    ("ssll", "SSLL 池"),
                                    ("official", "官方池"),
                                ] {
                                    let active_p = swarm_v2.model_switch_pool == pool_key;
                                    if interactive_chip(
                                        ui,
                                        &tp,
                                        lbl,
                                        active_p,
                                        tp.accent_highlight,
                                    )
                                    .clicked()
                                    {
                                        swarm_v2.model_switch_pool = pool_key.to_string();
                                    }
                                }
                            });
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let in_w = (ui.available_width() - 74.0).max(90.0);
                                ui.add_sized(
                                    vec2(in_w, 24.0),
                                    TextEdit::singleline(&mut swarm_v2.model_switch_input)
                                        .hint_text("可选指定模型 ID"),
                                );
                                if micro_pill_button(ui, "确认切模", tp.semantic_ok, true).clicked()
                                {
                                    let custom_model = swarm_v2.model_switch_input.trim();
                                    let model_arg = if custom_model.is_empty() {
                                        None
                                    } else {
                                        Some(custom_model.to_string())
                                    };
                                    api.switch_swarm_member_model(
                                        sid.to_string(),
                                        w.name.clone(),
                                        model_arg,
                                        None,
                                        Some(swarm_v2.model_switch_pool.clone()),
                                        Some("desktop-hot-switch".to_string()),
                                    );
                                }
                            });
                        }
                    }
                });
            ui.add_space(4.0);
        }
    }

    if let Some(aid) = act_merged.mention_agent_id {
        let display_nm = find_codex_agent_anywhere(state, &aid)
            .map(|ag| ag.display_name().to_string())
            .unwrap_or_else(|| aid.clone());
        state.team_steer_target = Some(display_nm);
        state.codex_deck.selected_agent_id = Some(aid.clone());
        state.codex_deck.swarm_steer_codex_id = Some(aid);
    }
    if let Some(aid) = act_merged.open_diff_agent_id {
        state.codex_deck.open_diff_for_agent(aid, api);
    }
    if let Some(aid) = act_merged.inspect_logs_agent_id {
        state.codex_deck.selected_agent_id = Some(aid);
        state.codex_deck.right_drawer_tab = CodexDrawerTab::LogsTimeline;
    }
}

fn render_team_dag_drawer_summary(ui: &mut Ui, state: &PanelsState, elapsed: f32) {
    let tp = active_palette();
    let Some(ref detail) = state.team_detail else {
        render_empty_glass_notice(
            ui,
            IconKind::Layers,
            "暂无 Swarm / Committee DAG 明细。",
            tp.accent_secondary,
            elapsed,
        );
        return;
    };

    if let Some(phase) = detail.phase.as_deref().filter(|s| !s.trim().is_empty()) {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text("当前阶段:", type_scale::CAPTION, tp.text_secondary));
            semantic_badge(ui, &tp, phase, status_accent(phase));
        });
        ui.add_space(6.0);
    }

    let nodes = detail
        .dag
        .as_ref()
        .map(|d| d.nodes.as_slice())
        .unwrap_or(&[]);
    if nodes.is_empty() {
        ui.label(
            RichText::new("当前团队实例暂无 DAG 节点，可点击顶栏「14态 DAG 详图」查看完整委员会审议视图。")
                .size(type_scale::CAPTION)
                .color(tp.text_muted),
        );
        return;
    }

    ui.label(bold_text(
        format!("DAG 任务节点 ({})", nodes.len()),
        type_scale::CAPTION,
        tp.text_primary,
    ));
    ui.add_space(4.0);
    for node in nodes {
        let nc = status_accent(&node.status);
        ui.horizontal_wrapped(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 2.8, nc);
            ui.label(bold_text(
                if node.title.is_empty() {
                    node.id.as_str()
                } else {
                    node.title.as_str()
                },
                type_scale::CAPTION,
                tp.text_primary,
            ));
            semantic_badge(ui, &tp, status_label_zh(&node.status), nc);
        });
        ui.add_space(3.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        CodexAgentDto, CodexChatMessageDto, CodexDeckOverviewResponse, CodexDeepSeekPricing,
        CodexPoolStatus, CodexPoolTotals, TeamInstanceDetailResponse, TeamInstanceItem,
        TeamLogEntry, TeamWorkerInfo,
    };
    use crate::theme::{apply_theme_for, ThemeId};

    #[test]
    fn team_warroom_headless_dual_theme_responsive_three_layouts() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();

        let mut st = PanelsState::default();
        st.team_loaded = true;
        st.codex_deck.loaded = true;
        st.team_instances = vec![
            TeamInstanceItem {
                kind: "swarm".to_string(),
                id: "sw-1".to_string(),
                title: "双引擎架构攻坚群".to_string(),
                status: "running".to_string(),
                members_count: 2,
                working_count: 1,
                linked_codex_count: 2,
                last_message_preview: "CLI 与 Soul 本体已对齐方案".to_string(),
                workers: vec![TeamWorkerInfo {
                    name: "soul-arch".to_string(),
                    role: "桌面端架构".to_string(),
                    host: Some("soul".to_string()),
                    status: "working".to_string(),
                    last_output_summary: Some("正在汇总团队群聊室布局".to_string()),
                    ..Default::default()
                }],
                ..Default::default()
            },
            TeamInstanceItem {
                kind: "committee".to_string(),
                id: "cm-1".to_string(),
                title: "架构评审委员会".to_string(),
                status: "deliberating".to_string(),
                members_count: 3,
                last_message_preview: "盲审阶段进行中".to_string(),
                ..Default::default()
            },
        ];
        let linked_agent = CodexAgentDto {
            id: "cx-1".to_string(),
            name: "蓝方总师".to_string(),
            role_preset: "architect".to_string(),
            provider: "deepseek".to_string(),
            model: "deepseek-v4.1-flash".to_string(),
            status: "running".to_string(),
            stall_warning: Some("超过 90 秒无输出".to_string()),
            stall_seconds: 95,
            last_message: "已定位群聊三栏融合关键路径。".to_string(),
            messages: vec![
                CodexChatMessageDto {
                    id: "tm0".to_string(),
                    role: "user".to_string(),
                    text: "请核对 Diff 守卫\n\n[双引擎联合作战 · CLI 侧分工] 聚焦 Rust 代码"
                        .to_string(),
                    at: "2026-12-16T08:39:55Z".to_string(),
                    turn_index: 1,
                    provider: String::new(),
                    model: String::new(),
                },
                CodexChatMessageDto {
                    id: "tm1".to_string(),
                    role: "user".to_string(),
                    text: "请核对 Diff 守卫".to_string(),
                    at: "2026-12-16T08:40:00Z".to_string(),
                    turn_index: 1,
                    provider: String::new(),
                    model: String::new(),
                },
                CodexChatMessageDto {
                    id: "tm2".to_string(),
                    role: "assistant".to_string(),
                    text: "已定位群聊三栏融合关键路径。".to_string(),
                    at: "2026-12-16T08:40:20Z".to_string(),
                    turn_index: 1,
                    provider: "deepseek".to_string(),
                    model: "deepseek-v4.1-flash".to_string(),
                },
                CodexChatMessageDto {
                    id: "tm3".to_string(),
                    role: "system".to_string(),
                    text: "检测到看门狗提示，可一键升 GPT 接管".to_string(),
                    at: "2026-12-16T08:41:55Z".to_string(),
                    turn_index: 2,
                    provider: "deepseek".to_string(),
                    model: String::new(),
                },
            ],
            ..Default::default()
        };
        st.team_detail = Some(TeamInstanceDetailResponse {
            ok: true,
            kind: "swarm".to_string(),
            id: "sw-1".to_string(),
            title: "双引擎架构攻坚群".to_string(),
            status: "running".to_string(),
            workers: vec![TeamWorkerInfo {
                name: "soul-arch".to_string(),
                role: "架构总师".to_string(),
                host: Some("soul".to_string()),
                status: "working".to_string(),
                last_message: "已对齐双引擎群聊去重方案".to_string(),
                last_message_at: "2026-12-16T08:40:05Z".to_string(),
                ..Default::default()
            }],
            recent_logs: vec![
                TeamLogEntry {
                    kind: "system".to_string(),
                    text: "已拉起 CLI 侧 1 名 + Soul 本体侧 1 名专家加入群聊".to_string(),
                    at: Some("2026-12-16T08:39:50Z".to_string()),
                    ..Default::default()
                },
                TeamLogEntry {
                    kind: "steer".to_string(),
                    agent: Some("team-mission-control".to_string()),
                    text: "请补充双引擎联合作战单测覆盖".to_string(),
                    at: Some("2026-12-16T08:40:01Z".to_string()),
                    ..Default::default()
                },
                TeamLogEntry {
                    kind: "message".to_string(),
                    agent: Some("soul-arch".to_string()),
                    text: "已读取书房记忆，建议保持微信/钉钉 IM 群聊视觉区分。".to_string(),
                    at: Some("2026-12-16T08:40:05Z".to_string()),
                    ..Default::default()
                },
            ],
            linked_codex_agents: vec![linked_agent.clone()],
            ..Default::default()
        });
        st.codex_deck.overview = Some(CodexDeckOverviewResponse {
            ok: true,
            pool: CodexPoolStatus {
                available: true,
                codex_binary_found: true,
                routing_mode: "smart".to_string(),
                deepseek_pricing: CodexDeepSeekPricing {
                    tier: "offpeak".to_string(),
                    multiplier: 0.5,
                    label: "闲时 0.5x".to_string(),
                    ..Default::default()
                },
                totals: CodexPoolTotals {
                    total_agents: 1,
                    running_agents: 1,
                    total_saved_cny: 2.35,
                    ..Default::default()
                },
                ..Default::default()
            },
            agents: vec![linked_agent],
            ..Default::default()
        });
        // 已出现在后端 agent.messages 的本地消息应被自动去重；未出现的新消息继续显示
        st.codex_deck
            .push_local_user_message("lobby", Some("蓝方总师".to_string()), "请核对 Diff 守卫");
        st.codex_deck.push_local_user_message(
            "swarm:sw-1",
            Some("蓝方总师".to_string()),
            "请补充双引擎联合作战单测覆盖",
        );

        for theme in [ThemeId::AbyssalBiolume, ThemeId::HorizonPorcelain] {
            apply_theme_for(&ctx, theme);
            for room in [
                TeamRoomId::Lobby,
                TeamRoomId::CodexAgent("cx-1".to_string()),
                TeamRoomId::Swarm("sw-1".to_string()),
            ] {
                st.team_active_room = room.clone();
                if matches!(room, TeamRoomId::Swarm(_)) {
                    st.codex_deck
                        .open_dual_spawn_workshop(Some("sw-1".to_string()));
                } else {
                    st.codex_deck.workshop_mode = None;
                }
                for width in [1240.0_f32, 860.0_f32, 560.0_f32] {
                    let raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(width, 760.0),
                        )),
                        ..Default::default()
                    };
                    let out = ctx.run(raw, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            render_team_panel(ui, &api, &mut st, 1.0);
                        });
                    });
                    assert!(!out.shapes.is_empty());
                }
            }
        }
    }

    #[test]
    fn swarm_v2_store_incremental_board_channel_filter_and_plan_ui() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = PanelsState::default();
        st.team_loaded = true;
        st.codex_deck.loaded = true;

        let mut store = SwarmV2PanelStore::default();
        // 1. 内置 3 大红队模板回退齐全
        let tpls = store.effective_templates();
        let ids: Vec<&str> = tpls.iter().map(|t| t.id.as_str()).collect();
        assert!(ids.contains(&"author-verifier"));
        assert!(ids.contains(&"parallel-feature"));
        assert!(ids.contains(&"research-review"));

        // 2. 增量拉取 #seq 去重与频道过滤
        store.merge_board_entries(
            "sw-v2",
            0,
            None,
            vec![
                TeamLogEntry {
                    seq: Some(2),
                    channel: Some("dev".to_string()),
                    agent: Some("author-1".to_string()),
                    tags: vec!["done".to_string()],
                    text: "@verifier [done] 桌面端融合就绪".to_string(),
                    ..Default::default()
                },
                TeamLogEntry {
                    seq: Some(1),
                    channel: Some("main".to_string()),
                    agent: Some("coordinator".to_string()),
                    text: "启动 Swarm v2 作战".to_string(),
                    ..Default::default()
                },
            ],
            2,
        );
        // 重复 #2 必须去重，新增 #3 必须按 seq 升序追加
        store.merge_board_entries(
            "sw-v2",
            2,
            None,
            vec![
                TeamLogEntry {
                    seq: Some(2),
                    channel: Some("dev".to_string()),
                    agent: Some("author-1".to_string()),
                    text: "dup".to_string(),
                    ..Default::default()
                },
                TeamLogEntry {
                    seq: Some(3),
                    channel: Some("qa".to_string()),
                    agent: Some("verifier".to_string()),
                    tags: vec!["review".to_string()],
                    text: "@author-1 [review] 复核 #2 通过".to_string(),
                    ..Default::default()
                },
            ],
            3,
        );
        assert_eq!(store.board_latest_seq.get("sw-v2").copied(), Some(3));
        let all_msgs = store.filtered_board_entries("sw-v2", None);
        assert_eq!(all_msgs.len(), 3);
        assert_eq!(all_msgs.iter().filter_map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2, 3]);

        // P1-1 防回归：全频道 → 单频道拉取(since=0, channel=Some("dev")) → 切回全频道，绝不清空其他频道缓存也不误推全局 latest_seq
        store.selected_channel = Some("dev".to_string());
        store.apply_event(
            SwarmV2Event::Board {
                swarm_id: "sw-v2".to_string(),
                since: 0,
                channel: Some("dev".to_string()),
                result: Ok(crate::models::SwarmBoardResponse {
                    ok: true,
                    swarm_id: Some("sw-v2".to_string()),
                    head: 5,
                    latest_seq: 5,
                    entries: vec![
                        TeamLogEntry {
                            seq: Some(2),
                            channel: Some("dev".to_string()),
                            agent: Some("author-1".to_string()),
                            text: "dup-in-dev".to_string(),
                            ..Default::default()
                        },
                        TeamLogEntry {
                            seq: Some(4),
                            channel: Some("dev".to_string()),
                            agent: Some("author-1".to_string()),
                            text: "dev 频道新增消息".to_string(),
                            ..Default::default()
                        },
                    ],
                    channels: vec![],
                    error: None,
                    ..Default::default()
                }),
            },
            &api,
            &mut st,
        );
        let dev_msgs = store.filtered_board_entries("sw-v2", None);
        assert_eq!(dev_msgs.iter().filter_map(|e| e.seq).collect::<Vec<_>>(), vec![2, 4]);
        // 切回「全部频道」后 #1 (main) / #3 (qa) 必须完整保留，且全局 latest_seq 仍为 3 不会跳过未同步的 #5
        store.selected_channel = None;
        let restored_all = store.filtered_board_entries("sw-v2", None);
        assert_eq!(
            restored_all.iter().filter_map(|e| e.seq).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        assert_eq!(store.board_latest_seq.get("sw-v2").copied(), Some(3));

        // 3. 消费 Plan / Seat / Model / Knock / Stall 事件更新状态机
        store.apply_event(
            SwarmV2Event::Plan {
                swarm_id: "sw-v2".to_string(),
                result: Ok(crate::models::SwarmPlanResponse {
                    ok: true,
                    swarm_id: Some("sw-v2".to_string()),
                    plan: Some(SwarmPlanDoc {
                        version: 1,
                        revision: 5,
                        updated_at: None,
                        goal: crate::models::SwarmPlanGoal {
                            title: "Swarm v2 融合验收".to_string(),
                            line: "Plan + 四态席位 + #seq 多频道".to_string(),
                        },
                        tasks: BTreeMap::from([("author-1".to_string(), "UI 落地".to_string())]),
                        threads: vec![crate::models::SwarmPlanThread {
                            id: "th-1".to_string(),
                            title: "桌面端面板".to_string(),
                            goal: "无回归交付".to_string(),
                            status: "active".to_string(),
                            channel: Some("dev".to_string()),
                            tasks: vec![crate::models::SwarmPlanTaskItem {
                                id: "t1".to_string(),
                                title: "Plan 卡".to_string(),
                                status: "done".to_string(),
                                ..Default::default()
                            }],
                        }],
                    }),
                    summary: None,
                    error: None,
                }),
            },
            &api,
            &mut st,
        );
        assert_eq!(
            store.plans.get("sw-v2").map(|p| p.revision),
            Some(5)
        );

        let switch_resp: crate::models::SwarmMemberModelSwitchResponse = serde_json::from_str(
            r#"{
                "ok": true,
                "swarmId": "sw-v2",
                "contextPreserved": true,
                "currentModel": "deepseek/deepseek-v4.1",
                "member": { "name": "author-1", "model": "deepseek-v4.1", "modelPool": "deepseek" }
            }"#,
        )
        .expect("real switchModel json");
        store.apply_event(
            SwarmV2Event::MemberModelSwitched {
                swarm_id: "sw-v2".to_string(),
                member: "author-1".to_string(),
                result: Ok(switch_resp),
            },
            &api,
            &mut st,
        );
        assert!(store.feedback_banner.as_ref().is_some_and(|(m, ok)| {
            *ok && m.contains("deepseek-v4.1") && m.contains("已保留完整上下文")
        }));

        let seat_resp: crate::models::SwarmMemberSeatResponse = serde_json::from_str(
            r#"{ "ok": true, "swarmId": "sw-v2", "action": "away", "member": { "name": "verifier", "status": "stopped", "away": true } }"#,
        )
        .expect("real seat json");
        store.apply_event(
            SwarmV2Event::MemberSeatUpdated {
                swarm_id: "sw-v2".to_string(),
                member: "verifier".to_string(),
                action: "away".to_string(),
                result: Ok(seat_resp),
            },
            &api,
            &mut st,
        );
        assert!(store.feedback_banner.as_ref().is_some_and(|(m, ok)| {
            *ok && m.contains("stopped") && m.contains("暂离")
        }));

        let knock_resp: crate::models::SwarmKnockResponse = serde_json::from_str(
            r#"{ "ok": true, "swarmId": "sw-v2", "targets": ["author-1"], "woke": [{ "name": "author-1", "trigger": "mention", "ok": true }] }"#,
        )
        .expect("real knock json");
        store.apply_event(
            SwarmV2Event::Knocked {
                swarm_id: "sw-v2".to_string(),
                result: Ok(knock_resp),
            },
            &api,
            &mut st,
        );
        assert!(store
            .feedback_banner
            .as_ref()
            .is_some_and(|(m, ok)| *ok && m.contains("author-1")));

        let stall_resp: crate::models::SwarmStallCheckResponse = serde_json::from_str(
            r#"{ "ok": true, "swarmId": "sw-v2", "stalled": true, "boardSilentMs": 185000, "reason": "成员 @author-1 静默超时", "emitted": { "ok": true } }"#,
        )
        .expect("real stall json");
        store.apply_event(
            SwarmV2Event::StallChecked {
                swarm_id: "sw-v2".to_string(),
                result: Ok(stall_resp),
            },
            &api,
            &mut st,
        );
        assert!(store.feedback_banner.as_ref().is_some_and(|(m, ok)| {
            !*ok && m.contains("idle=185s") && m.contains("静默超时")
        }));

        // 4. 无头渲染 Swarm v2 完整界面（Plan 卡 + 四态与 away 成员 + 多频道 #seq + 模板创建卡）
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, ThemeId::P3rReload);
        store.show_template_launcher = true;
        store.model_switch_member = Some("author-1".to_string());
        ctx.data_mut(|d| d.insert_temp(Id::new(SWARM_V2_STORE_KEY), store));
        st.team_active_room = TeamRoomId::Swarm("sw-v2".to_string());
        st.codex_deck.right_drawer_open = true;
        st.team_detail = Some(TeamInstanceDetailResponse {
            ok: true,
            kind: "swarm".to_string(),
            id: "sw-v2".to_string(),
            title: "Swarm v2 红队群".to_string(),
            status: "running".to_string(),
            template: Some("author-verifier".to_string()),
            workers: vec![
                TeamWorkerInfo {
                    name: "author-1".to_string(),
                    role: "作者".to_string(),
                    status: "working".to_string(),
                    ..Default::default()
                },
                TeamWorkerInfo {
                    name: "verifier".to_string(),
                    role: "守门审计".to_string(),
                    status: "waiting".to_string(),
                    away: true,
                    read_only: true,
                    ..Default::default()
                },
                TeamWorkerInfo {
                    name: "monitor".to_string(),
                    role: "看门狗".to_string(),
                    status: "stopped".to_string(),
                    ..Default::default()
                },
                TeamWorkerInfo {
                    name: "old-worker".to_string(),
                    role: "已退役".to_string(),
                    status: "killed".to_string(),
                    killed: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1240.0, 780.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_team_panel(ui, &api, &mut st, 1.0);
            });
        });
        assert!(!out.shapes.is_empty());
    }
}
