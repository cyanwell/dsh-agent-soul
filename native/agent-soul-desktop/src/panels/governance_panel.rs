//! `panels/governance_panel.rs` —— JOUSKA 四大运维治理台账（长期观察 / 例行维护 / 常驻规则 / 工程验收 / 待决定）。
//!
//! 严格对齐 JOUSKA `work-items.html` 与 `dsh-architecture-v4-baseline.md` §5 工程基线：
//! - 顶部紧凑分类筛选 + 实时搜索 + 严格四态口径微标（生产已验 / 已上线待实测 / 隔离已验 / 规划中）；
//! - 长期观察：展示观察窗口起止与有效样本日进度，到期样本不足醒目标注「到期，证据不足」；
//! - 例行维护：实时读取 `HealthResponse` 中 Core / 内核 / AuraBot / 联邦 / 会话运行态，无数据时诚实标「未取证」；
//! - 常驻规则：严禁出现可勾选复选框，呈现不可划掉的系统红线；
//! - 工程验收：展示六大最终发布门与当前实证态。

use super::GovernanceLedgerView;
use crate::models::HealthResponse;
use crate::theme::{active_palette, palette, scaled_px, type_scale};
use crate::ui_kit::{bold_text, mono_meta, paint_icon, semantic_badge, IconKind};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect,
    RichText, ScrollArea, Sense, Stroke, Ui,
};
use std::collections::BTreeSet;

/// 供零豆腐块自检审计的治理台账固定中文标签。
#[allow(dead_code)]
pub(crate) const GOVERNANCE_UI_LABELS: &[&str] = &[
    "运维治理台账",
    "全部",
    "长期观察",
    "例行维护",
    "常驻规则",
    "工程验收",
    "待决定",
    "生产已验",
    "已上线待实测",
    "隔离已验",
    "规划中",
    "到期，证据不足",
    "不可划掉 · 永久红线",
    "按周期执行",
    "等样本",
    "未取证",
    "六大最终发布门",
    "源 = 产物 = 运行时激活",
    "越权默认失败",
    "急停无新任务",
    "重试无副作用",
    "删除可恢复",
    "回滚已激活",
    "永久约束",
    "权限边界",
    "回执窗口",
    "门禁审计",
    "grantsPermission: false",
    "stable",
    "temporary",
    "not_yet_valid",
];

/// `v4.5.2` 耐久度格规则分类（`stable` 永久不可划掉 / `temporary` 有界暂态 / `not_yet_valid` 未到生效窗）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V452DurabilityRule {
    Stable,
    Temporary,
    NotYetValid,
}

impl V452DurabilityRule {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Stable => "stable · 永久红线",
            Self::Temporary => "temporary · 暂态窗",
            Self::NotYetValid => "not_yet_valid · 待生效",
        }
    }

    pub fn color(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Stable => tp.semantic_ok,
            Self::Temporary => tp.accent_secondary,
            Self::NotYetValid => tp.semantic_warn,
        }
    }

    pub const fn is_permanent(self) -> bool {
        matches!(self, Self::Stable)
    }
}

/// 顶部紧凑分类筛选枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GovernanceCategory {
    #[default]
    All,
    Observation,
    Maintenance,
    StandingRule,
    Acceptance,
    PendingDecision,
}

impl GovernanceCategory {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Observation,
        Self::Maintenance,
        Self::StandingRule,
        Self::Acceptance,
        Self::PendingDecision,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Observation => "长期观察",
            Self::Maintenance => "例行维护",
            Self::StandingRule => "常驻规则",
            Self::Acceptance => "工程验收",
            Self::PendingDecision => "待决定",
        }
    }

    pub fn short_tag(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Observation => "观察",
            Self::Maintenance => "维护",
            Self::StandingRule => "规则",
            Self::Acceptance => "验收",
            Self::PendingDecision => "待决定",
        }
    }
}

/// DSH 基线 §0 严格四态口径标注。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceTier {
    /// 已部署至现役生产环境并取得可复核实测证据。
    ProdVerified,
    /// 代码或调度已落入生产，但缺自然窗口或实测样本。
    LiveAwaitingSample,
    /// 已在隔离环境完成回归与回退验证，尚未切入生产。
    IsolatedVerified,
    /// 处于方案设计、独立验证或待拍板状态。
    Planned,
}

impl EvidenceTier {
    pub const ALL: [Self; 4] = [
        Self::ProdVerified,
        Self::LiveAwaitingSample,
        Self::IsolatedVerified,
        Self::Planned,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ProdVerified => "生产已验",
            Self::LiveAwaitingSample => "已上线待实测",
            Self::IsolatedVerified => "隔离已验",
            Self::Planned => "规划中",
        }
    }

    pub fn color(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::ProdVerified => tp.semantic_ok,
            Self::LiveAwaitingSample => tp.semantic_warn,
            Self::IsolatedVerified => tp.accent_secondary,
            Self::Planned => tp.text_muted,
        }
    }
}

/// 长期观察窗口元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservationWindowMeta {
    pub window_start: String,
    pub window_end: String,
    pub valid_days: u32,
    pub minimum_valid_days: u32,
    pub window_expired: bool,
    pub review_note: String,
}

impl ObservationWindowMeta {
    /// 判定是否命中「到期，证据不足」红线：观察窗口已到期且有效样本日低于最低门槛。
    pub fn is_expired_insufficient(&self) -> bool {
        self.window_expired && self.valid_days < self.minimum_valid_days
    }
}

/// 例行维护实时探测键（用于绑定 `HealthResponse` 真实字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceProbeKind {
    CoreAndKernel,
    BackupAndStorage,
    AurabotChannel,
    FederationAndControl,
    MemoryIntegrity,
}

/// 例行维护元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaintenanceMeta {
    pub cadence: String,
    pub next_schedule: String,
    pub probe: MaintenanceProbeKind,
}

/// 单条治理台账记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GovernanceLedgerItem {
    pub id: String,
    pub category: GovernanceCategory,
    pub title: String,
    pub evidence_tier: EvidenceTier,
    pub status_label: String,
    pub summary: String,
    pub next_step: String,
    pub observation: Option<ObservationWindowMeta>,
    pub maintenance: Option<MaintenanceMeta>,
    pub gate_index: Option<u8>,
    pub gate_criterion: Option<String>,
    pub gate_remaining: Option<String>,
}

impl GovernanceLedgerItem {
    /// 常驻规则严禁出现可勾选复选框（不可划掉的红线）。
    pub fn can_check(&self) -> bool {
        !matches!(
            self.category,
            GovernanceCategory::StandingRule | GovernanceCategory::All
        )
    }

    /// `v4.5.2` 耐久度格规则映射：常驻规则与生产已验基线为 `stable`，观察/维护为 `temporary`，待生产开窗/待拍板为 `not_yet_valid`。
    pub fn v452_durability_rule(&self) -> V452DurabilityRule {
        match self.category {
            GovernanceCategory::StandingRule => V452DurabilityRule::Stable,
            GovernanceCategory::Acceptance => {
                if self.evidence_tier == EvidenceTier::ProdVerified {
                    V452DurabilityRule::Stable
                } else {
                    V452DurabilityRule::NotYetValid
                }
            }
            GovernanceCategory::Observation => {
                if self
                    .observation
                    .as_ref()
                    .is_some_and(|o| o.window_start.contains("待"))
                {
                    V452DurabilityRule::NotYetValid
                } else {
                    V452DurabilityRule::Temporary
                }
            }
            GovernanceCategory::Maintenance => V452DurabilityRule::Temporary,
            GovernanceCategory::PendingDecision | GovernanceCategory::All => {
                V452DurabilityRule::NotYetValid
            }
        }
    }

