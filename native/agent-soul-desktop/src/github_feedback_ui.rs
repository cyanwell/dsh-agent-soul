//! AgentSoulNative v2.6.0 桌面端「社区反馈 / 提 Issue」协作弹窗模块 (`github_feedback_ui.rs`)。
//!
//! 对接后端 `/api/github/*` 协作引擎：
//! - `GET  /api/github/status`       探测本机 `gh` CLI 安装、版本与 OAuth 登录态；
//! - `POST /api/github/install-hint` 获取平台一键安装命令与授权指引；
//! - `POST /api/github/auth-login`   安全唤起 `gh auth login --web` 浏览器官方 OAuth；
//! - `POST /api/github/diagnostics`  采集并强制过双重隐私门禁脱敏的系统诊断快照；
//! - `POST /api/github/issue`        通过 `gh CLI` 一键创建 Issue，未登录/未安装时优雅降级为脱敏 Web 预填链接。
//!
//! 提交分两步（预览即提交）：先 `dryRun` 拿到服务端脱敏、附诊断之后的最终全文和 `contentHash`，
//! 用户核对后再带 `contentHash` 确认，服务端原样提交那一份。输入改动后预览作废，要重新预览。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::api::{
    stage_github_feedback_request_extras, GithubFeedbackAttachmentPayload,
    GithubFeedbackRequestExtras,
};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, palette, scaled_px, type_scale};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, modal_pop_anim_capped, mono_meta,
    paint_icon, semantic_badge, status_beacon, toggle_pill_switch, IconKind,
};
use crate::ui_motion;
use base64::Engine as _;
use egui::{
    vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, Layout, Margin, Order,
    RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui,
};
use serde_json::Value;

/// 社区反馈弹窗附件安全上限（与后端严格一致）。
pub const MAX_FEEDBACK_ATTACHMENTS: usize = 6;
pub const MAX_FEEDBACK_ATTACHMENT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_FEEDBACK_ATTACHMENTS_TOTAL_BYTES: usize = 8 * 1024 * 1024;

/// 供 `--self-check` 零豆腐块审计的社区反馈弹窗静态中文文案清单。
#[allow(dead_code)]
pub const GITHUB_FEEDBACK_UI_LABELS: &[&str] = &[
    "社区反馈与提交 Issue",
    "零命令行门槛 · 强制双重隐私脱敏 · 支持 gh CLI 直提或浏览器预填",
    "GitHub CLI (gh) 连接态",
    "GitHub CLI 已就绪",
    "未检测到 GitHub CLI (gh)",
    "GitHub CLI 已安装 · 待授权登录",
    "刷新状态",
    "一键复制安装命令",
    "一键浏览器 OAuth 授权",
    "提交方式",
    "提交 Issue",
    "一键提 PR",
    "PR 目标目录（可选）",
    "仅允许安全贡献目录 · 禁止改动工作流与钩子",
    "反馈分类",
    "Bug 反馈",
    "功能许愿",
    "主题建议",
    "使用疑问",
    "反馈标题",
    "问题描述与复现步骤",
    "附件与截图（拖拽或选取）",
    "将截图、日志、补丁或压缩包拖拽至此",
    "松开鼠标即可添加附件（提交前自动剥离 EXIF 并脱敏）",
    "选择本地文件",
    "添加路径",
    "清空附件",
    "图片",
    "文本",
    "补丁",
    "压缩包",
    "EXIF 已剥离",
    "已脱敏",
    "待脱敏核验",
    "提交前自动剥离 EXIF",
    "移除",
    "附带脱敏系统诊断快照",
    "刷新诊断快照",
    "复制诊断快照",
    "隐私门禁已核验 · 零密钥/零私人路径",
    "隐私门禁待复核 · 请先刷新脱敏快照",
    "展开脱敏诊断预览",
    "收起脱敏诊断预览",
    "通过 gh CLI 一键创建 Issue",
    "通过 gh CLI 一键创建 PR",
    "生成脱敏预填 Issue 链接",
    "生成脱敏 PR 引导链接",
    "预览最终内容",
    "生成预览中...",
    "确认提交（与预览一致）",
    "确认生成预填链接（与预览一致）",
    "最终提交内容预览",
    "内容已修改，需重新预览",
    "提交中...",
    "Issue 已创建",
    "PR 已创建",
    "打开已创建 Issue",
    "打开已创建 PR",
    "打开脱敏预填提交页",
    "打开脱敏 PR 引导页",
    "复制链接",
    "取消 (Esc)",
    "关闭",
];

/// 社区协作提交模式：提交 Issue 或 一键提 PR。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeedbackSubmitMode {
    #[default]
    Issue,
    PullRequest,
}

impl FeedbackSubmitMode {
    pub const ALL: [Self; 2] = [Self::Issue, Self::PullRequest];

    pub fn api_key(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::PullRequest => "pr",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Issue => "提交 Issue",
            Self::PullRequest => "一键提 PR",
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Issue => tp.accent_primary,
            Self::PullRequest => tp.accent_highlight,
        }
    }
}

/// 附件类型分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Image,
    Text,
    Patch,
    Archive,
}

impl AttachmentKind {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Image => "图片",
            Self::Text => "文本",
            Self::Patch => "补丁",
            Self::Archive => "压缩包",
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Image => tp.accent_highlight,
            Self::Text => tp.accent_secondary,
            Self::Patch => tp.accent_primary,
            Self::Archive => tp.semantic_warn,
        }
    }
}

/// 单个待上传的社区反馈 / PR 附件（已在本地做体积与扩展名预检，服务端再执行魔数/EXIF/脱敏门禁）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackAttachment {
    pub name: String,
    pub mime: String,
    pub kind: AttachmentKind,
    pub size_bytes: usize,
    pub content_base64: String,
    pub local_hash: u64,
    pub exif_stripped: Option<bool>,
    pub blocked_secrets: usize,
    pub audited: bool,
}

fn classify_attachment_ext(ext: &str) -> Option<(AttachmentKind, &'static str)> {
    match ext {
        "png" => Some((AttachmentKind::Image, "image/png")),
        "jpg" | "jpeg" => Some((AttachmentKind::Image, "image/jpeg")),
        "webp" => Some((AttachmentKind::Image, "image/webp")),
        "txt" => Some((AttachmentKind::Text, "text/plain")),
        "log" => Some((AttachmentKind::Text, "text/plain")),
        "md" => Some((AttachmentKind::Text, "text/markdown")),
        "json" => Some((AttachmentKind::Text, "application/json")),
        "svg" => Some((AttachmentKind::Text, "image/svg+xml")),
        "patch" => Some((AttachmentKind::Patch, "text/x-patch")),
        "diff" => Some((AttachmentKind::Patch, "text/x-diff")),
        "zip" => Some((AttachmentKind::Archive, "application/zip")),
        _ => None,
    }
}

fn format_bytes_human(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn hash_bytes_fast(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.len().hash(&mut h);
    bytes.hash(&mut h);
    h.finish()
}

/// 反馈 Issue 分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IssueCategory {
    #[default]
    Bug,
    Feature,
    Theme,
    Question,
}

impl IssueCategory {
    pub const ALL: [Self; 4] = [Self::Bug, Self::Feature, Self::Theme, Self::Question];

    pub fn api_key(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Feature => "feature",
            Self::Theme => "theme",
            Self::Question => "question",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Bug => "Bug 反馈",
            Self::Feature => "功能许愿",
            Self::Theme => "主题建议",
            Self::Question => "使用疑问",
        }
    }

    pub fn title_prefix(self) -> &'static str {
        match self {
            Self::Bug => "[Bug]",
            Self::Feature => "[Feature]",
            Self::Theme => "[Theme]",
            Self::Question => "[Question]",
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Bug => tp.semantic_err,
            Self::Feature => tp.accent_primary,
            Self::Theme => tp.accent_highlight,
            Self::Question => tp.accent_secondary,
        }
    }
}

/// 服务端 `dryRun` 返回的最终提交内容（脱敏、附诊断之后的全文）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuePreview {
    pub title: String,
    pub body: String,
    /// 服务端给的 `contentHash`；旧服务端没有这个字段时为 `None`（确认时退回旧的按字段提交）。
    pub content_hash: Option<String>,
    pub blocked_secrets: usize,
    /// 发起预览时的输入指纹（分类、标题、正文、是否附诊断）；输入一改，这份预览就不能再确认。
    pub input_fingerprint: u64,
    /// 本地过期时间，比服务端的有效期略早，避免确认时才发现服务端已经过期。
    pub expires_at: Instant,
}

