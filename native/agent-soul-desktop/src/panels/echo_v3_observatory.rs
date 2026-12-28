// native/agent-soul-desktop/src/panels/echo_v3_observatory.rs
// AgentSoul v3.1 ECHO 神经观测台（反射弧透视 / 微观适应度生态位 / Darwin-ECHO / v3.1 脏库治理与元认知）
// 独立模块化组件，严格遵循 active_palette()、>= 11px 字号与零豆腐块规范，100% 适配全部 16 套原生 / 25 套全量主题。

use super::{render_chip_badge, render_section_title, themed_glass_card, PanelsState};
use crate::api::{ApiHub, VaultProposalsEvent};
use crate::models::{EchoEmbedderStatusResponse, EchoV31OverviewResponse, EchoV4GovernanceBundle};
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{
    action_pill_button, bold_text, micro_pill_button, toggle_pill_switch, IconKind,
};
use egui::{
    vec2, Align, CornerRadius, FontId, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// 供零豆腐块自检审计的 ECHO v3.1 观测台固定中文标签（严禁任何易乱码 Emoji/箭头符号）。
#[allow(dead_code)]
pub const ECHO_V31_UI_LABELS: &[&str] = &[
    "ECHO   /   记忆观测台",
    "ECHO v3.1 脏库可逆自净",
    "原话永不删除，隔离随时可逆",
    "扫描脏库",
    "一键可逆自净",
    "一键恢复隔离",
    "条件级负路由 (notApplicableWhen)",
    "挂载负路由",
    "元认知盲区地图 (self_check)",
    "标记已补齐",
    "向量底座升级（512d 轻量 / 1024d Qwen3-0.6B 旗舰）",
    "双 model_key 零覆盖共存 · 后台增量建窗零停机热过渡",
    "硬件推荐旗舰",
    "出厂内置",
    "已安装",
    "未安装",
    "当前活跃",
    "热检索生效",
    "句窗覆盖率",
    "国内镜像加速 (hf-mirror)",
    "一键下载 Qwen3-0.6B (~596 MB)",
    "切换激活 (双库共存零覆盖)",
    "后台增量建窗 (2000 词)",
    "一键切回 bge-small-zh (512d)",
    "Isotropy 软白化健康卡",
    "GeneVault 离线进化事务仓",
    "一键回滚",
    "刷新治理状态",
];

/// 按中英文逗号、分号或换行拆解条件词，去空白与去重。
pub fn parse_condition_terms(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split([',', '，', ';', '；', '\n']) {
        let trimmed = part.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn render_genesis_report(ui: &mut Ui, report: &Value) {
    let tp = active_palette();
    ui.separator();
    ui.label(format!("{}  ·  {} 道源题，口述变体单列  ·  仅供研究",
        report["createdAt"].as_str().unwrap_or("-"), report["sources"]));
    let group_label = |key: &str| match key {
        "exact_symbol" => "精确符号",
        "spoken" => "口述变体",
        "stale_fact_override" => "事实更新",
        "negation_constraint" => "否定约束",
        "multihop_2hop" => "多跳检索",
        "abstain" => "应拒答",
        _ => "其他",
    };
    if let Some(groups) = report["groups"].as_object() {
        ScrollArea::horizontal().id_salt("genesis_counts").show(ui, |ui| {
            egui::Grid::new("genesis_groups").striped(true).show(ui, |ui| {
                for label in ["题组", "救回", "改错", "均对", "均错", "未评分"] {
                    ui.strong(label);
                }
                ui.end_row();
                for (key, counts) in groups {
                    ui.label(group_label(key));
                    for field in ["rescued", "regressed", "bothCorrect", "bothWrong", "unscored"] {
                        let n = counts[field].as_u64().unwrap_or(0);
                        let color = match (field, n > 0) {
                            ("rescued", true) => tp.semantic_ok,
                            ("regressed", true) => tp.semantic_warn,
                            _ => tp.text_primary,
                        };
                        ui.colored_label(color, n.to_string());
                    }
                    ui.end_row();
                }
            });
        });
    }
    if let Some(rows) = report["rows"].as_array() {
        ui.collapsing("复查错题与救回记录", |ui| {
            let mut shown = false;
            for row in rows {
                let outcome = match row["outcome"].as_str() {
                    Some("bothCorrect") => continue,
                    Some("regressed") => "改错",
                    Some("rescued") => "救回",
                    Some("bothWrong") => "均错",
                    _ => "未评分",
                };
                shown = true;
                ui.separator();
                ui.strong(format!("{} · {} · {}", row["sourceId"].as_str().unwrap_or("-"),
                    group_label(row["group"].as_str().unwrap_or("")), outcome));
                ui.label(row["query"].as_str().unwrap_or("-"));
                let first = |field: &str| row[field].get(0).and_then(Value::as_str).unwrap_or("无结果");
                ui.label(format!("原首条 {}   扩展后 {}   预期 {}", first("before"), first("after"), row["expectedIds"]));
                ui.label(format!("扩展符号 {}   耗时 {:.1} ms", row["symbols"], row["elapsedMs"].as_f64().unwrap_or_default()));
                if let Some(reason) = row["reason"].as_str() {
                    ui.label(format!("保留原检索 · {reason}"));
                }
            }
            if !shown {
                ui.label("所有题目两种检索都正确。");
            }
        });
    }
}

#[derive(Debug, Clone, Default)]
pub struct GenesisResearch {
    current_session: Option<String>,
    state: Option<Value>,
    pending: bool,
    error: Option<String>,
    session: String,
    mode: String,
    query: String,
    correction: String,
    confirm_revoke: bool,
    submitted: bool,
}

impl GenesisResearch {
    // Core still checks that this session exists and is not archived.
    fn valid_session(id: &str) -> bool {
        (1..=128).contains(&id.len())
            && !matches!(id, "default" | "inspector")
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    }

    pub fn set_current_session(&mut self, id: Option<&str>) {
        let id = id.filter(|s| Self::valid_session(s));
        if self.current_session.as_deref() != id {
            self.current_session = id.map(str::to_owned);
        }
    }

    pub fn receive(&mut self, result: Result<Value, String>) {
        self.pending = false;
        self.confirm_revoke = false;
        match result {
            Ok(mut reply) if reply["ok"] == true && reply["state"]["revision"].is_u64() => {
                let state = reply["state"].take();
                let session = state["sessionId"].as_str().unwrap_or_default();
                let mode = state["mode"].as_str().unwrap_or("energy");
                if self.submitted || state["enabled"] != true || self.state.as_ref().is_none_or(|old| {
                    old["mode"] != state["mode"] || old["sessionId"] != state["sessionId"]
                }) {
                    self.query.clear();
                    self.correction.clear();
                }
                self.session = session.to_owned();
                self.mode = if state["enabled"] != true || state["paused"] == true { "off" } else { mode }.to_owned();
                self.state = Some(state);
                self.error = None;
            }
            other => {
                let msg = match other {
                    Ok(v) => v["error"].as_str().unwrap_or("研究状态异常").to_owned(),
                    Err(err) => err,
                };
                *self = Self { error: Some(msg), ..Default::default() };
            }
        }
        self.submitted = false;
    }

    fn refresh(&mut self, api: &ApiHub) {
        if !self.pending {
            self.pending = true;
            api.genesis_research(None);
        }
    }

    fn render(&mut self, ui: &mut Ui, api: &ApiHub) {
        let tp = active_palette();
        ui.label("启用后，仅在本机保存指定会话中检索未命中的问题。研究使用内置样例，不调用大模型，结果仍需手动应用。");
        if self.pending {
            ui.spinner();
            return;
        }
        if let Some(err) = &self.error {
            ui.colored_label(tp.semantic_warn, err);
        }
        if micro_pill_button(ui, "刷新研究状态", tp.accent_primary, false).clicked() {
            self.refresh(api);
            return;
        }
        let Some(state) = &self.state else { return };
        let enabled = state["enabled"] == true;
        let paused = state["paused"] == true;
        let mut action = None;
        if enabled {
            ui.label(format!("授权会话  {}", self.session));
        } else {
            ui.add(egui::TextEdit::singleline(&mut self.session).hint_text("填写要授权的会话 ID"));
            if let Some(id) = &self.current_session {
                if micro_pill_button(ui, "填入当前会话", tp.accent_primary, false).clicked() {
                    self.session.clone_from(id);
                }
            } else {
                ui.label("可在对话页选择已有会话后返回填入，也可手动填写会话 ID。");
            }
            if !self.session.trim().is_empty() && !Self::valid_session(self.session.trim()) {
                ui.colored_label(tp.semantic_warn, "请填写独立会话 ID，限 1–128 位英文字母、数字、下划线或连字符，不支持 default 和 inspector。");
            }
        }
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [("off", "关闭"), ("energy", "节能"), ("tray", "托盘常驻"), ("independent", "独立研究")] {
                ui.radio_value(&mut self.mode, key.to_string(), label);
            }
        });
        match self.mode.as_str() {
            "independent" => {
                ui.label("还需单独启动研究进程。在源码目录运行以下命令，将占位符换成同一个数据目录。");
                ui.code("node tools/genesis-research.mjs --data-dir \"<数据目录>\"");
            }
            "tray" => { ui.label("桌面程序隐藏到托盘后仍可研究。"); }
            _ => { ui.label("仅桌面程序打开且空闲时研究。"); }
        }
        if self.mode == "off" {
            ui.label("关闭后停止实验和纠偏，保留已授权的记录。");
            if enabled && !paused && micro_pill_button(ui, "保存关闭", tp.accent_primary, false).clicked() { action = Some(json!({ "action": "pause" })); }
        } else if !enabled || paused || state["mode"].as_str() != Some(&self.mode) {
            let label = if enabled { "保存运行模式" } else { "授权此会话 30 天" };
            if Self::valid_session(self.session.trim()) && micro_pill_button(ui, label, tp.accent_primary, true).clicked() {
                action = Some(json!({ "action": "enable", "mode": self.mode }));
            }
        }
        if enabled {
            ui.separator();
            let progress = state["progress"].as_str().unwrap_or_default();
            let status = if paused { "已暂停研究和应用" } else if state["active"] == true {
                "已启用精确匹配纠偏"
            } else { "已授权" };
            ui.strong(format!("{status}  {progress}"));
            if let Some(summary) = state["summary"].as_str().filter(|s| !s.is_empty()) {
                ui.label(summary);
            }
            if let (Some(q), Some(symbol)) = (
                state["candidate"]["query"].as_str(),
                state["candidate"]["correction"].as_str(),
            ) {
                ui.label(format!("待应用  「{q}」补充 {symbol}，仅限本会话原查询精确匹配。"));
            }
            ui.horizontal_wrapped(|ui| {
                let (button, name) = if paused { ("继续", "resume") } else { ("暂停", "pause") };
                if micro_pill_button(ui, button, tp.accent_primary, false).clicked() {
                    action = Some(json!({ "action": name }));
                }
                if !paused && state["ready"] == true &&
                    micro_pill_button(ui, "应用已验证纠偏", tp.accent_primary, true).clicked() {
                    action = Some(json!({ "action": "apply" }));
                }
                if state["active"] == true &&
                    micro_pill_button(ui, "回滚最近一次纠偏", tp.accent_primary, false).clicked() {
                    action = Some(json!({ "action": "rollback" }));
                }
                if state["pending"].as_u64().unwrap_or(0) > 0 &&
                    micro_pill_button(ui, "放弃当前课题", tp.accent_primary, false).clicked() {
                    action = Some(json!({ "action": "discard" }));
                }
                if micro_pill_button(ui, "撤销授权并清除", tp.semantic_warn, false).clicked() {
                    self.confirm_revoke = true;
                }
            });
            if self.confirm_revoke {
                ui.horizontal_wrapped(|ui| {
                    ui.label("确定清除此会话的纠偏记录？");
                    if ui.button("确认撤销").clicked() { action = Some(json!({ "action": "revoke" })); }
                    if ui.button("取消").clicked() { self.confirm_revoke = false; }
                });
            } else if !paused {
                if let Some(clue) = state["clue"].as_str().filter(|s| !s.is_empty()) {
                    ui.label(format!("待确认  {clue}"));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("填入原查询").clicked() {
                            self.query = clue.to_owned();
                            self.correction.clear();
                        }
                        if ui.button("忽略线索").clicked() {
                            self.submitted = true;
                            action = Some(json!({ "action": "dismiss" }));
                        }
                    });
                }
                ui.label("仅试用原查询精确匹配。请填写其中被空格拆开的标识符的标准写法。");
                ui.add(egui::TextEdit::singleline(&mut self.query).desired_width(f32::INFINITY)
                    .hint_text("原查询（2 至 160 字），例如 echo vector stale 怎么办"));
                ui.add(egui::TextEdit::singleline(&mut self.correction).desired_width(f32::INFINITY)
                    .hint_text("标识符，例如 ECHO_VECTOR_STALE"));
                if (2..=160).contains(&self.query.trim().encode_utf16().count()) && !self.correction.trim().is_empty()
                    && micro_pill_button(ui, "确认纠偏并研究", tp.accent_primary, true).clicked() {
                    self.submitted = true;
                    action = Some(json!({ "action": "confirm", "query": self.query.trim(), "correction": self.correction.trim() }));
                }
            }
        }
        if let Some(mut payload) = action {
            payload["sessionId"] = json!(self.session.trim());
            payload["revision"] = state["revision"].clone();
            self.pending = true;
            api.genesis_research(Some(payload));
        }
    }
}

