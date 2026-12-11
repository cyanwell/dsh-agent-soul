//! Soul VM 原生可视化工作台（独立零依赖模块）
//!
//! 功能：
//! - 展示宿主机虚拟化环境（CPU 核数、内存、WHPX 加速状态、QEMU 引擎状态）
//! - 自定义默认存储目录（默认跟随 AgentSoul 数据目录 `<dataDir>/vms`）
//! - 创建虚拟机：导入本地 `.iso`、调节 CPU 核心数 / 内存 MB / 动态磁盘 GB / 网关模式（NAT / 离线）
//! - 虚拟机列表控制：开机（可视化）、关机、打快照、删除

use eframe::egui::{self, Align, Color32, Layout, RichText, ScrollArea, Vec2};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct VmItem {
    pub id: String,
    pub name: String,
    pub cores: u32,
    pub memory_mb: u32,
    pub disk_gb: u32,
    pub disk_used_bytes: u64,
    pub iso_path: Option<String>,
    pub net_mode: String,
    pub running: bool,
    pub vnc_port: Option<u16>,
    pub screen_refresh_ms: u32,
    pub mouse_sync_ms: u32,
}

#[derive(Clone, Debug)]
pub struct VmEditState {
    pub id: String,
    pub name: String,
    pub iso_path: String,
    pub cores: u32,
    pub memory_mb: u32,
    pub net_nat: bool,
    pub screen_refresh_ms: u32,
    pub screen_refresh_str: String,
    pub mouse_sync_ms: u32,
    pub mouse_sync_str: String,
}

#[derive(Clone, Debug, Default)]
pub struct SavedPathItem {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug)]
pub struct ConflictPrompt {
    pub kind: String, // "engine" | "iso"
    pub name: String,
    pub existing_path: String,
    pub new_path: String,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct VmEnvInfo {
    pub host_threads: u32,
    pub max_safe_cores: u32,
    pub total_mem_mb: u32,
    pub max_safe_mem_mb: u32,
    pub qemu_installed: bool,
    pub qemu_dir: String,
    pub whpx_supported: bool,
    pub recommended_accel: String,
    pub storage_root: String,
    pub qemu_engines: Vec<SavedPathItem>,
    pub active_engine_name: String,
    pub saved_isos: Vec<SavedPathItem>,
    pub last_iso_path: String,
}

#[derive(Clone, Debug, Default)]
pub struct EngineInstallProgress {
    pub state: String,
    pub percent: u32,
    pub message: String,
}

enum VmBgResult {
    Refreshed {
        env: Option<VmEnvInfo>,
        vms: Vec<VmItem>,
        install: Option<EngineInstallProgress>,
        err: Option<String>,
    },
    ProgressPolled {
        install: EngineInstallProgress,
        qemu_installed: bool,
    },
    PickedEngineExe(String),
    PickedIsoFile(String),
    Conflict(ConflictPrompt),
    ScreenFrame {
        rgba: Vec<u8>,
        width: usize,
        height: usize,
    },
    ScreenFetchFailed,
    ActionDone {
        ok: bool,
        msg: String,
        need_refresh: bool,
    },
}

pub struct VmPanelState {
    pub open: bool,
    pub loading: bool,
    pub env: VmEnvInfo,
    pub vms: Vec<VmItem>,
    pub install_progress: EngineInstallProgress,
    pub polling_progress: bool,
    pub last_poll_at: Option<std::time::Instant>,
    pub show_custom_url: bool,
    pub custom_download_url: String,
    pub show_download_help: bool,
    pub show_local_import: bool,
    pub local_import_path: String,
    pub pending_conflict: Option<ConflictPrompt>,
    pub notice: Option<(bool, String)>,

    // 内嵌实时画面窗（关闭仅收起，不关机）
    pub viewer_open: bool,
    pub viewer_vm_id: String,
    pub viewer_vm_name: String,
    pub viewer_tex: Option<egui::TextureHandle>,
    pub viewer_size: [usize; 2],
    pub viewer_fetching: bool,
    pub viewer_last_fetch: Option<std::time::Instant>,
    pub viewer_last_move_pos: Option<egui::Pos2>,
    pub viewer_last_move_at: Option<std::time::Instant>,
    pub viewer_focused: bool,

    // 自定义存储目录输入
    pub storage_root_input: String,
    // 新建 VM 表单（仿 VMware 硬件配置向导）
    pub form_name: String,
    pub form_os_preset: String,
    pub form_firmware: String,
    pub form_disk_bus: String,
    pub form_display: String,
    pub form_iso: String,
    pub form_cores: u32,
    pub form_mem_mb: u32,
    pub form_disk_gb: u32,
    pub form_net_nat: bool,
    pub form_screen_refresh_ms: u32,
    pub form_screen_refresh_str: String,
    pub form_mouse_sync_ms: u32,
    pub form_mouse_sync_str: String,
    pub edit_vm: Option<VmEditState>,

    tx: Sender<VmBgResult>,
    rx: Receiver<VmBgResult>,
}

impl Default for VmPanelState {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            open: false,
            loading: false,
            env: VmEnvInfo {
                max_safe_cores: 8,
                max_safe_mem_mb: 8192,
                ..Default::default()
            },
            vms: Vec::new(),
            install_progress: EngineInstallProgress::default(),
            polling_progress: false,
            last_poll_at: None,
            show_custom_url: false,
            custom_download_url: String::new(),
            show_download_help: false,
            show_local_import: false,
            local_import_path: String::new(),
            pending_conflict: None,
            notice: None,
            viewer_open: false,
            viewer_vm_id: String::new(),
            viewer_vm_name: String::new(),
            viewer_tex: None,
            viewer_size: [1280, 800],
            viewer_fetching: false,
            viewer_last_fetch: None,
            viewer_last_move_pos: None,
            viewer_last_move_at: None,
            viewer_focused: false,
            storage_root_input: String::new(),
            form_name: "Soul-VM-1".to_string(),
            form_os_preset: "linux".to_string(),
            form_firmware: "bios".to_string(),
            form_disk_bus: "virtio-scsi".to_string(),
            form_display: "window".to_string(),
            form_iso: String::new(),
            form_cores: 2,
            form_mem_mb: 2048,
            form_disk_gb: 20,
            form_net_nat: true,
            form_screen_refresh_ms: 33,
            form_screen_refresh_str: "33".to_string(),
            form_mouse_sync_ms: 16,
            form_mouse_sync_str: "16".to_string(),
            edit_vm: None,
            tx,
            rx,
        }
    }
}

impl VmPanelState {
    pub fn open_and_refresh(&mut self, base_url: &str, token: Option<&str>) {
        self.open = true;
        self.trigger_refresh(base_url, token);
    }