/// 社区反馈弹窗状态机（由主应用持有，后端异步响应直接回填）。
#[derive(Debug, Clone)]
pub struct GithubFeedbackState {
    pub open: bool,
    pub gh_installed: bool,
    pub gh_authenticated: bool,
    pub gh_version: String,
    pub gh_account: String,
    pub install_cmd: String,
    pub submit_mode: FeedbackSubmitMode,
    pub pr_target_path: String,
    pub category: IssueCategory,
    pub title: String,
    pub body: String,
    pub attachments: Vec<FeedbackAttachment>,
    pub attachment_path_input: String,
    pub include_diagnostics: bool,
    pub diagnostics_preview: String,
    pub diagnostics_clean: bool,
    pub diagnostics_blocked_secrets: usize,
    pub busy: bool,
    pub submitting: bool,
    pub notice: Option<(String, bool)>,
    pub last_issue_url: Option<String>,
    pub last_pr_url: Option<String>,
    pub last_prefill_url: Option<String>,
    // 扩展辅助展示字段
    pub diagnostics_expanded: bool,
    pub diagnostics_redacted_privacy: usize,
    pub repo: String,
    /// 最近一次预览（确认提交时带它的 `contentHash`）。
    pub preview: Option<IssuePreview>,
    /// 预览请求进行中。
    pub previewing: bool,
    /// 预览请求发出时的输入指纹，响应回来时记进 `IssuePreview`。
    pub preview_request_fp: Option<u64>,
    /// 后台本地文件选择器结果缓冲（不阻塞 60FPS UI 线程）。
    picker_result: Arc<Mutex<Option<Result<Vec<PathBuf>, String>>>>,
    picker_running: Arc<AtomicBool>,
}