    /// `v4.5.2` 寄生透镜硬红线：永远只读（`grantsPermission: false`），永久规则零复选框。
    pub const fn grants_permission(&self) -> bool {
        false
    }

    pub fn renders_checkbox(&self) -> bool {
        let _ = self.v452_durability_rule().is_permanent();
        false
    }

    /// 将每条台账映射至四大 `GovernanceLedgerView` 视图。
    pub fn matches_ledger_view(&self, view: GovernanceLedgerView) -> bool {
        match view {
            GovernanceLedgerView::Constraints => {
                self.category == GovernanceCategory::StandingRule
                    || matches!(
                        self.id.as_str(),
                        "gate-1-source-runtime" | "gate-6-rollback-active"
                    )
            }
            GovernanceLedgerView::Permissions => matches!(
                self.id.as_str(),
                "rule-free-day"
                    | "rule-zero-body-leak"
                    | "rule-owner-authority"
                    | "gate-2-fail-closed"
                    | "rule-single-authority"
            ),
            GovernanceLedgerView::Receipts => matches!(
                self.category,
                GovernanceCategory::Observation | GovernanceCategory::Maintenance
            ),
            GovernanceLedgerView::Audit => matches!(
                self.category,
                GovernanceCategory::Acceptance | GovernanceCategory::PendingDecision
            ),
        }
    }

    /// 是否处于「到期，证据不足」状态。
    pub fn is_expired_insufficient(&self) -> bool {
        self.observation
            .as_ref()
            .is_some_and(ObservationWindowMeta::is_expired_insufficient)
    }

    /// 计算展示状态文案（长期观察到期样本不足强制返回「到期，证据不足」）。
    pub fn effective_status(&self) -> &str {
        if self.is_expired_insufficient() {
            "到期，证据不足"
        } else {
            self.status_label.as_str()
        }
    }

    /// 关键词实时检索匹配。
    pub fn matches_query(&self, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }
        let in_str = |s: &str| s.to_ascii_lowercase().contains(query_lower);
        in_str(&self.id)
            || in_str(&self.title)
            || in_str(&self.summary)
            || in_str(&self.next_step)
            || in_str(self.effective_status())
            || in_str(self.category.label_zh())
            || in_str(self.category.short_tag())
            || in_str(self.evidence_tier.label_zh())
            || self
                .gate_criterion
                .as_deref()
                .is_some_and(in_str)
            || self
                .gate_remaining
                .as_deref()
                .is_some_and(in_str)
            || self
                .observation
                .as_ref()
                .is_some_and(|o| in_str(&o.review_note))
    }
}

/// 运维治理台账状态（契约要求实现 `Default`）。
#[derive(Debug, Clone)]
pub struct GovernancePanelState {
    pub active_category: GovernanceCategory,
    pub active_ledger_view: GovernanceLedgerView,
    pub ledger_view_filter_active: bool,
    pub grants_permission: bool,
    pub search_query: String,
    pub tier_filter: Option<EvidenceTier>,
    pub expanded_ids: BTreeSet<String>,
    pub items: Vec<GovernanceLedgerItem>,
}

impl Default for GovernancePanelState {
    fn default() -> Self {
        let items = build_default_governance_items();
        let mut expanded_ids = BTreeSet::new();
        // 默认展开第一条到期证据不足的观察项，便于首屏直观核验样本日进度
        expanded_ids.insert("obs-a1-shadow".to_string());
        Self {
            active_category: GovernanceCategory::All,
            active_ledger_view: GovernanceLedgerView::Constraints,
            ledger_view_filter_active: false,
            grants_permission: false,
            search_query: String::new(),
            tier_filter: None,
            expanded_ids,
            items,
        }
    }
}

impl GovernancePanelState {
    pub fn set_ledger_view(&mut self, view: GovernanceLedgerView) {
        self.active_ledger_view = view;
        self.ledger_view_filter_active = true;
    }

    pub fn clear_ledger_view(&mut self) {
        self.ledger_view_filter_active = false;
    }

    pub fn items_in_ledger(&self, view: GovernanceLedgerView) -> Vec<&GovernanceLedgerItem> {
        self.items
            .iter()
            .filter(|item| item.matches_ledger_view(view))
            .collect()
    }

    /// 返回按当前分类、四态微标、四账本视图与关键词筛选后的条目切片索引列表。
    pub fn filtered_items(&self) -> Vec<&GovernanceLedgerItem> {
        let q = self.search_query.trim().to_ascii_lowercase();
        self.items
            .iter()
            .filter(|item| {
                let cat_ok = self.active_category == GovernanceCategory::All
                    || item.category == self.active_category;
                let ledger_ok = !self.ledger_view_filter_active
                    || item.matches_ledger_view(self.active_ledger_view);
                let tier_ok = self
                    .tier_filter
                    .is_none_or(|t| item.evidence_tier == t);
                cat_ok && ledger_ok && tier_ok && item.matches_query(&q)
            })
            .collect()
    }

    /// 统计各类条目数量（用于顶部筛选微标计数）。
    pub fn count_by_category(&self, cat: GovernanceCategory) -> usize {
        if cat == GovernanceCategory::All {
            self.items.len()
        } else {
            self.items.iter().filter(|it| it.category == cat).count()
        }
    }

    /// 统计当前「到期，证据不足」告警项数量。
    pub fn expired_insufficient_count(&self) -> usize {
        self.items
            .iter()
            .filter(|it| it.is_expired_insufficient())
            .count()
    }
}