    pub fn trigger_refresh(&mut self, base_url: &str, token: Option<&str>) {
        self.loading = true;
        let tx = self.tx.clone();
        let base = base_url.to_string();
        let tok = token.map(|s| s.to_string());
        std::thread::spawn(move || {
            let env_res = http_json(&base, "GET", "/api/vms/env", None, tok.as_deref());
            let list_res = http_json(&base, "GET", "/api/vms", None, tok.as_deref());
            let mut env_info = None;
            let mut install_info = None;
            let mut err_msg = None;
            match env_res {
                Ok(v) if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) => {
                    if let Some(e) = v.get("env") {
                        env_info = Some(parse_env(e));
                    }
                    if let Some(st) = v.get("engineInstall") {
                        install_info = Some(EngineInstallProgress {
                            state: st.get("state").and_then(|x| x.as_str()).unwrap_or("idle").to_string(),
                            percent: st.get("percent").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                            message: st.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        });
                    }
                }
                Ok(v) => err_msg = Some(v.get("error").and_then(|x| x.as_str()).unwrap_or("环境探测失败").to_string()),
                Err(e) => err_msg = Some(e),
            }
            let mut vms = Vec::new();
            if let Ok(v) = list_res {
                if let Some(arr) = v.get("vms").and_then(|x| x.as_array()) {
                    for item in arr {
                        if let Some(vm) = parse_vm(item) {
                            vms.push(vm);
                        }
                    }
                }
            }
            let _ = tx.send(VmBgResult::Refreshed { env: env_info, vms, install: install_info, err: err_msg });
        });
    }

    /// 静默轮询 QEMU 下载进度（不触碰 self.loading，避免右上角「刷新」按钮闪烁）
    fn poll_install_progress(&mut self, base_url: &str, token: Option<&str>) {
        self.polling_progress = true;
        let tx = self.tx.clone();
        let base = base_url.to_string();
        let tok = token.map(|s| s.to_string());
        std::thread::spawn(move || {
            if let Ok(v) = http_json(&base, "GET", "/api/vms/engine/progress", None, tok.as_deref()) {
                if let Some(st) = v.get("status") {
                    let install = EngineInstallProgress {
                        state: st.get("state").and_then(|x| x.as_str()).unwrap_or("idle").to_string(),
                        percent: st.get("percent").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                        message: st.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    };
                    let qemu_installed = st.pointer("/qemu/installed").and_then(|x| x.as_bool()).unwrap_or(false);
                    let _ = tx.send(VmBgResult::ProgressPolled { install, qemu_installed });
                }
            }
        });
    }

    fn dispatch_post(&mut self, base_url: &str, token: Option<&str>, method: &'static str, path: String, body: Option<Value>, ok_label: String) {
        self.loading = true;
        let tx = self.tx.clone();
        let base = base_url.to_string();
        let tok = token.map(|s| s.to_string());
        std::thread::spawn(move || {
            let res = http_json(&base, method, &path, body.as_ref(), tok.as_deref());
            match res {
                Ok(v) if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) => {
                    let _ = tx.send(VmBgResult::ActionDone { ok: true, msg: ok_label, need_refresh: true });
                }
                Ok(v) => {
                    let code = v.get("code").and_then(|x| x.as_str()).unwrap_or("");
                    if code == "ENGINE_NAME_CONFLICT" || code == "ISO_NAME_CONFLICT" {
                        let prompt = ConflictPrompt {
                            kind: if code == "ENGINE_NAME_CONFLICT" { "engine".to_string() } else { "iso".to_string() },
                            name: v.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                            existing_path: v.get("existingPath").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                            new_path: v.get("newPath").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                            message: v.get("message").and_then(|x| x.as_str()).unwrap_or("存在同名项，是否替换？").to_string(),
                        };
                        let _ = tx.send(VmBgResult::Conflict(prompt));
                    } else {
                        let msg = v.get("message").or_else(|| v.get("error")).and_then(|x| x.as_str()).unwrap_or("操作失败").to_string();
                        let _ = tx.send(VmBgResult::ActionDone { ok: false, msg, need_refresh: false });
                    }
                }
                Err(e) => {
                    let _ = tx.send(VmBgResult::ActionDone { ok: false, msg: e, need_refresh: false });
                }
            }
        });
    }

    pub fn render_window(&mut self, ctx: &egui::Context, base_url: &str, token: Option<&str>) {
        // 消费后台结果
        let mut need_refresh = false;
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                VmBgResult::Refreshed { env, vms, install, err } => {
                    self.loading = false;
                    if let Some(e) = env {
                        if self.storage_root_input.is_empty() {
                            self.storage_root_input = e.storage_root.clone();
                        }
                        if self.form_iso.is_empty() && !e.last_iso_path.is_empty() {
                            self.form_iso = e.last_iso_path.clone();
                        }
                        self.env = e;
                    }
                    if let Some(ins) = install {
                        self.install_progress = ins;
                    }
                    self.vms = vms;
                    if let Some(em) = err {
                        self.notice = Some((false, em));
                    }
                }
                VmBgResult::ProgressPolled { install, qemu_installed } => {
                    self.polling_progress = false;
                    self.install_progress = install;
                    if qemu_installed {
                        self.env.qemu_installed = true;
                    }
                }
                VmBgResult::PickedEngineExe(p) => {
                    self.local_import_path = p.clone();
                    self.install_progress = EngineInstallProgress {
                        state: "installing".to_string(),
                        percent: 30,
                        message: "正在导入本地 QEMU 引擎…".to_string(),
                    };
                    self.dispatch_post(
                        base_url,
                        token,
                        "POST",
                        "/api/vms/engine/import".to_string(),
                        Some(json!({ "path": p })),
                        "已开始导入本地 QEMU 安装包".to_string(),
                    );
                }
                VmBgResult::PickedIsoFile(p) => {
                    self.form_iso = p.clone();
                    self.dispatch_post(
                        base_url,
                        token,
                        "POST",
                        "/api/vms/iso/save".to_string(),
                        Some(json!({ "path": p })),
                        "已记住该 ISO 镜像路径".to_string(),
                    );
                }
                VmBgResult::Conflict(prompt) => {
                    self.loading = false;
                    self.install_progress.state = "idle".to_string();
                    self.pending_conflict = Some(prompt);
                }
                VmBgResult::ScreenFrame { rgba, width, height } => {
                    self.viewer_fetching = false;
                    self.viewer_size = [width, height];
                    let img = egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba);
                    match &mut self.viewer_tex {
                        Some(tex) => tex.set(img, egui::TextureOptions::LINEAR),
                        None => {
                            self.viewer_tex = Some(ctx.load_texture(
                                "soul_vm_live_screen",
                                img,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                }
                VmBgResult::ScreenFetchFailed => {
                    self.viewer_fetching = false;
                }
                VmBgResult::ActionDone { ok, msg, need_refresh: nr } => {
                    self.loading = false;
                    self.notice = Some((ok, msg));
                    if nr { need_refresh = true; }
                }
            }
        }
        if need_refresh {
            self.trigger_refresh(base_url, token);
        }

        // 若正在下载/安装 QEMU 引擎，静默轮询进度条（绝不触发「刷新」按钮闪烁）
        let is_installing = matches!(
            self.install_progress.state.as_str(),
            "resolving" | "downloading" | "installing"
        );
        if self.open && is_installing && !self.polling_progress {
            let should_poll = self
                .last_poll_at
                .map(|t| t.elapsed() >= Duration::from_millis(600))
                .unwrap_or(true);
            if should_poll {
                self.last_poll_at = Some(std::time::Instant::now());
                self.poll_install_progress(base_url, token);
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }

        if !self.open && !self.viewer_open && self.edit_vm.is_none() {
            return;
        }

        let tp = crate::theme::active_palette();
        if self.open {
        let win_frame = egui::Frame::window(&ctx.style())
            .fill(tp.bg_card)
            .stroke(egui::Stroke::new(1.0_f32, tp.hairline));

        let mut is_open = self.open;
        egui::Window::new("🖥 Soul VM · 内置虚拟机工作台")
            .open(&mut is_open)
            .frame(win_frame)
            .default_size(Vec2::new(840.0, 580.0))
            .min_size(Vec2::new(680.0, 420.0))
            .resizable([true, true])
            .vscroll(false)
            .show(ctx, |ui| {
                // 统一窗口内深色控件样式（深色按钮底 + 高对比度亮白文字，彻底解决灰底白字看不清）
                let mut vis = egui::Visuals::dark();
                vis.override_text_color = Some(tp.text_primary);
                vis.extreme_bg_color = tp.surface_0;
                vis.widgets.inactive.weak_bg_fill = tp.surface_2;
                vis.widgets.inactive.bg_fill = tp.surface_2;
                vis.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, tp.hairline);
                vis.widgets.hovered.weak_bg_fill = tp.surface_3;
                vis.widgets.hovered.bg_fill = tp.surface_3;
                vis.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, tp.accent_primary);
                vis.widgets.active.weak_bg_fill = tp.surface_3;
                vis.widgets.active.bg_fill = tp.surface_3;
                *ui.visuals_mut() = vis;

                // 1. 顶部环境与存储栏
                ui.horizontal(|ui| {
                    let accel_col = if self.env.whpx_supported { Color32::from_rgb(59, 232, 176) } else { Color32::from_rgb(255, 190, 85) };
                    let qemu_col = if self.env.qemu_installed { Color32::from_rgb(59, 232, 176) } else { Color32::from_rgb(255, 107, 139) };
                    ui.label(RichText::new(format!(
                        "宿主机 {} 线程 · {} MB",
                        self.env.host_threads, self.env.total_mem_mb
                    )).size(12.0));
                    ui.separator();
                    ui.label(RichText::new(if self.env.qemu_installed { "QEMU 引擎：" } else { "QEMU 未安装（独立按需分发）" }).size(12.0).color(qemu_col));
                    if self.env.qemu_installed && !is_installing {
                        let active_label = if self.env.active_engine_name.is_empty() {
                            "默认 QEMU".to_string()
                        } else {
                            self.env.active_engine_name.clone()
                        };
                        let engines_snapshot = self.env.qemu_engines.clone();
                        let mut select_engine_name: Option<String> = None;
                        let mut remove_engine_name: Option<String> = None;
                        egui::ComboBox::from_id_salt("soul_vm_engine_combo")
                            .selected_text(RichText::new(&active_label).size(12.0).color(tp.text_primary))
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                apply_dropdown_visuals(ui);
                                let total = engines_snapshot.len();
                                for (idx, eng) in engines_snapshot.iter().enumerate() {
                                    let is_sel = eng.name == active_label;
                                    let (clicked, removed) = render_saved_dropdown_row(
                                        ui,
                                        &eng.name,
                                        &eng.path,
                                        is_sel,
                                        tp.accent_primary,
                                        tp.text_primary,
                                        tp.text_muted,
                                        "从列表中移除该引擎记录",
                                    );
                                    if clicked && !is_sel {
                                        select_engine_name = Some(eng.name.clone());
                                        ui.close_menu();
                                    }
                                    if removed {
                                        remove_engine_name = Some(eng.name.clone());
                                        ui.close_menu();
                                    }
                                    if idx + 1 < total {
                                        ui.add_space(2.0);
                                        ui.separator();
                                        ui.add_space(2.0);
                                    }
                                }
                            });
                        if let Some(name) = remove_engine_name {
                            self.dispatch_post(
                                base_url,
                                token,
                                "POST",
                                "/api/vms/engine/remove".to_string(),
                                Some(json!({ "name": name })),
                                format!("已从列表移除 QEMU 引擎「{name}」"),
                            );
                        } else if let Some(name) = select_engine_name {
                            self.dispatch_post(
                                base_url,
                                token,
                                "POST",
                                "/api/vms/engine/select".to_string(),
                                Some(json!({ "name": name })),
                                format!("已切换 QEMU 引擎为「{name}」"),
                            );
                        }
                        if ui.button(RichText::new("＋ 导入引擎").size(12.0).color(tp.text_primary)).on_hover_text("导入新 QEMU 安装包 (.exe) 与现有引擎共存").clicked() {
                            let tx = self.tx.clone();
                            std::thread::spawn(move || {
                                if let Some(p) = open_native_file_dialog("选择本地 QEMU 安装包 (.exe)", "QEMU 安装包 (*.exe)|*.exe|所有文件 (*.*)|*.*") {
                                    let _ = tx.send(VmBgResult::PickedEngineExe(p));
                                }
                            });
                        }
                    } else if !self.env.qemu_installed && !is_installing {
                        if ui.button("⬇ 一键下载 QEMU 引擎").clicked() {
                            self.install_progress = EngineInstallProgress {
                                state: "resolving".to_string(),
                                percent: 1,
                                message: "正在启动 QEMU 引擎下载…".to_string(),
                            };
                            let custom_url = if self.show_custom_url { self.custom_download_url.trim().to_string() } else { String::new() };
                            let body = if custom_url.is_empty() { json!({}) } else { json!({ "url": custom_url }) };
                            self.dispatch_post(base_url, token, "POST", "/api/vms/engine/install".to_string(), Some(body), "已开始后台下载 QEMU 引擎".to_string());
                        }
                        if ui.button(RichText::new("?").color(tp.text_primary)).clicked() {
                            self.show_download_help = !self.show_download_help;
                        }
                        if ui.button(RichText::new("🔗 自定义链接").color(tp.text_primary)).clicked() {
                            self.show_custom_url = !self.show_custom_url;
                        }
                        if ui.button(RichText::new("📂 本地导入").color(tp.text_primary)).clicked() {
                            let tx = self.tx.clone();
                            std::thread::spawn(move || {
                                if let Some(p) = open_native_file_dialog("选择本地 QEMU 安装包 (.exe)", "QEMU 安装包 (*.exe)|*.exe|所有文件 (*.*)|*.*") {
                                    let _ = tx.send(VmBgResult::PickedEngineExe(p));
                                }
                            });
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new(format!("加速: {}", self.env.recommended_accel.to_uppercase())).size(12.0).color(accel_col));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(if self.loading { "刷新中..." } else { "↻ 刷新" }).clicked() {
                            self.trigger_refresh(base_url, token);
                        }
                    });
                });

                if self.show_download_help {
                    ui.add_space(4.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.label(RichText::new("如果下载速度慢或失败，请用浏览器打开下方 2025 正式稳定版直链手动下载，再点「📂 本地导入」安装：").size(12.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("https://qemu.weilnetz.de/w64/2025/qemu-w64-setup-20251224.exe").monospace().color(tp.accent_primary));
                            if ui.button("📋 复制链接").clicked() {
                                ui.ctx().copy_text("https://qemu.weilnetz.de/w64/2025/qemu-w64-setup-20251224.exe".to_string());
                                self.notice = Some((true, "已复制稳定版 QEMU 下载链接到剪贴板".to_string()));
                            }
                        });
                    });
                }

                if self.show_custom_url && !self.env.qemu_installed && !is_installing {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("自定义下载链接：");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.custom_download_url)
                                .desired_width(480.0)
                                .hint_text("留空则默认从官方源下载；可填入镜像直链 (.exe)"),
                        );
                    });
                }

                if self.show_local_import && !self.env.qemu_installed && !is_installing {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("本地引擎路径：");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.local_import_path)
                                .desired_width(430.0)
                                .hint_text("填入已下载的 qemu-w64-setup.exe 或已解压的 QEMU 文件夹路径"),
                        );
                        if ui.button("确认导入").clicked() {
                            let p = self.local_import_path.trim().to_string();
                            if !p.is_empty() {
                                self.install_progress = EngineInstallProgress {
                                    state: "installing".to_string(),
                                    percent: 30,
                                    message: "正在导入本地 QEMU 引擎…".to_string(),
                                };
                                self.dispatch_post(
                                    base_url,
                                    token,
                                    "POST",
                                    "/api/vms/engine/import".to_string(),
                                    Some(json!({ "path": p })),
                                    "已提交本地 QEMU 引擎导入".to_string(),
                                );
                            }
                        }
                    });
                }

                if is_installing || self.install_progress.state == "error" || (self.install_progress.state == "done" && !self.install_progress.message.is_empty()) {
                    ui.add_space(4.0);
                    let frac = (self.install_progress.percent as f32 / 100.0).clamp(0.0, 1.0);
                    let bar = egui::ProgressBar::new(frac)
                        .show_percentage()
                        .text(&self.install_progress.message);
                    ui.add(bar);
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("存储目录：");
                    ui.add(egui::TextEdit::singleline(&mut self.storage_root_input).desired_width(480.0));
                    if ui.button("保存路径").clicked() {
                        let next = self.storage_root_input.trim().to_string();
                        self.dispatch_post(base_url, token, "POST", "/api/vms/settings".to_string(), Some(json!({ "storageRoot": next })), "已更新 Soul VM 存储目录".to_string());
                    }
                });

                if let Some(conflict) = self.pending_conflict.clone() {
                    ui.add_space(4.0);
                    egui::Frame::group(ui.style())
                        .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(255, 190, 85)))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&conflict.message).strong().size(12.5).color(Color32::from_rgb(255, 190, 85)));
                            ui.label(RichText::new(format!("已有路径：{}", conflict.existing_path)).size(11.0).color(tp.text_muted));
                            ui.label(RichText::new(format!("新路径：{}", conflict.new_path)).size(11.0).color(tp.text_primary));
                            ui.horizontal(|ui| {
                                if ui.button("确认替换").clicked() {
                                    self.pending_conflict = None;
                                    if conflict.kind == "engine" {
                                        self.install_progress = EngineInstallProgress {
                                            state: "installing".to_string(),
                                            percent: 30,
                                            message: format!("正在替换 QEMU 引擎「{}」…", conflict.name),
                                        };
                                        self.dispatch_post(
                                            base_url,
                                            token,
                                            "POST",
                                            "/api/vms/engine/import".to_string(),
                                            Some(json!({ "path": conflict.new_path, "overwrite": true })),
                                            format!("已开始替换 QEMU 引擎「{}」", conflict.name),
                                        );
                                    } else {
                                        self.form_iso = conflict.new_path.clone();
                                        self.dispatch_post(
                                            base_url,
                                            token,
                                            "POST",
                                            "/api/vms/iso/save".to_string(),
                                            Some(json!({ "path": conflict.new_path, "overwrite": true })),
                                            format!("已替换同名 ISO「{}」", conflict.name),
                                        );
                                    }
                                }
                                if ui.button("取消").clicked() {
                                    self.pending_conflict = None;
                                }
                            });
                        });
                }

                if let Some((ok, ref msg)) = self.notice {
                    let col = if ok { Color32::from_rgb(59, 232, 176) } else { Color32::from_rgb(255, 107, 139) };
                    ui.label(RichText::new(msg).size(12.0).color(col));
                }

                ui.separator();

                // 2. 左右分栏：左侧新建表单，右侧实例列表
                ui.columns(2, |cols| {
                    // 左侧：新建虚拟机（VMware 风格分组配置）
                    cols[0].heading("新建 Soul VM（硬件配置）");
                    cols[0].add_space(6.0);
                    egui::Frame::group(cols[0].style()).show(&mut cols[0], |ui| {
                        ui.label(RichText::new("① 系统与安装介质").strong());
                        ui.horizontal(|ui| {
                            ui.label("名称：");
                            ui.text_edit_singleline(&mut self.form_name);
                        });
                        ui.horizontal(|ui| {
                            ui.label("客户机系统：");
                            if ui.selectable_value(&mut self.form_os_preset, "linux".to_string(), "Linux（主力）").clicked() {
                                self.form_disk_bus = "virtio-scsi".to_string();
                            }
                            if ui.selectable_value(&mut self.form_os_preset, "windows".to_string(), "Windows（免驱）").clicked() {
                                self.form_disk_bus = "sata".to_string();
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("ISO 镜像：");
                            ui.add(egui::TextEdit::singleline(&mut self.form_iso).desired_width(155.0).hint_text("留空则稍后安装系统"));
                            if ui.button("📂 浏览").clicked() {
                                let tx = self.tx.clone();
                                std::thread::spawn(move || {
                                    if let Some(p) = open_native_file_dialog("选择系统镜像 (.iso)", "光盘镜像 (*.iso)|*.iso|所有文件 (*.*)|*.*") {
                                        let _ = tx.send(VmBgResult::PickedIsoFile(p));
                                    }
                                });
                            }
                            if !self.env.saved_isos.is_empty() {
                                let isos_snapshot = self.env.saved_isos.clone();
                                let mut chosen_iso: Option<String> = None;
                                let mut remove_iso: Option<String> = None;
                                egui::ComboBox::from_id_salt("soul_vm_iso_combo")
                                    .selected_text(RichText::new("历史镜像").size(11.5).color(tp.text_primary))
                                    .width(82.0)
                                    .show_ui(ui, |ui| {
                                        apply_dropdown_visuals(ui);
                                        let total = isos_snapshot.len();
                                        for (idx, iso) in isos_snapshot.iter().enumerate() {
                                            let is_sel = self.form_iso.eq_ignore_ascii_case(&iso.path);
                                            let (clicked, removed) = render_saved_dropdown_row(
                                                ui,
                                                &iso.name,
                                                &iso.path,
                                                is_sel,
                                                tp.accent_primary,
                                                tp.text_primary,
                                                tp.text_muted,
                                                "从历史镜像中移除",
                                            );
                                            if clicked {
                                                chosen_iso = Some(iso.path.clone());
                                                ui.close_menu();
                                            }
                                            if removed {
                                                remove_iso = Some(iso.path.clone());
                                                ui.close_menu();
                                            }
                                            if idx + 1 < total {
                                                ui.add_space(2.0);
                                                ui.separator();
                                                ui.add_space(2.0);
                                            }
                                        }
                                    });
                                if let Some(p) = remove_iso {
                                    if self.form_iso.eq_ignore_ascii_case(&p) {
                                        self.form_iso.clear();
                                    }
                                    self.dispatch_post(
                                        base_url,
                                        token,
                                        "POST",
                                        "/api/vms/iso/remove".to_string(),
                                        Some(json!({ "path": p })),
                                        "已移除该历史镜像记录".to_string(),
                                    );
                                } else if let Some(p) = chosen_iso {
                                    self.form_iso = p.clone();
                                    self.dispatch_post(
                                        base_url,
                                        token,
                                        "POST",
                                        "/api/vms/iso/save".to_string(),
                                        Some(json!({ "path": p })),
                                        "已切换并记住该 ISO 镜像".to_string(),
                                    );
                                }
                            }
                        });
                    });
                    cols[0].add_space(4.0);
                    egui::Frame::group(cols[0].style()).show(&mut cols[0], |ui| {
                        ui.label(RichText::new("② 固件、处理器与内存").strong());
                        ui.horizontal(|ui| {
                            ui.label("固件类型：");
                            ui.selectable_value(&mut self.form_firmware, "bios".to_string(), "BIOS (Legacy)");
                            ui.selectable_value(&mut self.form_firmware, "uefi".to_string(), "UEFI");
                        });
                        let max_c = self.env.max_safe_cores.max(2);
                        let max_m = self.env.max_safe_mem_mb.max(2048);
                        ui.add(egui::Slider::new(&mut self.form_cores, 1..=max_c).text("CPU 核心数"));
                        ui.add(egui::Slider::new(&mut self.form_mem_mb, 512..=max_m).step_by(256.0).text("内存 (MB)"));
                    });
                    cols[0].add_space(4.0);
                    egui::Frame::group(cols[0].style()).show(&mut cols[0], |ui| {
                        ui.label(RichText::new("③ 磁盘、网络与显示").strong());
                        ui.horizontal(|ui| {
                            ui.label("磁盘总线：");
                            ui.selectable_value(&mut self.form_disk_bus, "virtio-scsi".to_string(), "VirtIO-SCSI");
                            ui.selectable_value(&mut self.form_disk_bus, "sata".to_string(), "SATA");
                            ui.selectable_value(&mut self.form_disk_bus, "nvme".to_string(), "NVMe");
                        });
                        ui.add(egui::Slider::new(&mut self.form_disk_gb, 4..=256).text("动态磁盘上限 (GB)"));
                        ui.checkbox(&mut self.form_net_nat, "NAT 网络网关（关闭即纯离线沙箱）");
                        ui.horizontal(|ui| {
                            ui.label("默认显示：");
                            ui.selectable_value(&mut self.form_display, "window".to_string(), "可视化窗口");
                            ui.selectable_value(&mut self.form_display, "headless".to_string(), "静默后台（给 Soul 用）");
                        });
                        input_left_slider_right(
                            ui,
                            "画面刷新间隔",
                            &mut self.form_screen_refresh_ms,
                            &mut self.form_screen_refresh_str,
                            16..=500,
                            "ms",
                        );
                        input_left_slider_right(
                            ui,
                            "鼠标同步间隔",
                            &mut self.form_mouse_sync_ms,
                            &mut self.form_mouse_sync_str,
                            8..=200,
                            "ms",
                        );
                    });
                    cols[0].add_space(6.0);
                    if cols[0].button("＋ 创建虚拟机").clicked() {
                        let body = json!({
                            "name": self.form_name.trim(),
                            "osPreset": self.form_os_preset,
                            "firmware": self.form_firmware,
                            "diskBus": self.form_disk_bus,
                            "display": self.form_display,
                            "isoPath": self.form_iso.trim(),
                            "cores": self.form_cores,
                            "memoryMb": self.form_mem_mb,
                            "diskGb": self.form_disk_gb,
                            "netMode": if self.form_net_nat { "nat" } else { "offline" },
                            "screenRefreshMs": self.form_screen_refresh_ms,
                            "mouseSyncMs": self.form_mouse_sync_ms,
                        });
                        self.dispatch_post(base_url, token, "POST", "/api/vms".to_string(), Some(body), format!("已创建虚拟机「{}」", self.form_name.trim()));
                    }

                    // 右侧：已有虚拟机列表
                    cols[1].heading(format!("已创建虚拟机 ({})", self.vms.len()));
                    cols[1].add_space(6.0);
                    ScrollArea::vertical().auto_shrink([false, false]).show(&mut cols[1], |ui| {
                        if self.vms.is_empty() {
                            ui.label(RichText::new("暂无虚拟机，请在左侧新建一台 Soul VM。").color(Color32::GRAY));
                        }
                        let list = self.vms.clone();
                        for vm in list {
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(&vm.name);
                                    let st_col = if vm.running { Color32::from_rgb(59, 232, 176) } else { Color32::GRAY };
                                    ui.label(RichText::new(if vm.running { "● 运行中" } else { "○ 已关机" }).color(st_col));
                                });
                                let used_mb = (vm.disk_used_bytes as f64) / (1024.0 * 1024.0);
                                ui.label(RichText::new(format!(
                                    "{} 核 · {} MB · 磁盘上限 {} GB（已占 {:.1} MB）· 网关: {}",
                                    vm.cores, vm.memory_mb, vm.disk_gb, used_mb, vm.net_mode
                                )).size(11.5));
                                if let Some(ref iso) = vm.iso_path {
                                    ui.label(RichText::new(format!("ISO: {iso}")).size(11.0).color(Color32::LIGHT_GRAY));
                                }
                                ui.horizontal(|ui| {
                                    if ui.add_enabled(!vm.running, egui::Button::new("▶ 开机")).clicked() {
                                        // 后台静默拉起 + 自动打开内嵌画面（以后关画面只收起不关机）
                                        self.dispatch_post(base_url, token, "POST", format!("/api/vms/{}/start", vm.id), Some(json!({ "headless": true })), format!("已后台启动「{}」", vm.name));
                                        self.viewer_vm_id = vm.id.clone();
                                        self.viewer_vm_name = vm.name.clone();
                                        self.viewer_open = true;
                                    }
                                    if ui.add_enabled(vm.running, egui::Button::new("■ 关机")).clicked() {
                                        if self.viewer_vm_id == vm.id {
                                            self.viewer_open = false;
                                        }
                                        self.dispatch_post(base_url, token, "POST", format!("/api/vms/{}/stop", vm.id), Some(json!({})), format!("已关闭「{}」", vm.name));
                                    }
                                    if ui.add_enabled(vm.running, egui::Button::new("🖥 打开画面")).clicked() {
                                        self.viewer_vm_id = vm.id.clone();
                                        self.viewer_vm_name = vm.name.clone();
                                        self.viewer_open = true;
                                    }
                                    if ui.add_enabled(!vm.running, egui::Button::new("📸 快照")).clicked() {
                                        self.dispatch_post(base_url, token, "POST", format!("/api/vms/{}/snapshots", vm.id), Some(json!({})), format!("已为「{}」创建快照", vm.name));
                                    }
                                    if ui.button("⚙ 设置").clicked() {
                                        self.edit_vm = Some(VmEditState {
                                            id: vm.id.clone(),
                                            name: vm.name.clone(),
                                            iso_path: vm.iso_path.clone().unwrap_or_default(),
                                            cores: vm.cores,
                                            memory_mb: vm.memory_mb,
                                            net_nat: vm.net_mode != "offline",
                                            screen_refresh_ms: vm.screen_refresh_ms,
                                            screen_refresh_str: vm.screen_refresh_ms.to_string(),
                                            mouse_sync_ms: vm.mouse_sync_ms,
                                            mouse_sync_str: vm.mouse_sync_ms.to_string(),
                                        });
                                    }
                                    if ui.button("🗑 删除").clicked() {
                                        self.dispatch_post(base_url, token, "DELETE", format!("/api/vms/{}", vm.id), None, format!("已删除「{}」", vm.name));
                                    }
                                });
                            });
                            ui.add_space(6.0);
                        }
                    });
                });
            });
        self.open = is_open;
        }

        // ── 内嵌实时画面窗（点 × 只收起画面回到静默后台，绝不关机） ──
        if self.viewer_open && !self.viewer_vm_id.is_empty() {
            let (cur_refresh_ms, cur_mouse_ms) = self
                .vms
                .iter()
                .find(|v| v.id == self.viewer_vm_id)
                .map(|v| (v.screen_refresh_ms.clamp(16, 500), v.mouse_sync_ms.clamp(8, 200)))
                .unwrap_or((33, 16));
            if !self.viewer_fetching {
                let due = self
                    .viewer_last_fetch
                    .map(|t| t.elapsed() >= Duration::from_millis(cur_refresh_ms as u64))
                    .unwrap_or(true);
                if due {
                    self.viewer_fetching = true;
                    self.viewer_last_fetch = Some(std::time::Instant::now());
                    let tx = self.tx.clone();
                    let base = base_url.to_string();
                    let tok = token.map(|s| s.to_string());
                    let vid = self.viewer_vm_id.clone();
                    std::thread::spawn(move || {
                        let url_path = format!("/api/vms/{vid}/screen.png");
                        match http_bytes(&base, &url_path, tok.as_deref()) {
                            Ok(bytes) => {
                                if let Ok(img) = image::load_from_memory(&bytes) {
                                    let rgba = img.to_rgba8();
                                    let (w, h) = rgba.dimensions();
                                    let _ = tx.send(VmBgResult::ScreenFrame {
                                        rgba: rgba.into_raw(),
                                        width: w as usize,
                                        height: h as usize,
                                    });
                                    return;
                                }
                                let _ = tx.send(VmBgResult::ScreenFetchFailed);
                            }
                            Err(_) => {
                                let _ = tx.send(VmBgResult::ScreenFetchFailed);
                            }
                        }
                    });
                }
            }
            ctx.request_repaint_after(Duration::from_millis((cur_refresh_ms as u64).min(33)));

            let mut v_open = self.viewer_open;
            let title = format!("🖥 Soul VM 实时画面 · {}（关闭仅收起，不关机）", self.viewer_vm_name);
            let viewer_frame = egui::Frame::window(&ctx.style())
                .fill(tp.bg_card)
                .stroke(egui::Stroke::new(1.0_f32, tp.hairline));
            let vid_for_input = self.viewer_vm_id.clone();
            egui::Window::new(title)
                .open(&mut v_open)
                .frame(viewer_frame)
                .default_size(Vec2::new(820.0, 560.0))
                .min_size(Vec2::new(480.0, 340.0))
                .resizable([true, true])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("左键/右键点击画面可直接操控虚拟机 · 关闭此窗口仅切回静默后台，Soul 可继续使用").size(11.5).color(tp.text_muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Esc").clicked() {
                                fire_vm_post(base_url, token, format!("/api/vms/{vid_for_input}/key"), json!({ "keys": ["esc"] }));
                            }
                            if ui.small_button("回车").clicked() {
                                fire_vm_post(base_url, token, format!("/api/vms/{vid_for_input}/key"), json!({ "keys": ["ret"] }));
                            }
                        });
                    });
                    ui.separator();
                    let avail = ui.available_size();
                    if let Some(ref tex) = self.viewer_tex {
                        let [sw, sh] = self.viewer_size;
                        let aspect = (sw.max(1) as f32) / (sh.max(1) as f32);
                        let mut draw_w = avail.x.max(200.0);
                        let mut draw_h = draw_w / aspect;
                        if draw_h > avail.y.max(150.0) {
                            draw_h = avail.y.max(150.0);
                            draw_w = draw_h * aspect;
                        }
                        let resp = ui.add(
                            egui::Image::new((tex.id(), Vec2::new(draw_w, draw_h)))
                                .sense(egui::Sense::click_and_drag()),
                        );
                        let rect = resp.rect;
                        // 1. 鼠标悬停隐藏宿主机指针，直接操控虚拟机里的黑色小鼠标（30ms 节流实时同步）
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                            if let Some(pos) = ui.ctx().pointer_hover_pos() {
                                let moved_enough = self
                                    .viewer_last_move_pos
                                    .map(|p| p.distance(pos) >= 1.5)
                                    .unwrap_or(true);
                                let time_ok = self
                                    .viewer_last_move_at
                                    .map(|t| t.elapsed() >= Duration::from_millis(cur_mouse_ms as u64))
                                    .unwrap_or(true);
                                if moved_enough && time_ok {
                                    self.viewer_last_move_pos = Some(pos);
                                    self.viewer_last_move_at = Some(std::time::Instant::now());
                                    let rx = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                                    let ry = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                                    fire_vm_post(base_url, token, format!("/api/vms/{vid_for_input}/mouse"), json!({ "x": rx, "y": ry, "action": "move" }));
                                }
                            }
                        }
                        // 2. 左键 / 右键 / 双击
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let rx = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                            let ry = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                            if resp.double_clicked() {
                                self.viewer_focused = true;
                                fire_vm_post(base_url, token, format!("/api/vms/{vid_for_input}/mouse"), json!({ "x": rx, "y": ry, "action": "double_click" }));
                            } else if resp.clicked() {
                                self.viewer_focused = true;
                                fire_vm_post(base_url, token, format!("/api/vms/{vid_for_input}/mouse"), json!({ "x": rx, "y": ry, "action": "click" }));
                            } else if resp.secondary_clicked() {
                                self.viewer_focused = true;
                                fire_vm_post(base_url, token, format!("/api/vms/{vid_for_input}/mouse"), json!({ "x": rx, "y": ry, "action": "right_click" }));
                            }
                        }
                        // 3. 键盘透传（鼠标在画面内或刚点过画面，且不在其他文本输入框里时）
                        if (resp.hovered() || self.viewer_focused) && !ui.ctx().wants_keyboard_input() {
                            let keys_to_send = ui.ctx().input(|i| {
                                let mut out: Vec<Vec<String>> = Vec::new();
                                for ev in &i.events {
                                    match ev {
                                        egui::Event::Text(s) => {
                                            for ch in s.chars() {
                                                if let Some(k) = char_to_qcodes(ch) {
                                                    out.push(k);
                                                }
                                            }
                                        }
                                        egui::Event::Key { key, pressed: true, .. } => {
                                            let q = match key {
                                                egui::Key::Enter => Some("ret"),
                                                egui::Key::Backspace => Some("backspace"),
                                                egui::Key::Tab => Some("tab"),
                                                egui::Key::Escape => Some("esc"),
                                                egui::Key::Delete => Some("delete"),
                                                egui::Key::ArrowUp => Some("up"),
                                                egui::Key::ArrowDown => Some("down"),
                                                egui::Key::ArrowLeft => Some("left"),
                                                egui::Key::ArrowRight => Some("right"),
                                                _ => None,
                                            };
                                            if let Some(code) = q {
                                                out.push(vec![code.to_string()]);
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                out
                            });
                            for k in keys_to_send {
                                fire_vm_post(base_url, token, format!("/api/vms/{vid_for_input}/key"), json!({ "keys": k }));
                            }
                        }
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label(RichText::new("正在连接虚拟机实时画面…").color(tp.text_muted));
                        });
                    }
                });
            self.viewer_open = v_open;
        }

        // ── 单台虚拟机设置弹窗 ──
        if let Some(mut ed) = self.edit_vm.clone() {
            let mut keep_open = true;
            let mut do_save = false;
            let mut do_cancel = false;
            let max_c = self.env.max_safe_cores.max(2);
            let max_m = self.env.max_safe_mem_mb.max(2048);
            let edit_frame = egui::Frame::window(&ctx.style())
                .fill(tp.bg_card)
                .stroke(egui::Stroke::new(1.0_f32, tp.hairline));
            egui::Window::new(format!("⚙ 虚拟机设置 · {}", ed.name))
                .open(&mut keep_open)
                .frame(edit_frame)
                .default_size(Vec2::new(430.0, 320.0))
                .resizable([true, true])
                .show(ctx, |ui| {
                    let mut vis = egui::Visuals::dark();
                    vis.override_text_color = Some(tp.text_primary);
                    vis.extreme_bg_color = tp.surface_0;
                    vis.widgets.inactive.weak_bg_fill = tp.surface_2;
                    vis.widgets.inactive.bg_fill = tp.surface_2;
                    vis.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, tp.hairline);
                    *ui.visuals_mut() = vis;

                    ui.horizontal(|ui| {
                        ui.label("名称：");
                        ui.text_edit_singleline(&mut ed.name);
                    });
                    ui.horizontal(|ui| {
                        ui.label("ISO 镜像：");
                        ui.add(egui::TextEdit::singleline(&mut ed.iso_path).desired_width(250.0).hint_text("留空表示不挂光盘"));
                        if ui.button("清空").clicked() {
                            ed.iso_path.clear();
                        }
                    });
                    ui.add(egui::Slider::new(&mut ed.cores, 1..=max_c).text("CPU 核心数"));
                    ui.add(egui::Slider::new(&mut ed.memory_mb, 512..=max_m).step_by(256.0).text("内存 (MB)"));
                    ui.checkbox(&mut ed.net_nat, "NAT 网络网关（关闭即纯离线沙箱）");
                    ui.separator();
                    ui.label(RichText::new("实时画面与键鼠响应（支持开机热调整）").size(12.0).color(tp.accent_primary));
                    input_left_slider_right(ui, "画面刷新间隔", &mut ed.screen_refresh_ms, &mut ed.screen_refresh_str, 16..=500, "ms");
                    input_left_slider_right(ui, "鼠标同步间隔", &mut ed.mouse_sync_ms, &mut ed.mouse_sync_str, 8..=200, "ms");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("💾 保存配置").clicked() {
                            do_save = true;
                        }
                        if ui.button("取消").clicked() {
                            do_cancel = true;
                        }
                    });
                });
            if do_save {
                let body = json!({
                    "name": ed.name.trim(),
                    "isoPath": ed.iso_path.trim(),
                    "cores": ed.cores,
                    "memoryMb": ed.memory_mb,
                    "netMode": if ed.net_nat { "nat" } else { "offline" },
                    "screenRefreshMs": ed.screen_refresh_ms,
                    "mouseSyncMs": ed.mouse_sync_ms,
                });
                self.dispatch_post(
                    base_url,
                    token,
                    "PATCH",
                    format!("/api/vms/{}", ed.id),
                    Some(body),
                    format!("已保存「{}」配置", ed.name.trim()),
                );
                self.edit_vm = None;
            } else if keep_open && !do_cancel {
                self.edit_vm = Some(ed);
            } else {
                self.edit_vm = None;
            }
        }
    }
}

