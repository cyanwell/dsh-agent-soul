//! AgentSoulNative v2.2 全局 `Ctrl+K` / `Alt+Space` Command Palette（灵犀指令板）。
//!
//! 核心特性：
//! - 居中 `620px` `liquid_glass::paint_liquid_glass_panel` 光学液态玻璃浮窗 + Raycast `kbd_chip` 键帽；
//! - 全键盘掌控：`Up/Down` 移动、`Enter` 执行、`Tab` 切换分类筛选、`Esc` 关闭并回退主题预览；
//! - **四界旗舰主题实时无闪预览**：方向键停留在任意主题项时立即无感应用该主题；按 `Enter` 正式落盘持久化，按 `Esc` 或失焦取消时自动无痕回退至打开前原主题！
//! - 聚合检索：历史会话切换 / Slash 命令（`/plan`, `/team`, `/cognitive`, `/compact`, `/rig`, `/clear`）/ 四界主题 / 全部工作台空间 / 悬浮桌宠 / 右翼 Inspector / Zen 静谧模式 / ECHO 检索 / 内置 3D 动作。

use crate::models::{EchoSearchItem, SessionMeta};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::soulrig_stage::BUILTIN_MOTION_SPECS;
use crate::theme::{active_palette, active_theme, palette, set_active_theme, type_scale, ThemeId};
use crate::ui_kit::{
    bold_text, interactive_chip, kbd_chip, mono_meta, paint_fading_hairline, paint_icon,
    semantic_badge, IconKind,
};
use crate::WorkspaceTab;
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout, Margin,
    Modifiers, Order, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
};

/// 供零豆腐块自检审计的 Command Palette 静态文案清单。
#[allow(dead_code)]
pub(crate) const COMMAND_PALETTE_UI_LABELS: &[&str] = &[
    "全部",
    "会话",
    "命令",
    "主题",
    "工作台",
    "检索",
    "动作",
    "灵犀指令板",
    "输入关键词、/命令、会话名或主题名...",
    "旗舰主题实时预览中 · Enter 确认 / Esc 还原",
    "未匹配到对应指令，按 Enter 可直接检索 ECHO",
    "切换会话",
    "新建对话会话",
    "开关右翼检查器",
    "开关 Zen 静谧模式",
    "唤出透明悬浮桌宠",
    "收起透明悬浮桌宠",
    "同步遥测",
    "刷新当前页面",
    "重启 AgentSoul",
    "检查软件更新",
    "打开主题中心 · 旗舰主题与五维混搭",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCategory {
    All,
    Sessions,
    Commands,
    Themes,
    Pages,
    Echo,
    Motions,
}

impl PaletteCategory {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Sessions,
        Self::Commands,
        Self::Themes,
        Self::Pages,
        Self::Echo,
        Self::Motions,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Sessions => "会话",
            Self::Commands => "命令",
            Self::Themes => "主题",
            Self::Pages => "工作台",
            Self::Echo => "检索",
            Self::Motions => "动作",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Sessions,
            Self::Sessions => Self::Commands,
            Self::Commands => Self::Themes,
            Self::Themes => Self::Pages,
            Self::Pages => Self::Echo,
            Self::Echo => Self::Motions,
            Self::Motions => Self::All,
        }
    }
}

/// 指令板产出的统一动作，由 `main.rs` 消费落地。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteCommand {
    SelectSession(String),
    RunSlash(String),
    CommitTheme(ThemeId),
    JumpTab(WorkspaceTab),
    SearchEcho(String),
    OpenEchoPtr(String),
    ToggleInspector,
    ToggleZenMode,
    ToggleFloatingCompanion,
    ToggleMiniCompanion,
    NewChat,
    OpenThemeCenter,
    OpenSoulArk,
    SyncTelemetry,
    RestartApp,
    CheckUpdate,
    PlayMotion(&'static str),
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub category: PaletteCategory,
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub icon: IconKind,
    pub accent: Color32,
    pub search_blob: String,
    pub cmd: PaletteCommand,
    pub score: i32,
}

/// 传入指令板的只读上下文快照（解耦 `AgentSoulApp` 内部借用）。
pub struct PaletteContext<'a> {
    pub sessions: &'a [SessionMeta],
    pub active_session_id: Option<&'a str>,
    pub echo_hits: &'a [EchoSearchItem],
    pub floating_open: bool,
    pub companion_mode: bool,
    pub inspector_open: bool,
    pub zen_mode: bool,
    pub elapsed: f32,
}

/// `CommandPaletteState`：维护开关、查询词、分类、选中索引与主题无闪预览回退锚点。
#[derive(Debug, Clone)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub category: PaletteCategory,
    pub selected_idx: usize,
    pub focus_pending: bool,
    /// 打开面板前记录的真实主题，用于在键盘浏览四界主题实时预览后按 `Esc` 无痕还原。
    pub original_theme: Option<ThemeId>,
    /// 当前是否处于临时预览另一个主题的状态。
    pub previewing_theme: Option<ThemeId>,
}

impl Default for CommandPaletteState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            category: PaletteCategory::All,
            selected_idx: 0,
            focus_pending: false,
            original_theme: None,
            previewing_theme: None,
        }
    }
}

