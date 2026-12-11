//! Powertools 设计稿融合（原生端）：Harness 对话台右侧「概览」侧栏 + 940px 仪表盘浮窗。
//!
//! 设计依据：`ui-design-reference/overview_design_spec.md`、`index.html`、`dashboard.html`；
//! 接口约定：`wt/CONTRACT-powertools.md`（`/api/powertools/{live,overview,events,pricing}`）。
//!
//! ★ 整块功能自成一体：自己的后台取数运行时、自己的 Onyx 取色（`crate::onyx`）、自己的偏好键，
//!   主程序只需挂三处：对话台前挂侧栏、中央面板后挂浮窗、顶栏放一个入口按钮。

pub mod client;
pub mod dashboard;
pub mod format;
pub mod models;
pub mod orb;
pub mod sidebar;
pub mod widgets;

#[cfg(test)]
mod tests;

use crate::chat_panel::ChatPanelState;
use client::{PtClient, PtEvent};
pub use dashboard::DashTab;
use dashboard::{Dashboard, HeatMetric, RangeKey};
use sidebar::{OverviewSidebar, SidebarAction};
use std::path::{Path, PathBuf};

/// 供零豆腐块自检审计的 Powertools 固定中文文案（严禁易乱码 Unicode / Emoji 符号）。
#[allow(dead_code)]
pub(crate) const POWERTOOLS_UI_LABELS: &[&str] = &[
    "Powertools",
    "概览",
    "请求事件",
    "价格",
    "仪表盘",
    "设置",
    "子智能体",
    "后台任务",
    "任务进度",
    "当前额度",
    "工具调用",
    "用时",
    "固定概览面板",
    "取消固定（收成细栏，悬停浮现）",
    "更多",
    "打开 Powertools 仪表盘",
    "全部展开",
    "全部收起",
    "固定侧栏",
    "取消固定侧栏",
    "展开并固定概览侧栏",
    "暂无子智能体",
    "暂无后台任务",
    "暂无额度数据",
    "已完成",
    "待命",
    "已停止",
    "执行异常",
    "正在思考",
    "正在检索",
    "正在执行工具",
    "正在生成回复",
    "等待模型响应",
    "等待操作确认",
    "需要你确认后继续",
    "内核未提供 /api/powertools/live，以下为本地对话状态",
    "刷新数据",
    "在浏览器打开完整页",
    "正在打开浏览器...",
    "已在浏览器打开完整页",
    "在应用内铺满窗口",
    "还原为浮窗",
    "缓存骤降",
    "只看会话",
    "清除",
    "点击查看本会话的缓存骤降请求",
    "上下文窗口未知",
    "占用",
    "命中",
    "关闭（Esc）",
    "最近 24 小时",
    "最近 7 天",
    "最近 30 天",
    "请求次数",
    "累计 Token",
    "费用",
    "成功",
    "错误",
    "中止",
    "缓存命中",
    "单次均价",
    "用量热力图",
    "Token",
    "请求",
    "模型健康时间线",
    "Token 分布",
    "费用分布",
    "其他",
    "搜索事件（模型、错误、会话）",
    "全部模型",
    "全部来源",
    "全部结果",
    "时间",
    "模型",
    "结果",
    "速度 / 延迟",
    "输入",
    "缓存读取",
    "缓存命中率",
    "输出",
    "骤降",
    "上一页",
    "下一页",
    "每百万 Token 单价 (USD)",
    "正式标准价",
    "含 API 优惠",
    "API 优惠",
    "重新拉取价格",
    "正在拉取...",
    "编辑",
    "添加模型",
    "取消",
    "保存",
    "价格表已保存",
    "还没有价格数据",
    "当前内核没有提供 Powertools 接口",
    "暂时取不到数据",
    "重新检测",
    "重试",
    "暂无数据",
    "缓存写入",
    "部分失败",
    "用量：服务商没有回报",
    "有请求但还没定价",
    "加入价格表并填写",
    "加入已用模型",
    "从已用的模型开始填写",
];

/// 需要主程序切换工作台的导航动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowertoolsNav {
    /// 侧栏导航行「设置」：切到设置工作台
    Settings,
}

