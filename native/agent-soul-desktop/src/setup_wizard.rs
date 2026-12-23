//! AgentSoul Rust 原生桌面端本体「5 步丝滑新手引导向导」(`setup_wizard.rs`)。
//!
//! 面向零基础小白的 5 步卡片式居中浮层向导：
//! 1. 选一套顺眼的主题（6 套旗舰精选主题卡片，点击立刻实时换肤预览）
//! 2. 接通你的 AI 大模型（主流供应商预填 + 隐藏 Key 输入 + 保存并一键探测可用模型快速点选）
//! 3. 扫描本机 AI 宿主 & 一键建立 ECHO 记忆索引（彻底闭环 ①b 建索引，实时展示进度与已入库会话）
//! 4. 常用能力速配 & AuraBot 4 步 QQ 机器人向导一键直达
//! 5. 准备就绪，自检清单 + 3 条一键体验首句对话模板
//!
//! 设计红线：
//! - 严禁任何 Unicode Emoji / 箭号 / 特殊几何符号（100% 通过 `check_text_no_tofu_symbols`）；
//! - 全部字号 `>= 11.0px`（通过 `tools/ui-design-gate.mjs` 视觉门禁）；
//! - 零打扰防重复弹窗：已配好 API Key（或本地免 Key）的老用户绝不自动弹窗，仅全新未配 Key 且 Core 在线时首次温和弹出。

use crate::api::{
    ApiEvent, ApiExtEvent, RerankerDownloadProgress, RerankerStatusResponse, RerankerTierInfo,
};
use crate::models::{
    EchoEmbedderStatusResponse, HarnessesResponse, HostLinkState, IndexSyncStatusResponse,
    SetupStatusResponse,
};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, palette, scaled_px, type_scale, ThemeId, ThemePalette};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, modal_pop_anim_capped, mono_meta,
    paint_icon, semantic_badge, serif_heading, status_beacon, toggle_pill_switch, IconKind,
};
use crate::ui_motion;
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout, Margin,
    Order, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui,
};
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

/// 供零豆腐块自检审计的全部静态中文文案清单（严禁高危 Unicode / Emoji / 箭号）。
#[allow(dead_code)]
pub(crate) const SETUP_WIZARD_UI_LABELS: &[&str] = &[
    "AgentSoul 新手引导",
    "5 步完成主题、模型、记忆索引与首句对话，老手可随时跳过",
    "稍后再说",
    "以后不再自动弹出",
    "1. 选一套皮肤",
    "2. 接通大模型",
    "3. 扫描与建索引",
    "4. 常用与 QQ",
    "5. 开启对话",
    "上一步",
    "下一步",
    "完成引导",
    "挑一套你看着最顺眼的界面风格",
    "点选卡片即可预览。之后随时可以在「主题中心」更换壁纸与配色。",
    "当前使用",
    "点击预览",
    "接通你的 AI 大模型",
    "选一家常用供应商会自动填好接口地址和推荐模型；填完 API Key 点测试即可自动拉取可用模型。",
    "当前模型已就绪",
    "尚未配置可用模型",
    "接口协议",
    "接口地址 (Base URL)",
    "默认模型",
    "API Key（安全落盘，绝不回显）",
    "显示",
    "隐藏",
    "本地免 Key 模式：直接连接本机 Ollama 服务，无需填写 API Key。",
    "保存并一键测试连通",
    "保存并测试中...",
    "已探测到的可用模型（点一下即可选用）",
    "扫描本机 AI 宿主并建立记忆索引",
    "把散落在本机各 AI 工具里的对话汇集成统一 ECHO 记忆库，以后一句话就能秒级找回历史上下文。",
    "重新扫描",
    "已探测本机 AI 宿主",
    "一键建立 / 同步 ECHO 记忆索引",
    "立即同步并建立记忆索引",
    "正在同步建立记忆索引...",
    "先跳过，稍后再建",
    "常用能力速配与 AuraBot QQ 联动",
    "默认以安静不打扰为原则，下面两项常用设置先让你心里有数。",
    "桌面提示音与语音播报",
    "自主思考 (Autonomy) 防打扰策略",
    "开启自主思考（默认关闭）",
    "需要接入 QQ 机器人？",
    "打开 AuraBot 4 步 QQ 向导",
    "一切准备就绪，开始你的第一句对话",
    "快速核对一下当前状态，也可以直接点下面任意体验句立刻聊起来。",
    "配置自检清单",
    "视觉主题",
    "AI 大模型",
    "记忆索引",
    "选一句直接开始体验",
    "完成引导，直接进入对话",
    "记忆精排增强 · 按你的硬件智能推荐",
    "重新检测硬件",
    "正在检测硬件...",
    "检测暂不可用",
    "按需可选 · 安装包 0 体积",
    "正在非阻塞检测 CPU / 内存 / 独立显卡配置...",
    "本机精排模型为按需安装（安装包零额外体积），支持 GPU 加速并在显存忙时自动无缝回落 CPU。",
    "为你推荐",
    "已安装",
    "国内镜像加速 (hf-mirror)",
    "一键按需安装",
    "取消下载",
    "卸载已装模型",
    "当前选择仅用 P0 混合检索（免下载）",
    "下载会在后台安全落盘到本地模型目录；你随时可以取消，也可以直接点下一步跳过，不会阻塞使用。",
    "记忆精排",
    "纯白极简低功耗模式",
    "检测到当前为核显/轻量配置，已推荐开启【纯白极简低功耗模式】（预计节省 > 800 MB 显存与 60% 内存）",
    "一键采纳极简模式",
    "关闭极简模式（切回华丽主题）",
    "已开启极简低功耗模式",
    "随时可在顶栏、底栏或主题中心一键切回华丽活体主题，绝不锁死选择。",
    "可选高配旗舰底座：Qwen3-Embedding-0.6B (1024d) — 支持双库共存零覆盖",
    "硬件推荐旗舰",
    "一键下载 Qwen3-0.6B (~596 MB)",
    "旗舰底座已安装就绪",
    "不影响当前向导完成，安装后可在 ECHO 神经观测台随时热切换与增量建窗。",
    "自适应语义向量 · ECHO-Qwen3-Elastic",
    "已按本机硬件自动匹配最优档位",
    "一键确认自适应向量配置",
    "向量配置已确认生效",
    "输出维度 (Matryoshka)",
    "本地免 Key QEngine 智芯",
];

/// 5 步向导步骤枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SetupWizardStep {
    #[default]
    Theme = 0,
    Model = 1,
    HostsIndex = 2,
    QuickPrefs = 3,
    ReadyChat = 4,
}

impl SetupWizardStep {
    pub const ALL: [Self; 5] = [
        Self::Theme,
        Self::Model,
        Self::HostsIndex,
        Self::QuickPrefs,
        Self::ReadyChat,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Theme,
            1 => Self::Model,
            2 => Self::HostsIndex,
            3 => Self::QuickPrefs,
            _ => Self::ReadyChat,
        }
    }

    pub fn short_title(self) -> &'static str {
        match self {
            Self::Theme => "1. 选一套皮肤",
            Self::Model => "2. 接通大模型",
            Self::HostsIndex => "3. 扫描与建索引",
            Self::QuickPrefs => "4. 常用与 QQ",
            Self::ReadyChat => "5. 开启对话",
        }
    }

    pub fn next(self) -> Self {
        Self::from_index((self.index() + 1).min(4))
    }

    pub fn prev(self) -> Self {
        Self::from_index(self.index().saturating_sub(1))
    }
}

/// 第 1 步精选的 6 套旗舰主题元数据。
#[derive(Debug, Clone, Copy)]
pub struct FeaturedThemeCard {
    pub id: ThemeId,
    pub title: &'static str,
    pub badge: &'static str,
    pub desc: &'static str,
}

pub const FEATURED_THEMES: [FeaturedThemeCard; 6] = [
    FeaturedThemeCard {
        id: ThemeId::IonTide,
        title: "ION · 月蝶星潮",
        badge: "默认主题",
        desc: "夜海上的月蝶、冰青色的焦点与六音星轨。",
    },
    FeaturedThemeCard {
        id: ThemeId::TideLetterR2,
        title: "潮汐来信",
        badge: "海岸邮局",
        desc: "克莱因蓝与信纸纹理。适合慢读长信和整理笔记。",
    },
    FeaturedThemeCard {
        id: ThemeId::AbyssalBiolume,
        title: "深海鲸歌",
        badge: "荧光青 · 暗色",
        desc: "深海蓝阶梯配生物荧光青与暖金点缀，长时间使用柔和护眼。",
    },
    FeaturedThemeCard {
        id: ThemeId::NeoCeladonEditorial,
        title: "青瓷白昼",
        badge: "白昼宣纸 · 浅色",
        desc: "温润宋韵宣纸底色配汝窑青瓷与细墨线，适合白天办公阅读。",
    },
    FeaturedThemeCard {
        id: ThemeId::P3rReload,
        title: "P3R 电青",
        badge: "高对比 · 战术风",
        desc: "深钴午夜配冰电青与绯红印记，锐利醒目、充满动感张力。",
    },
    FeaturedThemeCard {
        id: ThemeId::HorizonVoid,
        title: "黑洞视界",
        badge: "液态玻璃 · 暗色",
        desc: "深空事件视界磨砂玻璃配极光星环青紫高光，沉静极客质感。",
    },
];

/// 第 2 步主流大模型供应商一键预设。
#[derive(Debug, Clone, Copy)]
pub struct WizardProviderPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub protocol: &'static str,
    pub base_url: &'static str,
    pub default_model: &'static str,
    pub keyless: bool,
    pub hint: &'static str,
}

pub const WIZARD_PROVIDER_PRESETS: [WizardProviderPreset; 7] = [
    WizardProviderPreset {
        id: "deepseek",
        label: "DeepSeek 官方",
        protocol: "openai",
        base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        keyless: false,
        hint: "性价比高、中文理解极佳，直接填 DeepSeek 开放平台 API Key 即可。",
    },
    WizardProviderPreset {
        id: "openai",
        label: "OpenAI 官方",
        protocol: "openai",
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-4o-mini",
        keyless: false,
        hint: "支持 GPT-4o / o3 等全系模型，使用 OpenAI 官方密钥。",
    },
    WizardProviderPreset {
        id: "anthropic",
        label: "Anthropic Claude",
        protocol: "anthropic",
        base_url: "https://api.anthropic.com",
        default_model: "claude-sonnet-4-5",
        keyless: false,
        hint: "自动使用 Anthropic 原生协议，适合长文本推理与编程。",
    },
    WizardProviderPreset {
        id: "gemini",
        label: "Google Gemini",
        protocol: "gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta",
        default_model: "gemini-2.5-flash",
        keyless: false,
        hint: "自动使用 Gemini 协议与 Header 鉴权，支持超长上下文。",
    },
    WizardProviderPreset {
        id: "ollama",
        label: "本地免 Key Ollama",
        protocol: "openai",
        base_url: "http://127.0.0.1:11434/v1",
        default_model: "qwen2.5:7b",
        keyless: true,
        hint: "纯本机离线运行，完全无需 API Key；请先确保本机 Ollama 已启动。",
    },
    WizardProviderPreset {
        id: "qengine-zhixin",
        label: "本地免 Key QEngine 智芯",
        protocol: "openai",
        base_url: "http://127.0.0.1:8000/v1",
        default_model: "qengine-zhixin",
        keyless: true,
        hint: "直连本机 QEngine 智芯本地推理引擎，零密钥纯本地运行。",
    },
    WizardProviderPreset {
        id: "custom",
        label: "自定义中转站",
        protocol: "openai",
        base_url: "",
        default_model: "",
        keyless: false,
        hint: "兼容各类中转站、OpenRouter、硅基流动或自建网关，可自由选择协议。",
    },
];

/// 第 5 步一键体验首句对话模板。
#[derive(Debug, Clone, Copy)]
pub struct StarterPromptTemplate {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub prompt: &'static str,
    pub icon: IconKind,
}

pub const STARTER_PROMPTS: [StarterPromptTemplate; 3] = [
    StarterPromptTemplate {
        title: "体检当前状态与记忆库",
        subtitle: "快速核查本机服务、已连接宿主和 ECHO 索引健康度",
        prompt: "帮我体检一下当前 AgentSoul 状态与记忆库",
        icon: IconKind::VitalPulse,
    },
    StarterPromptTemplate {
        title: "介绍一下你能帮我做什么",
        subtitle: "用大白话快速了解 AgentSoul 的日常工作流和记忆能力",
        prompt: "介绍一下你能帮我做什么",
        icon: IconKind::Sparkles,
    },
    StarterPromptTemplate {
        title: "帮我规划今天的工作任务",
        subtitle: "立刻开启第一轮协作对话，梳理今天的优先事项",
        prompt: "帮我规划今天的工作任务",
        icon: IconKind::InkLedger,
    },
];

/// 向导 UI 回传给主程序 (`main.rs`) 的高层动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupWizardAction {
    /// 第 1 步实时换肤预览并持久化。
    ApplyTheme(ThemeId),
    /// 第 1 步 / 第 3 步一键采纳或关闭「纯白极简低功耗模式」。
    ToggleLowPowerLiteMode(bool),
    /// 第 2 步保存配置并一键探测可用模型。
    SaveAndProbeModel {
        provider: String,
        protocol: String,
        base_url: String,
        model: String,
        api_key: String,
        keyless: bool,
    },
    /// 第 2 步点选已探测出的模型并即时保存。
    SelectProbedModel {
        provider: String,
        protocol: String,
        base_url: String,
        model: String,
        keyless: bool,
    },
    /// 第 3 步重新扫描宿主与索引状态。
    RefreshHostsAndIndex,
    /// 第 3 步触发真实后端同步与建记忆索引 (`POST /api/index/sync`)。
    TriggerIndexSync,
    /// 第 3 步拉取/强制重测本机硬件与精排三档推荐状态 (`GET /api/echo/reranker/status`)。
    RefreshRerankerStatus { force_refresh: bool },
    /// 第 3 步按需下载并安装指定精排模型 (`POST /api/echo/reranker/install`)。
    InstallReranker { tier: String, use_mirror: bool },
    /// 第 3 步取消正在进行的精排模型下载 (`POST /api/echo/reranker/cancel`)。
    CancelRerankerDownload,
    /// 第 3 步卸载指定档位已安装精排模型 (`POST /api/echo/reranker/uninstall`)。
    UninstallReranker { tier: String },
    /// 第 3 步一键按需下载高配旗舰向量底座 (`POST /api/echo/embedder/install`, tier = `qwen3-0.6b`)。
    InstallFlagshipEmbedder { use_mirror: bool },
    /// 第 3 步一键确认硬件自适应 ECHO-Qwen3-Elastic 向量档位与 Matryoshka 维度 (`POST /api/echo/embedder/activate`)。
    ConfigureElasticEmbedder { subtier: String, dimension: u32 },
    /// 第 4 步切换自主思考开关并热保存配置。
    ToggleAutonomy(bool),
    /// 第 4 步一键直达 AuraBot 4 步 QQ 向导。
    JumpToAurabotWizard,
    /// 第 5 步完成引导并直接进入对话页。
    FinishOnly,
    /// 第 5 步完成引导、切到对话页并填入/发起首句体验对话。
    FinishAndSendPrompt(String),
    /// 点击右上角「稍后再说」或 Esc 关闭弹窗。
    DismissLater { remember_dont_auto_open: bool },
}

/// 零打扰自动弹窗判定纯函数（便于严格单测防回归）：
/// 仅当「本次运行尚未自动弹出」「Core 已在线」「本地偏好与服务端均未标记完成」「且尚未配置任何可用模型 API Key（本地免 Key 除外）」时才返回 `true`。
pub fn should_auto_open_setup_wizard(
    pref_completed: Option<bool>,
    core_online: bool,
    setup_status: &SetupStatusResponse,
    already_prompted_this_run: bool,
) -> bool {
    if already_prompted_this_run || !core_online {
        return false;
    }
    if pref_completed == Some(true) || setup_status.completed {
        return false;
    }
    let has_usable_model = setup_status
        .llm
        .as_ref()
        .is_some_and(|l| l.has_key || l.keyless || l.configured);
    !has_usable_model
}

/// 构造 `POST /api/config` 的 LLM 热更新补丁（绝不把空 Key 或非法协议塞进补丁）。
pub fn build_wizard_config_patch(
    provider: &str,
    protocol: &str,
    base_url: &str,
    model: &str,
    api_key: &str,
    keyless: bool,
) -> Value {
    let mut patch = Map::new();
    let proto = protocol.trim().to_ascii_lowercase();
    if matches!(proto.as_str(), "openai" | "anthropic" | "gemini") {
        patch.insert("llm.protocol".into(), json!(proto));
    }
    if !provider.trim().is_empty() {
        patch.insert("llm.provider".into(), json!(provider.trim()));
    }
    if !base_url.trim().is_empty() {
        patch.insert("llm.baseUrl".into(), json!(base_url.trim()));
    }
    if !model.trim().is_empty() {
        patch.insert("llm.model".into(), json!(model.trim()));
    }
    if !keyless && !api_key.trim().is_empty() {
        patch.insert("llm.apiKey".into(), json!(api_key.trim()));
    }
    Value::Object(patch)
}

