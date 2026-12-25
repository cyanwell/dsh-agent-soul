//! Soul VM 原生可视化工作台（Wave C1 重构版：全量走 `ApiHub` + 统一视觉红线）
//!
//! 特性：
//! - 100% 复用 `api::ApiHub`（`hyper` + `X-Soul-Token` + HTTP 状态码校验 + 单队列键鼠节流），零裸 `TcpStream`；
//! - 惰性加载：仅当用户打开「工具 → 灵境虚拟机」时首次拉取 `/api/vms/env` 与 `/api/vms`，零启动开销；
//! - 严守视觉红线：零硬编码 RGB、零原生 Emoji、零原生 `Slider`/`ComboBox`/`checkbox`/`small_button`/`.strong()`；
//! - 文件选择器走后台线程，绝不阻塞主渲染循环。

use crate::api::{ApiHub, VmEvent};
use crate::theme::{active_palette, palette, type_scale};
use crate::ui_kit::{
    action_pill_button, bold_text, fading_section_header, micro_pill_button, mono_meta,
    semantic_badge, styled_dropdown, styled_dropdown_option, styled_slider, toggle_pill_switch,
    IconKind,
};
use eframe::egui::{
    self, scroll_area::ScrollBarVisibility, Align, CornerRadius, Frame, Key, Layout, Margin,
    Modifiers, RichText, ScrollArea, Stroke, Vec2,
};
use http::Method;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[allow(dead_code)]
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
    pub cores: u32,
    pub memory_mb: u32,
    pub net_nat: bool,
    pub screen_refresh_ms: u32,
    pub mouse_sync_ms: u32,
}

#[derive(Clone, Debug, Default)]
pub struct SavedPathItem {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug)]
pub struct ConflictPrompt {
    pub kind: String,
    pub name: String,
    pub existing_path: String,
    pub new_path: String,
    pub message: String,
}

#[allow(dead_code)]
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

pub struct VmPanelState {
    pub loaded_once: bool,
    pub loading: bool,
    pub env: VmEnvInfo,
    pub vms: Vec<VmItem>,
    pub install_progress: EngineInstallProgress,
    pub polling_progress: bool,
    pub last_poll_at: Option<Instant>,
    pub show_custom_url: bool,
    pub custom_download_url: String,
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
    pub viewer_last_fetch: Option<Instant>,
    pub viewer_last_move_pos: Option<egui::Pos2>,
    pub viewer_last_move_at: Option<Instant>,
    pub viewer_focused: bool,

    // 自定义存储目录与新建表单
    pub storage_root_input: String,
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
    pub form_mouse_sync_ms: u32,
    pub edit_vm: Option<VmEditState>,
}

impl Default for VmPanelState {
    fn default() -> Self {
        Self {
            loaded_once: false,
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
            form_mouse_sync_ms: 16,
            edit_vm: None,
        }
    }
}

impl VmPanelState {
    pub fn ensure_loaded(&mut self, api: &ApiHub) {
        if !self.loaded_once && !self.loading {
            self.loaded_once = true;
            self.trigger_refresh(api);
        }
    }

    pub fn trigger_refresh(&mut self, api: &ApiHub) {
        self.loading = true;
        api.vm_refresh();
    }