#[test]
fn genesis_research_current_session_never_changes_authorization_or_draft() {
    let mut ui = GenesisResearch::default();
    ui.session = "typed".into();
    for id in ["", "default", "inspector", "a.b", "a:b", "a/b", " a", "中文", &"x".repeat(129)] {
        ui.set_current_session(Some(id));
        assert!(ui.current_session.is_none());
    }
    assert!(GenesisResearch::valid_session(&"x".repeat(128)));
    ui.set_current_session(Some("desktop-live_42"));
    assert_eq!(ui.current_session.as_deref(), Some("desktop-live_42"));
    assert_eq!(ui.session, "typed");
    assert!(!ui.pending && ui.state.is_none());
    ui.receive(Ok(json!({"ok":true,"state":{"enabled":true,"sessionId":"bound","mode":"energy","revision":1}})));
    ui.set_current_session(Some("other"));
    assert_eq!(ui.session, "bound");
    ui.set_current_session(None);
    assert!(ui.current_session.is_none());
    assert_eq!(ui.session, "bound");
}

#[test]
fn genesis_research_clears_private_text_on_scope_changes_and_errors() {
    let mut ui = GenesisResearch::default();
    let snapshot = |session: &str, mode: &str| {
        Ok(json!({"ok":true,"state":{
            "sessionId":session, "revision":1, "mode":mode, "enabled":true
        }}))
    };
    ui.receive(snapshot("a", "energy"));
    ui.query = "original".into();
    ui.receive(snapshot("a", "energy"));
    assert_eq!(ui.query, "original");
    ui.receive(snapshot("a", "tray"));
    assert!(ui.query.is_empty());
    ui.correction = "PRIVATE".into();
    ui.receive(snapshot("b", "tray"));
    assert!(ui.correction.is_empty());
    ui.query = "private".into();
    ui.receive(Err("offline".into()));
    assert!(ui.query.is_empty() && ui.session.is_empty() && ui.state.is_none());
}

#[derive(Debug, Clone)]
pub struct EchoV3ObservatoryState {
    pub research: GenesisResearch,
    pub loaded: bool,
    pub loading: bool,
    pub snapshot: Option<Value>,
    pub last_error: Option<String>,
    pub recall_query: String,
    pub recall_stage: String,
    pub recall_route: String,
    pub recall_busy: bool,
    pub recall_result: Option<Value>,
    pub action_busy: bool,
    pub action_message: Option<String>,
    pub genesis_busy: bool,
    pub genesis_message: Option<String>,
    pub genesis_report: Option<Value>,
    // ── ECHO v3.1 脏库治理与元认知状态 ──
    pub v31_loading: bool,
    pub v31_overview: Option<EchoV31OverviewResponse>,
    pub v31_error: Option<String>,
    pub v31_busy: bool,
    pub v31_message: Option<String>,
    pub v31_scan_samples: Vec<Value>,
    pub v31_cond_mo_id: String,
    pub v31_cond_not_applicable: String,
    pub v31_cond_note: String,
    // ── ECHO v3.1.1 高配向量底座升级状态 (512d / 1024d) ──
    pub embedder_loading: bool,
    pub embedder_status: Option<EchoEmbedderStatusResponse>,
    pub embedder_error: Option<String>,
    pub embedder_busy: bool,
    pub embedder_message: Option<String>,
    pub embedder_use_mirror: bool,
    pub last_embedder_poll: Instant,
    // ── ECHO v4.2 Isotropy 软白化 + GeneVault 离线进化事务仓状态 ──
    pub v4_gov_loading: bool,
    pub v4_governance: Option<EchoV4GovernanceBundle>,
    pub v4_gov_error: Option<String>,
    pub v4_vault_busy: bool,
    pub v4_vault_message: Option<String>,
}

impl Default for EchoV3ObservatoryState {
    fn default() -> Self {
        Self {
            loaded: false,
            loading: false,
            snapshot: None,
            last_error: None,
            recall_query: String::new(),
            recall_stage: "auto".to_string(),
            recall_route: "adaptive".to_string(),
            recall_busy: false,
            recall_result: None,
            action_busy: false,
            action_message: None,
            genesis_busy: false,
            research: GenesisResearch::default(),
            genesis_message: None,
            genesis_report: None,
            v31_loading: false,
            v31_overview: None,
            v31_error: None,
            v31_busy: false,
            v31_message: None,
            v31_scan_samples: Vec::new(),
            v31_cond_mo_id: String::new(),
            v31_cond_not_applicable: String::new(),
            v31_cond_note: String::new(),
            embedder_loading: false,
            embedder_status: None,
            embedder_error: None,
            embedder_busy: false,
            embedder_message: None,
            embedder_use_mirror: true,
            last_embedder_poll: Instant::now() - Duration::from_secs(10),
            v4_gov_loading: false,
            v4_governance: None,
            v4_gov_error: None,
            v4_vault_busy: false,
            v4_vault_message: None,
        }
    }
}

impl EchoV3ObservatoryState {
    /// 判断向量底座是否处于后台下载或增量建窗活跃态。
    pub fn is_embedder_job_active(&self) -> bool {
        self.embedder_status.as_ref().is_some_and(|st| {
            st.download.state.eq_ignore_ascii_case("downloading") || st.build_job.running
        })
    }

    /// 活跃下载/建窗期间每 1.8 秒触发一次短轮询刷新。
    pub fn should_poll_embedder_status(&mut self) -> bool {
        if !self.is_embedder_job_active() {
            return false;
        }
        if self.last_embedder_poll.elapsed() >= Duration::from_millis(1800) {
            self.last_embedder_poll = Instant::now();
            return true;
        }
        false
    }
}

fn format_embedder_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if (bytes as f64) >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if (bytes as f64) >= KB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn route_label(role: Option<&str>, degraded: bool) -> &'static str {
    match role {
        Some("off") => "跳过向量",
        Some(_) if degraded => "语义检索不可用",
        Some("proposal") => "语义只补充候选",
        Some("hybrid") => "语义参与排序",
        _ => "未报告向量用途",
    }
}

