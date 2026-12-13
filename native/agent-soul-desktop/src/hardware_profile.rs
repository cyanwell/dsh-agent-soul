//! AgentSoul v3.1.0 本机硬件轻量探针与低功耗极简模式智能推荐引擎 (`hardware_profile.rs`)。
//!
//! 职责：
//! 1. **毫秒级零子进程本机探针**：Windows 侧直接走 `GlobalMemoryStatusEx` + `EnumDisplayDevicesW`
//!    读取 CPU 核心数、物理内存总量 (GB) 与显卡名称，启动首帧即得结果、无黑框弹窗、零外部依赖；
//! 2. **双源画像融合**：后端 `GET /api/echo/reranker/status` 返回更权威的 `RerankerHardwareProfile`
//!    （含 `nvidia-smi` 显存大小与精确独显标识）时无缝覆盖升级；
//! 3. **硬件档位与首次回落纯函数**：
//!    - 独显高配 → 标准旗舰模式；
//!    - 无独显且内存 <= 12 GB / 总内存 <= 8 GB / CPU <= 4 核无独显 / 明确纯核显或虚拟基础显卡 →
//!      推荐开启【纯白极简低功耗模式】（预计节省 > 800 MB 显存与 60% 内存）；
//!    - 首次启动（尚未保存任何用户 `desktop-prefs.json` 偏好）自动温和回落极简模式；
//!      **老用户已有偏好或已手动选过华丽主题时，绝不强行覆盖！**

use crate::api::RerankerHardwareProfile;
use crate::lifecycle::LowPowerLitePrefs;

/// 跨来源统一本机硬件画像快照（脱敏，无用户名/主机名/设备序列号）。
#[derive(Debug, Clone, PartialEq)]
pub struct LocalHardwareSnapshot {
    pub cpu_cores: u32,
    pub total_ram_gb: f64,
    pub has_discrete_gpu: bool,
    pub gpu_name: String,
    pub gpu_vendor: String,
    pub gpu_vram_mb: u64,
    pub probe_source: String,
}

impl Default for LocalHardwareSnapshot {
    fn default() -> Self {
        Self {
            cpu_cores: 4,
            total_ram_gb: 8.0,
            has_discrete_gpu: false,
            gpu_name: String::new(),
            gpu_vendor: "unknown".to_string(),
            gpu_vram_mb: 0,
            probe_source: "default".to_string(),
        }
    }
}

impl LocalHardwareSnapshot {
    /// 从后端 `GET /api/echo/reranker/status` 返回的 `hardware` 字段构造权威快照。
    pub fn from_reranker_hardware(hw: &RerankerHardwareProfile) -> Self {
        let gpu_name = hw
            .gpu_name
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let raw_vendor = hw.gpu_vendor.as_deref().map(str::trim).unwrap_or("");
        let gpu_vendor = if raw_vendor.is_empty() {
            infer_gpu_vendor(&gpu_name).to_string()
        } else {
            raw_vendor.to_ascii_lowercase()
        };
        let has_discrete =
            hw.has_discrete_gpu || classify_gpu_is_discrete(&gpu_name, &gpu_vendor, hw.gpu_vram_mb);
        let raw_source = hw.probe_source.as_deref().map(str::trim).unwrap_or("");
        Self {
            cpu_cores: hw.cpu_cores.max(1),
            total_ram_gb: if hw.total_ram_gb.is_finite() && hw.total_ram_gb > 0.0 {
                hw.total_ram_gb
            } else {
                8.0
            },
            has_discrete_gpu: has_discrete,
            gpu_name,
            gpu_vendor,
            gpu_vram_mb: hw.gpu_vram_mb,
            probe_source: if raw_source.is_empty() {
                "backend".to_string()
            } else {
                raw_source.to_string()
            },
        }
    }