/// 左边数字输入框 + 右边滑块双向联动控件
fn input_left_slider_right(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut u32,
    text_buf: &mut String,
    range: std::ops::RangeInclusive<u32>,
    unit: &str,
) {
    let min_v = *range.start();
    let max_v = *range.end();
    ui.horizontal(|ui| {
        ui.label(format!("{label}："));
        let edit_resp = ui.add(
            egui::TextEdit::singleline(text_buf)
                .desired_width(44.0)
                .horizontal_align(egui::Align::Center),
        );
        if edit_resp.changed() {
            if let Ok(parsed) = text_buf.trim().parse::<u32>() {
                *val = parsed.clamp(min_v, max_v);
            }
        } else if edit_resp.lost_focus() {
            *text_buf = val.to_string();
        }
        ui.label(unit);
        let prev = *val;
        if ui.add(egui::Slider::new(val, range).show_value(false)).changed() || *val != prev {
            *text_buf = val.to_string();
        }
    });
}

fn char_to_qcodes(ch: char) -> Option<Vec<String>> {
    let v: Vec<&str> = match ch {
        ' ' => vec!["spc"],
        '.' => vec!["dot"],
        ',' => vec!["comma"],
        '/' => vec!["slash"],
        '?' => vec!["shift", "slash"],
        '-' => vec!["minus"],
        '_' => vec!["shift", "minus"],
        '=' => vec!["equal"],
        '+' => vec!["shift", "equal"],
        ':' => vec!["shift", "semicolon"],
        ';' => vec!["semicolon"],
        '&' => vec!["shift", "7"],
        '%' => vec!["shift", "5"],
        '#' => vec!["shift", "3"],
        '@' => vec!["shift", "2"],
        '|' => vec!["shift", "backslash"],
        '"' => vec!["shift", "apostrophe"],
        '\'' => vec!["apostrophe"],
        c if c.is_ascii_lowercase() || c.is_ascii_digit() => return Some(vec![c.to_string()]),
        c if c.is_ascii_uppercase() => return Some(vec!["shift".to_string(), c.to_ascii_lowercase().to_string()]),
        _ => return None,
    };
    Some(v.into_iter().map(|s| s.to_string()).collect())
}