pub fn render_echo_v3_observatory_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    render_event_world_sidecar(ui, state);
    let tp = active_palette();

    if !state.echo_v3.loaded && !state.echo_v3.loading {
        state.echo_v3.loaded = true;
        state.echo_v3.loading = true;
        state.echo_v3.v31_loading = true;
        state.echo_v3.embedder_loading = true;
        state.echo_v3.v4_gov_loading = true;
        api.fetch_echo_v3_observatory();
        api.fetch_echo_v31_overview();
        api.fetch_echo_embedder_status();
        api.fetch_echo_v4_governance();
        state.echo_v3.research.refresh(api);
    }

    ScrollArea::vertical()
        .id_salt("echo_v3_observatory_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // ── 顶部哲学横幅 + 刷新 ───────────────────────────────────────────
            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("ECHO   /   记忆观测台")
                                .font(FontId::new(15.5, crate::theme::font_family_bold()))
                                .color(tp.text_primary),
                        );
                        ui.label(
                            RichText::new("查看本次启动以来的记忆活动，核对每条线索的来源。")
                                .size(type_scale::CAPTION)
                                .color(tp.text_secondary),
                        );
                    });
                    ui.scope(|ui| {
                        let any_loading = state.echo_v3.loading
                            || state.echo_v3.v31_loading
                            || state.echo_v3.embedder_loading
                            || state.echo_v3.v4_gov_loading;
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            if any_loading { "同步中..." } else { "刷新观测态" },
                            tp.accent_primary,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !any_loading
                        {
                            state.echo_v3.loading = true;
                            state.echo_v3.v31_loading = true;
                            state.echo_v3.embedder_loading = true;
                            state.echo_v3.v4_gov_loading = true;
                            api.fetch_echo_v3_observatory();
                            api.fetch_echo_v31_overview();
                            api.fetch_echo_embedder_status();
                            api.fetch_echo_v4_governance();
                            state.echo_v3.research.refresh(api);
                        }
                    });
                });

                if let Some(err) = &state.echo_v3.last_error {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("观测接口提示：{err}"))
                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                            .color(tp.semantic_err),
                    );
                }
                if let Some(msg) = &state.echo_v3.action_message {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(msg)
                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                            .color(tp.semantic_ok),
                    );
                }
            });

            ui.add_space(10.0);

            let snap = state.echo_v3.snapshot.clone();
            let status = snap.as_ref().and_then(|v| v.get("status"));
            let counters = status.and_then(|s| s.get("counters"));
            let fit_counts = status.and_then(|s| s.get("fitness"));
            let fitness_obj = snap.as_ref().and_then(|v| v.get("fitness"));
            let darwin_obj = snap.as_ref().and_then(|v| v.get("darwin"));
            let traces_arr = snap
                .as_ref()
                .and_then(|v| v.get("traces"))
                .and_then(|t| t.get("traces"))
                .and_then(|a| a.as_array());

            // ── 1. 六格 KPI 神经遥测概览 ───────────────────────────────────────
            let l0_cnt = counters.and_then(|c| c.get("l0ShortCircuits")).and_then(Value::as_u64).unwrap_or(0);
            let l1_cnt = counters.and_then(|c| c.get("l1Recalls")).and_then(Value::as_u64).unwrap_or(0);
            let l2_cnt = counters.and_then(|c| c.get("l2DeepRecalls")).and_then(Value::as_u64).unwrap_or(0);
            let abstain_cnt = counters.and_then(|c| c.get("cragAbstain")).and_then(Value::as_u64).unwrap_or(0);
            let total_cnt = counters.and_then(|c| c.get("totalRecalls")).and_then(Value::as_u64).unwrap_or(0);
            let dedup_cnt = counters.and_then(|c| c.get("dedupedByActivePtrs")).and_then(Value::as_u64).unwrap_or(0);
            let cold_in_cnt = counters.and_then(|c| c.get("coldPageIns")).and_then(Value::as_u64).unwrap_or(0);
            let l0_pool_cnt = fit_counts.and_then(|f| f.get("l0Reflex")).and_then(Value::as_u64).unwrap_or(0);
            let l2_pool_cnt = fit_counts.and_then(|f| f.get("l2Dormant")).and_then(Value::as_u64).unwrap_or(0);
            let abs_pct = if total_cnt > 0 { (abstain_cnt * 100) / total_cnt } else { 0 };

            if counters.is_some() {
                let kpis = [
                    ("L0 规则直达", format!("{l0_cnt}"), "无需深入搜索", tp.semantic_ok),
                    ("L1 快速检索", format!("{l1_cnt}"), "按主题找线索", tp.accent_primary),
                    ("L2 深入检索", format!("{l2_cnt}"), "按需 ONNX 精排", tp.accent_secondary),
                    ("暂不推送", format!("{abstain_cnt} ({abs_pct}%)"), "证据不足", tp.semantic_warn),
                    ("换气", format!("{dedup_cnt} / {cold_in_cnt}"), "去重与回页申请", tp.semantic_info),
                    ("置顶 / 休眠", format!("{l0_pool_cnt} / {l2_pool_cnt}"), "主动推送状态", tp.accent_highlight),
                ];
                let available=ui.available_width();
                let count=if available >= 996.0 {6} else if available>=500.0 {3} else {2};
                for row in kpis.chunks(count) {
                    ui.columns(count, |cols| {
                        for (col,(title,val,sub,ink)) in cols.iter_mut().zip(row.iter()) {
                            Frame::NONE.fill(palette::with_alpha(tp.surface_2,222))
                                .stroke(Stroke::new(1.0_f32,palette::with_alpha(*ink,82)))
                                .corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(10,8))
                                .show(col,|ui|{
                                    ui.set_min_width(ui.available_width().max(0.));
                                    ui.label(RichText::new(*title).size(type_scale::CAPTION).color(tp.text_secondary));
                                    ui.label(RichText::new(val.as_str()).font(FontId::new(17.0,crate::theme::font_family_bold())).color(*ink));
                                    ui.label(RichText::new(*sub).size(crate::theme::scaled_px(type_scale::CAPTION)).color(tp.text_secondary));
                                });
                        }
                    });
                    ui.add_space(8.0);
                }
            } else {
                ui.label(RichText::new("暂未收到 Core 的统计数据").size(type_scale::CAPTION).color(tp.text_secondary));
            }
            ui.add_space(4.0);

            // One shot only. Changing the query or policy must invalidate the old receipt.
            let mut open_request:Option<(String,Option<String>)>=None;
            themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
                render_section_title(ui, IconKind::SearchEcho, "它为什么想起这件事？", tp.accent_secondary, elapsed);
                ui.add_space(6.0);
                let busy=state.echo_v3.recall_busy;
                ui.add_enabled_ui(!busy, |ui| {
                    let mut run=false;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing=vec2(8.0,6.0);
                        let query_width=(ui.available_width()-132.0).clamp(144.0,540.0);
                        let resp=ui.add(egui::TextEdit::singleline(&mut state.echo_v3.recall_query)
                            .desired_width(query_width)
                            .hint_text("上次说的放映会，几点签到？"));
                        if resp.changed(){state.echo_v3.recall_result=None;}
                        run=resp.lost_focus() && ui.input(|i|i.key_pressed(egui::Key::Enter));
                        run |= action_pill_button(ui, Some(IconKind::SearchEcho),
                            if busy {"检索中..."} else {"试一次"},tp.accent_primary,true,elapsed).clicked();
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui|{
                        ui.label(RichText::new("检索范围").size(type_scale::CAPTION).color(tp.text_secondary));
                        for (code,label) in [("auto","自动选择"),("L0","只查规则"),("L2","深入检索")] {
                            let active=state.echo_v3.recall_stage==code;
                            if ui.selectable_label(active,label).clicked() && !active {
                                state.echo_v3.recall_stage=code.to_owned();
                                state.echo_v3.recall_result=None;
                            }
                        }
                    });
                    let rules_only=state.echo_v3.recall_stage=="L0";
                    if !rules_only {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("向量的作用").size(type_scale::CAPTION).color(tp.text_secondary));
                            for (code,label) in [("adaptive","按证据决定"),("proposal","只补充候选"),("lexical","不用向量"),("hybrid","参与排序")] {
                                let active=state.echo_v3.recall_route==code;
                                if ui.selectable_label(active,label).clicked() && !active {
                                    state.echo_v3.recall_route=code.to_owned();
                                    state.echo_v3.recall_result=None;
                                }
                            }
                        });
                    }
                    let hint=match (rules_only,state.echo_v3.recall_route.as_str()) {
                        (true,_) => "只检查已知的精确规则。",
                        (_,"proposal") => "让语义检索补充可能遗漏的片段，按原文证据排序。",
                        (_,"lexical") => "不查向量。适合核对文件名、版本号和端口。",
                        (_,"hybrid") => "按关键词、向量和账本联合排序，便于对照。",
                        _ if state.echo_v3.recall_stage=="L2" => "深入检索允许语义参与排序。",
                        _ => "原文信息充分时跳过向量查询，模糊表达可以借助语义匹配。",
                    };
                    ui.label(RichText::new(hint).size(type_scale::CAPTION).color(tp.text_secondary));
                    if run && !busy && !state.echo_v3.recall_query.trim().is_empty() {
                        state.echo_v3.recall_busy=true;
                        state.echo_v3.recall_result=None;
                        state.echo_v3.last_error=None;
                        api.run_echo_v3_recall(state.echo_v3.recall_query.trim().to_string(),
                            state.echo_v3.recall_stage.clone(), if rules_only {"lexical".into()} else {state.echo_v3.recall_route.clone()});
                    }
                });
                if let Some(res)=&state.echo_v3.recall_result {
                    let read=|key:&str| res.pointer(key).and_then(Value::as_str);
                    let stage=read("/stage").unwrap_or("—");
                    let verdict=read("/verdict").unwrap_or("—");
                    let partial=res.get("timedOut").and_then(Value::as_bool)==Some(true)
                        || stage=="DEGRADED" || res.get("ok").and_then(Value::as_bool)==Some(false);
                    let confirmed=!partial && verdict=="high" && res.get("abstained").and_then(Value::as_bool)!=Some(true);
                    let role=read("/channels/vector/role").or_else(||read("/trace/vectorRole"));
                    let degraded=res.pointer("/channels/vector/degraded").and_then(Value::as_bool)==Some(true);
                    let flagged = confirmed && res.get("results").and_then(Value::as_array)
                        .is_some_and(|rows| rows.iter().any(|row| row.get("answerCaution").and_then(Value::as_str).is_some()));
                    let summary=if partial { "检索未完成" } else if flagged { "已找到原文，部分关系待核实" }
                        else if confirmed { "已找到相关原文" }
                        else if verdict=="ambiguous" { "待核实，仅显示门牌" } else { "证据不足，暂不推送" };
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui|{
                        render_chip_badge(ui,summary,if confirmed && !flagged {tp.semantic_ok} else {tp.semantic_warn});
                        render_chip_badge(ui,stage,tp.accent_secondary);
                        render_chip_badge(ui,route_label(role,degraded),tp.accent_primary);
                        if let Some(ms)=res.get("ms").and_then(Value::as_f64) {
                            render_chip_badge(ui,&format!("{ms:.0} ms"),tp.text_secondary);
                        }
                    });
                    if let Some(reason)=read("/error").or_else(||read("/abstainReason")).or_else(||read("/crag/verificationHint")){
                        ui.label(RichText::new(reason).size(type_scale::CAPTION).color(tp.text_secondary));
                    }
                    if let Some(items)=res.get("results").and_then(Value::as_array) {
                        for (i,item) in items.iter().take(5).enumerate() {
                            let ptr=item.get("ptr").and_then(Value::as_str).unwrap_or("");
                            let sid=item.get("echoSourceId").or_else(||item.get("sourceId")).and_then(Value::as_str);
                            let snip=item.get("snippet").or_else(||item.get("text")).and_then(Value::as_str).unwrap_or("");
                            let body=confirmed && !snip.is_empty() && item.get("hintOnly").and_then(Value::as_bool)!=Some(true);
                            ui.add_space(6.0);
                            Frame::NONE.fill(palette::with_alpha(tp.surface_1,216))
                                .stroke(Stroke::new(1.0_f32,palette::with_alpha(tp.accent_primary,52)))
                                .corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12,9))
                                .show(ui, |ui| {
                                    ui.set_min_width((ui.available_width()-4.).max(0.));
                                    ui.horizontal_wrapped(|ui|{
                                        ui.label(RichText::new(format!("{:02}   {ptr}",i+1)).size(type_scale::CAPTION).color(tp.accent_primary));
                                        if (ptr.starts_with("v4log:") || ptr.starts_with("log:") || ptr.starts_with("idx:"))
                                            && micro_pill_button(ui,"核对原文",tp.accent_secondary,false).clicked() {
                                            open_request=Some((ptr.to_owned(),sid.map(str::to_owned)));
                                        }
                                    });
                                    if let Some(sid)=sid {
                                        let recorded = item.get("t").and_then(Value::as_str).unwrap_or("");
                                        // A record timestamp is not an answer to a time question.
                                        let label = if body && !recorded.is_empty() {
                                            format!("来源 {sid}   ·   记录于 {recorded}")
                                        } else {
                                            format!("来源 {sid}")
                                        };
                                        ui.label(RichText::new(label).size(crate::theme::scaled_px(type_scale::CAPTION)).color(tp.text_secondary));
                                    }
                                    if body {
                                        if item.get("answerCaution").and_then(Value::as_str).is_some() {
                                            let note = item.get("verificationHint").and_then(Value::as_str)
                                                .unwrap_or("请在原文中核对关系");
                                            ui.label(RichText::new(format!("待核实  ·  {note}"))
                                                .size(type_scale::CAPTION).color(tp.semantic_warn));
                                        }
                                        ui.label(RichText::new(snip.chars().take(260).collect::<String>())
                                            .size(type_scale::CAPTION).color(tp.text_primary));
                                    }
                                });
                        }
                    }
                }
            });
            if let Some((ptr,sid))=open_request {
                state.echo_sub_tab=super::EchoSubTab::Search;
                state.open_echo_evidence(api,ptr,sid);
            }
            ui.add_space(10.0);

            // ── 3. 微观适应度生态位双栏（L0 金牌池 | L2 休眠池） ──────────────
            let l0_items = fitness_obj
                .and_then(|f| f.get("l0Reflex"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let l2_items = fitness_obj
                .and_then(|f| f.get("l2Dormant"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(tp.semantic_ok), |ui| {
                    render_section_title(ui, IconKind::Sparkles, &format!("L0 金牌记忆池 ({})", l0_items.len()), tp.semantic_ok, elapsed);
                    ui.add_space(6.0);
                    if l0_items.is_empty() {
                        ui.label(RichText::new("暂无置顶规则。查看原文不会更改推送级别。").size(type_scale::CAPTION).color(tp.text_muted));
                    } else {
                        for it in l0_items.iter().take(8) {
                            let id = it.get("id").and_then(Value::as_str).unwrap_or("-").to_string();
                            let fval = it.get("fitness").and_then(Value::as_f64).unwrap_or(0.0);
                            let wins = it.get("wins").and_then(Value::as_u64).unwrap_or(0);
                            ui.horizontal(|ui| {
                                let id_line = format!("{id}  (f={fval:.2}, 胜={wins})");
                                let id_w = (ui.available_width() - 72.0).max(56.0);
                                ui.scope(|ui| {
                                    ui.set_max_width(id_w);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&id_line)
                                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                                .color(tp.text_primary),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&id_line);
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if micro_pill_button(ui, "休眠", tp.text_muted, false).clicked()
                                        && !state.echo_v3.action_busy
                                    {
                                        state.echo_v3.action_busy = true;
                                        api.confirm_echo_v3_fitness_action(id.clone(), "dormant".to_string());
                                    }
                                });
                            });
                        }
                    }
                });

                themed_glass_card(&mut cols[1], Some(tp.accent_highlight), |ui| {
                    render_section_title(ui, IconKind::Layers, &format!("L2 休眠降噪池 ({})", l2_items.len()), tp.accent_highlight, elapsed);
                    ui.add_space(6.0);
                    if l2_items.is_empty() {
                        ui.label(RichText::new("暂无沉降休眠的噪声记忆").size(type_scale::CAPTION).color(tp.text_muted));
                    } else {
                        for it in l2_items.iter().take(8) {
                            let id = it.get("id").and_then(Value::as_str).unwrap_or("-").to_string();
                            let fval = it.get("fitness").and_then(Value::as_f64).unwrap_or(0.0);
                            let miss = it.get("missStreak").and_then(Value::as_u64).unwrap_or(0);
                            ui.horizontal(|ui| {
                                let id_line = format!("{id}  (f={fval:.2}, 忽略={miss})");
                                let id_w = (ui.available_width() - 92.0).max(56.0);
                                ui.scope(|ui| {
                                    ui.set_max_width(id_w);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&id_line)
                                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                                .color(tp.text_primary),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&id_line);
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if micro_pill_button(ui, "一键唤醒", tp.semantic_ok, false).clicked()
                                        && !state.echo_v3.action_busy
                                    {
                                        state.echo_v3.action_busy = true;
                                        api.confirm_echo_v3_fitness_action(id.clone(), "wake".to_string());
                                    }
                                });
                            });
                        }
                    }
                });
            });

            ui.add_space(10.0);

            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                render_section_title(ui, IconKind::VitalPulse, "记忆检索对照实验", tp.accent_primary, elapsed);
                ui.label("仅用内置开发题对照原查询与符号扩展。不会读取个人记忆或启用新策略。");
                ui.horizontal_wrapped(|ui| {
                    if state.echo_v3.genesis_busy {
                        ui.spinner();
                        ui.label("正在获取实验报告…");
                    } else {
                        for (label, run) in [("运行对照实验", true), ("查看上次报告", false)] {
                            if micro_pill_button(ui, label, tp.accent_primary, false).clicked() {
                                state.echo_v3.genesis_busy = true;
                                state.echo_v3.genesis_message = None;
                                api.genesis_report(run);
                                break;
                            }
                        }
                    }
                });
                if let Some(msg) = &state.echo_v3.genesis_message {
                    ui.colored_label(tp.semantic_warn, msg);
                }
                if let Some(report) = &state.echo_v3.genesis_report {
                    render_genesis_report(ui, report);
                }
            });
            ui.add_space(10.0);

            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                render_section_title(ui, IconKind::VitalPulse, "会话级记忆检索纠偏", tp.accent_primary, elapsed);
                state.echo_v3.research.render(ui, api);
            });
            ui.add_space(10.0);

            // ── 4. Darwin-ECHO 权重竞争进化实验室 ──────────────────────────────
            themed_glass_card(ui, Some(tp.accent_primary), |ui| {
                let gen = darwin_obj.and_then(|d| d.get("generation")).and_then(Value::as_u64).unwrap_or(0);
                let src = darwin_obj.and_then(|d| d.get("source")).and_then(Value::as_str).unwrap_or("default");
                let mut auto_weekly = darwin_obj
                    .and_then(|d| d.get("policy"))
                    .and_then(|p| p.get("autoWeeklyEnabled"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);

                render_section_title(ui, IconKind::VitalPulse, &format!("Darwin-ECHO 权重竞争进化实验室 · Gen #{gen} ({src})"), tp.accent_primary, elapsed);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
                    if crate::ui_kit::toggle_pill_switch(
                        ui,
                        &mut auto_weekly,
                        "每周空闲自动进化（默认关闭，强脱敏上限 20 题）",
                        tp.accent_primary,
                    )
                    .changed()
                        && !state.echo_v3.action_busy
                    {
                        state.echo_v3.action_busy = true;
                        api.echo_v3_darwin_action(
                            "/api/echo/darwin/policy",
                            json!({ "autoWeeklyEnabled": auto_weekly }),
                        );
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        if state.echo_v3.action_busy { "执行中..." } else { "离线 6 代进化" },
                        tp.accent_primary,
                        true,
                        elapsed,
                    )
                    .clicked()
                        && !state.echo_v3.action_busy
                    {
                        state.echo_v3.action_busy = true;
                        api.echo_v3_darwin_action(
                            "/api/echo/darwin/evolve",
                            json!({ "generations": 6, "withLlmJudge": false }),
                        );
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "一键回滚上一代",
                        tp.semantic_warn,
                        false,
                        elapsed,
                    )
                    .clicked()
                        && !state.echo_v3.action_busy
                    {
                        state.echo_v3.action_busy = true;
                        api.echo_v3_darwin_action("/api/echo/darwin/rollback", json!({}));
                    }
                });
            });

            ui.add_space(10.0);

            // ── 4.5 ECHO v4.2 · Isotropy 软白化健康卡 + GeneVault 离线进化事务仓 ──
            render_echo_v4_isotropy_and_vault_cards(ui, api, state, elapsed);

            ui.add_space(10.0);

            // ── 5. ECHO v3.1 · 脏库治理与元认知三卡 ───────────────────────────
            render_echo_v31_governance_cards(ui, api, state, elapsed);

            ui.add_space(10.0);

            // ── 5.5 向量底座升级（512d 轻量 / 1024d Qwen3-0.6B 旗舰） ──────────
            render_echo_embedder_upgrade_card(ui, api, state, elapsed);

            ui.add_space(10.0);

            // ── 6. 最近反射弧决策流（echo_trace） ──────────────────────────────
            themed_glass_card(ui, Some(tp.semantic_info), |ui| {
                render_section_title(ui, IconKind::RefreshSync, "最近反射弧决策流 (echo_trace)", tp.semantic_info, elapsed);
                ui.add_space(6.0);
                match traces_arr {
                    Some(arr) if !arr.is_empty() => {
                        for tr in arr.iter().take(12) {
                            let stg = tr.get("stage").and_then(Value::as_str).unwrap_or("-");
                            let vd = tr.get("verdict").and_then(Value::as_str).unwrap_or("-");
                            let qp = tr.get("queryPreview").and_then(Value::as_str).unwrap_or("");
                            let ms = tr.get("ms").and_then(Value::as_u64).unwrap_or(0);
                            let rc = tr.get("returnedCount").and_then(Value::as_u64).unwrap_or(0);
                            ui.horizontal(|ui| {
                                render_chip_badge(ui, stg, tp.accent_primary);
                                render_chip_badge(ui, vd, if vd == "high" { tp.semantic_ok } else { tp.text_muted });
                                ui.label(RichText::new(qp.chars().take(64).collect::<String>()).size(type_scale::CAPTION).color(tp.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(format!("{ms}ms · 命中 {rc}")).size(crate::theme::scaled_px(type_scale::CAPTION)).color(tp.text_muted));
                                });
                            });
                        }
                    }
                    _ => {
                        ui.label(RichText::new("暂无反射弧决策流记录，可在上方点击「透视测试」或在对话中自然触发。").size(type_scale::CAPTION).color(tp.text_muted));
                    }
                }
            });
        });
}