    fn drain_events(&mut self, ctx: &egui::Context, api: &ApiHub) {
        let mut need_refresh = false;
        for ev in api.drain_vm_events() {
            match ev {
                VmEvent::Refreshed { env, list } => {
                    self.loading = false;
                    match env {
                        Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                            if let Some(e) = v.get("env") {
                                let parsed = parse_env(e);
                                if self.storage_root_input.is_empty() {
                                    self.storage_root_input = parsed.storage_root.clone();
                                }
                                if self.form_iso.is_empty() && !parsed.last_iso_path.is_empty() {
                                    self.form_iso = parsed.last_iso_path.clone();
                                }
                                self.env = parsed;
                            }
                            if let Some(st) = v.get("engineInstall") {
                                self.install_progress = EngineInstallProgress {
                                    state: st
                                        .get("state")
                                        .and_then(Value::as_str)
                                        .unwrap_or("idle")
                                        .to_string(),
                                    percent: st
                                        .get("percent")
                                        .and_then(Value::as_u64)
                                        .unwrap_or(0)
                                        as u32,
                                    message: st
                                        .get("message")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                };
                            }
                        }
                        Ok(v) => {
                            let msg = v
                                .get("error")
                                .or_else(|| v.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("虚拟机环境探测失败")
                                .to_string();
                            self.notice = Some((false, msg));
                        }
                        Err(e) => {
                            self.notice = Some((false, format!("读取虚拟机环境失败: {e}")));
                        }
                    }
                    if let Ok(v) = list {
                        if let Some(arr) = v.get("vms").and_then(Value::as_array) {
                            self.vms = arr.iter().filter_map(parse_vm).collect();
                        }
                    }
                }
                VmEvent::Progress(res) => {
                    self.polling_progress = false;
                    if let Ok(v) = res {
                        if let Some(st) = v.get("status") {
                            let prev_state = self.install_progress.state.clone();
                            self.install_progress = EngineInstallProgress {
                                state: st
                                    .get("state")
                                    .and_then(Value::as_str)
                                    .unwrap_or("idle")
                                    .to_string(),
                                percent: st.get("percent").and_then(Value::as_u64).unwrap_or(0)
                                    as u32,
                                message: st
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                            };
                            let qemu_installed = st
                                .pointer("/qemu/installed")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            if qemu_installed {
                                self.env.qemu_installed = true;
                            }
                            if self.install_progress.state == "done" && prev_state != "done" {
                                self.notice = Some((true, "QEMU 引擎就绪。".to_string()));
                                need_refresh = true;
                            } else if self.install_progress.state == "error"
                                && prev_state != "error"
                            {
                                self.notice =
                                    Some((false, self.install_progress.message.clone()));
                            }
                        }
                    }
                }
                VmEvent::Action { label, result } => {
                    self.loading = false;
                    match result {
                        Ok(v) if v.get("ok").and_then(Value::as_bool).unwrap_or(false) => {
                            self.notice = Some((true, label));
                            need_refresh = true;
                        }
                        Ok(v) => {
                            let code = v.get("code").and_then(Value::as_str).unwrap_or("");
                            if code == "ENGINE_NAME_CONFLICT" || code == "ISO_NAME_CONFLICT" {
                                self.pending_conflict = Some(ConflictPrompt {
                                    kind: if code == "ENGINE_NAME_CONFLICT" {
                                        "engine".to_string()
                                    } else {
                                        "iso".to_string()
                                    },
                                    name: v
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    existing_path: v
                                        .get("existingPath")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    new_path: v
                                        .get("newPath")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    message: v
                                        .get("message")
                                        .and_then(Value::as_str)
                                        .unwrap_or("存在同名记录，是否替换？")
                                        .to_string(),
                                });
                            } else {
                                let msg = v
                                    .get("message")
                                    .or_else(|| v.get("error"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("操作失败")
                                    .to_string();
                                self.notice = Some((false, msg));
                            }
                        }
                        Err(e) => {
                            self.notice = Some((false, e));
                        }
                    }
                }
                VmEvent::ScreenFrame { vm_id, result } => {
                    self.viewer_fetching = false;
                    if vm_id == self.viewer_vm_id {
                        match result {
                            Ok(frame) => {
                                let w = frame.width;
                                let h = frame.height;
                                let expected = w.saturating_mul(h).saturating_mul(4);
                                if w > 0 && h > 0 && frame.rgba.len() == expected {
                                    let color_img = egui::ColorImage::from_rgba_unmultiplied(
                                        [w, h],
                                        &frame.rgba,
                                    );
                                    self.viewer_size = [w, h];
                                    if let Some(tex) = &mut self.viewer_tex {
                                        tex.set(color_img, egui::TextureOptions::LINEAR);
                                    } else {
                                        self.viewer_tex = Some(ctx.load_texture(
                                            "soul_vm_live_screen",
                                            color_img,
                                            egui::TextureOptions::LINEAR,
                                        ));
                                    }
                                }
                            }
                            Err(err) => {
                                self.notice = Some((false, format!("画面拉取失败: {err}")));
                            }
                        }
                    }
                }
                VmEvent::InputError(err) => {
                    self.notice = Some((false, format!("键鼠事件投递失败: {err}")));
                }
                VmEvent::PickedFile { kind, path } => {
                    if kind == "engine" {
                        self.local_import_path = path.clone();
                        self.loading = true;
                        api.vm_action(
                            Method::POST,
                            "/api/vms/engine/import".to_string(),
                            Some(json!({ "installerPath": path })),
                            "已触发本地 QEMU 引擎导入".to_string(),
                        );
                    } else if kind == "iso" {
                        self.form_iso = path.clone();
                        self.loading = true;
                        api.vm_action(
                            Method::POST,
                            "/api/vms/iso/save".to_string(),
                            Some(json!({ "isoPath": path })),
                            "已保存 ISO 镜像到清单".to_string(),
                        );
                    }
                }
            }
        }
        if need_refresh {
            self.trigger_refresh(api);
        }

        // 引擎下载/安装中静默轮询进度
        let active_install = matches!(
            self.install_progress.state.as_str(),
            "downloading" | "installing"
        );
        if active_install {
            let should_poll = !self.polling_progress
                && self
                    .last_poll_at
                    .map(|t| t.elapsed() >= Duration::from_millis(900))
                    .unwrap_or(true);
            if should_poll {
                self.last_poll_at = Some(Instant::now());
                self.polling_progress = true;
                api.vm_poll_progress();
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// 嵌入渲染在「工具 → 灵境虚拟机」子页内（惰性加载 + 零启动开销）。
    pub fn render_embedded(&mut self, ui: &mut egui::Ui, api: &ApiHub, elapsed: f32) {
        self.ensure_loaded(api);
        self.drain_events(ui.ctx(), api);

        let tp = active_palette();

        // 顶部标题条 + 实验徽章 + 刷新
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(bold_text("灵境虚拟机 · Soul VM", 15.0, tp.text_primary));
            semantic_badge(ui, &tp, "实验态 · 沙箱隔离", tp.semantic_warn);
            let accel_col = if self.env.whpx_supported {
                tp.semantic_ok
            } else {
                tp.semantic_warn
            };
            semantic_badge(
                ui,
                &tp,
                &format!(
                    "宿主机 {}核 / {:.1}GB · {}",
                    self.env.host_threads,
                    self.env.total_mem_mb as f32 / 1024.0,
                    if self.env.whpx_supported {
                        "WHPX 硬件加速"
                    } else {
                        "TCG 软件仿真"
                    }
                ),
                accel_col,
            );
            semantic_badge(
                ui,
                &tp,
                if self.env.qemu_installed {
                    "QEMU 已就绪"
                } else {
                    "QEMU 未安装"
                },
                if self.env.qemu_installed {
                    tp.semantic_ok
                } else {
                    tp.semantic_err
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if self.loading { "同步中..." } else { "刷新状态" },
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !self.loading
                {
                    self.trigger_refresh(api);
                }
            });
        });

        ui.add_space(6.0);

        if let Some((ok, msg)) = self.notice.clone() {
            let col = if ok { tp.semantic_ok } else { tp.semantic_err };
            Frame::NONE
                .fill(palette::with_alpha(col, 24))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 130)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&msg).size(type_scale::CAPTION).color(col));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if micro_pill_button(ui, "关闭提示", tp.text_muted, false).clicked() {
                                self.notice = None;
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }

        if let Some(conflict) = self.pending_conflict.clone() {
            Frame::NONE
                .fill(palette::with_alpha(tp.semantic_warn, 22))
                .stroke(Stroke::new(1.0_f32, tp.semantic_warn))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(bold_text(&conflict.message, 12.5, tp.semantic_warn));
                    ui.label(mono_meta(
                        format!("已有路径: {}", conflict.existing_path),
                        type_scale::CAPTION,
                        tp.text_muted,
                    ));
                    ui.label(mono_meta(
                        format!("新路径: {}", conflict.new_path),
                        type_scale::CAPTION,
                        tp.text_muted,
                    ));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if micro_pill_button(ui, "确认替换", tp.semantic_warn, true).clicked() {
                            self.pending_conflict = None;
                            self.loading = true;
                            if conflict.kind == "engine" {
                                api.vm_action(
                                    Method::POST,
                                    "/api/vms/engine/import".to_string(),
                                    Some(json!({
                                        "installerPath": conflict.new_path,
                                        "overwrite": true
                                    })),
                                    format!("已替换为 {}", conflict.name),
                                );
                            } else {
                                api.vm_action(
                                    Method::POST,
                                    "/api/vms/iso/save".to_string(),
                                    Some(json!({
                                        "isoPath": conflict.new_path,
                                        "overwrite": true
                                    })),
                                    format!("已更新 ISO: {}", conflict.name),
                                );
                            }
                        }
                        if micro_pill_button(ui, "取消", tp.text_secondary, false).clicked() {
                            self.pending_conflict = None;
                        }
                    });
                });
            ui.add_space(6.0);
        }

        ScrollArea::vertical()
            .id_salt("soul_vm_main_scroll")
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.render_engine_section(ui, api, elapsed);
                ui.add_space(10.0);
                self.render_create_form(ui, api, elapsed);
                ui.add_space(10.0);
                self.render_vm_list(ui, api, elapsed);
                ui.add_space(12.0);
            });

        self.render_live_viewer_window(ui.ctx(), api);
        self.render_edit_modal(ui.ctx(), api);
    }

    fn render_engine_section(&mut self, ui: &mut egui::Ui, api: &ApiHub, elapsed: f32) {
        let tp = active_palette();
        fading_section_header(
            ui,
            &tp,
            "VM-01",
            "QEMU 引擎与存储目录",
            "仅允许官方 HTTPS 白名单来源下载或导入受检本地安装包，非提权安全安装。",
        );
        ui.add_space(4.0);

        Frame::NONE
            .fill(palette::with_alpha(tp.surface_1, 210))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 120)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                // 引擎选择行
                let active_label = if self.env.active_engine_name.is_empty() {
                    if self.env.qemu_installed {
                        "自动探测引擎".to_string()
                    } else {
                        "未选择引擎".to_string()
                    }
                } else {
                    self.env.active_engine_name.clone()
                };
                let mut select_engine: Option<String> = None;
                let mut remove_engine: Option<String> = None;

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new("当前引擎:")
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                    let engines = self.env.qemu_engines.clone();
                    styled_dropdown(
                        ui,
                        "soul_vm_engine_dropdown",
                        &active_label,
                        210.0,
                        tp.accent_primary,
                        |ui, close| {
                            if engines.is_empty() {
                                ui.label(
                                    RichText::new("暂无已保存的 QEMU 引擎")
                                        .size(type_scale::CAPTION)
                                        .color(tp.text_muted),
                                );
                            } else {
                                for item in &engines {
                                    let is_cur = item.name == active_label;
                                    ui.horizontal(|ui| {
                                        if styled_dropdown_option(
                                            ui,
                                            &item.name,
                                            is_cur,
                                            tp.accent_primary,
                                        )
                                        .clicked()
                                        {
                                            select_engine = Some(item.name.clone());
                                            *close = true;
                                        }
                                        if micro_pill_button(ui, "删", tp.semantic_err, false)
                                            .clicked()
                                        {
                                            remove_engine = Some(item.name.clone());
                                            *close = true;
                                        }
                                    });
                                }
                            }
                        },
                    );

                    let busy_install = matches!(
                        self.install_progress.state.as_str(),
                        "downloading" | "installing"
                    );
                    if action_pill_button(
                        ui,
                        None,
                        if busy_install {
                            "安装中..."
                        } else {
                            "官方直装 QEMU"
                        },
                        tp.accent_primary,
                        !self.env.qemu_installed,
                        elapsed,
                    )
                    .clicked()
                        && !busy_install
                    {
                        self.loading = true;
                        self.install_progress.state = "downloading".to_string();
                        api.vm_action(
                            Method::POST,
                            "/api/vms/engine/install".to_string(),
                            Some(json!({})),
                            "已启动官方 QEMU 引擎下载安装".to_string(),
                        );
                    }
                    if micro_pill_button(
                        ui,
                        "自定义 HTTPS",
                        tp.accent_secondary,
                        self.show_custom_url,
                    )
                    .clicked()
                    {
                        self.show_custom_url = !self.show_custom_url;
                    }
                    if micro_pill_button(
                        ui,
                        "本地导入",
                        tp.accent_secondary,
                        self.show_local_import,
                    )
                    .clicked()
                    {
                        self.show_local_import = !self.show_local_import;
                    }
                });

                if let Some(name) = select_engine {
                    self.loading = true;
                    api.vm_action(
                        Method::POST,
                        "/api/vms/engine/select".to_string(),
                        Some(json!({ "name": name })),
                        "已切换当前 QEMU 引擎".to_string(),
                    );
                }
                if let Some(name) = remove_engine {
                    self.loading = true;
                    api.vm_action(
                        Method::POST,
                        "/api/vms/engine/remove".to_string(),
                        Some(json!({ "name": name })),
                        "已移除引擎记录".to_string(),
                    );
                }

                if matches!(
                    self.install_progress.state.as_str(),
                    "downloading" | "installing"
                ) {
                    ui.add_space(6.0);
                    let pct = (self.install_progress.percent.min(100) as f32) / 100.0;
                    ui.add(
                        egui::ProgressBar::new(pct)
                            .text(format!(
                                "{} ({}%)",
                                self.install_progress.message, self.install_progress.percent
                            ))
                            .animate(true),
                    );
                }

                if self.show_custom_url {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.custom_download_url)
                                .desired_width(340.0)
                                .hint_text("仅支持官方白名单 HTTPS .exe 直链..."),
                        );
                        if micro_pill_button(ui, "开始下载", tp.accent_primary, true).clicked()
                            && !self.custom_download_url.trim().is_empty()
                        {
                            let url = self.custom_download_url.trim().to_string();
                            self.loading = true;
                            self.install_progress.state = "downloading".to_string();
                            api.vm_action(
                                Method::POST,
                                "/api/vms/engine/install".to_string(),
                                Some(json!({ "url": url })),
                                "已启动白名单 HTTPS 引擎下载".to_string(),
                            );
                        }
                    });
                }

                if self.show_local_import {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.local_import_path)
                                .desired_width(300.0)
                                .hint_text("本地 qemu-w64-setup-*.exe 路径"),
                        );
                        if micro_pill_button(ui, "选择文件", tp.accent_secondary, false).clicked() {
                            api.vm_pick_file_async(
                                "engine",
                                "选择本地 QEMU 安装包".to_string(),
                                "QEMU 安装包 (*.exe)|*.exe|所有文件 (*.*)|*.*".to_string(),
                            );
                        }
                        if micro_pill_button(ui, "执行导入", tp.semantic_ok, true).clicked()
                            && !self.local_import_path.trim().is_empty()
                        {
                            let p = self.local_import_path.trim().to_string();
                            self.loading = true;
                            api.vm_action(
                                Method::POST,
                                "/api/vms/engine/import".to_string(),
                                Some(json!({ "installerPath": p })),
                                "已导入本地 QEMU 引擎".to_string(),
                            );
                        }
                    });
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("镜像存储目录:")
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.storage_root_input)
                            .desired_width(320.0)
                            .hint_text("留空使用默认 <dataDir>/vms"),
                    );
                    if micro_pill_button(ui, "保存目录", tp.accent_secondary, false).clicked()
                        && !self.storage_root_input.trim().is_empty()
                    {
                        let root = self.storage_root_input.trim().to_string();
                        self.loading = true;
                        api.vm_action(
                            Method::POST,
                            "/api/vms/settings".to_string(),
                            Some(json!({ "storageRoot": root })),
                            "已更新虚拟机存储目录".to_string(),
                        );
                    }
                });
            });
    }

    fn render_create_form(&mut self, ui: &mut egui::Ui, api: &ApiHub, elapsed: f32) {
        let tp = active_palette();
        fading_section_header(
            ui,
            &tp,
            "VM-02",
            "新建隔离虚拟机",
            "配置系统镜像、硬件核数/内存与网络隔离模式。",
        );
        ui.add_space(4.0);

        Frame::NONE
            .fill(palette::with_alpha(tp.surface_1, 210))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 120)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        RichText::new("名称:")
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                    ui.add(egui::TextEdit::singleline(&mut self.form_name).desired_width(150.0));

                    ui.label(
                        RichText::new("系统预设:")
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                    for (code, lbl) in [
                        ("linux", "Linux"),
                        ("windows", "Windows"),
                        ("custom", "自定义"),
                    ] {
                        let active = self.form_os_preset == code;
                        if micro_pill_button(ui, lbl, tp.accent_primary, active).clicked() {
                            self.form_os_preset = code.to_string();
                        }
                    }

                    ui.label(
                        RichText::new("固件:")
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                    for (code, lbl) in [("bios", "BIOS"), ("uefi", "UEFI")] {
                        let active = self.form_firmware == code;
                        if micro_pill_button(ui, lbl, tp.accent_secondary, active).clicked() {
                            self.form_firmware = code.to_string();
                        }
                    }
                });

                ui.add_space(6.0);
                let mut pick_saved_iso: Option<String> = None;
                let mut remove_saved_iso: Option<String> = None;
                let iso_list = self.env.saved_isos.clone();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new("安装介质 (.iso):")
                            .size(type_scale::CAPTION)
                            .color(tp.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.form_iso)
                            .desired_width(260.0)
                            .hint_text("可选本地 .iso 镜像路径"),
                    );
                    if micro_pill_button(ui, "浏览 ISO", tp.accent_secondary, false).clicked() {
                        api.vm_pick_file_async(
                            "iso",
                            "选择系统安装镜像 (.iso)".to_string(),
                            "ISO 镜像 (*.iso)|*.iso|所有文件 (*.*)|*.*".to_string(),
                        );
                    }
                    if !iso_list.is_empty() {
                        styled_dropdown(
                            ui,
                            "soul_vm_iso_dropdown",
                            "已存 ISO",
                            130.0,
                            tp.accent_secondary,
                            |ui, close| {
                                for item in &iso_list {
                                    ui.horizontal(|ui| {
                                        if styled_dropdown_option(
                                            ui,
                                            &item.name,
                                            self.form_iso == item.path,
                                            tp.accent_secondary,
                                        )
                                        .clicked()
                                        {
                                            pick_saved_iso = Some(item.path.clone());
                                            *close = true;
                                        }
                                        if micro_pill_button(ui, "删", tp.semantic_err, false)
                                            .clicked()
                                        {
                                            remove_saved_iso = Some(item.name.clone());
                                            *close = true;
                                        }
                                    });
                                }
                            },
                        );
                    }
                });
                if let Some(p) = pick_saved_iso {
                    self.form_iso = p;
                }
                if let Some(name) = remove_saved_iso {
                    self.loading = true;
                    api.vm_action(
                        Method::POST,
                        "/api/vms/iso/remove".to_string(),
                        Some(json!({ "name": name })),
                        "已从清单移除 ISO".to_string(),
                    );
                }

                ui.add_space(6.0);
                let max_c = self.env.max_safe_cores.max(2);
                let max_m = self.env.max_safe_mem_mb.max(2048);
                self.form_cores = self.form_cores.clamp(1, max_c);
                self.form_mem_mb = self.form_mem_mb.clamp(512, max_m);

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.label(
                        RichText::new(format!("CPU: {} 核", self.form_cores))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    styled_slider(ui, &mut self.form_cores, 1..=max_c, 110.0, tp.accent_primary);

                    ui.label(
                        RichText::new(format!("内存: {} MB", self.form_mem_mb))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    styled_slider(
                        ui,
                        &mut self.form_mem_mb,
                        512..=max_m,
                        130.0,
                        tp.accent_primary,
                    );

                    ui.label(
                        RichText::new(format!("磁盘上限: {} GB", self.form_disk_gb))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    styled_slider(
                        ui,
                        &mut self.form_disk_gb,
                        4..=256,
                        110.0,
                        tp.accent_secondary,
                    );
                });

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    toggle_pill_switch(
                        ui,
                        &mut self.form_net_nat,
                        "NAT 网络网关（关闭即纯离线沙箱）",
                        tp.accent_primary,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Layers),
                            "创建虚拟机",
                            tp.accent_primary,
                            true,
                            elapsed,
                        )
                        .clicked()
                            && !self.loading
                        {
                            let body = json!({
                                "name": self.form_name.trim(),
                                "osPreset": self.form_os_preset,
                                "firmware": self.form_firmware,
                                "diskBus": self.form_disk_bus,
                                "display": self.form_display,
                                "isoPath": if self.form_iso.trim().is_empty() { Value::Null } else { json!(self.form_iso.trim()) },
                                "cores": self.form_cores,
                                "memoryMb": self.form_mem_mb,
                                "diskGb": self.form_disk_gb,
                                "netMode": if self.form_net_nat { "nat" } else { "none" },
                                "screenRefreshMs": self.form_screen_refresh_ms,
                                "mouseSyncMs": self.form_mouse_sync_ms,
                            });
                            self.loading = true;
                            api.vm_action(
                                Method::POST,
                                "/api/vms".to_string(),
                                Some(body),
                                format!("已创建虚拟机 {}", self.form_name.trim()),
                            );
                        }
                    });
                });
            });
    }

    fn render_vm_list(&mut self, ui: &mut egui::Ui, api: &ApiHub, elapsed: f32) {
        let tp = active_palette();
        fading_section_header(
            ui,
            &tp,
            "VM-03",
            &format!("虚拟机实例 ({})", self.vms.len()),
            "支持一键开机、内嵌画面交互、离线快照与安全销毁。",
        );
        ui.add_space(4.0);

        if self.vms.is_empty() {
            Frame::NONE
                .fill(palette::with_alpha(tp.surface_1, 180))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 110)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("尚未创建虚拟机实例；可在上方配置并新建第一台隔离沙箱。")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                });
            return;
        }

        let vms_clone = self.vms.clone();
        for vm in vms_clone {
            let st_col = if vm.running {
                tp.semantic_ok
            } else {
                tp.text_muted
            };
            Frame::NONE
                .fill(palette::with_alpha(tp.surface_1, 210))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(st_col, 120)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(bold_text(&vm.name, 13.5, tp.text_primary));
                        semantic_badge(
                            ui,
                            &tp,
                            if vm.running { "运行中" } else { "已关机" },
                            st_col,
                        );
                        ui.label(mono_meta(
                            format!(
                                "{}核 · {}MB · {}GB ({:.1}MB 已用) · {}",
                                vm.cores,
                                vm.memory_mb,
                                vm.disk_gb,
                                vm.disk_used_bytes as f64 / 1048576.0,
                                if vm.net_mode == "none" { "离线" } else { "NAT" }
                            ),
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if micro_pill_button(ui, "删除", tp.semantic_err, false).clicked()
                                && !self.loading
                            {
                                self.loading = true;
                                api.vm_action(
                                    Method::DELETE,
                                    format!("/api/vms/{}", vm.id),
                                    None,
                                    format!("已删除虚拟机 {}", vm.name),
                                );
                            }
                            if micro_pill_button(ui, "设置", tp.text_secondary, false).clicked() {
                                self.edit_vm = Some(VmEditState {
                                    id: vm.id.clone(),
                                    name: vm.name.clone(),
                                    cores: vm.cores,
                                    memory_mb: vm.memory_mb,
                                    net_nat: vm.net_mode != "none",
                                    screen_refresh_ms: vm.screen_refresh_ms,
                                    mouse_sync_ms: vm.mouse_sync_ms,
                                });
                            }
                            if !vm.running
                                && micro_pill_button(ui, "快照", tp.accent_secondary, false)
                                    .clicked()
                                && !self.loading
                            {
                                self.loading = true;
                                api.vm_action(
                                    Method::POST,
                                    format!("/api/vms/{}/snapshots", vm.id),
                                    Some(json!({ "name": "manual-snapshot" })),
                                    format!("已为 {} 创建快照", vm.name),
                                );
                            }
                            if vm.running {
                                if micro_pill_button(ui, "打开画面", tp.accent_primary, true)
                                    .clicked()
                                {
                                    self.viewer_open = true;
                                    self.viewer_vm_id = vm.id.clone();
                                    self.viewer_vm_name = vm.name.clone();
                                    self.viewer_fetching = false;
                                    self.viewer_last_fetch = None;
                                }
                                if action_pill_button(
                                    ui,
                                    None,
                                    "关机",
                                    tp.semantic_warn,
                                    false,
                                    elapsed,
                                )
                                .clicked()
                                    && !self.loading
                                {
                                    self.loading = true;
                                    api.vm_action(
                                        Method::POST,
                                        format!("/api/vms/{}/stop", vm.id),
                                        Some(json!({})),
                                        format!("已关闭虚拟机 {}", vm.name),
                                    );
                                }
                            } else if action_pill_button(
                                ui,
                                None,
                                "开机",
                                tp.semantic_ok,
                                true,
                                elapsed,
                            )
                            .clicked()
                                && !self.loading
                            {
                                self.loading = true;
                                api.vm_action(
                                    Method::POST,
                                    format!("/api/vms/{}/start", vm.id),
                                    Some(json!({ "headless": false })),
                                    format!("已启动虚拟机 {}", vm.name),
                                );
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }
    }

    fn render_live_viewer_window(&mut self, ctx: &egui::Context, api: &ApiHub) {
        if !self.viewer_open || self.viewer_vm_id.is_empty() {
            return;
        }
        let tp = active_palette();
        let refresh_ms = self
            .vms
            .iter()
            .find(|v| v.id == self.viewer_vm_id)
            .map(|v| v.screen_refresh_ms.clamp(25, 1000))
            .unwrap_or(120);
        let mouse_sync_ms = self
            .vms
            .iter()
            .find(|v| v.id == self.viewer_vm_id)
            .map(|v| v.mouse_sync_ms.clamp(16, 500))
            .unwrap_or(40);

        if !self.viewer_fetching
            && self
                .viewer_last_fetch
                .map(|t| t.elapsed() >= Duration::from_millis(refresh_ms as u64))
                .unwrap_or(true)
        {
            self.viewer_fetching = true;
            self.viewer_last_fetch = Some(Instant::now());
            api.vm_fetch_screen(self.viewer_vm_id.clone());
        }
        ctx.request_repaint_after(Duration::from_millis(refresh_ms as u64));

        let mut open = self.viewer_open;
        let title = format!(
            "Soul VM 实时画面 · {}（关闭仅收起，不关机）",
            self.viewer_vm_name
        );
        let vid = self.viewer_vm_id.clone();

        egui::Window::new(title)
            .id(egui::Id::new("soul_vm_live_viewer_window"))
            .open(&mut open)
            .default_size(Vec2::new(780.0, 520.0))
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if micro_pill_button(ui, "Esc", tp.text_secondary, false).clicked() {
                        api.vm_send_input(
                            format!("/api/vms/{vid}/key"),
                            json!({ "keys": ["esc"] }),
                        );
                    }
                    if micro_pill_button(ui, "回车", tp.text_secondary, false).clicked() {
                        api.vm_send_input(
                            format!("/api/vms/{vid}/key"),
                            json!({ "keys": ["ret"] }),
                        );
                    }
                    if micro_pill_button(ui, "Ctrl+Alt+Del", tp.semantic_warn, false).clicked() {
                        api.vm_send_input(
                            format!("/api/vms/{vid}/key"),
                            json!({ "keys": ["ctrl", "alt", "delete"] }),
                        );
                    }
                    ui.label(mono_meta(
                        format!(
                            "分辨率 {}x{} · 刷新 {}ms",
                            self.viewer_size[0], self.viewer_size[1], refresh_ms
                        ),
                        type_scale::CAPTION,
                        tp.text_muted,
                    ));
                });
                ui.add_space(6.0);

                if let Some(tex) = &self.viewer_tex {
                    let avail = ui.available_size();
                    let aspect = (self.viewer_size[0].max(1) as f32)
                        / (self.viewer_size[1].max(1) as f32);
                    let mut draw_w = avail.x.max(240.0);
                    let mut draw_h = draw_w / aspect;
                    if draw_h > avail.y.max(180.0) {
                        draw_h = avail.y.max(180.0);
                        draw_w = draw_h * aspect;
                    }
                    let img_resp = ui.add(
                        egui::Image::new((tex.id(), Vec2::new(draw_w, draw_h)))
                            .sense(egui::Sense::click_and_drag()),
                    );
                    if img_resp.clicked() {
                        self.viewer_focused = true;
                    }
                    if let Some(pos) = img_resp.hover_pos() {
                        let rect = img_resp.rect;
                        let nx = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                        let ny = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                        let moved = self
                            .viewer_last_move_pos
                            .map(|p| (p - pos).length() > 3.0)
                            .unwrap_or(true);
                        let interval_ok = self
                            .viewer_last_move_at
                            .map(|t| t.elapsed() >= Duration::from_millis(mouse_sync_ms as u64))
                            .unwrap_or(true);
                        if moved && interval_ok {
                            self.viewer_last_move_pos = Some(pos);
                            self.viewer_last_move_at = Some(Instant::now());
                            api.vm_send_input(
                                format!("/api/vms/{vid}/mouse"),
                                json!({ "action": "move", "x": nx, "y": ny }),
                            );
                        }
                        if img_resp.clicked() {
                            api.vm_send_input(
                                format!("/api/vms/{vid}/mouse"),
                                json!({ "action": "click", "button": "left", "x": nx, "y": ny }),
                            );
                        } else if img_resp.secondary_clicked() {
                            api.vm_send_input(
                                format!("/api/vms/{vid}/mouse"),
                                json!({ "action": "click", "button": "right", "x": nx, "y": ny }),
                            );
                        }
                    }
                    if self.viewer_focused {
                        let text_events: Vec<String> = ui.input(|i| {
                            i.events
                                .iter()
                                .filter_map(|ev| match ev {
                                    egui::Event::Text(s) => Some(s.clone()),
                                    _ => None,
                                })
                                .collect()
                        });
                        for s in text_events {
                            for ch in s.chars() {
                                if let Some(qcodes) = char_to_qcodes(ch) {
                                    api.vm_send_input(
                                        format!("/api/vms/{vid}/key"),
                                        json!({ "keys": qcodes }),
                                    );
                                }
                            }
                        }
                    }
                } else {
                    ui.label(
                        RichText::new("正在等待虚拟机首帧画面...")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                }
            });

        self.viewer_open = open;
    }

    fn render_edit_modal(&mut self, ctx: &egui::Context, api: &ApiHub) {
        let Some(mut ed) = self.edit_vm.clone() else {
            return;
        };
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.edit_vm = None;
            return;
        }
        let tp = active_palette();
        let max_c = self.env.max_safe_cores.max(2);
        let max_m = self.env.max_safe_mem_mb.max(2048);
        let mut keep_open = true;
        let mut save_now = false;
        let mut cancel_now = false;

        egui::Window::new(format!("虚拟机设置 · {}", ed.name))
            .id(egui::Id::new("soul_vm_edit_modal"))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("CPU 核心数: {}", ed.cores))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    styled_slider(ui, &mut ed.cores, 1..=max_c, 150.0, tp.accent_primary);
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("内存: {} MB", ed.memory_mb))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    styled_slider(ui, &mut ed.memory_mb, 512..=max_m, 150.0, tp.accent_primary);
                });
                ui.add_space(4.0);
                toggle_pill_switch(
                    ui,
                    &mut ed.net_nat,
                    "NAT 网络网关（关闭即纯离线沙箱）",
                    tp.accent_primary,
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if micro_pill_button(ui, "保存配置", tp.semantic_ok, true).clicked() {
                        save_now = true;
                    }
                    if micro_pill_button(ui, "取消", tp.text_secondary, false).clicked() {
                        cancel_now = true;
                    }
                });
            });

        if save_now {
            self.loading = true;
            api.vm_action(
                Method::PATCH,
                format!("/api/vms/{}", ed.id),
                Some(json!({
                    "cores": ed.cores,
                    "memoryMb": ed.memory_mb,
                    "netMode": if ed.net_nat { "nat" } else { "none" },
                    "screenRefreshMs": ed.screen_refresh_ms,
                    "mouseSyncMs": ed.mouse_sync_ms,
                })),
                format!("已保存 {} 虚拟机配置", ed.name),
            );
            self.edit_vm = None;
        } else if keep_open && !cancel_now {
            self.edit_vm = Some(ed);
        } else {
            self.edit_vm = None;
        }
    }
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
        c if c.is_ascii_lowercase() || c.is_ascii_digit() => return Some(vec![c.to_string()]),
        c if c.is_ascii_uppercase() => {
            return Some(vec!["shift".to_string(), c.to_ascii_lowercase().to_string()]);
        }
        _ => return None,
    };
    Some(v.into_iter().map(str::to_string).collect())
}