impl Default for GithubFeedbackState {
    fn default() -> Self {
        Self {
            open: false,
            gh_installed: false,
            gh_authenticated: false,
            gh_version: String::new(),
            gh_account: String::new(),
            install_cmd: "winget install --id GitHub.cli -e".to_string(),
            submit_mode: FeedbackSubmitMode::Issue,
            pr_target_path: String::new(),
            category: IssueCategory::Bug,
            title: String::new(),
            body: String::new(),
            attachments: Vec::new(),
            attachment_path_input: String::new(),
            include_diagnostics: true,
            diagnostics_preview: String::new(),
            diagnostics_clean: true,
            diagnostics_blocked_secrets: 0,
            busy: false,
            submitting: false,
            notice: None,
            last_issue_url: None,
            last_pr_url: None,
            last_prefill_url: None,
            diagnostics_expanded: false,
            diagnostics_redacted_privacy: 0,
            repo: "cyanwell/dsh-agent-soul".to_string(),
            preview: None,
            previewing: false,
            preview_request_fp: None,
            picker_result: Arc::new(Mutex::new(None)),
            picker_running: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// 预览本地有效期比服务端短这么多秒。
const PREVIEW_LOCAL_MARGIN_SECS: u64 = 15;

impl GithubFeedbackState {
    /// 打开社区反馈弹窗。
    pub fn open_modal(&mut self) {
        self.open = true;
        self.notice = None;
    }

    /// 关闭社区反馈弹窗。
    #[allow(dead_code)]
    pub fn close_modal(&mut self) {
        self.open = false;
    }

    /// 消化 `GET /api/github/status` 或 `POST /api/github/install-hint` 返回的 JSON。
    pub fn apply_status_json(&mut self, v: &Value) {
        self.busy = false;
        if let Some(inst) = v.get("installed").and_then(Value::as_bool) {
            self.gh_installed = inst;
        }
        if let Some(auth) = v.get("authenticated").and_then(Value::as_bool) {
            self.gh_authenticated = auth;
        }
        if let Some(ver) = v.get("version").and_then(Value::as_str) {
            self.gh_version = ver.trim().to_string();
        } else if !self.gh_installed {
            self.gh_version.clear();
        }
        if let Some(acc) = v.get("account").and_then(Value::as_str) {
            self.gh_account = acc.trim().to_string();
        } else if !self.gh_authenticated {
            self.gh_account.clear();
        }
        if let Some(repo) = v
            .get("repo")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.repo = repo.trim().to_string();
        }
        if let Some(cmd) = v
            .get("installCommand")
            .and_then(Value::as_str)
            .or_else(|| {
                v.get("installGuide")
                    .and_then(|g| g.get("windows"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
        {
            self.install_cmd = cmd.trim().to_string();
        }
    }

    /// 消化 `POST /api/github/auth-login` 返回的 JSON。
    pub fn apply_auth_login_json(&mut self, v: &Value) {
        self.busy = false;
        let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if let Some(inst) = v.get("installed").and_then(Value::as_bool) {
            self.gh_installed = inst;
        }
        if let Some(auth) = v.get("authenticated").and_then(Value::as_bool) {
            self.gh_authenticated = auth;
        }
        if let Some(acc) = v.get("account").and_then(Value::as_str) {
            self.gh_account = acc.trim().to_string();
        }
        let msg = v
            .get("hint")
            .and_then(Value::as_str)
            .or_else(|| v.get("error").and_then(Value::as_str))
            .unwrap_or(if ok {
                "已唤起 GitHub 官方浏览器 OAuth 授权，完成后请点击刷新状态。"
            } else {
                "唤起 GitHub CLI 授权登录失败。"
            });
        self.notice = Some((msg.to_string(), ok));
    }

    /// 消化 `POST /api/github/diagnostics` 返回的 JSON。
    pub fn apply_diagnostics_json(&mut self, v: &Value) {
        self.busy = false;
        let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if let Some(md) = v.get("markdown").and_then(Value::as_str) {
            self.diagnostics_preview = md.to_string();
        }
        self.diagnostics_clean = v
            .get("verifiedClean")
            .and_then(Value::as_bool)
            .unwrap_or(ok);
        self.diagnostics_blocked_secrets = v
            .get("blockedSecretsCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        self.diagnostics_redacted_privacy = v
            .get("redactedPrivacyCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        if ok {
            let msg = if self.diagnostics_clean {
                format!(
                    "已刷新脱敏系统诊断快照（拦截凭据 {} 处 · 擦除隐私 {} 处）。",
                    self.diagnostics_blocked_secrets, self.diagnostics_redacted_privacy
                )
            } else {
                "诊断快照存在待复核项，请展开预览核对后再提交。".to_string()
            };
            self.notice = Some((msg, self.diagnostics_clean));
        } else {
            let err = v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("采集系统诊断快照失败");
            self.notice = Some((err.to_string(), false));
        }
    }

    /// 当前所有附件的解码字节总数。
    pub fn total_attachments_bytes(&self) -> usize {
        self.attachments.iter().map(|a| a.size_bytes).sum()
    }

    /// 从内存字节安全添加一个附件（先校验数量、扩展名与体积上限）。
    pub fn add_attachment_from_bytes(
        &mut self,
        raw_name: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        if self.attachments.len() >= MAX_FEEDBACK_ATTACHMENTS {
            return Err(format!(
                "最多只能附带 {} 个附件，请先移除不需要的文件。",
                MAX_FEEDBACK_ATTACHMENTS
            ));
        }
        let base_name = Path::new(raw_name)
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "附件文件名为空或非法。".to_string())?;
        if base_name.contains("..") || base_name.contains('/') || base_name.contains('\\') {
            return Err("附件文件名包含非法路径字符，已拦截。".to_string());
        }
        let ext = Path::new(base_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let (kind, mime) = classify_attachment_ext(&ext).ok_or_else(|| {
            format!(
                "不支持的附件格式 .{ext}（允许 png/jpg/webp/txt/log/md/json/patch/diff/zip/svg）。"
            )
        })?;
        if bytes.is_empty() {
            return Err(format!("附件 {base_name} 为空文件，无法添加。"));
        }
        if bytes.len() > MAX_FEEDBACK_ATTACHMENT_BYTES {
            return Err(format!(
                "附件 {base_name} 超过单文件 4 MB 上限（当前 {}）。",
                format_bytes_human(bytes.len())
            ));
        }
        if self.total_attachments_bytes().saturating_add(bytes.len())
            > MAX_FEEDBACK_ATTACHMENTS_TOTAL_BYTES
        {
            return Err("全部附件总大小超过 8 MB 上限，请精简后再添加。".to_string());
        }

        // 同名文件去重
        let mut final_name = base_name.to_string();
        if self
            .attachments
            .iter()
            .any(|a| a.name.eq_ignore_ascii_case(&final_name))
        {
            let stem = Path::new(base_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("file");
            let mut n = 2usize;
            while self
                .attachments
                .iter()
                .any(|a| a.name.eq_ignore_ascii_case(&format!("{stem}-{n}.{ext}")))
            {
                n += 1;
            }
            final_name = format!("{stem}-{n}.{ext}");
        }

        let local_hash = hash_bytes_fast(bytes);
        let content_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.attachments.push(FeedbackAttachment {
            name: final_name,
            mime: mime.to_string(),
            kind,
            size_bytes: bytes.len(),
            content_base64,
            local_hash,
            exif_stripped: None,
            blocked_secrets: 0,
            audited: false,
        });
        Ok(())
    }

    /// 从本地文件路径安全读取并添加附件（读盘前先查元数据体积，避免大文件撑爆内存）。
    pub fn add_attachment_from_path(&mut self, path: &Path) -> Result<(), String> {
        if self.attachments.len() >= MAX_FEEDBACK_ATTACHMENTS {
            return Err(format!(
                "最多只能附带 {} 个附件，请先移除不需要的文件。",
                MAX_FEEDBACK_ATTACHMENTS
            ));
        }
        let meta = std::fs::metadata(path)
            .map_err(|_| "无法读取指定文件，请确认路径存在且可读。".to_string())?;
        if !meta.is_file() {
            return Err("仅支持添加普通文件，暂不支持直接拖入整个文件夹。".to_string());
        }
        let file_len = meta.len() as usize;
        if file_len == 0 {
            return Err("所选文件为空，无法作为附件上传。".to_string());
        }
        if file_len > MAX_FEEDBACK_ATTACHMENT_BYTES {
            return Err(format!(
                "文件体积 {} 超过单文件 4 MB 上限，已拦截读取。",
                format_bytes_human(file_len)
            ));
        }
        if self.total_attachments_bytes().saturating_add(file_len)
            > MAX_FEEDBACK_ATTACHMENTS_TOTAL_BYTES
        {
            return Err("全部附件总大小将超过 8 MB 上限，请移除部分附件后再试。".to_string());
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| "无法解析文件名。".to_string())?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if classify_attachment_ext(&ext).is_none() {
            return Err(format!(
                "不支持的附件格式 .{ext}（允许 png/jpg/webp/txt/log/md/json/patch/diff/zip/svg）。"
            ));
        }
        let bytes = std::fs::read(path).map_err(|_| "读取本地附件内容失败。".to_string())?;
        self.add_attachment_from_bytes(name, &bytes)
    }

    /// 移除指定索引的附件（会通过 `input_fingerprint` 自动令旧预览失效）。
    pub fn remove_attachment(&mut self, idx: usize) {
        if idx < self.attachments.len() {
            self.attachments.remove(idx);
        }
    }

    /// 构造将要随 `/api/github/issue` 提交的扩展字段（`mode` + `attachments` + `prTargetPath`）。
    pub fn build_request_extras(&self) -> GithubFeedbackRequestExtras {
        let pr_target_path = if self.submit_mode == FeedbackSubmitMode::PullRequest {
            let trimmed = self.pr_target_path.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        } else {
            None
        };
        GithubFeedbackRequestExtras {
            mode: self.submit_mode.api_key().to_string(),
            attachments: self
                .attachments
                .iter()
                .map(|a| GithubFeedbackAttachmentPayload {
                    name: a.name.clone(),
                    mime: a.mime.clone(),
                    content_base64: a.content_base64.clone(),
                })
                .collect(),
            pr_target_path,
            base_branch: None,
        }
    }

    /// 后台唤起系统文件选择框（Windows 下走后台线程 STA OpenFileDialog，不阻塞 60FPS 渲染）。
    pub fn launch_local_file_picker(&mut self, ctx: &egui::Context) {
        if self.picker_running.swap(true, Ordering::SeqCst) {
            return;
        }
        #[cfg(windows)]
        {
            let slot = Arc::clone(&self.picker_result);
            let running = Arc::clone(&self.picker_running);
            let repaint_ctx = ctx.clone();
            std::thread::spawn(move || {
                let script = concat!(
                    "Add-Type -AssemblyName System.Windows.Forms; ",
                    "$d = New-Object System.Windows.Forms.OpenFileDialog; ",
                    "$d.Multiselect = $true; ",
                    "$d.Filter = 'Supported Files|*.png;*.jpg;*.jpeg;*.webp;*.txt;*.log;*.md;*.json;*.patch;*.diff;*.zip;*.svg'; ",
                    "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { ",
                    "  $d.FileNames | ForEach-Object { [Console]::Out.WriteLine($_) } ",
                    "}"
                );
                let res = std::process::Command::new("powershell")
                    .args([
                        "-NoProfile",
                        "-STA",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-Command",
                        script,
                    ])
                    .output()
                    .map(|out| {
                        String::from_utf8_lossy(&out.stdout)
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .map(PathBuf::from)
                            .collect::<Vec<_>>()
                    })
                    .map_err(|_| {
                        "打开本地文件选择框失败，可直接将文件拖拽至弹窗或粘贴路径。".to_string()
                    });
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some(res);
                }
                running.store(false, Ordering::SeqCst);
                crate::frame_scheduler::request_repaint_if_visible(&repaint_ctx);
            });
        }
        #[cfg(not(windows))]
        {
            let _ = ctx;
            self.picker_running.store(false, Ordering::SeqCst);
            self.notice = Some((
                "当前平台请直接将文件拖拽进弹窗，或在下方粘贴文件路径添加。".to_string(),
                true,
            ));
        }
    }

    /// 消费后台文件选择框返回的路径并安全入列。
    fn drain_picker_results(&mut self) {
        let taken = self.picker_result.lock().ok().and_then(|mut g| g.take());
        let Some(res) = taken else {
            return;
        };
        match res {
            Ok(paths) => {
                if paths.is_empty() {
                    return;
                }
                let mut added = 0usize;
                let mut first_err: Option<String> = None;
                for p in paths {
                    match self.add_attachment_from_path(&p) {
                        Ok(()) => added += 1,
                        Err(e) => {
                            if first_err.is_none() {
                                first_err = Some(e);
                            }
                        }
                    }
                }
                if let Some(err) = first_err {
                    self.notice = Some((err, false));
                } else if added > 0 {
                    self.notice = Some((
                        format!("已添加 {added} 个附件，点击「预览最终内容」将执行 EXIF 剥离与隐私脱敏核验。"),
                        true,
                    ));
                }
            }
            Err(err) => {
                self.notice = Some((err, false));
            }
        }
    }

    /// 当前输入（提交方式、PR 目标目录、分类、标题、正文、附件列表与哈希、是否附诊断）的指纹，用来判断预览是否还对得上。
    pub fn input_fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.submit_mode.api_key().hash(&mut h);
        if self.submit_mode == FeedbackSubmitMode::PullRequest {
            self.pr_target_path.trim().hash(&mut h);
        }
        self.category.api_key().hash(&mut h);
        self.title.trim().hash(&mut h);
        self.body.trim().hash(&mut h);
        self.include_diagnostics.hash(&mut h);
        self.attachments.len().hash(&mut h);
        for att in &self.attachments {
            att.name.hash(&mut h);
            att.size_bytes.hash(&mut h);
            att.local_hash.hash(&mut h);
        }
        h.finish()
    }

    /// 和当前输入一致、且还没过期的预览；没有就返回 `None`（这时只能先预览）。
    pub fn valid_preview(&self) -> Option<&IssuePreview> {
        let fp = self.input_fingerprint();
        self.preview
            .as_ref()
            .filter(|p| p.input_fingerprint == fp && Instant::now() < p.expires_at)
    }

    /// 消化 `dryRun` 预览返回的 JSON：记下服务端给的最终全文、`contentHash` 与附件脱敏审计。
    fn apply_issue_preview_json(&mut self, v: &Value) {
        let text = |key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let content_hash = v
            .get("contentHash")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase);
        let ttl_secs = v
            .get("previewExpiresInSec")
            .and_then(Value::as_u64)
            .unwrap_or(600)
            .saturating_sub(PREVIEW_LOCAL_MARGIN_SECS)
            .max(1);
        let blocked_secrets = v
            .get("blockedSecretsCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;

        // 回填服务端附件审计结果（EXIF 剥离与隐私拦截数）
        if let Some(arr) = v.get("attachmentsAudit").and_then(Value::as_array) {
            for (idx, item) in arr.iter().enumerate() {
                let target_idx = item
                    .get("name")
                    .and_then(Value::as_str)
                    .and_then(|n| {
                        self.attachments
                            .iter()
                            .position(|a| a.name.eq_ignore_ascii_case(n))
                    })
                    .unwrap_or(idx);
                if let Some(att) = self.attachments.get_mut(target_idx) {
                    att.exif_stripped = item.get("exifStripped").and_then(Value::as_bool);
                    att.blocked_secrets = item
                        .get("blockedSecrets")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    att.audited = true;
                }
            }
        }

        let input_fingerprint = self
            .preview_request_fp
            .take()
            .unwrap_or_else(|| self.input_fingerprint());
        self.preview = Some(IssuePreview {
            title: text("title"),
            body: text("body"),
            content_hash,
            blocked_secrets,
            input_fingerprint,
            expires_at: Instant::now() + Duration::from_secs(ttl_secs),
        });
        let att_summary = if self.attachments.is_empty() {
            String::new()
        } else {
            format!(" · 已核验附件 {} 个", self.attachments.len())
        };
        self.notice = Some((
            format!(
                "已生成最终提交内容预览（拦截凭据 {blocked_secrets} 处{att_summary}）。核对无误后点「确认提交」，提交的就是下面这一份。"
            ),
            true,
        ));
    }

    /// 消化 `POST /api/github/issue`（含 Issue 与 PR 模式）返回的 JSON（预览和确认提交共用这个路由）。
    pub fn apply_issue_submit_json(&mut self, v: &Value) {
        self.submitting = false;
        self.previewing = false;
        let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if ok && v.get("dryRun").and_then(Value::as_bool).unwrap_or(false) {
            self.apply_issue_preview_json(v);
            return;
        }
        if !ok {
            self.preview_request_fp = None;
            let err = v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("提交社区反馈失败，请稍后重试");
            let msg = match v.get("code").and_then(Value::as_str).unwrap_or_default() {
                "PREVIEW_EXPIRED" | "INVALID_CONTENT_HASH" => {
                    self.preview = None;
                    "预览已过期（10 分钟内有效），请重新预览、核对后再确认提交。".to_string()
                }
                "BUSY" => "已有一个 Issue / PR 提交正在进行，请等它完成后再试。".to_string(),
                _ => err.to_string(),
            };
            self.notice = Some((msg, false));
            return;
        }
        // 真提交成功：这份预览用完了，再提交要重新预览
        self.preview = None;
        let idempotent = v
            .get("idempotent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let is_pr_mode = v
            .get("submissionMode")
            .and_then(Value::as_str)
            .is_some_and(|m| m.eq_ignore_ascii_case("pr"))
            || v.get("prUrl").and_then(Value::as_str).is_some()
            || v.get("webPrUrl").and_then(Value::as_str).is_some();
        let pr_url = v
            .get("prUrl")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let issue_url = pr_url.clone().or_else(|| {
            v.get("issueUrl")
                .or_else(|| v.get("url"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });
        let prefill_url = v
            .get("prefillUrl")
            .or_else(|| v.get("webPrUrl"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(n) = v.get("blockedSecretsCount").and_then(Value::as_u64) {
            self.diagnostics_blocked_secrets = n as usize;
        }
        self.last_pr_url = pr_url;
        self.last_issue_url = issue_url.clone();
        self.last_prefill_url = prefill_url.clone();

        if let Some(url) = issue_url {
            let kind_lbl = if is_pr_mode { "PR" } else { "Issue" };
            let partial = v
                .get("attachmentsPartialFallback")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let msg = if idempotent {
                format!("这份内容 10 分钟内已经提交过，没有重复创建，上次的 {kind_lbl}: {url}")
            } else if partial {
                format!("{kind_lbl} 已创建: {url}（部分附件需在网页端手动拖入）")
            } else {
                format!("{kind_lbl} 已通过 gh CLI 成功创建: {url}")
            };
            self.notice = Some((msg, true));
        } else if prefill_url.is_some() {
            let fallback_default = if is_pr_mode {
                "已生成脱敏 PR 引导链接，点击下方按钮即可在浏览器继续创建 PR。"
            } else {
                "已生成脱敏预填 Issue 链接，点击下方按钮即可在浏览器一键提交。"
            };
            let hint = v
                .get("hint")
                .and_then(Value::as_str)
                .unwrap_or(fallback_default);
            self.notice = Some((hint.to_string(), true));
        } else {
            self.notice = Some(("反馈已提交完成。".to_string(), true));
        }
    }
}

/// 社区反馈弹窗对外动作枚举（交由主应用调用对应后端路由或系统能力）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubFeedbackAction {
    RefreshStatus,
    LaunchAuthLogin,
    CollectDiagnostics,
    /// 第一步：`dryRun` 预览服务端要提交的最终全文。
    PreviewIssue {
        title: String,
        body: String,
        category: IssueCategory,
        include_diagnostics: bool,
    },
    /// 第二步：带预览的 `contentHash` 确认提交（服务端原样提交预览那一份）。
    /// 字段照旧一起发，旧服务端不认 `contentHash` 时仍能按字段提交。
    SubmitIssue {
        title: String,
        body: String,
        category: IssueCategory,
        include_diagnostics: bool,
        content_hash: Option<String>,
    },
    CopyDiagnostics,
    OpenUrl(String),
}

/// 渲染桌面端「反馈 / 提 Issue」居中悬浮协作弹窗。
///
/// - 使用半透明深浅自适应柔焦遮罩 + `egui::Area` 居中悬浮卡片；
/// - 支持 `Esc` 键或点击遮罩快捷关闭；
/// - 全部文案零 Emoji / 零生僻符号，全部字号 `>= 11.0px`。
pub fn render_github_feedback_modal(
    ctx: &egui::Context,
    state: &mut GithubFeedbackState,
    elapsed: f32,
) -> Option<GithubFeedbackAction> {
    let pop_t =
        ui_motion::animate_bool(ctx, Id::new("github_feedback_modal_pop"), state.open, 0.16);
    if !state.open && pop_t <= 0.01 {
        return None;
    }

    if state.open {
        state.drain_picker_results();
    }

    if state.open && !state.submitting && ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }

    // 捕获拖拽进入弹窗的本地文件（支持系统路径与内存字节两种来源）
    let mut files_hovering = false;
    if state.open && !state.submitting {
        let (hovering, dropped) =
            ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        files_hovering = hovering;
        if !dropped.is_empty() {
            let mut added = 0usize;
            let mut first_err: Option<String> = None;
            for f in dropped {
                let res = if let Some(path) = f.path.as_deref() {
                    state.add_attachment_from_path(path)
                } else if let Some(bytes) = f.bytes.as_deref() {
                    let name = if f.name.trim().is_empty() {
                        "dropped.txt"
                    } else {
                        f.name.as_str()
                    };
                    state.add_attachment_from_bytes(name, bytes)
                } else {
                    Err("未能读取拖拽文件内容，请改用「选择本地文件」或粘贴路径。".to_string())
                };
                match res {
                    Ok(()) => added += 1,
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }
            if let Some(err) = first_err {
                state.notice = Some((err, false));
            } else if added > 0 {
                state.notice = Some((
                    format!(
                        "已接收 {added} 个拖拽附件，预览时将执行魔数核验、EXIF 剥离与隐私脱敏。"
                    ),
                    true,
                ));
            }
        }
    }

    let ion_focus = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let has_err_notice = state.notice.as_ref().is_some_and(|(_, ok)| !*ok);
    let (modal_opacity, modal_scale, modal_dy) =
        modal_pop_anim_capped(pop_t, 0.0, ion_focus || has_err_notice);
    let tp = active_palette();
    let screen = ctx.screen_rect();
    let base_w = 680.0_f32.min((screen.width() - 36.0).max(360.0));
    let modal_w = (base_w * modal_scale).max(340.0);
    let content_w = (modal_w - 40.0).max(280.0);
    let max_body_h = (screen.height() - 120.0).max(320.0);

    let mut action: Option<GithubFeedbackAction> = None;
    let mut close_requested = false;

    // 1. 全屏半透明深浅自适应柔焦遮罩
    egui::Area::new(Id::new("github_feedback_modal_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(state.open)
        .show(ctx, |ui| {
            let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
            if resp.clicked() && state.open && !state.submitting {
                close_requested = true;
            }
        });

    // 2. 居中悬浮协作弹窗主卡
    egui::Area::new(Id::new("github_feedback_modal_card"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, -6.0 + modal_dy))
        .constrain_to(screen)
        .interactable(state.open)
        .show(ctx, |ui| {
            ui.multiply_opacity(modal_opacity);
            ui.set_min_width(modal_w);
            ui.set_max_width(modal_w);

            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_min_width(content_w);
                    ui.set_max_width(content_w);

                    // 顶栏：标题 + 仓库标签 + 关闭按钮
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                        let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 8 });
                        ui.painter().rect_filled(
                            ir,
                            cr,
                            palette::mix_color(tp.surface_2, tp.accent_primary, 0.16, 232),
                        );
                        ui.painter().rect_stroke(
                            ir,
                            cr,
                            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 138)),
                            egui::StrokeKind::Inside,
                        );
                        paint_icon(
                            ui.painter(),
                            ir.center(),
                            15.0,
                            IconKind::FederationMesh,
                            tp.accent_primary,
                            elapsed,
                        );
                        let title_max_w = (content_w - 118.0).max(180.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(title_max_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bold_text(
                                    "社区反馈与提交 Issue",
                                    type_scale::SUBTITLE,
                                    tp.text_primary,
                                ));
                                if !state.repo.trim().is_empty() {
                                    semantic_badge(ui, &tp, &state.repo, tp.accent_secondary);
                                }
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "零命令行门槛 · 强制双重隐私脱敏 · 支持 gh CLI 直提或浏览器预填",
                                    )
                                    .size(type_scale::MICRO)
                                    .color(tp.text_secondary),
                                )
                                .wrap(),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "关闭",
                                tp.text_secondary,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !state.submitting
                            {
                                close_requested = true;
                            }
                        });
                    });

                    ui.add_space(10.0);

                    ScrollArea::vertical()
                        .id_salt("github_feedback_modal_scroll")
                        .max_height(max_body_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(content_w);

                            // ── 区块 A：GitHub CLI (gh) 连接态卡片 ──────────────
                            render_gh_connection_card(ui, &tp, state, elapsed, &mut action);
                            ui.add_space(10.0);

                            // ── 区块 B：提交方式（Issue / PR） + 分类胶囊 + 标题 + 问题描述 ──
                            let mode_accent = if state.submit_mode == FeedbackSubmitMode::PullRequest
                            {
                                state.submit_mode.accent()
                            } else {
                                state.category.accent()
                            };
                            block_card(ui, &tp, Some(mode_accent), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(bold_text(
                                        "提交方式",
                                        type_scale::CAPTION,
                                        tp.text_primary,
                                    ));
                                    ui.add_space(6.0);
                                    for mode in FeedbackSubmitMode::ALL {
                                        let active = state.submit_mode == mode;
                                        if interactive_chip(
                                            ui,
                                            &tp,
                                            mode.label_zh(),
                                            active,
                                            mode.accent(),
                                        )
                                        .clicked()
                                        {
                                            state.submit_mode = mode;
                                        }
                                    }
                                    if state.submit_mode == FeedbackSubmitMode::PullRequest {
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            "仅允许安全贡献目录 · 禁止改动工作流与钩子",
                                            tp.accent_highlight,
                                        );
                                    }
                                });

                                if state.submit_mode == FeedbackSubmitMode::PullRequest {
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        ui.label(bold_text(
                                            "PR 目标目录（可选）",
                                            type_scale::CAPTION,
                                            tp.text_primary,
                                        ));
                                        ui.label(mono_meta(
                                            "community/submissions/ | themes/ | plugins/ | docs/community/",
                                            type_scale::MICRO,
                                            tp.text_muted,
                                        ));
                                    });
                                    ui.add_space(4.0);
                                    ui.add_sized(
                                        vec2(ui.available_width(), 28.0),
                                        TextEdit::singleline(&mut state.pr_target_path)
                                            .font(FontId::monospace(scaled_px(type_scale::MICRO)))
                                            .hint_text(
                                                "留空默认自动分配 community/submissions/<slug>；也可上传 .patch/.diff 补丁",
                                            ),
                                    );
                                }

                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(bold_text(
                                        "反馈分类",
                                        type_scale::CAPTION,
                                        tp.text_primary,
                                    ));
                                    ui.add_space(6.0);
                                    for cat in IssueCategory::ALL {
                                        let active = state.category == cat;
                                        if interactive_chip(
                                            ui,
                                            &tp,
                                            cat.label_zh(),
                                            active,
                                            cat.accent(),
                                        )
                                        .clicked()
                                        {
                                            state.category = cat;
                                        }
                                    }
                                });

                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.label(bold_text(
                                        "反馈标题",
                                        type_scale::CAPTION,
                                        tp.text_primary,
                                    ));
                                    if state.submit_mode == FeedbackSubmitMode::Issue {
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            state.category.title_prefix(),
                                            state.category.accent(),
                                        );
                                    } else {
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            "PR",
                                            FeedbackSubmitMode::PullRequest.accent(),
                                        );
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let cnt = state.title.chars().count();
                                        let col = if cnt > 160 {
                                            tp.semantic_err
                                        } else {
                                            tp.text_muted
                                        };
                                        ui.label(mono_meta(
                                            format!("{cnt} / 160"),
                                            type_scale::MICRO,
                                            col,
                                        ));
                                    });
                                });
                                ui.add_space(4.0);
                                ui.add_sized(
                                    vec2(ui.available_width(), 32.0),
                                    TextEdit::singleline(&mut state.title)
                                        .font(FontId::proportional(scaled_px(type_scale::BODY)))
                                        .hint_text("用一句话描述遇到的问题或希望新增的能力..."),
                                );

                                ui.add_space(10.0);
                                ui.label(bold_text(
                                    "问题描述与复现步骤",
                                    type_scale::CAPTION,
                                    tp.text_primary,
                                ));
                                ui.add_space(4.0);
                                ui.add(
                                    TextEdit::multiline(&mut state.body)
                                        .desired_width(ui.available_width())
                                        .desired_rows(5)
                                        .font(FontId::proportional(scaled_px(type_scale::CAPTION)))
                                        .hint_text(
                                            "可描述当前操作路径、预期行为与实际现象；如不慎粘贴敏感路径或 Key，后端会自动脱敏拦截。",
                                        ),
                                );
                            });

                            ui.add_space(10.0);

                            // ── 区块 B2：拖拽附件区（截图 EXIF 自动剥离 + 日志/补丁自动脱敏） ──
                            render_attachments_card(ui, ctx, &tp, state, files_hovering, elapsed);

                            ui.add_space(10.0);

                            // ── 区块 C：脱敏系统诊断快照开关与可折叠预览 ──────────
                            render_diagnostics_card(ui, &tp, state, elapsed, &mut action);

                            // ── 区块 C2：最终提交内容预览（预览即提交） ──────────
                            render_issue_preview_card(ui, &tp, state);

                            // ── 区块 D：反馈提示与提交结果链接卡片 ──────────────
                            if let Some((msg, ok)) = state.notice.as_ref() {
                                ui.add_space(10.0);
                                let col = if *ok { tp.semantic_ok } else { tp.semantic_err };
                                Frame::NONE
                                    .fill(palette::mix_color(tp.surface_2, col, 0.14, 232))
                                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 165)))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(12, 8))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            let (ir, _) = ui.allocate_exact_size(
                                                vec2(16.0, 16.0),
                                                Sense::hover(),
                                            );
                                            paint_icon(
                                                ui.painter(),
                                                ir.center(),
                                                14.0,
                                                if *ok {
                                                    IconKind::Check
                                                } else {
                                                    IconKind::Warn
                                                },
                                                col,
                                                elapsed,
                                            );
                                            ui.label(
                                                RichText::new(msg)
                                                    .size(type_scale::CAPTION)
                                                    .color(tp.text_primary),
                                            );
                                        });
                                    });
                            }

                            let is_pr_result = state.last_pr_url.is_some()
                                || state.submit_mode == FeedbackSubmitMode::PullRequest;
                            let result_url = state
                                .last_issue_url
                                .as_ref()
                                .map(|u| (u.clone(), true))
                                .or_else(|| {
                                    state
                                        .last_prefill_url
                                        .as_ref()
                                        .map(|u| (u.clone(), false))
                                });
                            if let Some((url_owned, is_direct)) = result_url {
                                ui.add_space(10.0);
                                let accent = if is_direct {
                                    tp.semantic_ok
                                } else {
                                    tp.accent_secondary
                                };
                                block_card(ui, &tp, Some(accent), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            if is_direct {
                                                if is_pr_result {
                                                    "PR 已创建"
                                                } else {
                                                    "Issue 已创建"
                                                }
                                            } else {
                                                "脱敏预填链接就绪"
                                            },
                                            accent,
                                        );
                                        ui.label(mono_meta(
                                            truncate_display(&url_owned, 58),
                                            type_scale::MICRO,
                                            tp.text_secondary,
                                        ));
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Galaxy),
                                            if is_direct {
                                                if is_pr_result {
                                                    "打开已创建 PR"
                                                } else {
                                                    "打开已创建 Issue"
                                                }
                                            } else if is_pr_result {
                                                "打开脱敏 PR 引导页"
                                            } else {
                                                "打开脱敏预填提交页"
                                            },
                                            accent,
                                            true,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            action =
                                                Some(GithubFeedbackAction::OpenUrl(url_owned.clone()));
                                        }
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            "复制链接",
                                            tp.text_secondary,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            ui.ctx().copy_text(url_owned);
                                            state.notice = Some((
                                                "已复制链接到剪贴板。".to_string(),
                                                true,
                                            ));
                                        }
                                    });
                                });
                            }
                        });

                    ui.add_space(12.0);

                    // ── 底栏提交按钮区 ──────────────────────────────────────────
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("提交前强制执行双重隐私门禁脱敏 · 绝不上传凭据与本机路径")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let direct_ready = state.gh_installed && state.gh_authenticated;
                            let in_flight = state.submitting || state.previewing;
                            // 先预览、后确认：只有和当前输入一致的预览才能确认提交
                            let confirm_hash = state
                                .valid_preview()
                                .map(|p| p.content_hash.clone());
                            let submit_label = if state.submitting {
                                "提交中..."
                            } else if state.previewing {
                                "生成预览中..."
                            } else if confirm_hash.is_none() {
                                "预览最终内容"
                            } else if direct_ready {
                                "确认提交（与预览一致）"
                            } else {
                                "确认生成预填链接（与预览一致）"
                            };
                            let submit_accent = if confirm_hash.is_some() && direct_ready {
                                tp.semantic_ok
                            } else {
                                tp.accent_primary
                            };
                            if action_pill_button(
                                ui,
                                Some(if confirm_hash.is_some() {
                                    IconKind::Check
                                } else {
                                    IconKind::Sparkles
                                }),
                                submit_label,
                                submit_accent,
                                !in_flight,
                                elapsed,
                            )
                            .clicked()
                                && !in_flight
                            {
                                let clean_title = state.title.trim().to_string();
                                if clean_title.is_empty() {
                                    state.notice = Some((
                                        "请先填写简洁的反馈标题（1-160 字符）。".to_string(),
                                        false,
                                    ));
                                } else if clean_title.chars().count() > 160 {
                                    state.notice = Some((
                                        "反馈标题请控制在 160 字符以内。".to_string(),
                                        false,
                                    ));
                                } else if let Some(content_hash) = confirm_hash {
                                    state.submitting = true;
                                    state.notice = None;
                                    stage_github_feedback_request_extras(
                                        state.build_request_extras(),
                                    );
                                    action = Some(GithubFeedbackAction::SubmitIssue {
                                        title: clean_title,
                                        body: state.body.trim().to_string(),
                                        category: state.category,
                                        include_diagnostics: state.include_diagnostics,
                                        content_hash,
                                    });
                                } else {
                                    state.previewing = true;
                                    state.preview_request_fp = Some(state.input_fingerprint());
                                    state.notice = None;
                                    stage_github_feedback_request_extras(
                                        state.build_request_extras(),
                                    );
                                    action = Some(GithubFeedbackAction::PreviewIssue {
                                        title: clean_title,
                                        body: state.body.trim().to_string(),
                                        category: state.category,
                                        include_diagnostics: state.include_diagnostics,
                                    });
                                }
                            }

                            if action_pill_button(
                                ui,
                                None,
                                "取消 (Esc)",
                                tp.text_secondary,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !state.submitting
                            {
                                close_requested = true;
                            }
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
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, inner.response.rect, &style);
        });

    if close_requested {
        state.open = false;
    }

    action
}