fn fire_vm_post(base_url: &str, token: Option<&str>, path: String, body: Value) {
    let base = base_url.to_string();
    let tok = token.map(|s| s.to_string());
    std::thread::spawn(move || {
        let _ = http_json(&base, "POST", &path, Some(&body), tok.as_deref());
    });
}

fn http_bytes(base_url: &str, path: &str, token: Option<&str>) -> Result<Vec<u8>, String> {
    let addr = base_url
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("127.0.0.1:7310");
    let mut stream = TcpStream::connect(addr).map_err(|e| format!("连接失败: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    let auto_tok = if token.is_some() {
        token.map(|s| s.to_string())
    } else {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("data").join("token.txt")))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    if let Some(ref t) = auto_tok {
        if !t.is_empty() {
            req.push_str(&format!("X-Soul-Token: {t}\r\n"));
        }
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| format!("发送失败: {e}"))?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| format!("读取失败: {e}"))?;
    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
        Ok(raw[pos + 4..].to_vec())
    } else {
        Err("无效响应".to_string())
    }
}

fn parse_env(e: &Value) -> VmEnvInfo {
    VmEnvInfo {
        host_threads: e.get("hostThreads").and_then(|x| x.as_u64()).unwrap_or(4) as u32,
        max_safe_cores: e.get("maxSafeCores").and_then(|x| x.as_u64()).unwrap_or(4) as u32,
        total_mem_mb: e.get("totalMemMb").and_then(|x| x.as_u64()).unwrap_or(8192) as u32,
        max_safe_mem_mb: e.get("maxSafeMemMb").and_then(|x| x.as_u64()).unwrap_or(4096) as u32,
        qemu_installed: e.pointer("/qemu/installed").and_then(|x| x.as_bool()).unwrap_or(false),
        qemu_dir: e.pointer("/qemu/dir").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        whpx_supported: e.get("whpxSupported").and_then(|x| x.as_bool()).unwrap_or(false),
        recommended_accel: e.get("recommendedAccel").and_then(|x| x.as_str()).unwrap_or("tcg").to_string(),
        storage_root: e.get("storageRoot").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        qemu_engines: parse_saved_items(e.get("qemuEngines")),
        active_engine_name: e.get("activeEngineName").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        saved_isos: parse_saved_items(e.get("savedIsos")),
        last_iso_path: e.get("lastIsoPath").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    }
}