impl CommandPaletteState {
    /// 打开指令板并锁定原始主题作为回退锚点，同时推进 L2 Cinema Rack Focus 模态景深快照代次。
    pub fn open_launcher(&mut self) {
        if !self.open {
            soul_gfx::bump_modal_rack_focus_epoch();
        }
        self.open = true;
        self.query.clear();
        self.category = PaletteCategory::All;
        self.selected_idx = 0;
        self.focus_pending = true;
        self.original_theme = Some(active_theme());
        self.previewing_theme = None;
    }

    /// 取消关闭指令板；若正在预览其他主题则返回需要恢复的原主题。
    pub fn cancel_and_restore_theme(&mut self) -> Option<ThemeId> {
        self.open = false;
        self.focus_pending = false;
        let restore = match (self.original_theme.take(), self.previewing_theme.take()) {
            (Some(orig), Some(prev)) if orig != prev => {
                set_active_theme(orig);
                Some(orig)
            }
            (Some(orig), None) if active_theme() != orig => {
                set_active_theme(orig);
                Some(orig)
            }
            _ => None,
        };
        restore
    }

    /// 确认提交（不再回退主题）。
    pub fn close_committed(&mut self) {
        self.open = false;
        self.focus_pending = false;
        self.original_theme = None;
        self.previewing_theme = None;
    }

    /// 根据当前选中项同步实时主题预览：
    /// - 若选中项是 `CommitTheme(t)`，即时切换至 `t` 并返回 `Some(t)` 供调用方刷新 egui Visuals；
    /// - 若移离开主题项，恢复至 `original_theme` 并返回 `Some(orig)`。
    pub fn sync_theme_preview(&mut self, selected: Option<&PaletteItem>) -> Option<ThemeId> {
        let orig = self.original_theme?;
        let target = match selected.map(|it| &it.cmd) {
            Some(PaletteCommand::CommitTheme(t)) => *t,
            _ => orig,
        };
        let cur = active_theme();
        if cur != target {
            set_active_theme(target);
            self.previewing_theme = if target == orig { None } else { Some(target) };
            Some(target)
        } else {
            self.previewing_theme = if target == orig { None } else { Some(target) };
            None
        }
    }