/// 拖拽附件卡片：支持系统拖拽（带实时悬停高亮）、本地文件选取、路径粘贴与附件脱敏状态胶囊。
fn render_attachments_card(
    ui: &mut Ui,
    ctx: &egui::Context,
    tp: &crate::theme::ThemePalette,
    state: &mut GithubFeedbackState,
    files_hovering: bool,
    elapsed: f32,
) {
    let total_bytes = state.total_attachments_bytes();
    let accent = if files_hovering {
        tp.accent_primary
    } else if !state.attachments.is_empty() {
        tp.accent_secondary
    } else {
        tp.hairline
    };

    block_card(ui, tp, Some(accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "附件与截图（拖拽或选取）",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(6.0);
            ui.label(mono_meta(
                format!(
                    "{} / {} 个 · {} / 8 MB",
                    state.attachments.len(),
                    MAX_FEEDBACK_ATTACHMENTS,
                    format_bytes_human(total_bytes)
                ),
                type_scale::MICRO,
                tp.text_muted,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !state.attachments.is_empty()
                    && action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "清空附件",
                        tp.text_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    && !state.submitting
                {
                    state.attachments.clear();
                }
                let picker_busy = state.picker_running.load(Ordering::SeqCst);
                if action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    if picker_busy {
                        "选取中..."
                    } else {
                        "选择本地文件"
                    },
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.submitting
                    && !picker_busy
                {
                    state.launch_local_file_picker(ctx);
                }
            });
        });

        ui.add_space(6.0);

        // 拖拽目标区（悬停时高亮边框与底色，全部使用 active_palette token）
        let zone_fill = if files_hovering {
            palette::mix_color(tp.surface_2, tp.accent_primary, 0.22, 238)
        } else {
            palette::with_alpha(tp.code_bg, 196)
        };
        let zone_stroke = if files_hovering {
            Stroke::new(1.5_f32, tp.accent_primary)
        } else {
            Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 190))
        };
        Frame::NONE
            .fill(zone_fill)
            .stroke(zone_stroke)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 4.0).max(160.0));
                let drop_msg = if files_hovering {
                    "松开鼠标即可添加附件（提交前自动剥离 EXIF 并脱敏）"
                } else {
                    "将截图、日志、补丁或压缩包拖拽至此"
                };
                ui.label(
                    RichText::new(drop_msg)
                        .size(type_scale::CAPTION)
                        .color(if files_hovering {
                            tp.accent_primary
                        } else {
                            tp.text_primary
                        }),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "支持 png / jpg / webp / txt / log / md / json / patch / diff / zip / svg · 单文件 <= 4 MB · 最多 6 个",
                    )
                    .size(type_scale::MICRO)
                    .color(tp.text_muted),
                );
            });

        // 粘贴路径快捷添加行
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 92.0).max(140.0);
            let resp = ui.add_sized(
                vec2(input_w, 26.0),
                TextEdit::singleline(&mut state.attachment_path_input)
                    .font(FontId::monospace(scaled_px(type_scale::MICRO)))
                    .hint_text("或粘贴本地文件路径后点击「添加路径」..."),
            );
            let enter_pressed = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let clicked = action_pill_button(
                ui,
                Some(IconKind::Check),
                "添加路径",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked();
            if (clicked || enter_pressed) && !state.submitting {
                let raw = state
                    .attachment_path_input
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'')
                    .to_string();
                if !raw.is_empty() {
                    match state.add_attachment_from_path(Path::new(&raw)) {
                        Ok(()) => {
                            state.attachment_path_input.clear();
                            state.notice = Some((
                                "已添加本地附件，预览时将自动执行 EXIF 剥离与隐私脱敏。"
                                    .to_string(),
                                true,
                            ));
                        }
                        Err(err) => {
                            state.notice = Some((err, false));
                        }
                    }
                }
            }
        });

        // 已添加附件芯片列表
        if !state.attachments.is_empty() {
            ui.add_space(8.0);
            let mut remove_idx: Option<usize> = None;
            for (idx, att) in state.attachments.iter().enumerate() {
                Frame::NONE
                    .fill(palette::mix_color(
                        tp.surface_2,
                        att.kind.accent(),
                        0.08,
                        224,
                    ))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            semantic_badge(ui, tp, att.kind.label_zh(), att.kind.accent());
                            ui.label(bold_text(
                                truncate_display(&att.name, 34).as_str(),
                                type_scale::CAPTION,
                                tp.text_primary,
                            ));
                            ui.label(mono_meta(
                                format_bytes_human(att.size_bytes),
                                type_scale::MICRO,
                                tp.text_muted,
                            ));
                            if att.audited {
                                if att.exif_stripped == Some(true) {
                                    semantic_badge(ui, tp, "EXIF 已剥离", tp.semantic_ok);
                                } else {
                                    semantic_badge(ui, tp, "已脱敏", tp.semantic_ok);
                                }
                                if att.blocked_secrets > 0 {
                                    semantic_badge(
                                        ui,
                                        tp,
                                        &format!("拦截凭据 {} 处", att.blocked_secrets),
                                        tp.semantic_warn,
                                    );
                                }
                            } else if att.kind == AttachmentKind::Image {
                                semantic_badge(ui, tp, "提交前自动剥离 EXIF", tp.accent_secondary);
                            } else {
                                semantic_badge(ui, tp, "待脱敏核验", tp.accent_secondary);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if action_pill_button(
                                    ui,
                                    Some(IconKind::Close),
                                    "移除",
                                    tp.semantic_err,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                    && !state.submitting
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        });
                    });
                ui.add_space(4.0);
            }
            if let Some(idx) = remove_idx {
                state.remove_attachment(idx);
            }
        }
    });
}

