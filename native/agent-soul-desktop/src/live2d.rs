use crate::config::{discover_assets, AssetManifest};
use crate::theme::palette;
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, CornerRadius, FontId, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::path::Path;

/// Live2D 舞台的 7 大快捷动作态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Live2DAction {
    Idle,      // 待机
    Happy,     // 开心挥手
    Think,     // 思考
    Focus,     // 专注
    Butterfly, // 蝶讯
    Alert,     // 警觉
    Sleepy,    // 小憩
}

impl Live2DAction {
    pub const ALL: [Self; 7] = [
        Self::Idle,
        Self::Happy,
        Self::Think,
        Self::Focus,
        Self::Butterfly,
        Self::Alert,
        Self::Sleepy,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Idle => "待机",
            Self::Happy => "开心挥手",
            Self::Think => "思考",
            Self::Focus => "专注",
            Self::Butterfly => "蝶讯",
            Self::Alert => "警觉",
            Self::Sleepy => "小憩",
        }
    }

    pub fn aura_color(self) -> Color32 {
        match self {
            Self::Idle => palette::ICE_BLUE,
            Self::Happy => palette::NEON_CYAN,
            Self::Think => palette::VIOLET,
            Self::Focus => Color32::from_rgb(0x60, 0xA5, 0xFA),
            Self::Butterfly => Color32::from_rgb(0x93, 0xC5, 0xFD),
            Self::Alert => palette::AMBER,
            Self::Sleepy => Color32::from_rgb(0x81, 0x8C, 0xF8),
        }
    }

    pub fn default_speech(self) -> &'static str {
        match self {
            Self::Idle => "月曜星辉已就位，随时听候调度 ✦",
            Self::Happy => "好耶！今天也一起稳稳推进吧～",
            Self::Think => "嗯……让我梳理一下记忆图谱里的线索。",
            Self::Focus => "进入专注模式，核心指标实时盯守中。",
            Self::Butterfly => "蓝紫晶蝶起翼——跨平台联邦信使待命！",
            Self::Alert => "检测到异常波动，请留意体征与双核看护。",
            Self::Sleepy => "夜色静谧……进入轻度休眠巡航。",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotspotZone {
    HeadPat,
    HairpinButterfly,
    Body,
}

#[derive(Debug, Clone, Copy)]
enum ParticleKind {
    Heart,
    Stardust,
    Butterfly,
}

#[derive(Debug, Clone)]
struct StageParticle {
    kind: ParticleKind,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    max_age: f32,
    size: f32,
    phase: f32,
    color: Color32,
}

#[derive(Debug, Clone)]
struct OrbitButterfly {
    angle: f32,
    radius: f32,
    y_bias: f32,
    speed: f32,
    size: f32,
    flap_phase: f32,
    color: Color32,
}

/// 纯逻辑 Live2D 物理/动作/粒子状态机（无 GPU 依赖，可直接单测和 --self-check！）
#[derive(Debug, Clone)]
pub struct Live2DState {
    pub action: Live2DAction,
    pub prev_action: Live2DAction,
    pub action_blend: f32,
    pub elapsed: f32,
    pub look_x: f32,
    pub look_y: f32,
    pub target_look_x: f32,
    pub target_look_y: f32,
    pub blink_val: f32,
    pub blink_timer: f32,
    pub blink_phase: f32,
    pub talk_until: f32,
    pub mouth_val: f32,
    pub pat_tilt: f32,
    pub pat_vel: f32,
    pub bounce: f32,
    pub bounce_vel: f32,
    pub blush_alpha: f32,
    pub butterfly_storm_until: f32,
    pub speech: Option<(String, f32)>, // (text, expire_at)
    pub pat_count: u32,
    pub butterfly_count: u32,
    particles: Vec<StageParticle>,
    orbiters: Vec<OrbitButterfly>,
    rng_state: u64,
}

impl Default for Live2DState {
    fn default() -> Self {
        let mut orbiters = Vec::new();
        for i in 0..6 {
            let fi = i as f32;
            orbiters.push(OrbitButterfly {
                angle: (fi / 6.0) * TAU,
                radius: 0.28 + (i % 3) as f32 * 0.065,
                y_bias: -0.18 + (i % 4) as f32 * 0.11,
                speed: 0.26 + (i % 3) as f32 * 0.10,
                size: 6.0 + (i % 3) as f32 * 2.0,
                flap_phase: fi * 1.37,
                color: if i % 2 == 0 {
                    palette::ICE_BLUE
                } else {
                    palette::VIOLET
                },
            });
        }
        Self {
            action: Live2DAction::Idle,
            prev_action: Live2DAction::Idle,
            action_blend: 1.0,
            elapsed: 0.0,
            look_x: 0.0,
            look_y: 0.0,
            target_look_x: 0.0,
            target_look_y: 0.0,
            blink_val: 0.0,
            blink_timer: 2.4,
            blink_phase: 0.0,
            talk_until: 0.0,
            mouth_val: 0.0,
            pat_tilt: 0.0,
            pat_vel: 0.0,
            bounce: 0.0,
            bounce_vel: 0.0,
            blush_alpha: 0.0,
            butterfly_storm_until: 0.0,
            speech: Some((Live2DAction::Idle.default_speech().to_string(), 6.0)),
            pat_count: 0,
            butterfly_count: 0,
            particles: Vec::new(),
            orbiters,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl Live2DState {
    fn next_rand(&mut self) -> f32 {
        // 确定性 xorshift64*，无额外 rand 依赖
        let mut x = self.rng_state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng_state = x;
        let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn set_action(&mut self, next: Live2DAction) {
        if self.action != next {
            self.prev_action = self.action;
            self.action = next;
            self.action_blend = 0.0;
        }
        if next == Live2DAction::Butterfly {
            self.butterfly_storm_until = self.elapsed + 4.5;
        }
        self.speak(next.default_speech(), 3.4);
    }

    pub fn speak(&mut self, text: impl Into<String>, duration_sec: f32) {
        let dur = duration_sec.max(1.2);
        self.talk_until = self.talk_until.max(self.elapsed + dur.min(2.6));
        self.speech = Some((text.into(), self.elapsed + dur));
    }

    pub fn set_pointer_normalized(&mut self, nx: f32, ny: f32) {
        self.target_look_x = nx.clamp(-1.0, 1.0);
        self.target_look_y = ny.clamp(-1.0, 1.0);
    }

    /// 命中测试：把立绘归一化坐标 `(nx, ny)`（0..1）映射到交互热点。
    pub fn hit_test_hotspot(nx: f32, ny: f32) -> Option<HotspotZone> {
        if !(0.10..=0.90).contains(&nx) || !(0.02..=0.98).contains(&ny) {
            return None;
        }
        // 左侧发饰区域（角色佩戴蓝紫晶蝶发饰的左鬓位置）
        if (0.14..=0.43).contains(&nx) && (0.15..=0.34).contains(&ny) {
            return Some(HotspotZone::HairpinButterfly);
        }
        // 头部摸头区域
        if ny < 0.27 && (0.24..=0.76).contains(&nx) {
            return Some(HotspotZone::HeadPat);
        }
        Some(HotspotZone::Body)
    }

    pub fn trigger_hotspot(&mut self, zone: HotspotZone, origin: Pos2) {
        match zone {
            HotspotZone::HeadPat => {
                self.pat_count += 1;
                let dir = if self.pat_count % 2 == 0 { 1.0 } else { -1.0 };
                self.pat_vel += dir * 2.2;
                self.bounce_vel += 1.6;
                self.blush_alpha = 1.0;
                self.blink_phase = 0.001;
                self.spawn_pat_particles(origin);
                let lines = [
                    "唔……突然摸头会有点害羞的啦 ✦",
                    "头顶信号良好～今天也要一起加油！",
                    "星辉有点发烫呢……收到你的鼓励啦 ♡",
                ];
                let idx = (self.pat_count as usize) % lines.len();
                self.speak(lines[idx], 3.4);
            }
            HotspotZone::HairpinButterfly => {
                self.butterfly_count += 1;
                self.butterfly_storm_until = self.elapsed + 5.2;
                self.pat_vel -= 1.1;
                self.bounce_vel += 0.9;
                self.spawn_butterfly_burst(origin, 14);
                self.set_action(Live2DAction::Butterfly);
                self.speak("蓝紫晶蝶发饰共鸣中——群蝶正环绕传讯 🦋", 4.0);
            }
            HotspotZone::Body => {
                self.bounce_vel += 0.65;
                self.spawn_stardust(origin, 8);
                self.speak("我在认真值守呢，点左侧菜单可切换全部 6 大工作台 ✦", 3.0);
            }
        }
    }

    pub fn spawn_pat_particles(&mut self, origin: Pos2) {
        for i in 0..14 {
            let angle = -std::f32::consts::FRAC_PI_2 + (self.next_rand() - 0.5) * 1.9;
            let spd = 48.0 + self.next_rand() * 88.0;
            let is_heart = i % 2 == 0;
            let x = origin.x + (self.next_rand() - 0.5) * 44.0;
            let y = origin.y + (self.next_rand() - 0.5) * 20.0;
            let max_age = 1.3 + self.next_rand() * 0.9;
            let size = if is_heart {
                7.0 + self.next_rand() * 4.5
            } else {
                3.0 + self.next_rand() * 3.0
            };
            let phase = self.next_rand() * TAU;
            self.particles.push(StageParticle {
                kind: if is_heart {
                    ParticleKind::Heart
                } else {
                    ParticleKind::Stardust
                },
                x,
                y,
                vx: angle.cos() * spd,
                vy: angle.sin() * spd - 16.0,
                age: 0.0,
                max_age,
                size,
                phase,
                color: if is_heart {
                    Color32::from_rgb(0xFB, 0x71, 0x85)
                } else if i % 3 == 0 {
                    palette::NEON_CYAN
                } else {
                    palette::AMBER
                },
            });
        }
    }

    pub fn spawn_butterfly_burst(&mut self, origin: Pos2, count: usize) {
        for i in 0..count {
            let a = (i as f32 / count.max(1) as f32) * TAU + self.next_rand() * 0.4;
            let spd = 42.0 + self.next_rand() * 96.0;
            let x = origin.x + (self.next_rand() - 0.5) * 24.0;
            let y = origin.y + (self.next_rand() - 0.5) * 20.0;
            let max_age = 2.0 + self.next_rand() * 1.4;
            let size = 6.5 + self.next_rand() * 4.5;
            let phase = self.next_rand() * TAU;
            self.particles.push(StageParticle {
                kind: ParticleKind::Butterfly,
                x,
                y,
                vx: a.cos() * spd,
                vy: a.sin() * spd - 36.0,
                age: 0.0,
                max_age,
                size,
                phase,
                color: match i % 3 {
                    0 => palette::ICE_BLUE,
                    1 => palette::VIOLET,
                    _ => palette::NEON_CYAN,
                },
            });
        }
    }

    fn spawn_stardust(&mut self, origin: Pos2, count: usize) {
        for _ in 0..count {
            let a = self.next_rand() * TAU;
            let spd = 30.0 + self.next_rand() * 60.0;
            let max_age = 1.0 + self.next_rand() * 0.8;
            let size = 2.5 + self.next_rand() * 2.5;
            let phase = self.next_rand() * TAU;
            self.particles.push(StageParticle {
                kind: ParticleKind::Stardust,
                x: origin.x,
                y: origin.y,
                vx: a.cos() * spd,
                vy: a.sin() * spd - 12.0,
                age: 0.0,
                max_age,
                size,
                phase,
                color: palette::ICE_BLUE,
            });
        }
    }

    pub fn active_particle_count(&self) -> usize {
        self.particles.len()
    }

    /// 按帧步进物理弹簧、眨眼、口型、过渡权重与粒子生命周期。
    pub fn tick(&mut self, dt_raw: f32) {
        let dt = dt_raw.clamp(0.001, 0.05);
        self.elapsed += dt;

        // 动作平滑淡入淡出
        if self.action_blend < 1.0 {
            self.action_blend = (self.action_blend + dt * 4.2).min(1.0);
        }

        // 视线平滑追踪
        let follow = 1.0 - (-dt * 8.5).exp();
        self.look_x += (self.target_look_x - self.look_x) * follow;
        self.look_y += (self.target_look_y - self.look_y) * follow;

        // 弹簧阻尼：摸头歪头 & 轻弹
        let k_pat = 34.0;
        let d_pat = 6.2;
        let acc_pat = -k_pat * self.pat_tilt - d_pat * self.pat_vel;
        self.pat_vel += acc_pat * dt;
        self.pat_tilt += self.pat_vel * dt;

        let k_b = 42.0;
        let d_b = 7.4;
        let acc_b = -k_b * self.bounce - d_b * self.bounce_vel;
        self.bounce_vel += acc_b * dt;
        self.bounce += self.bounce_vel * dt;

        if self.blush_alpha > 0.0 {
            self.blush_alpha = (self.blush_alpha - dt * 0.34).max(0.0);
        }

        // 自动眨眼（Sleepy 状态半闭眼）
        if self.action == Live2DAction::Sleepy {
            self.blink_val += (0.85 - self.blink_val) * (dt * 4.0).min(1.0);
        } else if self.blink_phase > 0.0 {
            self.blink_phase += dt / 0.16;
            if self.blink_phase >= 1.0 {
                self.blink_phase = 0.0;
                self.blink_val = 0.0;
                self.blink_timer = 2.6 + self.next_rand() * 3.2;
            } else {
                self.blink_val = (self.blink_phase * std::f32::consts::PI).sin();
            }
        } else {
            self.blink_val = 0.0;
            self.blink_timer -= dt;
            if self.blink_timer <= 0.0 {
                self.blink_phase = 0.001;
            }
        }

        // 说话口型动画
        if self.elapsed < self.talk_until {
            let target = 0.38 + 0.52 * ((self.elapsed * 14.0).sin() * 0.5 + 0.5);
            self.mouth_val += (target - self.mouth_val) * (dt * 18.0).min(1.0);
        } else {
            self.mouth_val = (self.mouth_val - dt * 8.0).max(0.0);
        }

        if let Some((_, exp)) = &self.speech {
            if self.elapsed > *exp {
                self.speech = None;
            }
        }

        // 环绕晶蝶更新（发饰激活时加速环绕）
        let storm = if self.elapsed < self.butterfly_storm_until {
            2.6
        } else {
            1.0
        };
        for b in &mut self.orbiters {
            b.angle += b.speed * storm * dt;
            b.flap_phase += dt * (8.5 * storm);
        }

        // 粒子步进
        for p in &mut self.particles {
            p.age += dt;
            p.phase += dt * 11.0;
            match p.kind {
                ParticleKind::Heart => {
                    p.x += (p.vx + (p.age * 4.0 + p.phase).sin() * 20.0) * dt;
                    p.y += p.vy * dt;
                    p.vy -= 18.0 * dt;
                    p.vx *= 0.985;
                }
                ParticleKind::Butterfly => {
                    p.x += (p.vx + (p.age * 5.2 + p.phase).cos() * 38.0) * dt;
                    p.y += (p.vy - 12.0 + (p.age * 3.8).sin() * 18.0) * dt;
                    p.vx *= 0.99;
                }
                ParticleKind::Stardust => {
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    p.vx *= 0.96;
                    p.vy *= 0.96;
                }
            }
        }
        self.particles.retain(|p| p.age < p.max_age);
    }
}

/// GPU 纹理缓存（优先加载本地文件，缺失时优雅回退 HTTP 或默认贴图，绝不崩溃）
pub struct Live2DTextureBank {
    loaded: bool,
    pub manifest: AssetManifest,
    pub nebula_bg: Option<TextureHandle>,
    pub workshop_bg: Option<TextureHandle>,
    textures: HashMap<&'static str, TextureHandle>,
}

impl Live2DTextureBank {
    pub fn new(app_root: Option<&Path>) -> Self {
        Self {
            loaded: false,
            manifest: discover_assets(app_root),
            nebula_bg: None,
            workshop_bg: None,
            textures: HashMap::new(),
        }
    }

    pub fn ensure_loaded(&mut self, ctx: &egui::Context) {
        if self.loaded {
            return;
        }
        self.loaded = true;

        if let Some(p) = &self.manifest.nebula_bg {
            self.nebula_bg = load_texture_from_file(ctx, "bg_nebula_ink", p, 1920);
        }
        if let Some(p) = &self.manifest.workshop_bg {
            self.workshop_bg = load_texture_from_file(ctx, "bg_workshop_sanctum", p, 1920);
        }
        let entries: [(&'static str, &Option<std::path::PathBuf>); 9] = [
            ("open", &self.manifest.open),
            ("blink", &self.manifest.blink),
            ("talk", &self.manifest.talk),
            ("alert", &self.manifest.alert),
            ("happy", &self.manifest.happy),
            ("think", &self.manifest.think),
            ("focus", &self.manifest.focus),
            ("butterfly", &self.manifest.butterfly),
            ("sleepy", &self.manifest.sleepy),
        ];
        for (key, opt_path) in entries {
            if let Some(p) = opt_path {
                if let Some(tex) = load_texture_from_file(ctx, &format!("live2d_{key}"), p, 1280) {
                    self.textures.insert(key, tex);
                }
            }
        }
    }

    /// 将通过 HTTP 回退拉取到的图像字节动态注册进 GPU 纹理槽
    pub fn ingest_http_texture(&mut self, ctx: &egui::Context, key: &'static str, bytes: &[u8]) {
        if self.textures.contains_key(key) {
            return;
        }
        if let Some(tex) = load_texture_from_bytes(ctx, &format!("live2d_http_{key}"), bytes, 1280) {
            self.textures.insert(key, tex);
        }
    }

    pub fn loaded_count(&self) -> usize {
        self.textures.len()
    }

    /// 按动作查询主纹理（自动优雅回退到 `open` / `alert` / `blink`，绝不崩溃）。
    pub fn texture_for_action(&self, action: Live2DAction) -> Option<&TextureHandle> {
        let chain: &[&str] = match action {
            Live2DAction::Idle => &["open"],
            Live2DAction::Happy => &["happy", "open"],
            Live2DAction::Think => &["think", "open"],
            Live2DAction::Focus => &["focus", "alert", "open"],
            Live2DAction::Butterfly => &["butterfly", "open"],
            Live2DAction::Alert => &["alert", "open"],
            Live2DAction::Sleepy => &["sleepy", "blink", "open"],
        };
        for key in chain {
            if let Some(t) = self.textures.get(key) {
                return Some(t);
            }
        }
        self.textures.values().next()
    }

    pub fn blink_texture(&self) -> Option<&TextureHandle> {
        self.textures.get("blink")
    }

    pub fn talk_texture(&self) -> Option<&TextureHandle> {
        self.textures.get("talk")
    }
}

fn load_texture_from_file(
    ctx: &egui::Context,
    name: &str,
    path: &Path,
    max_dim: u32,
) -> Option<TextureHandle> {
    let bytes = std::fs::read(path).ok()?;
    load_texture_from_bytes(ctx, name, &bytes, max_dim)
}

fn load_texture_from_bytes(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
    max_dim: u32,
) -> Option<TextureHandle> {
    let mut img = image::load_from_memory(bytes).ok()?;
    if img.width() > max_dim || img.height() > max_dim {
        img = img.thumbnail(max_dim, max_dim);
    }
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(name, color_image, TextureOptions::LINEAR))
}

/// 渲染完整的 60fps 灵境 Live2D 原生 GPU 舞台
pub fn render_live2d_stage(
    ui: &mut Ui,
    state: &mut Live2DState,
    bank: &mut Live2DTextureBank,
    online: bool,
    sessions: u64,
    hosts_connected: usize,
) {
    bank.ensure_loaded(ui.ctx());
    let dt = ui.input(|i| i.stable_dt);
    state.tick(dt);

    let avail = ui.available_rect_before_wrap();
    let (rect, response) = ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    // 1. 星空与可选暗化 AI 星云底图
    painter.rect_filled(rect, CornerRadius::ZERO, palette::BG_VOID);
    if let Some(bg) = &bank.nebula_bg {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(
            bg.id(),
            rect,
            uv,
            Color32::from_rgba_unmultiplied(255, 255, 255, 115),
        );
        // 柔和深空暗角，保证立绘和 UI 清晰
        painter.rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(8, 11, 18, 128),
        );
    }

    draw_ambient_starfield(&painter, rect, state.elapsed);

    // 鼠标追踪归一化坐标
    if let Some(ptr) = ui.ctx().pointer_latest_pos() {
        if rect.contains(ptr) {
            let nx = ((ptr.x - rect.center().x) / (rect.width() * 0.5).max(1.0)).clamp(-1.0, 1.0);
            let ny = ((ptr.y - rect.center().y) / (rect.height() * 0.5).max(1.0)).clamp(-1.0, 1.0);
            state.set_pointer_normalized(nx, ny);
        }
    }

    let aura = state.action.aura_color();
    let stage_center = pos2(rect.center().x, rect.center().y - 12.0);
    let halo_r = rect.width().min(rect.height()) * 0.34;

    // 2. 月曜星环与呼吸光晕
    draw_lunar_backdrop(&painter, stage_center, halo_r, state.elapsed, aura);

    // 3. 环绕蓝紫晶蝶（后层）
    let storm_boost = if state.elapsed < state.butterfly_storm_until {
        1.55
    } else {
        1.0
    };
    for b in &state.orbiters {
        if b.angle.sin() < 0.0 {
            let bx = stage_center.x + b.angle.cos() * halo_r * (1.05 + b.radius * storm_boost);
            let by = stage_center.y + b.y_bias * halo_r + b.angle.sin() * halo_r * 0.28;
            draw_butterfly(&painter, pos2(bx, by), b.size, b.flap_phase, b.color, 175);
        }
    }

    // 4. 角色立绘 GPU 弹性渲染（呼吸起伏 + 身体微摆 + 鼠标视差 + 表情平滑过渡）
    let breath = (state.elapsed * 1.65).sin();
    let sway = (state.elapsed * 1.15).sin() * 5.5 + state.pat_tilt * 14.0;
    let parallax_x = state.look_x * 11.0;
    let parallax_y = state.look_y * 6.0;
    let dy_breath = breath * 4.5 - state.bounce * 12.0;

    let max_h = (rect.height() - 108.0).clamp(240.0, 740.0);
    let draw_rect = if let Some(tex) = bank.texture_for_action(state.action) {
        let tex_size = tex.size_vec2();
        let aspect = (tex_size.x / tex_size.y.max(1.0)).clamp(0.42, 1.35);
        let h = max_h * (1.0 + breath * 0.008);
        let w = (h * aspect).min(rect.width() * 0.72);
        let h = w / aspect;
        let center = pos2(
            stage_center.x + sway + parallax_x,
            rect.bottom() - 78.0 - h * 0.5 + dy_breath + parallax_y,
        );
        let r = Rect::from_center_size(center, vec2(w, h));
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

        // 若动作正在切换，先画旧态淡出
        if state.action_blend < 0.99 {
            if let Some(prev_tex) = bank.texture_for_action(state.prev_action) {
                let prev_a = ((1.0 - state.action_blend) * 255.0) as u8;
                painter.image(
                    prev_tex.id(),
                    r,
                    uv,
                    Color32::from_rgba_unmultiplied(255, 255, 255, prev_a),
                );
            }
        }

        // 主姿态立绘（带呼吸微摆和淡入）
        let cur_a = (state.action_blend * 255.0) as u8;
        painter.image(
            tex.id(),
            r,
            uv,
            Color32::from_rgba_unmultiplied(255, 255, 255, cur_a),
        );

        // 眨眼叠加（仅 Idle/Think/Happy 等睁眼态叠 blink 纹理，保持平滑自然）
        if state.blink_val > 0.06
            && matches!(
                state.action,
                Live2DAction::Idle | Live2DAction::Think | Live2DAction::Happy | Live2DAction::Butterfly
            )
        {
            if let Some(blink_tex) = bank.blink_texture() {
                let ba = (state.blink_val * 240.0) as u8;
                painter.image(
                    blink_tex.id(),
                    r,
                    uv,
                    Color32::from_rgba_unmultiplied(255, 255, 255, ba),
                );
            }
        }

        // 说话口型叠层
        if state.mouth_val > 0.18 && state.action == Live2DAction::Idle {
            if let Some(talk_tex) = bank.talk_texture() {
                let ma = (state.mouth_val * 190.0) as u8;
                painter.image(
                    talk_tex.id(),
                    r,
                    uv,
                    Color32::from_rgba_unmultiplied(255, 255, 255, ma),
                );
            }
        }

        // 摸头害羞脸颊绯红光晕
        if state.blush_alpha > 0.02 {
            let ba = (state.blush_alpha * 105.0) as u8;
            let blush_col = Color32::from_rgba_unmultiplied(251, 113, 133, ba);
            let left_cheek = pos2(r.left() + r.width() * 0.41, r.top() + r.height() * 0.255);
            let right_cheek = pos2(r.left() + r.width() * 0.59, r.top() + r.height() * 0.255);
            painter.circle_filled(left_cheek, r.width() * 0.048, blush_col);
            painter.circle_filled(right_cheek, r.width() * 0.048, blush_col);
        }

        // 眼神星眸微光追踪指示
        let eye_dx = state.look_x * r.width() * 0.008;
        let eye_dy = state.look_y * r.height() * 0.005;
        let eye_glint = Color32::from_rgba_unmultiplied(238, 243, 255, 90);
        painter.circle_filled(
            pos2(
                r.left() + r.width() * 0.44 + eye_dx,
                r.top() + r.height() * 0.215 + eye_dy,
            ),
            2.2,
            eye_glint,
        );
        painter.circle_filled(
            pos2(
                r.left() + r.width() * 0.56 + eye_dx,
                r.top() + r.height() * 0.215 + eye_dy,
            ),
            2.2,
            eye_glint,
        );

        r
    } else {
        // 优雅占位：即使磁盘尚未放入 PNG 立绘也渲染墨曜月灵剪影，零崩溃
        let r = Rect::from_center_size(
            pos2(stage_center.x + sway, stage_center.y + dy_breath),
            vec2(260.0, 340.0),
        );
        painter.circle_filled(
            pos2(r.center().x, r.top() + 88.0),
            56.0,
            Color32::from_rgba_unmultiplied(aura.r(), aura.g(), aura.b(), 36),
        );
        painter.circle_stroke(
            pos2(r.center().x, r.top() + 88.0),
            56.0,
            Stroke::new(1.5_f32, aura),
        );
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            "AgentSoul 灵境 · 墨曜月灵\n（未发现本地立绘 PNG，已启用矢量守护形态）",
            FontId::proportional(13.0),
            palette::TEXT_SECONDARY,
        );
        r
    };

    // 5. 交互热点点击响应（头部摸头害羞 / 左侧发饰晶蝶飞舞）
    if response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            if draw_rect.contains(pos) {
                let nx = (pos.x - draw_rect.left()) / draw_rect.width().max(1.0);
                let ny = (pos.y - draw_rect.top()) / draw_rect.height().max(1.0);
                if let Some(zone) = Live2DState::hit_test_hotspot(nx, ny) {
                    state.trigger_hotspot(zone, pos);
                }
            } else {
                state.spawn_butterfly_burst(pos, 7);
            }
        }
    }

    // 鼠标悬停热点微提示光标反馈
    if let Some(ptr) = ui.ctx().pointer_latest_pos() {
        if draw_rect.contains(ptr) {
            let nx = (ptr.x - draw_rect.left()) / draw_rect.width().max(1.0);
            let ny = (ptr.y - draw_rect.top()) / draw_rect.height().max(1.0);
            if let Some(zone) = Live2DState::hit_test_hotspot(nx, ny) {
                let hint = match zone {
                    HotspotZone::HeadPat => Some(("点击摸头 · 触发害羞星尘", palette::NEON_CYAN)),
                    HotspotZone::HairpinButterfly => {
                        Some(("点击左侧发饰 · 唤醒蓝紫晶蝶", palette::VIOLET))
                    }
                    HotspotZone::Body => None,
                };
                if let Some((txt, col)) = hint {
                    let tip_pos = pos2(ptr.x + 14.0, ptr.y - 18.0);
                    let tip_rect = Rect::from_min_size(tip_pos, vec2(190.0, 24.0));
                    painter.rect_filled(
                        tip_rect,
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(15, 20, 32, 220),
                    );
                    painter.rect_stroke(
                        tip_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0_f32, col),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        tip_rect.center(),
                        Align2::CENTER_CENTER,
                        txt,
                        FontId::proportional(11.0),
                        col,
                    );
                }
            }
        }
    }

    // 6. 环绕蓝紫晶蝶（前层） + 触发爆发粒子
    for b in &state.orbiters {
        if b.angle.sin() >= 0.0 {
            let bx = stage_center.x + b.angle.cos() * halo_r * (1.05 + b.radius * storm_boost);
            let by = stage_center.y + b.y_bias * halo_r + b.angle.sin() * halo_r * 0.28;
            draw_butterfly(&painter, pos2(bx, by), b.size * 1.12, b.flap_phase, b.color, 235);
        }
    }
    draw_stage_particles(&painter, &state.particles);

    // 7. 左上角轻量实时状态浮标 + 右侧台词气泡
    let badge_rect = Rect::from_min_size(rect.left_top() + vec2(16.0, 14.0), vec2(268.0, 58.0));
    painter.rect_filled(
        badge_rect,
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(15, 20, 32, 205),
    );
    painter.rect_stroke(
        badge_rect,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, palette::BORDER_GLASS),
        StrokeKind::Inside,
    );
    painter.text(
        badge_rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        format!(
            "灵境 GPU 舞台 · 姿态「{}」",
            state.action.label_zh()
        ),
        FontId::proportional(13.0),
        palette::TEXT_PRIMARY,
    );
    painter.text(
        badge_rect.left_top() + vec2(12.0, 32.0),
        Align2::LEFT_TOP,
        format!(
            "Core {} · 会话 {} · 在线宿主 {} · 纹理 {} 态",
            if online { "在线" } else { "离线" },
            sessions,
            hosts_connected,
            bank.loaded_count()
        ),
        FontId::proportional(11.0),
        palette::TEXT_SECONDARY,
    );

    if let Some((text, _)) = &state.speech {
        let bubble_w = (text.chars().count() as f32 * 13.5 + 34.0).clamp(180.0, 420.0);
        let bubble_rect = Rect::from_center_size(
            pos2(
                (draw_rect.right() - 20.0).min(rect.right() - bubble_w * 0.5 - 18.0),
                (draw_rect.top() + 56.0).max(rect.top() + 48.0),
            ),
            vec2(bubble_w, 42.0),
        );
        painter.rect_filled(
            bubble_rect,
            CornerRadius::same(14),
            Color32::from_rgba_unmultiplied(15, 20, 32, 224),
        );
        painter.rect_stroke(
            bubble_rect,
            CornerRadius::same(14),
            Stroke::new(1.1_f32, aura),
            StrokeKind::Inside,
        );
        painter.text(
            bubble_rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(12.5),
            palette::TEXT_PRIMARY,
        );
    }

    // 8. 底部快捷动作切换条（7 大动作，即时流畅过渡）
    let bar_w = 576.0_f32.min(rect.width() - 24.0);
    let bar_rect = Rect::from_center_size(
        pos2(rect.center().x, rect.bottom() - 34.0),
        vec2(bar_w, 44.0),
    );
    painter.rect_filled(
        bar_rect,
        CornerRadius::same(22),
        Color32::from_rgba_unmultiplied(15, 20, 32, 228),
    );
    painter.rect_stroke(
        bar_rect,
        CornerRadius::same(22),
        Stroke::new(1.0_f32, palette::BORDER_GLASS),
        StrokeKind::Inside,
    );

    let mut bar_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(bar_rect.shrink2(vec2(10.0, 6.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    bar_ui.spacing_mut().item_spacing.x = 6.0;
    for act in Live2DAction::ALL {
        let selected = state.action == act;
        let fill = if selected {
            Color32::from_rgba_unmultiplied(act.aura_color().r(), act.aura_color().g(), act.aura_color().b(), 52)
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if selected {
            Stroke::new(1.2_f32, act.aura_color())
        } else {
            Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(148, 179, 255, 45))
        };
        let btn = egui::Button::new(
            egui::RichText::new(act.label_zh())
                .size(12.0)
                .color(if selected {
                    act.aura_color()
                } else {
                    palette::TEXT_SECONDARY
                }),
        )
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(16));
        if bar_ui.add(btn).clicked() {
            state.set_action(act);
            if act == Live2DAction::Butterfly {
                state.spawn_butterfly_burst(stage_center, 12);
            } else if act == Live2DAction::Happy {
                state.spawn_pat_particles(pos2(stage_center.x, stage_center.y - 60.0));
            }
        }
    }

    // 保持 60fps 流畅重绘
    ui.ctx().request_repaint();
}

fn draw_ambient_starfield(painter: &Painter, rect: Rect, t: f32) {
    for i in 0..46 {
        let fi = i as f32;
        let sx = rect.left() + ((fi * 0.618_034).fract()) * rect.width();
        let sy = rect.top() + ((fi * 0.381_966 + t * 0.004 * (1.0 + (i % 3) as f32)).fract()) * rect.height();
        let twinkle = 0.35 + 0.65 * (t * (1.2 + (i % 5) as f32 * 0.35) + fi * 1.7).sin().abs();
        let alpha = (twinkle * 145.0) as u8;
        let col = match i % 3 {
            0 => Color32::from_rgba_unmultiplied(238, 243, 255, alpha),
            1 => Color32::from_rgba_unmultiplied(118, 169, 250, alpha),
            _ => Color32::from_rgba_unmultiplied(167, 139, 250, alpha),
        };
        let r = if i % 7 == 0 { 2.0 } else { 1.2 };
        painter.circle_filled(pos2(sx, sy), r, col);
    }
}

fn draw_lunar_backdrop(painter: &Painter, c: Pos2, radius: f32, t: f32, aura: Color32) {
    for layer in (1..=4).rev() {
        let r = radius * (0.48 + layer as f32 * 0.19);
        let a = (28 - layer * 5).max(4) as u8;
        painter.circle_filled(c, r, Color32::from_rgba_unmultiplied(aura.r(), aura.g(), aura.b(), a));
    }
    painter.circle_stroke(
        c,
        radius * 0.92,
        Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(aura.r(), aura.g(), aura.b(), 68)),
    );
    painter.circle_stroke(
        c,
        radius * 0.76,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(167, 139, 250, 56)),
    );
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU + t * 0.22;
        let p = pos2(c.x + a.cos() * radius * 0.92, c.y + a.sin() * radius * 0.92);
        painter.circle_filled(p, 2.8, aura);
    }
}