    /// 模糊打分：支持连续子串、前缀匹配、多词空格拆分与按序子序列匹配。
    pub fn fuzzy_score(query: &str, haystack: &str) -> Option<i32> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Some(1);
        }
        let h = haystack.to_lowercase();
        if h == q {
            return Some(200);
        }
        if h.starts_with(&q) {
            return Some(150);
        }
        if let Some(idx) = h.find(&q) {
            return Some(120 - (idx as i32).min(40));
        }

        // 多词与匹配（如 "主题 鲸歌" / "team swarm"）
        let tokens: Vec<&str> = q.split_whitespace().filter(|s| !s.is_empty()).collect();
        if tokens.len() > 1 && tokens.iter().all(|tok| h.contains(tok)) {
            return Some(95);
        }

        // 字符子序列匹配（如 "alg" -> "astral-liquid-glass", "cp" -> "compact"）
        let mut h_chars = h.chars();
        let mut matched = 0i32;
        let mut gaps = 0i32;
        for qc in q.chars().filter(|c| !c.is_whitespace()) {
            let mut found = false;
            for hc in h_chars.by_ref() {
                if hc == qc {
                    found = true;
                    matched += 1;
                    break;
                }
                gaps += 1;
            }
            if !found {
                return None;
            }
        }
        if matched > 0 {
            Some((60 + matched * 3 - (gaps / 3)).max(10))
        } else {
            None
        }
    }

    /// 构造过滤并按相关度排序后的候选条目列表。
    pub fn build_items(&self, ctx_data: &PaletteContext<'_>) -> Vec<PaletteItem> {
        let tp = active_palette();
        let cur_theme = active_theme();
        let q_trimmed = self.query.trim();
        let mut items: Vec<PaletteItem> = Vec::new();

        // 0. 当输入以 '/' 开头或匹配 Slash 命令时优先呈现 Slash 指令
        let slash_defs: &[(&str, &str, &str, IconKind, Color32)] = &[
            (
                "/plan",
                "进入规划模式 · 拆解步骤并生成计划产物",
                "规划",
                IconKind::Layers,
                tp.accent_primary,
            ),
            (
                "/team",
                "打开原生智能体团队指挥台 (Swarm x Committee)",
                "团队",
                IconKind::CommitteeGroup,
                tp.seal_red,
            ),
            (
                "/cognitive",
                "打开原生认知哨兵 (DejaVu x HMM 状态解码)",
                "认知",
                IconKind::EyeDejaVu,
                tp.semantic_ok,
            ),
            (
                "/compact",
                "对当前对话执行换气整理压缩上下文",
                "换气",
                IconKind::RefreshSync,
                tp.semantic_warn,
            ),
            (
                "/rig",
                "打开右翼灵境 SoulRig 宽舞台",
                "灵境",
                IconKind::Butterfly,
                tp.accent_highlight,
            ),
            (
                "/clear",
                "创建全新空白对话会话",
                "新建",
                IconKind::Sparkles,
                tp.accent_secondary,
            ),
        ];

        for &(cmd_str, desc, tag, icon, accent) in slash_defs {
            let blob = format!("slash command 命令 {cmd_str} {desc} {tag}");
            if let Some(score) = Self::fuzzy_score(q_trimmed, &blob) {
                let boost = if q_trimmed.starts_with('/') { 80 } else { 0 };
                items.push(PaletteItem {
                    category: PaletteCategory::Commands,
                    title: cmd_str.to_string(),
                    subtitle: desc.to_string(),
                    badge: tag.to_string(),
                    icon,
                    accent,
                    search_blob: blob,
                    cmd: PaletteCommand::RunSlash(cmd_str.to_string()),
                    score: score + boost + 18,
                });
            }
        }

        // 1. 当用户输入关键词时，置顶 ECHO 检索指令
        if !q_trimmed.is_empty() && !q_trimmed.starts_with('/') {
            items.push(PaletteItem {
                category: PaletteCategory::Echo,
                title: format!("ECHO 检索: {q_trimmed}"),
                subtitle: "向 Rust FTS5 + 图记忆引擎检索一手原文".to_string(),
                badge: "检索".to_string(),
                icon: IconKind::SearchEcho,
                accent: tp.accent_primary,
                search_blob: q_trimmed.to_string(),
                cmd: PaletteCommand::SearchEcho(q_trimmed.to_string()),
                score: 210,
            });
        }

        // 2. 旗舰视觉主题（支持上下键实时无闪预览！）
        for theme in ThemeId::ALL {
            let blob = format!(
                "主题 theme 旗舰 皮肤 {} {} {} {}",
                theme.display_name(),
                theme.short_label_zh(),
                theme.as_str(),
                theme.subtitle()
            );
            if let Some(score) = Self::fuzzy_score(q_trimmed, &blob) {
                let badge = if cur_theme == theme {
                    "当前".to_string()
                } else {
                    "预览".to_string()
                };
                items.push(PaletteItem {
                    category: PaletteCategory::Themes,
                    title: format!("主题 · {}", theme.display_name()),
                    subtitle: format!("{} (上下移动实时预览，Esc 还原)", theme.subtitle()),
                    badge,
                    icon: theme_icon(theme),
                    accent: theme.palette().accent_highlight,
                    search_blob: blob,
                    cmd: PaletteCommand::CommitTheme(theme),
                    score: score + 22,
                });
            }
        }

        // 3. 高频工作台快捷控制
        let quick_actions: Vec<(&str, &str, &str, &str, IconKind, Color32, PaletteCommand)> = vec![
            (
                "新建对话会话",
                "创建全新会话并聚焦对话工作台",
                "Ctrl+N",
                "新会话 新建对话 chat new session",
                IconKind::Sparkles,
                tp.semantic_ok,
                PaletteCommand::NewChat,
            ),
            (
                if ctx_data.inspector_open {
                    "收起右翼检查器 (Inspector)"
                } else {
                    "展开右翼检查器 (Inspector)"
                },
                "Artifact 审阅 / Code Diff / 画廊媒体 / SoulRig 宽舞台 / 引擎遥测",
                "Ctrl+\\",
                "右翼 inspector 抽屉 审阅 diff 媒体 遥测",
                IconKind::Layers,
                tp.accent_secondary,
                PaletteCommand::ToggleInspector,
            ),
            (
                if ctx_data.zen_mode {
                    "退出 Zen 静谧模式"
                } else {
                    "进入 Zen 静谧模式"
                },
                "隐藏顶栏与左右边栏，专注沉浸阅读与长文写作",
                "Zen",
                "zen 静谧 专注 全屏 阅读 写作 focus",
                IconKind::CeladonLeaf,
                tp.accent_highlight,
                PaletteCommand::ToggleZenMode,
            ),
            (
                if ctx_data.floating_open {
                    "收起透明悬浮桌宠"
                } else {
                    "唤出透明悬浮桌宠"
                },
                "独立无边框透明置顶窗口 · 与主工作台并存",
                "Ctrl+Shift+C",
                "悬浮桌宠 透明 置顶 companion floating pet 桌宠",
                IconKind::FloatingPet,
                tp.accent_highlight,
                PaletteCommand::ToggleFloatingCompanion,
            ),
            (
                if ctx_data.companion_mode {
                    "退出迷你伴随态"
                } else {
                    "进入迷你伴随态"
                },
                "切换主窗 380x540 置顶速聊窗口",
                "窗口",
                "伴随态 迷你 companion mini",
                IconKind::Layers,
                tp.accent_secondary,
                PaletteCommand::ToggleMiniCompanion,
            ),
            (
                "刷新当前页面",
                "清空瞬态异常并重新拉取当前页与 Core 实时状态 (F5 / Ctrl+R)",
                "F5",
                "刷新 页面 同步 遥测 sync refresh reload f5 telemetry",
                IconKind::RefreshSync,
                tp.accent_primary,
                PaletteCommand::SyncTelemetry,
            ),
            (
                "检查软件更新",
                "向本地 Core 检测最新发行版与更新亮点（非强制无痛更新）",
                "更新",
                "更新 检查更新 update release upgrade 版本",
                IconKind::Sparkles,
                tp.accent_highlight,
                PaletteCommand::CheckUpdate,
            ),
            (
                "重启 AgentSoul",
                "优雅释放单实例锁与托管 Core 后自动重新拉起桌面端",
                "系统",
                "重启 重新启动 restart reboot",
                IconKind::RefreshSync,
                tp.semantic_warn,
                PaletteCommand::RestartApp,
            ),
            (
                "打开主题中心 · 旗舰主题与五维混搭",
                "旗舰主题画廊 · 实时试穿 · 五维混搭 · WCAG 2.1 对比度检验",
                "主题",
                "主题中心 theme center 旗舰 混搭 试穿 外观 皮肤 skin",
                IconKind::Sparkles,
                tp.accent_primary,
                PaletteCommand::OpenThemeCenter,
            ),
            (
                "灵魂方舟",
                "打开加密导出、校验与离线恢复工作台",
                "设置",
                "灵魂方舟 ark 导出 备份",
                IconKind::ArkShield,
                tp.semantic_ok,
                PaletteCommand::OpenSoulArk,
            ),
        ];

        for (title, sub, badge, keys, icon, accent, cmd) in quick_actions {
            let blob = format!("{title} {sub} {keys}");
            if let Some(score) = Self::fuzzy_score(q_trimmed, &blob) {
                items.push(PaletteItem {
                    category: PaletteCategory::Commands,
                    title: title.to_string(),
                    subtitle: sub.to_string(),
                    badge: badge.to_string(),
                    icon,
                    accent,
                    search_blob: blob,
                    cmd,
                    score: score + 16,
                });
            }
        }

        // 4. 全部工作台页面（顶栏 7 大正交主域 Ctrl+1..7 + 子域直达，零死链自动路由）
        let pages: &[(WorkspaceTab, &str, &str)] = &[
            (
                WorkspaceTab::Chat,
                "对话工作台 · 真 SSE 流式与三栏工作台",
                "Ctrl+1 chat 对话",
            ),
            (
                WorkspaceTab::Stage,
                "灵境主域 · 灵境活体舞台 / 系统体征与 5 大宿主",
                "Ctrl+2 stage live2d 灵境 vital 体征",
            ),
            (
                WorkspaceTab::Echo,
                "记忆主域 · ECHO 检索 / 3D 星图 / 墨 / 认知与情绪 / 既视感 / 日记",
                "Ctrl+3 echo memory 记忆 cognitive hmm dejavu",
            ),
            (
                WorkspaceTab::Team,
                "团队主域 · Swarm 编队 + Committee 委员会统一指挥台",
                "Ctrl+4 team swarm committee 团队 委员会",
            ),
            (
                WorkspaceTab::Events,
                "AuraBot 主域 · AuraBot 4 步向导与工坊 / QQ 打通 / 唤醒台账 / 向你提问 / 事件出站",
                "Ctrl+5 aurabot qq events waker 事件 唤醒",
            ),
            (
                WorkspaceTab::PluginsHub,
                "插件主域 · 微内核插件工坊 / 双核自愈 & MCP Hub / 跨平台联邦星图",
                "Ctrl+6 plugins dualcore mcp federation 插件 双核 联邦",
            ),
            (
                WorkspaceTab::Settings,
                "全局设置 · LLM 供应商 / 主题中心 / 手机配对 / 灵魂方舟",
                "Ctrl+7 settings 设置 主题",
            ),
            (
                WorkspaceTab::Vital,
                "灵境子域 · 系统体征 / 5 大宿主监测 / 换气自愈 / 自主运行",
                "vital health huanqi 体征 换气 宿主",
            ),
            (
                WorkspaceTab::Cognitive,
                "记忆子域 · 认知哨兵 (DejaVu x HMM) 与主动意图情绪池",
                "cognitive dejavu hmm always-on-intent 认知 情绪池",
            ),
            (
                WorkspaceTab::DejaVu,
                "记忆子域 · 既视感 3.0 认识卡与新会话初始化",
                "dejavu cards continuity 既视感 认识卡",
            ),
            (
                WorkspaceTab::Committee,
                "团队子域 · 委员会 14 态状态机审议与任务 DAG 锁",
                "committee dag audit 委员会 审议",
            ),
        ];
        for (idx, &(tab, desc, keys)) in pages.iter().enumerate() {
            let blob = format!("工作台 页面 page tab {} {desc} {keys}", tab.label_zh());
            if let Some(score) = Self::fuzzy_score(q_trimmed, &blob) {
                let badge = if idx < 7 {
                    format!("Ctrl+{}", idx + 1)
                } else {
                    "子域".to_string()
                };
                items.push(PaletteItem {
                    category: PaletteCategory::Pages,
                    title: format!("前往 · {}", tab.label_zh()),
                    subtitle: desc.to_string(),
                    badge,
                    icon: tab.icon(),
                    accent: tab.accent(),
                    search_blob: blob,
                    cmd: PaletteCommand::JumpTab(tab),
                    score: score + 14,
                });
            }
        }

        // 5. 历史会话快速切换
        for sess in ctx_data.sessions.iter().take(24) {
            let title = sess
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&sess.id);
            let blob = format!("会话 session {title} {}", sess.id);
            if let Some(score) = Self::fuzzy_score(q_trimmed, &blob) {
                let is_cur = ctx_data.active_session_id == Some(sess.id.as_str());
                let frames_txt = sess
                    .frames
                    .map(|n| format!("{n} 帧"))
                    .unwrap_or_else(|| "会话".to_string());
                items.push(PaletteItem {
                    category: PaletteCategory::Sessions,
                    title: title.to_string(),
                    subtitle: format!(
                        "{} · {}",
                        sess.id.chars().take(12).collect::<String>(),
                        frames_txt
                    ),
                    badge: if is_cur {
                        "当前".to_string()
                    } else {
                        "切换".to_string()
                    },
                    icon: IconKind::Sparkles,
                    accent: if is_cur {
                        tp.semantic_ok
                    } else {
                        tp.accent_secondary
                    },
                    search_blob: blob,
                    cmd: PaletteCommand::SelectSession(sess.id.clone()),
                    score: score + if is_cur { 12 } else { 8 },
                });
            }
        }

        // 6. 已有 ECHO 检索命中直达条目
        for hit in ctx_data.echo_hits.iter().take(6) {
            let ptr = hit.ptr.as_deref().unwrap_or("").trim();
            if ptr.is_empty() {
                continue;
            }
            let snip: String = hit
                .snippet
                .as_deref()
                .unwrap_or("")
                .replace('\n', " ")
                .chars()
                .take(56)
                .collect();
            let blob = format!("echo 检索 原文 {ptr} {snip}");
            if let Some(score) = Self::fuzzy_score(q_trimmed, &blob) {
                items.push(PaletteItem {
                    category: PaletteCategory::Echo,
                    title: ptr.to_string(),
                    subtitle: snip,
                    badge: hit.role.clone().unwrap_or_else(|| "ECHO".to_string()),
                    icon: IconKind::SearchEcho,
                    accent: tp.accent_secondary,
                    search_blob: blob,
                    cmd: PaletteCommand::OpenEchoPtr(ptr.to_string()),
                    score: score + 10,
                });
            }
        }

        // 7. 全部 10 个内置 3D 动作编舞
        for spec in BUILTIN_MOTION_SPECS {
            let blob = format!(
                "动作 编舞 3d motion soulrig {} {} {}",
                spec.id, spec.full_zh, spec.short_zh
            );
            if let Some(score) = Self::fuzzy_score(q_trimmed, &blob) {
                items.push(PaletteItem {
                    category: PaletteCategory::Motions,
                    title: format!("3D 动作 · {}", spec.full_zh),
                    subtitle: format!("播放 SoulRig 编舞 ({})", spec.id),
                    badge: spec.short_zh.to_string(),
                    icon: IconKind::Butterfly,
                    accent: tp.accent_primary,
                    search_blob: blob,
                    cmd: PaletteCommand::PlayMotion(spec.id),
                    score: score + 4,
                });
            }
        }

        // 按分类筛选并排序
        if self.category != PaletteCategory::All {
            items.retain(|it| it.category == self.category);
        }
        items.sort_by(|a, b| b.score.cmp(&a.score));
        items
    }
}