/// 预览卡片：展示服务端 `dryRun` 返回的最终标题与正文（确认后提交的就是这一份）。
fn render_issue_preview_card(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    state: &mut GithubFeedbackState,
) {
    // 本地过期就丢掉，按钮回到「预览最终内容」
    if state
        .preview
        .as_ref()
        .is_some_and(|p| Instant::now() >= p.expires_at)
    {
        state.preview = None;
    }
    let current_fp = state.input_fingerprint();
    let direct_ready = state.gh_installed && state.gh_authenticated;
    let is_pr = state.submit_mode == FeedbackSubmitMode::PullRequest;
    let Some(preview) = state.preview.as_ref() else {
        return;
    };
    let stale = preview.input_fingerprint != current_fp;
    let accent = if stale {
        tp.semantic_warn
    } else {
        tp.semantic_ok
    };

    ui.add_space(10.0);
    block_card(ui, tp, Some(accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "最终提交内容预览",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(6.0);
            if stale {
                semantic_badge(ui, tp, "内容已修改，需重新预览", tp.semantic_warn);
            } else {
                semantic_badge(
                    ui,
                    tp,
                    if is_pr {
                        if direct_ready {
                            "通过 gh CLI 一键创建 PR"
                        } else {
                            "生成脱敏 PR 引导链接"
                        }
                    } else if direct_ready {
                        "通过 gh CLI 一键创建 Issue"
                    } else {
                        "生成脱敏预填 Issue 链接"
                    },
                    tp.accent_secondary,
                );
                if preview.blocked_secrets > 0 {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("已拦截敏感凭据 {} 处", preview.blocked_secrets),
                        tp.semantic_warn,
                    );
                }
            }
            if let Some(hash) = preview.content_hash.as_deref() {
                ui.label(mono_meta(
                    format!("contentHash {}", hash.get(..12).unwrap_or(hash)),
                    type_scale::MICRO,
                    tp.text_muted,
                ));
            }
        });
        if stale {
            return;
        }
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(bold_text(
                preview.title.as_str(),
                type_scale::BODY,
                tp.text_primary,
            ))
            .wrap(),
        );
        ui.add_space(4.0);
        Frame::NONE
            .fill(palette::with_alpha(tp.code_bg, 224))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("github_feedback_issue_preview_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(mono_meta(
                                preview.body.clone(),
                                type_scale::MICRO,
                                tp.code_text,
                            ))
                            .wrap(),
                        );
                    });
            });
    });
}