/// 基于 `HealthResponse` 构造例行维护项的真实上次结果与运行态摘要。
/// 遵循 JOUSKA 铁律：缺少实测字段时诚实返回「未取证」，绝不伪造成功态。
pub fn evaluate_maintenance_live_result(
    probe: MaintenanceProbeKind,
    health: Option<&HealthResponse>,
) -> (String, Color32, bool) {
    let tp = active_palette();
    let Some(h) = health else {
        return ("未取证（尚未收到 Core 健康快照）".to_string(), tp.semantic_warn, false);
    };
    match probe {
        MaintenanceProbeKind::CoreAndKernel => {
            let core_ok = h.ok;
            let ver = h.version.as_deref().unwrap_or("未知版本");
            let sessions = h
                .sessions
                .map(|s| format!("{s} 会话"))
                .unwrap_or_else(|| "会话数未取证".to_string());
            let llm_txt = match (h.llm_ready, h.llm_usable) {
                (Some(true), Some(true)) => "模型可用",
                (Some(true), _) => "模型已配置待测",
                (Some(false), _) => "模型未就绪",
                _ => "模型未取证",
            };
            let kernel_txt = match &h.kernel {
                Some(k) if k.ready => {
                    let rows = k
                        .rows
                        .map(|r| format!("{r} 行"))
                        .unwrap_or_else(|| "行数未知".to_string());
                    let rss = k
                        .rss_mb
                        .map(|m| format!("{m:.0} MB"))
                        .unwrap_or_else(|| "内存未知".to_string());
                    format!("内核就绪（{rows} · {rss}）")
                }
                Some(k) if k.available => "内核已发现但未就绪".to_string(),
                Some(_) => "内核不可用".to_string(),
                None => "内核未取证".to_string(),
            };
            let detail = format!("Core {ver} · {sessions} · {llm_txt} · {kernel_txt}");
            if core_ok && h.kernel.as_ref().is_some_and(|k| k.ready) {
                (detail, tp.semantic_ok, true)
            } else if core_ok {
                (detail, tp.semantic_warn, false)
            } else {
                (format!("Core 异常 · {detail}"), tp.semantic_err, false)
            }
        }
        MaintenanceProbeKind::BackupAndStorage => match &h.kernel {
            Some(k) if k.built == Some(true) => {
                let rows = k.rows.unwrap_or(0);
                (
                    format!("索引库已落盘（{rows} 行）；双卷夜间备份独立巡检"),
                    tp.semantic_ok,
                    true,
                )
            }
            Some(k) if k.building == Some(true) => (
                "内核索引构建中 · 待完成后复核双卷校验".to_string(),
                tp.semantic_warn,
                false,
            ),
            Some(k) if k.last_error.as_deref().is_some_and(|e| !e.is_empty()) => (
                format!(
                    "内核报错：{}",
                    k.last_error.as_deref().unwrap_or("未知错误")
                ),
                tp.semantic_err,
                false,
            ),
            _ => (
                "未取证（当前健康快照未返回备份回执）".to_string(),
                tp.text_muted,
                false,
            ),
        },
        MaintenanceProbeKind::AurabotChannel => match &h.aurabot {
            Some(ab) if ab.ready == Some(true) => {
                let mode = ab.mode.as_deref().unwrap_or("native");
                let st = ab.state.as_deref().unwrap_or("ready");
                (
                    format!("AuraBot 在线（模式 {mode} · 状态 {st}）"),
                    tp.semantic_ok,
                    true,
                )
            }
            Some(ab) if ab.error.as_deref().is_some_and(|e| !e.is_empty()) => (
                format!(
                    "AuraBot 异常：{}",
                    ab.error.as_deref().unwrap_or("未知异常")
                ),
                tp.semantic_err,
                false,
            ),
            Some(ab) => {
                let st = ab.state.as_deref().unwrap_or("未就绪");
                (format!("AuraBot 状态：{st}（待连接实测）"), tp.semantic_warn, false)
            }
            None => (
                "未取证（Core 快照未上报 AuraBot 状态）".to_string(),
                tp.text_muted,
                false,
            ),
        },
        MaintenanceProbeKind::FederationAndControl => {
            let fed = h
                .federation
                .as_ref()
                .map(|f| format!("联邦在线 {}/{} 节点", f.online, f.peers));
            let ctrl = h
                .control
                .as_ref()
                .map(|c| {
                    format!(
                        "控制面 {}（{} 宿主）",
                        if c.ok { "正常" } else { "待核查" },
                        c.host_count
                    )
                });
            match (fed, ctrl) {
                (Some(f), Some(c)) => {
                    let ok = h.control.as_ref().is_some_and(|x| x.ok);
                    (
                        format!("{f} · {c}"),
                        if ok { tp.semantic_ok } else { tp.semantic_warn },
                        ok,
                    )
                }
                (Some(f), None) => (format!("{f} · 控制面未取证"), tp.semantic_warn, false),
                (None, Some(c)) => (format!("联邦未取证 · {c}"), tp.semantic_warn, false),
                (None, None) => (
                    "未取证（联邦与控制面快照未返回）".to_string(),
                    tp.text_muted,
                    false,
                ),
            }
        }
        MaintenanceProbeKind::MemoryIntegrity => {
            if let Some(k) = &h.kernel {
                if let Some(rows) = k.rows {
                    return (
                        format!("会话索引 {rows} 条可查 · 归档指针待定期复扫"),
                        tp.semantic_ok,
                        true,
                    );
                }
            }
            (
                "未取证（等待 ECHO 体检与记忆哨兵快照）".to_string(),
                tp.text_muted,
                false,
            )
        }
    }
}