fn apply_dropdown_visuals(ui: &mut egui::Ui) {
    let vis = ui.visuals_mut();
    vis.selection.bg_fill = Color32::TRANSPARENT;
    vis.selection.stroke = egui::Stroke::NONE;
    vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    vis.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    vis.widgets.inactive.bg_stroke = egui::Stroke::NONE;
    vis.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
    vis.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
    vis.widgets.hovered.bg_stroke = egui::Stroke::NONE;
    vis.widgets.active.weak_bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 28);
    vis.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 28);
    vis.widgets.active.bg_stroke = egui::Stroke::NONE;
}

#[allow(clippy::too_many_arguments)]
fn render_saved_dropdown_row(
    ui: &mut egui::Ui,
    name: &str,
    path: &str,
    is_sel: bool,
    accent: Color32,
    text_primary: Color32,
    text_muted: Color32,
    remove_tip: &str,
) -> (bool, bool) {
    let mut clicked = false;
    let mut removed = false;
    ui.horizontal(|ui| {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            name,
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(12.5),
                color: if is_sel { accent } else { text_primary },
                ..Default::default()
            },
        );
        job.append(
            &format!("\n{path}"),
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::proportional(10.5),
                color: text_muted,
                ..Default::default()
            },
        );
        if ui.selectable_label(false, job).clicked() {
            clicked = true;
        }
        ui.add_space(6.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let del_resp = ui
                .add(
                    egui::Button::new(RichText::new("×").size(12.0).color(text_muted))
                        .frame(false)
                        .min_size(Vec2::new(18.0, 18.0)),
                )
                .on_hover_text(remove_tip);
            if del_resp.clicked() {
                removed = true;
            }
        });
    });
    (clicked, removed)
}