/// 持久化在 `desktop-prefs.json` 里的键（与主题偏好共存，读改写时保留其它字段）。
const PREFS_KEY: &str = "powertools";
const PREFS_FILENAME: &str = "desktop-prefs.json";

pub struct PowertoolsUi {
    client: PtClient,
    next_seq: u64,
    pub sidebar: OverviewSidebar,
    pub dashboard: Dashboard,
    prefs_dir: Option<PathBuf>,
}

impl PowertoolsUi {
    pub fn new(base_url: &str, token: Option<String>, prefs_dir: &Path) -> Self {
        let mut ui = Self {
            client: PtClient::new(base_url, token),
            next_seq: 0,
            sidebar: OverviewSidebar::default(),
            dashboard: Dashboard::default(),
            prefs_dir: Some(prefs_dir.to_path_buf()),
        };
        ui.load_prefs();
        ui
    }

    /// 不联网、不读写偏好的实例（单元测试与无头渲染）。
    #[allow(dead_code)]
    pub fn offline() -> Self {
        Self {
            client: PtClient::offline(),
            next_seq: 0,
            sidebar: OverviewSidebar::default(),
            dashboard: Dashboard::default(),
            prefs_dir: None,
        }
    }

    pub fn dashboard_open(&self) -> bool {
        self.dashboard.open
    }

    pub fn toggle_dashboard(&mut self) {
        self.dashboard.open = !self.dashboard.open;
    }

    /// 非阻塞收取后台回包。
    pub fn pump(&mut self, ctx: &egui::Context) {
        self.client.attach_ctx(ctx);
        let now = ctx.input(|i| i.time);
        while let Some(ev) = self.client.try_recv() {
            match ev {
                PtEvent::Live { seq, result } => self.sidebar.accept_live(seq, result, now),
                PtEvent::Overview { seq, result } => {
                    self.dashboard.accept_overview(seq, result, now)
                }
                PtEvent::Events { seq, result } => self.dashboard.accept_events(seq, result, now),
                PtEvent::Pricing { seq, saved, result } => {
                    self.dashboard.accept_pricing(seq, saved, result, now)
                }
            }
        }
    }

    /// Harness 对话台右侧挂载「概览」侧栏（保留给兼容性与单测）。
    #[allow(dead_code)]
    pub fn show_sidebar(
        &mut self,
        ctx: &egui::Context,
        chat: &ChatPanelState,
        _elapsed: f32,
    ) -> Option<PowertoolsNav> {
        self.pump(ctx);
        let action = self
            .sidebar
            .show(ctx, &self.client, &mut self.next_seq, chat);
        let nav = action.and_then(|a| self.route(a, ctx));
        self.save_prefs_if_dirty();
        nav
    }

    /// v2.2 将 Powertools 的 128 粒子状态球、子智能体、后台任务、任务进度与当前额度直接嵌入
    /// 唯一右翼 Inspector 的「引擎遥测」Tab，彻底消灭 Chat 页双右栏叠罗汉！
    pub fn render_embedded_telemetry(
        &mut self,
        ui: &mut egui::Ui,
        chat: &ChatPanelState,
    ) -> Option<PowertoolsNav> {
        let ctx = ui.ctx().clone();
        self.pump(&ctx);
        let action = self
            .sidebar
            .show_embedded(ui, &self.client, &mut self.next_seq, chat);
        let nav = action.and_then(|a| self.route(a, &ctx));
        self.save_prefs_if_dirty();
        nav
    }

    /// 侧栏动作的去向：仪表盘相关的就地处理，切工作台的交给主程序。
    pub(crate) fn route(
        &mut self,
        action: SidebarAction,
        ctx: &egui::Context,
    ) -> Option<PowertoolsNav> {
        match action {
            SidebarAction::OpenDashboard(tab) => {
                self.dashboard.open_tab(tab);
                None
            }
            SidebarAction::OpenCacheDrops(session) => {
                self.dashboard.open_cache_drops(session.as_deref());
                None
            }
            SidebarAction::OpenFullPage => {
                self.dashboard
                    .open_full_page_now(self.client.base_url(), ctx);
                None
            }
            SidebarAction::OpenSettings => Some(PowertoolsNav::Settings),
        }
    }