    /// 紧凑中文摘要（零 Emoji / 零豆腐块）。
    pub fn summary_zh(&self) -> String {
        let ram_str = if self.total_ram_gb >= 1.0 {
            format!("{:.0} GB 内存", self.total_ram_gb.round())
        } else {
            "内存未知".to_string()
        };
        let gpu_str = if self.has_discrete_gpu {
            if self.gpu_vram_mb >= 1024 {
                let gb = (self.gpu_vram_mb as f64 / 1024.0).round() as u64;
                if self.gpu_name.is_empty() {
                    format!("{gb} GB 独显")
                } else {
                    format!("{} ({gb} GB 独显)", self.gpu_name)
                }
            } else if !self.gpu_name.is_empty() {
                format!("{} (独显)", self.gpu_name)
            } else {
                "独立显卡".to_string()
            }
        } else if !self.gpu_name.is_empty() {
            format!("{} (核显/集显)", self.gpu_name)
        } else {
            "无独立显卡 / 核显共享显存".to_string()
        };
        format!("{} 核 CPU · {ram_str} · {gpu_str}", self.cpu_cores.max(1))
    }
}

/// 硬件渲染档位分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwarePerformanceTier {
    /// 独立显卡 + 充足内存，可畅享活体舞台与毛玻璃着色器
    HighDiscreteGpu,
    /// 常规核显/大内存配置（可手动按需切换极简模式）
    Standard,
    /// 低配或纯核显共享显存配置，推荐开启纯白极简低功耗模式
    LowPowerRecommended,
}

/// 硬件检测生成的极简模式推荐结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteModeRecommendation {
    pub tier: HardwarePerformanceTier,
    pub recommend_lite_mode: bool,
    pub headline_zh: String,
    pub reason_zh: String,
    pub estimated_saving_zh: String,
}

/// 启动阶段低功耗模式初始化决策结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupLiteDecision {
    pub enable_lite_mode: bool,
    pub auto_fallback_applied: bool,
}

/// 识别显卡厂商标识。
pub fn infer_gpu_vendor(gpu_name: &str) -> &'static str {
    let lower = gpu_name.trim().to_ascii_lowercase();
    if lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("quadro")
        || lower.contains("tesla")
    {
        "nvidia"
    } else if lower.contains("amd")
        || lower.contains("radeon")
        || lower.contains("ati")
        || lower.contains("firepro")
    {
        "amd"
    } else if lower.contains("intel")
        || lower.contains("uhd")
        || lower.contains("iris")
        || lower.contains("arc")
    {
        "intel"
    } else if lower.contains("microsoft")
        || lower.contains("vmware")
        || lower.contains("virtualbox")
        || lower.contains("virtio")
        || lower.contains("parsec")
        || lower.contains("qxl")
    {
        "virtual"
    } else {
        "unknown"
    }
}

/// 判定显卡名称是否属于明确的核显 / 集显 / 虚拟基础显示适配器。
pub fn is_integrated_or_basic_gpu(gpu_name: &str) -> bool {
    let lower = gpu_name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    // 明确独显前缀先排除
    if lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("quadro")
        || lower.contains("tesla")
        || lower.contains("radeon rx")
        || lower.contains("radeon pro wx")
        || lower.contains("radeon pro w")
        || lower.contains("firepro")
        || lower.contains("intel arc a")
        || lower.contains("intel arc b")
        || lower.contains("arc a3")
        || lower.contains("arc a5")
        || lower.contains("arc a7")
        || lower.contains("arc b5")
    {
        return false;
    }
    lower.contains("intel")
        || lower.contains("uhd graphics")
        || lower.contains("hd graphics")
        || lower.contains("iris")
        || lower.contains("radeon(tm) graphics")
        || lower.contains("radeon graphics")
        || lower.contains("vega 3")
        || lower.contains("vega 6")
        || lower.contains("vega 7")
        || lower.contains("vega 8")
        || lower.contains("vega 10")
        || lower.contains("vega 11")
        || lower.contains("610m")
        || lower.contains("660m")
        || lower.contains("680m")
        || lower.contains("740m")
        || lower.contains("760m")
        || lower.contains("780m")
        || lower.contains("880m")
        || lower.contains("890m")
        || lower.contains("microsoft basic")
        || lower.contains("basic display")
        || lower.contains("vmware")
        || lower.contains("virtualbox")
        || lower.contains("virtio")
        || lower.contains("hyper-v")
        || lower.contains("qxl")
}