/// 从实时 `echo_last_turn_receipt` 或 `/api/echo/kernel/recall` 结果中提取真实只读 `eventDiagnostics`。
/// 遵循诚实原则：当 `available != true` 或没有任何结构化诊断字段时返回 `None`，绝不伪造静态装饰文本。
fn extract_event_world_diagnostics(state: &PanelsState) -> Option<&Value> {
    if let Some(receipt) = state.echo_last_turn_receipt.as_ref() {
        let available = receipt
            .get("available")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if available {
            if let Some(diag) = receipt.get("eventDiagnostics").filter(|v| v.is_object()) {
                return Some(diag);
            }
        }
    }
    state
        .echo_v3
        .recall_result
        .as_ref()
        .and_then(|v| v.get("eventDiagnostics"))
        .filter(|v| v.is_object())
}

fn format_lag_interval(lag: Option<&Value>) -> String {
    let Some(arr) = lag.and_then(Value::as_array) else {
        return "未定".to_string();
    };
    if arr.len() != 2 {
        return "未定".to_string();
    }
    let fmt_bound = |v: &Value| -> String {
        if v.is_null() {
            "无界".to_string()
        } else if let Some(n) = v.as_i64() {
            format!("{n}s")
        } else if let Some(f) = v.as_f64() {
            format!("{f:.1}s")
        } else {
            "未定".to_string()
        }
    };
    let [a0, a1] = arr.as_slice() else {
        return "未定".to_string();
    };
    format!("[{}, {}]", fmt_bound(a0), fmt_bound(a1))
}

fn format_causal_bounds_summary(bounds: &Value) -> String {
    if let Some(obj) = bounds.as_object() {
        let lower = obj.get("lower").or_else(|| obj.get("lo"));
        let upper = obj.get("upper").or_else(|| obj.get("hi"));
        let fmt_num = |v: Option<&Value>| -> String {
            match v {
                None => "未提供".to_string(),
                Some(x) if x.is_null() => "null(不可辨识)".to_string(),
                Some(x) => {
                    if let Some(f) = x.as_f64() {
                        format!("{f:.3}")
                    } else if let Some(s) = x.as_str() {
                        s.to_string()
                    } else {
                        x.to_string()
                    }
                }
            }
        };
        let mut parts = Vec::new();
        if lower.is_some() || upper.is_some() {
            parts.push(format!("尖界 [{}, {}]", fmt_num(lower), fmt_num(upper)));
        }
        if let Some(st) = obj
            .get("status")
            .or_else(|| obj.get("state"))
            .and_then(Value::as_str)
        {
            parts.push(format!("态:{st}"));
        }
        if let Some(warn) = obj
            .get("warning")
            .or_else(|| obj.get("reason"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            parts.push(warn.to_string());
        }
        if !parts.is_empty() {
            return parts.join(" · ");
        }
    }
    bounds.to_string().chars().take(96).collect()
}

fn format_demand_summary(demand: &Value) -> Option<String> {
    let obj = demand.as_object()?;
    let mut tags: Vec<String> = Vec::new();
    if obj.get("temporal").and_then(Value::as_bool) == Some(true)
        || obj
            .get("temporal")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    {
        tags.push("时序约束".to_string());
    }
    if obj.get("neg").and_then(Value::as_bool) == Some(true) {
        tags.push("否定范围".to_string());
    }
    if let Some(edges) = obj.get("edges").and_then(Value::as_array) {
        if !edges.is_empty() {
            tags.push(format!("顺序边 {}", edges.len()));
        }
    }
    if let Some(rel) = obj.get("relation").and_then(Value::as_str) {
        if !rel.is_empty() {
            tags.push(format!("关系:{rel}"));
        }
    }
    if let Some(proj) = obj.get("projection").and_then(Value::as_str) {
        if !proj.is_empty() {
            tags.push(format!("投影:{proj}"));
        }
    }
    if let Some(q) = obj.get("q").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        let preview: String = q.chars().take(36).collect();
        if tags.is_empty() {
            return Some(format!("提问投影「{preview}」"));
        }
        return Some(format!("{} · 「{preview}」", tags.join(" / ")));
    }
    if tags.is_empty() {
        None
    } else {
        Some(tags.join(" / "))
    }
}