/// 指令板单帧输出：可能包含需要持久化的正式命令、或需要刷新 Visuals 的实时预览主题。
#[derive(Debug, Default)]
pub struct PaletteFrameOutput {
    pub executed: Option<PaletteCommand>,
    pub preview_theme_changed: Option<ThemeId>,
}

/// 渲染居中 `620px` Liquid Glass 指令板浮窗。
pub fn render_command_palette(
    ctx: &egui::Context,
    state: &mut CommandPaletteState,
    data: &PaletteContext<'_>,
) -> PaletteFrameOutput {
    let mut out = PaletteFrameOutput::default();
    let pop_t = crate::ui_motion::animate_bool(
        ctx,
        Id::new("cmd_palette_modal_pop"),
        state.open,
        if state.open { 0.16 } else { 0.11 },
    );
    if !state.open && pop_t <= 0.01 {
        return out;
    }
    let (modal_opacity, modal_scale, modal_dy) = crate::ui_kit::modal_pop_anim_values(pop_t);

    // Esc 关闭并无痕还原预览主题
    if state.open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        out.preview_theme_changed = state.cancel_and_restore_theme();
        return out;
    }

    // Tab 切换分类筛选
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
        state.category = state.category.next();
        state.selected_idx = 0;
    }

    let items = state.build_items(data);
    let item_count = items.len();
    if item_count == 0 {
        state.selected_idx = 0;
    } else {
        state.selected_idx = state.selected_idx.min(item_count - 1);
    }

    let arrow_down = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
    let arrow_up = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp));
    let enter_exec = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));

    if item_count > 0 {
        if arrow_down {
            state.selected_idx = (state.selected_idx + 1) % item_count;
        } else if arrow_up {
            state.selected_idx = (state.selected_idx + item_count - 1) % item_count;
        }
    }

    // 实时无闪主题预览：只要焦点落在主题条目上就即时预览，移开就回到原主题
    if let Some(changed) = state.sync_theme_preview(items.get(state.selected_idx)) {
        out.preview_theme_changed = Some(changed);
    }

    let tp = active_palette();
    let screen = ctx.screen_rect();
    let base_w = (screen.width() - 40.0).clamp(360.0, 620.0);
    let modal_w = (base_w * modal_scale).max(320.0);
    let modal_x = screen.center().x - modal_w * 0.5;
    let modal_y = (screen.top() + 72.0)
        .min(screen.center().y - 160.0)
        .max(24.0)
        + modal_dy;

    // L2 Cinema Rack Focus 渐进景深暗角背景（点击背景关闭并无痕还原主题）
    let mut clicked_backdrop = false;
    egui::Area::new(Id::new("cmd_palette_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), rect, &tp, modal_opacity);
            if resp.clicked() && state.open {
                clicked_backdrop = true;
            }
        });

    let mut chosen_cmd: Option<PaletteCommand> = None;
    let mut hovered_theme: Option<ThemeId> = None;
    let mouse_pos = ctx.input(|i| i.pointer.hover_pos());

    egui::Area::new(Id::new("cmd_palette_modal"))
        .order(Order::Tooltip)
        .fixed_pos(pos2(modal_x, modal_y))
        .show(ctx, |ui| {
            ui.multiply_opacity(modal_opacity);
            ui.set_width(modal_w);
            let bg_slot = ui.painter().add(egui::Shape::Noop);
            let inner = Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_width(modal_w - 28.0);
                // 顶行：图标 + 搜索输入 + 键帽提示
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (ir, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ir.center(),
                        16.0,
                        IconKind::SearchEcho,
                        tp.accent_primary,
                        data.elapsed,
                    );
                    let input_w = (ui.available_width() - 96.0).max(160.0);
                    let te_resp = ui.add_sized(
                        vec2(input_w, (30.0 * crate::theme::font_scale()).ceil()),
                        TextEdit::singleline(&mut state.query)
                            .hint_text("输入关键词、/命令、会话名或主题名...")
                            .font(FontId::proportional(crate::theme::scaled_px(
                                type_scale::BODY,
                            )))
                            .frame(false),
                    );
                    if state.focus_pending {
                        te_resp.request_focus();
                        state.focus_pending = false;
                    }
                    if te_resp.changed() {
                        state.selected_idx = 0;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        kbd_chip(ui, &tp, "Esc");
                        kbd_chip(ui, &tp, "Ctrl+K");
                    });
                });

                ui.add_space(6.0);
                let sep_y = ui.cursor().top();
                paint_fading_hairline(
                    ui.painter(),
                    ui.max_rect().left() + 2.0,
                    ui.max_rect().right() - 2.0,
                    sep_y,
                    1.0,
                    palette::with_alpha(tp.hairline, 195),
                );
                ui.add_space(8.0);

                // 分类筛选胶囊栏
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                    for cat in PaletteCategory::ALL {
                        let active = state.category == cat;
                        if interactive_chip(ui, &tp, cat.label_zh(), active, tp.accent_primary)
                            .clicked()
                        {
                            state.category = cat;
                            state.selected_idx = 0;
                        }
                    }
                    if state.previewing_theme.is_some() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            semantic_badge(
                                ui,
                                &tp,
                                "旗舰主题实时预览中 · Enter 确认 / Esc 还原",
                                tp.accent_highlight,
                            );
                        });
                    }
                });

                ui.add_space(8.0);

                // 候选项滚动列表
                ScrollArea::vertical()
                    .id_salt("cmd_palette_list_scroll")
                    .max_height((screen.height() * 0.48).clamp(220.0, 380.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.add_space(16.0);
                            ui.label(
                                RichText::new("未匹配到对应指令，按 Enter 可直接检索 ECHO")
                                    .size(type_scale::CAPTION)
                                    .color(tp.text_muted),
                            );
                            ui.add_space(16.0);
                            return;
                        }

                        let s = crate::theme::font_scale();
                        let row_h = (46.0 * s).clamp(42.0, 62.0);
                        for (idx, item) in items.iter().enumerate() {
                            let is_sel = idx == state.selected_idx;
                            let row_w = ui.available_width();
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                if let PaletteCommand::CommitTheme(t) = item.cmd {
                                    hovered_theme = Some(t);
                                }
                            }
                            let cr = CornerRadius::same(tp.chip_radius());
                            if is_sel {
                                let bg = palette::mix_color(
                                    tp.surface_2,
                                    item.accent,
                                    if tp.is_light { 0.10 } else { 0.16 },
                                    if tp.is_light { 244 } else { 236 },
                                );
                                ui.painter().rect_filled(rect, cr, bg);
                                ui.painter().rect_stroke(
                                    rect,
                                    cr,
                                    Stroke::new(1.0_f32, palette::with_alpha(item.accent, 175)),
                                    StrokeKind::Inside,
                                );
                                // 左侧 3px 主题色强调竖条
                                let bar = Rect::from_min_size(
                                    pos2(rect.left() + 3.0, rect.top() + 9.0),
                                    vec2(3.0, row_h - 18.0),
                                );
                                ui.painter()
                                    .rect_filled(bar, CornerRadius::same(2), item.accent);
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    cr,
                                    palette::with_alpha(tp.surface_2, 165),
                                );
                            }

                            // 图标（优先展示 16 枚精灵图集高清徽章，无头环境回退纯矢量）
                            let ic_c = pos2(rect.left() + 24.0, rect.center().y);
                            let ic_rect = Rect::from_center_size(ic_c, vec2(18.0, 18.0));
                            let badge_id = match &item.cmd {
                                PaletteCommand::CommitTheme(t) => Some(t.badge_id()),
                                _ => item.icon.canonical_badge_id(),
                            };
                            let drew_badge = badge_id.is_some_and(|bid| {
                                crate::ui_assets::paint_context_atlas_badge(
                                    ui.ctx(),
                                    ui.painter(),
                                    ic_rect,
                                    bid,
                                    4.0,
                                    Color32::WHITE,
                                )
                            });
                            if !drew_badge {
                                paint_icon(
                                    ui.painter(),
                                    ic_c,
                                    15.0,
                                    item.icon,
                                    if is_sel {
                                        item.accent
                                    } else {
                                        tp.text_secondary
                                    },
                                    data.elapsed,
                                );
                            }

                            // 标题与副标题
                            let text_left = rect.left() + 42.0;
                            let badge_est =
                                (item.badge.chars().count() as f32 * 8.5 + 24.0).clamp(48.0, 118.0);
                            let text_max_w = (rect.right() - text_left - badge_est).max(80.0);

                            let title_galley = ui.painter().layout(
                                item.title.clone(),
                                FontId::proportional(crate::theme::scaled_px(
                                    type_scale::BODY - 0.5,
                                )),
                                tp.text_primary,
                                text_max_w,
                            );
                            ui.painter().galley(
                                pos2(text_left, rect.top() + (row_h * 0.14).max(5.0)),
                                title_galley,
                                tp.text_primary,
                            );

                            let sub_clip: String = item.subtitle.chars().take(58).collect();
                            let sub_galley = ui.painter().layout_no_wrap(
                                sub_clip,
                                FontId::proportional(crate::theme::scaled_px(type_scale::MICRO)),
                                tp.text_muted,
                            );
                            ui.painter().galley(
                                pos2(text_left, rect.top() + row_h * 0.54),
                                sub_galley,
                                tp.text_muted,
                            );

                            // 右侧标签
                            let b_galley = ui.painter().layout_no_wrap(
                                item.badge.clone(),
                                FontId::monospace(crate::theme::scaled_px(type_scale::MICRO)),
                                if is_sel {
                                    item.accent
                                } else {
                                    tp.text_secondary
                                },
                            );
                            let bw = (b_galley.size().x + 14.0).max(36.0);
                            let b_rect = Rect::from_min_size(
                                pos2(rect.right() - bw - 10.0, rect.center().y - 10.0),
                                vec2(bw, 20.0),
                            );
                            ui.painter().rect_filled(
                                b_rect,
                                CornerRadius::same(6),
                                palette::mix_color(
                                    tp.surface_3,
                                    item.accent,
                                    if is_sel { 0.16 } else { 0.04 },
                                    215,
                                ),
                            );
                            ui.painter().galley(
                                pos2(
                                    b_rect.center().x - b_galley.size().x * 0.5,
                                    b_rect.center().y - b_galley.size().y * 0.5,
                                ),
                                b_galley,
                                if is_sel {
                                    item.accent
                                } else {
                                    tp.text_secondary
                                },
                            );

                            if resp.clicked() {
                                chosen_cmd = Some(item.cmd.clone());
                            }
                            ui.add_space(2.0);
                        }
                    });

                ui.add_space(6.0);
                let foot_y = ui.cursor().top();
                paint_fading_hairline(
                    ui.painter(),
                    ui.max_rect().left() + 2.0,
                    ui.max_rect().right() - 2.0,
                    foot_y,
                    1.0,
                    palette::with_alpha(tp.hairline, 165),
                );
                ui.add_space(6.0);

                // 底栏快捷键引导
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    kbd_chip(ui, &tp, "Up/Down");
                    ui.label(mono_meta("选择", type_scale::MICRO, tp.text_muted));
                    kbd_chip(ui, &tp, "Enter");
                    ui.label(mono_meta("执行", type_scale::MICRO, tp.text_muted));
                    kbd_chip(ui, &tp, "Tab");
                    ui.label(mono_meta("切分类", type_scale::MICRO, tp.text_muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(bold_text(
                            format!("灵犀指令板 · {} 项", items.len()),
                            type_scale::MICRO,
                            tp.text_secondary,
                        ));
                    });
                });
            });

            // 使用 soul_gfx 万能 SDF 表面（叠加 L2 Rack Focus 景深折射）承托指令板主面板
            let panel_rect = inner.response.rect;
            ui.painter().set(bg_slot, egui::Shape::Noop);
            let under_painter = ui.ctx().layer_painter(egui::LayerId::new(
                Order::Foreground,
                Id::new("cmd_palette_glass_bg"),
            ));
            let hover_pos = mouse_pos.filter(|&m| panel_rect.expand(56.0).contains(m));
            let mut modal_style = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                None,
                Some(tp.accent_primary),
                None,
                true,
                hover_pos,
            );
            modal_style.blur_layer = BlurSourceLayer::L2ModalRackFocus;
            modal_style.refraction_strength = modal_style.refraction_strength.max(0.28);
            soul_gfx::paint_sdf_surface(&under_painter, panel_rect, &modal_style);
        });

    // 悬停在主题行上时也提供顺滑预览
    if let Some(ht) = hovered_theme {
        if active_theme() != ht {
            set_active_theme(ht);
            state.previewing_theme = Some(ht);
            out.preview_theme_changed = Some(ht);
        }
    }

    if enter_exec && chosen_cmd.is_none() {
        if let Some(sel) = items.get(state.selected_idx) {
            chosen_cmd = Some(sel.cmd.clone());
        } else if !state.query.trim().is_empty() {
            chosen_cmd = Some(PaletteCommand::SearchEcho(state.query.trim().to_string()));
        }
    }

    if let Some(cmd) = chosen_cmd {
        // 如果执行的不是主题提交命令，且之前正在预览主题，先恢复原主题再执行
        if !matches!(cmd, PaletteCommand::CommitTheme(_)) {
            if let Some(restored) = state.cancel_and_restore_theme() {
                out.preview_theme_changed = Some(restored);
            }
        } else {
            state.close_committed();
        }
        out.executed = Some(cmd);
    } else if clicked_backdrop {
        if let Some(restored) = state.cancel_and_restore_theme() {
            out.preview_theme_changed = Some(restored);
        }
    }

    out
}