/// 综合名称、厂商与显存大小判定是否拥有独立显卡。
pub fn classify_gpu_is_discrete(gpu_name: &str, gpu_vendor: &str, gpu_vram_mb: u64) -> bool {
    let lower = gpu_name.trim().to_ascii_lowercase();
    let vendor = gpu_vendor.trim().to_ascii_lowercase();

    if is_integrated_or_basic_gpu(&lower) {
        return false;
    }

    if vendor == "nvidia"
        || lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("rtx")
        || lower.contains("gtx")
        || lower.contains("quadro")
        || lower.contains("tesla")
        || lower.contains("titan")
    {
        return true;
    }

    if lower.contains("radeon rx")
        || lower.contains("radeon pro wx")
        || lower.contains("radeon pro w")
        || lower.contains("firepro")
        || lower.contains("instinct")
    {
        return true;
    }

    if lower.contains("intel arc a")
        || lower.contains("intel arc b")
        || lower.contains("arc a3")
        || lower.contains("arc a5")
        || lower.contains("arc a7")
        || lower.contains("arc b5")
    {
        return true;
    }

    // 显存 >= 3 GB 且未被识别为核显/虚拟显卡时，按独显处理
    gpu_vram_mb >= 3072 && vendor != "virtual"
}

/// 纯函数：根据本机硬件画像判定是否推荐开启「纯白极简低功耗模式」。
pub fn evaluate_hardware_for_lite_mode(hw: &LocalHardwareSnapshot) -> LiteModeRecommendation {
    let ram = if hw.total_ram_gb.is_finite() && hw.total_ram_gb > 0.0 {
        hw.total_ram_gb
    } else {
        8.0
    };
    let cores = hw.cpu_cores.max(1);
    let integrated_detected = !hw.has_discrete_gpu && is_integrated_or_basic_gpu(&hw.gpu_name);

    // 门槛 1：总内存 <= 8 GB（含 Windows 报告 7.7~8.5 GB 区间）
    let low_ram = ram <= 8.5;
    // 门槛 2：无独显且内存 <= 12 GB（含 11.5~12.5 GB）
    let no_dgpu_mid_ram = !hw.has_discrete_gpu && ram <= 12.5;
    // 门槛 3：无独显且 CPU <= 4 核
    let low_cpu_no_dgpu = !hw.has_discrete_gpu && cores <= 4;

    if low_ram || no_dgpu_mid_ram || low_cpu_no_dgpu || integrated_detected {
        let reason = if low_ram && !hw.has_discrete_gpu {
            format!(
                "检测到当前为无独显且约 {:.0} GB 内存配置，加载 266 帧活体模型与 2K 壁纸会占满共享显存。",
                ram.round()
            )
        } else if low_ram {
            format!(
                "检测到本机总内存约 {:.0} GB，开启纯白极简低功耗模式可显著降低内存占用并保持丝滑流畅。",
                ram.round()
            )
        } else if integrated_detected {
            format!(
                "检测到当前使用核显/集显（{}），开启纯白极简低功耗模式可避免共享显存暴涨与风扇持续高转。",
                hw.gpu_name
            )
        } else if no_dgpu_mid_ram {
            format!(
                "检测到无独立显卡且总内存约 {:.0} GB，建议启用纯白极简低功耗模式节省共享显存。",
                ram.round()
            )
        } else {
            format!(
                "检测到 {cores} 核无独显轻量配置，建议启用纯白极简低功耗模式减少后台 GPU/CPU 消耗。"
            )
        };

        return LiteModeRecommendation {
            tier: HardwarePerformanceTier::LowPowerRecommended,
            recommend_lite_mode: true,
            headline_zh: "检测到当前为核显/轻量配置，已推荐开启【纯白极简低功耗模式】".to_string(),
            reason_zh: reason,
            estimated_saving_zh: "预计节省 > 800 MB 显存与 60% 内存".to_string(),
        };
    }

    if hw.has_discrete_gpu {
        return LiteModeRecommendation {
            tier: HardwarePerformanceTier::HighDiscreteGpu,
            recommend_lite_mode: false,
            headline_zh: "检测到独立显卡高配环境，可畅享完整灵境活体与 11 套旗舰主题".to_string(),
            reason_zh: "独立显卡可流畅承载活体舞台与毛玻璃着色器；若办公或续航需要，仍可随时一键开启纯白极简低功耗模式。".to_string(),
            estimated_saving_zh: "按需切换，随时可省 > 800 MB 显存".to_string(),
        };
    }

    LiteModeRecommendation {
        tier: HardwarePerformanceTier::Standard,
        recommend_lite_mode: false,
        headline_zh: "本机配置均衡，默认启用标准视觉主题".to_string(),
        reason_zh: "若希望进一步降低内存与核显占用，可随时在顶栏、底栏或主题中心一键切换纯白极简低功耗模式。".to_string(),
        estimated_saving_zh: "开启后预计节省 > 800 MB 显存与 60% 内存".to_string(),
    }
}