/// 构造 `POST /api/setup/save` 的同步持久化载荷（补全 `llm.keyless` 字段）。
pub fn build_wizard_setup_save_payload(
    provider: &str,
    protocol: &str,
    base_url: &str,
    model: &str,
    api_key: &str,
    keyless: bool,
) -> Value {
    let mut llm = Map::new();
    let proto = protocol.trim().to_ascii_lowercase();
    if matches!(proto.as_str(), "openai" | "anthropic" | "gemini") {
        llm.insert("protocol".into(), json!(proto));
    }
    if !provider.trim().is_empty() {
        llm.insert("provider".into(), json!(provider.trim()));
    }
    if !base_url.trim().is_empty() {
        llm.insert("baseUrl".into(), json!(base_url.trim()));
    }
    if !model.trim().is_empty() {
        llm.insert("model".into(), json!(model.trim()));
    }
    llm.insert("keyless".into(), json!(keyless));
    if !keyless && !api_key.trim().is_empty() {
        llm.insert("apiKey".into(), json!(api_key.trim()));
    }
    json!({
        "llm": Value::Object(llm),
    })
}

/// 格式化字节数为人类可读字符串（KB / MB）。
fn format_bytes_human(bytes: u64) -> String {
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

/// 将底层鉴权/网络/上游模型报错翻译为普通用户一眼看懂的人话诊断（绝不暴露 X-Soul-Token / token.txt 等开发者黑话）。
pub fn humanize_onboarding_error(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "操作未完成，请检查填写内容后重试。".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("x-soul-token")
        || lower.contains("token.txt")
        || lower.contains("missing-or-bad-token")
        || trimmed.contains("页面会内联注入")
        || trimmed.contains("宿主鉴权")
        || lower.contains("auth_required")
    {
        return "正在自动同步本机安全凭证，请稍等 1 秒后再点一次保存即可。".to_string();
    }
    if lower.contains("invalid_api_key")
        || lower.contains("incorrect api key")
        || lower.contains("authentication_error")
        || lower.contains("invalid x-api-key")
        || lower.contains("http 401")
        || lower.contains("status 401")
        || lower.contains("401 unauthorized")
        || lower.contains("403 forbidden")
    {
        return "API Key 无效、已过期或权限不足，请核对密钥是否复制完整且账户余额充足。".to_string();
    }
    if lower.contains("402") || lower.contains("insufficient_quota") || lower.contains("balance") {
        return "账户余额不足或额度已用完，请前往对应模型平台充值后再测。".to_string();
    }
    if lower.contains("404") || lower.contains("not found") {
        return "接口地址路径不匹配，请确认 Base URL 是否完整（通常以 /v1 结尾）以及协议是否选对。".to_string();
    }
    if lower.contains("429") || lower.contains("rate limit") {
        return "请求触发限流，请稍等几秒后重试。".to_string();
    }
    if lower.contains("econnrefused")
        || lower.contains("connection refused")
        || lower.contains("os error 10061")
        || lower.contains("enotfound")
        || lower.contains("dns")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || trimmed.contains("超时")
        || trimmed.contains("连接")
    {
        return "无法连接到该接口地址，请检查网络、代理设置，或确认本地服务（如 Ollama / QEngine 智芯）已启动。".to_string();
    }
    trimmed.to_string()
}

/// 校验探测到的模型 ID 合法性（防止异常空串或过长垃圾串）。
fn is_clean_probed_model_id(raw: &str) -> bool {
    let s = raw.trim();
    !s.is_empty()
        && s.len() <= 128
        && !s.contains('\n')
        && !s.contains('\r')
        && !s.starts_with('[')
        && !s.eq_ignore_ascii_case("object")
}

/// AgentSoul 本体 5 步新手引导状态机。
#[derive(Debug, Clone)]
pub struct SetupWizardState {
    pub open: bool,
    pub step: SetupWizardStep,
    pub selected_theme: ThemeId,
    pub low_power_lite_mode: bool,
    pub local_hardware_summary: String,
    pub hardware_recommend_lite: bool,
    pub hardware_lite_reason: String,
    pub dont_auto_open_again: bool,

    // 步骤 2：模型与供应商状态
    pub preset_id: String,
    pub protocol: String,
    pub base_url: String,
    pub model: String,
    pub api_key_input: String,
    pub show_api_key: bool,
    pub keyless: bool,
    pub model_configured: bool,
    pub has_saved_key: bool,
    pub active_provider_summary: String,
    pub active_model_summary: String,
    pub probe_busy: bool,
    pub probe_ok: Option<bool>,
    pub probe_message: Option<String>,
    pub probed_models: Vec<String>,
    pub form_touched: bool,

    // 步骤 3：宿主与建记忆索引状态
    pub v4_sessions: u64,
    pub index_status: Option<IndexSyncStatusResponse>,
    pub index_sync_requesting: bool,
    pub index_sync_notice: Option<(String, bool)>,
    pub last_index_poll: Instant,

    // 步骤 3：硬件感知记忆精排推荐与按需安装状态
    pub reranker_status: Option<RerankerStatusResponse>,
    pub reranker_loading: bool,
    pub reranker_action_busy: bool,
    pub reranker_selected_tier: String,
    pub reranker_use_mirror: bool,
    pub reranker_mirror_touched: bool,
    pub reranker_notice: Option<(String, bool)>,
    pub last_reranker_poll: Instant,
    pub reranker_prev_dl_state: String,

    // 步骤 3：高配可选旗舰向量底座推荐与按需下载状态 (Qwen3-Embedding-0.6B 1024d) + 硬件自适应 ECHO-Qwen3-Elastic
    pub embedder_status: Option<EchoEmbedderStatusResponse>,
    pub embedder_action_busy: bool,
    pub embedder_notice: Option<(String, bool)>,
    pub last_embedder_poll: Instant,
    pub embedder_prev_dl_state: String,
    pub elastic_selected_subtier: String,
    pub elastic_selected_dim: u32,
    pub elastic_confirmed: bool,

    // 步骤 4：常用能力
    pub autonomy_enabled: bool,
    pub notify_sound_hint: String,

    // 底部通用提示
    pub banner_notice: Option<(String, bool)>,
}

impl SetupWizardState {
    pub fn new(initial_theme: ThemeId) -> Self {
        let first = WIZARD_PROVIDER_PRESETS[0];
        Self {
            open: false,
            step: SetupWizardStep::Theme,
            selected_theme: initial_theme,
            low_power_lite_mode: crate::theme::is_low_power_lite_mode(),
            local_hardware_summary: String::new(),
            hardware_recommend_lite: false,
            hardware_lite_reason: String::new(),
            dont_auto_open_again: false,
            preset_id: first.id.to_string(),
            protocol: first.protocol.to_string(),
            base_url: first.base_url.to_string(),
            model: first.default_model.to_string(),
            api_key_input: String::new(),
            show_api_key: false,
            keyless: first.keyless,
            model_configured: false,
            has_saved_key: false,
            active_provider_summary: String::new(),
            active_model_summary: String::new(),
            probe_busy: false,
            probe_ok: None,
            probe_message: None,
            probed_models: Vec::new(),
            form_touched: false,
            v4_sessions: 0,
            index_status: None,
            index_sync_requesting: false,
            index_sync_notice: None,
            last_index_poll: Instant::now() - Duration::from_secs(10),
            reranker_status: None,
            reranker_loading: false,
            reranker_action_busy: false,
            reranker_selected_tier: String::new(),
            reranker_use_mirror: true,
            reranker_mirror_touched: false,
            reranker_notice: None,
            last_reranker_poll: Instant::now() - Duration::from_secs(10),
            reranker_prev_dl_state: "idle".to_string(),
            embedder_status: None,
            embedder_action_busy: false,
            embedder_notice: None,
            last_embedder_poll: Instant::now() - Duration::from_secs(10),
            embedder_prev_dl_state: "idle".to_string(),
            elastic_selected_subtier: "tier-balanced-q4".to_string(),
            elastic_selected_dim: 512,
            elastic_confirmed: false,
            autonomy_enabled: false,
            notify_sound_hint:
                "桌面端已内置轻柔提示音与任务完成语音播报，随时可在「设置」中微调或静音。"
                    .to_string(),
            banner_notice: None,
        }
    }

    /// 打开 5 步向导并同步当前皮肤，清理临时明文输入。
    pub fn open_at(&mut self, step: SetupWizardStep, current_theme: ThemeId) {
        self.open = true;
        self.step = step;
        self.selected_theme = current_theme;
        self.api_key_input.clear();
        self.show_api_key = false;
        self.banner_notice = None;
    }

    /// 关闭向导并立即清零内存中的临时密钥缓冲。
    pub fn close(&mut self) {
        self.open = false;
        self.api_key_input.clear();
        self.show_api_key = false;
    }

    /// 选中第 2 步主流供应商预设，自动填充默认 Base URL / 协议 / 推荐模型。
    pub fn select_provider_preset(&mut self, preset_id: &str) {
        if let Some(p) = WIZARD_PROVIDER_PRESETS
            .iter()
            .find(|item| item.id == preset_id)
        {
            self.preset_id = p.id.to_string();
            self.protocol = p.protocol.to_string();
            self.keyless = p.keyless;
            if p.id != "custom" {
                self.base_url = p.base_url.to_string();
                self.model = p.default_model.to_string();
            }
            if p.keyless {
                self.api_key_input.clear();
                self.show_api_key = false;
            }
            self.form_touched = true;
            self.probe_ok = None;
            self.probe_message = None;
        }
    }

    /// 判断当前是否处于建索引同步中、需要每 2 秒拉取一次 `/api/index/status`。
    pub fn should_poll_index_status(&mut self) -> bool {
        if !self.open {
            return false;
        }
        let running =
            self.index_sync_requesting || self.index_status.as_ref().is_some_and(|st| st.running);
        if !running {
            return false;
        }
        if self.last_index_poll.elapsed() >= Duration::from_secs(2) {
            self.last_index_poll = Instant::now();
            return true;
        }
        false
    }

    /// 判断本机精排模型是否正在按需下载中。
    pub fn is_reranker_downloading(&self) -> bool {
        self.reranker_status
            .as_ref()
            .and_then(|st| st.download.as_ref())
            .is_some_and(|dl| dl.state == "downloading")
    }

    /// 判断当前是否需要每 1.5 秒轮询一次 `/api/echo/reranker/status` 刷新下载进度。
    pub fn should_poll_reranker_status(&mut self) -> bool {
        if !self.open || !self.is_reranker_downloading() {
            return false;
        }
        if self.last_reranker_poll.elapsed() >= Duration::from_millis(1500) {
            self.last_reranker_poll = Instant::now();
            return true;
        }
        false
    }

    /// 判断高配旗舰向量底座是否正在后台下载中。
    pub fn is_embedder_downloading(&self) -> bool {
        self.embedder_status
            .as_ref()
            .is_some_and(|st| st.download.state.eq_ignore_ascii_case("downloading"))
    }

    /// 判断是否需要每 1.5 秒轮询 `/api/echo/embedder/status` 刷新下载进度。
    pub fn should_poll_embedder_status(&mut self) -> bool {
        if !self.open || !self.is_embedder_downloading() {
            return false;
        }
        if self.last_embedder_poll.elapsed() >= Duration::from_millis(1500) {
            self.last_embedder_poll = Instant::now();
            return true;
        }
        false
    }

    /// 消费来自 `ApiHub::try_recv()` 的硬件精排事件，并按需返回 toast 提示 `(message, ok)`。
    pub fn apply_api_event(&mut self, ev: &ApiEvent) -> Option<(String, bool)> {
        match ev {
            ApiEvent::RerankerStatus {
                force_refresh,
                result,
            } => {
                self.reranker_loading = false;
                match result {
                    Ok(st) => {
                        if !self.reranker_mirror_touched {
                            if let Some(def_mirror) = st.mirror_default {
                                self.reranker_use_mirror = def_mirror;
                            }
                        }
                        if self.reranker_selected_tier.trim().is_empty() {
                            let active = st
                                .active_installed_tier
                                .as_deref()
                                .filter(|t| !t.trim().is_empty() && *t != "off");
                            let rec = st
                                .recommendation
                                .as_ref()
                                .map(|r| r.recommended_tier.as_str())
                                .filter(|t| !t.trim().is_empty());
                            self.reranker_selected_tier =
                                active.or(rec).unwrap_or("base").to_string();
                        }

                        let next_dl_state = st
                            .download
                            .as_ref()
                            .map(|d| d.state.as_str())
                            .unwrap_or("idle")
                            .to_string();
                        let prev_dl_state = std::mem::replace(
                            &mut self.reranker_prev_dl_state,
                            next_dl_state.clone(),
                        );

                        let mut toast: Option<(String, bool)> = None;
                        if prev_dl_state == "downloading" && next_dl_state == "ready" {
                            let tier_name = st
                                .download
                                .as_ref()
                                .and_then(|d| d.active_tier.as_deref())
                                .unwrap_or("精排模型");
                            let msg = format!("精排模型 {tier_name} 按需安装完成并已就绪");
                            self.reranker_notice = Some((msg.clone(), true));
                            toast = Some((msg, true));
                        } else if prev_dl_state == "downloading" && next_dl_state == "error" {
                            let err_txt = st
                                .download
                                .as_ref()
                                .and_then(|d| d.error.as_deref())
                                .unwrap_or("网络异常");
                            let msg = format!("精排模型下载失败: {err_txt}");
                            self.reranker_notice = Some((msg.clone(), false));
                            toast = Some((msg, false));
                        } else if *force_refresh && st.ok {
                            let msg = "已重新检测本机硬件并更新精排推荐".to_string();
                            self.reranker_notice = Some((msg.clone(), true));
                            toast = Some((msg, true));
                        } else if !st.ok {
                            let err_txt = st.error.as_deref().unwrap_or("未能读取本机硬件精排状态");
                            self.reranker_notice = Some((err_txt.to_string(), false));
                        }

                        if next_dl_state == "downloading" {
                            self.last_reranker_poll = Instant::now();
                        }
                        self.reranker_status = Some(st.clone());
                        toast
                    }
                    Err(err) => {
                        let msg = format!("读取硬件精排状态失败: {err}");
                        self.reranker_notice = Some((msg.clone(), false));
                        if *force_refresh {
                            Some((msg, false))
                        } else {
                            None
                        }
                    }
                }
            }
            ApiEvent::RerankerInstall {
                tier,
                use_mirror,
                result,
            } => {
                self.reranker_action_busy = false;
                match result {
                    Ok(r) if r.ok => {
                        if let (Some(st), Some(dl)) =
                            (self.reranker_status.as_mut(), r.download.as_ref())
                        {
                            st.download = Some(dl.clone());
                            self.reranker_prev_dl_state = dl.state.clone();
                        }
                        self.last_reranker_poll = Instant::now();
                        let src_label = if *use_mirror {
                            "hf-mirror 国内镜像"
                        } else {
                            "HuggingFace 官方源"
                        };
                        let msg = format!("已启动 {tier} 按需下载（{src_label}）");
                        self.reranker_notice = Some((msg.clone(), true));
                        Some((msg, true))
                    }
                    Ok(r) => {
                        if let (Some(st), Some(dl)) =
                            (self.reranker_status.as_mut(), r.download.as_ref())
                        {
                            st.download = Some(dl.clone());
                        }
                        let msg = humanize_onboarding_error(
                            r.error
                                .as_deref()
                                .unwrap_or("无法启动精排模型下载"),
                        );
                        self.reranker_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                    Err(err) => {
                        let msg = humanize_onboarding_error(&err);
                        self.reranker_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                }
            }
            ApiEvent::RerankerCancel(result) => {
                self.reranker_action_busy = false;
                match result {
                    Ok(r) if r.ok => {
                        if let (Some(st), Some(dl)) =
                            (self.reranker_status.as_mut(), r.download.as_ref())
                        {
                            st.download = Some(dl.clone());
                            self.reranker_prev_dl_state = dl.state.clone();
                        }
                        let msg = "已取消模型下载并清理临时文件".to_string();
                        self.reranker_notice = Some((msg.clone(), true));
                        Some((msg, true))
                    }
                    Ok(r) => {
                        let msg = r
                            .error
                            .clone()
                            .unwrap_or_else(|| "取消精排模型下载失败".to_string());
                        self.reranker_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                    Err(err) => {
                        let msg = format!("取消精排模型下载失败: {err}");
                        self.reranker_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                }
            }
            ApiEvent::RerankerUninstall { tier, result } => {
                self.reranker_action_busy = false;
                match result {
                    Ok(r) if r.ok => {
                        if let Some(st) = self.reranker_status.as_mut() {
                            if let Some(dl) = r.download.as_ref() {
                                st.download = Some(dl.clone());
                                self.reranker_prev_dl_state = dl.state.clone();
                            }
                            if let Some(inst) = r.installed_tiers.as_ref() {
                                st.installed_tiers = inst.clone();
                                for item in &mut st.tiers {
                                    if item.tier != "off" {
                                        item.installed = inst.iter().any(|x| x == &item.tier);
                                        if !item.installed {
                                            item.installed_bytes = 0;
                                        }
                                    }
                                }
                                st.active_installed_tier = if inst.iter().any(|x| x == "v2-m3") {
                                    Some("v2-m3".to_string())
                                } else if inst.iter().any(|x| x == "base") {
                                    Some("base".to_string())
                                } else {
                                    Some("off".to_string())
                                };
                            }
                        }
                        let msg = format!("已卸载精排模型 {tier}");
                        self.reranker_notice = Some((msg.clone(), true));
                        Some((msg, true))
                    }
                    Ok(r) => {
                        let msg = r
                            .error
                            .clone()
                            .unwrap_or_else(|| format!("卸载精排模型 {tier} 失败"));
                        self.reranker_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                    Err(err) => {
                        let msg = format!("卸载精排模型失败: {err}");
                        self.reranker_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                }
            }
            ApiEvent::EchoEmbedderStatus(result) => match result {
                Ok(st) => {
                    let next_dl = if st.download.state.is_empty() {
                        "idle".to_string()
                    } else {
                        st.download.state.clone()
                    };
                    let prev_dl =
                        std::mem::replace(&mut self.embedder_prev_dl_state, next_dl.clone());
                    let mut toast = None;
                    if prev_dl == "downloading" && (next_dl == "ready" || next_dl == "idle") {
                        if st
                            .tiers
                            .iter()
                            .any(|t| t.tier == "qwen3-0.6b" && t.installed)
                        {
                            let msg = "Qwen3-Embedding-0.6B (1024d) 旗舰底座已下载就绪".to_string();
                            self.embedder_notice = Some((msg.clone(), true));
                            toast = Some((msg, true));
                        }
                    } else if prev_dl == "downloading" && next_dl == "error" {
                        let err_txt = st.download.error.as_deref().unwrap_or("网络异常");
                        let msg = format!("旗舰向量底座下载失败: {err_txt}");
                        self.embedder_notice = Some((msg.clone(), false));
                        toast = Some((msg, false));
                    }
                    if next_dl == "downloading" {
                        self.last_embedder_poll = Instant::now();
                    }
                    if let Some(el) = st.elastic.as_ref() {
                        if !el.selected_subtier.trim().is_empty() {
                            self.elastic_selected_subtier = el.selected_subtier.clone();
                        } else if !el.recommended_subtier.trim().is_empty() {
                            self.elastic_selected_subtier = el.recommended_subtier.clone();
                        }
                        if el.selected_dimension > 0 {
                            self.elastic_selected_dim = el.selected_dimension;
                        } else if el.recommended_dimension > 0 {
                            self.elastic_selected_dim = el.recommended_dimension;
                        }
                    }
                    self.embedder_status = Some(st.clone());
                    toast
                }
                Err(_) => None,
            },
            ApiEvent::EchoEmbedderActivate { tier, result } => {
                self.embedder_action_busy = false;
                match result {
                    Ok(r) if r.ok => {
                        self.elastic_confirmed = true;
                        let msg = format!("向量模型配置已确认并生效（{tier}）");
                        self.embedder_notice = Some((msg.clone(), true));
                        Some((msg, true))
                    }
                    Ok(r) => {
                        let msg = humanize_onboarding_error(
                            r.error
                                .as_deref()
                                .unwrap_or("保存向量模型配置未成功，请重试"),
                        );
                        self.embedder_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                    Err(err) => {
                        let msg = humanize_onboarding_error(&err);
                        self.embedder_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                }
            }
            ApiEvent::EchoEmbedderInstall {
                tier,
                use_mirror,
                result,
            } => {
                self.embedder_action_busy = false;
                match result {
                    Ok(r) if r.ok => {
                        if let (Some(st), Some(dl)) =
                            (self.embedder_status.as_mut(), r.download.as_ref())
                        {
                            st.download = dl.clone();
                            self.embedder_prev_dl_state = dl.state.clone();
                        }
                        self.last_embedder_poll = Instant::now();
                        let src = if *use_mirror {
                            "hf-mirror 国内镜像"
                        } else {
                            "HuggingFace 官方源"
                        };
                        let msg = format!("已启动旗舰底座 {tier} 后台下载（{src}）");
                        self.embedder_notice = Some((msg.clone(), true));
                        Some((msg, true))
                    }
                    Ok(r) => {
                        let msg = humanize_onboarding_error(
                            r.error
                                .as_deref()
                                .unwrap_or("启动旗舰向量底座下载失败"),
                        );
                        self.embedder_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                    Err(err) => {
                        let msg = humanize_onboarding_error(&err);
                        self.embedder_notice = Some((msg.clone(), false));
                        Some((msg, false))
                    }
                }
            }
            _ => None,
        }
    }

    /// 摘要当前是否已有可用模型（供步骤 5 自检清单与发首句对话判定；严禁仅选预设未保存/未连通就假绿）。
    pub fn is_model_ready(&self) -> bool {
        self.probe_ok == Some(true) || self.model_configured || self.has_saved_key
    }

    /// 摘要当前记忆索引是否已就绪。
    pub fn is_index_ready(&self) -> bool {
        self.index_status
            .as_ref()
            .is_some_and(|st| st.db_exists && st.db_bytes > 0)
            || self.v4_sessions > 0
    }

    /// 消化来自 `ApiHub` 的扩展事件，实时更新向导状态。
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) {
        match ev {
            ApiExtEvent::SetupStatus(Ok(st)) => {
                self.v4_sessions = st.v4_sessions;
                if let Some(llm) = &st.llm {
                    self.model_configured = llm.configured || llm.has_key || llm.keyless;
                    self.has_saved_key = llm.has_key;
                    self.active_provider_summary = llm.provider.clone().unwrap_or_default();
                    self.active_model_summary = llm.model.clone().unwrap_or_default();

                    if !self.form_touched {
                        if let Some(p) = llm.provider.as_deref().filter(|s| !s.trim().is_empty()) {
                            let pl = p.trim().to_ascii_lowercase();
                            if WIZARD_PROVIDER_PRESETS.iter().any(|x| x.id == pl) {
                                self.preset_id = pl;
                            } else if pl.contains("deepseek") {
                                self.preset_id = "deepseek".to_string();
                            } else if pl.contains("openai") {
                                self.preset_id = "openai".to_string();
                            } else if pl.contains("anthropic") || pl.contains("claude") {
                                self.preset_id = "anthropic".to_string();
                            } else if pl.contains("gemini") || pl.contains("google") {
                                self.preset_id = "gemini".to_string();
                            } else if pl.contains("ollama") {
                                self.preset_id = "ollama".to_string();
                            } else {
                                self.preset_id = "custom".to_string();
                            }
                        }
                        if let Some(proto) =
                            llm.protocol.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            self.protocol = proto.trim().to_ascii_lowercase();
                        }
                        if let Some(url) = llm.base_url.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            self.base_url = url.trim().to_string();
                        }
                        if let Some(m) = llm.model.as_deref().filter(|s| !s.trim().is_empty()) {
                            self.model = m.trim().to_string();
                        }
                        self.keyless = llm.keyless;
                    }
                }
            }
            ApiExtEvent::ProbeModels(res) => {
                if !self.probe_busy && !self.open {
                    return;
                }
                self.probe_busy = false;
                match res {
                    Ok(v) => {
                        let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
                        if ok {
                            let mut ids: Vec<String> = v
                                .get("models")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|item| {
                                            item.as_str()
                                                .or_else(|| item.get("id").and_then(Value::as_str))
                                                .map(str::trim)
                                                .filter(|s| is_clean_probed_model_id(s))
                                                .map(str::to_string)
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            ids.truncate(24);
                            let count = ids.len();
                            if self.model.trim().is_empty() {
                                if let Some(first_m) = ids.first() {
                                    self.model = first_m.clone();
                                }
                            }
                            self.probed_models = ids;
                            self.probe_ok = Some(true);
                            self.model_configured = true;
                            if !self.keyless {
                                self.has_saved_key = true;
                            }
                            self.active_provider_summary = self.preset_id.clone();
                            self.active_model_summary = self.model.clone();
                            self.probe_message = Some(if count > 0 {
                                format!(
                                    "连通成功，共探测到 {count} 个可用模型，可直接点下方模型选用或进入下一步。"
                                )
                            } else {
                                "连通成功，配置已保存，可直接进入下一步。".to_string()
                            });
                        } else {
                            let err_txt = v
                                .get("hint")
                                .and_then(Value::as_str)
                                .or_else(|| v.get("error").and_then(Value::as_str))
                                .unwrap_or(
                                    "未能连上目标模型端点，请检查 API Key、接口地址或网络代理。",
                                );
                            self.probe_ok = Some(false);
                            self.probe_message = Some(humanize_onboarding_error(err_txt));
                        }
                    }
                    Err(err) => {
                        self.probe_ok = Some(false);
                        self.probe_message = Some(humanize_onboarding_error(&err));
                    }
                }
            }
            ApiExtEvent::ConfigSaved(res) => {
                if !self.open {
                    return;
                }
                match res {
                    Ok(save) if save.ok => {
                        self.banner_notice = Some(("配置已保存并热生效。".to_string(), true));
                    }
                    Ok(save) => {
                        let raw_msg = save
                            .errors
                            .first()
                            .map(|e| e.message.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .or(save.note.as_deref())
                            .or(save.restart_note.as_deref())
                            .unwrap_or("保存配置未成功，请核对填写内容后重试。");
                        self.banner_notice = Some((humanize_onboarding_error(raw_msg), false));
                    }
                    Err(err) => {
                        self.banner_notice = Some((humanize_onboarding_error(&err), false));
                    }
                }
            }
            ApiExtEvent::SetupSaved(Ok(s)) if s.ok => {
                if let Some(llm) = &s.llm {
                    self.model_configured = llm.configured || llm.has_key || llm.keyless;
                    self.has_saved_key = llm.has_key;
                    self.keyless = llm.keyless;
                    if let Some(p) = &llm.provider {
                        self.active_provider_summary = p.clone();
                    }
                    if let Some(m) = &llm.model {
                        self.active_model_summary = m.clone();
                    }
                }
            }
            ApiExtEvent::IndexStatus(res) => match res {
                Ok(st) => {
                    if !st.running {
                        self.index_sync_requesting = false;
                    }
                    if let Some(err) = st.last_error.as_deref().filter(|s| !s.trim().is_empty()) {
                        self.index_sync_notice = Some((format!("最近一次同步提示: {err}"), false));
                    } else if !st.running && st.runs > 0 {
                        if let Some(sum) =
                            st.last_summary.as_deref().filter(|s| !s.trim().is_empty())
                        {
                            self.index_sync_notice = Some((format!("索引同步完成: {sum}"), true));
                        }
                    }
                    self.index_status = Some(st.clone());
                }
                Err(err) => {
                    self.index_sync_requesting = false;
                    if self.open {
                        self.index_sync_notice = Some((format!("读取索引状态失败: {err}"), false));
                    }
                }
            },
            ApiExtEvent::IndexSyncTriggered(res) => match res {
                Ok(r) if r.ok => {
                    self.index_sync_requesting = r.started;
                    self.last_index_poll = Instant::now() - Duration::from_secs(2);
                    let msg = if r.started {
                        "已启动后台记忆索引建立与同步，正在实时刷新进度...".to_string()
                    } else {
                        r.hint
                            .clone()
                            .or_else(|| r.detail.clone())
                            .unwrap_or_else(|| "记忆索引同步已在运行或已完成。".to_string())
                    };
                    self.index_sync_notice = Some((msg, true));
                }
                Ok(r) => {
                    self.index_sync_requesting = false;
                    let msg = r
                        .hint
                        .as_deref()
                        .or(r.detail.as_deref())
                        .or(r.error.as_deref())
                        .unwrap_or("无法启动索引同步");
                    self.index_sync_notice = Some((msg.to_string(), false));
                }
                Err(err) => {
                    self.index_sync_requesting = false;
                    self.index_sync_notice = Some((format!("触发索引同步失败: {err}"), false));
                }
            },
            ApiExtEvent::Autonomy(Ok(auto)) => {
                if let Some(en) = auto
                    .verdict
                    .as_ref()
                    .and_then(|v| v.get("enabled"))
                    .and_then(Value::as_bool)
                {
                    self.autonomy_enabled = en;
                }
            }
            _ => {}
        }
    }
}

/// 渲染 AgentSoul 本体 5 步新手引导居中悬浮弹窗。
///
/// 宽屏（>= 1024px）展示 780px 舒展双列卡片；窄屏自动收缩至 `screen.width() - 32px` 并单列排布，确保零裁切零溢出。
pub fn render_setup_wizard_modal(
    ctx: &egui::Context,
    state: &mut SetupWizardState,
    harnesses: Option<&HarnessesResponse>,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let pop_t = ui_motion::animate_bool(
        ctx,
        Id::new("agentsoul_setup_wizard_modal_pop"),
        state.open,
        0.18,
    );
    if !state.open && pop_t <= 0.01 {
        return None;
    }

    if state.open && ctx.input(|i| i.key_pressed(Key::Escape)) {
        let remember = state.dont_auto_open_again;
        state.close();
        return Some(SetupWizardAction::DismissLater {
            remember_dont_auto_open: remember,
        });
    }

    let ion_focus = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let (modal_opacity, modal_scale, modal_dy) = modal_pop_anim_capped(pop_t, 0.0, ion_focus);
    let tp = active_palette();
    let screen = ctx.screen_rect();
    let base_w = 780.0_f32.min((screen.width() - 32.0).max(340.0));
    let modal_w = (base_w * modal_scale).max(320.0);
    let content_w = (modal_w - 40.0).max(280.0);
    let max_body_h = (screen.height() - 250.0).clamp(220.0, 490.0);

    let mut action: Option<SetupWizardAction> = None;
    let mut dismiss_clicked = false;

    // 1. 全屏柔焦遮罩
    egui::Area::new(Id::new("agentsoul_setup_wizard_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(state.open)
        .show(ctx, |ui| {
            let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
            if resp.clicked() && state.open && !state.probe_busy {
                dismiss_clicked = true;
            }
        });

    // 2. 居中玻璃向导主卡
    egui::Area::new(Id::new("agentsoul_setup_wizard_card"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, -4.0 + modal_dy))
        .constrain_to(screen)
        .interactable(state.open)
        .show(ctx, |ui| {
            ui.multiply_opacity(modal_opacity);
            ui.set_min_width(modal_w);
            ui.set_max_width(modal_w);

            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE.inner_margin(Margin::same(20)).show(ui, |ui| {
                ui.set_min_width(content_w);
                ui.set_max_width(content_w);

                // ── 顶部标题栏与右上角「稍后再说」 ──
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 9 });
                    ui.painter().rect_filled(
                        ir,
                        cr,
                        palette::mix_color(tp.surface_2, tp.accent_primary, 0.18, 236),
                    );
                    ui.painter().rect_stroke(
                        ir,
                        cr,
                        Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 150)),
                        StrokeKind::Inside,
                    );
                    paint_icon(
                        ui.painter(),
                        ir.center(),
                        17.0,
                        IconKind::Sparkles,
                        tp.accent_primary,
                        elapsed,
                    );

                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(serif_heading(
                            "AgentSoul 新手引导",
                            type_scale::TITLE,
                            tp.text_primary,
                        ));
                        ui.label(
                            RichText::new("5 步完成主题、模型、记忆索引与首句对话，老手可随时跳过")
                                .size(scaled_px(type_scale::CAPTION))
                                .color(tp.text_secondary),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            "稍后再说",
                            tp.text_secondary,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            dismiss_clicked = true;
                        }
                    });
                });

                ui.add_space(12.0);

                // ── 5 步横向进度条 ──
                let prev_step_before_bar = state.step;
                render_step_progress_bar(ui, &tp, state, elapsed);
                if prev_step_before_bar != SetupWizardStep::HostsIndex
                    && state.step == SetupWizardStep::HostsIndex
                    && action.is_none()
                {
                    action = Some(SetupWizardAction::RefreshHostsAndIndex);
                }

                ui.add_space(12.0);

                // ── 步骤主体滚动区 ──
                ScrollArea::vertical()
                    .id_salt("agentsoul_setup_wizard_body_scroll")
                    .max_height(max_body_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(content_w);
                        ui.set_max_width(content_w);

                        let step_act = match state.step {
                            SetupWizardStep::Theme => {
                                render_step_theme(ui, &tp, state, content_w, elapsed)
                            }
                            SetupWizardStep::Model => {
                                render_step_model(ui, &tp, state, content_w, elapsed)
                            }
                            SetupWizardStep::HostsIndex => render_step_hosts_index(
                                ui, &tp, state, harnesses, content_w, elapsed,
                            ),
                            SetupWizardStep::QuickPrefs => {
                                render_step_quick_prefs(ui, &tp, state, elapsed)
                            }
                            SetupWizardStep::ReadyChat => {
                                render_step_ready_chat(ui, &tp, state, elapsed)
                            }
                        };
                        if step_act.is_some() {
                            action = step_act;
                        }
                    });

                if let Some((msg, ok)) = &state.banner_notice {
                    ui.add_space(8.0);
                    let col = if *ok { tp.semantic_ok } else { tp.semantic_err };
                    Frame::NONE
                        .fill(palette::mix_color(tp.surface_2, col, 0.14, 224))
                        .stroke(Stroke::new(0.9_f32, palette::with_alpha(col, 150)))
                        .corner_radius(CornerRadius::same(tp.chip_radius().max(6)))
                        .inner_margin(Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.set_min_width(content_w - 24.0);
                            ui.label(
                                RichText::new(msg)
                                    .size(scaled_px(type_scale::CAPTION))
                                    .color(tp.text_primary),
                            );
                        });
                }

                ui.add_space(12.0);

                // ── 底部导航栏：上一步 / 以后不再自动弹出 / 下一步或完成 ──
                ui.horizontal(|ui| {
                    if state.step.index() > 0 {
                        if action_pill_button(ui, None, "上一步", tp.text_secondary, false, elapsed)
                            .clicked()
                        {
                            state.step = state.step.prev();
                        }
                    } else {
                        toggle_pill_switch(
                            ui,
                            &mut state.dont_auto_open_again,
                            "以后不再自动弹出",
                            tp.accent_secondary,
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if state.step == SetupWizardStep::ReadyChat {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Check),
                                "完成引导",
                                tp.semantic_ok,
                                true,
                                elapsed,
                            )
                            .clicked()
                            {
                                action = Some(SetupWizardAction::FinishOnly);
                            }
                        } else {
                            if action_pill_button(
                                ui,
                                Some(IconKind::ChevronRight),
                                "下一步",
                                tp.accent_primary,
                                true,
                                elapsed,
                            )
                            .clicked()
                            {
                                let next_step = state.step.next();
                                state.step = next_step;
                                if next_step == SetupWizardStep::HostsIndex && action.is_none() {
                                    action = Some(SetupWizardAction::RefreshHostsAndIndex);
                                }
                            }
                        }

                        ui.add_space(6.0);
                        ui.label(mono_meta(
                            format!("第 {} / 5 步", state.step.index() + 1),
                            type_scale::CAPTION,
                            tp.text_muted,
                        ));
                    });
                });
            });

            let lite_or_focus = crate::theme::is_low_power_lite_mode() || ion_focus;
            let mut style = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(if lite_or_focus {
                    tp.bg_elevated
                } else {
                    palette::with_alpha(tp.bg_elevated, if tp.is_light { 228 } else { 208 })
                }),
                Some(tp.accent_primary),
                None,
                !lite_or_focus,
                None,
            );
            if lite_or_focus {
                style.blur_layer = BlurSourceLayer::None;
                style.refraction_strength = 0.0;
            } else {
                style.blur_layer = BlurSourceLayer::L2ModalRackFocus;
                style.refraction_strength = tp
                    .glass_refraction
                    .max(if tp.is_light { 0.30 } else { 0.36 });
                style.shimmer_strength = style.shimmer_strength.max(0.42);
            }
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                bg_slot,
                inner.response.rect,
                &style,
            );
        });

    if dismiss_clicked && action.is_none() {
        let remember = state.dont_auto_open_again;
        state.close();
        return Some(SetupWizardAction::DismissLater {
            remember_dont_auto_open: remember,
        });
    }

    action
}