fn render_event_world_sidecar(ui: &mut Ui, state: &PanelsState) {
    let tp = active_palette();
    let caption_px = crate::theme::scaled_px(type_scale::CAPTION);
    let diag_opt = extract_event_world_diagnostics(state);

    let slot = ui.painter().add(egui::Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin {
            left: 15,
            right: 12,
            top: 9,
            bottom: 9,
        })
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(180.0));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(bold_text(
                    "ECHO 4.5 事件世界旁注",
                    caption_px,
                    tp.accent_secondary,
                ));
                render_chip_badge(ui, "只读诊断 Sidecar", tp.accent_secondary);
                ui.label(
                    RichText::new("只读观测，不改写原始召回排序")
                        .size(caption_px)
                        .color(tp.text_muted),
                );
            });
            ui.add_space(5.0);

            let Some(diag) = diag_opt else {
                ui.label(
                    RichText::new(
                        "本轮暂无可核验事件世界诊断（需先完成一轮带记忆检索的对话）",
                    )
                    .size(caption_px)
                    .color(tp.text_muted),
                );
                return;
            };

            let scope = diag
                .get("scope")
                .and_then(Value::as_str)
                .unwrap_or("unresolved");
            let annotations = diag
                .get("annotations")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let causal_bounds = diag.get("causalBounds").filter(|v| !v.is_null());
            let demand_summary = diag.get("demand").and_then(format_demand_summary);

            if annotations.is_empty() && causal_bounds.is_none() && demand_summary.is_none() {
                ui.label(
                    RichText::new(
                        "本轮暂无可核验事件世界诊断（需先完成一轮带记忆检索的对话）",
                    )
                    .size(caption_px)
                    .color(tp.text_muted),
                );
                return;
            }

            let scope_col = if scope == "feasible" {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 4.0);
                render_chip_badge(ui, &format!("世界范围 · {scope}"), scope_col);
                render_chip_badge(
                    ui,
                    &format!("STN 注解 {} 对", annotations.len()),
                    tp.accent_primary,
                );
                if let Some(cb) = causal_bounds {
                    render_chip_badge(
                        ui,
                        &format!("因果尖界 · {}", format_causal_bounds_summary(cb)),
                        tp.accent_highlight,
                    );
                }
                if let Some(dm) = demand_summary {
                    render_chip_badge(ui, &format!("Demand · {dm}"), tp.semantic_info);
                }
            });

            if !annotations.is_empty() {
                ui.add_space(5.0);
                for ann in annotations.iter().take(4) {
                    let left = ann.get("left").and_then(Value::as_str).unwrap_or("-");
                    let right = ann.get("right").and_then(Value::as_str).unwrap_or("-");
                    let order = ann.get("order").and_then(Value::as_str).unwrap_or("omitted");
                    let identity = ann
                        .get("identity")
                        .and_then(Value::as_str)
                        .unwrap_or("omitted");
                    let lag_str = format_lag_interval(ann.get("lag"));
                    let id_col = match identity {
                        "same" => tp.semantic_ok,
                        "different" => tp.accent_highlight,
                        _ => tp.semantic_warn,
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(crate::ui_kit::mono_meta(
                            format!("{left} / {right}"),
                            caption_px,
                            tp.text_primary,
                        ));
                        ui.label(crate::ui_kit::mono_meta(
                            format!("STN 顺序:{order}"),
                            caption_px,
                            tp.accent_secondary,
                        ));
                        ui.label(crate::ui_kit::mono_meta(
                            format!("滞后:{lag_str}"),
                            caption_px,
                            tp.text_secondary,
                        ));
                        ui.label(crate::ui_kit::mono_meta(
                            format!("身份 SAT:{identity}"),
                            caption_px,
                            id_col,
                        ));
                    });
                }
            }
        });
    let rect = inner.response.rect;
    let bg = palette::mix_color(
        tp.surface_1,
        tp.accent_secondary,
        0.05,
        if tp.is_light { 240 } else { 205 },
    );
    ui.painter().set(
        slot,
        egui::Shape::Vec(vec![
            egui::Shape::rect_filled(rect, CornerRadius::same(6), bg),
            egui::Shape::rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 160)),
                StrokeKind::Inside,
            ),
            egui::Shape::rect_filled(
                egui::Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                CornerRadius::ZERO,
                tp.accent_secondary,
            ),
        ]),
    );
    ui.add_space(8.0);
}

fn render_echo_v31_governance_cards(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let v31 = state.echo_v3.v31_overview.clone().unwrap_or_default();
    let ver_label = if v31.version.is_empty() {
        "echo/3.1".to_string()
    } else {
        v31.version.clone()
    };

    // ── 卡片 5.1：脏库可逆自净 ────────────────────────────────────────────────
    themed_glass_card(ui, Some(tp.semantic_ok), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::ArkShield,
                "ECHO v3.1 脏库可逆自净",
                tp.semantic_ok,
                elapsed,
            );
            render_chip_badge(ui, &ver_label, tp.accent_primary);
            render_chip_badge(ui, "原话永不删除，隔离随时可逆", tp.semantic_ok);
        });
        ui.add_space(4.0);

        if let Some(err) = &state.echo_v3.v31_error {
            ui.label(
                RichText::new(format!("v3.1 接口提示：{err}"))
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.semantic_warn),
            );
            ui.add_space(4.0);
        }
        if let Some(msg) = &state.echo_v3.v31_message {
            ui.label(
                RichText::new(msg)
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.semantic_ok),
            );
            ui.add_space(4.0);
        }

        let hy = &v31.hygiene;
        let last_f = &hy.last_scan.findings;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let metrics = [
                (
                    "已隔离条目",
                    hy.quarantined_count,
                    "门牌原话永久保留",
                    tp.accent_primary,
                ),
                (
                    "注入面 (injection)",
                    hy.by_kind.injection,
                    &format!("最近扫描检出 {}", last_f.injection),
                    tp.semantic_err,
                ),
                (
                    "二手群聊转录",
                    hy.by_kind.secondhand_transcript,
                    &format!("最近扫描检出 {}", last_f.secondhand_transcript),
                    tp.semantic_warn,
                ),
                (
                    "重复《墨》",
                    hy.by_kind.duplicate_mo,
                    &format!("最近扫描检出 {}", last_f.duplicate_mo),
                    tp.accent_highlight,
                ),
            ];
            for (title, val, sub, col) in metrics {
                Frame::NONE
                    .fill(palette::with_alpha(tp.surface_1, 215))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 90)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_min_width(142.0);
                        ui.label(
                            RichText::new(title)
                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                .color(tp.text_muted),
                        );
                        ui.label(
                            RichText::new(format!("{val}"))
                                .font(FontId::new(16.0, crate::theme::font_family_bold()))
                                .color(col),
                        );
                        ui.label(
                            RichText::new(sub)
                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                .color(tp.text_secondary),
                        );
                    });
            }
        });

        ui.add_space(6.0);
        let scan_at = if hy.last_scan.at.is_empty() {
            "尚未扫描"
        } else {
            hy.last_scan.at.as_str()
        };
        ui.label(
            RichText::new(format!(
                "最近扫描：{} · 扫描行数 {} · 隔离仅影响主动召回，随时可一键恢复",
                scan_at, hy.last_scan.scanned_rows
            ))
            .size(crate::theme::scaled_px(type_scale::CAPTION))
            .color(tp.text_muted),
        );

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if action_pill_button(
                ui,
                Some(IconKind::SearchEcho),
                if state.echo_v3.v31_busy {
                    "处理中..."
                } else {
                    "扫描脏库"
                },
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && !state.echo_v3.v31_busy
            {
                state.echo_v3.v31_busy = true;
                state.echo_v3.v31_error = None;
                api.echo_v31_hygiene_scan();
            }

            if action_pill_button(
                ui,
                Some(IconKind::ArkShield),
                if state.echo_v3.v31_busy {
                    "处理中..."
                } else {
                    "一键可逆自净"
                },
                tp.semantic_ok,
                true,
                elapsed,
            )
            .clicked()
                && !state.echo_v3.v31_busy
            {
                state.echo_v3.v31_busy = true;
                state.echo_v3.v31_error = None;
                api.echo_v31_hygiene_purify(false);
            }

            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "一键恢复隔离",
                tp.semantic_warn,
                false,
                elapsed,
            )
            .clicked()
                && !state.echo_v3.v31_busy
            {
                state.echo_v3.v31_busy = true;
                state.echo_v3.v31_error = None;
                api.echo_v31_hygiene_restore_all();
            }
        });

        if !state.echo_v3.v31_scan_samples.is_empty() {
            ui.add_space(6.0);
            for sample in state.echo_v3.v31_scan_samples.iter().take(5) {
                let kind = sample
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("suspect");
                let ptr = sample
                    .get("ptr")
                    .or_else(|| sample.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("-");
                let snippet = sample.get("snippet").and_then(Value::as_str).unwrap_or("");
                ui.horizontal_wrapped(|ui| {
                    render_chip_badge(ui, kind, tp.semantic_warn);
                    ui.label(
                        RichText::new(format!(
                            "{ptr}  {}",
                            snippet.chars().take(72).collect::<String>()
                        ))
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                    );
                });
            }
        }
    });

    ui.add_space(10.0);

    // ── 卡片 5.2 & 5.3：条件级负路由 | 元认知盲区地图（双栏） ────────────────
    let cond_items = v31.conditions.items.clone();
    let cond_count = if v31.conditions.count > 0 {
        v31.conditions.count
    } else {
        cond_items.len() as u64
    };
    let cond_excluded = v31.conditions.recent_excluded_count;

    let blind_items = v31.blindspots.items.clone();
    let blind_open = v31.blindspots.open_count;
    let blind_resolved = v31.blindspots.resolved_count;

    ui.columns(2, |cols| {
        // 左栏：条件级负路由 (notApplicableWhen)
        themed_glass_card(&mut cols[0], Some(tp.semantic_warn), |ui| {
            ui.horizontal_wrapped(|ui| {
                render_section_title(
                    ui,
                    IconKind::Lock,
                    "条件级负路由 (notApplicableWhen)",
                    tp.semantic_warn,
                    elapsed,
                );
                render_chip_badge(ui, &format!("条件 {cond_count} 条"), tp.accent_primary);
                render_chip_badge(ui, &format!("拦截 {cond_excluded} 次"), tp.semantic_warn);
            });
            ui.add_space(6.0);

            // 精简挂载表单
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.echo_v3.v31_cond_mo_id)
                        .desired_width(88.0)
                        .hint_text("moId (如 100)"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut state.echo_v3.v31_cond_not_applicable)
                        .desired_width(190.0)
                        .hint_text("不适用条件，逗号分隔"),
                );
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.echo_v3.v31_cond_note)
                        .desired_width(180.0)
                        .hint_text("备注说明（可选）"),
                );
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if state.echo_v3.v31_busy {
                        "提交中..."
                    } else {
                        "挂载负路由"
                    },
                    tp.semantic_warn,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.echo_v3.v31_busy
                {
                    let parsed_id = state.echo_v3.v31_cond_mo_id.trim().parse::<i64>().ok();
                    let terms = parse_condition_terms(&state.echo_v3.v31_cond_not_applicable);
                    match parsed_id {
                        Some(mo_id) if mo_id > 0 && !terms.is_empty() => {
                            let note = state.echo_v3.v31_cond_note.trim().to_string();
                            state.echo_v3.v31_busy = true;
                            state.echo_v3.v31_error = None;
                            api.echo_v31_set_condition(mo_id, terms, Vec::new(), note);
                        }
                        Some(mo_id) if mo_id > 0 => {
                            state.echo_v3.v31_error = Some(
                                "请至少填写一个不适用条件（多个条件请用逗号分隔）".to_string(),
                            );
                        }
                        _ => {
                            state.echo_v3.v31_error =
                                Some("请输入有效的正整数 moId 后再挂载负路由".to_string());
                        }
                    }
                }
            });

            ui.add_space(8.0);
            if cond_items.is_empty() {
                ui.label(
                    RichText::new("暂无已挂载负路由条件，可在上方填入 moId 与不适用场景挂载。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            } else {
                for item in cond_items.iter().take(8) {
                    Frame::NONE
                        .fill(palette::with_alpha(tp.surface_1, 205))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.text_muted, 60)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "moId #{} · 规则 #{}",
                                        item.mo_id, item.id
                                    ))
                                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                                    .color(tp.accent_secondary),
                                );
                                for cond in item.not_applicable_when.iter().take(4) {
                                    render_chip_badge(
                                        ui,
                                        &format!("排除: {cond}"),
                                        tp.semantic_warn,
                                    );
                                }
                                for cond in item.applicable_when.iter().take(3) {
                                    render_chip_badge(ui, &format!("适用: {cond}"), tp.semantic_ok);
                                }
                            });
                            if !item.note.is_empty() {
                                ui.label(
                                    RichText::new(item.note.as_str())
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_secondary),
                                );
                            }
                        });
                    ui.add_space(4.0);
                }
            }
        });

        // 右栏：元认知盲区地图 (self_check)
        themed_glass_card(&mut cols[1], Some(tp.semantic_info), |ui| {
            ui.horizontal_wrapped(|ui| {
                render_section_title(
                    ui,
                    IconKind::EyeDejaVu,
                    "元认知盲区地图 (self_check)",
                    tp.semantic_info,
                    elapsed,
                );
                render_chip_badge(ui, &format!("待补齐 {blind_open}"), tp.semantic_warn);
                render_chip_badge(ui, &format!("已补齐 {blind_resolved}"), tp.semantic_ok);
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new("自动汇总高频 CRAG 弃权主题，帮助你快速识别并补齐知识库缺口。")
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            ui.add_space(6.0);

            if blind_items.is_empty() {
                ui.label(
                    RichText::new("当前无待补齐的知识盲区（高频弃权主题会自动汇入此处）。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            } else {
                for item in blind_items.iter().take(8) {
                    let is_resolved = item.status.eq_ignore_ascii_case("resolved");
                    Frame::NONE
                        .fill(palette::with_alpha(tp.surface_1, 205))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.text_muted, 60)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(item.topic.as_str())
                                                .size(type_scale::CAPTION)
                                                .color(tp.text_primary),
                                        );
                                        render_chip_badge(
                                            ui,
                                            if is_resolved {
                                                "已补齐"
                                            } else {
                                                "待补齐"
                                            },
                                            if is_resolved {
                                                tp.semantic_ok
                                            } else {
                                                tp.semantic_warn
                                            },
                                        );
                                    });
                                    let last_q = if item.last_queried_at.is_empty() {
                                        "-"
                                    } else {
                                        item.last_queried_at.as_str()
                                    };
                                    ui.label(
                                        RichText::new(format!(
                                            "弃权 {} 次 · 最近提问 {}",
                                            item.abstain_count, last_q
                                        ))
                                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                                        .color(tp.text_muted),
                                    );
                                    if !item.sample_queries.is_empty() {
                                        let preview = item
                                            .sample_queries
                                            .iter()
                                            .take(2)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(" / ");
                                        ui.label(
                                            RichText::new(format!(
                                                "例问：{}",
                                                preview.chars().take(80).collect::<String>()
                                            ))
                                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                                            .color(tp.text_secondary),
                                        );
                                    }
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !is_resolved
                                        && micro_pill_button(
                                            ui,
                                            "标记已补齐",
                                            tp.semantic_ok,
                                            false,
                                        )
                                        .clicked()
                                        && !state.echo_v3.v31_busy
                                    {
                                        state.echo_v3.v31_busy = true;
                                        state.echo_v3.v31_error = None;
                                        api.echo_v31_resolve_blindspot(item.topic.clone());
                                    }
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        });
    });
}