fn render_gh_connection_card(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    state: &mut GithubFeedbackState,
    elapsed: f32,
    action: &mut Option<GithubFeedbackAction>,
) {
    let accent = if state.gh_installed && state.gh_authenticated {
        tp.semantic_ok
    } else if state.gh_installed {
        tp.semantic_warn
    } else {
        tp.accent_secondary
    };

    block_card(ui, tp, Some(accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "GitHub CLI (gh) 连接态",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(6.0);
            if state.gh_installed && state.gh_authenticated {
                status_beacon(ui, "GitHub CLI 已就绪", tp.semantic_ok, true, elapsed);
                if !state.gh_version.trim().is_empty() {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("gh v{}", state.gh_version.trim()),
                        tp.accent_secondary,
                    );
                }
                if !state.gh_account.trim().is_empty() {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("@{}", state.gh_account.trim()),
                        tp.semantic_ok,
                    );
                }
            } else if state.gh_installed {
                status_beacon(
                    ui,
                    "GitHub CLI 已安装 · 待授权登录",
                    tp.semantic_warn,
                    false,
                    elapsed,
                );
                if !state.gh_version.trim().is_empty() {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("gh v{}", state.gh_version.trim()),
                        tp.accent_secondary,
                    );
                }
            } else {
                status_beacon(
                    ui,
                    "未检测到 GitHub CLI (gh)",
                    tp.accent_secondary,
                    false,
                    elapsed,
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.busy {
                        "探测中..."
                    } else {
                        "刷新状态"
                    },
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.busy
                {
                    state.busy = true;
                    *action = Some(GithubFeedbackAction::RefreshStatus);
                }
            });
        });

        if !state.gh_installed {
            ui.add_space(8.0);
            let cmd = if state.install_cmd.trim().is_empty() {
                "winget install --id GitHub.cli -e".to_string()
            } else {
                state.install_cmd.trim().to_string()
            };
            Frame::NONE
                .fill(palette::with_alpha(tp.code_bg, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(mono_meta(&cmd, type_scale::CAPTION, tp.code_text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Layers),
                                "一键复制安装命令",
                                tp.accent_primary,
                                false,
                                elapsed,
                            )
                            .clicked()
                            {
                                ui.ctx().copy_text(cmd.clone());
                                state.notice = Some((
                                    "已复制安装命令到剪贴板，在终端执行后点击刷新状态即可。"
                                        .to_string(),
                                    true,
                                ));
                            }
                        });
                    });
                });
            ui.add_space(4.0);
            ui.label(
                RichText::new("未安装 gh 也可直接提交：系统将自动生成脱敏预填链接在浏览器打开。")
                    .size(type_scale::MICRO)
                    .color(tp.text_muted),
            );
        } else if !state.gh_authenticated {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::ArkShield),
                    "一键浏览器 OAuth 授权",
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.busy
                {
                    state.busy = true;
                    *action = Some(GithubFeedbackAction::LaunchAuthLogin);
                }
                ui.label(
                    RichText::new("仅唤起官方浏览器 OAuth，AgentSoul 绝不触碰密码或明文 Token。")
                        .size(type_scale::MICRO)
                        .color(tp.text_secondary),
                );
            });
        }
    });
}