/// 顶部 5 步可点击步骤条。
fn render_step_progress_bar(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    elapsed: f32,
) {
    let cur_idx = state.step.index();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for step in SetupWizardStep::ALL {
            let idx = step.index();
            let is_cur = idx == cur_idx;
            let is_done = idx < cur_idx;
            let accent = if is_cur {
                tp.accent_primary
            } else if is_done {
                tp.semantic_ok
            } else {
                tp.text_muted
            };
            let fill = if is_cur {
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.22, 236)
            } else if is_done {
                palette::mix_color(tp.surface_2, tp.semantic_ok, 0.12, 218)
            } else {
                palette::with_alpha(tp.surface_1, 190)
            };
            let stroke_col = if is_cur {
                palette::with_alpha(tp.accent_primary, 195)
            } else if is_done {
                palette::with_alpha(tp.semantic_ok, 130)
            } else {
                palette::with_alpha(tp.border_glass, 110)
            };

            let font = FontId::proportional(scaled_px(type_scale::CAPTION));
            let text_col = if is_cur {
                tp.text_primary
            } else if is_done {
                tp.semantic_ok
            } else {
                tp.text_secondary
            };
            let galley =
                ui.painter()
                    .layout_no_wrap(step.short_title().to_string(), font, text_col);
            let icon_w = if is_done { 15.0 } else { 0.0 };
            let sz = vec2((galley.size().x + icon_w + 18.0).ceil(), 26.0);
            let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(rect) {
                let cr = CornerRadius::same(tp.chip_radius().max(7));
                ui.painter().rect_filled(rect, cr, fill);
                ui.painter().rect_stroke(
                    rect,
                    cr,
                    Stroke::new(1.0_f32, stroke_col),
                    StrokeKind::Inside,
                );
                let mut x = rect.left() + 9.0;
                if is_done {
                    paint_icon(
                        ui.painter(),
                        pos2(x + 5.5, rect.center().y),
                        11.0,
                        IconKind::Check,
                        accent,
                        elapsed,
                    );
                    x += icon_w;
                }
                ui.painter().galley(
                    pos2(x, rect.center().y - galley.size().y * 0.5),
                    galley,
                    text_col,
                );
            }
            if resp.clicked() {
                state.step = step;
            }
        }
    });
}