fn paint_embedder_progress_bar(ui: &mut Ui, frac: f32, accent: egui::Color32) {
    let tp = active_palette();
    let clamped = frac.clamp(0.0, 1.0);
    let bar_w = ui.available_width().max(120.0);
    let (track_r, _) = ui.allocate_exact_size(vec2(bar_w, 8.0), Sense::hover());
    if ui.is_rect_visible(track_r) {
        let p = ui.painter();
        p.rect_filled(
            track_r,
            CornerRadius::same(4),
            palette::with_alpha(tp.surface_0, 210),
        );
        let fill_w = if clamped > 0.0 {
            (track_r.width() * clamped).max(6.0).min(track_r.width())
        } else {
            0.0
        };
        if fill_w > 0.5 {
            let fill_r = egui::Rect::from_min_size(track_r.min, vec2(fill_w, track_r.height()));
            p.rect_filled(fill_r, CornerRadius::same(4), accent);
        }
        p.rect_stroke(
            track_r,
            CornerRadius::same(4),
            Stroke::new(0.75_f32, palette::with_alpha(tp.border_glass, 145)),
            StrokeKind::Inside,
        );
    }
}

fn render_echo_embedder_upgrade_card(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let status_opt = state.echo_v3.embedder_status.clone();

    themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Sparkles,
                "向量底座升级（512d 轻量 / 1024d Qwen3-0.6B 旗舰）",
                tp.accent_secondary,
                elapsed,
            );
            if let Some(st) = status_opt.as_ref().filter(|s| s.ok) {
                let active_lbl = if st.active_tier.is_empty() {
                    "bge-small-zh"
                } else {
                    st.active_tier.as_str()
                };
                let eff_lbl = if st.effective_search_tier.is_empty() {
                    active_lbl
                } else {
                    st.effective_search_tier.as_str()
                };
                render_chip_badge(ui, &format!("活跃档位: {active_lbl}"), tp.accent_primary);
                render_chip_badge(ui, &format!("实际热检索: {eff_lbl}"), tp.semantic_info);
                if st.recommended_tier == "qwen3-0.6b" {
                    render_chip_badge(ui, "硬件推荐旗舰", tp.semantic_ok);
                }
            } else {
                render_chip_badge(ui, "双库零覆盖共存", tp.text_muted);
            }
        });

        ui.add_space(4.0);
        ui.label(
            RichText::new("双 model_key 零覆盖共存 · 后台增量建窗零停机热过渡")
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );

        if let Some(err) = &state.echo_v3.embedder_error {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("向量底座提示：{err}"))
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.semantic_warn),
            );
        }
        if let Some(msg) = &state.echo_v3.embedder_message {
            ui.add_space(4.0);
            ui.label(
                RichText::new(msg)
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(tp.semantic_ok),
            );
        }

        let Some(st) = status_opt.as_ref().filter(|s| s.ok) else {
            ui.add_space(6.0);
            let hint = if state.echo_v3.embedder_loading {
                "正在读取本机向量底座状态与硬件推荐..."
            } else {
                "当前 Core 暂未响应 /api/echo/embedder/status（旧 Core 保持 512d bge-small-zh 兼容运行）。"
            };
            ui.label(
                RichText::new(hint)
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
            );
            return;
        };

        // 硬件与热过渡摘要行
        if let Some(hw) = st.hardware.as_ref() {
            ui.add_space(4.0);
            let gpu = hw
                .gpu_name
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(if hw.has_discrete_gpu {
                    "独立显卡"
                } else {
                    "核显 / CPU"
                });
            let ram = if hw.total_ram_gb > 0.0 {
                format!("{:.1} GB 内存", hw.total_ram_gb)
            } else {
                "内存未知".to_string()
            };
            let hot_note = if !st.effective_search_tier.is_empty()
                && st.effective_search_tier != st.active_tier
            {
                format!(
                    " · 零停机热过渡中（覆盖率达标前仍由 {} 兜底热检索）",
                    st.effective_search_tier
                )
            } else {
                String::new()
            };
            ui.label(
                RichText::new(format!(
                    "硬件画像：{gpu} · {ram} · 推荐档位 {}{}",
                    if st.recommended_tier.is_empty() {
                        "bge-small-zh"
                    } else {
                        st.recommended_tier.as_str()
                    },
                    hot_note
                ))
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
            );
        }

        // 双档详情卡片
        if !st.tiers.is_empty() {
            ui.add_space(8.0);
            let tier_count = st.tiers.len().min(2);
            if tier_count == 2 {
                ui.columns(2, |cols| {
                    for idx in 0..2 {
                        if let Some(tier) = st.tiers.get(idx) {
                            render_embedder_tier_tile(&mut cols[idx], st, tier);
                        }
                    }
                });
            } else {
                for tier in &st.tiers {
                    render_embedder_tier_tile(ui, st, tier);
                    ui.add_space(6.0);
                }
            }
        }

        // 下载进度条
        let is_downloading = st.download.state.eq_ignore_ascii_case("downloading");
        if is_downloading
            || (st.download.state.eq_ignore_ascii_case("error") && st.download.error.is_some())
        {
            ui.add_space(8.0);
            Frame::NONE
                .fill(palette::with_alpha(tp.surface_1, 215))
                .stroke(Stroke::new(
                    1.0_f32,
                    palette::with_alpha(
                        if is_downloading {
                            tp.accent_primary
                        } else {
                            tp.semantic_err
                        },
                        115,
                    ),
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    if is_downloading {
                        let pct = st.download.pct.min(100);
                        let dl_tier = st.download.active_tier.as_deref().unwrap_or("qwen3-0.6b");
                        let bytes_txt = if st.download.bytes_total > 0 {
                            format!(
                                "{} / {}",
                                format_embedder_bytes(st.download.bytes_downloaded),
                                format_embedder_bytes(st.download.bytes_total)
                            )
                        } else {
                            format_embedder_bytes(st.download.bytes_downloaded)
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("正在后台下载 {dl_tier}（{bytes_txt}）"))
                                    .size(type_scale::CAPTION)
                                    .color(tp.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{pct}%"))
                                        .size(type_scale::CAPTION)
                                        .color(tp.accent_primary),
                                );
                            });
                        });
                        ui.add_space(5.0);
                        paint_embedder_progress_bar(ui, pct as f32 / 100.0, tp.accent_primary);
                    } else if let Some(err) = st.download.error.as_deref() {
                        ui.label(
                            RichText::new(format!("上次下载未完成：{err}"))
                                .size(type_scale::CAPTION)
                                .color(tp.semantic_err),
                        );
                    }
                });
        }

        // 后台增量建窗状态条
        let is_building = st.build_job.running;
        if is_building || st.build_job.written_windows > 0 || st.build_job.last_error.is_some() {
            ui.add_space(6.0);
            let job_tier = st
                .build_job
                .tier
                .as_deref()
                .unwrap_or(st.active_tier.as_str());
            let job_txt = if is_building {
                format!(
                    "后台增量建窗进行中（{job_tier}）· 已处理 {} 词 · 新写 {} 句窗",
                    st.build_job.processed_words, st.build_job.written_windows
                )
            } else {
                format!(
                    "最近建窗状态（{job_tier}）· 已处理 {} 词 · 写入 {} 句窗",
                    st.build_job.processed_words, st.build_job.written_windows
                )
            };
            ui.label(
                RichText::new(job_txt)
                    .size(crate::theme::scaled_px(type_scale::CAPTION))
                    .color(if is_building {
                        tp.accent_primary
                    } else {
                        tp.text_secondary
                    }),
            );
            if let Some(err) = st
                .build_job
                .last_error
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                ui.label(
                    RichText::new(format!("建窗告警：{err}"))
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.semantic_warn),
                );
            }
        }

        // 操作栏
        ui.add_space(10.0);
        let qwen_tier = st.tiers.iter().find(|t| t.tier == "qwen3-0.6b");
        let qwen_installed = qwen_tier.is_some_and(|t| t.installed);
        let qwen_size = qwen_tier
            .map(|t| t.approx_size_mb)
            .filter(|&v| v > 0)
            .unwrap_or(596);
        let qwen_active = st.active_tier == "qwen3-0.6b";
        let busy = state.echo_v3.embedder_busy;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.add_enabled_ui(!is_downloading, |ui| {
                toggle_pill_switch(
                    ui,
                    &mut state.echo_v3.embedder_use_mirror,
                    "国内镜像加速 (hf-mirror)",
                    tp.accent_primary,
                );
            });

            if !qwen_installed {
                let lbl = if is_downloading {
                    format!("下载中 {}%...", st.download.pct.min(100))
                } else if busy {
                    "启动下载中...".to_string()
                } else {
                    format!("一键下载 Qwen3-0.6B (~{qwen_size} MB)")
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    &lbl,
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                    && !busy
                    && !is_downloading
                {
                    state.echo_v3.embedder_busy = true;
                    state.echo_v3.embedder_error = None;
                    state.echo_v3.last_embedder_poll = Instant::now();
                    api.echo_embedder_install(
                        "qwen3-0.6b".to_string(),
                        state.echo_v3.embedder_use_mirror,
                    );
                }
            } else if !qwen_active {
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    if busy {
                        "切换中..."
                    } else {
                        "切换激活 (双库共存零覆盖)"
                    },
                    tp.semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !busy
                {
                    state.echo_v3.embedder_busy = true;
                    state.echo_v3.embedder_error = None;
                    api.echo_embedder_activate("qwen3-0.6b".to_string(), Some(true));
                }
            } else {
                let build_lbl = if is_building {
                    "后台增量建窗中..."
                } else if busy {
                    "请求中..."
                } else {
                    "后台增量建窗 (2000 词)"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    build_lbl,
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                    && !busy
                    && !is_building
                {
                    state.echo_v3.embedder_busy = true;
                    state.echo_v3.embedder_error = None;
                    state.echo_v3.last_embedder_poll = Instant::now();
                    api.echo_embedder_build_windows("qwen3-0.6b".to_string(), Some(2000));
                }

                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "一键切回 bge-small-zh (512d)",
                    tp.semantic_warn,
                    false,
                    elapsed,
                )
                .clicked()
                    && !busy
                {
                    state.echo_v3.embedder_busy = true;
                    state.echo_v3.embedder_error = None;
                    api.echo_embedder_activate("bge-small-zh".to_string(), Some(false));
                }
            }
        });
    });
}