fn parse_saved_items(v: Option<&Value>) -> Vec<SavedPathItem> {
    let mut out = Vec::new();
    if let Some(arr) = v.and_then(|x| x.as_array()) {
        for item in arr {
            let name = item.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let path = item.get("path").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if !name.is_empty() && !path.is_empty() {
                out.push(SavedPathItem { name, path });
            }
        }
    }
    out
}

fn parse_vm(v: &Value) -> Option<VmItem> {
    Some(VmItem {
        id: v.get("id")?.as_str()?.to_string(),
        name: v.get("name").and_then(|x| x.as_str()).unwrap_or("Soul VM").to_string(),
        cores: v.get("cores").and_then(|x| x.as_u64()).unwrap_or(2) as u32,
        memory_mb: v.get("memoryMb").and_then(|x| x.as_u64()).unwrap_or(2048) as u32,
        disk_gb: v.get("diskGb").and_then(|x| x.as_u64()).unwrap_or(20) as u32,
        disk_used_bytes: v.get("diskUsedBytes").and_then(|x| x.as_u64()).unwrap_or(0),
        iso_path: v.get("isoPath").and_then(|x| x.as_str()).map(|s| s.to_string()),
        net_mode: v.get("netMode").and_then(|x| x.as_str()).unwrap_or("nat").to_string(),
        running: v.get("running").and_then(|x| x.as_bool()).unwrap_or(false),
        vnc_port: v.get("vncPort").and_then(|x| x.as_u64()).map(|n| n as u16),
        screen_refresh_ms: v.get("screenRefreshMs").and_then(|x| x.as_u64()).unwrap_or(33) as u32,
        mouse_sync_ms: v.get("mouseSyncMs").and_then(|x| x.as_u64()).unwrap_or(16) as u32,
    })
}