fn parse_env(e: &Value) -> VmEnvInfo {
    VmEnvInfo {
        host_threads: e.get("hostThreads").and_then(Value::as_u64).unwrap_or(4) as u32,
        max_safe_cores: e.get("maxSafeCores").and_then(Value::as_u64).unwrap_or(4) as u32,
        total_mem_mb: e.get("totalMemMb").and_then(Value::as_u64).unwrap_or(8192) as u32,
        max_safe_mem_mb: e.get("maxSafeMemMb").and_then(Value::as_u64).unwrap_or(4096) as u32,
        qemu_installed: e
            .pointer("/qemu/installed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        qemu_dir: e
            .pointer("/qemu/dir")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        whpx_supported: e
            .get("whpxSupported")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        recommended_accel: e
            .get("recommendedAccel")
            .and_then(Value::as_str)
            .unwrap_or("tcg")
            .to_string(),
        storage_root: e
            .get("storageRoot")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        qemu_engines: parse_saved_items(e.get("qemuEngines")),
        active_engine_name: e
            .get("activeEngineName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        saved_isos: parse_saved_items(e.get("savedIsos")),
        last_iso_path: e
            .get("lastIsoPath")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    }
}

fn parse_saved_items(v: Option<&Value>) -> Vec<SavedPathItem> {
    let Some(arr) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let name = item.get("name").and_then(Value::as_str)?.trim().to_string();
            let path = item.get("path").and_then(Value::as_str)?.trim().to_string();
            if name.is_empty() || path.is_empty() {
                None
            } else {
                Some(SavedPathItem { name, path })
            }
        })
        .collect()
}