/// 步骤 1：6 套精选主题卡片，点一下立刻实时换肤预览。
fn render_step_theme(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    content_w: f32,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let mut act = None;
    ui.label(bold_text(
        "挑一套你看着最顺眼的界面风格",
        type_scale::SUBTITLE,
        tp.text_primary,
    ));
    ui.add_space(4.0);
    ui.label(
        RichText::new("点选卡片即可预览。之后随时可以在「主题中心」更换壁纸与配色。")
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    ui.add_space(10.0);

    // 核显/低配设备友好推荐条：第 1 步就能直接一键采纳/关闭纯白极简低功耗模式
    if state.hardware_recommend_lite || state.low_power_lite_mode {
        let accent = if state.low_power_lite_mode {
            tp.semantic_ok
        } else {
            tp.semantic_warn
        };
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, accent, 0.12, 236))
            .stroke(Stroke::new(1.1_f32, palette::with_alpha(accent, 175)))
            .corner_radius(CornerRadius::same(if tp.use_chamfer { 4 } else { 10 }))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_min_width((content_w - 24.0).max(200.0));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                    ui.label(bold_text(
                        "纯白极简低功耗模式",
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    semantic_badge(
                        ui,
                        tp,
                        if state.low_power_lite_mode {
                            "已开启极简低功耗模式"
                        } else {
                            "核显/轻薄本推荐"
                        },
                        accent,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn_txt = if state.low_power_lite_mode {
                            "关闭极简模式（切回华丽主题）"
                        } else {
                            "一键采纳极简模式"
                        };
                        if action_pill_button(
                            ui,
                            Some(IconKind::CeladonLeaf),
                            btn_txt,
                            accent,
                            !state.low_power_lite_mode,
                            elapsed,
                        )
                        .clicked()
                        {
                            let next = !state.low_power_lite_mode;
                            state.low_power_lite_mode = next;
                            act = Some(SetupWizardAction::ToggleLowPowerLiteMode(next));
                        }
                    });
                });
                ui.add_space(4.0);
                let msg = if state.hardware_recommend_lite {
                    "检测到当前为核显/轻量配置，已推荐开启【纯白极简低功耗模式】（预计节省 > 800 MB 显存与 60% 内存）。随时可在顶栏、底栏或主题中心一键切回华丽活体主题，绝不锁死选择。"
                } else {
                    "纯白极简低功耗模式会释放全部壁纸与活体模型显存、关闭粒子与模糊着色器。随时可一键切回华丽主题。"
                };
                ui.label(
                    RichText::new(msg)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            });
        ui.add_space(10.0);
    } else {
        ui.add_space(2.0);
    }

    let two_cols = content_w >= 560.0;
    let gap = 10.0;
    let card_w = if two_cols {
        ((content_w - gap) * 0.5).floor()
    } else {
        content_w
    };

    let mut render_card = |ui: &mut Ui, card: FeaturedThemeCard| {
        let card_pal = card.id.palette();
        let selected = state.selected_theme == card.id;
        let card_h = 118.0_f32.max(96.0 + scaled_px(type_scale::CAPTION) * 2.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let cr = CornerRadius::same(if tp.use_chamfer { 5 } else { 11 });
            let bg = if selected {
                palette::mix_color(tp.surface_2, card_pal.accent_primary, 0.16, 238)
            } else if resp.hovered() {
                palette::mix_color(tp.surface_2, card_pal.accent_primary, 0.08, 224)
            } else {
                palette::with_alpha(tp.surface_1, 215)
            };
            let bd = if selected {
                Stroke::new(1.6_f32, card_pal.accent_primary)
            } else {
                Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 140))
            };
            p.rect_filled(rect, cr, bg);
            p.rect_stroke(rect, cr, bd, StrokeKind::Inside);

            // 顶部真实 4 色块主题色带预览
            let swatch_h = 16.0;
            let swatch_rect = egui::Rect::from_min_size(
                pos2(rect.left() + 12.0, rect.top() + 12.0),
                vec2((rect.width() - 24.0).max(60.0), swatch_h),
            );
            let sw_w = swatch_rect.width() / 4.0;
            let swatches = [
                card_pal.surface_0,
                card_pal.surface_2,
                card_pal.accent_primary,
                card_pal.accent_secondary,
            ];
            for (i, col) in swatches.into_iter().enumerate() {
                let seg = egui::Rect::from_min_size(
                    pos2(swatch_rect.left() + sw_w * i as f32, swatch_rect.top()),
                    vec2(sw_w, swatch_h),
                );
                p.rect_filled(seg, CornerRadius::same(3), col);
            }
            p.rect_stroke(
                swatch_rect,
                CornerRadius::same(4),
                Stroke::new(0.8_f32, palette::with_alpha(tp.border_glass, 145)),
                StrokeKind::Inside,
            );

            // 标题 + 选中状态标签
            let title_pos = pos2(rect.left() + 12.0, swatch_rect.bottom() + 9.0);
            let title_galley = p.layout_no_wrap(
                card.title.to_string(),
                FontId::proportional(scaled_px(type_scale::BODY)),
                tp.text_primary,
            );
            p.galley(title_pos, title_galley, tp.text_primary);

            let badge_txt = if selected { "当前使用" } else { card.badge };
            let badge_col = if selected {
                card_pal.accent_primary
            } else {
                tp.text_secondary
            };
            let badge_galley = p.layout_no_wrap(
                badge_txt.to_string(),
                FontId::proportional(scaled_px(type_scale::CAPTION)),
                badge_col,
            );
            let badge_x = rect.right() - 12.0 - badge_galley.size().x;
            p.galley(
                pos2(badge_x.max(title_pos.x + 86.0), title_pos.y + 1.0),
                badge_galley,
                badge_col,
            );

            // 描述多行文字
            let desc_pos = pos2(rect.left() + 12.0, title_pos.y + 24.0);
            let desc_galley = p.layout(
                card.desc.to_string(),
                FontId::proportional(scaled_px(type_scale::CAPTION)),
                tp.text_secondary,
                (rect.width() - 24.0).max(80.0),
            );
            p.galley(desc_pos, desc_galley, tp.text_secondary);

            if selected {
                paint_icon(
                    p,
                    pos2(rect.right() - 18.0, rect.bottom() - 16.0),
                    13.0,
                    IconKind::Check,
                    card_pal.accent_primary,
                    elapsed,
                );
            }
        }
        if resp.clicked() {
            state.selected_theme = card.id;
            act = Some(SetupWizardAction::ApplyTheme(card.id));
        }
    };

    if two_cols {
        for pair in FEATURED_THEMES.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &card in pair {
                    render_card(ui, card);
                }
            });
            ui.add_space(gap);
        }
    } else {
        for &card in &FEATURED_THEMES {
            render_card(ui, card);
            ui.add_space(8.0);
        }
    }

    act
}