fn draw_butterfly(painter: &Painter, center: Pos2, size: f32, flap: f32, color: Color32, alpha: u8) {
    let wing = flap.cos().abs().max(0.24);
    let glow = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha / 4);
    painter.circle_filled(center, size * 1.9, glow);

    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
    let left_upper = vec![
        center,
        center + vec2(-size * 1.2 * wing, -size * 0.85),
        center + vec2(-size * 1.35 * wing, size * 0.15),
        center + vec2(-size * 0.22 * wing, size * 0.28),
    ];
    let right_upper = vec![
        center,
        center + vec2(size * 1.2 * wing, -size * 0.85),
        center + vec2(size * 1.35 * wing, size * 0.15),
        center + vec2(size * 0.22 * wing, size * 0.28),
    ];
    painter.add(Shape::convex_polygon(left_upper, fill, Stroke::NONE));
    painter.add(Shape::convex_polygon(right_upper, fill, Stroke::NONE));
    painter.circle_filled(center, (size * 0.22).max(1.2), Color32::from_rgba_unmultiplied(238, 243, 255, alpha));
}

fn draw_stage_particles(painter: &Painter, particles: &[StageParticle]) {
    for p in particles {
        let life = 1.0 - (p.age / p.max_age).clamp(0.0, 1.0);
        let alpha = (life * 235.0) as u8;
        let pos = pos2(p.x, p.y);
        match p.kind {
            ParticleKind::Butterfly => draw_butterfly(painter, pos, p.size, p.phase, p.color, alpha),
            ParticleKind::Heart => {
                let c = Color32::from_rgba_unmultiplied(p.color.r(), p.color.g(), p.color.b(), alpha);
                let s = p.size * 0.55;
                painter.circle_filled(pos + vec2(-s * 0.55, -s * 0.35), s * 0.62, c);
                painter.circle_filled(pos + vec2(s * 0.55, -s * 0.35), s * 0.62, c);
                painter.add(Shape::convex_polygon(
                    vec![
                        pos + vec2(-s * 1.15, -s * 0.15),
                        pos + vec2(s * 1.15, -s * 0.15),
                        pos + vec2(0.0, s * 1.25),
                    ],
                    c,
                    Stroke::NONE,
                ));
            }
            ParticleKind::Stardust => {
                let c = Color32::from_rgba_unmultiplied(p.color.r(), p.color.g(), p.color.b(), alpha);
                painter.circle_filled(pos, p.size, c);
                painter.circle_filled(pos, p.size * 2.1, Color32::from_rgba_unmultiplied(p.color.r(), p.color.g(), p.color.b(), alpha / 4));
            }
        }
    }
}
