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
    pub last_poll_at: Option<std::time::Instant>,
    pub notice: Option<(bool, String)>,

    // 自定义存储目录输入
    pub storage_root_input: String,
    // 新建 VM 表单
    pub form_name: String,
    pub form_os_preset: String,
    pub form_iso: String,
    pub form_cores: u32,
    pub form_mem_mb: u32,
    pub form_disk_gb: u32,
    pub form_net_nat: bool,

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
            last_poll_at: None,
            notice: None,
            storage_root_input: String::new(),
            form_name: "Soul-VM-1".to_string(),
            form_os_preset: "linux".to_string(),
            form_iso: String::new(),
            form_cores: 2,
            form_mem_mb: 2048,
            form_disk_gb: 20,
            form_net_nat: true,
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
                    let msg = v.get("message").or_else(|| v.get("error")).and_then(|x| x.as_str()).unwrap_or("操作失败").to_string();
                    let _ = tx.send(VmBgResult::ActionDone { ok: false, msg, need_refresh: false });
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
            self.loading = false;
            match msg {
                VmBgResult::Refreshed { env, vms, install, err } => {
                    if let Some(e) = env {
                        if self.storage_root_input.is_empty() {
                            self.storage_root_input = e.storage_root.clone();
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
                VmBgResult::ActionDone { ok, msg, need_refresh: nr } => {
                    self.notice = Some((ok, msg));
                    if nr { need_refresh = true; }
                }
            }
        }
        if need_refresh {
            self.trigger_refresh(base_url, token);
        }

        // 若正在下载/安装 QEMU 引擎，每 0.8 秒自动轮询一次进度条
        let is_installing = matches!(
            self.install_progress.state.as_str(),
            "resolving" | "downloading" | "installing"
        );
        if self.open && is_installing && !self.loading {
            let should_poll = self
                .last_poll_at
                .map(|t| t.elapsed() >= Duration::from_millis(800))
                .unwrap_or(true);
            if should_poll {
                self.last_poll_at = Some(std::time::Instant::now());
                self.trigger_refresh(base_url, token);
            }
            ctx.request_repaint_after(Duration::from_millis(300));
        }

        if !self.open {
            return;
        }

        let mut is_open = self.open;
        egui::Window::new("🖥 Soul VM · 内置虚拟机工作台")
            .open(&mut is_open)
            .default_size(Vec2::new(820.0, 560.0))
            .resizable(true)
            .show(ctx, |ui| {
                // 1. 顶部环境与存储栏
                ui.horizontal(|ui| {
                    let accel_col = if self.env.whpx_supported { Color32::from_rgb(59, 232, 176) } else { Color32::from_rgb(255, 190, 85) };
                    let qemu_col = if self.env.qemu_installed { Color32::from_rgb(59, 232, 176) } else { Color32::from_rgb(255, 107, 139) };
                    ui.label(RichText::new(format!(
                        "宿主机 {} 线程 · {} MB",
                        self.env.host_threads, self.env.total_mem_mb
                    )).size(12.0));
                    ui.separator();
                    ui.label(RichText::new(if self.env.qemu_installed { "QEMU 引擎已就绪" } else { "QEMU 未安装（独立按需分发）" }).size(12.0).color(qemu_col));
                    if !self.env.qemu_installed && !is_installing {
                        if ui.button("⬇ 一键下载 QEMU 引擎").clicked() {
                            self.install_progress = EngineInstallProgress {
                                state: "resolving".to_string(),
                                percent: 1,
                                message: "正在启动 QEMU 引擎按需下载…".to_string(),
                            };
                            self.dispatch_post(base_url, token, "POST", "/api/vms/engine/install".to_string(), Some(json!({})), "已开始后台下载 QEMU 引擎".to_string());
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

                if let Some((ok, ref msg)) = self.notice {
                    let col = if ok { Color32::from_rgb(59, 232, 176) } else { Color32::from_rgb(255, 107, 139) };
                    ui.label(RichText::new(msg).size(12.0).color(col));
                }

                ui.separator();

                // 2. 左右分栏：左侧新建表单，右侧实例列表
                ui.columns(2, |cols| {
                    // 左侧：新建虚拟机
                    cols[0].heading("新建 Soul VM");
                    cols[0].add_space(6.0);
                    cols[0].horizontal(|ui| {
                        ui.label("名称：");
                        ui.text_edit_singleline(&mut self.form_name);
                    });
                    cols[0].horizontal(|ui| {
                        ui.label("系统预设：");
                        cols[0].selectable_value(&mut self.form_os_preset, "linux".to_string(), "Linux（主力·高性能）");
                        cols[0].selectable_value(&mut self.form_os_preset, "windows".to_string(), "Windows（免驱兼容）");
                    });
                    cols[0].horizontal(|ui| {
                        ui.label("ISO 路径：");
                        ui.add(egui::TextEdit::singleline(&mut self.form_iso).hint_text("可选：填入本地 .iso 镜像路径"));
                    });
                    let max_c = self.env.max_safe_cores.max(2);
                    let max_m = self.env.max_safe_mem_mb.max(2048);
                    cols[0].add(egui::Slider::new(&mut self.form_cores, 1..=max_c).text("CPU 核心数"));
                    cols[0].add(egui::Slider::new(&mut self.form_mem_mb, 512..=max_m).step_by(256.0).text("内存 (MB)"));
                    cols[0].add(egui::Slider::new(&mut self.form_disk_gb, 4..=256).text("动态磁盘上限 (GB)"));
                    cols[0].checkbox(&mut self.form_net_nat, "开启外部网关（NAT 出网，关闭即纯离线沙箱）");
                    cols[0].add_space(8.0);
                    if cols[0].button("＋ 创建虚拟机").clicked() {
                        let body = json!({
                            "name": self.form_name.trim(),
                            "osPreset": self.form_os_preset,
                            "isoPath": self.form_iso.trim(),
                            "cores": self.form_cores,
                            "memoryMb": self.form_mem_mb,
                            "diskGb": self.form_disk_gb,
                            "netMode": if self.form_net_nat { "nat" } else { "offline" },
                        });
                        self.dispatch_post(base_url, token, "POST", "/api/vms".to_string(), Some(body), format!("已创建虚拟机「{}」", self.form_name.trim()));
                    }

                    // 右侧：已有虚拟机列表
                    cols[1].heading(format!("已创建虚拟机 ({})", self.vms.len()));
                    cols[1].add_space(6.0);
                    ScrollArea::vertical().show(&mut cols[1], |ui| {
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
                                    if !vm.running {
                                        if ui.button("▶ 开机").clicked() {
                                            self.dispatch_post(base_url, token, "POST", format!("/api/vms/{}/start", vm.id), Some(json!({})), format!("已启动「{}」", vm.name));
                                        }
                                        if ui.button("📸 快照").clicked() {
                                            self.dispatch_post(base_url, token, "POST", format!("/api/vms/{}/snapshots", vm.id), Some(json!({})), format!("已为「{}」创建快照", vm.name));
                                        }
                                    } else if ui.button("■ 关机").clicked() {
                                        self.dispatch_post(base_url, token, "POST", format!("/api/vms/{}/stop", vm.id), Some(json!({})), format!("已关闭「{}」", vm.name));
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
    }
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
    })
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