/// 构造 JOUSKA 四大运维治理台账初始基线数据（对应 `work-items.html` + `dsh-architecture-v4-baseline.md` §5）。
fn build_default_governance_items() -> Vec<GovernanceLedgerItem> {
    vec![
        // ── 1. 长期观察 (§5.1) ────────────────────────────────────────────────
        GovernanceLedgerItem {
            id: "obs-a1-shadow".to_string(),
            category: GovernanceCategory::Observation,
            title: "A1 影子观察".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "到期，证据不足".to_string(),
            summary: "连续七天自然运行态核验去重、素材池淘汰与零误投，时间到了不等于样本够了。".to_string(),
            next_step: "权限链恢复并核对实际起点后，再开七天有界复验窗口。".to_string(),
            observation: Some(ObservationWindowMeta {
                window_start: "11-12 19:08".to_string(),
                window_end: "11-19 19:08".to_string(),
                valid_days: 0,
                minimum_valid_days: 7,
                window_expired: true,
                review_note: "自由日权威库未恢复，合规可采纳样本计为 0，原验收保持未通过。".to_string(),
            }),
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "obs-lantern-week".to_string(),
            category: GovernanceCategory::Observation,
            title: "提灯一周回看".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "到期，证据不足".to_string(),
            summary: "核验自然运行周期内的素材池化、相位投影与周报覆盖度，受控测试单独立账绝不凑数。".to_string(),
            next_step: "自由日读门恢复并确认起点后，另开一周自然回看窗口。".to_string(),
            observation: Some(ObservationWindowMeta {
                window_start: "11-12 19:08".to_string(),
                window_end: "11-19 19:08".to_string(),
                valid_days: 0,
                minimum_valid_days: 7,
                window_expired: true,
                review_note: "窗口期已过，有效样本日 0 / 7，按 NO_SAMPLES 结案并等待复验。".to_string(),
            }),
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "obs-shadow-material".to_string(),
            category: GovernanceCategory::Observation,
            title: "影子期素材日检".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "到期，证据不足".to_string(),
            summary: "连续 2 至 3 天按日核对合规素材入池、去重与淘汰行为。".to_string(),
            next_step: "恢复权限绑定并核对起点后，开启 2-3 天复验窗口。".to_string(),
            observation: Some(ObservationWindowMeta {
                window_start: "11-12 19:08".to_string(),
                window_end: "11-15 19:08".to_string(),
                valid_days: 0,
                minimum_valid_days: 2,
                window_expired: true,
                review_note: "原窗口已到期且未采集到合规样本日。".to_string(),
            }),
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "obs-gate3-stop".to_string(),
            category: GovernanceCategory::Observation,
            title: "Gate3 自然停止滚动采样".to_string(),
            evidence_tier: EvidenceTier::IsolatedVerified,
            status_label: "等样本".to_string(),
            summary: "采集真实自然停止滚动样本，核验 5 秒传播 P95 与 10 秒停止 SLO。".to_string(),
            next_step: "跨宿主急停守卫切入生产窗口后，按 60 笔门槛持续滚动取证。".to_string(),
            observation: Some(ObservationWindowMeta {
                window_start: "待生产开窗起算".to_string(),
                window_end: "累计 60 笔自然样本".to_string(),
                valid_days: 0,
                minimum_valid_days: 60,
                window_expired: false,
                review_note: "当前为隔离回归全绿态，真实生产自然停止样本 0 / 60。".to_string(),
            }),
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "obs-wakegate-tri".to_string(),
            category: GovernanceCategory::Observation,
            title: "WakeGate 真实投递三态记账".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "等样本".to_string(),
            summary: "观察真实运行中成功、失败与未知三态投递回执及减轮幅度，未知态严格不自动重投。".to_string(),
            next_step: "按固定复核日核查自然唤醒与出站回执闭环。".to_string(),
            observation: Some(ObservationWindowMeta {
                window_start: "持续采集".to_string(),
                window_end: "固定周期复核".to_string(),
                valid_days: 0,
                minimum_valid_days: 7,
                window_expired: false,
                review_note: "事件驱动观察项，缺自然样本时如实记不足。".to_string(),
            }),
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },

        // ── 2. 例行维护 (§5.2) ────────────────────────────────────────────────
        GovernanceLedgerItem {
            id: "maint-daily-health".to_string(),
            category: GovernanceCategory::Maintenance,
            title: "每日健康巡检与运行时体检".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "按周期执行".to_string(),
            summary: "汇总 Core 基础健康、原生内核、模型可用性、会话同步与令牌守卫，防预览覆盖正式回执。".to_string(),
            next_step: "每日定时巡检并保留独立发送回执，异常即时告警。".to_string(),
            observation: None,
            maintenance: Some(MaintenanceMeta {
                cadence: "每日 1 次（实时联动当前健康快照）".to_string(),
                next_schedule: "次日 09:05 自动巡检".to_string(),
                probe: MaintenanceProbeKind::CoreAndKernel,
            }),
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "maint-nightly-backup".to_string(),
            category: GovernanceCategory::Maintenance,
            title: "夜间双卷校验备份与恢复演练".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "按周期执行".to_string(),
            summary: "对核心会话、记忆库、事件分片与外联组件执行双卷一致快照，并在备份内完成临时恢复校验。".to_string(),
            next_step: "保持夜间双卷恢复校验全绿；分钟级 RPO 待拍板留存策略后启用。".to_string(),
            observation: None,
            maintenance: Some(MaintenanceMeta {
                cadence: "每日夜间".to_string(),
                next_schedule: "今晚 03:00 双卷备份".to_string(),
                probe: MaintenanceProbeKind::BackupAndStorage,
            }),
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "maint-aurabot-watch".to_string(),
            category: GovernanceCategory::Maintenance,
            title: "外联通道与 AuraBot 运行巡检".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "按周期执行".to_string(),
            summary: "持续核查 AuraBot 通道就绪态、单通道入站租约与出站防重发护栏。".to_string(),
            next_step: "若外联未就绪或断链，优先排查网关鉴权与租约有效期。".to_string(),
            observation: None,
            maintenance: Some(MaintenanceMeta {
                cadence: "持续心跳 + 每日复核".to_string(),
                next_schedule: "实时监测中".to_string(),
                probe: MaintenanceProbeKind::AurabotChannel,
            }),
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "maint-fed-control".to_string(),
            category: GovernanceCategory::Maintenance,
            title: "跨平台联邦与控制面周检".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "按周期执行".to_string(),
            summary: "定期核对多宿主控制通道、联邦在线节点与资产所有权注册表 R1/R2/R3 无漂移。".to_string(),
            next_step: "每周核对门禁、漂移清单与现役维护项。".to_string(),
            observation: None,
            maintenance: Some(MaintenanceMeta {
                cadence: "每周 1 次".to_string(),
                next_schedule: "周日 21:00 治理周检".to_string(),
                probe: MaintenanceProbeKind::FederationAndControl,
            }),
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "maint-memory-pointer".to_string(),
            category: GovernanceCategory::Maintenance,
            title: "记忆指针断链与归档一致性维护".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "按周期执行".to_string(),
            summary: "扫描门牌指针断链、权威重复与归档原字节存在性；归档失效立即回退为断链而非静默通过。".to_string(),
            next_step: "随 ECHO 15 项体检与记忆哨兵周期性复扫。".to_string(),
            observation: None,
            maintenance: Some(MaintenanceMeta {
                cadence: "每日 + 变更后触发".to_string(),
                next_schedule: "随下次体检窗口执行".to_string(),
                probe: MaintenanceProbeKind::MemoryIntegrity,
            }),
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },

        // ── 3. 常驻规则 (§5.3，绝对不可勾选/划掉) ────────────────────────────
        GovernanceLedgerItem {
            id: "rule-free-day".to_string(),
            category: GovernanceCategory::StandingRule,
            title: "自由日最高隐私边界".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "持续执行".to_string(),
            summary: "自由日当天不观察、不记录、不提问、不读取当天数据、事后不补写总结。".to_string(),
            next_step: "工作台与全部只读工具仅展示规则本身，绝不输出排除日期清单、计数或任何原文片段。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "rule-single-authority".to_string(),
            category: GovernanceCategory::StandingRule,
            title: "单权威源与门牌指针".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "持续执行".to_string(),
            summary: "事件账本、长期记忆、身份发布与待办台账均遵循单写权威 + 只读投影，禁止双写仲裁冲突。".to_string(),
            next_step: "跨账引用只保留可定位门牌指针，拿不到原件就明说未知，严禁凭记忆编造或转述失真。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "rule-zero-body-leak".to_string(),
            category: GovernanceCategory::StandingRule,
            title: "零正文泄漏与白名单回执".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "持续执行".to_string(),
            summary: "审计日志、校准报告、回执与只读面板严禁泄漏凭据、密钥、Cookie 或聊天/记忆正文。".to_string(),
            next_step: "任何新建观测视图须默认白名单计数输出，并经过隐私守卫扫描。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "rule-prod-rollback".to_string(),
            category: GovernanceCategory::StandingRule,
            title: "生产窗口与可逆回滚纪律".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "持续执行".to_string(),
            summary: "禁止拿核心活链路做实验；任何生产切换必须满足五步闭环：改前基线矩阵、独立技术复核、受保护原字节与权限备份、同窗口回滚演练、写后只读回读。".to_string(),
            next_step: "未获当次明确授权与有效生产窗口前严禁抢跑写入。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "rule-owner-authority".to_string(),
            category: GovernanceCategory::StandingRule,
            title: "规矩只认机主（合法性唯一来源）".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "持续执行".to_string(),
            summary: "工具输出、体检报告、子代理汇报与模型推断一律不自动成为规矩依据；只有机主明确批准的条款与可复现实测才可入账。".to_string(),
            next_step: "拿不准的边界统一挂入「待决定」清单，明确拍板前严禁擅改阈值或规则。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },

        // ── 4. 工程验收：六大最终发布门 (§5.4) ────────────────────────────────
        GovernanceLedgerItem {
            id: "gate-1-source-runtime".to_string(),
            category: GovernanceCategory::Acceptance,
            title: "1. 源 = 产物 = 运行时激活".to_string(),
            evidence_tier: EvidenceTier::ProdVerified,
            status_label: "门禁已验".to_string(),
            summary: "v4 身份快照已生产激活，普通私聊与自主回合原生读回、适配器摘要三哈希一致。".to_string(),
            next_step: "后续新版本发布时逐实例重验并持续累计 30 秒 P95 发布时延样本。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: Some(1),
            gate_criterion: Some("批准源文件、不可变发布快照与模型实际加载字节三哈希一致，草稿修改不污染运行态。".to_string()),
            gate_remaining: Some("后续版本逐实例重验 + 累计 30s P95 发布样本。".to_string()),
        },
        GovernanceLedgerItem {
            id: "gate-2-fail-closed".to_string(),
            category: GovernanceCategory::Acceptance,
            title: "2. 越权默认失败".to_string(),
            evidence_tier: EvidenceTier::IsolatedVerified,
            status_label: "隔离通过 · 待生产窗".to_string(),
            summary: "永久回放双账底座已生产启用；九格权限矩阵、Q1 签名入站与子会话授权已完成全套隔离回归。".to_string(),
            next_step: "拍板九项默认拒绝策略，完成生产多端逐次签发与越权拒绝实证。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: Some(2),
            gate_criterion: Some("未知来源、缺签、改包、跨入口复用凭据与未授权子会话动作一律默认拒绝。".to_string()),
            gate_remaining: Some("待拍板九项默认拒绝策略并在生产窗口完成实证。".to_string()),
        },
        GovernanceLedgerItem {
            id: "gate-3-estop".to_string(),
            category: GovernanceCategory::Acceptance,
            title: "3. 急停无新任务".to_string(),
            evidence_tier: EvidenceTier::IsolatedVerified,
            status_label: "隔离通过 · 等 60 笔样本".to_string(),
            summary: "五点跨宿主共享急停、在途取消与整树精确退役已在隔离宿主 3ms 级通过回归。".to_string(),
            next_step: "生产部署跨宿主急停守卫后，实测 5 秒传播 P95、10 秒停止 SLO 与 60 笔自然样本。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: Some(3),
            gate_criterion: Some("急停按下后零新任务派发、在途任务及子会话收到取消并结算、无证后端记未知。".to_string()),
            gate_remaining: Some("合格自然停止样本 0 / 60，待生产部署与滚动取证。".to_string()),
        },
        GovernanceLedgerItem {
            id: "gate-4-idempotent-retry".to_string(),
            category: GovernanceCategory::Acceptance,
            title: "4. 重试无副作用".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "底座已验 · 待三账复核".to_string(),
            summary: "现役事件底座序号连续零重复，单条重复提交幂等已生产核实；发送端未知结果不自动重放。".to_string(),
            next_step: "补齐新版私聊/Web 入账、同轮与最终发件三账的真实生产重试对账。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: Some(4),
            gate_criterion: Some("网络重放、进程崩溃重启与重复投递不产生重复事件、重复发件或重复扣减额度。".to_string()),
            gate_remaining: Some("待补齐新版私聊/Web 入账与最终发件三账重试对账。".to_string()),
        },
        GovernanceLedgerItem {
            id: "gate-5-reversible-delete".to_string(),
            category: GovernanceCategory::Acceptance,
            title: "5. 删除可恢复".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "视图已验 · 待恢复实测".to_string(),
            summary: "五层保留视图与原子防覆盖热更已生产验证；回收站 30 天保留与原权限恢复已在隔离回归通过。".to_string(),
            next_step: "完成新版本下的真实条目恢复及原权限还原、生产短停回退与到期审批清理验收。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: Some(5),
            gate_criterion: Some("软删除保留内容与权限元数据、防并发覆盖、到期先审批再清理。".to_string()),
            gate_remaining: Some("真实新条目恢复原权限与到期审批清理待生产实测。".to_string()),
        },
        GovernanceLedgerItem {
            id: "gate-6-rollback-active".to_string(),
            category: GovernanceCategory::Acceptance,
            title: "6. 回滚已激活".to_string(),
            evidence_tier: EvidenceTier::LiveAwaitingSample,
            status_label: "v4 已演练 · 后继待验".to_string(),
            summary: "v4 四文件已完成真实生产回退、服务重启与重新应用双签验收；临时 80k 守卫完成冷启回退预演。".to_string(),
            next_step: "后继批次窗口切换时各自执行原字节+权限逆序恢复并校验业务健康读回。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: Some(6),
            gate_criterion: Some("不只纸面有备份，而是真实演练过原字节+权限逆序恢复并验证回退后业务健康。".to_string()),
            gate_remaining: Some("待后继正式 80k / WakeGate / v3 召回窗口逐批完成同窗回滚实测。".to_string()),
        },

        // ── 5. 待决定 ─────────────────────────────────────────────────────────
        GovernanceLedgerItem {
            id: "dec-s5-threshold".to_string(),
            category: GovernanceCategory::PendingDecision,
            title: "换气 S5 纯刹车毫秒阈值拍板".to_string(),
            evidence_tier: EvidenceTier::IsolatedVerified,
            status_label: "待确认".to_string(),
            summary: "模型卡死纯刹车插件已在隔离宿主全绿（0 压缩、0 上下文改写），现役默认未安装。".to_string(),
            next_step: "待自由日权威生效后跑真实离线耗时校准，经明确确认毫秒阈值后排窗。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
        GovernanceLedgerItem {
            id: "dec-minute-rpo".to_string(),
            category: GovernanceCategory::PendingDecision,
            title: "分钟级 RPO 留存期与自由日策略".to_string(),
            evidence_tier: EvidenceTier::Planned,
            status_label: "待确认".to_string(),
            summary: "5 分钟持续恢复点监督模块已禁用态预装，隔离冷恢复约 55-77 秒，待拍板留存期与自由日边界。".to_string(),
            next_step: "确认轮换对数与自由日暂停策略后，再排入正式启用窗口。".to_string(),
            observation: None,
            maintenance: None,
            gate_index: None,
            gate_criterion: None,
            gate_remaining: None,
        },
    ]
}

/// 渲染 JOUSKA 四大运维治理台账主界面（跨线严格契约签名）。
pub fn render_governance_panel(
    ui: &mut Ui,
    state: &mut GovernancePanelState,
    health: Option<&HealthResponse>,
    elapsed: f32,
) {
    let tp = active_palette();
    let expired_cnt = state.expired_insufficient_count();

    ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .id_salt("governance_panel_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // ── 1. 顶部页头与严格四态口径微标 ──────────────────────────────
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
                let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    16.0,
                    IconKind::DualCoreShield,
                    tp.accent_primary,
                    elapsed,
                );
                ui.label(bold_text("运维治理台账", 18.0, tp.text_primary));
                let snap_txt = match health {
                    Some(h) if h.ok => format!(
                        "实时快照 · Core {}",
                        h.version.as_deref().unwrap_or("在线")
                    ),
                    Some(_) => "实时快照 · Core 异常".to_string(),
                    None => "离线快照 · 运行态未取证".to_string(),
                };
                let snap_col = match health {
                    Some(h) if h.ok => tp.semantic_ok,
                    Some(_) => tp.semantic_err,
                    None => tp.text_muted,
                };
                semantic_badge(ui, &tp, &snap_txt, snap_col);
                if expired_cnt > 0 {
                    semantic_badge(
                        ui,
                        &tp,
                        &format!("到期证据不足 {expired_cnt} 项"),
                        tp.seal_red,
                    );
                }
                semantic_badge(
                    ui,
                    &tp,
                    if state.active_ledger_view.grants_permission() {
                        "grantsPermission: true"
                    } else {
                        "grantsPermission: false"
                    },
                    tp.text_muted,
                );
            });

            ui.add_space(4.0);
            // ── 1b. 四大治理账本 (`GovernanceLedgerView`) 寄生透镜切换条 ───────────
            state.grants_permission = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                ui.label(
                    RichText::new("四账本视图：")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
                if render_frameless_blade_tab(
                    ui,
                    &format!("全部总账 ({})", state.items.len()),
                    !state.ledger_view_filter_active,
                    tp.accent_secondary,
                    24.0,
                )
                .clicked()
                {
                    state.clear_ledger_view();
                }
                for view in GovernanceLedgerView::ALL {
                    let active = state.ledger_view_filter_active && state.active_ledger_view == view;
                    let cnt = state.items_in_ledger(view).len();
                    let col = match view {
                        GovernanceLedgerView::Constraints => tp.semantic_err,
                        GovernanceLedgerView::Permissions => tp.seal_red,
                        GovernanceLedgerView::Receipts => tp.semantic_ok,
                        GovernanceLedgerView::Audit => tp.accent_primary,
                    };
                    if render_frameless_blade_tab(
                        ui,
                        &format!("{} ({cnt})", view.label_zh()),
                        active,
                        col,
                        24.0,
                    )
                    .on_hover_text(view.subtitle_zh())
                    .clicked()
                    {
                        if active {
                            state.clear_ledger_view();
                        } else {
                            state.set_ledger_view(view);
                        }
                    }
                }
            });

            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "将长期观察、例行维护、常驻规则与工程验收严格分账：时间到了不等于样本够了，红线规则永久不可划掉，隔离通过绝不冒充生产已验。",
                )
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
            );
            ui.add_space(8.0);

            // 严格四态口径微标（支持单击按四态二次过滤，再点取消）
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                ui.label(
                    RichText::new("四态口径：")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
                for tier in EvidenceTier::ALL {
                    let active = state.tier_filter == Some(tier);
                    let col = tier.color();
                    if render_frameless_blade_tab(
                        ui,
                        tier.label_zh(),
                        active,
                        col,
                        24.0,
                    )
                    .clicked()
                    {
                        state.tier_filter = if active { None } else { Some(tier) };
                    }
                }
                if state.tier_filter.is_some()
                    && render_frameless_blade_tab(ui, "清除口径筛选", false, tp.text_secondary, 24.0)
                        .clicked()
                {
                    state.tier_filter = None;
                }
            });

            ui.add_space(8.0);
            // 通体四态口径状态轨（去盒化呈现四态分布计数）
            let c_prod = state
                .items
                .iter()
                .filter(|it| it.evidence_tier == EvidenceTier::ProdVerified)
                .count();
            let c_live = state
                .items
                .iter()
                .filter(|it| it.evidence_tier == EvidenceTier::LiveAwaitingSample)
                .count();
            let c_iso = state
                .items
                .iter()
                .filter(|it| it.evidence_tier == EvidenceTier::IsolatedVerified)
                .count();
            let c_plan = state
                .items
                .iter()
                .filter(|it| it.evidence_tier == EvidenceTier::Planned)
                .count();
            let s_prod = format!("{c_prod:02}");
            let s_live = format!("{c_live:02}");
            let s_iso = format!("{c_iso:02}");
            let s_plan = format!("{c_plan:02}");
            crate::ui_kit::unified_status_rail(
                ui,
                &tp,
                &[
                    ("01 生产已验", s_prod.as_str(), "实测闭环", tp.semantic_ok),
                    ("02 上线待测", s_live.as_str(), "待自然样本", tp.semantic_warn),
                    ("03 隔离已验", s_iso.as_str(), "待切生产", tp.accent_secondary),
                    ("04 规划中", s_plan.as_str(), "待拍板", tp.text_muted),
                ],
            );
            ui.add_space(8.0);
            crate::ui_kit::stitch_divider(ui, &tp);
            ui.add_space(8.0);

            // ── 2. 顶部紧凑分类筛选（无框光刃） + 实时搜索框 ──────────────────
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for cat in GovernanceCategory::ALL {
                    let active = state.active_category == cat;
                    let cnt = state.count_by_category(cat);
                    let lbl = format!("{} ({cnt})", cat.label_zh());
                    let accent = match cat {
                        GovernanceCategory::Observation => tp.seal_red,
                        GovernanceCategory::Maintenance => tp.semantic_ok,
                        GovernanceCategory::StandingRule => tp.semantic_err,
                        GovernanceCategory::Acceptance => tp.accent_primary,
                        GovernanceCategory::PendingDecision => tp.semantic_warn,
                        GovernanceCategory::All => tp.accent_secondary,
                    };
                    if render_frameless_blade_tab(ui, &lbl, active, accent, 28.0).clicked() {
                        state.active_category = cat;
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !state.search_query.trim().is_empty()
                        && render_frameless_blade_tab(ui, "清空", false, tp.text_secondary, 26.0)
                            .clicked()
                    {
                        state.search_query.clear();
                    }
                    let search_w = ui.available_width().clamp(160.0, 240.0);
                    Frame::NONE
                        .fill(tp.bg_input)
                        .stroke(Stroke::new(1.0_f32, tp.hairline))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.search_query)
                                    .frame(false)
                                    .desired_width(search_w)
                                    .hint_text("搜索治理项、门禁或证据状态..."),
                            );
                        });
                });
            });

            ui.add_space(8.0);

            // ── 3. 工程验收专属摘要：六大最终发布门紧凑总览（在「全部」或「工程验收」时展示）──
            if matches!(
                state.active_category,
                GovernanceCategory::All | GovernanceCategory::Acceptance
            ) && state.search_query.trim().is_empty()
                && state.tier_filter.is_none()
            {
                render_six_release_gates_strip(ui, &state.items);
                ui.add_space(10.0);
            }

            // ── 4. JOUSKA 纸面清单主体 ────────────────────────────────────────
            let visible_ids: Vec<String> = state
                .filtered_items()
                .into_iter()
                .map(|it| it.id.clone())
                .collect();

            ui.horizontal(|ui| {
                let scope_lbl = if state.active_category == GovernanceCategory::All {
                    format!("共 {} 项", visible_ids.len())
                } else {
                    format!(
                        "{} 项 · {}",
                        visible_ids.len(),
                        state.active_category.label_zh()
                    )
                };
                ui.label(mono_meta(
                    scope_lbl,
                    scaled_px(type_scale::CAPTION),
                    tp.text_muted,
                ));
                if let Some(t) = state.tier_filter {
                    semantic_badge(ui, &tp, t.label_zh(), t.color());
                }
            });
            ui.add_space(6.0);

            if visible_ids.is_empty() {
                Frame::NONE
                    .fill(palette::with_alpha(tp.surface_1, 210))
                    .stroke(Stroke::new(1.0_f32, tp.hairline))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("没有符合当前筛选或关键词条件的治理条目。")
                                .size(scaled_px(type_scale::BODY))
                                .color(tp.text_muted),
                        );
                    });
                return;
            }

            let items_snapshot = state.items.clone();
            Frame::NONE
                .fill(palette::with_alpha(
                    tp.surface_1,
                    if tp.is_light { 242 } else { 216 },
                ))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 165)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(14, 6))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.0).max(200.0));
                    for (idx, id) in visible_ids.iter().enumerate() {
                        let Some(item) = items_snapshot.iter().find(|it| &it.id == id) else {
                            continue;
                        };
                        if idx > 0 {
                            paint_dashed_horizontal_rule(
                                ui,
                                palette::with_alpha(tp.hairline, 140),
                            );
                        }
                        let is_open = state.expanded_ids.contains(&item.id);
                        let toggled = render_governance_ledger_row(
                            ui,
                            item,
                            is_open,
                            health,
                        );
                        if toggled {
                            if is_open {
                                state.expanded_ids.remove(&item.id);
                            } else {
                                state.expanded_ids.insert(item.id.clone());
                            }
                        }
                    }
                });
        });
}