/// 弹出 Windows 原生文件选择对话框（后台线程运行，不阻塞 UI）
fn open_native_file_dialog(title: &str, filter: &str) -> Option<String> {
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '{}'; $d.Filter = '{}'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.FileName }}",
        title.replace('\'', "''"),
        filter.replace('\'', "''"),
    );
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if chosen.is_empty() { None } else { Some(chosen) }
}

/// 极简本地回环 HTTP/1.1 JSON 客户端（零额外依赖）
fn http_json(base_url: &str, method: &str, path: &str, body: Option<&Value>, token: Option<&str>) -> Result<Value, String> {
    let addr = base_url
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("127.0.0.1:7310");
    let mut stream = TcpStream::connect(addr).map_err(|e| format!("连接 Core 失败: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(6)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));

    let payload = body.map(|b| b.to_string()).unwrap_or_default();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        payload.len()
    );
    let auto_tok = if token.is_some() {
        token.map(|s| s.to_string())
    } else {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("data").join("token.txt")))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    if let Some(ref t) = auto_tok {
        if !t.is_empty() {
            req.push_str(&format!("X-Soul-Token: {t}\r\n"));
        }
    }
    req.push_str("\r\n");
    req.push_str(&payload);

    stream.write_all(req.as_bytes()).map_err(|e| format!("发送请求失败: {e}"))?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| format!("读取响应失败: {e}"))?;
    let body_str = raw.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or(&raw).trim();
    serde_json::from_str::<Value>(body_str).map_err(|e| format!("解析响应失败: {e}"))
}
