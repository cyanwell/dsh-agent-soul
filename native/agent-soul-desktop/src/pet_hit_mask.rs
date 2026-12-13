//! Pixel-accurate floating desktop pet engine for AgentSoul Native Desktop (Wave 10-B R1 Hardened).
//!
//! Pure-Rust, zero-extra-dependency module ready to be mounted via `pub mod pet_hit_mask;`
//! inside `native/agent-soul-desktop/src/main.rs`.
//!
//! Components:
//! - [`AlphaHitMask`]: compact downsampled CPU alpha hit mask validated BEFORE any allocation
//!   (dimension cap <= 4096x4096, checked arithmetic, exact RGBA length check), rebuilt ONLY on
//!   texture/scale/DPI change, with O(1) `hit_test` / `hit_test_in_rect` and `interactive_override`.
//! - [`PetPowerScheduler`]: `Flagship60 / Balanced30 / Eco15` pacing, `0 fps` idle sleep
//!   with instant wake on input/event/TTS, fullscreen-app auto-hide/DND policy, and boss key.
//! - [`PetVramBudgeter`]: bounded texture cache (cap 256) with incremental `unused_cache_kb`
//!   accounting and deterministic three-step mitigation when over budget.
//! - [`PetBubbleQueue`]: bounded FIFO notification queue (default cap 8) with UTF-8 512-byte
//!   text truncation, TTL expiry, deduplication, and `pop_next_active` consumption.

use std::collections::VecDeque;

// ============================================================================
// 1. AlphaHitMask — 先校验后分配、支持绘制矩形换算的逐像素穿透掩码
// ============================================================================

/// 单边最大掩码分辨率（防恶意/异常超大尺寸导致 OOM）。
pub const MAX_MASK_DIM: u32 = 4096;
/// 最大像素总数（4096 x 4096 = 16,777,216 像素）。
pub const MAX_MASK_PIXELS: usize = (MAX_MASK_DIM as usize) * (MAX_MASK_DIM as usize);

/// 掩码构建校验错误：所有错误均在分配任何缓冲区之前返回，绝不破坏已有有效掩码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitMaskError {
    ZeroDimensions,
    DimensionsExceedLimit,
    Overflow,
    BufferLengthMismatch,
}

/// 逻辑或物理屏幕二维坐标点（支持多显示器负坐标）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPoint {
    pub x: f32,
    pub y: f32,
}

impl ScreenPoint {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// 命中区域语义分类，用于区分穿透、摸头、躯干拖拽/戳一戳与保险恢复模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetHitZone {
    TransparentPassthrough,
    Head,
    Body,
    InteractiveOverride,
}

/// 掩码构建指纹：只有当角色纹理版本、物理画布尺寸、DPI 或降采样倍数变化时才允许重建。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitMaskFingerprint {
    pub texture_revision: u64,
    pub src_width: u32,
    pub src_height: u32,
    pub dpi_milli: u32,
    pub downsample: u32,
}

/// 紧凑降采样 CPU 像素命中掩码。
#[derive(Debug, Clone)]
pub struct AlphaHitMask {
    mask_width: u32,
    mask_height: u32,
    src_width: u32,
    src_height: u32,
    downsample: u32,
    alpha_grid: Vec<u8>,
    packed_bits: Vec<u8>,
    fingerprint: Option<HitMaskFingerprint>,
    rebuild_count: u64,
    interactive_override: bool,
}

impl Default for AlphaHitMask {
    fn default() -> Self {
        Self::new()
    }
}

impl AlphaHitMask {
    pub fn new() -> Self {
        Self {
            mask_width: 0,
            mask_height: 0,
            src_width: 0,
            src_height: 0,
            downsample: 1,
            alpha_grid: Vec::new(),
            packed_bits: Vec::new(),
            fingerprint: None,
            rebuild_count: 0,
            interactive_override: false,
        }
    }

    /// 启用或关闭“恢复交互”安全保险开关。
    pub fn set_interactive_override(&mut self, enabled: bool) {
        self.interactive_override = enabled;
    }

    /// 快捷恢复交互入口（供快捷键、托盘菜单与紧急恢复按钮调用）。
    pub fn restore_interactive(&mut self) {
        self.interactive_override = true;
    }

    pub fn is_interactive_override(&self) -> bool {
        self.interactive_override
    }