/// 步骤 2：接通你的 AI 大模型（快速选供应商 + 填 Key + 保存并测试连通 + 可用模型点选）。
fn render_step_model(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    content_w: f32,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let mut act = None;

    ui.horizontal_wrapped(|ui| {
        ui.label(bold_text(
            "接通你的 AI 大模型",
            type_scale::SUBTITLE,
            tp.text_primary,
        ));
        ui.add_space(6.0);
        if state.is_model_ready() {
            let summary = if state.keyless {
                "当前模型已就绪 · 本地免 Key".to_string()
            } else if !state.active_model_summary.trim().is_empty() {
                format!("当前模型已就绪 · {}", state.active_model_summary.trim())
            } else {
                "当前模型已就绪".to_string()
            };
            semantic_badge(ui, tp, &summary, tp.semantic_ok);
        } else {
            semantic_badge(ui, tp, "尚未配置可用模型", tp.semantic_warn);
        }
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new("选一家常用供应商会自动填好接口地址和推荐模型；填完 API Key 点测试即可自动拉取可用模型。")
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    ui.add_space(10.0);

    // 1. 供应商快选胶囊
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for preset in WIZARD_PROVIDER_PRESETS {
            let active = state.preset_id == preset.id;
            if interactive_chip(ui, tp, preset.label, active, tp.accent_primary).clicked() {
                state.select_provider_preset(preset.id);
            }
        }
    });

    if let Some(cur) = WIZARD_PROVIDER_PRESETS
        .iter()
        .find(|p| p.id == state.preset_id)
    {
        ui.add_space(6.0);
        ui.label(
            RichText::new(cur.hint)
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
        );
    }

    ui.add_space(10.0);

    // 2. 参数表单卡片
    let field_w = (content_w - 36.0).max(220.0);
    block_card(ui, tp, Some(tp.accent_primary), |ui| {
        ui.set_min_width(field_w);

        // 自定义中转站允许切换协议
        if state.preset_id == "custom" {
            ui.horizontal_wrapped(|ui| {
                ui.label(bold_text(
                    "接口协议",
                    type_scale::CAPTION,
                    tp.text_secondary,
                ));
                for (proto_id, proto_lbl) in [
                    ("openai", "OpenAI 兼容"),
                    ("anthropic", "Anthropic 原生"),
                    ("gemini", "Gemini 原生"),
                ] {
                    if interactive_chip(
                        ui,
                        tp,
                        proto_lbl,
                        state.protocol == proto_id,
                        tp.accent_secondary,
                    )
                    .clicked()
                    {
                        state.protocol = proto_id.to_string();
                        state.form_touched = true;
                    }
                }
            });
            ui.add_space(8.0);
        }

        ui.label(bold_text(
            "接口地址 (Base URL)",
            type_scale::CAPTION,
            tp.text_secondary,
        ));
        ui.add_space(3.0);
        let url_resp = ui.add_sized(
            vec2(field_w, 28.0),
            TextEdit::singleline(&mut state.base_url)
                .font(FontId::monospace(scaled_px(type_scale::CAPTION)))
                .hint_text("例如 https://api.deepseek.com/v1"),
        );
        if url_resp.changed() {
            state.form_touched = true;
        }

        ui.add_space(8.0);
        ui.label(bold_text(
            "默认模型",
            type_scale::CAPTION,
            tp.text_secondary,
        ));
        ui.add_space(3.0);
        let model_resp = ui.add_sized(
            vec2(field_w, 28.0),
            TextEdit::singleline(&mut state.model)
                .font(FontId::monospace(scaled_px(type_scale::CAPTION)))
                .hint_text("例如 deepseek-chat / gpt-4o-mini / qwen2.5:7b"),
        );
        if model_resp.changed() {
            state.form_touched = true;
        }

        ui.add_space(8.0);
        if state.keyless {
            Frame::NONE
                .fill(palette::mix_color(tp.surface_2, tp.semantic_ok, 0.12, 215))
                .stroke(Stroke::new(
                    0.8_f32,
                    palette::with_alpha(tp.semantic_ok, 125),
                ))
                .corner_radius(CornerRadius::same(tp.chip_radius().max(6)))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "本地免 Key 模式：直接连接本机 Ollama 服务，无需填写 API Key。",
                        )
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_primary),
                    );
                });
        } else {
            ui.label(bold_text(
                "API Key（安全落盘，绝不回显）",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                let key_hint = if state.has_saved_key {
                    "已保存可用密钥，留空则继续沿用；如需更换请粘贴新密钥"
                } else {
                    "请粘贴你的 API Key（默认掩码隐藏）"
                };
                let key_w = (field_w - 72.0).max(150.0);
                let key_resp = ui.add_sized(
                    vec2(key_w, 28.0),
                    TextEdit::singleline(&mut state.api_key_input)
                        .password(!state.show_api_key)
                        .font(FontId::monospace(scaled_px(type_scale::CAPTION)))
                        .hint_text(key_hint),
                );
                if key_resp.changed() {
                    state.form_touched = true;
                }
                if action_pill_button(
                    ui,
                    None,
                    if state.show_api_key {
                        "隐藏"
                    } else {
                        "显示"
                    },
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.show_api_key = !state.show_api_key;
                }
            });
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            let btn_label = if state.probe_busy {
                "保存并测试中..."
            } else {
                "保存并一键测试连通"
            };
            let clicked = action_pill_button(
                ui,
                Some(IconKind::Check),
                btn_label,
                tp.accent_primary,
                true,
                elapsed,
            )
            .clicked();
            if clicked && !state.probe_busy {
                let base_url = state.base_url.trim().to_string();
                let model = state.model.trim().to_string();
                let api_key = state.api_key_input.trim().to_string();
                if base_url.is_empty() {
                    state.probe_ok = Some(false);
                    state.probe_message =
                        Some("请先填写接口地址 (Base URL) 再测试连通。".to_string());
                } else if !state.keyless && api_key.is_empty() && !state.has_saved_key {
                    state.probe_ok = Some(false);
                    state.probe_message = Some(
                        "请先粘贴 API Key，或选择上方「本地免 Key Ollama / QEngine 智芯」免密钥使用。"
                            .to_string(),
                    );
                } else {
                    state.probe_busy = true;
                    state.probe_ok = None;
                    state.probe_message = Some("正在保存配置并探测可用模型...".to_string());
                    // 发出动作后立刻清零明文输入与显隐开关
                    state.api_key_input.clear();
                    state.show_api_key = false;
                    act = Some(SetupWizardAction::SaveAndProbeModel {
                        provider: state.preset_id.clone(),
                        protocol: state.protocol.clone(),
                        base_url,
                        model,
                        api_key,
                        keyless: state.keyless,
                    });
                }
            }
        });
    });

    // 3. 探测结果与快速点选模型区
    if let Some(msg) = &state.probe_message {
        ui.add_space(8.0);
        let col = match state.probe_ok {
            Some(true) => tp.semantic_ok,
            Some(false) => tp.semantic_err,
            None => tp.semantic_info,
        };
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, col, 0.13, 224))
            .stroke(Stroke::new(0.9_f32, palette::with_alpha(col, 150)))
            .corner_radius(CornerRadius::same(tp.chip_radius().max(7)))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(field_w);
                ui.label(
                    RichText::new(msg)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_primary),
                );
            });
    }

    if !state.probed_models.is_empty() {
        ui.add_space(8.0);
        ui.label(bold_text(
            "已探测到的可用模型（点一下即可选用）",
            type_scale::CAPTION,
            tp.text_secondary,
        ));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for model_id in state.probed_models.iter().take(12).cloned() {
                let selected = state.model.trim() == model_id;
                if interactive_chip(ui, tp, &model_id, selected, tp.semantic_ok).clicked() {
                    state.model = model_id.clone();
                    state.active_model_summary = model_id.clone();
                    act = Some(SetupWizardAction::SelectProbedModel {
                        provider: state.preset_id.clone(),
                        protocol: state.protocol.clone(),
                        base_url: state.base_url.trim().to_string(),
                        model: model_id,
                        keyless: state.keyless,
                    });
                }
            }
        });
    }

    act
}

/// 步骤 3：扫描本机 AI 宿主 & 一键建立 ECHO 记忆索引（彻底闭环 ①b 建索引）+ 硬件感知记忆精排按需安装。
fn render_step_hosts_index(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    harnesses: Option<&HarnessesResponse>,
    content_w: f32,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let mut act = None;

    ui.horizontal_wrapped(|ui| {
        ui.label(bold_text(
            "扫描本机 AI 宿主并建立记忆索引",
            type_scale::SUBTITLE,
            tp.text_primary,
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "重新扫描",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                act = Some(SetupWizardAction::RefreshHostsAndIndex);
            }
        });
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new(
            "把散落在本机各 AI 工具里的对话汇集成统一 ECHO 记忆库，以后一句话就能秒级找回历史上下文。",
        )
        .size(scaled_px(type_scale::CAPTION))
        .color(tp.text_secondary),
    );
    ui.add_space(10.0);

    // 区块 A：已探测到的本机 AI 宿主
    block_card(ui, tp, Some(tp.accent_secondary), |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "已探测本机 AI 宿主",
                type_scale::BODY,
                tp.text_primary,
            ));
            if let Some(hr) = harnesses {
                semantic_badge(
                    ui,
                    tp,
                    &format!(
                        "已接入 {} / 已安装 {}",
                        hr.connected_count, hr.installed_count
                    ),
                    if hr.connected_count > 0 {
                        tp.semantic_ok
                    } else {
                        tp.accent_secondary
                    },
                );
            }
            if state.v4_sessions > 0 {
                semantic_badge(
                    ui,
                    tp,
                    &format!("已入库会话 {} 条", state.v4_sessions),
                    tp.accent_primary,
                );
            }
        });
        ui.add_space(8.0);

        if let Some(hr) = harnesses {
            if hr.harnesses.is_empty() {
                ui.label(
                    RichText::new("暂未检测到其他本机 AI 宿主，你依然可以直接在 AgentSoul 内开始对话并积累记忆。")
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    for item in &hr.harnesses {
                        let (col, tag) = match item.link_state() {
                            HostLinkState::Connected => (tp.semantic_ok, "已接入"),
                            HostLinkState::InstalledOnly => (tp.semantic_info, "已安装"),
                            HostLinkState::NotInstalled => (tp.text_muted, "未检测"),
                        };
                        let name = if item.name.trim().is_empty() {
                            item.id.as_str()
                        } else {
                            item.name.as_str()
                        };
                        Frame::NONE
                            .fill(palette::mix_color(tp.surface_2, col, 0.12, 218))
                            .stroke(Stroke::new(0.85_f32, palette::with_alpha(col, 130)))
                            .corner_radius(CornerRadius::same(tp.chip_radius().max(7)))
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(bold_text(name, type_scale::CAPTION, tp.text_primary));
                                    ui.label(
                                        RichText::new(tag)
                                            .size(scaled_px(type_scale::CAPTION))
                                            .color(col),
                                    );
                                });
                            });
                    }
                });
            }
        } else {
            ui.label(
                RichText::new("正在读取本机宿主列表，如稍后仍未显示可点击右上角「重新扫描」。")
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_muted),
            );
        }
    });

    ui.add_space(10.0);

    // 区块 B：一键建立 / 同步 ECHO 记忆索引
    let running =
        state.index_sync_requesting || state.index_status.as_ref().is_some_and(|st| st.running);
    block_card(ui, tp, Some(tp.accent_primary), |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "一键建立 / 同步 ECHO 记忆索引",
                type_scale::BODY,
                tp.text_primary,
            ));
            if running {
                status_beacon(ui, "同步建索引中", tp.semantic_warn, true, elapsed);
            } else if state.is_index_ready() {
                status_beacon(ui, "索引库已就绪", tp.semantic_ok, false, elapsed);
            } else {
                status_beacon(ui, "待建立索引", tp.text_muted, false, elapsed);
            }
        });
        ui.add_space(6.0);

        if let Some(st) = &state.index_status {
            let db_desc = if st.db_exists {
                format!(
                    "索引库体积 {} · 已运行 {} 次{}",
                    format_bytes_human(st.db_bytes),
                    st.runs,
                    st.last_duration_ms
                        .map(|ms| format!(" · 上次耗时 {ms} ms"))
                        .unwrap_or_default()
                )
            } else {
                "尚未生成本地 ECHO 索引文件，点击下方按钮即可一键扫描并建立。".to_string()
            };
            ui.label(
                RichText::new(db_desc)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
            );
            if let Some(sum) = st.last_summary.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(3.0);
                ui.label(mono_meta(
                    format!("最近同步摘要: {sum}"),
                    type_scale::CAPTION,
                    tp.text_muted,
                ));
            }
        } else {
            ui.label(
                RichText::new(
                    "点击下方按钮会立即触发后台增量同步，把本机历史会话写入可秒查的 ECHO 索引库。",
                )
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
            );
        }

        if let Some((msg, ok)) = &state.index_sync_notice {
            ui.add_space(6.0);
            let col = if *ok {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            ui.label(
                RichText::new(msg)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(col),
            );
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            let btn_txt = if running {
                "正在同步建立记忆索引..."
            } else {
                "立即同步并建立记忆索引"
            };
            if action_pill_button(
                ui,
                Some(IconKind::SearchEcho),
                btn_txt,
                tp.accent_primary,
                true,
                elapsed,
            )
            .clicked()
                && !running
            {
                state.index_sync_requesting = true;
                state.last_index_poll = Instant::now();
                state.index_sync_notice = Some(("正在请求后端建立记忆索引...".to_string(), true));
                act = Some(SetupWizardAction::TriggerIndexSync);
            }

            ui.add_space(6.0);
            if action_pill_button(
                ui,
                None,
                "先跳过，稍后再建",
                tp.text_secondary,
                false,
                elapsed,
            )
            .clicked()
            {
                state.step = SetupWizardStep::QuickPrefs;
            }
        });
    });

    ui.add_space(10.0);

    // 区块 C：记忆精排增强 · 按你的硬件智能推荐与一键按需安装
    if let Some(rerank_act) = render_reranker_card(ui, tp, state, content_w, elapsed) {
        act = Some(rerank_act);
    }

    // 区块 D：硬件自适应向量模型配置 · ECHO-Qwen3-Elastic (Matryoshka 128d-1024d)
    if let Some(elastic_act) =
        render_adaptive_elastic_embedder_card(ui, tp, state, content_w, elapsed)
    {
        act = Some(elastic_act);
    }

    // 区块 E（高配设备按需提示）：可选 1024d Qwen3-Embedding-0.6B 旗舰向量底座（不阻塞向导完成）
    if let Some(emb_act) = render_flagship_embedder_hint_card(ui, tp, state, content_w, elapsed) {
        act = Some(emb_act);
    }

    act
}

/// 第 3 步区块 D：硬件自适应向量模型配置（ECHO-Qwen3-Elastic 4 档 + Matryoshka 维度一键确认）。
fn render_adaptive_elastic_embedder_card(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    content_w: f32,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let mut act = None;
    let card_inner_w = (content_w - 32.0).max(240.0);
    let elastic_opt = state
        .embedder_status
        .as_ref()
        .filter(|s| s.ok)
        .and_then(|s| s.elastic.clone());

    let default_tiers: Vec<(&str, &str, &str, u32, &str)> = vec![
        ("tier-mobile-lite", "轻快省电档", "14L · INT8 · 256d", 256, "~310 MB"),
        ("tier-balanced-q4", "均衡主力档", "28L · Q4/INT8 · 512d", 512, "~330-600 MB"),
        ("tier-standard-int8", "标准高精度", "28L · INT8 · 1024d", 1024, "~600 MB"),
        ("tier-flagship-fp16", "旗舰全精度", "28L · FP16 · 1024d", 1024, "~1.2 GB"),
    ];
    let rec_subtier = elastic_opt
        .as_ref()
        .map(|e| e.recommended_subtier.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("tier-balanced-q4");
    let rec_reason = elastic_opt
        .as_ref()
        .and_then(|e| e.recommendation.as_ref())
        .map(|r| r.reason.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("已按本机 CPU / 内存 / 显存自动挑好最稳妥的向量档位，点一下即可确认生效，不影响旧向量库。");

    ui.add_space(10.0);
    block_card(ui, tp, Some(tp.accent_primary), |ui| {
        ui.set_min_width(card_inner_w);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.label(bold_text(
                "自适应语义向量 · ECHO-Qwen3-Elastic",
                type_scale::BODY,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "已按本机硬件自动匹配最优档位", tp.semantic_ok);
            if state.elastic_confirmed {
                semantic_badge(ui, tp, "向量配置已确认生效", tp.semantic_info);
            }
        });
        ui.add_space(5.0);
        ui.label(
            RichText::new(rec_reason)
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (id, title, spec, def_dim, size_txt) in &default_tiers {
                let is_sel = state.elastic_selected_subtier == *id;
                let is_rec = rec_subtier == *id;
                let label = if is_rec {
                    format!("{title} ({spec} · {size_txt} · 推荐)")
                } else {
                    format!("{title} ({spec} · {size_txt})")
                };
                if interactive_chip(
                    ui,
                    tp,
                    &label,
                    is_sel,
                    if is_rec { tp.semantic_ok } else { tp.accent_primary },
                )
                .clicked()
                {
                    state.elastic_selected_subtier = (*id).to_string();
                    state.elastic_selected_dim = *def_dim;
                    state.elastic_confirmed = false;
                }
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.label(bold_text(
                "输出维度 (Matryoshka)",
                type_scale::CAPTION,
                tp.text_secondary,
            ));
            for dim in [1024_u32, 512, 256, 128] {
                let is_sel = state.elastic_selected_dim == dim;
                if interactive_chip(ui, tp, &format!("{dim}d"), is_sel, tp.accent_secondary)
                    .clicked()
                {
                    state.elastic_selected_dim = dim;
                    state.elastic_confirmed = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let btn_text = if state.embedder_action_busy {
                    "正在保存向量配置..."
                } else if state.elastic_confirmed {
                    "向量配置已确认生效"
                } else {
                    "一键确认自适应向量配置"
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Check),
                    btn_text,
                    tp.accent_primary,
                    !state.elastic_confirmed,
                    elapsed,
                )
                .clicked()
                    && !state.embedder_action_busy
                {
                    state.embedder_action_busy = true;
                    act = Some(SetupWizardAction::ConfigureElasticEmbedder {
                        subtier: state.elastic_selected_subtier.clone(),
                        dimension: state.elastic_selected_dim,
                    });
                }
            });
        });
    });

    act
}