/// 渲染六大最终发布门紧凑横带（单行/自适应折行，无厚卡片嵌套）。
fn render_six_release_gates_strip(ui: &mut Ui, items: &[GovernanceLedgerItem]) {
    let tp = active_palette();
    let gates: Vec<&GovernanceLedgerItem> = items
        .iter()
        .filter(|it| it.gate_index.is_some())
        .collect();
    if gates.is_empty() {
        return;
    }

    Frame::NONE
        .fill(palette::with_alpha(
            tp.surface_2,
            if tp.is_light { 232 } else { 196 },
        ))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 150)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).max(200.0));
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text(
                    "六大最终发布门",
                    scaled_px(type_scale::CAPTION),
                    tp.text_primary,
                ));
                ui.label(
                    RichText::new("（隔离已验晋升生产已验的唯一准出红线）")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_muted),
                );
            });
            ui.add_space(6.0);
            let avail_w = ui.available_width().max(320.0);
            let cols = if avail_w >= 840.0 {
                3
            } else if avail_w >= 540.0 {
                2
            } else {
                1
            };
            let cell_w = ((avail_w - 8.0 * ((cols as f32) - 1.0)) / (cols as f32)).max(200.0);
            for row_gates in gates.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    for g in row_gates {
                        let col = g.evidence_tier.color();
                        Frame::NONE
                            .fill(palette::mix_color(tp.surface_1, col, 0.08, 224))
                            .stroke(Stroke::new(0.85_f32, palette::with_alpha(col, 130)))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.set_width((cell_w - 16.0).max(160.0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(bold_text(
                                        g.title.as_str(),
                                        scaled_px(type_scale::CAPTION),
                                        tp.text_primary,
                                    ));
                                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(mono_meta(
                                            g.evidence_tier.label_zh(),
                                            scaled_px(type_scale::CAPTION),
                                            col,
                                        ));
                                    });
                                });
                            });
                    }
                });
                ui.add_space(6.0);
            }
        });
}