fn render_diagnostics_card(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    state: &mut GithubFeedbackState,
    elapsed: f32,
    action: &mut Option<GithubFeedbackAction>,
) {
    let shield_col = if state.diagnostics_clean {
        tp.semantic_ok
    } else {
        tp.semantic_warn
    };

    block_card(ui, tp, Some(shield_col), |ui| {
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.include_diagnostics,
                "附带脱敏系统诊断快照",
                tp.accent_secondary,
            );
            ui.add_space(6.0);
            semantic_badge(
                ui,
                tp,
                if state.diagnostics_clean {
                    "隐私门禁已核验 · 零密钥/零私人路径"
                } else {
                    "隐私门禁待复核 · 请先刷新脱敏快照"
                },
                shield_col,
            );
            if state.diagnostics_blocked_secrets > 0 {
                semantic_badge(
                    ui,
                    tp,
                    &format!("已拦截敏感凭据 {} 处", state.diagnostics_blocked_secrets),
                    tp.semantic_warn,
                );
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.busy {
                    "采集中..."
                } else {
                    "刷新诊断快照"
                },
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && !state.busy
            {
                state.busy = true;
                *action = Some(GithubFeedbackAction::CollectDiagnostics);
            }

            if !state.diagnostics_preview.trim().is_empty()
                && action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "复制诊断快照",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .clicked()
            {
                ui.ctx().copy_text(state.diagnostics_preview.clone());
                state.notice = Some(("已复制脱敏诊断快照到剪贴板。".to_string(), true));
                *action = Some(GithubFeedbackAction::CopyDiagnostics);
            }

            let fold_lbl = if state.diagnostics_expanded {
                "收起脱敏诊断预览"
            } else {
                "展开脱敏诊断预览"
            };
            if interactive_chip(
                ui,
                tp,
                fold_lbl,
                state.diagnostics_expanded,
                tp.accent_primary,
            )
            .clicked()
            {
                state.diagnostics_expanded = !state.diagnostics_expanded;
            }
        });

        if state.diagnostics_expanded {
            ui.add_space(8.0);
            let preview_text = if state.diagnostics_preview.trim().is_empty() {
                "尚未拉取诊断快照，请点击「刷新诊断快照」查看将要附带的脱敏内容。".to_string()
            } else {
                state.diagnostics_preview.clone()
            };
            Frame::NONE
                .fill(palette::with_alpha(tp.code_bg, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("github_feedback_diag_preview_scroll")
                        .max_height(148.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(mono_meta(
                                    preview_text,
                                    type_scale::MICRO,
                                    tp.code_text,
                                ))
                                .wrap(),
                            );
                        });
                });
        }
    });
}