fn parse_vm(v: &Value) -> Option<VmItem> {
    Some(VmItem {
        id: v.get("id").and_then(Value::as_str)?.to_string(),
        name: v
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("未命名")
            .to_string(),
        cores: v.get("cores").and_then(Value::as_u64).unwrap_or(2) as u32,
        memory_mb: v.get("memoryMb").and_then(Value::as_u64).unwrap_or(2048) as u32,
        disk_gb: v.get("diskGb").and_then(Value::as_u64).unwrap_or(20) as u32,
        disk_used_bytes: v.get("diskUsedBytes").and_then(Value::as_u64).unwrap_or(0),
        iso_path: v.get("isoPath").and_then(Value::as_str).map(str::to_string),
        net_mode: v
            .get("netMode")
            .and_then(Value::as_str)
            .unwrap_or("nat")
            .to_string(),
        running: v.get("running").and_then(Value::as_bool).unwrap_or(false),
        vnc_port: v
            .get("vncPort")
            .and_then(Value::as_u64)
            .map(|p| p as u16),
        screen_refresh_ms: v
            .get("screenRefreshMs")
            .and_then(Value::as_u64)
            .unwrap_or(120) as u32,
        mouse_sync_ms: v
            .get("mouseSyncMs")
            .and_then(Value::as_u64)
            .unwrap_or(40) as u32,
    })
}