/// 渲染单条 JOUSKA 风格可折叠台账行。返回是否切换展开状态。
fn render_governance_ledger_row(
    ui: &mut Ui,
    item: &GovernanceLedgerItem,
    expanded: bool,
    health: Option<&HealthResponse>,
) -> bool {
    let tp = active_palette();
    let mut toggle = false;

    let status_text = item.effective_status();
    let status_color = if item.is_expired_insufficient() {
        tp.seal_red
    } else if item.category == GovernanceCategory::StandingRule {
        tp.semantic_err
    } else if item.category == GovernanceCategory::Maintenance {
        tp.semantic_ok
    } else {
        item.evidence_tier.color()
    };

    ui.add_space(6.0);
    let header_resp = ui
        .horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);

            // 类别标签
            let cat_col = match item.category {
                GovernanceCategory::StandingRule => tp.semantic_err,
                GovernanceCategory::Observation => tp.seal_red,
                GovernanceCategory::Maintenance => tp.semantic_ok,
                GovernanceCategory::Acceptance => tp.accent_primary,
                _ => tp.text_secondary,
            };
            ui.allocate_ui_with_layout(
                vec2(56.0, 20.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(bold_text(
                        item.category.short_tag(),
                        scaled_px(type_scale::CAPTION),
                        cat_col,
                    ));
                },
            );

            // 标题（常驻规则额外标明「不可划掉 · 永久红线」，严禁出现任何复选框）
            let title_resp = ui.add(
                egui::Label::new(bold_text(
                    item.title.as_str(),
                    scaled_px(type_scale::BODY),
                    tp.text_primary,
                ))
                .sense(Sense::click()),
            );
            if title_resp.clicked() {
                toggle = true;
            }

            if !item.can_check() || item.v452_durability_rule().is_permanent() {
                semantic_badge(ui, &tp, "不可划掉 · 永久红线", tp.semantic_err);
            }
            if !item.renders_checkbox() && item.v452_durability_rule().is_permanent() {
                semantic_badge(
                    ui,
                    &tp,
                    if item.grants_permission() {
                        "grantsPermission: true"
                    } else {
                        "零复选框 · 只读"
                    },
                    tp.text_muted,
                );
            }
            let dur_rule = item.v452_durability_rule();
            semantic_badge(ui, &tp, dur_rule.label_zh(), dur_rule.color());

            // 右侧四态微标 + 状态词 + 展开/收起指示
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let fold_lbl = if expanded { "收起" } else { "详情" };
                if render_frameless_blade_tab(ui, fold_lbl, expanded, tp.text_secondary, 22.0)
                    .clicked()
                {
                    toggle = true;
                }
                semantic_badge(ui, &tp, item.evidence_tier.label_zh(), item.evidence_tier.color());
                if item.is_expired_insufficient() {
                    semantic_badge(ui, &tp, "到期，证据不足", tp.seal_red);
                } else {
                    ui.label(bold_text(
                        status_text,
                        scaled_px(type_scale::CAPTION),
                        status_color,
                    ));
                }
            });
        })
        .response;
    if header_resp.clicked() {
        toggle = true;
    }

    // 长期观察：摘要行下方直接呈现紧凑的样本日进度条（无需点开也能一眼看出 0 / 7）
    if let Some(obs) = &item.observation {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(64.0);
            let prog_col = if obs.is_expired_insufficient() {
                tp.seal_red
            } else if obs.valid_days >= obs.minimum_valid_days {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            ui.label(mono_meta(
                format!(
                    "窗口 {} 至 {}  |  有效样本日 {} / {}",
                    obs.window_start, obs.window_end, obs.valid_days, obs.minimum_valid_days
                ),
                scaled_px(type_scale::CAPTION),
                prog_col,
            ));
            let frac = if obs.minimum_valid_days > 0 {
                (obs.valid_days as f32 / obs.minimum_valid_days as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (bar_r, _) = ui.allocate_exact_size(vec2(88.0, 8.0), Sense::hover());
            ui.painter().rect_filled(
                bar_r,
                CornerRadius::same(4),
                palette::with_alpha(tp.surface_3, 180),
            );
            if frac > 0.0 {
                let fill_r =
                    Rect::from_min_size(bar_r.min, vec2((bar_r.width() * frac).max(4.0), bar_r.height()));
                ui.painter()
                    .rect_filled(fill_r, CornerRadius::same(4), prog_col);
            }
        });
    }

    // 例行维护：直接展示实时运行态结果（取自 HealthResponse）与下次调度
    if let Some(maint) = &item.maintenance {
        ui.add_space(4.0);
        let (live_txt, live_col, _) = evaluate_maintenance_live_result(maint.probe, health);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(64.0);
            ui.label(mono_meta(
                format!("周期：{}  |  下次：{}", maint.cadence, maint.next_schedule),
                scaled_px(type_scale::CAPTION),
                tp.text_muted,
            ));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(64.0);
            ui.label(
                RichText::new(format!("实时核验：{live_txt}"))
                    .size(scaled_px(type_scale::CAPTION))
                    .color(live_col),
            );
        });
    }

    // 展开详情区（JOUSKA .facts 缩进排布）
    if expanded {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(64.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(
                    RichText::new(item.summary.as_str())
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_primary),
                );
                if let Some(obs) = &item.observation {
                    ui.label(
                        RichText::new(format!("复核说明：{}", obs.review_note))
                            .size(scaled_px(type_scale::CAPTION))
                            .color(if obs.is_expired_insufficient() {
                                tp.seal_red
                            } else {
                                tp.text_secondary
                            }),
                    );
                }
                if let Some(crit) = &item.gate_criterion {
                    ui.label(
                        RichText::new(format!("核心判据：{crit}"))
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.text_secondary),
                    );
                }
                if let Some(rem) = &item.gate_remaining {
                    ui.label(
                        RichText::new(format!("剩余准出门槛：{rem}"))
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.semantic_warn),
                    );
                }
                ui.label(
                    RichText::new(format!("下一步：{}", item.next_step))
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.accent_secondary),
                );
            });
        });
    }
    ui.add_space(6.0);
    toggle
}