fn theme_icon(theme: ThemeId) -> IconKind {
    match theme {
        ThemeId::AbyssalBiolume => IconKind::Whale,
        ThemeId::ObsidianPrism => IconKind::Layers,
        ThemeId::SpatialAstralStudy => IconKind::MoonGlass,
        ThemeId::NeoCeladonEditorial => IconKind::CeladonLeaf,
        ThemeId::SunlitConservatory => IconKind::VitalPulse,
        ThemeId::AstrolabeLattice => IconKind::Galaxy,
        ThemeId::GoldenDuskStudy => IconKind::VoiceWave,
        ThemeId::GeminiStarcat => IconKind::Sparkles,
        ThemeId::P3rReload => IconKind::Layers,
        ThemeId::HorizonPorcelain => IconKind::MoonGlass,
        ThemeId::HorizonVoid => IconKind::Galaxy,
        ThemeId::TideLetterR2 => IconKind::CeladonLeaf,
        ThemeId::EndfieldIndustrial => IconKind::Layers,
        ThemeId::IonTide => IconKind::MoonGlass,
        ThemeId::WeaveLinenDay => IconKind::CeladonLeaf,
        ThemeId::WeaveIndigoNight => IconKind::MoonGlass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;

    #[test]
    fn test_command_palette_fuzzy_filter_and_theme_preview_rollback() {
        let prev_theme = active_theme();
        set_active_theme(ThemeId::AstralLiquidGlass);

        let sessions = vec![
            SessionMeta {
                id: "sess-alpha".to_string(),
                title: Some("架构重构方案讨论".to_string()),
                cwd: None,
                persona: None,
                created_at: None,
                mtime: None,
                bytes: None,
                frames: Some(42),
                ..Default::default()
            },
            SessionMeta {
                id: "sess-beta".to_string(),
                title: Some("性能排查日志".to_string()),
                cwd: None,
                persona: None,
                created_at: None,
                mtime: None,
                bytes: None,
                frames: Some(15),
                ..Default::default()
            },
        ];
        let data = PaletteContext {
            sessions: &sessions,
            active_session_id: Some("sess-alpha"),
            echo_hits: &[],
            floating_open: false,
            companion_mode: false,
            inspector_open: true,
            zen_mode: false,
            elapsed: 1.0,
        };

        let mut st = CommandPaletteState::default();
        st.open_launcher();
        assert_eq!(st.original_theme, Some(ThemeId::AstralLiquidGlass));

        // 1. 模糊匹配 Slash 命令
        st.query = "/cmp".to_string();
        let slash_items = st.build_items(&data);
        assert!(
            slash_items
                .iter()
                .any(|it| matches!(&it.cmd, PaletteCommand::RunSlash(s) if s == "/compact")),
            "subsequence /cmp should match /compact"
        );

        // 2. 模糊匹配会话标题
        st.query = "架构重构".to_string();
        let sess_items = st.build_items(&data);
        assert!(sess_items
            .iter()
            .any(|it| matches!(&it.cmd, PaletteCommand::SelectSession(id) if id == "sess-alpha")));

        // 3. 旗舰主题实时无闪预览与 Esc 回退
        st.query.clear();
        st.category = PaletteCategory::Themes;
        let theme_items = st.build_items(&data);
        assert_eq!(theme_items.len(), ThemeId::COUNT);
        let celadon_item = theme_items
            .iter()
            .find(|it| {
                matches!(
                    it.cmd,
                    PaletteCommand::CommitTheme(ThemeId::NeoCeladonEditorial)
                )
            })
            .expect("should find NeoCeladonEditorial");
        let changed = st.sync_theme_preview(Some(celadon_item));
        assert_eq!(changed, Some(ThemeId::NeoCeladonEditorial));
        assert_eq!(active_theme(), ThemeId::NeoCeladonEditorial);
        assert_eq!(st.previewing_theme, Some(ThemeId::NeoCeladonEditorial));

        // 按 Esc 取消必须回退到原始主题 AstralLiquidGlass
        let restored = st.cancel_and_restore_theme();
        assert_eq!(restored, Some(ThemeId::AstralLiquidGlass));
        assert_eq!(active_theme(), ThemeId::AstralLiquidGlass);
        assert!(!st.open);
        assert!(st.previewing_theme.is_none());

        // 4. Headless egui 渲染验证（0 panic 且产出有效图元）
        st.open_launcher();
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, ThemeId::AstralLiquidGlass);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            let _ = render_command_palette(ctx, &mut st, &data);
        });
        assert!(!out.shapes.is_empty());

        for label in COMMAND_PALETTE_UI_LABELS {
            assert!(
                !label.contains("八曜"),
                "legacy command palette label remained: {label}"
            );
        }
        st.query.clear();
        st.category = PaletteCategory::All;
        for item in st.build_items(&data) {
            assert!(
                !item.title.contains("八曜") && !item.subtitle.contains("八曜"),
                "legacy palette item remained: {} / {}",
                item.title,
                item.subtitle
            );
        }

        set_active_theme(prev_theme);
    }
}