/// 首次启动低功耗模式温和自动回落决策（严格纯函数）：
/// 1. 若用户已显式保存过 `lowPowerLiteMode`（无论开/关）→ 严格尊重用户选择；
/// 2. 若 `desktop-prefs.json` 已存在且有用户主题/偏好记录（老用户）→ 绝不强行覆盖，保持常规模式；
/// 3. 仅当首次启动（尚无已保存偏好）且硬件判定推荐低功耗模式时 → 自动温和回落开启。
pub fn decide_startup_lite_mode(
    has_existing_user_prefs: bool,
    saved_lite_prefs: Option<&LowPowerLitePrefs>,
    recommendation: &LiteModeRecommendation,
) -> StartupLiteDecision {
    if let Some(saved) = saved_lite_prefs {
        if saved.user_explicit {
            return StartupLiteDecision {
                enable_lite_mode: saved.enabled,
                auto_fallback_applied: false,
            };
        }
        return StartupLiteDecision {
            enable_lite_mode: saved.enabled,
            auto_fallback_applied: false,
        };
    }

    if has_existing_user_prefs {
        return StartupLiteDecision {
            enable_lite_mode: false,
            auto_fallback_applied: false,
        };
    }

    if recommendation.recommend_lite_mode {
        StartupLiteDecision {
            enable_lite_mode: true,
            auto_fallback_applied: true,
        }
    } else {
        StartupLiteDecision {
            enable_lite_mode: false,
            auto_fallback_applied: false,
        }
    }
}