fn truncate_display(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let taken: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{set_active_theme, ThemeId};
    use crate::ui_kit::check_text_no_tofu_symbols;
    use serde_json::json;

    #[test]
    fn test_github_feedback_labels_and_source_zero_tofu() {
        for lbl in GITHUB_FEEDBACK_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(lbl),
                "GITHUB_FEEDBACK_UI_LABELS 包含易乱码字符: {lbl}"
            );
        }
        for cat in IssueCategory::ALL {
            assert!(check_text_no_tofu_symbols(cat.label_zh()));
        }
        let src = include_str!("github_feedback_ui.rs");
        for (line_no, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                check_text_no_tofu_symbols(line),
                "github_feedback_ui.rs 第 {} 行检出易乱码符号: {}",
                line_no + 1,
                trimmed
            );
        }
    }

    #[test]
    fn test_github_feedback_state_json_adapters() {
        let mut st = GithubFeedbackState::default();
        st.apply_status_json(&json!({
            "ok": true,
            "installed": true,
            "version": "2.65.0",
            "authenticated": true,
            "account": "octocat",
            "repo": "cyanwell/dsh-agent-soul",
            "installGuide": { "windows": "winget install --id GitHub.cli -e" }
        }));
        assert!(st.gh_installed && st.gh_authenticated);
        assert_eq!(st.gh_version, "2.65.0");
        assert_eq!(st.gh_account, "octocat");

        st.apply_diagnostics_json(&json!({
            "ok": true,
            "markdown": "### AgentSoul Diagnostics (Sanitized)\n- OS: win32",
            "verifiedClean": true,
            "blockedSecretsCount": 1,
            "redactedPrivacyCount": 2
        }));
        assert!(st.diagnostics_clean);
        assert_eq!(st.diagnostics_blocked_secrets, 1);
        assert_eq!(st.diagnostics_redacted_privacy, 2);

        st.apply_issue_submit_json(&json!({
            "ok": true,
            "mode": "web-fallback",
            "prefillUrl": "https://github.com/cyanwell/dsh-agent-soul/issues/new?title=test"
        }));
        assert!(st.last_prefill_url.is_some());
    }

    #[test]
    fn test_issue_preview_then_confirm_with_content_hash() {
        let mut st = GithubFeedbackState::default();
        st.title = "启动后白屏".to_string();
        st.body = "复现：打开即白屏".to_string();
        // 发起预览时记下输入指纹
        st.previewing = true;
        st.preview_request_fp = Some(st.input_fingerprint());
        let hash = "ab".repeat(32);
        st.apply_issue_submit_json(&json!({
            "ok": true,
            "dryRun": true,
            "mode": "dry-run",
            "title": "[Bug] 启动后白屏",
            "body": "复现：打开即白屏\n\n<details>diag</details>",
            "contentHash": hash,
            "previewExpiresInSec": 600,
            "blockedSecretsCount": 1
        }));
        assert!(!st.previewing && st.preview_request_fp.is_none());
        let p = st.valid_preview().expect("输入没改，预览可以确认");
        assert_eq!(p.content_hash.as_deref(), Some(hash.as_str()));
        assert_eq!(p.title, "[Bug] 启动后白屏");
        assert_eq!(p.blocked_secrets, 1);
        assert!(
            st.last_issue_url.is_none() && st.last_prefill_url.is_none(),
            "预览不算提交"
        );

        // 改了正文：预览作废，只能重新预览；改回来又对得上
        st.body.push_str("（补充）");
        assert!(st.valid_preview().is_none());
        st.body = "复现：打开即白屏".to_string();
        assert!(st.valid_preview().is_some());
        // 关掉附带诊断也算改了输入
        st.include_diagnostics = false;
        assert!(st.valid_preview().is_none());
        st.include_diagnostics = true;

        // 服务端说预览过期：清掉预览
        st.apply_issue_submit_json(&json!({
            "ok": false,
            "code": "PREVIEW_EXPIRED",
            "error": "预览已过期"
        }));
        assert!(st.preview.is_none());
        assert!(matches!(st.notice, Some((_, false))));

        // 幂等返回：提示没有重复创建
        st.apply_issue_submit_json(&json!({
            "ok": true,
            "mode": "gh-cli",
            "issueUrl": "https://github.com/cyanwell/dsh-agent-soul/issues/1",
            "idempotent": true
        }));
        assert_eq!(
            st.last_issue_url.as_deref(),
            Some("https://github.com/cyanwell/dsh-agent-soul/issues/1")
        );
        assert!(st
            .notice
            .as_ref()
            .is_some_and(|(m, ok)| *ok && m.contains("没有重复创建")));
    }

    #[test]
    fn test_issue_preview_local_expiry_busy_and_bad_hash() {
        let mut st = GithubFeedbackState::default();
        st.title = "t".to_string();
        st.apply_issue_submit_json(&json!({
            "ok": true,
            "dryRun": true,
            "title": "[Bug] t",
            "body": "",
            "contentHash": "CD".repeat(32),
            "previewExpiresInSec": 600
        }));
        let p = st.valid_preview().expect("预览");
        assert_eq!(
            p.content_hash.as_deref(),
            Some("cd".repeat(32).as_str()),
            "统一成小写"
        );
        // 本地有效期到了：不能再确认
        st.preview.as_mut().unwrap().expires_at = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("系统已运行超过 1 秒");
        assert!(st.valid_preview().is_none());
        // BUSY 不动预览
        st.preview.as_mut().unwrap().expires_at = Instant::now() + Duration::from_secs(60);
        st.apply_issue_submit_json(&json!({ "ok": false, "code": "BUSY", "error": "busy" }));
        assert!(st.valid_preview().is_some());
        // 不像 sha256 的 contentHash 不记（确认时退回按字段提交）
        st.apply_issue_submit_json(&json!({
            "ok": true,
            "dryRun": true,
            "title": "[Bug] t",
            "body": "",
            "contentHash": "not-a-hash"
        }));
        assert_eq!(
            st.valid_preview().map(|p| p.content_hash.clone()),
            Some(None)
        );
        // 真提交失败（例如正文超长）：预览请求的指纹清掉
        st.preview_request_fp = Some(1);
        st.apply_issue_submit_json(&json!({
            "ok": false,
            "code": "BODY_TOO_LONG",
            "error": "too long"
        }));
        assert!(st.preview_request_fp.is_none());
        assert!(st
            .notice
            .as_ref()
            .is_some_and(|(m, ok)| !*ok && m == "too long"));
    }

    #[test]
    fn test_github_feedback_modal_headless_render_all_themes() {
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
        let mut st = GithubFeedbackState::default();
        st.open = true;
        st.diagnostics_expanded = true;
        st.diagnostics_preview = "### AgentSoul Diagnostics\n- OS: win32".to_string();
        st.title = "预览渲染".to_string();
        st.preview = Some(IssuePreview {
            title: "[Bug] 预览渲染".to_string(),
            body: "正文\n\n<details>diag</details>".to_string(),
            content_hash: Some("ef".repeat(32)),
            blocked_secrets: 2,
            input_fingerprint: st.input_fingerprint(),
            expires_at: Instant::now() + Duration::from_secs(600),
        });

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let _ = render_github_feedback_modal(ctx, &mut st, 1.0);
            });
            assert!(
                !out.shapes.is_empty(),
                "theme {:?} github feedback modal rendered empty",
                theme
            );
        }
        set_active_theme(ThemeId::AbyssalBiolume);
    }

    #[test]
    fn test_attachments_caps_fingerprint_audit_and_pr_mode_bridge() {
        let mut st = GithubFeedbackState::default();
        st.title = "新增社区附件支持".to_string();
        st.body = "附带截图与日志".to_string();

        // 非法扩展名与空文件拒绝
        assert!(st.add_attachment_from_bytes("evil.exe", b"MZ1234").is_err());
        assert!(st.add_attachment_from_bytes("empty.txt", b"").is_err());
        // 超过 4 MB 单文件拒绝
        let huge = vec![b'a'; MAX_FEEDBACK_ATTACHMENT_BYTES + 1];
        assert!(st.add_attachment_from_bytes("big.log", &huge).is_err());

        // 添加合法文本与图片附件并验证 fingerprint 绑定
        let fp0 = st.input_fingerprint();
        st.add_attachment_from_bytes("shot.png", b"\x89PNG\r\n\x1a\nfake")
            .unwrap();
        let fp1 = st.input_fingerprint();
        assert_ne!(fp0, fp1, "添加附件必须使输入指纹变化");

        st.add_attachment_from_bytes("run.log", b"line 1\nline 2")
            .unwrap();
        let fp2 = st.input_fingerprint();
        assert_ne!(fp1, fp2);

        // 切换 Issue / PR 模式也必须令指纹变化
        st.submit_mode = FeedbackSubmitMode::PullRequest;
        let fp_pr = st.input_fingerprint();
        assert_ne!(fp2, fp_pr);
        st.pr_target_path = "community/submissions/demo".to_string();
        let fp_pr_path = st.input_fingerprint();
        assert_ne!(fp_pr, fp_pr_path);

        // 预览回填 attachmentsAudit（EXIF 剥离 + 拦截凭据数）
        st.preview_request_fp = Some(st.input_fingerprint());
        st.apply_issue_submit_json(&json!({
            "ok": true,
            "dryRun": true,
            "submissionMode": "pr",
            "title": "新增社区附件支持",
            "body": "附带截图与日志",
            "contentHash": "12".repeat(32),
            "previewExpiresInSec": 600,
            "blockedSecretsCount": 1,
            "attachmentsAudit": [
                { "name": "shot.png", "kind": "image", "sizeBytes": 12, "exifStripped": true, "blockedSecrets": 0 },
                { "name": "run.log", "kind": "text", "sizeBytes": 13, "exifStripped": false, "blockedSecrets": 1 }
            ]
        }));
        assert!(st.valid_preview().is_some());
        assert_eq!(st.attachments[0].exif_stripped, Some(true));
        assert!(st.attachments[0].audited);
        assert_eq!(st.attachments[1].blocked_secrets, 1);

        // 移除附件立刻使预览作废
        st.remove_attachment(1);
        assert!(st.valid_preview().is_none(), "移除附件后旧预览必须失效");

        // 校验 api.rs 暂存扩展字段合并桥接
        let extras = st.build_request_extras();
        let mut payload = json!({ "title": st.title, "body": st.body });
        crate::api::merge_github_feedback_extras(&mut payload, extras);
        assert_eq!(payload["mode"], "pr");
        assert_eq!(payload["prTargetPath"], "community/submissions/demo");
        assert_eq!(payload["attachments"].as_array().map(Vec::len), Some(1));

        // 校验最多 6 个附件上限
        for i in 0..5 {
            st.add_attachment_from_bytes(&format!("extra-{i}.txt"), b"ok")
                .unwrap();
        }
        assert_eq!(st.attachments.len(), MAX_FEEDBACK_ATTACHMENTS);
        assert!(st.add_attachment_from_bytes("seventh.txt", b"no").is_err());

        // 校验 PR 成功提交响应回填
        st.apply_issue_submit_json(&json!({
            "ok": true,
            "mode": "gh-cli",
            "submissionMode": "pr",
            "prUrl": "https://github.com/cyanwell/dsh-agent-soul/pull/42"
        }));
        assert_eq!(
            st.last_pr_url.as_deref(),
            Some("https://github.com/cyanwell/dsh-agent-soul/pull/42")
        );
        assert!(st
            .notice
            .as_ref()
            .is_some_and(|(m, ok)| *ok && m.contains("PR")));
    }

    #[test]
    fn test_pr_mode_and_attachments_headless_render() {
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
        let mut st = GithubFeedbackState::default();
        st.open = true;
        st.submit_mode = FeedbackSubmitMode::PullRequest;
        st.pr_target_path = "community/submissions/test-pack".to_string();
        st.add_attachment_from_bytes("preview.png", b"\x89PNG\r\n\x1a\n1234")
            .unwrap();
        st.add_attachment_from_bytes("fix.patch", b"diff --git a/a b/b")
            .unwrap();

        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = render_github_feedback_modal(ctx, &mut st, 1.0);
        });
        assert!(!out.shapes.is_empty());
    }
}