    pub fn rebuild_count(&self) -> u64 {
        self.rebuild_count
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.mask_width, self.mask_height)
    }

    pub fn source_dimensions(&self) -> (u32, u32) {
        (self.src_width, self.src_height)
    }

    pub fn fingerprint(&self) -> Option<HitMaskFingerprint> {
        self.fingerprint
    }

    /// 返回 CPU 掩码占用字节数（u8 精细网格 + 1-bit 紧凑位图）。
    pub fn memory_bytes(&self) -> usize {
        self.alpha_grid.len() + self.packed_bits.len()
    }

    /// 校验指纹是否已命中缓存；调用方可在准备像素缓冲前调用，避免每帧无意义分配临时 RGBA。
    pub fn matches_fingerprint(
        &self,
        texture_revision: u64,
        src_width: u32,
        src_height: u32,
        dpi_scale: f32,
        downsample: u32,
    ) -> bool {
        let safe_ds = downsample.max(1);
        let safe_dpi = if dpi_scale.is_finite() && dpi_scale > 0.1 {
            dpi_scale
        } else {
            1.0
        };
        let fp = HitMaskFingerprint {
            texture_revision,
            src_width,
            src_height,
            dpi_milli: (safe_dpi * 1000.0).round() as u32,
            downsample: safe_ds,
        };
        self.fingerprint == Some(fp)
    }

    /// 严格先校验后分配的 RGBA 掩码重建入口（P2 #7）。
    ///
    /// 在分配任何 Vec 之前校验：
    /// 1. 非零尺寸且 `src_width <= 4096`、`src_height <= 4096`；
    /// 2. `checked_mul` 验证总像素数 `<= MAX_MASK_PIXELS` 与字节长度 `w * h * 4` 不溢出；
    /// 3. `rgba.len() == expected_len` 精确匹配。
    ///
    /// 任一校验失败立即返回 `Err(...)`，零分配且保留旧有效掩码不变。
    pub fn rebuild_from_rgba(
        &mut self,
        rgba: &[u8],
        src_width: u32,
        src_height: u32,
        downsample: u32,
    ) -> Result<(), HitMaskError> {
        if src_width == 0 || src_height == 0 {
            return Err(HitMaskError::ZeroDimensions);
        }
        if src_width > MAX_MASK_DIM || src_height > MAX_MASK_DIM {
            return Err(HitMaskError::DimensionsExceedLimit);
        }
        let pixels = (src_width as usize)
            .checked_mul(src_height as usize)
            .ok_or(HitMaskError::Overflow)?;
        if pixels > MAX_MASK_PIXELS {
            return Err(HitMaskError::DimensionsExceedLimit);
        }
        let expected_len = pixels.checked_mul(4).ok_or(HitMaskError::Overflow)?;
        if rgba.len() != expected_len {
            return Err(HitMaskError::BufferLengthMismatch);
        }

        let ds = downsample.max(1);
        let mw = src_width.div_ceil(ds);
        let mh = src_height.div_ceil(ds);
        let cell_count = (mw as usize)
            .checked_mul(mh as usize)
            .ok_or(HitMaskError::Overflow)?;
        let packed_len = cell_count.div_ceil(8);

        // 全部校验通过后才分配新缓冲区并原子替换
        let mut next_grid = vec![0u8; cell_count];
        let mut next_bits = vec![0u8; packed_len];

        for my in 0..mh {
            let y0 = my * ds;
            let y1 = (y0 + ds).min(src_height);
            for mx in 0..mw {
                let x0 = mx * ds;
                let x1 = (x0 + ds).min(src_width);
                let mut max_alpha: u8 = 0;
                for y in y0..y1 {
                    let row_offset = (y as usize) * (src_width as usize);
                    for x in x0..x1 {
                        let idx = (row_offset + x as usize) * 4 + 3;
                        let a = rgba[idx];
                        if a > max_alpha {
                            max_alpha = a;
                            if max_alpha == 255 {
                                break;
                            }
                        }
                    }
                    if max_alpha == 255 {
                        break;
                    }
                }
                let cell_idx = (my as usize) * (mw as usize) + (mx as usize);
                next_grid[cell_idx] = max_alpha;
                if max_alpha > 0 {
                    next_bits[cell_idx / 8] |= 1u8 << (cell_idx % 8);
                }
            }
        }

        self.src_width = src_width;
        self.src_height = src_height;
        self.downsample = ds;
        self.mask_width = mw;
        self.mask_height = mh;
        self.alpha_grid = next_grid;
        self.packed_bits = next_bits;
        Ok(())
    }

    /// 强类型按指纹重建：先检查指纹（命中即零分配返回 `Ok(false)`），再校验并重建，
    /// 仅在成功构建后更新缓存指纹与 `rebuild_count`。
    pub fn try_rebuild_if_needed(
        &mut self,
        texture_revision: u64,
        rgba: &[u8],
        src_width: u32,
        src_height: u32,
        dpi_scale: f32,
        downsample: u32,
    ) -> Result<bool, HitMaskError> {
        let safe_ds = downsample.max(1);
        let safe_dpi = if dpi_scale.is_finite() && dpi_scale > 0.1 {
            dpi_scale
        } else {
            1.0
        };
        let next_fp = HitMaskFingerprint {
            texture_revision,
            src_width,
            src_height,
            dpi_milli: (safe_dpi * 1000.0).round() as u32,
            downsample: safe_ds,
        };
        if self.fingerprint == Some(next_fp) {
            return Ok(false);
        }
        self.rebuild_from_rgba(rgba, src_width, src_height, safe_ds)?;
        self.fingerprint = Some(next_fp);
        self.rebuild_count += 1;
        Ok(true)
    }

    /// 兼容旧调用方的 bool 封装（非法输入返回 `false`，零分配且保留旧有效掩码）。
    pub fn rebuild_if_needed(
        &mut self,
        texture_revision: u64,
        rgba: &[u8],
        src_width: u32,
        src_height: u32,
        dpi_scale: f32,
        downsample: u32,
    ) -> bool {
        self.try_rebuild_if_needed(
            texture_revision,
            rgba,
            src_width,
            src_height,
            dpi_scale,
            downsample,
        )
        .unwrap_or(false)
    }

    /// 兼容旧调用方的构建方法（内部委托先校验后分配的 `rebuild_from_rgba`）。
    pub fn build_from_rgba(
        &mut self,
        rgba: &[u8],
        src_width: u32,
        src_height: u32,
        downsample: u32,
    ) {
        let _ = self.rebuild_from_rgba(rgba, src_width, src_height, downsample);
    }

    /// O(1) 逐像素命中测试（按窗口原点与 DPI 映射）。
    pub fn hit_test(
        &self,
        screen_pt: ScreenPoint,
        window_origin: ScreenPoint,
        dpi_scale: f32,
        alpha_threshold: u8,
    ) -> bool {
        !matches!(
            self.hit_zone(screen_pt, window_origin, dpi_scale, alpha_threshold),
            PetHitZone::TransparentPassthrough
        )
    }

    /// O(1) 区域命中测试（按窗口原点与 DPI 映射）。
    pub fn hit_zone(
        &self,
        screen_pt: ScreenPoint,
        window_origin: ScreenPoint,
        dpi_scale: f32,
        alpha_threshold: u8,
    ) -> PetHitZone {
        if self.mask_width == 0
            || self.mask_height == 0
            || self.src_width == 0
            || self.src_height == 0
        {
            return PetHitZone::TransparentPassthrough;
        }
        let scale = if dpi_scale.is_finite() && dpi_scale > 0.05 {
            dpi_scale
        } else {
            1.0
        };
        let draw_rect = [
            window_origin.x,
            window_origin.y,
            self.src_width as f32 / scale,
            self.src_height as f32 / scale,
        ];
        self.hit_zone_in_rect(screen_pt, draw_rect, scale, alpha_threshold)
    }

    /// 支持真实绘制区域 `draw_rect = [x, y, width, height]` 与屏幕偏移换算的 O(1) 像素命中测试。
    ///
    /// 将指针坐标在真实绘制矩形内归一化到 `[0.0, 1.0)` 并映射回掩码纹理像素，
    /// 彻底避免角色缩放、多显示器偏移或 1.25x/1.5x/2.0x DPI 导致的命中偏移。
    pub fn hit_test_in_rect(
        &self,
        screen_pt: ScreenPoint,
        draw_rect: [f32; 4],
        dpi_scale: f32,
        alpha_threshold: u8,
    ) -> bool {
        !matches!(
            self.hit_zone_in_rect(screen_pt, draw_rect, dpi_scale, alpha_threshold),
            PetHitZone::TransparentPassthrough
        )
    }

    /// 支持真实绘制区域 `draw_rect = [x, y, width, height]` 的 O(1) 区域命中测试。
    pub fn hit_zone_in_rect(
        &self,
        screen_pt: ScreenPoint,
        draw_rect: [f32; 4],
        dpi_scale: f32,
        alpha_threshold: u8,
    ) -> PetHitZone {
        if self.mask_width == 0
            || self.mask_height == 0
            || self.src_width == 0
            || self.src_height == 0
        {
            return PetHitZone::TransparentPassthrough;
        }
        let [rx, ry, rw, rh] = draw_rect;
        if !rx.is_finite()
            || !ry.is_finite()
            || !rw.is_finite()
            || !rh.is_finite()
            || rw <= 0.0
            || rh <= 0.0
            || !screen_pt.x.is_finite()
            || !screen_pt.y.is_finite()
            || !dpi_scale.is_finite()
            || dpi_scale <= 0.0
        {
            return PetHitZone::TransparentPassthrough;
        }

        let u = (screen_pt.x - rx) / rw;
        let v = (screen_pt.y - ry) / rh;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return PetHitZone::TransparentPassthrough;
        }

        if self.interactive_override {
            return PetHitZone::InteractiveOverride;
        }

        let phys_x = (u * self.src_width as f32).clamp(0.0, (self.src_width - 1) as f32);
        let phys_y = (v * self.src_height as f32).clamp(0.0, (self.src_height - 1) as f32);
        let mx = ((phys_x as u32) / self.downsample).min(self.mask_width - 1);
        let my = ((phys_y as u32) / self.downsample).min(self.mask_height - 1);
        let cell_idx = (my as usize) * (self.mask_width as usize) + (mx as usize);
        let alpha = self.alpha_grid[cell_idx];
        let effective_threshold = alpha_threshold.max(1);
        if alpha < effective_threshold {
            return PetHitZone::TransparentPassthrough;
        }

        if v < 0.35 {
            PetHitZone::Head
        } else {
            PetHitZone::Body
        }
    }
}