fn render_embedder_tier_tile(
    ui: &mut Ui,
    status: &EchoEmbedderStatusResponse,
    tier: &crate::models::EchoEmbedderTierView,
) {
    let tp = active_palette();
    let is_qwen = tier.tier == "qwen3-0.6b";
    let is_active = tier.active || status.active_tier == tier.tier;
    let is_eff = status.effective_search_tier == tier.tier;
    let is_rec = is_qwen && status.recommended_tier == "qwen3-0.6b";
    let accent = if is_active {
        tp.accent_primary
    } else if is_rec {
        tp.semantic_ok
    } else {
        tp.accent_secondary
    };
    let cov = tier.coverage_pct.clamp(0.0, 100.0);

    Frame::NONE
        .fill(palette::with_alpha(tp.surface_1, 215))
        .stroke(Stroke::new(
            if is_active { 1.3_f32 } else { 1.0_f32 },
            palette::with_alpha(accent, if is_active { 165 } else { 85 }),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            let title = if tier.display_name.is_empty() {
                tier.tier.as_str()
            } else {
                tier.display_name.as_str()
            };
            ui.label(bold_text(title, type_scale::CAPTION, tp.text_primary));
            if !tier.model_id.is_empty() {
                ui.label(
                    RichText::new(tier.model_id.as_str())
                        .monospace()
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                if tier.bundled {
                    render_chip_badge(ui, "出厂内置", tp.text_secondary);
                }
                if tier.installed {
                    render_chip_badge(ui, "已安装", tp.semantic_ok);
                } else {
                    render_chip_badge(ui, "未安装", tp.text_muted);
                }
                if is_active {
                    render_chip_badge(ui, "当前活跃", tp.accent_primary);
                }
                if is_eff {
                    render_chip_badge(ui, "热检索生效", tp.semantic_info);
                }
                if is_rec {
                    render_chip_badge(ui, "硬件推荐旗舰", tp.semantic_ok);
                }
            });
            ui.add_space(5.0);
            ui.label(
                RichText::new(format!(
                    "维度 {}d · 体积约 {} MB · 已建句窗 {}",
                    tier.dimension, tier.approx_size_mb, tier.window_count
                ))
                .size(crate::theme::scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("句窗覆盖率")
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{cov:.1}%"))
                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                            .color(tp.text_primary),
                    );
                });
            });
            ui.add_space(3.0);
            paint_embedder_progress_bar(
                ui,
                (cov / 100.0) as f32,
                if is_qwen {
                    tp.accent_highlight
                } else {
                    tp.accent_primary
                },
            );
        });
}

fn render_echo_v4_isotropy_and_vault_cards(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let gov = state.echo_v3.v4_governance.clone();
    let gov_loading = state.echo_v3.v4_gov_loading;
    let gov_error = state.echo_v3.v4_gov_error.clone();
    let vault_busy = state.echo_v3.v4_vault_busy;
    let vault_msg = state.echo_v3.v4_vault_message.clone();

    let mut trigger_refresh = false;
    let mut rollback_req: Option<(String, u64)> = None;

    ui.columns(2, |cols| {
        // ── 左栏：Isotropy 软白化健康卡 ───────────────────────────────────────
        themed_glass_card(&mut cols[0], Some(tp.accent_secondary), |ui| {
            ui.horizontal(|ui| {
                render_section_title(
                    ui,
                    IconKind::VitalPulse,
                    "Isotropy 软白化健康卡",
                    tp.accent_secondary,
                    elapsed,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if micro_pill_button(
                        ui,
                        if gov_loading { "刷新中..." } else { "刷新" },
                        tp.accent_secondary,
                        false,
                    )
                    .clicked()
                        && !gov_loading
                    {
                        trigger_refresh = true;
                    }
                });
            });
            ui.add_space(6.0);

            if let Some(iso) = gov.as_ref().and_then(|g| g.isotropy.as_ref()) {
                let (state_lbl, state_col) = match iso.state.as_str() {
                    "softwhite" => ("软白化已启用", tp.semantic_ok),
                    "rebuild_pending" => ("需重建白化帧", tp.semantic_warn),
                    "raw" => ("原始余弦态", tp.accent_highlight),
                    _ => ("未启用 / 未建帧", tp.text_muted),
                };
                ui.horizontal_wrapped(|ui| {
                    render_chip_badge(ui, state_lbl, state_col);
                    render_chip_badge(
                        ui,
                        &format!("校准帧 {} 个", iso.frame_count),
                        tp.accent_primary,
                    );
                });
                ui.add_space(6.0);

                if let Some(frame) = iso.active_frame.as_ref().or_else(|| iso.frames.first()) {
                    let health_lbl = if !frame.projectable {
                        "不可投影"
                    } else if frame.rebuild_needed {
                        "语料漂移·建议重建"
                    } else {
                        "健康可投影"
                    };
                    let health_col = if !frame.projectable {
                        tp.semantic_err
                    } else if frame.rebuild_needed {
                        tp.semantic_warn
                    } else {
                        tp.semantic_ok
                    };

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        let tiles = [
                            ("向量维度", format!("{}d", frame.dim), tp.accent_primary),
                            ("白化主成分", format!("k={}", frame.whiten_k), tp.accent_secondary),
                            (
                                "采样 / 语料",
                                format!("{} / {}", frame.sample_count, frame.current_corpus_count.max(frame.corpus_count)),
                                tp.semantic_info,
                            ),
                            ("几何健康度", health_lbl.to_string(), health_col),
                        ];
                        for (k, v, col) in tiles {
                            Frame::NONE
                                .fill(palette::with_alpha(tp.surface_1, 215))
                                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 90)))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(116.0);
                                    ui.label(
                                        RichText::new(k)
                                            .size(crate::theme::scaled_px(type_scale::CAPTION))
                                            .color(tp.text_muted),
                                    );
                                    ui.label(bold_text(v, type_scale::CAPTION, col));
                                });
                        }
                    });
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(format!(
                            "噪声基底 mean={:.3} · std={:.4} · 模型 {} · 帧 {}",
                            frame.noise_mean,
                            frame.noise_std,
                            if frame.model_key.is_empty() {
                                "-"
                            } else {
                                frame.model_key.as_str()
                            },
                            if frame.frame_id.is_empty() {
                                "-"
                            } else {
                                frame.frame_id.as_str()
                            }
                        ))
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                    );
                } else {
                    ui.label(
                        RichText::new("当前向量库尚未生成 Isotropy 软白化帧，向量检索将安全回退原始余弦相似度。")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                }
            } else {
                ui.label(
                    RichText::new("尚未获取到 Isotropy 软白化状态，点击右上角「刷新」同步几何校准读数。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            }
        });

        // ── 右栏：GeneVault 离线进化事务仓卡 ──────────────────────────────────
        themed_glass_card(&mut cols[1], Some(tp.accent_highlight), |ui| {
            ui.horizontal(|ui| {
                render_section_title(
                    ui,
                    IconKind::ArkShield,
                    "GeneVault 离线进化事务仓",
                    tp.accent_highlight,
                    elapsed,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if micro_pill_button(
                        ui,
                        if gov_loading { "刷新中..." } else { "刷新" },
                        tp.accent_highlight,
                        false,
                    )
                    .clicked()
                        && !gov_loading
                    {
                        trigger_refresh = true;
                    }
                });
            });
            ui.add_space(6.0);

            if let Some(msg) = vault_msg.as_deref() {
                ui.label(
                    RichText::new(msg)
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.semantic_ok),
                );
                ui.add_space(4.0);
            }
            if let Some(err) = gov_error.as_deref() {
                ui.label(
                    RichText::new(format!("治理接口提示：{err}"))
                        .size(crate::theme::scaled_px(type_scale::CAPTION))
                        .color(tp.semantic_warn),
                );
                ui.add_space(4.0);
            }

            if let Some(bundle) = gov.as_ref() {
                if let Some(vst) = bundle.vault_status.as_ref() {
                    let active_ver = bundle.active_version_id().unwrap_or("未激活");
                    let active_epoch = bundle.active_epoch();
                    let chain_ok = vst
                        .audit
                        .as_ref()
                        .map(|a| a.transition_chain_valid)
                        .unwrap_or(false);
                    let mode_lbl = match vst.mode.as_str() {
                        "gene_vault" => "事务仓在线",
                        "fallback_memory" => "内存回退模式",
                        _ => "未挂载",
                    };
                    let mode_col = if vst.available {
                        tp.semantic_ok
                    } else {
                        tp.text_muted
                    };

                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(ui, mode_lbl, mode_col);
                        render_chip_badge(
                            ui,
                            &format!("活跃版本 {active_ver}"),
                            tp.accent_primary,
                        );
                        render_chip_badge(ui, &format!("Epoch #{active_epoch}"), tp.accent_secondary);
                        if vst.available {
                            render_chip_badge(
                                ui,
                                if chain_ok { "审计链完整" } else { "审计链告警" },
                                if chain_ok { tp.semantic_ok } else { tp.semantic_warn },
                            );
                        }
                        if vst.permissions.readonly {
                            render_chip_badge(ui, "只读模式", tp.semantic_warn);
                        }
                    });
                    ui.add_space(6.0);

                    let versions = bundle.merged_versions();
                    if versions.is_empty() {
                        ui.label(
                            RichText::new("暂无历史演化版本记录；完成离线权重进化与签认后将在此展示版本链。")
                                .size(type_scale::CAPTION)
                                .color(tp.text_muted),
                        );
                    } else {
                        for ver in versions.iter().take(6) {
                            let is_active = Some(ver.version_id.as_str())
                                == bundle.active_version_id()
                                || ver.status.eq_ignore_ascii_case("active");
                            let can_rollback = vst.available
                                && !vst.permissions.readonly
                                && !is_active
                                && ver.compatible
                                && !ver.status.eq_ignore_ascii_case("revoked")
                                && !ver.status.eq_ignore_ascii_case("failed");

                            Frame::NONE
                                .fill(palette::with_alpha(tp.surface_1, 210))
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(
                                        if is_active {
                                            tp.accent_primary
                                        } else {
                                            tp.hairline
                                        },
                                        115,
                                    ),
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(&ver.version_id)
                                                .monospace()
                                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                                .color(if is_active {
                                                    tp.accent_primary
                                                } else {
                                                    tp.text_primary
                                                }),
                                        );
                                        let st_col = match ver.status.as_str() {
                                            "active" => tp.semantic_ok,
                                            "verified" | "retired" => tp.accent_secondary,
                                            "revoked" | "failed" => tp.semantic_err,
                                            _ => tp.text_muted,
                                        };
                                        render_chip_badge(ui, &ver.status, st_col);
                                        if ver.compatible {
                                            render_chip_badge(ui, "兼容", tp.semantic_ok);
                                        }
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if can_rollback {
                                                    if micro_pill_button(
                                                        ui,
                                                        if vault_busy {
                                                            "回滚中..."
                                                        } else {
                                                            "一键回滚"
                                                        },
                                                        tp.semantic_warn,
                                                        false,
                                                    )
                                                    .clicked()
                                                        && !vault_busy
                                                    {
                                                        rollback_req = Some((
                                                            ver.version_id.clone(),
                                                            active_epoch,
                                                        ));
                                                    }
                                                } else if is_active {
                                                    render_chip_badge(
                                                        ui,
                                                        "当前活跃",
                                                        tp.accent_primary,
                                                    );
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    }
                } else {
                    ui.label(
                        RichText::new("暂未获取到 GeneVault 事务仓状态，点击右上角「刷新」重新拉取。")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                }
            } else {
                ui.label(
                    RichText::new("正在自动同步 GeneVault 离线进化事务仓版本链...")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            }

            // ── Wave C1: GeneVault 待审候选提案列表 + 二次人工签认审批 ──
            let cur_epoch = gov.as_ref().map(|g| g.active_epoch()).unwrap_or(1);
            let cur_readonly = gov
                .as_ref()
                .and_then(|g| g.vault_status.as_ref())
                .map(|v| v.permissions.readonly)
                .unwrap_or(false);
            let mut vp_store = ui.ctx().data_mut(|d| {
                d.get_temp::<VaultProposalsStore>(egui::Id::new("c1_vault_proposals_store"))
                    .unwrap_or_default()
            });
            if !vp_store.loaded_once {
                vp_store.loaded_once = true;
                vp_store.loading = true;
                api.fetch_echo_vault_proposals();
                if gov.is_none() && !gov_loading {
                    trigger_refresh = true;
                }
            }
            if trigger_refresh {
                vp_store.loading = true;
                api.fetch_echo_vault_proposals();
            }
            let approve_succeeded = vp_store.drain(api);
            if approve_succeeded {
                trigger_refresh = true;
            }
            ui.add_space(8.0);
            render_vault_proposals_section(ui, api, &mut vp_store, cur_epoch, cur_readonly);
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("c1_vault_proposals_store"), vp_store);
            });
        });
    });

    if trigger_refresh {
        state.echo_v3.v4_gov_loading = true;
        state.echo_v3.v4_gov_error = None;
        api.fetch_echo_v4_governance();
    }
    if let Some((ver_id, epoch)) = rollback_req {
        state.echo_v3.v4_vault_busy = true;
        state.echo_v3.v4_gov_error = None;
        api.rollback_echo_vault(ver_id, epoch);
    }
}