    /// 仪表盘浮窗（任意工作台都可打开；关闭时零开销）。
    pub fn show_dashboard(&mut self, ctx: &egui::Context) {
        self.pump(ctx);
        self.dashboard.show(ctx, &self.client, &mut self.next_seq);
        self.save_prefs_if_dirty();
    }

    // ── 偏好持久化 ─────────────────────────────────────────────────────────
    fn prefs_value(&self) -> serde_json::Value {
        let s = &self.sidebar;
        // ★ 只有用户手动固定 / 取消固定过才写 sidebarPinned；否则省略，下次启动继续按窗口宽度自适应。
        let mut v = serde_json::json!({
            "sections": {
                "subagents": s.open_subagents,
                "background": s.open_background,
                "progress": s.open_progress,
                "quota": s.open_quota,
            },
            "dashboardTab": self.dashboard.tab.as_str(),
            "range": self.dashboard.range.as_param(),
            "heatMetric": match self.dashboard.heat_metric {
                HeatMetric::Tokens => "tokens",
                HeatMetric::Requests => "requests",
                HeatMetric::Cost => "cost",
            },
        });
        if let (Some(p), Some(obj)) = (s.pinned_pref, v.as_object_mut()) {
            obj.insert("sidebarPinned".to_string(), serde_json::Value::Bool(p));
        }
        v
    }

    pub(crate) fn apply_prefs(&mut self, v: &serde_json::Value) {
        let b = |key: &str| v.get(key).and_then(|x| x.as_bool());
        if let Some(p) = b("sidebarPinned") {
            self.sidebar.pinned_pref = Some(p);
            self.sidebar.pinned = p;
        }
        if let Some(sec) = v.get("sections") {
            let sb = |key: &str| sec.get(key).and_then(|x| x.as_bool());
            if let Some(x) = sb("subagents") {
                self.sidebar.open_subagents = x;
            }
            if let Some(x) = sb("background") {
                self.sidebar.open_background = x;
            }
            if let Some(x) = sb("progress") {
                self.sidebar.open_progress = x;
            }
            if let Some(x) = sb("quota") {
                self.sidebar.open_quota = x;
            }
        }
        if let Some(tab) = v.get("dashboardTab").and_then(|x| x.as_str()) {
            self.dashboard.tab = DashTab::from_str_id(tab);
        }
        if let Some(r) = v.get("range").and_then(|x| x.as_str()) {
            self.dashboard.range = RangeKey::from_param(r);
        }
        if let Some(m) = v.get("heatMetric").and_then(|x| x.as_str()) {
            self.dashboard.heat_metric = match m {
                "requests" => HeatMetric::Requests,
                "cost" => HeatMetric::Cost,
                _ => HeatMetric::Tokens,
            };
        }
    }

    fn load_prefs(&mut self) {
        let Some(dir) = self.prefs_dir.clone() else {
            return;
        };
        let Ok(raw) = std::fs::read_to_string(dir.join(PREFS_FILENAME)) else {
            return;
        };
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(p) = v.get(PREFS_KEY) {
                self.apply_prefs(p);
            }
        }
    }

    fn save_prefs_if_dirty(&mut self) {
        if !(self.sidebar.prefs_dirty || self.dashboard.prefs_dirty) {
            return;
        }
        self.sidebar.prefs_dirty = false;
        self.dashboard.prefs_dirty = false;
        let Some(dir) = self.prefs_dir.clone() else {
            return;
        };
        // 读改写：保留主题等其它字段；只读目录或写入失败静默忽略，绝不影响界面
        let path = dir.join(PREFS_FILENAME);
        let mut obj = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        // ★ `powertools` 子对象也是合并写：本版本不认识的子键（更新版本写进去的）原样保留
        let mut mine = obj
            .get(PREFS_KEY)
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        if let serde_json::Value::Object(cur) = self.prefs_value() {
            mine.extend(cur);
        }
        obj.insert(PREFS_KEY.to_string(), serde_json::Value::Object(mine));
        let Ok(bytes) = serde_json::to_vec_pretty(&serde_json::Value::Object(obj)) else {
            return;
        };
        if !dir.exists() && std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let tmp = dir.join(format!("{PREFS_FILENAME}.pt.tmp"));
        if std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::write(&path, &bytes);
        }
    }
}