/// 快速采集本机硬件画像（零子进程、< 1ms 完成，供首次启动与新手向导即时展示）。
pub fn probe_local_hardware_fast() -> LocalHardwareSnapshot {
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
        .max(1);

    #[cfg(target_os = "windows")]
    {
        let total_ram_gb = probe_windows_total_ram_gb().unwrap_or(8.0);
        let adapters = probe_windows_display_adapters();
        let (gpu_name, gpu_vendor, has_discrete_gpu) = select_best_adapter(&adapters);
        LocalHardwareSnapshot {
            cpu_cores,
            total_ram_gb,
            has_discrete_gpu,
            gpu_name,
            gpu_vendor,
            gpu_vram_mb: 0,
            probe_source: "win32-fast".to_string(),
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        LocalHardwareSnapshot {
            cpu_cores,
            total_ram_gb: 8.0,
            has_discrete_gpu: false,
            gpu_name: String::new(),
            gpu_vendor: "unknown".to_string(),
            gpu_vram_mb: 0,
            probe_source: "fallback".to_string(),
        }
    }
}

/// 从枚举到的多个显示适配器名称中优选最强的显卡（独显优先于核显，核显优先于虚拟适配器）。
pub fn select_best_adapter(adapters: &[String]) -> (String, String, bool) {
    let mut best_discrete: Option<(String, String)> = None;
    let mut best_integrated: Option<(String, String)> = None;
    let mut fallback_any: Option<(String, String)> = None;

    for raw in adapters {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        let vendor = infer_gpu_vendor(name).to_string();
        if classify_gpu_is_discrete(name, &vendor, 0) {
            if best_discrete.is_none() || vendor == "nvidia" {
                best_discrete = Some((name.to_string(), vendor));
            }
        } else if vendor != "virtual" {
            if best_integrated.is_none() {
                best_integrated = Some((name.to_string(), vendor));
            }
        } else if fallback_any.is_none() {
            fallback_any = Some((name.to_string(), vendor));
        }
    }

    if let Some((name, vendor)) = best_discrete {
        (name, vendor, true)
    } else if let Some((name, vendor)) = best_integrated {
        (name, vendor, false)
    } else if let Some((name, vendor)) = fallback_any {
        (name, vendor, false)
    } else {
        (String::new(), "unknown".to_string(), false)
    }
}

#[cfg(target_os = "windows")]
fn probe_windows_total_ram_gb() -> Option<f64> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    let mut ms = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };

    let ok = unsafe { GlobalMemoryStatusEx(&mut ms as *mut MemoryStatusEx) };
    if ok != 0 && ms.ull_total_phys > 0 {
        Some(ms.ull_total_phys as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn probe_windows_display_adapters() -> Vec<String> {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_MIRRORING_DRIVER,
    };

    let mut out = Vec::new();
    let mut idx: u32 = 0;
    while idx < 16 {
        let mut dd: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        let ok = unsafe { EnumDisplayDevicesW(std::ptr::null(), idx, &mut dd, 0) };
        if ok == 0 {
            break;
        }
        idx += 1;
        if (dd.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER) != 0 {
            continue;
        }
        let end = dd
            .DeviceString
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(dd.DeviceString.len());
        let name = String::from_utf16_lossy(&dd.DeviceString[..end])
            .trim()
            .to_string();
        if !name.is_empty()
            && !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&name))
        {
            out.push(name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_end_discrete_gpu_recommends_standard_mode() {
        let hw = LocalHardwareSnapshot {
            cpu_cores: 16,
            total_ram_gb: 32.0,
            has_discrete_gpu: true,
            gpu_name: "NVIDIA GeForce RTX 4060".to_string(),
            gpu_vendor: "nvidia".to_string(),
            gpu_vram_mb: 8192,
            probe_source: "test".to_string(),
        };
        let rec = evaluate_hardware_for_lite_mode(&hw);
        assert_eq!(rec.tier, HardwarePerformanceTier::HighDiscreteGpu);
        assert!(!rec.recommend_lite_mode);

        let dec = decide_startup_lite_mode(false, None, &rec);
        assert!(!dec.enable_lite_mode);
        assert!(!dec.auto_fallback_applied);
    }

    #[test]
    fn integrated_8gb_recommends_and_falls_back_on_first_launch() {
        let hw = LocalHardwareSnapshot {
            cpu_cores: 8,
            total_ram_gb: 8.0,
            has_discrete_gpu: false,
            gpu_name: "Intel(R) UHD Graphics".to_string(),
            gpu_vendor: "intel".to_string(),
            gpu_vram_mb: 0,
            probe_source: "test".to_string(),
        };
        let rec = evaluate_hardware_for_lite_mode(&hw);
        assert_eq!(rec.tier, HardwarePerformanceTier::LowPowerRecommended);
        assert!(rec.recommend_lite_mode);

        // 首次启动无配置 -> 自动温和回落极简模式
        let first_run = decide_startup_lite_mode(false, None, &rec);
        assert!(first_run.enable_lite_mode);
        assert!(first_run.auto_fallback_applied);

        // 老用户已有 desktop-prefs.json（手动选过主题）-> 绝不强行覆盖
        let existing_user = decide_startup_lite_mode(true, None, &rec);
        assert!(!existing_user.enable_lite_mode);
        assert!(!existing_user.auto_fallback_applied);

        // 用户手动关闭了极简模式 -> 绝不覆盖
        let explicit_off = LowPowerLitePrefs {
            enabled: false,
            user_explicit: true,
            ..Default::default()
        };
        let dec_off = decide_startup_lite_mode(true, Some(&explicit_off), &rec);
        assert!(!dec_off.enable_lite_mode);
        assert!(!dec_off.auto_fallback_applied);
    }

    #[test]
    fn integrated_16gb_uhd_or_radeon_graphics_still_recommends_lite() {
        let uhd16 = LocalHardwareSnapshot {
            cpu_cores: 12,
            total_ram_gb: 16.0,
            has_discrete_gpu: false,
            gpu_name: "Intel(R) Iris(R) Xe Graphics".to_string(),
            gpu_vendor: "intel".to_string(),
            gpu_vram_mb: 0,
            probe_source: "test".to_string(),
        };
        assert!(evaluate_hardware_for_lite_mode(&uhd16).recommend_lite_mode);

        let amd_igpu = LocalHardwareSnapshot {
            cpu_cores: 8,
            total_ram_gb: 16.0,
            has_discrete_gpu: false,
            gpu_name: "AMD Radeon(TM) Graphics".to_string(),
            gpu_vendor: "amd".to_string(),
            gpu_vram_mb: 512,
            probe_source: "test".to_string(),
        };
        assert!(evaluate_hardware_for_lite_mode(&amd_igpu).recommend_lite_mode);
    }

    #[test]
    fn no_dgpu_12gb_ram_recommends_lite() {
        let hw = LocalHardwareSnapshot {
            cpu_cores: 8,
            total_ram_gb: 12.0,
            has_discrete_gpu: false,
            gpu_name: "Unknown GPU".to_string(),
            gpu_vendor: "unknown".to_string(),
            gpu_vram_mb: 0,
            probe_source: "test".to_string(),
        };
        assert!(evaluate_hardware_for_lite_mode(&hw).recommend_lite_mode);
    }

    #[test]
    fn select_best_adapter_prefers_discrete_over_igpu_in_optimus_laptop() {
        let adapters = vec![
            "Intel(R) UHD Graphics".to_string(),
            "NVIDIA GeForce RTX 4060 Laptop GPU".to_string(),
        ];
        let (name, vendor, discrete) = select_best_adapter(&adapters);
        assert!(discrete);
        assert_eq!(vendor, "nvidia");
        assert!(name.contains("RTX 4060"));
    }

    #[test]
    fn local_fast_probe_completes_safely_with_zero_tofu() {
        let snap = probe_local_hardware_fast();
        assert!(snap.cpu_cores >= 1);
        assert!(snap.total_ram_gb > 0.0);
        let summary = snap.summary_zh();
        assert!(crate::ui_kit::check_text_no_tofu_symbols(&summary));
        let rec = evaluate_hardware_for_lite_mode(&snap);
        assert!(crate::ui_kit::check_text_no_tofu_symbols(&rec.headline_zh));
        assert!(crate::ui_kit::check_text_no_tofu_symbols(&rec.reason_zh));
        assert!(crate::ui_kit::check_text_no_tofu_symbols(
            &rec.estimated_saving_zh
        ));
    }
}