#[derive(Clone, Default)]
struct VaultProposalsStore {
    loaded_once: bool,
    loading: bool,
    approving: bool,
    proposals: Vec<Value>,
    error: Option<String>,
    notice: Option<(bool, String)>,
    pending_confirm: Option<Value>,
    confirm_reason: String,
}

impl VaultProposalsStore {
    fn drain(&mut self, api: &ApiHub) -> bool {
        let mut approved_ok = false;
        for ev in api.drain_vault_proposals_events() {
            match ev {
                VaultProposalsEvent::List(res) => {
                    self.loading = false;
                    match res {
                        Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                            self.proposals = v
                                .get("proposals")
                                .and_then(Value::as_array)
                                .cloned()
                                .unwrap_or_default();
                            self.error = None;
                        }
                        Ok(v) => {
                            self.error = Some(
                                v.get("error")
                                    .or_else(|| v.get("message"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("拉取候选提案失败")
                                    .to_string(),
                            );
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                VaultProposalsEvent::Approved { version_id, result } => {
                    self.approving = false;
                    self.pending_confirm = None;
                    match result {
                        Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                            self.notice =
                                Some((true, format!("已签认并激活 GeneVault 提案 {version_id}")));
                            self.loading = true;
                            api.fetch_echo_vault_proposals();
                            approved_ok = true;
                        }
                        Ok(v) => {
                            let reason = v
                                .get("error")
                                .or_else(|| v.get("message"))
                                .or_else(|| v.get("reason"))
                                .or_else(|| v.get("code"))
                                .and_then(Value::as_str)
                                .unwrap_or("审批被门禁拒绝");
                            self.notice = Some((false, format!("签认 {version_id} 未通过: {reason}")));
                        }
                        Err(e) => {
                            self.notice = Some((false, format!("签认 {version_id} 请求异常: {e}")));
                        }
                    }
                }
            }
        }
        approved_ok
    }
}

fn render_vault_proposals_section(
    ui: &mut Ui,
    api: &ApiHub,
    store: &mut VaultProposalsStore,
    active_epoch: u64,
    readonly: bool,
) {
    let tp = active_palette();
    ui.horizontal_wrapped(|ui| {
        ui.label(bold_text(
            format!("待审候选提案 ({})", store.proposals.len()),
            12.5,
            tp.text_primary,
        ));
        render_chip_badge(ui, "只读透视 · 签认需人工二次确认", tp.accent_secondary);
        ui.scope(|ui| {
            if micro_pill_button(
                ui,
                if store.loading { "同步中..." } else { "刷新提案" },
                tp.accent_secondary,
                false,
            )
            .clicked()
                && !store.loading
            {
                store.loading = true;
                api.fetch_echo_vault_proposals();
            }
        });
    });

    if let Some((ok, msg)) = store.notice.clone() {
        ui.add_space(4.0);
        ui.label(
            RichText::new(msg)
                .size(type_scale::CAPTION)
                .color(if ok { tp.semantic_ok } else { tp.semantic_warn }),
        );
    }
    if let Some(err) = store.error.as_deref() {
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!("候选提案拉取提示：{err}"))
                .size(type_scale::CAPTION)
                .color(tp.semantic_warn),
        );
    }

    ui.add_space(4.0);
    if store.proposals.is_empty() {
        ui.label(
            RichText::new("当前暂无待审候选进化提案（离线进化产出候选包后将在此呈现指标差异）。")
                .size(type_scale::CAPTION)
                .color(tp.text_muted),
        );
    } else {
        let items = store.proposals.clone();
        for prop in items.iter().take(6) {
            let vid = prop
                .get("versionId")
                .or_else(|| prop.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let status = prop
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("proposed");
            let delta_summary = prop
                .get("summary")
                .or_else(|| prop.get("reason"))
                .or_else(|| prop.pointer("/metrics/summary"))
                .and_then(Value::as_str)
                .unwrap_or("离线评估候选包");
            let score_delta = prop
                .pointer("/metrics/delta")
                .or_else(|| prop.get("scoreDelta"))
                .and_then(Value::as_f64);

            Frame::NONE
                .fill(palette::with_alpha(tp.surface_1, 200))
                .stroke(Stroke::new(
                    1.0_f32,
                    palette::with_alpha(tp.accent_secondary, 110),
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(vid)
                                .monospace()
                                .size(crate::theme::scaled_px(type_scale::CAPTION))
                                .color(tp.text_primary),
                        );
                        render_chip_badge(ui, status, tp.accent_secondary);
                        if let Some(d) = score_delta {
                            render_chip_badge(
                                ui,
                                &format!("指标 Δ {:+.3}", d),
                                if d >= 0.0 {
                                    tp.semantic_ok
                                } else {
                                    tp.semantic_warn
                                },
                            );
                        }
                        ui.scope(|ui| {
                            if !readonly
                                && micro_pill_button(
                                    ui,
                                    if store.approving { "签认中..." } else { "本地签认审批" },
                                    tp.accent_primary,
                                    true,
                                )
                                .clicked()
                                && !store.approving
                            {
                                store.pending_confirm = Some(prop.clone());
                                store.confirm_reason.clear();
                            }
                        });
                    });
                    ui.label(
                        RichText::new(delta_summary)
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                });
            ui.add_space(4.0);
        }
    }

    // 二次人工确认弹窗（严格携带 verifiedHumanAction=true 与 CAS expectedActiveEpoch）
    if let Some(prop) = store.pending_confirm.clone() {
        if ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            store.pending_confirm = None;
            return;
        }
        let vid = prop
            .get("versionId")
            .or_else(|| prop.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let mut keep_open = true;
        let mut confirm_now = false;
        let mut cancel_now = false;
        egui::Window::new("GeneVault 本地人工签认确认")
            .id(egui::Id::new("c1_vault_approve_confirm_modal"))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(bold_text(
                    format!("即将签认并切换至候选版本：{vid}"),
                    13.0,
                    tp.text_primary,
                ));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "本操作将携带 verifiedHumanAction=true 与 CAS Epoch #{} 提交至本机 4 重验票门禁，确认后立即切换活跃演化版本。",
                        active_epoch.max(1)
                    ))
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
                );
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(&mut store.confirm_reason)
                        .desired_width(320.0)
                        .hint_text("可选填写本次人工签认说明..."),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if micro_pill_button(ui, "确认签认激活", tp.semantic_ok, true).clicked()
                        && !store.approving
                    {
                        confirm_now = true;
                    }
                    if micro_pill_button(ui, "取消", tp.text_secondary, false).clicked() {
                        cancel_now = true;
                    }
                });
            });

        if confirm_now {
            store.approving = true;
            let release_ticket = prop.get("releaseTicket").cloned();
            let approval_record = prop.get("approvalRecord").cloned();
            let reason = if store.confirm_reason.trim().is_empty() {
                None
            } else {
                Some(store.confirm_reason.trim().to_string())
            };
            api.approve_echo_vault_proposal(
                vid,
                active_epoch.max(1),
                release_ticket,
                approval_record,
                reason,
            );
        } else if !keep_open || cancel_now {
            store.pending_confirm = None;
        }
    }
}

#[cfg(test)]
mod event_world_sidecar_tests {
    use super::*;

    #[test]
    fn sidecar_diagnostics_returns_none_when_unavailable_or_empty() {
        let mut st = PanelsState::default();
        assert!(extract_event_world_diagnostics(&st).is_none());

        st.echo_last_turn_receipt = Some(json!({
            "ok": true,
            "available": false,
            "eventDiagnostics": { "scope": "feasible", "annotations": [] }
        }));
        assert!(
            extract_event_world_diagnostics(&st).is_none(),
            "available=false must not surface stale or synthetic eventDiagnostics"
        );
    }

    #[test]
    fn sidecar_diagnostics_extracts_stn_lag_identity_causal_and_demand() {
        let mut st = PanelsState::default();
        st.echo_last_turn_receipt = Some(json!({
            "ok": true,
            "available": true,
            "eventDiagnostics": {
                "scope": "feasible",
                "annotations": [
                    {
                        "left": "v4log:s1#1",
                        "right": "v4log:s1#2",
                        "order": "before",
                        "identity": "different",
                        "lag": [60, 120]
                    }
                ],
                "causalBounds": { "lower": 0.125, "upper": 0.5, "status": "bounded" },
                "demand": { "q": "哪件事先发生？", "temporal": true, "edges": [["a", "b"]] }
            }
        }));
        let diag = extract_event_world_diagnostics(&st).expect("should extract real diagnostics");
        assert_eq!(diag.get("scope").and_then(Value::as_str), Some("feasible"));
        assert_eq!(
            format_lag_interval(diag.pointer("/annotations/0/lag")),
            "[60s, 120s]"
        );
        assert_eq!(
            format_lag_interval(Some(&json!([null, 0]))),
            "[无界, 0s]"
        );
        let cb = format_causal_bounds_summary(diag.get("causalBounds").unwrap());
        assert!(cb.contains("0.125"));
        assert!(cb.contains("0.500"));
        let dm = format_demand_summary(diag.get("demand").unwrap()).unwrap();
        assert!(dm.contains("时序约束"));
        assert!(dm.contains("顺序边 1"));
    }
}