/// 第 3 步区块 D：当后端检测到高配设备推荐 `qwen3-0.6b` 时，展示简洁醒目的可选旗舰底座推荐条。
fn render_flagship_embedder_hint_card(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    content_w: f32,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let st = state.embedder_status.as_ref().filter(|s| s.ok)?.clone();
    if st.recommended_tier != "qwen3-0.6b" {
        return None;
    }

    let mut act = None;
    let card_inner_w = (content_w - 32.0).max(240.0);
    let qwen_tier = st.tiers.iter().find(|t| t.tier == "qwen3-0.6b");
    let qwen_installed = qwen_tier.is_some_and(|t| t.installed);
    let qwen_size = qwen_tier
        .map(|t| t.approx_size_mb)
        .filter(|&v| v > 0)
        .unwrap_or(596);
    let is_downloading = st.download.state.eq_ignore_ascii_case("downloading");

    ui.add_space(10.0);
    block_card(ui, tp, Some(tp.semantic_ok), |ui| {
        ui.set_min_width(card_inner_w);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.label(bold_text(
                "可选高配旗舰底座：Qwen3-Embedding-0.6B (1024d) — 支持双库共存零覆盖",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            semantic_badge(ui, tp, "硬件推荐旗舰", tp.semantic_ok);
            if qwen_installed {
                semantic_badge(ui, tp, "旗舰底座已安装就绪", tp.semantic_info);
            } else if is_downloading {
                status_beacon(
                    ui,
                    &format!("下载中 {}%", st.download.pct.min(100)),
                    tp.semantic_warn,
                    true,
                    elapsed,
                );
            }
        });

        ui.add_space(5.0);
        ui.label(
            RichText::new("不影响当前向导完成，安装后可在 ECHO 神经观测台随时热切换与增量建窗。")
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );

        if is_downloading {
            ui.add_space(6.0);
            let pct = st.download.pct.min(100);
            let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
            let bytes_txt = if st.download.bytes_total > 0 {
                format!(
                    "{} / {}",
                    format_bytes_human(st.download.bytes_downloaded),
                    format_bytes_human(st.download.bytes_total)
                )
            } else {
                format_bytes_human(st.download.bytes_downloaded)
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("正在后台下载 Qwen3-0.6B（{bytes_txt}）"))
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(mono_meta(
                        format!("{pct}%"),
                        type_scale::CAPTION,
                        tp.accent_primary,
                    ));
                });
            });
            ui.add_space(4.0);
            let bar_w = (card_inner_w - 12.0).max(160.0);
            let (track_r, _) = ui.allocate_exact_size(vec2(bar_w, 8.0), Sense::hover());
            if ui.is_rect_visible(track_r) {
                let p = ui.painter();
                p.rect_filled(
                    track_r,
                    CornerRadius::same(4),
                    palette::with_alpha(tp.surface_0, 210),
                );
                let fill_w = (track_r.width() * frac).max(if pct > 0 { 6.0 } else { 0.0 });
                if fill_w > 0.5 {
                    let fill_r = egui::Rect::from_min_size(
                        track_r.min,
                        vec2(fill_w.min(track_r.width()), track_r.height()),
                    );
                    p.rect_filled(fill_r, CornerRadius::same(4), tp.semantic_ok);
                }
                p.rect_stroke(
                    track_r,
                    CornerRadius::same(4),
                    Stroke::new(0.75_f32, palette::with_alpha(tp.border_glass, 145)),
                    StrokeKind::Inside,
                );
            }
        }

        if let Some((msg, ok)) = &state.embedder_notice {
            ui.add_space(5.0);
            ui.label(
                RichText::new(msg)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(if *ok {
                        tp.semantic_ok
                    } else {
                        tp.semantic_warn
                    }),
            );
        }

        if !qwen_installed {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let btn_lbl = if is_downloading {
                    format!("下载中 {}%...", st.download.pct.min(100))
                } else if state.embedder_action_busy {
                    "正在启动后台下载...".to_string()
                } else {
                    format!("一键下载 Qwen3-0.6B (~{qwen_size} MB)")
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    &btn_lbl,
                    tp.semantic_ok,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.embedder_action_busy
                    && !is_downloading
                {
                    state.embedder_action_busy = true;
                    state.last_embedder_poll = Instant::now();
                    act = Some(SetupWizardAction::InstallFlagshipEmbedder {
                        use_mirror: state.reranker_use_mirror,
                    });
                }
            });
        }
    });

    act
}

/// 第 3 步区块 C：硬件感知记忆精排推荐与按需安装卡片（对齐 Web setup.html 第 3 步）。
fn render_reranker_card(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    content_w: f32,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let mut act = None;
    let card_inner_w = (content_w - 32.0).max(240.0);

    block_card(ui, tp, Some(tp.accent_secondary), |ui| {
        ui.set_min_width(card_inner_w);

        let status_opt = state.reranker_status.clone();
        let status_ok = status_opt.as_ref().is_some_and(|s| s.ok);
        let dl: Option<RerankerDownloadProgress> =
            status_opt.as_ref().and_then(|s| s.download.clone());
        let is_downloading = dl.as_ref().is_some_and(|d| d.state == "downloading");
        let active_installed_tier = status_opt
            .as_ref()
            .and_then(|s| s.active_installed_tier.as_deref())
            .unwrap_or("off")
            .to_string();

        // 1. 顶部标题栏 + 状态徽章 + 「重新检测硬件」按钮
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "记忆精排增强 · 按你的硬件智能推荐",
                type_scale::BODY,
                tp.text_primary,
            ));

            if is_downloading {
                let pct = dl.as_ref().map(|d| d.pct.min(100)).unwrap_or(0);
                status_beacon(
                    ui,
                    &format!("下载中 {pct}%"),
                    tp.semantic_warn,
                    true,
                    elapsed,
                );
            } else if status_ok && active_installed_tier != "off" {
                semantic_badge(
                    ui,
                    tp,
                    &format!("已安装 {active_installed_tier}"),
                    tp.semantic_ok,
                );
            } else if status_ok {
                semantic_badge(ui, tp, "按需可选 · 安装包 0 体积", tp.semantic_info);
            } else if state.reranker_loading || status_opt.is_none() {
                status_beacon(ui, "正在检测硬件...", tp.semantic_info, true, elapsed);
            } else {
                semantic_badge(ui, tp, "检测暂不可用", tp.semantic_warn);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "重新检测硬件",
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.reranker_loading
                {
                    state.reranker_loading = true;
                    act = Some(SetupWizardAction::RefreshRerankerStatus {
                        force_refresh: true,
                    });
                }
            });
        });

        ui.add_space(8.0);

        // 2. 硬件探测摘要条
        let (hw_summary_txt, hw_reason_txt, rec_badge_txt) = if let Some(st) =
            status_opt.as_ref().filter(|s| s.ok)
        {
            let hw_sum = st
                .hardware
                .as_ref()
                .map(|h| h.summary.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("常规本机环境");
            let rec_tier = st
                .recommendation
                .as_ref()
                .map(|r| r.recommended_tier.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("base");
            let rec_reason = st
                .recommendation
                .as_ref()
                .map(|r| r.reason.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("按本机硬件为你匹配了最合适的精排档位。");
            let rec_short = match rec_tier {
                "v2-m3" => "推荐 v2-m3",
                "base" => "推荐 base",
                _ => "推荐零下载",
            };
            (
                format!("已检测本机配置：{hw_sum}"),
                rec_reason.to_string(),
                Some(format!("为你推荐 · {rec_short}")),
            )
        } else if status_opt.is_some() {
            let err_reason = status_opt
                .as_ref()
                .and_then(|s| s.error.as_deref())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("你可以点击右上角「重新检测硬件」，或直接跳过继续下一步。");
            (
                "未能读取本机硬件精排状态".to_string(),
                err_reason.to_string(),
                None,
            )
        } else {
            (
                "正在非阻塞检测 CPU / 内存 / 独立显卡配置...".to_string(),
                "本机精排模型为按需安装（安装包零额外体积），支持 GPU 加速并在显存忙时自动无缝回落 CPU。"
                    .to_string(),
                None,
            )
        };

        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                tp.accent_secondary,
                0.08,
                224,
            ))
            .stroke(Stroke::new(
                0.85_f32,
                palette::with_alpha(tp.border_glass, 145),
            ))
            .corner_radius(CornerRadius::same(tp.chip_radius().max(8)))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_min_width((card_inner_w - 24.0).max(200.0));
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text(
                        &hw_summary_txt,
                        type_scale::CAPTION,
                        tp.text_primary,
                    ));
                    if let Some(badge) = rec_badge_txt.as_deref() {
                        semantic_badge(ui, tp, badge, tp.semantic_ok);
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&hw_reason_txt)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(tp.text_secondary),
                );
            });

        // 2b. 桌面渲染性能建议条：结合后端硬件检测与本机快速探针，核显/低配高亮推荐纯白极简低功耗模式
        {
            let backend_low_power = status_opt
                .as_ref()
                .filter(|s| s.ok)
                .and_then(|s| s.hardware.as_ref())
                .map(|h| {
                    let snap =
                        crate::hardware_profile::LocalHardwareSnapshot::from_reranker_hardware(h);
                    crate::hardware_profile::evaluate_hardware_for_lite_mode(&snap)
                });
            let recommend_lite = backend_low_power
                .as_ref()
                .map(|r| r.recommend_lite_mode)
                .unwrap_or(state.hardware_recommend_lite);
            let lite_on = state.low_power_lite_mode;
            let accent = if lite_on {
                tp.semantic_ok
            } else if recommend_lite {
                tp.semantic_warn
            } else {
                tp.accent_secondary
            };
            ui.add_space(8.0);
            Frame::NONE
                .fill(palette::mix_color(
                    tp.surface_2,
                    accent,
                    if recommend_lite || lite_on { 0.14 } else { 0.06 },
                    236,
                ))
                .stroke(Stroke::new(
                    if recommend_lite || lite_on { 1.2_f32 } else { 0.85_f32 },
                    palette::with_alpha(accent, if recommend_lite || lite_on { 180 } else { 125 }),
                ))
                .corner_radius(CornerRadius::same(tp.chip_radius().max(8)))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_min_width((card_inner_w - 24.0).max(200.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        ui.label(bold_text(
                            "纯白极简低功耗模式",
                            type_scale::CAPTION,
                            tp.text_primary,
                        ));
                        if recommend_lite {
                            semantic_badge(ui, tp, "为你推荐 · 省 > 800 MB 显存", accent);
                        } else if lite_on {
                            semantic_badge(ui, tp, "已开启极简低功耗模式", tp.semantic_ok);
                        } else {
                            semantic_badge(ui, tp, "可选省电模式", tp.semantic_info);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btn_label = if lite_on {
                                "关闭极简模式（切回华丽主题）"
                            } else {
                                "一键采纳极简模式"
                            };
                            if action_pill_button(
                                ui,
                                Some(IconKind::CeladonLeaf),
                                btn_label,
                                accent,
                                recommend_lite && !lite_on,
                                elapsed,
                            )
                            .clicked()
                            {
                                let next = !lite_on;
                                state.low_power_lite_mode = next;
                                act = Some(SetupWizardAction::ToggleLowPowerLiteMode(next));
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let detail = if recommend_lite {
                        "检测到当前为核显/轻量配置，已推荐开启【纯白极简低功耗模式】（预计节省 > 800 MB 显存与 60% 内存）。随时可在顶栏、底栏或主题中心一键切回华丽活体主题，绝不锁死选择。"
                    } else if !state.hardware_lite_reason.trim().is_empty() {
                        state.hardware_lite_reason.as_str()
                    } else {
                        "开启后切换纯白极简界面并释放活体模型与大壁纸显存；独显用户也可按需开启以降低办公续航功耗。"
                    };
                    ui.label(
                        RichText::new(detail)
                            .size(scaled_px(type_scale::CAPTION))
                            .color(tp.text_secondary),
                    );
                });
        }

        // 3. 三档推荐卡片（v2-m3 / base / off）
        let tiers: Vec<RerankerTierInfo> = status_opt
            .as_ref()
            .filter(|s| s.ok)
            .map(|s| s.tiers.clone())
            .unwrap_or_default();

        if !tiers.is_empty() {
            ui.add_space(10.0);
            let three_cols = card_inner_w >= 560.0 && tiers.len() == 3;
            let gap = 8.0;
            let col_w = if three_cols {
                ((card_inner_w - gap * 2.0) / 3.0).floor().max(160.0)
            } else {
                card_inner_w
            };

            let render_tier_tile =
                |ui: &mut Ui, t: &RerankerTierInfo, selected_tier: &mut String, locked: bool| {
                    let is_sel = selected_tier.as_str() == t.tier.as_str();
                    let is_off = t.tier == "off";
                    let is_inst = t.installed && !is_off;
                    let border_col = if is_sel {
                        tp.accent_primary
                    } else if t.recommended {
                        palette::with_alpha(tp.semantic_ok, 165)
                    } else {
                        palette::with_alpha(tp.border_glass, 140)
                    };
                    let fill_col = if is_sel {
                        palette::mix_color(tp.surface_2, tp.accent_primary, 0.16, 238)
                    } else {
                        palette::with_alpha(tp.surface_1, 214)
                    };

                    let frame_resp = Frame::NONE
                        .fill(fill_col)
                        .stroke(Stroke::new(
                            if is_sel { 1.6_f32 } else { 1.0_f32 },
                            border_col,
                        ))
                        .corner_radius(CornerRadius::same(if tp.use_chamfer { 5 } else { 10 }))
                        .inner_margin(Margin::symmetric(10, 9))
                        .show(ui, |ui| {
                            ui.set_min_width((col_w - 20.0).max(140.0));
                            ui.set_max_width((col_w - 20.0).max(140.0));

                            // 标题与徽章
                            let title = if t.display_name.trim().is_empty() {
                                t.tier.as_str()
                            } else {
                                t.display_name.as_str()
                            };
                            ui.label(bold_text(title, type_scale::CAPTION, tp.text_primary));

                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
                                if t.recommended {
                                    semantic_badge(ui, tp, "为你推荐", tp.semantic_ok);
                                }
                                if is_inst {
                                    semantic_badge(ui, tp, "已安装", tp.semantic_info);
                                }
                                if is_sel {
                                    semantic_badge(ui, tp, "当前已选", tp.accent_primary);
                                }
                            });

                            ui.add_space(5.0);
                            let size_text = if is_off {
                                "0 MB · 零下载即用".to_string()
                            } else if is_inst && t.installed_bytes > 0 {
                                format!(
                                    "约 {} MB（本地 {}）",
                                    t.approx_size_mb,
                                    format_bytes_human(t.installed_bytes)
                                )
                            } else {
                                format!("约 {} MB", t.approx_size_mb)
                            };
                            let meta_line = if t.latency_hint.trim().is_empty() {
                                size_text
                            } else {
                                format!("{size_text} · {}", t.latency_hint.trim())
                            };
                            ui.label(mono_meta(
                                meta_line,
                                type_scale::CAPTION,
                                tp.accent_secondary,
                            ));

                            if !t.strengths.trim().is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(t.strengths.trim())
                                        .size(scaled_px(type_scale::CAPTION))
                                        .color(tp.text_primary),
                                );
                            }
                            if !t.recommended_for.trim().is_empty() {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!("适用：{}", t.recommended_for.trim()))
                                        .size(scaled_px(type_scale::CAPTION))
                                        .color(tp.text_muted),
                                );
                            }
                        });

                    let click_resp = ui.interact(
                        frame_resp.response.rect,
                        ui.id().with(("rerank_tier_card", t.tier.as_str())),
                        Sense::click(),
                    );
                    if click_resp.hovered() && !locked {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if click_resp.clicked() && !locked {
                        *selected_tier = t.tier.clone();
                    }
                };

            if three_cols {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for t in &tiers {
                        ui.vertical(|ui| {
                            ui.set_min_width(col_w);
                            ui.set_max_width(col_w);
                            render_tier_tile(
                                ui,
                                t,
                                &mut state.reranker_selected_tier,
                                is_downloading,
                            );
                        });
                    }
                });
            } else {
                for t in &tiers {
                    render_tier_tile(ui, t, &mut state.reranker_selected_tier, is_downloading);
                    ui.add_space(6.0);
                }
            }
        }

        // 4. 实时下载进度条（下载中展开）
        if is_downloading {
            if let Some(d) = dl.as_ref() {
                ui.add_space(10.0);
                let pct = d.pct.min(100);
                let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
                let bytes_txt = if d.bytes_total > 0 {
                    format!(
                        "{} / {}",
                        format_bytes_human(d.bytes_downloaded),
                        format_bytes_human(d.bytes_total)
                    )
                } else {
                    format_bytes_human(d.bytes_downloaded)
                };
                let file_suffix = d
                    .current_file
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|f| format!(" · {f}"))
                    .unwrap_or_default();
                let dl_tier = d.active_tier.as_deref().unwrap_or("");
                let label_txt = format!("正在下载 {dl_tier}（{bytes_txt}{file_suffix}）");

                Frame::NONE
                    .fill(palette::mix_color(
                        tp.surface_2,
                        tp.accent_primary,
                        0.10,
                        224,
                    ))
                    .stroke(Stroke::new(
                        0.9_f32,
                        palette::with_alpha(tp.accent_primary, 155),
                    ))
                    .corner_radius(CornerRadius::same(tp.chip_radius().max(8)))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_min_width((card_inner_w - 24.0).max(200.0));
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&label_txt)
                                    .size(scaled_px(type_scale::CAPTION))
                                    .color(tp.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(mono_meta(
                                    format!("{pct}%"),
                                    type_scale::CAPTION,
                                    tp.accent_primary,
                                ));
                            });
                        });
                        ui.add_space(6.0);
                        let bar_w = (card_inner_w - 24.0).max(160.0);
                        let (track_r, _) = ui.allocate_exact_size(vec2(bar_w, 8.0), Sense::hover());
                        if ui.is_rect_visible(track_r) {
                            let p = ui.painter();
                            p.rect_filled(
                                track_r,
                                CornerRadius::same(4),
                                palette::with_alpha(tp.surface_0, 210),
                            );
                            let fill_w =
                                (track_r.width() * frac).max(if pct > 0 { 6.0 } else { 0.0 });
                            if fill_w > 0.5 {
                                let fill_r = egui::Rect::from_min_size(
                                    track_r.min,
                                    vec2(fill_w.min(track_r.width()), track_r.height()),
                                );
                                p.rect_filled(fill_r, CornerRadius::same(4), tp.accent_primary);
                            }
                            p.rect_stroke(
                                track_r,
                                CornerRadius::same(4),
                                Stroke::new(0.75_f32, palette::with_alpha(tp.border_glass, 145)),
                                StrokeKind::Inside,
                            );
                        }
                    });
            }
        }

        // 5. 操作区：左侧「国内镜像加速 (hf-mirror)」勾选框 + 右侧安装/取消/卸载按钮
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            let prev_mirror = state.reranker_use_mirror;
            ui.add_enabled_ui(!is_downloading, |ui| {
                crate::ui_kit::toggle_pill_switch(
                    ui,
                    &mut state.reranker_use_mirror,
                    "国内镜像加速 (hf-mirror)",
                    tp.accent_primary,
                );
            });
            if state.reranker_use_mirror != prev_mirror {
                state.reranker_mirror_touched = true;
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let picked: Option<&RerankerTierInfo> = tiers
                    .iter()
                    .find(|t| t.tier == state.reranker_selected_tier);

                if is_downloading {
                    let dl_tier = dl
                        .as_ref()
                        .and_then(|d| d.active_tier.as_deref())
                        .unwrap_or("");
                    let _ = action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        &format!("正在下载 {dl_tier}..."),
                        tp.text_muted,
                        false,
                        elapsed,
                    );
                    ui.add_space(6.0);
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "取消下载",
                        tp.semantic_warn,
                        false,
                        elapsed,
                    )
                    .clicked()
                        && !state.reranker_action_busy
                    {
                        state.reranker_action_busy = true;
                        act = Some(SetupWizardAction::CancelRerankerDownload);
                    }
                } else if !status_ok {
                    let _ =
                        action_pill_button(ui, None, "一键按需安装", tp.text_muted, false, elapsed);
                } else if let Some(p) = picked {
                    if p.tier == "off" {
                        let _ = action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            "当前选择仅用 P0 混合检索（免下载）",
                            tp.text_secondary,
                            false,
                            elapsed,
                        );
                    } else if p.installed {
                        let _ = action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            &format!("{} 已安装就绪", p.tier),
                            tp.semantic_ok,
                            false,
                            elapsed,
                        );
                        ui.add_space(6.0);
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            &format!("卸载 {}", p.tier),
                            tp.semantic_warn,
                            false,
                            elapsed,
                        )
                        .clicked()
                            && !state.reranker_action_busy
                        {
                            state.reranker_action_busy = true;
                            act = Some(SetupWizardAction::UninstallReranker {
                                tier: p.tier.clone(),
                            });
                        }
                    } else {
                        let btn_label = if state.reranker_action_busy {
                            "正在启动按需下载...".to_string()
                        } else {
                            format!("一键按需安装 {}（约 {} MB）", p.tier, p.approx_size_mb)
                        };
                        if action_pill_button(
                            ui,
                            Some(IconKind::Sparkles),
                            &btn_label,
                            tp.accent_primary,
                            true,
                            elapsed,
                        )
                        .clicked()
                            && !state.reranker_action_busy
                        {
                            state.reranker_action_busy = true;
                            state.last_reranker_poll = Instant::now();
                            act = Some(SetupWizardAction::InstallReranker {
                                tier: p.tier.clone(),
                                use_mirror: state.reranker_use_mirror,
                            });
                        }
                    }
                } else {
                    let _ =
                        action_pill_button(ui, None, "一键按需安装", tp.text_muted, false, elapsed);
                }
            });
        });

        // 6. 底部状态提示行
        ui.add_space(6.0);
        if let Some((msg, ok)) = &state.reranker_notice {
            let col = if *ok {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            ui.label(
                RichText::new(msg)
                    .size(scaled_px(type_scale::CAPTION))
                    .color(col),
            );
        } else if let Some(d) = dl.as_ref() {
            if d.state == "error" {
                let err_txt = d.error.as_deref().unwrap_or("网络异常");
                ui.label(
                    RichText::new(format!(
                        "上次下载未完成：{err_txt}。建议勾选「国内镜像加速 (hf-mirror)」后重试，或先跳过。"
                    ))
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.semantic_warn),
                );
            } else if d.state == "cancelled" {
                ui.label(
                    RichText::new(
                        "已取消上次下载并清理临时文件。需要时可重新点击「一键按需安装」。",
                    )
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_secondary),
                );
            } else {
                ui.label(
                    RichText::new(
                        "下载会在后台安全落盘到本地模型目录；你随时可以取消，也可以直接点下一步跳过，不会阻塞使用。",
                    )
                    .size(scaled_px(type_scale::CAPTION))
                    .color(tp.text_muted),
                );
            }
        } else {
            ui.label(
                RichText::new(
                    "下载会在后台安全落盘到本地模型目录；你随时可以取消，也可以直接点下一步跳过，不会阻塞使用。",
                )
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_muted),
            );
        }
    });

    act
}