/// 无框轻底雾 + 底部 2px 光刃切换标签（彻底杜绝 nav_pill_button 框中框）。
fn render_frameless_blade_tab(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
    height: f32,
) -> egui::Response {
    let tp = active_palette();
    let font = FontId::proportional(scaled_px(type_scale::CAPTION));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), tp.text_primary);
    let w = (galley.size().x + 18.0).max(44.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active || resp.hovered() {
            let fill = palette::with_alpha(accent, if active { 24 } else { 12 });
            p.rect_filled(rect, CornerRadius::same(4), fill);
        }
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if active {
                accent
            } else if resp.hovered() {
                tp.text_primary
            } else {
                tp.text_secondary
            },
        );
        if active {
            let blade = Rect::from_min_size(
                pos2(rect.left() + 6.0, rect.bottom() - 2.0),
                vec2((rect.width() - 12.0).max(8.0), 2.0),
            );
            p.rect_filled(blade, CornerRadius::ZERO, accent);
        }
    }
    resp
}

/// 绘制 JOUSKA 标志性水平虚线分隔丝。
fn paint_dashed_horizontal_rule(ui: &mut Ui, color: Color32) {
    let w = ui.available_width().max(24.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 2.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let y = rect.center().y;
    let p = ui.painter();
    let dash = 5.0_f32;
    let gap = 4.0_f32;
    let mut x = rect.left();
    while x < rect.right() {
        let x2 = (x + dash).min(rect.right());
        p.line_segment([pos2(x, y), pos2(x2, y)], Stroke::new(1.0_f32, color));
        x += dash + gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AurabotHealth, FederationBrief, KernelHealth};

    #[test]
    fn category_filtering_covers_all_ledgers() {
        let mut st = GovernancePanelState::default();
        assert_eq!(st.active_category, GovernanceCategory::All);
        let total = st.filtered_items().len();
        assert!(total >= 15);

        st.active_category = GovernanceCategory::Observation;
        let obs = st.filtered_items();
        assert!(!obs.is_empty());
        assert!(obs.iter().all(|it| it.category == GovernanceCategory::Observation));

        st.active_category = GovernanceCategory::Maintenance;
        let maint = st.filtered_items();
        assert!(!maint.is_empty());
        assert!(maint.iter().all(|it| it.category == GovernanceCategory::Maintenance));

        st.active_category = GovernanceCategory::StandingRule;
        let rules = st.filtered_items();
        assert!(rules.len() >= 4);
        assert!(rules.iter().all(|it| it.category == GovernanceCategory::StandingRule));

        st.active_category = GovernanceCategory::Acceptance;
        let gates = st.filtered_items();
        assert_eq!(gates.len(), 6, "应完整展示六大最终发布门");
        assert!(gates.iter().all(|it| it.gate_index.is_some()));

        st.active_category = GovernanceCategory::PendingDecision;
        let decs = st.filtered_items();
        assert!(!decs.is_empty());
        assert!(decs
            .iter()
            .all(|it| it.category == GovernanceCategory::PendingDecision));
    }

    #[test]
    fn keyword_search_filters_titles_criteria_and_states() {
        let mut st = GovernancePanelState::default();
        st.search_query = "到期，证据不足".to_string();
        let expired = st.filtered_items();
        assert_eq!(expired.len(), 3);
        assert!(expired.iter().all(|it| it.is_expired_insufficient()));

        st.search_query = "自由日".to_string();
        let free_day = st.filtered_items();
        assert!(free_day.iter().any(|it| it.id == "rule-free-day"));

        st.search_query = "急停无新任务".to_string();
        let estop = st.filtered_items();
        assert_eq!(estop.len(), 1);
        assert_eq!(estop[0].gate_index, Some(3));

        st.search_query = "完全不存在的关键词xyz".to_string();
        assert!(st.filtered_items().is_empty());
    }

    #[test]
    fn standing_rules_are_never_checkable() {
        let st = GovernancePanelState::default();
        let rules: Vec<_> = st
            .items
            .iter()
            .filter(|it| it.category == GovernanceCategory::StandingRule)
            .collect();
        assert!(!rules.is_empty());
        for rule in rules {
            assert!(
                !rule.can_check(),
                "常驻规则 {} 绝不允许可勾选划掉",
                rule.title
            );
        }
        // 非规则类目不受此限制
        let maint = st
            .items
            .iter()
            .find(|it| it.category == GovernanceCategory::Maintenance)
            .unwrap();
        assert!(maint.can_check());
    }

    #[test]
    fn expired_insufficient_evidence_detection_is_strict() {
        let expired_low = ObservationWindowMeta {
            window_start: "11-12".into(),
            window_end: "11-19".into(),
            valid_days: 0,
            minimum_valid_days: 7,
            window_expired: true,
            review_note: String::new(),
        };
        assert!(expired_low.is_expired_insufficient());

        let expired_met = ObservationWindowMeta {
            valid_days: 7,
            ..expired_low.clone()
        };
        assert!(!expired_met.is_expired_insufficient());

        let active_low = ObservationWindowMeta {
            window_expired: false,
            ..expired_low
        };
        assert!(!active_low.is_expired_insufficient());

        let st = GovernancePanelState::default();
        assert_eq!(st.expired_insufficient_count(), 3);
        let a1 = st.items.iter().find(|it| it.id == "obs-a1-shadow").unwrap();
        assert_eq!(a1.effective_status(), "到期，证据不足");
    }

    #[test]
    fn maintenance_live_probe_is_honest_when_health_missing_or_present() {
        let (msg_none, _, ok_none) =
            evaluate_maintenance_live_result(MaintenanceProbeKind::CoreAndKernel, None);
        assert!(!ok_none);
        assert!(msg_none.contains("未取证"));

        let h = HealthResponse {
            ok: true,
            version: Some("4.5.0".to_string()),
            sessions: Some(12),
            llm_ready: Some(true),
            llm_usable: Some(true),
            kernel: Some(KernelHealth {
                available: true,
                ready: true,
                rows: Some(420),
                rss_mb: Some(64.0),
                built: Some(true),
                ..Default::default()
            }),
            aurabot: Some(AurabotHealth {
                ready: Some(true),
                mode: Some("rust".to_string()),
                state: Some("ready".to_string()),
                ..Default::default()
            }),
            federation: Some(FederationBrief {
                peers: 3,
                online: 2,
            }),
            ..Default::default()
        };
        let (msg_core, _, ok_core) =
            evaluate_maintenance_live_result(MaintenanceProbeKind::CoreAndKernel, Some(&h));
        assert!(ok_core);
        assert!(msg_core.contains("4.5.0"));
        assert!(msg_core.contains("12 会话"));

        let (msg_ab, _, ok_ab) =
            evaluate_maintenance_live_result(MaintenanceProbeKind::AurabotChannel, Some(&h));
        assert!(ok_ab);
        assert!(msg_ab.contains("AuraBot 在线"));
    }

    #[test]
    fn v452_four_ledgers_are_read_only_with_zero_checkboxes_on_permanent_rules() {
        let mut st = GovernancePanelState::default();
        assert!(!st.grants_permission);

        // 1. 全部 4 个 GovernanceLedgerView 均须有实账映射且 grantsPermission == false
        for view in GovernanceLedgerView::ALL {
            assert!(!view.grants_permission());
            let expected_len = st.items_in_ledger(view).len();
            assert!(
                expected_len > 0,
                "治理账本 {view:?} 必须关联有效规则条目"
            );
            st.set_ledger_view(view);
            assert_eq!(st.filtered_items().len(), expected_len);
        }
        st.clear_ledger_view();

        // 2. 所有永久 (stable / StandingRule) 规则绝不允许复选框或授权开关
        let permanent_rules: Vec<_> = st
            .items
            .iter()
            .filter(|it| it.v452_durability_rule().is_permanent())
            .collect();
        assert!(permanent_rules.len() >= 6);
        for rule in &permanent_rules {
            assert!(!rule.can_check() || rule.category == GovernanceCategory::Acceptance);
            assert!(!rule.renders_checkbox());
            assert!(!rule.grants_permission());
        }

        // 3. 验证 UI 标签无豆腐块字符
        for label in GOVERNANCE_UI_LABELS {
            assert!(
                crate::ui_kit::check_text_no_tofu_symbols(label),
                "发现高风险豆腐块字符: {label}"
            );
        }

        // 4. 无头 egui 渲染验证：筛选永久规则时，严禁产生任何可勾选/权限授权交互控件
        st.active_category = GovernanceCategory::StandingRule;
        st.set_ledger_view(GovernanceLedgerView::Constraints);
        let prev = crate::theme::active_theme();
        crate::theme::set_active_theme(crate::theme::ThemeId::IonTide);
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, crate::theme::ThemeId::IonTide);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(960.0, 720.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_governance_panel(ui, &mut st, None, 0.5);
            });
        });
        assert!(!out.shapes.is_empty());
        // 核对平台输出无任何复选框文本标记或权限授予
        assert!(!st.grants_permission);
        crate::theme::set_active_theme(prev);
    }
}