// ============================================================================
// 2. PetPowerScheduler — 性能档位、0fps 静止休眠、全屏隐藏与老板键
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerTier {
    Flagship60,
    Balanced30,
    Eco15,
}

impl PowerTier {
    pub const fn active_fps(self) -> u32 {
        match self {
            PowerTier::Flagship60 => 60,
            PowerTier::Balanced30 => 30,
            PowerTier::Eco15 => 15,
        }
    }

    pub const fn idle_fps(self) -> u32 {
        match self {
            PowerTier::Flagship60 => 15,
            PowerTier::Balanced30 => 15,
            PowerTier::Eco15 => 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullscreenPolicy {
    AutoHide,
    DndBubbleOnly,
    KeepVisible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeReason {
    UserInput,
    PresenceEvent,
    TtsAudioEnvelope,
    WakerAlert,
    TaskRunComplete,
    BossKeyRestore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameDecision {
    Render { target_fps: u32, interval_ms: u64 },
    SleepZeroFps,
    HiddenByFullscreen,
    HiddenByBossKey,
}

#[derive(Debug, Clone)]
pub struct PetPowerScheduler {
    tier: PowerTier,
    idle_downshift_ms: u64,
    idle_sleep_ms: u64,
    fullscreen_policy: FullscreenPolicy,
    fullscreen_active: bool,
    boss_key_hidden: bool,
    last_activity_ms: u64,
    last_wake_reason: Option<WakeReason>,
}

impl Default for PetPowerScheduler {
    fn default() -> Self {
        Self::new(PowerTier::Balanced30, 45_000)
    }
}

impl PetPowerScheduler {
    pub fn new(tier: PowerTier, idle_sleep_ms: u64) -> Self {
        let clamped_sleep = idle_sleep_ms.clamp(5_000, 600_000);
        let downshift = (clamped_sleep / 3).clamp(1_500, 15_000);
        Self {
            tier,
            idle_downshift_ms: downshift,
            idle_sleep_ms: clamped_sleep,
            fullscreen_policy: FullscreenPolicy::AutoHide,
            fullscreen_active: false,
            boss_key_hidden: false,
            last_activity_ms: 0,
            last_wake_reason: None,
        }
    }

    pub fn set_tier(&mut self, tier: PowerTier) {
        self.tier = tier;
    }

    pub fn tier(&self) -> PowerTier {
        self.tier
    }

    pub fn set_idle_sleep_ms(&mut self, idle_sleep_ms: u64) {
        self.idle_sleep_ms = idle_sleep_ms.clamp(5_000, 600_000);
        self.idle_downshift_ms = (self.idle_sleep_ms / 3).clamp(1_500, 15_000);
    }

    pub fn set_fullscreen_policy(&mut self, policy: FullscreenPolicy) {
        self.fullscreen_policy = policy;
    }

    pub fn set_fullscreen_foreground(&mut self, active: bool) {
        self.fullscreen_active = active;
    }

    pub fn toggle_boss_key(&mut self, now_ms: u64) -> bool {
        self.boss_key_hidden = !self.boss_key_hidden;
        if !self.boss_key_hidden {
            self.wake(now_ms, WakeReason::BossKeyRestore);
        }
        self.boss_key_hidden
    }

    pub fn is_boss_key_hidden(&self) -> bool {
        self.boss_key_hidden
    }

    /// 输入、事件或 TTS 到达时瞬间唤醒桌宠，脱离 0fps 静止休眠态。
    pub fn wake(&mut self, now_ms: u64, reason: WakeReason) {
        self.last_activity_ms = now_ms;
        self.last_wake_reason = Some(reason);
    }

    pub fn last_wake_reason(&self) -> Option<WakeReason> {
        self.last_wake_reason
    }

    /// 当前是否处于全屏免打扰或老板键隐藏态，需要静默事件气泡。
    pub fn should_suppress_bubbles(&self) -> bool {
        if self.boss_key_hidden {
            return true;
        }
        self.fullscreen_active
            && matches!(
                self.fullscreen_policy,
                FullscreenPolicy::AutoHide | FullscreenPolicy::DndBubbleOnly
            )
    }

    /// 评估在 `now_ms` 时刻的渲染调度决策。
    pub fn evaluate(&self, now_ms: u64, has_active_animation: bool) -> FrameDecision {
        if self.boss_key_hidden {
            return FrameDecision::HiddenByBossKey;
        }
        if self.fullscreen_active && self.fullscreen_policy == FullscreenPolicy::AutoHide {
            return FrameDecision::HiddenByFullscreen;
        }
        if has_active_animation {
            let fps = self.tier.active_fps();
            return FrameDecision::Render {
                target_fps: fps,
                interval_ms: (1000 / u64::from(fps)).max(1),
            };
        }

        let elapsed = now_ms.saturating_sub(self.last_activity_ms);
        if elapsed >= self.idle_sleep_ms {
            return FrameDecision::SleepZeroFps;
        }
        if elapsed >= self.idle_downshift_ms {
            let fps = self.tier.idle_fps();
            return FrameDecision::Render {
                target_fps: fps,
                interval_ms: (1000 / u64::from(fps)).max(1),
            };
        }

        let fps = self.tier.active_fps();
        FrameDecision::Render {
            target_fps: fps,
            interval_ms: (1000 / u64::from(fps)).max(1),
        }
    }
}

// ============================================================================
// 3. PetVramBudgeter — 有界纹理缓存（上限 256）+ 增量计数 + 三阶自动降级
// ============================================================================

/// 显存缓存表最大登记纹理条目上限（防无界增长）。
pub const MAX_CACHED_TEXTURES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextureQuality {
    Low,
    Medium,
    High,
}

impl TextureQuality {
    pub const fn scale_factor_pct(self) -> u64 {
        match self {
            TextureQuality::High => 100,
            TextureQuality::Medium => 60,
            TextureQuality::Low => 35,
        }
    }

    pub const fn step_down(self) -> Option<Self> {
        match self {
            TextureQuality::High => Some(TextureQuality::Medium),
            TextureQuality::Medium => Some(TextureQuality::Low),
            TextureQuality::Low => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedTextureEntry {
    pub id: String,
    pub size_kb: u64,
    pub in_use: bool,
    pub last_used_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VramAccounting {
    pub texture_mips_kb: u64,
    pub offscreen_fbo_kb: u64,
    pub alpha_mask_kb: u64,
    pub dual_viewport_kb: u64,
    pub unused_cache_kb: u64,
    pub total_kb: u64,
    pub budget_kb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VramMitigationReport {
    pub quality: TextureQuality,
    pub secondary_fx_enabled: bool,
    pub evicted_texture_ids: Vec<String>,
    pub within_budget: bool,
    pub accounting: VramAccounting,
    pub degradation_reasons: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PetVramBudgeter {
    budget_kb: u64,
    base_texture_mips_kb: u64,
    base_offscreen_fbo_kb: u64,
    alpha_mask_kb: u64,
    base_dual_viewport_kb: u64,
    quality: TextureQuality,
    secondary_fx_enabled: bool,
    cached_textures: Vec<CachedTextureEntry>,
    /// 增量维护的非活动缓存总占用（KiB），避免驱逐时重复全表求和。
    unused_cache_kb: u64,
    /// 增量维护的已登记缓存总字节数（估算）。
    total_cached_bytes: u64,
}

impl PetVramBudgeter {
    pub fn new(budget_mb: u32) -> Self {
        let clamped_mb = budget_mb.clamp(64, 1024) as u64;
        Self {
            budget_kb: clamped_mb * 1024,
            base_texture_mips_kb: 0,
            base_offscreen_fbo_kb: 0,
            alpha_mask_kb: 0,
            base_dual_viewport_kb: 0,
            quality: TextureQuality::High,
            secondary_fx_enabled: true,
            cached_textures: Vec::new(),
            unused_cache_kb: 0,
            total_cached_bytes: 0,
        }
    }

    pub fn set_budget_mb(&mut self, budget_mb: u32) {
        self.budget_kb = (budget_mb.clamp(64, 1024) as u64) * 1024;
    }

    pub fn set_quality(&mut self, quality: TextureQuality) {
        self.quality = quality;
    }

    pub fn set_secondary_fx_enabled(&mut self, enabled: bool) {
        self.secondary_fx_enabled = enabled;
    }

    pub fn cached_texture_count(&self) -> usize {
        self.cached_textures.len()
    }

    pub fn total_cached_bytes(&self) -> u64 {
        self.total_cached_bytes
    }

    pub fn update_allocations(
        &mut self,
        texture_mips_kb: u64,
        offscreen_fbo_kb: u64,
        alpha_mask_kb: u64,
        dual_viewport_kb: u64,
    ) {
        self.base_texture_mips_kb = texture_mips_kb;
        self.base_offscreen_fbo_kb = offscreen_fbo_kb;
        self.alpha_mask_kb = alpha_mask_kb;
        self.base_dual_viewport_kb = dual_viewport_kb;
    }

    /// 有界登记纹理缓存并增量更新字节计数；达到 `MAX_CACHED_TEXTURES`（256）时先淘汰最旧非活动条目，
    /// 若全部 256 条均在活跃使用中则返回 `false` 拒绝无限增长。
    pub fn try_register_cached_texture(&mut self, entry: CachedTextureEntry) -> bool {
        if let Some(existing) = self.cached_textures.iter_mut().find(|t| t.id == entry.id) {
            if !existing.in_use {
                self.unused_cache_kb = self.unused_cache_kb.saturating_sub(existing.size_kb);
            }
            self.total_cached_bytes = self
                .total_cached_bytes
                .saturating_sub(existing.size_kb.saturating_mul(1024));
            if !entry.in_use {
                self.unused_cache_kb = self.unused_cache_kb.saturating_add(entry.size_kb);
            }
            self.total_cached_bytes = self
                .total_cached_bytes
                .saturating_add(entry.size_kb.saturating_mul(1024));
            *existing = entry;
            return true;
        }

        if self.cached_textures.len() >= MAX_CACHED_TEXTURES {
            // 先按 LRU 淘汰一条最旧的非活动缓存
            let oldest_unused = self
                .cached_textures
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.in_use)
                .min_by_key(|(_, t)| t.last_used_ms)
                .map(|(idx, _)| idx);
            if let Some(idx) = oldest_unused {
                let removed = self.cached_textures.swap_remove(idx);
                self.unused_cache_kb = self.unused_cache_kb.saturating_sub(removed.size_kb);
                self.total_cached_bytes = self
                    .total_cached_bytes
                    .saturating_sub(removed.size_kb.saturating_mul(1024));
            } else {
                return false;
            }
        }

        if !entry.in_use {
            self.unused_cache_kb = self.unused_cache_kb.saturating_add(entry.size_kb);
        }
        self.total_cached_bytes = self
            .total_cached_bytes
            .saturating_add(entry.size_kb.saturating_mul(1024));
        self.cached_textures.push(entry);
        true
    }

    /// 兼容旧签名的登记入口。
    pub fn register_cached_texture(&mut self, entry: CachedTextureEntry) {
        let _ = self.try_register_cached_texture(entry);
    }

    /// O(1) 增量核算当前显存占用。
    pub fn accounting(&self) -> VramAccounting {
        let pct = self.quality.scale_factor_pct();
        let texture_mips_kb = (self.base_texture_mips_kb * pct) / 100;
        let dual_viewport_kb = (self.base_dual_viewport_kb * pct) / 100;
        let offscreen_fbo_kb = if self.secondary_fx_enabled {
            self.base_offscreen_fbo_kb
        } else {
            (self.base_offscreen_fbo_kb * 40) / 100
        };
        let total_kb = texture_mips_kb
            .saturating_add(offscreen_fbo_kb)
            .saturating_add(self.alpha_mask_kb)
            .saturating_add(dual_viewport_kb)
            .saturating_add(self.unused_cache_kb);
        VramAccounting {
            texture_mips_kb,
            offscreen_fbo_kb,
            alpha_mask_kb: self.alpha_mask_kb,
            dual_viewport_kb,
            unused_cache_kb: self.unused_cache_kb,
            total_kb,
            budget_kb: self.budget_kb,
        }
    }

    /// 当总估算显存超预算时，按确定性三阶顺序降级并用增量计数执行驱逐：
    /// 1. 降纹理质量（High -> Medium -> Low）
    /// 2. 关闭次要特效（释放额外离屏 FBO）
    /// 3. 按最久未使用顺序驱逐未活跃纹理缓存（O(1) 增量扣减，不再全表重复求和）
    pub fn enforce_budget(&mut self) -> VramMitigationReport {
        let mut reasons = Vec::new();
        let mut evicted_ids = Vec::new();

        // Step 1: 逐步下调纹理质量
        while self.accounting().total_kb > self.budget_kb {
            if let Some(lower) = self.quality.step_down() {
                reasons.push(format!(
                    "texture quality stepped down from {:?} to {:?}",
                    self.quality, lower
                ));
                self.quality = lower;
            } else {
                break;
            }
        }

        // Step 2: 关闭次要视觉特效
        if self.accounting().total_kb > self.budget_kb && self.secondary_fx_enabled {
            self.secondary_fx_enabled = false;
            reasons.push("disabled secondary offscreen FX to stay within VRAM budget".to_string());
        }

        // Step 3: 增量计算驱逐最久未使用的非活动纹理缓存
        let mut current_total = self.accounting().total_kb;
        if current_total > self.budget_kb {
            self.cached_textures.sort_by_key(|t| t.last_used_ms);
            let mut kept = Vec::with_capacity(self.cached_textures.len());
            for entry in self.cached_textures.drain(..) {
                if !entry.in_use && current_total > self.budget_kb {
                    self.unused_cache_kb = self.unused_cache_kb.saturating_sub(entry.size_kb);
                    self.total_cached_bytes = self
                        .total_cached_bytes
                        .saturating_sub(entry.size_kb.saturating_mul(1024));
                    current_total = current_total.saturating_sub(entry.size_kb);
                    reasons.push(format!(
                        "evicted unused cached texture '{}' ({} KiB)",
                        entry.id, entry.size_kb
                    ));
                    evicted_ids.push(entry.id);
                } else {
                    kept.push(entry);
                }
            }
            self.cached_textures = kept;
        }

        let acc = self.accounting();
        VramMitigationReport {
            quality: self.quality,
            secondary_fx_enabled: self.secondary_fx_enabled,
            evicted_texture_ids: evicted_ids,
            within_budget: acc.total_kb <= acc.budget_kb,
            accounting: acc,
            degradation_reasons: reasons,
        }
    }
}

// ============================================================================
// 4. PetBubbleQueue — 有界 FIFO + UTF-8 512 字节截断 + 展示消费
// ============================================================================

/// 单条气泡正文最大 UTF-8 字节数（防超长文本撑爆内存或渲染布局）。
pub const MAX_BUBBLE_TEXT_BYTES: usize = 512;

fn truncate_utf8_bytes(input: &str, max_bytes: usize) -> String {
    if input.len() <= max_bytes {
        return input.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    input[..end].to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleSource {
    Presence,
    WakerApproval,
    TaskRunComplete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PetBubbleItem {
    pub id: String,
    pub source: BubbleSource,
    pub text: String,
    pub dedup_key: Option<String>,
    pub created_at_ms: u64,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct PetBubbleQueue {
    capacity: usize,
    items: VecDeque<PetBubbleItem>,
    dropped_count: u64,
    consumed_count: u64,
}

impl Default for PetBubbleQueue {
    fn default() -> Self {
        Self::new(8)
    }
}

impl PetBubbleQueue {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.clamp(1, 64),
            items: VecDeque::new(),
            dropped_count: 0,
            consumed_count: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    pub fn consumed_count(&self) -> u64 {
        self.consumed_count
    }

    /// 清除在 `now_ms` 之前（含等于）已过期的气泡条目。
    pub fn prune_expired(&mut self, now_ms: u64) -> usize {
        let before = self.items.len();
        self.items.retain(|item| item.expires_at_ms > now_ms);
        before.saturating_sub(self.items.len())
    }

    /// 入队新气泡（自动按 UTF-8 字符边界截断正文至 `MAX_BUBBLE_TEXT_BYTES = 512` 字节）。
    pub fn push(
        &mut self,
        id: impl Into<String>,
        source: BubbleSource,
        text: impl Into<String>,
        dedup_key: Option<String>,
        now_ms: u64,
        ttl_ms: u64,
    ) {
        self.prune_expired(now_ms);
        let safe_ttl = ttl_ms.clamp(500, 120_000);
        let expires_at_ms = now_ms.saturating_add(safe_ttl);
        let raw_text = text.into();
        let text_str = truncate_utf8_bytes(&raw_text, MAX_BUBBLE_TEXT_BYTES);

        if let Some(ref key) = dedup_key {
            if let Some(existing) = self
                .items
                .iter_mut()
                .find(|item| item.dedup_key.as_deref() == Some(key.as_str()))
            {
                existing.text = text_str;
                existing.source = source;
                existing.created_at_ms = now_ms;
                existing.expires_at_ms = expires_at_ms;
                return;
            }
        }

        if self.items.len() >= self.capacity {
            self.items.pop_front();
            self.dropped_count += 1;
        }

        self.items.push_back(PetBubbleItem {
            id: id.into(),
            source,
            text: text_str,
            dedup_key,
            created_at_ms: now_ms,
            expires_at_ms,
        });
    }

    /// 弹出下一条尚未过期的气泡。
    pub fn pop_next(&mut self, now_ms: u64) -> Option<PetBubbleItem> {
        self.prune_expired(now_ms);
        let popped = self.items.pop_front();
        if popped.is_some() {
            self.consumed_count += 1;
        }
        popped
    }

    /// 消费并返回下一条处于有效期内的待展示气泡（供桌宠浮窗展示消费，防止队首永久占坑）。
    pub fn pop_next_active(&mut self, now_ms: u64) -> Option<PetBubbleItem> {
        self.pop_next(now_ms)
    }

    /// 只读查看当前队首有效气泡。
    pub fn peek_valid(&mut self, now_ms: u64) -> Option<&PetBubbleItem> {
        self.prune_expired(now_ms);
        self.items.front()
    }
}

// ============================================================================
// 单元测试（覆盖先校验后分配、矩形命中换算、正文截断、缓存上限与增量驱逐）
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn make_rgba_sprite(w: u32, h: u32, x0: u32, y0: u32, x1: u32, y1: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                let idx = ((y * w + x) * 4) as usize;
                buf[idx] = 200;
                buf[idx + 1] = 220;
                buf[idx + 2] = 255;
                buf[idx + 3] = 255;
            }
        }
        buf
    }

    #[test]
    fn alpha_hit_mask_validates_before_allocation_and_preserves_previous_mask() {
        let rgba = make_rgba_sprite(100, 100, 20, 20, 80, 80);
        let mut mask = AlphaHitMask::new();
        assert_eq!(
            mask.try_rebuild_if_needed(1, &rgba, 100, 100, 1.0, 2),
            Ok(true)
        );
        let prev_dims = mask.dimensions();
        let prev_fp = mask.fingerprint();

        // 1) 超大维度 + 空缓冲必须零分配返回 Err 且保留旧掩码
        assert_eq!(
            mask.rebuild_from_rgba(&[], 100_000, 100_000, 2),
            Err(HitMaskError::DimensionsExceedLimit)
        );
        // 2) 零尺寸拒绝
        assert_eq!(
            mask.rebuild_from_rgba(&[], 0, 100, 2),
            Err(HitMaskError::ZeroDimensions)
        );
        // 3) 合法尺寸但缓冲长度不匹配拒绝
        assert_eq!(
            mask.try_rebuild_if_needed(2, &[255u8; 16], 100, 100, 1.0, 2),
            Err(HitMaskError::BufferLengthMismatch)
        );

        // 旧有效掩码、指纹和 rebuild_count 完好无损
        assert_eq!(mask.dimensions(), prev_dims);
        assert_eq!(mask.fingerprint(), prev_fp);
        assert_eq!(mask.rebuild_count(), 1);
        assert!(mask.hit_test(
            ScreenPoint::new(50.0, 50.0),
            ScreenPoint::new(0.0, 0.0),
            1.0,
            16
        ));
    }

    #[test]
    fn alpha_hit_mask_hit_test_in_rect_and_dpi_scales() {
        let rgba = make_rgba_sprite(200, 200, 50, 20, 150, 180);
        let mut mask = AlphaHitMask::new();
        let origin = ScreenPoint::new(100.0, 50.0);

        for &dpi in &[1.0_f32, 1.5_f32, 2.0_f32] {
            assert_eq!(
                mask.try_rebuild_if_needed(1, &rgba, 200, 200, dpi, 2),
                Ok(true)
            );
            assert_eq!(
                mask.try_rebuild_if_needed(1, &rgba, 200, 200, dpi, 2),
                Ok(false)
            );

            let transparent_pt = ScreenPoint::new(origin.x + 10.0 / dpi, origin.y + 10.0 / dpi);
            assert!(!mask.hit_test(transparent_pt, origin, dpi, 16));

            let head_pt = ScreenPoint::new(origin.x + 100.0 / dpi, origin.y + 40.0 / dpi);
            assert_eq!(mask.hit_zone(head_pt, origin, dpi, 16), PetHitZone::Head);

            let body_pt = ScreenPoint::new(origin.x + 100.0 / dpi, origin.y + 120.0 / dpi);
            assert_eq!(mask.hit_zone(body_pt, origin, dpi, 16), PetHitZone::Body);
        }

        // 验证 hit_test_in_rect 在任意缩放矩形与副屏负坐标下的精确映射
        let draw_rect = [-400.0_f32, 80.0_f32, 400.0_f32, 400.0_f32]; // 2x 放大绘制
                                                                      // 矩形内相对 (0.05, 0.05) -> 纹理 (10, 10) 透明
        assert!(!mask.hit_test_in_rect(ScreenPoint::new(-380.0, 100.0), draw_rect, 1.5, 16));
        // 矩形内相对 (0.5, 0.2) -> 纹理 (100, 40) 头部
        assert_eq!(
            mask.hit_zone_in_rect(ScreenPoint::new(-200.0, 160.0), draw_rect, 1.5, 16),
            PetHitZone::Head
        );
        // 矩形内相对 (0.5, 0.6) -> 纹理 (100, 120) 躯干
        assert_eq!(
            mask.hit_zone_in_rect(ScreenPoint::new(-200.0, 320.0), draw_rect, 1.5, 16),
            PetHitZone::Body
        );
    }

    #[test]
    fn alpha_hit_mask_interactive_override_prevents_clickthrough_lockout() {
        let rgba = make_rgba_sprite(120, 120, 40, 40, 80, 80);
        let mut mask = AlphaHitMask::new();
        assert!(mask.rebuild_if_needed(42, &rgba, 120, 120, 1.0, 2));

        let origin = ScreenPoint::new(-300.0, 20.0);
        let transparent_inside = ScreenPoint::new(-295.0, 25.0);
        assert!(!mask.hit_test(transparent_inside, origin, 1.0, 20));

        mask.restore_interactive();
        assert!(mask.is_interactive_override());
        assert_eq!(
            mask.hit_zone(transparent_inside, origin, 1.0, 20),
            PetHitZone::InteractiveOverride
        );

        mask.set_interactive_override(false);
        assert!(!mask.hit_test(transparent_inside, origin, 1.0, 20));
    }

    #[test]
    fn power_scheduler_tiers_idle_sleep_wake_fullscreen_and_boss_key() {
        let mut sched = PetPowerScheduler::new(PowerTier::Balanced30, 30_000);
        sched.wake(1_000, WakeReason::UserInput);

        assert_eq!(
            sched.evaluate(2_000, false),
            FrameDecision::Render {
                target_fps: 30,
                interval_ms: 33
            }
        );
        assert_eq!(
            sched.evaluate(13_000, false),
            FrameDecision::Render {
                target_fps: 15,
                interval_ms: 66
            }
        );
        assert_eq!(sched.evaluate(32_000, false), FrameDecision::SleepZeroFps);

        sched.wake(32_500, WakeReason::TtsAudioEnvelope);
        assert_eq!(
            sched.evaluate(32_600, false),
            FrameDecision::Render {
                target_fps: 30,
                interval_ms: 33
            }
        );

        sched.set_fullscreen_foreground(true);
        sched.set_fullscreen_policy(FullscreenPolicy::AutoHide);
        assert_eq!(
            sched.evaluate(32_800, true),
            FrameDecision::HiddenByFullscreen
        );
        assert!(sched.should_suppress_bubbles());

        assert!(sched.toggle_boss_key(33_000));
        assert_eq!(sched.evaluate(33_100, true), FrameDecision::HiddenByBossKey);
    }

    #[test]
    fn vram_budgeter_bounded_cache_and_incremental_eviction() {
        let mut budgeter = PetVramBudgeter::new(128);
        budgeter.update_allocations(120_000, 40_000, 2_048, 40_000);
        assert!(budgeter.try_register_cached_texture(CachedTextureEntry {
            id: "old-outfit-a".to_string(),
            size_kb: 18_000,
            in_use: false,
            last_used_ms: 100,
        }));
        assert!(budgeter.try_register_cached_texture(CachedTextureEntry {
            id: "recent-outfit-b".to_string(),
            size_kb: 12_000,
            in_use: false,
            last_used_ms: 500,
        }));
        assert!(budgeter.try_register_cached_texture(CachedTextureEntry {
            id: "active-body".to_string(),
            size_kb: 10_000,
            in_use: true,
            last_used_ms: 50,
        }));

        budgeter.set_budget_mb(96);
        let report = budgeter.enforce_budget();
        assert_eq!(report.quality, TextureQuality::Low);
        assert!(!report.secondary_fx_enabled);
        assert!(report.within_budget);
        assert!(report
            .evicted_texture_ids
            .contains(&"old-outfit-a".to_string()));
        assert!(!report
            .evicted_texture_ids
            .contains(&"active-body".to_string()));

        // 验证 256 条目硬上限（当全部 in_use 时拒绝第 257 条）
        let mut cap_budgeter = PetVramBudgeter::new(256);
        for i in 0..MAX_CACHED_TEXTURES {
            assert!(
                cap_budgeter.try_register_cached_texture(CachedTextureEntry {
                    id: format!("tex-{}", i),
                    size_kb: 16,
                    in_use: true,
                    last_used_ms: i as u64,
                })
            );
        }
        assert_eq!(cap_budgeter.cached_texture_count(), MAX_CACHED_TEXTURES);
        assert!(
            !cap_budgeter.try_register_cached_texture(CachedTextureEntry {
                id: "overflow-tex".to_string(),
                size_kb: 16,
                in_use: true,
                last_used_ms: 999,
            })
        );
        assert_eq!(cap_budgeter.cached_texture_count(), MAX_CACHED_TEXTURES);
    }

    #[test]
    fn bubble_queue_utf8_truncation_dedup_expiry_and_pop_next_active() {
        let mut q = PetBubbleQueue::new(3);
        let huge_cn = "桌宠通知测试".repeat(120); // > 2000 UTF-8 字节
        q.push("b1", BubbleSource::Presence, huge_cn, None, 1_000, 5_000);
        let popped = q
            .pop_next_active(1_200)
            .expect("should consume active bubble");
        assert!(popped.text.len() <= MAX_BUBBLE_TEXT_BYTES);
        assert_eq!(q.consumed_count(), 1);
        assert!(q.is_empty());

        // TTL 过期跳过 + 容量上限丢弃
        q.push(
            "b2",
            BubbleSource::WakerApproval,
            "审批",
            None,
            2_000,
            1_000,
        );
        q.push(
            "b3",
            BubbleSource::TaskRunComplete,
            "完成",
            None,
            2_100,
            10_000,
        );
        let next = q.pop_next_active(3_500).expect("b2 expired, should get b3");
        assert_eq!(next.id, "b3");
        assert_eq!(q.consumed_count(), 2);
    }
}