/// 步骤 4：常用能力速配 & AuraBot 4 步 QQ 机器人向导一键直达。
fn render_step_quick_prefs(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let mut act = None;

    ui.label(bold_text(
        "常用能力速配与 AuraBot QQ 联动",
        type_scale::SUBTITLE,
        tp.text_primary,
    ));
    ui.add_space(4.0);
    ui.label(
        RichText::new("默认以安静不打扰为原则，下面两项常用设置先让你心里有数。")
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    ui.add_space(10.0);

    // 卡片 1：桌面提示音与语音播报 + 自主思考默认关闭说明
    block_card(ui, tp, Some(tp.accent_secondary), |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.0,
                IconKind::VoiceWave,
                tp.accent_secondary,
                elapsed,
            );
            ui.label(bold_text(
                "桌面提示音与语音播报",
                type_scale::BODY,
                tp.text_primary,
            ));
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(&state.notify_sound_hint)
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
        );

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(
                ui.painter(),
                ir.center(),
                15.0,
                IconKind::DualCoreShield,
                tp.semantic_ok,
                elapsed,
            );
            ui.label(bold_text(
                "自主思考 (Autonomy) 防打扰策略",
                type_scale::BODY,
                tp.text_primary,
            ));
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "默认保持关闭，绝不会在后台擅自发消息或消耗模型额度；如果你希望它定时巡检或主动提醒，可以随时打开。",
            )
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
        );
        ui.add_space(6.0);
        let prev = state.autonomy_enabled;
        toggle_pill_switch(
            ui,
            &mut state.autonomy_enabled,
            "开启自主思考（默认关闭）",
            tp.accent_primary,
        );
        if state.autonomy_enabled != prev {
            act = Some(SetupWizardAction::ToggleAutonomy(state.autonomy_enabled));
        }
    });

    ui.add_space(12.0);

    // 卡片 2：醒目直达 AuraBot 4 步 QQ 新手向导
    Frame::NONE
        .fill(palette::mix_color(tp.surface_2, tp.accent_highlight, 0.14, 232))
        .stroke(Stroke::new(1.2_f32, palette::with_alpha(tp.accent_highlight, 175)))
        .corner_radius(CornerRadius::same(if tp.use_chamfer { 5 } else { 12 }))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    18.0,
                    IconKind::Butterfly,
                    tp.accent_highlight,
                    elapsed,
                );
                ui.label(bold_text(
                    "需要接入 QQ 机器人？",
                    type_scale::SUBTITLE,
                    tp.text_primary,
                ));
                semantic_badge(ui, tp, "内置 4 步 QQ 向导", tp.accent_highlight);
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "AgentSoul 已深度融合 AuraBot 原生工坊，支持 SnowLuma 扫码接入、主人 QQ 安全隔离与群聊防刷屏策略。点下面按钮即可直接跳转并展开 4 步 QQ 新手向导。",
                )
                .size(scaled_px(type_scale::CAPTION))
                .color(tp.text_secondary),
            );
            ui.add_space(10.0);
            if action_pill_button(
                ui,
                Some(IconKind::Butterfly),
                "打开 AuraBot 4 步 QQ 向导",
                tp.accent_highlight,
                true,
                elapsed,
            )
            .clicked()
            {
                act = Some(SetupWizardAction::JumpToAurabotWizard);
            }
        });

    act
}

/// 步骤 5：准备就绪，自检清单 + 3 条一键体验首句对话模板。
fn render_step_ready_chat(
    ui: &mut Ui,
    tp: &ThemePalette,
    state: &mut SetupWizardState,
    elapsed: f32,
) -> Option<SetupWizardAction> {
    let mut act = None;

    ui.label(bold_text(
        "一切准备就绪，开始你的第一句对话",
        type_scale::SUBTITLE,
        tp.text_primary,
    ));
    ui.add_space(4.0);
    ui.label(
        RichText::new("快速核对一下当前状态，也可以直接点下面任意体验句立刻聊起来。")
            .size(scaled_px(type_scale::CAPTION))
            .color(tp.text_secondary),
    );
    ui.add_space(10.0);

    // 自检清单卡片
    let model_ok = state.is_model_ready();
    let index_ok = state.is_index_ready();
    let index_running =
        state.index_sync_requesting || state.index_status.as_ref().is_some_and(|st| st.running);

    block_card(ui, tp, Some(tp.semantic_ok), |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(bold_text("配置自检清单", type_scale::BODY, tp.text_primary));
        ui.add_space(8.0);

        let (rerank_detail, rerank_ok) = if state.is_reranker_downloading() {
            let pct = state
                .reranker_status
                .as_ref()
                .and_then(|s| s.download.as_ref())
                .map(|d| d.pct.min(100))
                .unwrap_or(0);
            (
                format!("精排模型后台按需下载中 ({pct}%)，不会阻塞对话"),
                false,
            )
        } else if let Some(st) = state.reranker_status.as_ref().filter(|s| s.ok) {
            if let Some(active) = st
                .active_installed_tier
                .as_deref()
                .filter(|t| !t.trim().is_empty() && *t != "off")
            {
                (format!("本机 Cross-Encoder 精排已就绪 ({active})"), true)
            } else {
                (
                    "已启用内置 ECHO v3.0 四路检索（无需额外下载，随时可回第 3 步加装精排）"
                        .to_string(),
                    true,
                )
            }
        } else {
            (
                "尚未完成本机硬件与精排探测（可回第 3 步刷新，不阻塞核心对话）".to_string(),
                false,
            )
        };

        let rows: [(&str, String, bool); 5] = [
            (
                "视觉主题",
                format!("已选定 {}", state.selected_theme.display_name()),
                true,
            ),
            (
                "AI 大模型",
                if model_ok {
                    if state.keyless {
                        format!(
                            "本地免 Key 已配置 ({})",
                            if state.model.trim().is_empty() {
                                "Ollama"
                            } else {
                                state.model.trim()
                            }
                        )
                    } else {
                        let m = if !state.active_model_summary.trim().is_empty() {
                            state.active_model_summary.trim()
                        } else if !state.model.trim().is_empty() {
                            state.model.trim()
                        } else {
                            "默认模型"
                        };
                        format!("已接通 ({m})")
                    }
                } else if state.keyless {
                    "已选本地免 Key 预设但尚未测试保存（请回第 2 步点测试并保存）".to_string()
                } else {
                    "尚未填写并保存 API Key（可返回第 2 步配置，或稍后在「设置」中补填）"
                        .to_string()
                },
                model_ok,
            ),
            (
                "记忆索引",
                if index_running {
                    "后台同步建索引进行中，完成后将自动转绿".to_string()
                } else if index_ok {
                    if let Some(st) = &state.index_status {
                        if st.db_exists {
                            format!("ECHO 索引已就绪 ({})", format_bytes_human(st.db_bytes))
                        } else {
                            format!("已入库 {} 条会话", state.v4_sessions)
                        }
                    } else {
                        format!("已入库 {} 条会话", state.v4_sessions)
                    }
                } else {
                    "暂未建立（随时可在「记忆」页或重新打开新手向导一键同步）".to_string()
                },
                index_ok,
            ),
            ("记忆精排", rerank_detail, rerank_ok),
            (
                "v3.0 引擎",
                "ECHO 反射弧记忆总线 + 换气 3 步无损指针就绪（Darwin 判官默认手动触发）"
                    .to_string(),
                true,
            ),
        ];

        for (label, detail, ok) in rows {
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ir.center(),
                    13.0,
                    if ok { IconKind::Check } else { IconKind::Warn },
                    if ok { tp.semantic_ok } else { tp.semantic_warn },
                    elapsed,
                );
                ui.label(bold_text(label, type_scale::CAPTION, tp.text_primary));
                ui.label(
                    RichText::new(detail)
                        .size(scaled_px(type_scale::CAPTION))
                        .color(if ok {
                            tp.text_secondary
                        } else {
                            tp.semantic_warn
                        }),
                );
            });
            ui.add_space(4.0);
        }
    });

    ui.add_space(12.0);
    ui.label(bold_text(
        "选一句直接开始体验",
        type_scale::BODY,
        tp.text_primary,
    ));
    ui.add_space(6.0);

    for tpl in STARTER_PROMPTS {
        let card_h = 54.0;
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), card_h), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let cr = CornerRadius::same(tp.chip_radius().max(9));
            let fill = if resp.hovered() {
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.18, 236)
            } else {
                palette::mix_color(tp.surface_1, tp.accent_primary, 0.06, 218)
            };
            let bd = if resp.hovered() {
                tp.accent_primary
            } else {
                palette::with_alpha(tp.border_glass, 138)
            };
            p.rect_filled(rect, cr, fill);
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, bd), StrokeKind::Inside);

            paint_icon(
                p,
                pos2(rect.left() + 20.0, rect.center().y),
                16.0,
                tpl.icon,
                tp.accent_primary,
                elapsed,
            );

            let title_g = p.layout_no_wrap(
                tpl.title.to_string(),
                FontId::proportional(scaled_px(type_scale::BODY)),
                tp.text_primary,
            );
            let sub_g = p.layout_no_wrap(
                tpl.subtitle.to_string(),
                FontId::proportional(scaled_px(type_scale::CAPTION)),
                tp.text_secondary,
            );
            p.galley(
                pos2(rect.left() + 38.0, rect.top() + 9.0),
                title_g,
                tp.text_primary,
            );
            p.galley(
                pos2(rect.left() + 38.0, rect.top() + 30.0),
                sub_g,
                tp.text_secondary,
            );
            paint_icon(
                p,
                pos2(rect.right() - 18.0, rect.center().y),
                13.0,
                IconKind::ChevronRight,
                tp.accent_primary,
                elapsed,
            );
        }
        if resp.clicked() {
            act = Some(SetupWizardAction::FinishAndSendPrompt(
                tpl.prompt.to_string(),
            ));
        }
        ui.add_space(6.0);
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if action_pill_button(
            ui,
            Some(IconKind::Play),
            "完成引导，直接进入对话",
            tp.accent_secondary,
            false,
            elapsed,
        )
        .clicked()
        {
            act = Some(SetupWizardAction::FinishOnly);
        }
    });

    act
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::{load_setup_wizard_completed, save_setup_wizard_completed};
    use crate::models::{HarnessHostItem, SetupLlmSummary};
    use crate::theme::{apply_theme_for, set_active_theme};
    use crate::ui_kit::check_text_no_tofu_symbols;
    use egui::Rect;

    #[test]
    fn setup_wizard_five_step_state_flow_and_presets() {
        let mut st = SetupWizardState::new(ThemeId::AbyssalBiolume);
        assert!(!st.open);
        assert_eq!(st.step, SetupWizardStep::Theme);

        // 1. 打开并校验 5 步前进与后退闭环
        st.open_at(SetupWizardStep::Theme, ThemeId::HorizonVoid);
        assert!(st.open);
        assert_eq!(st.selected_theme, ThemeId::HorizonVoid);

        for expected in [
            SetupWizardStep::Model,
            SetupWizardStep::HostsIndex,
            SetupWizardStep::QuickPrefs,
            SetupWizardStep::ReadyChat,
            SetupWizardStep::ReadyChat, // 末步不越界
        ] {
            st.step = st.step.next();
            assert_eq!(st.step, expected);
        }
        for expected in [
            SetupWizardStep::QuickPrefs,
            SetupWizardStep::HostsIndex,
            SetupWizardStep::Model,
            SetupWizardStep::Theme,
            SetupWizardStep::Theme, // 首步不下溢
        ] {
            st.step = st.step.prev();
            assert_eq!(st.step, expected);
        }

        // 2. 切换供应商预设自动填充 Base URL / 协议 / 推荐模型（仅切预设未保存/未连通绝不假绿）
        st.select_provider_preset("ollama");
        assert!(st.keyless);
        assert!(
            !st.is_model_ready(),
            "仅切换本地免 Key 预设未保存或未连通测试前绝不能标绿"
        );
        assert_eq!(st.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(st.protocol, "openai");

        st.select_provider_preset("anthropic");
        assert!(!st.keyless);
        assert_eq!(st.protocol, "anthropic");
        assert_eq!(st.base_url, "https://api.anthropic.com");

        // 3. 消费 ProbeModels 与 IndexStatus 事件
        st.probe_busy = true;
        st.apply_ext_event(&ApiExtEvent::ProbeModels(Ok(json!({
            "ok": true,
            "models": [
                { "id": "claude-sonnet-4-5" },
                "claude-haiku-4-5"
            ]
        }))));
        assert!(!st.probe_busy);
        assert_eq!(st.probe_ok, Some(true));
        assert_eq!(
            st.probed_models,
            vec![
                "claude-sonnet-4-5".to_string(),
                "claude-haiku-4-5".to_string()
            ]
        );
        assert!(st.is_model_ready());

        st.apply_ext_event(&ApiExtEvent::IndexStatus(Ok(IndexSyncStatusResponse {
            ok: true,
            running: false,
            runs: 2,
            db_exists: true,
            db_bytes: 2 * 1024 * 1024,
            last_summary: Some("已索引 18 个会话".to_string()),
            ..Default::default()
        })));
        assert!(st.is_index_ready());

        // 4. 关闭向导时清空临时密钥缓冲
        st.api_key_input = "sk-temporary-test".to_string();
        st.show_api_key = true;
        st.close();
        assert!(!st.open);
        assert!(st.api_key_input.is_empty());
        assert!(!st.show_api_key);
    }

    #[test]
    fn setup_wizard_auto_open_respects_existing_users_and_prefs() {
        // 1. 全新未配 Key 且 Core 在线 -> 应温和弹出
        let fresh_status = SetupStatusResponse {
            ok: true,
            completed: false,
            llm: Some(SetupLlmSummary {
                configured: false,
                keyless: false,
                has_key: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(should_auto_open_setup_wizard(
            None,
            true,
            &fresh_status,
            false
        ));

        // 2. Core 尚未在线 -> 绝不弹窗
        assert!(!should_auto_open_setup_wizard(
            None,
            false,
            &fresh_status,
            false
        ));

        // 3. 本地已标记完成 -> 绝不弹窗
        assert!(!should_auto_open_setup_wizard(
            Some(true),
            true,
            &fresh_status,
            false
        ));

        // 4. 老用户已配好 API Key（即便 setup_status.completed == false）-> 绝不强行弹窗！
        let existing_key_user = SetupStatusResponse {
            ok: true,
            completed: false,
            llm: Some(SetupLlmSummary {
                configured: true,
                keyless: false,
                has_key: true,
                provider: Some("deepseek".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!should_auto_open_setup_wizard(
            None,
            true,
            &existing_key_user,
            false
        ));

        // 5. 本地免 Key 老用户 -> 绝不强行弹窗！
        let keyless_user = SetupStatusResponse {
            ok: true,
            completed: false,
            llm: Some(SetupLlmSummary {
                configured: true,
                keyless: true,
                has_key: false,
                provider: Some("ollama".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(!should_auto_open_setup_wizard(
            None,
            true,
            &keyless_user,
            false
        ));

        // 6. 同次启动已弹过一次 -> 绝不重复弹出
        assert!(!should_auto_open_setup_wizard(
            None,
            true,
            &fresh_status,
            true
        ));

        // 7. 验证 lifecycle 持久化读写与向后兼容（保留旧字段）
        let tmp_dir = std::env::temp_dir().join(format!(
            "as_setup_wizard_prefs_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);
        assert_eq!(load_setup_wizard_completed(&tmp_dir), None);
        save_setup_wizard_completed(&tmp_dir, true).expect("保存向导完成态应成功");
        assert_eq!(load_setup_wizard_completed(&tmp_dir), Some(true));
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn setup_wizard_headless_render_wide_narrow_and_no_tofu() {
        // 1. 全部静态文案、主题卡、供应商预设与对话模板必须 100% 通过零豆腐块检查
        for label in SETUP_WIZARD_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "新手向导静态文案含易乱码符号: {label}"
            );
        }
        assert_eq!(FEATURED_THEMES[0].id, ThemeId::IonTide);
        assert_eq!(FEATURED_THEMES[0].id, ThemeId::default());
        for card in FEATURED_THEMES {
            assert!(check_text_no_tofu_symbols(card.title));
            assert!(check_text_no_tofu_symbols(card.badge));
            assert!(check_text_no_tofu_symbols(card.desc));
        }
        for preset in WIZARD_PROVIDER_PRESETS {
            assert!(check_text_no_tofu_symbols(preset.label));
            assert!(check_text_no_tofu_symbols(preset.hint));
        }
        for tpl in STARTER_PROMPTS {
            assert!(check_text_no_tofu_symbols(tpl.title));
            assert!(check_text_no_tofu_symbols(tpl.subtitle));
            assert!(check_text_no_tofu_symbols(tpl.prompt));
        }

        // 2. 宽屏 (1280x800) 与窄屏 (760x620) × 深色/浅色主题 × 5 步无头渲染验证
        let harnesses = HarnessesResponse {
            ok: true,
            total: 3,
            installed_count: 2,
            connected_count: 1,
            harnesses: vec![
                HarnessHostItem {
                    id: "dsh".to_string(),
                    name: "DSH".to_string(),
                    installed: true,
                    connected: true,
                    ..Default::default()
                },
                HarnessHostItem {
                    id: "antigravity".to_string(),
                    name: "Antigravity".to_string(),
                    installed: true,
                    connected: false,
                    ..Default::default()
                },
                HarnessHostItem {
                    id: "claude-code".to_string(),
                    name: "Claude Code".to_string(),
                    installed: false,
                    connected: false,
                    ..Default::default()
                },
            ],
        };

        let prev_theme = crate::theme::active_theme();
        for theme in [ThemeId::AbyssalBiolume, ThemeId::NeoCeladonEditorial] {
            set_active_theme(theme);
            for (w, h) in [(1280.0_f32, 800.0_f32), (760.0_f32, 620.0_f32)] {
                let ctx = egui::Context::default();
                apply_theme_for(&ctx, theme);
                let mut st = SetupWizardState::new(theme);
                st.open_at(SetupWizardStep::Theme, theme);
                st.probed_models =
                    vec!["deepseek-chat".to_string(), "deepseek-reasoner".to_string()];

                for step in SetupWizardStep::ALL {
                    st.step = step;
                    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
                    let raw = egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    };
                    let out = ctx.run(raw, |ctx| {
                        let _ = render_setup_wizard_modal(ctx, &mut st, Some(&harnesses), 1.2);
                    });
                    assert!(
                        !out.shapes.is_empty(),
                        "向导步骤 {:?} 在 {w}x{h} 主题 {:?} 下无头渲染应生成有效图元",
                        step,
                        theme
                    );
                }
            }
        }
        set_active_theme(prev_theme);
    }

    #[test]
    fn setup_wizard_reranker_state_polling_and_headless_render() {
        use crate::api::{
            RerankerActionResponse, RerankerDownloadProgress, RerankerHardwareProfile,
            RerankerRecommendation, RerankerStatusResponse, RerankerTierInfo,
        };

        let mut st = SetupWizardState::new(ThemeId::AbyssalBiolume);
        st.open_at(SetupWizardStep::HostsIndex, ThemeId::AbyssalBiolume);
        assert!(!st.is_reranker_downloading());
        assert!(!st.should_poll_reranker_status());

        let mock_status = RerankerStatusResponse {
            ok: true,
            hardware: Some(RerankerHardwareProfile {
                cpu_cores: 16,
                total_ram_gb: 32.0,
                has_discrete_gpu: true,
                gpu_name: Some("RTX 4060".to_string()),
                gpu_vram_mb: 8192,
                summary: "16 核 CPU · 32 GB 内存 · 8 GB 独显".to_string(),
                ..Default::default()
            }),
            recommendation: Some(RerankerRecommendation {
                recommended_tier: "v2-m3".to_string(),
                tier: "v2-m3".to_string(),
                model_id: Some("BAAI/bge-reranker-v2-m3".to_string()),
                execution_mode: "gpu-with-cpu-fallback".to_string(),
                headline: "推荐安装最强精排档 · bge-reranker-v2-m3".to_string(),
                reason: "检测到 8 GB 独立显卡，推荐使用 bge-reranker-v2-m3。".to_string(),
                summary: "16 核 CPU · 32 GB 内存 · 8 GB 独显".to_string(),
            }),
            tiers: vec![
                RerankerTierInfo {
                    tier: "v2-m3".to_string(),
                    model_id: Some("BAAI/bge-reranker-v2-m3".to_string()),
                    display_name: "最强精排 · bge-reranker-v2-m3".to_string(),
                    approx_size_mb: 550,
                    latency_hint: "GPU 15-35 ms".to_string(),
                    recommended_for: "4 GB+ 独显".to_string(),
                    strengths: "中英多语与长文本精排最强".to_string(),
                    recommended: true,
                    installed: false,
                    ..Default::default()
                },
                RerankerTierInfo {
                    tier: "base".to_string(),
                    model_id: Some("BAAI/bge-reranker-base".to_string()),
                    display_name: "轻量省电 · bge-reranker-base".to_string(),
                    approx_size_mb: 280,
                    latency_hint: "纯 CPU 50-90 ms".to_string(),
                    recommended_for: "8 GB+ 内存常规电脑".to_string(),
                    strengths: "体积减半，纯 CPU 流畅".to_string(),
                    recommended: false,
                    installed: false,
                    ..Default::default()
                },
                RerankerTierInfo {
                    tier: "off".to_string(),
                    model_id: None,
                    display_name: "暂不安装 · 仅用 P0 混合检索".to_string(),
                    approx_size_mb: 0,
                    latency_hint: "< 30 ms".to_string(),
                    recommended_for: "内存 < 8 GB 或零下载环境".to_string(),
                    strengths: "零模型下载、零显存占用".to_string(),
                    recommended: false,
                    installed: true,
                    ..Default::default()
                },
            ],
            installed_tiers: vec![],
            active_installed_tier: Some("off".to_string()),
            download: Some(RerankerDownloadProgress {
                state: "idle".to_string(),
                use_mirror: true,
                ..Default::default()
            }),
            mirror_default: Some(true),
            ..Default::default()
        };

        let toast = st.apply_api_event(&ApiEvent::RerankerStatus {
            force_refresh: true,
            result: Ok(mock_status),
        });
        assert!(toast.is_some());
        assert_eq!(st.reranker_selected_tier, "v2-m3");
        assert!(st.reranker_use_mirror);

        // 启动下载 -> 进入 downloading 且满足 1.5s 轮询判定
        let dl_progress = RerankerDownloadProgress {
            state: "downloading".to_string(),
            active_tier: Some("v2-m3".to_string()),
            use_mirror: true,
            current_file: Some("model_quantized.onnx".to_string()),
            files_completed: 0,
            files_total: 3,
            bytes_downloaded: 120 * 1024 * 1024,
            bytes_total: 550 * 1024 * 1024,
            pct: 22,
            ..Default::default()
        };
        let _ = st.apply_api_event(&ApiEvent::RerankerInstall {
            tier: "v2-m3".to_string(),
            use_mirror: true,
            result: Ok(RerankerActionResponse {
                ok: true,
                accepted: true,
                tier: Some("v2-m3".to_string()),
                use_mirror: Some(true),
                download: Some(dl_progress),
                ..Default::default()
            }),
        });
        assert!(st.is_reranker_downloading());
        assert!(!st.should_poll_reranker_status()); // 刚触发未满 1.5s
        st.last_reranker_poll = Instant::now() - Duration::from_millis(1600);
        assert!(st.should_poll_reranker_status()); // 超过 1.5s 触发一次轮询
        assert!(!st.should_poll_reranker_status()); // 立刻再次判定应节流

        // 无头渲染含三档卡片与实时下载进度条（宽屏 + 窄屏）
        for (w, h) in [(1280.0_f32, 800.0_f32), (760.0_f32, 620.0_f32)] {
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, ThemeId::AbyssalBiolume);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                let _ = render_setup_wizard_modal(ctx, &mut st, None, 2.0);
            });
            assert!(!out.shapes.is_empty());
        }

        // 取消 + 卸载事件闭环
        let _ = st.apply_api_event(&ApiEvent::RerankerCancel(Ok(RerankerActionResponse {
            ok: true,
            cancelled: true,
            download: Some(RerankerDownloadProgress {
                state: "cancelled".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        })));
        assert!(!st.is_reranker_downloading());

        let _ = st.apply_api_event(&ApiEvent::RerankerUninstall {
            tier: "v2-m3".to_string(),
            result: Ok(RerankerActionResponse {
                ok: true,
                removed: true,
                tier: Some("v2-m3".to_string()),
                installed_tiers: Some(vec![]),
                download: Some(RerankerDownloadProgress {
                    state: "idle".to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        });
        assert_eq!(
            st.reranker_status
                .as_ref()
                .and_then(|s| s.active_installed_tier.as_deref()),
            Some("off")
        );
    }

    #[test]
    fn setup_wizard_flagship_embedder_hint_and_polling_render() {
        use crate::models::{
            EchoEmbedderActionResponse, EchoEmbedderDownloadState, EchoEmbedderHardwareView,
            EchoEmbedderStatusResponse, EchoEmbedderTierView,
        };

        let mut st = SetupWizardState::new(ThemeId::AbyssalBiolume);
        st.open_at(SetupWizardStep::HostsIndex, ThemeId::AbyssalBiolume);
        assert!(!st.is_embedder_downloading());

        let mock_emb = EchoEmbedderStatusResponse {
            ok: true,
            active_tier: "bge-small-zh".to_string(),
            effective_search_tier: "bge-small-zh".to_string(),
            recommended_tier: "qwen3-0.6b".to_string(),
            hardware: Some(EchoEmbedderHardwareView {
                gpu_name: Some("NVIDIA RTX".to_string()),
                has_discrete_gpu: true,
                total_ram_gb: 24.0,
            }),
            tiers: vec![
                EchoEmbedderTierView {
                    tier: "bge-small-zh".to_string(),
                    model_id: "BAAI/bge-small-zh-v1.5".to_string(),
                    display_name: "出厂轻量 · bge-small-zh (512d)".to_string(),
                    dimension: 512,
                    approx_size_mb: 24,
                    installed: true,
                    active: true,
                    bundled: true,
                    window_count: 477949,
                    coverage_pct: 100.0,
                },
                EchoEmbedderTierView {
                    tier: "qwen3-0.6b".to_string(),
                    model_id: "onnx-community/Qwen3-Embedding-0.6B-ONNX".to_string(),
                    display_name: "高配旗舰 · Qwen3-Embedding-0.6B (1024d)".to_string(),
                    dimension: 1024,
                    approx_size_mb: 596,
                    installed: false,
                    active: false,
                    bundled: false,
                    window_count: 0,
                    coverage_pct: 0.0,
                },
            ],
            ..Default::default()
        };
        let _ = st.apply_api_event(&ApiEvent::EchoEmbedderStatus(Ok(mock_emb)));
        assert!(!st.is_embedder_downloading());

        let _ = st.apply_api_event(&ApiEvent::EchoEmbedderInstall {
            tier: "qwen3-0.6b".to_string(),
            use_mirror: true,
            result: Ok(EchoEmbedderActionResponse {
                ok: true,
                tier: Some("qwen3-0.6b".to_string()),
                download: Some(EchoEmbedderDownloadState {
                    state: "downloading".to_string(),
                    active_tier: Some("qwen3-0.6b".to_string()),
                    pct: 36,
                    bytes_downloaded: 220 * 1024 * 1024,
                    bytes_total: 596 * 1024 * 1024,
                    error: None,
                }),
                ..Default::default()
            }),
        });
        assert!(st.is_embedder_downloading());
        st.last_embedder_poll = Instant::now() - Duration::from_millis(1600);
        assert!(st.should_poll_embedder_status());
        assert!(!st.should_poll_embedder_status());

        for theme in [ThemeId::AbyssalBiolume, ThemeId::NeoCeladonEditorial] {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                let _ = render_setup_wizard_modal(ctx, &mut st, None, 1.5);
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::AbyssalBiolume);
    }

    #[test]
    fn setup_wizard_humanizes_auth_and_connectivity_errors_without_jargon() {
        let auth1 = humanize_onboarding_error(
            "页面会内联注入；脚本请读 <dataDir>/token.txt 放到 X-Soul-Token 头里",
        );
        assert!(!auth1.contains("X-Soul-Token"));
        assert!(!auth1.contains("token.txt"));
        assert!(auth1.contains("安全凭证"));

        let auth2 = humanize_onboarding_error(
            "该接口需要宿主鉴权 token（请通过 X-Soul-Token 或 Authorization: Bearer 提供）",
        );
        assert!(!auth2.contains("X-Soul-Token"));
        assert!(auth2.contains("安全凭证"));

        let bad_key = humanize_onboarding_error("HTTP 401 Unauthorized: invalid_api_key");
        assert!(bad_key.contains("API Key"));

        let conn_err = humanize_onboarding_error("tcp connect failed: ECONNREFUSED 127.0.0.1:11434");
        assert!(conn_err.contains("无法连接"));

        assert!(WIZARD_PROVIDER_PRESETS
            .iter()
            .any(|p| p.id == "qengine-zhixin" && p.keyless));
    }
}
